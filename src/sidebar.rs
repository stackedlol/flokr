//! The sidebar TUI. One instance runs in the left pane of every tab.
//!
//! A `spaces` section over an `agents` section, split by a rule. Space rows are
//! `icon workspace` over `tabs branch`, where `tabs` is one square per tab open
//! in that space and the square for the tab you are sitting in is filled.
//!
//! The spaces section has no header of its own in here: the status bar takes
//! the top two rows of the screen, so it draws `spaces` and the « that shuts
//! the sidebar in the column it leaves over this pane, and the list starts on
//! row zero rather than under a band of empty bar. See `cli::side_head`.
//!
//! The agents section is herdr-icon-agent-ui's tree: `space` → `tab` → agent.
//! An agent's own line is `logo state task`, and under it hang the space and
//! tab it runs in, off the elbows a directory tree uses: `├─▣ space` over
//! `└─▫ tab`, each in its own hue, on every agent whether a header grouped it
//! or not. The logo is the harness mark in one faded white; the state glyph
//! carries the status hue — a braille spinner while working, a held `✓` when
//! work finished out of sight, an LED otherwise.
//!
//! What stopped while you were elsewhere is the one thing the sidebar chases
//! you with. An agent that finished or is stuck on a prompt breathes a `▸` in
//! the selection column, its space breathes one too, the agents header keeps a
//! running `✓2 ●1 ▸` tally you can click, `c` walks them one at a time, and the
//! tab itself wears the mark in the strip along the top — so the news finds you
//! in whichever tab you are actually looking at. Every one of them clears the
//! moment you land on the pane, because a cue you have already answered is
//! just something that blinks.

use crate::cli;
use crate::config::{self, Config};
use crate::cpu;
use crate::graph;
use crate::icons::{self, Mode};
use crate::notify::{Alert, Notifier};
use crate::status::{self, Status};
use crate::tmux::{self, Pane};
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind};
use ratatui::prelude::*;
use ratatui::widgets::{Paragraph, Scrollbar, ScrollbarOrientation, ScrollbarState};
use std::collections::HashMap;
use std::time::{Duration, Instant};

struct SpaceRow {
    /// tmux's session name, used for every command.
    name: String,
    /// Somewhere in this space an agent has stopped and is waiting on you.
    waiting: bool,
    /// What to print.
    label: String,
    branch: String,
    agg: Option<Status>,
    /// How many tabs are open in this space.
    tabs: usize,
    /// Which of those tabs this sidebar is drawing in, when the space is the
    /// one under your feet. `None` for every other space.
    here: Option<usize>,
}

struct AgentRow {
    pane: Pane,
    kind: String,
    status: Status,
    space: String,
    tab: String,
    /// What this agent is actually working on, in its own words where it says so.
    task: String,
}

impl AgentRow {
    /// Work that has stopped and is waiting on a person: finished out of
    /// sight, or stopped on a prompt only you can answer. A pane you are
    /// looking at is never waiting — you are already there, and a cue on a
    /// row you are reading is just a thing that blinks at you.
    fn waiting(&self) -> bool {
        !self.pane.viewed() && matches!(self.status, Status::Done | Status::Blocked)
    }
}

/// One drawn line of the agents tree. Only `Agent` rows are selectable.
enum Node {
    Group { label: String, here: bool },
    Tab { label: String, here: bool },
    Agent { row: usize, indent: usize },
    /// One line hung under an agent off a tree connector, naming the space or
    /// the tab it runs in. Its own node rather than extra lines inside
    /// `Agent`, so scrolling, clicking and the scrollbar all keep counting
    /// drawn lines and none of them has to know how tall one agent is.
    /// `space` picks which tag the line carries; `last` closes the run with
    /// `└─` instead of branching with `├─`.
    Tag { row: usize, indent: usize, space: bool, last: bool },
}

/// What the `new` and `menu` buttons open, and the keys overlay.
#[derive(Clone, Copy, PartialEq)]
enum Overlay {
    None,
    New,
    Menu,
    Keys,
}

/// One line of a popup: a label and what picking it does.
#[derive(Clone, Copy)]
enum Act {
    Agent { tab: bool },
    Tab,
    Space,
    Rename,
    Dagr,
    Settings,
    Keys,
    Reload,
    Detach,
}

const NEW_ITEMS: [(&str, Act); 4] = [
    ("agent", Act::Agent { tab: false }),
    ("agent in new tab", Act::Agent { tab: true }),
    ("tab", Act::Tab),
    ("space", Act::Space),
];


const MENU_ITEMS: [(&str, Act); 6] = [
    ("rename tab", Act::Rename),
    ("dagr", Act::Dagr),
    ("settings", Act::Settings),
    ("keybinds", Act::Keys),
    ("reload config", Act::Reload),
    ("detach", Act::Detach),
];

impl Overlay {
    fn items(self) -> &'static [(&'static str, Act)] {
        match self {
            Overlay::New => &NEW_ITEMS,
            Overlay::Menu => &MENU_ITEMS,
            _ => &[],
        }
    }
}

/// The pane, split into the regions draw and click both work from.
#[derive(Clone, Copy)]
struct Areas {
    spaces: Rect,
    footer: Rect,
    rule: Rect,
    agents: Rect,
    /// The CPU graph, its own rule and header included. Height 0 when the
    /// graph is off, or when the pane is too short to spare it the rows.
    cpu: Rect,
    bottom: Rect,
}

impl Areas {
    /// The rows of a section that hold its list, below its header, if it has
    /// one in the pane at all — the spaces header lives up in the top bar.
    fn body(r: Rect, top: u16) -> Rect {
        Rect { y: r.y + top, height: r.height.saturating_sub(top), ..r }
    }
}

/// Which body line of `section` a click landed on, if it landed in one.
fn body_index(section: Rect, row: u16, top: u16) -> Option<usize> {
    let first = section.y + top;
    (row >= first && row < section.y + section.height).then(|| (row - first) as usize)
}

struct Palette {
    /// None when the chrome is left transparent.
    panel: Option<Color>,
    edge: Color,
    text: Color,
    accent: Color,
    dim: Color,
    line: Color,
    working: Color,
    blocked: Color,
    done: Color,
    idle: Color,
    /// The one faded white every agent logo is drawn in.
    icon: Color,
    /// The space and tab marks on an agent's row.
    space_tag: Color,
    tab_tag: Color,
    /// The CPU graph's lines, front to back. Its length is how many lines the
    /// graph draws — see [`config::Theme::graph`].
    graph: Vec<Color>,
}

impl Palette {
    /// The base style for a pane region: a backing colour, or nothing at all.
    fn base(&self) -> Style {
        match self.panel {
            Some(c) => Style::default().bg(c),
            None => Style::default(),
        }
    }

    fn new(t: &config::Theme) -> Palette {
        let c = |h: &str| config::color(h);
        Palette {
            panel: (!t.panel.is_empty()).then(|| c(&t.panel)),
            edge: c(&t.border_active),
            text: c(&t.text),
            accent: c(&t.accent),
            dim: c(&t.dim),
            line: c(&t.line),
            working: c(&t.working),
            blocked: c(&t.blocked),
            done: c(&t.done),
            idle: c(&t.idle),
            icon: c(&t.icon),
            space_tag: c(&t.space_tag),
            tab_tag: c(&t.tab_tag),
            // A theme that names no graph colours still gets a graph, drawn as
            // one trace in the terminal's own foreground. An empty list is a
            // theme with nothing to say about the graph, not a request for a
            // box with no lines in it — `cpu = false` is how you ask for that.
            graph: match t.graph.iter().map(|h| c(h)).collect::<Vec<Color>>() {
                g if g.is_empty() => vec![c(&t.text)],
                g => g,
            },
        }
    }

    /// The colour a load reads in. The status hues again, on purpose: a machine
    /// with nothing left is the same red as an agent that needs you, because it
    /// wants the same thing — a look, now.
    fn heat(&self, v: f32) -> Color {
        if v < 0.5 {
            self.done
        } else if v < 0.85 {
            self.working
        } else {
            self.blocked
        }
    }

    fn of(&self, st: Option<Status>) -> Color {
        match st {
            Some(Status::Working) => self.working,
            Some(Status::Blocked) => self.blocked,
            Some(Status::Done) => self.done,
            Some(Status::Idle) => self.idle,
            _ => self.dim,
        }
    }

    /// herdr-icon-agent-ui's state set: a turning braille spinner while
    /// working, a held check when work finished out of sight, an LED otherwise.
    /// `ms` is wall-clock, so every sidebar on the server shows the same frame.
    fn glyph(st: Option<Status>, ms: Option<u128>) -> &'static str {
        match st {
            Some(Status::Working) => match ms {
                Some(ms) => icons::spin_frame(ms),
                None => icons::SPIN[0],
            },
            Some(Status::Done) => icons::DONE,
            Some(Status::Blocked) | Some(Status::Idle) => icons::LED,
            _ => icons::QUIET,
        }
    }
}

/// Each section opens with its name and a blank line before its rows.
const SECTION_TOP: u16 = 2;
/// The spaces section opens with neither. Its header — the name and the « that
/// closes the sidebar — is drawn by the top bar, in the column tmux leaves over
/// this pane, so the two rows the bar takes off the top of the screen carry the
/// header instead of sitting empty above one. The list starts on row zero.
const SPACE_TOP: u16 = 0;
/// The most squares a tab counter ever draws. Past a dozen the array has
/// stopped being countable at a glance, and the number it rolls into says the
/// same thing in less room.
const TAB_MARKS_MAX: usize = 12;
/// A shut sidebar, in columns. The top bar draws its header at this width too,
/// so the divider under the bar keeps meeting the pane edge.
pub const COLLAPSED_W: u16 = 4;
/// The rule and the header the CPU graph carries over its own rows.
const CPU_TOP: u16 = 2;
/// Rows the agents tree has to keep before the graph is allowed any: its
/// header, its blank line, and two agents. Below that the tree is a label with
/// a list too short to be one, and the graph gives the rows back.
const TREE_MIN: u16 = SECTION_TOP + 2;
/// How often the machine is read. Every sample is one dot column, so this is
/// also the graph's time axis: at half a second a twenty-six column sidebar
/// holds the last half minute, which is the span an agent's compile or test run
/// actually lives in. A second, gotop's own default, would show a swarm's whole
/// afternoon squeezed into a strip where nothing moves.
const CPU_MS: u64 = 500;
/// What a tab wears in the strip along the top when one of its agents is
/// waiting. The trailing space is part of the value: the tab format inserts
/// the option verbatim, so the mark brings its own gap rather than every tab
/// with nothing to say carrying one.
const TAB_DONE: &str = "✓ ";
const TAB_BLOCKED: &str = "● ";
/// One breath of the ready cue. Slow enough to read as breathing rather than
/// flashing, quick enough that a glance across the room catches it lit.
const PULSE_MS: u128 = 1400;
/// Repaint cadence for the mark: one tick, one spinner frame. Only the draw
/// runs this often — the tmux poll behind it stays on its own one-second beat.
const TICK_MS: u64 = 80;

