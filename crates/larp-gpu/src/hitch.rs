//! Long-frame diagnostics (`LARP_HITCH_MS`).
//!
//! Adapted from vodka 360e65a (skuza-oss), whose notes credit recompdev/tequila.
//! Places that can hold up a frame add the time they waited to a slot; when
//! the present that ends a frame came `LARP_HITCH_MS` (default 65) or more
//! after the one before, the slots are said with the frame. Slots overlap
//! (threads wait at the same time, waits nest): they are not summed and not
//! taken from the frame's time. `LARP_HITCH_MS=0` turns it off: nothing is
//! counted and nothing is said.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

pub(crate) const PRESENT: usize = 0;
pub(crate) const DLSSFG: usize = 1;
pub(crate) const PREP: usize = 2;
pub(crate) const GPU_WAIT: usize = 3;
pub(crate) const FRAME_WAIT: usize = 4;
pub(crate) const PSO_WAIT: usize = 5;
const SLOTS: usize = 6;

static US: [AtomicU64; SLOTS] = [const { AtomicU64::new(0) }; SLOTS];
static DRAWN_BEFORE: AtomicU64 = AtomicU64::new(0);

/// The threshold in microseconds; 0 is off.
pub(crate) fn threshold_us() -> u64 {
    static THRESHOLD: OnceLock<u64> = OnceLock::new();
    *THRESHOLD.get_or_init(|| threshold_from(std::env::var("LARP_HITCH_MS").ok().as_deref()))
}

fn threshold_from(value: Option<&str>) -> u64 {
    value.and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(65).saturating_mul(1000)
}

/// Adds `us` microseconds waited to `slot`.
#[inline]
pub(crate) fn note_us(slot: usize, us: u64) {
    // Reflex's CPU-load policy reads its per-frame waits independently of
    // the hitch diagnostics' gate (Tequila v0.5.0, adapted).
    crate::reflex::note_wait(slot, us);
    if us > 0 && threshold_us() != 0 {
        US[slot].fetch_add(us, Ordering::Relaxed);
    }
}

/// Whether the interval of `dt_us` between two presents is a hitch.
fn is_hitch(dt_us: u32, threshold: u64) -> bool {
    threshold > 0 && u64::from(dt_us) >= threshold
}

/// A slot under this many microseconds is treated as no layer wait for
/// [`is_unattributed`] (rounded log values of 0.0-0.1 ms are noise).
const UNATTRIBUTED_UNDER_US: u64 = 5_000;

/// Whether every slot is under [`UNATTRIBUTED_UNDER_US`]: a frame over the
/// threshold no layer slot accounts for (title, driver or streaming stall).
fn is_unattributed(slots: &[u64; SLOTS]) -> bool {
    slots.iter().all(|&us| us < UNATTRIBUTED_UNDER_US)
}

/// `LARP_HITCH_UNATTRIBUTED` (default on; `0`/`off`/`false`/`no` restores
/// the old line without the `unattributed` field).
fn unattributed_from(value: Option<&str>) -> bool {
    match value.map(str::trim) {
        None | Some("") => true,
        Some(v) => !matches!(v.to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"),
    }
}

fn unattributed_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = unattributed_from(std::env::var("LARP_HITCH_UNATTRIBUTED").ok().as_deref());
        crate::said_switch(
            "LARP_HITCH_UNATTRIBUTED",
            on,
            "long-frame diagnostics: a hitch whose every slot is under 5 ms is marked unattributed",
        )
    })
}

