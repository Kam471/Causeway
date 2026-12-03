//! The parts of a submission sent to the card in one call
//! (`VICTORY_JOIN_SEND=1`, off by default; needs `VICTORY_JOIN_PARTS`).
//! Between two parts stands a small list of ours, a joint, that waits for
//! everything before it and makes what it wrote seen. It does what the end of
//! an `ExecuteCommandLists` call did.
//!
//! Ported from ReVIctory (`ReTerryDavis/ReVIctory`, `host/joints.rs`, and for
//! `VICTORY_JOIN_SEND_NOWAIT` commit b90eeea; GPL-3.0). Changed here: all
//! joints share one allocator, and with the switch off every part still goes
//! in a call of its own (b90eeea changed that too).
//!
//! # Why
//!
//! The parts the line's thread prepares together ([`super::joins`]) went to
//! the queue in a call each, and the card may stand still for a moment between
//! two calls: 43.7 submissions a frame here, 19.8 of them parts prepared with
//! the one before. ReVIctory replayed 50 submissions as one call on an AMD
//! card: idle between them 2.29 ms before, 0.33 ms after. Not measured on
//! NVIDIA.
//!
//! # Where a part may follow another in one call
//!
//! At a call's end D3D12 also lets buffers fall back to the common state;
//! inside a call they stay as their last use left them. Read for this, list by
//! list, what relies on finding them common:
//!
//! - `card_fills`' copies, `card_steps`' list, the arena mirror's copies and
//!   the pool mirror's list before: the first lists of the first part. They
//!   still begin a call.
//! - `upq`'s copies and the bytes sent up (`Host::card_record`): a call of
//!   their own, in front of this one.
//! - The compare of card copies and the pool mirror's list after: behind the
//!   last part's lists, in their call, as before. They never begin a part.
//!   What they read is put in order by barriers of their own.
//! - The preludes may begin a later part. Textures are moved from the state
//!   noted for them, never from one a call's end gave them. The buffers they
//!   detile into go from common and back, once a submission, and all parts are
//!   one submission.
//! - A title list's own buffers (budget, batches, scratch): `VICTORY_CLOSE_LEAN`
//!   leaves them to a call's end. A host list is in one part only (it is taken
//!   from the title's list when that is submitted), so nothing in a later part
//!   uses them.
//! - Copies through a buffer in the middle of a list (aliases, depth twins,
//!   video planes): from common and back to common inside that list.
//! - Hardware ray tracing (`crate::hwrt`): its passes do count on title buffers
//!   being common when a list begins. With `VICTORY_HW_RT=1` nothing is joined.
//!
//! A buffer that one part wrote by a shader and the next reads was promoted
//! twice before, once a call. Now it is as with two lists of one part: the
//! joint makes the write seen, and D3D12's notion of the buffer's state is a
//! matter for the debug layer.
//!
//! # What is never joined
//!
//! - On a host without enhanced barriers. The wait is then an aliasing and an
//!   unordered access barrier without a resource. The second does cover shader
//!   writes, but only for shaders that write or read them the same way; nothing
//!   promises that a constant buffer, a vertex buffer or an indirect argument
//!   read finds them, which a call's end does.
//! - With two queues (`VICTORY_ASYNC_QUEUE`): they cut a submission up in their
//!   own way.
//! - While the frame recorder is on (`VICTORY_RECORD`, diagnostics): it keeps the
//!   commands of lists recorded while it looks. A joint is recorded once and
//!   sent again and again, so it would miss every joint, find no whole frame,
//!   and its capture would have no waits between the parts.
//! - Where the joints run out ([`MOST`]).
//!
//! # `VICTORY_JOIN_SEND_NOWAIT=1` (off; with `VICTORY_JOIN_SEND=1`)
//!
//! A part that the title does not have wait for the parts before it
//! ([`super::Part`]) gets no joint. A wait for memory is one for those parts
//! when one of them writes there at the bottom of the pipe, even if memory
//! meets it already: a flag set every frame still holds the last frame's. A
//! value that a shader of those parts writes is not seen here. This is the
//! risky half. Two parts may be two calls of the title's, and at the end of a
//! call the title, too, may count on writes being seen without a barrier of its
//! own.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

