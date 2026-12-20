//! Fences: a 64-bit value and the events waiting for it. Nothing runs on a
//! GPU yet, so only signals (the title's, later our queues') move one.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::ffi::c_void;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::object::{self, FENCE, HRESULT, Iid, Object, S_OK, Table, This, guid};
use crate::resource::PAGEABLE_IIDS;

pub(crate) const FENCE_IIDS: [Iid; 4] = [
    guid(
        0x0a753dcf,
        0xc4d8,
        0x4b91,
        [0xad, 0xf6, 0xbe, 0x5a, 0x60, 0xd9, 0x5a, 0x76],
    ),
    PAGEABLE_IIDS[0],
    PAGEABLE_IIDS[1],
    PAGEABLE_IIDS[2],
];

#[repr(C)]
struct Fence {
    object: Object,
    /// Titles also read it straight from memory, at the fence's GPU
    /// address.
    value: AtomicU64,
    flags: u32,
    /// Registration and publication of each signal share this lock.
    waiters: Mutex<Vec<(u64, Completion)>>,
    /// Signalled whenever [`set`] publishes a new fence value so null-event
    /// blocking callers of `SetEventOnCompletion` wake without lost signals.
    changed: Condvar,
}

fn fence<'a>(this: This) -> &'a Fence {
    // SAFETY: called from fence methods only.
    unsafe { &*this.cast::<Fence>() }
}

pub(crate) extern "system" fn create(
    _: This,
    initial: u64,
    flags: u32,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    tracing::debug!(initial, flags, "fence: made");
    let fence = Box::new(Fence {
        object: Object::new(&FUNCTIONS),
        value: AtomicU64::new(initial),
        flags,
        waiters: Mutex::new(Vec::new()),
        changed: Condvar::new(),
    });
    object::hand_out(FENCE, fence, iid, &FENCE_IIDS, out)
}

fn set_event(event: usize) {
    // SAFETY: the title passed an event handle.
    unsafe { windows_sys::Win32::System::Threading::SetEvent(event as *mut c_void) };
}

extern "system" fn query(this: This, iid: *const Iid, out: *mut This) -> HRESULT {
    object::answer(
        FENCE,
        iid,
        object::is(iid, &FENCE_IIDS).then_some(this),
        out,
    )
}
extern "system" fn release(this: This) -> u32 {
    object::release_boxed::<Fence>(this)
}

/// An owned COM reference to a [`Fence`]: a queue that holds a `Wait` or a
/// `Signal` keeps the fence alive after the title releases the reference it
/// was handed, where the queue used to hold only the address (LarpCity #3033:
/// `0xC0000005` when a fence was released while a queue still held a wait).
pub(crate) struct FenceRef(usize);

impl FenceRef {
    pub(crate) fn retain(this: This) -> Self {
        object::add_ref(this);
        Self(this as usize)
    }

    pub(crate) fn as_this(&self) -> This {
        self.0 as This
    }

    pub(crate) fn addr(&self) -> usize {
        self.0
    }
}

impl Drop for FenceRef {
    fn drop(&mut self) {
        release(self.as_this());
    }
}

enum Completion {
    Event(usize),
    // The relay can publish several signals before the helper or a sleeping
    // thread runs. A rewind must not undo an earlier signal for this wait.
    Threshold(Arc<OnceLock<()>>),
}

/// One pending queue or null-event wait, retaining its fence until consumed.
pub(crate) struct FenceWait {
    /// The fence whose value can also be written directly by a list.
    pub(crate) fence: FenceRef,
    /// The value requested by this wait.
    pub(crate) target: u64,
    reached: Arc<OnceLock<()>>,
    /// False with `LARP_FENCE_LATCH` off: nothing is registered, so the
    /// wait only ever sees the raw value, exactly as before the latch.
    registered: bool,
}

impl FenceWait {
    /// Register before settling or draining. A wait behind queued work must
    /// still take its place in line even if the current value is high enough.
    pub(crate) fn register(this: This, target: u64, behind_work: bool) -> Option<Self> {
        Self::register_with(this, target, behind_work, crate::perf_flags::fence_latch())
    }

    fn register_with(this: This, target: u64, behind_work: bool, latch: bool) -> Option<Self> {
        let fence = fence(this);
        let mut waiters = fence.waiters.lock().unwrap_or_else(|e| e.into_inner());
        // Acquire pairs with the Release in set, including the immediate case.
        if !behind_work && fence.value.load(Ordering::Acquire) >= target {
            return None;
        }
        let reached = Arc::new(OnceLock::new());
        if latch {
            waiters.push((target, Completion::Threshold(Arc::clone(&reached))));
        }
        Some(Self {
            fence: FenceRef::retain(this),
            target,
            reached,
            registered: latch,
        })
    }

