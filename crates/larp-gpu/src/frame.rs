//! Frame pacing: the title sets a frame interval and waits for each frame
//! to begin. Ours is a clock started by the first interval set, ticking
//! once per interval; the token is the frame number. Each event kind
//! (origin, vblank, flip) happens once per tick, so two waits for the same
//! kind never end on the same tick: the title polls the origin
//! with "token on time-out" (starting its next frame at once) and is paced
//! by a blocking wait for the flip before each present.
//!
//! Ported from VODKA v0.9.0-rc.4 (GPL-3.0-or-later):
//! - the reusable per-thread Windows high-resolution waitable timer
//!   (`LARP_FRAME_WAITABLE_TIMER`, default on; `0`/`off` restores the old
//!   sleeps);
//! - adaptive blocking-flip pacing (PR #2566 / `LARP_FRAME_PACING`, default
//!   on; `0`/`off` restores the title clock's fixed waits), suspended while
//!   frame generation runs and reset after a >250 ms gap;
//! - holding flip waits to an exact refresh divisor while native VSync caps
//!   and adaptive pacing is idle (`LARP_VSYNC` plus `host::vblanks`).
//!
//! shortcut: event offsets are ignored (every event is at the tick); tie
//! the clock to presentation if a title paces by them.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::object::{HRESULT, S_FALSE, S_OK, This};

mod framepace;

/// What a wait returns when its time is up first.
const TIMEOUT: HRESULT = S_FALSE;
/// The frame-origin event: the one that starts frames and makes tokens.
const ORIGIN: u32 = 0;
/// Only this event is the blocking flip before Present. Later kinds
/// share its clock slot but must never feed the adaptive controller.
const FLIP: u32 = 2;
const EVENT_KINDS: usize = 3;
/// Make the frame's token even if the wait times out (the title starts the
/// frame early).
const TOKEN_ON_TIMEOUT: u32 = 2;
const SIXTIETH: Duration = Duration::from_micros(16_667);
/// Final spin of the fallback sleep path (1.5 ms).
const SPIN_MARGIN: Duration = Duration::from_micros(1500);
/// Final spin when reusing a Windows high-resolution timer.
const TIMER_MARGIN: Duration = Duration::from_micros(600);

/// Default-on switches accept 0/off/false/no (case-insensitive, trimmed);
/// anything else, including unset, leaves them on.
fn default_on(value: Option<&str>) -> bool {
    !value.map(str::trim).is_some_and(|v| {
        v == "0"
            || v.eq_ignore_ascii_case("off")
            || v.eq_ignore_ascii_case("false")
            || v.eq_ignore_ascii_case("no")
    })
}

/// Relative due time in negative 100 ns units and a finite timeout in ms.
/// Never pass a zero (absolute) due time or INFINITE to the OS.
#[cfg(any(windows, test))]
fn timer_request(coarse: Duration) -> Option<(i64, u32)> {
    let ticks = i64::try_from(coarse.as_nanos().div_ceil(100)).ok()?;
    // A hang backstop only. Coalesced kernel ticks can outlast a short guard.
    let timeout = u32::try_from(coarse.as_millis()).ok()?.checked_add(50)?;
    (ticks != 0 && timeout != u32::MAX).then_some((-ticks, timeout))
}

#[cfg(windows)]
mod waitable {
    use super::*;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::Foundation::{WAIT_FAILED, WAIT_OBJECT_0, WAIT_TIMEOUT};
    use windows_sys::Win32::System::Threading::{
        CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, SYNCHRONIZATION_SYNCHRONIZE,
        SetWaitableTimer, TIMER_MODIFY_STATE, WaitForSingleObject,
    };

    // The standard library already tries a high-resolution timer on Windows.
    // Here each caller reuses its own handle and a shorter tail. A shared
    // timer could reset another thread's pending frame event.
    thread_local! {
        static TIMER: Option<OwnedHandle> = open();
    }

    pub(super) fn enabled() -> bool {
        static ENABLED: OnceLock<bool> = OnceLock::new();
        *ENABLED.get_or_init(|| {
            let enabled = default_on(std::env::var("LARP_FRAME_WAITABLE_TIMER").ok().as_deref());
            tracing::info!(on = enabled, "perf: per-thread frame timers (LARP_FRAME_WAITABLE_TIMER)");
            if enabled {
                tracing::info!(
                    spin_us = TIMER_MARGIN.as_micros() as u64,
                    "frame pacing: trying per-thread waitable timers"
                );
            }
            enabled
        })
    }

