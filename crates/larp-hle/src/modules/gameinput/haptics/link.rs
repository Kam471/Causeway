//! Bluetooth input-report link-rate probe, stall watch, and auto-recovery.
//!
//! When a wireless DualSense delivers input reports far below its nominal rate
//! (or stalls repeatedly), Bluetooth actuator streaming can congest the link
//! and add seconds of input lag. This state machine measures the actual report
//! rate over a 2 s window, watches for 150 ms stalls during playback, parks
//! wireless haptics on slow or stalled links, and re-probes every 10 s so a
//! link that clears up recovers live without restarting the game.
//!
//! If no input reports are seen on the handle at all within 4 s, the probe
//! reports [`Verdict::Unseen`] and skips gating rather than blocking a valid
//! link whose driver does not expose input reports on the output handle.
//!
//! `LARP_DS_BT_MIN_RATE`: minimum rate in Hz (default `100`, `0` disables,
//! clamped `0..=1000`).

use std::sync::OnceLock;
use std::time::{Duration, Instant};

pub(in super::super) const DEFAULT_MIN_HZ: u32 = 100;
pub(in super::super) const MAX_MIN_HZ: u32 = 1000;
pub(in super::super) const PROBE_SPAN: Duration = Duration::from_secs(2);
pub(in super::super) const PROBE_OVERDUE: Duration = Duration::from_secs(4);
pub(in super::super) const STALL_THRESHOLD: Duration = Duration::from_millis(150);
pub(in super::super) const STALL_LIMIT: u32 = 3;
pub(in super::super) const RECHECK: Duration = Duration::from_secs(10);

/// Parses `LARP_DS_BT_MIN_RATE` (default 100 Hz, 0 disables, clamped 0..=1000).
pub(in super::super) fn parse_min_rate(raw: Option<&str>) -> u32 {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        None => DEFAULT_MIN_HZ,
        Some(s) => match s.parse::<u32>() {
            Ok(v) => v.min(MAX_MIN_HZ),
            Err(_) => DEFAULT_MIN_HZ,
        },
    }
}

/// Configured minimum Bluetooth link rate in Hz, read once.
pub(in super::super) fn min_rate() -> u32 {
    static MIN: OnceLock<u32> = OnceLock::new();
    *MIN.get_or_init(|| parse_min_rate(std::env::var("LARP_DS_BT_MIN_RATE").ok().as_deref()))
}

/// Result of the 2 s Bluetooth report-rate probe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in super::super) enum Verdict {
    /// Still gathering samples.
    Pending,
    /// Measured rate meets or exceeds the minimum (or gating is disabled).
    Fast(u32),
    /// Measured rate is below the minimum threshold.
    Slow(u32),
    /// No input reports were observed before [`PROBE_OVERDUE`]; do not gate.
    Unseen,
}

/// Measures the input-report rate over [`PROBE_SPAN`].
#[derive(Clone, Copy, Debug)]
pub(in super::super) struct Check {
    min_hz: u32,
    opened_at: Instant,
    first_report: Option<Instant>,
    count: u64,
    verdict: Verdict,
}

impl Check {
    pub(in super::super) fn new(min_hz: u32, now: Instant) -> Self {
        Self {
            min_hz: min_hz.min(MAX_MIN_HZ),
            opened_at: now,
            first_report: None,
            count: 0,
            verdict: Verdict::Pending,
        }
    }

    pub(in super::super) fn reset(&mut self, now: Instant) {
        self.opened_at = now;
        self.first_report = None;
        self.count = 0;
        self.verdict = Verdict::Pending;
    }

    pub(in super::super) fn verdict(&self) -> Verdict {
        self.verdict
    }

    pub(in super::super) fn measured_hz(&self) -> Option<u32> {
        match self.verdict {
            Verdict::Fast(hz) | Verdict::Slow(hz) => Some(hz),
            Verdict::Pending | Verdict::Unseen => None,
        }
    }

    /// Records one received input report and returns the updated verdict.
    pub(in super::super) fn note_report(&mut self, now: Instant) -> Verdict {
        if self.first_report.is_none() {
            self.first_report = Some(now);
            self.count = 1;
            return self.verdict;
        }
        self.count = self.count.saturating_add(1);
        self.poll(now)
    }