    /// A signal reached the target, or a bottom-of-pipe write meets it now.
    pub(crate) fn met(&self) -> bool {
        value(self.fence.as_this()) >= self.target || self.reached.get().is_some()
    }

    /// A published signal (including work that precedes it) released this
    /// registration. A raw list write alone must still take the full settle.
    pub(crate) fn published(&self) -> bool {
        self.reached.get().is_some()
    }
}

impl Drop for FenceWait {
    fn drop(&mut self) {
        // A signal removes its own registrations. A direct write, forced
        // present or queue destruction can finish a wait without a signal.
        if self.registered && self.reached.get().is_none() {
            let fence = fence(self.fence.as_this());
            let mut waiters = fence.waiters.lock().unwrap_or_else(|e| e.into_inner());
            waiters.retain(|(_, w)| {
                !matches!(w, Completion::Threshold(r) if Arc::ptr_eq(r, &self.reached))
            });
        }
    }
}

/// The title's call: the value.
extern "system" fn completed(this: This) -> u64 {
    let _zone = larp_tracy::zone_fine!("fence: completed value");
    fence(this).value.load(Ordering::Acquire)
}
/// The value, for the layer's own looks.
pub(crate) fn value(this: This) -> u64 {
    fence(this).value.load(Ordering::Acquire)
}
/// Register before settling: the settle itself can reach and rewind the fence.
#[cfg(test)]
fn wait_null_event_with(this: This, target: u64, settle: impl FnOnce()) -> HRESULT {
    wait_null_event_with_latch(this, target, settle, crate::perf_flags::fence_latch())
}

#[cfg(test)]
fn wait_null_event_with_latch(
    this: This,
    target: u64,
    settle: impl FnOnce(),
    latch: bool,
) -> HRESULT {
    wait_null_event(this, target, |_| settle(), latch)
}

fn wait_null_event(
    this: This,
    target: u64,
    settle: impl FnOnce(Option<&FenceWait>),
    latch: bool,
) -> HRESULT {
    if value(this) >= target {
        return S_OK;
    }
    let fence = fence(this);
    if !latch {
        // `LARP_FENCE_LATCH` off: the old wait on the raw value.
        settle(None);
        let waiters = fence.waiters.lock().unwrap_or_else(|e| e.into_inner());
        let _waiters = fence
            .changed
            .wait_while(waiters, |_| fence.value.load(Ordering::Acquire) < target)
            .unwrap_or_else(|e| e.into_inner());
        return S_OK;
    }
    let Some(wait) = FenceWait::register_with(this, target, false, true) else {
        return S_OK;
    };
    settle(Some(&wait));
    let waiters = fence.waiters.lock().unwrap_or_else(|e| e.into_inner());
    let waiters = fence
        .changed
        .wait_while(waiters, |_| !wait.met())
        .unwrap_or_else(|e| e.into_inner());
    drop(waiters);
    S_OK
}

extern "system" fn set_event_on_completion(this: This, value: u64, event: *mut c_void) -> HRESULT {
    let _zone = larp_tracy::zone!("fence: SetEventOnCompletion");
    if event.is_null() {
        return wait_null_event(this, value, |wait| {
            // With submissions sent to the card and not waited for
            // (`crate::host::late`) the signal may be behind them: settle
            // them without holding `fence.waiters` before blocking.
            if crate::host::late() {
                // `LARP_SUBMIT_AHEAD`: the signal may be in a queue call not run yet.
                crate::submitahead::drain(crate::submitahead::Drain::Fence);
                crate::host::settle_for_fence(wait);
            }
        }, crate::perf_flags::fence_latch());
    }
    let fence = fence(this);
    let mut waiters = fence.waiters.lock().unwrap_or_else(|e| e.into_inner());
    if fence.value.load(Ordering::Acquire) >= value {
        set_event(event as usize);
        return S_OK;
    }
    waiters.push((value, Completion::Event(event as usize)));
    #[cfg(feature = "diagnostics")]
    crate::copystat::fence_asked(event as usize);
    S_OK
}
/// Moves the fence to `value` and sets the events that waited for it.
pub(crate) fn set(this: This, value: u64) {
    let fence = fence(this);
    let mut waiters = fence.waiters.lock().unwrap_or_else(|e| e.into_inner());
    publish_locked(this, value, &mut waiters);
    drop(waiters);
    fence.changed.notify_all();
}