    fn open() -> Option<OwnedHandle> {
        // SAFETY: unnamed, auto-reset timer with default security attributes.
        let raw = unsafe {
            CreateWaitableTimerExW(
                std::ptr::null(),
                std::ptr::null(),
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_MODIFY_STATE | SYNCHRONIZATION_SYNCHRONIZE,
            )
        };
        if raw.is_null() {
            return None;
        }
        // SAFETY: this fresh handle has a single owner and closes at TLS teardown.
        Some(unsafe { OwnedHandle::from_raw_handle(raw) })
    }

    pub(super) fn sleep_until(wake: Instant) -> bool {
        let result = TIMER
            .try_with(|timer| {
                let Some(timer) = timer else { return WAIT_FAILED };
                // Creation or preemption can use up the entire coarse wait.
                let coarse = wake.saturating_duration_since(Instant::now());
                if coarse.is_zero() {
                    return WAIT_OBJECT_0;
                }
                let Some((due, timeout)) = timer_request(coarse) else { return WAIT_FAILED };
                let handle = timer.as_raw_handle();
                // SAFETY: the timer stays live and private to this thread. The
                // kernel copies due synchronously. No callback or repeat period.
                unsafe {
                    if SetWaitableTimer(handle, &due, 0, None, std::ptr::null(), 0) == 0 {
                        return WAIT_FAILED;
                    }
                    WaitForSingleObject(handle, timeout)
                }
            })
            .unwrap_or(WAIT_FAILED);
        if result == WAIT_TIMEOUT {
            static TIMEOUT_WARN: std::sync::Once = std::sync::Once::new();
            TIMEOUT_WARN.call_once(|| {
                tracing::warn!("frame pacing: waitable timer guard timed out, using the usual wait")
            });
        } else if result != WAIT_OBJECT_0 {
            static WARN: std::sync::Once = std::sync::Once::new();
            WARN.call_once(|| {
                tracing::warn!("frame pacing: waitable timer unavailable or failed, using the usual wait")
            });
        }
        result == WAIT_OBJECT_0
    }

    #[test]
    fn timers_are_reused_but_never_shared_between_callers() {
        fn id() -> Option<usize> {
            TIMER.with(|t| t.as_ref().map(|h| h.as_raw_handle() as usize))
        }
        let first = id();
        assert_eq!(first, id());
        let other = std::thread::spawn(id).join().unwrap();
        if let (Some(first), Some(other)) = (first, other) {
            assert_ne!(first, other);
        }
    }
}

/// Splits a wait duration into `(coarse_sleep, spin_tail)`: sleeps up to
/// [`SPIN_MARGIN`] before the deadline and spins the remaining tail.
fn sleep_spin_split(wait: Duration) -> (Duration, Duration) {
    if wait.is_zero() {
        return (Duration::ZERO, Duration::ZERO);
    }
    if wait > SPIN_MARGIN {
        (wait - SPIN_MARGIN, SPIN_MARGIN)
    } else {
        (Duration::ZERO, wait)
    }
}

/// Measure actual blocking against the original target, including coarse overshoot.
fn wait_until(deadline: Instant, now: impl FnMut() -> Instant, sleep: impl FnOnce(Duration)) -> (Duration, Duration) {
    wait_with_timer(deadline, now, sleep, None::<fn(Instant) -> bool>)
}

fn wait_with_timer(
    deadline: Instant,
    mut now: impl FnMut() -> Instant,
    sleep: impl FnOnce(Duration),
    timer: Option<impl FnOnce(Instant) -> bool>,
) -> (Duration, Duration) {
    let began = now();
    let fallback = match timer {
        None => Some(began),
        Some(wait) => {
            if deadline.saturating_duration_since(began) <= TIMER_MARGIN || wait(deadline - TIMER_MARGIN) {
                None
            } else {
                // Never restart a relative sleep after a failed arm or wait.
                Some(now())
            }
        }
    };
    if let Some(start) = fallback {
        let (coarse, _) = sleep_spin_split(deadline.saturating_duration_since(start));
        if !coarse.is_zero() {
            sleep(coarse);
        }
    }
    let mut end = began;
    if end < deadline {
        end = now();
        while end < deadline {
            std::hint::spin_loop();
            end = now();
        }
    }
    (end.saturating_duration_since(began), end.saturating_duration_since(deadline))
}

#[cfg_attr(not(windows), allow(dead_code))]
fn wait_for_deadline(deadline: Instant) {
    #[cfg(windows)]
    if waitable::enabled() {
        let _ = wait_with_timer(
            deadline,
            Instant::now,
            std::thread::sleep,
            Some(waitable::sleep_until),
        );
        return;
    }
    let _ = wait_until(deadline, Instant::now, std::thread::sleep);
}

