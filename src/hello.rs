//! The greeting: what a fresh space's main pane shows before it has a shell.
//!
//! It is hamr's startup header, worn by flokr. The lockup is the mark beside
//! the wordmark: one lowercase f cut in quarter-cell blocks, the hook and the bar of
//! a foundry's f with the shaft run on past the baseline and ground to a
//! point, so it reads as a blade and a signature and not as a font; and
//! `flokr` set in Snell Roundhand Black and resolved onto braille cells, two
//! by four dots to the cell, the way hamr's own name is. Both wear hamr's
//! diagonal gradient — pink into lilac into mint — which sweeps two and a half
//! turns and eases to rest over three seconds while a white shine crosses it,
//! and thereafter catches the light every five seconds or so. Behind it, a
//! field of ` .:` resolves out of nothing as the intro plays: a soft glow
//! centred on the mark, roughed with value noise and put through an ordered
//! dither onto the character grid, which is the texture hamr bakes into its
//! backdrop, here computed live for the pane's own size.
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

/// Length of the intro, in which the gradient sweeps and the field resolves.
const INTRO_MS: f32 = 3000.0;
/// Full gradient rotations the sweep performs before settling.
const INTRO_SWEEPS: f32 = 2.5;
/// Times the shine crosses the diagonal during the intro.
const INTRO_SHINE_TRAVERSALS: f32 = 3.0;
/// Half-width of the shine band, in gradient units.
const SHINE_HALF_WIDTH: f32 = 0.18;
/// One pass of the shimmer across the settled lockup.
const SHIMMER_PERIOD_MS: f32 = 5200.0;
/// Fraction of the period the band is travelling; the rest is a rest beat.
const SHIMMER_DUTY: f32 = 0.62;
/// Peak whiteness of the band, on the same scale as the intro shine.
const SHIMMER_STRENGTH: f32 = 0.55;
/// Frame cadence through the intro, and while the band is travelling.
const INTRO_TICK: Duration = Duration::from_millis(33);
const SHIMMER_TICK: Duration = Duration::from_millis(66);
const REST_TICK: Duration = Duration::from_millis(250);

#[derive(Clone, Copy)]
struct Shine {
    strength: f32,
    pos: f32,
}

