//! Raw mouse motion waiting for one poll, both axes in one word.
//!
//! `LARP_MOUSE_PACKET_ATOMIC` (default on; `0` or `off` = two separate
//! counters as before): a packet's axes are added and taken together, so a
//! poll between the two updates cannot split one diagonal packet across two
//! right-stick samples. Source: larpcity dc23d758 (mihalij, #5954).

use std::sync::OnceLock;
use std::sync::atomic::{AtomicI32, AtomicU64, Ordering};

fn packed_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_MOUSE_PACKET_ATOMIC"))
}

/// dx in the low half, dy in the high half (two's complement each).
fn pack(dx: i32, dy: i32) -> u64 {
    (u64::from(dy as u32) << 32) | u64::from(dx as u32)
}

fn unpack(v: u64) -> (i32, i32) {
    (v as u32 as i32, (v >> 32) as u32 as i32)
}

#[derive(Default)]
pub struct RawMotion {
    packed: AtomicU64,
    dx: AtomicI32,
    dy: AtomicI32,
}

impl RawMotion {
    pub const fn new() -> Self {
        Self { packed: AtomicU64::new(0), dx: AtomicI32::new(0), dy: AtomicI32::new(0) }
    }

    /// Adds one packet's axes. The compare-exchange recomputes both lanes
    /// per retry, so a carry out of the low half never leaks into dy.
    pub fn add(&self, dx: i32, dy: i32) {
        if !packed_on() {
            self.dx.fetch_add(dx, Ordering::Relaxed);
            self.dy.fetch_add(dy, Ordering::Relaxed);
            return;
        }
        let _ = self.packed.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |cur| {
            let (x, y) = unpack(cur);
            Some(pack(x.wrapping_add(dx), y.wrapping_add(dy)))
        });
    }

    /// Takes the pending motion, both axes at once.
    pub fn take(&self) -> (i32, i32) {
        if !packed_on() {
            return (self.dx.swap(0, Ordering::AcqRel), self.dy.swap(0, Ordering::AcqRel));
        }
        unpack(self.packed.swap(0, Ordering::AcqRel))
    }

    pub fn clear(&self) {
        self.packed.store(0, Ordering::Relaxed);
        self.dx.store(0, Ordering::Relaxed);
        self.dy.store(0, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_packet_is_taken_together() {
        assert_eq!(unpack(pack(18, -11)), (18, -11));
        assert_eq!(unpack(pack(i32::MIN, i32::MAX)), (i32::MIN, i32::MAX));
        let m = RawMotion::new();
        assert_eq!(m.take(), (0, 0));
        m.add(18, -11);
        assert_eq!(m.take(), (18, -11));
        assert_eq!(m.take(), (0, 0));
        m.add(1, 2);
        m.add(3, 4);
        assert_eq!(m.take(), (4, 6));
        m.add(5, 5);
        m.clear();
        assert_eq!(m.take(), (0, 0));
    }

    #[test]
    fn concurrent_producers_land_once() {
        static M: RawMotion = RawMotion::new();
        let producers: Vec<_> = (0..4)
            .map(|_| std::thread::spawn(|| (0..250).for_each(|_| M.add(1, -1))))
            .collect();
        let mut taken = (0, 0);
        while producers.iter().any(|p| !p.is_finished()) {
            let (x, y) = M.take();
            taken = (taken.0 + x, taken.1 + y);
        }
        for p in producers {
            p.join().unwrap();
        }
        let (x, y) = M.take();
        assert_eq!((taken.0 + x, taken.1 + y), (1000, -1000));
    }
}
