//! The greeting: what a fresh space's main pane shows before it has a shell.
//!
//! It is hamr's startup header, worn by flokr. The lockup is the mark beside
//! the wordmark: one lowercase f cut in quarter-cell blocks, the hook and the bar of
//! a foundry's f with the shaft run on past the baseline and ground to a
//! point, so it reads as a blade and a signature and not as a font; and
//! `flokr` set in Snell Roundhand Black and resolved onto braille cells, two
//! by four dots to the cell, the way hamr's own name is. Both wear hamr's
//! diagonal gradient — pink into lilac into mint — and at rest catch the
//! light every five seconds or so. Behind it, a field of ` .:`: a soft glow
//! centred on the mark, roughed with value noise and put through an ordered
//! dither onto the character grid, which is the texture hamr bakes into its
//! backdrop, here computed live for the pane's own size.
//!
//! All of it arrives in a three-second intro drawn at 120 frames a second
//! (see "the intro" below): motes spiral in and decode the lockup cell by
//! cell, a shockwave rings out of it and resolves the field in its wake, and
//! the page under it decodes and draws itself in after.
//!
//! Under the lockup, the week: tokens and prompts by the hour for the last
//! seven days out of Claude Code's own session logs, drawn as two braille
//! lines over a row of day names. Under that, the three projects those logs
//! were most recently written in, as cards; arrows and 1–3 pick one and enter
//! opens a space on it and switches you there. Any other key takes the
//! greeting down and puts the login shell in its place — this process
//! *becomes* the shell, so the pane never notices the hand-off and no
//! `remain-on-exit` or wrapper script is involved. A redraw (ctrl-l, resize)
//! only redraws, so the settle-pass `_tidy` sends every new shell cannot
//! dismiss it by accident.

use crate::config::Config;
use crate::usage::{self, Project, Week};
use crate::{cli, graph, status, tmux};
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use ratatui::prelude::*;
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph};
use std::os::unix::process::CommandExt;
use std::sync::mpsc;
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime};

// ── the lockup ───────────────────────────────────────────────────────

/// The letter, cut in quarter-cell blocks so it stands exactly as tall as the
/// wordmark, stroke a cell and a half wide. Hook curling right at the top, the
/// bar through it, and the shaft carried a little below the line and ground to
/// a point at the bottom.
const MARK: &[&str] = &[
    "   ▗▟█▙",
    "  ▐█▘▝▀",
    " ▄▟█▄▄▖",
    "▀▀▜█▀▀▀",
    "  ▐█   ",
    "  ▐█   ",
    "   ▌   ",
];

/// The name as a dot-matrix wordmark: Snell Roundhand Black at 380pt,
/// resolved onto braille cells, 37 by 7. Each cell (U+2800..U+28FF) carries
/// its own 2x4 grid of dots, eight times the density of a glyph a cell, which
/// is what lets a script face keep its hairlines at seven rows. Derived, not
/// drawn: the face is cut out of SnellRoundhand.ttc, set white on black by
/// ffmpeg's drawtext, and each dot lit where its patch of the render is more
/// than an eighth ink. The recipe is hamr's (.pi/bin/dotword.py).
const WORDMARK: &[&str] = &[
    "     ⢀⣤⡶⠛⢙⣿⣿⡿⠁          ⣰⣿⣿⠃",
    "   ⢀⣴⣿⠟ ⢠⣾⣿⡟⠁          ⣼⣿⡿⠁",
    "  ⢠⣾⣿⠋ ⣠⣿⣿⠏   ⣀⣀     ⢀⣾⣿⡟⠁⣀⡀       ⣀⣀",
    "⠈⣹⣿⣿⠋⠉⣹⣿⣿⠃⢀⣴⣾⡿⠋⠉⣿⣦⡀ ⢠⣾⣿⣿⠖⢻⣿⣿⡆ ⣼⣿⣿⣷⣾⣿⡟",
    "⣰⣿⣿⠃ ⣴⣿⡿⠁⢀⣾⣿⡟  ⣸⣿⣿⠙⣲⣿⣿⠟⠷⣶⣟⠛⠉⢀⣼⣿⡿⠋⠈⠻⠿⠧",
    "⣿⣿⠃ ⢰⣿⣿⢁⡠⠞⣿⣿ ⢀⣼⣿⠿⠁⣰⣿⣿⠋ ⢼⣿⣿⢃⣠⣾⣿⡟",
    "⡿⠁   ⠉⠋⠉   ⠉⠙⠋⠉⠁  ⠉⠉⠁  ⠈⠙⠋⠉⠈⠉⠉",
];

const NAME: &str = "flokr";
/// Columns between the mark and the wordmark.
const LOCKUP_GAP: usize = 2;

/// Stack two pieces of art side by side on a common baseline: the shorter
/// hangs off the bottom of the taller.
fn beside(left: &[&str], right: &[&str], gap: usize) -> Vec<String> {
    let height = left.len().max(right.len());
    let cols = |art: &[&str]| art.iter().map(|r| r.chars().count()).max().unwrap_or(0);
    let (lc, rc) = (cols(left), cols(right));
    let pad = |art: &[&str], row: usize, cols: usize| -> String {
        let i = row as isize - (height - art.len()) as isize;
        let s = if i < 0 { "" } else { art[i as usize] };
        let n = s.chars().count();
        format!("{s}{}", " ".repeat(cols.saturating_sub(n)))
    };
    (0..height)
        .map(|row| {
            let line = format!("{}{}{}", pad(left, row, lc), " ".repeat(gap), pad(right, row, rc));
            line.trim_end().to_string()
        })
        .collect()
}

/// Mark and wordmark as one piece, so the gradient runs across both.
fn lockup() -> &'static [String] {
    static L: OnceLock<Vec<String>> = OnceLock::new();
    L.get_or_init(|| beside(MARK, WORDMARK, LOCKUP_GAP))
}

fn width_of(art: &[String]) -> usize {
    art.iter().map(|r| r.chars().count()).max().unwrap_or(0)
}

// ── hamr's palette ───────────────────────────────────────────────────

type Rgb = [f32; 3];

/// The diagonal gradient, top-left to bottom-right: pink, lilac, mint.
const STOPS: [Rgb; 3] = [[242.0, 168.0, 196.0], [197.0, 182.0, 227.0], [166.0, 216.0, 176.0]];
const PINK: Color = Color::Rgb(242, 168, 196);
const LILAC: Color = Color::Rgb(197, 182, 227);
const MINT: Color = Color::Rgb(166, 216, 176);
const WHITE: Color = Color::Rgb(244, 242, 245);
const SLATE: Color = Color::Rgb(141, 139, 150);
const ASH: Color = Color::Rgb(95, 93, 102);
const FAINT: Color = Color::Rgb(72, 70, 80);
/// The dither field: a step under the hint, so it reads as grain and not text.
const GRAIN: Color = Color::Rgb(58, 56, 66);

// ── motion ───────────────────────────────────────────────────────────

/// Length of the intro; "the intro" below has what happens inside it.
const INTRO_MS: f32 = 3000.0;
/// Full gradient rotations the sweep performs before settling.
const INTRO_SWEEPS: f32 = 2.5;
/// Half-width of the shine band, in gradient units.
const SHINE_HALF_WIDTH: f32 = 0.18;
/// One pass of the shimmer across the settled lockup.
const SHIMMER_PERIOD_MS: f32 = 5200.0;
/// Fraction of the period the band is travelling; the rest is a rest beat.
const SHIMMER_DUTY: f32 = 0.62;
/// Peak whiteness of the band, on the same scale as the intro shine.
const SHIMMER_STRENGTH: f32 = 0.55;
/// Frame interval while anything is moving: 120 a second. tmux and the
/// terminal decide how many of them reach the glass; this is what is offered.
const FRAME: Duration = Duration::from_micros(8_333);
/// Cadence once settled, while the band is travelling and while it rests.
const SHIMMER_TICK: Duration = Duration::from_millis(66);
const REST_TICK: Duration = Duration::from_millis(250);

#[derive(Clone, Copy)]
struct Shine {
    strength: f32,
    pos: f32,
}

fn mix(a: Rgb, b: Rgb, k: f32) -> Rgb {
    let k = k.clamp(0.0, 1.0);
    [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k]
}

/// `c` taken `k` of the way to white.
fn whiten(c: Rgb, k: f32) -> Rgb {
    [c[0] + (255.0 - c[0]) * k, c[1] + (255.0 - c[1]) * k, c[2] + (255.0 - c[2]) * k]
}

fn rgb(c: Rgb) -> Color {
    Color::Rgb(c[0].round() as u8, c[1].round() as u8, c[2].round() as u8)
}

fn rgb_of(c: Color) -> Option<Rgb> {
    match c {
        Color::Rgb(r, g, b) => Some([r as f32, g as f32, b as f32]),
        _ => None,
    }
}

/// The bare gradient at `t` in 0..=1 along the diagonal.
fn stop_rgb(t: f32) -> Rgb {
    let seg = t.clamp(0.0, 1.0) * (STOPS.len() - 1) as f32;
    let i = (seg.floor() as usize).min(STOPS.len() - 2);
    mix(STOPS[i], STOPS[i + 1], seg - i as f32)
}

