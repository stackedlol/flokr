//! A project's favicon, in braille, for the spaces list.
//!
//! The mark takes the place of a space's dot: one line, two cells, or three
//! for a mark that is plainly wider than it is tall. Braille is the finest
//! grain a terminal cell has, two dots across and four down, each dot about
//! square, so the slot is a 4×4 grid of dots, or 6×4. That is too few to
//! dither the way a photo is dithered, so which dots light is a search: the
//! pattern whose blur looks most like the icon's blur, with each dot drawn as
//! the small disc it is on screen. Each cell takes the colour of what it lit.
//!
//! Most favicons are a mark on nothing, and the dots sit on the sidebar the
//! way the rest of its glyphs do. Many are a mark on a tile: there the tile is
//! the ground, painted as the cells' background, and the dots draw what
//! stands out from it — otherwise the search spends every dot on the tile.

use std::path::{Path, PathBuf};

/// The slot, in cells: two for a square mark, four dots across and four
/// down. `WIDE` for a mark at least `WIDE_AT` times as wide as it is tall,
/// which at four dots across has its parts run together — two fins side by
/// side are one mound until there are six columns to put a gap in.
pub const COLS: usize = 2;
pub const WIDE: usize = 3;
const WIDE_AT: f32 = 1.4;
const H: usize = 4;

/// Where a project keeps its icon, by convention. Every one present is a
/// candidate, and `rank` picks between them.
const CANDIDATES: &[&str] = &[
    "favicon.svg", "favicon.ico", "favicon.png",
    "public/favicon.svg", "public/favicon.ico", "public/favicon.png",
    "public/icon.svg", "public/icon.png", "public/apple-touch-icon.png",
    "public/logo.svg", "public/logo.png",
    "app/icon.svg", "app/icon.png", "app/favicon.ico", "app/apple-icon.png",
    "src/app/icon.svg", "src/app/icon.png", "src/app/favicon.ico", "src/app/apple-icon.png",
    "static/favicon.svg", "static/favicon.ico", "static/favicon.png",
    "assets/favicon.ico", "assets/icon.svg", "assets/icon.png", "assets/logo.svg", "assets/logo.png",
    "src/assets/logo.svg", "src/assets/logo.png", "src/favicon.ico",
    "web/public/favicon.ico", "web/public/favicon.svg",
    "apps/web/public/favicon.ico", "apps/web/public/favicon.svg", "apps/web/app/favicon.ico",
    "icon.svg", "icon.png", "logo.svg", "logo.png",
    ".github/logo.svg", ".github/logo.png", "docs/logo.svg", "docs/logo.png",
];

/// Folders a project's own logo turns up in under a name of its own, like
/// `public/rlty-logo-white.png`, when none of the conventional names is there.
const LOOK_IN: &[&str] = &[
    ".", "public", "public/images", "public/img", "public/icons", "public/brand", "public/logo",
    "assets", "assets/images", "assets/brand", "static", "static/images", "images", "img",
    "app", "src/app", "src/assets", "src/assets/images", "docs", ".github",
];

const IMAGE: &[&str] = &["svg", "png", "ico", "webp", "jpg", "jpeg", "gif"];

/// The rendered mark: a line of braille cells, each with the colour the icon
/// has there, which `flokr space icon` shows and the sidebar trades for the
/// space's theme colour; and the tile under them, when the icon has one.
#[derive(Clone, Debug)]
pub struct Mark {
    pub cells: Vec<(char, (u8, u8, u8))>,
    /// A second line, drawn under the first in the slot the space's tab row
    /// leaves blank. Only a mark drawn by hand has one; an image comes out as
    /// a single line of braille.
    pub under: Vec<(char, (u8, u8, u8))>,
    pub ground: Option<(u8, u8, u8)>,
}

/// The icon a space wears and where it came from: `explicit` when set (`none`
/// turns it off), else the best image under the space's root that actually
/// decodes — a project's `favicon.ico` may be a format nobody reads any more,
/// and its `favicon.png` beside it is just as much its icon.
pub fn find(root: &str, explicit: &str) -> Option<(PathBuf, Mark)> {
    match explicit.trim() {
        "none" => return None,
        "" => {}
        p => {
            let p = PathBuf::from(crate::config::expand_tilde(p));
            return load(&p).map(|m| (p, m));
        }
    }
    if root.is_empty() {
        return None;
    }
    let root = Path::new(root);
    // The project's own name, as far as its first word: `rlty.ai` is `rlty`.
    let name = root
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .and_then(|n| n.split(|c: char| !c.is_alphanumeric()).next().map(str::to_string))
        .filter(|n| n.len() >= 3);

    let mut found: Vec<PathBuf> = CANDIDATES.iter().map(|c| root.join(c)).filter(|p| p.is_file()).collect();
    for dir in LOOK_IN {
        let Ok(rd) = std::fs::read_dir(root.join(dir)) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            let stem = p.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
            let ext = p.extension().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
            let named = ["favicon", "icon", "logo"].iter().any(|k| stem.contains(k))
                || name.as_ref().is_some_and(|n| stem.contains(n.as_str()));
            if named && IMAGE.contains(&ext.as_str()) && p.is_file() && !found.contains(&p) {
                found.push(p);
            }
        }
    }
    let mut ranked: Vec<(f32, PathBuf)> = found.into_iter().map(|p| (rank(&p, name.as_deref()), p)).collect();
    ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
    ranked.into_iter().find_map(|(_, p)| load(&p).map(|m| (p, m)))
}