/// Refreshes an agent has to be seen working before its stopping means
/// anything. A pane is polled once a second and the marker flokr reads
/// ("esc to interrupt", a running timer) is drawn by an agent that redraws
/// constantly, so one frame of it is a maybe and two in a row is a fact.
const WORK_MIN: u8 = 2;
/// Refreshes an agent has to hold still before flokr calls it finished.
///
/// This is the number that decides whether the chime is worth anything. An
/// agent's spinner line vanishes for a beat whenever it renders a tool result,
/// scrolls a long diff past the last screen row, or hands one turn to the next,
/// and every one of those looks exactly like finishing if you only check once.
/// Three agreeing polls is three seconds of a pane that has genuinely stopped —
/// long enough that nothing flokr has seen survives it, short enough that you
/// hear about it while you still care.
const IDLE_MIN: u8 = 3;
/// The same, for a prompt. Shorter because a blocked agent is burning your
/// wall-clock, and because a permission prompt is static text rather than the
/// tail of a stream — it is not going to redraw itself into something else.
const BLOCKED_MIN: u8 = 2;

/// What flokr knows about one agent pane between polls.
///
/// The point of every field here is to refuse to ring. A status read off a
/// screen is a guess about a program that is drawing as fast as it can, and a
/// notification you cannot trust is worse than none: you stop looking up, and
/// then the swarm is just five panes you have to check by hand.
#[derive(Default, Clone)]
struct Watch {
    /// Consecutive polls seen working.
    work: u8,
    /// Consecutive polls agreeing on `rest`.
    settle: u8,
    /// The status those polls agree on, while it is not working.
    rest: Option<Status>,
    /// This pane has done a confirmed run of work that nothing has announced.
    /// Set by `WORK_MIN` working polls, cleared by ringing — which is what
    /// keeps an agent that idles all afternoon silent, and an agent you never
    /// prompted silent forever.
    armed: bool,
}

/// The sidebar that holds the bell: the oldest one still alive.
fn bell_holder(panes: &[Pane]) -> Option<u32> {
    panes.iter().filter(|p| p.sidebar).map(Pane::num).min()
}

impl Watch {
    /// Advance by one poll, and say what just became true.
    ///
    /// A status read off a screen is a guess about a program drawing as fast as
    /// it can, so nothing here acts on a single reading. The return is the poll
    /// on which a reading stopped being a guess, and only ever inside a real run
    /// of work: `Some(Working)` opens the run, `Some(Idle)` or `Some(Blocked)`
    /// closes it, and a run has exactly one close.
    fn step(&mut self, raw: Status) -> Option<Status> {
        if raw == Status::Working {
            self.settle = 0;
            self.rest = None;
            self.work = self.work.saturating_add(1);
            if self.work == WORK_MIN {
                // This pane has been prompted and is really running. Until
                // that has happened there is nothing for it to finish, which
                // is what keeps a freshly spawned agent sitting at its own
                // prompt — or a pane you have never typed into — silent.
                self.armed = true;
                return Some(Status::Working);
            }
            return None;
        }
        self.work = 0;
        if self.rest == Some(raw) {
            self.settle = self.settle.saturating_add(1);
        } else {
            self.rest = Some(raw);
            self.settle = 1;
        }
        // Nothing has worked here, so there is nothing to have finished.
        if !self.armed {
            return None;
        }
        let need = match raw {
            Status::Blocked => BLOCKED_MIN,
            Status::Idle => IDLE_MIN,
            // Shell and Done are the sidebar's own words, never `classify`'s.
            _ => return None,
        };
        if self.settle < need {
            return None;
        }
        // Spent: the next ring has to be earned by another run of work.
        self.armed = false;
        Some(raw)
    }
}

/// What one poll of one pane changes: the marks, the drawn status, the ring.
#[derive(Debug, Default, PartialEq, Eq)]
struct Outcome {
    clear_done: bool,
    clear_alert: bool,
    set_done: bool,
    /// Draw this pane as `Done` — it stopped while you were somewhere else.
    held: bool,
    ring: Option<Alert>,
}

/// Decide a poll, given only what the poll knows.
///
/// Split out of `refresh` because the interesting half of it is a decision and
/// the rest is four `tmux set-option` calls, and a decision that reaches the
/// user as a noise in a room is worth being able to test without a tmux server.
///
/// `on_screen` decides the *badge*, and deliberately not the ring. tmux calls a
/// pane viewed when its session has a client and its window is active, which
/// for one window in one session is always — terminal buried behind a browser
/// and screen asleep included. Gating the sound on that made it unreachable for
/// the setup almost everyone runs, which is the whole reason the chime seemed
/// not to work: the ding you want most is for the agent in the tab you are
/// already sitting in, having long since stopped watching it. tmux cannot know
/// where your eyes are, so it does not get a vote on whether you are told.
fn decide(on_screen: bool, settled: Option<Status>, raw: Status, done: bool) -> Outcome {
    match settled {
        // A fresh run of work retires everything said about the last one. Held
        // marks are about work that ended; this pane is working, so there is
        // nothing held and nothing to repeat.
        Some(Status::Working) => Outcome { clear_done: true, clear_alert: true, ..Outcome::default() },
        // A run just closed, and `step` closes one exactly once — so this is
        // the single moment this run has, whoever is looking at what.
        Some(rest) => {
            let ring = Some(if rest == Status::Blocked { Alert::Blocked } else { Alert::Done });
            // The badge means "stopped while you were elsewhere", so a pane on
            // screen has nothing to hold for you.
            if on_screen {
                return Outcome { clear_done: true, ring, ..Outcome::default() };
            }
            let idle = rest == Status::Idle;
            Outcome { set_done: idle, held: idle, ring, ..Outcome::default() }
        }
        // Nothing became true this poll. Keep showing a held mark, or drop one
        // the moment you are actually in front of the pane it was held for.
        None if on_screen => Outcome { clear_done: true, clear_alert: true, ..Outcome::default() },
        None => Outcome { held: done && raw == Status::Idle, ..Outcome::default() },
    }
}

struct App {
    cfg: Config,
    pal: Palette,
    me: String,
    my_window: String,
    my_session: String,
    spaces: Vec<SpaceRow>,
    agents: Vec<AgentRow>,
    sel: usize,
    space_scroll: usize,
    agent_scroll: usize,
    /// Per-pane alert state, keyed by pane id.
    watch: HashMap<String, Watch>,
    /// Delivery thread. `None` when `notify = false`.
    notifier: Option<Notifier>,
    seen: HashMap<String, (u64, Instant)>,
    msg: Option<(String, Instant)>,
    overlay: Overlay,
    over_sel: usize,
    collapsed: bool,
    /// Font or text logos, resolved once at startup.
    icons: Mode,
    /// The agents tree, flattened to one node per drawn line.
    tree: Vec<Node>,
    last_resize: Instant,
    lonely: u8,
    /// What the machine has been doing while the swarm ran.
    cpu: cpu::Meter,
    /// The mark each tab is currently flagged with, so a poll that changes
    /// nothing sends tmux nothing. Per sidebar and only ever a cache: the
    /// truth is the window option, and every sidebar computes the same value
    /// for it from the same pane roster.
    flagged: HashMap<String, String>,
}

impl App {
    fn rows(&self) -> usize {
        self.spaces.len() + self.agents.len()
    }

    fn refresh(&mut self) {
        let sessions = tmux::sessions();
        let panes = tmux::panes();
        if let Some(me) = panes.iter().find(|p| p.pane_id == self.me) {
            self.my_window = me.window_id.clone();
            self.my_session = me.session.clone();
        }
        self.self_heal(&sessions, &panes);
        let lead = self.cfg.alerting() && self.leads(&panes);

        let now = Instant::now();
        let mut agents: Vec<AgentRow> = vec![];
        for p in panes.iter().filter(|p| !p.sidebar && !p.dagr) {
            let Some(kind) = status::kind(p) else { continue };
            let screen = tmux::screen(&p.pane_id);
            let h = status::hash(&screen);
            let changed = match self.seen.get(&p.pane_id) {
                Some((old, at)) if *old == h => now.duration_since(*at) < Duration::from_secs(3),
                _ => true,
            };
            if self.seen.get(&p.pane_id).map(|x| x.0) != Some(h) {
                self.seen.insert(p.pane_id.clone(), (h, now));
            }
            let raw = status::classify(&kind, &screen, changed);
            // Every sidebar runs the state machine, not just the one holding
            // the bell: a sidebar that only started watching when it inherited
            // the bell would have to learn every pane from cold, and would be
            // deaf through the first run of work after every tab you close.
            let settled = self.settle(&p.pane_id, raw);
            let mut st = raw;
            // done: finished while nobody was looking, until looked at
            let act = decide(p.viewed(), settled, raw, p.done);
            if act.clear_done && p.done { tmux::unset_pane_opt(&p.pane_id, "@flokr_done"); }
            if act.clear_alert && !p.alert.is_empty() { tmux::unset_pane_opt(&p.pane_id, "@flokr_alert"); }
            if act.set_done && !p.done { tmux::set_pane_opt(&p.pane_id, "@flokr_done", "1"); }
            if act.held { st = Status::Done; }
            if let Some(a) = act.ring {
                self.ring(p, a, &kind, &sessions, lead);
                // Every sidebar says it, not only the one holding the bell:
                // the message lands on the pane you are actually looking at,
                // and `c` from there is the shortest path to whatever just
                // stopped. `step` closes a run exactly once, so this is one
                // line per run rather than one per poll.
                if status::is_known(&kind) {
                    let who = cli::display_name(p, &sessions);
                    self.say(match a {
                        Alert::Blocked => format!("{who} needs you · c"),
                        Alert::Done => format!("{who} finished · c"),
                    });
                }
            }
            agents.push(AgentRow {
                space: sessions.iter().find(|s| s.name == p.session).map_or_else(|| p.session.clone(), |s| s.label.clone()),
                tab: agent_tab(p),
                task: task_label(p, &kind, &agent_tab(p)),
                kind,
                status: st,
                pane: p.clone(),
            });
        }
        self.watch.retain(|k, _| panes.iter().any(|p| &p.pane_id == k));
        self.seen.retain(|k, _| panes.iter().any(|p| &p.pane_id == k));

        let mine = self.my_window.clone();
        self.spaces = sessions
            .iter()
            .map(|s| {
                // The space's tabs in tmux's own order, taken off the pane
                // roster rather than `session_windows`, so the count and the
                // position of the tab you are in come from the same list.
                let tabs = uniq_windows(&panes, &s.name);
                SpaceRow {
                    agg: agents.iter().filter(|a| a.pane.session == s.name).map(|a| a.status).max_by_key(|st| st.rank()),
                    waiting: agents.iter().any(|a| a.pane.session == s.name && a.waiting()),
                    name: s.name.clone(),
                    label: s.label.clone(),
                    branch: status::git_branch(&s.path).unwrap_or_default(),
                    here: tabs.iter().position(|w| *w == mine),
                    tabs: tabs.len(),
                }
            })
            .collect();
        self.agents = agents;
        if self.rows() > 0 && self.sel >= self.rows() {
            self.sel = self.rows() - 1;
        }
        self.tree = self.build_tree();
        self.flag_tabs(&panes);
    }

