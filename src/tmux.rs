//! Thin wrapper over a dedicated tmux server (`tmux -L flokr`).

use std::path::PathBuf;
use std::process::Command;

pub const SOCKET: &str = "flokr";

pub fn conf_path() -> PathBuf {
    crate::config::dir().join("tmux.conf")
}

fn base() -> Command {
    let mut c = Command::new("tmux");
    c.arg("-L").arg(SOCKET).arg("-f").arg(conf_path());
    c
}

pub fn run<S: AsRef<str>>(args: &[S]) -> Result<String, String> {
    let out = base()
        .args(args.iter().map(|a| a.as_ref()))
        .output()
        .map_err(|e| format!("cannot run tmux: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim_end_matches('\n').to_string())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

pub fn ok<S: AsRef<str>>(args: &[S]) -> bool {
    run(args).is_ok()
}

pub fn server_running() -> bool {
    ok(&["list-sessions"])
}

/// Replace this process with `tmux attach`.
pub fn attach(session: &str) -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    let err = base()
        .env_remove("TMUX")
        .env_remove("TMUX_PANE")
        .args(["attach-session", "-t", session])
        .exec();
    Err(format!("attach failed: {err}"))
}

#[derive(Debug, Clone, Default)]
pub struct Session {
    /// tmux's own name (dots and colons rewritten to underscores).
    pub name: String,
    /// What the user called it; falls back to `name`.
    pub label: String,
    pub attached: bool,
    pub path: String,
    pub windows: u32,
}

#[derive(Debug, Clone, Default)]
#[allow(dead_code)]
pub struct Pane {
    pub session: String,
    pub attached: bool,
    pub window_id: String,
    pub window_index: u32,
    pub window_active: bool,
    pub window_name: String,
    pub pane_id: String,
    pub pane_active: bool,
    pub command: String,
    pub path: String,
    pub title: String,
    pub width: u16,
    pub height: u16,
    pub name: String,   // @flokr_name
    pub agent: String,  // @flokr_agent
    pub sidebar: bool,  // @flokr_sidebar
    pub dagr: bool,     // @flokr_dagr
    pub done: bool,     // @flokr_done
    pub tidied: bool,   // @flokr_tidied
    /// @flokr_alert — the alert already rung for this run of work, if any.
    /// Server-wide on purpose: every window has its own sidebar and every one
    /// of them watches every pane, so "already said" has to be a fact about
    /// the pane rather than something each sidebar believes on its own.
    pub alert: String,
}

impl Pane {
    /// Is this pane on screen for someone right now?
    pub fn viewed(&self) -> bool {
        self.attached && self.window_active
    }

    /// See [`pane_num`].
    pub fn num(&self) -> u32 {
        pane_num(&self.pane_id)
    }
}

/// `%12` as 12, so panes sort the way they were made rather than the way they
/// spell. Lexically `%10` comes before `%9`, which is the wrong answer for
/// anything that has to pick out the same one pane from several processes.
pub fn pane_num(id: &str) -> u32 {
    id.trim_start_matches('%').parse().unwrap_or(u32::MAX)
}

const SEP: char = '\t';

pub fn sessions() -> Vec<Session> {
    let fmt = ["#{session_name}", "#{session_attached}", "#{@flokr_path}", "#{session_windows}", "#{@flokr_label}"].join("\t");
    let Ok(out) = run(&["list-sessions", "-F", &fmt]) else { return vec![] };
    out.lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split(SEP).collect();
            if f.len() < 5 { return None; }
            Some(Session {
                label: if f[4].is_empty() { f[0].to_string() } else { f[4].to_string() },
                name: f[0].to_string(),
                attached: f[1] != "0",
                path: f[2].to_string(),
                windows: f[3].parse().unwrap_or(1),
            })
        })
        .collect()
}