/// How much `shine` whitens the point `t` along the diagonal.
fn shine_k(t: f32, s: Shine) -> f32 {
    if s.strength <= 0.0 {
        return 0.0;
    }
    (1.0 - (t - s.pos).abs() / SHINE_HALF_WIDTH).max(0.0) * s.strength
}

/// The gradient's colour at `t` in 0..=1 along the diagonal, lit by `shine`.
fn gradient(t: f32, shine: Option<Shine>) -> Color {
    let c = stop_rgb(t);
    match shine.map(|s| shine_k(t, s)) {
        Some(k) if k > 0.0 => rgb(whiten(c, k)),
        _ => rgb(c),
    }
}

/// Art coloured along the diagonal, `phase` shifting the gradient along it.
/// Blank cells are left blank, so the field behind shows through them.
fn gradient_art(art: &[String], phase: f32, shine: Option<Shine>) -> Vec<Line<'static>> {
    let rows = art.len();
    let cols = width_of(art);
    let (xs, ys) = ((cols.max(2) - 1) as f32, (rows.max(2) - 1) as f32);
    let phase = phase.rem_euclid(1.0);
    art.iter()
        .enumerate()
        .map(|(y, line)| {
            let mut spans: Vec<Span> = vec![];
            let mut blank = String::new();
            for (x, ch) in line.chars().enumerate() {
                if ch == ' ' {
                    blank.push(' ');
                    continue;
                }
                if !blank.is_empty() {
                    spans.push(Span::raw(std::mem::take(&mut blank)));
                }
                let base = (x as f32 / xs + y as f32 / ys) / 2.0;
                let t = if phase == 0.0 { base } else { (base + phase).rem_euclid(1.0) };
                spans.push(Span::styled(ch.to_string(), Style::default().fg(gradient(t, shine))));
            }
            Line::from(spans)
        })
        .collect()
}

/// Ease-out cubic: fast out of the gate, settling gently.
fn ease(p: f32) -> f32 {
    1.0 - (1.0 - p).powi(3)
}

/// The settled lockup's shimmer: the gradient stays put and only a highlight
/// band travels the diagonal, so the mark reads as catching the light rather
/// than cycling hue. `None` between passes.
fn shimmer(elapsed_ms: f32) -> Option<Shine> {
    let cycle = (elapsed_ms % SHIMMER_PERIOD_MS) / SHIMMER_PERIOD_MS;
    if cycle > SHIMMER_DUTY {
        return None;
    }
    let travel = cycle / SHIMMER_DUTY;
    Some(Shine {
        strength: SHIMMER_STRENGTH * (std::f32::consts::PI * travel).sin(),
        pos: -SHINE_HALF_WIDTH + travel * (1.0 + 2.0 * SHINE_HALF_WIDTH),
    })
}

// ── the field ────────────────────────────────────────────────────────

/// The ordered dither's threshold map, hamr's own.
const BAYER8: [[u8; 8]; 8] = [
    [0, 32, 8, 40, 2, 34, 10, 42],
    [48, 16, 56, 24, 50, 18, 58, 26],
    [12, 44, 4, 36, 14, 46, 6, 38],
    [60, 28, 52, 20, 62, 30, 54, 22],
    [3, 35, 11, 43, 1, 33, 9, 41],
    [51, 19, 59, 27, 49, 17, 57, 25],
    [15, 47, 7, 39, 13, 45, 5, 37],
    [63, 31, 55, 23, 61, 29, 53, 21],
];
/// Sparse to dense; a space first, so most of the pane stays the pane.
const RAMP: &[char] = &[' ', '.', ':'];
/// Above one keeps the ink on the lit ground and empties the shadows.
const GAMMA: f32 = 1.7;

/// A repeatable 0..1 for a lattice point: integer hash, no crate.
fn hash(x: i32, y: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(374_761_393) ^ (y as u32).wrapping_mul(668_265_263) ^ seed.wrapping_mul(2_246_822_519);
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    h ^= h >> 16;
    (h & 0xffff) as f32 / 65_535.0
}

/// Value noise: the hash on an integer lattice, smoothly interpolated between.
fn noise(u: f32, v: f32, seed: u32) -> f32 {
    let (x0, y0) = (u.floor(), v.floor());
    let (fx, fy) = (u - x0, v - y0);
    let s = |t: f32| t * t * (3.0 - 2.0 * t);
    let (sx, sy) = (s(fx), s(fy));
    let (xi, yi) = (x0 as i32, y0 as i32);
    let top = hash(xi, yi, seed) * (1.0 - sx) + hash(xi + 1, yi, seed) * sx;
    let bot = hash(xi, yi + 1, seed) * (1.0 - sx) + hash(xi + 1, yi + 1, seed) * sx;
    top * (1.0 - sy) + bot * sy
}

/// The field's brightness at a cell: a glow centred on the lockup, roughed
/// with two octaves of noise so it has grain rather than rings. A cell is
/// about twice as tall as it is wide, so x is halved to keep the glow round.
fn field(x: u16, y: u16, centre: (f32, f32), radius: f32) -> f32 {
    let (u, v) = (x as f32 * 0.5, y as f32);
    let (dx, dy) = (u - centre.0, v - centre.1);
    let glow = (-(dx * dx + dy * dy) / (2.0 * radius * radius)).exp();
    let n = 0.6 * noise(u / 5.0, v / 5.0, 7) + 0.4 * noise(u / 2.0, v / 2.0, 19);
    // Less a floor, so the corners go to nothing: an ordered dither puts a
    // stipple on any brightness at all, and the field should end before the
    // pane does.
    (glow * (0.35 + 0.9 * n) - 0.12).max(0.0)
}

/// Where the glow is centred, in the field's half-column units: the middle
/// of the lockup.
fn field_centre(lockup_rect: Rect) -> (f32, f32) {
    ((lockup_rect.x as f32 + lockup_rect.width as f32 / 2.0) * 0.5, lockup_rect.y as f32 + lockup_rect.height as f32 / 2.0)
}

fn field_radius(area: Rect) -> f32 {
    ((area.width as f32 * 0.5).max(area.height as f32) * 0.30).max(6.0)
}

/// The glyph a field level `v` in 0..=1 puts at a cell: a step off the ramp,
/// an 8x8 Bayer offset breaking each level into stipple.
fn grain_glyph(v: f32, x: u16, y: u16) -> char {
    // Nothing is nothing: the dither scatters a level, and scattering black
    // would stipple the unrevealed field.
    if v <= 0.0 {
        return ' ';
    }
    let levels = (RAMP.len() - 1) as f32;
    let mut t = v.powf(GAMMA);
    t += (BAYER8[(y & 7) as usize][(x & 7) as usize] as f32 / 63.0 - 0.5) / levels;
    let i = (t * levels).round().clamp(0.0, levels) as usize;
    RAMP[i]
}

/// The field for a pane, resolved to `reveal` of its full strength.
fn field_rows(area: Rect, lockup_rect: Rect, reveal: f32) -> Vec<String> {
    let centre = field_centre(lockup_rect);
    let radius = field_radius(area);
    (0..area.height)
        .map(|y| (0..area.width).map(|x| grain_glyph((field(x, y, centre, radius) * reveal).clamp(0.0, 1.0), x, y)).collect())
        .collect()
}

// ── the week ─────────────────────────────────────────────────────────

/// Rows of braille the graph gets: five is twenty steps, enough for a week.
const PLOT_H: u16 = 5;
/// Cells across at most: 168 hours at two an hour, one dot column an hour.
const PLOT_W: u16 = (usage::HOURS / 2) as u16;

/// `n` samples out of `data`, each the mean of its share of the run.
fn resample(data: &[f32], n: usize) -> Vec<f32> {
    if data.is_empty() || n == 0 {
        return vec![0.0; n];
    }
    (0..n)
        .map(|i| {
            let lo = i * data.len() / n;
            let hi = ((i + 1) * data.len() / n).max(lo + 1).min(data.len());
            data[lo..hi].iter().sum::<f32>() / (hi - lo) as f32
        })
        .collect()
}

/// A series smoothed over three hours and scaled to its own peak, so two
/// lines a thousandfold apart in units share one plot on shape alone.
fn shape(raw: &[f32]) -> Vec<f32> {
    let n = raw.len();
    let smooth: Vec<f32> = (0..n)
        .map(|i| {
            let lo = i.saturating_sub(1);
            let hi = (i + 2).min(n);
            raw[lo..hi].iter().sum::<f32>() / (hi - lo) as f32
        })
        .collect();
    let max = smooth.iter().cloned().fold(0.0, f32::max);
    if max <= 0.0 {
        return vec![0.0; n];
    }
    smooth.iter().map(|v| v / max).collect()
}

/// `947M`, `12.4k`, `84`: a count at three significant figures or fewer.
fn short(n: u64) -> String {
    let f = n as f64;
    let (v, unit) = if f >= 1e9 {
        (f / 1e9, "B")
    } else if f >= 1e6 {
        (f / 1e6, "M")
    } else if f >= 1e3 {
        (f / 1e3, "k")
    } else {
        return n.to_string();
    };
    if v >= 100.0 {
        format!("{v:.0}{unit}")
    } else if v >= 10.0 {
        format!("{v:.1}{unit}")
    } else {
        format!("{v:.2}{unit}")
    }
}

