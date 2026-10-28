//! Save the shape of a swarm, and build it back.
//!
//! tmux-resurrect persists panes and their commands. That is the wrong unit
//! here: what matters is not "a pane running `claude`" but which agents existed,
//! what kind each was, and which project each was pointed at. A snapshot is
//! that roster — spaces, the tabs inside them, and the agents inside those —
//! so a machine restart costs a `flokr restore` rather than an afternoon.
//!
//! Restore is idempotent: anything already present by name is left alone, so
//! running it twice does not double a swarm, and running it against a partly
//! built session fills in only the gaps.

use crate::cli;
use crate::config::{self, Config};
use crate::status;
use crate::tmux;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Serialize, Deserialize, Default)]
pub struct Snap {
    pub version: u32,
    /// Unix seconds, so `flokr snapshot ls` can say how stale a file is.
    pub saved: u64,
    pub spaces: Vec<SpaceSnap>,
}

#[derive(Serialize, Deserialize)]
pub struct SpaceSnap {
    pub label: String,
    pub path: String,
    pub tabs: Vec<TabSnap>,
}

#[derive(Serialize, Deserialize)]
pub struct TabSnap {
    pub name: String,
    pub path: String,
    pub agents: Vec<AgentSnap>,
}

#[derive(Serialize, Deserialize)]
pub struct AgentSnap {
    pub name: String,
    pub kind: String,
    pub path: String,
}

const VERSION: u32 = 1;

fn dir() -> PathBuf {
    config::dir().join("snapshots")
}

/// Where a named snapshot lives. `auto` is the one the sidebar keeps current.
pub fn path(name: &str) -> PathBuf {
    dir().join(format!("{name}.json"))
}

// ── save ─────────────────────────────────────────────────────────────

/// Read the running server into a snapshot.
pub fn capture() -> Snap {
    let (sessions, panes) = tmux::roster();
    let mut spaces = vec![];

    for s in &sessions {
        let mut tabs: Vec<TabSnap> = vec![];
        // Windows in the order tmux holds them, each seen once.
        let mut seen: Vec<String> = vec![];
        for p in panes.iter().filter(|p| p.session == s.name && !p.sidebar) {
            if seen.contains(&p.window_id) {
                continue;
            }
            seen.push(p.window_id.clone());
            let agents: Vec<AgentSnap> = panes
                .iter()
                .filter(|x| x.window_id == p.window_id && !x.sidebar && !x.dagr)
                .filter(|x| status::kind(x).is_some())
                .map(|x| AgentSnap {
                    name: x.name.clone(),
                    kind: if x.agent.is_empty() { String::new() } else { x.agent.clone() },
                    path: x.path.clone(),
                })
                .collect();
            tabs.push(TabSnap { name: p.window_name.clone(), path: p.path.clone(), agents });
        }
        spaces.push(SpaceSnap { label: s.label.clone(), path: s.path.clone(), tabs });
    }

    Snap {
        version: VERSION,
        saved: SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0),
        spaces,
    }
}

/// Write a snapshot to disk under `name`.
pub fn save(name: &str) -> Result<PathBuf, String> {
    let snap = capture();
    write(name, &snap)?;
    Ok(path(name))
}

fn write(name: &str, snap: &Snap) -> Result<(), String> {
    std::fs::create_dir_all(dir()).map_err(|e| format!("{}: {e}", dir().display()))?;
    let body = serde_json::to_string_pretty(snap).map_err(|e| e.to_string())?;
    let p = path(name);
    // Write beside, then rename: a crash mid-write must not leave a half file
    // where the only copy of a swarm's shape used to be.
    let tmp = p.with_extension("json.tmp");
    std::fs::write(&tmp, body).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &p).map_err(|e| format!("{}: {e}", p.display()))
}

/// The continuum half: keep `auto` current, but only when something changed.
///
/// Called from the sidebar's tick, so it must stay cheap and never fail loudly.
pub fn autosave() {
    let snap = capture();
    // An empty server is not worth recording over a good snapshot: it usually
    // means the last space just closed, and that is exactly when the old file
    // is most valuable.
    if snap.spaces.is_empty() {
        return;
    }
    if let Ok(old) = load("auto") {
        if same(&old, &snap) {
            return;
        }
    }
    let _ = write("auto", &snap);
}

