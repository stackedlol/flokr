//! The greeting: what a fresh space's main pane shows before it has a shell.
//!
//! One lowercase f, centred both ways, in the terminal's own foreground, and
//! the name under it in the dim slot. It is the mark cut the way herdr's h is:
//! a stroke two cells wide with the shaft run on past where a type foundry
//! would stop it, so the letter reads as a signature and not as a font. Any
//! key takes the greeting down and puts the login shell in its place — this
//! process *becomes* the shell, so the pane never notices the hand-off and no
//! `remain-on-exit` or wrapper script is involved. A redraw (ctrl-l, resize)
//! only redraws, so the settle-pass `_tidy` sends every new shell cannot
//! dismiss it by accident.

use crate::config::{self, Config};
use crate::tmux;
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use ratatui::prelude::*;
use ratatui::widgets::Paragraph;
use std::os::unix::process::CommandExt;
use std::time::Duration;

/// The letter, stroke two cells wide. Hook curling right at the top, the bar
/// through it, and the shaft carried well below the line into a tail that
/// curls back the other way, so it is an ƒ more than an f.
const MARK: &[&str] = &[
    "     ▄▄██▄ ",
    "    ██▀  ▀ ",
    "    ██     ",
    " ▄██████▄  ",
    "    ██     ",
    "    ██     ",
    "    ██     ",
    "    ██     ",
    "    ██     ",
    "    ██     ",
    "    ██     ",
    "    ██     ",
    "▄  ▄██     ",
    "▀████▀     ",
];

const NAME: &str = "flokr";

pub fn run(cfg: Config) -> Result<(), String> {
    // The greeting is already clean; the settle pass that clears a fresh
    // shell's smeared prompt has nothing to do here, and its ctrl-l would only
    // repaint what is already painted.
    if let Some(me) = tmux::current_pane_id() {
        tmux::set_pane_opt(&me, "@flokr_tidied", "1");
    }
    let text = Style::default().fg(config::color(&cfg.theme.text));
    let dim = Style::default().fg(config::color(&cfg.theme.dim));

    let mut term = ratatui::init();
    let result = loop {
        if let Err(e) = term.draw(|f| draw(f, text, dim)) {
            break Err(e.to_string());
        }
        match event::poll(Duration::from_millis(500)).and_then(|p| if p { event::read().map(Some) } else { Ok(None) }) {
            Ok(Some(Event::Key(k))) => {
                if k.kind == KeyEventKind::Release {
                    continue;
                }
                let redraw = k.code == KeyCode::Char('l') && k.modifiers.contains(KeyModifiers::CONTROL);
                if !redraw {
                    break Ok(());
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
    let sh = crate::cli::shell_path();
    let err = std::process::Command::new(&sh).arg("-l").exec();
    Err(format!("{sh}: {err}"))
}

fn draw(f: &mut Frame, text: Style, dim: Style) {
    let area = f.area();
    f.render_widget(Paragraph::new(""), area);
    let mark_w = MARK.iter().map(|l| l.chars().count()).max().unwrap_or(0) as u16;
    let mark_h = MARK.len() as u16;
    // The letter, a blank row, the name: centred as one block. On a pane too
    // short for the name the letter alone is centred; too short for that and
    // whatever fits is drawn from the top.
    let with_name = area.height >= mark_h + 2;
    let block_h = if with_name { mark_h + 2 } else { mark_h.min(area.height) };
    let top = area.y + area.height.saturating_sub(block_h) / 2;
    let left = area.x + area.width.saturating_sub(mark_w) / 2;
    let lines: Vec<Line> = MARK.iter().map(|l| Line::from(Span::styled(*l, text))).collect();
    let mark_area = Rect { x: left, y: top, width: mark_w.min(area.width), height: mark_h.min(area.height) };
    f.render_widget(Paragraph::new(lines), mark_area);
    if with_name {
        let name_area = Rect { x: area.x, y: top + mark_h + 1, width: area.width, height: 1 };
        f.render_widget(Paragraph::new(Line::from(Span::styled(NAME, dim))).alignment(Alignment::Center), name_area);
    }
}
