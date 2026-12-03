//! Of the arena's due blocks, the 4 KiB parts whose bytes changed
//! (`VICTORY_ARENA_DUE_DIFF=1`, off by default).
//!
//! Why: a block of the arena stays due for as long as a view of its page
//! outside the arena can be written (`crate::watch`'s `ARENA_DUE`), written
//! or not, and is noted whole at every asking. With the arena on the card
//! (`VICTORY_ARENA_MIRROR=1`, `VICTORY_PAGES_ON_CARD=1`) 500 to 680 blocks a
//! frame, 26 to 45 MB, were read from title memory and sent on the submitting
//! thread, 9 to 14 ms of it (RTX 5070 Ti, i7-14700KF, the player's save,
//! 2026-12-03), where the check of VICTORY_ARENA_UPLOAD_CHECK had found 0.3
//! to 1.3 MB in five seconds that nothing else tells of.
//!
//! How: the digests of a block's parts as last noted are kept (16 a block,
//! no copy of its bytes); a block is read once, on the `victory-wide`
//! threads, and only the parts whose digest differs are noted and sent. A
//! block seen for the first time, one told written by a writer we know of
//! since ([`forget`]), one that cannot be read, and every block at each
//! [`WHOLE_EVERY`]th look is noted whole, as before.
//!
//! What it assumes: bytes that are what they were at the last note need no
//! note. A copy made in between, while the bytes were others for a moment,
//! keeps those until the block is noted again (the whole note at each
//! [`WHOLE_EVERY`]th look is for that).
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU16, AtomicU32, AtomicU64, Ordering::{Acquire, Relaxed, Release}};
use std::sync::{Mutex, OnceLock};

use crate::texture::{Digest, digest};

const BLOCK: usize = crate::watch::PAGE;
const PART: usize = 4096;
const PARTS: usize = BLOCK / PART;
const SHARDS: usize = 64;
/// Each of a block's looks of this count notes it whole.
const WHOLE_EVERY: u32 = 256;
/// Blocks looked at by a thread at a time.
const GRAIN: usize = 6;

/// `VICTORY_ARENA_DUE_DIFF=1`.
pub(crate) fn on() -> bool {
    crate::asked_for!("VICTORY_ARENA_DUE_DIFF")
}

/// A block's parts as last noted, and how often it was looked at.
struct Kept {
    parts: [Digest; PARTS],
    looks: u32,
}

static KEPT: OnceLock<Vec<Mutex<HashMap<usize, Kept>>>> = OnceLock::new();

fn shards() -> &'static [Mutex<HashMap<usize, Kept>>] {
    KEPT.get_or_init(|| (0..SHARDS).map(|_| Mutex::new(HashMap::new())).collect())
}

/// Blocks looked at, noted whole, parts noted, blocks with none, microseconds,
/// since the last line.
static COUNTS: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

/// The parts of `blocks` (by number) to be noted, a bit each; blocks with
/// none are left out.
pub(crate) fn changed(blocks: &[usize]) -> Vec<(usize, u16)> {
    let began = std::time::Instant::now();
    let masks: Vec<AtomicU16> = blocks.iter().map(|_| AtomicU16::new(0)).collect();
    crate::shadow::wide_each_scoped(blocks.len(), GRAIN, &|from, to| {
        for i in from..to {
            masks[i].store(look(blocks[i]), Relaxed);
        }
    });
    let found: Vec<(usize, u16)> =
        blocks.iter().zip(&masks).map(|(&block, mask)| (block, mask.load(Relaxed))).filter(|&(_, mask)| mask != 0).collect();
    COUNTS[0].fetch_add(blocks.len() as u64, Relaxed);
    COUNTS[1].fetch_add(found.iter().filter(|&&(_, mask)| mask == u16::MAX).count() as u64, Relaxed);
    COUNTS[2].fetch_add(found.iter().map(|&(_, mask)| u64::from(mask.count_ones())).sum(), Relaxed);
    COUNTS[3].fetch_add((blocks.len() - found.len()) as u64, Relaxed);
    COUNTS[4].fetch_add(began.elapsed().as_micros() as u64, Relaxed);
    found
}

/// How often blocks of this number (modulo their count) were forgotten, so
/// that a look whose block was forgotten while it read is seen to be old.
static FORGOTTEN: [AtomicU32; 1 << 16] = [const { AtomicU32::new(0) }; 1 << 16];

fn forgotten(block: usize) -> &'static AtomicU32 {
    &FORGOTTEN[block % FORGOTTEN.len()]
}

