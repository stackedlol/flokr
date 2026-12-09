//! A gotop-style line graph drawn in braille, small enough to live in a
//! sidebar.
//!
//! One terminal cell is a braille cell: two dot columns by four dot rows. A
//! twenty-five column strip four rows tall is therefore a fifty by sixteen
//! plot, which is enough for several lines to keep their own shape — and it
//! costs no font, since braille is in every terminal's fallback chain.
//!
//! The one thing a cell cannot do is hold two colours, so a cell that several
//! lines cross is drawn in the colour of whichever line put the most dots in
//! it, ties going to the line drawn first. gotop lets the last line drawn win
//! the cell outright, which hands the whole picture to one core the moment two
//! lines run together along the floor; counting dots keeps the busiest line in
//! a cell owning it, which is the one worth seeing.

use ratatui::prelude::*;

/// Braille dot bits by (row, column) inside a cell, row-major.
///
/// The block's layout is historical rather than sequential — the fourth row is
/// the two high bits, because braille was six dots before it was eight — so the
/// order is written out rather than computed.
pub(crate) const DOTS: [u8; 8] = [0x01, 0x08, 0x02, 0x10, 0x04, 0x20, 0x40, 0x80];
const BRAILLE: u32 = 0x2800;
/// Dot columns and rows in one terminal cell.
const CW: usize = 2;
const CH: usize = 4;

/// The dot grid, plus who owns each cell's colour.
struct Canvas {
    w: usize,
    h: usize,
    /// Braille bits per cell, row-major.
    mask: Vec<u8>,
    /// The line whose colour each cell is drawn in, and how many dots it put
    /// there — the score the next line has to beat to take the cell.
    owner: Vec<u16>,
    score: Vec<u8>,
}

impl Canvas {
    fn new(w: usize, h: usize) -> Canvas {
        Canvas { w, h, mask: vec![0; w * h], owner: vec![0; w * h], score: vec![0; w * h] }
    }

    /// Lay one line's dots down and settle the colour of every cell it touched.
    fn stroke(&mut self, dots: &[(usize, usize)], line: u16) {
        // How many of this line's dots landed in each cell. Only the cells it
        // actually touched are read back, so a full-width wipe is cheaper than
        // the map a sparse tally would need.
        let mut hits: Vec<u8> = vec![0; self.w * self.h];
        for (x, y) in dots {
            if *x >= self.w * CW || *y >= self.h * CH {
                continue;
            }
            let i = (y / CH) * self.w + (x / CW);
            let bit = DOTS[(y % CH) * CW + (x % CW)];
            if self.mask[i] & bit == 0 {
                self.mask[i] |= bit;
                hits[i] = hits[i].saturating_add(1);
            }
        }
        for i in 0..self.mask.len() {
            if hits[i] > self.score[i] {
                self.score[i] = hits[i];
                self.owner[i] = line;
            }
        }
    }

    /// The grid as rows of styled spans, top row first. Untouched cells are
    /// spaces rather than blank braille, so whatever is behind the sidebar
    /// still shows through them.
    fn rows(&self, colors: &[Color]) -> Vec<Line<'static>> {
        (0..self.h)
            .map(|y| {
                let mut spans: Vec<Span> = vec![];
                for x in 0..self.w {
                    let i = y * self.w + x;
                    let (ch, hue) = match self.mask[i] {
                        0 => (' ', None),
                        m => (
                            char::from_u32(BRAILLE + m as u32).unwrap_or(' '),
                            colors.get(self.owner[i] as usize).copied(),
                        ),
                    };
                    // Runs of one colour merge into one span: a twenty-five
                    // cell row is redrawn a dozen times a second and most of it
                    // is one line's worth of floor.
                    match (spans.last_mut(), hue) {
                        (Some(last), Some(c)) if last.style.fg == Some(c) => last.content.to_mut().push(ch),
                        (Some(last), None) if last.style.fg.is_none() => last.content.to_mut().push(ch),
                        _ => spans.push(match hue {
                            Some(c) => Span::styled(ch.to_string(), Style::default().fg(c)),
                            None => Span::raw(ch.to_string()),
                        }),
                    }
                }
                Line::from(spans)
            })
            .collect()
    }
}

