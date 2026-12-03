//! What the line's next submission will ask about and refresh, found by a
//! thread of ours while this one is in its later steps
//! (`VICTORY_ASK_NEXT=1`; off by default).
//!
//! The thread that prepares submissions does them one after the other, and
//! the first thing it does for each is a question: which pages did the title
//! write? Its three parts (the walk over the lists for the ranges, the
//! question to the kernel, the walk for what is refreshed in front) look only
//! at lists the title has handed over and at title memory, so they can be
//! done for the next submission while this one sends its bytes and copies.
//!
//! Who touches what:
//!
//! - The lists: they stand in the line ([`crate::queue`]), and only the
//!   line's own thread takes them out. It waits for the look before it does
//!   ([`settle`]). Each list's steps are behind a lock of the list's own.
//! - The write watch: a look takes the same holds and the same journal lock as
//!   any other asking (`crate::watch::ask_next`), so nobody finds a page reset
//!   and not yet noted.
//! - Title memory written by us in between: told, and asked about again
//!   (`crate::watch::touched`). Written where nobody tells: all is asked anew.
//! - Nothing here takes the submission lock, the line's, or a helper's.
//!
//! What was found is for the very next submission, or for nobody.

use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Instant;

use windows::core::Interface;

use super::{Batch, HostList};

/// Whether the line's next submission is looked at ahead.
pub(crate) fn on() -> bool {
    crate::watch::next_on()
}

/// Since the last frame-rate line: looks begun; taken whole; taken for the
/// asking alone (the submission was a part of what was looked at); not taken;
/// pages asked about again; askings made anew all the same; nanoseconds the
/// looks took; nanoseconds the line's thread waited for one; submissions with
/// the one behind them not known; looks taken back before they began.
static COUNTS: [AtomicU64; 10] = [const { AtomicU64::new(0) }; 10];

/// The lists of a submission to come, part by part.
struct Look(Vec<Vec<*const HostList>>);

// SAFETY: the lists stand in the line until the thread that made the look has
// waited for it or taken it back ([`settle`]); what is read of them is behind
// locks of theirs.
unsafe impl Send for Look {}

enum Stage {
    Waiting(Look),
    Going,
    /// `None`: there is nothing to be had (any more).
    Done(Option<Box<Found>>),
}

type Shared = Arc<(Mutex<Stage>, Condvar)>;

/// What a look found.
pub(super) struct Found {
    /// The lists it looked at ([`key`]), and where its parts but the first
    /// begin among them.
    lists: Vec<(usize, usize)>,
    parts: Vec<usize>,
    /// The walks over them ([`Batch::copy_spans`], [`Batch::front_look`]).
    batch: Batch,
    due: Option<Vec<Arc<crate::texture::Staging>>>,
    /// The page ranges asked about.
    asked: Vec<(usize, usize)>,
}

/// On the line's thread.
struct Ours {
    /// What the line will do next, as it looked when this submission began.
    seen: Vec<Vec<*const HostList>>,
    begun: Option<Shared>,
    found: Option<Box<Found>>,
}

thread_local! {
    static OURS: RefCell<Ours> = const { RefCell::new(Ours { seen: Vec::new(), begun: None, found: None }) };
}

/// The last look's [`Batch`], emptied.
static SPARE: Mutex<Option<Batch>> = Mutex::new(None);

/// What tells a list, and its steps as they were looked at (steps are only
/// ever added).
fn key(list: &HostList) -> (usize, usize) {
    (list.list.as_raw() as usize, list.deferred().copies.len())
}

#[derive(Debug, PartialEq)]
enum Fit {
    Whole,
    Within,
    No,
}

/// What was found of `lists`, with parts beginning at `parts`, for a
/// submission of `runs` with parts at `theirs`, which count `ours` lists in
/// front.
fn fit(lists: &[(usize, usize)], parts: &[usize], runs: &[(usize, usize)], theirs: &[usize], ours: usize) -> Fit {
    if runs.is_empty() || !runs.iter().all(|run| lists.contains(run)) {
        return Fit::No;
    }
    if lists == runs && parts.len() == theirs.len() && parts.iter().zip(theirs).all(|(a, b)| a + ours == *b) {
        return Fit::Whole;
    }
    Fit::Within
}

impl Look {
    /// # Safety
    /// The lists live until it returns.
    unsafe fn find(&self) -> Box<Found> {
        // SAFETY: the caller's word.
        let mut parts = self.0.iter().map(|part| part.iter().map(|&list| unsafe { &*list }).collect::<Vec<&HostList>>());
        let mut runs = parts.next().unwrap_or_default();
        let mut begins = Vec::new();
        for part in parts {
            // (As the line takes them along.)
            if !super::joinable(runs.iter().copied(), &part) {
                break;
            }
            begins.push(runs.len());
            runs.extend(part);
        }
        // (The submission's first step, which then finds it done.)
        if super::coming_at_submit() {
            runs.iter().for_each(|list| list.take_coming());
        }
        // (Before the walks: a step added since tells the lists apart.)
        let lists = runs.iter().map(|list| key(list)).collect();
        let mut batch = SPARE.lock().unwrap_or_else(|e| e.into_inner()).take().unwrap_or_default();
        batch.copy_spans(&runs);
        batch.asked_ranges();
        let due = super::refresh_front().then(|| batch.front_look(&runs, &begins));
        let asked = crate::watch::ask_next(&batch.ranges);
        Box::new(Found { lists, parts: begins, batch, due, asked })
    }
}