/// How good a source an image is for the mark. What it is first: the site's
/// icon, under any of its names, over a logo named for the project, over any
/// other logo — a `public/` folder is as likely to hold a partner's as its
/// own. Then size: a vector, or a raster big enough to sample every dot many
/// times over, beats the 32-pixel `favicon.ico` beside it, which is the same
/// icon blurred. Last, the white version, drawn for a dark ground like the
/// sidebar's, over the black.
fn rank(p: &Path, name: Option<&str>) -> f32 {
    let stem = p.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
    let svg = p.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg"));
    let tier = if stem.contains("favicon") || stem.starts_with("icon") || stem.starts_with("apple-icon") || stem.starts_with("apple-touch-icon") {
        3.0
    } else if name.is_some_and(|n| stem.contains(n)) {
        2.0
    } else {
        1.0
    };
    let size = if svg {
        1.0
    } else {
        image::ImageReader::open(p)
            .ok()
            .and_then(|r| r.with_guessed_format().ok())
            .and_then(|r| r.into_dimensions().ok())
            .map_or(0.0, |(w, h)| w.min(h).min(256) as f32 / 256.0)
    };
    let tone = if stem.contains("white") || stem.contains("light") {
        0.1
    } else if stem.contains("black") {
        -0.1
    } else {
        0.0
    };
    tier * 10.0 + size * 5.0 + tone
}

/// Load and render, or nothing for a file that will not decode.
pub fn load(path: &Path) -> Option<Mark> {
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("txt")) {
        return text(&std::fs::read_to_string(path).ok()?);
    }
    let (w, h, px) = decode(path)?;
    mark(w, h, &px)
}

/// The colour a hand-drawn mark shows in `flokr space icon`. The sidebar
/// draws it in the space's theme colour, the same as any other.
const INK: (u8, u8, u8) = (235, 235, 235);

/// A mark drawn by hand: a text file of up to two lines, one character to a
/// cell, for a logo one line of braille cannot hold. Four dots is all the
/// height one line has, which leaves no gap between a top row of parts and a
/// bottom one. Drawn across the two, a mark can keep that gap and still come
/// out barely taller than the rest: five dots, not four. The first line
/// stands where the dot would, the second under it on the tab row. Neither
/// runs wider than a wide favicon, so the names keep their column, and the
/// shorter is padded to the longer so the two stay stacked.
fn text(t: &str) -> Option<Mark> {
    let row = |l: &str| l.chars().take(WIDE).map(|c| (c, INK)).collect::<Vec<_>>();
    let mut lines = t.lines().map(str::trim_end).filter(|l| !l.is_empty());
    let mut cells = row(lines.next()?);
    let mut under = lines.next().map(row).unwrap_or_default();
    if !under.is_empty() {
        let w = cells.len().max(under.len());
        cells.resize(w, (' ', INK));
        under.resize(w, (' ', INK));
    }
    Some(Mark { cells, under, ground: None })
}

/// The mark for a decoded image, sampled `SUB` a side per dot: the search
/// matches against that, and each cell's colour is averaged from it.
///
/// At four dots a side, where the icon falls against the dots matters as
/// much as which dots light: an edge that lands on a dot is crisp, and one
/// that lands between two is half of each. So where the icon has room on an
/// axis — it is not the slot's shape — it is tried at a few positions along
/// it, and the placement whose dots come closest wins. Always full size:
/// shrunk, it scored well by leaving out the hard parts. Not on a tile: the tile is the cells' whole
/// background, so the mark on it stays where the tile puts it.
fn mark(w: usize, h: usize, px: &[[u8; 4]]) -> Option<Mark> {
    mark_at(w, h, px, SIGMA)
}

fn mark_at(w: usize, h: usize, px: &[[u8; 4]], sigma: f32) -> Option<Mark> {
    let (x0, y0, x1, y1) = bounds(w, h, px)?;
    let cols = if (x1 - x0) as f32 >= WIDE_AT * (y1 - y0) as f32 { WIDE } else { COLS };
    let (gw, gh) = (cols * 2, H);
    let (fw, fh) = (gw * SUB, gh * SUB);
    let tile = ground(&fit(w, h, px, fw, fh, Place::FULL)?, fw, fh);
    let places: Vec<Place> = match (tile, room(w, h, px, gw, gh)) {
        (None, Some((rx, ry))) => Place::all(rx, ry).collect(),
        _ => vec![Place::FULL],
    };
    let mut best: Option<(f32, Vec<Px>, Vec<f32>, Vec<bool>)> = None;
    for place in places {
        let fine = fit(w, h, px, fw, fh, place)?;
        let ink: Vec<f32> = fine
            .iter()
            .map(|&p| match tile {
                Some(g) => p.a * dist(p.rgb, g),
                None => ink(p),
            })
            .collect();
        let (on, e) = dots(&ink, gw, gh, sigma, DOT);
        let e = e * place.cost();
        if best.as_ref().is_none_or(|b| e < b.0) {
            best = Some((e, fine, ink, on));
        }
    }
    let (_, fine, ink, on) = best?;
    Some(render(&fine, &ink, &on, tile, gw))
}

