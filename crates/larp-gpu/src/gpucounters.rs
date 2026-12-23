//! Opt-in background Windows GPU adapter/process memory counter monitor
//! (`LARP_GPU_COUNTERS=1`).
//!
//! Ported from Shiraz `d3066a25` (GPL-3.0-or-later). Disabled by default
//! (zero overhead, no thread spawned). When enabled with `LARP_GPU_COUNTERS=1`,
//! polls Windows PDH GPU memory counters every 10 s on a background thread,
//! logs other apps' VRAM usage every 30 s, and warns immediately whenever
//! other apps exceed `300 MiB`.

use std::sync::Once;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const POLL_EVERY: Duration = Duration::from_secs(10);
const LOG_EVERY: Duration = Duration::from_secs(30);
const OTHER_WARN_BYTES: u64 = 300 << 20;

fn parse_enabled(value: Option<&str>) -> bool {
    value.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"))
}

fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| parse_enabled(std::env::var("LARP_GPU_COUNTERS").ok().as_deref()))
}

/// Pure formatting/warning decision for one GPU counter sample.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Notice {
    None,
    Info,
    Warn,
}

fn classify_sample(other_bytes: u64, elapsed_since_log: Duration, warned: bool) -> Notice {
    if other_bytes > OTHER_WARN_BYTES {
        if !warned || elapsed_since_log >= LOG_EVERY {
            Notice::Warn
        } else {
            Notice::None
        }
    } else if elapsed_since_log >= LOG_EVERY {
        Notice::Info
    } else {
        Notice::None
    }
}

/// Starts the opt-in background poll thread once (called from the per-second meter).
pub(crate) fn second() {
    if !enabled() {
        return;
    }
    static STARTED: Once = Once::new();
    STARTED.call_once(|| {
        tracing::info!(
            poll_s = POLL_EVERY.as_secs(),
            log_s = LOG_EVERY.as_secs(),
            warn_mib = OTHER_WARN_BYTES >> 20,
            "gpu counters: background Windows GPU VRAM counter monitor enabled (LARP_GPU_COUNTERS=1)"
        );
        let spawned = std::thread::Builder::new()
            .name("larp-gpu-counters".into())
            .spawn(run);
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "gpu counters: monitor thread did not start");
        }
    });
}

