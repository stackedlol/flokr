//! Memory pressure, read off the kernel the way the CPU meter is.
//!
//! The CPU graph says how hard the swarm is driving the machine; this says how
//! close it is to the wall. Five harnesses each holding a language server, a
//! test runner and a browser is the one thing that stops a laptop dead without
//! a single core going flat out, and a graph of the cores never shows it.
//!
//! One number, 0..=1, sampled on the CPU meter's own beat: macOS hands the page
//! counters over `host_statistics64` and Linux has them in `/proc/meminfo`, and
//! both cost microseconds. Anywhere else [`load`] finds nothing and the sidebar
//! draws no gauge rather than a flat lie.

/// The share of physical memory in use right now, 0..=1. `None` where flokr
/// has no way to ask.
pub fn load() -> Option<f32> {
    sys::load()
}

/// macOS: Activity Monitor's "memory used" — app memory, wired, and what the
/// compressor is holding — over `hw.memsize`.
///
/// The free and inactive pages are left out on purpose: the kernel keeps file
/// cache in inactive pages and hands them back the moment anything asks, so
/// counting them is how a machine with everything to spare reads as full.
#[cfg(target_os = "macos")]
mod sys {
    use std::sync::OnceLock;

    type KernReturn = i32;
    type MachPort = u32;
    type Natural = u32;

    extern "C" {
        fn mach_host_self() -> MachPort;
        fn host_statistics64(host: MachPort, flavor: i32, out: *mut u32, count: *mut Natural) -> KernReturn;
        fn sysctlbyname(
            name: *const u8,
            oldp: *mut u8,
            oldlenp: *mut usize,
            newp: *const u8,
            newlen: usize,
        ) -> i32;
    }

    const HOST_VM_INFO64: i32 = 4;
    /// `vm_statistics64` is 152 bytes, which the call counts in `integer_t`.
    /// It is read back as words rather than as a struct, since the only
    /// fields wanted sit at fixed word offsets and the struct has grown at
    /// its tail across releases without moving them.
    const WORDS: usize = 38;
    const ACTIVE: usize = 1;
    const WIRED: usize = 3;
    const COMPRESSOR: usize = 32;
    const KERN_SUCCESS: KernReturn = 0;

    fn host() -> MachPort {
        static HOST: OnceLock<MachPort> = OnceLock::new();
        *HOST.get_or_init(|| unsafe { mach_host_self() })
    }

    /// One `u64` sysctl, by name. Both values wanted here are fixed for the
    /// life of the machine, so each is asked for once.
    fn sysctl_u64(name: &str) -> Option<u64> {
        let mut key = name.as_bytes().to_vec();
        key.push(0);
        let mut val: u64 = 0;
        let mut len = size_of::<u64>();
        // SAFETY: `key` is NUL-terminated, `val` is `len` bytes of writable
        // memory, and no new value is being set.
        let rc = unsafe {
            sysctlbyname(key.as_ptr(), &mut val as *mut u64 as *mut u8, &mut len, std::ptr::null(), 0)
        };
        (rc == 0 && len == size_of::<u64>()).then_some(val)
    }

    fn total() -> Option<u64> {
        static TOTAL: OnceLock<Option<u64>> = OnceLock::new();
        *TOTAL.get_or_init(|| sysctl_u64("hw.memsize").filter(|v| *v > 0))
    }

    fn page() -> Option<u64> {
        static PAGE: OnceLock<Option<u64>> = OnceLock::new();
        *PAGE.get_or_init(|| sysctl_u64("hw.pagesize").filter(|v| *v > 0))
    }

    pub fn load() -> Option<f32> {
        let (total, page) = (total()?, page()?);
        let mut words = [0u32; WORDS];
        let mut count: Natural = WORDS as Natural;
        // SAFETY: `words` holds `count` integer_t and the kernel writes at
        // most that many, shrinking `count` if it has fewer to give.
        let rc = unsafe { host_statistics64(host(), HOST_VM_INFO64, words.as_mut_ptr(), &mut count) };
        if rc != KERN_SUCCESS || (count as usize) <= COMPRESSOR {
            return None;
        }
        let pages = words[ACTIVE] as u64 + words[WIRED] as u64 + words[COMPRESSOR] as u64;
        Some(((pages * page) as f64 / total as f64).clamp(0.0, 1.0) as f32)
    }
}

/// Linux: `MemTotal` less `MemAvailable`, which is the kernel's own estimate
/// of what could be handed to a new process without swapping.
#[cfg(target_os = "linux")]
mod sys {
    pub fn load() -> Option<f32> {
        let text = std::fs::read_to_string("/proc/meminfo").ok()?;
        let field = |key: &str| -> Option<u64> {
            text.lines()
                .find(|l| l.starts_with(key))
                .and_then(|l| l.split_whitespace().nth(1))
                .and_then(|v| v.parse().ok())
        };
        let total = field("MemTotal:").filter(|t| *t > 0)?;
        let avail = field("MemAvailable:")?;
        Some((1.0 - avail as f64 / total as f64).clamp(0.0, 1.0) as f32)
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod sys {
    pub fn load() -> Option<f32> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reading_is_a_share_or_nothing_at_all() {
        // Whatever the platform, a number here is a fraction of the machine.
        if let Some(v) = load() {
            assert!((0.0..=1.0).contains(&v));
            // A machine running this test has something in memory.
            assert!(v > 0.0);
        }
    }
}
