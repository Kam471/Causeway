//! The title's compute work on a host compute queue of its own, beside the
//! direct queue (`VICTORY_ASYNC_QUEUE`, off by default; not measured yet).
//!
//! The title gives part of its work to compute queues, and on the console
//! that work overlaps with its drawing. Here every submission ran on one
//! direct queue, one behind the other, while the card's shader cores stood
//! empty for part of the frame.
//!
//! # What runs where
//!
//! A host list runs only on a queue of its own type, and the type is chosen
//! when it is made. So a title list made for a compute queue records into a
//! host list that is a compute list ([`compute_list`]): its kind is known
//! before anything is recorded (the title's calls are written down and
//! translated later, `crate::list::thin`, and the first of them is the reset
//! that names the kind). Every list of ours (preludes, bytes sent up,
//! mirrors, steps on the card, the present's copy) stays a direct list, but
//! for the compare behind a compute list, which goes with it.
//!
//! A submission is sent as the order of its lists asks: [`Queues::send`] cuts
//! it where the type changes and puts signals and waits between
//! ([`order::Marks`]). A compute list waits for all the direct queue was
//! given before it, so whatever its submission needs is done, as on the one
//! queue; what it gains is that the direct queue goes on beside it.
//!
//! # What waits
//!
//! Everything that goes to the direct queue waits for all compute work before
//! it, unless it is a published submission that [`order::Gate`] found no
//! reason against: that is the only thing that may overlap. So the places
//! that assume one queue keep what they had:
//! - the fence all flights are landed, waited for and counted by: its values
//!   are signalled in order, behind all work up to theirs ([`order::Marks`]),
//!   by the compute queue once it is in use;
//! - fetches of what shaders wrote, the present and its copy, submissions
//!   that are waited for, submissions not published, and probes: they come
//!   through [`before_send`], which puts the wait;
//! - tiles mapped or taken back on the direct queue: the same;
//! - a present of a swap chain on the direct queue is work of that queue
//!   ([`presented`]): frame generation holds the queue until it has read the
//!   title's textures, and compute lists sent after it come behind that;
//! - the compare behind compute lists is a list of the compute queue's, and
//!   other compares and sends to the same kind of copies come behind it;
//! - steps done on the card, submissions whose preludes upload or fill, lists
//!   with an upscaler or ray tracing, textures that share pages with others:
//!   they wait for all compute work, and nothing overlaps with compute work
//!   that holds them ([`order::Comes`]).
//!
//! The title's own waits need nothing but this: a wait for a fence is passed
//! once the fence is set, which is after the landing; one for a memory value
//! may be passed while the flight that writes it is in the air, and the part
//! behind it then comes behind that flight ([`order::Comes::waits`]).
//!
//! What is left to the title, as on the console: two queues that touch the
//! same bytes of a buffer with no wait between them.
//!
//! # What a compute list may not hold
//!
//! - Barriers with the pixel shader's read state, or another drawing state:
//!   its textures are moved by [`order::taken_to`], and one that is only read
//!   keeps both read states, set by its prelude (a direct list).
//! - Draws, targets, clears of targets, resolves, the depth plane's drawn
//!   pass: left out and counted ([`refused`]), and from then on the title's
//!   compute lists are direct lists again ([`give_up`]). The title's compute
//!   lists held none of them when they were counted (`VICTORY_ASYNC_QUEUE=plan`
//!   and `dry` count them without any risk).
//! - Anything else it refuses: the list does not close, is left empty
//!   (`HostList::close_empty_after_failure`), and the same.
//!
//! Timestamps, markers, descriptor heaps, predication, clears of unordered
//! access views, copies, indirect dispatches and ray tracing are the same on
//! both types. Bundles the layer does not use.

pub(crate) mod order;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

pub(crate) use order::{Engine, Joins, Mode};
use order::{Marks, Op};

/// The list type of a title queue whose work goes to the compute queue.
pub(crate) const COMPUTE: u32 = 2;