/// `2h`, `3d`, `just now`: how long since.
fn ago(at: SystemTime) -> String {
    let s = SystemTime::now().duration_since(at).map(|d| d.as_secs()).unwrap_or(0);
    match s {
        0..=59 => "just now".into(),
        60..=3599 => format!("{}m ago", s / 60),
        3600..=86_399 => format!("{}h ago", s / 3600),
        _ => format!("{}d ago", s / 86_400),
    }
}

fn tilde(p: &str) -> String {
    let home = crate::config::home().to_string_lossy().into_owned();
    match p.strip_prefix(&home) {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("~{rest}"),
        _ => p.to_string(),
    }
}

/// `text` cut to `w` cells, keeping its tail behind an ellipsis: the end of a
/// path is the part that says which project.
fn tail(text: &str, w: usize) -> String {
    let n = text.chars().count();
    if n <= w {
        return text.to_string();
    }
    if w == 0 {
        return String::new();
    }
    let keep: String = text.chars().skip(n - (w - 1)).collect();
    format!("…{keep}")
}

// ── state ────────────────────────────────────────────────────────────

/// One card: a project, its branch looked up once.
struct Card {
    project: Project,
    branch: String,
}

struct State {
    start: Instant,
    week: Option<Week>,
    cards: Vec<Card>,
    selected: usize,
    /// The settled field, per pane size: once the intro is over it never
    /// changes.
    field: Option<((u16, u16), Vec<String>)>,
    /// When the week and the cards came in, in ms from the start: the graph
    /// and the cards make their entrance from their slot in the intro or
    /// from then, whichever is later.
    loaded_ms: Option<f32>,
    /// The intro's precomputed geometry, for the pane as it is now.
    stage: Option<Stage>,
}

impl State {
    fn elapsed_ms(&self) -> f32 {
        self.start.elapsed().as_secs_f32() * 1000.0
    }
    fn graph_t0(&self) -> Option<f32> {
        self.loaded_ms.map(|l| l.max(GRAPH_START))
    }
    fn cards_t0(&self) -> Option<f32> {
        self.loaded_ms.map(|l| l.max(CARDS_START))
    }
    /// Whether anything on the page is still moving at `t`, and wants the
    /// full frame rate.
    fn animating(&self, t: f32) -> bool {
        if t < INTRO_MS {
            return true;
        }
        let (Some(g), Some(c)) = (self.graph_t0(), self.cards_t0()) else { return false };
        t < g + GRAPH_MS || t < c + 2.0 * CARD_STAGGER + CARD_MS
    }

    /// Open the selected card's project and take the card down: it is a space
    /// now, and the cards are for the projects that are not.
    fn open_selected(&mut self, cfg: &Config) -> Result<(), String> {
        if self.selected >= self.cards.len() {
            return Ok(());
        }
        open(cfg, &self.cards[self.selected])?;
        self.cards.remove(self.selected);
        if self.selected > 0 && self.selected >= self.cards.len() {
            self.selected = self.cards.len() - 1;
        }
        Ok(())
    }
}

/// The week and the recent projects, read off the disk: a background job,
/// so the mark is up before the first log is opened.
fn load() -> mpsc::Receiver<(Week, Vec<Card>)> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let open: Vec<String> = tmux::sessions().into_iter().map(|s| s.path).filter(|p| !p.is_empty()).collect();
        let cards = usage::recent(3, &open)
            .into_iter()
            .map(|project| Card { branch: status::git_branch(&project.path).unwrap_or_default(), project })
            .collect();
        let week = usage::week();
        let _ = tx.send((week, cards));
    });
    rx
}

/// Open a space on the card's project and switch the client to it. The
/// space may already exist; `space_new` hands that one back.
fn open(cfg: &Config, card: &Card) -> Result<(), String> {
    let name = cli::space_new(cfg, &card.project.name, Some(&card.project.path))?;
    // The space is made either way; a client that cannot be switched (none
    // attached) is not a reason to take the greeting down.
    let _ = tmux::run(&["switch-client", "-t", &format!("{name}:")]);
    Ok(())
}

pub fn run(cfg: Config) -> Result<(), String> {
    // The greeting is already clean; the settle pass that clears a fresh
    // shell's smeared prompt has nothing to do here, and its ctrl-l would only
    // repaint what is already painted.
    if let Some(me) = tmux::current_pane_id() {
        tmux::set_pane_opt(&me, "@flokr_tidied", "1");
    }

    let mut st = State { start: Instant::now(), week: None, cards: vec![], selected: 0, field: None, loaded_ms: None, stage: None };
    let rx = load();

    let mut term = ratatui::init();
    let mut next = Instant::now();
    let mut open_checked = Instant::now();
    let result = loop {
        if st.week.is_none() {
            if let Ok((week, cards)) = rx.try_recv() {
                st.week = Some(week);
                st.cards = cards;
                st.loaded_ms = Some(st.elapsed_ms());
            }
        }
        // A cold start builds its spaces one after another, so the first
        // greeting up reads the open spaces before the rest exist and offers
        // cards for them. Look again once a second and drop those; the cards
        // draw in after the intro, by when the list is right.
        if !st.cards.is_empty() && open_checked.elapsed() >= Duration::from_secs(1) {
            open_checked = Instant::now();
            let open: Vec<String> = tmux::sessions().into_iter().map(|s| s.path).collect();
            st.cards.retain(|c| !open.contains(&c.project.path));
            st.selected = st.selected.min(st.cards.len().saturating_sub(1));
        }
        let t = st.elapsed_ms();
        if let Err(e) = term.draw(|f| draw(f, &mut st, t)) {
            break Err(e.to_string());
        }
        // While anything moves, hold a 120 Hz beat against the clock rather
        // than sleeping a fixed tick after each draw: the time a frame takes
        // comes out of the wait instead of being added to it, and a frame
        // that runs long is dropped rather than owed. A key that wakes the
        // loop early redraws without moving the beat.
        let now = Instant::now();
        let wait = if st.animating(st.elapsed_ms()) {
            if now >= next {
                next += FRAME;
                if next < now {
                    next = now;
                }
            }
            next.saturating_duration_since(now)
        } else {
            next = now;
            if shimmer(st.elapsed_ms()).is_some() || st.week.is_none() {
                SHIMMER_TICK
            } else {
                REST_TICK
            }
        };
        match event::poll(wait).and_then(|p| if p { event::read().map(Some) } else { Ok(None) }) {
            Ok(Some(Event::Key(k))) => {
                if k.kind == KeyEventKind::Release {
                    continue;
                }
                let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
                let n = st.cards.len();
                match k.code {
                    KeyCode::Char('l') if ctrl => {}
                    KeyCode::Left | KeyCode::BackTab if n > 0 => st.selected = (st.selected + n - 1) % n,
                    KeyCode::Right | KeyCode::Tab if n > 0 => st.selected = (st.selected + 1) % n,
                    KeyCode::Char(c @ '1'..='3') if (c as usize - '1' as usize) < n => {
                        st.selected = c as usize - '1' as usize;
                        if let Err(e) = st.open_selected(&cfg) {
                            break Err(e);
                        }
                    }
                    KeyCode::Enter if n > 0 => {
                        if let Err(e) = st.open_selected(&cfg) {
                            break Err(e);
                        }
                    }
                    _ => break Ok(()),
                }
            }
            Ok(_) => {}
            Err(e) => break Err(e.to_string()),
        }
    };
    ratatui::restore();
    result?;

    // Become the shell. Only a failed exec returns, and then there is nothing
    // in the pane but this process, so say why before it goes.
    let sh = cli::shell_path();
    let err = std::process::Command::new(&sh).arg("-l").exec();
    Err(format!("{sh}: {err}"))
}

// ── drawing ──────────────────────────────────────────────────────────

/// The one line of onboarding under the mark, widest first: the line has to
/// fit, and a narrow pane gets the short form rather than a wrapped one.
const HINTS_CARDS: &[&str] = &[
    "←→ 1-3 pick a project · enter opens a space on it · any other key for the shell",
    "←→ pick · enter opens a space · any other key shell",
    "←→ enter open · any key shell",
    "any key shell",
];
const HINTS_PLAIN: &[&str] = &[
    "any key for the shell · ^b s spaces · ^b n new agent · ^b q detach",
    "any key shell · ^b s spaces · ^b n agent",
    "any key shell",
];

fn hint_for(width: usize, cards: bool) -> String {
    let set = if cards { HINTS_CARDS } else { HINTS_PLAIN };
    set.iter()
        .find(|h| h.chars().count() <= width)
        .map(|h| h.to_string())
        .unwrap_or_else(|| set[set.len() - 1].chars().take(width).collect())
}

/// Card geometry for a pane `width` wide: (card width, gap), or none when
/// three would not fit legibly.
fn card_w(width: u16) -> Option<u16> {
    let gap = 2;
    let w = width.saturating_sub(4 + 2 * gap) / 3;
    (w >= 16).then_some(w.min(30))
}

const CARD_H: u16 = 4;
/// Title, plot, day names.
const GRAPH_H: u16 = PLOT_H + 2;

