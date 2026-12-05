//! A watch on the layer's waits for the card in normal builds
//! (`LARP_CARD_WAIT_WATCH=1`; off by default: such a wait is one
//! `WaitForSingleObject(INFINITE)`, as before).
//!
//! A run that stops inside one of them says nothing: the card never
//! finishing, a removed device whose fences never move, and a deadlock of
//! ours that only looks like a card wait all look the same. With the watch
//! a wait past [`FIRST`] says so once; then every [`SLICE`] it asks the
//! device whether it was removed and says so once, with the reason, if it
//! was; a wait that ends after the warning says how long it took. It only
//! logs: the wait goes on until its event comes, as without it (the
//! diagnostics builds' `wait_long` fails the run instead).
//!
//! Ported from Causeway pull request 5 (`VICTORY_CARD_WAIT_WATCH`,
//! `crates/victory-gpu/src/host/card_wait.rs`), itself from larp's own
//! diagnostics-only `wait_card` and `wait_long` (cnf, 1c2a608,
//! GPL-3.0-or-later); the run is not failed here.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HANDLE, WAIT_TIMEOUT};
use windows::Win32::System::Threading::{INFINITE, WaitForSingleObject};

/// How long a wait runs before it is said to be long.
pub(crate) const FIRST: Duration = Duration::from_secs(10);
/// How often a long wait asks whether the device is gone.
pub(crate) const SLICE: Duration = Duration::from_secs(1);

/// The longest wait that ended since the last take, in microseconds.
static LONGEST_US: AtomicU64 = AtomicU64::new(0);

/// The longest wait for the card that ended since the last call, and 0 for
/// none: for the long-frame line, whose frames a blocking wait is one cause
/// of. Every wait records its length, watched or not.
pub(crate) fn take_longest() -> Duration {
    Duration::from_micros(LONGEST_US.swap(0, Ordering::Relaxed))
}

/// Records a wait that ended at `since`.
fn ended(since: Instant) {
    let us = since.elapsed().as_micros().min(u128::from(u64::MAX)) as u64;
    LONGEST_US.fetch_max(us, Ordering::Relaxed);
}

/// Whether the watch is on (`LARP_CARD_WAIT_WATCH=1`).
pub(crate) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("LARP_CARD_WAIT_WATCH").is_some_and(|v| v == "1"))
}

/// What a watched wait says after a slice ends with its event not come,
/// `waited` into it: `warned` once it has said it is long, `told` once it
/// has said the device is removed.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Next {
    /// Nothing to say: wait another slice.
    Again,
    /// First past [`FIRST`]: say the wait is long.
    Warn,
    /// The device was removed (said once): say so with its reason.
    Lost,
}

/// [`Next`] for a slice. Pure.
pub(crate) fn next(waited: Duration, warned: bool, removed: bool, told: bool) -> Next {
    if removed && !told {
        Next::Lost
    } else if !warned && waited >= FIRST {
        Next::Warn
    } else {
        Next::Again
    }
}

/// Waits for `event` as `WaitForSingleObject(event, INFINITE)` does; with
/// the watch on, in slices that log as [`next`] says. `what`: the waiter.
pub(crate) fn wait(event: HANDLE, what: &str) {
    let start = Instant::now();
    if !on() {
        // SAFETY: the caller's event, alive for the whole wait.
        unsafe { WaitForSingleObject(event, INFINITE) };
        ended(start);
        return;
    }
    let (mut warned, mut told) = (false, false);
    let mut slice = FIRST;
    loop {
        // SAFETY: the caller's event, alive for the whole wait.
        if unsafe { WaitForSingleObject(event, slice.as_millis() as u32) } != WAIT_TIMEOUT {
            if warned {
                tracing::warn!(what, ms = start.elapsed().as_millis() as u64, "card wait: ended after all");
            }
            ended(start);
            return;
        }
        // SAFETY: a plain query of a live device.
        let reason = crate::host::host().and_then(|h| unsafe { h.device.GetDeviceRemovedReason() }.err());
        match next(start.elapsed(), warned, reason.is_some(), told) {
            Next::Lost => {
                told = true;
                warned = true;
                tracing::error!(
                    what,
                    s = start.elapsed().as_secs(),
                    reason = %reason.map(|e| e.to_string()).unwrap_or_default(),
                    "card wait: the device was removed while waiting (waiting on; its fences may never move)"
                );
            }
            Next::Warn => {
                warned = true;
                tracing::warn!(
                    what,
                    s = start.elapsed().as_secs(),
                    "card wait: not ended after 10 s and the device is not removed (the card still busy, or a fence nothing signals); asking the device every second"
                );
            }
            Next::Again => {}
        }
        slice = SLICE;
    }
}

#[cfg(test)]
mod tests {
    use super::{FIRST, Next, SLICE, next};

    /// A removed device is said once (before the long-wait warning if both
    /// are due); the long wait is said once, at [`FIRST`]; else nothing.
    #[test]
    fn a_watched_wait_warns_once_and_says_a_lost_device_once() {
        assert_eq!(next(SLICE, false, true, false), Next::Lost);
        assert_eq!(next(FIRST * 2, false, true, false), Next::Lost);
        assert_eq!(next(FIRST * 2, true, true, true), Next::Again);
        assert_eq!(next(FIRST - SLICE, false, false, false), Next::Again);
        assert_eq!(next(FIRST, false, false, false), Next::Warn);
        assert_eq!(next(FIRST + SLICE, true, false, false), Next::Again);
    }
}
