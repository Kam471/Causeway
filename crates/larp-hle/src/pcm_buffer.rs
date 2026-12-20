//! Whole-packet buffering for the optional Wine spatial-to-stereo mixer.
//! An empty WASAPI queue is observable. It does not tell us how many
//! samples the Core Audio callback missed, or whether a gap was audible.
//! Inspired by WinMac 9f4adbb9's Core Audio cushion.
use std::time::{Duration, Instant};

pub(crate) const FRAMES: usize = 256;
const PACKETS: usize = 10;
const PRIME: usize = 4;
const EXTRA: usize = 4; // about 21 ms at 48 kHz
const DEADLINE: Duration = Duration::from_millis(45);

pub(crate) struct Levels {
    prime: usize,
    pub(crate) target: usize,
}

impl Levels {
    fn ready(&self, padding: usize) -> bool {
        // On restart a partially consumed packet can leave a small
        // endpoint short of the prime but without room for another block.
        padding >= self.prime || (padding > 0 && padding + FRAMES > self.target)
    }
}

pub(crate) struct Buffering {
    extra: bool,
    first: Option<Instant>,
    empty: bool,
    restarted: bool,
}

impl Buffering {
    pub(crate) fn new(extra: bool) -> Self {
        Self {
            extra,
            first: None,
            empty: false,
            restarted: false,
        }
    }

    pub(crate) fn levels(&self, capacity: usize, padding: usize) -> Option<Levels> {
        if capacity < FRAMES || padding > capacity {
            return None;
        }
        let extra = if self.extra { EXTRA } else { 0 };
        let packets = (capacity / FRAMES).min(PACKETS + extra);
        Some(Levels {
            prime: packets.min(PRIME + extra) * FRAMES,
            target: packets * FRAMES,
        })
    }

    /// Stop a running client only after all previous packets were consumed.
    pub(crate) fn pause(&self, started: bool, padding: usize) -> bool {
        self.extra && started && padding == 0
    }

    pub(crate) fn paused(&mut self) {
        self.first = None;
        self.empty = true;
    }

    /// Start early when the producer has stopped sending packets before
    /// the extra prime. Never start an empty endpoint on a timer.
    pub(crate) fn ready(&mut self, goals: &Levels, padding: usize, now: Instant) -> bool {
        let full = goals.ready(padding);
        if !self.extra || full {
            return full;
        }
        if padding == 0 {
            self.first = None;
            return false;
        }
        now.duration_since(*self.first.get_or_insert(now)) >= DEADLINE
    }

    pub(crate) fn started(&mut self) {
        self.first = None;
        self.restarted |= std::mem::take(&mut self.empty);
    }

    pub(crate) fn reset(&mut self) {
        *self = Self::new(self.extra);
    }

    /// Only the silent check arms an observation while the producer
    /// deliberately holds its outstanding event.
    pub(crate) fn observe_gap(&mut self) -> bool {
        if self.empty && self.first.is_none() {
            self.restarted = false;
            return true;
        }
        false
    }

    pub(crate) fn restarted(&self) -> bool {
        self.restarted
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_packets_respect_driver_capacity_with_and_without_extra_room() {
        for extra in [true, false] {
            let policy = Buffering::new(extra);
            assert!(policy.levels(255, 0).is_none());
            assert!(policy.levels(4800, 4801).is_none());
            for capacity in [
                256, 480, 512, 1024, 1536, 2400, 2560, 3583, 3584, 4800, 9600,
            ] {
                let l = policy.levels(capacity, capacity).unwrap();
                let packets = capacity / FRAMES;
                assert_eq!(l.prime, packets.min(if extra { 8 } else { 4 }) * FRAMES);
                assert_eq!(l.target, packets.min(if extra { 14 } else { 10 }) * FRAMES);
                assert!(l.prime <= l.target && l.target <= capacity);
                for n in 0..=capacity {
                    assert!(l.ready(n) || n + FRAMES <= l.target);
                    assert_eq!(policy.pause(true, n), extra && n == 0);
                    assert!(!policy.pause(false, n));
                }
            }
        }
    }

    #[test]
    fn a_late_packet_gets_a_deadline_only_in_extra_mode() {
        let now = Instant::now();
        for extra in [true, false] {
            let mut p = Buffering::new(extra);
            let goals = p.levels(4800, 0).unwrap();
            assert!(!p.ready(&goals, 0, now));
            assert!(!p.ready(&goals, 0, now + DEADLINE));
            let first = now + 2 * DEADLINE;
            assert!(!p.ready(&goals, FRAMES, first));
            assert!(!p.ready(&goals, FRAMES, first + DEADLINE - Duration::from_millis(1)));
            assert_eq!(p.ready(&goals, FRAMES, first + DEADLINE), extra);
            p.reset();
            assert!(!p.ready(&goals, FRAMES, first + 3 * DEADLINE));
        }
    }

    #[test]
    fn only_an_actual_restart_satisfies_a_new_gap() {
        let mut p = Buffering::new(true);
        let goals = p.levels(4800, 0).unwrap();
        let now = Instant::now();
        assert!(!p.observe_gap());
        p.started();
        assert!(!p.restarted());
        for _ in 0..3 {
            p.paused();
            assert!(p.observe_gap());
            for i in 1..8 {
                assert!(!p.ready(&goals, i * FRAMES, now));
                assert!(!p.observe_gap());
                assert!(!p.restarted());
            }
            assert!(p.ready(&goals, 8 * FRAMES, now));
            assert!(!p.restarted());
            p.started();
            assert!(p.restarted());
        }
        p.reset();
        assert!(!p.restarted());
        assert!(!p.observe_gap());
    }
}