pub fn panes() -> Vec<Pane> {
    let fmt = [
        "#{session_name}", "#{session_attached}", "#{window_id}", "#{window_index}", "#{window_active}", "#{window_name}",
        "#{pane_id}", "#{pane_active}", "#{pane_current_command}", "#{pane_current_path}", "#{pane_title}",
        "#{pane_width}", "#{pane_height}", "#{@flokr_name}", "#{@flokr_agent}", "#{@flokr_sidebar}", "#{@flokr_done}", "#{@flokr_tidied}", "#{@flokr_dagr}", "#{@flokr_alert}", "#{pane_dead}",
    ]
    .join("\t");
    let Ok(out) = run(&["list-panes", "-a", "-F", &fmt]) else { return vec![] };
    out.lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split(SEP).collect();
            if f.len() < 21 { return None; }
            // A pane whose process has exited but that tmux is still holding
            // open (`remain-on-exit`) is a corpse with all of flokr's options
            // still set on it. Left in the roster it is a sidebar that holds
            // the bell and never rings it, and an agent that can never finish.
            if f[20] == "1" { return None; }
            Some(Pane {
                session: f[0].to_string(),
                attached: f[1] != "0",
                window_id: f[2].to_string(),
                window_index: f[3].parse().unwrap_or(0),
                window_active: f[4] == "1",
                window_name: f[5].to_string(),
                pane_id: f[6].to_string(),
                pane_active: f[7] == "1",
                command: f[8].to_string(),
                path: f[9].to_string(),
                title: f[10].to_string(),
                width: f[11].parse().unwrap_or(80),
                height: f[12].parse().unwrap_or(24),
                name: f[13].to_string(),
                agent: f[14].to_string(),
                sidebar: !f[15].is_empty(),
                done: !f[16].is_empty(),
                tidied: !f[17].is_empty(),
                dagr: !f[18].is_empty(),
                alert: f[19].to_string(),
            })
        })
        .collect()
}

/// Visible screen of a pane (no scrollback).
pub fn screen(pane_id: &str) -> String {
    run(&["capture-pane", "-p", "-t", pane_id]).unwrap_or_default()
}

pub fn set_pane_opt(pane_id: &str, key: &str, val: &str) {
    let _ = run(&["set-option", "-p", "-t", pane_id, key, val]);
}

pub fn unset_pane_opt(pane_id: &str, key: &str) {
    let _ = run(&["set-option", "-p", "-u", "-t", pane_id, key]);
}

/// The same, on a window. What the tab strip reads: a pane option would only
/// be visible to the pane that set it, and the strip draws one cell per tab.
pub fn set_window_opt(window_id: &str, key: &str, val: &str) {
    let _ = run(&["set-option", "-w", "-t", window_id, key, val]);
}

pub fn unset_window_opt(window_id: &str, key: &str) {
    let _ = run(&["set-option", "-w", "-u", "-t", window_id, key]);
}

/// The size of an attached client, if one is already watching.
///
/// `display-message` first, which answers for the client this process belongs
/// to — including from inside a popup, where it reports the client and not the
/// three-row overlay. Then `list-clients`, which needs no client context at all
/// and is the only one of the two that answers from a `run-shell`. The caller's
/// last resort is the terminal's own size, and that is genuinely last: inside a
/// popup it is the popup, and a space built three rows tall is exactly the
/// mismatch this function exists to prevent.
pub fn client_size() -> Option<(u16, u16)> {
    let parse = |out: String| -> Option<(u16, u16)> {
        let (w, h) = out.lines().next()?.split_once('\t')?;
        Some((w.trim().parse().ok()?, h.trim().parse().ok()?))
    };
    run(&["display-message", "-p", "#{client_width}\t#{client_height}"])
        .ok()
        .and_then(parse)
        .or_else(|| {
            run(&["list-clients", "-F", "#{client_width}\t#{client_height}"]).ok().and_then(parse)
        })
}

/// The client watching `session`, or any client at all. `display-popup` refuses
/// without one, and a key binding's `run-shell` hands its command no client.
pub fn client_for(session: Option<&str>) -> Option<String> {
    let first = |out: String| out.lines().next().map(str::to_string).filter(|s| !s.is_empty());
    session
        .and_then(|s| run(&["list-clients", "-t", s, "-F", "#{client_name}"]).ok())
        .and_then(first)
        .or_else(|| run(&["list-clients", "-F", "#{client_name}"]).ok().and_then(first))
}

/// The pane this process (or its caller) lives in, if any.
pub fn current_pane_id() -> Option<String> {
    if let Ok(p) = std::env::var("TMUX_PANE") {
        if !p.is_empty() { return Some(p); }
    }
    run(&["display-message", "-p", "#{pane_id}"]).ok().filter(|s| !s.is_empty())
}