fn run() {
    use windows_sys::Win32::System::Performance::{
        PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_LARGE, PdhAddEnglishCounterW, PdhCloseQuery,
        PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW,
    };

    const PDH_MORE_DATA: u32 = 0x8000_07D2;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    fn read_counter_sum(counter: *mut std::ffi::c_void, own_pid_tag: Option<&str>) -> Option<(u64, u64)> {
        let mut buf_size: u32 = 0;
        let mut item_count: u32 = 0;
        // SAFETY: first call queries the required buffer size.
        let status = unsafe {
            PdhGetFormattedCounterArrayW(
                counter,
                PDH_FMT_LARGE,
                &mut buf_size,
                &mut item_count,
                std::ptr::null_mut(),
            )
        };
        if status != PDH_MORE_DATA || buf_size == 0 {
            return None;
        }
        let words = (buf_size as usize).div_ceil(size_of::<u64>());
        let mut backing = vec![0u64; words];
        let ptr = backing.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
        // SAFETY: aligned buffer of at least `buf_size` bytes.
        let status = unsafe {
            PdhGetFormattedCounterArrayW(counter, PDH_FMT_LARGE, &mut buf_size, &mut item_count, ptr)
        };
        if status != 0 {
            return None;
        }
        let items = unsafe { std::slice::from_raw_parts(ptr, item_count as usize) };
        let (mut total, mut own) = (0u64, 0u64);
        for item in items {
            let value = unsafe { item.FmtValue.Anonymous.largeValue };
            if value <= 0 {
                continue;
            }
            let bytes = value as u64;
            total = total.saturating_add(bytes);
            if let Some(tag) = own_pid_tag
                && !item.szName.is_null()
            {
                let mut len = 0usize;
                // SAFETY: NUL-terminated wide string owned by `backing`.
                while unsafe { *item.szName.add(len) } != 0 {
                    len += 1;
                }
                let name = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(item.szName, len) });
                if name.starts_with(tag) {
                    own = own.saturating_add(bytes);
                }
            }
        }
        Some((total, own))
    }

    let mut query: *mut std::ffi::c_void = std::ptr::null_mut();
    // SAFETY: local PDH query handle.
    if unsafe { PdhOpenQueryW(std::ptr::null(), 0, &mut query) } != 0 {
        tracing::warn!("gpu counters: PdhOpenQueryW failed; stopping monitor");
        return;
    }
    struct QueryGuard(*mut std::ffi::c_void);
    impl Drop for QueryGuard {
        fn drop(&mut self) {
            unsafe { PdhCloseQuery(self.0) };
        }
    }
    let _guard = QueryGuard(query);

    let mut adapter_counter: *mut std::ffi::c_void = std::ptr::null_mut();
    let mut process_counter: *mut std::ffi::c_void = std::ptr::null_mut();
    let adapter_path = wide(r"\GPU Adapter Memory(*)\Dedicated Usage");
    let process_path = wide(r"\GPU Process Memory(*)\Dedicated Usage");
    // SAFETY: valid query and NUL-terminated English counter paths.
    let ok_adapter = unsafe { PdhAddEnglishCounterW(query, adapter_path.as_ptr(), 0, &mut adapter_counter) } == 0;
    let ok_process = unsafe { PdhAddEnglishCounterW(query, process_path.as_ptr(), 0, &mut process_counter) } == 0;
    if !ok_adapter && !ok_process {
        tracing::warn!("gpu counters: no GPU memory PDH counters available; stopping monitor");
        return;
    }

    let own_tag = format!("pid_{}_", std::process::id());
    let mut last_log = Instant::now() - LOG_EVERY;
    let warned = AtomicBool::new(false);
    loop {
        if unsafe { PdhCollectQueryData(query) } == 0 {
            let adapter_total = if ok_adapter {
                read_counter_sum(adapter_counter, None).map(|(t, _)| t)
            } else {
                None
            };
            let process_pair = if ok_process {
                read_counter_sum(process_counter, Some(&own_tag))
            } else {
                None
            };
            let (own_bytes, other_bytes) = match (adapter_total, process_pair) {
                (Some(total), Some((_, own))) => (own, total.saturating_sub(own)),
                (None, Some((total, own))) => (own, total.saturating_sub(own)),
                (Some(total), None) => (0, total),
                (None, None) => (0, 0),
            };
            let mb = |b: u64| b >> 20;
            let notice = classify_sample(other_bytes, last_log.elapsed(), warned.load(Ordering::Relaxed));
            match notice {
                Notice::Warn => {
                    warned.store(true, Ordering::Relaxed);
                    last_log = Instant::now();
                    tracing::warn!(
                        other_mib = mb(other_bytes),
                        own_mib = mb(own_bytes),
                        "gpu counters: other apps using {} MiB VRAM (threshold {} MiB)",
                        mb(other_bytes),
                        OTHER_WARN_BYTES >> 20
                    );
                }
                Notice::Info => {
                    warned.store(false, Ordering::Relaxed);
                    last_log = Instant::now();
                    tracing::info!(
                        other_mib = mb(other_bytes),
                        own_mib = mb(own_bytes),
                        "gpu counters: other apps using {} MiB VRAM (own {} MiB)",
                        mb(other_bytes),
                        mb(own_bytes)
                    );
                }
                Notice::None => {
                    if other_bytes <= OTHER_WARN_BYTES {
                        warned.store(false, Ordering::Relaxed);
                    }
                }
            }
        }
        std::thread::sleep(POLL_EVERY);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_counters_switch_is_opt_in_only() {
        for off in [None, Some(""), Some("0"), Some("off"), Some("false"), Some("no")] {
            assert!(!parse_enabled(off), "{off:?}");
        }
        for on in [Some("1"), Some(" on "), Some("TRUE"), Some("yes")] {
            assert!(parse_enabled(on), "{on:?}");
        }
    }

    #[test]
    fn classify_sample_warns_immediately_over_300_mib_and_logs_every_30s() {
        let low = 100 << 20;
        let high = 301 << 20;
        assert_eq!(classify_sample(low, Duration::from_secs(10), false), Notice::None);
        assert_eq!(classify_sample(low, Duration::from_secs(30), false), Notice::Info);
        // Immediate warning when crossing 300 MiB even inside the 30s window.
        assert_eq!(classify_sample(high, Duration::from_secs(5), false), Notice::Warn);
        // Once warned, wait 30s before repeating.
        assert_eq!(classify_sample(high, Duration::from_secs(10), true), Notice::None);
        assert_eq!(classify_sample(high, Duration::from_secs(30), true), Notice::Warn);
    }
}