use super::{Host, place, two_queues};

/// Whether parts are sent in one call.
fn on(host: &Host) -> bool {
    if !crate::asked_for!("VICTORY_JOIN_SEND") {
        return false;
    }
    #[cfg(feature = "diagnostics")]
    let recording = crate::replay::record::on();
    #[cfg(not(feature = "diagnostics"))]
    let recording = false;
    let refused = if two_queues::on() {
        "VICTORY_ASYNC_QUEUE is set"
    } else if recording {
        "the frame recorder is on (VICTORY_RECORD)"
    } else if crate::hwrt::requested() {
        "VICTORY_HW_RT=1"
    } else if !place::enhanced_barriers(host) {
        "the host has no enhanced barriers"
    } else {
        return true;
    };
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| tracing::warn!("parts of submissions are not joined (VICTORY_JOIN_SEND=1): {refused}"));
    false
}

/// Whether a joint is left out where the title waits for nothing.
fn nowait() -> bool {
    crate::asked_for!("VICTORY_JOIN_SEND_NOWAIT")
}

/// Since the last frame line: submissions sent here, calls they took, parts
/// sent in the call of the part before, those of them without a joint, parts
/// that had nothing to wait for, and submissions that were to be joined and
/// were not for want of joints.
static STATS: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];
const SUBMISSIONS: usize = 0;
const CALLS: usize = 1;
const JOINED: usize = 2;
const BARE: usize = 3;
const FREE: usize = 4;
const REFUSED: usize = 5;

/// The most joints kept: some submissions in the air, of a few parts each.
const MOST: usize = 256;

/// The joints, each with the fence value of the submission it was last sent
/// with.
struct Pool<L>(Vec<(L, u64)>);

impl<L: Clone> Pool<L> {
    /// `n` joints for a submission that signals `value`: those whose last
    /// submission the card has passed (the fence is at `done`), and new ones.
    /// `None`, and none taken, if that were more than [`MOST`] in all or one
    /// cannot be made.
    fn take(&mut self, n: usize, value: u64, done: u64, mut make: impl FnMut() -> Option<L>) -> Option<Vec<L>> {
        let free: Vec<usize> = (0..self.0.len()).filter(|&i| self.0[i].1 <= done).take(n).collect();
        let missing = n - free.len();
        if self.0.len() + missing > MOST {
            return None;
        }
        let made: Option<Vec<L>> = (0..missing).map(|_| make()).collect();
        let made = made?;
        let mut out = Vec::with_capacity(n);
        for i in free {
            self.0[i].1 = value;
            out.push(self.0[i].0.clone());
        }
        for joint in made {
            out.push(joint.clone());
            self.0.push((joint, value));
        }
        Some(out)
    }
}

/// The joints, and the allocator they are recorded with: one list at a time,
/// under the lock, and never reset.
struct Kept {
    allocator: Option<ID3D12CommandAllocator>,
    pool: Pool<ID3D12CommandList>,
    /// One could not be made: no more are tried.
    failed: bool,
}

// SAFETY: free-threaded D3D12 objects; the lists are closed and never
// recorded again, the allocator is used under the lock alone.
unsafe impl Send for Kept {}

static KEPT: Mutex<Kept> = Mutex::new(Kept { allocator: None, pool: Pool(Vec::new()), failed: false });

/// `n` joints for a submission that signals the host's fence with `value`.
fn take(host: &Host, n: usize, value: u64) -> Option<Vec<ID3D12CommandList>> {
    // SAFETY: a plain query of our fence.
    let done = unsafe { host.fence.GetCompletedValue() };
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    let Kept { allocator, pool, failed } = &mut *kept;
    if *failed {
        return None;
    }
    pool.take(n, value, done, || {
        // SAFETY: plain creation; the list is recorded and closed here, and
        // no other list of the allocator's is open.
        let made = unsafe { make(host, allocator) };
        if let Err(e) = &made {
            *failed = true;
            tracing::warn!(error = %e, "no joint between parts of a submission: they go in calls of their own (VICTORY_JOIN_SEND)");
        }
        made.ok()
    })
}

