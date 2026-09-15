//! The one interruption flokr is allowed to make.
//!
//! A swarm's whole premise is that you are not watching any of these panes, so
//! the moment worth pulling you back is when an agent stops needing the CPU and
//! starts needing you. Everything here is about making that moment *trustworthy*:
//! a ding you have learned to look up at is worth less than nothing if it also
//! fires when an agent merely blinked.
//!
//! Delivery runs on its own thread behind a channel. The sidebar's draw loop
//! hands over a name and a reason and never waits: a notifier that is missing,
//! slow, or refused must not cost a frame. The thread is also what lets a burst
//! of agents finishing together land as one sound instead of five overlapping
//! copies of the same 1-second chime.

use crate::config::{self, Config};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

/// Why an agent is worth interrupting for.
///
/// Ordered by urgency: a blocked agent is burning wall-clock waiting on you,
/// a finished one is just done, so a batch holding both rings for the blocked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Alert {
    /// Work is over and nobody saw it end.
    Done,
    /// Stopped on a prompt it cannot answer itself.
    Blocked,
}

impl Alert {
    /// The tmux pane option value, so one sidebar's alert is every sidebar's.
    pub fn tag(self) -> &'static str {
        match self {
            Alert::Done => "done",
            Alert::Blocked => "blocked",
        }
    }

    /// What one agent's line says.
    fn one(self, who: &str) -> String {
        match self {
            Alert::Done => format!("{who} finished"),
            Alert::Blocked => format!("{who} needs you"),
        }
    }

    /// What a crowd's line says.
    fn many(self, n: usize) -> String {
        match self {
            Alert::Done => format!("{n} agents finished"),
            Alert::Blocked => format!("{n} agents need you"),
        }
    }
}

/// How long the thread holds the door open for a burst before it delivers.
///
/// One sidebar tick is a second wide and a fan-out finishes together, so the
/// alerts for a squad arrive within a few milliseconds of each other. Waiting
/// a moment turns that into one banner and one sound.
const BURST: Duration = Duration::from_millis(180);
/// Floor between two sounds. The chime is about a second long and two of them
/// overlapping is mud, not urgency.
const GAP: Duration = Duration::from_millis(1500);
/// Names still read as names at three. Past that it is a count.
const NAMES_MAX: usize = 3;
/// How long a player gets to prove it is going to make a noise. Long enough
/// that a refused codec has exited, short enough to be inaudible.
const STARTED: Duration = Duration::from_millis(400);

/// Sound files are looked up by these names, in this order of extension.
const EXTS: &[&str] = &["mp3", "wav", "aiff", "aif", "m4a", "ogg", "flac"];

/// A handle onto the delivery thread. Dropping it ends the thread.
pub struct Notifier {
    tx: Sender<(Alert, String)>,
}

impl Notifier {
    /// Start the delivery thread, resolving player and sounds once up front.
    ///
    /// Resolution is done here rather than per alert because it touches the
    /// filesystem and `PATH`, and an alert is not the moment to go looking.
    pub fn start(cfg: &Config) -> Notifier {
        let sounds = Sounds::resolve(cfg);
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("flokr-notify".into())
            .spawn(move || serve(sounds, rx))
            .ok();
        Notifier { tx }
    }

    /// Queue an alert. Never blocks, and never fails loudly: a dead delivery
    /// thread must not take the sidebar down with it.
    pub fn send(&self, a: Alert, who: &str) {
        let _ = self.tx.send((a, who.to_string()));
    }
}

/// Where each alert's sound lives, and what plays it.
#[derive(Debug, Clone, Default)]
struct Sounds {
    player: Option<String>,
    done: Option<PathBuf>,
    blocked: Option<PathBuf>,
    /// `notify` — whether a desktop banner is wanted alongside the chime.
    banner: bool,
    /// `sound` — whether *any* noise is wanted. Distinguishes "no sound asked
    /// for" from "asked for and could not be delivered", which is the
    /// difference between staying quiet and falling back to the bell.
    wanted: bool,
}

impl Sounds {
    fn resolve(cfg: &Config) -> Sounds {
        let base = Sounds { banner: cfg.notify, wanted: cfg.sound, ..Sounds::default() };
        if !cfg.sound {
            return base;
        }
        // An explicit path is the whole answer: one file, both alerts, no
        // searching. That is also how you turn the two chimes back into one.
        if !cfg.sound_path.trim().is_empty() {
            let p = PathBuf::from(config::expand_tilde(cfg.sound_path.trim()));
            // A sound_path that does not exist is a typo, not a request for
            // silence: fall through to the search rather than going quiet.
            if p.is_file() {
                return Sounds { player: player(), done: Some(p.clone()), blocked: Some(p), ..base };
            }
        }
        Sounds {
            player: player(),
            done: find(&["done", "notification"]),
            blocked: find(&["blocked", "request", "notification"]),
            ..base
        }
    }

    fn path(&self, a: Alert) -> Option<&PathBuf> {
        match a {
            Alert::Done => self.done.as_ref(),
            Alert::Blocked => self.blocked.as_ref(),
        }
    }
}

