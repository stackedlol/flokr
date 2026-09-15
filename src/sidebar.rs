//! The sidebar TUI. One instance runs in the left pane of every tab.
//!
//! A `spaces` section over an `agents` section, split by a rule. Space rows are
//! `icon workspace` / `branch`.
//!
//! The agents section is herdr-icon-agent-ui's tree: `space` → `tab` → agent,
//! one line per agent reading `logo state task`. The logo is the harness mark
//! in one faded white; the state glyph is the only coloured thing on the row —
//! an orbiting square while working, a held `✓` when work finished out of
//! sight, an LED otherwise.

use crate::cli;
use crate::config::{self, Config};
use crate::icons::{self, Mode};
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
    /// What to print.
    label: String,
    branch: String,
    agg: Option<Status>,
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

/// One drawn line of the agents tree. Only `Agent` rows are selectable.
enum Node {
    Group { label: String, here: bool },
    Tab { label: String, here: bool },
    Agent { row: usize, indent: usize },
}

enum Prompt {
    Agent { tab: bool },
    Space,
    Tab,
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
    bottom: Rect,
}

impl Areas {
    /// The rows of a section that hold its list, below its two-line header.
    fn body(r: Rect) -> Rect {
        Rect { y: r.y + SECTION_TOP, height: r.height.saturating_sub(SECTION_TOP), ..r }
    }
}

/// Which body line of `section` a click landed on, if it landed in one.
fn body_index(section: Rect, row: u16, top: u16) -> Option<usize> {
    let first = section.y + top;
    (row >= first && row < section.y + section.height).then(|| (row - first) as usize)
}

struct Palette {
    ink: Color,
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
        let c = |h: &str| { let (r, g, b) = config::rgb(h); Color::Rgb(r, g, b) };
        Palette {
            ink: c(&t.ink),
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

    /// herdr-icon-agent-ui's state set: an orbiting square node while working,
    /// a held check when work finished out of sight, an LED otherwise. `ms` is
    /// wall-clock, so every sidebar on the server shows the same frame.
    fn glyph(st: Option<Status>, ms: Option<u128>) -> &'static str {
        match st {
            Some(Status::Working) => match ms {
                Some(ms) => icons::orbit_frame(ms),
                None => icons::ORBIT[0],
            },
            Some(Status::Done) => icons::DONE,
            Some(Status::Blocked) | Some(Status::Idle) => icons::LED,
            _ => icons::QUIET,
        }
    }
}