/// What `VICTORY_ASYNC_QUEUE` asks for ([`Mode`]), read once.
pub(crate) fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| {
        let mode = order::mode_of(std::env::var("VICTORY_ASYNC_QUEUE").ok().as_deref());
        match mode {
            Mode::Off => {}
            Mode::Plan => tracing::info!(
                "submissions are planned for a compute queue beside the direct queue (VICTORY_ASYNC_QUEUE=plan); everything runs as before"
            ),
            Mode::Dry => tracing::info!(
                "the title's compute lists are recorded as a compute list may be, on the direct queue (VICTORY_ASYNC_QUEUE=dry)"
            ),
            _ => tracing::info!(?mode, "the title's compute lists run on a compute queue beside the direct queue (VICTORY_ASYNC_QUEUE)"),
        }
        mode
    })
}

/// The second queue, and the order between the two.
pub(crate) struct Queues {
    compute: ID3D12CommandQueue,
    /// By [`Engine`]: what each queue signals for the other.
    done: [ID3D12Fence; 2],
    /// The host's direct queue, by address.
    direct: usize,
    marks: Mutex<Marks>,
}

// SAFETY: D3D12 queues and fences are free-threaded.
unsafe impl Send for Queues {}
// SAFETY: as above.
unsafe impl Sync for Queues {}

static QUEUES: OnceLock<Option<Queues>> = OnceLock::new();

/// The fences between the two, by [`Engine`], in the report of a hang.
const FENCES: [&str; 2] = ["second queue's pair: direct queue's part", "second queue (compute)"];

/// Makes the second queue, if one is asked for, with the host's device.
pub(super) fn make(device: &ID3D12Device, direct: &ID3D12CommandQueue) {
    if mode() < Mode::Serial {
        return;
    }
    QUEUES.get_or_init(|| {
        // SAFETY: plain object creation.
        let made = unsafe {
            (|| -> windows::core::Result<Queues> {
                let compute: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
                    Type: D3D12_COMMAND_LIST_TYPE_COMPUTE,
                    ..Default::default()
                })?;
                let fence = || device.CreateFence::<ID3D12Fence>(0, D3D12_FENCE_FLAG_NONE);
                Ok(Queues {
                    compute,
                    done: [fence()?, fence()?],
                    direct: direct.as_raw() as usize,
                    marks: Mutex::default(),
                })
            })()
        };
        made.inspect_err(|e| tracing::warn!(error = %e, "no compute queue beside the direct queue: everything runs on the one queue (VICTORY_ASYNC_QUEUE)"))
            .ok()
    });
}

/// The second queue, if it runs.
#[inline]
pub(crate) fn queues() -> Option<&'static Queues> {
    if mode() < Mode::Serial {
        return None;
    }
    QUEUES.get().and_then(Option::as_ref)
}

/// Whether a compute list turned out to hold what it may not ([`give_up`]).
static GIVEN_UP: AtomicBool = AtomicBool::new(false);

/// From here on the title's compute lists are direct lists again, for the
/// rest of the run (those recorded already still run on the compute queue).
pub(crate) fn give_up(why: &str) {
    if !GIVEN_UP.swap(true, Relaxed) {
        tracing::error!(
            why,
            "a compute list was asked for what it cannot hold: the title's compute lists are direct lists again for the rest of the run (VICTORY_ASYNC_QUEUE)"
        );
    }
}

/// Whether a title list of type `kind` records into a host list of the
/// compute type from here on.
#[inline]
pub(crate) fn compute_list(kind: u32) -> bool {
    kind == COMPUTE && queues().is_some() && !GIVEN_UP.load(Relaxed)
}

/// Whether a direct list recorded for a title list of type `kind` is recorded
/// as if it were a compute list (`VICTORY_ASYNC_QUEUE=dry`).
#[inline]
pub(crate) fn dry_list(kind: u32) -> bool {
    kind == COMPUTE && mode() == Mode::Dry
}

/// What a compute list cannot hold, as the layer would record it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Drawing {
    Draw = 0,
    State,
    Clear,
    Resolve,
    DepthPlane,
}

const DRAWINGS: [&str; 5] = ["draws", "fixed function state", "clears of targets", "resolves", "depth planes drawn"];

/// Since the last frame line, by [`Drawing`].
static REFUSED: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

