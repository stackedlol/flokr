//! The sidebar TUI. One instance runs in the left pane of every tab.
//!
//! A `spaces` section over an `agents` section, split by a rule. Space rows are
//! `icon workspace` over `tabs branch`, where `tabs` is one square per tab open
//! in that space and the square for the tab you are sitting in is filled.
//!
//! The spaces section has no header of its own in here: the status bar takes
//! the top row of the screen, so it draws `spaces` and the « that shuts the
//! sidebar in the column it leaves over this pane, and the list starts on row
//! zero rather than under a band of empty bar. See `cli::side_head`.
//!
//! The agents section is herdr-icon-agent-ui's tree: `space` → `tab` → agent.
//! An agent's own line is `logo state task`, and under it hang the space and
//! tab it runs in, off the elbows a directory tree uses: `├─▣ space` over
//! `└─▫ tab`, each in its own hue, on every agent whether a header grouped it
//! or not. The logo is the harness mark in one faded white; the state glyph
//! carries the status hue — a braille spinner while working (a space holds
//! still: an LED in the working hue), a held `✓` when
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
use crate::favicon;
use crate::icons::{self, Mode};
use crate::mem;
use crate::notify::{Alert, Notifier};
use crate::status::{self, Status};
use crate::tmux::{self, Pane};
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind};
use ratatui::prelude::*;
use ratatui::widgets::{Block, BorderType, Borders, Paragraph, Scrollbar, ScrollbarOrientation, ScrollbarState};
use std::collections::{HashMap, HashSet};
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
    /// The project's favicon, dithered, when it has one to wear.
    icon: Option<favicon::Mark>,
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
    /// The head of a swarm's card: its top edge, wearing the space's name
    /// and the harness logo. See [`Swarm`].
    Swarm { id: usize, indent: usize },
    /// One member of a swarm, between the card's walls. Selectable like an
    /// agent.
    Member { id: usize, row: usize, indent: usize },
    /// The foot of the card: its bottom edge, wearing the tab and the age.
    /// The card's indent is the head's, so it carries none of its own.
    SwarmFoot { id: usize },
}

/// One thing the selection can rest on: a space, an agent, or a whole swarm.
///
/// The card is a thing you hold, not only a frame round things you hold: it
/// comes before its members in `j`/`k` order, and while it is picked `enter`
/// prompts every member and `x` retires them. That is the difference between
/// a swarm you look at and one you drive.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Pick {
    Space(usize),
    Agent(usize),
    Swarm(usize),
}

/// A run of agents the tree folds into one block.
///
/// Three or more agents working at once in one space are that space's
/// swarm, whatever they are called and whichever tabs they sit in: the
/// point of `swarm spawn -n 4` is four agents on one job, and drawn as four
/// agents with two tag lines each that is twelve rows saying one thing. The
/// tree draws the thing instead: a card. Its top edge wears the space's name,
/// the members sit between its walls one
/// row each with a trace of their own output at the end, and its bottom
/// edge names the tab once and says how long the swarm has been at it.
struct Swarm {
    /// tmux's name for the space, which every command about it needs.
    session: String,
    /// The space's label, which is what the head of the card wears.
    stem: String,
    /// Indices into `App::agents`, in tree order.
    members: Vec<usize>,
    /// The harness every member runs, when they all run the same one — then
    /// the head of the card wears the logo once and the members do without.
    kind: Option<String>,
    /// The space is the one this sidebar sits in.
    space_here: bool,
    /// The tab tag: the one tab's name, the stem the tabs share, or how
    /// many there are.
    tab: String,
    /// Distinct tabs the members sit in, and which of them is this sidebar's.
    tabs: usize,
    here: Option<usize>,
    /// When the block formed. It holds across polls for as long as the
    /// space keeps a swarm, so the foot's age is the run's and not the frame's.
    since: Instant,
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
    Root,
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


const MENU_ITEMS: [(&str, Act); 7] = [
    ("rename tab", Act::Rename),
    ("space root", Act::Root),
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
    serving: Color,
    /// The one faded white every agent logo is drawn in.
    icon: Color,
    /// The space and tab marks on an agent's row.
    space_tag: Color,
    tab_tag: Color,
    /// The border of a swarm's card, and the mark on its head.
    swarm: Color,
    /// The CPU graph's lines, front to back. Its length is how many lines the
    /// graph draws — see [`config::Theme::graph`].
    graph: Vec<Color>,
    /// One colour a space, in the order the spaces are listed. Never empty:
    /// a theme that names none gets the space tag's hue for every dot.
    space_dots: Vec<Color>,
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
            serving: c(&t.serving),
            icon: c(&t.icon),
            space_tag: c(&t.space_tag),
            tab_tag: c(&t.tab_tag),
            swarm: c(&t.swarm),
            // A theme that names no graph colours still gets a graph, drawn as
            // one trace in the terminal's own foreground. An empty list is a
            // theme with nothing to say about the graph, not a request for a
            // box with no lines in it — `cpu = false` is how you ask for that.
            graph: match t.graph.iter().map(|h| c(h)).collect::<Vec<Color>>() {
                g if g.is_empty() => vec![c(&t.text)],
                g => g,
            },
            space_dots: match t.space_dots.iter().map(|h| c(h)).collect::<Vec<Color>>() {
                d if d.is_empty() => vec![c(&t.space_tag)],
                d => d,
            },
        }
    }

    /// The colour of the `i`th space's dot. Identity, not status: the same
    /// space is the same colour whatever is running in it, and neighbours
    /// differ for as long as the theme has colours to hand out.
    fn space_dot(&self, i: usize) -> Color {
        self.space_dots[i % self.space_dots.len()]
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
            Some(Status::Serving) => self.serving,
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
            // A server's own motion: a dot on its rounds, not a spinner. The
            // spinner is the sidebar's word for work, and a dev server never
            // finishes, so it must not wear the glyph that says "wait".
            Some(Status::Serving) => match ms {
                Some(ms) => icons::serve_frame(ms),
                None => icons::SERVE[0],
            },
            Some(Status::Done) => icons::DONE,
            Some(Status::Blocked) | Some(Status::Idle) => icons::LED,
            _ => icons::QUIET,
        }
    }

    /// The same set with nothing turning: a space that is working wears the
    /// LED in the working hue rather than a spinner. A space is a sum of its
    /// agents, and its agents' own rows already carry the motion — one more
    /// spinner a row above them says nothing the rows below don't, and a
    /// column of spaces all turning makes the tree strobe.
    fn still(st: Option<Status>) -> &'static str {
        match st {
            Some(Status::Working) | Some(Status::Serving) => icons::LED,
            _ => Self::glyph(st, None),
        }
    }
}

/// Each section opens with its name and a blank line before its rows.
const SECTION_TOP: u16 = 2;
/// Lines a wheel notch scrolls a list by.
const WHEEL_ROWS: i32 = 1;
/// The spaces section opens with neither. Its header — the name and the « that
/// closes the sidebar — is drawn by the top bar, in the column tmux leaves over
/// this pane, so the row the bar takes off the top of the screen carries the
/// header instead of sitting empty above one. A blank row under it, so the
/// first space's mark does not crowd the header.
const SPACE_TOP: u16 = 1;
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
/// How long a member of a swarm keeps its place after the last frame it was
/// seen working. The same gap `IDLE_MIN` waits out for the bell: a spinner
/// line vanishes for a beat whenever an agent renders a tool result.
const SWARM_GRACE: Duration = Duration::from_secs(3);
/// Agents working at once in one space before they are drawn as a swarm.
/// Two is a pair; three is a thing with a shape.
const SWARM_MIN: usize = 3;
/// The working mark on a swarm member: an arc chasing round a ring, phased
/// one step per member so the column reads as one wave running down the
/// card rather than four spinners that happen to agree. Not the braille
/// spinner — a member of a block is drawn as a different thing from an agent
/// on its own, and its motion says so before its indent does.
const ARC: [&str; 6] = ["◜", "◠", "◝", "◞", "◡", "◟"];
const ARC_MS: u128 = 720;
/// How long the pulse takes to run a card's wall after a prompt goes out:
/// the head at the top, the arrow reaching the foot at the end, and every
/// member it has passed left lit behind it. Long enough to be seen, short
/// enough that the next prompt is not queued behind the last one's light.
const FIRED_MS: u128 = 1400;
/// How long a first `x` on a card waits for the second.
const ARM_SECS: u64 = 3;
/// One lap of the beam round a swarm's card. A lap in a breath or two: quick
/// enough to read as light moving, slow enough that the eye is not dragged
/// round the border every time it lands on the tree.
const BEAM_MS: u128 = 3200;
/// Cells of trace at the end of a member's row, two samples to a cell — the
/// last eight polls of what that agent's screen did.
const TRACE_CELLS: usize = 4;
/// Samples of churn banked per pane. More than any row shows, so a sidebar
/// that widens has history to draw the moment it does.
const TRACE_N: usize = 32;
/// How often the memory gauge's dither is re-rolled. The solid part of the
/// bar never moves; the dots at its edge fizz, and this is the fizz's grain —
/// slower than the spinner, so it reads as static rather than strobing.
const FIZZ_MS: u128 = 120;
/// The label in front of the memory gauge.
const GAUGE_LABEL: &str = " ram ";
/// How far up a pane's scrollback to look, once, for a server's banner. A
/// dev server prints where it listens in its first screen and then logs
/// every request under it; five hundred lines is an evening of requests.
const HISTORY_LINES: usize = 500;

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
    /// Whether the next draw pulls the selection into view. Set by anything
    /// that moves `sel`; cleared once the lists have scrolled to it, so a
    /// wheel scroll away from the selection is not undone on the next frame.
    follow: bool,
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
    /// The runs of agents the tree draws as one block each.
    swarms: Vec<Swarm>,
    /// When each pane was last seen working, for the swarm fold. A member
    /// holds its place through its spinner dropping a frame, the way the
    /// bell waits out the same gap.
    swarm_seen: HashMap<String, Instant>,
    /// When each space's swarm formed, for the age on the foot of its card.
    swarm_since: HashMap<String, Instant>,
    /// Every agent screen as it was last poll, one hash a line, so the next
    /// poll can count what moved.
    lines: HashMap<String, Vec<u64>>,
    /// Each pane's churn, one dot height a poll, newest last: the trace on
    /// the end of a swarm member's row.
    trace: HashMap<String, Vec<u8>>,
    /// The panes whose scrollback has been read once for a server banner,
    /// with the command that was running. A server found this way is written
    /// on the pane (`@flokr_serve`), so the read happens once per program per
    /// sidebar and never again for a pane that has already said.
    scanned: HashSet<(String, String)>,
    /// The agents tree, flattened to one node per drawn line.
    tree: Vec<Node>,
    /// Each favicon rendered once, keyed by the space's root and its chosen
    /// icon: the roster comes round every second and a decode does not need
    /// to. `r` forgets them, for an icon changed on disk.
    favicons: HashMap<(String, String), Option<favicon::Mark>>,
    /// What `sel` indexes: the spaces, then the tree's cards and agents in
    /// drawn order, so `j` from a card's head lands on its first member.
    picks: Vec<Pick>,
    /// When a prompt last went out to each space's swarm, for the pulse that
    /// runs down the card's wall after it. Keyed by session.
    fired: HashMap<String, Instant>,
    /// A retire waiting for its second `x`: which swarm, and when the first
    /// press was. Several agents go at once, so one keypress is not enough.
    arm_kill: Option<(String, Instant)>,
    last_resize: Instant,
    lonely: u8,
    /// What the machine has been doing while the swarm ran.
    cpu: cpu::Meter,
    /// How much of the machine's memory is spoken for, on the same beat.
    mem: Option<f32>,
    /// The mark each tab is currently flagged with, so a poll that changes
    /// nothing sends tmux nothing. Per sidebar and only ever a cache: the
    /// truth is the window option, and every sidebar computes the same value
    /// for it from the same pane roster.
    flagged: HashMap<String, String>,
}

impl App {
    fn rows(&self) -> usize {
        self.picks.len()
    }

    /// Rebuild the tree and the pick list from the roster and the swarms,
    /// and keep the selection on the thing it was on.
    ///
    /// The thing, not the row: a card forming round the agent you are on
    /// puts a head above it and shifts every row below by one, and the
    /// selection has to stay on the agent rather than slide onto its
    /// neighbour. Only when the thing is gone does it fall back to a row.
    fn relayout(&mut self) {
        let was = self.picks.get(self.sel).copied();
        self.tree = self.build_tree();
        let mut picks: Vec<Pick> = (0..self.spaces.len()).map(Pick::Space).collect();
        for n in &self.tree {
            match n {
                Node::Swarm { id, .. } => picks.push(Pick::Swarm(*id)),
                Node::Agent { row, .. } | Node::Member { row, .. } => picks.push(Pick::Agent(*row)),
                _ => {}
            }
        }
        self.picks = picks;
        if let Some(i) = was.and_then(|w| self.picks.iter().position(|p| *p == w)) {
            self.sel = i;
        } else if self.rows() > 0 && self.sel >= self.rows() {
            self.sel = self.rows() - 1;
        }
    }

    /// The pick that lands on agent `i`, or on swarm `id`.
    fn pick_of_agent(&self, i: usize) -> usize {
        self.picks.iter().position(|p| *p == Pick::Agent(i)).unwrap_or(0)
    }

    fn pick_of_swarm(&self, id: usize) -> usize {
        self.picks.iter().position(|p| *p == Pick::Swarm(id)).unwrap_or(0)
    }

    /// The agent the selection rests on, by index.
    fn sel_agent_index(&self) -> Option<usize> {
        match self.picks.get(self.sel) {
            Some(Pick::Agent(i)) => Some(*i),
            _ => None,
        }
    }

    /// The swarm the selection rests on, by index.
    fn sel_swarm(&self) -> Option<usize> {
        match self.picks.get(self.sel) {
            Some(Pick::Swarm(id)) => Some(*id),
            _ => None,
        }
    }