    /// Put a mark on every tab holding an agent that is waiting on you, and
    /// take it off the tabs that are not.
    ///
    /// The sidebar is one pane of one tab, and the whole point of a swarm is
    /// that you are looking at something else — so the news has to reach the
    /// one thing that is on screen no matter which tab you are in. That is the
    /// strip along the top: a `✓` in front of a tab name says that tab has an
    /// agent that finished while you were away, a `●` that one is stopped
    /// waiting on an answer, and either way the tab you have to click is
    /// wearing the reason you have to click it.
    fn flag_tabs(&mut self, panes: &[Pane]) {
        let mut want: HashMap<String, Option<Status>> = HashMap::new();
        for p in panes.iter() {
            want.entry(p.window_id.clone()).or_insert(None);
        }
        // A tab holding several rolls up the way a space row does, by rank, so
        // a tab with a stuck agent and a finished one asks for the stuck one.
        for a in self.agents.iter().filter(|a| a.waiting()) {
            let top = want.entry(a.pane.window_id.clone()).or_insert(None);
            if top.map_or(0, Status::rank) < a.status.rank() {
                *top = Some(a.status);
            }
        }
        for (win, mark) in want.into_iter().map(|(w, st)| (w, tab_mark(st))) {
            if self.flagged.get(&win).map(String::as_str) == Some(mark) {
                continue;
            }
            if mark.is_empty() {
                tmux::unset_window_opt(&win, "@flokr_ready");
            } else {
                tmux::set_window_opt(&win, "@flokr_ready", mark);
            }
            self.flagged.insert(win, mark.to_string());
        }
        self.flagged.retain(|k, _| panes.iter().any(|p| &p.window_id == k));
    }

    /// The `✓2 ●1 ▸` badge over the agents list: how many agents have stopped
    /// and are waiting on a person, finished in one hue and blocked in the
    /// other, and a chevron saying the count is a button. Returns the spans
    /// and the columns they take, so a click can aim at what the draw painted.
    fn ready_badge(&self) -> Option<(Vec<Span<'static>>, usize)> {
        let p = &self.pal;
        let mut done = 0usize;
        let mut blocked = 0usize;
        for a in self.agents.iter().filter(|a| a.waiting()) {
            if a.status == Status::Blocked { blocked += 1 } else { done += 1 }
        }
        if done + blocked == 0 {
            return None;
        }
        let mut spans: Vec<Span<'static>> = vec![];
        let mut used = 0;
        for (n, glyph, hue) in [(blocked, icons::LED, p.blocked), (done, icons::DONE, p.done)] {
            if n == 0 {
                continue;
            }
            let s = format!("{glyph}{n} ");
            used += s.chars().count();
            spans.push(Span::styled(s, Style::default().fg(hue).add_modifier(Modifier::BOLD)));
        }
        spans.push(Span::styled(icons::READY, Style::default().fg(p.accent)));
        Some((spans, used + 1))
    }

    /// Go to the next agent waiting on you, cycling in list order.
    ///
    /// This is what the badge and every cue in the pane are for: the sidebar
    /// already knows which panes stopped while you were somewhere else, so
    /// finding them should never be your job. Press it again for the one after
    /// it; once the last one is claimed there is nothing left to say so.
    fn claim(&mut self) {
        let n = self.agents.len();
        let from = self.sel.checked_sub(self.spaces.len()).map_or(0, |i| i + 1);
        match (0..n).map(|k| (from + k) % n).find(|&i| self.agents[i].waiting()) {
            Some(i) => {
                self.sel = self.spaces.len() + i;
                self.go();
            }
            None => self.say("nothing waiting"),
        }
    }

    /// Is this the sidebar that rings?
    ///
    /// Every window on the server carries its own sidebar and every sidebar
    /// polls every pane on the server, so an unguarded notify fires once per
    /// open tab — five tabs, five dings, one agent. The bell belongs to the
    /// oldest live sidebar, which each of them works out from the roster it
    /// already has: no lock to take, no handover to arrange, and no tick where
    /// two of them believe they are it. Close that tab and the next sidebar
    /// along is holding the bell on its very next poll.
    fn leads(&self, panes: &[Pane]) -> bool {
        bell_holder(panes) == Some(tmux::pane_num(&self.me))
    }

    /// Advance one pane's alert state by a poll. See [`Watch::step`].
    fn settle(&mut self, pane: &str, raw: Status) -> Option<Status> {
        self.watch.entry(pane.to_string()).or_default().step(raw)
    }

    /// Hand one confirmed ending to the notifier, if it is ours to hand over.
    fn ring(&self, p: &Pane, a: Alert, kind: &str, sessions: &[tmux::Session], lead: bool) {
        // Only for a harness flokr can actually read. `status::kind` names any
        // foreign command so the tree can show it, but the working test for one
        // of those is "the screen changed lately" — so vim holding still for
        // three seconds reads exactly like an agent finishing, and a pane that
        // was never really working has nothing to announce.
        if !status::is_known(kind) {
            return;
        }
        if !lead {
            return;
        }
        // Someone already said this, in a tab that has since closed or in the
        // sidebar that held the bell a moment ago. One run, one ring.
        if !p.alert.is_empty() {
            return;
        }
        tmux::set_pane_opt(&p.pane_id, "@flokr_alert", a.tag());
        if let Some(n) = &self.notifier {
            n.send(a, &cli::display_name(p, sessions));
        }
    }

    /// The agents tree, minimal: one line per agent, and a header only where it
    /// says something. A space header appears when more than one space has
    /// agents in it; a tab header only when a tab holds more than one, since a
    /// header over a single agent is just the agent's own line written twice.
    fn build_tree(&self) -> Vec<Node> {
        let spaces: Vec<&String> = uniq(self.agents.iter().map(|a| &a.space));
        let show_space = spaces.len() > 1;
        let mut out: Vec<Node> = vec![];
        let (mut space, mut tab) = (String::new(), String::new());
        for (i, a) in self.agents.iter().enumerate() {
            if show_space && a.space != space {
                out.push(Node::Group { label: a.space.clone(), here: a.pane.session == self.my_session });
                space = a.space.clone();
                tab = String::new();
            }
            let crowded = self.agents.iter().filter(|b| b.pane.window_id == a.pane.window_id).count() > 1;
            if crowded && a.tab != tab {
                out.push(Node::Tab { label: a.tab.clone(), here: a.pane.window_id == self.my_window });
                tab = a.tab.clone();
            }
            let indent = show_space as usize + crowded as usize;
            out.push(Node::Agent { row: i, indent });
            // Every agent carries both tags, header or no header. A header
            // groups a run of agents; the tags say where this one is, on its
            // own row, and that is worth a repeated word — an agent you can
            // see has to name its space and its tab without you scrolling up
            // to a header to find out which run it fell under.
            out.push(Node::Tag { row: i, indent, space: true, last: false });
            out.push(Node::Tag { row: i, indent, space: false, last: true });
        }
        out
    }

    /// Which drawn line an agent sits on, for scrolling and selection.
    fn agent_line(&self, i: usize) -> usize {
        self.tree.iter().position(|n| matches!(n, Node::Agent { row, .. } if *row == i)).unwrap_or(0)
    }

    /// The first and last drawn line an agent owns: its own row, plus the tag
    /// rows hung under it. Scrolling keeps the whole block on screen — a row
    /// whose tags fell off the bottom edge has stopped saying where it runs.
    fn agent_block(&self, i: usize) -> (usize, usize) {
        let top = self.agent_line(i);
        let mut bot = top;
        while matches!(self.tree.get(bot + 1), Some(Node::Tag { row, .. }) if *row == i) {
            bot += 1;
        }
        (top, bot)
    }

    /// A tab whose only pane is the sidebar is useless: close it, or give it a shell.
    fn self_heal(&mut self, sessions: &[tmux::Session], panes: &[Pane]) {
        if self.my_window.is_empty() { return; }
        let others = panes.iter().filter(|p| p.window_id == self.my_window && !p.sidebar).count();
        // A freshly spawned pane can see a half-built window; act only when it stays empty.
        if others > 0 { self.lonely = 0; return; }
        self.lonely += 1;
        if self.lonely < 3 { return; }
        self.lonely = 0;
        let windows = sessions.iter().find(|s| s.name == self.my_session).map(|s| s.windows).unwrap_or(1);
        if windows > 1 {
            let _ = tmux::run(&["kill-window", "-t", &self.my_window]);
        } else {
            let path = sessions.iter().find(|s| s.name == self.my_session).map(|s| s.path.clone()).unwrap_or_default();
            let mut args = vec!["split-window", "-h", "-t", self.me.as_str()];
            if !path.is_empty() { args.extend(["-c", path.as_str()]); }
            let _ = tmux::run(&args);
            let _ = tmux::run(&["resize-pane", "-t", &self.me, "-x", &self.width().to_string()]);
        }
    }

    fn width(&self) -> u16 {
        if self.collapsed { COLLAPSED_W } else { self.cfg.sidebar_width }
    }

    fn say(&mut self, s: impl Into<String>) {
        self.msg = Some((s.into(), Instant::now()));
    }

    fn sel_space(&self) -> Option<&SpaceRow> {
        self.spaces.get(self.sel)
    }

    fn sel_agent(&self) -> Option<&AgentRow> {
        self.sel.checked_sub(self.spaces.len()).and_then(|i| self.agents.get(i))
    }

    /// Where a new agent or tab should go for the current selection.
    fn target_pane(&self) -> Option<String> {
        if let Some(a) = self.sel_agent() {
            return Some(a.pane.pane_id.clone());
        }
        let s = self.sel_space()?;
        self.agents
            .iter()
            .filter(|a| a.pane.session == s.name)
            .max_by_key(|a| (a.pane.window_active, a.pane.pane_active))
            .map(|a| a.pane.pane_id.clone())
            .or_else(|| Some(self.me.clone()))
    }

    fn go(&mut self) {
        if let Some(a) = self.sel_agent() {
            let (s, w, p) = (a.pane.session.clone(), a.pane.window_id.clone(), a.pane.pane_id.clone());
            if s != self.my_session {
                let _ = tmux::run(&["switch-client", "-t", &format!("{s}:")]);
            }
            let _ = tmux::run(&["select-window", "-t", &w]);
            let _ = tmux::run(&["select-pane", "-t", &p]);
        } else if let Some(s) = self.sel_space() {
            let name = s.name.clone();
            if name == self.my_session {
                let _ = tmux::run(&["last-pane", "-t", &self.my_window]);
            } else {
                let _ = tmux::run(&["switch-client", "-t", &format!("{name}:")]);
            }
        }
    }

    fn set_collapsed(&mut self, on: bool) {
        self.collapsed = on;
        tmux::set_pane_opt(&self.me, "@flokr_collapsed", if on { "1" } else { "0" });
        self.tell_bar();
        let _ = tmux::run(&["resize-pane", "-t", &self.me, "-x", &self.width().to_string()]);
        self.last_resize = Instant::now();
    }

