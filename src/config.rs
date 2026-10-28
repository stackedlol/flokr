//! ~/.config/flokr/config.toml — the only config file. Everything has a default.

use ratatui::style::Color;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Deserialize, Debug, Clone)]
#[serde(default)]
pub struct Config {
    pub sidebar_width: u16,
    /// Animate the working glyph. Off leaves it on a resting frame.
    pub animate: bool,
    /// Agent logos: "auto" (font when installed), "font", "text", "none".
    pub icons: String,
    pub default_agent: String,
    /// Desktop notification when an agent stops working. The whole point of a
    /// swarm is not watching every pane — including the one in front of you.
    pub notify: bool,
    /// Ring as well as show. The banner says which agent; the chime is what
    /// makes you look at all, which is the part that matters from another room.
    /// Independent of `notify`: silencing the banners leaves the chime alone.
    pub sound: bool,
    /// One audio file for every alert. Empty means look in
    /// `~/.config/flokr/sounds/` for `done.*` and `blocked.*`, then fall back
    /// to whatever chime the OS already ships.
    pub sound_path: String,
    /// Keep the `auto` snapshot current while the sidebar runs.
    pub autosave: bool,
    /// The CPU graph under the agents tree. Off leaves the tree the whole pane.
    pub cpu: bool,
    /// How many rows of braille the graph gets. Each row is four dots tall, so
    /// four rows is sixteen steps of vertical resolution — plenty for a strip
    /// this narrow, and the graph gives its rows back to the tree on a short
    /// pane whatever this says.
    pub cpu_height: u16,
    /// The memory gauge over the CPU graph: one thin bar of how much of the
    /// machine's RAM is spoken for. Off leaves the row to the tree.
    pub mem: bool,
    /// Each space wears its project's favicon, dithered into braille, in
    /// place of its dot. Off keeps the dots.
    pub favicons: bool,
    pub agents: BTreeMap<String, Agent>,
    pub spaces: Vec<Space>,
    pub theme: Theme,
}

/// Colors, as ANSI names. Shared by the sidebar TUI and the generated tmux.conf.
///
/// There is one mode and it is the terminal's: every value here names a slot in
/// the terminal's own palette rather than an `#rrggbb`, so flokr is whatever
/// kitty (or Ghostty, or Terminal.app) is set to and follows it when that
/// changes. Nothing is filled with a named colour — a block is `reverse`, which
/// is the only fill that stays legible in a palette flokr cannot see.
///
/// Valid values are `default` (the terminal's own foreground), `black`, `red`,
/// `green`, `yellow`, `blue`, `magenta`, `cyan`, `white`, their `bright*`
/// forms, and `colour0`–`colour255` for the rest of the 256-colour cube.
#[derive(Deserialize, Debug, Clone)]
#[serde(default)]
pub struct Theme {
    pub ink: String,      // near-black, text on light blocks
    pub text: String,     // primary text
    pub accent: String,   // cream: active tab, selected row
    pub dim: String,      // slate: secondary text
    pub line: String,     // rules in the sidebar
    pub faint: String,    // unfocused tab outlines
    pub panel: String,    // behind the sidebar and the bar; empty = transparent
    /// The ground under the bottom command bar — every prompt and picker.
    /// `black` is colour 0, the darkest slot in the terminal's own theme, so
    /// the bar reads as a bar against the panes above it without flokr naming
    /// a colour the palette never agreed to. Empty leaves it transparent, the
    /// way `panel` does, and the bar vanishes into whatever is behind it.
    pub bar: String,
    /// The bar's text: the terminal's own foreground, the cream a warm theme
    /// puts on that same near-black everywhere else.
    pub bar_text: String,
    pub sel: String,      // selected row background
    pub tab: String,      // inactive tab block
    pub border: String,   // pane border
    pub border_active: String,
    pub working: String,
    pub blocked: String,
    pub done: String,
    pub idle: String,
    /// A server that is up and answering. Off the four agent hues, so the one
    /// row in the tree that is not an agent does not borrow an agent's word.
    pub serving: String,
    /// Every agent logo is drawn in this one faded white, brand colours left
    /// out on purpose: the logo says which harness, the state glyph says how
    /// it is doing, and only the state glyph is allowed to carry colour.
    pub icon: String,
    /// The space and tab an agent runs in, on its own row. Two colours, because
    /// the pair is read as "which one of these is which" far more often than it
    /// is read for its text, and colour separates them before the marks do.
    /// Kept off the four status hues on purpose, so the state glyph still owns
    /// working/blocked/done/idle and nothing else on the row competes for them.
    pub space_tag: String,
    pub tab_tag: String,
    /// The card a swarm is drawn as: three or more agents working at once in
    /// one space, folded into one block with a border round it. Its own hue,
    /// off the four status hues and off the two tag hues, so the block reads
    /// as a thing of its own before any of its members are read.
    pub swarm: String,
    /// The CPU graph's lines, front to back. The list is the whole control:
    /// however many colours are named is how many lines the graph draws, with
    /// the cores split evenly between them, so four names is four lines and one
    /// name is the machine as a single trace.
    ///
    /// The bright slots, because the graph is the one thing in the sidebar that
    /// is texture rather than text — it has to read as movement at the edge of
    /// your eye, and the four status hues are already spoken for by the rows
    /// above it.
    pub graph: Vec<String>,
    /// The dot in front of each space, one colour a space, taken from this
    /// list in order and wrapping round. The dot used to wear the status of
    /// the agents inside; now it is the space's own mark, so three spaces
    /// read as three things at a glance and the state lives in the glyph
    /// and the cue beside it. The bright slots, like the graph, and none of
    /// the four status hues, so an orange dot never looks like "working".
    pub space_dots: Vec<String>,
}