    fn refresh(&mut self) {
        let (sessions, panes) = tmux::roster();
        if let Some(me) = panes.iter().find(|p| p.pane_id == self.me) {
            self.my_window = me.window_id.clone();
            self.my_session = me.session.clone();
        }
        self.self_heal(&sessions, &panes);
        let lead = self.cfg.alerting() && self.leads(&panes);

        let now = Instant::now();
        let mut agents: Vec<AgentRow> = vec![];
        // Every agent's screen in one round trip rather than one per pane:
        // the roster is polled once a second by every sidebar on the server,
        // and a tmux client is a process each time.
        let watched: Vec<(&Pane, String)> = panes
            .iter()
            .filter(|p| !p.sidebar && !p.dagr)
            .filter_map(|p| status::kind(p).map(|k| (p, k)))
            .collect();
        let ids: Vec<&str> = watched.iter().map(|(p, _)| p.pane_id.as_str()).collect();
        let screens = tmux::screens(&ids);
        for ((p, kind), screen) in watched.into_iter().zip(screens) {
            let h = status::hash(&screen);
            let changed = match self.seen.get(&p.pane_id) {
                Some((old, at)) if *old == h => now.duration_since(*at) < Duration::from_secs(3),
                _ => true,
            };
            if self.seen.get(&p.pane_id).map(|x| x.0) != Some(h) {
                self.seen.insert(p.pane_id.clone(), (h, now));
            }
            // What moved on the screen since the last poll, as one sample of
            // the trace. The first sight of a pane is nothing to compare, so
            // the trace starts at the second.
            let rows: Vec<u64> = screen.lines().map(status::hash).collect();
            if let Some(old) = self.lines.get(&p.pane_id) {
                let t = self.trace.entry(p.pane_id.clone()).or_default();
                t.push(level(churn(old, &rows)));
                if t.len() > TRACE_N {
                    t.drain(..t.len() - TRACE_N);
                }
            }
            self.lines.insert(p.pane_id.clone(), rows);
            // A server is one until the pane runs something else. The pane
            // carries the address once any sidebar has seen it; before that,
            // the screen, and once per program the scrollback, since a server
            // started before this sidebar was has its banner up there.
            let known = p.serve.split_once(' ').filter(|(k, _)| *k == kind).map(|(_, a)| a.to_string());
            let addr = known.clone().or_else(|| {
                if status::is_known(&kind) {
                    return None;
                }
                status::listen_addr(&screen).or_else(|| {
                    self.scanned
                        .insert((p.pane_id.clone(), kind.clone()))
                        .then(|| status::listen_addr(&tmux::history(&p.pane_id, HISTORY_LINES)))
                        .flatten()
                })
            });
            match &addr {
                Some(a) if known.is_none() => tmux::set_pane_opt(&p.pane_id, "@flokr_serve", &format!("{kind} {a}")),
                None if !p.serve.is_empty() => tmux::unset_pane_opt(&p.pane_id, "@flokr_serve"),
                _ => {}
            }
            let raw = status::classify_at(&kind, &screen, changed, addr.is_some());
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
            // A server's row says where it answers, unless it was named: the
            // address is the one fact about it that the tab name does not
            // already carry, and `node` said nothing at all.
            let task = match (&addr, st, p.name.is_empty()) {
                (Some(a), Status::Serving, true) => a.clone(),
                _ => task_label(p, &kind, &agent_tab(p)),
            };
            agents.push(AgentRow {
                space: sessions.iter().find(|s| s.name == p.session).map_or_else(|| p.session.clone(), |s| s.label.clone()),
                tab: agent_tab(p),
                task,
                kind,
                status: st,
                pane: p.clone(),
            });
        }
        self.watch.retain(|k, _| panes.iter().any(|p| &p.pane_id == k));
        self.seen.retain(|k, _| panes.iter().any(|p| &p.pane_id == k));
        self.lines.retain(|k, _| panes.iter().any(|p| &p.pane_id == k));
        self.trace.retain(|k, _| panes.iter().any(|p| &p.pane_id == k));
        self.scanned.retain(|(k, _)| panes.iter().any(|p| &p.pane_id == k));

        let mine = self.my_window.clone();
        let want = self.cfg.favicons;
        let cache = &mut self.favicons;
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
                    icon: want
                        .then(|| {
                            cache
                                .entry((s.path.clone(), s.icon.clone()))
                                .or_insert_with(|| favicon::find(&s.path, &s.icon).map(|(_, m)| m))
                                .clone()
                        })
                        .flatten(),
                }
            })
            .collect();
        self.agents = agents;
        self.find_swarms();
        self.relayout();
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
        let from = self.sel_agent_index().map_or(0, |i| i + 1);
        match (0..n).map(|k| (from + k) % n).find(|&i| self.agents[i].waiting()) {
            Some(i) => {
                self.sel = self.pick_of_agent(i);
                self.follow = true;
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

    /// Fold the roster into swarms. See [`Swarm`] for what one is.
    ///
    /// A swarm is only a swarm while it swarms: three or more agents in one
    /// space have to be working at once for the block to form, a member that
    /// stops falls out of it onto its own row with a `✓`, and the block
    /// dissolves when fewer than three are left. `SWARM_GRACE` keeps a member
    /// in through a frame where its spinner was mid-redraw.
    fn find_swarms(&mut self) {
        let now = Instant::now();
        let agents = &self.agents;
        let mut keep: HashMap<String, Instant> = HashMap::new();
        // Which agents count as working, with the grace applied per pane.
        let live: Vec<bool> = agents
            .iter()
            .map(|a| {
                let at = if a.status == Status::Working {
                    Some(now)
                } else {
                    self.swarm_seen.get(&a.pane.pane_id).copied().filter(|at| now.duration_since(*at) <= SWARM_GRACE)
                };
                if let Some(at) = at {
                    keep.insert(a.pane.pane_id.clone(), at);
                }
                at.is_some()
            })
            .collect();
        let mut out: Vec<Swarm> = vec![];
        let mut since: HashMap<String, Instant> = HashMap::new();
        for session in uniq(agents.iter().map(|a| &a.pane.session)) {
            let members: Vec<usize> = (0..agents.len())
                .filter(|&i| live[i] && agents[i].pane.session == *session)
                .collect();
            if members.len() < SWARM_MIN {
                continue;
            }
            // A swarm that was here last poll keeps its birthday; a new one
            // is born now. Whatever dissolved is forgotten with the block.
            let born = self.swarm_since.get(session).copied().unwrap_or(now);
            since.insert(session.clone(), born);
            let tabs = uniq(members.iter().map(|&i| &agents[i].pane.window_id));
            let kinds = uniq(members.iter().map(|&i| &agents[i].kind));
            let first = &agents[members[0]];
            let stems = uniq(members.iter().map(|&i| &agents[i].tab));
            let tab = if tabs.len() == 1 {
                first.tab.clone()
            } else if stems.iter().map(|t| stem(t).0).collect::<std::collections::HashSet<_>>().len() == 1 {
                // `haus`, `haus 1`, `haus 2`: the word they share.
                stem(&first.tab).0.to_string()
            } else {
                format!("{} tabs", tabs.len())
            };
            out.push(Swarm {
                session: session.clone(),
                stem: first.space.clone(),
                kind: (kinds.len() == 1).then(|| kinds[0].clone()),
                space_here: *session == self.my_session,
                tab,
                here: tabs.iter().position(|w| **w == self.my_window),
                tabs: tabs.len(),
                members,
                since: born,
            });
        }
        self.swarm_seen = keep;
        self.swarm_since = since;
        self.swarms = out;
    }

    /// The agents tree, minimal: one line per agent, and a header only where it
    /// says something. A space header appears when more than one space has
    /// agents in it; a tab header only when a tab holds more than one, since a
    /// header over a single agent is just the agent's own line written twice.
    ///
    /// Swarms come first, above every space: a swarm is the most going on in
    /// the section, and a card buried under a space's loose agents is the one
    /// thing you had to scroll for. Each card names its space on its own top
    /// edge, so none of them needs a header, and the headers below count only
    /// the loose agents they sit over.
    fn build_tree(&self) -> Vec<Node> {
        // Which swarm, if any, each agent belongs to.
        let mut member_of: Vec<Option<usize>> = vec![None; self.agents.len()];
        let mut out: Vec<Node> = vec![];
        for (id, sw) in self.swarms.iter().enumerate() {
            out.push(Node::Swarm { id, indent: 0 });
            for &m in &sw.members {
                member_of[m] = Some(id);
                out.push(Node::Member { id, row: m, indent: 0 });
            }
            out.push(Node::SwarmFoot { id });
        }
        let loose = || self.agents.iter().enumerate().filter(|(i, _)| member_of[*i].is_none());
        let show_space = uniq(loose().map(|(_, a)| &a.space)).len() > 1;
        let (mut space, mut tab) = (String::new(), String::new());
        for (i, a) in loose() {
            if show_space && a.space != space {
                out.push(Node::Group { label: a.space.clone(), here: a.pane.session == self.my_session });
                space = a.space.clone();
                tab = String::new();
            }
            let crowded = self
                .agents
                .iter()
                .enumerate()
                .filter(|(j, b)| member_of[*j].is_none() && b.pane.window_id == a.pane.window_id)
                .count()
                > 1;
            if crowded && a.tab != tab {
                out.push(Node::Tab { label: a.tab.clone(), here: a.pane.window_id == self.my_window });
                tab = a.tab.clone();
            }
            let indent = show_space as usize + crowded as usize;
            out.push(Node::Agent { row: i, indent });
            // Every agent names its tab on its own row. It names its space
            // too, unless a space header already does so right above it: the
            // same word twice in three rows is noise, not a reminder.
            if !show_space {
                out.push(Node::Tag { row: i, indent, space: true, last: false });
            }
            out.push(Node::Tag { row: i, indent, space: false, last: true });
        }
        out
    }

    /// Which drawn line an agent sits on, for scrolling and selection.
    fn agent_line(&self, i: usize) -> usize {
        self.tree
            .iter()
            .position(|n| matches!(n, Node::Agent { row, .. } | Node::Member { row, .. } if *row == i))
            .unwrap_or(0)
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

    /// Hand a paste that landed here to the agent in this tab, and go there.
    ///
    /// A terminal drops a file on whichever pane has focus, not on the pane
    /// under the pointer — it has no way to say where the drop was — and the
    /// sidebar has focus every time a row in it is clicked. So a screenshot
    /// dragged onto the agent's prompt came here instead, where every letter
    /// is a command and the whole thing was thrown away. Nothing typed into a
    /// sidebar is meant for a sidebar at that length, so it goes where it was
    /// aimed: bracketed, as if it had been dropped there, which is what makes
    /// Claude Code and friends take a path as an image.
    fn hand_off(&mut self, text: &str) {
        let fmt = "#{pane_id}\t#{pane_last}\t#{pane_in_mode}";
        let flags: Vec<(String, bool, bool)> = tmux::run(&["list-panes", "-t", &self.my_window, "-F", fmt])
            .unwrap_or_default()
            .lines()
            .filter_map(|l| {
                let f: Vec<&str> = l.split('\t').collect();
                (f.len() == 3).then(|| (f[0].to_string(), f[1] == "1", f[2] == "1"))
            })
            .collect();
        let panes: Vec<Pane> = tmux::panes().into_iter().filter(|p| p.window_id == self.my_window).collect();
        let last = |id: &str| flags.iter().any(|(p, l, _)| p == id && *l);
        let Some(to) = drop_target(&panes, &last) else {
            self.say(format!("ignored a paste of {} characters", text.chars().count()));
            return;
        };
        // A pane scrolled back is in copy mode, which would read the path as
        // copy-mode keys; bring it back to its prompt first.
        if flags.iter().any(|(p, _, m)| *p == to.pane_id && *m) {
            let _ = tmux::run(&["send-keys", "-X", "-t", &to.pane_id, "cancel"]);
        }
        // `-r` keeps the newlines: left to itself paste-buffer turns them into
        // carriage returns, and Claude Code then reads several dropped files as
        // one long line of text rather than as that many images.
        let sent = tmux::run(&["set-buffer", "-b", "flokr-drop", "--", &drop_text(text)])
            .and_then(|_| tmux::run(&["paste-buffer", "-p", "-r", "-d", "-b", "flokr-drop", "-t", &to.pane_id]));
        match sent {
            Ok(_) => {
                let _ = tmux::run(&["select-pane", "-t", &to.pane_id]);
            }
            Err(e) => self.say(format!("paste: {e}")),
        }
    }

    fn sel_space(&self) -> Option<&SpaceRow> {
        match self.picks.get(self.sel) {
            Some(Pick::Space(i)) => self.spaces.get(*i),
            _ => None,
        }
    }

    fn sel_agent(&self) -> Option<&AgentRow> {
        self.sel_agent_index().and_then(|i| self.agents.get(i))
    }

    /// Where a new agent or tab should go for the current selection.
    fn target_pane(&self) -> Option<String> {
        if let Some(a) = self.sel_agent() {
            return Some(a.pane.pane_id.clone());
        }
        if let Some(id) = self.sel_swarm() {
            return self.swarms[id].members.first().map(|&m| self.agents[m].pane.pane_id.clone());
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
        if let Some(id) = self.sel_swarm() {
            self.prompt_swarm(id);
            return;
        }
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
        if let Some(id) = self.sel_swarm() {
            self.retire_swarm(id);
            return;
        }
        // A space is every tab and agent in it, and closing one is the one
        // thing here no single keypress should do: a stray `x` — off a paste,
        // or meant for the agent a row down — used to take the whole session
        // with it. The second press a swarm asks for, for the same reason.
        let space = match (self.sel_agent(), self.sel_space()) {
            (None, Some(s)) => Some(s.name.clone()),
            _ => None,
        };
        if let Some(name) = space {
            let key = format!("space {name}");
            let armed = matches!(&self.arm_kill, Some((k, at)) if *k == key && at.elapsed() < Duration::from_secs(ARM_SECS));
            if !armed {
                self.arm_kill = Some((key, Instant::now()));
                self.say(format!("x again closes space {name}"));
                return;
            }
            self.arm_kill = None;
        }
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

    /// Prompt every member of a swarm from the bottom bar, and light the
    /// card's wall as the prompt goes down it.
    ///
    /// The bar is a popup and the sidebar cannot see what happened inside
    /// it, so the bar leaves a mark on this pane when it actually sent —
    /// a cancelled prompt lights nothing.
    fn prompt_swarm(&mut self, id: usize) {
        let sw = &self.swarms[id];
        let session = sw.session.clone();
        let ids: Vec<String> = sw.members.iter().map(|&m| self.agents[m].pane.pane_id.clone()).collect();
        let n = ids.len();
        self.ask(&format!("swarm {} {}", self.me, ids.join(" ")));
        let fired = tmux::run(&["display-message", "-p", "-t", &self.me, "#{@flokr_fired}"])
            .map(|s| s.trim() == "1")
            .unwrap_or(false);
        if fired {
            tmux::unset_pane_opt(&self.me, "@flokr_fired");
            self.fired.insert(session, Instant::now());
            self.say(format!("sent to {n} agents"));
        }
    }

    /// Retire a whole swarm, on the second `x` within `ARM_SECS`.
    ///
    /// An agent closes on one keypress because it is one pane and cheap to
    /// open again; a swarm is several, and the one keypress that empties a
    /// space should not be the one you meant for a member.
    fn retire_swarm(&mut self, id: usize) {
        let sw = &self.swarms[id];
        let key = sw.session.clone();
        let n = sw.members.len();
        let armed = matches!(&self.arm_kill, Some((k, at)) if *k == key && at.elapsed() < Duration::from_secs(ARM_SECS));
        if !armed {
            self.arm_kill = Some((key, Instant::now()));
            self.say(format!("x again retires {n} agents"));
            return;
        }
        self.arm_kill = None;
        let panes: Vec<String> = sw.members.iter().map(|&m| self.agents[m].pane.pane_id.clone()).collect();
        let mut gone = 0;
        for pane in &panes {
            if tmux::run(&["kill-pane", "-t", pane]).is_ok() {
                gone += 1;
            }
        }
        self.say(format!("retired {gone} agents"));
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

    /// Set the root of the space under the selection, or of this sidebar's
    /// own space when the selection is on an agent. The bar opens holding the
    /// root it has, so a nudge is an edit and not a retype. A new root can mean
    /// a new favicon; the cache is keyed by root, so the next refresh finds it.
    fn ask_root(&mut self) {
        let space = self.sel_space().map(|s| s.name.clone()).unwrap_or_else(|| self.my_session.clone());
        self.ask(&format!("root {}", cli::shell_quote(&space)));
    }

    fn ask_agent(&mut self, tab: bool) {
        self.ask(if tab { "agent-tab" } else { "agent" });
    }

    /// Add a tab, through the name bar: it opens empty, and enter on nothing
    /// takes the folder's name. The popup shares the client, so the current
    /// window is already this sidebar's, and no target needs passing.
    fn new_tab(&mut self) {
        self.ask("tab");
    }

    /// Pick a space: the ones open, then the projects that aren't yet.
    ///
    /// The same popup `jump` uses, and the same shape as closing one — a row,
    /// then a key. Creating used to mean naming a space and typing its path
    /// into the bar before anything happened, which is the one gesture here
    /// that asked you to know something first.
    ///
    /// Aimed at this sidebar's own pane, not at the selection. `pick_popup`
    /// puts the bar on the client watching the target's space, and the tree
    /// spans every space: with an agent from another space under the cursor,
    /// the popup opened in the terminal attached over there and the button
    /// read as doing nothing here. The click came from this pane's client,
    /// and that is where the bar it asked for belongs.
    fn pick_space(&mut self) {
        let _ = cli::pick_popup(&self.cfg, "space", Some(&self.me));
        self.refresh();
    }

    fn act(&mut self, a: Act) {
        self.overlay = Overlay::None;
        match a {
            Act::Agent { tab } => self.new_agent(tab),
            Act::Tab => self.new_tab(),
            Act::Space => self.pick_space(),
            Act::Rename => self.ask_tab_name(),
            Act::Root => self.ask_root(),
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
        let was = self.sel;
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
            KeyCode::Char('r') => { self.favicons.clear(); self.refresh(); }
            KeyCode::Char('p') => self.ask_root(),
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
        // A key that moved the selection brings it on screen, even one that
        // left it where it was: `g` at the top of a wheel-scrolled list still
        // means "show me the top".
        if self.sel != was || matches!(code, KeyCode::Char('g' | 'G') | KeyCode::Home | KeyCode::End) {
            self.follow = true;
        }
        true
    }

    /// A wheel turn over the pane: scroll the section under the pointer by
    /// `delta` rows, without moving the selection. The lists keep their own
    /// offsets, so the tree can be read end to end while the selection stays
    /// put; the next key that moves it pulls it back on screen.
    fn wheel(&mut self, row: u16, w: u16, h: u16, delta: i32) {
        if self.collapsed || self.overlay != Overlay::None {
            return;
        }
        let a = App::geom(Rect { x: 0, y: 0, width: w, height: h }, self.spaces.len(), self.cpu_rows(), self.mem_load().is_some());
        let turn = |at: usize, len: usize, rows: usize| -> usize {
            let max = len.saturating_sub(rows);
            (at as i64 + delta as i64).clamp(0, max as i64) as usize
        };
        if row >= a.spaces.y && row < a.spaces.y + a.spaces.height {
            let rows = Areas::body(a.spaces, SPACE_TOP).height as usize / 2;
            self.space_scroll = turn(self.space_scroll, self.spaces.len(), rows);
        } else if row >= a.agents.y && row < a.agents.y + a.agents.height {
            let rows = Areas::body(a.agents, SECTION_TOP).height as usize;
            self.agent_scroll = turn(self.agent_scroll, self.tree.len(), rows);
        }
    }

    /// Vertical geometry, as one Layout so draw and click cannot disagree.
    ///
    /// The rule sits near the middle of the pane, so the split reads as a
    /// balanced split whether there is one space or ten rather than riding up
    /// against a short list. A longer list of spaces pushes it down as far as
    /// two thirds, which still leaves the agents somewhere to go.
    fn geom(area: Rect, spaces: usize, cpu: u16, mem: bool) -> Areas {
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
        // The gauge is one row over the graph's header; with the graph off it
        // is the row under the rule and the whole block.
        let gauge = mem as u16;
        let block = if cpu == 0 { if mem { 2 } else { 0 } } else { cpu + CPU_TOP + gauge };
        let fixed = top + 3; // the footer, the rule, and the message line
        let block = if area.height >= fixed + block + TREE_MIN {
            block
        } else if mem && area.height >= fixed + 2 + TREE_MIN {
            // Too short for the picture; the one number still fits.
            2
        } else {
            0
        };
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
    /// The memory share to draw, if the gauge is on and the platform gave one.
    fn mem_load(&self) -> Option<f32> {
        if self.cfg.mem { self.mem } else { None }
    }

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
        let a = App::geom(Rect { x: 0, y: 0, width: w, height: h }, self.spaces.len(), self.cpu_rows(), self.mem_load().is_some());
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
                self.follow = true;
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
                Some(Node::Agent { row, .. }) | Some(Node::Tag { row, .. }) | Some(Node::Member { row, .. }) => {
                    self.sel = self.pick_of_agent(*row);
                    self.follow = true;
                    self.go();
                }
                // The head and the foot of a card pick up the card itself —
                // the thing you then prompt or retire — rather than jumping
                // into one of its members.
                Some(Node::Swarm { id, .. }) | Some(Node::SwarmFoot { id, .. }) => {
                    self.sel = self.pick_of_swarm(*id);
                    self.follow = true;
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
        // left text, right text, padded apart to the full width
        let split = move |l: &str, r: &str, ls: Style, rs: Style| -> Line<'static> {
            let gap = w.saturating_sub(l.chars().count() + r.chars().count());
            Line::from(vec![
                Span::styled(l.to_string(), ls),
                Span::raw(" ".repeat(gap)),
                Span::styled(r.to_string(), rs),
            ])
        };

        let a = App::geom(area, self.spaces.len(), self.cpu_rows(), self.mem_load().is_some());
        let base = p.base();
        // One wall clock per frame, so every glyph on screen is on the same beat.
        let ms = self.cfg.animate.then(icons::now_ms);
        let paint = |f: &mut Frame, rect: Rect, lines: Vec<Line<'static>>| {
            f.render_widget(Paragraph::new(lines).style(base), rect);
        };

        // ── spaces ──────────────────────────────────────────────────
        let body = Areas::body(a.spaces, SPACE_TOP);
        let rows = body.height as usize / 2;
        if self.follow {
            self.space_scroll = scroll_to(self.space_scroll, self.sel.min(self.spaces.len().saturating_sub(1)), rows);
        }
        // Never past the end: a list that shrank under a scrolled view
        // comes back rather than showing blank rows.
        self.space_scroll = self.space_scroll.min(self.spaces.len().saturating_sub(rows));
        // No header line: the bar above the pane carries it. One blank row
        // under it, so the first space's mark has room off the header.
        // A space's favicon stands where its dot would, on the name line.
        // It is wider than the dot, so once any space wears one every name
        // moves over to clear the widest and the names still line up in one
        // column; a narrower icon, or a dot, sits against the name.
        let slot = self.spaces.iter().filter_map(|s| s.icon.as_ref().map(|m| m.cells.len().max(m.under.len()))).max().unwrap_or(1);
        let mut out: Vec<Line> = vec![];
        for (i, s) in self.spaces.iter().enumerate().skip(self.space_scroll).take(rows) {
            let on = i == self.sel;
            let name = Style::default().fg(if on { p.accent } else { p.text }).add_modifier(bold);
            let rgb = |(r, g, b): (u8, u8, u8)| Color::Rgb(r, g, b);
            let ink = |m: &favicon::Mark, ch: char| {
                let st = Style::default().fg(p.space_dot(i));
                Span::styled(ch.to_string(), m.ground.map_or(st, |g| st.bg(rgb(g))))
            };
            let mut head = vec![
                // Selected, waiting, or neither: one column, and "you are
                // here" always wins over "come here".
                Span::styled(
                    if on { "▌" } else if s.waiting { icons::READY } else { " " },
                    Style::default().fg(if on { p.accent } else { pulse(p.of(s.agg), p.dim, ms) }),
                ),
            ];
            match &s.icon {
                // On its tile, when it has one: the cells' background is the
                // tile, so the mark reads as the favicon does and not as a
                // glyph cut out of it.
                // In the space's own theme colour, the one its dot would
                // wear, so every space reads as a different one at a glance
                // whatever colour its icon happens to be drawn in.
                Some(m) => {
                    head.push(Span::raw(" ".repeat(slot - m.cells.len())));
                    head.extend(m.cells.iter().map(|(ch, _)| ink(m, *ch)));
                }
                // The space's own colour, not its agents' state: the glyph
                // still says done or quiet, and the cue in the column before
                // it still pulses in the status hue when the space wants you.
                None => head.extend([
                    Span::raw(" ".repeat(slot - 1)),
                    Span::styled(Palette::still(s.agg), Style::default().fg(p.space_dot(i))),
                ]),
            }
            head.push(Span::raw(" "));
            head.push(Span::styled(fit(&s.label, w.saturating_sub(3 + slot)), name));
            out.push(Line::from(head));
            // Under the name: one square per tab open in the space, the tab
            // you are sitting in filled, then the branch. It is the same
            // square the agents tree hangs off a tab tag, so the counter needs
            // no legend — and a glance at the space says how much is open
            // inside it without any of the tabs having to be listed. The
            // squares wear the space's dot colour, so the counter reads as
            // that space's and not as a grey row between two names; filled
            // over hollow is what says which tab you are in.
            let lead = 2 + slot;
            let (marks, more) = tab_marks(s.tabs, s.here, TAB_MARKS_MAX.min(w.saturating_sub(lead + 1)));
            let hue = p.space_dot(i);
            let mut sub = vec![Span::styled(if on { "▌" } else { " " }, Style::default().fg(p.accent))];
            // A mark drawn two lines tall finishes here, in the slot this row
            // would otherwise leave blank under it.
            match s.icon.as_ref().filter(|m| !m.under.is_empty()) {
                Some(m) => {
                    sub.push(Span::raw(" ".repeat(slot - m.under.len())));
                    sub.extend(m.under.iter().map(|(ch, _)| ink(m, *ch)));
                    sub.push(Span::raw(" "));
                }
                None => sub.push(Span::raw(" ".repeat(slot + 1))),
            }
            let mut used = lead;
            for filled in &marks {
                used += 1;
                sub.push(Span::styled(
                    if *filled { icons::TAB_HERE } else { icons::TAB_MARK },
                    Style::default().fg(hue).add_modifier(if *filled { bold } else { Modifier::empty() }),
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
        paint(f, body, out);
        self.scrollbar(f, body, self.spaces.len(), self.space_scroll, rows);

        paint(f, a.footer, vec![split(" new", "menu ", dim, dim)]);
        paint(f, a.rule, vec![Line::from(Span::styled("─".repeat(w), rule))]);

        // ── agents: the space → tab → agent tree ────────────────────
        let body = Areas::body(a.agents, SECTION_TOP);
        let rows = body.height as usize;
        let a_sel = self.sel_agent_index();
        let s_sel = self.sel_swarm();
        // Pull the tail of the selected block into view first, then its head,
        // so the agent's own row wins if the block is taller than the section.
        // A picked card scrolls to its head.
        let (top, bot) = match (a_sel, s_sel) {
            (Some(i), _) => self.agent_block(i),
            (None, Some(id)) => {
                let l = self.tree.iter().position(|n| matches!(n, Node::Swarm { id: i, .. } if *i == id)).unwrap_or(0);
                (l, l)
            }
            _ => (0, 0),
        };
        if self.follow {
            self.agent_scroll = scroll_to(scroll_to(self.agent_scroll, bot, rows), top, rows);
        }
        self.agent_scroll = self.agent_scroll.min(self.tree.len().saturating_sub(rows));
        // Both lists have caught up with the selection; from here the wheel
        // owns the offsets until something moves it again.
        self.follow = false;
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
        // A section with more than it can show grows a scrollbar down its
        // last column. A card gives that column up, so the thumb rides
        // beside its wall rather than over it.
        let bar = (self.tree.len() > rows) as usize;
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
                // A swarm is drawn as a different thing from an agent, on
                // purpose: a card, not a run of rows. Its head and its foot
                // are the card's top and bottom edges, painted over these two
                // rows by `card` once the tree is down, so here they are
                // blank — a border drawn as text would have to know which of
                // its rows had scrolled off.
                Node::Swarm { .. } | Node::SwarmFoot { .. } => Line::raw(""),
                // One member: `▸ ◜ task ⣀⣤⣶⣿` between the card's walls. The
                // arc is its working mark, phased down the column so the
                // members read as one wave; the trace at the end is its own
                // screen's churn, the last eight polls two to a cell, so a
                // member streaming output and one sitting on a tool call
                // look different before either is read.
                Node::Member { id, row, indent } => {
                    let w = w.saturating_sub(bar);
                    let sw = &self.swarms[*id];
                    let ag = &self.agents[*row];
                    let on = a_sel == Some(*row);
                    let k = sw.members.iter().position(|m| m == row).unwrap_or(0);
                    // The wall is column `indent`, painted by the card; the
                    // cue column sits just inside it. A picked member is
                    // marked on the wall itself, so the cue column is free
                    // to say "come here" and never both.
                    let mut used = indent + 2;
                    let mut spans = vec![
                        Span::raw(" ".repeat(indent + 1)),
                        Span::styled(
                            if !on && ag.waiting() { icons::READY } else { " " },
                            Style::default().fg(pulse(p.of(Some(ag.status)), p.dim, ms)),
                        ),
                    ];
                    // The logo only where the head could not carry it once.
                    if sw.kind.is_none() {
                        let logo = icons::logo(&ag.kind, self.icons);
                        if !logo.is_empty() {
                            used += 2;
                            spans.push(Span::styled(logo, icon));
                            spans.push(Span::raw(" "));
                        }
                    }
                    used += 2;
                    spans.push(Span::styled(
                        if ag.status == Status::Working { arc_frame(ms, k) } else { Palette::glyph(Some(ag.status), ms) },
                        Style::default().fg(p.of(Some(ag.status))),
                    ));
                    spans.push(Span::raw(" "));
                    // The trace only while the task keeps a readable width;
                    // the last cell is the wall's.
                    let trace = (w >= used + TRACE_CELLS + 8).then(|| self.trace_of(&ag.pane.pane_id));
                    let tail = 1 + trace.as_ref().map_or(0, |_| TRACE_CELLS + 1);
                    let task = fit(&ag.task, w.saturating_sub(used + tail));
                    let gap = w.saturating_sub(used + task.chars().count() + tail);
                    spans.push(Span::styled(
                        task,
                        Style::default().fg(if on { p.accent } else if ag.status == Status::Idle { p.dim } else { p.text }),
                    ));
                    if let Some(t) = trace {
                        spans.push(Span::raw(" ".repeat(gap + 1)));
                        spans.extend(t);
                    }
                    Line::from(spans)
                }
            });
        }
        paint(f, a.agents, out);
        // The cards: each swarm's border, over the rows its block took and
        // cut to the ones on screen. A card scrolled half off keeps its
        // walls and loses the edge that left with the rows it framed.
        if rows > 0 {
            let shown = self.agent_scroll..self.agent_scroll + rows;
            for (id, sw) in self.swarms.iter().enumerate() {
                let head = self.tree.iter().position(|n| matches!(n, Node::Swarm { id: i, .. } if *i == id));
                let foot = self.tree.iter().position(|n| matches!(n, Node::SwarmFoot { id: i, .. } if *i == id));
                let (Some(head), Some(foot)) = (head, foot) else { continue };
                let (top, bot) = (head.max(shown.start), foot.min(shown.end - 1));
                if top > bot {
                    continue;
                }
                let indent = match self.tree[head] {
                    Node::Swarm { indent, .. } => indent as u16,
                    _ => 0,
                };
                let rect = Rect {
                    x: a.agents.x + indent,
                    y: body.y + (top - shown.start) as u16,
                    width: a.agents.width.saturating_sub(indent + bar as u16),
                    height: (bot - top + 1) as u16,
                };
                let mut borders = Borders::LEFT | Borders::RIGHT;
                if shown.contains(&head) {
                    borders |= Borders::TOP;
                }
                if shown.contains(&foot) {
                    borders |= Borders::BOTTOM;
                }
                // The wall lights up beside the picked member, in the
                // selection's own hue, where a loose agent's bar would be.
                let picked = a_sel
                    .filter(|i| sw.members.contains(i))
                    .map(|i| self.agent_line(i))
                    .filter(|l| shown.contains(l))
                    .map(|l| body.y + (l - shown.start) as u16);
                self.card(f, sw, rect, borders, picked, s_sel == Some(id), ms);
                // A prompt just went out: the wall lights from the head down,
                // an arrow at the front of it pointing into the member the
                // prompt has just reached, so a command is seen to land on
                // every one of them rather than vanish into a popup.
                if let Some(at) = self.fired.get(&sw.session) {
                    if let Some(reach) = pulse_at(at.elapsed(), head, foot) {
                        let lit = Style::default().fg(p.accent).add_modifier(Modifier::BOLD).remove_modifier(Modifier::DIM);
                        for l in head + 1..=reach {
                            if !shown.contains(&l) || l >= foot {
                                continue;
                            }
                            let y = body.y + (l - shown.start) as u16;
                            f.buffer_mut()[(rect.x, y)]
                                .set_symbol(if l == reach { icons::FIRED } else { "┃" })
                                .set_style(lit);
                        }
                    }
                }
            }
        }
        self.scrollbar(f, body, self.tree.len(), self.agent_scroll, rows);

        // ── cpu: what the swarm is doing to the machine ─────────────
        self.draw_cpu(f, a.cpu);

        // ── bottom line: what just happened ─────────────────────────
        // Typing happens in the full-width bar now, so this row only ever
        // reports. The keys live behind `?`, and the « that used to share this
        // line now sits in the bar overhead, over the sidebar's own column.
        // With a card picked and nothing else to say, the line says what the
        // card takes, since neither key means the same thing on a card as on
        // the row it usually rests on.
        let bottom: Line = {
            let text = match &self.msg {
                Some((m, at)) if at.elapsed() < Duration::from_secs(4) => format!(" {m}"),
                _ if s_sel.is_some() => " enter prompt · x retire".into(),
                _ => String::new(),
            };
            Line::from(Span::styled(fit(&text, w), dim))
        };
        paint(f, a.bottom, vec![bottom]);

        if self.overlay != Overlay::None {
            self.draw_overlay(f, area, a.footer.y);
        }
    }

    /// One swarm's card: a rounded border in the swarm hue round the rows
    /// its members took. The head wears the space's name and the logo, the
    /// foot the tab and the swarm's age, each fitted to the edge it rides.
    /// `borders` is the sides still on screen; `picked` the row of the
    /// selected member, if it is one of these and in view; `held` says the
    /// card itself is what the selection rests on.
    fn card(&self, f: &mut Frame, sw: &Swarm, rect: Rect, borders: Borders, picked: Option<u16>, held: bool, ms: Option<u128>) {
        let p = &self.pal;
        let bold = Modifier::BOLD;
        let hue = Style::default().fg(p.swarm);
        let states: Vec<Status> = sw.members.iter().map(|&m| self.agents[m].status).collect();
        let logo = sw.kind.as_deref().map(|k| icons::logo(k, self.icons)).filter(|l| !l.is_empty());
        let inner = (rect.width as usize).saturating_sub(2);
        // ` ⬢ utils ` on the left of the top edge and the logo, once, on the
        // right; the edge itself runs unbroken between them.
        let logo_w = logo.as_ref().map_or(0, |l| l.chars().count() + 2);
        let stem = fit(&sw.stem, inner.saturating_sub(4 + logo_w).max(1));
        // Bold when it is the space under your feet, the way the group
        // headers say so; the hue is the card's either way — until the card
        // itself is picked, when the head comes up in the selection's hue,
        // knocked out of its own block the way the focused tab is, so the
        // thing about to take `enter` or `x` is the thing that is lit.
        let head_l = Line::from(Span::styled(
            format!(" {} {stem} ", icons::HIVE_ON),
            if held {
                Style::default().fg(p.accent).add_modifier(Modifier::REVERSED | bold)
            } else if sw.space_here {
                hue.add_modifier(bold)
            } else {
                hue
            },
        ));
        let head_r: Vec<Span> = match logo {
            Some(l) => vec![Span::styled(format!(" {l} "), Style::default().fg(p.icon))],
            None => vec![],
        };
        // ` ▫ haus ▪▫▫ ` on the left of the bottom edge, in the card's own
        // hue at the tab's weight, with the square-per-tab counter a space
        // row wears when the members are spread over several; the age on
        // the right.
        let tag = hue.add_modifier(if sw.here.is_some() { bold } else { Modifier::DIM });
        let age = age(sw.since.elapsed());
        let (marks, more) = if sw.tabs > 1 { tab_marks(sw.tabs, sw.here, 8) } else { (vec![], 0) };
        let rest = if more > 0 { format!("+{more}") } else { String::new() };
        let squares = if marks.is_empty() { 0 } else { 1 + marks.len() + rest.chars().count() };
        let name_max = inner.saturating_sub(4 + squares + 1 + age.chars().count() + 2);
        let mut foot_l = vec![Span::styled(format!(" {} {}", icons::TAB_TAG, fit(&sw.tab, name_max.max(1))), tag)];
        if !marks.is_empty() {
            foot_l.push(Span::raw(" "));
            for filled in &marks {
                foot_l.push(Span::styled(
                    if *filled { icons::TAB_HERE } else { icons::TAB_MARK },
                    Style::default()
                        .fg(if *filled { p.accent } else { p.swarm })
                        .add_modifier(if *filled { bold } else { Modifier::DIM }),
                ));
            }
            if !rest.is_empty() {
                foot_l.push(Span::styled(rest, Style::default().fg(p.dim)));
            }
        }
        foot_l.push(Span::raw(" "));
        let foot_r = Line::from(Span::styled(format!(" {age} "), Style::default().fg(p.dim))).right_aligned();

        let mut block = Block::new().borders(borders).border_type(BorderType::Rounded).border_style(hue);
        if borders.contains(Borders::TOP) {
            block = block.title_top(head_l).title_top(Line::from(head_r).right_aligned());
        }
        if borders.contains(Borders::BOTTOM) {
            block = block.title_bottom(Line::from(foot_l)).title_bottom(foot_r);
        }
        f.render_widget(block, rect);
        let working = states.contains(&Status::Working);
        beam(f.buffer_mut(), rect, borders, p.swarm, ms.filter(|_| working));
        if let Some(y) = picked {
            f.buffer_mut()[(rect.x, y)]
                .set_symbol("▌")
                .set_style(Style::default().fg(p.accent).remove_modifier(Modifier::DIM));
        }
    }

    /// The trace on the end of a member's row: the last `TRACE_CELLS` cells
    /// of its pane's churn in the CPU graph's hues, banded by height, blank
    /// where no sample has arrived yet.
    fn trace_of(&self, pane: &str) -> Vec<Span<'static>> {
        match self.trace.get(pane) {
            Some(t) => graph::spark_hued(t, TRACE_CELLS, &self.pal.graph),
            None => vec![Span::raw(" ".repeat(TRACE_CELLS))],
        }
    }

    /// The CPU graph: a rule, a header carrying the one number, and the plot.
    ///
    /// The point of it is the same as the spinner's — something on screen that
    /// moves when the swarm is working — except this one says how much of the
    /// machine the swarm is actually using. Five agents all compiling look
    /// identical in the tree above and nothing like each other here.
    fn draw_cpu(&self, f: &mut Frame, rect: Rect) {
        let w = rect.width as usize;
        if rect.height == 0 || w == 0 {
            return;
        }
        let p = &self.pal;
        let ms = self.cfg.animate.then(icons::now_ms);
        // The gauge sits over the rule, the last thing under the tree before
        // the machine section opens: the number that says whether the box is
        // about to stop, then the line, then the picture of how hard it is
        // going.
        let mut lines = vec![];
        if let Some(v) = self.mem_load() {
            lines.push(self.gauge(v, w, ms));
        }
        lines.push(Line::from(Span::styled("─".repeat(w), Style::default().fg(p.line))));
        let rows = (rect.height as usize).saturating_sub(lines.len() + 1);
        if rows == 0 {
            f.render_widget(Paragraph::new(lines).style(p.base()), rect);
            return;
        }
        let load = self.cpu.load();
        let pct = format!("{:.0}% ", load * 100.0);
        let gap = w.saturating_sub(4 + pct.chars().count());
        lines.push(Line::from(vec![
            Span::styled(" cpu", Style::default().fg(p.text).add_modifier(Modifier::BOLD)),
            Span::raw(" ".repeat(gap)),
            // The number is the part you read from across the room, so it
            // carries the heat colour and the weight; the lines under it
            // are the part you read when the number surprises you.
            Span::styled(pct, Style::default().fg(p.heat(load)).add_modifier(Modifier::BOLD)),
        ]));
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

    /// The memory gauge: ` ram ⠶⠶⠶⠶⠶⠶⠖⠂⠐       62%`, a band of dots.
    ///
    /// Not a bar with a level on it. The fill is solid dots for the first
    /// half of what is used and then thins out — each cell fewer dots than
    /// the last, chosen at random — until it fizzes to nothing at the level,
    /// the way a halftone fades. Only the middle two dot rows of each cell
    /// are used, so it is a slim band through its row, not a block of it. The dither is re-rolled every `FIZZ_MS`, so
    /// the solid part holds still and the edge shimmers like static: a bar
    /// that is visibly live without a number ticking, and one that says
    /// *pressure* the way a rule with a half-cell on the end never did. Past
    /// the red line the whole field breathes on the beat every other cue in
    /// the pane breathes on, because a machine about to swap wants the same
    /// thing an agent stuck on a prompt wants. `animate = false` freezes the
    /// dither on one roll.
    ///
    /// It wears the CPU graph's colours, not the heat colour — the number at
    /// the end carries that. The solid body runs through `theme.graph` in
    /// bands from left to right, so a fuller machine shows more of the
    /// palette, and every fringe cell picks its own colour from the same list
    /// on every roll, so the edge sparkles rather than merely thins. The
    /// graph under it is texture in those hues already; the gauge is the same
    /// texture, one row of it, with a level.
    fn gauge(&self, v: f32, w: usize, ms: Option<u128>) -> Line<'static> {
        let p = &self.pal;
        let pct = format!("{:>4}", format!("{:.0}%", v * 100.0));
        let cells = w.saturating_sub(GAUGE_LABEL.chars().count() + 1 + pct.chars().count() + 1);
        let heat = p.heat(v);
        let critical = v >= 0.85;
        let seed = ms.map_or(0, |ms| (ms / FIZZ_MS) as u64);
        let hues = &p.graph;
        let mut spans = vec![Span::styled(GAUGE_LABEL, Style::default().fg(p.dim))];
        for (x, d) in fizz(v, cells).into_iter().enumerate() {
            let ch = fizz_cell(d, x, seed);
            let hue = if critical {
                pulse(p.blocked, p.dim, ms)
            } else if d as usize >= BAND.len() {
                hues[x * hues.len() / cells.max(1)]
            } else {
                hues[(mix(seed ^ ((x as u64) << 32) ^ 0x5eed) % hues.len() as u64) as usize]
            };
            // Runs of one colour merge into one span, the way the graph's do.
            match spans.last_mut() {
                Some(last) if last.style.fg == Some(hue) => last.content.to_mut().push(ch),
                _ => spans.push(Span::styled(ch.to_string(), Style::default().fg(hue))),
            }
        }
        spans.push(Span::raw(" "));
        spans.push(Span::styled(pct, Style::default().fg(heat).add_modifier(Modifier::BOLD)));
        spans.push(Span::raw(" "));
        Line::from(spans)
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
        let dot = move |st: Option<Status>, waiting: bool, mark: &'static str, hue: Color| {
            Line::from(vec![
                Span::styled(
                    if waiting { icons::READY } else { " " },
                    Style::default().fg(pulse(p.of(st), p.dim, ms)),
                ),
                Span::styled(mark, Style::default().fg(hue)),
            ])
        };
        // Spaces hold still here as they do in the open tree, and wear their
        // own colour there as here; only agents turn, in their status hue.
        let mut lines: Vec<Line> =
            self.spaces.iter().enumerate().map(|(i, s)| dot(s.agg, s.waiting, Palette::still(s.agg), p.space_dot(i))).collect();
        lines.push(Line::raw(""));
        lines.extend(
            self.agents.iter().map(|a| dot(Some(a.status), a.waiting(), Palette::glyph(Some(a.status), ms), p.of(Some(a.status)))),
        );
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

const HELP: [&str; 33] = [
    " keys", "", " j/k   move", " enter go", " c     claim ready",
    " card  enter prompt · x retire",
    " tab   main pane", " n     new agent",
    " N     agent in new tab", " a/A   agent, named", " t     new tab, named",
    " T/R   name this tab", " s     spaces",
    " S     space, named", " p     space root", " d     dagr", " +     new menu", " m     menu",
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

/// `haus 3` as `("haus", Some("3"))`, `worker12` as `("worker", Some("12"))`,
/// `haus` as `("haus", None)`. The stem is what a squad shares and the digits
/// are which member this is; a name that is all digits, or nothing but a
/// separator before them, has no stem and is its own word.
fn stem(s: &str) -> (&str, Option<&str>) {
    let t = s.trim();
    let head = t.trim_end_matches(|c: char| c.is_ascii_digit());
    if head.len() == t.len() {
        return (t, None);
    }
    let base = head.trim_end_matches([' ', '-', '_', '#', '.', ':']);
    if base.is_empty() {
        return (t, None);
    }
    (base, Some(&t[head.len()..]))
}

/// `s` in at most `max` cells, an ellipsis standing in for what was cut.
fn fit(s: &str, max: usize) -> String {
    let n = s.chars().count();
    if n <= max {
        s.to_string()
    } else {
        s.chars().take(max.saturating_sub(1)).chain(std::iter::once('…')).collect()
    }
}

/// The strokes a card's border is drawn in, light and heavy. The beam runs
/// along these and nothing else, so a title sitting on the edge keeps its own
/// style. The rounded corners have no heavy form and keep their shape; only
/// their shade moves.
const STROKES: [(&str, &str); 6] = [("─", "━"), ("│", "┃"), ("╭", "╭"), ("╮", "╮"), ("╰", "╰"), ("╯", "╯")];

/// The beam: a short bright run travelling clockwise round a card's border
/// while the swarm works, the rest of the border dimmed behind it. Under the
/// head the stroke goes heavy, so the glint is a shape and not only a shade
/// and a terminal with no dim of its own still shows it move. `ms` is `None`
/// for a swarm at rest, or a sidebar with `animate = false`: the border then
/// rests dim and light the whole way round.
fn beam(buf: &mut Buffer, rect: Rect, borders: Borders, hue: Color, ms: Option<u128>) {
    let cells = perimeter(rect, borders);
    let n = cells.len();
    if n == 0 {
        return;
    }
    let head = ms.map(|ms| ((ms % BEAM_MS) as usize * n / BEAM_MS as usize) % n);
    let lit = Style::default().fg(hue).remove_modifier(Modifier::DIM);
    let dim = Style::default().fg(hue).add_modifier(Modifier::DIM);
    for (q, (x, y)) in cells.into_iter().enumerate() {
        let cell = &mut buf[(x, y)];
        let Some(&(light, heavy)) = STROKES.iter().find(|(l, h)| *l == cell.symbol() || *h == cell.symbol()) else {
            continue;
        };
        // How far behind the head this cell is, round the loop.
        let (sym, style) = match head.map(|h| (h + n - q) % n) {
            Some(0..=2) => (heavy, lit),
            Some(3..=6) => (light, lit),
            _ => (light, dim),
        };
        cell.set_symbol(sym).set_style(style);
    }
}

/// A rect's border cells clockwise from its top-left corner, only the sides
/// named in `borders`. A card with its head scrolled off starts the lap at
/// the top of its right wall, so the beam still runs the border it has.
fn perimeter(rect: Rect, borders: Borders) -> Vec<(u16, u16)> {
    if rect.width == 0 || rect.height == 0 {
        return vec![];
    }
    let (x0, y0) = (rect.x, rect.y);
    let (x1, y1) = (rect.x + rect.width - 1, rect.y + rect.height - 1);
    let mut out: Vec<(u16, u16)> = (x0..=x1).map(|x| (x, y0)).collect();
    out.extend((y0 + 1..=y1).map(|y| (x1, y)));
    if y1 > y0 {
        out.extend((x0..x1).rev().map(|x| (x, y1)));
    }
    if x1 > x0 {
        out.extend((y0 + 1..y1).rev().map(|y| (x0, y)));
    }
    out.retain(|&(x, y)| {
        (y == y0 && borders.contains(Borders::TOP))
            || (x == x1 && borders.contains(Borders::RIGHT))
            || (y == y1 && borders.contains(Borders::BOTTOM))
            || (x == x0 && borders.contains(Borders::LEFT))
    });
    // With no top edge the top-left corner is the last cell of the left
    // wall, not the first of a top row that is not there: the lap starts
    // down the right wall and climbs back to it.
    if !borders.contains(Borders::TOP) && out.first() == Some(&(x0, y0)) {
        out.rotate_left(1);
    }
    out
}

/// A swarm's age, in the few cells the foot has for it: `42s`, `4m`, `1h05`.
fn age(d: Duration) -> String {
    let s = d.as_secs();
    if s < 60 {
        format!("{s}s")
    } else if s < 3600 {
        format!("{}m", s / 60)
    } else {
        format!("{}h{:02}", s / 3600, (s % 3600) / 60)
    }
}

/// How many lines of a pane's screen moved between two polls: the lines that
/// differ in place, plus any the screen grew or shrank by. Output scrolling
/// past moves every line, so a stream reads as a spike; a spinner ticking
/// over in place reads as one.
fn churn(old: &[u64], new: &[u64]) -> usize {
    old.iter().zip(new).filter(|(a, b)| a != b).count() + old.len().abs_diff(new.len())
}

/// The dot height a churn count draws at, 1..=4: a floor for a screen that
/// held still, and the rest on a rough log scale — one line ticking is a
/// step up, a few is another, and a screen scrolling past is the ceiling.
fn level(churn: usize) -> u8 {
    match churn {
        0 => 1,
        1 => 2,
        2..=4 => 3,
        _ => 4,
    }
}

/// Which tree line the pulse has reached, `elapsed` after a prompt went out
/// down a card whose head is line `head` and foot line `foot`: the first
/// member on the first frame, the last member as `FIRED_MS` runs out, and
/// nothing once it has. The wall above the answer is lit too, so the pulse
/// fills the wall rather than crawling down it.
fn pulse_at(elapsed: Duration, head: usize, foot: usize) -> Option<usize> {
    let ms = elapsed.as_millis();
    if ms >= FIRED_MS || foot <= head + 1 {
        return None;
    }
    let members = foot - head - 1;
    let k = (ms * members as u128 / FIRED_MS) as usize;
    Some(head + 1 + k.min(members - 1))
}

/// The arc spinner frame for member `k` at wall-clock `ms`: one step behind
/// the member above it, so the column reads as a wave running down the card.
fn arc_frame(ms: Option<u128>, k: usize) -> &'static str {
    match ms {
        Some(ms) => {
            let t = (ms / (ARC_MS / ARC.len() as u128)) as usize;
            ARC[(t + ARC.len() - k % ARC.len()) % ARC.len()]
        }
        None => ARC[0],
    }
}

/// The dots of a braille cell the gauge is allowed to use: the two middle
/// rows of the four, so the field is a slim band through the row rather than
/// a block the full height of it. A row of text is the thinnest thing a
/// terminal draws, and this is the thinnest thing that fits inside one.
const BAND: [u8; 4] = [0x02, 0x10, 0x04, 0x20];
/// Every band dot lit: the solid body of the gauge.
const BAND_FULL: u8 = 0x02 | 0x10 | 0x04 | 0x20;

/// The dot density, 0..=4, of every cell of a `cells`-wide gauge showing a
/// 0..=1 share: solid to a little past half the level, then falling away to
/// nothing at it. The fall is steeper than linear so the fill keeps a body
/// and the fizz is a fringe on it rather than the whole bar going grey.
fn fizz(v: f32, cells: usize) -> Vec<u8> {
    let level = v.clamp(0.0, 1.0) * cells as f32;
    let solid = level * 0.55;
    let max = BAND.len() as f32;
    (0..cells)
        .map(|x| {
            let p = x as f32 + 0.5;
            if p <= solid {
                BAND.len() as u8
            } else if p < level {
                let t = (p - solid) / (level - solid);
                (max * (1.0 - t).powf(1.6)).round().clamp(1.0, max - 1.0) as u8
            } else {
                0
            }
        })
        .collect()
}

/// A braille cell with `density` of the band's dots lit, which dots decided
/// by `seed` and the cell's own column so no two cells roll the same pattern.
/// Full and empty cells need no roll, and stay still whatever the seed does.
fn fizz_cell(density: u8, x: usize, seed: u64) -> char {
    match density {
        0 => ' ',
        d if d as usize >= BAND.len() => char::from_u32(0x2800 + BAND_FULL as u32).unwrap_or(' '),
        d => {
            // Score every dot and light the highest-scoring `d` of them.
            let mut dots: Vec<(u64, u8)> = BAND
                .iter()
                .enumerate()
                .map(|(i, bit)| (mix(seed ^ ((x as u64) << 8) ^ ((i as u64) << 20)), *bit))
                .collect();
            dots.sort_unstable_by(|a, b| b.0.cmp(&a.0));
            let mask = dots.iter().take(d as usize).fold(0u8, |m, (_, bit)| m | bit);
            char::from_u32(0x2800 + mask as u32).unwrap_or(' ')
        }
    }
}

/// splitmix64's finaliser: enough scatter to dither with, no crate for it.
fn mix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9e3779b97f4a7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
    z ^ (z >> 31)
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
        follow: true,
        watch: HashMap::new(),
        notifier: None,
        seen: HashMap::new(),
        msg: None,
        overlay: Overlay::None,
        over_sel: 0,
        collapsed,
        icons: icons::mode(&cfg_icons),
        swarms: vec![],
        swarm_seen: HashMap::new(),
        swarm_since: HashMap::new(),
        lines: HashMap::new(),
        trace: HashMap::new(),
        scanned: HashSet::new(),
        tree: vec![],
        favicons: HashMap::new(),
        picks: vec![],
        fired: HashMap::new(),
        arm_kill: None,
        last_resize: Instant::now() - Duration::from_secs(5),
        lonely: 0,
        cpu: cpu::Meter::new(),
        mem: None,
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
    if app.cfg.mem {
        app.mem = mem::load();
    }
    app.refresh();
    // Claim the configured width straight away, so a changed `sidebar_width`
    // lands on every tab as its sidebar comes back rather than at the next resize.
    let _ = tmux::run(&["resize-pane", "-t", &app.me, "-x", &app.width().to_string()]);
    // And say so overhead: a sidebar that comes back collapsed needs the bar to
    // draw the strip's header rather than the open one's.
    app.tell_bar();

    let mut term = ratatui::init();
    let _ = crossterm::execute!(std::io::stdout(), crossterm::event::EnableMouseCapture);
    // Every key here is a single letter that does something — `n` starts an
    // agent, `x` kills a pane or a whole session. A paste is a string of those
    // letters, so a screenshot path dropped on the sidebar by mistake used to
    // start agents and kill sessions as fast as it could be read. With
    // bracketed paste on, tmux wraps a paste and it arrives as one event, and
    // none of it is run: it goes on whole to the agent it was dropped for.
    // See `App::hand_off`.
    let _ = crossterm::execute!(std::io::stdout(), crossterm::event::EnableBracketedPaste);
    let mut last = Instant::now();
    let mut last_save = Instant::now();
    let mut last_cpu = Instant::now();
    // When the last paste was thrown away. A paste that crossed the pty in
    // two reads is still one paste, so keys that trail in behind one for the
    // next beat go the same way rather than being replayed as typing.
    let mut hush = Instant::now() - Duration::from_secs(5);
    let result = loop {
        if let Err(e) = term.draw(|f| app.draw(f)) {
            break Err(e.to_string());
        }
        let poll = event::poll(Duration::from_millis(TICK_MS)).unwrap_or(false);
        if poll {
            match event::read() {
                Ok(Event::Key(k)) if k.kind != KeyEventKind::Release => {
                    // A terminal that does not bracket its pastes hands one over
                    // as a burst of keys, back to back on the pty. Nobody types
                    // three letters in the gap a paste leaves between two of
                    // them; a run that deep is a paste, and it is dropped whole.
                    // Either way it is text for an agent, not keys for here,
                    // and it goes on to one.
                    let burst = drain_burst(k);
                    if hush.elapsed() < Duration::from_millis(HUSH_MS) || is_paste(&burst) {
                        hush = Instant::now();
                        app.hand_off(&burst_text(&burst));
                    } else {
                        let mut quit = false;
                        for k in burst {
                            if !app.key(k.code, k.modifiers) { quit = true; break; }
                        }
                        if quit { break Ok(()); }
                    }
                }
                Ok(Event::Paste(text)) => {
                    hush = Instant::now();
                    app.hand_off(&text);
                }
                Ok(Event::Mouse(m)) => {
                    let s = term.size().unwrap_or_default();
                    match m.kind {
                        MouseEventKind::Down(MouseButton::Left) => app.click(m.column, m.row, s.width, s.height),
                        MouseEventKind::ScrollDown => app.wheel(m.row, s.width, s.height, WHEEL_ROWS),
                        MouseEventKind::ScrollUp => app.wheel(m.row, s.width, s.height, -WHEEL_ROWS),
                        _ => {}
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
        if (app.cfg.cpu || app.cfg.mem) && last_cpu.elapsed() >= Duration::from_millis(CPU_MS) {
            if app.cfg.cpu {
                app.cpu.tick();
            }
            if app.cfg.mem {
                app.mem = mem::load();
            }
            last_cpu = Instant::now();
        }
        // continuum's job: the roster on disk stays current while anyone is
        // attached, so a restart costs a `flokr snapshot restore`.
        if app.cfg.autosave && last_save.elapsed() >= Duration::from_secs(60) {
            crate::snapshot::autosave();
            last_save = Instant::now();
        }
    };
    let _ = crossterm::execute!(std::io::stdout(), crossterm::event::DisableBracketedPaste);
    let _ = crossterm::execute!(std::io::stdout(), crossterm::event::DisableMouseCapture);
    ratatui::restore();
    result
}

/// `first` plus every key that follows it within `BURST_GAP_MS`.
///
/// A paste crosses the pty in one write, or in a few a moment apart; a key
/// held down repeats no faster than every 15 ms, and fingers are slower
/// still. Waiting out the shorter gap gathers a paste that took two reads to
/// arrive into one burst, and `is_paste` says what the caller does with it:
/// drop the lot, or replay it in order so honest typing that landed while a
/// frame was drawing is not lost.
fn drain_burst(first: KeyEvent) -> Vec<KeyEvent> {
    let mut burst = vec![first];
    if !matches!(first.code, KeyCode::Char(_)) {
        return burst;
    }
    while event::poll(Duration::from_millis(BURST_GAP_MS)).unwrap_or(false) {
        match event::read() {
            Ok(Event::Key(k)) if k.kind != KeyEventKind::Release => burst.push(k),
            Ok(Event::Key(_)) | Ok(Event::Paste(_)) => {}
            _ => break,
        }
    }
    burst
}

/// Whether a burst of keys is a paste rather than typing.
///
/// Three keys in one burst is nobody's typing, with one exception: a key held
/// down repeats, and a run of the same movement key is someone leaning on `j`
/// to scroll, which is honoured. Any other run is handed on to the agent it
/// was dropped for rather than run, because every letter here does something
/// and a screenshot path dropped on the sidebar used to start agents and close
/// sessions as fast as it could be read.
fn is_paste(burst: &[KeyEvent]) -> bool {
    if burst.len() < PASTE_DEPTH {
        return false;
    }
    let first = burst[0].code;
    let held = burst.iter().all(|k| k.code == first);
    !(held && matches!(first, KeyCode::Char('j' | 'k')))
}

/// Where a paste that landed on the sidebar belongs, out of `panes`, the rest
/// of this tab: the agent you were last in, then any agent, then whatever pane
/// you were last in, then any pane at all. `last` says which one tmux has as
/// the pane focus came from. A drop is nearly always a screenshot for an
/// agent, so an agent wins over the shell split you happened to touch last.
fn drop_target<'a>(panes: &'a [Pane], last: &dyn Fn(&str) -> bool) -> Option<&'a Pane> {
    let main: Vec<&Pane> = panes.iter().filter(|p| !p.sidebar).collect();
    let agent = |p: &Pane| status::kind(p).is_some();
    main.iter()
        .find(|p| agent(p) && last(&p.pane_id))
        .or_else(|| main.iter().find(|p| agent(p)))
        .or_else(|| main.iter().find(|p| last(&p.pane_id)))
        .or_else(|| main.first())
        .copied()
}

/// A paste with its line endings as newlines, whichever way it crossed the pty:
/// an unbracketed drop of several files comes back from `burst_text` with `\r`.
fn drop_text(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// A burst of keys back as the text it was pasted as.
fn burst_text(burst: &[KeyEvent]) -> String {
    burst
        .iter()
        .filter_map(|k| match k.code {
            KeyCode::Char(c) => Some(c),
            KeyCode::Enter => Some('\r'),
            KeyCode::Tab => Some('\t'),
            _ => None,
        })
        .collect()
}

/// How many queued keys it takes for a burst to count as a paste.
const PASTE_DEPTH: usize = 3;
/// How long a burst waits for its next key before it is over.
const BURST_GAP_MS: u64 = 8;
/// How long after a dropped paste its stragglers are dropped too.
const HUSH_MS: u64 = 250;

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
    pub(super) fn app(cfg: Config, cpu: cpu::Meter) -> App {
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
            follow: true,
            watch: HashMap::new(),
            notifier: None,
            seen: HashMap::new(),
            msg: None,
            overlay: Overlay::None,
            over_sel: 0,
            collapsed: false,
            icons: Mode::Text,
            swarms: vec![],
            swarm_seen: HashMap::new(),
            swarm_since: HashMap::new(),
            lines: HashMap::new(),
            trace: HashMap::new(),
            scanned: HashSet::new(),
            tree: vec![],
            favicons: HashMap::new(),
            picks: vec![],
            fired: HashMap::new(),
            arm_kill: None,
            last_resize: Instant::now(),
            lonely: 0,
            cpu,
            mem: None,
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
        let a = App::geom(Rect { x: 0, y: 0, width: 26, height: 40 }, 3, 4, false);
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
        let short = App::geom(Rect { x: 0, y: 0, width: 26, height: 20 }, 3, 4, false);
        assert_eq!(short.cpu.height, 0);
        let tall = App::geom(Rect { x: 0, y: 0, width: 26, height: 20 }, 3, 0, false);
        assert_eq!(short.agents.height, tall.agents.height);
    }

    #[test]
    fn the_graph_switched_off_changes_nothing_above_it() {
        let on = App::geom(Rect { x: 0, y: 0, width: 26, height: 40 }, 2, 4, false);
        let off = App::geom(Rect { x: 0, y: 0, width: 26, height: 40 }, 2, 0, false);
        assert_eq!(off.cpu.height, 0);
        assert_eq!(on.spaces, off.spaces);
        // The rows the graph takes come out of the tree, and nowhere else.
        assert_eq!(on.agents.height + on.cpu.height, off.agents.height);
    }

    /// The agents tree rendered as plain text for a roster, one string per
    /// drawn line, starting on the tree's first row under the section header.
    fn tree_text(agents: Vec<AgentRow>, w: u16) -> Vec<String> {
        let mut a = app(Config { animate: false, ..Config::default() }, cpu::Meter::new());
        a.my_session = "utils".into();
        a.my_window = "@1".into();
        a.agents = agents;
        a.find_swarms();
        a.relayout();
        // Tall enough that the rule at the midpoint leaves the tree its rows.
        let h = (a.tree.len() as u16 + SECTION_TOP + 1) * 2 + 4;
        let mut term = Terminal::new(ratatui::backend::TestBackend::new(w, h)).expect("a terminal");
        term.draw(|f| a.draw(f)).expect("a frame");
        let buf = term.backend().buffer().clone();
        let rows: Vec<String> = (0..h)
            .map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>().trim_end().to_string())
            .collect();
        let head = rows.iter().position(|r| r == " agents").expect("the agents header");
        rows[head + SECTION_TOP as usize..].to_vec()
    }

    /// A working agent in `session`, tab `tab`, called `name`.
    fn squad(session: &str, window: &str, tab: &str, name: &str, st: Status) -> AgentRow {
        AgentRow {
            pane: Pane {
                session: session.into(),
                window_id: window.into(),
                window_name: tab.into(),
                name: name.into(),
                ..Default::default()
            },
            kind: "claude".into(),
            status: st,
            space: session.into(),
            tab: tab.into(),
            task: format!("task {name}"),
        }
    }

    #[test]
    fn a_stem_is_the_word_before_the_number() {
        assert_eq!(stem("haus 3"), ("haus", Some("3")));
        assert_eq!(stem("haus3"), ("haus", Some("3")));
        assert_eq!(stem("worker-12"), ("worker", Some("12")));
        assert_eq!(stem("haus"), ("haus", None));
        // All digits, or nothing but a separator before them: its own word.
        assert_eq!(stem("2024"), ("2024", None));
        assert_eq!(stem("#4"), ("#4", None));
    }

    #[test]
    fn churn_counts_the_lines_that_moved_and_levels_them_on_a_log_scale() {
        assert_eq!(churn(&[1, 2, 3], &[1, 2, 3]), 0);
        assert_eq!(churn(&[1, 2, 3], &[1, 9, 3]), 1);
        // A screen that scrolled by one moves every line and grows by one.
        assert_eq!(churn(&[1, 2, 3], &[2, 3, 4, 5]), 4);
        assert_eq!((level(0), level(1), level(3), level(40)), (1, 2, 3, 4));
    }

    #[test]
    fn an_age_fits_the_foot() {
        assert_eq!(age(Duration::from_secs(42)), "42s");
        assert_eq!(age(Duration::from_secs(4 * 60 + 59)), "4m");
        assert_eq!(age(Duration::from_secs(3600 + 5 * 60)), "1h05");
    }

    #[test]
    fn a_perimeter_runs_clockwise_and_keeps_only_the_sides_on_screen() {
        let r = Rect { x: 1, y: 2, width: 3, height: 3 };
        let all = perimeter(r, Borders::ALL);
        assert_eq!(all, vec![(1, 2), (2, 2), (3, 2), (3, 3), (3, 4), (2, 4), (1, 4), (1, 3)]);
        // Head scrolled off: the lap starts down the right wall.
        let open = perimeter(r, Borders::LEFT | Borders::RIGHT | Borders::BOTTOM);
        assert_eq!(open, vec![(3, 2), (3, 3), (3, 4), (2, 4), (1, 4), (1, 3), (1, 2)]);
        // A one-row card is its top edge and nothing twice.
        assert_eq!(perimeter(Rect { x: 0, y: 0, width: 2, height: 1 }, Borders::ALL), vec![(0, 0), (1, 0)]);
        assert!(perimeter(Rect { x: 0, y: 0, width: 0, height: 0 }, Borders::ALL).is_empty());
    }

    fn app_with(agents: Vec<AgentRow>) -> App {
        let mut a = app(Config::default(), cpu::Meter::new());
        a.my_session = "utils".into();
        a.my_window = "@1".into();
        a.agents = agents;
        a.find_swarms();
        a.relayout();
        a
    }

    #[test]
    fn three_working_in_a_space_fold_into_its_swarm() {
        let a = app_with(vec![
            squad("utils", "@1", "haus", "a", W),
            squad("utils", "@2", "haus 1", "b", W),
            squad("utils", "@3", "haus 2", "c", W),
        ]);
        assert_eq!(a.swarms.len(), 1);
        let sw = &a.swarms[0];
        assert_eq!(sw.stem, "utils");
        assert_eq!(sw.members, vec![0, 1, 2]);
        // Numbered tabs fold to the word they share on the foot.
        assert_eq!((sw.tab.as_str(), sw.tabs, sw.here), ("haus", 3, Some(0)));
        assert_eq!(sw.kind.as_deref(), Some("claude"));
        // A head, three members, a foot — and nothing else.
        assert_eq!(a.tree.len(), 5);
        assert!(matches!(a.tree[0], Node::Swarm { .. }));
        assert!(matches!(a.tree[4], Node::SwarmFoot { .. }));
    }

    #[test]
    fn a_swarm_sits_above_every_loose_agent() {
        let a = app_with(vec![
            squad("api", "@7", "srv", "x", Idle),
            squad("utils", "@1", "docs", "d", Idle),
            squad("utils", "@2", "haus", "a", W),
            squad("utils", "@3", "haus 1", "b", W),
            squad("utils", "@4", "haus 2", "c", W),
        ]);
        // The card first, unindented, though its space's agents come second
        // in the roster; then the loose agents, one header a space.
        assert!(matches!(a.tree[0], Node::Swarm { indent: 0, .. }));
        assert!(matches!(a.tree[4], Node::SwarmFoot { .. }));
        assert!(matches!(&a.tree[5], Node::Group { label, .. } if label == "api"));
        assert!(matches!(a.tree[6], Node::Agent { row: 0, indent: 1 }));
        // Under a space header each agent wears only its tab tag.
        assert!(matches!(a.tree[7], Node::Tag { row: 0, space: false, last: true, .. }));
        assert!(matches!(&a.tree[8], Node::Group { label, .. } if label == "utils"));
        assert!(matches!(a.tree[9], Node::Agent { row: 1, indent: 1 }));
        assert_eq!(a.picks[0], Pick::Swarm(0));
    }

    #[test]
    fn two_working_is_a_pair_not_a_swarm() {
        let a = app_with(vec![
            squad("utils", "@1", "haus", "a", W),
            squad("utils", "@2", "haus 1", "b", W),
            squad("utils", "@3", "haus 2", "c", Idle),
        ]);
        assert!(a.swarms.is_empty());
        // Three agents on their own: a row and two tags each.
        assert_eq!(a.tree.len(), 9);
        assert!(matches!(a.tree[0], Node::Agent { .. }));
    }

    #[test]
    fn a_member_that_stops_falls_out_onto_its_own_row() {
        let a = app_with(vec![
            squad("utils", "@1", "api", "a", W),
            squad("utils", "@1", "api", "b", W),
            squad("utils", "@2", "docs", "c", W),
            squad("utils", "@2", "docs", "d", Idle),
        ]);
        assert_eq!(a.swarms.len(), 1);
        assert_eq!(a.swarms[0].members, vec![0, 1, 2]);
        // Tabs with nothing in common are counted on the foot.
        assert_eq!(a.swarms[0].tab, "2 tabs");
        // The idle one is drawn after the card, as an agent.
        assert_eq!(a.tree.len(), 5 + 3);
        assert!(matches!(a.tree[5], Node::Agent { row: 3, .. }));
    }

    #[test]
    fn a_member_holds_its_place_through_one_dropped_frame() {
        let mut a = app_with(vec![
            squad("utils", "@1", "haus", "a", W),
            squad("utils", "@2", "haus 1", "b", W),
            squad("utils", "@3", "haus 2", "c", W),
        ]);
        assert_eq!(a.swarms.len(), 1);
        a.agents[1].status = Idle;
        a.find_swarms();
        assert_eq!(a.swarms[0].members, vec![0, 1, 2], "one idle poll is a redraw, not a finish");
        // Long enough ago, and it is out — and two are not a swarm.
        for at in a.swarm_seen.values_mut() {
            *at -= SWARM_GRACE + Duration::from_secs(1);
        }
        a.find_swarms();
        assert!(a.swarms.is_empty());
    }

    #[test]
    fn a_space_is_a_boundary() {
        // Four working agents, two to a space: two pairs, no swarm.
        let a = app_with(vec![
            squad("utils", "@1", "haus", "a", W),
            squad("utils", "@2", "haus 1", "b", W),
            squad("other", "@3", "haus", "c", W),
            squad("other", "@4", "haus 1", "d", W),
        ]);
        assert!(a.swarms.is_empty());
    }

    #[test]
    fn a_swarm_draws_as_a_card() {
        let out = tree_text(
            vec![
                squad("utils", "@1", "haus", "a", W),
                squad("utils", "@2", "haus 1", "b", W),
                squad("utils", "@3", "haus 2", "c", W),
            ],
            26,
        );
        // The head is the top edge: the space on the left, the logo once on
        // the right, and the edge unbroken between them. The card is what the selection rests on
        // first, before its members.
        assert_eq!(out[0], "╭ ⬢ utils ──────────── § ╮");
        // Members sit between the walls with the arc mark, the task, and
        // room for a trace that has no samples yet. None is selected: the
        // card is.
        assert_eq!(out[1], "│ ◜ task a               │");
        assert_eq!(out[2], "│ ◜ task b               │");
        assert_eq!(out[3], "│ ◜ task c               │");
        // The foot is the bottom edge: the tab with its counter, and the age.
        assert_eq!(out[4], "╰ ▫ haus ▪▫▫ ──────── 0s ╯");
    }

    #[test]
    fn the_card_comes_before_its_members_in_the_pick_order() {
        let mut a = app_with(vec![
            squad("utils", "@1", "haus", "a", W),
            squad("utils", "@2", "haus 1", "b", W),
            squad("utils", "@3", "haus 2", "c", W),
            squad("utils", "@4", "docs", "d", Idle),
        ]);
        assert_eq!(a.picks, vec![Pick::Swarm(0), Pick::Agent(0), Pick::Agent(1), Pick::Agent(2), Pick::Agent(3)]);
        // Resting on the card: no agent, the swarm.
        assert_eq!(a.sel, 0);
        assert_eq!(a.sel_swarm(), Some(0));
        assert!(a.sel_agent().is_none());
        // `j` steps into the first member; the card's target for a new agent
        // is that member's pane.
        a.key(KeyCode::Char('j'), KeyModifiers::NONE);
        assert_eq!(a.sel_agent_index(), Some(0));
        assert_eq!(a.sel_swarm(), None);
        a.key(KeyCode::Char('k'), KeyModifiers::NONE);
        assert_eq!(a.sel_swarm(), Some(0));
        // The loose agent after the card is reachable past the members.
        a.key(KeyCode::Char('G'), KeyModifiers::NONE);
        assert_eq!(a.sel_agent_index(), Some(3));
    }

    #[test]
    fn a_selected_member_survives_the_card_forming_around_it() {
        let mut a = app_with(vec![
            squad("utils", "@1", "haus", "a", W),
            squad("utils", "@2", "haus 1", "b", Idle),
            squad("utils", "@3", "haus 2", "c", W),
        ]);
        a.sel = a.pick_of_agent(2);
        // The middle one starts working: three fold, and the selection is
        // still on the same agent, now inside the card.
        a.agents[1].status = W;
        a.find_swarms();
        a.relayout();
        assert_eq!(a.swarms.len(), 1);
        assert_eq!(a.sel_agent_index(), Some(2));
    }

    #[test]
    fn retiring_a_card_takes_two_presses() {
        let mut a = app_with(vec![
            squad("utils", "@1", "haus", "a", W),
            squad("utils", "@2", "haus 1", "b", W),
            squad("utils", "@3", "haus 2", "c", W),
        ]);
        assert_eq!(a.sel_swarm(), Some(0));
        a.retire_swarm(0);
        // Armed, and said so; nothing has been killed.
        assert!(matches!(&a.arm_kill, Some((k, _)) if k == "utils"));
        assert_eq!(a.msg.as_ref().map(|m| m.0.as_str()), Some("x again retires 3 agents"));
        // A stale arm is a fresh first press.
        a.arm_kill = Some(("utils".into(), Instant::now() - Duration::from_secs(ARM_SECS + 1)));
        a.retire_swarm(0);
        assert!(matches!(&a.arm_kill, Some((_, at)) if at.elapsed() < Duration::from_secs(1)));
    }

    #[test]
    fn the_pulse_runs_the_wall_from_head_to_foot_and_goes_out() {
        // A card on lines 2..=6: head 2, members 3, 4, 5, foot 6.
        assert_eq!(pulse_at(Duration::ZERO, 2, 6), Some(3));
        assert_eq!(pulse_at(Duration::from_millis(FIRED_MS as u64 / 2), 2, 6), Some(4));
        assert_eq!(pulse_at(Duration::from_millis(FIRED_MS as u64 - 1), 2, 6), Some(5));
        assert_eq!(pulse_at(Duration::from_millis(FIRED_MS as u64), 2, 6), None);
        // A card with nobody in it has no wall to run.
        assert_eq!(pulse_at(Duration::ZERO, 2, 3), None);
    }

    #[test]
    fn a_picked_card_lights_its_head_and_says_what_it_takes() {
        let mut a = app(Config { animate: false, ..Config::default() }, cpu::Meter::new());
        a.my_session = "utils".into();
        a.my_window = "@1".into();
        a.agents = vec![
            squad("utils", "@1", "haus", "a", W),
            squad("utils", "@2", "haus 1", "b", W),
            squad("utils", "@3", "haus 2", "c", W),
        ];
        a.find_swarms();
        a.relayout();
        let mut term = Terminal::new(ratatui::backend::TestBackend::new(26, 24)).expect("a terminal");
        term.draw(|f| a.draw(f)).expect("a frame");
        let buf = term.backend().buffer().clone();
        let text = |y: u16| (0..26).map(|x| buf[(x, y)].symbol()).collect::<String>().trim_end().to_string();
        let head = (0..24).find(|y| text(*y).starts_with("╭ ⬢ utils")).expect("a card head");
        // The head title is in the selection's hue, reversed, like the focused tab.
        let cell = &buf[(2, head)];
        assert_eq!(cell.symbol(), "⬢");
        assert!(cell.style().add_modifier.contains(Modifier::REVERSED));
        assert_eq!(cell.style().fg, Some(a.pal.accent));
        // And the bottom line says what the card takes.
        assert_eq!(text(23), " enter prompt · x retire");
        // Step into a member: the hint goes, the head's hue comes back.
        a.key(KeyCode::Char('j'), KeyModifiers::NONE);
        term.draw(|f| a.draw(f)).expect("a frame");
        let buf = term.backend().buffer().clone();
        assert!(!buf[(2, head)].style().add_modifier.contains(Modifier::REVERSED));
        assert_eq!((0..26).map(|x| buf[(x, 23)].symbol()).collect::<String>().trim_end(), "");
    }

    #[test]
    fn a_member_wears_its_own_trace() {
        let mut a = app(Config { animate: false, ..Config::default() }, cpu::Meter::new());
        a.my_session = "utils".into();
        a.my_window = "@1".into();
        let mut agents = vec![
            squad("utils", "@1", "haus", "a", W),
            squad("utils", "@2", "haus 1", "b", W),
            squad("utils", "@3", "haus 2", "c", W),
        ];
        for (i, r) in agents.iter_mut().enumerate() {
            r.pane.pane_id = format!("%{i}");
        }
        a.agents = agents;
        // Eight polls of the first: still, then a spike, then ticking over.
        a.trace.insert("%0".into(), vec![1, 1, 1, 4, 4, 2, 2, 2]);
        // Three of the second: the trace grows in from the right edge.
        a.trace.insert("%1".into(), vec![2, 3, 4]);
        a.find_swarms();
        a.relayout();
        // On the first member, as the card's members are read one at a time.
        a.sel = a.pick_of_agent(0);
        let mut term = Terminal::new(ratatui::backend::TestBackend::new(26, 20)).expect("a terminal");
        term.draw(|f| a.draw(f)).expect("a frame");
        let buf = term.backend().buffer().clone();
        let row = |y: u16| (0..26).map(|x| buf[(x, y)].symbol()).collect::<String>();
        let head = (0..20).find(|y| row(*y).trim_end() == " agents").expect("the agents header") + SECTION_TOP;
        assert_eq!(row(head + 1), "▌ ◜ task a           ⣀⣸⣧⣤│");
        assert_eq!(row(head + 2), "│ ◜ task b             ⢠⣾│");
        assert_eq!(row(head + 3), "│ ◜ task c               │");
    }

    #[test]
    fn the_field_is_solid_then_fizzes_out_at_the_level() {
        let d = fizz(0.5, 20);
        // Solid to past half the level, thinning after, nothing beyond it.
        assert_eq!(&d[..6], &[4, 4, 4, 4, 4, 4]);
        assert!(d[6..10].windows(2).all(|w| w[0] >= w[1]), "{d:?}");
        assert!(d[6..10].iter().all(|x| (1..4).contains(x)), "{d:?}");
        assert!(d[10..].iter().all(|x| *x == 0), "{d:?}");
        assert!(fizz(0.0, 20).iter().all(|x| *x == 0));
        assert_eq!(fizz(1.0, 20)[0], 4);
    }

    #[test]
    fn a_cell_lights_exactly_its_density_and_rolls_with_the_seed() {
        let dots = |c: char| (c as u32 - 0x2800).count_ones();
        // Solid is the two middle rows lit, never the whole cell.
        assert_eq!(fizz_cell(4, 3, 1), '⠶');
        assert_eq!(fizz_cell(0, 3, 1), ' ');
        for d in 1..4u8 {
            let c = fizz_cell(d, 3, 1);
            assert_eq!(dots(c), d as u32);
            // And a fizzing cell only ever lights band dots.
            assert_eq!((c as u32 - 0x2800) as u8 & !BAND_FULL, 0, "{c}");
        }
        // A new seed is a new pattern; a new column is too.
        let a: Vec<char> = (0..40).map(|seed| fizz_cell(2, 3, seed)).collect();
        assert!(a.windows(2).any(|w| w[0] != w[1]));
        assert!((0..40).any(|x| fizz_cell(2, x, 1) != fizz_cell(2, 0, 1)));
        // But the same roll is the same picture: nothing shivers between
        // two frames on one seed.
        assert_eq!(fizz_cell(2, 3, 7), fizz_cell(2, 3, 7));
    }

    #[test]
    fn the_gauge_draws_over_the_cpu_line() {
        let mut a = app(Config { animate: false, ..Config::default() }, cpu::Meter::seeded(vec![vec![0.0; 40]]));
        a.mem = Some(0.5);
        let out = drawn(&a, 26, 7);
        // The gauge rides above the rule, and the cpu line sits under it.
        assert_eq!(out[1], "─".repeat(26));
        // ` ram ` + 15 cells + ` ` + ` 50%` + ` `: solid dots, a fizz, then
        // nothing, and the number at the end.
        let row = &out[0];
        assert!(row.starts_with(" ram ⠶⠶⠶⠶"), "{row:?}");
        assert!(row.ends_with("50%"), "{row:?}");
        assert_eq!(row.chars().count(), 25);
        let field: Vec<char> = row.chars().skip(5).take(15).collect();
        assert!(field[8..].iter().all(|c| *c == ' '), "{field:?}");
        assert_eq!(out[2], " cpu                   0%");
        // With the gauge off the block is the graph alone, as it was.
        a.cfg.mem = false;
        let out = drawn(&a, 26, 6);
        assert_eq!(out[0], "─".repeat(26));
        assert_eq!(out[1], " cpu                   0%");
    }

    #[test]
    fn the_gauge_takes_one_row_over_the_graph() {
        let with = App::geom(Rect { x: 0, y: 0, width: 26, height: 40 }, 3, 4, true);
        let without = App::geom(Rect { x: 0, y: 0, width: 26, height: 40 }, 3, 4, false);
        assert_eq!(with.cpu.height, without.cpu.height + 1);
        // With the graph off the gauge still has its row, over a rule.
        assert_eq!(App::geom(Rect { x: 0, y: 0, width: 26, height: 40 }, 3, 0, true).cpu.height, 2);
        // Too short for the picture, tall enough for the number.
        assert_eq!(App::geom(Rect { x: 0, y: 0, width: 26, height: 22 }, 3, 4, true).cpu.height, 2);
    }

    /// How long one frame costs, on a roster the size a swarm actually has.
    /// Not a test of anything: `cargo test --release -- --ignored frame_cost
    /// --nocapture` prints it.
    #[test]
    #[ignore]
    fn frame_cost() {
        let mut a = app(Config::default(), cpu::Meter::seeded((0..10).map(|c| vec![c as f32 / 10.0; 60]).collect()));
        a.mem = Some(0.6);
        a.my_session = "utils".into();
        a.my_window = "@1".into();
        a.spaces = (0..3)
            .map(|i| SpaceRow { name: format!("s{i}"), waiting: false, label: format!("space {i}"), branch: "main".into(), agg: Some(W), tabs: 3, here: Some(1), icon: None })
            .collect();
        let mut agents = vec![];
        for i in 0..6 {
            let mut r = squad(if i < 3 { "utils" } else { "other" }, &format!("@{i}"), &format!("tab {i}"), &format!("w{i}"), if i % 2 == 0 { W } else { Idle });
            r.pane.pane_id = format!("%{i}");
            agents.push(r);
        }
        a.agents = agents;
        a.find_swarms();
        a.relayout();
        let mut term = Terminal::new(ratatui::backend::TestBackend::new(26, 50)).expect("a terminal");
        let n = 2000;
        let t = Instant::now();
        for _ in 0..n {
            term.draw(|f| a.draw(f)).expect("a frame");
        }
        let per = t.elapsed() / n;
        let t = Instant::now();
        for _ in 0..n {
            a.find_swarms();
            a.relayout();
        }
        let tree = t.elapsed() / n;
        eprintln!("FRAME draw={per:?} tree={tree:?}");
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

    fn keys(s: &str) -> Vec<KeyEvent> {
        s.chars().map(|c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)).collect()
    }

    #[test]
    fn dropped_files_stay_one_per_line() {
        assert_eq!(drop_text("/a b.png\r/c.png"), "/a b.png\n/c.png");
        assert_eq!(drop_text("/a.png\r\n/b.png"), "/a.png\n/b.png");
        assert_eq!(drop_text("/a.png\n/b.png"), "/a.png\n/b.png");
    }

    #[test]
    fn a_dropped_path_is_a_paste_and_a_held_key_is_not() {
        // The case that started it: a screenshot dropped on the sidebar.
        assert!(is_paste(&keys("/Users/andrewhunter/Desktop/Screenshot 2026-09-22 at 8.44.01 PM.png ")));
        assert!(is_paste(&keys("nxq")));
        // Two keys that landed while a frame drew are typing.
        assert!(!is_paste(&keys("jn")));
        assert!(!is_paste(&keys("x")));
        // Leaning on j to scroll is honoured; leaning on x is not.
        assert!(!is_paste(&keys("jjjjjj")));
        assert!(!is_paste(&keys("kkk")));
        assert!(is_paste(&keys("xxx")));
        assert!(is_paste(&keys("nnn")));
    }

    #[test]
    fn a_drop_on_the_sidebar_goes_to_the_agent_in_its_tab() {
        let pane = |id: &str, command: &str, sidebar: bool| Pane {
            pane_id: id.into(),
            command: command.into(),
            sidebar,
            ..Default::default()
        };
        let tab = vec![pane("%1", "", true), pane("%2", "zsh", false), pane("%3", "claude", false), pane("%4", "omp", false)];
        let id = |last: &str| drop_target(&tab, &|p| p == last).map(|p| p.pane_id.clone());
        // The agent you were last in, over the other one.
        assert_eq!(id("%4").as_deref(), Some("%4"));
        // Came from the shell split: the screenshot is still for an agent.
        assert_eq!(id("%2").as_deref(), Some("%3"));
        // Never back into the sidebar itself.
        let alone = vec![pane("%1", "", true), pane("%2", "zsh", false)];
        assert_eq!(drop_target(&alone, &|_| false).map(|p| p.pane_id.as_str()), Some("%2"));
        assert!(drop_target(&alone[..1], &|_| true).is_none());
        // A path that came in as keys goes on as the same text.
        let path = "/Users/me/Desktop/Screenshot 2026-09-24 at 12.38.57 AM.png";
        assert_eq!(burst_text(&keys(path)), path);
    }

    #[test]
    fn the_wheel_scrolls_the_tree_and_the_keys_take_it_back() {
        // Ten loose agents in a pane too short to show them all.
        let mut a = app(Config { animate: false, ..Config::default() }, cpu::Meter::new());
        a.my_session = "utils".into();
        a.my_window = "@1".into();
        a.agents = (0..10).map(|i| squad("utils", &format!("@{i}"), &format!("t{i}"), &format!("a{i}"), Idle)).collect();
        a.find_swarms();
        a.relayout();
        let (w, h) = (26u16, 16u16);
        let draw = |a: &mut App| {
            let mut term = Terminal::new(ratatui::backend::TestBackend::new(w, h)).expect("a terminal");
            term.draw(|f| a.draw(f)).expect("a frame");
        };
        draw(&mut a);
        assert_eq!(a.agent_scroll, 0);
        let g = App::geom(Rect { x: 0, y: 0, width: w, height: h }, a.spaces.len(), a.cpu_rows(), a.mem_load().is_some());
        let rows = Areas::body(g.agents, SECTION_TOP).height as usize;
        assert!(a.tree.len() > rows, "the tree must overflow for the wheel to have somewhere to go");
        // A notch down over the tree moves it, and the next frame leaves it there.
        a.wheel(g.agents.y + 1, w, h, 1);
        assert_eq!(a.agent_scroll, 1);
        draw(&mut a);
        assert_eq!(a.agent_scroll, 1);
        assert_eq!(a.sel, 0, "the wheel does not move the selection");
        // It stops at the end, and a notch up comes back.
        a.wheel(g.agents.y + 1, w, h, 100);
        assert_eq!(a.agent_scroll, a.tree.len() - rows);
        a.wheel(g.agents.y + 1, w, h, -1);
        assert_eq!(a.agent_scroll, a.tree.len() - rows - 1);
        // A notch over the spaces leaves the tree alone.
        let was = a.agent_scroll;
        a.wheel(g.spaces.y, w, h, -1);
        assert_eq!(a.agent_scroll, was);
        // A key that moves the selection pulls it back on screen: no further
        // than it has to, but the selected row is inside the window.
        a.key(KeyCode::Char('j'), KeyModifiers::NONE);
        draw(&mut a);
        let (top, bot) = a.agent_block(a.sel_agent_index().expect("an agent selected"));
        assert!(a.agent_scroll <= top && bot < a.agent_scroll + rows, "scroll {} rows {} block {top}..{bot}", a.agent_scroll, rows);
        assert!(a.agent_scroll < was);
        // And `g` with the selection already at the top still shows the top.
        a.key(KeyCode::Char('g'), KeyModifiers::NONE);
        draw(&mut a);
        a.wheel(g.agents.y + 1, w, h, 3);
        draw(&mut a);
        assert_eq!(a.agent_scroll, 3);
        a.key(KeyCode::Char('g'), KeyModifiers::NONE);
        draw(&mut a);
        assert_eq!(a.agent_scroll, 0);
    }

    #[test]
    fn closing_a_space_takes_two_presses() {
        let mut a = app_with(vec![]);
        a.spaces = vec![SpaceRow { name: "utils".into(), waiting: false, label: "utils".into(), branch: "main".into(), agg: None, tabs: 1, here: Some(0), icon: None }];
        a.relayout();
        a.sel = 0;
        assert!(a.sel_space().is_some());
        a.kill_selected();
        // Armed, and said so; the session is still there.
        assert!(matches!(&a.arm_kill, Some((k, _)) if k == "space utils"));
        assert_eq!(a.msg.as_ref().map(|m| m.0.as_str()), Some("x again closes space utils"));
        // A stale arm is a fresh first press.
        a.arm_kill = Some(("space utils".into(), Instant::now() - Duration::from_secs(ARM_SECS + 1)));
        a.kill_selected();
        assert!(matches!(&a.arm_kill, Some((_, at)) if at.elapsed() < Duration::from_secs(1)));
    }

    #[test]
    fn a_favicon_takes_the_slot_and_names_stay_in_one_column() {
        let mut a = app_with(vec![]);
        let mark = favicon::Mark { cells: vec![('\u{28ff}', (200, 120, 255)); favicon::COLS], under: vec![], ground: None };
        a.spaces = vec![
            SpaceRow { name: "haj".into(), waiting: false, label: "haj".into(), branch: "main".into(), agg: None, tabs: 2, here: Some(0), icon: Some(mark) },
            SpaceRow { name: "ouro".into(), waiting: false, label: "ouro".into(), branch: String::new(), agg: None, tabs: 1, here: None, icon: None },
        ];
        a.relayout();
        let mut term = Terminal::new(ratatui::backend::TestBackend::new(26, 30)).expect("a terminal");
        term.draw(|f| a.draw(f)).expect("a frame");
        let buf = term.backend().buffer().clone();
        let row = |y: u16| (0..26).map(|x| buf[(x, y)].symbol()).collect::<String>();
        // A blank row under the header, so the first mark does not crowd it.
        assert_eq!(row(0).trim(), "", "{:?}", row(0));
        assert!(row(1).starts_with("▌⣿⣿ haj "), "{:?}", row(1));
        assert!(row(2).starts_with("▌   ▪▫ main"), "{:?}", row(2));
        assert!(row(3).starts_with("  · ouro"), "{:?}", row(3));
        assert!(row(4).starts_with("    ▫"), "{:?}", row(4));
        // The icon wears the space's theme colour, not its own.
        assert_eq!(buf[(1, 1)].fg, a.pal.space_dot(0));
    }

    #[test]
    fn a_two_line_mark_finishes_on_the_tab_row() {
        let mut a = app_with(vec![]);
        let line = |s: &str| s.chars().map(|c| (c, (235, 235, 235))).collect::<Vec<_>>();
        let mark = favicon::Mark { cells: line("⠰⠆⠶"), under: line("⠘⠃⠑"), ground: None };
        a.spaces = vec![
            SpaceRow { name: "evolve".into(), waiting: false, label: "evolve".into(), branch: "main".into(), agg: None, tabs: 2, here: Some(0), icon: Some(mark) },
            SpaceRow { name: "ouro".into(), waiting: false, label: "ouro".into(), branch: String::new(), agg: None, tabs: 1, here: None, icon: None },
        ];
        a.relayout();
        let mut term = Terminal::new(ratatui::backend::TestBackend::new(26, 30)).expect("a terminal");
        term.draw(|f| a.draw(f)).expect("a frame");
        let buf = term.backend().buffer().clone();
        let row = |y: u16| (0..26).map(|x| buf[(x, y)].symbol()).collect::<String>();
        assert!(row(1).starts_with("▌⠰⠆⠶ evolve"), "{:?}", row(1));
        assert!(row(2).starts_with("▌⠘⠃⠑ ▪▫ main"), "{:?}", row(2));
        // A space without one still lines up under it.
        assert!(row(3).starts_with("   · ouro"), "{:?}", row(3));
        assert_eq!(buf[(3, 2)].fg, a.pal.space_dot(0));
    }
}


#[cfg(test)]
mod frames {
    //! Not tests: `cargo test -- --ignored frames --nocapture` prints the
    //! swarm card as the sidebar would draw it, for looking at.
    use super::*;
    use Status::{Idle, Working as W};

    fn row_of(a: &mut App, w: u16, h: u16) -> Vec<String> {
        let mut term = Terminal::new(ratatui::backend::TestBackend::new(w, h)).expect("a terminal");
        term.draw(|f| a.draw(f)).expect("a frame");
        let buf = term.backend().buffer().clone();
        (0..h).map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>()).collect()
    }

    fn agent(session: &str, window: &str, tab: &str, name: &str, kind: &str, st: Status, id: &str) -> AgentRow {
        let mut r = AgentRow {
            pane: Pane { session: session.into(), window_id: window.into(), window_name: tab.into(), ..Default::default() },
            kind: kind.into(),
            status: st,
            space: session.into(),
            tab: tab.into(),
            task: name.into(),
        };
        r.pane.pane_id = id.into();
        r
    }

    fn show(title: &str, a: &mut App, w: u16, h: u16) {
        eprintln!("── {title} ({w}x{h})");
        for r in row_of(a, w, h) {
            eprintln!("|{r}|");
        }
    }

    #[test]
    #[ignore]
    fn frames() {
        let mut a = super::tests::app(Config::default(), cpu::Meter::new());
        a.my_session = "utils".into();
        a.my_window = "@1".into();
        a.spaces = vec![SpaceRow { name: "utils".into(), waiting: false, label: "utils".into(), branch: "main".into(), agg: Some(W), tabs: 3, here: Some(0), icon: None }];
        a.agents = vec![
            agent("utils", "@1", "haus", "Agent swarm condenser", "claude", W, "%1"),
            agent("utils", "@2", "haus 1", "Gotop integration", "claude", W, "%2"),
            agent("utils", "@3", "haus 2", "Privacy policy page", "claude", W, "%3"),
            agent("utils", "@3", "haus 2", "Fix the flaky test", "claude", W, "%4"),
        ];
        a.trace.insert("%1".into(), vec![1, 1, 2, 4, 4, 3, 2, 2]);
        a.trace.insert("%2".into(), vec![2, 2, 2, 2, 2, 2, 2, 2]);
        a.trace.insert("%3".into(), vec![4, 1, 4, 1, 4, 1, 4, 1]);
        a.trace.insert("%4".into(), vec![3, 4]);
        a.sel = 2; // second member
        a.find_swarms();
        a.relayout();
        for _ in 0..3 {
            show("uniform, 4 members, second picked", &mut a, 26, 30);
            std::thread::sleep(Duration::from_millis(400));
        }
        show("wide", &mut a, 34, 30);
        show("narrow", &mut a, 18, 30);
        show("tiny", &mut a, 14, 30);
        // Mixed harnesses, two spaces: the card on top, logos on the rows,
        // and the loose agent under it.
        a.agents[1].kind = "codex".into();
        a.agents[3].status = Idle;
        a.agents.push(agent("other", "@9", "api", "Review the PR", "claude", W, "%9"));
        a.find_swarms();
        a.relayout();
        show("mixed kinds, two spaces", &mut a, 26, 30);
        show("mixed kinds, overflowing", &mut a, 26, 16);
        // Scrolled: the head is off the top.
        a.agent_scroll = 2;
        show("scrolled off the head", &mut a, 26, 12);
        a.agent_scroll = 0;
        a.cfg.animate = false;
        show("animate off", &mut a, 26, 30);
    }
}
