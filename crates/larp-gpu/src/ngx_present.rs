//! A second DIRECT queue for the layer's own frame copies. A timer can
//! wake at the right time and still put a copy behind the next frame's
//! rendering. The copy and the swap chain must use the same queue.
//! Streamline has its own presentation machinery.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HANDLE, WAIT_FAILED};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::core::Owned;
use windows::core::Result;

fn eligible(
    flag: Option<&str>,
    direct: bool,
    nvidia: bool,
    streamline: bool,
    async_eval: bool,
) -> bool {
    direct
        && nvidia
        && !streamline
        && !async_eval
        && !flag.is_some_and(|v| {
            matches!(
                v.trim().to_ascii_lowercase().as_str(),
                "0" | "off" | "false" | "no"
            )
        })
}

/// Do not hold the producer for more than one estimated title frame,
/// even on device loss or an interrupted present.
pub(crate) fn budget(interval: Duration) -> Duration {
    interval.clamp(Duration::from_millis(4), Duration::from_millis(40))
}

/// The title might stall in a menu, debugger or window drag. Do not
/// stretch the next few picture groups to follow a gap that long.
pub(crate) fn smooth(interval: Duration, step: Duration) -> Duration {
    if step > Duration::from_millis(100) {
        return interval;
    }
    (interval * 3 + step.max(Duration::from_millis(4))) / 4
}

// Budget for painting each outstanding picture, also the known slack near
// a 30 Hz title frame. The shortest slots can afford less.
const PAINT: Duration = Duration::from_micros(1_100);

/// With three generated frames, waiting for the last of four pictures
/// can itself lengthen the next measured interval. Keep ordinary frames
/// intact. Under pressure, recover at most one display slot, so even a
/// slow title still sets the cadence. A 2x or 3x group needs no correction.
fn group_span(interval: Duration, remaining: u32) -> Duration {
    if remaining != 3 {
        return interval;
    }
    let target = Duration::from_secs(1) / 30 + PAINT;
    let excess = interval.saturating_sub(target);
    interval - excess.min(interval / 4)
}

/// Start painting before the target display slot. Limit that lead both
/// by the slot length and by how many generated pictures share a frame.
fn timing(interval: Duration, remaining: u32) -> (Duration, Duration) {
    let slot = group_span(interval, remaining) / (remaining + 1);
    (slot, (slot * 2 / 5).min(PAINT * remaining))
}

pub(crate) fn deadline(interval: Duration, count: u32, i: u32) -> Duration {
    let (slot, lead) = timing(interval, count);
    slot * (i + 1) - lead
}

/// Direct NGX at 4x. The first flip can run while the GPU is finishing
/// the copy. The previous anchor gives every group the same early paint
/// allowance, even if that wait already covered most of a display slot.
/// Credit only the portion still longer than one slot, after subtracting
/// the existing recovery. Leave time for the second copy and never extend
/// the group. The caller must have seen the fence complete.
fn four_credit(
    interval: Duration,
    elapsed: Duration,
    submitted: Duration,
    anchor: Duration,
) -> Duration {
    if elapsed > budget(interval) || submitted >= elapsed {
        return Duration::ZERO;
    }
    let (slot, lead) = timing(interval, 3);
    let original = anchor + slot - lead;
    let paint = (slot / 12).min(Duration::from_micros(500));
    let margin = (slot / 7).min(Duration::from_micros(850));
    let want = (submitted + slot - paint).max(elapsed + margin);
    original.saturating_sub(want).min(slot / 3)
}

pub(crate) fn group_anchor(
    interval: Duration,
    count: u32,
    elapsed: Duration,
    submitted: Option<Duration>,
) -> Duration {
    let space = space_boundary();
    let anchor = anchor_delay(interval, count, elapsed, space, submitted);
    if let (true, 3, Some(at)) = (space, count, submitted)
        && overlap()
    {
        return anchor.saturating_sub(four_credit(interval, elapsed, at, anchor));
    }
    anchor
}

fn overlap() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    crate::perf_flags::env_bool(&ON, "LARP_NGX_OVERLAP", "direct 4x NGX first-copy overlap")
}