/// A positive margin opts in to the clock's precise wait. With the short
/// wait enabled, any positive margin selects the same yielding interval.
/// The full spin path uses this value directly (MiniXS, gamingwithhomie/larp).
fn spin_us(raw: Option<&str>) -> u64 {
    raw.and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|us| *us > 0)
        .map(|us| us.clamp(100, 3000))
        .unwrap_or(0)
}

fn spin_margin() -> Duration {
    static MARGIN: std::sync::OnceLock<Duration> = std::sync::OnceLock::new();
    *MARGIN.get_or_init(|| {
        let us = spin_us(std::env::var("LARP_FRAME_SPIN").ok().as_deref());
        if us > 0 {
            tracing::info!(
                us,
                yielding = crate::perf_flags::short_spin(),
                "frame wait margin set (LARP_FRAME_SPIN)"
            );
        }
        Duration::from_micros(us)
    })
}

/// Sleeps all but the spin margin of `wait` and spins the rest. With
/// `LARP_FRAME_WAITABLE_TIMER` on, a reusable high-resolution deadline timer
/// replaces the coarse sleeps and targets the final 600 us spin.
fn sleep_then_spin(wait: Duration) {
    if wait.is_zero() {
        return;
    }
    #[cfg(windows)]
    if waitable::enabled()
        && let Some(deadline) = Instant::now().checked_add(wait)
    {
        wait_for_deadline(deadline);
        return;
    }
    let margin = spin_margin();
    if margin.is_zero() {
        std::thread::sleep(wait);
        return;
    }
    let Some(deadline) = Instant::now().checked_add(wait) else {
        std::thread::sleep(wait);
        return;
    };
    // `LARP_SHORT_SPIN` (on): sleep to 0.25 ms short and yield the rest, not spin the margin.
    if crate::perf_flags::short_spin() {
        crate::perf_flags::wait_until(deadline);
        return;
    }
    let coarse = wait.saturating_sub(margin);
    if !coarse.is_zero() {
        std::thread::sleep(coarse);
    }
    while Instant::now() < deadline {
        std::hint::spin_loop();
    }
}

#[derive(Clone, Copy)]
struct EventClock {
    start: Instant,
    /// The tick number at `start` (ticks go on across interval changes).
    first: u64,
}

/// The frame clock: one base interval and an event clock per kind. The
/// flip clock can be repriced to a native VSync divisor hold without moving
/// the origin or vblank clocks.
struct Clock {
    interval: Duration,
    clocks: [EventClock; EVENT_KINDS],
    flip_interval: Duration,
    generation: u64,
    // A restart drops the old history. A flip still waiting on that cap can
    // finish without publishing its release into the new controller.
    pacer: Option<Arc<Mutex<framepace::Pacer>>>,
}

impl Clock {
    fn new(start: Instant, interval: Duration, first: u64) -> Self {
        Self {
            interval,
            clocks: [EventClock { start, first }; EVENT_KINDS],
            flip_interval: interval,
            generation: 0,
            pacer: None,
        }
    }

    /// The period for `kind`: the title interval, except FLIP may be held to
    /// a shorter exact-refresh-divisor period (`hold_ns` from `vblanks`).
    fn event_interval(&mut self, kind: u32, last_tick: u64, hold_ns: u64) -> Duration {
        if kind != FLIP {
            return self.interval;
        }
        let period = if hold_ns == 0 {
            self.interval
        } else {
            self.interval.min(Duration::from_nanos(hold_ns))
        };
        if period != self.flip_interval {
            // Keep the last tick's time fixed. Repricing an entire session at
            // the new period could otherwise add seconds to the next wait on
            // release.
            let c = &mut self.clocks[FLIP as usize];
            if let Ok(ticks) = u32::try_from(last_tick.saturating_sub(c.first))
                && let Some(span) = self.flip_interval.checked_mul(ticks)
                && let Some(at) = c.start.checked_add(span)
            {
                c.start = at;
                c.first = c.first.max(last_tick);
            }
            self.flip_interval = period;
        }
        period
    }

    /// The next tick after `now` and after `last_tick` (an event happens once
    /// per tick), and how long until it.
    fn next_tick_with_last(&self, kind: u32, period: Duration, now: Instant, last_tick: u64) -> (u64, Duration) {
        let c = &self.clocks[(kind as usize).min(EVENT_KINDS - 1)];
        let elapsed = now.saturating_duration_since(c.start).as_nanos();
        let interval = period.as_nanos().max(1);
        let tick = (c.first + (elapsed / interval + 1) as u64).max(last_tick + 1);
        let at = u128::from(tick - c.first) * interval;
        (tick, Duration::from_nanos(at.saturating_sub(elapsed) as u64))
    }

