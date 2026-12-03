//! Hardware RT's inputs from the card's copy (`VICTORY_HWRT_CARD_INPUTS`;
//! on by default with `VICTORY_HW_RT=1`, `=0`: off).
//!
//! Before each BLAS or TLAS build `crate::hwrt` refreshes its inputs (vertex,
//! index, transform and instance ranges) like any draw: at submission the
//! pages of title memory written since their last copy are copied into the
//! host copy, and in a copy in the card's memory (`crate::shadow`'s `Card`)
//! what changed on its CPU side goes up to the card's side. A skinning or
//! vertex-animation shader writes the card's side; title memory gets those
//! bytes only from the copy-back, later (or never, with `VICTORY_WC_NO_BACK`).
//! Wherever the title's CPU wrote some other byte of the same 4 KiB (64 KiB
//! without the write journal), where a page was never taken, where the memory
//! is not write-watched, or where a landing's 4 KiB differs from the CPU's side
//! (`take_landed`), the refresh copies the whole run, and the bytes the shader
//! wrote go back to what title memory held: last frame's positions, or older.
//! The copy probe (rt-probe 71979c4e, 2026-12-03) found ~200 vertex, ~28 index
//! and a few instance ranges a frame that RT reads were written by shaders in
//! the current or the previous frame, always through the copy RT reads.
//!
//! With the switch, the ranges a shader of another list wrote in this frame or
//! the last that an RT build reads ([`Marks::rt_input`]) are kept out of every
//! refresh for two frames: in a copy in the card's memory only the dwords whose
//! title bytes differ from the CPU's side (the CPU rewrote them after it was
//! last taken) are taken and sent, the rest stays as the card holds it; in a
//! copy in the PC's memory, which has no side to compare with, none are
//! taken. No copy is made and nothing is write-watched for it: what shaders
//! write is noted from the ranges they are declared to write
//! (`Shadow::shader_writes`, `Shadow::gpu_writes`).
//!
//! shortcut: "more recently than the CPU" is told byte by byte only in copies
//! in the card's memory, and there a CPU write of the same value the CPU's side
//! already holds is not seen. In a copy in the PC's memory a CPU write inside a
//! kept range within its two frames is lost until the CPU writes its page again.
//!
//! `VICTORY_HWRT_CARD_INPUTS_STATS=1` (diagnostics builds): every 60 frames, a
//! frame's average of the bytes kept from refreshes, and, with the switch on or
//! off, of the bytes refreshes took from title memory over ranges a shader of
//! another list wrote recently (RT inputs, and all others) where title memory
//! held what the CPU's side held: the bytes that put an older value over the
//! shader's on the card.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

/// Frames a mark stays: this frame and the last.
const WROTE_FRAMES: u64 = 1;
/// Frames a kept RT input stays kept (one more than [`WROTE_FRAMES`]: the
/// refresh is done at submission, which may come a frame after the record).
const KEEP_FRAMES: u64 = 2;

/// `VICTORY_HWRT_CARD_INPUTS`: RT inputs a shader wrote are not refreshed
/// from title memory. On by default with hardware RT (`VICTORY_HW_RT=1`;
/// `=0`: off), off without.
pub(crate) fn on() -> bool {
    if std::env::var_os("VICTORY_HWRT_CARD_INPUTS").is_some() {
        return crate::asked_for!("VICTORY_HWRT_CARD_INPUTS");
    }
    crate::hwrt::requested()
}

/// `VICTORY_HWRT_CARD_INPUTS_STATS=1` (diagnostics builds): the counts.
pub(crate) fn stats() -> bool {
    #[cfg(feature = "diagnostics")]
    {
        crate::asked_for!("VICTORY_HWRT_CARD_INPUTS_STATS")
    }
    #[cfg(not(feature = "diagnostics"))]
    {
        false
    }
}

/// `VICTORY_CARD_INPUTS_ALL` (on with hardware RT, see below): every range a shader
/// of another list wrote in this frame or the last is kept from refreshes as
/// RT inputs are, in copies in the card's memory only (their CPU side tells
/// the dwords the CPU rewrote since, which are still taken). With
/// `VICTORY_HWRT_CARD_INPUTS_STATS` (switch off) ~20 MB a frame of refreshes
/// went over such ranges with title memory unchanged (city save, RT on,
/// VICTORY_WC_NO_BACK, 2026-12-03).
///
/// On by default with hardware RT (`VICTORY_HW_RT=1`; `=0`: off): with it on
/// the city save's RT went wrong over a few seconds and came back with
/// `VICTORY_HWRT_CARD_INPUTS` alone, and was clean with both, spinning
/// (RTX 3080, 2026-12-03); copies a frame 44 -> 15 MB, fps level.
pub(crate) fn all() -> bool {
    if std::env::var_os("VICTORY_CARD_INPUTS_ALL").is_some() {
        return crate::asked_for!("VICTORY_CARD_INPUTS_ALL");
    }
    crate::hwrt::requested()
}

