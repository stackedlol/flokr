//! The sidebar TUI. One instance runs in the left pane of every tab.
//!
//! Layout follows herdr's client sidebar: a `spaces` section over an `agents`
//! section, split by a rule. Space rows are `icon workspace` / `branch`; agent
//! rows are `icon workspace · tab` / `agent`. Tokens join with " · ", except
//! after the state icon, which is followed by a single space.

use crate::cli;
use crate::config::{self, Config};
use crate::status::{self, Status};
use crate::tmux::{self, Pane};
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind};
use ratatui::prelude::*;
use ratatui::widgets::Paragraph;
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
}

enum Prompt {
    Agent { tab: bool },
    Space,
    Kill,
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

const MENU_ITEMS: [(&str, Act); 4] = [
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

/// Sort/group mode for the agents section, mirroring herdr's toggle.
#[derive(Clone, Copy, PartialEq)]
enum Sort {
    Spaces,
    Priority,
}

impl Sort {
    fn label(self) -> &'static str {
        match self {
            Sort::Spaces => "grouped",
            Sort::Priority => "priority",
        }
    }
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

    /// herdr's dot set: filled for working/blocked/done, ring for idle, middot otherwise.
    fn glyph(st: Option<Status>) -> &'static str {
        match st {
            Some(Status::Working) | Some(Status::Blocked) | Some(Status::Done) => "●",
            Some(Status::Idle) => "○",
            _ => "·",
        }
    }
}

