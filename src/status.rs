//! Agent detection + status classification from what's on screen.

use crate::tmux::Pane;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Working,
    Blocked,
    Idle,
    Done,
    Shell,
    /// A server up and listening: a dev server, a preview, anything that has
    /// printed the address it answers on. Not an agent state — it never
    /// finishes, so it never rings — but not idle either, since the thing you
    /// want to know about it is that it is still there.
    Serving,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Status::Working => "working",
            Status::Blocked => "blocked",
            Status::Idle => "idle",
            Status::Done => "done",
            Status::Shell => "shell",
            Status::Serving => "serving",
        }
    }
    /// For rolling up a space's dot: higher wins.
    pub fn rank(self) -> u8 {
        match self {
            Status::Blocked => 5,
            Status::Done => 4,
            Status::Working => 3,
            Status::Idle => 2,
            Status::Serving => 1,
            Status::Shell => 0,
        }
    }
}

const KNOWN: &[&str] = &[
    "claude", "codex", "opencode", "codehamr", "hamr", "aider", "gemini", "pi", "goose",
    "cursor-agent", "copilot", "hermes", "grok", "amp", "kimi",
];
const SHELLS: &[&str] = &["zsh", "bash", "fish", "sh", "nu", "login", "tmux", "script", "flokr"];

fn looks_like_version(s: &str) -> bool {
    // Claude Code installs as ~/.local/share/claude/versions/2.1.270 → command shows as "2.1.270"
    let parts: Vec<&str> = s.split('.').collect();
    parts.len() >= 2 && parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
}

/// What is running in this pane? None = a plain shell.
pub fn kind(p: &Pane) -> Option<String> {
    if !p.agent.is_empty() {
        return Some(p.agent.clone());
    }
    let c = p.command.trim_start_matches('-');
    if KNOWN.contains(&c) {
        return Some(if c == "codehamr" { "hamr".into() } else { c.into() });
    }
    if looks_like_version(c) || p.title.contains("Claude Code") {
        return Some("claude".into());
    }
    if c.is_empty() || SHELLS.contains(&c) {
        return None;
    }
    Some(c.to_string())
}

pub fn is_known(kind: &str) -> bool {
    KNOWN.contains(&kind) || kind == "deepseek"
}

const BLOCKED: &[&str] = &[
    "Do you want to",
    "Enter to confirm",
    "Esc to cancel",
    "Yes, and don't ask again",
    "Allow once",
    "Allow command",
    "Approve?",
    "(y/n)", "(Y/n)", "[y/N]", "[Y/n]", "(y/N)",
    "Press Enter to continue",
];

const WORKING: &[&str] = &[
    "esc to interrupt",
    "Esc to interrupt",
    "ctrl+c to interrupt",
    "Ctrl+C to interrupt",
];

/// A spinner line like `✶ Percolating… (3s · ↓ 97 tokens)` or `⠋ Baking… (1m 24s · esc to interrupt)`.
fn timer_line(l: &str) -> bool {
    let Some(i) = l.find('…') else { return false };
    let rest = &l[i + '…'.len_utf8()..];
    let Some(j) = rest.find('(') else { return false };
    let after = &rest[j + 1..];
    let digits = after.chars().take_while(|c| c.is_ascii_digit()).count();
    digits > 0 && matches!(after.chars().nth(digits), Some('s') | Some('m') | Some('h'))
}

/// `screen` is the visible pane text. `changed_recently` is a fallback signal
/// for agents we have no manifests for.
pub fn classify(kind: &str, screen: &str, changed_recently: bool) -> Status {
    classify_at(kind, screen, changed_recently, listen_addr(screen).is_some())
}

/// `classify`, told whether this pane is a server. The sidebar remembers an
/// address once it has seen one, so a banner that scrolls off the top of the
/// screen under a night of request logs does not turn the server back into
/// a program that is "working" whenever a line lands and idle when none does.
pub fn classify_at(kind: &str, screen: &str, changed_recently: bool, serving: bool) -> Status {
    let lines: Vec<&str> = screen.lines().rev().take(25).collect();
    if lines.iter().take(12).any(|l| BLOCKED.iter().any(|p| l.contains(p))) {
        return Status::Blocked;
    }
    if lines.iter().any(|l| WORKING.iter().any(|p| l.contains(p)) || timer_line(l)) {
        return Status::Working;
    }
    // Only for a program that is not an agent: an agent that prints the
    // address of the server it just started is still an agent.
    if !is_known(kind) && serving {
        return Status::Serving;
    }
    if !is_known(kind) && changed_recently {
        return Status::Working;
    }
    Status::Idle
}