/// The page `elapsed` ms after the greeting started.
fn draw(f: &mut Frame, st: &mut State, elapsed: f32) {
    let area = f.area();
    f.render_widget(Clear, area);
    if area.width < 12 || area.height < 3 {
        return;
    }
    let progress = (elapsed / INTRO_MS).min(1.0);

    // The narrow form: mark over name. The lockup needs room to breathe.
    let art_h = lockup().len() as u16;
    let stacked = (area.width as usize) < width_of(lockup()) + 4;
    let head_h = if stacked { MARK.len() as u16 + 2 } else { art_h };
    let head_w = if stacked { MARK[0].chars().count() as u16 } else { width_of(lockup()) as u16 };

    // What fits, dropped from the bottom: cards, then the graph, then the hint.
    let has_cards = !st.cards.is_empty() && card_w(area.width).is_some();
    let graph_w = (area.width.saturating_sub(4)).min(PLOT_W + 2);
    let mut show_hint = true;
    let mut show_graph = graph_w >= 24;
    let mut show_cards = has_cards;
    let need = |hint: bool, graph: bool, cards: bool| -> u16 {
        head_h + if hint { 2 } else { 0 } + if graph { 2 + GRAPH_H } else { 0 } + if cards { 2 + CARD_H } else { 0 }
    };
    if need(show_hint, show_graph, show_cards) > area.height {
        show_cards = false;
    }
    if need(show_hint, show_graph, show_cards) > area.height {
        show_graph = false;
    }
    if need(show_hint, show_graph, show_cards) > area.height {
        show_hint = false;
    }
    let block_h = need(show_hint, show_graph, show_cards).min(area.height);
    let top = area.y + area.height.saturating_sub(block_h) / 2;
    let head = Rect {
        x: area.x + area.width.saturating_sub(head_w) / 2,
        y: top,
        width: head_w.min(area.width),
        height: head_h.min(area.height.saturating_sub(top - area.y)),
    };

    let name_row = (stacked && head.height >= MARK.len() as u16 + 2).then(|| Rect { x: area.x, y: head.y + MARK.len() as u16 + 1, width: area.width, height: 1 });
    let name = || Line::from(Span::styled(NAME, Style::default().fg(MINT)));

    // The field and the mark. Through the intro both are painted cell by
    // cell as they arrive; after it, the settled field once per size with the
    // lockup over it — the frame the intro lands on.
    if progress < 1.0 {
        let art = if stacked { mark_art() } else { lockup() };
        let key = (area, head, stacked);
        if st.stage.as_ref().map(|s| s.key) != Some(key) {
            st.stage = Some(Stage::new(key, art));
        }
        if let Some(stage) = &st.stage {
            paint_intro(f.buffer_mut(), stage, art, elapsed);
        }
        if let Some(r) = name_row {
            f.render_widget(Paragraph::new(decode(name(), elapsed, NAME_AT, NAME_SPAN, true, 5)).centered(), r);
        }
    } else {
        st.stage = None;
        let key = (area.width, area.height);
        if st.field.as_ref().map(|(k, _)| *k) != Some(key) {
            st.field = Some((key, field_rows(area, head, 1.0)));
        }
        let grain = Style::default().fg(GRAIN);
        let lines: Vec<Line> = st.field.as_ref().unwrap().1.iter().map(|r| Line::from(Span::styled(r.clone(), grain))).collect();
        f.render_widget(Paragraph::new(lines), area);

        if stacked {
            let art = gradient_art(mark_art(), 0.0, shimmer(elapsed));
            f.render_widget(Paragraph::new(art), Rect { height: (MARK.len() as u16).min(head.height), ..head });
            if let Some(r) = name_row {
                f.render_widget(Paragraph::new(name()).centered(), r);
            }
        } else {
            f.render_widget(Paragraph::new(gradient_art(lockup(), 0.0, shimmer(elapsed))), head);
        }
    }

    let mut y = head.y + head_h + 1;
    if show_hint {
        let hint = hint_for(area.width.saturating_sub(2) as usize, has_cards);
        let r = Rect { x: area.x, y, width: area.width, height: 1 };
        f.render_widget(Clear, r);
        let line = decode(Line::from(Span::styled(hint, Style::default().fg(FAINT))), elapsed, HINT_START, HINT_SPAN, true, 3);
        f.render_widget(Paragraph::new(line).centered(), r);
        y += 2;
    }
    if show_graph {
        let r = Rect { x: area.x + area.width.saturating_sub(graph_w) / 2, y, width: graph_w, height: GRAPH_H };
        f.render_widget(Clear, r);
        if elapsed >= GRAPH_START {
            draw_week(f, r, st.week.as_ref(), st.graph_t0().map_or(0.0, |g| elapsed - g));
        }
        y += GRAPH_H + 1;
    }
    if show_cards {
        y += 1;
        draw_cards(f, area, y, st, elapsed);
    }

    // Last, what passes over all of it.
    if let Some(stage) = st.stage.as_ref().filter(|_| progress < 1.0) {
        paint_overlay(f.buffer_mut(), stage, elapsed);
    }
}

/// The week, `local` ms into its entrance: the title decodes, then the lines
/// draw themselves in left to right behind a bright head.
fn draw_week(f: &mut Frame, r: Rect, week: Option<&Week>, local: f32) {
    f.render_widget(Clear, r);
    let faint = Style::default().fg(FAINT);
    let title = Rect { height: 1, ..r };
    let Some(w) = week else {
        f.render_widget(Paragraph::new(Line::from(Span::styled("reading the week…", faint))).centered(), title);
        return;
    };
    let plot_w = r.width.saturating_sub(2) as usize;
    let cols = plot_w * 2;

    // The title: the two totals, each in its line's colour, and the span.
    let dot = "● ";
    let head = Line::from(vec![
        Span::styled(dot, Style::default().fg(PINK)),
        Span::styled(format!("{} tokens", short(w.total_tokens())), Style::default().fg(WHITE)),
        Span::styled("    ", faint),
        Span::styled(dot, Style::default().fg(MINT)),
        Span::styled(format!("{} prompts", w.total_prompts()), Style::default().fg(WHITE)),
        Span::styled("    ", faint),
        Span::styled("last 7 days", Style::default().fg(SLATE)),
    ]);
    f.render_widget(Paragraph::new(decode(head, local, 0.0, 260.0, true, 7)).centered(), title);

    // The lines, the newest hour against the right edge.
    let tokens: Vec<f32> = w.tokens.iter().map(|v| *v as f32).collect();
    let prompts: Vec<f32> = w.prompts.iter().map(|v| *v as f32).collect();
    let series = [resample(&shape(&tokens), cols), resample(&shape(&prompts), cols)];
    let lines = graph::plot(&series, &[PINK, MINT], plot_w, PLOT_H as usize);
    let plot = Rect { x: r.x + 1, y: r.y + 1, width: plot_w as u16, height: PLOT_H };
    f.render_widget(Paragraph::new(lines), plot);

    // Day names under their midnights, a tick at each; the partial first day
    // gets its name only if there is room for it before the first tick.
    let mut days: Vec<char> = vec![' '; plot_w];
    let mut put = |x: usize, s: &str| {
        for (i, c) in s.chars().enumerate() {
            if x + i < plot_w {
                days[x + i] = c;
            }
        }
    };
    let first_tick = w.midnights.first().map(|(h, _)| h * cols / usage::HOURS / 2).unwrap_or(plot_w);
    if first_tick >= 5 {
        put(0, w.first_day);
    }
    for (h, name) in &w.midnights {
        let x = h * cols / usage::HOURS / 2;
        put(x, &format!("╵{name}"));
    }
    let label: String = days.into_iter().collect();
    let spans: Vec<Span> = label
        .chars()
        .map(|c| Span::styled(c.to_string(), Style::default().fg(if c == '╵' { FAINT } else { SLATE })))
        .collect();
    let foot = Rect { x: r.x + 1, y: r.y + 1 + PLOT_H, width: plot_w as u16, height: 1 };
    f.render_widget(Paragraph::new(Line::from(spans)), foot);

    let reveal = ease_in_out(local / GRAPH_MS);
    if reveal < 1.0 {
        wipe(f.buffer_mut(), Rect { height: PLOT_H + 1, ..plot }, PLOT_H, reveal);
    }
}

/// What has been drawn into `r` as seen `reveal` of the way through its
/// draw-in: nothing ahead of the head, the last few cells behind it lit
/// towards white, and a faint beam riding the head down the top `beam_rows`.
fn wipe(buf: &mut Buffer, r: Rect, beam_rows: u16, reveal: f32) {
    const TRAIL: f32 = 3.0;
    let head = reveal * r.width as f32;
    let beam = (std::f32::consts::PI * reveal).sin();
    let hx = head.floor() as u16;
    for y in r.y..r.y + r.height {
        for x in 0..r.width {
            let Some(cell) = buf.cell_mut((r.x + x, y)) else { continue };
            let behind = head - (x as f32 + 0.5);
            if behind < 0.0 {
                cell.set_char(' ');
            } else if behind < TRAIL {
                if let Some(c) = rgb_of(cell.fg) {
                    cell.set_fg(rgb(whiten(c, 0.85 * (1.0 - behind / TRAIL))));
                }
            }
        }
        if y < r.y + beam_rows && hx < r.width {
            if let Some(cell) = buf.cell_mut((r.x + hx, y)) {
                if cell.symbol() == " " {
                    cell.set_char('⡇').set_fg(rgb(mix(DUSK_RGB, STOPS[1], 0.7 * beam)));
                }
            }
        }
    }
}