/// The spaces section opens with its name and a blank line; the full-width rule
/// the status bar ends with already divides it from the tabs.
const SPACES_TOP: u16 = 2;
/// The agents section has to draw its own rule, then its name and a blank line.
const AGENTS_TOP: u16 = 3;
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
    sort: Sort,
    space_scroll: usize,
    agent_scroll: usize,
    prev: HashMap<String, Status>,
    seen: HashMap<String, (u64, Instant)>,
    prompt: Option<(Prompt, String, String)>,
    msg: Option<(String, Instant)>,
    overlay: Overlay,
    over_sel: usize,
    collapsed: bool,
    /// True when this sidebar is the one on screen, so it drives the mark.
    drives: bool,
    frame: Option<u128>,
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
            self.drives = me.viewed();
        }
        self.self_heal(&sessions, &panes);

        let now = Instant::now();
        let mut agents: Vec<AgentRow> = vec![];
        for p in panes.iter().filter(|p| !p.sidebar) {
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
                kind,
                status: st,
                pane: p.clone(),
            });
        }
        self.prev.retain(|k, _| panes.iter().any(|p| &p.pane_id == k));
        self.seen.retain(|k, _| panes.iter().any(|p| &p.pane_id == k));

        if self.sort == Sort::Priority {
            agents.sort_by(|a, b| b.status.rank().cmp(&a.status.rank()).then(a.space.cmp(&b.space)));
        }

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

    /// Sweep the highlight across the mark. Only the sidebar that is on screen
    /// paints, and only when the frame actually changes, so a resting mark
    /// costs nothing. The clock is wall time, so every client agrees on a frame.
    fn animate(&mut self) {
        if !self.cfg.animate || !self.drives {
            return;
        }
        let ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let shine = config::shimmer(ms);
        // One id per painted frame; every resting tick shares the same id.
        let id = match &shine {
            Some(_) => ms / u128::from(TICK_MS),
            None => u128::MAX,
        };
        if self.frame == Some(id) {
            return;
        }
        self.frame = Some(id);
        cli::paint_logo(&self.cfg.theme, shine.as_ref());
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
            Prompt::Space => match words.first() {
                None => Err("space needs a name".into()),
                Some(n) => cli::space_new(&self.cfg, n, words.get(1).copied()).and_then(|name| {
                    tmux::run(&["switch-client", "-t", &format!("{name}:")]).map(|_| format!("space {name}"))
                }),
            },
            Prompt::Kill => {
                if buf.trim() != "y" {
                    Ok("kept".into())
                } else if let Some(a) = self.sel_agent() {
                    tmux::run(&["kill-pane", "-t", &a.pane.pane_id]).map(|_| "killed".into())
                } else if let Some(s) = self.sel_space() {
                    tmux::run(&["kill-session", "-t", &format!("{}:", s.name)]).map(|_| "killed".into())
                } else {
                    Ok(String::new())
                }
            }
        };
        match r {
            Ok(m) => self.say(m),
            Err(e) => self.say(format!("error: {e}")),
        }
        self.refresh();
    }

    /// Start an agent right away: default type, name derived from the directory.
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

    fn ask_agent(&mut self, tab: bool) {
        let label = if tab { "agent in new tab: name [type]" } else { "agent: name [type]" };
        self.prompt = Some((Prompt::Agent { tab }, label.into(), String::new()));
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
            Act::Tab => {
                let t = self.target_pane();
                match cli::tab_new(&self.cfg, t.as_deref(), None) {
                    Ok(_) => self.say("new tab"),
                    Err(e) => self.say(format!("error: {e}")),
                }
            }
            Act::Space => self.new_space(),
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

    fn toggle_sort(&mut self) {
        self.sort = if self.sort == Sort::Spaces { Sort::Priority } else { Sort::Spaces };
        self.refresh();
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
            KeyCode::Char('o') => self.toggle_sort(),
            KeyCode::Char('n') => self.new_agent(false),
            KeyCode::Char('N') => self.new_agent(true),
            KeyCode::Char('a') => self.ask_agent(false),
            KeyCode::Char('A') => self.ask_agent(true),
            KeyCode::Char('s') => self.new_space(),
            KeyCode::Char('S') => self.prompt = Some((Prompt::Space, "space: name [path]".into(), String::new())),
            KeyCode::Char('t') => {
                let t = self.target_pane();
                match cli::tab_new(&self.cfg, t.as_deref(), None) {
                    Ok(_) => self.say("new tab"),
                    Err(e) => self.say(format!("error: {e}")),
                }
            }
            KeyCode::Char('x') => {
                if let Some(a) = self.sel_agent() {
                    let n = format!("{} · {}", a.space, a.tab);
                    self.prompt = Some((Prompt::Kill, format!("kill {n}? y/n"), String::new()));
                } else if let Some(s) = self.sel_space() {
                    self.prompt = Some((Prompt::Kill, format!("kill space {}? y/n", s.label), String::new()));
                }
            }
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

    /// Vertical geometry, derived once so draw and click agree:
    /// (height of the spaces section, y of the rule, y of the bottom line).
    fn geom(&self, h: u16) -> (u16, u16, u16) {
        let spaces_h = (h / 2).max(SPACES_TOP + 1).min(h.saturating_sub(AGENTS_TOP + 2));
        (spaces_h, spaces_h, h.saturating_sub(1))
    }

    fn click(&mut self, col: u16, row: u16, w: u16, h: u16) {
        if self.collapsed {
            self.set_collapsed(false);
            return;
        }
        let (spaces_h, divider_y, last) = self.geom(h);

        // A popup swallows the click: pick the row under it, or dismiss.
        if self.overlay != Overlay::None {
            let items = self.overlay.items();
            let bh = (items.len().max(HELP.len().min(h as usize)) + 2) as u16;
            let top = spaces_h.saturating_sub(1 + bh);
            let i = row.checked_sub(top + 1).map(usize::from);
            match i.filter(|i| *i < items.len()) {
                Some(i) => { let a = items[i].1; self.act(a); }
                None => self.overlay = Overlay::None,
            }
            return;
        }

        // "new" / "menu" footer of the spaces section
        if row + 1 == spaces_h {
            if col < 5 {
                self.open(Overlay::New);
            } else if col + 6 >= w {
                self.open(Overlay::Menu);
            }
            return;
        }
        // "agents" header: the right-hand label toggles sort
        if row == divider_y + 1 {
            if col + 10 >= w { self.toggle_sort() }
            return;
        }
        if row == last {
            if col + 3 >= w { self.set_collapsed(true) }
            return;
        }
        // rows are two lines tall in both sections
        if row >= SPACES_TOP && row + 1 < spaces_h {
            let i = ((row - SPACES_TOP) / 2) as usize + self.space_scroll;
            if i < self.spaces.len() { self.sel = i; self.go(); }
        } else if row >= divider_y + AGENTS_TOP && row < last {
            let i = ((row - divider_y - AGENTS_TOP) / 2) as usize + self.agent_scroll;
            if i < self.agents.len() { self.sel = self.spaces.len() + i; self.go(); }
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

        let (spaces_h, divider_y, last) = self.geom(area.height);
        let mut out: Vec<Line> = Vec::with_capacity(area.height as usize);

        // ── spaces ──────────────────────────────────────────────────
        out.push(Line::from(Span::styled(" spaces", head)));
        out.push(Line::raw(""));
        let body = spaces_h.saturating_sub(SPACES_TOP + 1) as usize / 2;
        self.space_scroll = scroll_to(self.space_scroll, self.sel.min(self.spaces.len().saturating_sub(1)), body);
        for (i, s) in self.spaces.iter().enumerate().skip(self.space_scroll).take(body) {
            let on = i == self.sel;
            let name = Style::default().fg(if on { p.accent } else { p.text }).add_modifier(bold);
            out.push(Line::from(vec![
                Span::styled(if on { "▌" } else { " " }, Style::default().fg(p.accent)),
                Span::styled(Palette::glyph(s.agg), Style::default().fg(p.of(s.agg))),
                Span::raw(" "),
                Span::styled(fit(&s.label, w.saturating_sub(4)), name),
            ]));
            out.push(Line::from(vec![
                Span::styled(if on { "▌" } else { " " }, Style::default().fg(p.accent)),
                Span::raw("  "),
                Span::styled(fit(&s.branch, w.saturating_sub(4)), dim),
            ]));
        }
        while (out.len() as u16) + 1 < spaces_h { out.push(Line::raw("")); }
        out.push(split(" new", "menu ", dim, dim));

        // ── agents ──────────────────────────────────────────────────
        out.push(Line::from(Span::styled("─".repeat(w), rule)));
        out.push(split(" agents", &format!("{} ", self.sort.label()), head, head));
        out.push(Line::raw(""));
        let body = last.saturating_sub(divider_y + AGENTS_TOP) as usize / 2;
        let a_sel = self.sel.checked_sub(self.spaces.len());
        self.agent_scroll = scroll_to(self.agent_scroll, a_sel.unwrap_or(0), body);
        for (i, a) in self.agents.iter().enumerate().skip(self.agent_scroll).take(body) {
            let on = a_sel == Some(i);
            let here = a.pane.window_id == self.my_window;
            let space = Style::default()
                .fg(if on { p.accent } else { p.text })
                .add_modifier(if here || on { bold } else { Modifier::empty() });
            // `icon workspace · tab`, truncated as one string so the tail elides
            let text = fit(&format!("{} · {}", a.space, a.tab), w.saturating_sub(4));
            let mut spans = vec![
                Span::styled(if on { "▌" } else { " " }, Style::default().fg(p.accent)),
                Span::styled(Palette::glyph(Some(a.status)), Style::default().fg(p.of(Some(a.status)))),
                Span::raw(" "),
            ];
            match text.split_once(" · ") {
                Some((l, r)) => {
                    spans.push(Span::styled(l.to_string(), space));
                    spans.push(Span::styled(" · ", dim));
                    spans.push(Span::styled(r.to_string(), dim));
                }
                None => spans.push(Span::styled(text, space)),
            }
            out.push(Line::from(spans));
            out.push(Line::from(vec![
                Span::styled(if on { "▌" } else { " " }, Style::default().fg(p.accent)),
                Span::raw("  "),
                Span::styled(fit(&a.kind, w.saturating_sub(4)), dim),
            ]));
        }
        while (out.len() as u16) < last { out.push(Line::raw("")); }

        // ── bottom line: prompt / message / hint, with « ─────────────
        let bottom: Line = if let Some((_, label, buf)) = &self.prompt {
            Line::from(vec![
                Span::styled(format!(" {label} "), Style::default().fg(p.accent).add_modifier(bold)),
                Span::styled(buf.clone(), Style::default().fg(p.text)),
                Span::styled("▏", Style::default().fg(p.accent)),
            ])
        } else {
            let text = match &self.msg {
                Some((m, at)) if at.elapsed() < Duration::from_secs(4) => format!(" {m}"),
                _ => " n new · t tab · ? keys".to_string(),
            };
            split(&fit(&text, w.saturating_sub(3)), "« ", dim, dim)
        };

        out.truncate(last as usize);
        let base = p.base();
        f.render_widget(Paragraph::new(out).style(base), Rect { x: area.x, y: area.y, width: area.width, height: last });
        f.render_widget(Paragraph::new(bottom).style(base), Rect { x: area.x, y: area.y + last, width: area.width, height: 1 });

        if self.overlay != Overlay::None {
            self.draw_overlay(f, area, spaces_h);
        }
    }

    /// A bordered popup: the `new` and `menu` lists, or the keys reference.
    /// It sits just above the new/menu row it belongs to.
    fn draw_overlay(&self, f: &mut Frame, area: Rect, spaces_h: u16) {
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
        let y = area.y + spaces_h.saturating_sub(1 + bh).min(area.height - bh);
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
        let dot = |st: Option<Status>| {
            Line::from(vec![
                Span::raw(" "),
                Span::styled(Palette::glyph(st), Style::default().fg(p.of(st))),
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

const HELP: [&str; 24] = [
    " keys", "", " j/k   move", " enter go", " tab   main pane", " n     new agent",
    " N     agent in new tab", " a/A   agent, named", " t     new tab", " s     new space",
    " S     space, named", " +     new menu", " m     menu", " o     sort agents",
    " x     kill", " <     collapse", " q     detach", "",
    " prefix ctrl+b then", " n/N/t/S same as above", " v/-   split shell",
    " x/X   kill pane/tab", " h/j/k/l panes", " 1-9   tabs",
];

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

/// herdr's `tab` token: the agent's flokr name, else its tmux window name.
fn agent_tab(p: &Pane) -> String {
    if !p.name.is_empty() {
        p.name.clone()
    } else if !p.window_name.is_empty() {
        p.window_name.clone()
    } else {
        cli::basename(&p.path)
    }
}

pub fn run(cfg: Config) -> Result<(), String> {
    let me = std::env::var("TMUX_PANE").map_err(|_| "flokr _sidebar must run inside the flokr tmux server")?;
    let collapsed = tmux::run(&["display-message", "-p", "-t", &me, "#{@flokr_collapsed}"])
        .map(|s| s.trim() == "1")
        .unwrap_or(false);
    let mut app = App {
        pal: Palette::new(&cfg.theme),
        cfg,
        me,
        my_window: String::new(),
        my_session: String::new(),
        spaces: vec![],
        agents: vec![],
        sel: 0,
        sort: Sort::Spaces,
        space_scroll: 0,
        agent_scroll: 0,
        prev: HashMap::new(),
        seen: HashMap::new(),
        prompt: None,
        msg: None,
        overlay: Overlay::None,
        over_sel: 0,
        collapsed,
        drives: false,
        frame: None,
        last_resize: Instant::now() - Duration::from_secs(5),
        lonely: 0,
    };
    app.refresh();

    let mut term = ratatui::init();
    let _ = crossterm::execute!(std::io::stdout(), crossterm::event::EnableMouseCapture);
    let mut last = Instant::now();
    let result = loop {
        if let Err(e) = term.draw(|f| app.draw(f)) {
            break Err(e.to_string());
        }
        app.animate();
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
    };
    if app.drives && app.cfg.animate {
        cli::paint_logo(&app.cfg.theme, None);
    }
    let _ = crossterm::execute!(std::io::stdout(), crossterm::event::DisableMouseCapture);
    ratatui::restore();
    result
}
