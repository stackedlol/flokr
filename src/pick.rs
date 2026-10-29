//! A filter-as-you-type list, and the three things flokr points it at.
//!
//! The sidebar is for watching; this is for going. Once a swarm is more than a
//! screenful, "which pane was the one blocked on the migration" is faster typed
//! than hunted, so `jump` filters every space, tab and agent at once and
//! switches to the hit. `spaces` points it at the spaces you have and the
//! projects you don't, so opening one and creating one are the same gesture.
//! `grab` points it at a single agent's scrollback, to lift a path or a URL
//! back out of it.
//!
//! Drawn with the ratatui already linked for the sidebar, inside a tmux popup,
//! so there is no fzf dependency to install and it matches flokr's palette.

use crate::config::{self, Config};
use crate::status;
use crate::tmux;
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use ratatui::prelude::*;
use ratatui::widgets::Paragraph;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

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

/// What the delete key does to a row, for a list whose rows can be closed.
///
/// `what` names the row it would close, or `None` for a row that is not
/// the kind this list closes — a project in the space picker is a directory,
/// and there is nothing to delete. `run` does it.
pub struct Delete<'a> {
    pub what: &'a dyn Fn(&Item) -> Option<String>,
    pub run: &'a dyn Fn(&Item) -> Result<(), String>,
}

/// How long the first press of the delete key waits for the second, the
/// same three seconds the sidebar gives `x` on a space.
const ARM: Duration = Duration::from_secs(3);

/// Show `items`, let the user filter and choose one. `None` if they escaped.
pub fn choose(cfg: &Config, title: &str, items: Vec<Item>) -> Result<Option<String>, String> {
    if items.is_empty() {
        return Err("nothing to pick".into());
    }
    pick(cfg, title, items, None, None)
}

/// `choose`, plus a row built out of whatever is typed.
///
/// `live` turns the query itself into an item the list never held — a
/// directory that is not a project yet is still a space worth opening. It is
/// what stops the picker being a dead end when nothing matches, so an empty
/// list is allowed here where above it is an error.
pub fn choose_or_type(
    cfg: &Config,
    title: &str,
    items: Vec<Item>,
    live: &dyn Fn(&str) -> Option<Item>,
    del: Option<&Delete>,
) -> Result<Option<String>, String> {
    pick(cfg, title, items, Some(live), del)
}