fn draw_cards(f: &mut Frame, area: Rect, y: u16, st: &State, elapsed: f32) {
    let Some(cw) = card_w(area.width) else { return };
    let gap = 2u16;
    let n = st.cards.len().min(3) as u16;
    let total = n * cw + (n - 1) * gap;
    let mut x = area.x + area.width.saturating_sub(total) / 2;
    let c0 = st.cards_t0().unwrap_or(0.0);
    for (i, card) in st.cards.iter().take(3).enumerate() {
        // Each card in its turn: it opens out from its middle with its edge
        // burning white, and its text decodes once it is open.
        let local = elapsed - c0 - i as f32 * CARD_STAGGER;
        let slot = x;
        x += cw + gap;
        if local < 0.0 {
            continue;
        }
        let w = 4 + ((cw - 4) as f32 * ease((local / CARD_OPEN_MS).min(1.0))).round() as u16;
        let r = Rect { x: slot + (cw - w) / 2, y, width: w, height: CARD_H };
        f.render_widget(Clear, r);
        let on = i == st.selected;
        let hot = |c: Color| match rgb_of(c) {
            Some(v) => rgb(whiten(v, 0.9 * pulse(local, 0.0, CARD_FLASH_MS))),
            None => c,
        };
        let seed = 11 + i as u32;
        let text = |line: Line<'static>, at: f32| decode(line, local, at, CARD_TEXT_SPAN, false, seed);
        let edge = Style::default().fg(hot(if on { PINK } else { ASH }));
        let name = Style::default().fg(if on { WHITE } else { SLATE }).add_modifier(Modifier::BOLD);
        let inner_w = w.saturating_sub(4) as usize;
        let block = Block::new()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(edge)
            .title_top(text(Line::from(vec![Span::raw(" "), Span::styled(tail(&card.project.name, inner_w), name), Span::raw(" ")]), CARD_TEXT_AT))
            .title_top(text(Line::from(Span::styled(format!(" {} ", i + 1), Style::default().fg(hot(if on { PINK } else { FAINT })))), CARD_TEXT_AT).right_aligned());
        let inner = block.inner(r);
        f.render_widget(block, r);
        let path = Line::from(Span::styled(tail(&tilde(&card.project.path), inner.width.saturating_sub(2) as usize), Style::default().fg(SLATE)));
        let mut meta: Vec<Span> = vec![];
        if !card.branch.is_empty() {
            meta.push(Span::styled(card.branch.clone(), Style::default().fg(LILAC)));
            meta.push(Span::styled(" · ", Style::default().fg(FAINT)));
        }
        meta.push(Span::styled(ago(card.project.at), Style::default().fg(ASH)));
        let body = vec![text(path, CARD_TEXT_AT + 30.0), text(Line::from(meta), CARD_TEXT_AT + 60.0)];
        let pad = Rect { x: inner.x + 1, y: inner.y, width: inner.width.saturating_sub(2), height: inner.height };
        f.render_widget(Paragraph::new(body), pad);
    }
}

// ── the intro ────────────────────────────────────────────────────────
//
// Three seconds at 120 frames a second, painted straight into the buffer:
//
//   0.0s  motes stream in from past the pane's edges and spiral down onto
//         the lockup, each bound for one cell of it and wearing that cell's
//         colour, their tails stretching into streaks as they fall in;
//   0.1s  the lockup decodes left to right as they land: each cell boils
//         through random dots that agree more and more with its glyph, then
//         locks and burns white, the gradient still spinning underneath;
//   1.5s  the last cell lands and the whole mark kicks. A shockwave rings
//         out of it, lumpy, throwing sparks, and the field resolves in its
//         wake lit in a conic sweep of the palette that cools to grain;
//   1.65s a glint crosses the finished mark; the hint decodes from its
//         middle out, the week draws itself in behind a bright head, and the
//         cards open one after another.
//
// Every effect has run out before 3s, and from 3s the page is drawn by the
// code that draws it at rest — so the intro lands on exactly the frame the
// greeting always settled on.

/// Share of the lockup's cells that send a mote in to land on them.
const MOTE_SHARE: f32 = 0.6;
/// How long a mote is in flight, shortest to longest: long enough that the
/// first frames already have them pouring in from the edges.
const MOTE_FLIGHT: (f32, f32) = (750.0, 1250.0);
/// How far round a mote's spiral carries it, in radians.
const MOTE_SWIRL: f32 = 2.4;
/// A mote's tail, as a share of its flight: constant in time, so the tail
/// stretches into a streak as the mote speeds up on the way in.
const MOTE_TAIL: f32 = 0.11;
const MOTE_DOTS: usize = 28;

/// When the decode front sets off, and how long it takes to cross.
const DECODE_START: f32 = 480.0;
const DECODE_SPAN: f32 = 1000.0;
/// A cell boils this long before it locks, re-rolling this often out of
/// step with its neighbours, so the mark simmers rather than strobing at
/// the frame rate; and burns white this long after.
const DECODE_LEAD: f32 = 360.0;
const BOIL_MS: f32 = 34.0;
const FLASH_MS: f32 = 480.0;
/// What a boiling cell of the mark cycles through.
const BLOCKS: &[char] = &['▖', '▗', '▘', '▝', '▚', '▞', '▙', '▛', '▜', '▟', '▀', '▄', '▌', '▐'];
/// The name under the mark in the narrow form decodes as the front passes.
const NAME_AT: f32 = DECODE_START + DECODE_SPAN * 0.6;
const NAME_SPAN: f32 = 260.0;

/// The impact: the mark kicks, and a ring goes out to the far corner.
const SHOCK_START: f32 = 1500.0;
const SHOCK_MS: f32 = 1050.0;
const KICK_MS: f32 = 320.0;
/// The wavefront's profile, in rows: a hard leading edge and a longer
/// glow trailing it.
const SHOCK_FRONT: f32 = 0.9;
const SHOCK_BACK: f32 = 2.0;
/// How far the ring's radius wanders round the circle, so it reads as a
/// wave through something rather than a circle drawn on it.
const SHOCK_WOBBLE: f32 = 0.08;
/// A cell the wave has passed glows in the palette this long, cooling to
/// grain.
const COOL_MS: f32 = 380.0;
/// What the wavefront draws with, faintest first: the field's ramp, carried on.
const CREST: &[char] = &[' ', '.', ':', '+', '*'];
/// Distinct heats a field cell passes through as it cools, and brightnesses
/// a mote's tail fades through.
const HEAT_STEPS: f32 = 6.0;
const GLOW_STEPS: f32 = 5.0;
/// How fast the conic hue the sparks wear turns, in palette units a ms (two
/// is the full loop).
const HUE_SPIN: f32 = 0.0004;

/// Sparks thrown off the mark at the impact: how many, how long each
/// lives, how fast it leaves in rows a second, and the drag that bleeds the
/// speed off.
const SPARKS: usize = 56;
const SPARK_LIFE: (f32, f32) = (550.0, 950.0);
const SPARK_SPEED: (f32, f32) = (30.0, 80.0);
const SPARK_DRAG_S: f32 = 0.32;
const SPARK_DOTS: usize = 10;

/// A fast glint across the finished mark, after the kick.
const GLINT_START: f32 = 1650.0;
const GLINT_MS: f32 = 480.0;

/// The page under the mark.
const HINT_START: f32 = 1750.0;
const HINT_SPAN: f32 = 420.0;
const GRAPH_START: f32 = 1900.0;
const GRAPH_MS: f32 = 760.0;
const CARDS_START: f32 = 2150.0;
const CARD_STAGGER: f32 = 120.0;
const CARD_OPEN_MS: f32 = 170.0;
const CARD_FLASH_MS: f32 = 380.0;
const CARD_TEXT_AT: f32 = 80.0;
const CARD_TEXT_SPAN: f32 = 120.0;
/// From a card's first frame to its last moving one.
const CARD_MS: f32 = CARD_TEXT_AT + 60.0 + CARD_TEXT_SPAN + TEXT_FLASH;

/// Text: a character boils this long before it lands, re-rolling this
/// often, and lands white and cools over this long.
const TEXT_LEAD: f32 = 160.0;
const TEXT_BOIL: f32 = 40.0;
const TEXT_FLASH: f32 = 300.0;
const SOUP: &[char] = &[
    'a', 'c', 'e', 'k', 'r', 's', 'x', 'z', '0', '1', '3', '7', '#', '%', '&', '*', '+', '<', '>', '/', '\\', '=', '?', '~', '^', '$', '@',
];

/// What a fading thing recedes into: a step under the grain.
const DUSK_RGB: Rgb = [36.0, 34.0, 44.0];
const GRAIN_RGB: Rgb = [58.0, 56.0, 66.0];

fn ease_in_out(p: f32) -> f32 {
    let p = p.clamp(0.0, 1.0);
    p * p * (3.0 - 2.0 * p)
}

/// A flash at `at` that dies away over `len`: one at its start, nothing
/// outside it.
fn pulse(t: f32, at: f32, len: f32) -> f32 {
    if t < at || t >= at + len {
        return 0.0;
    }
    let p = 1.0 - (t - at) / len;
    p * p
}

/// Two lights on one cell, added the way light adds: never past white.
fn screen(a: f32, b: f32) -> f32 {
    1.0 - (1.0 - a.clamp(0.0, 1.0)) * (1.0 - b.clamp(0.0, 1.0))
}

/// The palette as a loop: 0..1 runs pink to mint as the resting gradient
/// does, 1..2 runs back, so a sweep never has a seam.
fn fold(x: f32) -> f32 {
    let m = x.rem_euclid(2.0);
    if m > 1.0 {
        2.0 - m
    } else {
        m
    }
}

