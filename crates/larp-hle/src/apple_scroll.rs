//! Convert high-resolution Windows wheel messages to discrete button
//! presses in the standard mouse layout. The PC layout and menu have their
//! own queues. Use the same 70 ms press and 40 ms gap as the PC layout.
use std::io;

const NOTCH: i32 = 120;
const MAX: i32 = 4 * NOTCH;
const PRESS: u64 = 70;
const GAP: u64 = 40;
const IDLE: u64 = 500;

#[derive(Default)]
pub(crate) struct Wheel {
    delta: i32,
    last: u64,
    held: u32,
    until: u64,
    next: u64,
}

impl Wheel {
    fn expire(&mut self, now: u64) {
        if now.saturating_sub(self.last) >= IDLE {
            self.delta = 0;
        }
    }

    pub(crate) fn push(&mut self, now: u64, delta: i32) {
        if delta == 0 {
            return;
        }
        self.expire(now);
        if (delta < 0) != (self.delta < 0) {
            self.delta = 0;
        }
        self.delta = self.delta.saturating_add(delta).clamp(-MAX, MAX);
        self.last = now;
    }

    /// Resolve the button once per notch. A change to radial mode in
    /// the middle of a pulse must not press a second button.
    pub(crate) fn buttons(
        &mut self,
        now: u64,
        captured: bool,
        separate: bool,
        resolve: impl FnOnce(i32) -> u32,
    ) -> u32 {
        if !captured {
            *self = Self::default();
            return 0;
        }
        self.expire(now);
        if now < self.until {
            return self.held;
        }
        if self.until != 0 {
            // Match the PC layout on late polls. Deliver the release
            // before another notch, even if both deadlines have passed.
            let released = if separate { now } else { self.until };
            self.next = released.saturating_add(GAP);
            self.until = 0;
            self.held = 0;
        }
        if now < self.next || self.delta.abs() < NOTCH {
            return 0;
        }
        let direction = self.delta.signum();
        self.delta -= direction * NOTCH;
        self.held = resolve(direction);
        self.until = now.saturating_add(PRESS);
        self.held
    }
}

/// Synthetic device check. Try every two-part split in both directions,
/// then a queued notch, the release gap and an interrupted capture.
pub(crate) fn verify() -> io::Result<u32> {
    let mut count = 0;
    for direction in [-1, 1] {
        let button = |sign: i32| if sign > 0 { 1 } else { 2 };
        let want = button(direction);
        for first in 0..NOTCH {
            let mut wheel = Wheel::default();
            wheel.push(0, direction * first);
            let partial = wheel.buttons(0, true, true, button);
            wheel.push(1, direction * (NOTCH - first));
            let pressed = wheel.buttons(1, true, true, button);
            wheel.push(2, direction * NOTCH * 2);
            if partial != 0
                || pressed != want
                || wheel.buttons(70, true, true, |_| 4) != want
                || wheel.buttons(71, true, true, button) != 0
                || wheel.buttons(110, true, true, button) != 0
                || wheel.buttons(111, true, true, button) != want
                || wheel.buttons(112, false, true, button) != 0
                || wheel.buttons(113, true, true, button) != 0
                || wheel.buttons(222, true, true, button) != 0
            {
                return Err(io::Error::other(
                    "Rosetta wheel pulse or capture reset differed",
                ));
            }
            count += 1;
        }
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_splits_yield_one_pulse_in_each_direction() {
        assert_eq!(verify().unwrap(), 240);
    }

    #[test]
    fn reversing_cancels_queued_momentum_and_partial_steps_expire() {
        let mut wheel = Wheel::default();
        let button = |sign: i32| if sign > 0 { 1 } else { 2 };
        wheel.push(10, 360);
        assert_eq!(wheel.buttons(10, true, true, button), 1);
        wheel.push(30, -40);
        assert_eq!(wheel.buttons(80, true, true, button), 0);
        assert_eq!(wheel.buttons(120, true, true, button), 0);
        wheel.push(121, -80);
        assert_eq!(wheel.buttons(121, true, true, button), 2);
        wheel.push(125, 95);
        assert_eq!(wheel.buttons(191, true, true, button), 0);
        wheel.push(625, 25);
        assert_eq!(wheel.buttons(625, true, true, button), 0);
        wheel.push(626, 95);
        assert_eq!(wheel.buttons(626, true, true, button), 1);
    }

    #[test]
    fn a_late_poll_releases_before_the_next_notch_in_either_direction() {
        for direction in [-1, 1] {
            for separate in [false, true] {
                let mut wheel = Wheel::default();
                let button = |sign: i32| if sign > 0 { 1 } else { 2 };
                let sample = |w: &mut Wheel, t| w.buttons(t, true, separate, button);
                wheel.push(10, direction * 240);
                assert_eq!(sample(&mut wheel, 10), button(direction));
                if separate {
                    assert_eq!(sample(&mut wheel, 190), 0);
                    assert_eq!(sample(&mut wheel, 229), 0);
                    assert_eq!(sample(&mut wheel, 230), button(direction));
                } else {
                    assert_eq!(sample(&mut wheel, 190), button(direction));
                }
            }
        }
    }

    #[test]
    fn queued_movement_is_bounded_and_cannot_resume_after_a_stall() {
        for amount in [i32::MIN, i32::MAX] {
            let mut wheel = Wheel::default();
            for _ in 0..100 {
                wheel.push(20, amount);
            }
            for i in 0..4 {
                let start = 20 + i * 110;
                assert_eq!(wheel.buttons(start, true, true, |_| 3), 3);
                assert_eq!(wheel.buttons(start + PRESS, true, true, |_| 3), 0);
            }
            assert_eq!(wheel.buttons(460, true, true, |_| 3), 0);
            wheel.push(500, amount);
            wheel.push(900, 0);
            assert_eq!(wheel.buttons(1000, true, true, |_| 3), 0);
        }
    }
}