/// Where the icon goes in the grid: `fx`, `fy` from -1 to 1 across whatever
/// room it leaves on each axis, 0 centred.
#[derive(Clone, Copy)]
struct Place {
    fx: f32,
    fy: f32,
}

impl Place {
    const FULL: Place = Place { fx: 0.0, fy: 0.0 };

    /// Every quarter of a dot across the room on each axis, so an edge can
    /// land on a dot wherever the mark's own edges fall; centre included. On
    /// an axis with no room, centred: nudging a full mark a quarter dot off
    /// the edge scores better by cropping the sliver it pushes out, and looks
    /// worse.
    fn all(room_x: f32, room_y: f32) -> impl Iterator<Item = Place> {
        let along = |room: f32| -> Vec<f32> {
            let n = (room * 4.0).floor() as i32;
            if n <= 0 {
                return vec![0.0];
            }
            let mut v: Vec<f32> = (0..=n).map(|i| -1.0 + 2.0 * i as f32 / room / 4.0).collect();
            v.push(0.0);
            v
        };
        let ys = along(room_y);
        along(room_x).into_iter().flat_map(move |fx| ys.clone().into_iter().map(move |fy| Place { fx, fy }))
    }

    /// How much worse than centred a placement may look before it is not
    /// worth looking lopsided for.
    fn cost(&self) -> f32 {
        1.0 + 0.04 * (self.fx.abs() + self.fy.abs())
    }
}

fn dist(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>() / 3.0).sqrt()
}

/// The tile the mark sits on, if it sits on one: the middle third of every
/// edge of the cropped mark, a step in, solid and one colour. The middle
/// third so a rounded square's corners, or a circle's, do not count against
/// it; and only when something inside stands out from it, or a plain square
/// would be all ground and no mark.
fn ground(fine: &[Px], fw: usize, fh: usize) -> Option<[f32; 3]> {
    let (kx, ky) = ((fw / 16).max(1), (fh / 16).max(1));
    let mut edge = vec![];
    for x in fw / 3..fw - fw / 3 {
        edge.push(fine[ky * fw + x]);
        edge.push(fine[(fh - 1 - ky) * fw + x]);
    }
    for y in fh / 3..fh - fh / 3 {
        edge.push(fine[y * fw + kx]);
        edge.push(fine[y * fw + fw - 1 - kx]);
    }
    if edge.iter().filter(|p| p.a > 0.9).count() * 10 < edge.len() * 9 {
        return None;
    }
    let mut g = [0f32; 3];
    for c in 0..3 {
        let mut v: Vec<f32> = edge.iter().map(|p| p.rgb[c]).collect();
        v.sort_by(f32::total_cmp);
        g[c] = v[v.len() / 2];
    }
    let near = edge.iter().filter(|p| dist(p.rgb, g) < 0.08).count();
    let stands_out = fine.iter().any(|p| p.a * dist(p.rgb, g) > 0.15);
    (near * 10 >= edge.len() * 9 && stands_out).then_some(g)
}

/// Straight (not premultiplied) RGBA, row by row.
fn decode(path: &Path) -> Option<(usize, usize, Vec<[u8; 4]>)> {
    let data = std::fs::read(path).ok()?;
    let svg = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg"))
        || data.starts_with(b"<svg") || data.starts_with(b"<?xml");
    if svg {
        return raster_svg(&data);
    }
    // The ICO decoder takes the largest image in the file, which is the one
    // that holds up best on the way down to four dots.
    let img = image::load_from_memory(&data).ok()?.into_rgba8();
    let (w, h) = (img.width() as usize, img.height() as usize);
    Some((w, h, img.pixels().map(|p| p.0).collect()))
}

fn raster_svg(data: &[u8]) -> Option<(usize, usize, Vec<[u8; 4]>)> {
    use resvg::{tiny_skia, usvg};
    let tree = usvg::Tree::from_data(data, &usvg::Options::default()).ok()?;
    // Two hundred and fifty-six on a side: the search samples each dot eight
    // ways across, and a stroke a tenth of the icon wide should still be
    // several pixels when it is, not one blurred one.
    const SIDE: f32 = 256.0;
    let size = tree.size();
    let k = SIDE / size.width().max(size.height());
    let (w, h) = ((size.width() * k).ceil().max(1.0) as u32, (size.height() * k).ceil().max(1.0) as u32);
    let mut pix = tiny_skia::Pixmap::new(w, h)?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(k, k), &mut pix.as_mut());
    let px = pix.pixels().iter().map(|p| {
        let c = p.demultiply();
        [c.red(), c.green(), c.blue(), c.alpha()]
    });
    Some((w as usize, h as usize, px.collect()))
}