    /// Tell the top bar how wide this sidebar is, and which way its toggle
    /// points. The bar draws the sidebar's header in the column it leaves over
    /// this pane, so it has to know when the pane under that column shrank to a
    /// strip — otherwise the header hangs over the main pane and the divider
    /// that runs down from the bar stops meeting the pane edge. A window
    /// option, not a pane one: the bar is drawn against whichever pane is
    /// active, which is usually not this one.
    fn tell_bar(&self) {
        if !self.my_window.is_empty() {
            tmux::set_window_opt(&self.my_window, "@flokr_shut", if self.collapsed { "1" } else { "0" });
        }
    }


    /// Start an agent right away: default type, name derived from the directory.
    /// Close whatever is selected. No confirmation: a space is a tmux session
    /// and an agent is a pane, both cheap to open again.
    fn kill_selected(&mut self) {
        let r = match (self.sel_agent(), self.sel_space()) {
            (Some(a), _) => tmux::run(&["kill-pane", "-t", &a.pane.pane_id]).map(|_| "closed"),
            (None, Some(s)) => tmux::run(&["kill-session", "-t", &format!("{}:", s.name)]).map(|_| "closed"),
            _ => Ok(""),
        };
        match r {
            Ok(m) if !m.is_empty() => self.say(m),
            Err(e) => self.say(format!("error: {e}")),
            _ => {}
        }
        self.refresh();
    }

    fn new_agent(&mut self, tab: bool) {
        let target = self.target_pane();
        match cli::agent_new(&self.cfg, None, None, target.as_deref(), None, tab) {
            Ok(id) => {
                let _ = tmux::run(&["select-pane", "-t", &id]);
                self.say("agent started");
            }
            Err(e) => self.say(format!("error: {e}")),
        }
        self.refresh();
    }

    /// Open the bottom bar for `what`.
    ///
    /// The sidebar is 26 columns wide, which was never enough room to type a
    /// name and a path into; the bar is a tmux popup across the full width of
    /// the client, so every prompt is the same size no matter who opened it.
    fn ask(&mut self, what: &str) {
        let cmd = format!("{} _ask {what}", cli::exe_quoted());
        let _ = tmux::run(&[
            "display-popup", "-B", "-w", "100%", "-h", "3", "-x", "0", "-y", "#{client_height}", "-E", &cmd,
        ]);
        // The popup blocks until it closes, so by here the space or agent it
        // made already exists and the next frame should show it.
        self.refresh();
    }

    /// Name the tab this sidebar lives in, pre-filled with its current name.
    fn ask_tab_name(&mut self) {
        self.ask("rename");
    }

    fn ask_agent(&mut self, tab: bool) {
        self.ask(if tab { "agent-tab" } else { "agent" });
    }

    fn new_tab(&mut self) {
        let t = self.target_pane();
        match cli::tab_new(&self.cfg, t.as_deref(), None, None) {
            Ok(_) => self.say("new tab"),
            Err(e) => self.say(format!("error: {e}")),
        }
        self.refresh();
    }

    /// Pick a space: the ones open, then the projects that aren't yet.
    ///
    /// The same popup `jump` uses, and the same shape as closing one — a row,
    /// then a key. Creating used to mean naming a space and typing its path
    /// into the bar before anything happened, which is the one gesture here
    /// that asked you to know something first.
    fn pick_space(&mut self) {
        let _ = cli::pick_popup(&self.cfg, "space", self.target_pane().as_deref());
        self.refresh();
    }

    fn act(&mut self, a: Act) {
        self.overlay = Overlay::None;
        match a {
            Act::Agent { tab } => self.new_agent(tab),
            Act::Tab => self.new_tab(),
            Act::Space => self.pick_space(),
            Act::Rename => self.ask_tab_name(),
            Act::Dagr => match cli::dagr_open(&self.my_window) {
                Ok(_) => self.say("dagr"),
                Err(e) => self.say(format!("error: {e}")),
            },
            Act::Settings => {
                let editor = std::env::var("VISUAL").or_else(|_| std::env::var("EDITOR")).unwrap_or_else(|_| "vi".into());
                let cmd = format!("{editor} {}", config::path().display());
                match tmux::run(&["split-window", "-h", "-t", &self.my_window, &cmd]) {
                    Ok(_) => self.say("editing config.toml"),
                    Err(e) => self.say(format!("error: {e}")),
                }
            }
            Act::Keys => self.overlay = Overlay::Keys,
            Act::Reload => {
                let conf = tmux::conf_path();
                let _ = tmux::run(&["source-file", &conf.to_string_lossy()]);
                match config::load() {
                    Ok(c) => {
                        self.pal = Palette::new(&c.theme);
                        self.cfg = c;
                        self.say("config reloaded");
                    }
                    Err(e) => self.say(format!("error: {e}")),
                }
            }
            Act::Detach => { let _ = tmux::run(&["detach-client"]); }
        }
        self.refresh();
    }

    fn open(&mut self, o: Overlay) {
        self.overlay = o;
        self.over_sel = 0;
    }

    fn key(&mut self, code: KeyCode, mods: KeyModifiers) -> bool {
        if self.overlay != Overlay::None {
            let items = self.overlay.items();
            match code {
                KeyCode::Esc | KeyCode::Char('q') => self.overlay = Overlay::None,
                _ if items.is_empty() => self.overlay = Overlay::None,
                KeyCode::Char('j') | KeyCode::Down => self.over_sel = (self.over_sel + 1) % items.len(),
                KeyCode::Char('k') | KeyCode::Up => self.over_sel = (self.over_sel + items.len() - 1) % items.len(),
                KeyCode::Enter => { let a = items[self.over_sel].1; self.act(a); }
                KeyCode::Char('c') if mods.contains(KeyModifiers::CONTROL) => return false,
                _ => {}
            }
            return true;
        }
        if self.collapsed {
            match code {
                KeyCode::Char('>') | KeyCode::Char('.') | KeyCode::Enter | KeyCode::Right | KeyCode::Char('l') => self.set_collapsed(false),
                KeyCode::Char('c') if mods.contains(KeyModifiers::CONTROL) => return false,
                _ => {}
            }
            return true;
        }
        match code {
            KeyCode::Char('j') | KeyCode::Down => self.sel = (self.sel + 1).min(self.rows().saturating_sub(1)),
            KeyCode::Char('k') | KeyCode::Up => self.sel = self.sel.saturating_sub(1),
            KeyCode::Char('g') | KeyCode::Home => self.sel = 0,
            KeyCode::Char('G') | KeyCode::End => self.sel = self.rows().saturating_sub(1),
            KeyCode::Enter => self.go(),
            KeyCode::Tab | KeyCode::Right | KeyCode::Esc => { let _ = tmux::run(&["last-pane", "-t", &self.my_window]); }
            KeyCode::Char('<') | KeyCode::Char(',') | KeyCode::Left | KeyCode::Char('h') => self.set_collapsed(true),
            KeyCode::Char('n') => self.new_agent(false),
            KeyCode::Char('N') => self.new_agent(true),
            KeyCode::Char('a') => self.ask_agent(false),
            KeyCode::Char('A') => self.ask_agent(true),
            KeyCode::Char('s') => self.pick_space(),
            KeyCode::Char('S') => self.ask("space"),
            KeyCode::Char('t') => self.new_tab(),
            KeyCode::Char('T') => self.ask_tab_name(),
            KeyCode::Char('R') => self.ask_tab_name(),
            KeyCode::Char('d') => match cli::dagr_open(&self.my_window) {
                Ok(_) => self.say("dagr"),
                Err(e) => self.say(format!("error: {e}")),
            },
            KeyCode::Char('x') => self.kill_selected(),
            KeyCode::Char('r') => self.refresh(),
            KeyCode::Char('?') => self.open(Overlay::Keys),
            KeyCode::Char('m') => self.open(Overlay::Menu),
            KeyCode::Char('+') => self.open(Overlay::New),
            KeyCode::Char('q') => { let _ = tmux::run(&["detach-client"]); }
            KeyCode::Char('c') if mods.contains(KeyModifiers::CONTROL) => return false,
            // After the ctrl+c arm on purpose: a guard here would be a second
            // place to keep the quit key in step with.
            KeyCode::Char('c') => self.claim(),
            _ => {}
        }
        true
    }

    /// Vertical geometry, as one Layout so draw and click cannot disagree.
    ///
    /// The rule sits near the middle of the pane, so the split reads as a
    /// balanced split whether there is one space or ten rather than riding up
    /// against a short list. A longer list of spaces pushes it down as far as
    /// two thirds, which still leaves the agents somewhere to go.
    fn geom(area: Rect, spaces: usize, cpu: u16) -> Areas {
        let want = SPACE_TOP + (spaces as u16 * 2);
        // The footer sits below the spaces, so the rule lands one row past
        // this; back the row off to put the rule itself on the midpoint.
        let middle = (area.height / 2).saturating_sub(1);
        // max() keeps the range valid — and the clamp from panicking — when the
        // pane is too short to give the section even a row of its own.
        let ceiling = (area.height * 2 / 3).max(SECTION_TOP);
        let top = want.max(middle).clamp(SECTION_TOP, ceiling);
        // The graph asks for its rows plus a rule and a header, and it is the
        // first thing to go: the tree is the sidebar's job and the graph is
        // what it does with the room left over, so a short pane hands every row
        // back rather than listing two agents under a picture of the CPU.
        let block = if cpu == 0 { 0 } else { cpu + CPU_TOP };
        let fixed = top + 3; // the footer, the rule, and the message line
        let block = if area.height >= fixed + block + TREE_MIN { block } else { 0 };
        let [spaces, footer, rule, agents, cpu, bottom] = Layout::vertical([
            Constraint::Length(top),
            Constraint::Length(1),     // new / menu
            Constraint::Length(1),     // the rule between the sections
            Constraint::Fill(1),       // "agents" + the tree
            Constraint::Length(block), // the CPU graph, rule and header included
            Constraint::Length(1),     // a message
        ])
        .areas(area);
        Areas { spaces, footer, rule, agents, cpu, bottom }
    }

    /// Rows of braille the graph would like. Zero when it is switched off, and
    /// zero on a platform that told flokr nothing — an empty box under a `cpu`
    /// header says less than the tree that would otherwise have the rows.
    fn cpu_rows(&self) -> u16 {
        if !self.cfg.cpu || self.cpu.cores() == 0 {
            return 0;
        }
        // Four dots to a row: one row is a sparkline and eight is a pane of its
        // own. Past that the tree is paying for a graph nobody asked to read.
        self.cfg.cpu_height.clamp(1, 8)
    }

