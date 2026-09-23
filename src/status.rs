//! Agent detection + status classification from what's on screen.

use crate::tmux::Pane;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Working,
    Blocked,
    Idle,
    Done,
    Shell,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Status::Working => "working",
            Status::Blocked => "blocked",
            Status::Idle => "idle",
            Status::Done => "done",
            Status::Shell => "shell",
        }
    }
    /// For rolling up a space's dot: higher wins.
    pub fn rank(self) -> u8 {
        match self {
            Status::Blocked => 4,
            Status::Done => 3,
            Status::Working => 2,
            Status::Idle => 1,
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
    let lines: Vec<&str> = screen.lines().rev().take(25).collect();
    if lines.iter().take(12).any(|l| BLOCKED.iter().any(|p| l.contains(p))) {
        return Status::Blocked;
    }
    if lines.iter().any(|l| WORKING.iter().any(|p| l.contains(p)) || timer_line(l)) {
        return Status::Working;
    }
    if !is_known(kind) && changed_recently {
        return Status::Working;
    }
    Status::Idle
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
