//! CPU load, read off the kernel's own tick counters.
//!
//! The sidebar watches agents; this watches what the agents are doing to the
//! machine. Half a dozen harnesses compiling, running tests and burning tokens
//! is the whole point of a swarm, and the one thing the roster never says is
//! how much of the box is left — so the bottom of the agents panel carries a
//! gotop-style graph of it.
//!
//! Sampling is a counter read, not a subprocess: `top -l 2` sleeps a second to
//! produce its own number and `ps` sums a decaying per-process average, and the
//! sidebar redraws twelve times a second beside a tmux poll that already shells
//! out plenty. macOS hands the per-core tick array over `host_processor_info`
//! and Linux has it in `/proc/stat`; both cost microseconds and neither needs a
//! crate. Anywhere else [`Meter::tick`] finds nothing, the history stays empty,
//! and the sidebar draws no graph rather than a flat lie.

/// One core's tick counters at one instant. Absolute since boot, so a reading
/// on its own says nothing — usage is the difference between two of them.
#[derive(Clone, Copy, Default)]
pub struct Ticks {
    pub busy: u64,
    pub total: u64,
}

impl Ticks {
    /// Busy share of the interval between two readings, 0..=1.
    ///
    /// A counter that did not move means the core was asleep or the clock has
    /// not ticked yet, which is 0% either way rather than a division by zero.
    fn since(self, prev: Ticks) -> f32 {
        let span = self.total.saturating_sub(prev.total);
        if span == 0 {
            return 0.0;
        }
        (self.busy.saturating_sub(prev.busy) as f32 / span as f32).clamp(0.0, 1.0)
    }
}

/// Samples kept per core. The graph never shows more than one column of dots
/// per sample and the sidebar is a couple of dozen columns wide, so this is
/// already several screens of scrollback — it exists so a resize wider does not
/// start from an empty pane.
pub const HIST: usize = 256;

/// The rolling picture of the machine: the last reading, and what every core
/// has been doing since flokr started looking.
#[derive(Default)]
pub struct Meter {
    prev: Vec<Ticks>,
    /// One ring per core, newest last, each value 0..=1.
    hist: Vec<Vec<f32>>,
}

impl Meter {
    pub fn new() -> Meter {
        Meter::default()
    }

    /// A meter with a history already in it, for tests that need a shape to
    /// draw rather than whatever the machine happens to be doing.
    #[cfg(test)]
    pub fn seeded(hist: Vec<Vec<f32>>) -> Meter {
        Meter { prev: vec![Ticks::default(); hist.len()], hist }
    }

    /// Take one reading and fold it into the history.
    ///
    /// The first call only banks a baseline: usage is a difference, and there
    /// is nothing yet to take a difference from. Every call after it appends
    /// one sample per core.
    pub fn tick(&mut self) {
        let Some(now) = sample() else { return };
        if self.prev.len() != now.len() {
            // First reading, or the core count changed under us — which happens
            // on a VM that hot-plugs one. Start the history over rather than
            // pairing this core's counter with that one's.
            self.prev = now;
            self.hist = vec![vec![]; self.prev.len()];
            return;
        }
        for (i, t) in now.iter().enumerate() {
            let ring = &mut self.hist[i];
            ring.push(t.since(self.prev[i]));
            if ring.len() > HIST {
                ring.remove(0);
            }
        }
        self.prev = now;
    }

    /// How many cores the machine reported. Zero until the first reading, and
    /// on any platform with no backend here.
    pub fn cores(&self) -> usize {
        self.hist.len()
    }

    /// Samples banked so far. Nothing is drawn until there are two, since one
    /// point is not a line.
    pub fn depth(&self) -> usize {
        self.hist.first().map_or(0, Vec::len)
    }

    /// The machine as one number: the newest sample averaged over every core,
    /// 0..=1. This is the figure the header prints.
    pub fn load(&self) -> f32 {
        let last: Vec<f32> = self.hist.iter().filter_map(|h| h.last().copied()).collect();
        if last.is_empty() {
            return 0.0;
        }
        last.iter().sum::<f32>() / last.len() as f32
    }

