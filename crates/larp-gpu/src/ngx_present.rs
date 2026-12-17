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