    fn click(&mut self, col: u16, row: u16, w: u16, h: u16) {
        if self.collapsed {
            self.set_collapsed(false);
            return;
        }
        let a = App::geom(Rect { x: 0, y: 0, width: w, height: h }, self.spaces.len(), self.cpu_rows());
        // A popup swallows the click: run the item under it, or dismiss. The
        // box comes from `overlay_rect`, the same one that drew it, so the row
        // hit is the row on screen and a click beside the box is a dismissal
        // rather than a stray hit on whatever shares its line.
        if self.overlay != Overlay::None {
            let items = self.overlay.items();
            let r = self.overlay_rect(Rect { x: 0, y: 0, width: w, height: h }, a.footer.y);
            let inside = col >= r.x && col < r.x + r.width;
            let i = row
                .checked_sub(r.y + 1)
                .map(usize::from)
                .filter(|i| inside && *i < items.len());
            match i {
                Some(i) => { let act = items[i].1; self.act(act); }
                None => self.overlay = Overlay::None,
            }
            return;
        }

        if row == a.footer.y {
            if col < 5 {
                self.open(Overlay::New);
            } else if col + 6 >= w {
                self.open(Overlay::Menu);
            }
        } else if let Some(i) = body_index(a.spaces, row, SPACE_TOP) {
            // Space rows are two lines tall; agent rows are one.
            let i = i / 2 + self.space_scroll;
            if i < self.spaces.len() {
                self.sel = i;
                self.go();
            }
        } else if row == a.agents.y {
            // The badge is a button. Clicking it lands on the first agent
            // waiting on you; clicking again steps to the next one, which is
            // how a tray of three gets cleared without touching the keyboard.
            if let Some((_, used)) = self.ready_badge() {
                if col as usize + used + 1 >= w as usize {
                    self.claim();
                }
            }
        } else if let Some(i) = body_index(a.agents, row, SECTION_TOP) {
            // The tree draws one line per node; only agent lines answer a click.
            // The tag lines answer for their agent: they are the same row as
            // far as anyone clicking one is concerned.
            match self.tree.get(i + self.agent_scroll) {
                Some(Node::Agent { row, .. }) | Some(Node::Tag { row, .. }) => {
                    self.sel = self.spaces.len() + row;
                    self.go();
                }
                _ => {}
            }
        }
    }

    fn draw(&mut self, f: &mut Frame) {
        let area = f.area();
        let w = area.width as usize;
        let bold = Modifier::BOLD;

        if self.collapsed {
            self.draw_collapsed(f, area);
            return;
        }

        let p = &self.pal;
        // Bold, not dimmed: a section label is structure, so it carries the
        // terminal's full-strength foreground and lets weight do the hierarchy.
        // Dim stays for the genuinely secondary — hints, branches, the footer.
        let head = Style::default().fg(p.text).add_modifier(bold);
        let dim = Style::default().fg(p.dim);
        let rule = Style::default().fg(p.line);
        let fit = |s: &str, max: usize| -> String {
            let n = s.chars().count();
            if n <= max { s.to_string() } else { s.chars().take(max.saturating_sub(1)).chain(std::iter::once('…')).collect() }
        };
        // left text, right text, padded apart to the full width
        let split = move |l: &str, r: &str, ls: Style, rs: Style| -> Line<'static> {
            let gap = w.saturating_sub(l.chars().count() + r.chars().count());
            Line::from(vec![
                Span::styled(l.to_string(), ls),
                Span::raw(" ".repeat(gap)),
                Span::styled(r.to_string(), rs),
            ])
        };

        let a = App::geom(area, self.spaces.len(), self.cpu_rows());
        let base = p.base();
        // One wall clock per frame, so every glyph on screen is on the same beat.
        let ms = self.cfg.animate.then(icons::now_ms);
        let paint = |f: &mut Frame, rect: Rect, lines: Vec<Line<'static>>| {
            f.render_widget(Paragraph::new(lines).style(base), rect);
        };

        // ── spaces ──────────────────────────────────────────────────
        let body = Areas::body(a.spaces, SPACE_TOP);
        let rows = body.height as usize / 2;
        self.space_scroll = scroll_to(self.space_scroll, self.sel.min(self.spaces.len().saturating_sub(1)), rows);
        // No header line: the bar above the pane carries it, so the first
        // space sits on the first row of the sidebar rather than two rows down
        // from a band of empty bar.
        let mut out: Vec<Line> = vec![];
        for (i, s) in self.spaces.iter().enumerate().skip(self.space_scroll).take(rows) {
            let on = i == self.sel;
            let name = Style::default().fg(if on { p.accent } else { p.text }).add_modifier(bold);
            out.push(Line::from(vec![
                // Selected, waiting, or neither: one column, and "you are
                // here" always wins over "come here".
                Span::styled(
                    if on { "▌" } else if s.waiting { icons::READY } else { " " },
                    Style::default().fg(if on { p.accent } else { pulse(p.of(s.agg), p.dim, ms) }),
                ),
                Span::styled(Palette::glyph(s.agg, ms), Style::default().fg(p.of(s.agg))),
                Span::raw(" "),
                Span::styled(fit(&s.label, w.saturating_sub(4)), name),
            ]));
            // Under the name: one square per tab open in the space, the tab
            // you are sitting in filled, then the branch. It is the same
            // square the agents tree hangs off a tab tag, so the counter needs
            // no legend — and a glance at the space says how much is open
            // inside it without any of the tabs having to be listed.
            let (marks, more) = tab_marks(s.tabs, s.here, TAB_MARKS_MAX.min(w.saturating_sub(4)));
            let mut sub = vec![
                Span::styled(if on { "▌" } else { " " }, Style::default().fg(p.accent)),
                Span::raw("  "),
            ];
            let mut used = 3;
            for filled in &marks {
                used += 1;
                sub.push(Span::styled(
                    if *filled { icons::TAB_HERE } else { icons::TAB_MARK },
                    Style::default()
                        .fg(if *filled { p.accent } else { p.tab_tag })
                        .add_modifier(if *filled { bold } else { Modifier::DIM }),
                ));
            }
            if more > 0 {
                let rest = format!("+{more}");
                used += rest.chars().count();
                sub.push(Span::styled(rest, dim));
            }
            if !s.branch.is_empty() {
                used += 1;
                sub.push(Span::raw(" "));
                sub.push(Span::styled(fit(&s.branch, w.saturating_sub(used)), dim));
            }
            out.push(Line::from(sub));
        }
        paint(f, a.spaces, out);
        self.scrollbar(f, body, self.spaces.len(), self.space_scroll, rows);

        paint(f, a.footer, vec![split(" new", "menu ", dim, dim)]);
        paint(f, a.rule, vec![Line::from(Span::styled("─".repeat(w), rule))]);

        // ── agents: the space → tab → agent tree ────────────────────
        let body = Areas::body(a.agents, SECTION_TOP);
        let rows = body.height as usize;
        let a_sel = self.sel.checked_sub(self.spaces.len());
        // Pull the tail of the selected block into view first, then its head,
        // so the agent's own row wins if the block is taller than the section.
        let (top, bot) = a_sel.map(|i| self.agent_block(i)).unwrap_or((0, 0));
        self.agent_scroll = scroll_to(scroll_to(self.agent_scroll, bot, rows), top, rows);
        let icon = Style::default().fg(p.icon);
        // The header doubles as the tray: a count of what has stopped and is
        // waiting on you, on the one line of the section that is always on
        // screen however far the list below it has scrolled.
        let header = match self.ready_badge() {
            Some((badge, used)) => {
                let mut spans = vec![
                    Span::styled(" agents", head),
                    Span::raw(" ".repeat(w.saturating_sub(7 + used + 1))),
                ];
                spans.extend(badge);
                spans.push(Span::raw(" "));
                Line::from(spans)
            }
            None => Line::from(Span::styled(" agents", head)),
        };
        let mut out: Vec<Line> = vec![header, Line::raw("")];
        for node in self.tree.iter().skip(self.agent_scroll).take(rows) {
            out.push(match node {
                Node::Group { label, here } => Line::from(vec![
                    Span::raw(" "),
                    Span::styled(
                        fit(label, w.saturating_sub(1)),
                        Style::default().fg(if *here { p.text } else { p.dim }).add_modifier(bold),
                    ),
                ]),
                Node::Tab { label, here } => Line::from(vec![
                    Span::raw("  "),
                    Span::styled(
                        fit(label, w.saturating_sub(2)),
                        Style::default().fg(if *here { p.text } else { p.dim }),
                    ),
                ]),
                // `▌ logo state task`. The logo names the harness in one faded
                // white and the state glyph owns the four status hues; where
                // the agent runs is on the `Tag` lines under it.
                Node::Agent { row, indent } => {
                    let ag = &self.agents[*row];
                    let on = a_sel == Some(*row);
                    let logo = icons::logo(&ag.kind, self.icons);
                    let pad = " ".repeat(1 + indent);
                    let mut used = 1 + pad.chars().count();
                    let mut spans = vec![
                        // The one moving thing in the pane that no agent is
                        // moving: a row that stopped while you were elsewhere
                        // breathes a chevron at you until you go and look.
                        Span::styled(
                            if on { "▌" } else if ag.waiting() { icons::READY } else { " " },
                            Style::default().fg(if on {
                                p.accent
                            } else {
                                pulse(p.of(Some(ag.status)), p.dim, ms)
                            }),
                        ),
                        Span::raw(pad),
                    ];
                    if !logo.is_empty() {
                        used += 2;
                        spans.push(Span::styled(logo, icon));
                        spans.push(Span::raw(" "));
                    }
                    used += 2;
                    spans.push(Span::styled(
                        Palette::glyph(Some(ag.status), ms),
                        Style::default().fg(p.of(Some(ag.status))),
                    ));
                    spans.push(Span::raw(" "));
                    spans.push(Span::styled(
                        fit(&ag.task, w.saturating_sub(used)),
                        Style::default()
                            // An idle agent recedes; anything wanting eyes does not.
                            .fg(if on { p.accent } else if ag.status == Status::Idle { p.dim } else { p.text }),
                    ));
                    Line::from(spans)
                }
                // The agent's space and its tab, stacked under it off the
                // same elbows `tree` hangs a directory's children from:
                // `├─▣ space` over `└─▫ tab`. They shared one line once and
                // the pair of names came out as two four-letter stubs — and
                // two stubs of the same word say nothing at all. A line each
                // gives both the full width; the elbow says the stack belongs
                // to the agent above it; and the hue says which of the two
                // you are reading without the marks having to be studied.
                Node::Tag { row, indent, space, last } => {
                    let ag = &self.agents[*row];
                    let on = a_sel == Some(*row);
                    let lead = 2 + indent;
                    let (mark, name, hue, here) = if *space {
                        (icons::SPACE_TAG, &ag.space, p.space_tag, ag.pane.session == self.my_session)
                    } else {
                        (icons::TAB_TAG, &ag.tab, p.tab_tag, ag.pane.window_id == self.my_window)
                    };
                    // Hue stays whatever the tag is, so the colour coding
                    // never turns into a second status signal. Weight carries
                    // the rest: the space or tab you are sitting in comes up
                    // bold, everywhere else recedes — the same way the group
                    // headers already tell you which one is under your feet.
                    let tag = Style::default()
                        .fg(hue)
                        .add_modifier(if here { bold } else { Modifier::DIM });
                    Line::from(vec![
                        // The selection bar runs the whole height of the
                        // agent, so a picked agent and its tags read as one
                        // block rather than a lit row over loose ones.
                        Span::styled(if on { "▌" } else { " " }, Style::default().fg(p.accent)),
                        Span::raw(" ".repeat(lead - 1)),
                        // The connector is structure, not content: dim, so the
                        // tag hues are the only colour coding on the line.
                        Span::styled(
                            if *last { icons::TREE_END } else { icons::TREE_MID },
                            Style::default().fg(p.dim),
                        ),
                        Span::styled(mark, tag),
                        Span::raw(" "),
                        Span::styled(fit(name, w.saturating_sub(lead + 4)), tag),
                    ])
                }
            });
        }
        paint(f, a.agents, out);
        self.scrollbar(f, body, self.tree.len(), self.agent_scroll, rows);

        // ── cpu: what the swarm is doing to the machine ─────────────
        self.draw_cpu(f, a.cpu);

        // ── bottom line: what just happened ─────────────────────────
        // Typing happens in the full-width bar now, so this row only ever
        // reports. The keys live behind `?`, and the « that used to share this
        // line now sits in the bar overhead, over the sidebar's own column.
        let bottom: Line = {
            let text = match &self.msg {
                Some((m, at)) if at.elapsed() < Duration::from_secs(4) => format!(" {m}"),
                _ => String::new(),
            };
            Line::from(Span::styled(fit(&text, w), dim))
        };
        paint(f, a.bottom, vec![bottom]);

        if self.overlay != Overlay::None {
            self.draw_overlay(f, area, a.footer.y);
        }
    }

    /// The CPU graph: a rule, a header carrying the one number, and the plot.
    ///
    /// The point of it is the same as the spinner's — something on screen that
    /// moves when the swarm is working — except this one says how much of the
    /// machine the swarm is actually using. Five agents all compiling look
    /// identical in the tree above and nothing like each other here.
    fn draw_cpu(&self, f: &mut Frame, rect: Rect) {
        let rows = rect.height.saturating_sub(CPU_TOP) as usize;
        let w = rect.width as usize;
        if rows == 0 || w == 0 {
            return;
        }
        let p = &self.pal;
        let load = self.cpu.load();
        let pct = format!("{:.0}% ", load * 100.0);
        let gap = w.saturating_sub(4 + pct.chars().count());
        let mut lines = vec![
            Line::from(Span::styled("─".repeat(w), Style::default().fg(p.line))),
            Line::from(vec![
                Span::styled(" cpu", Style::default().fg(p.text).add_modifier(Modifier::BOLD)),
                Span::raw(" ".repeat(gap)),
                // The number is the part you read from across the room, so it
                // carries the heat colour and the weight; the lines under it
                // are the part you read when the number surprises you.
                Span::styled(pct, Style::default().fg(p.heat(load)).add_modifier(Modifier::BOLD)),
            ]),
        ];
        // The plot keeps the one-column gutter every other row in the sidebar
        // has, so its floor lines up with the text rather than running under it.
        let plot_w = w.saturating_sub(1);
        lines.extend(
            graph::plot(&self.cpu.series(p.graph.len(), plot_w * 2), &p.graph, plot_w, rows)
                .into_iter()
                .map(|l| Line::from([vec![Span::raw(" ")], l.spans].concat())),
        );
        f.render_widget(Paragraph::new(lines).style(p.base()), rect);
    }

    /// A hairline on the right edge of a section that has more than it can show.
    /// Nothing is drawn when everything already fits.
    fn scrollbar(&self, f: &mut Frame, body: Rect, total: usize, offset: usize, shown: usize) {
        if total <= shown || body.height == 0 {
            return;
        }
        let mut state = ScrollbarState::new(total.saturating_sub(shown)).position(offset);
        f.render_stateful_widget(
            Scrollbar::new(ScrollbarOrientation::VerticalRight)
                .begin_symbol(None)
                .end_symbol(None)
                .track_symbol(None)
                .thumb_symbol("▏")
                .thumb_style(Style::default().fg(self.pal.dim)),
            body,
            &mut state,
        );
    }

    /// What the open popup lists: its items, or the keys reference when it has
    /// none of its own.
    fn overlay_labels(&self) -> Vec<String> {
        let items = self.overlay.items();
        if items.is_empty() {
            HELP.iter().map(|s| s.to_string()).collect()
        } else {
            items.iter().map(|(l, _)| l.to_string()).collect()
        }
    }

    /// Where the popup sits, as one rect so draw and click cannot disagree —
    /// the same discipline `geom` keeps for the sections. They each carried
    /// their own arithmetic before, and the click's was the keys reference's
    /// height whatever was actually open, so every four-item menu hit-tested
    /// eight rows above itself: picking `tab` dismissed the menu instead of
    /// adding a tab, and the menu looked like it had ignored the click.
    fn overlay_rect(&self, area: Rect, footer_y: u16) -> Rect {
        let labels = self.overlay_labels();
        let inner = labels.iter().map(|l| l.chars().count()).max().unwrap_or(4).max(8);
        let bw = (inner + 4).min(area.width as usize) as u16;
        let bh = (labels.len() + 2).min(area.height as usize) as u16;
        // above the new/menu row when it fits, otherwise pinned to the top
        let y = footer_y
            .saturating_sub(bh)
            .max(area.y)
            .min(area.y + area.height.saturating_sub(bh));
        Rect { x: area.x + area.width.saturating_sub(bw), y, width: bw, height: bh }
    }

    /// A bordered popup: the `new` and `menu` lists, or the keys reference.
    /// It sits just above the new/menu row it belongs to.
    fn draw_overlay(&self, f: &mut Frame, area: Rect, footer_y: u16) {
        let p = &self.pal;
        let items = self.overlay.items();
        let labels = self.overlay_labels();
        let rect = self.overlay_rect(area, footer_y);
        let bh = rect.height;

        let edge = Style::default().fg(p.edge);
        let inner_w = (rect.width as usize).saturating_sub(2);
        let mut lines = vec![Line::from(Span::styled(format!("┌{}┐", "─".repeat(inner_w)), edge))];
        for (i, l) in labels.iter().enumerate() {
            let on = !items.is_empty() && i == self.over_sel;
            let text = format!(" {l:<w$} ", w = inner_w.saturating_sub(2));
            let style = if on {
                Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD)
            } else {
                Style::default().fg(p.text)
            };
            lines.push(Line::from(vec![
                Span::styled("│", edge),
                Span::styled(text, style),
                Span::styled("│", edge),
            ]));
        }
        lines.push(Line::from(Span::styled(format!("└{}┘", "─".repeat(inner_w)), edge)));
        lines.truncate(bh as usize);
        f.render_widget(ratatui::widgets::Clear, rect);
        f.render_widget(Paragraph::new(lines).style(p.base()), rect);
    }

    /// Collapsed: the status dots, spaces over agents. The » that reopens it
    /// sits in the bar overhead, where the « that closed it was.
    fn draw_collapsed(&self, f: &mut Frame, area: Rect) {
        let p = &self.pal;
        let ms = self.cfg.animate.then(icons::now_ms);
        // Four columns wide, and the cue still fits in front of the dot: a
        // collapsed sidebar is the one most likely to be the only flokr left
        // on screen, so it is the last place the news should go missing.
        let dot = move |st: Option<Status>, waiting: bool| {
            Line::from(vec![
                Span::styled(
                    if waiting { icons::READY } else { " " },
                    Style::default().fg(pulse(p.of(st), p.dim, ms)),
                ),
                Span::styled(Palette::glyph(st, ms), Style::default().fg(p.of(st))),
            ])
        };
        let mut lines: Vec<Line> = self.spaces.iter().map(|s| dot(s.agg, s.waiting)).collect();
        lines.push(Line::raw(""));
        lines.extend(self.agents.iter().map(|a| dot(Some(a.status), a.waiting())));
        let h = area.height;
        // The graph has no room in four columns, but the fact behind it still
        // earns one: a single eighth-block at the foot of the strip, filling as
        // the machine does and in the same heat colour the open header carries.
        // It sits under the dots the way the graph sits under the tree.
        let meter = (self.cfg.cpu && self.cpu.cores() > 0 && h > 3).then(|| self.cpu.load());
        let body = h as usize - meter.is_some() as usize;
        f.render_widget(
            Paragraph::new(lines.into_iter().take(body).collect::<Vec<_>>()).style(p.base()),
            Rect { x: area.x, y: area.y, width: area.width, height: h },
        );
        if let Some(load) = meter {
            f.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::raw(" "),
                    Span::styled(graph::bar(load), Style::default().fg(p.heat(load))),
                ]))
                .style(p.base()),
                Rect { x: area.x, y: area.y + h - 1, width: area.width, height: 1 },
            );
        }
    }
}