    /// Advances the probe clock without a new report and returns the verdict.
    pub(in super::super) fn poll(&mut self, now: Instant) -> Verdict {
        if self.verdict != Verdict::Pending {
            return self.verdict;
        }
        let Some(first) = self.first_report else {
            if now.saturating_duration_since(self.opened_at) >= PROBE_OVERDUE {
                self.verdict = Verdict::Unseen;
            }
            return self.verdict;
        };
        let elapsed = now.saturating_duration_since(first);
        if elapsed < PROBE_SPAN {
            return Verdict::Pending;
        }
        let secs = elapsed.as_secs_f64();
        // `count - 1` intervals span `first..=now`.
        let intervals = self.count.saturating_sub(1);
        let hz = if secs > 0.0 {
            (intervals as f64 / secs).round().clamp(0.0, u32::MAX as f64) as u32
        } else {
            0
        };
        self.verdict = if self.min_hz == 0 || hz >= self.min_hz {
            Verdict::Fast(hz)
        } else {
            Verdict::Slow(hz)
        };
        self.verdict
    }
}

/// Watches an active Bluetooth link for repeated [`STALL_THRESHOLD`] gaps and
/// parks streaming for [`RECHECK`] before allowing live auto-recovery.
#[derive(Clone, Copy, Debug)]
pub(in super::super) struct Watch {
    last_report: Option<Instant>,
    stalls: u32,
    parked_until: Option<Instant>,
}

impl Default for Watch {
    fn default() -> Self {
        Self::new()
    }
}

impl Watch {
    pub(in super::super) fn new() -> Self {
        Self {
            last_report: None,
            stalls: 0,
            parked_until: None,
        }
    }

    pub(in super::super) fn reset(&mut self) {
        self.last_report = None;
        self.stalls = 0;
        self.parked_until = None;
    }

    #[cfg(test)]
    pub(in super::super) fn stalls(&self) -> u32 {
        self.stalls
    }

    pub(in super::super) fn is_parked(&self, now: Instant) -> bool {
        self.parked_until.is_some_and(|until| now < until)
    }

    /// Parks the link until `now + RECHECK`.
    pub(in super::super) fn park(&mut self, now: Instant) {
        self.parked_until = Some(now + RECHECK);
        self.stalls = 0;
        self.last_report = None;
    }

    /// Returns `true` once when a park window has elapsed and resets state so
    /// the caller can start a fresh probe.
    pub(in super::super) fn take_recheck_ready(&mut self, now: Instant) -> bool {
        if self.parked_until.is_some_and(|until| now >= until) {
            self.reset();
            return true;
        }
        false
    }

    /// Records an input report while streaming. Returns `true` if the stall
    /// limit was just reached and the link should be parked.
    pub(in super::super) fn note_report(&mut self, now: Instant) -> bool {
        if self.is_parked(now) {
            return false;
        }
        if let Some(prev) = self.last_report {
            let gap = now.saturating_duration_since(prev);
            if gap >= STALL_THRESHOLD {
                self.stalls = self.stalls.saturating_add(1);
                if self.stalls >= STALL_LIMIT {
                    self.park(now);
                    return true;
                }
            } else {
                self.stalls = 0;
            }
        }
        self.last_report = Some(now);
        false
    }