/// A look begun, and what it found: told when this is dropped, however the
/// look ends (the line's thread waits for it).
struct Ends<'a>(&'a Shared, Option<Box<Found>>);

impl Drop for Ends<'_> {
    fn drop(&mut self) {
        *self.0.0.lock().unwrap_or_else(|e| e.into_inner()) = Stage::Done(self.1.take());
        self.0.1.notify_all();
    }
}

/// A look, on its thread.
fn look(shared: &Shared) {
    let taken = {
        let mut stage = shared.0.lock().unwrap_or_else(|e| e.into_inner());
        match std::mem::replace(&mut *stage, Stage::Going) {
            Stage::Waiting(look) => look,
            // (Taken back.)
            other => {
                *stage = other;
                return;
            }
        }
    };
    let mut ends = Ends(shared, None);
    let began = Instant::now();
    let _one = crate::timeline::span("a look at the next submission");
    // SAFETY: the line's thread waits for `Stage::Going` to end before it
    // takes anything out of the line.
    ends.1 = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe { taken.find() })).ok();
    COUNTS[6].fetch_add(began.elapsed().as_nanos() as u64, Relaxed);
}

/// Gives a look to its thread: whether there is one.
fn send(shared: Shared) -> bool {
    static THREAD: OnceLock<Option<Mutex<std::sync::mpsc::Sender<Shared>>>> = OnceLock::new();
    let thread = THREAD.get_or_init(|| {
        let (send, looks) = std::sync::mpsc::channel::<Shared>();
        std::thread::Builder::new()
            .name("victory-ask-next".into())
            .spawn(move || {
                crate::cores::keep_on_fast_cores("victory-ask-next");
                // (The thread that prepares submissions may wait for it.)
                let mut priority = crate::cores::Priority::new();
                looks.into_iter().for_each(|shared| {
                    priority.keep();
                    look(&shared)
                })
            })
            .ok()
            .map(|_| Mutex::new(send))
    });
    thread.as_ref().is_some_and(|send| send.lock().unwrap_or_else(|e| e.into_inner()).send(shared).is_ok())
}

/// What the line will do behind the submission it begins now, part by part
/// (nothing: not known). On the line's thread, which calls [`settle`] before
/// it takes any of it out.
pub(crate) fn see(parts: Vec<Vec<*const HostList>>) {
    if parts.is_empty() {
        COUNTS[8].fetch_add(1, Relaxed);
    }
    OURS.with_borrow_mut(|ours| ours.seen = parts);
}

/// The look at what was seen begins; this submission's own asking is done.
pub(super) fn begin() {
    let seen = OURS.with_borrow_mut(|ours| {
        (ours.begun.is_none() && !ours.seen.is_empty()).then(|| std::mem::take(&mut ours.seen))
    });
    let Some(seen) = seen else {
        return;
    };
    crate::watch::next_opens();
    let shared: Shared = Arc::new((Mutex::new(Stage::Waiting(Look(seen))), Condvar::new()));
    if !send(shared.clone()) {
        crate::watch::next_closes();
        return;
    }
    COUNTS[0].fetch_add(1, Relaxed);
    OURS.with_borrow_mut(|ours| ours.begun = Some(shared));
}

/// Before the line's thread takes anything out of the line: a look begun is
/// waited for, one not begun yet is taken back. (With no limit to the wait:
/// the look reads the lists, so nothing may go before it ends, and [`Ends`]
/// ends it whatever becomes of it. Nothing it waits for needs this thread.)
pub(crate) fn settle() {
    let begun = OURS.with_borrow_mut(|ours| {
        ours.seen.clear();
        ours.begun.take()
    });
    let Some(shared) = begun else {
        return;
    };
    let waiting = Instant::now();
    let mut stage = shared.0.lock().unwrap_or_else(|e| e.into_inner());
    while matches!(*stage, Stage::Going) {
        stage = shared.1.wait(stage).unwrap_or_else(|e| e.into_inner());
    }
    let found = match std::mem::replace(&mut *stage, Stage::Done(None)) {
        Stage::Done(found) => found,
        _ => {
            COUNTS[9].fetch_add(1, Relaxed);
            None
        }
    };
    drop(stage);
    COUNTS[7].fetch_add(waiting.elapsed().as_nanos() as u64, Relaxed);
    if found.is_none() {
        crate::watch::next_closes();
    }
    OURS.with_borrow_mut(|ours| ours.found = found);
}