/// One sample of the grid: colour in 0..1, unpremultiplied, and its coverage.
#[derive(Clone, Copy, Default)]
struct Px {
    rgb: [f32; 3],
    a: f32,
}

/// What is drawn: the box round every pixel that is not all but clear.
fn bounds(w: usize, h: usize, px: &[[u8; 4]]) -> Option<(usize, usize, usize, usize)> {
    if w == 0 || h == 0 || px.len() < w * h {
        return None;
    }
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for y in 0..h {
        for x in 0..w {
            if px[y * w + x][3] > 16 {
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x + 1);
                y1 = y1.max(y + 1);
            }
        }
    }
    (x1 > x0 && y1 > y0).then_some((x0, y0, x1, y1))
}

/// How far a mark much wider than tall, or taller than wide, is stretched
/// across: a row of fins two and a half times as wide as it is tall gets
/// under two of the four dot rows, and that is a dash. A little taller than
/// it is, it is still what it is.
const STRETCH: f32 = 1.6;

/// Past this, a mark is drawn a little less long and thin than it is.
const MAX_ASPECT: f32 = 1.5;

/// And past this it is a line — a bar, a wordmark — and a line is what it
/// should look like, so it is not stretched at all.
const LINE_AT: f32 = 3.0;

/// How many dots the mark, drawn as `fit` draws it, leaves spare across, and
/// down, the `gw`×`gh` dot grid.
fn room(w: usize, h: usize, px: &[[u8; 4]], gw: usize, gh: usize) -> Option<(f32, f32)> {
    let (x0, y0, x1, y1) = bounds(w, h, px)?;
    let (dw, dh) = drawn((x1 - x0) as f32, (y1 - y0) as f32);
    let k = (gw as f32 / dw).min(gh as f32 / dh);
    Some((gw as f32 - dw * k, gh as f32 - dh * k))
}

/// The size a `bw`×`bh` mark is drawn at, in source pixels: its own, with
/// the short side stretched when the mark is long and thin but not a line.
fn drawn(bw: f32, bh: f32) -> (f32, f32) {
    let aspect = (bw / bh).max(bh / bw);
    let s = if aspect > LINE_AT { 1.0 } else { (aspect / MAX_ASPECT).clamp(1.0, STRETCH) };
    if bw >= bh { (bw, bh * s) } else { (bw * s, bh) }
}

/// Crop to what is drawn, fit it in the grid, and average it down. Favicons
/// pad their mark with transparent margin, and at four dots a pixel of
/// padding is a dot of mark lost.
fn fit(w: usize, h: usize, px: &[[u8; 4]], gw: usize, gh: usize, place: Place) -> Option<Vec<Px>> {
    let (x0, y0, x1, y1) = bounds(w, h, px)?;
    let (bw, bh) = ((x1 - x0) as f32, (y1 - y0) as f32);
    // The size it is drawn at, the samples per source pixel that fit that in
    // the grid, and the span of source the grid covers on each axis, and
    // where it starts.
    let (dw, dh) = drawn(bw, bh);
    let k = (gw as f32 / dw).min(gh as f32 / dh);
    let (sw, sh) = (gw as f32 * bw / (k * dw), gh as f32 * bh / (k * dh));
    let (ox, oy) = (x0 as f32 - (sw - bw) * (1.0 + place.fx) / 2.0, y0 as f32 - (sh - bh) * (1.0 + place.fy) / 2.0);

    // Box filter over each sample's footprint, every source pixel weighted by
    // how much of it falls inside, so a cell that is a pixel and a half wide
    // is not read as two. Premultiplied, so a transparent pixel's colour
    // cannot leak into its neighbour's; the slot's padding counts as clear.
    let over = |i: usize, a: f32, b: f32| ((i + 1) as f32).min(b) - (i as f32).max(a);
    let mut out = vec![Px::default(); gw * gh];
    for gy in 0..gh {
        for gx in 0..gw {
            let fx0 = ox + sw * gx as f32 / gw as f32;
            let fy0 = oy + sh * gy as f32 / gh as f32;
            let fx1 = ox + sw * (gx + 1) as f32 / gw as f32;
            let fy1 = oy + sh * (gy + 1) as f32 / gh as f32;
            let (mut acc, mut a) = ([0f32; 3], 0f32);
            let span = |a: f32, b: f32, n: usize| (a.floor().max(0.0) as usize, (b.ceil().max(0.0) as usize).min(n));
            let ((sx0, sx1), (sy0, sy1)) = (span(fx0, fx1, w), span(fy0, fy1, h));
            for sy in sy0..sy1 {
                let ky = over(sy, fy0, fy1);
                for sx in sx0..sx1 {
                    let k = ky * over(sx, fx0, fx1);
                    let p = px[sy * w + sx];
                    let pa = p[3] as f32 / 255.0 * k;
                    for c in 0..3 {
                        acc[c] += p[c] as f32 / 255.0 * pa;
                    }
                    a += pa;
                }
            }
            if a > 0.0 {
                out[gy * gw + gx] = Px { rgb: acc.map(|c| c / a), a: a / ((fx1 - fx0) * (fy1 - fy0)) };
            }
        }
    }
    Some(out)
}