impl Default for Theme {
    fn default() -> Self {
        Theme {
            ink: "black".into(),
            text: "default".into(),
            accent: "default".into(),
            dim: "brightblack".into(),
            // The chrome is the terminal's foreground, not its dim slot: kitty
            // draws its own tab bar and rules in the full-strength colour, and
            // flokr sitting next to it in brightblack is what made it read as
            // washed out. Only genuinely secondary things get dimmed.
            line: "default".into(),
            faint: "brightblack".into(),
            // Empty means transparent, so the terminal's background shows
            // through the chrome exactly as it does behind a shell.
            panel: String::new(),
            // Not transparent, unlike `panel`: a prompt opens over a pane, and
            // a transparent one is that pane with a cursor on it.
            bar: "black".into(),
            bar_text: "default".into(),
            sel: "brightblack".into(),
            tab: "default".into(),
            border: "default".into(),
            border_active: "default".into(),
            // Status is the one place a named colour earns its keep: these are
            // the four every palette agrees on, so "working" is the terminal's
            // yellow whatever that happens to be.
            working: "yellow".into(),
            blocked: "red".into(),
            done: "green".into(),
            idle: "blue".into(),
            serving: "cyan".into(),
            icon: "brightblack".into(),
            // The two hues the status four leave unused.
            space_tag: "magenta".into(),
            tab_tag: "cyan".into(),
            // The one bright slot nothing above the graph has claimed.
            swarm: "brightblue".into(),
            graph: ["brightmagenta", "brightyellow", "brightgreen", "brightcyan"]
                .map(String::from)
                .to_vec(),
            space_dots: ["brightmagenta", "brightcyan", "brightyellow", "brightgreen", "brightblue", "brightred"]
                .map(String::from)
                .to_vec(),
        }
    }
}

impl Theme {
    /// The chrome background as tmux spells it: `default` keeps it transparent.
    pub fn panel_bg(&self) -> &str {
        if self.panel.is_empty() { "default" } else { &self.panel }
    }

    /// The bottom bar's ground as tmux spells it; `default` is transparent.
    pub fn bar_bg(&self) -> &str {
        if self.bar.is_empty() { "default" } else { &self.bar }
    }
}

