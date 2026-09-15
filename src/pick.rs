//! A filter-as-you-type list, and the two things flokr points it at.
//!
//! The sidebar is for watching; this is for going. Once a swarm is more than a
//! screenful, "which pane was the one blocked on the migration" is faster typed
//! than hunted, so `jump` filters every space, tab and agent at once and
//! switches to the hit. `grab` points the same list at a single agent's
//! scrollback, to lift a path or a URL back out of it.
//!
//! Drawn with the ratatui already linked for the sidebar, inside a tmux popup,
//! so there is no fzf dependency to install and it matches flokr's palette.

use crate::config::{self, Config};
use crate::status;
use crate::tmux;
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use ratatui::prelude::*;
use ratatui::widgets::Paragraph;

pub struct Item {
    /// What the user reads and what the filter matches against.
    pub label: String,
    /// Dimmed trailing context: a path, a status, a space name.
    pub detail: String,
    /// Opaque payload for the caller — a pane id, or the text to copy.
    pub value: String,
}

/// Subsequence match, the cheap half of what fzf does.
///
/// Returns a score where a tighter, earlier run of matches sorts first, or
/// `None` when the pattern is not in the haystack at all.
fn score(hay: &str, pat: &str) -> Option<i32> {
    if pat.is_empty() {
        return Some(0);
    }
    let h: Vec<char> = hay.to_lowercase().chars().collect();
    let p: Vec<char> = pat.to_lowercase().chars().collect();
    let (mut i, mut hits, mut gaps, mut first) = (0usize, 0usize, 0i32, None);
    for (idx, c) in h.iter().enumerate() {
        if i < p.len() && *c == p[i] {
            if first.is_none() {
                first = Some(idx as i32);
            } else if idx > 0 && h.get(idx - 1) != Some(&p[i.saturating_sub(1)]) {
                gaps += 1;
            }
            i += 1;
            hits += 1;
        }
    }
    (i == p.len()).then(|| -(first.unwrap_or(0) + gaps + hits as i32))
}

/// Show `items`, let the user filter and choose one. `None` if they escaped.
pub fn choose(cfg: &Config, title: &str, items: Vec<Item>) -> Result<Option<String>, String> {
    if items.is_empty() {
        return Err("nothing to pick".into());
    }
    let c = |h: &str| { let (r, g, b) = config::rgb(h); Color::Rgb(r, g, b) };
    let (text, dim, accent, sel) = (c(&cfg.theme.text), c(&cfg.theme.dim), c(&cfg.theme.accent), c(&cfg.theme.sel));

    let mut term = ratatui::init();
    let mut query = String::new();
    let mut at = 0usize;

    let out = loop {
        // Rank on every keystroke: the lists here are tens of rows, not millions.
        let mut shown: Vec<(&Item, i32)> = items
            .iter()
            .filter_map(|it| score(&format!("{} {}", it.label, it.detail), &query).map(|s| (it, s)))
            .collect();
        shown.sort_by(|a, b| b.1.cmp(&a.1));
        at = at.min(shown.len().saturating_sub(1));

        if let Err(e) = term.draw(|f| {
            let area = f.area();
            let [top, list] = Layout::vertical([Constraint::Length(1), Constraint::Fill(1)]).areas(area);
            f.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(format!("{title} "), Style::default().fg(dim)),
                    Span::styled(query.clone(), Style::default().fg(accent)),
                    Span::styled("▏", Style::default().fg(accent)),
                ])),
                top,
            );
            let rows: Vec<Line> = shown
                .iter()
                .take(list.height as usize)
                .enumerate()
                .map(|(i, (it, _))| {
                    let on = i == at;
                    let style = if on { Style::default().fg(accent).bg(sel) } else { Style::default().fg(text) };
                    Line::from(vec![
                        Span::styled(if on { "› " } else { "  " }, style),
                        Span::styled(it.label.clone(), style),
                        Span::styled(format!("  {}", it.detail), Style::default().fg(dim)),
                    ])
                })
                .collect();
            f.render_widget(Paragraph::new(rows), list);
        }) {
            break Err(e.to_string());
        }

        match event::read() {
            Ok(Event::Key(k)) if k.kind != KeyEventKind::Release => {
                let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
                match k.code {
                    KeyCode::Esc => break Ok(None),
                    KeyCode::Char('c' | 'g') if ctrl => break Ok(None),
                    KeyCode::Enter => break Ok(shown.get(at).map(|(it, _)| it.value.clone())),
                    KeyCode::Down => at += 1,
                    KeyCode::Char('n') if ctrl => at += 1,
                    KeyCode::Up => at = at.saturating_sub(1),
                    KeyCode::Char('p') if ctrl => at = at.saturating_sub(1),
                    KeyCode::Char('u') if ctrl => { query.clear(); at = 0; }
                    KeyCode::Backspace => { query.pop(); at = 0; }
                    KeyCode::Char(ch) => { query.push(ch); at = 0; }
                    _ => {}
                }
            }
            Ok(_) => {}
            Err(e) => break Err(e.to_string()),
        }
    };

    ratatui::restore();
    out
}