/// # Safety
/// No list of `allocator` is open.
unsafe fn make(host: &Host, allocator: &mut Option<ID3D12CommandAllocator>) -> windows::core::Result<ID3D12CommandList> {
    // SAFETY: plain creation, and recording into a list that is open.
    unsafe {
        if allocator.is_none() {
            *allocator = Some(host.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)?);
        }
        let Some(allocator) = allocator.as_ref() else {
            return Err(windows::core::Error::empty());
        };
        let list: ID3D12GraphicsCommandList = host.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, allocator, None)?;
        super::name(&list, || "victory: joint of parts (a full wait)".to_owned());
        let list7 = list.cast::<ID3D12GraphicsCommandList7>().ok();
        place::wait_for_all_in(host, &list, list7.as_ref());
        list.Close()?;
        list.cast()
    }
}

/// In front of which of `lists` lists a joint stands. `cuts`: the lists at
/// which another part begins, in order; `waits`: of each, whether that part
/// waits for those before it (one not said does). Without `nowait` all do.
/// Nothing is joined in front of the first list or behind the last one.
fn places(cuts: &[usize], waits: &[bool], lists: usize, nowait: bool) -> Vec<usize> {
    let mut out: Vec<usize> = Vec::with_capacity(cuts.len());
    for (i, &at) in cuts.iter().enumerate() {
        let waits = !nowait || waits.get(i).copied().unwrap_or(true);
        // (A part without lists begins where the next one does: one joint.)
        if waits && 0 < at && at < lists && out.last() != Some(&at) {
            out.push(at);
        }
    }
    out
}

/// `lists` with a joint in front of each place of `at`.
fn with_joints<T: Clone>(lists: &[T], at: &[usize], joints: Vec<T>) -> Vec<T> {
    let mut all = Vec::with_capacity(lists.len() + joints.len());
    let mut from = 0;
    for (&to, joint) in at.iter().zip(joints) {
        all.extend_from_slice(&lists[from..to]);
        all.push(joint);
        from = to;
    }
    all.extend_from_slice(&lists[from..]);
    all
}

impl Host {
    /// Sends a submission's `lists` to the queue: each part in a call of its
    /// own, or with [`on`] all in one. `cuts`: the lists at which another part
    /// begins; `waits` as in [`places`]; `value`: what the host's fence is
    /// signalled with behind them.
    ///
    /// # Safety
    /// As `ExecuteCommandLists`'s: closed lists.
    pub(super) unsafe fn send_parts(&self, lists: &[Option<ID3D12CommandList>], cuts: &[usize], waits: &[bool], value: u64) {
        // SAFETY: the caller's.
        unsafe { self.send_parts_as(lists, cuts, waits, value, on(self), nowait()) }
    }

    /// [`Host::send_parts`], in one call or not as `join` says, and with
    /// `nowait` as in [`places`].
    ///
    /// # Safety
    /// As [`Host::send_parts`].
    unsafe fn send_parts_as(
        &self,
        lists: &[Option<ID3D12CommandList>],
        cuts: &[usize],
        waits: &[bool],
        value: u64,
        join: bool,
        nowait: bool,
    ) {
        let parts = places(cuts, &[], lists.len(), false);
        let needed = places(cuts, waits, lists.len(), true);
        STATS[SUBMISSIONS].fetch_add(1, Relaxed);
        STATS[FREE].fetch_add((parts.len() - needed.len()) as u64, Relaxed);
        if join && !parts.is_empty() {
            let at = if nowait { &needed } else { &parts };
            match take(self, at.len(), value) {
                Some(joints) => {
                    let all = with_joints(lists, at, joints.into_iter().map(Some).collect());
                    STATS[CALLS].fetch_add(1, Relaxed);
                    STATS[JOINED].fetch_add(parts.len() as u64, Relaxed);
                    STATS[BARE].fetch_add((parts.len() - at.len()) as u64, Relaxed);
                    super::before_send(&self.queue);
                    // SAFETY: the caller's; the joints are closed lists of
                    // ours that the card does not run now.
                    unsafe { self.queue.ExecuteCommandLists(&all) };
                    return;
                }
                None => {
                    STATS[REFUSED].fetch_add(1, Relaxed);
                }
            }
        }
        let mut from = 0;
        for to in cuts.iter().copied().chain([lists.len()]) {
            STATS[CALLS].fetch_add(1, Relaxed);
            super::before_send(&self.queue);
            // SAFETY: the caller's.
            unsafe { self.queue.ExecuteCommandLists(&lists[from..to]) };
            from = to;
        }
    }
}