/// `~/.config/flokr/sounds/<stem>.<ext>`, first match wins.
///
/// A drop-in directory rather than bytes in the binary: flokr ships no audio,
/// and a sound you chose yourself is the only one you will not come to hate.
pub fn sounds_dir() -> PathBuf {
    config::dir().join("sounds")
}

fn find(stems: &[&str]) -> Option<PathBuf> {
    let dir = sounds_dir();
    for stem in stems {
        for ext in EXTS {
            let p = dir.join(format!("{stem}.{ext}"));
            if p.is_file() {
                return Some(p);
            }
        }
    }
    // Nothing of yours, so fall back to something the OS already ships. Not a
    // choice, just a floor, and one you silence with `sound = false`.
    let stock: &[&str] = if cfg!(target_os = "macos") {
        &[
            "/System/Library/Sounds/Glass.aiff",
            "/System/Library/Sounds/Ping.aiff",
            "/System/Library/Sounds/Submarine.aiff",
            "/System/Library/Sounds/Hero.aiff",
        ]
    } else {
        &[
            "/usr/share/sounds/freedesktop/stereo/complete.oga",
            "/usr/share/sounds/freedesktop/stereo/bell.oga",
            "/usr/share/sounds/freedesktop/stereo/message.oga",
            "/usr/share/sounds/alsa/Front_Center.wav",
        ]
    };
    stock.iter().map(PathBuf::from).find(|p| p.is_file())
}

/// The first audio player on `PATH`, looked up once.
fn player() -> Option<String> {
    let want: &[&str] = if cfg!(target_os = "macos") {
        &["afplay"]
    } else {
        // Order is deliberate: the ones that handle every extension first,
        // and `aplay` (wav only) last.
        &["paplay", "pw-play", "ffplay", "mpv", "aplay"]
    };
    if let Some(c) = want.iter().find(|c| on_path(c)) {
        return Some(c.to_string());
    }
    // `PATH` is whatever the shell that launched this pane happened to export,
    // and a sidebar respawned by tmux can inherit a very short one. These are
    // where the players actually live, so look there before giving up.
    let abs: &[&str] = if cfg!(target_os = "macos") {
        &["/usr/bin/afplay"]
    } else {
        &["/usr/bin/paplay", "/usr/bin/pw-play", "/usr/bin/ffplay", "/usr/bin/mpv", "/usr/bin/aplay"]
    };
    abs.iter().find(|p| std::path::Path::new(p).is_file()).map(|p| p.to_string())
}

fn on_path(cmd: &str) -> bool {
    let Ok(path) = std::env::var("PATH") else { return false };
    path.split(':').any(|d| !d.is_empty() && std::path::Path::new(d).join(cmd).is_file())
}

/// Deliver alerts, one batch at a time, forever.
fn serve(sounds: Sounds, rx: Receiver<(Alert, String)>) {
    let mut kids: Vec<Child> = vec![];
    let mut last_sound: Option<Instant> = None;
    while let Ok(first) = rx.recv() {
        // Hold the door for the rest of the tick's alerts.
        std::thread::sleep(BURST);
        let mut batch = vec![first];
        while let Ok(m) = rx.try_recv() {
            batch.push(m);
        }
        reap(&mut kids);

        // One banner per reason, so "who" survives a small crowd and a big one
        // still reads at a glance.
        for a in [Alert::Blocked, Alert::Done] {
            let who: Vec<&str> = batch.iter().filter(|(k, _)| *k == a).map(|(_, w)| w.as_str()).collect();
            let line = match who.len() {
                0 => continue,
                n if n <= NAMES_MAX => a.one(&who.join(", ")),
                n => a.many(n),
            };
            if sounds.banner {
                if let Some(c) = banner(&line) {
                    kids.push(c);
                }
            }
        }

        // One sound for the batch, pitched at the most urgent thing in it.
        // Held back rather than dropped if the last one is still ringing: two
        // chimes on top of each other are mud, but a chime you never get is an
        // agent you never hear about.
        if let Some(a) = batch.iter().map(|(k, _)| *k).max() {
            if let Some(since) = last_sound.map(|t| t.elapsed()).filter(|e| *e < GAP) {
                std::thread::sleep(GAP - since);
            }
            // Stamped before the spawn is checked: a bell fallback is still a
            // noise that just happened, and two of those in the same 20ms is
            // the same mud as two overlapping chimes.
            let played = play(&sounds, a);
            last_sound = Some(Instant::now());
            if let Some(c) = played {
                kids.push(c);
            }
        }
    }
    reap(&mut kids);
}

/// Collect finished children.
///
/// Every alert spawns a process and a spawned child that is never waited on is
/// a zombie for the life of the session. At one notification a minute that is a
/// slow leak of process table entries out of a TUI that is meant to run for days.
fn reap(kids: &mut Vec<Child>) {
    kids.retain_mut(|c| !matches!(c.try_wait(), Ok(Some(_)) | Err(_)));
    // A player pointed at a huge file, or a banner the user never dismissed,
    // should not accumulate either. Past a sane crowd, take the oldest out.
    while kids.len() > 16 {
        let mut c = kids.remove(0);
        let _ = c.kill();
        let _ = c.wait();
    }
}

