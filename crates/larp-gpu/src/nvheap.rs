//! NVIDIA's shader heap for this program, as 'crate::nvprofile::apply'
//! found or left it at the start, kept for the device-removal report:
//! with the heap at the driver's default a removal minutes into play is
//! the known one, and the report is where a reader looks for the cause.
//!
//! Adapted from larpcity PR #6875 (gamingwithhomie, GPL-3.0-or-later):
//! upstream reads a heap size in MiB from the driver profile; this tree's
//! setting is a bit in the profile that 'nvprofile::apply' sets at
//! startup, so what is kept here is that outcome, not a size.

use std::sync::OnceLock;

/// What the start-up profile step found or did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heap {
    /// The bit was already in this program's profile: the heap is raised.
    Set,
    /// The bit was written at this startup: the driver may have read the
    /// profile before the write, so this run may still have the default.
    Written,
    /// The bit is not set (writing it was refused).
    Unset,
}

/// The outcome as read at the start. Not set: nobody read it (no NVIDIA
/// driver profile here, so apply() told nothing).
static HEAP: OnceLock<Heap> = OnceLock::new();

/// Told once by 'crate::nvprofile::apply' when it has read the profile.
pub fn shader_heap_is(heap: Heap) {
    let _ = HEAP.set(heap);
}

/// The line for a device removal: none when nobody read the profile or
/// the bit was already set; else what it is and how to set it.
fn note(heap: Option<Heap>) -> Option<String> {
    match heap? {
        Heap::Set => None,
        Heap::Unset => Some(
            "device removal with NVIDIA's shader heap setting not in this program's driver profile: a known cause of 0x887A0005 minutes into play; 'larp nvprofile' as Administrator sets it (takes effect at the next start)".to_owned(),
        ),
        Heap::Written => Some(
            "device removal with NVIDIA's shader heap setting written at startup, which the driver may have read the profile before: this run may still have the driver's default heap, a known cause of 0x887A0005 minutes into play; 'larp nvprofile' as Administrator sets it for certain (takes effect at the next start)".to_owned(),
        ),
    }
}

/// Called once when the host device is found removed: says 'note' in
/// the log, if there is one. The caller checks the advice switch.
pub(crate) fn note_removal() {
    if let Some(line) = note(HEAP.get().copied()) {
        tracing::error!("{line}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_heap_nobody_read_says_nothing() {
        assert_eq!(note(None), None);
    }

    #[test]
    fn a_heap_already_set_says_nothing() {
        assert_eq!(note(Some(Heap::Set)), None);
    }

    #[test]
    fn an_unset_heap_is_named_with_the_command_that_sets_it() {
        let line = note(Some(Heap::Unset)).unwrap();
        assert!(line.contains("not in this program's driver profile") && line.contains("larp nvprofile"), "{line}");
    }

    #[test]
    fn a_heap_written_at_startup_is_named_as_maybe_unread() {
        let line = note(Some(Heap::Written)).unwrap();
        assert!(line.contains("may have read the profile before") && line.contains("larp nvprofile"), "{line}");
    }
}