fn lerp(r: (f32, f32), k: f32) -> f32 {
    r.0 + (r.1 - r.0) * k
}

fn mark_art() -> &'static [String] {
    static M: OnceLock<Vec<String>> = OnceLock::new();
    M.get_or_init(|| MARK.iter().map(|s| s.to_string()).collect())
}

/// The divisors the gradient lays art out by, as `gradient_art` has them.
fn art_span(art: &[String]) -> (f32, f32) {
    ((width_of(art).max(2) - 1) as f32, (art.len().max(2) - 1) as f32)
}

/// When the decode front locks the art's cell at (x, y): left to right with
/// a little lean down the rows, roughened so the written edge is ragged.
fn lock_at(x: usize, y: usize, span: (f32, f32)) -> f32 {
    let w = 0.8 * x as f32 / span.0 + 0.2 * y as f32 / span.1;
    let j = (hash(x as i32, y as i32, 41) - 0.5) * 0.12;
    DECODE_START + ((w + j + 0.06) / 1.12).clamp(0.0, 1.0) * DECODE_SPAN
}

/// The gradient's spin through the intro: two and a half loops, easing to
/// rest at the resting gradient.
fn sweep(t: f32) -> f32 {
    (1.0 - ease((t / INTRO_MS).clamp(0.0, 1.0))) * INTRO_SWEEPS * 2.0
}

/// How hard the wavefront still hits at `s` of the way out.
fn shock_amp(s: f32) -> f32 {
    (1.0 - s).clamp(0.0, 1.0).powf(0.8)
}

fn glint(t: f32) -> Option<Shine> {
    let p = (t - GLINT_START) / GLINT_MS;
    (0.0..1.0).contains(&p).then(|| Shine {
        strength: 0.85 * (std::f32::consts::PI * p).sin(),
        pos: -SHINE_HALF_WIDTH + p * (1.0 + 2.0 * SHINE_HALF_WIDTH),
    })
}

/// A mote bound for one cell of the mark. Positions are in the field's
/// units — half a column across, a row down — where a circle is round.
struct Mote {
    to: (f32, f32),
    /// Its cell's place on the gradient.
    diag: f32,
    /// The angle it sets off from, and how far round it turns on the way.
    from: f32,
    swirl: f32,
    start: f32,
    flight: f32,
}

impl Mote {
    /// Where the mote is `s` of the way through its flight: on a spiral
    /// that starts on the rim and falls in faster and faster, bending onto
    /// its own cell as it closes.
    fn at(&self, s: f32, centre: (f32, f32), rim: (f32, f32)) -> (f32, f32) {
        let q = s * s;
        let a = self.from + self.swirl * q;
        let pull = ease_in_out(s);
        (
            centre.0 + rim.0 * (1.0 - q) * a.cos() + (self.to.0 - centre.0) * pull,
            centre.1 + rim.1 * (1.0 - q) * a.sin() + (self.to.1 - centre.1) * pull,
        )
    }
}

struct Spark {
    from: (f32, f32),
    dir: (f32, f32),
    speed: f32,
    life: f32,
    hue: f32,
}

/// Everything about the intro that depends only on where things sit,
/// worked out once per pane geometry, so a frame is lookups and a little
/// arithmetic.
struct Stage {
    /// The pane, the lockup's rect in it, and whether it is the narrow form.
    key: (Rect, Rect, bool),
    /// Per pane cell, row-major: the settled glyph and field level, the
    /// cell's distance out along the lumpy ring, when the wavefront reaches
    /// it and how hard it still hits by then, and its place on the conic
    /// hue.
    grain: Vec<char>,
    level: Vec<f32>,
    reach: Vec<f32>,
    hit: Vec<f32>,
    punch: Vec<f32>,
    hue: Vec<f32>,
    /// The ring's radius when it has reached the far corner.
    rmax: f32,
    centre: (f32, f32),
    /// Half-axes of the ellipse the motes set off from: just past the edges.
    rim: (f32, f32),
    motes: Vec<Mote>,
    sparks: Vec<Spark>,
}

impl Stage {
    fn new(key: (Rect, Rect, bool), art: &[String]) -> Stage {
        let (area, head, _) = key;
        let centre = field_centre(head);
        let radius = field_radius(area);
        let n = area.width as usize * area.height as usize;
        let (mut grain, mut level, mut reach, mut hue) = (Vec::with_capacity(n), Vec::with_capacity(n), Vec::with_capacity(n), Vec::with_capacity(n));
        for y in 0..area.height {
            for x in 0..area.width {
                let v = field(x, y, centre, radius).clamp(0.0, 1.0);
                level.push(v);
                grain.push(grain_glyph(v, x, y));
                let (du, dv) = (x as f32 * 0.5 - centre.0, y as f32 - centre.1);
                let a = dv.atan2(du);
                let lump = noise(a.cos() * 1.7 + 40.0, a.sin() * 1.7 + 40.0, 23) * 2.0 - 1.0;
                reach.push((du * du + dv * dv).sqrt() / (1.0 + SHOCK_WOBBLE * lump));
                hue.push(a / std::f32::consts::PI + 1.0);
            }
        }
        let rmax = reach.iter().cloned().fold(0.0, f32::max) + 1.0;
        // The ring's radius is rmax·ease(s); run that backwards for when it
        // gets to each cell.
        let (hit, punch): (Vec<f32>, Vec<f32>) = reach
            .iter()
            .map(|r| {
                let s = 1.0 - (1.0 - r / rmax).max(0.0).cbrt();
                (SHOCK_START + s * SHOCK_MS, shock_amp(s))
            })
            .unzip();

        let span = art_span(art);
        let mut motes = vec![];
        let mut ink = vec![];
        for (y, row) in art.iter().enumerate().take(head.height as usize) {
            for (x, ch) in row.chars().enumerate().take(head.width as usize) {
                if ch == ' ' {
                    continue;
                }
                let at = ((head.x as usize + x) as f32 * 0.5 + 0.25, (head.y as usize + y) as f32 + 0.5);
                ink.push(at);
                let (xi, yi) = (x as i32, y as i32);
                if hash(xi, yi, 61) >= MOTE_SHARE {
                    continue;
                }
                let flight = lerp(MOTE_FLIGHT, hash(xi, yi, 67));
                motes.push(Mote {
                    to: at,
                    diag: (x as f32 / span.0 + y as f32 / span.1) / 2.0,
                    from: hash(xi, yi, 71) * std::f32::consts::TAU,
                    swirl: MOTE_SWIRL * (0.75 + 0.5 * hash(xi, yi, 73)),
                    // Landing a beat before the cell locks, so the lock
                    // reads as the mote striking it.
                    start: lock_at(x, y, span) - 30.0 - flight,
                    flight,
                });
            }
        }
        let sparks = if ink.is_empty() {
            vec![]
        } else {
            (0..SPARKS as i32)
                .map(|k| {
                    let from = ink[(hash(k, 0, 83) * ink.len() as f32) as usize % ink.len()];
                    let a = (from.1 - centre.1).atan2(from.0 - centre.0) + (hash(k, 1, 83) - 0.5) * 1.2;
                    Spark {
                        from,
                        dir: (a.cos(), a.sin()),
                        speed: lerp(SPARK_SPEED, hash(k, 2, 83)),
                        life: lerp(SPARK_LIFE, hash(k, 3, 83)),
                        hue: a / std::f32::consts::PI + 1.0,
                    }
                })
                .collect()
        };
        let (wu, hv) = (area.width as f32 * 0.5, area.height as f32);
        let rim = (centre.0.max(wu - centre.0) * 1.12 + 2.0, centre.1.max(hv - centre.1) * 1.2 + 2.0);
        Stage { key, grain, level, reach, hit, punch, hue, rmax, centre, rim, motes, sparks }
    }
}

/// The field and the mark at `t` ms into the intro. Returns which pane
/// cells the mark has ink in, for the dust to pass behind.
fn paint_intro(buf: &mut Buffer, stage: &Stage, art: &[String], t: f32) {
    let (area, head, _) = stage.key;
    // The resting frame wears grain on every field cell, blank or not;
    // starting from the same keeps the hand-off at 3s exact.
    buf.set_style(area, Style::default().fg(GRAIN));
    paint_field(buf, stage, t);
    paint_mark(buf, head, art, t);
}

impl Stage {
    /// The settled glyph at cell `i` once the wave has been, nothing before.
    fn field_at(&self, i: usize, t: f32) -> char {
        if t >= self.hit[i] {
            self.grain[i]
        } else {
            ' '
        }
    }

    /// How hot cell `i` of the field still is from the wave passing it.
    fn heat_at(&self, i: usize, t: f32) -> f32 {
        self.punch[i] * pulse(t, self.hit[i], COOL_MS)
    }
}

/// A field cell `heat` hot, in its place on the conic hue: grain when cold,
/// the palette when warm, running past it towards white when hot.
///
/// Heat comes in steps, on a hue that holds still. A cell recoloured every
/// frame is bytes down the pipe every frame, and through tmux a wave
/// thousands of cells round is the difference between 120 frames a second
/// and a stall; in steps, each cell changes a handful of times as it cools.
fn heat_color(hue: f32, heat: f32) -> Color {
    let heat = (heat * HEAT_STEPS).ceil() / HEAT_STEPS;
    if heat <= 0.0 {
        return GRAIN;
    }
    rgb(mix(GRAIN_RGB, whiten(stop_rgb(fold(hue)), (heat - 0.55).max(0.0)), heat))
}

