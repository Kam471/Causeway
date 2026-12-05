//! A warning in the log when Windows is almost out of commit (logging only).
//!
//! When commit runs out, allocations fail in the whole process: larp's own
//! report comes only at the failure (`larp-hle` `xmem`, the commit limit
//! reached), and a failure elsewhere ends the run with no word of it. A
//! thread reads the PC's figures every 5 s; under the floor
//! (`LARP_LOW_COMMIT_MB`, default 2048; `0` off) it says so once a run, with
//! what to do, and ends.
//!
//! The figure is `GlobalMemoryStatusEx`'s `ullAvailPageFile`: what may still
//! be committed under the current limit, without what a page file may still
//! grow by, so with a growing page file it can warn early. Ported from
//! Causeway `host/low_commit.rs` (from Darner, GPL-3.0); the on-screen
//! notice is left out.

use std::time::Duration;

/// How often the figures are read.
const EVERY: Duration = Duration::from_secs(5);
/// The floor, when no switch names one.
const FLOOR_MB: u64 = 2048;

/// The floor a switch's value names, in bytes; not a number: the default. Pure.
fn floor_of(mb: Option<&str>) -> u64 {
    mb.and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(FLOOR_MB).saturating_mul(1 << 20)
}

/// Whether `free_commit` is under `floor` (a floor of 0 is never reached). Pure.
fn low(free_commit: u64, floor: u64) -> bool {
    floor > 0 && free_commit < floor
}

/// Physical memory free and what is left to commit, in bytes.
fn figures() -> Option<(u64, u64)> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    // SAFETY: plain data the call fills in.
    let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
    // SAFETY: a sized structure.
    (unsafe { GlobalMemoryStatusEx(&mut m) } != 0).then_some((m.ullAvailPhys, m.ullAvailPageFile))
}

/// Starts the watch once (nothing with `LARP_LOW_COMMIT_MB=0`).
pub(crate) fn start() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let floor = floor_of(std::env::var("LARP_LOW_COMMIT_MB").ok().as_deref());
        if floor == 0 {
            return;
        }
        let watch = move || {
            loop {
                if let Some((free_physical, free_commit)) = figures()
                    && low(free_commit, floor)
                {
                    tracing::warn!(
                        free_commit_mb = free_commit >> 20,
                        free_physical_mb = free_physical >> 20,
                        floor_mb = floor >> 20,
                        "Windows is almost out of commit: allocations may fail and the run end; make the page file larger (48-64 GB) or lower texture quality (LARP_LOW_COMMIT_MB; 0 off)"
                    );
                    return;
                }
                std::thread::sleep(EVERY);
            }
        };
        if let Err(e) = std::thread::Builder::new().name("larp-low-commit".into()).spawn(watch) {
            tracing::debug!(error = %e, "low commit watch: no thread");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{FLOOR_MB, floor_of, low};

    #[test]
    fn the_floor_is_the_switch_or_the_default() {
        assert_eq!(floor_of(None), FLOOR_MB << 20);
        assert_eq!(floor_of(Some("x")), FLOOR_MB << 20);
        assert_eq!(floor_of(Some(" 512 ")), 512 << 20);
        assert_eq!(floor_of(Some("0")), 0);
    }

    #[test]
    fn under_the_floor_is_low_and_zero_is_off() {
        assert!(low(1 << 30, 2 << 30));
        assert!(!low(3 << 30, 2 << 30));
        assert!(!low(0, 0));
    }
}