/// Whether shader writes and RT inputs are noted at all.
pub(crate) fn tracking() -> bool {
    on() || all() || stats()
}

/// The frame marks are made in.
pub(crate) fn now() -> u64 {
    crate::queue::presented()
}

/// Disjoint, sorted ranges `[from, to)` each with a value; a range set over
/// others takes their place where it lies ([`Spans::assign`]).
#[derive(Debug)]
pub(crate) struct Spans<V> {
    spans: Vec<(usize, usize, V)>,
}

impl<V> Default for Spans<V> {
    fn default() -> Self {
        Spans { spans: Vec::new() }
    }
}

impl<V: Copy + PartialEq> Spans<V> {
    /// `[from, to)` holds `value` now; neighbours with the same value join it.
    pub(crate) fn assign(&mut self, from: usize, to: usize, value: V) {
        if from >= to {
            return;
        }
        // The first that ends at or after `from` (a neighbour that touches it too).
        let first = self.spans.partition_point(|s| s.1 < from);
        let mut last = first;
        let mut keep: [Option<(usize, usize, V)>; 2] = [None, None];
        while last < self.spans.len() && self.spans[last].0 <= to {
            let s = self.spans[last];
            if s.0 < from {
                keep[0] = Some((s.0, from, s.2));
            }
            if s.1 > to {
                keep[1] = Some((to, s.1, s.2));
            }
            last += 1;
        }
        let (mut lo, mut hi) = (from, to);
        let mut put: Vec<(usize, usize, V)> = Vec::with_capacity(3);
        match keep[0] {
            Some(k) if k.2 == value => lo = k.0,
            Some(k) if k.0 < k.1 => put.push(k),
            _ => {}
        }
        let after = match keep[1] {
            Some(k) if k.2 == value => {
                hi = k.1;
                None
            }
            Some(k) if k.0 < k.1 => Some(k),
            _ => None,
        };
        put.push((lo, hi, value));
        put.extend(after);
        self.spans.splice(first..last, put);
    }

    /// The pieces of `[from, to)` that hold a value, in order, cut to it.
    pub(crate) fn within(&self, from: usize, to: usize) -> impl Iterator<Item = (usize, usize, V)> + '_ {
        let first = self.spans.partition_point(|s| s.1 <= from);
        self.spans[first..].iter().take_while(move |s| s.0 < to).map(move |s| (s.0.max(from), s.1.min(to), s.2))
    }

    /// Only the ranges whose value `keep` keeps.
    pub(crate) fn retain(&mut self, keep: impl Fn(&V) -> bool) {
        self.spans.retain(|s| keep(&s.2));
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.spans.is_empty()
    }
}

/// What a shader last wrote: the frame, and the list it was recorded in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Wrote {
    pub(crate) frame: u64,
    pub(crate) list: usize,
}

/// A copy's notes: what shaders wrote of it lately, and which of that RT
/// reads. Title addresses.
#[derive(Default)]
pub(crate) struct Marks {
    /// Whether either set holds anything (the refresh's look without the lock).
    any: AtomicBool,
    sets: Mutex<Sets>,
}

#[derive(Default)]
struct Sets {
    wrote: Spans<Wrote>,
    /// Kept from refreshes: the frame each was marked in.
    rt: Spans<u64>,
}

impl Sets {
    fn prune(&mut self, now: u64) {
        self.wrote.retain(|w| w.frame + KEEP_FRAMES >= now);
        self.rt.retain(|&f| f + KEEP_FRAMES >= now);
    }
}

impl Marks {
    /// Shaders of `list` write `[from, to)` (recorded now).
    pub(crate) fn shader_wrote(&self, list: usize, from: usize, to: usize) {
        if from >= to {
            return;
        }
        let now = now();
        let mut sets = self.sets.lock().unwrap_or_else(|e| e.into_inner());
        sets.prune(now);
        sets.wrote.assign(from, to, Wrote { frame: now, list });
        self.any.store(true, Ordering::Release);
    }