/// The field as far as the shockwave has resolved it, still glowing where
/// it has only just passed.
fn paint_field(buf: &mut Buffer, stage: &Stage, t: f32) {
    if t < SHOCK_START {
        return;
    }
    let (area, _, _) = stage.key;
    let w = area.width as usize;
    for i in 0..stage.grain.len() {
        let ch = stage.field_at(i, t);
        if ch == ' ' {
            continue;
        }
        let (x, y) = (area.x + (i % w) as u16, area.y + (i / w) as u16);
        if let Some(c) = buf.cell_mut((x, y)) {
            c.set_char(ch).set_fg(heat_color(stage.hue[i], stage.heat_at(i, t)));
        }
    }
}

/// A cell of the mark `a` of the way through its boil: random dots for
/// braille, random quadrants for blocks, agreeing more and more with the
/// real glyph as it closes on the lock.
fn boil(ch: char, x: usize, y: usize, a: f32, t: f32) -> char {
    let (xi, yi) = (x as i32, y as i32);
    let tick = ((t + hash(xi, yi, 5) * BOIL_MS) / BOIL_MS).floor() as u32;
    let agree = a.powf(1.5);
    let roll = |k: u32| hash(xi, yi, tick.wrapping_mul(31).wrapping_add(k));
    match ch as u32 {
        0x2800..=0x28ff => {
            let target = (ch as u32 - 0x2800) as u8;
            let mut m = 0u8;
            for b in 0..8u32 {
                let bit = 1u8 << b;
                if roll(b) < agree {
                    m |= target & bit;
                } else if roll(b + 8) < 0.32 {
                    m |= bit;
                }
            }
            if m == 0 {
                ' '
            } else {
                char::from_u32(0x2800 + m as u32).unwrap_or(' ')
            }
        }
        _ if roll(16) < agree => ch,
        _ => BLOCKS[(roll(17) * BLOCKS.len() as f32) as usize % BLOCKS.len()],
    }
}

/// The mark as far as the decode front has written it. Each of its rows is
/// the mark's up to the row's last glyph, blank or not, as at rest.
fn paint_mark(buf: &mut Buffer, head: Rect, art: &[String], t: f32) {
    let span = art_span(art);
    let sweep = sweep(t);
    let kick = 0.55 * pulse(t, SHOCK_START, KICK_MS);
    let lights = [glint(t), shimmer(t)];
    for (y, row) in art.iter().enumerate().take(head.height as usize) {
        for (x, ch) in row.trim_end().chars().enumerate().take(head.width as usize) {
            let (cx, cy) = (head.x + x as u16, head.y + y as u16);
            let Some(cell) = buf.cell_mut((cx, cy)) else { continue };
            cell.set_char(' ');
            if ch == ' ' {
                continue;
            }
            let lock = lock_at(x, y, span);
            if t < lock - DECODE_LEAD {
                continue;
            }
            let diag = (x as f32 / span.0 + y as f32 / span.1) / 2.0;
            let base = stop_rgb(fold(diag + sweep));
            let (glyph, color) = if t < lock {
                let a = 1.0 - (lock - t) / DECODE_LEAD;
                (boil(ch, x, y, a, t), whiten(mix(DUSK_RGB, base, 0.3 + 0.7 * a), 0.6 * a.powi(3)))
            } else {
                let mut k = screen(0.95 * pulse(t, lock, FLASH_MS), kick);
                for s in lights.iter().flatten() {
                    k = screen(k, shine_k(diag, *s));
                }
                (ch, whiten(base, k))
            };
            if glyph == ' ' {
                continue;
            }
            cell.set_char(glyph).set_fg(rgb(color));
        }
    }
}

/// Points of light plotted onto braille, two by four dots to a cell, so a
/// mote moves an eighth of a cell at a time rather than a whole one. A cell
/// takes the colour of the brightest dot in it.
struct Dust {
    w: usize,
    h: usize,
    mask: Vec<u8>,
    glow: Vec<f32>,
    tint: Vec<Rgb>,
}

impl Dust {
    fn new(w: usize, h: usize) -> Dust {
        Dust { w, h, mask: vec![0; w * h], glow: vec![0.0; w * h], tint: vec![DUSK_RGB; w * h] }
    }

    fn dot(&mut self, (u, v): (f32, f32), glow: f32, tint: Rgb) {
        if !(u >= 0.0 && v >= 0.0) {
            return;
        }
        let (dx, dy) = ((u * 4.0) as usize, (v * 4.0) as usize);
        let (cx, cy) = (dx / 2, dy / 4);
        if cx >= self.w || cy >= self.h {
            return;
        }
        let i = cy * self.w + cx;
        self.mask[i] |= graph::DOTS[(dy % 4) * 2 + dx % 2];
        if glow > self.glow[i] {
            self.glow[i] = glow;
            self.tint[i] = tint;
        }
    }
}

impl Stage {
    /// The motes in flight and the sparks of the impact at `t`, plotted.
    fn dust(&self, t: f32) -> Dust {
        let (area, _, _) = self.key;
        let mut dust = Dust::new(area.width as usize, area.height as usize);
        let sweep = sweep(t);
        for m in &self.motes {
            let now = (t - m.start) / m.flight;
            if !(0.0..1.0).contains(&now) {
                continue;
            }
            let c = stop_rgb(fold(m.diag + sweep));
            for j in 0..MOTE_DOTS {
                let f = j as f32 / (MOTE_DOTS - 1) as f32;
                let s = now - f * MOTE_TAIL;
                if s < 0.0 {
                    break;
                }
                let b = ((1.0 - f).powf(1.6) * GLOW_STEPS).ceil() / GLOW_STEPS;
                // The head runs hotter the closer it gets.
                let hot = if j < 2 { (now * 4.0).ceil() / 4.0 * 0.7 } else { 0.0 };
                dust.dot(m.at(s, self.centre, self.rim), b, whiten(mix(DUSK_RGB, c, b), hot));
            }
        }
        let age = t - SHOCK_START;
        if age >= 0.0 {
            let spin = t * HUE_SPIN;
            for sp in &self.sparks {
                if age >= sp.life {
                    continue;
                }
                let left = (1.0 - age / sp.life).powf(1.3);
                let c = stop_rgb(fold(sp.hue + spin));
                for j in 0..SPARK_DOTS {
                    let a = age - j as f32 * 8.0;
                    if a < 0.0 {
                        break;
                    }
                    let go = sp.speed * SPARK_DRAG_S * (1.0 - (-a / 1000.0 / SPARK_DRAG_S).exp());
                    let b = left * (1.0 - j as f32 / SPARK_DOTS as f32);
                    let tint = whiten(mix(DUSK_RGB, c, b), 0.8 * pulse(a, 0.0, 180.0));
                    dust.dot((sp.from.0 + sp.dir.0 * go, sp.from.1 + sp.dir.1 * go), b, tint);
                }
            }
        }
        dust
    }
}

/// What passes over the page rather than belonging to it: the wavefront,
/// the motes in flight and the sparks of the impact. They show over the
/// field and over blank cells, and pass behind anything with ink — the
/// mark, and whatever of the page has arrived. So the wave rings out
/// unbroken through panels that are still empty, and leaves them empty.
fn paint_overlay(buf: &mut Buffer, stage: &Stage, t: f32) {
    let (area, _, _) = stage.key;
    let w = area.width as usize;
    let dust = stage.dust(t);
    let shock = (t >= SHOCK_START).then(|| {
        let s = ((t - SHOCK_START) / SHOCK_MS).clamp(0.0, 1.0);
        (stage.rmax * ease(s), shock_amp(s))
    });
    let levels = (CREST.len() - 1) as f32;
    let rank = |c: char| CREST.iter().position(|&k| k == c).unwrap_or(0);
    for i in 0..stage.grain.len() {
        let crest = match shock {
            Some((ring, amp)) if amp > 0.0 => {
                let d = stage.reach[i] - ring;
                let width = if d > 0.0 { SHOCK_FRONT } else { SHOCK_BACK };
                if d.abs() < width * 3.0 {
                    amp * (-(d / width).powi(2)).exp()
                } else {
                    0.0
                }
            }
            _ => 0.0,
        };
        let mote = dust.mask[i];
        if mote == 0 && crest <= 0.02 {
            continue;
        }
        let (x, y) = ((i % w) as u16, (i / w) as u16);
        let Some(cell) = buf.cell_mut((area.x + x, area.y + y)) else { continue };
        let field = stage.field_at(i, t);
        let mut under = cell.symbol().chars();
        let under = match (under.next(), under.next()) {
            (Some(c), None) if c == ' ' || c == field => c,
            _ => continue,
        };
        if mote != 0 {
            cell.set_char(char::from_u32(0x2800 + mote as u32).unwrap_or(' ')).set_fg(rgb(dust.tint[i]));
            continue;
        }
        let dither = BAYER8[(y & 7) as usize][(x & 7) as usize] as f32 / 63.0 - 0.5;
        let c = CREST[((crest + stage.level[i] * 0.3) * levels + dither).round().clamp(0.0, levels) as usize];
        // The crest only ever adds ink to what is there, and heat to it.
        let ch = if rank(c) > rank(under) { c } else { under };
        if ch != ' ' {
            let heat = if under == ' ' { crest } else { crest.max(stage.heat_at(i, t)) };
            cell.set_char(ch).set_fg(heat_color(stage.hue[i], heat));
        }
    }
}

