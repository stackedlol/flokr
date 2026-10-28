mod cli;
mod config;
mod cpu;
mod dagr;
mod favicon;
mod graph;
mod hello;
mod icons;
mod mem;
mod notify;
mod sidebar;
mod status;
mod pick;
mod snapshot;
mod swarm;
mod tmux;
mod usage;

fn main() {
    crash_log();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(e) = cli::run(args) {
        eprintln!("flokr: {e}");
        std::process::exit(1);
    }
}

/// Leave a note when flokr dies on a panic.
///
/// The sidebar lives in a tmux pane that closes the moment its process exits,
/// so whatever the panic printed is gone before anyone can read it — a sidebar
/// that "just crashed" left nothing behind to say why. This appends the same
/// message, with the command line and a stamp, to `crash.log` beside the
/// config first; the default hook still prints it, and `panic = "abort"` still
/// aborts after.
fn crash_log() {
    let prior = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        use std::io::Write;
        let path = config::dir().join("crash.log");
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
            let args: Vec<String> = std::env::args().skip(1).collect();
            let _ = writeln!(
                f,
                "{} flokr {} (v{}) {info}\n{}",
                stamp(),
                args.join(" "),
                env!("CARGO_PKG_VERSION"),
                std::backtrace::Backtrace::force_capture()
            );
        }
        prior(info);
    }));
}

/// Now, as `2026-09-22T20:46:34Z`. Civil-from-days, so no clock crate.
fn stamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let (days, rem) = ((secs / 86400) as i64, secs % 86400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}
