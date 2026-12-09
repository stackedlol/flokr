//! Thin wrapper over a dedicated tmux server (`tmux -L flokr`).

use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;

pub const SOCKET: &str = "flokr";

pub fn conf_path() -> PathBuf {
    crate::config::dir().join("tmux.conf")
}

/// Where `tmux` is, found once. A bare program name makes every spawn walk
/// `$PATH` again — a stat per directory, a dozen directories, once a second
/// per sidebar per call — for an answer that never changes. Anything that
/// stops it resolving falls back to the bare name, which is what it was.
fn bin() -> &'static std::ffi::OsStr {
    static BIN: OnceLock<std::ffi::OsString> = OnceLock::new();
    BIN.get_or_init(|| {
        std::env::var_os("PATH")
            .and_then(|path| {
                std::env::split_paths(&path)
                    .map(|d| d.join("tmux"))
                    .find(|p| p.is_file())
                    .map(std::path::PathBuf::into_os_string)
            })
            .unwrap_or_else(|| "tmux".into())
    })
}

/// The config path, made once for the same reason: it is an env lookup and
/// a couple of allocations per spawn otherwise, and it does not change.
fn conf() -> &'static PathBuf {
    static CONF: OnceLock<PathBuf> = OnceLock::new();
    CONF.get_or_init(conf_path)
}

fn base() -> Command {
    let mut c = Command::new(bin());
    c.arg("-L").arg(SOCKET).arg("-f").arg(conf());
    c
}

/// A mark no pane ever prints, for splitting the output of several commands
/// sent to the server in one client. Sending them together is the difference
/// between one process and five: the client's fork, exec, socket connect
/// and teardown is the whole cost of a tmux command, and the sidebar pays it
/// once a second for every pane it watches.
const MARK: &str = "\u{1}flokr\u{1}";

/// The oldest tmux the generated conf runs on cleanly: `display-popup -B`
/// (every prompt bar) and `allow-passthrough` arrived in 3.3, the `menu-*`
/// styles in 3.4. Older than that, flokr opened onto a page of config errors
/// and prompt bars that never appeared.
pub const MIN_VERSION: (u32, u32) = (3, 4);

/// `tmux -V` as (major, minor): `tmux 3.6b` is (3, 6), `tmux next-3.5` is
/// (3, 5). `None` for anything else, such as OpenBSD's `tmux openbsd-7.4`,
/// which is the system's version and says nothing about tmux's.
pub fn parse_version(v: &str) -> Option<(u32, u32)> {
    let word = v.split_whitespace().nth(1)?;
    let word = word.strip_prefix("next-").unwrap_or(word);
    let (major, rest) = word.split_once('.')?;
    let minor: String = rest.chars().take_while(char::is_ascii_digit).collect();
    Some((major.parse().ok()?, minor.parse().ok()?))
}

/// Refuse a tmux too old to run flokr, or a missing one, in words.
pub fn check_version() -> Result<(), String> {
    let (maj, min) = MIN_VERSION;
    let out = Command::new(bin())
        .arg("-V")
        .output()
        .map_err(|_| format!("tmux {maj}.{min} or newer is needed, and there is no tmux on PATH"))?;
    let v = String::from_utf8_lossy(&out.stdout);
    match parse_version(&v) {
        Some(found) if found < MIN_VERSION => {
            Err(format!("needs tmux {maj}.{min} or newer; this is {}", v.trim()))
        }
        _ => Ok(()),
    }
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
    /// The space's root directory, where its new tabs open. Empty when the
    /// space was made without one and none has been set since.
    pub path: String,
    pub windows: u32,
    /// `@flokr_icon`: the image the space wears in the sidebar. Empty means
    /// look for a favicon under `path`; `none` means wear the dot.
    pub icon: String,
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
    /// @flokr_serve — `command address`, the address a server in this pane was
    /// seen listening on, by the sidebar that saw it. On the pane, not in a
    /// sidebar, so the banner may scroll away and the sidebar may restart and
    /// the server is still known to be up. Stale once the command changes.
    pub serve: String,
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

const SESSION_FMT: [&str; 6] =
    ["#{session_name}", "#{session_attached}", "#{@flokr_path}", "#{session_windows}", "#{@flokr_label}", "#{@flokr_icon}"];

pub fn sessions() -> Vec<Session> {
    let fmt = SESSION_FMT.join("\t");
    let Ok(out) = run(&["list-sessions", "-F", &fmt]) else { return vec![] };
    parse_sessions(&out)
}

fn parse_sessions(out: &str) -> Vec<Session> {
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
                icon: f.get(5).unwrap_or(&"").to_string(),
            })
        })
        .collect()
}