    /// Publish an adaptive-hold transition only when `owner` is this clock's
    /// live controller; a retired wait cannot re-engage the guard.
    fn publish_holding(&self, owner: &Arc<Mutex<framepace::Pacer>>, holding: bool) {
        if self.pacer.as_ref().is_some_and(|current| Arc::ptr_eq(current, owner)) {
            framepace::ADAPTIVE_HOLDING.store(holding, Ordering::Relaxed);
        }
    }
}

static CLOCK: Mutex<Option<Clock>> = Mutex::new(None);
static FRAME: AtomicU64 = AtomicU64::new(0);
static INTERVAL_US: AtomicU32 = AtomicU32::new(0);
/// Flip-period cap from a native VSync exact-refresh divisor, in nanoseconds.
/// Separate from the title interval used by adaptive pacing and divisor selection.
static VBLANK_HOLD_NS: AtomicU64 = AtomicU64::new(0);

pub(crate) fn hold_to_vblanks(hold: Option<Duration>) {
    let ns = hold.map_or(0, |d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX));
    VBLANK_HOLD_NS.store(ns, Ordering::Relaxed);
}

pub(crate) fn adaptive_holding() -> bool {
    framepace::ADAPTIVE_HOLDING.load(Ordering::Relaxed)
}

// The first generated present can itself depend on an unheld flip. Keep both
// holds suspended through startup, menu pauses and transient 1x samples.
// Adapted from VODKA aaca4bfe; this tree has no XeSS frame generation.
fn generation_owns_flip(layer_effective: bool, observed: bool) -> bool {
    layer_effective || observed
}

/// Effective base interval at the last wait, or zero before the first wait.
pub(crate) fn interval_us() -> u32 {
    INTERVAL_US.load(Ordering::Relaxed)
}

/// Turn adaptive flip pacing on or off while the title runs. The next
/// blocking flip drops the learned pace when off, and learns afresh once on.
pub fn set_frame_pacing(on: bool) {
    framepace::set(on);
}

/// Whether the next blocking flip may be paced adaptively.
pub fn frame_pacing() -> bool {
    framepace::enabled()
}

fn clock() -> std::sync::MutexGuard<'static, Option<Clock>> {
    CLOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// The title's frame-rate cap as its settings last had it, in frames a
/// second (0: none seen, or no cap), and the interval the title last asked
/// for. Both are read and written only with the clock locked, so that a
/// change of one is never overwritten by what was computed before it.
static CAP: AtomicU32 = AtomicU32::new(0);
static ASKED_NS: AtomicU64 = AtomicU64::new(SIXTIETH.as_nanos() as u64);

/// The interval to pace by: the cap's where there is one, else `asked`.
/// After a change of the cap in a run, the title goes on asking for the
/// interval it had (#3556).
fn paced(asked: Duration, cap: u32) -> Duration {
    match cap {
        0 => asked,
        fps => Duration::from_nanos(1_000_000_000 / u64::from(fps)),
    }
}

/// [`paced`] with what is kept; the caller holds the clock's lock.
fn current_interval() -> Duration {
    let asked = Duration::from_nanos(ASKED_NS.load(Ordering::Relaxed));
    paced(asked, CAP.load(Ordering::Relaxed))
}

/// The title's settings are about to be applied with this cap.
pub fn set_cap(fps: u32) {
    // `LARP_CAP_LIVE=0`: the cap is never kept, so the title's interval stands.
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if !*ON.get_or_init(|| larp_core::switch_on("LARP_CAP_LIVE")) {
        return;
    }
    let mut clock = clock();
    if CAP.swap(fps, Ordering::Relaxed) == fps {
        return;
    }
    if let Some(c) = clock.as_mut() {
        let interval = current_interval();
        tracing::info!(?interval, "frame interval: the title's new cap");
        restart(c, interval);
    }
}

/// A new interval starts from now, after the last tick handed out. The
/// generation isolates any in-flight flip from the fresh controller/hold.
fn restart(c: &mut Clock, interval: Duration) {
    let first = LAST.iter().map(|t| t.load(Ordering::Relaxed)).max().unwrap_or(0);
    let start = Instant::now();
    c.interval = interval;
    c.clocks = [EventClock { start, first }; EVENT_KINDS];
    c.flip_interval = interval;
    c.generation = c.generation.wrapping_add(1);
    c.pacer = None;
    framepace::ADAPTIVE_HOLDING.store(false, Ordering::Relaxed);
    VBLANK_HOLD_NS.store(0, Ordering::Relaxed);
}

