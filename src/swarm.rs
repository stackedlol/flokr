//! Fan-out over many agents at once.
//!
//! One agent is a pane and tmux already has the verbs for it. A swarm is the
//! part tmux has no word for: pick a set of agents by where they live or what
//! they are doing, then spawn, prompt, wait on, or retire the whole set. Every
//! command here funnels through [`select`], so "which agents" is answered the
//! same way whichever verb asked.

use crate::cli;
use crate::config::Config;
use crate::status::{self, Status};
use crate::tmux::{self, Pane};
use std::time::{Duration, Instant};

/// Which agents a swarm command is about.
///
/// The fields are filters and they intersect: `--space api -a claude` is the
/// claude agents in the api space. With no filter at all the scope is the
/// current tab, which keeps a bare `flokr swarm send` local and predictable
/// rather than quietly addressing every agent on the machine.
#[derive(Default)]
pub struct Sel {
    pub all: bool,
    pub space: Option<String>,
    pub tab: Option<String>,
    pub kind: Option<String>,
    pub status: Option<Status>,
    pub name: Option<String>,
}

impl Sel {
    /// Read the selector flags off a parsed command line.
    pub fn from(a: &cli::Args) -> Result<Sel, String> {
        let status = match a.opts.get("--status") {
            Some(s) => Some(parse_status(s)?),
            None => None,
        };
        Ok(Sel {
            all: a.flags.contains("--all"),
            space: a.opts.get("--space").cloned(),
            tab: a.opts.get("--tab").cloned(),
            kind: a.opts.get("-a").cloned(),
            status,
            name: a.opts.get("--name").cloned(),
        })
    }

    /// True when the caller said nothing about scope.
    fn empty(&self) -> bool {
        !self.all
            && self.space.is_none()
            && self.tab.is_none()
            && self.kind.is_none()
            && self.status.is_none()
            && self.name.is_none()
    }
}

fn parse_status(s: &str) -> Result<Status, String> {
    match s {
        "working" => Ok(Status::Working),
        "idle" => Ok(Status::Idle),
        "blocked" => Ok(Status::Blocked),
        "done" => Ok(Status::Done),
        "serving" => Ok(Status::Serving),
        _ => Err(format!("unknown status '{s}' (working|idle|blocked|done|serving)")),
    }
}

/// The agents a selector names, in a stable order (space, tab, then pane).
///
/// Only real agents: the sidebar and the dagr view are panes too, and nothing
/// here should ever prompt or kill them.
pub fn select(sel: &Sel) -> Result<Vec<Pane>, String> {
    let (sessions, panes) = tmux::roster();
    let here = cli::resolve_main(None).ok();

    let mut out: Vec<Pane> = panes
        .into_iter()
        .filter(|p| !p.sidebar && !p.dagr && status::kind(p).is_some())
        .filter(|p| match &sel.space {
            // Match a space by the label the user sees or tmux's own name.
            Some(want) => sessions
                .iter()
                .find(|s| s.name == p.session)
                .is_some_and(|s| s.label == *want || s.name == *want),
            None => true,
        })
        .filter(|p| sel.tab.as_ref().is_none_or(|w| p.window_name == *w))
        .filter(|p| sel.kind.as_ref().is_none_or(|k| p.agent == *k))
        .filter(|p| sel.name.as_ref().is_none_or(|n| p.name.contains(n.as_str())))
        .filter(|p| match (sel.empty(), &here) {
            // Bare command: this tab only.
            (true, Some(h)) => p.window_id == h.window_id,
            _ => true,
        })
        .collect();

    if let Some(want) = sel.status {
        out.retain(|p| live_status(p) == want);
    }

    out.sort_by(|a, b| {
        (&a.session, a.window_index, &a.pane_id).cmp(&(&b.session, b.window_index, &b.pane_id))
    });

    if out.is_empty() {
        return Err("no agents matched".into());
    }
    Ok(out)
}

/// A pane's status right now, including the done flag the sidebar parks on it.
fn live_status(p: &Pane) -> Status {
    let kind = status::kind(p).unwrap_or_else(|| "shell".into());
    let st = status::classify(&kind, &tmux::screen(&p.pane_id), false);
    if p.done && !p.viewed() && st == Status::Idle { Status::Done } else { st }
}

/// A label for output, so a swarm command can say what it touched.
fn label(p: &Pane, sessions: &[tmux::Session]) -> String {
    cli::display_name(p, sessions)
}

// ── verbs ────────────────────────────────────────────────────────────