/// The gradient's colour at `t` in 0..=1 along the diagonal, lit by `shine`.
fn gradient(t: f32, shine: Option<Shine>) -> Color {
    let seg = t.clamp(0.0, 1.0) * (STOPS.len() - 1) as f32;
    let i = (seg.floor() as usize).min(STOPS.len() - 2);
    let f = seg - i as f32;
    let (a, b) = (STOPS[i], STOPS[i + 1]);
    let mut c = [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f, a[2] + (b[2] - a[2]) * f];
    if let Some(s) = shine {
        if s.strength > 0.0 {
            let dist = (t - s.pos).abs();
            let k = (1.0 - dist / SHINE_HALF_WIDTH).max(0.0) * s.strength;
            if k > 0.0 {
                for v in &mut c {
                    *v += (255.0 - *v) * k;
                }
            }
        }
    }
    Color::Rgb(c[0].round() as u8, c[1].round() as u8, c[2].round() as u8)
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

/// The lockup mid-intro: the sweep decelerating into the resting frame while
/// the shine crosses it and fades.
fn intro_frame(progress: f32) -> Vec<Line<'static>> {
    let eased = ease(progress);
    let phase = ((1.0 - eased) * INTRO_SWEEPS).rem_euclid(1.0);
    let pos = (progress * INTRO_SHINE_TRAVERSALS).rem_euclid(1.0);
    let strength = (1.0 - eased).powf(1.5);
    gradient_art(lockup(), phase, Some(Shine { strength, pos }))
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

/// The field for a pane, resolved to `reveal` of its full strength: rows of
/// glyphs off the ramp, an 8x8 Bayer offset breaking each level into stipple.
fn field_rows(area: Rect, lockup_rect: Rect, reveal: f32) -> Vec<String> {
    let centre = ((lockup_rect.x as f32 + lockup_rect.width as f32 / 2.0) * 0.5, lockup_rect.y as f32 + lockup_rect.height as f32 / 2.0);
    let radius = ((area.width as f32 * 0.5).max(area.height as f32) * 0.30).max(6.0);
    let levels = (RAMP.len() - 1) as f32;
    (0..area.height)
        .map(|y| {
            (0..area.width)
                .map(|x| {
                    let v = (field(x, y, centre, radius) * reveal).clamp(0.0, 1.0);
                    // Nothing is nothing: the dither scatters a level, and
                    // scattering black would stipple the unrevealed field.
                    if v <= 0.0 {
                        return ' ';
                    }
                    let mut t = v.powf(GAMMA);
                    t += (BAYER8[(y & 7) as usize][(x & 7) as usize] as f32 / 63.0 - 0.5) / levels;
                    let i = (t * levels).round().clamp(0.0, levels) as usize;
                    RAMP[i]
                })
                .collect()
        })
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
    /// The settled field, per pane size — the intro computes it every frame
    /// as it resolves, and after that it never changes.
    field: Option<((u16, u16), Vec<String>)>,
}

impl State {
    fn elapsed_ms(&self) -> f32 {
        self.start.elapsed().as_secs_f32() * 1000.0
    }
    fn settled(&self) -> bool {
        self.elapsed_ms() >= INTRO_MS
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

    let mut st = State { start: Instant::now(), week: None, cards: vec![], selected: 0, field: None };
    let rx = load();

    let mut term = ratatui::init();
    let result = loop {
        if st.week.is_none() {
            if let Ok((week, cards)) = rx.try_recv() {
                st.week = Some(week);
                st.cards = cards;
            }
        }
        if let Err(e) = term.draw(|f| draw(f, &mut st)) {
            break Err(e.to_string());
        }
        let wait = if !st.settled() {
            INTRO_TICK
        } else if shimmer(st.elapsed_ms()).is_some() || st.week.is_none() {
            SHIMMER_TICK
        } else {
            REST_TICK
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

fn draw(f: &mut Frame, st: &mut State) {
    let area = f.area();
    f.render_widget(Clear, area);
    if area.width < 12 || area.height < 3 {
        return;
    }
    let elapsed = st.elapsed_ms();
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

    // The field first, under everything: computed as it resolves through the
    // intro, then once per size and kept.
    let fresh: Vec<String>;
    let rows: &[String] = if progress < 1.0 {
        st.field = None;
        fresh = field_rows(area, head, ease(progress));
        &fresh
    } else {
        let key = (area.width, area.height);
        if st.field.as_ref().map(|(k, _)| *k) != Some(key) {
            st.field = Some((key, field_rows(area, head, 1.0)));
        }
        &st.field.as_ref().unwrap().1
    };
    let grain = Style::default().fg(GRAIN);
    let lines: Vec<Line> = rows.iter().map(|r| Line::from(Span::styled(r.clone(), grain))).collect();
    f.render_widget(Paragraph::new(lines), area);

    // The lockup.
    if stacked {
        let mark: Vec<String> = MARK.iter().map(|s| s.to_string()).collect();
        let art = if progress < 1.0 {
            let eased = ease(progress);
            let phase = ((1.0 - eased) * INTRO_SWEEPS).rem_euclid(1.0);
            gradient_art(&mark, phase, Some(Shine { strength: (1.0 - eased).powf(1.5), pos: (progress * INTRO_SHINE_TRAVERSALS).rem_euclid(1.0) }))
        } else {
            gradient_art(&mark, 0.0, shimmer(elapsed))
        };
        f.render_widget(Paragraph::new(art), Rect { height: (MARK.len() as u16).min(head.height), ..head });
        if head.height >= MARK.len() as u16 + 2 {
            let name = Rect { x: area.x, y: head.y + MARK.len() as u16 + 1, width: area.width, height: 1 };
            f.render_widget(Paragraph::new(Line::from(Span::styled(NAME, Style::default().fg(MINT)))).centered(), name);
        }
    } else {
        let art = if progress < 1.0 { intro_frame(progress) } else { gradient_art(lockup(), 0.0, shimmer(elapsed)) };
        f.render_widget(Paragraph::new(art), head);
    }

    let mut y = head.y + head_h + 1;
    if show_hint {
        let hint = hint_for(area.width.saturating_sub(2) as usize, has_cards);
        let r = Rect { x: area.x, y, width: area.width, height: 1 };
        f.render_widget(Clear, r);
        f.render_widget(Paragraph::new(Line::from(Span::styled(hint, Style::default().fg(FAINT)))).centered(), r);
        y += 2;
    }
    if show_graph {
        let r = Rect { x: area.x + area.width.saturating_sub(graph_w) / 2, y, width: graph_w, height: GRAPH_H };
        draw_week(f, r, st.week.as_ref(), progress);
        y += GRAPH_H + 1;
    }
    if show_cards {
        y += 1;
        draw_cards(f, area, y, st);
    }
}

fn draw_week(f: &mut Frame, r: Rect, week: Option<&Week>, progress: f32) {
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
    f.render_widget(Paragraph::new(head).centered(), title);

    // The lines: the newest hour against the right edge, and through the
    // intro they rise out of the floor with the rest of the page.
    let rise = ease(progress);
    let tokens: Vec<f32> = w.tokens.iter().map(|v| *v as f32).collect();
    let prompts: Vec<f32> = w.prompts.iter().map(|v| *v as f32).collect();
    let series = [
        resample(&shape(&tokens), cols).into_iter().map(|v| v * rise).collect::<Vec<_>>(),
        resample(&shape(&prompts), cols).into_iter().map(|v| v * rise).collect::<Vec<_>>(),
    ];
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
}

fn draw_cards(f: &mut Frame, area: Rect, y: u16, st: &State) {
    let Some(cw) = card_w(area.width) else { return };
    let gap = 2u16;
    let n = st.cards.len().min(3) as u16;
    let total = n * cw + (n - 1) * gap;
    let mut x = area.x + area.width.saturating_sub(total) / 2;
    for (i, card) in st.cards.iter().take(3).enumerate() {
        let r = Rect { x, y, width: cw, height: CARD_H };
        f.render_widget(Clear, r);
        let on = i == st.selected;
        let edge = Style::default().fg(if on { PINK } else { ASH });
        let name = Style::default().fg(if on { WHITE } else { SLATE }).add_modifier(Modifier::BOLD);
        let inner_w = cw.saturating_sub(4) as usize;
        let block = Block::new()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(edge)
            .title_top(Line::from(vec![Span::raw(" "), Span::styled(tail(&card.project.name, inner_w), name), Span::raw(" ")]))
            .title_top(Line::from(Span::styled(format!(" {} ", i + 1), Style::default().fg(if on { PINK } else { FAINT }))).right_aligned());
        let inner = block.inner(r);
        f.render_widget(block, r);
        let path = Line::from(Span::styled(tail(&tilde(&card.project.path), inner.width.saturating_sub(2) as usize), Style::default().fg(SLATE)));
        let mut meta: Vec<Span> = vec![];
        if !card.branch.is_empty() {
            meta.push(Span::styled(card.branch.clone(), Style::default().fg(LILAC)));
            meta.push(Span::styled(" · ", Style::default().fg(FAINT)));
        }
        meta.push(Span::styled(ago(card.project.at), Style::default().fg(ASH)));
        let body = vec![path, Line::from(meta)];
        let pad = Rect { x: inner.x + 1, y: inner.y, width: inner.width.saturating_sub(2), height: inner.height };
        f.render_widget(Paragraph::new(body), pad);
        x += cw + gap;
    }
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