/// For the frame line: the calls are counted with the switch off too.
pub(super) fn line(frames: f64) {
    let [submissions, calls, joined, bare, free, refused] = STATS.each_ref().map(|s| s.swap(0, Relaxed) as f64 / frames);
    tracing::info!(
        "calls that send the title's submissions, per frame: {calls:.1} for {submissions:.1} submissions prepared; {joined:.1} parts \
         sent in the call of the part before (VICTORY_JOIN_SEND), {bare:.1} of them with no wait in between \
         (VICTORY_JOIN_SEND_NOWAIT); {free:.1} parts had nothing of the title's to wait for; {refused:.2} submissions not joined \
         for want of joints"
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::transition;

    /// A part that begins at the first list, or behind the last, gets no
    /// joint; nor does a submission of one part, and a part without lists
    /// shares the next one's.
    #[test]
    fn no_joint_in_front_of_the_first_list_or_behind_the_last() {
        assert!(places(&[], &[], 4, false).is_empty());
        assert!(places(&[0], &[true], 4, false).is_empty());
        assert!(places(&[4], &[true], 4, false).is_empty());
        assert_eq!(places(&[0, 2, 4], &[true; 3], 4, false), [2]);
        assert_eq!(places(&[2, 2, 3], &[true; 3], 4, false), [2, 3]);
        assert!(places(&[], &[], 0, false).is_empty());
    }

    /// Without the wait the title did not ask for: a part that waits for the
    /// card keeps its joint, one that does not has none, and one that nothing
    /// is said of keeps it. Off, all of them have one.
    #[test]
    fn a_part_that_waits_keeps_its_joint() {
        let (cuts, waits) = ([1, 3, 5], [true, false, true]);
        assert_eq!(places(&cuts, &waits, 8, true), [1, 5]);
        assert_eq!(places(&cuts, &waits, 8, false), [1, 3, 5]);
        assert_eq!(places(&cuts, &[], 8, true), [1, 3, 5]);
        assert!(places(&cuts, &[false; 3], 8, true).is_empty());
        // A wait in front of a part without lists is the next part's.
        assert_eq!(places(&[2, 2], &[true, false], 4, true), [2]);
        assert_eq!(places(&[2, 2], &[false, true], 4, true), [2]);
    }

    #[test]
    fn joints_stand_between_the_parts() {
        assert_eq!(with_joints(&[1, 2, 3, 4], &[1, 3], vec![90, 91]), [1, 90, 2, 3, 91, 4]);
        assert_eq!(with_joints(&[1, 2], &[], Vec::new()), [1, 2]);
    }

    /// A joint is taken again only once the fence has passed the submission it
    /// was last sent with, and no more than the most are made.
    #[test]
    fn a_joint_is_not_taken_again_before_its_fence_value() {
        let mut pool = Pool(Vec::new());
        let mut made = 0;
        let mut take = |n, value, done| {
            pool.take(n, value, done, || {
                made += 1;
                Some(made)
            })
        };
        assert_eq!(take(2, 10, 9), Some(vec![1, 2]));
        // Not done: new ones.
        assert_eq!(take(1, 11, 9), Some(vec![3]));
        // The first submission is done, the second is not.
        assert_eq!(take(3, 12, 10), Some(vec![1, 2, 4]));
        assert_eq!(take(1, 13, 11), Some(vec![3]));
        // Too many at once: none is taken, the free ones stay free.
        assert_eq!(take(MOST + 1, 14, 13), None);
        assert_eq!(take(4, 15, 13), Some(vec![1, 2, 3, 4]));
        // The most are out: refused until the fence moves.
        assert_eq!(take(MOST - 4, 16, 13).map(|v| v.len()), Some(MOST - 4));
        assert_eq!(take(1, 17, 13), None);
        assert_eq!(take(1, 17, 15), Some(vec![1]));
        // One that cannot be made: refused.
        assert_eq!(Pool(Vec::<(u32, u64)>::new()).take(1, 1, 0, || None), None);
    }

    /// Three parts in one call behind two joints run in order, each after the
    /// whole of the one before: the second copies what the first copied, the
    /// third what the second did. The debug layer has nothing to say of the
    /// joints. (ReVIctory's test.)
    #[test]
    fn parts_in_one_call_run_in_order() {
        let Some(host) = crate::host::host() else {
            return;
        };
        let _ = host.log_messages();
        let (Some((src, src_ptr)), Some(a), Some(b), Some((back, back_ptr))) =
            (host.shared_buffer(256), host.uav_buffer(64 << 10), host.uav_buffer(64 << 10), host.shared_buffer(256))
        else {
            return;
        };
        // SAFETY: mappings of 256 bytes; nothing runs.
        unsafe {
            src_ptr.cast::<u32>().write_volatile(0x5eed);
            back_ptr.cast::<u32>().write_volatile(0);
        }
        // A list that copies 4 bytes; `moves` are moved from common to the
        // copy's state and back around it.
        let copy = |to: &ID3D12Resource, from: &ID3D12Resource, moves: &[&ID3D12Resource]| -> (ID3D12CommandAllocator, ID3D12CommandList) {
            let state = |r: &ID3D12Resource| {
                if r.as_raw() == to.as_raw() { D3D12_RESOURCE_STATE_COPY_DEST } else { D3D12_RESOURCE_STATE_COPY_SOURCE }
            };
            let there: Vec<D3D12_RESOURCE_BARRIER> =
                moves.iter().map(|&r| transition(r, D3D12_RESOURCE_STATE_COMMON, state(r))).collect();
            let back: Vec<D3D12_RESOURCE_BARRIER> =
                moves.iter().map(|&r| transition(r, state(r), D3D12_RESOURCE_STATE_COMMON)).collect();
            // SAFETY: plain creation; an open list and live buffers.
            unsafe {
                let allocator: ID3D12CommandAllocator = host.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
                let list: ID3D12GraphicsCommandList =
                    host.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
                list.ResourceBarrier(&there);
                list.CopyBufferRegion(to, 0, from, 0, 4);
                list.ResourceBarrier(&back);
                list.Close().unwrap();
                (allocator, list.cast().unwrap())
            }
        };
        let parts = [copy(&a, &src, &[&a]), copy(&b, &a, &[&a, &b]), copy(&back, &b, &[&b])];
        let lists: Vec<Option<ID3D12CommandList>> = parts.iter().map(|p| Some(p.1.clone())).collect();
        let count = |at: usize| STATS[at].load(Relaxed);
        let (joined, calls) = (count(JOINED), count(CALLS));
        // SAFETY: closed lists; a fence of the test's own, waited for. The
        // value is one the host's fence never reaches: these joints are no
        // other submission's.
        unsafe {
            host.send_parts_as(&lists, &[1, 2], &[true, false], u64::MAX, true, false);
            let fence: ID3D12Fence = host.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            host.queue.Signal(&fence, 1).unwrap();
            while fence.GetCompletedValue() < 1 {
                std::thread::yield_now();
            }
        }
        assert!(count(JOINED) >= joined + 2 && count(CALLS) > calls, "two parts joined");
        // SAFETY: the lists have run; a mapping.
        assert_eq!(unsafe { back_ptr.cast::<u32>().read_volatile() }, 0x5eed);
        assert_eq!(host.log_messages(), None, "the debug layer found an error");
        drop((src, back));
    }
}
