//! What the week looked like, out of Claude Code's own session logs.
//!
//! Every Claude Code session is a `.jsonl` under `~/.claude/projects/<dir>/`,
//! one entry a line: the prompts you typed, the assistant's replies with the
//! API's usage block on each, and everything in between. Nothing else on the
//! machine records tokens, so the greeting's graph is read straight out of
//! those files — tokens and prompts by the hour for the last seven days, and
//! the directories the newest of them were written in as the projects you were
//! most recently on.
//!
//! The logs run to a gigabyte, so two things keep this cheap enough to run on
//! every greeting. Only files touched inside the window are opened at all: an
//! entry's stamp is never later than its file's, so an older file has nothing
//! in the week. And what each file added to the week is cached beside the
//! config with the file's length; a log is append-only, so the next scan
//! starts where the last one stopped, and a file that has not grown is not
//! read. A cold cache is a few hundred megabytes and a fraction of a second;
//! a warm one is the session you are sitting in.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Buckets in the week: one an hour.
pub const HOURS: usize = 24 * 7;

/// The week as the greeting draws it.
#[derive(Clone, Debug, Default)]
pub struct Week {
    /// Tokens per hour, oldest first; the last bucket is the hour now.
    pub tokens: Vec<u64>,
    /// Prompts per hour, the same shape.
    pub prompts: Vec<u32>,
    /// Bucket index of each local midnight inside the window, oldest first,
    /// and the weekday that starts there — the graph's day labels.
    pub midnights: Vec<(usize, &'static str)>,
    /// The weekday of the first, partial day, for a label at the left edge.
    pub first_day: &'static str,
}

impl Week {
    pub fn total_tokens(&self) -> u64 {
        self.tokens.iter().sum()
    }
    pub fn total_prompts(&self) -> u32 {
        self.prompts.iter().sum()
    }
}

/// A project a session was last written in.
#[derive(Clone, Debug)]
pub struct Project {
    pub name: String,
    pub path: String,
    /// When its newest log was last written.
    pub at: SystemTime,
}

const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

fn projects_dir() -> PathBuf {
    crate::config::home().join(".claude").join("projects")
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Seconds east of UTC for the local zone, from `date +%z`: the one call there
/// is that answers without a clock crate, and it is made once per scan.
fn tz_offset() -> i64 {
    let out = std::process::Command::new("date").arg("+%z").output().ok();
    let s = out.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
    let b = s.as_bytes();
    if b.len() != 5 {
        return 0;
    }
    let sign = if b[0] == b'-' { -1 } else { 1 };
    let h: i64 = s[1..3].parse().unwrap_or(0);
    let m: i64 = s[3..5].parse().unwrap_or(0);
    sign * (h * 3600 + m * 60)
}

/// Days since 1970-01-01 for a civil date; the inverse of `main::stamp`.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// `2026-09-23T03:31:11.960Z` as epoch seconds. The logs stamp in UTC.
fn parse_stamp(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() < 19 {
        return None;
    }
    let num = |a: usize, z: usize| s.get(a..z)?.parse::<i64>().ok();
    let (y, mo, d) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
    let (h, mi, se) = (num(11, 13)?, num(14, 16)?, num(17, 19)?);
    Some(days_from_civil(y, mo, d) * 86_400 + h * 3600 + mi * 60 + se)
}

// ── the cache ────────────────────────────────────────────────────────

#[derive(Serialize, Deserialize, Default)]
struct Cache {
    files: HashMap<String, Entry>,
}

#[derive(Serialize, Deserialize, Clone, Default)]
struct Entry {
    /// How much of the file the hours below account for.
    len: u64,
    /// (absolute hour since the epoch, tokens, prompts), whatever order.
    hours: Vec<(i64, u64, u32)>,
}

fn cache_path() -> PathBuf {
    crate::config::dir().join("usage-cache.json")
}

fn load_cache() -> Cache {
    std::fs::read(cache_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn save_cache(c: &Cache) {
    if let Ok(text) = serde_json::to_vec(c) {
        let _ = std::fs::create_dir_all(crate::config::dir());
        let _ = std::fs::write(cache_path(), text);
    }
}

/// Every top-level session log, with its mtime. Subagent logs sit a level
/// deeper and are left there: their usage is billed to the session above.
fn logs() -> Vec<(PathBuf, SystemTime)> {
    let mut out = vec![];
    let Ok(dirs) = std::fs::read_dir(projects_dir()) else { return out };
    for d in dirs.flatten() {
        let Ok(files) = std::fs::read_dir(d.path()) else { continue };
        for f in files.flatten() {
            let p = f.path();
            if p.extension().and_then(|e| e.to_str()) != Some("jsonl") {
                continue;
            }
            if let Ok(m) = f.metadata() {
                if let Ok(t) = m.modified() {
                    out.push((p, t));
                }
            }
        }
    }
    out
}

/// Read `path` from byte `from` on and tally each entry into its hour.
///
/// Only two kinds of line are opened: an assistant entry carrying a `usage`
/// block, and a user entry, which is a prompt when a person typed it. An
/// assistant message arrives as one line per content block with the usage
/// repeated on each, so it is counted once per request id.
fn scan(path: &Path, from: u64, offset: i64, hours: &mut HashMap<i64, (u64, u32)>) -> u64 {
    let Ok(mut f) = std::fs::File::open(path) else { return from };
    if f.seek(SeekFrom::Start(from)).is_err() {
        return from;
    }
    let mut r = BufReader::with_capacity(1 << 16, f);
    let mut line: Vec<u8> = Vec::with_capacity(8192);
    let mut seen: HashSet<String> = HashSet::new();
    let mut pos = from;
    loop {
        line.clear();
        let n = match r.read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        // A last line without its newline is still being written; leave it
        // for the next scan rather than count half an entry.
        if line.last() != Some(&b'\n') {
            break;
        }
        pos += n as u64;
        let Ok(text) = std::str::from_utf8(&line) else { continue };
        let assistant = text.contains("\"usage\"") && text.contains("\"type\":\"assistant\"");
        let user = !assistant && text.contains("\"type\":\"user\"");
        if !assistant && !user {
            continue;
        }
        let Ok(v) = serde_json::from_str::<serde_json::Value>(text) else { continue };
        let Some(stamp) = v.get("timestamp").and_then(|t| t.as_str()).and_then(parse_stamp) else { continue };
        let hour = (stamp + offset).div_euclid(3600);
        if assistant {
            if v.get("type").and_then(|t| t.as_str()) != Some("assistant") {
                continue;
            }
            let Some(u) = v.get("message").and_then(|m| m.get("usage")) else { continue };
            let key = v.get("requestId").or_else(|| v.get("uuid")).and_then(|k| k.as_str()).unwrap_or("");
            if !key.is_empty() && !seen.insert(key.to_string()) {
                continue;
            }
            let n = |k: &str| u.get(k).and_then(|x| x.as_u64()).unwrap_or(0);
            let tokens = n("input_tokens") + n("output_tokens") + n("cache_read_input_tokens") + n("cache_creation_input_tokens");
            hours.entry(hour).or_default().0 += tokens;
        } else {
            if v.get("type").and_then(|t| t.as_str()) != Some("user") {
                continue;
            }
            if v.get("isSidechain").and_then(|b| b.as_bool()) == Some(true) {
                continue;
            }
            let typed = match v.get("origin").and_then(|o| o.get("kind")).and_then(|k| k.as_str()) {
                Some(kind) => kind == "human",
                // Older logs carry no origin; a person's prompt is then a plain
                // string, and the tagged ones (`<command-name>`, `<local-…>`)
                // are the harness talking to itself.
                None => v
                    .get("message")
                    .and_then(|m| m.get("content"))
                    .and_then(|c| c.as_str())
                    .map(|s| !s.trim_start().starts_with('<'))
                    .unwrap_or(false),
            };
            if typed {
                hours.entry(hour).or_default().1 += 1;
            }
        }
    }
    pos
}

/// The last seven days, to the hour.
pub fn week() -> Week {
    let offset = tz_offset();
    let now = now() as i64;
    let end_hour = (now + offset).div_euclid(3600);
    let first_hour = end_hour - HOURS as i64 + 1;
    // A file last written before the window opened holds nothing inside it.
    // A day of slack, since a stamp can precede the write that flushed it.
    let cutoff = UNIX_EPOCH + std::time::Duration::from_secs((first_hour * 3600 - offset - 86_400).max(0) as u64);

    let mut cache = load_cache();
    let mut fresh = Cache::default();
    let mut tokens = vec![0u64; HOURS];
    let mut prompts = vec![0u32; HOURS];
    for (path, mtime) in logs() {
        if mtime < cutoff {
            continue;
        }
        let key = path.to_string_lossy().into_owned();
        let len = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let mut entry = cache.files.remove(&key).unwrap_or_default();
        // Shorter than last time is a rewrite, not an append: start over.
        if entry.len > len {
            entry = Entry::default();
        }
        if len > entry.len {
            let mut hours: HashMap<i64, (u64, u32)> = entry.hours.iter().map(|&(h, t, p)| (h, (t, p))).collect();
            entry.len = scan(&path, entry.len, offset, &mut hours);
            entry.hours = hours.into_iter().map(|(h, (t, p))| (h, t, p)).collect();
        }
        for &(h, t, p) in &entry.hours {
            if h >= first_hour && h <= end_hour {
                let i = (h - first_hour) as usize;
                tokens[i] += t;
                prompts[i] += p;
            }
        }
        fresh.files.insert(key, entry);
    }
    save_cache(&fresh);

    // Local midnights inside the window: the first bucket's hour of day says
    // how far in the first one falls, and they come every 24 after.
    let hod = first_hour.rem_euclid(24) as usize;
    let mut midnights = vec![];
    let mut h = (24 - hod) % 24;
    if hod == 0 {
        h = 0;
    }
    let weekday = |hour: i64| DAYS[(hour.div_euclid(24) + 4).rem_euclid(7) as usize];
    while h < HOURS {
        midnights.push((h, weekday(first_hour + h as i64)));
        h += 24;
    }
    Week { tokens, prompts, midnights, first_day: weekday(first_hour) }
}

/// The `cwd` a log was written in, from its first stamped entry.
fn log_cwd(path: &Path) -> Option<String> {
    let mut f = std::fs::File::open(path).ok()?;
    let mut buf = vec![0u8; 64 * 1024];
    let n = f.read(&mut buf).ok()?;
    let text = String::from_utf8_lossy(&buf[..n]);
    for line in text.lines() {
        if let Some(i) = line.find("\"cwd\":\"") {
            let rest = &line[i + 7..];
            if let Some(end) = rest.find('"') {
                let cwd = &rest[..end];
                if !cwd.contains('\\') {
                    return Some(cwd.to_string());
                }
            }
            // A path with an escape in it: let the parser unpick it.
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(line) {
                if let Some(c) = v.get("cwd").and_then(|c| c.as_str()) {
                    return Some(c.to_string());
                }
            }
        }
    }
    None
}

/// The `n` directories most recently worked in, newest first, leaving out
/// any in `skip` (the spaces already open) and any that no longer exist.
pub fn recent(n: usize, skip: &[String]) -> Vec<Project> {
    // Newest log per project directory, then its cwd — one small read each.
    let mut newest: HashMap<PathBuf, (PathBuf, SystemTime)> = HashMap::new();
    for (path, at) in logs() {
        let Some(dir) = path.parent().map(Path::to_path_buf) else { continue };
        let e = newest.entry(dir).or_insert((path.clone(), at));
        if at > e.1 {
            *e = (path, at);
        }
    }
    let mut found: Vec<Project> = vec![];
    let mut order: Vec<(PathBuf, SystemTime)> = newest.into_values().collect();
    order.sort_by(|a, b| b.1.cmp(&a.1));
    for (log, at) in order {
        if found.len() >= n {
            break;
        }
        let Some(cwd) = log_cwd(&log) else { continue };
        let Ok(real) = std::fs::canonicalize(&cwd) else { continue };
        let path = real.to_string_lossy().into_owned();
        if !real.is_dir() || skip.contains(&path) || found.iter().any(|p| p.path == path) {
            continue;
        }
        found.push(Project { name: crate::cli::basename(&path), path, at });
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stamps_parse_to_the_second() {
        assert_eq!(parse_stamp("1970-01-01T00:00:00.000Z"), Some(0));
        assert_eq!(parse_stamp("1970-01-02T01:00:00Z"), Some(90_000));
        assert_eq!(parse_stamp("2026-09-23T03:31:11.960Z"), Some(1_790_134_271));
        assert_eq!(parse_stamp("nope"), None);
    }

    #[test]
    fn civil_days_round_trip_the_epoch() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2000, 3, 1), 11_017);
        assert_eq!(days_from_civil(2026, 9, 23), 20_719);
    }
}