/// `#rrggbb` -> (r, g, b). Falls back to mid-grey on anything unparseable.
/// An ANSI colour name as ratatui knows it.
///
/// The names match tmux's, so one theme value drives both the TUI and the
/// generated tmux.conf. `Reset` is the important one: it means "whatever the
/// terminal already uses", which is how flokr inherits a theme it never sees.
/// Anything unrecognised falls back to `Reset` rather than inventing a colour.
pub fn color(name: &str) -> Color {
    let n = name.trim().to_ascii_lowercase();
    // A hex value from an older config, or an explicit 256-colour index.
    if let Some(h) = n.strip_prefix('#') {
        if let Ok(v) = u32::from_str_radix(h, 16) {
            if h.len() == 6 {
                return Color::Rgb((v >> 16) as u8, (v >> 8) as u8, v as u8);
            }
        }
        return Color::Reset;
    }
    if let Some(i) = n.strip_prefix("colour").or_else(|| n.strip_prefix("color")) {
        if let Ok(v) = i.parse::<u8>() {
            return Color::Indexed(v);
        }
    }
    match n.as_str() {
        "default" | "" => Color::Reset,
        "black" => Color::Black,
        "red" => Color::Red,
        "green" => Color::Green,
        "yellow" => Color::Yellow,
        "blue" => Color::Blue,
        "magenta" => Color::Magenta,
        "cyan" => Color::Cyan,
        // ANSI 7 is the palette's own "white", which is usually a light grey;
        // ratatui spells that Gray and reserves White for bright white (15).
        "white" => Color::Gray,
        "brightblack" | "gray" | "grey" => Color::DarkGray,
        "brightred" => Color::LightRed,
        "brightgreen" => Color::LightGreen,
        "brightyellow" => Color::LightYellow,
        "brightblue" => Color::LightBlue,
        "brightmagenta" => Color::LightMagenta,
        "brightcyan" => Color::LightCyan,
        "brightwhite" => Color::White,
        _ => Color::Reset,
    }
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

sidebar_width = 26
animate = true
icons = "auto"          # agent logos: auto | font | text | none
default_agent = "claude"

# Alerts. flokr interrupts you exactly once per agent per run of work, and only
# for an agent it watched work and then watched stop — never for a plain shell
# or an editor that merely went quiet. Which tab you happen to be in does not
# come into it: tmux cannot tell a pane you are reading from one buried behind
# a browser, so the tab you are "in" is where the ding matters most.
cpu = true              # the CPU graph under the agents tree
cpu_height = 4          # rows of braille it gets
mem = true              # the RAM gauge over it
favicons = true         # a space wears its project's favicon (flokr space icon)

notify = true           # desktop banner
sound = true            # ring as well — independent of notify, not a sub-switch
# sound_path = "~/sounds/ding.mp3"   # one file for every alert
#
# With no sound_path, flokr plays ~/.config/flokr/sounds/done.<ext> when an
# agent finishes and blocked.<ext> when one stops on a prompt (mp3, wav, aiff,
# m4a, ogg or flac; `notification.<ext>` covers both). Drop in whatever you
# like — flokr ships no audio of its own. `flokr ding` plays the current one
# and prints every file and player it resolved, which is where to look first if
# a chime ever goes missing. With no file and no player it falls back to the
# terminal bell, so `sound = true` is never silent.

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

# Colors. flokr wears the terminal's own palette, so these are ANSI names —
# default, black/red/green/yellow/blue/magenta/cyan/white, the bright* forms,
# or colour0-255 — not hex. Change your terminal theme and flokr follows it.
# [theme]
# panel   = ""             # empty: the terminal's background shows through
# bar      = "black"        # the bottom command bar: the theme's darkest slot
# bar_text = "default"      # on the terminal's own foreground, the cream
# dim     = "brightblack"  # secondary text, rules, pane borders
# working = "yellow"       # the status colours, in the terminal's own hues
# blocked = "red"
# done    = "green"
# idle    = "blue"
# space_tag = "magenta"    # the space and tab marks under an agent's row
# tab_tag   = "cyan"
# swarm     = "brightblue" # the border of a swarm's card in the tree
# graph = ["brightmagenta", "brightyellow", "brightgreen", "brightcyan"]
#                          # the CPU graph's lines. As many colours as you name
#                          # is as many lines it draws, cores split between them.
# space_dots = ["brightmagenta", "brightcyan", "brightyellow", "brightgreen", "brightblue", "brightred"]
#                          # the dot in front of each space, one colour a space, in order

# Spaces created on first `flokr`. Add more any time with `flokr space new`.
# [[spaces]]
# name = "flokr"
# path = "~/Downloads/flokr"
"##;

impl Default for Config {
    fn default() -> Self {
        Config {
            sidebar_width: 26,
            animate: true,
            icons: "auto".into(),
            default_agent: "claude".into(),
            notify: true,
            sound: true,
            sound_path: String::new(),
            autosave: true,
            cpu: true,
            cpu_height: 4,
            mem: true,
            favicons: true,
            agents: BTreeMap::new(),
            spaces: vec![],
            theme: Theme::default(),
        }
    }
}

impl Config {
    /// The agents shipped in DEFAULT_TOML (used when a config has no [agents]).
    pub fn builtin() -> Config {
        toml::from_str(DEFAULT_TOML).expect("default config parses")
    }

    /// Is there anything to deliver at all?
    ///
    /// `notify` and `sound` are two independent answers to "how", not a switch
    /// and its sub-switch: turning the banners off to stop macOS stacking them
    /// in Notification Centre should leave you the chime, which is the half
    /// that works from another room.
    pub fn alerting(&self) -> bool {
        self.notify || self.sound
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
