//! dagr, ported from herdr-dagr: your agent swarm as a live DAG, in a pane.
//!
//! The producer (an orchestrator, or an agent taught the shape) owns a
//! `run.json`; dagr only draws it. It never writes run state, never infers
//! structure, and never upgrades a claim: if a fact is not in the document, it
//! is not on screen. That is the whole contract, and the reason a completion
//! carries an evidence tier rather than being folded into "done".
//!
//! One line per attempt, drawn like `git log --graph`, over a fixed inspector
//! that follows the cursor without moving the graph.

use crate::config::{self, Config};
use crate::tmux;
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind};
use ratatui::prelude::*;
use ratatui::widgets::Paragraph;
use serde::Deserialize;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

// ── the contract ─────────────────────────────────────────────────────

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub struct Doc {
    pub run: Run,
    pub generated_at: String,
    pub projects: Vec<Project>,
    pub tasks: Vec<Task>,
    pub events: Vec<Ev>,
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub struct Run {
    pub id: String,
    pub title: String,
    pub started_at: String,
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub struct Project {
    pub id: String,
    pub title: String,
    pub parent: String,
    pub owner: String,
    pub note: String,
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub struct Task {
    pub id: String,
    pub title: String,
    pub kind: String,
    pub owner: String,
    pub project: String,
    pub state: String,
    pub deps: Vec<String>,
    /// Gates: the fan-in set. Defaults to `deps`.
    pub inputs: Vec<String>,
    pub unblock: String,
    pub note: String,
    pub criteria: String,
    pub policy: Option<Policy>,
    pub attempts: Vec<Attempt>,
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub struct Attempt {
    pub id: String,
    pub n: u32,
    pub cause: Option<Cause>,
    pub actor: String,
    pub model: String,
    pub locator: Option<Locator>,
    pub state: String,
    pub started_at: String,
    pub ended_at: String,
    pub outcome: Option<Outcome>,
    pub progress: Option<Progress>,
    pub liveness: Option<Liveness>,
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub struct Cause {
    #[serde(rename = "type")]
    pub kind: String,
    pub by: String,
    #[serde(rename = "ref")]
    pub reference: String,
    pub reason: String,
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub struct Locator {
    pub pane: String,
    pub agent: String,
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub struct Outcome {
    pub result: String,
    pub evidence: String,
    pub receipt: String,
    pub reason: String,
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub struct Progress {
    pub done: u32,
    pub total: u32,
    pub note: String,
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub struct Liveness {
    pub prompt_acknowledged: Option<bool>,
    pub last_output_at: String,
    pub queued_input: Option<u32>,
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub struct Policy {
    pub rounds_max: Option<u32>,
    pub futures: Vec<Future>,
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub struct Future {
    pub on: String,
    pub streak: Option<u32>,
    #[serde(rename = "ref")]
    pub reference: String,
    pub node: Option<FutureNode>,
    pub after: String,
    pub source: String,
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub struct FutureNode {
    pub id: String,
    pub title: String,
    pub actor: String,
    pub model: String,
    pub attribution: String,
    pub loop_back: bool,
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub struct Ev {
    pub at: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub task: String,
    pub attempt: String,
    pub actor: String,
    pub verb: String,
    pub by: String,
    pub detail: String,
}

/// The contract's own admission bound: a document larger than this is not a
/// run file, it is an accident.
const MAX_BYTES: u64 = 16 * 1024 * 1024;

pub fn load(path: &Path) -> Result<Doc, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if meta.len() > MAX_BYTES {
        return Err(format!("{}: over 16 MiB", path.display()));
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

// ── glyphs and state vocabulary ──────────────────────────────────────

/// The working mark is flokr's own orbiting square node, so an agent working
/// in dagr and the same agent working in the sidebar read as the same thing.
fn state_glyph(state: &str, ms: Option<u128>) -> String {
    match state {
        "done" => "●".into(),
        "working" => match ms {
            Some(ms) => crate::icons::orbit_frame(ms).into(),
            None => crate::icons::ORBIT[0].into(),
        },
        "blocked" => "■".into(),
        "review" => "◈".into(),
        "queued" | "waiting" | "ready" | "unassigned" => "○".into(),
        "failed" | "rejected" => "✗".into(),
        "canceled" => "×".into(),
        "settled_unverified" => "◌".into(),
        "lost" => "?".into(),
        "needs_answer" => "◈".into(),
        _ => "·".into(),
    }
}

/// Evidence tier → (glyph, palette slot). The "how do we know" primitive: a
/// claim is never silently promoted to a verified fact.
fn evidence(tier: &str) -> (&'static str, Slot) {
    match tier {
        "verified" => ("◆", Slot::Done),
        "reported" => ("◇", Slot::Reported),
        "heuristic" => ("≈", Slot::Heuristic),
        _ => ("!", Slot::Blocked), // asserted, or absent, which reads the same
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Slot {
    Done,
    Working,
    Blocked,
    Review,
    Queued,
    Failed,
    Rejected,
    Muted,
    Text,
    Edge,
    Accent,
    Ghost,
    Reported,
    Heuristic,
}

struct Palette {
    panel: Option<Color>,
    done: Color,
    working: Color,
    blocked: Color,
    review: Color,
    queued: Color,
    failed: Color,
    rejected: Color,
    muted: Color,
    text: Color,
    edge: Color,
    accent: Color,
    ghost: Color,
    reported: Color,
    heuristic: Color,
    sel: Color,
}

impl Palette {
    fn new(t: &config::Theme) -> Palette {
        let c = |h: &str| { let (r, g, b) = config::rgb(h); Color::Rgb(r, g, b) };
        Palette {
            panel: (!t.panel.is_empty()).then(|| c(&t.panel)),
            done: c(&t.done),
            working: c(&t.working),
            blocked: c(&t.blocked),
            review: c(&t.idle),
            queued: c(&t.dim),
            failed: c(&t.blocked),
            rejected: c(&t.working),
            muted: c(&t.dim),
            text: c(&t.text),
            edge: c(&t.faint),
            accent: c(&t.accent),
            ghost: c(&t.dim),
            reported: c(&t.border_active),
            heuristic: c(&t.working),
            sel: c(&t.sel),
        }
    }

    fn base(&self) -> Style {
        match self.panel {
            Some(c) => Style::default().bg(c),
            None => Style::default(),
        }
    }

    fn get(&self, s: Slot) -> Color {
        match s {
            Slot::Done => self.done,
            Slot::Working => self.working,
            Slot::Blocked => self.blocked,
            Slot::Review => self.review,
            Slot::Queued => self.queued,
            Slot::Failed => self.failed,
            Slot::Rejected => self.rejected,
            Slot::Muted => self.muted,
            Slot::Text => self.text,
            Slot::Edge => self.edge,
            Slot::Accent => self.accent,
            Slot::Ghost => self.ghost,
            Slot::Reported => self.reported,
            Slot::Heuristic => self.heuristic,
        }
    }

    fn of(&self, state: &str) -> Slot {
        match state {
            "done" | "ready" => Slot::Done,
            "working" => Slot::Working,
            "blocked" | "lost" => Slot::Blocked,
            "review" | "needs_answer" => Slot::Review,
            "queued" | "waiting" | "unassigned" => Slot::Queued,
            "failed" => Slot::Failed,
            "rejected" => Slot::Rejected,
            "settled_unverified" => Slot::Heuristic,
            _ => Slot::Muted,
        }
    }
}

// ── time ─────────────────────────────────────────────────────────────

/// ISO-8601 to epoch seconds. Offsets are normalised to UTC; anything that
/// does not parse is simply absent, never a guess.
fn epoch(ts: &str) -> Option<i64> {
    let s = ts.trim();
    let b = s.as_bytes();
    if b.len() < 19 || b[4] != b'-' || b[7] != b'-' || (b[10] != b'T' && b[10] != b' ') {
        return None;
    }
    let num = |a: usize, z: usize| s.get(a..z)?.parse::<i64>().ok();
    let (y, mo, d) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
    let (h, mi, sec) = (num(11, 13)?, num(14, 16)?, num(17, 19)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || sec > 60 {
        return None;
    }
    // days-from-civil (Howard Hinnant), era-based and exact for any year.
    let y2 = if mo <= 2 { y - 1 } else { y };
    let era = if y2 >= 0 { y2 } else { y2 - 399 } / 400;
    let yoe = y2 - era * 400;
    let doy = (153 * (if mo > 2 { mo - 3 } else { mo + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    let mut t = days * 86400 + h * 3600 + mi * 60 + sec;
    // trailing offset: Z, +hh:mm or -hh:mm
    let tail = &s[19..];
    let tail = tail.trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
    if let Some(sign) = tail.chars().next() {
        if sign == '+' || sign == '-' {
            let off = &tail[1..];
            let oh: i64 = off.get(0..2).and_then(|x| x.parse().ok()).unwrap_or(0);
            let om: i64 = off.get(3..5).and_then(|x| x.parse().ok()).unwrap_or(0);
            let mins = oh * 60 + om;
            t += if sign == '-' { mins * 60 } else { -mins * 60 };
        }
    }
    Some(t)
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// `45s`, `14m`, `1h04`. An unfinished attempt keeps counting, and says so.
fn duration(start: &str, end: &str) -> String {
    let Some(a) = epoch(start) else { return String::new() };
    let b = epoch(end).unwrap_or_else(now);
    let secs = (b - a).max(0);
    let live = end.trim().is_empty();
    let base = if secs < 90 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m", secs / 60)
    } else {
        format!("{}h{:02}", secs / 3600, (secs % 3600) / 60)
    };
    if live { format!("{base}…") } else { base }
}

// ── the flattened view ───────────────────────────────────────────────

/// One drawn line. The renderer is a pure function of (document, width), so
/// every field a row needs is resolved here and nothing is decided at paint.
struct Row {
    depth: usize,
    /// `├`, `╰`, or nothing for the aggregate rows.
    elbow: &'static str,
    /// `─` normally, `↩` when this attempt exists because something sent it back.
    link: &'static str,
    /// Drawn dotted: declared policy, never a guess.
    ghost: bool,
    /// The state the row's mark is drawn from; the orbit frame is picked at
    /// paint time so animating costs nothing but a redraw.
    mark: String,
    /// A literal mark instead, for the future stubs that have no state.
    mark_fixed: &'static str,
    /// A gate's fan-in join, drawn ahead of the id.
    join: Vec<String>,
    id: String,
    title: String,
    /// `done`, `working`, `waits L5`, `sent back`, …
    status: String,
    status_state: String,
    evidence: String,
    evidence_slot: Slot,
    dur: String,
    actor: String,
    /// `✗ operator "err paths untested"`, drawn after the actor.
    tail: String,
    /// The project this row folds under, if any.
    project: String,
    /// Which task and attempt the inspector should show.
    task: Option<usize>,
    attempt: Option<usize>,
    /// Aggregate rows and gaps cannot be selected.
    pick: bool,
}

impl Row {
    fn blank() -> Row {
        Row {
            depth: 0, elbow: "", link: "", ghost: false,
            mark: String::new(), mark_fixed: "", join: vec![], id: String::new(), title: String::new(),
            status: String::new(), status_state: String::new(),
            evidence: String::new(), evidence_slot: Slot::Muted,
            dur: String::new(), actor: String::new(), tail: String::new(),
            project: String::new(), task: None, attempt: None, pick: false,
        }
    }
}

/// Column widths for the right-hand group, measured over every row so the
/// columns do not shift as the cursor scrolls.
struct Cols {
    status: usize,
    evidence: usize,
    dur: usize,
    actor: usize,
    tail: usize,
}

impl Cols {
    fn of(rows: &[Row], w: usize) -> Cols {
        let max = |f: fn(&Row) -> &String| rows.iter().map(|r| f(r).chars().count()).max().unwrap_or(0);
        Cols {
            status: max(|r| &r.status),
            evidence: max(|r| &r.evidence),
            dur: max(|r| &r.dur),
            actor: max(|r| &r.actor),
            // The cause tail is a sentence, not a column: it takes what the
            // row has left over, and the inspector carries it whole.
            tail: w,
        }
    }
}

struct View {
    doc: Doc,
    rows: Vec<Row>,
}

impl View {
    fn task(&self, id: &str) -> Option<&Task> {
        self.doc.tasks.iter().find(|t| t.id == id)
    }

    /// A gate's fan-in set: declared `inputs`, falling back to `deps`.
    fn inputs<'a>(t: &'a Task) -> &'a [String] {
        if t.inputs.is_empty() { &t.deps } else { &t.inputs }
    }

    /// Readiness is derived, never authored: a queued task waits on its first
    /// unmet dependency, and only then asks who should pick it up.
    fn readiness(&self, t: &Task) -> String {
        if let Some(dep) = t.deps.iter().find(|d| self.task(d).map(|x| x.state != "done").unwrap_or(true)) {
            return format!("waits {dep}");
        }
        if t.kind == "question" {
            return "needs answer".into();
        }
        if t.owner.trim().is_empty() && t.attempts.iter().all(|a| a.actor.trim().is_empty()) {
            return "unassigned".into();
        }
        "ready".into()
    }

    /// The project a task is drawn under. A gate is a milestone: without a
    /// declared home it rises to the nearest project all its inputs share,
    /// never under whichever input happened to finish last.
    fn home(&self, t: &Task) -> String {
        if !t.project.is_empty() {
            return t.project.clone();
        }
        if t.kind != "gate" {
            return String::new();
        }
        let chains: Vec<Vec<String>> = Self::inputs(t)
            .iter()
            .filter_map(|i| self.task(i))
            .map(|i| self.ancestry(&i.project))
            .collect();
        let Some(first) = chains.first() else { return String::new() };
        first
            .iter()
            .find(|p| chains.iter().all(|c| c.contains(p)))
            .cloned()
            .unwrap_or_default()
    }

    /// A project and its parents, nearest first.
    fn ancestry(&self, id: &str) -> Vec<String> {
        let mut out = vec![];
        let mut cur = id.to_string();
        while !cur.is_empty() && !out.contains(&cur) {
            out.push(cur.clone());
            cur = self
                .doc
                .projects
                .iter()
                .find(|p| p.id == cur)
                .map(|p| p.parent.clone())
                .unwrap_or_default();
        }
        out
    }

    fn build(doc: Doc, folded: &HashSet<String>, filter: &str) -> View {
        let mut v = View { doc, rows: vec![] };
        let homes: Vec<String> = v.doc.tasks.iter().map(|t| v.home(t)).collect();
        let mut rows: Vec<Row> = vec![];
        // Root first, then each project in declaration order, depth-first.
        let mut order: Vec<(String, usize)> = vec![(String::new(), 0)];
        let mut i = 0;
        while i < order.len() {
            let (id, depth) = order[i].clone();
            let kids: Vec<(String, usize)> = v
                .doc
                .projects
                .iter()
                .filter(|p| p.parent == id && !p.id.is_empty())
                .map(|p| (p.id.clone(), depth + 1))
                .collect();
            order.splice(i + 1..i + 1, kids);
            i += 1;
        }
        for (pid, depth) in &order {
            // A folded project takes its whole subtree with it; a fold that
            // left grandchildren on screen would not be a fold.
            if !pid.is_empty() && v.ancestry(pid).iter().skip(1).any(|a| folded.contains(a)) {
                continue;
            }
            let mine: Vec<usize> = (0..v.doc.tasks.len()).filter(|i| &homes[*i] == pid).collect();
            if !pid.is_empty() {
                let p = v.doc.projects.iter().find(|p| &p.id == pid).cloned().unwrap_or_default();
                // A project row summarizes attention in every descendant, not
                // just the tasks that sit directly under it.
                let under: Vec<usize> = (0..v.doc.tasks.len())
                    .filter(|i| v.ancestry(&homes[*i]).contains(pid))
                    .collect();
                let agg = v.aggregate(&under);
                let mut r = Row::blank();
                r.depth = depth.saturating_sub(1);
                r.elbow = "├";
                r.link = if folded.contains(pid) { "▸" } else { "▾" };
                r.mark = agg.clone();
                r.id = p.id.clone();
                r.title = p.title.clone();
                r.status = agg.clone();
                r.status_state = agg;
                r.project = pid.clone();
                r.pick = true;
                rows.push(r);
                if folded.contains(pid) {
                    let mut s = Row::blank();
                    s.depth = *depth;
                    s.elbow = "▸";
                    s.link = " ";
                    s.mark_fixed = " ";
                    s.title = v.fold_summary(&under);
                    s.project = pid.clone();
                    rows.push(s);
                    continue;
                }
            }
            for ti in mine {
                v.push_task(&mut rows, ti, *depth);
            }
        }
        if !filter.is_empty() {
            let f = filter.to_ascii_lowercase();
            rows.retain(|r| {
                r.id.to_ascii_lowercase().contains(&f)
                    || r.title.to_ascii_lowercase().contains(&f)
                    || r.actor.to_ascii_lowercase().contains(&f)
            });
        }
        v.rows = rows;
        v
    }

    /// The worst thing in a set of tasks — folding must never bury an alarm.
    fn aggregate(&self, tasks: &[usize]) -> String {
        let rank = |s: &str| match s {
            "blocked" => 7,
            "failed" => 6,
            "rejected" => 5,
            "review" => 4,
            "working" => 3,
            "queued" => 2,
            "settled_unverified" => 1,
            _ => 0,
        };
        tasks
            .iter()
            .map(|i| self.doc.tasks[*i].state.clone())
            .max_by_key(|s| rank(s))
            .unwrap_or_else(|| "queued".into())
    }

    /// `▸ 7 items · 2 working · 1 blocked` — counts, so a fold is never a hide.
    fn fold_summary(&self, tasks: &[usize]) -> String {
        let mut out = format!("{} item{}", tasks.len(), if tasks.len() == 1 { "" } else { "s" });
        for state in ["blocked", "failed", "rejected", "review", "working", "queued", "done"] {
            let n = tasks.iter().filter(|i| self.doc.tasks[**i].state == state).count();
            if n > 0 {
                out.push_str(&format!(" · {n} {state}"));
            }
        }
        out
    }

    fn push_task(&self, rows: &mut Vec<Row>, ti: usize, depth: usize) {
        let t = &self.doc.tasks[ti];
        let join: Vec<String> = if t.kind == "gate" {
            Self::inputs(t)
                .iter()
                .map(|i| self.task(i).map(|x| x.state.clone()).unwrap_or_else(|| "queued".into()))
                .collect()
        } else {
            vec![]
        };
        if t.attempts.is_empty() {
            let mut r = Row::blank();
            r.depth = depth;
            r.elbow = "├";
            r.link = "─";
            r.mark = t.state.clone();
            r.join = join.clone();
            r.id = t.id.clone();
            r.title = t.title.clone();
            r.status = if t.state == "queued" { self.readiness(t) } else { t.state.clone() };
            r.status_state = r.status.replace(' ', "_");
            if r.status.starts_with("waits") {
                r.status_state = "waiting".into();
            }
            r.actor = t.owner.clone();
            if t.state == "blocked" && !t.unblock.is_empty() {
                r.tail = format!("unblock {}", t.unblock);
            }
            r.project = t.project.clone();
            r.task = Some(ti);
            r.pick = true;
            rows.push(r);
        }
        for (ai, a) in t.attempts.iter().enumerate() {
            let mut r = Row::blank();
            r.depth = depth;
            r.elbow = "├";
            // A retry is a new row with a recorded cause; nothing repaints.
            r.link = match a.cause.as_ref().map(|c| c.kind.as_str()) {
                Some("sent_back") | Some("gate_failed") | Some("followup") | Some("superseded") => "↩",
                _ => "─",
            };
            r.mark = a.state.clone();
            r.join = if ai == 0 { join.clone() } else { vec![] };
            r.id = if a.id.is_empty() { t.id.clone() } else { a.id.clone() };
            r.title = t.title.clone();
            let sent_back = a.state == "rejected"
                || a.outcome.as_ref().map(|o| o.result == "rejected").unwrap_or(false);
            r.status = if sent_back {
                "sent back".into()
            } else if a.state == "queued" {
                self.readiness(t)
            } else if t.state == "blocked" || t.state == "review" {
                // A blocked task with a working attempt is blocked first.
                t.state.clone()
            } else {
                a.state.clone()
            };
            r.status_state = if r.status.starts_with("waits") { "waiting".into() } else { r.status.replace(' ', "_") };
            if let Some(o) = &a.outcome {
                let (g, slot) = evidence(&o.evidence);
                let tier = if o.evidence.is_empty() { "asserted" } else { o.evidence.as_str() };
                r.evidence = format!("{g} {tier}");
                r.evidence_slot = slot;
            }
            r.dur = duration(&a.started_at, &a.ended_at);
            r.actor = if a.actor.is_empty() { t.owner.clone() } else { a.actor.clone() };
            if let Some(c) = &a.cause {
                if !c.reason.is_empty() {
                    r.tail = format!("✗ {} \"{}\"", if c.by.is_empty() { "sent back" } else { &c.by }, c.reason);
                }
            }
            r.project = t.project.clone();
            r.task = Some(ti);
            r.attempt = Some(ai);
            r.pick = true;
            rows.push(r);
        }
        // Declared futures, dotted. A stub is earned only by live work: a
        // settled or queued node shows no speculation.
        if self.has_futures(t) && matches!(t.state.as_str(), "working" | "blocked" | "review") {
            let futures = t.policy.as_ref().map(|p| p.futures.clone()).unwrap_or_default();
            for f in futures.iter() {
                let mut r = Row::blank();
                r.depth = depth + 1;
                r.elbow = "╰";
                r.link = "┄";
                r.ghost = true;
                let node = f.node.clone().unwrap_or_default();
                r.mark_fixed = if node.loop_back { "⟲" } else if f.reference.is_empty() { "○" } else { "»" };
                r.id = if f.reference.is_empty() { node.id.clone() } else { f.reference.clone() };
                r.title = if f.reference.is_empty() {
                    node.title.clone()
                } else {
                    self.task(&f.reference).map(|x| x.title.clone()).unwrap_or_default()
                };
                let predicted = node.attribution == "predicted";
                r.tail = format!("(future: on {}{})", f.on, if predicted { ", ≈" } else { "" });
                r.status_state = "future".into();
                r.actor = node.actor.clone();
                r.project = t.project.clone();
                r.task = Some(ti);
                // A stub is a declaration about the future, not a thing that
                // has happened: it is drawn, never selected.
                r.pick = false;
                rows.push(r);
            }
        }
    }

    fn has_futures(&self, t: &Task) -> bool {
        t.policy.as_ref().map(|p| !p.futures.is_empty()).unwrap_or(false)
    }
}

// ── the pane ─────────────────────────────────────────────────────────

const TICK_MS: u64 = 120;
/// How often the file is checked for a new revision.
const WATCH_MS: u64 = 500;
/// Wide enough for the graph and an attention queue side by side.
const SIDECAR_COLS: u16 = 146;
/// A title narrower than this stops saying what the row is.
const MIN_TITLE: usize = 28;

struct App {
    path: PathBuf,
    pal: Palette,
    animate: bool,
    view: View,
    err: Option<String>,
    stamp: Option<SystemTime>,
    sel: usize,
    scroll: usize,
    folded: HashSet<String>,
    filter: String,
    typing: bool,
    help: bool,
    msg: Option<(String, Instant)>,
}

impl App {
    fn reload(&mut self) {
        match load(&self.path) {
            Ok(doc) => {
                self.err = None;
                self.rebuild(doc);
            }
            Err(e) => self.err = Some(e),
        }
        self.stamp = std::fs::metadata(&self.path).ok().and_then(|m| m.modified().ok());
    }

    fn rebuild(&mut self, doc: Doc) {
        self.view = View::build(doc, &self.folded, &self.filter);
        if self.sel >= self.view.rows.len() {
            self.sel = self.view.rows.len().saturating_sub(1);
        }
    }

    /// Re-flatten in place, which is also how a fold or a filter takes effect.
    fn refold(&mut self) {
        let doc = self.view.doc.clone();
        let keep = self.view.rows.get(self.sel).map(|r| r.id.clone());
        self.rebuild(doc);
        if let Some(id) = keep {
            if let Some(i) = self.view.rows.iter().position(|r| r.id == id) {
                self.sel = i;
            }
        }
        self.snap();
    }

    fn snap(&mut self) {
        if !self.view.rows.is_empty() && !self.view.rows[self.sel.min(self.view.rows.len() - 1)].pick {
            self.step(1);
        }
    }

    /// Move to the next selectable row in `d`'s direction.
    fn step(&mut self, d: isize) {
        let n = self.view.rows.len();
        if n == 0 {
            return;
        }
        let mut i = self.sel as isize;
        for _ in 0..n {
            i += d;
            if i < 0 || i as usize >= n {
                return;
            }
            if self.view.rows[i as usize].pick {
                self.sel = i as usize;
                return;
            }
        }
    }

    fn say(&mut self, s: impl Into<String>) {
        self.msg = Some((s.into(), Instant::now()));
    }

    /// `enter`: jump to the pane the selected attempt is actually running in.
    /// The locator is volatile by contract, so a stale one is a message, not a
    /// silent no-op.
    fn focus(&mut self) {
        let Some(row) = self.view.rows.get(self.sel) else { return };
        let loc = row
            .task
            .and_then(|t| self.view.doc.tasks.get(t))
            .and_then(|t| row.attempt.and_then(|a| t.attempts.get(a)))
            .and_then(|a| a.locator.clone());
        match loc.filter(|l| !l.pane.is_empty()) {
            Some(l) => {
                if tmux::ok(&["select-window", "-t", &l.pane]) && tmux::ok(&["select-pane", "-t", &l.pane]) {
                    self.say(format!("focused {}", l.pane));
                } else {
                    self.say(format!("{} is gone", l.pane));
                }
            }
            None => self.say("no live pane on this attempt"),
        }
    }

    fn toggle_fold(&mut self, open: bool) {
        let Some(row) = self.view.rows.get(self.sel) else { return };
        let id = if row.project.is_empty() { row.id.clone() } else { row.project.clone() };
        if id.is_empty() || !self.view.doc.projects.iter().any(|p| p.id == id) {
            return;
        }
        if open {
            self.folded.remove(&id);
        } else {
            self.folded.insert(id);
        }
        self.refold();
    }

    /// `z`: fold everything that has settled, in one press.
    fn fold_settled(&mut self) {
        let settled: Vec<String> = self
            .view
            .doc
            .projects
            .iter()
            .filter(|p| {
                self.view
                    .doc
                    .tasks
                    .iter()
                    .filter(|t| t.project == p.id)
                    .all(|t| matches!(t.state.as_str(), "done" | "canceled" | "settled_unverified"))
            })
            .map(|p| p.id.clone())
            .collect();
        for id in settled {
            self.folded.insert(id);
        }
        self.refold();
    }

    fn search(&mut self, back: bool) {
        let n = self.view.rows.len();
        if n == 0 || self.filter.is_empty() {
            return;
        }
        self.step(if back { -1 } else { 1 });
    }

    fn key(&mut self, code: KeyCode, mods: KeyModifiers, h: u16) -> bool {
        if self.typing {
            match code {
                KeyCode::Esc => { self.typing = false; self.filter.clear(); self.refold(); }
                KeyCode::Enter => self.typing = false,
                KeyCode::Backspace => { self.filter.pop(); self.refold(); }
                KeyCode::Char(c) => { self.filter.push(c); self.refold(); }
                _ => {}
            }
            return true;
        }
        if self.help {
            self.help = false;
            return true;
        }
        let page = (h / 2).max(1) as isize;
        match code {
            KeyCode::Char('q') => return false,
            KeyCode::Char('c') if mods.contains(KeyModifiers::CONTROL) => return false,
            KeyCode::Char('j') | KeyCode::Down => self.step(1),
            KeyCode::Char('k') | KeyCode::Up => self.step(-1),
            KeyCode::Char('d') if mods.contains(KeyModifiers::CONTROL) => { for _ in 0..page { self.step(1) } }
            KeyCode::Char('u') if mods.contains(KeyModifiers::CONTROL) => { for _ in 0..page { self.step(-1) } }
            KeyCode::Char('g') | KeyCode::Home => { self.sel = 0; self.snap(); }
            KeyCode::Char('G') | KeyCode::End => { self.sel = self.view.rows.len().saturating_sub(1); self.step(-1); }
            KeyCode::Left => self.toggle_fold(false),
            KeyCode::Right => self.toggle_fold(true),
            KeyCode::Char('z') => self.fold_settled(),
            KeyCode::Char('/') => { self.typing = true; self.filter.clear(); }
            KeyCode::Char('n') => self.search(false),
            KeyCode::Char('N') => self.search(true),
            KeyCode::Enter => self.focus(),
            KeyCode::Char('r') => { self.reload(); self.say("reloaded"); }
            KeyCode::Char('?') => self.help = true,
            KeyCode::Esc => { self.filter.clear(); self.refold(); }
            _ => {}
        }
        true
    }

    fn draw(&mut self, f: &mut Frame) {
        let area = f.area();
        let p = &self.pal;
        let w = area.width as usize;
        let ms = self.animate.then(crate::icons::now_ms);
        let sidecar = area.width >= SIDECAR_COLS;
        // trace · inspector(4) · footer(1)
        let insp_h = 4u16.min(area.height.saturating_sub(2));
        let trace_h = area.height.saturating_sub(insp_h + 1);
        let trace_w = if sidecar { w * 2 / 3 } else { w };

        self.scroll = scroll_to(self.scroll, self.sel, trace_h as usize);
        let cols = Cols::of(&self.view.rows, trace_w);
        let mut lines: Vec<Line> = vec![];
        for (i, row) in self.view.rows.iter().enumerate().skip(self.scroll).take(trace_h as usize) {
            lines.push(self.row_line(row, i == self.sel, trace_w, ms, &cols));
        }
        while (lines.len() as u16) < trace_h {
            lines.push(Line::raw(""));
        }
        let base = p.base();
        f.render_widget(
            Paragraph::new(lines).style(base),
            Rect { x: area.x, y: area.y, width: trace_w as u16, height: trace_h },
        );
        if sidecar {
            let qx = area.x + trace_w as u16;
            f.render_widget(
                Paragraph::new(self.queue(w - trace_w, trace_h as usize)).style(base),
                Rect { x: qx, y: area.y, width: area.width - trace_w as u16, height: trace_h },
            );
        }
        f.render_widget(
            Paragraph::new(self.inspector(w)).style(base),
            Rect { x: area.x, y: area.y + trace_h, width: area.width, height: insp_h },
        );
        f.render_widget(
            Paragraph::new(self.footer(w)).style(base),
            Rect { x: area.x, y: area.y + trace_h + insp_h, width: area.width, height: 1 },
        );
        if self.help {
            self.draw_help(f, area);
        }
    }

    fn row_line(&self, r: &Row, on: bool, w: usize, ms: Option<u128>, cols: &Cols) -> Line<'static> {
        let p = &self.pal;
        let sty = |s: Slot| Style::default().fg(p.get(s));
        let mut spans: Vec<Span> = vec![];
        let mut used = 0usize;
        let push = |spans: &mut Vec<Span>, used: &mut usize, text: String, style: Style| {
            *used += text.chars().count();
            spans.push(Span::styled(text, style));
        };
        let edge = if r.ghost { sty(Slot::Ghost) } else { sty(Slot::Edge) };
        push(&mut spans, &mut used, "│ ".repeat(r.depth), edge);
        push(&mut spans, &mut used, format!("{}{}", r.elbow, r.link), edge);
        // A gate is a boundary, so its fan-in set is its mark: one live glyph
        // per input, then a join that carries the gate's own state. Narrow
        // panes collapse the inputs to a count rather than drop the join.
        if r.join.is_empty() {
            let mark = if r.mark_fixed.is_empty() { state_glyph(&r.mark, ms) } else { r.mark_fixed.to_string() };
            if !mark.is_empty() {
                push(&mut spans, &mut used, mark, sty(p.of(&r.mark)));
            }
        } else if w < 80 {
            push(&mut spans, &mut used, format!("{}→1", r.join.len()), sty(Slot::Muted));
            push(&mut spans, &mut used, "⋈".into(), sty(p.of(&r.mark)));
        } else {
            for st in r.join.iter() {
                push(&mut spans, &mut used, state_glyph(st, ms), sty(p.of(st)));
            }
            push(&mut spans, &mut used, "→".into(), sty(Slot::Edge));
            push(&mut spans, &mut used, "⋈".into(), sty(p.of(&r.mark)));
        }
        push(&mut spans, &mut used, " ".into(), edge);
        if !r.id.is_empty() {
            push(&mut spans, &mut used, format!("{} ", r.id), sty(Slot::Accent));
        }
        // The right-hand group sits in columns measured over the whole view,
        // so status, evidence, duration and actor line up down the pane and a
        // long title gives ground before any of them move.
        let right: [(String, Slot, usize); 5] = [
            (r.status.clone(), p.of(&r.status_state), cols.status),
            (r.evidence.clone(), r.evidence_slot, cols.evidence),
            (r.dur.clone(), Slot::Muted, cols.dur),
            (r.actor.clone(), Slot::Muted, cols.actor),
            (r.tail.clone(), Slot::Rejected, r.tail.chars().count().min(cols.tail)),
        ];
        let right_w: usize = right.iter().filter(|(_, _, n)| *n > 0).map(|(_, _, n)| n + 2).sum();
        let title_w = w.saturating_sub(used + right_w).max(MIN_TITLE.min(w / 3));

        push(&mut spans, &mut used, trunc(&r.title, title_w), if r.ghost { sty(Slot::Ghost) } else { sty(Slot::Text) });
        let pad = w.saturating_sub(used + right_w);
        push(&mut spans, &mut used, " ".repeat(pad), edge);
        for (text, slot, n) in right {
            if n == 0 {
                continue;
            }
            push(&mut spans, &mut used, format!("{text:<n$}  "), sty(slot));
        }
        let mut line = Line::from(spans);
        if on {
            line = line.style(Style::default().bg(p.sel));
        }
        line
    }

    /// The attention queue: everything that wants eyes, worst first.
    fn queue(&self, w: usize, h: usize) -> Vec<Line<'static>> {
        let p = &self.pal;
        let mut out = vec![Line::from(Span::styled(
            " attention".to_string(),
            Style::default().fg(p.muted).add_modifier(Modifier::BOLD),
        ))];
        let mut want: Vec<&Task> = self
            .view
            .doc
            .tasks
            .iter()
            .filter(|t| matches!(t.state.as_str(), "blocked" | "failed" | "rejected" | "review" | "working"))
            .collect();
        let rank = |s: &str| match s {
            "blocked" => 0,
            "failed" => 1,
            "rejected" => 2,
            "review" => 3,
            _ => 4,
        };
        want.sort_by_key(|t| rank(&t.state));
        for t in want.iter().take(h.saturating_sub(1)) {
            out.push(Line::from(vec![
                Span::raw(" "),
                Span::styled(state_glyph(&t.state, None), Style::default().fg(p.get(p.of(&t.state)))),
                Span::raw(" "),
                Span::styled(format!("{} ", t.id), Style::default().fg(p.accent)),
                Span::styled(trunc(&t.title, w.saturating_sub(6 + t.id.chars().count())), Style::default().fg(p.text)),
            ]));
        }
        out
    }

    /// A rounded, state-coloured frame that follows the cursor without moving
    /// the graph: identity and status in the top border, content in the body,
    /// actor and timing in the bottom.
    fn inspector(&self, w: usize) -> Vec<Line<'static>> {
        let p = &self.pal;
        let Some(r) = self.view.rows.get(self.sel) else {
            return vec![Line::raw("")];
        };
        let slot = p.of(&r.status_state);
        let frame = Style::default().fg(p.get(slot));
        let t = r.task.and_then(|i| self.view.doc.tasks.get(i));
        let a = t.and_then(|t| r.attempt.and_then(|i| t.attempts.get(i)));

        let mark = if r.mark_fixed.is_empty() { state_glyph(&r.mark, None) } else { r.mark_fixed.to_string() };
        let head_r = format!("{mark} {} ", r.status.to_uppercase());
        let head_l = format!("╭─ {} ", r.id);
        let fill = w.saturating_sub(head_l.chars().count() + head_r.chars().count() + 2);
        let top = Line::from(vec![
            Span::styled(head_l, frame),
            Span::styled("─".repeat(fill), frame),
            Span::styled(head_r, frame),
            Span::styled("─╮", frame),
        ]);

        let body = |text: String| -> Line<'static> {
            let inner = w.saturating_sub(4);
            Line::from(vec![
                Span::styled("│ ", frame),
                Span::styled(format!("{:<inner$}", trunc(&text, inner)), Style::default().fg(p.text)),
                Span::styled(" │", frame),
            ])
        };
        // The most useful operational signal, in the order it earns the line:
        // why this attempt exists, then how far it has got, then what is known.
        let second = a
            .and_then(|a| a.progress.as_ref())
            .map(|g| {
                let mut s = format!("progress {}/{}", g.done, g.total);
                if !g.note.is_empty() {
                    s.push_str(&format!(" · {}", g.note));
                }
                s
            })
            .or_else(|| a.and_then(|a| a.outcome.as_ref()).filter(|o| !o.receipt.is_empty()).map(|o| o.receipt.clone()))
            .or_else(|| a.and_then(|a| a.liveness.as_ref()).and_then(|l| {
                (l.queued_input.unwrap_or(0) > 0).then(|| format!("{} line(s) typed, unsent", l.queued_input.unwrap_or(0)))
            }))
            .or_else(|| t.filter(|t| !t.note.is_empty()).map(|t| t.note.clone()))
            .unwrap_or_else(|| r.tail.clone());

        let foot_l = format!("╰─ {} ", if r.actor.is_empty() { "—" } else { &r.actor });
        let model = a.map(|a| a.model.clone()).unwrap_or_default();
        let foot_r = if model.is_empty() { String::new() } else { format!(" [{model}] ") };
        let mid = if r.dur.is_empty() { String::new() } else { format!(" {} ", r.dur) };
        let rest = w.saturating_sub(foot_l.chars().count() + foot_r.chars().count() + mid.chars().count() + 2);
        let (l, rr) = (rest / 2, rest - rest / 2);
        let foot = Line::from(vec![
            Span::styled(foot_l, frame),
            Span::styled("─".repeat(l), frame),
            Span::styled(mid, Style::default().fg(p.muted)),
            Span::styled("─".repeat(rr), frame),
            Span::styled(foot_r, Style::default().fg(p.muted)),
            Span::styled("─╯", frame),
        ]);
        vec![top, body(r.title.clone()), body(second), foot]
    }

    fn footer(&self, w: usize) -> Line<'static> {
        let p = &self.pal;
        let dim = Style::default().fg(p.muted);
        if self.typing {
            return Line::from(vec![
                Span::styled(" /", Style::default().fg(p.accent)),
                Span::styled(self.filter.clone(), Style::default().fg(p.text)),
                Span::styled("▏", Style::default().fg(p.accent)),
            ]);
        }
        let left = match (&self.err, &self.msg) {
            (Some(e), _) => format!(" {e}"),
            (None, Some((m, at))) if at.elapsed() < Duration::from_secs(4) => format!(" {m}"),
            _ => format!(
                " {}{}",
                self.view.doc.run.title,
                if self.filter.is_empty() { String::new() } else { format!("  /{}", self.filter) }
            ),
        };
        let right = format!("{}/{}  ? keys ", self.sel + 1, self.view.rows.len().max(1));
        let gap = w.saturating_sub(left.chars().count() + right.chars().count());
        Line::from(vec![
            Span::styled(trunc(&left, w), if self.err.is_some() { Style::default().fg(p.blocked) } else { dim }),
            Span::raw(" ".repeat(gap)),
            Span::styled(right, dim),
        ])
    }

    fn draw_help(&self, f: &mut Frame, area: Rect) {
        let p = &self.pal;
        let inner = HELP.iter().map(|l| l.chars().count()).max().unwrap_or(10);
        let bw = (inner + 4).min(area.width as usize) as u16;
        let bh = (HELP.len() + 2).min(area.height as usize) as u16;
        let rect = Rect {
            x: area.x + (area.width - bw) / 2,
            y: area.y + (area.height - bh) / 2,
            width: bw,
            height: bh,
        };
        let edge = Style::default().fg(p.accent);
        let iw = bw as usize - 2;
        let mut lines = vec![Line::from(Span::styled(format!("╭{}╮", "─".repeat(iw)), edge))];
        for l in HELP {
            lines.push(Line::from(vec![
                Span::styled("│", edge),
                Span::styled(format!(" {l:<w$} ", w = iw.saturating_sub(2)), Style::default().fg(p.text)),
                Span::styled("│", edge),
            ]));
        }
        lines.push(Line::from(Span::styled(format!("╰{}╯", "─".repeat(iw)), edge)));
        lines.truncate(bh as usize);
        f.render_widget(ratatui::widgets::Clear, rect);
        f.render_widget(Paragraph::new(lines).style(p.base()), rect);
    }
}

const HELP: [&str; 13] = [
    "dagr",
    "",
    "j/k      move          g/G  ends",
    "ctrl+d/u half page",
    "enter    focus the attempt's pane",
    "←/→      fold / unfold a project",
    "z        fold everything settled",
    "/        filter    n/N  next / prev",
    "r        reload    esc  clear",
    "q        quit",
    "",
    "◆ verified · ◇ reported · ≈ heuristic",
    "! asserted — the agent merely said so",
];

fn scroll_to(scroll: usize, sel: usize, body: usize) -> usize {
    if body == 0 {
        0
    } else if sel < scroll {
        sel
    } else if sel >= scroll + body {
        sel + 1 - body
    } else {
        scroll
    }
}

fn trunc(s: &str, n: usize) -> String {
    let count = s.chars().count();
    if count <= n {
        s.to_string()
    } else if n == 0 {
        String::new()
    } else {
        s.chars().take(n - 1).chain(std::iter::once('…')).collect()
    }
}

/// Where a run file lives: what was asked for, else the conventional names
/// beside the working directory. Never a filesystem crawl.
pub fn find(arg: Option<&str>, cwd: &Path) -> Result<PathBuf, String> {
    if let Some(a) = arg.map(str::trim).filter(|s| !s.is_empty()) {
        let p = PathBuf::from(config::expand_tilde(a));
        return p.exists().then_some(p).ok_or_else(|| format!("{a}: no such file"));
    }
    for name in ["run.json", ".dagr/run.json", "dagr/run.json"] {
        let p = cwd.join(name);
        if p.exists() {
            return Ok(p);
        }
    }
    Err(format!(
        "no run.json in {} — a producer writes one (see herdr-dagr's CONTRACT.md)",
        cwd.display()
    ))
}

pub fn run(cfg: Config, path: PathBuf) -> Result<(), String> {
    let mut app = App {
        pal: Palette::new(&cfg.theme),
        animate: cfg.animate,
        path,
        view: View { doc: Doc::default(), rows: vec![] },
        err: None,
        stamp: None,
        sel: 0,
        scroll: 0,
        folded: HashSet::new(),
        filter: String::new(),
        typing: false,
        help: false,
        msg: None,
    };
    app.reload();
    app.snap();

    let mut term = ratatui::init();
    let _ = crossterm::execute!(std::io::stdout(), crossterm::event::EnableMouseCapture);
    let mut watched = Instant::now();
    let result = loop {
        if let Err(e) = term.draw(|f| app.draw(f)) {
            break Err(e.to_string());
        }
        let h = term.size().map(|s| s.height).unwrap_or(24);
        if event::poll(Duration::from_millis(TICK_MS)).unwrap_or(false) {
            match event::read() {
                Ok(Event::Key(k)) if k.kind != KeyEventKind::Release => {
                    if !app.key(k.code, k.modifiers, h) {
                        break Ok(());
                    }
                }
                Ok(Event::Mouse(m)) => match m.kind {
                    MouseEventKind::Down(MouseButton::Left) => {
                        let i = app.scroll + m.row as usize;
                        if app.view.rows.get(i).map(|r| r.pick).unwrap_or(false) {
                            app.sel = i;
                        }
                    }
                    MouseEventKind::ScrollDown => app.step(1),
                    MouseEventKind::ScrollUp => app.step(-1),
                    _ => {}
                },
                _ => {}
            }
        }
        // A new revision of the file is the only thing that changes the graph.
        if watched.elapsed() >= Duration::from_millis(WATCH_MS) {
            watched = Instant::now();
            let now = std::fs::metadata(&app.path).ok().and_then(|m| m.modified().ok());
            if now != app.stamp {
                app.reload();
            }
        }
    };
    let _ = crossterm::execute!(std::io::stdout(), crossterm::event::DisableMouseCapture);
    ratatui::restore();
    result
}
