//! Shiraz 2.6: the low RAM guard. When the PC's free RAM runs low, the layer
//! gives back its own disposable decoded bytes and takes the NVIDIA driver's
//! shader cache out of its working set.
//!
//! In the 2.5 log on a 32 GB laptop, free RAM fell to 262 MB at one point
//! (the process's resident memory went from about 15 GB to 21 GB in under
//! a minute, with its committed memory flat), and for the next two minutes
//! frames waited about 0.35 s on the GPU every few seconds. The card's
//! memory was over its budget then, as it is all session, so part of it
//! lives in the PC's RAM. Causeway has no in-memory inflate cache (Shiraz's
//! decoded zlib working set); its disposable decoded bytes are the store's
//! pending writer queue (`super::store::release_queued_bytes`), which can be
//! decoded again from the disk.
//!
//! The jump itself was in memory the process maps but has not committed,
//! and the largest such mapping on an NVIDIA card is the driver's shader
//! cache (DXCache). "Use spare RAM" keeps that cache in the working set
//! (`LARP_DRIVER_CACHE_TRIM=0`) so pipelines build from it without reading
//! the disk, and nothing took it out again however low free RAM got. Under
//! [`LOW_MB`] it is now taken out once
//! ([`larp_gpu::trim_driver_cache_for_low_ram`]): its pages stay in the
//! system's file cache, so a pipeline that needs them reads them back from
//! RAM, not the disk, while the system can use them for the game first.
//!
//! Checked after a streaming read finishes, at most once per [`EVERY_MS`];
//! once given back, not again for [`AGAIN_MS`]. `LARP_LOW_RAM_GUARD=0`
//! turns it off.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;

/// Free RAM under this gives the cache back.
const LOW_MB: u64 = 1536;
/// How often free RAM is looked at.
const EVERY_MS: u64 = 2_000;
/// The least time between two give-backs.
const AGAIN_MS: u64 = 30_000;

static LOOKED_AT_MS: AtomicU64 = AtomicU64::new(0);
static GAVE_AT_MS: AtomicU64 = AtomicU64::new(0);

fn since_start_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    u64::try_from(START.get_or_init(Instant::now).elapsed().as_millis()).unwrap_or(u64::MAX).max(1)
}

fn switched_on(asked: Option<&str>) -> bool {
    !asked.map(str::trim).is_some_and(|v| v == "0" || v.eq_ignore_ascii_case("off"))
}

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = switched_on(std::env::var("LARP_LOW_RAM_GUARD").ok().as_deref());
        tracing::info!(
            on,
            low_mb = LOW_MB,
            "dstorage: low RAM guard: when the PC's free RAM is low, the layer gives back its decoded data cache \
             and takes the driver's shader cache out of its working set (LARP_LOW_RAM_GUARD=0 turns it off)"
        );
        on
    })
}

/// Whether to give back: free RAM (`free_mb`) is low and the last give-back
/// was long enough ago.
fn due(free_mb: u64, now_ms: u64, gave_at_ms: u64) -> bool {
    free_mb < LOW_MB && (gave_at_ms == 0 || now_ms.saturating_sub(gave_at_ms) >= AGAIN_MS)
}

/// After a streaming read finishes.
pub(super) fn check() {
    let now = since_start_ms();
    let looked = LOOKED_AT_MS.load(Relaxed);
    if now.saturating_sub(looked) < EVERY_MS || LOOKED_AT_MS.compare_exchange(looked, now, Relaxed, Relaxed).is_err() {
        return;
    }
    if !on() {
        return;
    }
    let Some(free_mb) = free_ram_mb() else { return };
    if !due(free_mb, now, GAVE_AT_MS.load(Relaxed)) {
        return;
    }
    GAVE_AT_MS.store(now, Relaxed);
    let freed = super::store::release_queued_bytes();
    tracing::info!(
        pc_ram_free_mb = free_mb,
        freed_mb = freed >> 20,
        "dstorage: low RAM guard: the PC's free RAM is low, the layer gave back its decoded data cache \
         and takes the driver's shader cache out of its working set"
    );
    larp_gpu::trim_driver_cache_for_low_ram(free_mb);
}

#[cfg(windows)]
fn free_ram_mb() -> Option<u64> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut mem = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: `dwLength` is initialized to the struct size and Windows fills the buffer.
    (unsafe { GlobalMemoryStatusEx(&mut mem) } != 0).then_some(mem.ullAvailPhys >> 20)
}

#[cfg(not(windows))]
fn free_ram_mb() -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn low_ram_guard_gives_back_only_when_ram_is_low_and_not_too_often() {
        // Plenty of free RAM: nothing.
        assert!(!due(8_000, 10_000, 0));
        // Low free RAM: give back.
        assert!(due(262, 10_000, 0));
        // Given back 10 s ago: wait.
        assert!(!due(262, 20_000, 10_000));
        // 30 s on: again.
        assert!(due(262, 40_000, 10_000));
        assert!(switched_on(None));
        assert!(!switched_on(Some(" off ")));
        assert!(!switched_on(Some("0")));
        assert!(switched_on(Some("1")));
    }
}
