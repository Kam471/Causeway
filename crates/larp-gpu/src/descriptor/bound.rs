//! The counters and the shape cap `LARP_VIEW_SHAPES` needs (extras package,
//! GPL-3.0-or-later).
//!
//! What is ported of the package's `bound` module: the cap of the shape
//! table (the last shape number is the ring's, so the table stops one short
//! of it while the switch is set: a record's shape number must never be
//! mistaken for `super::setnames::FRAMED_SHAPE`) and the counts the ring's
//! line reads.
//!
//! Not ported, with the package's own verdicts as the reason:
//! `LARP_HEAP_BOUND` (a report on the shape and view tables) and
//! `LARP_CAP_GUARD` (table-entry records of placed views carrying a slot,
//! the view table's entries of placed views bounded at 524,288 with the
//! ended views' grave). The guard failed its must-be-zero (binds of ended
//! entries: 91,447 and 59,943 in two flights) and `LARP_VIEW_SHAPES`
//! superseded it; `LARP_SHAPE_CAP` was the guard's test hook.
//!
//! Off (every switch unset): `cap` is `super::SHAPES`, the counts are never
//! written and the line says nothing.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// The number of shapes at which the table is full: `super::SHAPES`, or one
/// less while `LARP_VIEW_SHAPES` is set (the highest number names the
/// ring's views).
pub(super) fn cap() -> usize {
    if super::setnames::mode() == super::setnames::Mode::Off {
        super::SHAPES
    } else {
        super::SHAPES - 1
    }
}

/// What the ring counts (the names the package's enum uses for these).
#[derive(Clone, Copy)]
#[repr(usize)]
pub(super) enum C {
    /// Named by the ring (`1`).
    NameMade,
    /// Would be named (`report`).
    NameWould,
    /// Numbered as a shape because seen in a later frame too.
    NamePromoted,
    /// No ring slot idle enough: numbered as today.
    NameRingFull,
    /// The ring grew.
    NameRingGrown,
    /// Binds checked against the ring (`verify`).
    NameChecked,
    /// MUST BE ZERO (`verify`): the ring's view differs from the record's.
    NameDiffer,
    /// MUST BE ZERO (`verify`): a bind of a record whose ring slot would be
    /// taken again.
    NameGoneVerify,
    /// MUST BE ZERO (`1`): a bind of a record whose ring slot was taken
    /// again (a null view).
    NameGone,
    End,
}
const N: usize = C::End as usize;

static WIN: [AtomicU64; N] = [const { AtomicU64::new(0) }; N];

pub(super) fn add(c: C) {
    WIN[c as usize].fetch_add(1, Relaxed);
}

/// Straight to the totals (the same store here: the counts are atomics, not
/// a thread's).
pub(super) fn add_now(c: C) {
    add(c);
}

/// The last 5 s of counts, zeroed as they are read.
pub(super) fn window() -> [u64; N] {
    std::array::from_fn(|i| WIN[i].swap(0, Relaxed))
}