/// The parts of `block` whose bytes are not those of its last note.
///
/// Read with no lock held: a read of a page the books alone show
/// (`VICTORY_SOFT_VIEWS`) maps it first, under the memory calls' lock, and a
/// page-mapping copy of the title's comes to [`forget`] with that lock held
/// (2026-12-03: the shard's lock held over the read, the two waited for each
/// other for good, 3.5 minutes into a run). Forgotten while it was read, the
/// block is noted whole and not kept. Two threads that look at one block: what
/// differs from what is kept is always noted, whichever keeps last.
fn look(block: usize) -> u16 {
    thread_local! {
        static BYTES: RefCell<Vec<u8>> = RefCell::new(vec![0; BLOCK]);
    }
    let asked = forgotten(block).load(Acquire);
    let now: Option<[Digest; PARTS]> = BYTES.with_borrow_mut(|bytes| {
        crate::host::read_into((block * BLOCK) as *const u8, bytes)
            .then(|| std::array::from_fn(|k| digest(&bytes[k * PART..(k + 1) * PART])))
    });
    let mut kept = shards()[block % SHARDS].lock().unwrap_or_else(|e| e.into_inner());
    keep(&mut kept, block, now.filter(|_| forgotten(block).load(Acquire) == asked))
}

/// What is to be noted of `block`, whose parts are `now` (`None`: could not be
/// read, or told written while it was), which are kept.
fn keep(kept: &mut HashMap<usize, Kept>, block: usize, now: Option<[Digest; PARTS]>) -> u16 {
    let Some(now) = now else {
        kept.remove(&block);
        return u16::MAX;
    };
    match kept.get_mut(&block) {
        Some(was) => {
            was.looks = was.looks.wrapping_add(1);
            let mask = if was.looks.is_multiple_of(WHOLE_EVERY) { u16::MAX } else { differing(&was.parts, &now) };
            was.parts = now;
            mask
        }
        None => {
            // (Spread, so that blocks first seen together are not whole together.)
            kept.insert(block, Kept { parts: now, looks: (block as u32).wrapping_mul(0x9e37_79b1) >> 24 });
            u16::MAX
        }
    }
}

/// The parts that differ, a bit each.
fn differing<T: PartialEq>(was: &[T; PARTS], now: &[T; PARTS]) -> u16 {
    was.iter().zip(now).enumerate().fold(0, |mask, (k, (a, b))| if a == b { mask } else { mask | 1 << k })
}

/// A writer told of `[at, at + len)`: what was kept of its blocks is not what
/// their copies hold any more.
pub(crate) fn forget(at: usize, len: usize) {
    // (Nothing kept yet, or never to be. Not by the switch, which
    // `VICTORY_AB` may have off for now.)
    if KEPT.get().is_none() || len == 0 {
        return;
    }
    let (first, last) = (at / BLOCK, at.saturating_add(len).div_ceil(BLOCK));
    for block in first..last {
        // (Under the lock, before the removal: a look that keeps after this
        // sees it, one that kept before is removed here.)
        let mut kept = shards()[block % SHARDS].lock().unwrap_or_else(|e| e.into_inner());
        forgotten(block).fetch_add(1, Release);
        kept.remove(&block);
    }
}

/// A mask's parts as runs: the first part and how many.
pub(crate) fn runs(mask: u16) -> Vec<(usize, usize)> {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for k in (0..PARTS).filter(|k| mask >> k & 1 != 0) {
        match runs.last_mut() {
            Some((first, n)) if *first + *n == k => *n += 1,
            _ => runs.push((k, 1)),
        }
    }
    runs
}

/// What was found per frame, for the mirror's line.
pub(crate) fn line(frames: f64) -> String {
    if !on() {
        return String::new();
    }
    let [looked, whole, parts, none, us] = std::array::from_fn(|i| COUNTS[i].swap(0, Relaxed) as f64 / frames.max(1.0));
    format!(
        "; due blocks by their bytes (VICTORY_ARENA_DUE_DIFF=1), a frame: {looked:.1} looked at, {none:.1} unchanged, {whole:.1} whole, {parts:.1} parts of 4 KiB noted, {:.2} ms",
        us / 1000.0
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_parts_that_differ_are_named_and_joined() {
        let was: [u32; PARTS] = std::array::from_fn(|k| k as u32);
        let mut now = was;
        assert_eq!(differing(&was, &now), 0);
        now[0] = 90;
        now[4] = 91;
        now[5] = 92;
        now[15] = 93;
        let mask = differing(&was, &now);
        assert_eq!(mask, 1 | 1 << 4 | 1 << 5 | 1 << 15);
        assert_eq!(runs(mask), [(0, 1), (4, 2), (15, 1)]);
        assert_eq!(runs(u16::MAX), [(0, 16)]);
        assert!(runs(0).is_empty());
    }
}