const PANE_FMT: [&str; 22] = [
    "#{session_name}", "#{session_attached}", "#{window_id}", "#{window_index}", "#{window_active}", "#{window_name}",
    "#{pane_id}", "#{pane_active}", "#{pane_current_command}", "#{pane_current_path}", "#{pane_title}",
    "#{pane_width}", "#{pane_height}", "#{@flokr_name}", "#{@flokr_agent}", "#{@flokr_sidebar}", "#{@flokr_done}", "#{@flokr_tidied}", "#{@flokr_dagr}", "#{@flokr_alert}", "#{pane_dead}",
    "#{@flokr_serve}",
];

pub fn panes() -> Vec<Pane> {
    let fmt = PANE_FMT.join("\t");
    let Ok(out) = run(&["list-panes", "-a", "-F", &fmt]) else { return vec![] };
    parse_panes(&out)
}

/// The sessions and the panes, in one round trip. Exactly what [`sessions`]
/// then [`panes`] return, read in one client rather than two.
pub fn roster() -> (Vec<Session>, Vec<Pane>) {
    let sf = SESSION_FMT.join("\t");
    let pf = PANE_FMT.join("\t");
    let out = run(&["list-sessions", "-F", &sf, ";", "display-message", "-p", MARK, ";", "list-panes", "-a", "-F", &pf]);
    match out.as_deref().map(|o| o.split_once(MARK)) {
        // The mark prints with a newline of its own after it.
        Ok(Some((s, p))) => (parse_sessions(s), parse_panes(p.strip_prefix('\n').unwrap_or(p))),
        // The server said something unexpected: ask the slow way, which is
        // also the way that says nothing rather than half a roster.
        _ => (sessions(), panes()),
    }
}

fn parse_panes(out: &str) -> Vec<Pane> {
    out.lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split(SEP).collect();
            if f.len() < 22 { return None; }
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
                serve: f[21].to_string(),
            })
        })
        .collect()
}

/// The visible screen with the scrollback above it, back to `lines` ago.
pub fn history(pane_id: &str, lines: usize) -> String {
    run(&["capture-pane", "-p", "-S", &format!("-{lines}"), "-t", pane_id]).unwrap_or_default()
}

/// Visible screen of a pane (no scrollback).
pub fn screen(pane_id: &str) -> String {
    run(&["capture-pane", "-p", "-t", pane_id]).unwrap_or_default()
}