/// Each section opens with its name and a blank line before its rows.
const SECTION_TOP: u16 = 2;
const COLLAPSED_W: u16 = 4;
/// Repaint cadence for the mark. Slow: this runs for the whole session.
const TICK_MS: u64 = 100;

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
    prev: HashMap<String, Status>,
    seen: HashMap<String, (u64, Instant)>,
    prompt: Option<(Prompt, String, String)>,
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
            let mut st = status::classify(&kind, &screen, changed);
            // done: finished while nobody was looking, until looked at
            let was = self.prev.get(&p.pane_id).copied();
            // The swarm's whole premise is that you are not watching this pane,
            // so the one moment worth interrupting you is when it stops needing
            // the CPU and starts needing you.
            if self.cfg.notify && !p.viewed() && was == Some(Status::Working) {
                let who = cli::display_name(p, &sessions);
                match st {
                    Status::Blocked => notify(&format!("{who} needs you")),
                    Status::Idle => notify(&format!("{who} finished")),
                    _ => {}
                }
            }
            if p.viewed() {
                if p.done { tmux::unset_pane_opt(&p.pane_id, "@flokr_done"); }
            } else if p.done {
                if st == Status::Idle { st = Status::Done; }
            } else if was == Some(Status::Working) && st == Status::Idle {
                tmux::set_pane_opt(&p.pane_id, "@flokr_done", "1");
                st = Status::Done;
            }
            self.prev.insert(p.pane_id.clone(), if st == Status::Done { Status::Idle } else { st });
            agents.push(AgentRow {
                space: sessions.iter().find(|s| s.name == p.session).map_or_else(|| p.session.clone(), |s| s.label.clone()),
                tab: agent_tab(p),
                task: task_label(p, &kind, &agent_tab(p)),
                kind,
                status: st,
                pane: p.clone(),
            });
        }
        self.prev.retain(|k, _| panes.iter().any(|p| &p.pane_id == k));
        self.seen.retain(|k, _| panes.iter().any(|p| &p.pane_id == k));

        self.spaces = sessions
            .iter()
            .map(|s| SpaceRow {
                agg: agents.iter().filter(|a| a.pane.session == s.name).map(|a| a.status).max_by_key(|st| st.rank()),
                name: s.name.clone(),
                label: s.label.clone(),
                branch: status::git_branch(&s.path).unwrap_or_default(),
            })
            .collect();
        self.agents = agents;
        if self.rows() > 0 && self.sel >= self.rows() {
            self.sel = self.rows() - 1;
        }
        self.tree = self.build_tree();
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
            out.push(Node::Agent { row: i, indent: show_space as usize + crowded as usize });
        }
        out
    }

    /// Which drawn line an agent sits on, for scrolling and selection.
    fn agent_line(&self, i: usize) -> usize {
        self.tree.iter().position(|n| matches!(n, Node::Agent { row, .. } if *row == i)).unwrap_or(0)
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
        let _ = tmux::run(&["resize-pane", "-t", &self.me, "-x", &self.width().to_string()]);
        self.last_resize = Instant::now();
    }

    fn submit(&mut self, kind: Prompt, buf: String) {
        let words: Vec<&str> = buf.split_whitespace().collect();
        let r: Result<String, String> = match kind {
            Prompt::Agent { tab } => {
                let target = self.target_pane();
                cli::agent_new(&self.cfg, words.first().copied(), words.get(1).copied(), target.as_deref(), None, tab)
                    .map(|id| {
                        let _ = tmux::run(&["select-pane", "-t", &id]);
                        format!("started {}", words.first().unwrap_or(&"agent"))
                    })
            }
            Prompt::Tab => cli::tab_rename(Some(&self.me), &buf).map(|n| format!("tab {n}")),
            Prompt::Space => match words.first() {
                None => Err("space needs a name".into()),
                Some(n) => cli::space_new(&self.cfg, n, words.get(1).copied()).and_then(|name| {
                    tmux::run(&["switch-client", "-t", &format!("{name}:")]).map(|_| format!("space {name}"))
                }),
            },
        };
        match r {
            Ok(m) => self.say(m),
            Err(e) => self.say(format!("error: {e}")),
        }
        self.refresh();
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

    /// Name the tab this sidebar lives in, pre-filled with its current name.
    fn ask_tab_name(&mut self) {
        let here = tmux::run(&["display-message", "-p", "-t", &self.my_window, "#{window_name}"])
            .unwrap_or_default();
        self.prompt = Some((Prompt::Tab, "tab name:".into(), here.trim().to_string()));
    }

    fn ask_agent(&mut self, tab: bool) {
        let label = if tab { "agent in new tab: name [type]" } else { "agent: name [type]" };
        self.prompt = Some((Prompt::Agent { tab }, label.into(), String::new()));
    }

    fn new_tab(&mut self) {
        let t = self.target_pane();
        match cli::tab_new(&self.cfg, t.as_deref(), None, None) {
            Ok(_) => self.say("new tab"),
            Err(e) => self.say(format!("error: {e}")),
        }
        self.refresh();
    }

    /// Open a space on the selected agent's directory, or this pane's.
    fn new_space(&mut self) {
        let from = self.target_pane().unwrap_or_else(|| self.me.clone());
        match cli::space_here(&self.cfg, Some(&from)) {
            Ok(name) => {
                let _ = tmux::run(&["switch-client", "-t", &format!("{name}:")]);
                self.say(format!("space {name}"));
            }
            Err(e) => self.say(format!("error: {e}")),
        }
        self.refresh();
    }

    fn act(&mut self, a: Act) {
        self.overlay = Overlay::None;
        match a {
            Act::Agent { tab } => self.new_agent(tab),
            Act::Tab => self.new_tab(),
            Act::Space => self.new_space(),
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
        if let Some((kind, label, mut buf)) = self.prompt.take() {
            match code {
                KeyCode::Esc => {}
                KeyCode::Enter => self.submit(kind, buf),
                KeyCode::Backspace => { buf.pop(); self.prompt = Some((kind, label, buf)); }
                KeyCode::Char(c) => { buf.push(c); self.prompt = Some((kind, label, buf)); }
                _ => self.prompt = Some((kind, label, buf)),
            }
            return true;
        }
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
            KeyCode::Char('s') => self.new_space(),
            KeyCode::Char('S') => self.prompt = Some((Prompt::Space, "space: name [path]".into(), String::new())),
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
    fn geom(area: Rect, spaces: usize) -> Areas {
        let want = SECTION_TOP + (spaces as u16 * 2);
        // The footer sits below the spaces, so the rule lands one row past
        // this; back the row off to put the rule itself on the midpoint.
        let middle = (area.height / 2).saturating_sub(1);
        // max() keeps the range valid — and the clamp from panicking — when the
        // pane is too short to give the section even its header.
        let ceiling = (area.height * 2 / 3).max(SECTION_TOP);
        let [spaces, footer, rule, agents, bottom] = Layout::vertical([
            Constraint::Length(want.max(middle).clamp(SECTION_TOP, ceiling)),
            Constraint::Length(1), // new / menu
            Constraint::Length(1), // the rule between the sections
            Constraint::Fill(1),   // "agents" + the tree
            Constraint::Length(1), // a message, and the « that collapses
        ])
        .areas(area);
        Areas { spaces, footer, rule, agents, bottom }
    }

    fn click(&mut self, col: u16, row: u16, w: u16, h: u16) {
        if self.collapsed {
            self.set_collapsed(false);
            return;
        }
        let a = App::geom(Rect { x: 0, y: 0, width: w, height: h }, self.spaces.len());

        // A popup swallows the click: pick the row under it, or dismiss.
        if self.overlay != Overlay::None {
            let items = self.overlay.items();
            let bh = (items.len().max(HELP.len().min(h as usize)) + 2) as u16;
            let top = a.footer.y.saturating_sub(bh);
            let i = row.checked_sub(top + 1).map(usize::from);
            match i.filter(|i| *i < items.len()) {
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
        } else if row == a.bottom.y {
            if col + 3 >= w {
                self.set_collapsed(true);
            }
        } else if let Some(i) = body_index(a.spaces, row, SECTION_TOP) {
            // Space rows are two lines tall; agent rows are one.
            let i = i / 2 + self.space_scroll;
            if i < self.spaces.len() {
                self.sel = i;
                self.go();
            }
        } else if let Some(i) = body_index(a.agents, row, SECTION_TOP) {
            // The tree draws one line per node; only agent lines answer a click.
            if let Some(Node::Agent { row, .. }) = self.tree.get(i + self.agent_scroll) {
                self.sel = self.spaces.len() + row;
                self.go();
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
        let head = Style::default().fg(p.dim).add_modifier(bold);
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

        let a = App::geom(area, self.spaces.len());
        let base = p.base();
        // One wall clock per frame, so every glyph on screen is on the same beat.
        let ms = self.cfg.animate.then(icons::now_ms);
        let paint = |f: &mut Frame, rect: Rect, lines: Vec<Line<'static>>| {
            f.render_widget(Paragraph::new(lines).style(base), rect);
        };

        // ── spaces ──────────────────────────────────────────────────
        let body = Areas::body(a.spaces);
        let rows = body.height as usize / 2;
        self.space_scroll = scroll_to(self.space_scroll, self.sel.min(self.spaces.len().saturating_sub(1)), rows);
        let mut out: Vec<Line> = vec![Line::from(Span::styled(" spaces", head)), Line::raw("")];
        for (i, s) in self.spaces.iter().enumerate().skip(self.space_scroll).take(rows) {
            let on = i == self.sel;
            let name = Style::default().fg(if on { p.accent } else { p.text }).add_modifier(bold);
            out.push(Line::from(vec![
                Span::styled(if on { "▌" } else { " " }, Style::default().fg(p.accent)),
                Span::styled(Palette::glyph(s.agg, ms), Style::default().fg(p.of(s.agg))),
                Span::raw(" "),
                Span::styled(fit(&s.label, w.saturating_sub(4)), name),
            ]));
            out.push(Line::from(vec![
                Span::styled(if on { "▌" } else { " " }, Style::default().fg(p.accent)),
                Span::raw("  "),
                Span::styled(fit(&s.branch, w.saturating_sub(4)), dim),
            ]));
        }
        paint(f, a.spaces, out);
        self.scrollbar(f, body, self.spaces.len(), self.space_scroll, rows);

        paint(f, a.footer, vec![split(" new", "menu ", dim, dim)]);
        paint(f, a.rule, vec![Line::from(Span::styled("─".repeat(w), rule))]);

        // ── agents: the space → tab → agent tree ────────────────────
        let body = Areas::body(a.agents);
        let rows = body.height as usize;
        let a_sel = self.sel.checked_sub(self.spaces.len());
        let sel_line = a_sel.map(|i| self.agent_line(i)).unwrap_or(0);
        self.agent_scroll = scroll_to(self.agent_scroll, sel_line, rows);
        let icon = Style::default().fg(p.icon);
        let mut out: Vec<Line> = vec![Line::from(Span::styled(" agents", head)), Line::raw("")];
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
                // `▌ logo state task` on one line. The logo names the harness in
                // one faded white; only the state glyph is allowed colour.
                Node::Agent { row, indent } => {
                    let ag = &self.agents[*row];
                    let on = a_sel == Some(*row);
                    let logo = icons::logo(&ag.kind, self.icons);
                    let pad = " ".repeat(1 + indent);
                    let mut used = 1 + pad.chars().count();
                    let mut spans = vec![
                        Span::styled(if on { "▌" } else { " " }, Style::default().fg(p.accent)),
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
            });
        }
        paint(f, a.agents, out);
        self.scrollbar(f, body, self.tree.len(), self.agent_scroll, rows);

        // ── bottom line: prompt / message, with « ───────────────────
        let bottom: Line = if let Some((_, label, buf)) = &self.prompt {
            Line::from(vec![
                Span::styled(format!(" {label} "), Style::default().fg(p.accent).add_modifier(bold)),
                Span::styled(buf.clone(), Style::default().fg(p.text)),
                Span::styled("▏", Style::default().fg(p.accent)),
            ])
        } else {
            // Nothing but what just happened. The keys live behind `?`.
            let text = match &self.msg {
                Some((m, at)) if at.elapsed() < Duration::from_secs(4) => format!(" {m}"),
                _ => String::new(),
            };
            split(&fit(&text, w.saturating_sub(3)), "« ", dim, dim)
        };
        paint(f, a.bottom, vec![bottom]);

        if self.overlay != Overlay::None {
            self.draw_overlay(f, area, a.footer.y);
        }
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

    /// A bordered popup: the `new` and `menu` lists, or the keys reference.
    /// It sits just above the new/menu row it belongs to.
    fn draw_overlay(&self, f: &mut Frame, area: Rect, footer_y: u16) {
        let p = &self.pal;
        let items = self.overlay.items();
        let labels: Vec<String> = if items.is_empty() {
            HELP.iter().map(|s| s.to_string()).collect()
        } else {
            items.iter().map(|(l, _)| l.to_string()).collect()
        };
        let inner = labels.iter().map(|l| l.chars().count()).max().unwrap_or(4).max(8);
        let bw = (inner + 4).min(area.width as usize) as u16;
        let bh = (labels.len() + 2).min(area.height as usize) as u16;
        // above the new/menu row when it fits, otherwise pinned to the top
        let y = footer_y.saturating_sub(bh).max(area.y).min(area.y + area.height - bh);
        let x = area.x + area.width.saturating_sub(bw);
        let rect = Rect { x, y, width: bw, height: bh };

        let edge = Style::default().fg(p.edge);
        let inner_w = bw as usize - 2;
        let mut lines = vec![Line::from(Span::styled(format!("┌{}┐", "─".repeat(inner_w)), edge))];
        for (i, l) in labels.iter().enumerate() {
            let on = !items.is_empty() && i == self.over_sel;
            let text = format!(" {l:<w$} ", w = inner_w.saturating_sub(2));
            let style = if on {
                Style::default().fg(p.ink).bg(p.edge).add_modifier(Modifier::BOLD)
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

    /// Collapsed: just the status dots, spaces over agents, and a » to reopen.
    fn draw_collapsed(&self, f: &mut Frame, area: Rect) {
        let p = &self.pal;
        let ms = self.cfg.animate.then(icons::now_ms);
        let dot = move |st: Option<Status>| {
            Line::from(vec![
                Span::raw(" "),
                Span::styled(Palette::glyph(st, ms), Style::default().fg(p.of(st))),
            ])
        };
        let mut lines: Vec<Line> = vec![Line::raw("")];
        lines.extend(self.spaces.iter().map(|s| dot(s.agg)));
        lines.push(Line::raw(""));
        lines.extend(self.agents.iter().map(|a| dot(Some(a.status))));
        let h = area.height.saturating_sub(1);
        f.render_widget(
            Paragraph::new(lines.into_iter().take(h as usize).collect::<Vec<_>>()).style(p.base()),
            Rect { x: area.x, y: area.y, width: area.width, height: h },
        );
        f.render_widget(
            Paragraph::new(Line::from(Span::styled(" »", Style::default().fg(p.dim)))).style(p.base()),
            Rect { x: area.x, y: area.y + h, width: area.width, height: 1 },
        );
    }
}

const HELP: [&str; 30] = [
    " keys", "", " j/k   move", " enter go", " tab   main pane", " n     new agent",
    " N     agent in new tab", " a/A   agent, named", " t     new tab",
    " T/R   name this tab", " s     new space",
    " S     space, named", " d     dagr", " +     new menu", " m     menu",
    " x     close", " <     collapse", " q     detach", "",
    " prefix ctrl+b then", " n/N/t/S same as above", " R     name this tab",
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

/// A desktop notification, best effort and never blocking the draw loop.
///
/// Spawned and forgotten: a notifier that is missing, slow, or refused must not
/// stall the sidebar, and there is nothing useful to do about the failure.
fn notify(body: &str) {
    use std::process::{Command, Stdio};
    let quiet = |c: &mut Command| { c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()); };
    if cfg!(target_os = "macos") {
        // A string literal in AppleScript, so a quote in an agent name cannot
        // run as script.
        let esc = body.replace('\\', "\\\\").replace('"', "\\\"");
        let mut c = Command::new("osascript");
        c.args(["-e", &format!("display notification \"{esc}\" with title \"flokr\"")]);
        quiet(&mut c);
        let _ = c.spawn();
    } else {
        let mut c = Command::new("notify-send");
        c.args(["flokr", body]);
        quiet(&mut c);
        let _ = c.spawn();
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
        prev: HashMap::new(),
        seen: HashMap::new(),
        prompt: None,
        msg: None,
        overlay: Overlay::None,
        over_sel: 0,
        collapsed,
        icons: icons::mode(&cfg_icons),
        tree: vec![],
        last_resize: Instant::now() - Duration::from_secs(5),
        lonely: 0,
    };
    app.refresh();
    // Claim the configured width straight away, so a changed `sidebar_width`
    // lands on every tab as its sidebar comes back rather than at the next resize.
    let _ = tmux::run(&["resize-pane", "-t", &app.me, "-x", &app.width().to_string()]);

    let mut term = ratatui::init();
    let _ = crossterm::execute!(std::io::stdout(), crossterm::event::EnableMouseCapture);
    let mut last = Instant::now();
    let mut last_save = Instant::now();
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