const HELP: [&str; 31] = [
    " keys", "", " j/k   move", " enter go", " c     claim ready",
    " tab   main pane", " n     new agent",
    " N     agent in new tab", " a/A   agent, named", " t     new tab",
    " T/R   name this tab", " s     spaces",
    " S     space, named", " d     dagr", " +     new menu", " m     menu",
    " x     close", " <     collapse", " q     detach", "",
    " prefix ctrl+b then", " n/N/t/s/S same as above", " R     name this tab",
    " v/-   split shell",
    " x/X   kill pane/tab", " h/j/k/l panes", " 1-9   tabs",
    " f     jump to anything", " g     grab path/url",
    " B     prompt this tab", "",
];

/// The distinct values of an iterator, in the order they first appear.
fn uniq<'a, I: Iterator<Item = &'a String>>(it: I) -> Vec<&'a String> {
    let mut out: Vec<&String> = vec![];
    for x in it {
        if !out.contains(&x) {
            out.push(x);
        }
    }
    out
}

/// The windows of one space, in tmux's own order. Panes are the roster every
/// other count in the sidebar is taken from, so the tabs come off them too.
fn uniq_windows(panes: &[Pane], session: &str) -> Vec<String> {
    let mut ws: Vec<(u32, &str)> = panes
        .iter()
        .filter(|p| p.session == session)
        .map(|p| (p.window_index, p.window_id.as_str()))
        .collect();
    ws.sort_unstable();
    ws.dedup();
    ws.into_iter().map(|(_, id)| id.to_string()).collect()
}

/// The counter under a space row: one square per tab, `true` for the tab this
/// sidebar is drawing in. A space with more tabs than `cap` cells spends the
/// last two on a `+n` rather than quietly drawing a shorter count, and the tab
/// you are in is kept lit even when it sits past the cut — the counter's job is
/// to say how much is open and where you are in it, and a cut must not cost
/// either answer.
fn tab_marks(tabs: usize, here: Option<usize>, cap: usize) -> (Vec<bool>, usize) {
    if tabs <= cap {
        return ((0..tabs).map(|i| here == Some(i)).collect(), 0);
    }
    let shown = cap.saturating_sub(2);
    let mut marks: Vec<bool> = (0..shown).map(|i| here == Some(i)).collect();
    if here.is_some_and(|h| h >= shown) {
        if let Some(last) = marks.last_mut() {
            *last = true;
        }
    }
    (marks, tabs - shown)
}

/// What a tab wears for the agent waiting in it, or nothing at all.
fn tab_mark(st: Option<Status>) -> &'static str {
    match st {
        Some(Status::Blocked) => TAB_BLOCKED,
        Some(Status::Done) => TAB_DONE,
        _ => "",
    }
}