fn quiet(c: &mut Command) -> &mut Command {
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
}

/// A desktop banner, best effort.
fn banner(body: &str) -> Option<Child> {
    let mut c;
    if cfg!(target_os = "macos") {
        // The text arrives as `argv`, not spliced into the script source, so an
        // agent named `" & do shell script "…` is a name and nothing more.
        c = Command::new("osascript");
        c.args([
            "-e", "on run argv",
            "-e", "display notification (item 1 of argv) with title \"flokr\"",
            "-e", "end run",
            "--", body,
        ]);
    } else {
        c = Command::new("notify-send");
        c.args(["--app-name=flokr", "--", "flokr", body]);
    }
    quiet(&mut c).spawn().ok()
}

/// The chime. Falls back to the terminal bell when there is nothing to play it
/// with, which at least still makes a noise.
///
/// Every exit here that is not a spawned player rings the bell instead, because
/// the one outcome this must never have is the silent one: a missing player, a
/// sounds directory you emptied, a player that will not spawn, a codec it
/// refuses the moment it opens the file — all of those look identical from the
/// chair, and all of them mean an agent finished and nobody told you.
fn play(sounds: &Sounds, a: Alert) -> Option<Child> {
    if !sounds.wanted {
        return None;
    }
    let (Some(player), Some(path)) = (sounds.player.as_deref(), sounds.path(a)) else {
        bell();
        return None;
    };
    let mut c = Command::new(player);
    if player == "ffplay" {
        c.args(["-nodisp", "-autoexit", "-loglevel", "quiet"]);
    } else if player == "mpv" {
        c.args(["--no-video", "--really-quiet"]);
    }
    c.arg(path);
    let mut child = match quiet(&mut c).spawn() {
        Ok(child) => child,
        Err(_) => {
            bell();
            return None;
        }
    };
    // A player that started is not yet a player that made a sound: a codec it
    // will not open, or a file that is not really audio, is an instant
    // non-zero exit and total silence. Watch it just long enough to tell the
    // two apart — a real chime is still running well past this — and ring the
    // bell for the corpse. Bounded, and on the delivery thread, so the draw
    // loop never waits on it.
    let deadline = Instant::now() + STARTED;
    while Instant::now() < deadline {
        match child.try_wait() {
            Ok(Some(st)) if !st.success() => {
                bell();
                return None;
            }
            // Exited cleanly already: a very short sound, and a real one.
            Ok(Some(_)) => return None,
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(_) => return None,
        }
    }
    Some(child)
}

/// `BEL` down the controlling terminal.
///
/// Not the sidebar's own stdout: that is a ratatui frame, and a stray byte in
/// it is a corrupted screen. `/dev/tty` is the pane's pty, so tmux sees the
/// bell and passes it to whatever terminal is attached — the last resort, and
/// the only one that needs no file and no player on the box at all.
fn bell() {
    use std::io::Write;
    if let Ok(mut t) = std::fs::OpenOptions::new().write(true).open("/dev/tty") {
        let _ = t.write_all(b"\x07");
        let _ = t.flush();
    }
}

/// `flokr ding [done|blocked]` — hear exactly what an agent will sound like,
/// and see which file it came from, without waiting on one to finish.
pub fn test(cfg: &Config, which: &str) -> Result<(), String> {
    let a = match which {
        "" | "done" => Alert::Done,
        "blocked" | "needs" => Alert::Blocked,
        _ => return Err("ding [done|blocked]".into()),
    };
    let sounds = Sounds::resolve(cfg);
    println!("sounds dir  {}", sounds_dir().display());
    println!("sound       {}", if cfg.sound { "true" } else { "false — no chime will play" });
    println!("notify      {}", if cfg.notify { "true" } else { "false — no banner will show" });
    println!("player      {}", sounds.player.as_deref().unwrap_or("(none found — falling back to the terminal bell)"));
    if !cfg.sound_path.trim().is_empty() {
        let p = config::expand_tilde(cfg.sound_path.trim());
        let ok = if std::path::Path::new(&p).is_file() { "" } else { "  (missing — ignored)" };
        println!("sound_path  {p}{ok}");
    }
    match sounds.path(a) {
        Some(p) => println!("{:<11} {}", a.tag(), p.display()),
        None => println!("{:<11} (no sound: set sound_path, or drop {}.mp3 in the sounds dir)", a.tag(), a.tag()),
    }
    if !cfg.alerting() {
        println!("\nnotify = false and sound = false in config.toml — nothing would fire.");
    }
    let mut kids = vec![];
    if let Some(c) = play(&sounds, a) {
        kids.push(c);
    }
    if sounds.banner {
        if let Some(c) = banner(&a.one("test·agent")) {
            kids.push(c);
        }
    }
    // Outlive the chime: exiting here kills nothing, but afplay writing to a
    // terminal that has already gone is how a test ends up silent.
    for mut c in kids {
        let _ = c.wait();
    }
    Ok(())
}
