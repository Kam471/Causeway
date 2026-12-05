//! A watch on the layer's waits for the card (`VICTORY_CARD_WAIT_WATCH=1`;
//! off by default: such a wait has no end but the card's, as before).
//!
//! A run that stops in one of them says nothing: the long-session stops
//! whose last records were BLAS builds could be the card never finishing,
//! a lost device whose fence never moves, or a deadlock of ours that only
//! looks like a wait. With the watch, a wait past [`FIRST`] says so once,
//! then asks the device every [`SLICE`] whether it was removed and fails the
//! run with the reason if it was; a wait that ends after the warning says
//! how long it took. The success path is the same wait, in slices.
//!
//! From larp (cnf, 1c2a608, GPL-3.0-or-later), `host.rs` `wait_card` and
//! `wait_long`, which it keeps to diagnostics builds.

use std::time::{Duration, Instant};

use super::*;
use windows::Win32::Foundation::{WAIT_EVENT, WAIT_TIMEOUT};

/// How long a wait runs before it is said to be long.
pub(super) const FIRST: Duration = Duration::from_secs(10);
/// How often a long wait asks whether the device is gone.
pub(super) const SLICE: Duration = Duration::from_secs(1);

pub(super) fn on() -> bool {
    crate::asked_for!("VICTORY_CARD_WAIT_WATCH")
}

/// What a watched wait does after a wait slice ends (`signalled`), `waited`
/// into it, the device `removed` or not.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Next {
    /// The fence's event came: done.
    Done,
    /// Still waiting, and first past [`FIRST`]: say so, then wait on.
    Warn,
    /// Still waiting: wait another slice.
    Again,
    /// The device was removed: fail the run.
    Lost,
}

/// [`Next`] for a slice: `warned` once the wait has said it is long.
pub(super) fn next(signalled: bool, waited: Duration, warned: bool, removed: bool) -> Next {
    if signalled {
        Next::Done
    } else if removed {
        Next::Lost
    } else if !warned && waited >= FIRST {
        Next::Warn
    } else {
        Next::Again
    }
}

/// Waits for `event` as `WaitForSingleObject(event, INFINITE)` does, with
/// the watch: the wait status it ends with.
pub(super) fn wait(event: HANDLE, context: &str, target: u64) -> WAIT_EVENT {
    let start = Instant::now();
    let mut warned = false;
    let mut slice = FIRST;
    loop {
        // SAFETY: the caller's event, alive for the whole wait.
        let status = unsafe { WaitForSingleObject(event, slice.as_millis() as u32) };
        if status != WAIT_TIMEOUT {
            if warned {
                tracing::warn!(
                    context,
                    target,
                    ms = start.elapsed().as_millis() as u64,
                    "card wait: ended after all"
                );
            }
            return status;
        }
        let removed = HOST
            .get()
            .and_then(Option::as_ref)
            // SAFETY: a live device.
            .is_some_and(|h| unsafe { h.device.GetDeviceRemovedReason() }.is_err());
        match next(false, start.elapsed(), warned, removed) {
            Next::Done => return status,
            Next::Lost => fail(format_args!(
                "{context}: the device was removed while waiting for fence value {target} ({} s)",
                start.elapsed().as_secs()
            )),
            Next::Warn => {
                warned = true;
                tracing::warn!(
                    context,
                    target,
                    s = start.elapsed().as_secs(),
                    "card wait: not ended yet, asking the device every second"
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

    /// A wait ends when its event comes, whatever else; a removed device
    /// fails it; it warns once, at [`FIRST`]; otherwise it waits on.
    #[test]
    fn a_watched_wait_warns_once_and_fails_on_a_lost_device() {
        assert_eq!(next(true, FIRST * 3, true, true), Next::Done);
        assert_eq!(next(false, SLICE, false, true), Next::Lost);
        assert_eq!(next(false, FIRST - SLICE, false, false), Next::Again);
        assert_eq!(next(false, FIRST, false, false), Next::Warn);
        assert_eq!(next(false, FIRST + SLICE, true, false), Next::Again);
    }
}
