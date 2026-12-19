//! Count Streamline's existing state samples between log messages. A single
//! 1x observation can follow a menu or a focus change (VODKA PRs #3726 and
//! #1502). These counters never drive recovery or estimate displayed FPS.

use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// Called only for a filled state. Ignore invalid status and zero counts.
pub(super) fn reading(enabled: bool, status: u32, presented: u32) -> Option<u32> {
    (enabled && status == 0 && presented > 0).then_some(presented)
}

#[test]
fn filled_states_use_the_presented_count_even_under_memory_pressure() {
    assert_eq!(reading(true, 0, 4), Some(4));
    assert_eq!(reading(true, 0, 1), Some(1));
    assert_eq!(reading(true, 1, 4), None);
    assert_eq!(reading(true, 0, 0), None);
    assert_eq!(reading(false, 0, 1), None);
}

pub(super) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    crate::perf_flags::env_bool(&ON, "LARP_FG_REPORT", "Streamline sample counts")
}

/// One snapshot at report time, not a claim about the whole interval.
pub(crate) fn foreground() -> Option<bool> {
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    let mut pid = 0;
    // SAFETY: the OS owns the window and writes into our local process id.
    unsafe {
        let window = GetForegroundWindow();
        if window.is_invalid() || GetWindowThreadProcessId(window, Some(&mut pid)) == 0 {
            return None;
        }
    }
    Some(pid == std::process::id())
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Counts {
    pub total: u32,
    pub single: u32,
}

pub(super) struct Window {
    last: Option<Instant>,
    counts: Counts,
}

impl Window {
    pub(super) const fn new() -> Self {
        Self {
            last: None,
            counts: Counts {
                total: 0,
                single: 0,
            },
        }
    }

    pub(super) fn observe(&mut self, now: Instant, presented: Option<u32>) -> Option<Counts> {
        if let Some(n) = presented.filter(|&n| n > 0) {
            self.counts.total = self.counts.total.saturating_add(1);
            self.counts.single = self.counts.single.saturating_add(u32::from(n == 1));
        }
        if self
            .last
            .is_some_and(|last| now.duration_since(last) < Duration::from_secs(10))
        {
            return None;
        }
        self.last = Some(now);
        Some(std::mem::take(&mut self.counts))
    }
}

#[test]
fn only_successful_positive_samples_enter_each_report_once() {
    let mut window = Window::new();
    let now = Instant::now();
    assert_eq!(
        window.observe(now, Some(1)),
        Some(Counts {
            total: 1,
            single: 1
        })
    );
    for sample in [None, Some(0), Some(1), Some(4), Some(3)] {
        assert!(
            window
                .observe(now + Duration::from_secs(9), sample)
                .is_none()
        );
    }
    assert_eq!(
        window.observe(now + Duration::from_secs(10), Some(2)),
        Some(Counts {
            total: 4,
            single: 1
        })
    );
    assert_eq!(
        window.observe(now + Duration::from_secs(45), None),
        Some(Counts::default())
    );
}