    /// An RT build recorded in `list` reads `[from, to)`: what of it a shader
    /// of another list (or of this list in an earlier frame) wrote in this
    /// frame or the last is kept from refreshes. Returns the bytes marked.
    pub(crate) fn rt_input(&self, list: usize, from: usize, to: usize) -> usize {
        if !self.any.load(Ordering::Acquire) || from >= to {
            return 0;
        }
        let now = now();
        let mut sets = self.sets.lock().unwrap_or_else(|e| e.into_inner());
        let found: Vec<(usize, usize)> = sets
            .wrote
            .within(from, to)
            // Written before the build in its own list: the refresh, done
            // before any list of the submission runs, is written over by it.
            .filter(|&(_, _, w)| w.frame + WROTE_FRAMES >= now && !(w.list == list && w.frame == now))
            .map(|(a, b, _)| (a, b))
            .collect();
        let mut marked = 0;
        for (a, b) in found {
            sets.rt.assign(a, b, now);
            marked += b - a;
        }
        marked
    }

    /// Of `[from, to)`, at a refresh: the pieces kept for RT, and (with
    /// `all`) those a shader of any list wrote lately that are not kept for
    /// RT. Both empty when there is nothing.
    pub(crate) fn at_refresh(&self, from: usize, to: usize, all: bool) -> (Vec<(usize, usize)>, Vec<(usize, usize)>) {
        if !self.any.load(Ordering::Acquire) {
            return (Vec::new(), Vec::new());
        }
        let now = now();
        let mut sets = self.sets.lock().unwrap_or_else(|e| e.into_inner());
        sets.prune(now);
        if sets.wrote.is_empty() && sets.rt.is_empty() {
            self.any.store(false, Ordering::Release);
            return (Vec::new(), Vec::new());
        }
        let rt: Vec<(usize, usize)> = sets.rt.within(from, to).map(|(a, b, _)| (a, b)).collect();
        let mut other = Vec::new();
        if all {
            for (a, b, _) in sets.wrote.within(from, to) {
                outside(a, b, &rt, &mut other);
            }
        }
        (rt, other)
    }
}

/// The pieces of `[from, to)` outside `cut` (sorted, disjoint), onto `out`.
pub(crate) fn outside(from: usize, to: usize, cut: &[(usize, usize)], out: &mut Vec<(usize, usize)>) {
    let mut at = from;
    for &(a, b) in cut {
        if b <= at {
            continue;
        }
        if a >= to {
            break;
        }
        if a > at {
            out.push((at, a));
        }
        at = at.max(b);
    }
    if at < to {
        out.push((at, to));
    }
}

/// The counts, in bytes, since the last line: kept from refreshes, taken
/// though kept (title memory differed from the CPU's side), taken over RT
/// inputs a shader wrote with title memory as the CPU's side held it, the
/// same over other ranges shaders wrote, and RT inputs marked.
#[cfg(feature = "diagnostics")]
static COUNTS: [std::sync::atomic::AtomicU64; 5] = [const { std::sync::atomic::AtomicU64::new(0) }; 5];

pub(crate) const KEPT: usize = 0;
pub(crate) const CPU_NEWER: usize = 1;
pub(crate) const STALE_RT: usize = 2;
pub(crate) const STALE_OTHER: usize = 3;
pub(crate) const MARKED: usize = 4;

/// Adds `bytes` to count `which` (with the counts on).
pub(crate) fn count(which: usize, bytes: u64) {
    #[cfg(feature = "diagnostics")]
    if stats() && bytes != 0 {
        COUNTS[which].fetch_add(bytes, Ordering::Relaxed);
        say();
    }
    #[cfg(not(feature = "diagnostics"))]
    let _ = (which, bytes);
}

