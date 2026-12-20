//! Manual analog LT / RT for the built-in PC keys. Inspired by PengVIn
//! proposals 78d41f35 and 374174d8. A scripted activity can look just like
//! a menu, so the player explicitly holds Z or X. No title-state probes,
//! synthetic presses, latched throttle or edits to the user's bindings.
use std::time::{Duration, Instant};

const FIRST_REPEAT: Duration = Duration::from_millis(350);
const REPEAT: Duration = Duration::from_millis(110);
const STEP: u8 = 5;
const NAME: &str = "key-pressure";

#[derive(Default)]
pub(super) struct Keys {
    levels: [Option<u8>; 2],
    held: [bool; 2],
    selected: usize,
    previous: i8,
    repeat_at: Option<Instant>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Change {
    Same,
    Display,
    Clear,
}

impl Keys {
    fn level(&self, axis: usize) -> u8 {
        self.levels[axis].unwrap_or(50)
    }

    fn update(&mut self, now: Instant, held: [bool; 2], adjust: i8) -> Change {
        let before = self.held;
        self.held = held;
        if !held.contains(&true) {
            self.previous = 0;
            self.repeat_at = None;
            return if before == held {
                Change::Same
            } else {
                Change::Clear
            };
        }

        // With both depressed the latest one wins. Releasing it selects
        // the remaining trigger without carrying key repeat across.
        if before != held {
            self.selected = usize::from(held[1] && (!held[0] || !before[1]));
            self.repeat_at = None;
        }
        let first = adjust != self.previous;
        self.previous = adjust;
        let mut changed = before != held;
        if adjust == 0 {
            self.repeat_at = None;
        } else if first || self.repeat_at.is_some_and(|t| now >= t) {
            let current = self.level(self.selected);
            let next = current
                .saturating_add_signed(adjust.signum() * STEP as i8)
                .clamp(STEP, 100);
            self.levels[self.selected] = Some(next);
            changed |= current != next;
            // Advance at most once a poll, even after a long pause.
            self.repeat_at = Some(now + if first { FIRST_REPEAT } else { REPEAT });
        }
        if changed {
            Change::Display
        } else {
            Change::Same
        }
    }

    fn apply(&self, direct: [f32; 2]) -> [f32; 2] {
        std::array::from_fn(|i| {
            if !self.held[i] {
                direct[i]
            } else {
                direct[i].max(f32::from(self.level(i)) / 100.0)
            }
        })
    }

    pub(super) fn release(&mut self) {
        if self.held.contains(&true) {
            self.held = [false; 2];
            self.previous = 0;
            self.repeat_at = None;
            larp_gpu::overlay::notice::clear(NAME);
        }
    }

    /// Called for the built-in layout only. The ordinary mouse buttons
    /// retain full authority. Shared trigger strength still applies later.
    pub(super) fn sample(
        &mut self,
        now: Instant,
        held: impl Fn(u8) -> bool,
        strength: f32,
    ) -> [f32; 2] {
        let pressed = [held(b'Z'), held(b'X')];
        let adjust = if pressed.contains(&true) {
            // Main +/- keys. The keypad pair belongs to aircraft throttle.
            i8::from(held(0xBB)) - i8::from(held(0xBD))
        } else {
            0
        };
        match self.update(now, pressed, adjust) {
            Change::Display => {
                let label = |i| if self.selected == i { ">" } else { " " };
                let value = |i| (f32::from(self.level(i)) * strength / 100.).round() as u32;
                let line = format!(
                    "{} LT (Z) {}%    {} RT (X) {}%",
                    label(0),
                    value(0),
                    label(1),
                    value(1)
                );
                larp_gpu::overlay::notice::status(NAME, &[&line, "- / + adjust the last key held"]);
            }
            Change::Clear => larp_gpu::overlay::notice::clear(NAME),
            Change::Same => {}
        }
        self.apply([u8::from(held(2)) as f32, u8::from(held(1)) as f32])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adjust_the_newest_trigger_and_never_latch_a_released_key() {
        let mut k = Keys::default();
        let t = Instant::now();
        let none = [0.; 2];
        let left = [true, false];
        let both = [true; 2];
        assert_eq!(k.update(t, left, -1), Change::Display);
        assert_eq!(k.apply(none), [0.45, 0.0]);
        assert_eq!(k.update(t, both, -1), Change::Display);
        assert_eq!(k.update(t + FIRST_REPEAT, both, -1), Change::Same);
        assert_eq!(k.apply(none), [0.45, 0.50]);
        k.update(t, both, 0);
        k.update(t, both, 1);
        assert_eq!(k.apply(none), [0.45, 0.55]);
        assert_eq!(k.apply([1., 0.]), [1., 0.55]);
        k.update(t, left, 1);
        assert_eq!(k.apply(none), [0.45, 0.]);
        assert_eq!(k.update(t, [false; 2], 0), Change::Clear);
        assert_eq!(k.update(t, [false; 2], 0), Change::Same);
        assert_eq!(k.apply(none), none);
        k.update(t, [false, true], 0);
        assert_eq!(k.apply(none), [0., 0.55]);
    }

    #[test]
    fn a_tap_is_one_step_and_a_missed_poll_never_jumps_to_full() {
        let mut k = Keys::default();
        let t = Instant::now();
        let rt = [false, true];
        k.update(t, rt, 1);
        assert_eq!(
            k.update(t + FIRST_REPEAT - Duration::from_millis(1), rt, 1),
            Change::Same
        );
        k.update(t + FIRST_REPEAT, rt, 1);
        assert_eq!(k.level(1), 60);
        k.update(t + Duration::from_secs(5), rt, 1);
        assert_eq!(k.level(1), 65);
        for sign in [-1, 1] {
            for _ in 0..30 {
                k.update(t, rt, 0);
                k.update(t, rt, sign);
            }
            assert_eq!(k.level(1), if sign < 0 { 5 } else { 100 });
        }
    }
}