fn luma(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

/// How much ink a sample carries. Coverage times brightness, because the
/// ground under the sidebar is dark and a light pixel is what stands out from
/// it — but never below a floor, or a black mark on a transparent ground
/// would come to nothing.
fn ink(p: Px) -> f32 {
    p.a * (0.3 + 0.7 * luma(p.rgb))
}

/// A colour that holds up on a dark ground: hue kept, lifted to a floor of
/// brightness. Pure black has no hue to keep and comes up grey.
fn lift(c: [f32; 3]) -> [f32; 3] {
    const FLOOR: f32 = 0.42;
    let l = luma(c);
    if l >= FLOOR {
        return c;
    }
    if l < 0.02 {
        return [FLOOR; 3];
    }
    let k = FLOOR / l;
    let mut out = c.map(|v| v * k);
    // Scaling can push a saturated channel past one; spill what is over into
    // a mix toward white so the brightness still lands.
    let over = out.iter().cloned().fold(0f32, f32::max);
    if over > 1.0 {
        let t = ((over - 1.0) / over).min(1.0);
        out = out.map(|v| (v / over) * (1.0 - t) + t);
    }
    out
}

fn to8(c: [f32; 3]) -> (u8, u8, u8) {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    (b(c[0]), b(c[1]), b(c[2]))
}

/// Braille's dot numbering: column-major down the first three rows, then the
/// fourth row on its own, which is how the eight-dot cell was bolted onto the
/// six-dot one.
const BIT: [[u32; 2]; 4] = [[0x01, 0x08], [0x02, 0x10], [0x04, 0x20], [0x40, 0x80]];

/// Samples a side per dot that the search matches against: enough to draw a
/// dot as the disc it is.
const SUB: usize = 8;

/// A braille dot's width, as a share of the pitch between dots: the shape of
/// one lit dot, for the blur to spread.
const DOT: f32 = 0.9;

/// How far the eye smears the grid, in dots. Under one, and a stroke thinner
/// than a dot is a line of dots rather than a grey wash of scattered ones;
/// much under, and the score stops trading a dot here for a dot there.
const SIGMA: f32 = 0.5;

/// Ink is raised to this before the search sees it, which lifts what is
/// faint against what is solid: the tip of a fin, a quarter of a dot's worth
/// of ink, still counts for something beside the body under it.
const GAMMA: f32 = 0.7;

/// Which dots light: the pattern whose blur looks most like the image's blur.
/// "Looks like" is the cosine between the two, which does not care how much
/// ink there is, only where: a lit dot can never be as solid as an icon's
/// fill, and scoring the difference in ink made the search light extra dots
/// round every solid shape to make up for it, or starve every thin one.
/// Sixteen dots is 65,536 patterns, few enough to try them all, so a square
/// mark gets the best pattern and not merely a good one; a wide one's
/// twenty-four are searched a dot, then a pair of dots, at a time.
///
/// `fine` is ink at `SUB` samples a side per dot, `gw`×`gh` dots, at most
/// thirty-two of them. Returns the dots, and one minus the cosine: how far
/// from the image they are, comparable across placements of the same icon.
fn dots(fine: &[f32], gw: usize, gh: usize, sigma: f32, dot: f32) -> (Vec<bool>, f32) {
    let n = gw * gh;
    assert!(n <= 32, "{n} dots is more than a mask holds");
    let (tw, th) = (gw * SUB, gh * SUB);

    let sigma = sigma * SUB as f32;
    let r = (3.0 * sigma).ceil() as usize;
    let kern: Vec<f32> = {
        let k: Vec<f32> = (0..=2 * r).map(|i| (-((i as f32 - r as f32).powi(2)) / (2.0 * sigma * sigma)).exp()).collect();
        let s: f32 = k.iter().sum();
        k.into_iter().map(|v| v / s).collect()
    };
    let blur = |src: &[f32], w: usize, h: usize| separable(src, w, h, &kern, r);

    // The image, padded and blurred.
    let (pw, ph) = (tw + 2 * r, th + 2 * r);
    let mut pad = vec![0f32; pw * ph];
    for y in 0..th {
        for x in 0..tw {
            pad[(y + r) * pw + r + x] = fine[y * tw + x].max(0.0).powf(GAMMA);
        }
    }
    let want = blur(&pad, pw, ph);

    // Each dot lit on its own, blurred, in the same padded frame.
    let lit: Vec<Vec<f32>> = (0..n)
        .map(|d| {
            let mut one = vec![0f32; pw * ph];
            let (ox, oy) = (r + (d % gw) * SUB, r + (d / gw) * SUB);
            let (c, rad) = (SUB as f32 / 2.0, dot * SUB as f32 / 2.0);
            for y in 0..SUB {
                for x in 0..SUB {
                    // Coverage of the disc over this sample, from a 4×4 grid inside it.
                    let k = (0..16)
                        .filter(|i| {
                            let (u, v) = (x as f32 + (i % 4) as f32 / 4.0 + 0.125 - c, y as f32 + (i / 4) as f32 / 4.0 + 0.125 - c);
                            u * u + v * v <= rad * rad
                        })
                        .count();
                    one[(oy + y) * pw + ox + x] = k as f32 / 16.0;
                }
            }
            blur(&one, pw, ph)
        })
        .collect();
    let dot_of = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(x, y)| (x * y) as f64).sum::<f64>();
    let norm = dot_of(&want, &want).sqrt();
    if norm <= 0.0 {
        return (vec![false; n], 1.0);
    }
    // The blurred grid is a sum of those, so its overlap with the image is a
    // sum of each dot's, and its own size a sum over pairs: flipping one dot
    // changes both by a few additions, without blurring anything again.
    let c: Vec<f64> = lit.iter().map(|l| dot_of(l, &want)).collect();
    let k: Vec<Vec<f64>> = lit.iter().map(|a| lit.iter().map(|b| dot_of(a, b)).collect()).collect();
    let mut st = Cos { mask: 0, num: 0.0, den: 0.0, row: vec![0.0; n] };

    let best = if n <= 16 {
        // Every pattern, in Gray-code order so each differs from the last by
        // one dot.
        let mut best = (0u32, 0f64);
        for i in 1u32..1 << n {
            st.flip(i.trailing_zeros() as usize, &c, &k);
            let v = st.cos();
            if v > best.1 {
                best = (st.mask, v);
            }
        }
        best.0
    } else {
        // Climb: the best single flip while one helps, then the best pair,
        // and back to singles after any pair that helped.
        loop {
            let now = st.cos();
            let single = (0..n).map(|d| (st.after(d, &c, &k), d)).max_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((v, d)) = single.filter(|s| s.0 > now + 1e-12) {
                let _ = v;
                st.flip(d, &c, &k);
                continue;
            }
            let mut pair = None;
            for a in 0..n {
                st.flip(a, &c, &k);
                for b in a + 1..n {
                    let v = st.after(b, &c, &k);
                    if v > now + 1e-12 && pair.is_none_or(|(p, _, _)| v > p) {
                        pair = Some((v, a, b));
                    }
                }
                st.flip(a, &c, &k);
            }
            match pair {
                Some((_, a, b)) => {
                    st.flip(a, &c, &k);
                    st.flip(b, &c, &k);
                }
                None => break,
            }
        }
        st.mask
    };
    let mut st2 = Cos { mask: 0, num: 0.0, den: 0.0, row: vec![0.0; n] };
    for d in (0..n).filter(|d| best & (1 << d) != 0) {
        st2.flip(d, &c, &k);
    }
    let on = (0..n).map(|d| best & (1 << d) != 0).collect();
    (on, (1.0 - st2.cos() / norm) as f32)
}