// ── jump ─────────────────────────────────────────────────────────────

/// Every place there is to be, as one list.
pub fn jump(cfg: &Config) -> Result<(), String> {
    let sessions = tmux::sessions();
    let panes = tmux::panes();
    let mut items = vec![];

    for s in &sessions {
        items.push(Item {
            label: s.label.clone(),
            detail: format!("space · {}", s.path),
            // A session has no pane id; aim at its current window instead.
            value: format!("session:{}", s.name),
        });
    }
    for p in panes.iter().filter(|p| !p.sidebar) {
        let space = sessions.iter().find(|s| s.name == p.session).map_or(p.session.as_str(), |s| s.label.as_str());
        let (kind, st) = match status::kind(p) {
            Some(k) => {
                let st = status::classify(&k, &tmux::screen(&p.pane_id), false);
                (k, st.label().to_string())
            }
            None => ("shell".into(), String::new()),
        };
        let label = if p.name.is_empty() { format!("{space} · {}", p.window_name) } else { p.name.clone() };
        items.push(Item {
            label,
            detail: [kind.as_str(), st.as_str(), space].iter().filter(|x| !x.is_empty()).cloned().collect::<Vec<_>>().join(" · "),
            value: p.pane_id.clone(),
        });
    }

    let Some(target) = choose(cfg, "jump", items)? else { return Ok(()) };
    if let Some(session) = target.strip_prefix("session:") {
        tmux::run(&["switch-client", "-t", &format!("{session}:")])?;
        return Ok(());
    }
    // Pane first, then the window and session that hold it, so the jump lands
    // even when the target is in a space nobody is attached to.
    if let Some(p) = tmux::panes().into_iter().find(|p| p.pane_id == target) {
        let _ = tmux::run(&["switch-client", "-t", &format!("{}:", p.session)]);
        let _ = tmux::run(&["select-window", "-t", &p.window_id]);
        tmux::run(&["select-pane", "-t", &p.pane_id])?;
    }
    Ok(())
}

// ── grab ─────────────────────────────────────────────────────────────

/// Paths and URLs in an agent's scrollback, newest first, to the clipboard.
///
/// What extrakto and fpp are for, except it already knows which pane is the
/// agent and does not need the text selected first.
pub fn grab(cfg: &Config, name: Option<&str>) -> Result<(), String> {
    let p = match name {
        Some(n) => crate::cli::find_agent(n)?,
        None => crate::cli::resolve_main(None)?,
    };
    let text = tmux::run(&["capture-pane", "-p", "-t", &p.pane_id, "-S", "-2000"])?;

    let mut seen: Vec<String> = vec![];
    for line in text.lines().rev() {
        for tok in line.split(|c: char| c.is_whitespace() || "\"'`,;()[]{}<>".contains(c)) {
            let t = tok.trim_end_matches(['.', ':']);
            if t.len() < 4 || seen.iter().any(|x| x == t) {
                continue;
            }
            let url = t.starts_with("http://") || t.starts_with("https://");
            // A path worth grabbing has a separator and no shell metacharacters.
            let path = t.contains('/') && !t.contains('$') && !t.contains('*');
            if url || path {
                seen.push(t.to_string());
            }
        }
        if seen.len() > 200 {
            break;
        }
    }

    let items: Vec<Item> = seen
        .into_iter()
        .map(|v| Item {
            detail: if v.starts_with("http") { "url".into() } else if std::path::Path::new(&v).exists() { "file".into() } else { "path".into() },
            label: v.clone(),
            value: v,
        })
        .collect();

    let Some(hit) = choose(cfg, "grab", items)? else { return Ok(()) };
    copy(&hit)?;
    Ok(())
}

/// To the system clipboard, and to a tmux buffer as the fallback that always
/// works — over ssh there may be no clipboard at all.
fn copy(text: &str) -> Result<(), String> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let _ = tmux::run(&["set-buffer", "--", text]);
    let tool = if cfg!(target_os = "macos") { "pbcopy" } else { "xclip" };
    let args: &[&str] = if cfg!(target_os = "macos") { &[] } else { &["-selection", "clipboard"] };
    let Ok(mut ch) = Command::new(tool).args(args).stdin(Stdio::piped()).spawn() else {
        // No clipboard tool: the tmux buffer above still holds it.
        return Ok(());
    };
    if let Some(mut si) = ch.stdin.take() {
        let _ = si.write_all(text.as_bytes());
    }
    let _ = ch.wait();
    Ok(())
}