    /// Checks whether ongoing silence constitutes a stall. Returns `true` if
    /// the stall limit was just reached and the link should be parked.
    pub(in super::super) fn poll(&mut self, now: Instant) -> bool {
        if self.is_parked(now) {
            return false;
        }
        let Some(prev) = self.last_report else {
            return false;
        };
        if now.saturating_duration_since(prev) >= STALL_THRESHOLD {
            self.stalls = self.stalls.saturating_add(1);
            // Advance baseline so one continuous pause counts once per threshold.
            self.last_report = Some(now);
            if self.stalls >= STALL_LIMIT {
                self.park(now);
                return true;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn min_rate_parses_default_zero_and_clamps() {
        assert_eq!(parse_min_rate(None), 100);
        assert_eq!(parse_min_rate(Some("")), 100);
        assert_eq!(parse_min_rate(Some("  ")), 100);
        assert_eq!(parse_min_rate(Some("invalid")), 100);
        assert_eq!(parse_min_rate(Some("-5")), 100);
        assert_eq!(parse_min_rate(Some("0")), 0);
        assert_eq!(parse_min_rate(Some(" 250 ")), 250);
        assert_eq!(parse_min_rate(Some("1000")), 1000);
        assert_eq!(parse_min_rate(Some("5000")), 1000);
    }

    #[test]
    fn check_reports_fast_at_or_above_min_rate() {
        let start = Instant::now();
        let mut check = Check::new(100, start);
        assert_eq!(check.poll(start + Duration::from_secs(1)), Verdict::Pending);
        // 250 Hz: one report every 4 ms for 2 s (501 reports, 500 intervals).
        let mut last = Verdict::Pending;
        for i in 0..=500 {
            last = check.note_report(start + Duration::from_millis(i * 4));
        }
        assert_eq!(last, Verdict::Fast(250));
        assert_eq!(check.measured_hz(), Some(250));
        assert_eq!(check.verdict(), Verdict::Fast(250));
    }

    #[test]
    fn check_reports_slow_below_min_rate() {
        let start = Instant::now();
        let mut check = Check::new(100, start);
        // 50 Hz: one report every 20 ms for 2 s (101 reports, 100 intervals).
        let mut last = Verdict::Pending;
        for i in 0..=100 {
            last = check.note_report(start + Duration::from_millis(i * 20));
        }
        assert_eq!(last, Verdict::Slow(50));
        assert_eq!(check.measured_hz(), Some(50));
    }

    #[test]
    fn check_zero_min_rate_always_passes_with_measured_hz() {
        let start = Instant::now();
        let mut check = Check::new(0, start);
        let mut last = Verdict::Pending;
        for i in 0..=20 {
            last = check.note_report(start + Duration::from_millis(i * 100));
        }
        assert_eq!(last, Verdict::Fast(10));
    }

    #[test]
    fn check_returns_unseen_when_no_reports_arrive_before_overdue() {
        let start = Instant::now();
        let mut check = Check::new(100, start);
        assert_eq!(check.poll(start + Duration::from_millis(3999)), Verdict::Pending);
        assert_eq!(check.poll(start + PROBE_OVERDUE), Verdict::Unseen);
        assert_eq!(check.measured_hz(), None);
    }

    #[test]
    fn watch_parks_after_three_stalls_and_recovers_after_recheck() {
        let start = Instant::now();
        let mut watch = Watch::new();
        assert!(!watch.note_report(start));
        // Stall 1 (150 ms gap).
        assert!(!watch.note_report(start + Duration::from_millis(150)));
        assert_eq!(watch.stalls(), 1);
        // Healthy report clears stall count.
        assert!(!watch.note_report(start + Duration::from_millis(154)));
        assert_eq!(watch.stalls(), 0);
        // Three consecutive stalls trigger park.
        let mut t = start + Duration::from_millis(304);
        assert!(!watch.note_report(t));
        assert_eq!(watch.stalls(), 1);
        t += Duration::from_millis(160);
        assert!(!watch.note_report(t));
        assert_eq!(watch.stalls(), 2);
        t += Duration::from_millis(200);
        assert!(watch.note_report(t));
        assert!(watch.is_parked(t));
        assert!(watch.is_parked(t + RECHECK - Duration::from_millis(1)));
        assert!(!watch.take_recheck_ready(t + RECHECK - Duration::from_millis(1)));
        assert!(watch.take_recheck_ready(t + RECHECK));
        assert!(!watch.is_parked(t + RECHECK));
        assert_eq!(watch.stalls(), 0);
    }

    #[test]
    fn watch_poll_detects_continuous_silence_and_parks() {
        let start = Instant::now();
        let mut watch = Watch::new();
        assert!(!watch.note_report(start));
        assert!(!watch.poll(start + Duration::from_millis(149)));
        assert!(!watch.poll(start + Duration::from_millis(150)));
        assert_eq!(watch.stalls(), 1);
        assert!(!watch.poll(start + Duration::from_millis(300)));
        assert_eq!(watch.stalls(), 2);
        assert!(watch.poll(start + Duration::from_millis(450)));
        assert!(watch.is_parked(start + Duration::from_millis(450)));
    }
}