/// Separable blur of a `w`×`h` image by `kern`, `2r + 1` wide; the image's
/// content sits `r` in from every side, so what bleeds past the grid's edge
/// is still counted.
fn separable(src: &[f32], w: usize, h: usize, kern: &[f32], r: usize) -> Vec<f32> {
    let mut mid = vec![0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut s = 0.0;
            for (i, k) in kern.iter().enumerate() {
                let sx = x as isize + i as isize - r as isize;
                if sx >= 0 && (sx as usize) < w {
                    s += k * src[y * w + sx as usize];
                }
            }
            mid[y * w + x] = s;
        }
    }
    let mut out = vec![0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut s = 0.0;
            for (i, k) in kern.iter().enumerate() {
                let sy = y as isize + i as isize - r as isize;
                if sy >= 0 && (sy as usize) < h {
                    s += k * mid[sy as usize * w + x];
                }
            }
            out[y * w + x] = s;
        }
    }
    out
}


/// A pattern being scored: which dots are lit, its overlap with the image,
/// its own squared size, and each dot's overlap with everything lit.
struct Cos {
    mask: u32,
    num: f64,
    den: f64,
    row: Vec<f64>,
}

impl Cos {
    /// The cosine with the image, short of dividing by the image's own size,
    /// which is the same for every pattern.
    fn cos(&self) -> f64 {
        if self.den > 1e-12 { self.num / self.den.sqrt() } else { 0.0 }
    }