/// What was found ahead for a submission of `runs` with parts at `parts`,
/// which count `ours` lists in front; `true`: all of it, else only the pages
/// asked about.
pub(super) fn take(runs: &[&HostList], parts: &[usize], ours: usize) -> Option<(Box<Found>, bool)> {
    let found = OURS.with_borrow_mut(|o| o.found.take())?;
    // (Switched off since, what we wrote may not have been kept.)
    if !on() {
        give(found);
        return None;
    }
    let keys: Vec<(usize, usize)> = runs.iter().map(|list| key(list)).collect();
    match fit(&found.lists, &found.parts, &keys, parts, ours) {
        Fit::Whole => {
            COUNTS[1].fetch_add(1, Relaxed);
            Some((found, true))
        }
        Fit::Within => {
            COUNTS[2].fetch_add(1, Relaxed);
            Some((found, false))
        }
        Fit::No => {
            COUNTS[3].fetch_add(1, Relaxed);
            give(found);
            None
        }
    }
}

/// The walks that were made ahead, into `batch` (empty so far), with `own`, a
/// list of ours that goes in front.
pub(super) fn hand(found: &mut Found, batch: &mut Batch, own: Option<&HostList>) {
    let ahead = &mut found.batch;
    std::mem::swap(&mut batch.spans, &mut ahead.spans);
    std::mem::swap(&mut batch.spans_at, &mut ahead.spans_at);
    std::mem::swap(&mut batch.textures, &mut ahead.textures);
    std::mem::swap(&mut batch.front_at, &mut ahead.front_at);
    std::mem::swap(&mut batch.front_spans, &mut ahead.front_spans);
    batch.front_due = found.due.take();
    if let Some(own) = own {
        batch.more_spans(&[own]);
        if batch.front_due.is_some() && !batch.front_first(own) {
            batch.forget_front();
        }
    }
    // (As they are asked about now: how a copy is watched may have changed.)
    batch.asked_ranges();
}

/// The submission's one asking, of `ranges`, behind what was asked ahead.
pub(super) fn asked(found: &Found, ranges: &[(usize, usize)]) {
    match crate::watch::ask_once_after(&found.asked, ranges) {
        Some(again) => COUNTS[4].fetch_add(again as u64, Relaxed),
        None => COUNTS[5].fetch_add(1, Relaxed),
    };
}

/// It is not needed any more; its room is kept.
pub(super) fn give(found: Box<Found>) {
    let Found { mut batch, .. } = *found;
    batch.empty();
    *SPARE.lock().unwrap_or_else(|e| e.into_inner()) = Some(batch);
}

/// The submission is done: what was found for it stands no longer.
pub(crate) fn over() {
    let (left, going) = OURS.with_borrow_mut(|ours| (ours.found.take(), ours.begun.is_some()));
    if let Some(left) = left {
        give(left);
    }
    if !going {
        crate::watch::next_closes();
    }
}

/// For the frame-rate line.
pub(super) fn line(frames: f64) {
    let c: Vec<f64> = COUNTS.iter().map(|c| c.swap(0, Relaxed) as f64 / frames).collect();
    let spoiled = crate::watch::next_spoils() as f64 / frames;
    if c[0] + c[8] == 0.0 {
        return;
    }
    tracing::info!(
        "the line's next submission looked at ahead, per frame (VICTORY_ASK_NEXT): {:.1} looks ({:.1} times the next one was not \
         known), {:.1} taken whole, {:.1} for the asking alone, {:.1} for nothing (another submission came), {:.1} taken back \
         before they began; {:.1} pages asked about again, {:.1} askings made anew ({spoiled:.1} times we may have written \
         anywhere, or too much); {:.2} ms on a thread of their own, waited for {:.2} ms",
        c[0],
        c[8],
        c[1],
        c[2],
        c[3],
        c[9],
        c[4],
        c[5],
        c[6] / 1e6,
        c[7] / 1e6
    );
}

#[cfg(test)]
mod tests {
    use super::{Fit, fit};

    /// The walks are another submission's unless lists and parts are the
    /// same; the asking holds for any part of the lists, as they were.
    #[test]
    fn what_was_found_is_used_for_those_lists_alone() {
        let lists = [(10, 3), (20, 0), (30, 7)];
        assert_eq!(fit(&lists, &[1], &lists, &[1], 0), Fit::Whole);
        // One of ours in front: the parts begin one later.
        assert_eq!(fit(&lists, &[1], &lists, &[2], 1), Fit::Whole);
        assert_eq!(fit(&lists, &[1], &lists, &[1], 1), Fit::Within);
        assert_eq!(fit(&lists, &[1], &lists, &[], 0), Fit::Within);
        assert_eq!(fit(&lists, &[1], &lists[..1], &[], 0), Fit::Within);
        // Steps were added, or a list came that was not looked at.
        assert_eq!(fit(&lists, &[1], &[(10, 4), (20, 0), (30, 7)], &[1], 0), Fit::No);
        assert_eq!(fit(&lists, &[1], &[(10, 3), (40, 1)], &[1], 0), Fit::No);
        assert_eq!(fit(&lists, &[1], &[], &[], 0), Fit::No);
    }
}