    /// The history folded into at most `k` lines of at most `n` samples each,
    /// oldest sample first.
    ///
    /// Ten cores drawn as ten lines into twenty-six columns is a colour wash,
    /// so cores are bucketed into contiguous groups and each group plotted as
    /// its mean. Contiguous is not arbitrary: the kernel numbers the efficiency
    /// cores first on Apple silicon and keeps hyperthread siblings adjacent on
    /// x86, so the groups land on real halves of the machine rather than a
    /// shuffle of it.
    pub fn series(&self, k: usize, n: usize) -> Vec<Vec<f32>> {
        let cores = self.cores();
        if cores == 0 || n == 0 || k == 0 {
            return vec![];
        }
        let k = k.min(cores);
        (0..k)
            .map(|g| {
                // Split `cores` into `k` groups as evenly as they divide, the
                // remainder spread over the first groups rather than dumped on
                // the last one.
                let lo = g * cores / k;
                let hi = (g + 1) * cores / k;
                let group = &self.hist[lo..hi];
                let depth = self.depth();
                let start = depth.saturating_sub(n);
                (start..depth)
                    .map(|i| {
                        group.iter().map(|h| h.get(i).copied().unwrap_or(0.0)).sum::<f32>()
                            / group.len() as f32
                    })
                    .collect()
            })
            .collect()
    }
}

/// Every core's counters, right now. `None` where flokr has no way to ask.
fn sample() -> Option<Vec<Ticks>> {
    sys::sample()
}

/// macOS: the host's per-processor load array, straight out of the mach kernel.
///
/// `host_processor_info` hands back a freshly allocated array of four
/// `integer_t` per core — user, system, idle, nice ticks — which the caller
/// owns and has to hand back with `vm_deallocate`. Every symbol here lives in
/// libSystem, which every Rust binary on macOS already links, so this costs
/// nothing in the dependency tree.
#[cfg(target_os = "macos")]
mod sys {
    use super::Ticks;
    use std::sync::OnceLock;

    type KernReturn = i32;
    type MachPort = u32;
    type Natural = u32;

    extern "C" {
        fn mach_host_self() -> MachPort;
        fn host_processor_info(
            host: MachPort,
            flavor: i32,
            out_count: *mut Natural,
            out_info: *mut *mut i32,
            out_info_cnt: *mut Natural,
        ) -> KernReturn;
        fn vm_deallocate(target: MachPort, address: usize, size: usize) -> KernReturn;
        /// The mach name of our own task, which C spells `mach_task_self()` and
        /// which is a global, not a call.
        static mach_task_self_: MachPort;
    }

    const PROCESSOR_CPU_LOAD_INFO: i32 = 2;
    /// user, system, idle, nice — the four `CPU_STATE_*` slots per core.
    const STATES: usize = 4;
    const IDLE: usize = 2;
    const KERN_SUCCESS: KernReturn = 0;

    /// `mach_host_self` takes a reference on the host port every call, so it is
    /// taken once and kept rather than leaked once a second for an afternoon.
    fn host() -> MachPort {
        static HOST: OnceLock<MachPort> = OnceLock::new();
        *HOST.get_or_init(|| unsafe { mach_host_self() })
    }

