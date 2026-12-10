//! Which thread a report or a worker is on (extras package, GPL-3.0-or-later).
//!
//! The extras package told a make that fell on a frame thread from one that
//! fell on the layer's own workers through its `LARP_HOST_STALL` and
//! `LARP_REFLEX_SPLIT` reports (`crate::hoststall::frame_thread`). This
//! tree ports neither report, so the one thing here is the distinction those
//! ports need: the threads the layer starts itself (the heap-ahead, copy-slab
//! and buffer-ahead workers) mark themselves, and every other thread - the
//! title's recording, render and submit threads and the layer's frame threads
//! - counts as a frame thread. The mark is a thread-local cell: no lock, no
//! allocation, and nothing is read unless a switch is on.
//!
//! Off (every switch unset) nothing calls either function.

use std::cell::Cell;

thread_local! {
    /// The calling thread is a worker of the layer's own (not a frame path).
    static WORKER: Cell<bool> = const { Cell::new(false) };
}

/// The calling thread is one of the layer's workers (called first by each).
pub(crate) fn mark_worker() {
    WORKER.set(true);
}

/// Whether the calling thread is not one of the layer's own workers: a frame
/// thread by this module's rule.
pub(crate) fn frame_thread() -> bool {
    !WORKER.get()
}