/// Device method: a frame every `length` microseconds. The period is how
/// many intervals a frame may take to reach the display (pipeline depth),
/// not part of the rate.
pub(crate) extern "system" fn set_interval(
    _: This,
    _output: This,
    length: u32,
    _period: u32,
    _flags: u32,
) -> HRESULT {
    let interval = match length {
        0 => SIXTIETH,
        us => Duration::from_micros(u64::from(us)),
    };
    tracing::info!(?interval, "frame interval: asked by the title");
    let mut clock = clock();
    ASKED_NS.store(interval.as_nanos() as u64, Ordering::Relaxed);
    let interval = current_interval();
    let c = clock.get_or_insert_with(|| Clock::new(Instant::now(), interval, 0));
    restart(c, interval);
    S_OK
}

/// Device method: events are scheduled at every tick.
pub(crate) extern "system" fn schedule(
    _: This,
    _kind: u32,
    _offset: u32,
    _list: *const u8,
    _flags: u32,
) -> HRESULT {
    S_OK
}

/// Frames begun so far (frame waits that ended).
pub fn current() -> u64 {
    FRAME.load(Ordering::Relaxed)
}

/// Per event kind (origin, vblank, flip and later kinds): the last tick a
/// wait for it ended on.
static LAST: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

fn last(kind: u32) -> &'static AtomicU64 {
    &LAST[(kind as usize).min(LAST.len() - 1)]
}

/// The next tick after now and after the last one a wait for `kind` ended
/// on (an event happens once per tick: a wait woken a little early must not
/// let the next one end on the same tick), and how long until it.
#[cfg(test)]
fn next_tick(kind: u32) -> (u64, Duration) {
    let mut clock = clock();
    let now = Instant::now();
    let c = clock.get_or_insert_with(|| Clock::new(now, current_interval(), 0));
    let last_tick = last(kind).load(Ordering::Relaxed);
    let period = c.event_interval(kind, last_tick, 0);
    c.next_tick_with_last(kind, period, now, last_tick)
}

/// The wait the adaptive pacer requests from arrival, capped by the caller's
/// original timeout and never shorter than the native clock wait.
fn adaptive_wait(native: Duration, requested: Duration, limit: Duration) -> Duration {
    native.max(requested.min(limit))
}

