//! Additional host controller samples between ordinary input passes.
//! Keyboard, pointer, scripted and vibration processing keep their own clocks.
use super::{Duration, Hub, Instant, POLL};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Activity {
    /// No physical pad or a conflicting input, menu, or focus change.
    Pause,
    /// The controller can be read again but has returned to rest.
    Rest,
    /// A controller is in use after the game's dead zones.
    Held,
}

pub(super) fn classify(present: bool, clear: bool, moving: bool) -> Activity {
    match (present, clear, moving) {
        (true, true, true) => Activity::Held,
        (true, true, false) => Activity::Rest,
        _ => Activity::Pause,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Rate {
    step: Duration,
}

pub(super) fn parse(live: bool, value: Option<&str>) -> Option<Rate> {
    if !live {
        return None;
    }
    let ms = match value?.trim() {
        "4" => 4,
        "2" => 2,
        _ => return None,
    };
    Some(Rate {
        step: Duration::from_millis(ms),
    })
}

impl Rate {
    pub(super) fn history(self) -> usize {
        let slots = POLL.as_millis() / self.step.as_millis();
        super::HISTORY * slots as usize
    }
}

#[derive(Default)]
struct Burst {
    last: Option<Instant>,
}

impl Burst {
    fn recent(&mut self, now: Instant, sample: Activity) -> bool {
        match sample {
            Activity::Pause => self.last = None,
            Activity::Held => self.last = Some(now),
            Activity::Rest => {}
        }
        self.last
            .is_some_and(|at| now.saturating_duration_since(at) < Duration::from_secs(1))
    }
}

/// Skip a late slot. A delayed timer must never trigger a burst of catch-up
/// reads or postpone the ordinary pass to collect a missed sample.
fn on_time(elapsed: Duration, due: Duration, step: Duration) -> bool {
    elapsed >= due && elapsed < due + step / 2 && elapsed < POLL
}

fn wait(start: Instant, due: Duration) {
    let remaining = due.saturating_sub(start.elapsed());
    if !remaining.is_zero() {
        std::thread::sleep(remaining);
    }
}

fn allowed() -> bool {
    !super::f10_open()
        && !larp_gpu::pipeline::holding_input()
        && !super::KBM_ACTIVITY.load(super::Ordering::Relaxed)
        && matches!(
            super::last_input(),
            Some(super::LastInput::Pad | super::LastInput::PlayStationPad)
        )
        && super::host::focused()
        && crate::mouselook::menu_or_paused().is_none()
}

pub(super) fn run(
    hub: &Hub,
    rate: Rate,
    mut sample: Activity,
    focus: &mut super::focus::Guard,
) -> ! {
    let mut burst = Burst::default();
    loop {
        let start = Instant::now();
        if burst.recent(start, sample) {
            let mut due = rate.step;
            while due < POLL {
                wait(start, due);
                if !on_time(start.elapsed(), due, rate.step) || !allowed() {
                    burst.last = None;
                    break;
                }
                if !burst.recent(Instant::now(), hub.poll(focus, true)) {
                    break;
                }
                due += rate.step;
            }
            wait(start, POLL);
        } else {
            std::thread::sleep(POLL);
        }
        sample = hub.poll(focus, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripted_sources_and_unlisted_rates_retain_the_original_clock() {
        for value in [
            None,
            Some("8"),
            Some("0"),
            Some("on"),
            Some("1"),
            Some("3"),
            Some("0.5"),
        ] {
            assert!(parse(true, value).is_none());
        }
        for (text, n) in [("4", 2), ("2", 4)] {
            assert!(parse(false, Some(text)).is_none());
            let rate = parse(true, Some(text)).unwrap();
            assert_eq!(rate.step * n, POLL);
            assert_eq!(rate.history(), super::super::HISTORY * n as usize);
        }
    }

    #[test]
    fn only_a_live_controller_starts_or_extends_a_burst() {
        let base = Instant::now();
        let mut burst = Burst::default();
        let at = |ms| base + Duration::from_millis(ms);
        assert!(!burst.recent(base, Activity::Rest));
        assert!(burst.recent(base, classify(true, true, true)));
        assert!(burst.recent(at(999), classify(true, true, false)));
        assert!(!burst.recent(at(1000), Activity::Rest));
        assert!(burst.recent(at(1001), Activity::Held));
        assert!(burst.recent(at(1500), Activity::Held));
        assert!(burst.recent(at(2300), Activity::Rest));
        for (present, clear) in [(true, false), (false, true), (false, false)] {
            assert!(burst.recent(at(2400), Activity::Held));
            assert!(!burst.recent(at(2401), classify(present, clear, true)));
            assert!(!burst.recent(at(2402), Activity::Rest));
        }
    }

    #[test]
    fn oversleeping_skips_work_instead_of_catching_up() {
        for step in [2, 4] {
            let d = Duration::from_millis(step);
            let mut due = d;
            while due < POLL {
                assert!(!on_time(due - Duration::from_micros(1), due, d));
                assert!(on_time(due, due, d));
                assert!(on_time(due + d / 2 - Duration::from_micros(1), due, d));
                assert!(!on_time(due + d / 2, due, d));
                assert!(!on_time(POLL, due, d));
                due += d;
            }
            assert_eq!(due, POLL);
        }
    }
}