/// A frame was presented `dt_us` after the one before: says the slots if
/// that was a hitch, and starts them again.
pub(crate) fn frame(dt_us: u32) {
    let threshold = threshold_us();
    if threshold == 0 {
        return;
    }
    let slots = US.each_ref().map(|c| c.swap(0, Ordering::Relaxed));
    let drawn = crate::draw::drawn();
    let draws = drawn.saturating_sub(DRAWN_BEFORE.swap(drawn, Ordering::Relaxed));
    let detail = crate::host::hitch_detail::enabled().map(|t| t.take());
    if is_hitch(dt_us, threshold) && !crate::pipeline::holding_input() {
        let ms = |slot: usize| format!("{:.1}", slots[slot] as f64 / 1e3);
        if unattributed_on() {
            let unattributed = is_unattributed(&slots);
            tracing::warn!(
                dt_ms = format_args!("{:.1}", f64::from(dt_us) / 1e3),
                present_ms = ms(PRESENT),
                dlssfg_ms = ms(DLSSFG),
                prep_ms = ms(PREP),
                gpu_wait_ms = ms(GPU_WAIT),
                frame_wait_ms = ms(FRAME_WAIT),
                pso_wait_ms = ms(PSO_WAIT),
                draws,
                making = crate::pipeline::making(),
                unattributed,
                "hitch: frame interval over the threshold (LARP_HITCH_MS; the times overlap across threads)"
            );
        } else {
            tracing::warn!(
                dt_ms = format_args!("{:.1}", f64::from(dt_us) / 1e3),
                present_ms = ms(PRESENT),
                dlssfg_ms = ms(DLSSFG),
                prep_ms = ms(PREP),
                gpu_wait_ms = ms(GPU_WAIT),
                frame_wait_ms = ms(FRAME_WAIT),
                pso_wait_ms = ms(PSO_WAIT),
                draws,
                making = crate::pipeline::making(),
                "hitch: frame interval over the threshold (LARP_HITCH_MS; the times overlap across threads)"
            );
        }
        if let Some(sample) = detail {
            let [lock, setup, refresh, send, queue] = sample.phases;
            tracing::warn!(
                dt_ms = format_args!("{:.1}", f64::from(dt_us) / 1e3),
                submit_lock_ms = format_args!("{lock:.2}"),
                prep_setup_ms = format_args!("{setup:.2}"),
                prep_refresh_ms = format_args!("{refresh:.2}"),
                prep_send_ms = format_args!("{send:.2}"),
                async_submit_ms = format_args!("{queue:.2}"),
                sync_submit_ms = format_args!("{:.2}", sample.synchronous_ms),
                relay_wait_ms = format_args!("{:.2}", sample.relay_ms),
                top_relay_reason = sample.largest_reason,
                top_relay_ms = format_args!("{:.2}", sample.largest_ms),
                "submission detail for long frame"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{SLOTS, is_unattributed, is_hitch, threshold_from, unattributed_from};

    #[test]
    fn the_threshold_defaults_to_65_ms_and_zero_is_off() {
        assert_eq!(threshold_from(None), 65_000);
        assert_eq!(threshold_from(Some(" 40 ")), 40_000);
        assert_eq!(threshold_from(Some("x")), 65_000);
        assert_eq!(threshold_from(Some("0")), 0);
    }

    #[test]
    fn an_interval_at_the_threshold_is_a_hitch_unless_off() {
        assert!(!is_hitch(64_999, 65_000));
        assert!(is_hitch(65_000, 65_000));
        assert!(!is_hitch(u32::MAX, 0));
    }

    #[test]
    fn a_hitch_with_every_slot_under_five_ms_is_unattributed() {
        let mut slots = [0u64; SLOTS];
        assert!(is_unattributed(&slots));
        slots[super::PREP] = 4_999;
        slots[super::GPU_WAIT] = 1_000;
        assert!(is_unattributed(&slots));
        slots[super::GPU_WAIT] = 5_000;
        assert!(!is_unattributed(&slots));
        let mut slots = [0u64; SLOTS];
        slots[super::PRESENT] = 124_700;
        assert!(!is_unattributed(&slots));
    }

    #[test]
    fn the_unattributed_switch_defaults_on_and_turns_off_only_explicitly() {
        for off in ["0", "off", " OFF ", "false", "no", "No"] {
            assert!(!unattributed_from(Some(off)), "{off:?} stays off");
        }
        for on in [None, Some(""), Some("1"), Some("on"), Some("true"), Some("yes"), Some("junk")] {
            assert!(unattributed_from(on), "{on:?} is on");
        }
    }
}
