//! D3DMetal can retire a fence after ignoring the work in front of it
//! (WinMac 9f4adbb9). Detect a stopped queue without waiting on healthy
//! frames. An isolated copy has to fail too before we consider replacing
//! a queue. No already-submitted work is replayed.

#[cfg(windows)]
mod monitor;
#[cfg(windows)]
pub(crate) use monitor::{Queue, confirm_pair, enabled, exercise, exercise_pair};

/// A new readback allocation can retain the contents of an earlier
/// marker on Wine. Do not restart the sequence with a new marker or
/// queue. No ticket collides with the device-removal value.
fn ticket(next: &std::sync::atomic::AtomicU64) -> Option<u64> {
    use std::sync::atomic::Ordering::Relaxed;
    next.fetch_update(Relaxed, Relaxed, |v| v.checked_add(1))
        .ok()
}

const fn stamp(ticket: u64) -> [u64; 2] {
    [ticket, !ticket]
}

/// A completed fence is necessary before touching the mapped bytes.
/// Device removal does not imply completion even though it returns the largest
/// possible value. Neither a busy GPU nor a timeout proves lost work.
fn retired(ticket: u64, completed: u64) -> Result<bool, &'static str> {
    if completed == u64::MAX {
        Err("device removed during queue check")
    } else {
        Ok(completed >= ticket)
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Decision {
    Keep,
    Replace,
    Stop,
}

fn after_retry(delivered: bool, replaced: bool) -> Decision {
    match (delivered, replaced) {
        (true, _) => Decision::Keep,
        (false, false) => Decision::Replace,
        (false, true) => Decision::Stop,
    }
}

/// Recovery is rare. Running a healthy queue check or seeing the same
/// error counter again should not introduce a synchronous drain.
pub(super) fn inspect_locks(lost: bool, reported: u32, checked: u32) -> bool {
    lost || reported != checked
}

#[cfg(test)]
mod tests {
    #[test]
    fn inspect_once_after_loss_or_a_new_counter_even_at_rollover() {
        assert!(!super::inspect_locks(false, 0, 0));
        assert!(!super::inspect_locks(false, 123, 123));
        assert!(super::inspect_locks(true, 123, 123));
        assert!(super::inspect_locks(false, 123, 122));
        assert!(super::inspect_locks(false, 0, u32::MAX));
    }

    use super::*;

    #[test]
    fn a_fence_must_retire_without_device_removal() {
        assert_eq!(retired(2, 1), Ok(false));
        assert_eq!(retired(2, 2), Ok(true));
        assert_eq!(retired(2, 3), Ok(true));
        assert!(retired(2, u64::MAX).is_err());
    }

    #[test]
    fn both_words_must_change_even_when_the_low_half_wraps() {
        let mut last = [0, 0];
        for ticket in [1, 2, u32::MAX as u64, 1 << 32, (1 << 32) + 1, u64::MAX - 1] {
            let next = stamp(ticket);
            assert_ne!(next, last);
            assert_ne!(next, [next[0], last[1]]);
            assert_ne!(next, [last[0], next[1]]);
            last = next;
        }
    }

    #[test]
    fn fresh_buffers_never_accept_a_recycled_ticket() {
        use std::sync::atomic::AtomicU64;
        let seq = AtomicU64::new(1);
        let recycled = stamp(ticket(&seq).unwrap());
        assert_ne!(stamp(ticket(&seq).unwrap()), recycled);
        let end = AtomicU64::new(u64::MAX - 1);
        assert_eq!(ticket(&end), Some(u64::MAX - 1));
        assert_eq!(ticket(&end), None);
        assert_eq!(ticket(&end), None);
    }

    #[test]
    fn never_switch_on_one_miss_or_replace_a_second_time() {
        assert_eq!(after_retry(true, false), Decision::Keep);
        assert_eq!(after_retry(true, true), Decision::Keep);
        assert_eq!(after_retry(false, false), Decision::Replace);
        assert_eq!(after_retry(false, true), Decision::Stop);
    }
}