/// `line` as it reads `t` ms in, each character landing at its own moment
/// between `t0` and `t0 + span` — from the middle out, or left to right:
/// blank until close, then boiling through random glyphs, then landing
/// white and cooling to its own colour. Once all of it has landed, `line`
/// itself, untouched.
fn decode(line: Line<'static>, t: f32, t0: f32, span: f32, centre_out: bool, seed: u32) -> Line<'static> {
    if t >= t0 + span + TEXT_FLASH {
        return line;
    }
    let chars: Vec<(char, Style)> = line.spans.iter().flat_map(|s| s.content.chars().map(move |c| (c, s.style))).collect();
    let mid = (chars.len().max(2) - 1) as f32 / 2.0;
    let spans = chars
        .into_iter()
        .enumerate()
        .map(|(i, (c, style))| {
            let at = if centre_out { (i as f32 - mid).abs() / mid } else { i as f32 / (2.0 * mid) };
            let land = t0 + at.min(1.0) * span;
            // A wide glyph keeps its two cells throughout, so the line never
            // shifts under the ones around it.
            if Span::raw(c.to_string()).width() != 1 {
                return Span::styled(c.to_string(), style);
            }
            if c == ' ' || t < land - TEXT_LEAD {
                return Span::styled(" ", style);
            }
            if t < land {
                let tick = ((t + hash(i as i32, 0, seed) * TEXT_BOIL) / TEXT_BOIL).floor() as i32;
                let g = SOUP[(hash(i as i32, tick, seed) * SOUP.len() as f32) as usize % SOUP.len()];
                let a = 1.0 - (land - t) / TEXT_LEAD;
                return Span::styled(g.to_string(), style.fg(rgb(mix(DUSK_RGB, STOPS[1], 0.4 + 0.6 * a))));
            }
            let k = 0.9 * pulse(t, land, TEXT_FLASH);
            match style.fg.and_then(rgb_of) {
                Some(fg) if k > 0.0 => Span::styled(c.to_string(), style.fg(rgb(whiten(fg, k)))),
                _ => Span::styled(c.to_string(), style),
            }
        })
        .collect();
    let mut out = line;
    out.spans = spans;
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lockup_sits_the_wordmark_on_the_marks_baseline() {
        let l = lockup();
        assert_eq!(l.len(), MARK.len());
        // The wordmark's last row ends the lockup's last row.
        assert!(l[MARK.len() - 1].ends_with(WORDMARK[WORDMARK.len() - 1].trim_end()));
        // The mark stands exactly as tall as the wordmark, so they share a top.
        assert_eq!(MARK.len(), WORDMARK.len());
        assert!(l[0].starts_with(MARK[0]));
        assert!(l[0].ends_with(WORDMARK[0].trim_end()));
    }

    #[test]
    fn counts_shorten_to_three_figures() {
        assert_eq!(short(84), "84");
        assert_eq!(short(12_400), "12.4k");
        assert_eq!(short(946_748_329), "947M");
        assert_eq!(short(1_500_000_000), "1.50B");
    }

    #[test]
    fn a_path_keeps_its_tail() {
        assert_eq!(tail("~/Downloads/flokr", 30), "~/Downloads/flokr");
        assert_eq!(tail("~/Downloads/flokr", 8), "…s/flokr");
    }

    #[test]
    fn the_shimmer_rests_between_passes() {
        assert!(shimmer(0.0).is_some());
        assert!(shimmer(SHIMMER_PERIOD_MS - 1.0).is_none());
    }

    use ratatui::backend::TestBackend;

    /// A greeting whose week and cards came in at 40ms.
    fn greeting(cards: usize) -> State {
        let week = Week {
            tokens: (0..usage::HOURS).map(|h| (h as u64 * 37) % 500).collect(),
            prompts: (0..usage::HOURS).map(|h| (h as u32 * 7) % 13).collect(),
            midnights: vec![(20, "Tue"), (44, "Wed"), (68, "Thu")],
            first_day: "Mon",
        };
        let card = |i: usize| Card { project: Project { name: format!("proj{i}"), path: format!("/tmp/proj{i}"), at: SystemTime::now() }, branch: "main".into() };
        State { start: Instant::now(), week: Some(week), cards: (0..cards).map(card).collect(), selected: 0, field: None, loaded_ms: Some(40.0), stage: None }
    }

    fn frame(st: &mut State, w: u16, h: u16, t: f32) -> Buffer {
        let mut term = Terminal::new(TestBackend::new(w, h)).expect("a terminal");
        term.draw(|f| draw(f, st, t)).expect("a frame");
        term.backend().buffer().clone()
    }

    #[test]
    fn every_effect_has_run_out_before_the_intro_ends() {
        let ends = [
            DECODE_START + DECODE_SPAN + FLASH_MS,
            NAME_AT + NAME_SPAN + TEXT_FLASH,
            SHOCK_START + SHOCK_MS + COOL_MS,
            SHOCK_START + SPARK_LIFE.1,
            GLINT_START + GLINT_MS,
            HINT_START + HINT_SPAN + TEXT_FLASH,
            GRAPH_START + GRAPH_MS,
            CARDS_START + 2.0 * CARD_STAGGER + CARD_MS,
        ];
        for end in ends {
            assert!(end < INTRO_MS, "an effect runs to {end}ms");
        }
        // The front has written the whole mark before the impact.
        assert!(DECODE_START + DECODE_SPAN <= SHOCK_START);
    }

    #[test]
    fn the_intro_lands_on_the_resting_frame() {
        // Wide, and narrow enough for the stacked form.
        for (w, h, cards) in [(120, 40, 3), (200, 60, 2), (44, 30, 0)] {
            let mut st = greeting(cards);
            let last = frame(&mut st, w, h, INTRO_MS - 0.5);
            let rest = frame(&mut st, w, h, INTRO_MS);
            for y in 0..h {
                for x in 0..w {
                    let (a, b) = (&last[(x, y)], &rest[(x, y)]);
                    assert_eq!(a.symbol(), b.symbol(), "{w}x{h} at ({x},{y})");
                    if a.symbol() == " " {
                        continue;
                    }
                    match (rgb_of(a.fg), rgb_of(b.fg)) {
                        (Some(p), Some(q)) => assert!((0..3).all(|i| (p[i] - q[i]).abs() <= 2.0), "{w}x{h} at ({x},{y}): {p:?} vs {q:?}"),
                        _ => assert_eq!(a.fg, b.fg, "{w}x{h} at ({x},{y})"),
                    }
                }
            }
        }
    }

    #[test]
    fn the_intro_is_moving_from_its_first_frame() {
        let mut st = greeting(3);
        let braille = |b: &Buffer| b.content().iter().filter(|c| c.symbol().chars().next().is_some_and(|ch| ('\u{2801}'..='\u{28ff}').contains(&ch))).count();
        // Before any cell of the mark boils, what braille there is is motes.
        assert!(braille(&frame(&mut st, 120, 40, 60.0)) > 10);
        // And one 120 Hz frame later, it has moved.
        let a = frame(&mut st, 120, 40, 700.0);
        let b = frame(&mut st, 120, 40, 700.0 + 1000.0 / 120.0);
        assert_ne!(a, b);
    }

    #[test]
    fn a_week_that_comes_in_late_still_makes_its_entrance() {
        let mut st = greeting(3);
        st.loaded_ms = Some(3400.0);
        let over = 3400.0 + GRAPH_MS.max(2.0 * CARD_STAGGER + CARD_MS);
        assert!(st.animating(3500.0));
        assert!(!st.animating(over + 1.0));
        // Part-way in, the graph is part-drawn.
        let braille = |b: &Buffer| b.content().iter().filter(|c| c.symbol().chars().next().is_some_and(|ch| ('\u{2801}'..='\u{28ff}').contains(&ch))).count();
        let part = braille(&frame(&mut st, 120, 40, 3400.0 + GRAPH_MS * 0.4));
        let whole = braille(&frame(&mut st, 120, 40, over + 1000.0));
        assert!(part < whole, "{part} braille cells part-way, {whole} drawn");
    }

    #[test]
    fn decoded_text_keeps_its_width_and_lands_as_itself() {
        let line = || Line::from(Span::styled("any key shell", Style::default().fg(FAINT)));
        for t in [0.0, 120.0, 200.0, 300.0] {
            assert_eq!(decode(line(), t, 100.0, 200.0, true, 1).width(), line().width());
        }
        assert_eq!(decode(line(), 100.0 + 200.0 + TEXT_FLASH, 100.0, 200.0, true, 1), line());
    }

    #[test]
    fn the_field_is_empty_before_it_resolves_and_grained_after() {
        let area = Rect::new(0, 0, 80, 24);
        let head = Rect::new(20, 8, 40, 8);
        let dark = field_rows(area, head, 0.0);
        assert!(dark.iter().all(|r| r.trim().is_empty()));
        let lit = field_rows(area, head, 1.0);
        assert!(lit.iter().any(|r| r.contains(':')));
        assert!(lit.iter().any(|r| r.contains(' ')));
    }
}