/// Prompt every selected agent with the same text.
///
/// Sent one after another rather than through tmux's synchronize-panes: agents
/// want a real keystroke stream and a moment to settle, and a failure on one
/// should not swallow the rest.
pub fn send(sel: &Sel, text: &str, quiet: bool) -> Result<(), String> {
    if text.trim().is_empty() {
        return Err("swarm send <text…>".into());
    }
    let panes = select(sel)?;
    let sessions = tmux::sessions();
    let mut sent = 0;
    for p in &panes {
        match cli::agent_send(p, text) {
            Ok(()) => {
                if !quiet { println!("→ {}", label(p, &sessions)); }
                sent += 1;
            }
            Err(e) => eprintln!("! {}: {e}", label(p, &sessions)),
        }
    }
    if sent == 0 {
        return Err("nothing sent".into());
    }
    Ok(())
}

/// Build `n` agents, then even out the panes so a squad stays readable.
pub fn spawn(cfg: &Config, n: u32, kind: Option<&str>, name: Option<&str>, tab_each: bool, quiet: bool) -> Result<(), String> {
    if n == 0 {
        return Err("swarm spawn -n <count>".into());
    }
    let here = cli::resolve_main(None)?;
    let mut made = vec![];
    for i in 1..=n {
        // Names stay predictable: worker1, worker2 … so `--name worker` picks
        // the squad back up later.
        let this = name.map(|b| format!("{b}{i}"));
        match cli::agent_new(cfg, this.as_deref(), kind, Some(&here.pane_id), None, tab_each) {
            Ok(id) => made.push(id),
            Err(e) => {
                eprintln!("! agent {i}: {e}");
                break;
            }
        }
    }
    if made.is_empty() {
        return Err("nothing spawned".into());
    }
    if !tab_each {
        even_out(&here.window_id);
    }
    if !quiet {
        for id in &made {
            println!("{id}");
        }
    }
    Ok(())
}

/// Even out a squad's panes without touching the sidebar.
///
/// A plain `tiled` layout counts the sidebar as one more tile and squeezes it
/// into a corner of the grid. `main-vertical` keeps the window's first pane,
/// which is the sidebar, as a full-height column at the width it already has
/// (open or collapsed), and stacks every other pane evenly beside it. A window
/// whose first pane is not a sidebar is left as it is.
fn even_out(window: &str) {
    let panes = tmux::run(&["list-panes", "-t", window, "-F", "#{pane_width}\t#{@flokr_sidebar}"]).unwrap_or_default();
    let Some((width, sidebar)) = panes.lines().next().and_then(|l| l.split_once('\t')) else { return };
    if sidebar != "1" {
        return;
    }
    let _ = tmux::run(&["set-window-option", "-t", window, "main-pane-width", width]);
    let _ = tmux::run(&["select-layout", "-t", window, "main-vertical"]);
}

/// Block until no selected agent is working. The barrier a fan-out needs
/// before it can fan back in.
pub fn wait(sel: &Sel, timeout: u64, quiet: bool) -> Result<(), String> {
    let start = Instant::now();
    let sessions = tmux::sessions();
    loop {
        // Re-select each pass: agents finish, and panes can go away entirely.
        let panes = match select(sel) {
            Ok(p) => p,
            // Everything we were waiting on is gone, which is a finished wait.
            Err(_) => return Ok(()),
        };
        let busy: Vec<&Pane> = panes.iter().filter(|p| live_status(p) == Status::Working).collect();
        if busy.is_empty() {
            if !quiet {
                for p in &panes {
                    println!("{}\t{}", label(p, &sessions), live_status(p).label());
                }
            }
            return Ok(());
        }
        if start.elapsed() > Duration::from_secs(timeout) {
            let names: Vec<String> = busy.iter().map(|p| label(p, &sessions)).collect();
            return Err(format!("timeout, still working: {}", names.join(", ")));
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

/// Retire a set of agents.
///
/// Refuses a bare `swarm kill`: every other verb is harmless if the selector
/// was wider than intended, and this one is not.
pub fn kill(sel: &Sel, quiet: bool) -> Result<(), String> {
    if sel.empty() {
        return Err("swarm kill needs a selector (--all, --space, --tab, -a, --status, --name)".into());
    }
    let panes = select(sel)?;
    let sessions = tmux::sessions();
    for p in &panes {
        match tmux::run(&["kill-pane", "-t", &p.pane_id]) {
            Ok(_) => if !quiet { println!("✕ {}", label(p, &sessions)) },
            Err(e) => eprintln!("! {}: {e}", label(p, &sessions)),
        }
    }
    Ok(())
}

/// Show what a selector resolves to, so you can check aim before firing.
pub fn list(sel: &Sel) -> Result<(), String> {
    let panes = select(sel)?;
    let sessions = tmux::sessions();
    for p in &panes {
        let space = sessions.iter().find(|s| s.name == p.session).map_or(p.session.as_str(), |s| s.label.as_str());
        println!(
            "{}\t{}\t{}\t{}\t{}\t{}",
            label(p, &sessions),
            if p.agent.is_empty() { "shell" } else { &p.agent },
            live_status(p).label(),
            space,
            p.window_name,
            p.pane_id
        );
    }
    Ok(())
}
