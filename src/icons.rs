//! Agent logos and lifecycle-state glyphs, ported from herdr-icon-agent-ui.
//!
//! The logo says *which harness*; the state glyph says *how it is doing*. They
//! live in separate cells and only the state glyph carries colour — every logo
//! is drawn in one faded white (`theme.icon`), brand palettes deliberately left
//! out, so a column of agents reads as one thing with statuses on it.
//!
//! Logos come from the same Private Use Area block that plugin ships,
//! `U+E1A0..U+E1B0`, so an installed `Herdr Agent Icons Max` renders real marks.
//! Without the font every codepoint would be a tofu box, so `icons = "auto"`
//! looks for it once and otherwise falls back to a Unicode mark per agent.

use std::sync::OnceLock;

/// The plugin's font family, and the codepoint order it assigns.
pub const FONT_FAMILY: &str = "Herdr Agent Icons Max";

/// Agent → (PUA codepoint, text fallback). The first sixteen are the plugin's
/// own order; flokr's extras take the marks that read closest to their brand.
const LOGOS: &[(&str, char, &str)] = &[
    ("claude", '\u{e1a0}', "§"),
    ("codex", '\u{e1a1}', "Λ"),
    ("opencode", '\u{e1a2}', "◇"),
    ("omp", '\u{e1a3}', "Π"),
    ("cline", '\u{e1a4}', "∇"),
    ("mastracode", '\u{e1a5}', "∑"),
    ("kimi", '\u{e1a6}', "✨"),
    ("kilo", '\u{e1a7}', "♟"),
    ("maki", '\u{e1a8}', "✳"),
    ("pi", '\u{e1a9}', "π"),
    ("hermes", '\u{e1aa}', "☪"),
    ("cursor", '\u{e1ab}', "◆"),
    ("copilot", '\u{e1ac}', "⊙"),
    ("deepseek", '\u{e1ad}', "≋"),
    ("gemini", '\u{e1ae}', "✦"),
    ("gpt", '\u{e1af}', "✺"),
    ("qwen", '\u{e1b0}', "Ϙ"),
];

/// flokr's agent-type names, and the harness whose mark they should wear.
const ALIASES: &[(&str, &str)] = &[
    ("codehamr", "hermes"),
    ("hamr", "hermes"),
    ("cursor-agent", "cursor"),
    ("openai", "gpt"),
    ("chatgpt", "gpt"),
    ("aider", "cline"),
    ("goose", "maki"),
    ("grok", "kilo"),
    ("amp", "mastracode"),
];

/// The shell that is not an agent at all.
const SHELL_LOGO: &str = "›";
const UNKNOWN_LOGO: &str = "◇";

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    /// Render the PUA codepoints; needs the font installed and mapped.
    Font,
    /// Render a Unicode mark per agent; works in any terminal.
    Text,
    /// Draw no logo cell at all.
    None,
}

/// `auto` asks fontconfig once whether the icon font resolves, and caches it:
/// the sidebar redraws ten times a second and must not shell out to do it.
pub fn mode(setting: &str) -> Mode {
    match setting.trim() {
        "font" => Mode::Font,
        "text" => Mode::Text,
        "none" => Mode::None,
        _ => {
            static AUTO: OnceLock<Mode> = OnceLock::new();
            *AUTO.get_or_init(|| if font_installed() { Mode::Font } else { Mode::Text })
        }
    }
}

/// fc-match prints the family it would actually use, so an exact echo of the
/// name means the font is there. No fontconfig (the usual case on macOS) means
/// we cannot know, and guessing "font" would paint a column of tofu.
fn font_installed() -> bool {
    std::process::Command::new("fc-match")
        .args(["--format", "%{family}", FONT_FAMILY])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).split(',').any(|f| f.trim() == FONT_FAMILY))
        .unwrap_or(false)
}

fn canonical(kind: &str) -> &str {
    let k = kind.trim();
    ALIASES.iter().find(|(from, _)| *from == k).map_or(k, |(_, to)| *to)
}

/// The logo for an agent type. `shell` is the plain terminal, not a harness.
pub fn logo(kind: &str, mode: Mode) -> String {
    if mode == Mode::None {
        return String::new();
    }
    if kind.is_empty() || kind == "shell" {
        return SHELL_LOGO.to_string();
    }
    let k = canonical(kind);
    match LOGOS.iter().find(|(name, _, _)| *name == k) {
        Some((_, pua, text)) => match mode {
            Mode::Font => pua.to_string(),
            _ => (*text).to_string(),
        },
        // An agent type flokr has never heard of still gets a cell, so the
        // column stays aligned and the row still reads as an agent.
        None => UNKNOWN_LOGO.to_string(),
    }
}

// ── lifecycle-state glyphs ───────────────────────────────────────────

/// The working mark: a square node orbiting a square path, clockwise from the
/// top left. The corners are the four quadrant blocks; between them the node
/// lights the edge it is crossing, so the previous corner is still glowing as
/// the next one comes up and the node reads as travelling rather than jumping.
/// Eight frames in one single-width cell, all block elements — the node is the
/// same shape as the track it runs on, and no font has to be installed for it.
pub const ORBIT: [&str; 8] = [
    "▘", // top left
    "▀", // crossing the top edge
    "▝", // top right
    "▐", // crossing the right edge
    "▗", // bottom right
    "▄", // crossing the bottom edge
    "▖", // bottom left
    "▌", // crossing the left edge
];
/// One full lap. Eight frames at 100 ms, which is also the sidebar's tick, so
/// every redraw advances the node exactly one step and the orbit runs smooth.
pub const ORBIT_MS: u128 = 800;
/// Filled LED for blocked, idle and unknown; colour alone separates them.
pub const LED: &str = "●";
/// Work that finished while you were elsewhere.
pub const DONE: &str = "✓";
/// A pane that is only a shell.
pub const QUIET: &str = "·";

/// The orbit frame for a wall-clock instant, so every sidebar agrees on one.
pub fn orbit_frame(ms: u128) -> &'static str {
    ORBIT[((ms / (ORBIT_MS / ORBIT.len() as u128)) % ORBIT.len() as u128) as usize]
}

/// Milliseconds since the epoch — the clock both the orbit and the done-hold run on.
pub fn now_ms() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}
