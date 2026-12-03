//! Blocks of the arena the title writes again and again
//! (`VICTORY_ARENA_HOT=1`, off by default).
//!
//! Why: a block of the arena whose page is shown elsewhere too is made
//! read-only there at an asking, opened by the title's next write fault, and
//! made read-only again at the next asking: about 395 write faults and 300
//! `VirtualProtect` calls a frame, the latter on the submitting thread under
//! the guards' lock, each with an interrupt of every core that runs a thread
//! of ours (RTX 5070 Ti, i7-14700KF, the player's save, 2026-12-03).
//!
//! How: a block covered [`STREAK`] times, each within [`WITHIN`] frames of the
//! one before, is left open for [`HOT`] frames: not covered, due throughout,
//! and noted by its bytes once a frame (`super::due_diff`, which it needs: a
//! block noted whole every frame would be copied every frame).
//!
//! What changes: what the title writes into such a block reaches its copies
//! at the next frame's first asking, not at the next submission's.
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};

const BLOCK: usize = crate::watch::PAGE;
/// Covers in a row that make a block hot.
const STREAK: u32 = 4;
/// Frames between two covers that count as in a row (more than [`HOT`], so
/// that one cover after a hot time is in a row with those before).
const WITHIN: u32 = 90;
/// Frames a block stays hot.
const HOT: u32 = 60;

/// `VICTORY_ARENA_HOT=1`, with `VICTORY_ARENA_DUE_DIFF=1`.
pub(crate) fn on() -> bool {
    super::due_diff::on() && crate::asked_for!("VICTORY_ARENA_HOT")
}

/// A block's covers in a row, the frame of the last, the frame it is hot
/// until and the last frame it was noted in. (Written under the guards' lock.)
#[derive(Default)]
struct Heat {
    streak: AtomicU32,
    covered: AtomicU32,
    until: AtomicU32,
    noted: AtomicU32,
}

impl Heat {
    fn cover(&self, frame: u32) -> bool {
        let before = self.covered.swap(frame, Relaxed);
        let streak = if frame.wrapping_sub(before) <= WITHIN { self.streak.load(Relaxed).saturating_add(1) } else { 1 };
        self.streak.store(streak, Relaxed);
        if streak < STREAK {
            return false;
        }
        self.until.store(frame.wrapping_add(HOT), Relaxed);
        true
    }

    fn hot(&self, frame: u32) -> bool {
        self.until.load(Relaxed) > frame
    }

    /// Whether the block is to be noted in this frame's asking.
    fn note(&self, frame: u32) -> bool {
        !self.hot(frame) || self.noted.swap(frame, Relaxed) != frame
    }
}

static HEATS: OnceLock<(usize, Vec<Heat>)> = OnceLock::new();

/// Blocks that became hot, askings that left a hot block open, notes left to
/// the next frame, since the last line.
static COUNTS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

fn heat(block: usize) -> Option<&'static Heat> {
    let (lo, heats) = match HEATS.get() {
        Some(have) => have,
        None => {
            let (lo, hi) = crate::arena::range()?;
            HEATS.get_or_init(|| (lo / BLOCK, (lo / BLOCK..hi.div_ceil(BLOCK)).map(|_| Heat::default()).collect()))
        }
    };
    heats.get(block.checked_sub(*lo)?)
}

/// (From 1, so that no block's zeros say frame 0.)
fn frame() -> u32 {
    (crate::queue::frame_count() as u32).wrapping_add(WITHIN + 1)
}

/// The views of `block`'s page outside the arena were made read-only.
pub(crate) fn covered(block: usize) {
    if on() && heat(block).is_some_and(|h| h.cover(frame())) {
        COUNTS[0].fetch_add(1, Relaxed);
    }
}

/// Whether `block` is left open.
pub(crate) fn hot(block: usize) -> bool {
    let hot = on() && heat(block).is_some_and(|h| h.hot(frame()));
    if hot {
        COUNTS[1].fetch_add(1, Relaxed);
    }
    hot
}

/// Whether a due `block` is to be noted now (a hot one: once a frame).
pub(crate) fn note(block: usize) -> bool {
    let now = !on() || heat(block).is_none_or(|h| h.note(frame()));
    if !now {
        COUNTS[2].fetch_add(1, Relaxed);
    }
    now
}

/// What was found per frame, for the mirror's line.
pub(crate) fn line(frames: f64) -> String {
    if !on() {
        return String::new();
    }
    let [made, open, later] = std::array::from_fn(|i| COUNTS[i].swap(0, Relaxed) as f64 / frames.max(1.0));
    format!("; hot blocks (VICTORY_ARENA_HOT=1), a frame: {made:.1} became hot, {open:.1} left open at an asking, {later:.1} notes left to the next frame")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_covered_again_and_again_is_hot_and_noted_once_a_frame() {
        let h = Heat::default();
        let at = 1000;
        for k in 0..STREAK - 1 {
            assert!(!h.cover(at + k));
        }
        assert!(!h.hot(at + STREAK));
        assert!(h.note(at + 2) && h.note(at + 2));
        // Too long ago: from the first again.
        assert!(!h.cover(at + STREAK + WITHIN + 1));
        for k in 1..STREAK - 1 {
            assert!(!h.cover(at + STREAK + WITHIN + 1 + k));
        }
        let from = at + 2 * STREAK + WITHIN + 1;
        assert!(h.cover(from));
        assert!(h.hot(from) && h.hot(from + HOT - 1) && !h.hot(from + HOT));
        assert!(h.note(from) && !h.note(from) && h.note(from + 1) && !h.note(from + 1));
        // One cover after its time: hot again.
        assert!(h.cover(from + HOT));
    }
}