/// When the four-picture group is recovering time, the GPU may still
/// need some of that time for the next copy. Put at most half the excess
/// before the first flip. Its neighbour can then use the remaining time,
/// instead of putting all the excess between the first and second flips.
fn balanced_slot(interval: Duration, base: Duration) -> Duration {
    let excess = interval.saturating_sub(group_span(interval, 3));
    (base + (excess / 2).min(base / 5)).min(Duration::from_micros(10_500))
}

/// The direct path already has a pacer. Hold only the first flip of
/// the next group, after queueing its paint. It runs while the display
/// queue can start working and the producer can release the presenter.
pub(crate) fn space_boundary() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    crate::perf_flags::env_bool(&ON, "LARP_NGX_HANDOFF", "direct NGX group spacing")
        // Final submission mode brackets the DXGI call with a frame
        // token. Keep that call, and the token, on the original thread.
        && !crate::reflex::submit_final()
}

fn first_slot(interval: Duration, generated: u32) -> Duration {
    if !(1..=3).contains(&generated) {
        return Duration::ZERO;
    }
    // A two-picture group at 30 Hz needs a full 60 Hz slot. The
    // shorter bound for larger groups clips that interval to 10.5 ms
    // and leaves a second, longer interval behind.
    let limit = if generated == 1 {
        Duration::from_secs(1) / 60
    } else {
        Duration::from_micros(10_500)
    };
    (group_span(interval, generated) / (generated + 1)).min(limit)
}

#[derive(Default)]
pub(crate) enum Boundary {
    #[default]
    Idle,
    Kept(Instant),
    Due(Instant),
    Submitted(Instant),
}

impl Boundary {
    /// A pending copy is tied to the current back buffer. Catch-up
    /// cancels the flip and charges one drop, even when the timer wakes
    /// later. An ordinary group change keeps its previous real stamp.
    pub(crate) fn cancel_pending(&mut self) -> bool {
        if matches!(self, Self::Due(_)) {
            *self = Self::Idle;
            true
        } else {
            false
        }
    }

    pub(crate) fn submitted_after(&self, since: Instant) -> Option<Duration> {
        match self {
            Self::Submitted(at) => Some(at.saturating_duration_since(since)),
            _ => None,
        }
    }

    pub(crate) fn defer(&mut self, now: Instant, interval: Duration, generated: u32) -> bool {
        let Self::Kept(previous) = *self else {
            return false;
        };
        let base = first_slot(interval, generated);
        let due = previous + if generated == 3 && overlap() {
            balanced_slot(interval, base)
        } else {
            base
        };
        if due <= now {
            *self = Self::Idle;
            return false;
        }
        *self = Self::Due(due);
        true
    }
}

/// A long first copy can leave too little room before the next group.
/// Recover at most a fifth of a slot with three generated pictures.
/// With one, the deferred first flip already consumed part of the
/// slot before the GPU finished it. Account for that overlap once,
/// up to a third of the slot. Never bypass the completion check.
fn anchor_delay(
    interval: Duration,
    count: u32,
    elapsed: Duration,
    space: bool,
    submitted: Option<Duration>,
) -> Duration {
    let wait = elapsed.min(budget(interval));
    if !space {
        return wait;
    }
    match (count, submitted) {
        (1, Some(at)) => wait.saturating_sub(wait.saturating_sub(at).min(interval / 6)),
        (3, _) => {
            let (slot, lead) = timing(interval, count);
            wait.saturating_sub(elapsed.saturating_sub(slot + lead).min(slot / 5))
        }
        _ => wait,
    }
}

/// The pacer owns one auto-reset event. A late signal from a previous
/// group can only wake the thread, never mark a picture ready. The
/// pacer checks the current fence under the lock on every wake.
pub(crate) struct Wake {
    event: Option<Owned<HANDLE>>,
    armed: Option<(ID3D12Fence, u64)>,
}

impl Wake {
    pub(crate) fn new() -> Self {
        // SAFETY: private non-inheritable event owned only by the pacer.
        let event = unsafe {
            CreateEventW(None, false, false, None)
                .ok()
                .map(|h| Owned::new(h))
        };
        Self { event, armed: None }
    }