/// Shape-only comparison: timestamps always differ, the roster usually does not.
fn same(a: &Snap, b: &Snap) -> bool {
    let key = |s: &Snap| -> Vec<String> {
        s.spaces
            .iter()
            .flat_map(|sp| {
                sp.tabs.iter().map(move |t| {
                    let names: Vec<&str> = t.agents.iter().map(|x| x.name.as_str()).collect();
                    format!("{}/{}/{}", sp.label, t.name, names.join(","))
                })
            })
            .collect()
    };
    key(a) == key(b)
}

// ── restore ──────────────────────────────────────────────────────────

pub fn load(name: &str) -> Result<Snap, String> {
    let p = path(name);
    let body = std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
    let snap: Snap = serde_json::from_str(&body).map_err(|e| format!("{}: {e}", p.display()))?;
    if snap.version != VERSION {
        return Err(format!("{}: snapshot version {} (expected {VERSION})", p.display(), snap.version));
    }
    Ok(snap)
}

/// Rebuild everything in a snapshot that is not already running.
pub fn restore(cfg: &Config, name: &str, quiet: bool) -> Result<(), String> {
    let snap = load(name)?;
    let mut built = 0;

    for sp in &snap.spaces {
        let session = cli::space_new(cfg, &sp.label, Some(sp.path.as_str()).filter(|p| !p.is_empty()))?;

        for tab in &sp.tabs {
            // A pane in this space, to aim tab_new and agent_new at.
            let anchor = || {
                tmux::panes().into_iter().find(|p| p.session == session && !p.sidebar).map(|p| p.pane_id)
            };
            let existing = tmux::panes()
                .into_iter()
                .find(|p| p.session == session && p.window_name == tab.name && !p.sidebar);

            let window_pane = match existing {
                Some(p) => p.pane_id,
                None => {
                    let Some(at) = anchor() else { continue };
                    let wid = cli::tab_new(cfg, Some(&at), Some(&tab.name), Some(&tab.path))?;
                    built += 1;
                    match tmux::panes().into_iter().find(|p| p.window_id == wid && !p.sidebar) {
                        Some(p) => p.pane_id,
                        None => continue,
                    }
                }
            };

            for ag in &tab.agents {
                // Named agents are unique across the server, so a name that is
                // already live means this one is restored.
                if !ag.name.is_empty() && tmux::panes().iter().any(|p| p.name == ag.name) {
                    continue;
                }
                let kind = (!ag.kind.is_empty()).then_some(ag.kind.as_str());
                let name = (!ag.name.is_empty()).then_some(ag.name.as_str());
                match cli::agent_new(cfg, name, kind, Some(&window_pane), Some(&ag.path), false) {
                    Ok(_) => built += 1,
                    Err(e) => eprintln!("! {}: {e}", if ag.name.is_empty() { &ag.kind } else { &ag.name }),
                }
            }
        }
    }

    if !quiet {
        println!("restored {built} from {}", path(name).display());
    }
    Ok(())
}

/// What snapshots exist, newest first.
pub fn list() -> Result<(), String> {
    let d = dir();
    let Ok(entries) = std::fs::read_dir(&d) else {
        println!("no snapshots yet ({})", d.display());
        return Ok(());
    };
    let mut rows: Vec<(u64, String, usize, usize)> = vec![];
    for e in entries.flatten() {
        let p = e.path();
        if p.extension().is_none_or(|x| x != "json") {
            continue;
        }
        let name = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        if let Ok(s) = load(&name) {
            let tabs = s.spaces.iter().map(|x| x.tabs.len()).sum();
            let agents = s.spaces.iter().flat_map(|x| &x.tabs).map(|t| t.agents.len()).sum();
            rows.push((s.saved, name, tabs, agents));
        }
    }
    rows.sort_by(|a, b| b.0.cmp(&a.0));
    for (saved, name, tabs, agents) in rows {
        println!("{name}\t{tabs} tabs\t{agents} agents\t{}", ago(saved));
    }
    Ok(())
}

/// "3m ago" — enough to tell a fresh snapshot from last week's.
fn ago(then: u64) -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let d = now.saturating_sub(then);
    match d {
        0..=90 => "just now".into(),
        91..=5400 => format!("{}m ago", d / 60),
        5401..=172_800 => format!("{}h ago", d / 3600),
        _ => format!("{}d ago", d / 86_400),
    }
}
