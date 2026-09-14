//! ~/.config/flokr/config.toml — the only config file. Everything has a default.

use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Deserialize, Debug, Clone)]
#[serde(default)]
pub struct Config {
    pub sidebar_width: u16,
    /// Characters of window name shown inside a tab; the box is this plus four.
    pub tab_width: u16,
    /// Sweep a highlight across the mark, the way the pi vault's header does.
    pub animate: bool,
    pub default_agent: String,
    pub agents: BTreeMap<String, Agent>,
    pub spaces: Vec<Space>,
    pub theme: Theme,
}

/// Colors, as `#rrggbb`. Shared by the sidebar TUI and the generated tmux.conf.
/// Defaults are the `pastel` theme from the life-os pi vault.
#[derive(Deserialize, Debug, Clone)]
#[serde(default)]
pub struct Theme {
    pub ink: String,      // near-black, text on light blocks
    pub text: String,     // primary text
    pub accent: String,   // pink: active tab, selected row
    pub dim: String,      // slate: secondary text
    pub line: String,     // rules in the sidebar
    pub faint: String,    // unfocused tab outlines
    pub panel: String,    // background behind the sidebar and the bar
    pub sel: String,      // selected row background
    pub tab: String,      // inactive tab block
    pub border: String,   // pane border
    pub border_active: String,
    pub working: String,
    pub blocked: String,
    pub done: String,
    pub idle: String,
    /// Diagonal gradient stops for the mark, top-left to bottom-right.
    pub logo: Vec<String>,
}

impl Default for Theme {
    fn default() -> Self {
        Theme {
            ink: "#2a2730".into(),
            text: "#f4f2f5".into(),
            accent: "#f2a8c4".into(),
            dim: "#8d8b96".into(),
            line: "#f4f2f5".into(),
            faint: "#5f5d66".into(),
            panel: "#1e1b24".into(),
            sel: "#332f3b".into(),
            tab: "#2a2730".into(),
            border: "#f4f2f5".into(),
            border_active: "#a6d8b0".into(),
            working: "#e8c9a0".into(),
            blocked: "#e58b8b".into(),
            done: "#a6d8b0".into(),
            idle: "#c5b6e3".into(),
            logo: vec!["#f2a8c4".into(), "#c5b6e3".into(), "#a6d8b0".into()],
        }
    }
}

/// The brand mark: a block-grid F in hamr's idiom, two-cell strokes on a
/// six-row pixel grid folded into three text rows with half blocks. The shaft
/// runs up past the top bar, the way hamr's left pillar rises above its bar.
pub const MARK: [&str; 3] = ["\u{2588}\u{2584}\u{2584}\u{2584}\u{2584}", "\u{2588}\u{2584}\u{2584}  ", "\u{2588}    "];

/// `flokr` set in Snell Roundhand Black and resolved onto braille cells, the
/// same treatment (and the same face) as the `hamr` wordmark in the pi vault's
/// header extension. Each cell carries its own 2x4 grid of dots, so this holds
/// 32x12 dots in 16x3 character cells. Set solid, with no letterspacing, so the
/// script keeps its natural joins. Regenerate with tools/braille.py.
pub const WORDMARK: [&str; 3] = ["\u{2800}\u{28a0}\u{2876}\u{288b}\u{28ff}\u{280b}\u{2800}\u{2800}\u{2800}\u{2880}\u{28fc}\u{280f}\u{2800}\u{2800}\u{2800}\u{2800}", "\u{28f0}\u{287f}\u{28b3}\u{287f}\u{28a1}\u{2876}\u{2892}\u{28e6}\u{28c0}\u{28fe}\u{28d7}\u{28f6}\u{2886}\u{28f6}\u{28b6}\u{28f6}", "\u{285f}\u{2801}\u{283f}\u{2815}\u{283b}\u{2827}\u{281e}\u{2823}\u{283f}\u{2803}\u{283f}\u{2807}\u{283e}\u{2803}\u{2800}\u{2800}"];

/// Columns between the mark and the wordmark.
pub const LOCKUP_GAP: usize = 1;

/// Mark and wordmark as one piece of art, so the gradient runs across both.
pub fn lockup(y: usize) -> String {
    format!("{}{}{}", MARK[y], " ".repeat(LOCKUP_GAP), WORDMARK[y])
}