    pub(crate) fn wait(&mut self, fence: &ID3D12Fence, value: u64) {
        if let Some(event) = self.event.as_ref() {
            let same = self
                .armed
                .as_ref()
                .is_some_and(|(f, v)| f == fence && *v == value);
            // SAFETY: both handles stay live. Register only once for
            // each signal, even if a wait expires or wakes early.
            unsafe {
                if same || fence.SetEventOnCompletion(value, **event).is_ok() {
                    if !same {
                        self.armed = Some((fence.clone(), value));
                    }
                    if WaitForSingleObject(**event, 8) != WAIT_FAILED {
                        return;
                    }
                }
            }
        }
        std::thread::sleep(Duration::from_micros(320));
    }
}

pub(crate) struct Display {
    pub(crate) queue: ID3D12CommandQueue,
    // Ordinary frames (loading screens, generation off, missing camera)
    // read graphics resources. Bracket that submission while holding the
    // host submission lock. The generated path has its own fence.
    bridge: ID3D12Fence,
    next: AtomicU64,
}

impl Display {
    pub(crate) fn create(device: &ID3D12Device) -> Option<Self> {
        if !eligible(
            std::env::var("LARP_NGX_PACING").ok().as_deref(),
            crate::dlssfg::direct_at_start(),
            crate::vendor::vendor() == crate::vendor::NVIDIA,
            crate::streamline::active(),
            std::env::var("LARP_FG_ASYNC").is_ok_and(|v| v.trim() == "1"),
        ) {
            return None;
        }
        let make = || -> Result<Self> {
            // SAFETY: the device is live. No special privileges are needed.
            unsafe {
                let queue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
                    Type: D3D12_COMMAND_LIST_TYPE_DIRECT,
                    Priority: D3D12_COMMAND_QUEUE_PRIORITY_HIGH.0,
                    ..Default::default()
                })?;
                let bridge = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
                Ok(Self {
                    queue,
                    bridge,
                    next: AtomicU64::new(1),
                })
            }
        };
        match make() {
            Ok(display) => Some(display),
            Err(e) => {
                tracing::warn!(error = %e, "direct NGX: presentation queue unavailable, keeping graphics");
                None
            }
        }
    }

    pub(crate) fn plain(
        &self,
        graphics: &ID3D12CommandQueue,
        lists: &[Option<ID3D12CommandList>],
    ) -> Result<()> {
        // Even a signalled fence does not permit writing a back buffer on
        // a different queue. Keep the list on its swap chain's queue and
        // order it with title rendering in both directions. The graphics
        // flight fence then covers the whole submission as before.
        self.transfer(graphics, &self.queue)?;
        // SAFETY: the presenter's closed DIRECT lists and matching queue.
        unsafe { crate::residency::execute(&self.queue, lists) };
        self.transfer(&self.queue, graphics)
    }

    fn transfer(&self, from: &ID3D12CommandQueue, to: &ID3D12CommandQueue) -> Result<()> {
        let value = self.next.fetch_add(1, Ordering::Relaxed);
        // SAFETY: the presenter serializes transfers. Each queue signals
        // only after waiting for the other queue's previous transfer.
        unsafe {
            from.Signal(&self.bridge, value)?;
            to.Wait(&self.bridge, value)
        }
    }

    pub(crate) fn drain(&self) -> bool {
        // Called after the pacer has relinquished its pictures and while
        // the presenter excludes new presents. No wait on a removed GPU.
        let value = self.next.fetch_add(1, Ordering::Relaxed);
        let deadline = Instant::now() + Duration::from_secs(2);
        // SAFETY: the queue and fence are owned by this device.
        unsafe {
            if self.queue.Signal(&self.bridge, value).is_err() {
                return false;
            }
            loop {
                match self.bridge.GetCompletedValue() {
                    u64::MAX => return false,
                    done if done >= value => return true,
                    _ if Instant::now() >= deadline => return false,
                    _ => std::thread::sleep(Duration::from_micros(250)),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queue_is_for_direct_ngx_only() {
        for flag in [None, Some("1"), Some("on")] {
            assert!(eligible(flag, true, true, false, false));
        }
        for value in ["0", "off", "OFF ", "false", " No"] {
            assert!(!eligible(Some(value), true, true, false, false));
        }
        for (direct, nvidia, sl, compute) in [
            (false, true, false, false),
            (true, false, false, false),
            (true, true, true, false),
            (true, true, false, true),
        ] {
            assert!(!eligible(None, direct, nvidia, sl, compute));
        }
    }

    #[test]
    fn first_flip_keeps_only_one_back_buffer_and_never_catches_up_twice() {
        let now = Instant::now();
        let ms = Duration::from_millis;
        let mut b = Boundary::default();
        assert!(!b.defer(now, ms(32), 3));
        b = Boundary::Kept(now);
        assert!(!b.cancel_pending());
        assert!(b.defer(now + ms(1), ms(32), 3));
        assert!(matches!(b, Boundary::Due(at) if at == now + ms(8)));
        assert!(b.cancel_pending());
        assert!(!b.cancel_pending());
        assert!(!b.defer(now + ms(2), ms(32), 3));
        b = Boundary::Kept(now);
        assert!(!b.defer(now + ms(8), ms(32), 3));
        assert!(matches!(b, Boundary::Idle));
        b = Boundary::Kept(now);
        assert!(!b.defer(now + ms(11), ms(86), 3));
        assert_eq!(first_slot(ms(86), 3), Duration::from_micros(10_500));
        assert_eq!(first_slot(ms(86), 1), Duration::from_secs(1) / 60);
        assert_eq!(first_slot(ms(25), 1), Duration::from_micros(12_500));
        assert_eq!(first_slot(ms(16), 1), ms(8));
        for n in [0, 4, u32::MAX] {
            assert_eq!(first_slot(ms(30), n), Duration::ZERO);
        }
    }

    #[test]
    fn two_picture_groups_count_overlap_only_after_a_deferred_flip() {
        let ms = Duration::from_millis;
        let since = Instant::now();
        let mut b = Boundary::Submitted(since + ms(7));
        assert_eq!(b.submitted_after(since), Some(ms(7)));
        assert!(!b.cancel_pending());
        for (n, on, at, expected) in [
            (1, true, b.submitted_after(since), 7),
            (1, true, None, 10),
            (1, false, Some(ms(7)), 10),
            (1, true, Some(ms(11)), 10),
            (1, true, Some(ms(1)), 5),
            (2, true, Some(ms(7)), 10),
        ] {
            assert_eq!(anchor_delay(ms(30), n, ms(10), on, at), ms(expected));
        }
        b = Boundary::Kept(since);
        assert_eq!(b.submitted_after(since), None);
    }

    #[test]
    fn bounded_anchor_correction_preserves_order_and_legacy_timing() {
        let ms = Duration::from_millis;
        for step in [4, 10, 16, 25, 33, 35, 45, 100] {
            let span = ms(step);
            for count in 1..=3 {
                let (slot, lead) = timing(span, count);
                for elapsed in [
                    Duration::ZERO,
                    slot,
                    slot + lead,
                    ms(16),
                    ms(40),
                    Duration::MAX,
                ] {
                    let old = elapsed.min(budget(span));
                    let corrected = anchor_delay(span, count, elapsed, true, None);
                    assert_eq!(anchor_delay(span, count, elapsed, false, None), old);
                    assert!(corrected <= old && old - corrected <= slot / 5);
                    if count < 3 || elapsed <= slot + lead {
                        assert_eq!(corrected, old);
                    }
                    let mut last = corrected;
                    for i in 0..count {
                        let when = corrected + deadline(span, count, i);
                        assert!(when > last);
                        last = when;
                    }
                }
            }
        }
        assert_eq!(
            anchor_delay(ms(32), 3, ms(16), true, None),
            Duration::from_micros(14_400)
        );
    }

    #[test]
    fn four_slot_recovery_moves_only_part_of_the_excess_and_keeps_the_ceiling() {
        let us = Duration::from_micros;
        for ticks in (4_000..100_000).step_by(37) {
            let span = us(ticks);
            let base = first_slot(span, 3);
            let moved = balanced_slot(span, base);
            let excess = span - group_span(span, 3);
            assert!((base..=us(10_500)).contains(&moved));
            assert!(moved - base <= base / 5);
            assert!(moved - base <= excess / 2);
            if ticks < 34_400 { assert_eq!(moved, base); }
            if (35_000..38_000).contains(&ticks) { assert_eq!(moved - base, (excess / 2).min(base / 5)); }
        }
    }

    #[test]
    fn deferred_four_picture_groups_do_not_wait_twice_for_the_first_copy() {
        let us = Duration::from_micros;
        let ms = Duration::from_millis;
        let interval = ms(36);
        let adjust = |elapsed, at| {
            let anchor = anchor_delay(interval, 3, elapsed, true, Some(at));
            four_credit(interval, elapsed, at, anchor)
        };
        assert_eq!(adjust(ms(9), us(8500)), Duration::ZERO);
        assert!(adjust(ms(16), us(8400)) > us(2000));
        assert_eq!(adjust(ms(120), ms(9)), Duration::ZERO);
        assert_eq!(adjust(ms(12), ms(13)), Duration::ZERO);
        for span in (4..=100).map(ms) {
            for elapsed in (0..=120).map(ms) {
                for at in [us(0), elapsed / 4, elapsed / 2, elapsed, elapsed + ms(1)] {
                    let (slot, _) = timing(span, 3);
                    let orig = anchor_delay(span, 3, elapsed, true, Some(at));
                    let credit = four_credit(span, elapsed, at, orig);
                    assert!(credit <= slot / 3 && credit <= orig);
                    if credit > Duration::ZERO {
                        let second = orig + deadline(span, 3, 0) - credit;
                        assert!(second > elapsed);
                        assert!(second + (slot / 12).min(us(500)) >= at + slot);
                        assert!(orig + deadline(span, 3, 2) - credit > second);
                    }
                }
            }
        }
    }

    #[test]
    fn producer_and_smoother_are_bounded_across_stalls() {
        let ms = Duration::from_millis;
        assert_eq!(budget(Duration::ZERO), ms(4));
        assert_eq!(budget(ms(30)), ms(30));
        assert_eq!(budget(Duration::MAX), ms(40));
        assert_eq!(smooth(ms(32), ms(40)), ms(34));
        assert_eq!(smooth(ms(32), Duration::MAX), ms(32));
        assert_eq!(smooth(ms(32), Duration::ZERO), ms(25));
    }

    #[test]
    fn four_picture_backpressure_recovery_is_bounded_and_continuous() {
        let ms = Duration::from_millis;
        let target = Duration::from_secs(1) / 30 + PAINT;
        assert_eq!(group_span(ms(16), 3), ms(16));
        assert_eq!(group_span(target, 3), target);
        assert_eq!(group_span(ms(39), 3), target);
        assert_eq!(group_span(ms(60), 3), ms(45));
        let mut previous = Duration::ZERO;
        for u in (4_000..=100_000).step_by(100) {
            let interval = Duration::from_micros(u);
            for n in 1..=2 {
                assert_eq!(group_span(interval, n), interval);
            }
            let span = group_span(interval, 3);
            assert!(span >= previous && span <= interval);
            assert!(interval - span <= interval / 4);
            previous = span;
        }
    }

    #[test]
    fn every_remaining_picture_gets_a_positive_deadline_in_order() {
        for n in 1..=3 {
            for millis in [4, 12, 16, 25, 33, 50, 100] {
                let frame = Duration::from_millis(millis);
                let (slot, lead) = timing(frame, n);
                assert!(lead < slot);
                let mut previous = Duration::ZERO;
                for i in 0..n {
                    let target = deadline(frame, n, i);
                    assert!(target > previous && target < frame);
                    if i > 0 {
                        assert_eq!(target - previous, slot);
                    }
                    previous = target;
                }
            }
        }
    }

    #[test]
    fn lead_scales_with_generated_pictures_and_stays_inside_short_slots() {
        let frame = Duration::from_millis(36);
        for n in 1..=3 {
            let (slot, lead) = timing(frame, n);
            assert_eq!(lead, Duration::from_micros(1_100 * u64::from(n)));
            assert_eq!(deadline(frame, n, 0) + lead, slot);
        }
        let quick = Duration::from_millis(4);
        assert_eq!(deadline(quick, 3, 0), Duration::from_micros(600));
    }
}