/// The visible screens of several panes, in the order asked, in one round
/// trip. Each is exactly what [`screen`] would return for that pane. A pane
/// that vanished between the roster and this call fails the whole chain, and
/// the answer is then read one pane at a time, which is what it was before.
pub fn screens(ids: &[&str]) -> Vec<String> {
    if ids.is_empty() {
        return vec![];
    }
    let mut args: Vec<&str> = vec![];
    for (i, id) in ids.iter().enumerate() {
        if i > 0 {
            args.extend(["display-message", "-p", MARK, ";"]);
        }
        args.extend(["capture-pane", "-p", "-t", id, ";"]);
    }
    args.pop();
    if let Ok(out) = run(&args) {
        // `run` trims the trailing newlines off the last screen; the mark
        // sits after each of the others', so trim those the same way. The
        // mark prints with a newline of its own after it, which is not the
        // next screen's first line.
        let parts: Vec<String> = out
            .split(MARK)
            .enumerate()
            .map(|(i, s)| {
                let s = if i > 0 { s.strip_prefix('\n').unwrap_or(s) } else { s };
                s.trim_end_matches('\n').to_string()
            })
            .collect();
        if parts.len() == ids.len() {
            return parts;
        }
    }
    ids.iter().map(|id| screen(id)).collect()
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
///
/// The most recently active one, not the first listed. A session often has two
/// clients on it — a terminal left attached in another window hours ago and the
/// one being typed in now — and `list-clients` orders them by nothing useful.
/// The press that asked for the popup is itself the newest activity on the
/// client that pressed it, so the popup lands where the hands are, which is
/// the same pick tmux makes when it chooses a client on its own. Aimed at the
/// stale terminal, the space picker opened on a screen nobody was looking at
/// and the button read as doing nothing.
pub fn client_for(session: Option<&str>) -> Option<String> {
    const FMT: &str = "#{client_activity}\t#{client_name}";
    session
        .and_then(|s| run(&["list-clients", "-t", s, "-F", FMT]).ok())
        .and_then(|o| most_active(&o))
        .or_else(|| run(&["list-clients", "-F", FMT]).ok().and_then(|o| most_active(&o)))
}

/// The client name with the latest activity from `activity\tname` lines.
fn most_active(out: &str) -> Option<String> {
    out.lines()
        .filter_map(|l| {
            let (t, name) = l.split_once('\t')?;
            if name.is_empty() { return None; }
            Some((t.trim().parse::<u64>().unwrap_or(0), name.to_string()))
        })
        .max_by_key(|(t, _)| *t)
        .map(|(_, name)| name)
}

/// Whether this process runs inside flokr's own server: `$TMUX` is
/// `socket,pid,session`, and the socket is named for flokr.
pub fn inside() -> bool {
    std::env::var("TMUX").is_ok_and(|t| is_flokr_socket(&t))
}

fn is_flokr_socket(tmux_env: &str) -> bool {
    let socket = tmux_env.split(',').next().unwrap_or("");
    std::path::Path::new(socket).file_name().is_some_and(|n| n == SOCKET)
}

/// The pane this process (or its caller) lives in, if any.
pub fn current_pane_id() -> Option<String> {
    if let Ok(p) = std::env::var("TMUX_PANE") {
        if !p.is_empty() { return Some(p); }
    }
    run(&["display-message", "-p", "#{pane_id}"]).ok().filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tmux_versions_read_as_major_and_minor() {
        assert_eq!(parse_version("tmux 3.6b\n"), Some((3, 6)));
        assert_eq!(parse_version("tmux 3.2a"), Some((3, 2)));
        assert_eq!(parse_version("tmux 3.4"), Some((3, 4)));
        assert_eq!(parse_version("tmux next-3.5"), Some((3, 5)));
        assert_eq!(parse_version("tmux openbsd-7.4"), None);
        assert_eq!(parse_version("tmux master"), None);
        assert!(parse_version("tmux 3.3a").unwrap() < MIN_VERSION);
        assert!(parse_version("tmux 3.10").unwrap() > MIN_VERSION);
    }

    #[test]
    fn only_flokrs_own_socket_counts_as_inside() {
        assert!(is_flokr_socket("/private/tmp/tmux-501/flokr,4242,0"));
        assert!(is_flokr_socket("/tmp/tmux-1000/flokr,1,3"));
        assert!(!is_flokr_socket("/private/tmp/tmux-501/default,4242,0"));
        assert!(!is_flokr_socket("/tmp/tmux-1000/flokr-dev,1,0"));
        assert!(!is_flokr_socket(""));
    }

    /// Two terminals on one session: the popup goes to the one being used,
    /// whatever order tmux lists them in.
    #[test]
    fn popup_goes_to_the_client_touched_last() {
        let out = "1790134874\t/dev/ttys000\n1790170281\t/dev/ttys002\n";
        assert_eq!(most_active(out).as_deref(), Some("/dev/ttys002"));
        let out = "1790170281\t/dev/ttys002\n1790134874\t/dev/ttys000\n";
        assert_eq!(most_active(out).as_deref(), Some("/dev/ttys002"));
        assert_eq!(most_active(""), None);
        assert_eq!(most_active("\t\n"), None);
    }

    /// Against whatever server is up: the batched readers say exactly what
    /// the single ones say. `cargo test -- --ignored batched_reads`.
    #[test]
    #[ignore]
    fn batched_reads_match_single_reads() {
        if !server_running() {
            return;
        }
        let (s1, p1) = roster();
        let (s2, p2) = (sessions(), panes());
        assert_eq!(s1.len(), s2.len());
        assert_eq!(p1.len(), p2.len());
        assert!(s1.iter().zip(&s2).all(|(a, b)| a.name == b.name && a.label == b.label && a.path == b.path && a.windows == b.windows));
        assert!(p1.iter().zip(&p2).all(|(a, b)| a.pane_id == b.pane_id && a.window_id == b.window_id && a.title == b.title && a.name == b.name && a.agent == b.agent && a.sidebar == b.sidebar));
        let ids: Vec<&str> = p1.iter().filter(|p| !p.sidebar).map(|p| p.pane_id.as_str()).collect();
        let many = screens(&ids);
        assert_eq!(many.len(), ids.len());
        for (id, got) in ids.iter().zip(&many) {
            assert_eq!(*got, screen(id), "screen of {id}");
        }
        // A vanished pane fails the chain and the fallback still answers.
        let mut with_ghost = ids.clone();
        with_ghost.push("%99999");
        let out = screens(&with_ghost);
        assert_eq!(out.len(), with_ghost.len());
        assert_eq!(out.last().map(String::as_str), Some(""));
        eprintln!("PARITY ok over {} sessions, {} panes, {} screens", s1.len(), p1.len(), ids.len());
    }
}
