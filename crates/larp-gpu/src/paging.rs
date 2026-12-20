//! Paging stalls, after VODKA #4608 (VGLALALA / Sting Zhang). Publish
//! time only. A waiter may own the submission or descriptor lock and must
//! never call DXGI or try to trim a heap. The next normal budget sample
//! decides whether it is worth giving up optional caches.
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_FAILED};
use windows::Win32::Graphics::Direct3D12::ID3D12Fence;
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

use crate::stall::{self, Doing};

const BEAT_MS: u32 = 50;
const HOLD_MS: u64 = 500;

pub(crate) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    crate::perf_flags::env_bool(
        &ON,
        "LARP_PAGING_SHED",
        "watch long residency waits and release idle caches on a full card",
    )
}

pub(crate) fn preparing() -> Option<stall::Noted> {
    enabled().then(|| stall::doing(Doing::TextureWait, 0))
}

static SLOW: AtomicU64 = AtomicU64::new(0);
static LAST: AtomicU64 = AtomicU64::new(0);
static WARNING: AtomicU64 = AtomicU64::new(0);

fn now_ms() -> u64 {
    // SAFETY: read-only monotonic system uptime. Reserve zero for no wait.
    unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() }.saturating_add(1)
}

pub(crate) fn slow_waits() -> u64 {
    SLOW.load(Relaxed)
}

fn fresh(last: u64, now: u64) -> bool {
    last != 0 && now.saturating_sub(last) < HOLD_MS
}

pub(crate) fn recent() -> bool {
    let last = LAST.load(Relaxed);
    last != 0 && fresh(last, now_ms())
}

// At most one count and one diagnostic per wait. Keep the pressure signal
// fresh while the fence is pending, even over a long stop in frame progress.
#[derive(Default)]
struct Progress {
    slow: bool,
    warned: bool,
}

impl Progress {
    fn tick(&mut self, elapsed: Duration) -> (bool, bool) {
        let was_slow = self.slow;
        let warned = self.warned;
        self.slow |= elapsed >= Duration::from_millis(BEAT_MS.into());
        self.warned |= elapsed >= Duration::from_secs(1);
        (self.slow && !was_slow, self.warned && !warned)
    }
}

struct Event(HANDLE);

impl Event {
    fn new() -> Option<Self> {
        // SAFETY: private unnamed auto-reset event, never shared across threads.
        unsafe { CreateEventW(None, false, false, None) }
            .ok()
            .map(Self)
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: sole owner, no wait on this thread can still be active.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

thread_local! { static READY: Option<Event> = Event::new(); }

pub(crate) fn wait(fence: &ID3D12Fence, value: u64) {
    // SAFETY: a read of this live fence. Device removal reports u64::MAX.
    let pending = || unsafe { fence.GetCompletedValue() } < value;
    if !pending() {
        return;
    }
    let _waiting = stall::doing(Doing::PagingWait, value);
    let start = Instant::now();
    let mut progress = Progress::default();
    // Register just once. A signal from a previous wait can arrive late,
    // so the fence itself is the only authority on completion.
    let mut event = READY
        .try_with(|slot| {
            let event = slot.as_ref()?.0;
            // SAFETY: the thread owns the event for the duration of the wait.
            unsafe { fence.SetEventOnCompletion(value, event) }
                .ok()
                .map(|_| event)
        })
        .ok()
        .flatten();
    while pending() {
        if let Some(handle) = event {
            // SAFETY: this thread's event remains open until thread exit.
            if unsafe { WaitForSingleObject(handle, BEAT_MS) } == WAIT_FAILED {
                event = None;
            }
        } else {
            // Creation/registration failure must not bypass residency or
            // run a core flat out while Windows is paging.
            std::thread::sleep(Duration::from_millis(1));
        }
        let elapsed = start.elapsed();
        let (first, warn) = progress.tick(elapsed);
        if progress.slow {
            let now = now_ms();
            LAST.fetch_max(now, Relaxed);
            if first {
                SLOW.fetch_add(1, Relaxed);
            }
            if warn
                && WARNING
                    .fetch_update(Relaxed, Relaxed, |last| {
                        (last == 0 || now.saturating_sub(last) >= 10_000).then_some(now)
                    })
                    .is_ok()
            {
                tracing::warn!(
                    ms = elapsed.as_millis() as u64,
                    "paging: texture residency wait reached one second"
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_timeouts_count_once_and_the_signal_expires() {
        let mut p = Progress::default();
        for (ms, first, warn) in [
            (0, false, false),
            (49, false, false),
            (50, true, false),
            (101, false, false),
            (1000, false, true),
            (3000, false, false),
        ] {
            assert_eq!(p.tick(Duration::from_millis(ms)), (first, warn));
        }
        let mut late = Progress::default();
        assert_eq!(late.tick(Duration::from_secs(2)), (true, true));
        assert!(!fresh(0, 25));
        assert!(fresh(1, HOLD_MS));
        assert!(!fresh(1, HOLD_MS + 1));
        assert!(fresh(101, 100));
    }

    #[test]
    #[ignore = "requires D3D12 hardware"]
    fn real_fence_resists_stale_signals_and_reuses_the_event() {
        use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
        use windows::Win32::Graphics::Direct3D12::*;
        use windows::Win32::System::Threading::SetEvent;
        let mut device: Option<ID3D12Device> = None;
        // SAFETY: default adapter and a private CPU-signalled test fence.
        let fence: ID3D12Fence = unsafe {
            D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_0, &mut device).unwrap();
            device
                .unwrap()
                .CreateFence(0, D3D12_FENCE_FLAG_NONE)
                .unwrap()
        };
        wait(&fence, 0);
        let before = slow_waits();
        for value in 1..=2 {
            // SAFETY: give the waiter a spurious wake before either signal.
            READY.with(|slot| unsafe { SetEvent(slot.as_ref().unwrap().0).unwrap() });
            let other = fence.clone();
            let done = std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(135));
                // SAFETY: CPU signal on our private fence in increasing order.
                unsafe { other.Signal(value).unwrap() };
            });
            wait(&fence, value);
            // SAFETY: query of the same private fence before joining the signaller.
            assert_eq!(unsafe { fence.GetCompletedValue() }, value);
            done.join().unwrap();
        }
        assert_eq!(slow_waits() - before, 2);
    }
}