/// Device method: blocks until the next tick (or the time-out); an origin
/// wait then hands out the new frame's token. Other events keep the token
/// the title passes. Ticks are absolute (start plus whole intervals), so
/// lateness never accumulates.
pub(crate) extern "system" fn wait(
    _: This,
    kind: u32,
    timeout_ms: u32,
    _list: *const u8,
    flags: u32,
    token: *mut u64,
) -> HRESULT {
    larp_tracy::title_thread_name("title: waits for frame events");
    let _zones = crate::submitzones::enter(crate::submitzones::Place::FrameWait);
    let origin = kind == ORIGIN;
    let limit = Duration::from_millis(u64::from(timeout_ms));
    let now = Instant::now();
    let (tick, native_wait, generation, pacer, interval, poll) = {
        let mut clock = clock();
        let c = clock.get_or_insert_with(|| Clock::new(now, current_interval(), 0));
        let interval = c.interval;
        let poll = limit < interval;
        let generating = kind == FLIP
            && generation_owns_flip(crate::dlssfg::generator_effective(), crate::dlssfg::generating());
        if kind == FLIP {
            if generating || !framepace::enabled() {
                c.pacer = None;
            }
            if c.pacer.is_none() {
                framepace::ADAPTIVE_HOLDING.store(false, Ordering::Relaxed);
            }
        }
        let hold_ns = if kind == FLIP && !generating && !adaptive_holding() {
            VBLANK_HOLD_NS.load(Ordering::Relaxed)
        } else {
            0
        };
        let last_tick = last(kind).load(Ordering::Relaxed);
        let period = c.event_interval(kind, last_tick, hold_ns);
        let (mut tick, mut wait) = c.next_tick_with_last(kind, period, now, last_tick);
        // A blocking wait for an event that has happened since the last wait
        // for it ended (a frame took longer than a tick) ends at once, on the
        // tick that passed: sleeping on to the next one cost 17 ms of every
        // 730 ms frame (one run: "2.0 frame waits sleeping 16.8 ms"). Polls (a
        // time-out shorter than a tick) answer as before.
        if limit >= wait && tick > last_tick + 1 {
            tick -= 1;
            wait = Duration::ZERO;
        }
        let pacer = if kind == FLIP
            && wait <= limit
            && !poll
            && !generating
            && framepace::enabled()
        {
            Some(Arc::clone(c.pacer.get_or_insert_with(Default::default)))
        } else {
            None
        };
        (tick, wait, c.generation, pacer, interval, poll)
    };
    let interval_us = interval.as_micros().min(u128::from(u32::MAX)) as u32;
    INTERVAL_US.store(interval_us, Ordering::Relaxed);
    let _timed = crate::framewaits::call(if poll {
        crate::framewaits::Call::EventPoll
    } else {
        crate::framewaits::Call::EventWait
    });
    let mut effective_wait = native_wait;
    let mut sample = None;
    if let Some(owner) = pacer.as_ref()
        && let Ok(mut guard) = owner.try_lock()
    {
        if let Some(requested) = guard.arrived(now, interval_us) {
            effective_wait = adaptive_wait(native_wait, requested, limit);
        }
        let holding = guard.holding();
        if holding != adaptive_holding() {
            let clock = clock();
            if let Some(c) = clock.as_ref()
                && c.generation == generation
            {
                c.publish_holding(owner, holding);
            }
        }
        sample = Some(guard);
    }
    let wait_us = effective_wait.min(limit).as_micros() as u64;
    crate::framewaits::slept(wait_us);
    crate::hitch::note_us(crate::hitch::FRAME_WAIT, wait_us);
    let hr = if native_wait > limit {
        sleep_then_spin(limit);
        TIMEOUT
    } else {
        sleep_then_spin(effective_wait);
        last(kind).fetch_max(tick, Ordering::Relaxed);
        S_OK
    };
    if hr == S_OK
        && let Some(mut guard) = sample
    {
        guard.released(Instant::now());
    }
    #[cfg(feature = "diagnostics")]
    {
        use crate::copystat::{C, add};
        add(C::PaceWaits, 1);
        add(C::PaceUs, wait_us);
    }
    // A frame begun on a time-out takes no tick: its flip still does.
    if origin && (hr == S_OK || flags & TOKEN_ON_TIMEOUT != 0) {
        // Tokens count frames (consecutive), not ticks.
        let frame = FRAME.fetch_add(1, Ordering::Relaxed) + 1;
        // The title's frame as it begins one: the origin event's new token.
        larp_tracy::frame_mark_named!("title frame (origin event)");
        crate::sharpen::trim_disabled();
        crate::framewarp::WarpWork::trim_disabled();
        crate::host::tick();
        crate::cardmem::pressure_tick(frame);
        crate::stall::start();
        crate::cpusample::start();
        crate::reflex::submit_begin();
        if !token.is_null() {
            // SAFETY: checked non-null; the title passes its token.
            unsafe { token.write(frame) };
        }
    }
    #[cfg(feature = "diagnostics")]
    tracing::trace!(
        kind,
        timeout_ms,
        flags,
        hr,
        tick,
        wait_us = wait_us,
        frame = current(),
        "frame wait: returned"
    );
    hr
}

