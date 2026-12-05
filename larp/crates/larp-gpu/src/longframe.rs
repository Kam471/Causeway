//! One line for each frame that took longer than `LARP_LONG_FRAME_MS`.
//!
//! The review of the 15:56 session (`victory-rig\ds\log-review-report.md`)
//! found 13 in-world frames of half a second or more and nothing in the log
//! that named their cause. The frame line keeps only each five-second
//! window's longest gap, and what it prints is a per-second average; a
//! single 2 s frame between two ordinary ones leaves no trace but the
//! longest figure. This module samples the state at every present and, when
//! the gap from the present before passes the threshold, writes one `info`
//! line with what changed across it: draws, the pipelines made (by workers
//! and by the title's own threads), the card's use against the layer's
//! target and the pools that hold it, the title's streamed memory, and the
//! allocations the title and the layer made. It also says how long the
//! present itself took and the longest blocking wait for the card in the
//! interval, so a stall in our copy or in a fence is told from one in the
//! title's own work.
//!
//! `LARP_LONG_FRAME_MS=0` writes nothing, as before; unset is 250 ms, and a
//! number sets the threshold (an hour at most). The switch is read once.

use std::sync::Mutex;
use std::time::Duration;

/// The state the per-frame line reports, sampled at a present.
#[derive(Clone, Copy)]
struct Sample {
    draws: u64,
    made: u64,
    loaded: u64,
    title_made: u64,
    host_objects: u64,
    host_bytes: u64,
    wc: Option<[u64; 5]>,
    streamed: Option<[u64; 3]>,
    longest_wait_us: u64,
}

/// The sample before this present's, once there is one.
static LAST: Mutex<Option<Sample>> = Mutex::new(None);

/// The threshold in milliseconds from the switch's value: 250 when unset,
/// `None` for 0 and for anything that is not a number. Pure.
fn threshold_ms(value: Option<&str>) -> Option<u64> {
    match value {
        None => Some(250),
        Some(text) => match text.trim().parse::<u64>() {
            Ok(0) => None,
            Ok(ms) => Some(ms.min(3_600_000)),
            Err(_) => None,
        },
    }
}

/// The threshold, read once (`LARP_LONG_FRAME_MS`).
fn threshold() -> Option<Duration> {
    static ONCE: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();
    ONCE.get_or_init(|| {
        let value = std::env::var("LARP_LONG_FRAME_MS").ok();
        let threshold = threshold_ms(value.as_deref());
        if threshold.is_none() && value.as_deref().is_some_and(|v| v.trim() != "0") {
            tracing::warn!(
                value = ?value,
                "LARP_LONG_FRAME_MS: not a number of milliseconds; no long-frame line is written"
            );
        }
        threshold
    })
    .map(Duration::from_millis)
}

/// The figures the line diffs and prints, read without locks of the title's
/// (the write-combined heap's and the streamed memory's counters are plain
/// reads; the layer's own are atomics).
fn sample() -> Sample {
    let pipelines = crate::pipeline::host_counts();
    let host = crate::made::totals();
    Sample {
        draws: crate::draw::drawn(),
        made: pipelines[0],
        loaded: pipelines[1],
        title_made: crate::pipeline::title_made(),
        host_objects: host[0],
        host_bytes: host[1],
        wc: crate::wcdemand::totals(),
        streamed: crate::pager::streamed_now(),
        longest_wait_us: crate::cardwait::take_longest().as_micros().min(u128::from(u64::MAX)) as u64,
    }
}

/// A frame was presented `gap` after the one before, and this present took
/// `present` of that: write the line if the gap passes the threshold. Called
/// at every present, so that the sample and the counters are the ones of the
/// frame before the long one.
pub(crate) fn note(gap: Duration, present: Duration) {
    let Some(threshold) = threshold() else { return };
    let now = sample();
    let before = {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        last.replace(now)
    };
    let Some(before) = before else { return };
    if gap < threshold {
        return;
    }
    let ms = u64::try_from(gap.as_millis()).unwrap_or(u64::MAX);
    let present_ms = u64::try_from(present.as_millis()).unwrap_or(u64::MAX);
    let draws = now.draws.saturating_sub(before.draws);
    let made = now.made.saturating_sub(before.made);
    let loaded = now.loaded.saturating_sub(before.loaded);
    let by_title = now.title_made.saturating_sub(before.title_made);
    let host_objects = now.host_objects.saturating_sub(before.host_objects);
    let host_mb = now.host_bytes.saturating_sub(before.host_bytes) as f64 / 1e6;
    let (wc_commits, wc_decommits, wc_refused, wc_committed) = match (before.wc, now.wc) {
        (Some(before), Some(now)) => (
            now[3].saturating_sub(before[3]),
            now[4].saturating_sub(before[4]),
            now[2],
            now[0] >> 20,
        ),
        _ => (0, 0, 0, 0),
    };
    let write_combined = match now.wc {
        Some(_) => format!(
            "the title's write-combined heap: {wc_committed} MB committed, {wc_commits} commits, {wc_decommits} \
             decommits, {wc_refused} refused since the start"
        ),
        None => "the title's write-combined heap: committed whole".to_owned(),
    };
    let streamed = match now.streamed {
        Some([used, budget, committed]) => format!(
            "streamed memory: {} of {} MB in use, {} MB of its arena committed",
            used >> 20,
            budget >> 20,
            committed >> 20
        ),
        None => "streamed memory: the title's pager is not served by the layer's allocator".to_owned(),
    };
    let wait = now.longest_wait_us / 1000;
    let card = match crate::cardmem::figures() {
        Some(f) => format!(
            "the card: {} of {} MB in use (its target {}; {})",
            f.used >> 20,
            f.budget >> 20,
            f.target() >> 20,
            if f.used > f.target() { "over it" } else { "under it" }
        ),
        None => "the card: the system reports no figures".to_owned(),
    };
    let pools = crate::hostmem::card_pools_text();
    let making = crate::pipeline::host_counts();
    tracing::info!(
        gap_ms = ms,
        present_ms,
        frame = crate::frame::current(),
        draws,
        pipelines_made = made,
        pipelines_loaded = loaded,
        pipelines_by_title = by_title,
        pipelines_making = making[2],
        pipelines_waiting = making[3],
        host_objects,
        host_mb,
        wc_commits,
        wc_decommits,
        wc_refused,
        streamed_used_mb = now.streamed.map_or(0, |s| s[0] >> 20),
        streamed_budget_mb = now.streamed.map_or(0, |s| s[1] >> 20),
        longest_wait_ms = wait,
        "a long frame: {ms} ms between presents, of which this present took {present_ms} ms; {draws} draws; \
         pipelines: {made} made ({by_title} by the title's threads), {loaded} loaded from a blob, {} being made now, \
         {} queued and not made; host objects made: {host_objects} ({host_mb:.1} MB); {write_combined}; {streamed}; \
         the longest wait for the card: {wait} ms; {card}; {pools}",
        making[2],
        making[3],
    );
}

#[cfg(test)]
mod tests {
    use super::threshold_ms;

    /// Unset is 250 ms, 0 and a bad value are off, a number is itself (an
    /// hour at most).
    #[test]
    fn the_threshold_is_250_ms_unless_the_switch_says_otherwise() {
        assert_eq!(threshold_ms(None), Some(250));
        assert_eq!(threshold_ms(Some("0")), None);
        assert_eq!(threshold_ms(Some(" 500 ")), Some(500));
        assert_eq!(threshold_ms(Some("nope")), None);
        assert_eq!(threshold_ms(Some("999999999")), Some(3_600_000));
    }
}