/// `what` is to be recorded into a list that is (`compute`) or stands for a
/// compute list: whether it has to be left out.
pub(crate) fn refused(compute: bool, what: Drawing) -> bool {
    REFUSED[what as usize].fetch_add(1, Relaxed);
    if compute {
        give_up(DRAWINGS[what as usize]);
    }
    compute
}

thread_local! {
    /// What this thread sends to the direct queue needs no wait for compute
    /// work ([`loose`]).
    static LOOSE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runs `send`; with `free`, what it sends to the direct queue by way of
/// [`before_send`] does not wait for compute work before it.
pub(crate) fn loose<R>(free: bool, send: impl FnOnce() -> R) -> R {
    let was = LOOSE.replace(free);
    let sent = send();
    LOOSE.set(was);
    sent
}

/// Something is about to go to `queue` (lists, tile mappings): if that is the
/// direct queue, it waits for the compute work sent before.
pub(crate) fn before_send(queue: &ID3D12CommandQueue) {
    let Some(q) = queues() else { return };
    if q.direct != queue.as_raw() as usize {
        return;
    }
    let mut marks = q.marks.lock().unwrap_or_else(|e| e.into_inner());
    let ops = marks.before_direct(LOOSE.get());
    // SAFETY: only signals and waits.
    if let Err(e) = unsafe { q.put(queue, &ops, &[], None) } {
        super::fail(format_args!("the direct queue could not be put behind the compute queue ({e}, VICTORY_ASYNC_QUEUE)"));
    }
}

/// What [`before_send`] was asked for by a thread other than the one that
/// sends submissions has gone to `queue`: compute lists sent from here on come
/// behind it, whatever was sent in between.
pub(crate) fn after_send(queue: &ID3D12CommandQueue) {
    let Some(q) = queues() else { return };
    if q.direct == queue.as_raw() as usize {
        q.marks.lock().unwrap_or_else(|e| e.into_inner()).sent_direct();
    }
}

/// A present of a swap chain on the direct queue was called: as
/// [`after_send`] (its copy, sent before it, waited for the compute work).
pub(crate) fn presented() {
    if let Some(q) = queues() {
        q.marks.lock().unwrap_or_else(|e| e.into_inner()).sent_direct();
    }
}

impl Queues {
    /// Does `ops`, which the marks' lock is held for, with the lists and the
    /// fence of a submission.
    ///
    /// # Safety
    /// Closed lists of the types of the queues they go to.
    unsafe fn put(
        &self,
        direct: &ID3D12CommandQueue,
        ops: &[Op],
        lists: &[Option<ID3D12CommandList>],
        fence: Option<(&ID3D12Fence, u64)>,
    ) -> windows::core::Result<()> {
        let queue = |engine: Engine| match engine {
            Engine::Direct => direct,
            Engine::Compute => &self.compute,
        };
        for &op in ops {
            // SAFETY: the caller's; fences and queues of ours.
            unsafe {
                match op {
                    Op::Run(engine, from, to) => {
                        if engine == Engine::Compute {
                            super::before_run(&self.compute);
                        }
                        queue(engine).ExecuteCommandLists(&lists[from..to]);
                    }
                    Op::Done(engine, value) => {
                        let fence = &self.done[engine as usize];
                        queue(engine).Signal(fence, value)?;
                        crate::hang::signalled(FENCES[engine as usize], fence, value);
                    }
                    Op::Behind(engine, value) => {
                        let fence = &self.done[1 - engine as usize];
                        if engine == Engine::Direct {
                            crate::hang::direct_waits(FENCES[Engine::Compute as usize], fence, value);
                        }
                        queue(engine).Wait(fence, value)?;
                    }
                    Op::Finish(engine) => {
                        if let Some((fence, value)) = fence {
                            queue(engine).Signal(fence, value)?;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Sends a submission: `lists` in order, another call at each of `cuts`,
    /// and `fence` signalled with `value` behind all that was sent so far
    /// (`None`: more of it follows). From the place `joins` on its direct lists
    /// wait for the compute work of submissions before it.
    ///
    /// # Safety
    /// Closed lists.
    pub(crate) unsafe fn send(
        &self,
        direct: &ID3D12CommandQueue,
        lists: &[Option<ID3D12CommandList>],
        cuts: &[usize],
        joins: Option<usize>,
        fence: Option<(&ID3D12Fence, u64)>,
    ) -> windows::core::Result<()> {
        let engines: Vec<Engine> = lists.iter().map(engine_of).collect();
        let compute = engines.iter().filter(|&&e| e == Engine::Compute).count();
        let mut marks = self.marks.lock().unwrap_or_else(|e| e.into_inner());
        let mut ops = marks.submission(&engines, cuts, joins);
        if fence.is_some() {
            marks.finish(&mut ops);
        }
        SENT[0].fetch_add(1, Relaxed);
        SENT[1].fetch_add(compute as u64, Relaxed);
        for op in &ops {
            let at = match op {
                Op::Behind(Engine::Direct, _) => 2,
                Op::Behind(Engine::Compute, _) => 3,
                _ => continue,
            };
            SENT[at].fetch_add(1, Relaxed);
        }
        // SAFETY: the caller's; each list goes to the queue of its type.
        unsafe { self.put(direct, &ops, lists, fence) }
    }

    /// Signals `fence` with `value` behind all that was sent so far.
    pub(crate) fn finish(&self, direct: &ID3D12CommandQueue, fence: &ID3D12Fence, value: u64) -> windows::core::Result<()> {
        let mut marks = self.marks.lock().unwrap_or_else(|e| e.into_inner());
        let mut ops = Vec::new();
        marks.finish(&mut ops);
        // SAFETY: only signals and waits.
        unsafe { self.put(direct, &ops, &[], Some((fence, value))) }
    }
}

/// The queue a closed list runs on.
pub(crate) fn engine_of(list: &Option<ID3D12CommandList>) -> Engine {
    // SAFETY: a plain query.
    match list.as_ref().map(|l| unsafe { l.GetType() }) {
        Some(D3D12_COMMAND_LIST_TYPE_COMPUTE) => Engine::Compute,
        _ => Engine::Direct,
    }
}

/// Since the last frame line: submissions sent, their compute lists, waits of
/// the direct queue for the compute queue and the other way.
static SENT: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
/// Submissions that went on beside compute work, that waited before their
/// lists, that waited before their compare; and those that opened some.
static PASSED: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// A submission passed the gate with `joins`; `open`: compute work was open
/// before it.
pub(crate) fn passed(joins: Joins, open: bool, opens: bool) {
    let at = match (joins.head, joins.tail, open) {
        (true, ..) => Some(1),
        (_, true, _) => Some(2),
        (_, _, true) => Some(0),
        _ => None,
    };
    if let Some(at) = at {
        PASSED[at].fetch_add(1, Relaxed);
    }
    PASSED[3].fetch_add(u64::from(opens), Relaxed);
}

/// For the frame-rate line.
pub(crate) fn line(frames: f64) {
    if mode() == Mode::Off {
        return;
    }
    let take = |n: &AtomicU64| n.swap(0, Relaxed) as f64 / frames;
    let passed: Vec<f64> = PASSED.iter().map(take).collect();
    let sent: Vec<f64> = SENT.iter().map(take).collect();
    let refused: Vec<String> = DRAWINGS.iter().zip(&REFUSED).map(|(name, n)| format!("{name} {:.2}", take(n))).collect();
    tracing::info!(
        mode = ?mode(),
        given_up = GIVEN_UP.load(Relaxed),
        "two host queues, as they would run or ran, per frame (VICTORY_ASYNC_QUEUE): {:.1} submissions with compute work the \
         direct queue need not wait for, {:.1} that went on beside some, {:.1} that waited for it before their lists, {:.1} before \
         their compare; sent {:.1} submissions with {:.1} compute lists, {:.1} waits of the direct queue for the compute queue, {:.1} \
         the other way; asked of compute lists that they cannot hold: {}",
        passed[3],
        passed[0],
        passed[1],
        passed[2],
        sent[0],
        sent[1],
        sent[2],
        sent[3],
        refused.join(", "),
    );
}