/// A cue that breathes: the hue at full strength for half a beat, faded to the
/// pane's own grey for the other half. It runs on the same wall clock as the
/// spinner, so every cue in every sidebar on the server beats together — five
/// tabs flashing out of step would read as five separate emergencies. With
/// `animate = false` there is no beat and the mark simply stays lit.
fn pulse(on: Color, off: Color, ms: Option<u128>) -> Color {
    match ms {
        Some(ms) if ms % PULSE_MS >= PULSE_MS / 2 => off,
        _ => on,
    }
}

/// Keep `sel` inside a window of `body` rows starting at `scroll`.
fn scroll_to(scroll: usize, sel: usize, body: usize) -> usize {
    if body == 0 {
        0
    } else if sel < scroll {
        sel
    } else if sel >= scroll + body {
        sel + 1 - body
    } else {
        scroll
    }
}

/// The tab an agent sits under: its tmux window name, which `automatic-rename
/// off` keeps as whatever the user called it.
fn agent_tab(p: &Pane) -> String {
    if !p.window_name.is_empty() {
        p.window_name.clone()
    } else {
        cli::basename(&p.path)
    }
}

/// Openers an agent echoes back that say nothing about the work.
const VAGUE: [&str; 12] = [
    "yes", "okay", "ok", "go ahead", "go on", "continue", "nice", "thank",
    "where we at", "are you still", "how's it going", "how is it going",
];

fn vague(s: &str) -> bool {
    let l = s.to_ascii_lowercase();
    VAGUE.iter().any(|v| l == *v || l.starts_with(&format!("{v} ")))
}

/// A claude-style session name: `three-or-more-lowercase-words`. More durable
/// than the prompt snippets an agent puts in its title while it works.
fn session_name(s: &str) -> bool {
    let parts: Vec<&str> = s.split('-').collect();
    parts.len() >= 3
        && parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()))
}

/// herdr-icon-agent-ui's task label: what this agent is on, in its own words.
/// A name flokr was given wins; otherwise the terminal title, which is where
/// every harness puts its session name or current prompt; otherwise the tab.
pub fn task_label(p: &Pane, kind: &str, tab: &str) -> String {
    if !p.name.is_empty() {
        return p.name.replace('-', " ");
    }
    let parts: Vec<&str> = p.title.split(" | ").collect();
    let cands: Vec<&str> = parts
        .iter()
        .map(|s| s.trim().trim_end_matches(['.', '\u{2026}', ' ']))
        .filter(|s| !s.is_empty() && !s.starts_with(['[', '~', '/', '<']))
        .filter(|s| s.chars().nth(1) != Some(':')) // a windows drive path
        // A shell that has set no title leaves the host or `user@host` there.
        // One word carrying a dot or an at-sign is an address, not a task.
        .filter(|s| s.contains(' ') || (!s.contains('.') && !s.contains('@')))
        .collect();
    if let Some(first) = cands.first().filter(|c| session_name(c)) {
        return capitalize(&first.replace('-', " "));
    }
    for text in cands.iter().rev() {
        if !vague(text) && !text.eq_ignore_ascii_case(tab) {
            return capitalize(&trim_politeness(text));
        }
    }
    // The tab header a line above already says this much; the harness name is
    // the one fact left, and it spells out what the logo can only gesture at.
    kind.to_string()
}

