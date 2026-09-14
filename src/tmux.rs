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
}

impl Pane {
    /// Is this pane on screen for someone right now?
    pub fn viewed(&self) -> bool {
        self.attached && self.window_active
    }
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
        "#{pane_width}", "#{pane_height}", "#{@flokr_name}", "#{@flokr_agent}", "#{@flokr_sidebar}", "#{@flokr_done}", "#{@flokr_tidied}", "#{@flokr_dagr}",
    ]
    .join("\t");
    let Ok(out) = run(&["list-panes", "-a", "-F", &fmt]) else { return vec![] };
    out.lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split(SEP).collect();
            if f.len() < 19 { return None; }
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

/// The size of an attached client, if one is already watching.
pub fn client_size() -> Option<(u16, u16)> {
    let out = run(&["display-message", "-p", "#{client_width}\t#{client_height}"]).ok()?;
    let (w, h) = out.split_once('\t')?;
    Some((w.trim().parse().ok()?, h.trim().parse().ok()?))
}

/// The pane this process (or its caller) lives in, if any.
pub fn current_pane_id() -> Option<String> {
    if let Ok(p) = std::env::var("TMUX_PANE") {
        if !p.is_empty() { return Some(p); }
    }
    run(&["display-message", "-p", "#{pane_id}"]).ok().filter(|s| !s.is_empty())
}