    /// What `cos` would be with dot `d` flipped.
    fn after(&self, d: usize, c: &[f64], k: &[Vec<f64>]) -> f64 {
        let s = if self.mask & (1 << d) == 0 { 1.0 } else { -1.0 };
        let (num, den) = (self.num + s * c[d], self.den + s * 2.0 * self.row[d] + k[d][d]);
        if den > 1e-12 { num / den.sqrt() } else { 0.0 }
    }

    fn flip(&mut self, d: usize, c: &[f64], k: &[Vec<f64>]) {
        let s = if self.mask & (1 << d) == 0 { 1.0 } else { -1.0 };
        self.num += s * c[d];
        self.den += s * 2.0 * self.row[d] + k[d][d];
        self.mask ^= 1 << d;
        for (e, v) in self.row.iter_mut().enumerate() {
            *v += s * k[d][e];
        }
    }
}

fn render(fine: &[Px], ink: &[f32], on: &[bool], tile: Option<[f32; 3]>, gw: usize) -> Mark {
    let fw = gw * SUB;
    // A cell's colour is the mean of the samples under the dots it lit,
    // weighted by how much each stands out, so the tile's edge does not grey
    // the mark; a cell that lit nothing is blank and its colour never shows.
    // On a tile the colours are the icon's own; on the sidebar's dark ground
    // they are lifted until they read.
    let cells = (0..gw / 2)
        .map(|c| {
            let (mut bits, mut acc, mut n) = (0u32, [0f32; 3], 0f32);
            for (dy, line) in BIT.iter().enumerate() {
                for (dx, bit) in line.iter().enumerate() {
                    let (gx, gy) = (c * 2 + dx, dy);
                    if !on[gy * gw + gx] {
                        continue;
                    }
                    bits |= bit;
                    for y in gy * SUB..(gy + 1) * SUB {
                        for x in gx * SUB..(gx + 1) * SUB {
                            let (p, k) = (fine[y * fw + x], ink[y * fw + x]);
                            for i in 0..3 {
                                acc[i] += p.rgb[i] * k;
                            }
                            n += k;
                        }
                    }
                }
            }
            let rgb = if n > 0.0 { acc.map(|v| v / n) } else { [0.0; 3] };
            let rgb = if tile.is_some() { rgb } else { lift(rgb) };
            (char::from_u32(0x2800 + bits).unwrap_or(' '), to8(rgb))
        })
        .collect();
    Mark { cells, under: vec![], ground: tile.map(to8) }
}