/// Every 60 frames: a frame's average of each count, and the largest
/// frame's of the stale ones.
#[cfg(feature = "diagnostics")]
fn say() {
    use std::sync::atomic::AtomicU64;
    const EVERY: u64 = 60;
    static SINCE: AtomicU64 = AtomicU64::new(u64::MAX);
    static FRAME: Mutex<(u64, [u64; 5], [u64; 5])> = Mutex::new((0, [0; 5], [0; 5]));
    let now = now();
    let mut frame = FRAME.lock().unwrap_or_else(|e| e.into_inner());
    if frame.0 == now {
        return;
    }
    // A frame ended: its counts, and the most of any frame.
    let taken: [u64; 5] = std::array::from_fn(|i| COUNTS[i].swap(0, Ordering::Relaxed));
    for i in 0..5 {
        frame.1[i] += taken[i];
        frame.2[i] = frame.2[i].max(taken[i]);
    }
    frame.0 = now;
    let since = SINCE.load(Ordering::Relaxed);
    if since == u64::MAX {
        SINCE.store(now, Ordering::Relaxed);
        return;
    }
    let frames = now.saturating_sub(since);
    if frames < EVERY {
        return;
    }
    SINCE.store(now, Ordering::Relaxed);
    let (sum, most) = (frame.1, frame.2);
    frame.1 = [0; 5];
    frame.2 = [0; 5];
    let avg = |i: usize| format!("{:.1}", sum[i] as f64 / frames as f64 / 1024.0);
    tracing::info!(
        on = on(),
        frames,
        kept_kb = avg(KEPT),
        cpu_newer_kb = avg(CPU_NEWER),
        stale_rt_kb = avg(STALE_RT),
        stale_rt_most_kb = most[STALE_RT] / 1024,
        stale_other_kb = avg(STALE_OTHER),
        stale_other_most_kb = most[STALE_OTHER] / 1024,
        marked_kb = avg(MARKED),
        "hardware RT card inputs, a frame's average (VICTORY_HWRT_CARD_INPUTS_STATS): kept = refresh skipped, stale_rt = \
         taken from title memory over RT inputs a shader wrote, title memory unchanged since last taken (0 with the switch \
         off: refreshes do not write over them), stale_other = the same over other shader-written ranges"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all<V: Copy + PartialEq>(s: &Spans<V>) -> Vec<(usize, usize, V)> {
        s.within(0, usize::MAX).collect()
    }

    #[test]
    fn a_range_set_over_others_takes_their_place_and_joins_its_like() {
        let mut s = Spans::default();
        s.assign(10, 20, 1);
        s.assign(30, 40, 1);
        assert_eq!(all(&s), vec![(10, 20, 1), (30, 40, 1)]);
        // Over the middle of both, another value: they are cut around it.
        s.assign(15, 35, 2);
        assert_eq!(all(&s), vec![(10, 15, 1), (15, 35, 2), (35, 40, 1)]);
        // The same value as a neighbour that touches it: one range.
        s.assign(40, 50, 1);
        assert_eq!(all(&s), vec![(10, 15, 1), (15, 35, 2), (35, 50, 1)]);
        // Inside one with another value: it is split in three.
        s.assign(20, 25, 3);
        assert_eq!(all(&s), vec![(10, 15, 1), (15, 20, 2), (20, 25, 3), (25, 35, 2), (35, 50, 1)]);
        // Over all of them: one.
        s.assign(0, 60, 4);
        assert_eq!(all(&s), vec![(0, 60, 4)]);
        // Empty ranges change nothing.
        s.assign(5, 5, 9);
        assert_eq!(all(&s), vec![(0, 60, 4)]);
    }

    #[test]
    fn pieces_within_are_cut_to_the_range_asked() {
        let mut s = Spans::default();
        s.assign(10, 20, 1);
        s.assign(30, 40, 2);
        assert_eq!(s.within(15, 35).collect::<Vec<_>>(), vec![(15, 20, 1), (30, 35, 2)]);
        assert_eq!(s.within(20, 30).count(), 0);
        assert_eq!(s.within(0, 11).collect::<Vec<_>>(), vec![(10, 11, 1)]);
        s.retain(|&v| v == 2);
        assert_eq!(all(&s), vec![(30, 40, 2)]);
    }

    #[test]
    fn outside_leaves_the_gaps() {
        let mut out = Vec::new();
        outside(0, 100, &[(10, 20), (30, 40), (90, 120)], &mut out);
        assert_eq!(out, vec![(0, 10), (20, 30), (40, 90)]);
        out.clear();
        outside(15, 35, &[(10, 20), (30, 40)], &mut out);
        assert_eq!(out, vec![(20, 30)]);
        out.clear();
        outside(0, 10, &[], &mut out);
        assert_eq!(out, vec![(0, 10)]);
    }

    #[test]
    fn an_rt_input_is_kept_only_where_another_list_wrote_it_lately() {
        let marks = Marks::default();
        // Another list wrote [100, 200); this list wrote [200, 300) this frame.
        marks.shader_wrote(1, 100, 200);
        marks.shader_wrote(2, 200, 300);
        assert_eq!(marks.rt_input(2, 50, 350), 100);
        let (rt, other) = marks.at_refresh(0, 400, true);
        assert_eq!(rt, vec![(100, 200)]);
        assert_eq!(other, vec![(200, 300)]);
        // Nothing written: nothing kept.
        assert_eq!(Marks::default().rt_input(1, 0, 400), 0);
    }
}