fn trim_politeness(s: &str) -> String {
    let l = s.to_ascii_lowercase();
    for lead in ["can you please ", "could you please ", "would you please ", "can you ", "could you ", "would you "] {
        if l.starts_with(lead) {
            return s[lead.len()..].to_string();
        }
    }
    s.to_string()
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

pub fn run(cfg: Config) -> Result<(), String> {
    let me = std::env::var("TMUX_PANE").map_err(|_| "flokr _sidebar must run inside the flokr tmux server")?;
    let collapsed = tmux::run(&["display-message", "-p", "-t", &me, "#{@flokr_collapsed}"])
        .map(|s| s.trim() == "1")
        .unwrap_or(false);
    let cfg_icons = cfg.icons.clone();
    let mut app = App {
        pal: Palette::new(&cfg.theme),
        cfg,
        me,
        my_window: String::new(),
        my_session: String::new(),
        spaces: vec![],
        agents: vec![],
        sel: 0,
        space_scroll: 0,
        agent_scroll: 0,
        watch: HashMap::new(),
        notifier: None,
        seen: HashMap::new(),
        msg: None,
        overlay: Overlay::None,
        over_sel: 0,
        collapsed,
        icons: icons::mode(&cfg_icons),
        tree: vec![],
        last_resize: Instant::now() - Duration::from_secs(5),
        lonely: 0,
        cpu: cpu::Meter::new(),
        flagged: HashMap::new(),
    };
    // One thread, started before the first poll, so the first agent to finish
    // does not pay for resolving a player and a sound file.
    if app.cfg.alerting() {
        app.notifier = Some(Notifier::start(&app.cfg));
    }
    // A first reading before the first frame: usage is the difference between
    // two of them, so this is the one that decides whether there is a graph at
    // all, and taking it here keeps the layout from jumping a beat later.
    app.cpu.tick();
    app.refresh();
    // Claim the configured width straight away, so a changed `sidebar_width`
    // lands on every tab as its sidebar comes back rather than at the next resize.
    let _ = tmux::run(&["resize-pane", "-t", &app.me, "-x", &app.width().to_string()]);
    // And say so overhead: a sidebar that comes back collapsed needs the bar to
    // draw the strip's header rather than the open one's.
    app.tell_bar();

    let mut term = ratatui::init();
    let _ = crossterm::execute!(std::io::stdout(), crossterm::event::EnableMouseCapture);
    let mut last = Instant::now();
    let mut last_save = Instant::now();
    let mut last_cpu = Instant::now();
    let result = loop {
        if let Err(e) = term.draw(|f| app.draw(f)) {
            break Err(e.to_string());
        }
        let poll = event::poll(Duration::from_millis(TICK_MS)).unwrap_or(false);
        if poll {
            match event::read() {
                Ok(Event::Key(k)) if k.kind != KeyEventKind::Release => {
                    if !app.key(k.code, k.modifiers) { break Ok(()); }
                }
                Ok(Event::Mouse(m)) => {
                    if let MouseEventKind::Down(MouseButton::Left) = m.kind {
                        let s = term.size().unwrap_or_default();
                        app.click(m.column, m.row, s.width, s.height);
                    }
                }
                Ok(Event::Resize(cols, _)) => {
                    if cols != app.width() && app.last_resize.elapsed() > Duration::from_secs(1) {
                        app.last_resize = Instant::now();
                        let _ = tmux::run(&["resize-pane", "-t", &app.me, "-x", &app.width().to_string()]);
                    }
                }
                _ => {}
            }
        }
        if last.elapsed() >= Duration::from_secs(1) {
            app.refresh();
            last = Instant::now();
        }
        // On its own beat, not the tmux poll's: the graph's x axis is this
        // interval, and a counter read costs microseconds where a refresh
        // shells out once per pane on the server.
        if app.cfg.cpu && last_cpu.elapsed() >= Duration::from_millis(CPU_MS) {
            app.cpu.tick();
            last_cpu = Instant::now();
        }
        // continuum's job: the roster on disk stays current while anyone is
        // attached, so a restart costs a `flokr snapshot restore`.
        if app.cfg.autosave && last_save.elapsed() >= Duration::from_secs(60) {
            crate::snapshot::autosave();
            last_save = Instant::now();
        }
    };
    let _ = crossterm::execute!(std::io::stdout(), crossterm::event::DisableMouseCapture);
    ratatui::restore();
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Feed a run of polls in and collect what each one confirmed.
    fn run(states: &[Status]) -> Vec<Option<Status>> {
        let mut w = Watch::default();
        states.iter().map(|s| w.step(*s)).collect()
    }

    fn rings(states: &[Status]) -> Vec<Status> {
        run(states).into_iter().flatten().filter(|s| *s != Status::Working).collect()
    }

    use Status::{Blocked, Idle, Working as W};

    /// An app with nothing in it but a machine to draw, for the render tests.
    fn app(cfg: Config, cpu: cpu::Meter) -> App {
        App {
            pal: Palette::new(&cfg.theme),
            cfg,
            me: String::new(),
            my_window: String::new(),
            my_session: String::new(),
            spaces: vec![],
            agents: vec![],
            sel: 0,
            space_scroll: 0,
            agent_scroll: 0,
            watch: HashMap::new(),
            notifier: None,
            seen: HashMap::new(),
            msg: None,
            overlay: Overlay::None,
            over_sel: 0,
            collapsed: false,
            icons: Mode::Text,
            tree: vec![],
            last_resize: Instant::now(),
            lonely: 0,
            cpu,
            flagged: HashMap::new(),
        }
    }

    /// What `draw_cpu` puts on screen, one string per row.
    fn drawn(app: &App, w: u16, h: u16) -> Vec<String> {
        let mut term = Terminal::new(ratatui::backend::TestBackend::new(w, h)).expect("a terminal");
        term.draw(|f| app.draw_cpu(f, f.area())).expect("a frame");
        let buf = term.backend().buffer().clone();
        (0..h)
            .map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>().trim_end().to_string())
            .collect()
    }

    #[test]
    fn the_graph_draws_its_rule_its_number_and_its_lines() {
        // A machine with two cores, one flat out and one asleep.
        let a = app(Config::default(), cpu::Meter::seeded(vec![vec![1.0; 40], vec![0.0; 40]]));
        let out = drawn(&a, 20, 6);
        assert_eq!(out[0], "─".repeat(20));
        // Half the machine busy, and the number against the right edge.
        assert_eq!(out[1], " cpu            50%");
        // Four graph rows: a ceiling, a floor, and nothing in between.
        assert!(out[2].starts_with(" ⠉"), "{:?}", out[2]);
        assert!(out[5].starts_with(" ⣀"), "{:?}", out[5]);
        assert_eq!(out[3], "");
        // Every graph row keeps the sidebar's one-column gutter.
        assert!(out[2..].iter().all(|r| r.is_empty() || r.starts_with(' ')));
    }

    #[test]
    fn a_machine_with_nothing_to_say_draws_nothing() {
        let a = app(Config::default(), cpu::Meter::new());
        assert_eq!(a.cpu_rows(), 0);
        // And with the rows it would have had, an empty box rather than a lie.
        assert!(drawn(&a, 20, 6)[2..].iter().all(String::is_empty));
    }

    #[test]
    fn the_graph_takes_its_rows_from_the_room_left_over() {
        // A full-height sidebar: the graph gets the rows it asked for plus its
        // rule and header, and the tree keeps the rest.
        let a = App::geom(Rect { x: 0, y: 0, width: 26, height: 40 }, 3, 4);
        assert_eq!(a.cpu.height, 4 + CPU_TOP);
        assert!(a.agents.height >= TREE_MIN);
        // Every row of the pane belongs to exactly one section.
        let tiled = a.spaces.height + a.footer.height + a.rule.height
            + a.agents.height + a.cpu.height + a.bottom.height;
        assert_eq!(tiled, 40);
        assert_eq!(a.cpu.y, a.agents.y + a.agents.height);
    }

    #[test]
    fn a_short_pane_gives_the_rows_back_to_the_tree() {
        // Too short to list two agents above a graph: no graph, and the tree
        // gets the rows rather than the picture.
        let short = App::geom(Rect { x: 0, y: 0, width: 26, height: 20 }, 3, 4);
        assert_eq!(short.cpu.height, 0);
        let tall = App::geom(Rect { x: 0, y: 0, width: 26, height: 20 }, 3, 0);
        assert_eq!(short.agents.height, tall.agents.height);
    }

    #[test]
    fn the_graph_switched_off_changes_nothing_above_it() {
        let on = App::geom(Rect { x: 0, y: 0, width: 26, height: 40 }, 2, 4);
        let off = App::geom(Rect { x: 0, y: 0, width: 26, height: 40 }, 2, 0);
        assert_eq!(off.cpu.height, 0);
        assert_eq!(on.spaces, off.spaces);
        // The rows the graph takes come out of the tree, and nowhere else.
        assert_eq!(on.agents.height + on.cpu.height, off.agents.height);
    }

    #[test]
    fn idle_alone_never_rings() {
        // A pane nobody has prompted. It can sit here all day.
        assert!(rings(&[Idle; 20]).is_empty());
    }

    #[test]
    fn a_glance_of_work_is_not_a_run() {
        // One poll of a spinner is a pane mid-redraw, not an agent working.
        assert!(rings(&[Idle, W, Idle, Idle, Idle, Idle]).is_empty());
    }

    #[test]
    fn a_pane_on_screen_still_rings() {
        // The regression this whole thing existed to have: tmux calls a pane
        // viewed whenever its session has a client and its window is active,
        // which for one window in one session is *always*. Gating the ring on
        // that meant the chime never fired for the setup almost everyone runs.
        let seen = decide(true, Some(Status::Idle), Status::Idle, false);
        assert_eq!(seen.ring, Some(Alert::Done));
        let away = decide(false, Some(Status::Idle), Status::Idle, false);
        assert_eq!(away.ring, Some(Alert::Done));
    }

    #[test]
    fn a_pane_on_screen_still_rings_when_blocked() {
        assert_eq!(decide(true, Some(Status::Blocked), Status::Blocked, false).ring, Some(Alert::Blocked));
    }

    #[test]
    fn only_the_badge_depends_on_where_you_are_looking() {
        // Looking at it: nothing to hold, so no mark and nothing drawn as done.
        let seen = decide(true, Some(Status::Idle), Status::Idle, false);
        assert!(!seen.set_done && !seen.held && seen.clear_done);
        // Elsewhere: hold it, and draw it, until you come back.
        let away = decide(false, Some(Status::Idle), Status::Idle, false);
        assert!(away.set_done && away.held);
    }

    #[test]
    fn a_held_mark_survives_quiet_polls_and_dies_on_arrival() {
        // Idle, marked, nobody looking: keep drawing it as done, silently.
        let quiet = decide(false, None, Status::Idle, true);
        assert_eq!(quiet, Outcome { held: true, ..Outcome::default() });
        // You walked in. The mark has said its piece.
        let arrived = decide(true, None, Status::Idle, true);
        assert!(arrived.clear_done && arrived.clear_alert && !arrived.held);
    }

    #[test]
    fn a_new_run_of_work_never_rings_and_clears_the_last_one() {
        let out = decide(false, Some(Status::Working), Status::Working, true);
        assert_eq!(out, Outcome { clear_done: true, clear_alert: true, ..Outcome::default() });
    }

    #[test]
    fn a_poll_that_settled_nothing_rings_nothing() {
        for on_screen in [true, false] {
            for raw in [Status::Working, Status::Idle, Status::Blocked] {
                assert!(decide(on_screen, None, raw, false).ring.is_none());
            }
        }
    }

    #[test]
    fn a_finished_run_rings_once() {
        let out = rings(&[W, W, W, W, Idle, Idle, Idle, Idle, Idle, Idle]);
        assert_eq!(out, vec![Idle]);
    }

    #[test]
    fn it_waits_for_the_run_to_really_be_over() {
        // `Idle` twice is the gap while an agent renders a tool result. The
        // ring has to wait past it, and the resumed work has to cancel it.
        let out = rings(&[W, W, W, Idle, Idle, W, W, W, W, Idle, Idle, Idle]);
        assert_eq!(out, vec![Idle]);
    }

    #[test]
    fn flapping_never_rings() {
        // A spinner that drops every other frame for a minute is one agent
        // working, and worth exactly zero interruptions.
        let mut v = vec![];
        for _ in 0..30 {
            v.push(W);
            v.push(Idle);
        }
        assert!(rings(&v).is_empty());
    }

    #[test]
    fn a_prompt_rings_sooner_than_a_finish() {
        assert_eq!(rings(&[W, W, W, Blocked, Blocked]), vec![Blocked]);
        // …and one prompt is one ring, however long it stands there.
        assert_eq!(rings(&[W, W, W, Blocked, Blocked, Blocked, Blocked]), vec![Blocked]);
    }

    #[test]
    fn answering_a_prompt_yourself_earns_the_finish() {
        // Blocked, you approve, it works on, it finishes: two events, two rings.
        let out = rings(&[W, W, Blocked, Blocked, W, W, W, Idle, Idle, Idle]);
        assert_eq!(out, vec![Blocked, Idle]);
    }

    #[test]
    fn a_prompt_abandoned_does_not_also_ring_finished() {
        // It stopped on a prompt, you were told, and it never worked again.
        let out = rings(&[W, W, Blocked, Blocked, Blocked, Idle, Idle, Idle, Idle]);
        assert_eq!(out, vec![Blocked]);
    }

    fn sidebars(ids: &[&str]) -> Vec<Pane> {
        ids.iter()
            .map(|id| Pane { pane_id: (*id).into(), sidebar: true, ..Default::default() })
            .collect()
    }

    /// An agent row, as the poll would have left it.
    fn agent(st: Status, on_screen: bool) -> AgentRow {
        AgentRow {
            pane: Pane { attached: on_screen, window_active: on_screen, ..Default::default() },
            kind: "claude".into(),
            status: st,
            space: "space".into(),
            tab: "tab".into(),
            task: "task".into(),
        }
    }

    #[test]
    fn only_work_that_stopped_out_of_sight_asks_for_you() {
        assert!(agent(Status::Done, false).waiting());
        assert!(agent(Blocked, false).waiting());
        // Still going, or never started: nothing to come and see.
        assert!(!agent(W, false).waiting());
        assert!(!agent(Idle, false).waiting());
        // On screen. You are already looking at it, and a cue on the row you
        // are reading is just a thing that blinks.
        assert!(!agent(Status::Done, true).waiting());
        assert!(!agent(Blocked, true).waiting());
    }

    #[test]
    fn a_tab_wears_the_one_that_wants_answering_first() {
        assert_eq!(tab_mark(Some(Blocked)), TAB_BLOCKED);
        assert_eq!(tab_mark(Some(Status::Done)), TAB_DONE);
        // Working, idle, nothing at all: the strip says nothing.
        assert_eq!(tab_mark(Some(W)), "");
        assert_eq!(tab_mark(None), "");
    }

    #[test]
    fn the_cue_breathes_but_never_goes_dark() {
        let (on, off) = (Color::Red, Color::Blue);
        assert_eq!(pulse(on, off, Some(0)), on);
        assert_eq!(pulse(on, off, Some(PULSE_MS / 2)), off);
        assert_eq!(pulse(on, off, Some(PULSE_MS)), on);
        // Every sidebar on the server is on the same beat, not its own.
        assert_eq!(pulse(on, off, Some(PULSE_MS * 9)), pulse(on, off, Some(0)));
        // `animate = false` leaves it lit rather than leaving it out.
        assert_eq!(pulse(on, off, None), on);
    }

    #[test]
    fn exactly_one_sidebar_holds_the_bell() {
        // Six open tabs is six sidebars all watching the same agents. One ding.
        let panes = sidebars(&["%12", "%4", "%0", "%10", "%6", "%8"]);
        assert_eq!(bell_holder(&panes), Some(0));
        assert_eq!(panes.iter().filter(|p| p.num() == 0).count(), 1);
    }

    #[test]
    fn the_bell_is_ordered_by_age_not_by_spelling() {
        // `%9` sorts after `%10` as text and before it as a pane.
        assert_eq!(bell_holder(&sidebars(&["%10", "%9", "%11"])), Some(9));
    }

    #[test]
    fn closing_that_tab_hands_the_bell_on() {
        let mut panes = sidebars(&["%0", "%4", "%9"]);
        assert_eq!(bell_holder(&panes), Some(0));
        panes.remove(0);
        assert_eq!(bell_holder(&panes), Some(4));
    }

    #[test]
    fn agent_panes_never_hold_the_bell() {
        let mut panes = sidebars(&["%7"]);
        panes.push(Pane { pane_id: "%1".into(), sidebar: false, ..Default::default() });
        assert_eq!(bell_holder(&panes), Some(7));
    }

    #[test]
    fn a_new_run_is_announced_so_the_old_one_can_be_retired() {
        // `Some(Working)` is what clears `@flokr_alert`, and it lands once.
        let opens: Vec<usize> = run(&[W, W, W, W, Idle, Idle, Idle, W, W, W])
            .into_iter()
            .enumerate()
            .filter(|(_, s)| *s == Some(Status::Working))
            .map(|(i, _)| i)
            .collect();
        assert_eq!(opens, vec![1, 8]);
    }

    fn windows(session: &str, ids: &[(u32, &str)]) -> Vec<Pane> {
        ids.iter()
            .flat_map(|(i, id)| {
                // A tab is two panes — the sidebar and the work — and it still
                // counts as one square.
                [true, false].map(|sidebar| Pane {
                    session: session.into(),
                    window_index: *i,
                    window_id: (*id).into(),
                    sidebar,
                    ..Default::default()
                })
            })
            .collect()
    }

    #[test]
    fn a_space_counts_tabs_not_panes() {
        let panes = windows("work", &[(0, "@1"), (1, "@2"), (2, "@3")]);
        assert_eq!(uniq_windows(&panes, "work"), vec!["@1", "@2", "@3"]);
        assert!(uniq_windows(&panes, "elsewhere").is_empty());
    }

    #[test]
    fn the_tabs_are_counted_in_tmuxs_own_order() {
        // `@9` sorts after `@10` as text; the counter follows tab order.
        let panes = windows("work", &[(2, "@10"), (0, "@9"), (1, "@11")]);
        assert_eq!(uniq_windows(&panes, "work"), vec!["@9", "@11", "@10"]);
    }

    #[test]
    fn one_square_a_tab_and_the_one_you_are_in_is_lit() {
        assert_eq!(tab_marks(3, Some(1), 12), (vec![false, true, false], 0));
        assert_eq!(tab_marks(2, None, 12), (vec![false, false], 0));
    }

    #[test]
    fn a_crowded_space_rolls_the_rest_into_a_number() {
        let (marks, more) = tab_marks(9, Some(0), 5);
        assert_eq!(marks, vec![true, false, false]);
        assert_eq!(more, 6);
    }

    #[test]
    fn the_tab_you_are_in_survives_the_cut() {
        assert_eq!(tab_marks(9, Some(7), 5).0, vec![false, false, true]);
    }
}