/// Plot `series` — each a run of 0..=1 values, oldest first — as `h` rows of
/// `w` cells, newest sample against the right edge.
///
/// Each sample owns one dot column and is joined to the one before it by a
/// vertical run, so a line stays a line across a jump instead of breaking into
/// a scatter of points the eye has to reassemble.
pub fn plot(series: &[Vec<f32>], colors: &[Color], w: usize, h: usize) -> Vec<Line<'static>> {
    let mut canvas = Canvas::new(w, h);
    if w == 0 || h == 0 {
        return vec![];
    }
    let (cols, rows) = (w * CW, h * CH);
    for (s, data) in series.iter().enumerate() {
        // The window is the right-hand end of the history: a graph reads
        // newest-at-the-edge, and a pane too narrow for everything banked
        // drops the oldest rather than squashing the lot.
        let take = data.len().min(cols);
        let data = &data[data.len() - take..];
        let mut dots: Vec<(usize, usize)> = vec![];
        let mut prev: Option<usize> = None;
        for (i, v) in data.iter().enumerate() {
            let x = cols - take + i;
            let y = row_of(*v, rows);
            // Idle is the bottom row rather than nothing at all: a machine
            // doing nothing should draw a floor, not an empty box.
            let from = prev.unwrap_or(y);
            for y in from.min(y)..=from.max(y) {
                dots.push((x, y));
            }
            prev = Some(y);
        }
        canvas.stroke(&dots, s as u16);
    }
    canvas.rows(colors)
}

/// Which dot row a 0..=1 value sits on, counting down from the top.
fn row_of(v: f32, rows: usize) -> usize {
    let top = rows.saturating_sub(1) as f32;
    ((1.0 - v.clamp(0.0, 1.0)) * top).round() as usize
}

/// A filled sparkline in braille, one row tall: `levels` are dot heights,
/// 0..=4, oldest first, and the newest sits against the right edge with two
/// samples to a cell. Fewer samples than the cells hold leave the left end
/// blank rather than stretching what there is — a trace grows in from the
/// edge as the samples arrive, the way the graph above fills.
pub fn spark(levels: &[u8], cells: usize) -> String {
    let take = levels.len().min(cells * CW);
    let data = &levels[levels.len() - take..];
    let lead = cells * CW - take;
    (0..cells)
        .map(|x| {
            let mut mask = 0u8;
            for c in 0..CW {
                let i = x * CW + c;
                if i < lead {
                    continue;
                }
                let h = (data[i - lead] as usize).min(CH);
                for r in CH - h..CH {
                    mask |= DOTS[r * CW + c];
                }
            }
            match mask {
                0 => ' ',
                m => char::from_u32(BRAILLE + m as u32).unwrap_or(' '),
            }
        })
        .collect()
}

/// `spark` in the graph's colours: each cell wears the hue its taller sample
/// reaches, the first colour at the ceiling and the last on the floor, so a
/// trace reads in the same bands the CPU graph stacks its lines in.
pub fn spark_hued(levels: &[u8], cells: usize, colors: &[Color]) -> Vec<Span<'static>> {
    let take = levels.len().min(cells * CW);
    let data = &levels[levels.len() - take..];
    let lead = cells * CW - take;
    let mut spans: Vec<Span> = vec![];
    for (x, ch) in spark(levels, cells).chars().enumerate() {
        let peak = (0..CW)
            .filter_map(|c| (x * CW + c).checked_sub(lead).map(|i| (data[i] as usize).min(CH)))
            .max()
            .unwrap_or(0);
        let hue = (peak > 0 && !colors.is_empty()).then(|| colors[(CH - peak) * colors.len() / CH]);
        match (spans.last_mut(), hue) {
            (Some(last), h) if last.style.fg == h => last.content.to_mut().push(ch),
            _ => spans.push(match hue {
                Some(c) => Span::styled(ch.to_string(), Style::default().fg(c)),
                None => Span::raw(ch.to_string()),
            }),
        }
    }
    spans
}

/// Eighths of a block, for the load meter the collapsed sidebar draws in place
/// of the graph. `▁` is a machine ticking over and `█` is one flat out.
const BARS: [&str; 8] = ["▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"];