/// Device method: no statistics are kept, so none are returned.
pub(crate) extern "system" fn statistics(
    _: This,
    _token: u64,
    _kinds: u32,
    count: *mut u32,
    _out: *mut u8,
) -> HRESULT {
    if !count.is_null() {
        // SAFETY: checked non-null.
        unsafe { count.write(0) };
    }
    S_OK
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wait_margin_is_off_or_an_integral_window() {
        for s in [None, Some("0"), Some("-20"), Some("250.5"), Some("nan")] {
            assert_eq!(spin_us(s), 0);
        }
        assert_eq!(spin_us(Some("5")), 100);
        assert_eq!(spin_us(Some(" 1500 ")), 1500);
        assert_eq!(spin_us(Some("3001")), 3000);
    }

    #[test]
    fn the_cap_paces_in_place_of_a_stale_interval() {
        let sixtieth = SIXTIETH;
        assert_eq!(paced(sixtieth, 30), Duration::from_nanos(33_333_333));
        assert_eq!(paced(sixtieth, 40), Duration::from_millis(25));
        // No cap seen: the title's own.
        assert_eq!(paced(sixtieth, 0), sixtieth);
    }

    #[test]
    fn the_clock_keeps_to_the_cap_and_to_the_title_without_one() {
        let interval = || clock().as_ref().map(|c| c.interval);
        // A cap seen before the clock is made by a wait.
        set_cap(40);
        next_tick(ORIGIN);
        assert_eq!(interval(), Some(Duration::from_millis(25)));
        // The title asking for another interval does not undo it.
        set_interval(std::ptr::null_mut(), std::ptr::null_mut(), 33_333, 0, 0);
        assert_eq!(interval(), Some(Duration::from_millis(25)));
        // The cap taken away: the title's last interval again.
        set_cap(0);
        assert_eq!(interval(), Some(Duration::from_micros(33_333)));
        *clock() = None;
    }

    #[test]
    fn default_on_switches_require_an_explicit_off_word() {
        for value in [None, Some(""), Some("1"), Some("on"), Some("true"), Some("yes"), Some("junk")] {
            assert!(default_on(value), "{value:?}");
        }
        for value in ["0", "off", " OFF ", "false", "No"] {
            assert!(!default_on(Some(value)), "{value:?}");
        }
    }

    #[test]
    fn sleep_spin_split_keeps_zero_overhead_and_caps_spin_tail_at_1500us() {
        assert_eq!(sleep_spin_split(Duration::ZERO), (Duration::ZERO, Duration::ZERO));
        assert_eq!(
            sleep_spin_split(Duration::from_micros(500)),
            (Duration::ZERO, Duration::from_micros(500))
        );
        assert_eq!(
            sleep_spin_split(Duration::from_micros(1500)),
            (Duration::ZERO, Duration::from_micros(1500))
        );
        assert_eq!(
            sleep_spin_split(Duration::from_micros(1501)),
            (Duration::from_micros(1), Duration::from_micros(1500))
        );
    }

    #[test]
    fn relative_deadlines_are_bounded() {
        assert_eq!(timer_request(Duration::ZERO), None);
        for (ns, ticks) in [(1, -1), (99, -1), (100, -1), (101, -2), (999_999, -10_000)] {
            assert_eq!(timer_request(Duration::from_nanos(ns)), Some((ticks, 50)));
        }
        assert_eq!(timer_request(Duration::from_micros(7_733)), Some((-77_330, 57)));
        assert_eq!(timer_request(Duration::from_millis(u64::from(u32::MAX) - 50)), None);
        assert_eq!(timer_request(Duration::MAX), None);
    }

    #[test]
    fn a_waitable_timer_uses_the_original_deadline_and_measures_overshoot() {
        let epoch = Instant::now();
        let us = Duration::from_micros;
        let deadline = epoch + us(8_333);
        for (jitter, late) in [(0, 0), (300, 0), (600, 0), (850, 250)] {
            let time = std::cell::Cell::new(epoch);
            let now = || {
                let t = time.get();
                time.set(t + us(1));
                t
            };
            let precise = |wake: Instant| {
                assert_eq!(wake, deadline - TIMER_MARGIN);
                time.set(wake + us(jitter));
                true
            };
            let actual = wait_with_timer(deadline, now, |_| unreachable!(), Some(precise));
            assert_eq!(actual, (us(8_333 + late), us(late)));
        }
    }

    #[test]
    fn failed_or_unavailable_timer_only_sleeps_for_the_remaining_slack() {
        let epoch = Instant::now();
        let us = Duration::from_micros;
        let deadline = epoch + us(8_000);
        for (spent, fallback) in [(0, 6_500), (2_000, 4_500), (6_500, 0), (7_900, 0), (8_700, 0)] {
            let time = std::cell::Cell::new(epoch);
            let now = || {
                let t = time.get();
                if t < deadline {
                    time.set(t + us(1));
                }
                t
            };
            let failed = |_: Instant| {
                time.set(epoch + us(spent));
                false
            };
            let mut slept = None;
            let sleep = |d: Duration| {
                slept = Some(d);
                time.set(time.get() + d);
            };
            let actual = wait_with_timer(deadline, now, sleep, Some(failed));
            assert_eq!(slept, (fallback != 0).then_some(us(fallback)));
            assert_eq!(actual, (us(spent.max(8_000)), us(spent.saturating_sub(8_000))));
        }
    }

    #[test]
    fn short_or_expired_waits_never_open_or_arm_a_timer() {
        let epoch = Instant::now();
        let us = Duration::from_micros;
        for offset in [0, 1, 600, 900] {
            let mut t = epoch + us(offset);
            let now = || {
                let instant = t;
                t += us(1);
                instant
            };
            let actual = wait_with_timer(epoch + TIMER_MARGIN, now, |_| unreachable!(), Some(|_| unreachable!()));
            assert_eq!(
                actual,
                (
                    TIMER_MARGIN.saturating_sub(us(offset)),
                    us(offset).saturating_sub(TIMER_MARGIN)
                )
            );
        }
    }

    #[test]
    fn effective_generation_owns_flips_before_and_between_generated_presents() {
        assert!(generation_owns_flip(true, false));
        assert!(generation_owns_flip(false, true));
        assert!(generation_owns_flip(true, true));
        assert!(!generation_owns_flip(false, false));
    }

    #[test]
    fn adaptive_holds_never_shorten_the_native_wait_or_exceed_the_limit() {
        let us = Duration::from_micros;
        assert_eq!(adaptive_wait(us(1_000), us(5_000), us(12_000)), us(5_000));
        assert_eq!(adaptive_wait(us(8_000), us(2_000), us(12_000)), us(8_000));
        assert_eq!(adaptive_wait(us(1_000), us(40_000), us(12_000)), us(12_000));
        assert_eq!(adaptive_wait(Duration::ZERO, us(4_000), us(12_000)), us(4_000));
        assert_eq!(adaptive_wait(Duration::ZERO, Duration::ZERO, us(12_000)), Duration::ZERO);
    }

    #[test]
    fn vblanks_shorten_only_flip_without_restarting_or_feeding_back_into_the_cap() {
        let start = Instant::now();
        let cap = Duration::from_micros(33_333);
        let held = Duration::from_micros(33_300);
        let mut clock = Clock::new(start, cap, 0);
        let pacer = Arc::new(Mutex::new(framepace::Pacer::default()));
        clock.pacer = Some(pacer.clone());
        let ns = held.as_nanos() as u64;
        assert_eq!(clock.event_interval(ORIGIN, 0, ns), cap);
        assert_eq!(clock.event_interval(FLIP, 0, ns), held);
        assert_eq!(clock.clocks[FLIP as usize].start, start);
        assert_eq!(clock.clocks[FLIP as usize].first, 0);
        assert_eq!(clock.event_interval(FLIP, 90_000, 0), cap);
        assert_eq!(clock.clocks[FLIP as usize].start, start + held * 90_000);
        assert_eq!(clock.clocks[FLIP as usize].first, 90_000);
        assert_eq!(clock.event_interval(FLIP, 90_000, ns), held);
        assert_eq!(clock.interval, cap);
        assert_eq!(clock.clocks[ORIGIN as usize].start, start);
        assert_eq!(clock.clocks[ORIGIN as usize].first, 0);
        assert!(Arc::ptr_eq(clock.pacer.as_ref().unwrap(), &pacer));
    }

    #[test]
    fn adaptive_hold_state_is_tied_to_the_live_clock_and_controller() {
        framepace::ADAPTIVE_HOLDING.store(false, Ordering::Relaxed);
        let mut clock = Clock::new(Instant::now(), SIXTIETH, 0);
        let owner = Arc::new(Mutex::new(framepace::Pacer::default()));
        clock.pacer = Some(owner.clone());
        clock.publish_holding(&owner, true);
        assert!(adaptive_holding());
        clock.publish_holding(&owner, false);
        assert!(!adaptive_holding());
        // A retired controller cannot re-engage the guard.
        let retired = Arc::new(Mutex::new(framepace::Pacer::default()));
        clock.pacer = None;
        clock.publish_holding(&retired, true);
        assert!(!adaptive_holding());
        clock.pacer = Some(owner.clone());
        clock.publish_holding(&owner, true);
        assert!(adaptive_holding());
        // A restart drops the controller, increments the generation and
        // invalidates the old owner.
        let generation = clock.generation;
        restart(&mut clock, Duration::from_millis(25));
        assert!(clock.pacer.is_none());
        assert_eq!(clock.generation, generation.wrapping_add(1));
        assert!(!adaptive_holding());
        clock.publish_holding(&owner, true);
        assert!(!adaptive_holding());
    }

    #[test]
    fn flip_clock_restart_discards_divisor_hold_and_controller() {
        let start = Instant::now();
        let mut clock = Clock::new(start, Duration::from_micros(33_333), 0);
        let held = Duration::from_micros(33_300);
        clock.pacer = Some(Arc::new(Mutex::new(framepace::Pacer::default())));
        assert_eq!(clock.event_interval(FLIP, 0, held.as_nanos() as u64), held);
        clock.interval = Duration::from_millis(25);
        clock.flip_interval = clock.interval;
        clock.clocks = [EventClock { start, first: 0 }; EVENT_KINDS];
        clock.pacer = None;
        assert_eq!(
            clock.event_interval(FLIP, 0, held.as_nanos() as u64),
            Duration::from_millis(25)
        );
    }

    #[test]
    fn player_cap_above_30_holds_over_title_30hz_requests() {
        let title_30hz = Duration::from_micros(33_333);
        let title_60hz = Duration::from_micros(16_667);
        for fps in [40u32, 60, 120, 240] {
            let expected = Duration::from_nanos(1_000_000_000 / u64::from(fps));
            assert_eq!(paced(title_30hz, fps), expected);
            assert_eq!(paced(title_60hz, fps), expected);
        }
        // Without a cap, the title's requested interval stands.
        assert_eq!(paced(title_30hz, 0), title_30hz);
        assert_eq!(paced(title_60hz, 0), title_60hz);
    }
}