// The caller holds this fence's waiters lock until publication is complete.
fn publish_locked(this: This, value: u64, waiters: &mut Vec<(u64, Completion)>) {
    let fence = fence(this);
    // Release publishes work preceding this signal to Acquire readers of value.
    fence.value.store(value, Ordering::Release);
    crate::framewaits::reached(this as usize, value);
    waiters.retain(|(wanted, completion)| {
        if *wanted > value {
            return true;
        }
        match completion {
            Completion::Event(event) => {
                set_event(*event);
                #[cfg(feature = "diagnostics")]
                crate::copystat::fence_set(*event);
            }
            Completion::Threshold(reached) => {
                let _ = reached.set(());
            }
        }
        false
    });
}
pub(crate) extern "system" fn signal(this: This, value: u64) -> HRESULT {
    set(this, value);
    // A queue may have waited for it: what it held runs now.
    crate::queue::release_held(false, crate::queue::Releaser::Fence);
    S_OK
}

extern "system" fn creation_flags(this: This) -> u32 {
    fence(this).flags
}
/// Where the value lives (GPU addresses are CPU addresses).
extern "system" fn gpu_address(this: This) -> u64 {
    (&raw const fence(this).value) as u64
}

/// IUnknown 3, object 4, device child 1, fence 3, fence 1 (2, a console
/// one among them).
static FUNCTIONS: Table<24> = {
    let mut f = object::d3d12_object(object::missing_table::<FENCE, 24>());
    f[0] = query as *const ();
    f[2] = release as *const ();
    f[7] = object::parent_device as *const (); // 0x38
    f[8] = completed as *const (); // 0x40
    f[9] = set_event_on_completion as *const (); // 0x48
    f[10] = signal as *const (); // 0x50
    f[11] = creation_flags as *const (); // 0x58
    f[12] = gpu_address as *const (); // 0x60
    Table(f)
};

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize};
    use std::time::{Duration, Instant};

    struct TestFence(This);
    // SAFETY: `Fence` synchronizes all mutable fields via atomics, `Mutex`, and `Condvar`.
    unsafe impl Send for TestFence {}
    unsafe impl Sync for TestFence {}

    impl TestFence {
        fn new(initial: u64) -> Self {
            let mut out: This = std::ptr::null();
            let hr = create(std::ptr::null(), initial, 0, &FENCE_IIDS[0], &mut out);
            assert_eq!(hr, S_OK);
            assert!(!out.is_null());
            Self(out)
        }

        fn ptr(&self) -> This {
            self.0
        }
    }

    impl Drop for TestFence {
        fn drop(&mut self) {
            release(self.0);
        }
    }

    fn wait_until_true(flag: &AtomicBool, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        while !flag.load(Ordering::Acquire) {
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        true
    }

    #[test]
    fn only_an_observed_publication_can_shorten_a_null_event_settle() {
        let f = TestFence::new(0);
        let other = TestFence::new(0);
        let ptr = f.ptr();
        let hr = wait_null_event(ptr, 5, |registered| {
            let wait = registered.unwrap();
            set(other.ptr(), 50);
            set(ptr, 4);
            assert!(!wait.published());
            // A command list can store the raw value. Only a publication
            // proves that earlier work was handed back in signal order.
            fence(ptr).value.store(8, Ordering::Release);
            assert!(wait.met() && !wait.published());
            set(ptr, 5);
            set(ptr, 1);
            assert!(wait.published());
        }, true);
        assert_eq!(hr, S_OK);
        assert_eq!(value(ptr), 1);
        assert!(fence(ptr).waiters.lock().unwrap().is_empty());
        assert_eq!(wait_null_event(ptr, 9, |wait| {
            assert!(wait.is_none());
            set(ptr, 9);
        }, false), S_OK);
        assert_eq!(wait_null_event(ptr, 9, |_| panic!("already met"), true), S_OK);
    }

    #[test]
    fn null_event_returns_immediately_when_value_already_reached() {
        let f = TestFence::new(5);
        assert_eq!(set_event_on_completion(f.ptr(), 5, std::ptr::null_mut()), S_OK);
        assert_eq!(set_event_on_completion(f.ptr(), 3, std::ptr::null_mut()), S_OK);
    }

    #[test]
    fn null_event_blocks_until_set_reaches_target_value() {
        let f = Arc::new(TestFence::new(0));
        let done = Arc::new(AtomicBool::new(false));
        let f_w = Arc::clone(&f);
        let done_w = Arc::clone(&done);

        let waiter = std::thread::spawn(move || {
            let hr = wait_null_event_with(f_w.ptr(), 5, || {});
            done_w.store(true, Ordering::Release);
            hr
        });

        // Intermediate value below target must not unblock the waiter.
        set(f.ptr(), 3);
        std::thread::sleep(Duration::from_millis(20));
        assert!(!done.load(Ordering::Acquire));

        set(f.ptr(), 5);
        assert!(wait_until_true(&done, Duration::from_secs(2)));
        assert_eq!(waiter.join().unwrap(), S_OK);
    }

    #[test]
    fn null_event_wakes_multiple_waiters_at_their_respective_thresholds() {
        let f = Arc::new(TestFence::new(0));
        let done_3 = Arc::new(AtomicBool::new(false));
        let done_5_a = Arc::new(AtomicBool::new(false));
        let done_5_b = Arc::new(AtomicBool::new(false));

        let spawn_waiter = |target: u64, flag: &Arc<AtomicBool>| {
            let f = Arc::clone(&f);
            let flag = Arc::clone(flag);
            std::thread::spawn(move || {
                let hr = wait_null_event_with(f.ptr(), target, || {});
                flag.store(true, Ordering::Release);
                hr
            })
        };

        let w3 = spawn_waiter(3, &done_3);
        let w5a = spawn_waiter(5, &done_5_a);
        let w5b = spawn_waiter(5, &done_5_b);

        set(f.ptr(), 3);
        assert!(wait_until_true(&done_3, Duration::from_secs(2)));
        std::thread::sleep(Duration::from_millis(20));
        assert!(!done_5_a.load(Ordering::Acquire));
        assert!(!done_5_b.load(Ordering::Acquire));

        set(f.ptr(), 5);
        assert!(wait_until_true(&done_5_a, Duration::from_secs(2)));
        assert!(wait_until_true(&done_5_b, Duration::from_secs(2)));
        assert_eq!(w3.join().unwrap(), S_OK);
        assert_eq!(w5a.join().unwrap(), S_OK);
        assert_eq!(w5b.join().unwrap(), S_OK);
    }

    #[test]
    fn null_event_does_not_lose_signal_between_initial_check_and_wait() {
        // Exercises the window between registration and entering
        // `Condvar::wait` (including confirming `settle` runs without holding
        // `waiters`, so calling `set` inside or concurrently with `settle`
        // cannot deadlock or lose the wakeup).
        let f = Arc::new(TestFence::new(0));
        let settle_calls = AtomicUsize::new(0);
        let ptr = f.ptr();
        let hr = wait_null_event_with(ptr, 7, || {
            settle_calls.fetch_add(1, Ordering::Relaxed);
            set(ptr, 7);
        });
        assert_eq!(hr, S_OK);
        assert_eq!(settle_calls.load(Ordering::Relaxed), 1);

        // Repeated concurrent check-to-wait stress rounds: signaller races
        // directly against the waiter entering `wait_null_event_with`.
        for round in 1..=64u64 {
            let target = 10 + round;
            let f_s = Arc::clone(&f);
            let signaller = std::thread::spawn(move || {
                set(f_s.ptr(), target);
            });
            let hr = wait_null_event_with(f.ptr(), target, || {
                std::thread::yield_now();
            });
            assert_eq!(hr, S_OK);
            signaller.join().unwrap();
        }
    }

    #[test]
    fn null_event_remembers_a_threshold_reached_before_rewind() {
        let (send, returned) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let f = TestFence::new(0);
            let ptr = f.ptr();
            let hr = wait_null_event_with(ptr, 10, || {
                // Both deferred signals land before the waiter can check again.
                set(ptr, 10);
                set(ptr, 5);
            });
            assert_eq!(hr, S_OK);
            assert_eq!(completed(ptr), 5);

            // A new wait for the same threshold must settle again.
            let mut settled = false;
            let hr = wait_null_event_with(ptr, 10, || {
                settled = true;
                set(ptr, 10);
            });
            let _ = send.send((hr, settled));
        });
        assert_eq!(
            returned.recv_timeout(Duration::from_secs(2)),
            Ok((S_OK, true))
        );
    }

    #[test]
    fn sleeping_null_event_remembers_a_threshold_reached_before_rewind() {
        let f = Arc::new(TestFence::new(0));
        let waiting = Arc::clone(&f);
        let (send, returned) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let hr = wait_null_event_with(waiting.ptr(), 10, || {});
            let _ = send.send(hr);
        });
        // Wait until the waiter has registered, then hold the predicate lock
        // across both publications so even a spurious wake cannot let the
        // waiter observe the transient 10.
        let deadline = Instant::now() + Duration::from_secs(2);
        while fence(f.ptr()).waiters.lock().unwrap().len() != 1 {
            assert!(Instant::now() < deadline, "waiter never registered");
            std::thread::sleep(Duration::from_millis(1));
        }
        std::thread::sleep(Duration::from_millis(20));
        let fence = fence(f.ptr());
        {
            let mut waiters = fence.waiters.lock().unwrap();
            publish_locked(f.ptr(), 10, &mut waiters);
            publish_locked(f.ptr(), 5, &mut waiters);
        }
        fence.changed.notify_all();
        assert_eq!(returned.recv_timeout(Duration::from_secs(2)), Ok(S_OK));
        assert_eq!(completed(f.ptr()), 5);
    }

    #[test]
    fn latch_off_waits_on_the_raw_value_as_before() {
        let f = Arc::new(TestFence::new(0));
        let waiting = Arc::clone(&f);
        let (send, returned) = std::sync::mpsc::channel();
        let settled = Arc::new(AtomicBool::new(false));
        let settled_w = Arc::clone(&settled);
        std::thread::spawn(move || {
            let ptr = waiting.ptr();
            let hr = wait_null_event_with_latch(
                ptr,
                10,
                || {
                    set(ptr, 10);
                    set(ptr, 5);
                    settled_w.store(true, Ordering::Release);
                },
                false,
            );
            let _ = send.send(hr);
        });
        // Wait until the waiter has actually settled (so the negative
        // window below cannot pass vacuously on a late-scheduled thread),
        // then: the rewind hides the 10 again, still blocked.
        assert!(wait_until_true(&settled, Duration::from_secs(2)));
        assert!(returned.recv_timeout(Duration::from_millis(150)).is_err());
        set(f.ptr(), 10);
        assert_eq!(returned.recv_timeout(Duration::from_secs(2)), Ok(S_OK));
    }

    #[test]
    fn cancelling_a_wait_keeps_its_peer_and_direct_writes_still_count() {
        let f = TestFence::new(0);
        let register = |target: u64| {
            FenceWait::register_with(f.ptr(), target, false, true).expect("fence below target")
        };
        let first = register(10);
        let peer = register(10);
        let higher = register(11);
        drop(first);
        let fence = fence(f.ptr());
        assert_eq!(fence.waiters.lock().unwrap().len(), 2);
        set(f.ptr(), 10);
        set(f.ptr(), 5);
        assert!(peer.met());
        assert!(!higher.met());
        // Simulate a list writing the exposed value without a call to set.
        // Release pairs with the Acquire load in value.
        fence.value.store(11, Ordering::Release);
        assert!(higher.met());
        drop(higher);
        assert!(fence.waiters.lock().unwrap().is_empty());
    }

    #[test]
    fn latch_off_registers_nothing_and_ignores_a_rewind() {
        let f = TestFence::new(0);
        let wait =
            FenceWait::register_with(f.ptr(), 10, false, false).expect("fence below target");
        assert!(fence(f.ptr()).waiters.lock().unwrap().is_empty());
        set(f.ptr(), 10);
        assert!(wait.met());
        set(f.ptr(), 5);
        assert!(!wait.met());
    }

    #[test]
    fn non_null_event_registration_and_signal_behavior_unchanged() {
        use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0, WAIT_TIMEOUT};
        use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

        let f = TestFence::new(1);
        // SAFETY: creating an unnamed manual-reset Win32 event.
        let ev_already = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
        let ev_later = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
        assert!(!ev_already.is_null() && !ev_later.is_null());

        assert_eq!(set_event_on_completion(f.ptr(), 1, ev_already), S_OK);
        assert_eq!(unsafe { WaitForSingleObject(ev_already, 0) }, WAIT_OBJECT_0);

        assert_eq!(set_event_on_completion(f.ptr(), 4, ev_later), S_OK);
        assert_eq!(unsafe { WaitForSingleObject(ev_later, 0) }, WAIT_TIMEOUT);

        set(f.ptr(), 4);
        set(f.ptr(), 1);
        assert_eq!(completed(f.ptr()), 1);
        assert_eq!(unsafe { WaitForSingleObject(ev_later, 1000) }, WAIT_OBJECT_0);

        unsafe {
            CloseHandle(ev_already);
            CloseHandle(ev_later);
        }
    }
}
