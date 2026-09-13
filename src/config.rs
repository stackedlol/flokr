//! ~/.config/flokr/config.toml — the only config file. Everything has a default.

use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Deserialize, Debug, Clone)]
#[serde(default)]
pub struct Config {
    pub sidebar_width: u16,
    pub default_agent: String,
    pub agents: BTreeMap<String, Agent>,
    pub spaces: Vec<Space>,
    pub theme: Theme,
}

/// Colors, as `#rrggbb`. Shared by the sidebar TUI and the generated tmux.conf.
#[derive(Deserialize, Debug, Clone)]
#[serde(default)]
pub struct Theme {
    pub ink: String,     // near-black, text on light blocks
    pub cream: String,   // primary text
    pub bright: String,  // emphasized text
    pub dim: String,     // secondary text
    pub line: String,    // rules and borders
    pub sel: String,     // selection block
    pub tab: String,     // inactive tab block
    pub accent: String,  // logo bento
    pub working: String,
    pub blocked: String,
    pub done: String,
    pub idle: String,
}

impl Default for Theme {
    fn default() -> Self {
        Theme {
            ink: "#23261f".into(),
            cream: "#d6d1bc".into(),
            bright: "#ece7d3".into(),
            dim: "#8d8975".into(),
            line: "#5a5b4e".into(),
            sel: "#9a9082".into(),
            tab: "#2f322c".into(),
            accent: "#c96442".into(),
            working: "#d9a441".into(),
            blocked: "#c96442".into(),
            done: "#7fa38a".into(),
            idle: "#c2b280".into(),
        }
    }
}

/// `#rrggbb` -> (r, g, b). Falls back to mid-grey on anything unparseable.
pub fn rgb(hex: &str) -> (u8, u8, u8) {
    let h = hex.trim().trim_start_matches('#');
    if h.len() == 6 {
        if let Ok(v) = u32::from_str_radix(h, 16) {
            return ((v >> 16) as u8, (v >> 8) as u8, v as u8);
        }
    }
    (136, 136, 136)
}

#[derive(Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct Agent {
    pub cmd: String,
    pub env: BTreeMap<String, String>,
}

#[derive(Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct Space {
    pub name: String,
    pub path: String,
}

pub const DEFAULT_TOML: &str = r##"# flokr config. Everything here is optional.

sidebar_width = 30
default_agent = "claude"

# Agents are just shell commands (+ optional env). Add your own.
[agents.claude]
cmd = "claude"

# DeepSeek via Claude Code's Anthropic-compatible endpoint support.
# Uses $DEEPSEEK_API_KEY from your shell. Same UI, so status detection works.
[agents.deepseek]
cmd = "claude"
[agents.deepseek.env]
ANTHROPIC_BASE_URL = "https://api.deepseek.com/anthropic"
ANTHROPIC_AUTH_TOKEN = "$DEEPSEEK_API_KEY"
ANTHROPIC_MODEL = "deepseek-flash[1m]"
ANTHROPIC_DEFAULT_OPUS_MODEL = "deepseek-flash[1m]"
ANTHROPIC_DEFAULT_SONNET_MODEL = "deepseek-flash[1m]"
ANTHROPIC_DEFAULT_HAIKU_MODEL = "deepseek-flash"
CLAUDE_CODE_SUBAGENT_MODEL = "deepseek-flash"

# hamr (codehamr) — minimal local-first harness, OpenAI-compatible endpoints.
[agents.hamr]
cmd = "codehamr"

# Colors (hex). Delete any line to fall back to the default.
# [theme]
# accent = "#c96442"   # the F bento
# sel    = "#9a9082"   # selected row block
# cream  = "#d6d1bc"

# Spaces created on first `flokr`. Add more any time with `flokr space new`.
# [[spaces]]
# name = "flokr"
# path = "~/Downloads/flokr"
"##;

impl Default for Config {
    fn default() -> Self {
        Config { sidebar_width: 30, default_agent: "claude".into(), agents: BTreeMap::new(), spaces: vec![], theme: Theme::default() }
    }
}

impl Config {
    /// The agents shipped in DEFAULT_TOML (used when a config has no [agents]).
    pub fn builtin() -> Config {
        toml::from_str(DEFAULT_TOML).expect("default config parses")
    }
}

pub fn home() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| "/".into()))
}

pub fn dir() -> PathBuf {
    match std::env::var("XDG_CONFIG_HOME") {
        Ok(x) if !x.is_empty() => PathBuf::from(x).join("flokr"),
        _ => home().join(".config").join("flokr"),
    }
}

pub fn path() -> PathBuf {
    dir().join("config.toml")
}

pub fn expand_tilde(p: &str) -> String {
    if let Some(rest) = p.strip_prefix("~/") {
        return home().join(rest).to_string_lossy().into_owned();
    }
    if p == "~" {
        return home().to_string_lossy().into_owned();
    }
    p.to_string()
}

/// Expand `$VAR` / `${VAR}` from the current environment.
pub fn expand_env(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '$' {
            out.push(c);
            continue;
        }
        let braced = chars.peek() == Some(&'{');
        if braced {
            chars.next();
        }
        let mut name = String::new();
        while let Some(&n) = chars.peek() {
            if n.is_ascii_alphanumeric() || n == '_' {
                name.push(n);
                chars.next();
            } else {
                break;
            }
        }
        if braced && chars.peek() == Some(&'}') {
            chars.next();
        }
        if name.is_empty() {
            out.push('$');
        } else {
            match std::env::var(&name) {
                Ok(v) => out.push_str(&v),
                Err(_) => eprintln!("flokr: warning: ${name} is not set"),
            }
        }
    }
    out
}

pub fn load() -> Result<Config, String> {
    let p = path();
    if !p.exists() {
        return Ok(Config::builtin());
    }
    let text = std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
    let mut cfg: Config = toml::from_str(&text).map_err(|e| format!("{}: {e}", p.display()))?;
    if cfg.agents.is_empty() {
        cfg.agents = Config::builtin().agents;
    }
    Ok(cfg)
}