fn pick(
    cfg: &Config,
    title: &str,
    mut items: Vec<Item>,
    live: Option<&dyn Fn(&str) -> Option<Item>>,
    del: Option<&Delete>,
) -> Result<Option<String>, String> {
    let c = |h: &str| config::color(h);
    let (dim, accent) = (c(&cfg.theme.dim), c(&cfg.theme.accent));
    // The same ground `_ask` paints, because this is that bar with a list on
    // top: `bar` is colour 0, the darkest slot in the terminal's own theme,
    // and `bar_text` its foreground — the cream that sits on that near-black
    // everywhere else. Every span carries it, so no row shows the pane behind.
    let text = c(&cfg.theme.bar_text);
    let ground = Style::default().bg(c(cfg.theme.bar_bg())).fg(text);

    let mut term = ratatui::init();
    let mut query = String::new();
    let mut at = 0usize;
    // The row the delete key was pressed on once, and when. A second press on
    // the same row inside `ARM` closes it; anything else lets it lapse.
    let mut armed: Option<(String, Instant)> = None;
    // What the last delete said, in place of the hint until the next key.
    let mut note: Option<String> = None;

    let out = loop {
        // Rank on every keystroke: the lists here are tens of rows, not millions.
        let typed = live.and_then(|f| f(query.trim()));
        let mut shown: Vec<(&Item, i32)> = items
            .iter()
            .filter_map(|it| score(&format!("{} {}", it.label, it.detail), &query).map(|s| (it, s)))
            .collect();
        shown.sort_by(|a, b| b.1.cmp(&a.1));
        // The typed row leads: when there is one at all, the user is spelling
        // out something the list does not hold, and that is what enter means.
        if let Some(t) = &typed {
            shown.insert(0, (t, 0));
        }
        at = at.min(shown.len().saturating_sub(1));

        if let Err(e) = term.draw(|f| {
            let area = f.area();
            // Paint every cell first: a popup opens over a pane, and any cell
            // left untouched shows that pane through the bar.
            f.render_widget(Paragraph::new("").style(ground), area);
            // A command bar, not a box in the middle of the screen: the list
            // stacks above the line you are typing on, the way a `:` prompt
            // and its completions do, and the whole thing sits along the
            // bottom edge where the shell's own cursor already was.
            let [list, line, foot] = Layout::vertical([
                Constraint::Fill(1),
                Constraint::Length(1),
                Constraint::Length(1),
            ])
            .areas(area);

            // The list hangs off the prompt rather than off the top of the
            // popup, so a short list sits right above what you are typing
            // instead of floating a screen away from it.
            let h = list.height as usize;
            let first = at.saturating_sub(h.saturating_sub(1));
            let vis: Vec<&(&Item, i32)> = shown.iter().skip(first).take(h).collect();
            let mut rows: Vec<Line> = vec![Line::raw(""); h.saturating_sub(vis.len())];
            rows.extend(vis.iter().enumerate().map(|(i, (it, _))| {
                let on = i + first == at;
                // Reverse, not a filled colour: the highlight has to read
                // against a palette flokr never sees.
                let style = if on {
                    ground.fg(accent).add_modifier(Modifier::REVERSED)
                } else {
                    ground
                };
                Line::from(vec![
                    Span::styled(if on { "  › " } else { "    " }, style),
                    Span::styled(it.label.clone(), style),
                    Span::styled(format!("  {}", it.detail), ground.fg(dim)),
                ])
            }));
            f.render_widget(Paragraph::new(rows).style(ground), list);

            // A shell's own prompt shape, so typing here feels like typing
            // anywhere else in the terminal.
            f.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled("  ❯ ", ground.add_modifier(Modifier::BOLD)),
                    Span::styled(query.clone(), ground.fg(accent)),
                    Span::styled("█", ground.fg(dim)),
                ]))
                .style(ground),
                line,
            );
            let hint = match &note {
                Some(n) => format!("  {n}"),
                None => format!(
                    "  {title}  ·  {} of {}    enter  open{}    esc  cancel",
                    (at + 1).min(shown.len().max(1)),
                    shown.len(),
                    if del.is_some() { "    ^x  close" } else { "" },
                ),
            };
            let tone = if note.is_some() { accent } else { dim };
            f.render_widget(
                Paragraph::new(Line::from(Span::styled(hint, ground.fg(tone)))).style(ground),
                foot,
            );
        }) {
            break Err(e.to_string());
        }

        match event::read() {
            Ok(Event::Key(k)) if k.kind != KeyEventKind::Release => {
                let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
                note = None;
                let delete = matches!(k.code, KeyCode::Delete) || (ctrl && k.code == KeyCode::Char('x'));
                if !delete {
                    armed = None;
                }
                match k.code {
                    _ if delete => {
                        let Some(d) = del else { continue };
                        let Some(it) = shown.get(at).map(|(it, _)| *it) else { continue };
                        let Some(what) = (d.what)(it) else {
                            note = Some(format!("{} is not open, nothing to close", it.label));
                            continue;
                        };
                        let value = it.value.clone();
                        let again = matches!(&armed, Some((v, t)) if *v == value && t.elapsed() < ARM);
                        if !again {
                            armed = Some((value, Instant::now()));
                            note = Some(format!("^x again closes {what}"));
                            continue;
                        }
                        armed = None;
                        note = Some(match (d.run)(it) {
                            Ok(()) => format!("closed {what}"),
                            Err(e) => format!("error: {e}"),
                        });
                        items.retain(|x| x.value != value);
                    }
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

/// How many rows the picker for `what` will open with, so the bar that holds it
/// can be as tall as its list and no taller.
///
/// Counted, not built: `jump` reads a screen per pane to label it and `grab`
/// walks two thousand lines of scrollback, and the bar only needs the number.
/// `spaces` is the one that repeats work — a walk of the project roots — and it
/// is a few hundred stats against a bar that is otherwise permanently hand-sized
/// whatever it holds.
pub fn rows(cfg: &Config, what: &str) -> usize {
    match what {
        "space" => {
            let sessions = tmux::sessions();
            let open: Vec<String> =
                sessions.iter().map(|s| s.path.clone()).filter(|p| !p.is_empty()).collect();
            // Plus the row for whatever gets typed, which is always available
            // here and is the whole point of the bar when the list is short.
            sessions.len() + projects(cfg, &open).len() + 1
        }
        "jump" => tmux::sessions().len() + tmux::panes().iter().filter(|p| !p.sidebar).count(),
        // Every space but the one the tab is already in.
        "move" => tmux::sessions().len().saturating_sub(1),
        // Scrollback tokens: there are always more than the bar can show.
        _ => MAX_ROWS,
    }
}

/// The most list a bottom bar will show before it starts scrolling. Eight rows
/// and a prompt and a hint is a bar; much more is a window with a bar in it.
pub const MAX_ROWS: usize = 8;

// ── spaces ───────────────────────────────────────────────────────────

/// What marks a directory as a project without opening it. `.git` covers
/// nearly all of them; the rest are for the checkouts that are not repos.
const MARKERS: [&str; 6] = [".git", "Cargo.toml", "package.json", "go.mod", "pyproject.toml", "Makefile"];

/// `$HOME` back to a `~`: a column of `/Users/someone/` says nothing.
pub fn tilde(p: &str) -> String {
    let home = config::home().to_string_lossy().into_owned();
    match p.strip_prefix(&home) {
        Some(rest) => format!("~{rest}"),
        None => p.to_string(),
    }
}

fn is_project(p: &Path) -> bool {
    MARKERS.iter().any(|m| p.join(m).exists())
}

/// Where to look for projects: one level up from every directory flokr already
/// knows. A project sits beside its siblings far more often than not, so the
/// spaces already open — and the ones in config — are the best map there is of
/// where the rest of them live, and flokr never has to be told a root.
fn roots(cfg: &Config, open: &[String]) -> Vec<PathBuf> {
    let mut seeds: Vec<PathBuf> =
        cfg.spaces.iter().map(|s| PathBuf::from(config::expand_tilde(&s.path))).collect();
    seeds.extend(open.iter().map(PathBuf::from));
    if let Ok(cwd) = std::env::current_dir() {
        seeds.push(cwd);
    }
    let mut out: Vec<PathBuf> = vec![];
    for s in seeds {
        if let Some(up) = s.parent().map(Path::to_path_buf) {
            if up.is_dir() && !out.contains(&up) {
                out.push(up);
            }
        }
    }
    // The usual homes for code, for a first run with nothing open to learn from.
    for name in ["src", "code", "dev", "projects", "Projects", "work", "Developer", "repos"] {
        let p = config::home().join(name);
        if p.is_dir() && !out.contains(&p) {
            out.push(p);
        }
    }
    out.truncate(8);
    out
}

fn push_project(dir: &Path, found: &mut Vec<(SystemTime, String, String)>, seen: &mut Vec<String>) {
    let Ok(real) = std::fs::canonicalize(dir) else { return };
    let path = real.to_string_lossy().into_owned();
    if seen.contains(&path) {
        return;
    }
    seen.push(path.clone());
    let at = std::fs::metadata(&real).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
    found.push((at, crate::cli::basename(&path), path));
}

/// Every project that is not already a space, most recently touched first.
fn projects(cfg: &Config, open: &[String]) -> Vec<(String, String)> {
    let mut found: Vec<(SystemTime, String, String)> = vec![];
    // An open space is a row of its own above; it is not somewhere to create.
    let mut seen: Vec<String> = open.to_vec();
    // Config spaces are projects because they were named as such, marker or not.
    for s in &cfg.spaces {
        let p = PathBuf::from(config::expand_tilde(&s.path));
        if p.is_dir() {
            push_project(&p, &mut found, &mut seen);
        }
    }
    for root in roots(cfg, open) {
        let Ok(rd) = std::fs::read_dir(&root) else { continue };
        for e in rd.flatten().take(400) {
            let p = e.path();
            if e.file_name().to_string_lossy().starts_with('.') || !p.is_dir() || !is_project(&p) {
                continue;
            }
            push_project(&p, &mut found, &mut seen);
        }
    }
    // Newest first: the project you were last in is the one you most likely
    // want a space on, and a date is the only ordering a list like this has.
    found.sort_by(|a, b| b.0.cmp(&a.0));
    found.truncate(120);
    found.into_iter().map(|(_, label, path)| (label, path)).collect()
}

/// Open a space — making it first if it does not exist yet.
///
/// Closing one is a key on a row. Opening one was a name and an absolute path
/// typed blind into a three-row bar, which is a different act with a different
/// shape, and that asymmetry is what made spaces feel heavy at the one moment
/// they should not. So there is one gesture: every space there is over every
/// project there could be, filtered as you type, and enter goes there. Whether
/// the space existed already is flokr's problem, not a decision to make before
/// pressing anything.
pub fn spaces(cfg: &Config) -> Result<(), String> {
    let sessions = tmux::sessions();
    let open: Vec<String> =
        sessions.iter().map(|s| s.path.clone()).filter(|p| !p.is_empty()).collect();

    let mut items: Vec<Item> = sessions
        .iter()
        .map(|s| {
            let branch = status::git_branch(&s.path).unwrap_or_default();
            let detail = ["open", &branch, &tilde(&s.path)]
                .iter()
                .filter(|x| !x.is_empty())
                .map(|x| x.to_string())
                .collect::<Vec<_>>()
                .join(" · ");
            Item { label: s.label.clone(), detail, value: format!("go:{}", s.name) }
        })
        .collect();
    for (label, path) in projects(cfg, &open) {
        items.push(Item { label, detail: tilde(&path), value: format!("new:{path}") });
    }

    // Whatever you typed, as a space. Two shapes, because there are two things
    // a person types into this bar and only one of them used to be answered:
    //
    // a path — a directory nobody listed is still a space, taken whole so one
    // with a space in the name survives, which the old two-word prompt did not;
    //
    // a name — a space called that, on the directory this bar was opened from,
    // which is what `S` has always meant and what this picker silently ignored.
    // Typing a name that matched no project left the list empty and enter doing
    // nothing at all, so the one gesture for making a space could not make one.
    // The row says which directory it will use, so it is offered rather than
    // assumed.
    let here = std::env::current_dir().ok().map(|p| p.to_string_lossy().into_owned());
    let taken: Vec<String> = sessions.iter().map(|s| s.label.to_lowercase()).collect();
    let live = |q: &str| -> Option<Item> {
        if q.is_empty() {
            return None;
        }
        if q.starts_with('/') || q.starts_with('~') || q.starts_with('.') {
            let real = std::fs::canonicalize(config::expand_tilde(q)).ok()?;
            if !real.is_dir() {
                return None;
            }
            let path = real.to_string_lossy().into_owned();
            return Some(Item {
                label: crate::cli::basename(&path),
                detail: format!("new · {}", tilde(&path)),
                value: format!("new:{path}"),
            });
        }
        // A space by that name already exists — its own row is in the list, and
        // a second one offering to make it again would be a lie.
        if taken.contains(&q.to_lowercase()) {
            return None;
        }
        let here = here.clone()?;
        Some(Item {
            label: q.to_string(),
            detail: format!("new · {}", tilde(&here)),
            value: format!("name:{q}\t{here}"),
        })
    };

    // Closing is the other half of the list: the spaces it opens are the
    // spaces worth tidying, and here they are all in one column at once
    // instead of one a row down the sidebar. A project row is a directory
    // with no space on it, so there is nothing there to close.
    let what = |it: &Item| it.value.strip_prefix("go:").map(|_| format!("space {}", it.label));
    let run = |it: &Item| -> Result<(), String> {
        let name = it.value.strip_prefix("go:").ok_or("not a space")?;
        // Closing the space this bar was opened over would take the client with
        // it — tmux detaches a client whose session dies — so move it onto
        // another space first, the way closing a tab lands you on the next one.
        let mine = tmux::run(&["display-message", "-p", "#{client_session}"]).unwrap_or_default();
        if mine.trim() == name {
            if let Some(next) = tmux::sessions().into_iter().find(|s| s.name != name) {
                let _ = tmux::run(&["switch-client", "-t", &format!("{}:", next.name)]);
            }
        }
        tmux::run(&["kill-session", "-t", &format!("{name}:")]).map(|_| ())
    };
    let del = Delete { what: &what, run: &run };

    let Some(hit) = choose_or_type(cfg, "space", items, &live, Some(&del))? else { return Ok(()) };
    let (what, arg) = hit.split_once(':').ok_or("bad pick")?;
    let name = match what {
        // One directory is one space: a path typed out by hand may already have
        // one under another name, and that is where it should go rather than a
        // second space stacked on the same tree.
        "new" => match tmux::sessions().into_iter().find(|s| s.path == arg) {
            Some(s) => s.name,
            None => crate::cli::space_new(cfg, &crate::cli::basename(arg), Some(arg))?,
        },
        // A name and the directory the bar was opened from, the pair the row
        // showed. Named spaces stack on one tree happily — that is what a name
        // is for — so this one does not fold into an existing space the way a
        // bare path does.
        "name" => {
            let (label, path) = arg.split_once('\t').ok_or("bad pick")?;
            crate::cli::space_new(cfg, label, Some(path))?
        }
        _ => arg.to_string(),
    };
    // A space you cannot see is the same as one that was never made.
    tmux::run(&["switch-client", "-t", &format!("{name}:")])?;
    Ok(())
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

// ── move ─────────────────────────────────────────────────────────────

/// Pick the space the tab `tab`, now in the space `from`, moves to. Every
/// other space, laid out as the space picker lays them out; `None` if escaped.
pub fn move_to(cfg: &Config, from: &str, tab: &str) -> Result<Option<String>, String> {
    let items: Vec<Item> = tmux::sessions()
        .into_iter()
        .filter(|s| s.name != from)
        .map(|s| {
            let tabs = format!("{} tab{}", s.windows, if s.windows == 1 { "" } else { "s" });
            let branch = status::git_branch(&s.path).unwrap_or_default();
            let detail = [tabs, branch, tilde(&s.path)]
                .into_iter()
                .filter(|x| !x.is_empty())
                .collect::<Vec<_>>()
                .join(" · ");
            Item { label: s.label, detail, value: s.name }
        })
        .collect();
    if items.is_empty() {
        return Err("no other space to move this tab to".into());
    }
    choose(cfg, &format!("move {tab} to"), items)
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
    // Linux has no one clipboard: Wayland's `wl-copy` first when a Wayland
    // session is up (xclip there reaches only XWayland apps), then X11's two.
    let tools: &[(&str, &[&str])] = if cfg!(target_os = "macos") {
        &[("pbcopy", &[])]
    } else {
        &[("wl-copy", &[]), ("xclip", &["-selection", "clipboard"]), ("xsel", &["--clipboard", "--input"])]
    };
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
    let spawned = tools
        .iter()
        .filter(|(tool, _)| wayland || *tool != "wl-copy")
        .find_map(|(tool, args)| Command::new(tool).args(*args).stdin(Stdio::piped()).spawn().ok());
    let Some(mut ch) = spawned else {
        // No clipboard tool: the tmux buffer above still holds it.
        return Ok(());
    };
    if let Some(mut si) = ch.stdin.take() {
        let _ = si.write_all(text.as_bytes());
    }
    let _ = ch.wait();
    Ok(())
}