/// The hosts a server prints when it comes up. Bound to the front of a word
/// so `myhost.localhost:80` in a log line is not taken for a banner.
const LISTEN_HOSTS: &[&str] = &["localhost", "127.0.0.1", "0.0.0.0", "[::1]", "[::]"];

/// The address a server on this screen says it listens on — `localhost:5173`
/// from vite's `Local: http://localhost:5173/`, `127.0.0.1:8000` from
/// django's `Starting development server at http://127.0.0.1:8000/`, and the
/// same shape from next, rails, flask, cargo run, `python -m http.server`.
/// A host with a port after it is the whole test: every framework words its
/// banner differently and none of them leave the port out.
pub fn listen_addr(screen: &str) -> Option<String> {
    for l in screen.lines() {
        for host in LISTEN_HOSTS {
            let mut from = 0;
            while let Some(i) = l[from..].find(host) {
                let at = from + i;
                from = at + host.len();
                let before = l[..at].chars().next_back();
                if before.is_some_and(|c| c.is_alphanumeric() || c == '.' || c == '-') {
                    continue;
                }
                let rest = &l[from..];
                let Some(rest) = rest.strip_prefix(':') else { continue };
                let port: String = rest.chars().take_while(char::is_ascii_digit).collect();
                if port.is_empty() || port.len() > 5 {
                    continue;
                }
                let after = rest[port.len()..].chars().next();
                if after.is_some_and(|c| c.is_alphanumeric() || c == '.') {
                    continue;
                }
                return Some(format!("{host}:{port}"));
            }
        }
    }
    None
}

/// Cheap FNV-1a hash for change detection.
pub fn hash(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Read the current git branch without spawning git.
pub fn git_branch(path: &str) -> Option<String> {
    // A space with no root has no repo, and an empty path joined to `.git`
    // would read whatever repo the caller happens to be standing in.
    if path.is_empty() {
        return None;
    }
    let dot = std::path::Path::new(path).join(".git");
    let git_dir = if dot.is_dir() {
        dot
    } else {
        let s = std::fs::read_to_string(&dot).ok()?;
        let rel = s.trim().strip_prefix("gitdir:")?.trim();
        let p = std::path::PathBuf::from(rel);
        if p.is_absolute() { p } else { std::path::Path::new(path).join(p) }
    };
    let head = std::fs::read_to_string(git_dir.join("HEAD")).ok()?;
    let head = head.trim();
    Some(match head.strip_prefix("ref: refs/heads/") {
        Some(b) => b.to_string(),
        None => head.chars().take(7).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_banner_is_an_address() {
        assert_eq!(listen_addr("  ➜  Local:   http://localhost:5173/\n").as_deref(), Some("localhost:5173"));
        assert_eq!(listen_addr("Starting development server at http://127.0.0.1:8000/").as_deref(), Some("127.0.0.1:8000"));
        assert_eq!(listen_addr("- Local:        http://localhost:3000").as_deref(), Some("localhost:3000"));
        assert_eq!(listen_addr("Serving HTTP on 0.0.0.0 port 8000 (http://0.0.0.0:8000/) ...").as_deref(), Some("0.0.0.0:8000"));
        assert_eq!(listen_addr("listening on [::]:4000").as_deref(), Some("[::]:4000"));
    }

    #[test]
    fn a_stray_mention_of_a_host_is_not_a_server() {
        assert_eq!(listen_addr("GET / from app.localhost:80 took 3ms"), None);
        assert_eq!(listen_addr("connect to localhost first"), None);
        assert_eq!(listen_addr("localhost:notaport"), None);
        assert_eq!(listen_addr("localhost:123456"), None);
        assert_eq!(listen_addr(""), None);
    }

    #[test]
    fn a_server_is_serving_but_an_agent_never_is() {
        let vite = "  VITE v5.0.0  ready in 300 ms\n\n  ➜  Local:   http://localhost:5173/\n";
        assert_eq!(classify("node", vite, false), Status::Serving);
        // Fresh log lines are the server serving, not a program working.
        assert_eq!(classify("node", vite, true), Status::Serving);
        // A question on the screen still wins: a server asking to use another port.
        let ask = format!("{vite}Port 5173 is in use, use 5174 instead? (y/N)");
        assert_eq!(classify("node", &ask, false), Status::Blocked);
        // An agent saying where the server it started lives is still an agent.
        assert_eq!(classify("claude", "server is up at http://localhost:3000\n> ", false), Status::Idle);
        // Told it is a server, a screen with no banner left on it still serves.
        assert_eq!(classify_at("node", "GET /api 200 4ms\n", true, true), Status::Serving);
        assert_eq!(classify_at("node", "GET /api 200 4ms\n", true, false), Status::Working);
    }
}