/// The single cell a 0..=1 load fills.
pub fn bar(v: f32) -> &'static str {
    let i = (v.clamp(0.0, 1.0) * BARS.len() as f32).ceil() as usize;
    BARS[i.saturating_sub(1).min(BARS.len() - 1)]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The plot as plain text, one string per row.
    fn text(lines: &[Line]) -> Vec<String> {
        lines.iter().map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect()).collect()
    }

    #[test]
    fn a_flat_idle_machine_draws_a_floor() {
        // Eight samples at two dot columns a cell is exactly four cells wide.
        let out = text(&plot(&[vec![0.0; 8]], &[Color::Green], 4, 2));
        // Nothing in the top row; the bottom row's lowest dots, all the way
        // across the samples given.
        assert_eq!(out[0], "    ");
        assert_eq!(out[1], "⣀⣀⣀⣀");
    }

    #[test]
    fn a_pegged_machine_draws_a_ceiling() {
        let out = text(&plot(&[vec![1.0; 4]], &[Color::Green], 2, 2));
        assert_eq!(out[0], "⠉⠉");
        assert_eq!(out[1], "  ");
    }

    #[test]
    fn a_jump_stays_one_line() {
        // Floor to ceiling in one sample: the column between them is filled,
        // so the line climbs rather than teleporting.
        let out = text(&plot(&[vec![0.0, 1.0]], &[Color::Green], 1, 2));
        // The floor dot the first sample left, then a column joining it to the
        // ceiling — unbroken down the whole height of the plot.
        assert_eq!(out, vec!["⢸".to_string(), "⣸".to_string()]);
    }

    #[test]
    fn the_newest_sample_is_against_the_right_edge() {
        // More samples than dot columns: the oldest fall off the left.
        let out = text(&plot(&[vec![vec![0.0; 20], vec![1.0; 2]].concat()], &[Color::Green], 2, 1));
        // Twenty-two samples into four dot columns: the floor is what is left
        // of the old ones, and the climb to the ceiling is against the edge.
        assert_eq!(out[0], "⣀⡏");
    }

    #[test]
    fn a_busy_line_keeps_its_own_colour() {
        // Two lines through one cell: the one with more dots in it owns the
        // colour, not whichever was drawn last.
        let lines = plot(&[vec![0.0, 0.0], vec![1.0, 0.0]], &[Color::Green, Color::Red], 1, 1);
        let cell = lines[0].spans.first().expect("a cell");
        assert_eq!(cell.style.fg, Some(Color::Red));
    }

    #[test]
    fn nothing_banked_draws_nothing() {
        assert_eq!(text(&plot(&[], &[Color::Green], 3, 1)), vec!["   ".to_string()]);
    }

    #[test]
    fn a_spark_stacks_two_samples_a_cell_from_the_floor() {
        // Full, floor, and one column at a time.
        assert_eq!(spark(&[4, 4], 1), "⣿");
        assert_eq!(spark(&[1, 1], 1), "⣀");
        assert_eq!(spark(&[0, 4], 1), "⢸");
        assert_eq!(spark(&[4, 0], 1), "⡇");
        // Newest against the right edge; too few samples leave the left blank.
        assert_eq!(spark(&[2], 2), " ⢠");
        assert_eq!(spark(&[1, 2, 3, 4], 2), "⣠⣾");
        // More than fit: the oldest fall off the left.
        assert_eq!(spark(&[4, 4, 4, 1, 1], 1), "⣀");
        assert_eq!(spark(&[], 3), "   ");
        // Heights past the cell's four rows are the ceiling.
        assert_eq!(spark(&[9, 9], 1), "⣿");
    }

    #[test]
    fn a_hued_spark_bands_by_height() {
        let hues = [Color::Magenta, Color::Yellow, Color::Green, Color::Cyan];
        let out = spark_hued(&[4, 4, 1, 1, 0, 0, 2, 3], 4, &hues);
        let text: String = out.iter().map(|s| s.content.as_ref()).collect();
        assert_eq!(text, spark(&[4, 4, 1, 1, 0, 0, 2, 3], 4));
        let fg: Vec<Option<Color>> = out.iter().map(|s| s.style.fg).collect();
        // Ceiling, floor, the blank cell, then the taller of the last pair.
        assert_eq!(fg, vec![Some(Color::Magenta), Some(Color::Cyan), None, Some(Color::Yellow)]);
    }

    #[test]
    fn the_load_bar_runs_from_a_tick_over_to_flat_out() {
        assert_eq!(bar(0.0), "▁");
        assert_eq!(bar(1.0), "█");
        assert_eq!(bar(0.5), "▄");
    }
}