pub fn lockup_width() -> usize {
    MARK[0].chars().count() + LOCKUP_GAP + WORDMARK[0].chars().count()
}

/// A highlight band travelling the diagonal, in gradient-t units.
pub struct Shine {
    pub pos: f32,
    pub strength: f32,
}

/// One pass of the highlight across the lockup, then a rest beat.
pub const SHIMMER_PERIOD_MS: u128 = 5200;
/// Fraction of the period the band is travelling.
const SHIMMER_DUTY: f32 = 0.62;
/// Peak whiteness of the band.
const SHIMMER_STRENGTH: f32 = 0.55;
/// Half-width of the band, in gradient-t units.
const SHINE_HALF_WIDTH: f32 = 0.18;

/// The gradient itself stays put and only a highlight band travels, so the mark
/// reads as catching the light rather than cycling hue. `pos` starts and ends a
/// half-width off either edge so the band enters and leaves cleanly, and sin()
/// fades it in and out over the pass. Ported from the pi vault's header.
pub fn shimmer(elapsed_ms: u128) -> Option<Shine> {
    let cycle = (elapsed_ms % SHIMMER_PERIOD_MS) as f32 / SHIMMER_PERIOD_MS as f32;
    if cycle > SHIMMER_DUTY {
        return None; // resting between passes
    }
    let travel = cycle / SHIMMER_DUTY;
    Some(Shine {
        strength: SHIMMER_STRENGTH * (std::f32::consts::PI * travel).sin(),
        pos: -SHINE_HALF_WIDTH + travel * (1.0 + 2.0 * SHINE_HALF_WIDTH),
    })
}

/// Colour of cell (x, y) of the lockup under the diagonal multi-stop gradient,
/// swept top-left to bottom-right across the whole piece.
pub fn logo_color(t: &Theme, x: usize, y: usize, shine: Option<&Shine>) -> String {
    let stops: Vec<(u8, u8, u8)> = t.logo.iter().map(|s| rgb(s)).collect();
    if stops.is_empty() {
        return t.accent.clone();
    }
    let w = (lockup_width() - 1).max(1) as f32;
    let h = (MARK.len() - 1).max(1) as f32;
    let d = ((x as f32 / w + y as f32 / h) / 2.0).clamp(0.0, 1.0);
    let (mut r, mut g, mut b) = if stops.len() == 1 {
        let (r, g, b) = stops[0];
        (r as f32, g as f32, b as f32)
    } else {
        let span = (stops.len() - 1) as f32;
        let i = ((d * span).floor() as usize).min(stops.len() - 2);
        let f = d * span - i as f32;
        let (r0, g0, b0) = stops[i];
        let (r1, g1, b1) = stops[i + 1];
        let mix = |a: u8, b: u8| a as f32 + (b as f32 - a as f32) * f;
        (mix(r0, r1), mix(g0, g1), mix(b0, b1))
    };
    if let Some(s) = shine.filter(|s| s.strength > 0.0) {
        let intensity = (1.0 - (d - s.pos).abs() / SHINE_HALF_WIDTH).max(0.0) * s.strength;
        if intensity > 0.0 {
            r += (255.0 - r) * intensity;
            g += (255.0 - g) * intensity;
            b += (255.0 - b) * intensity;
        }
    }
    format!("#{:02x}{:02x}{:02x}", r.round() as u8, g.round() as u8, b.round() as u8)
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
tab_width = 14
animate = true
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

# Colors (hex), defaulting to the `pastel` theme from the life-os pi vault.
# [theme]
# accent = "#f2a8c4"                              # active tab, selected row
# logo   = ["#f2a8c4", "#c5b6e3", "#a6d8b0"]      # gradient across the F mark

# Spaces created on first `flokr`. Add more any time with `flokr space new`.
# [[spaces]]
# name = "flokr"
# path = "~/Downloads/flokr"
"##;

impl Default for Config {
    fn default() -> Self {
        Config { sidebar_width: 30, tab_width: 14, animate: true, default_agent: "claude".into(), agents: BTreeMap::new(), spaces: vec![], theme: Theme::default() }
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
