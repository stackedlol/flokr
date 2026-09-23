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

/// The working mark: a braille cell with one dot out, the gap travelling
/// clockwise round the rim. Six frames in one single-width cell.
///
/// The quadrant blocks this replaced redrew half the cell between frames, so
/// the mark flickered between shapes rather than moving. Here one frame differs
/// from the next by a single dot: the mass stays put and only the hole moves,
/// which is what makes it read as one thing turning rather than a cell
/// repainting. No font has to be installed for it, the way none did for blocks.
///
/// Six dots, not braille's full eight. A braille cell is fixed at four rows by
/// two columns, and at four rows the mark is a tall rectangle sitting in a
/// square cell — leaning against the line above and below it. Dropping the
/// bottom row gives three by two, which is as near square as a braille cell
/// gets, and the rim it leaves is a ring of exactly six dots with no interior,
/// so every frame is one step of the same turn.
pub const SPIN: [&str; 6] = ["⠾", "⠷", "⠯", "⠟", "⠻", "⠽"];
/// One full turn. Six frames at 80 ms, which is also the sidebar's tick, so
/// every redraw advances the gap exactly one dot and no frame is skipped or
/// held twice. 80 ms is the cadence terminal spinners settled on: slower reads
/// as stalled, faster smears the gap away and the cell looks static.
pub const SPIN_MS: u128 = 480;
/// A server that is up: a comet running round a two-by-two square. The
/// middle two rows of the cell only, so it sits at the height of the text
/// beside it rather than reaching the full four dots the working spinner
/// does — that one is the big figure, this is the small one, and the size
/// says which is which before the colour does. Eight frames, alternating
/// two dots lit and three: every step lights one corner at the head and
/// drops one at the tail, so the eye reads one thing moving rather than
/// four pictures shown in turn.
pub const SERVE: [&str; 8] = ["⠒", "⠲", "⠰", "⠴", "⠤", "⠦", "⠆", "⠖"];
/// One lap: eight frames at the sidebar's 80 ms tick, the same footing the
/// working spinner is on, so every redraw is exactly one step of the run.
pub const SERVE_MS: u128 = 640;
/// Filled LED for blocked, idle and unknown; colour alone separates them.
pub const LED: &str = "●";
/// Work that finished while you were elsewhere.
pub const DONE: &str = "✓";
/// A pane that is only a shell.
pub const QUIET: &str = "·";

/// The two marks that say where an agent is running: a nested square for the
/// space it belongs to, a hollow one for the tab inside it. The space mark
/// draws a box with something in it and the tab mark draws an empty one, which
/// is the same containment the sidebar's tree draws with indentation — so the
/// pair needs no legend. They stay one cell each, differ at a glance even
/// before colour, and each owns its own hue.
pub const SPACE_TAG: &str = "▣";
pub const TAB_TAG: &str = "▫";

/// The tab counter drawn under a space: the same hollow square [`TAB_TAG`]
/// marks a tab with, one per tab open in that space, and a filled one for the
/// tab you are sitting in. One glyph pair doing both jobs means the counter
/// reads as tabs the moment you have seen a tag, with no legend in between.
pub const TAB_MARK: &str = TAB_TAG;
pub const TAB_HERE: &str = "▪";

/// The mark on a row that is waiting for a person: a chevron pointing at the
/// name, in the status hue, breathing on the shared clock. It sits in the
/// column the selection bar uses, so a row either says "you are here" or "come
/// here" and never both — and it is the only thing in the sidebar that moves
/// without an agent moving it, which is what makes it findable from across a
/// room full of other terminals.
pub const READY: &str = "▸";

/// The mark a swarm's card wears in front of the space's name on its head.
pub const HIVE_ON: &str = "⬢";

/// The throttles on a card's head: one bar per member, standing at the
/// height of that member's churn the way the ram gauge stands at the
/// machine's. Index by level, 0 (no sample yet, or idle) to 4 (a screen
/// scrolling past) — five bars, so the four levels the trace draws sit one
/// step above the floor and a member at rest is still there to be counted.
pub const THROTTLE: [&str; 5] = ["▁", "▂", "▄", "▆", "█"];

/// The front of the pulse that runs a card's wall after a prompt goes out:
/// an arrow pointing into the member the prompt has just reached.
pub const FIRED: &str = "▶";

/// The connector that hangs an agent's space and tab off its own row, the same
/// elbows `tree` draws a directory's children with. The space branches mid-run
/// and the tab closes the run, so the two tags read as one stack belonging to
/// the line above them rather than as two loose rows.
pub const TREE_MID: &str = "├─";
pub const TREE_END: &str = "└─";

/// The spinner frame for a wall-clock instant, so every sidebar agrees on one.
pub fn spin_frame(ms: u128) -> &'static str {
    SPIN[((ms / (SPIN_MS / SPIN.len() as u128)) % SPIN.len() as u128) as usize]
}

/// The serving dot's frame at wall-clock `ms`, on the same clock as the spinner.
pub fn serve_frame(ms: u128) -> &'static str {
    SERVE[((ms / (SERVE_MS / SERVE.len() as u128)) % SERVE.len() as u128) as usize]
}

/// Milliseconds since the epoch — the clock both the spinner and the done-hold run on.
pub fn now_ms() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}