    pub fn sample() -> Option<Vec<Ticks>> {
        let mut cores: Natural = 0;
        let mut info: *mut i32 = std::ptr::null_mut();
        let mut len: Natural = 0;
        // SAFETY: the three out-params are ours; the kernel fills `info` with an
        // allocation of `len` `integer_t` that we read and then release below.
        unsafe {
            if host_processor_info(host(), PROCESSOR_CPU_LOAD_INFO, &mut cores, &mut info, &mut len)
                != KERN_SUCCESS
                || info.is_null()
                || len as usize != cores as usize * STATES
            {
                return None;
            }
            let vals = std::slice::from_raw_parts(info, len as usize);
            let out = (0..cores as usize)
                .map(|i| {
                    let c = &vals[i * STATES..(i + 1) * STATES];
                    // The counters are unsigned and wrap through the sign bit
                    // of `integer_t` after a few weeks of uptime, so they are
                    // read back as u32 before they are widened.
                    let total: u64 = c.iter().map(|v| *v as u32 as u64).sum();
                    Ticks { busy: total - c[IDLE] as u32 as u64, total }
                })
                .collect();
            vm_deallocate(mach_task_self_, info as usize, len as usize * size_of::<i32>());
            Some(out)
        }
    }
}

/// Linux: `/proc/stat`, whose `cpuN` lines are the same counters in text.
#[cfg(target_os = "linux")]
mod sys {
    use super::Ticks;

    pub fn sample() -> Option<Vec<Ticks>> {
        let text = std::fs::read_to_string("/proc/stat").ok()?;
        let out: Vec<Ticks> = text
            .lines()
            // `cpu ` with no index is the aggregate of the lines below it, and
            // counting it would be counting the machine twice.
            .filter(|l| l.starts_with("cpu") && l.as_bytes().get(3).is_some_and(u8::is_ascii_digit))
            .map(|l| {
                let f: Vec<u64> = l.split_whitespace().skip(1).filter_map(|v| v.parse().ok()).collect();
                let total: u64 = f.iter().sum();
                // user, nice, system, idle, iowait, … — idle and iowait are the
                // two the core spent doing nothing anyone asked for.
                let idle: u64 = f.iter().skip(3).take(2).sum();
                Ticks { busy: total.saturating_sub(idle), total }
            })
            .collect();
        (!out.is_empty()).then_some(out)
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod sys {
    use super::Ticks;

    pub fn sample() -> Option<Vec<Ticks>> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meter(hist: Vec<Vec<f32>>) -> Meter {
        Meter::seeded(hist)
    }

    #[test]
    fn usage_is_the_difference_between_readings() {
        let prev = Ticks { busy: 100, total: 200 };
        // Half the interval's ticks were busy.
        assert_eq!(Ticks { busy: 150, total: 300 }.since(prev), 0.5);
        // A counter that never moved is an idle core, not a divide by zero.
        assert_eq!(prev.since(prev), 0.0);
    }

    #[test]
    fn a_first_reading_only_banks_a_baseline() {
        let mut m = Meter::new();
        m.tick();
        // Either the platform has no backend (nothing at all), or one reading
        // banked a baseline and no sample — never a sample off one reading.
        assert_eq!(m.depth(), 0);
    }

    #[test]
    fn cores_fold_into_groups_of_the_asked_for_size() {
        // Ten cores, four lines: 2/3/2/3 by the even split, remainder included.
        let m = meter((0..10).map(|c| vec![c as f32 / 10.0; 8]).collect());
        let s = m.series(4, 8);
        assert_eq!(s.len(), 4);
        assert!(s.iter().all(|line| line.len() == 8));
        // Group 0 is cores 0-1, whose mean is 0.05; the lines climb from there.
        assert!((s[0][0] - 0.05).abs() < 1e-6);
        assert!(s[0][0] < s[3][0]);
    }

    #[test]
    fn fewer_cores_than_lines_draws_one_line_each() {
        let m = meter(vec![vec![1.0; 4], vec![0.0; 4]]);
        assert_eq!(m.series(4, 4).len(), 2);
    }

    #[test]
    fn a_narrow_pane_takes_the_newest_samples() {
        let m = meter(vec![vec![0.1, 0.2, 0.3, 0.4]]);
        assert_eq!(m.series(1, 2)[0], vec![0.3, 0.4]);
    }

    #[test]
    fn an_empty_meter_draws_nothing() {
        let m = Meter::new();
        assert!(m.series(4, 20).is_empty());
        assert_eq!(m.load(), 0.0);
    }
}