/// The mark as truecolor escapes, for `flokr space icon` to show what the
/// sidebar will draw.
pub fn ansi(m: &Mark) -> String {
    let mut out = String::new();
    for line in [&m.cells, &m.under].into_iter().filter(|l| !l.is_empty()) {
        if let Some((r, g, b)) = m.ground {
            out.push_str(&format!("\x1b[48;2;{r};{g};{b}m"));
        }
        for (ch, (r, g, b)) in line {
            out.push_str(&format!("\x1b[38;2;{r};{g};{b}m{ch}"));
        }
        out.push_str("\x1b[0m\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: usize, h: usize, c: [u8; 4]) -> Vec<[u8; 4]> {
        vec![c; w * h]
    }

    fn grid(m: &Mark) -> Vec<String> {
        (0..4)
            .map(|dy| (0..m.cells.len() * 2).map(|x| if (m.cells[x / 2].0 as u32 - 0x2800) & BIT[dy][x % 2] != 0 { '#' } else { '.' }).collect())
            .collect()
    }

    #[test]
    fn a_solid_white_square_lights_every_dot() {
        let m = mark(32, 32, &solid(32, 32, [255, 255, 255, 255])).unwrap();
        assert!(m.cells.iter().all(|(ch, _)| *ch == '\u{28ff}'));
    }

    #[test]
    fn nothing_drawn_is_no_mark() {
        assert!(fit(16, 16, &solid(16, 16, [0, 0, 0, 0]), 4, 4, Place::FULL).is_none());
    }

    #[test]
    fn margins_are_cropped_so_the_mark_fills_the_slot() {
        // A 4×4 red block in the middle of a 64×64 transparent canvas.
        let mut px = solid(64, 64, [0, 0, 0, 0]);
        for y in 30..34 {
            for x in 30..34 {
                px[y * 64 + x] = [255, 0, 0, 255];
            }
        }
        let m = mark(64, 64, &px).unwrap();
        assert!(m.cells.iter().all(|(ch, _)| *ch == '\u{28ff}'));
        let c = m.cells[0].1;
        assert!(c.0 > c.1 && c.0 > c.2, "{c:?}");
    }

    #[test]
    fn a_ring_is_a_ring() {
        // A stroke a tenth of the ring across, like ouro's.
        let mut px = solid(64, 64, [0, 0, 0, 0]);
        for y in 0..64 {
            for x in 0..64 {
                let d = ((x as f32 - 31.5).powi(2) + (y as f32 - 31.5).powi(2)).sqrt();
                if (28.5..32.0).contains(&d) {
                    px[y * 64 + x] = [255, 255, 255, 255];
                }
            }
        }
        // Hollow, and closed: whether a perfect circle's corners light is a
        // coin toss at four dots, but the middle never does and the sides do.
        let g = grid(&mark(64, 64, &px).unwrap());
        assert_eq!(&g[1][1..3], "..", "{g:?}");
        assert_eq!(&g[2][1..3], "..", "{g:?}");
        assert!(g[1].starts_with('#') && g[1].ends_with('#') && g[0][1..3] == *"##" && g[3][1..3] == *"##", "{g:?}");
    }

    #[test]
    fn a_wide_mark_gets_the_wide_slot_and_its_parts_stay_apart() {
        // Two solid blocks with a gap, 2.5 times as wide as tall together.
        let mut px = solid(100, 40, [0, 0, 0, 0]);
        for y in 0..40 {
            for x in (0..40).chain(60..100) {
                px[y * 100 + x] = [255, 255, 255, 255];
            }
        }
        let m = mark(100, 40, &px).unwrap();
        assert_eq!(m.cells.len(), WIDE);
        assert!(grid(&m).iter().any(|row| row.contains("#.#") || row.contains("#..#")), "{:?}", grid(&m));
    }

    #[test]
    fn a_thin_bar_stays_a_bar() {
        let px = solid(200, 20, [255, 255, 255, 255]);
        let m = mark(200, 20, &px).unwrap();
        let rows = grid(&m).iter().filter(|r| r.contains('#')).count();
        assert_eq!(rows, 1, "{:?}", grid(&m));
    }

    #[test]
    fn grey_reads_dimmer_than_white() {
        let m = mark(8, 8, &{
            // The left half white, the right half grey.
            let mut px = solid(8, 8, [110, 110, 110, 255]);
            for (i, p) in px.iter_mut().enumerate() { if i % 8 < 4 { *p = [255, 255, 255, 255]; } }
            px
        }).unwrap();
        // The tone is in the colour a cell is drawn in, not in how many dots
        // it lights: the score matches where the ink is, not how much.
        let (white, grey) = (m.cells[0].1, m.cells[1].1);
        assert!(m.cells[1].0 != '\u{2800}');
        assert!(grey.0 + 60 < white.0, "{grey:?} {white:?}");
    }

    #[test]
    fn a_black_mark_still_shows_on_a_dark_ground() {
        let mut px = solid(16, 16, [0, 0, 0, 0]);
        for y in 0..16 { for x in 6..10 { px[y * 16 + x] = [0, 0, 0, 255]; } }
        let m = mark(16, 16, &px).unwrap();
        let lit: Vec<_> = m.cells.iter().filter(|(ch, _)| *ch != '\u{2800}').collect();
        assert!(!lit.is_empty());
        assert!(lit.iter().all(|(_, c)| c.0 > 80));
    }

    #[test]
    fn the_biggest_source_and_the_projects_own_name_win() {
        let dir = std::env::temp_dir().join(format!("flokr-fav-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let root = dir.join("rlty.ai");
        std::fs::create_dir_all(root.join("public")).unwrap();
        let png = |p: &Path, n: u32, c: [u8; 4]| image::RgbaImage::from_pixel(n, n, image::Rgba(c)).save(p).unwrap();
        png(&root.join("public/rlty-logo-black.png"), 300, [0, 0, 0, 255]);
        png(&root.join("public/rlty-logo-white.png"), 300, [255, 255, 255, 255]);
        png(&root.join("public/partner-logo.png"), 300, [255, 0, 0, 255]);
        let (p, _) = find(root.to_str().unwrap(), "").unwrap();
        assert!(p.ends_with("public/rlty-logo-white.png"), "{p:?}");
        // A conventional icon still beats a logo, and a big one a small one.
        png(&root.join("public/favicon.png"), 16, [0, 255, 0, 255]);
        png(&root.join("public/apple-touch-icon.png"), 180, [0, 0, 255, 255]);
        let (p, _) = find(root.to_str().unwrap(), "").unwrap();
        assert!(p.ends_with("public/apple-touch-icon.png"), "{p:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_mark_drawn_by_hand_is_two_lines_stacked() {
        let chars = |l: &[(char, (u8, u8, u8))]| l.iter().map(|(c, _)| *c).collect::<String>();
        // evolve's logo: three discs and a ring, two by two, in braille.
        let m = text("⠰⠆⠶\n⠘⠃⠑\n").unwrap();
        assert_eq!((chars(&m.cells).as_str(), chars(&m.under).as_str()), ("⠰⠆⠶", "⠘⠃⠑"));
        // The shorter line is padded so the two stay one column, and neither
        // runs past a wide favicon's three cells.
        let m = text("⣿\n⠿⠿⠿⠿⠿\n").unwrap();
        assert_eq!((chars(&m.cells).as_str(), chars(&m.under).as_str()), ("⣿  ", "⠿⠿⠿"));
        // One line is a mark like any other, and nothing is no mark at all.
        assert!(text("◆").unwrap().under.is_empty());
        assert!(text("\n  \n").is_none());
    }
}
