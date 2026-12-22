//! Host pipelines are made by workers, from the start on: every pipeline
//! the list of an earlier run names that an earlier run drew with ([`warm`];
//! `LARP_WARM=all`: every one) ([`listed`], `super::created`) and
//! every one the title creates is queued at once, and the title is kept at
//! its menu until the queue is empty ([`holding_input`]), with the count
//! across the top of the picture ([`progress`]). Translating a shader and
//! the host driver's compile take from milliseconds to seconds each, and
//! the title draws with any of its 84,000 pipelines with no word before:
//! made at the first draw, each held the title's thread for its making
//! (one run: 1,050 first uses in 19 minutes of driving, 809 made by
//! title threads).
//!
//! A draw or dispatch whose pipeline is still not made (a first run has no
//! list, and the title creates its second batch 23 s before its world)
//! asks for it ahead of the queue and waits ([`ready`]).
//!
//! By default, a graphics pipeline made before any draw asked for it is
//! released as soon as it is made ([`Pending::make`]): what its making
//! leaves is its cached blob on disk (`super::blobs`), compiled if the host
//! had none or refused the one it had, and the first draw with it makes it
//! again from that blob, in milliseconds, on the thread that asks
//! ([`claim`]). Kept alive, each of the 95,000 held its own cache of the
//! driver's code and its SPIR-V in the host's memory for the whole run
//! (11.7 GB resident in one run, the size of the blobs on disk), for the
//! few thousand a session draws with. Graphics pipelines a draw asked for
//! in an earlier run (`drawn-pipelines.txt`) are kept resident through
//! warmup instead (`LARP_KEEP_DRAWN_PIPELINES=0` opts out); that pauses
//! below 4 GiB of Windows commit headroom. `LARP_KEEP_GRAPHICS_PIPELINES=1`
//! keeps every warmed graphics pipeline, warning below 64 GiB of headroom
//! at startup and 8 GiB while running.
//!
//! A compute pipeline is kept from its making on, as the title holds its
//! own: it creates each of its few thousand before its world. They are the
//! slowest to make again from a blob, a thread that dispatches with one not
//! made makes it itself, and a dispatch dropped meanwhile loses what later
//! passes and frames read ([`Pending::lasting`]).

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use super::Shader;
use super::host::{GraphicsState, HostPipeline};

/// What a host pipeline is made from, and the host pipeline once made.
pub(crate) struct Pending {
    shaders: Vec<Arc<Shader>>,
    pub(crate) graphics: Option<Arc<GraphicsState>>,
    queue_state: AtomicU8,
    // VODKA PR #2976: a host pipeline is boxed only when a successful
    // result is published, so pending records the warm manifest lets a
    // worker skip stay pointer-sized. Failed results stay plain None.
    // Tequila Wave 6H/v0.5.x: replaceable slot so a cold one can be let go
    // under memory pressure and made again from its blob at its next draw.
    made: Slot<Option<Box<HostPipeline>>>,
    /// What identifies it across runs (shader containers and state).
    key: String,
    /// The frame a draw or dispatch first asked for it in ([`first_ask`]).
    asked: AtomicU64,
    /// It was made with nothing asking for it and released
    /// ([`Pending::make`]): the title's creation of it queues it no more
    /// ([`queue`]), the first draw or dispatch with it does.
    warmed: AtomicBool,
    /// Owns a world-load retention place. Set and cleared under QUEUE
    /// (`LARP_WORLD_PIPE_SERIAL`; off: set by [`created`] alone).
    world: AtomicBool,
    /// A draw or dispatch of an earlier run used it ([`used`]): made before
    /// the title's world and kept, not released for its blob.
    used: AtomicBool,
    /// Draws and dispatches dropped while it was being made: how many, the
    /// first and the last frame ([`note_dropped`]).
    #[cfg(feature = "diagnostics")]
    dropped: Mutex<Option<(u64, u64, u64)>>,
    /// A budgeted wait already dropped a draw or dispatch with this
    /// pipeline: never budget-drop it again (`ready` waits in full), so a
    /// one-time draw unknown to [`Pending::lasting`] can only be lost once
    /// per pipeline, not forever (#335).
    dropped_once: AtomicBool,
    /// The quad mask variant of this one's pipeline ([`Pending::quad_of`]),
    /// made with its graphics state.
    base: Option<Arc<Pending>>,
    /// Where it stands with the cold book ([`COLD_UNTRACKED`],
    /// [`COLD_TRACKED`], [`COLD_PINNED`]).
    cold: AtomicU8,
    /// Its last bind, by the coarse clock ([`coarse_us`]), for the cold book.
    last_us: AtomicU64,
    /// Kept as a startup preload of the drawn tier (drawn earlier, bake,
    /// cull): never let go, but on a tight card past the preload grace if
    /// still never drawn ([`unpin_preloads`]).
    pinned: AtomicBool,
    /// It was let go as cold ([`evict`]): a draw that finds it missing waits
    /// for it to be made again from its blob instead of being skipped.
    evicted: AtomicBool,
}

// SAFETY: D3D12 objects are free-threaded; the graphics state (whose input
// elements point into its own names) is only read after creation.
unsafe impl Send for Pending {}
// SAFETY: as above.
unsafe impl Sync for Pending {}

impl Pending {
    pub(crate) fn new(shaders: Vec<Arc<Shader>>, graphics: Option<Arc<GraphicsState>>) -> Pending {
        let key = key_of(shaders.iter().map(|s| (s.stage, s.hash.as_str())), graphics.as_deref());
        Pending {
            shaders,
            graphics,
            queue_state: AtomicU8::new(NOT_QUEUED),
            made: Slot::new(),
            key,
            asked: AtomicU64::new(u64::MAX),
            warmed: AtomicBool::new(false),
            world: AtomicBool::new(false),
            used: AtomicBool::new(false),
            #[cfg(feature = "diagnostics")]
            dropped: Mutex::new(None),
            dropped_once: AtomicBool::new(false),
            base: None,
            cold: AtomicU8::new(COLD_UNTRACKED),
            last_us: AtomicU64::new(0),
            pinned: AtomicBool::new(false),
            evicted: AtomicBool::new(false),
        }
    }

    /// What the quad mask variant of `base`'s host pipeline is made from
    /// (`super::quad_pipeline`): the same shaders and graphics state, and a key
    /// of its own.
    pub(crate) fn quad_of(base: &Arc<Pending>) -> Pending {
        Pending {
            shaders: base.shaders.clone(),
            graphics: None,
            queue_state: AtomicU8::new(NOT_QUEUED),
            made: Slot::new(),
            key: quad_key(&base.key),
            asked: AtomicU64::new(u64::MAX),
            warmed: AtomicBool::new(false),
            world: AtomicBool::new(false),
            used: AtomicBool::new(false),
            #[cfg(feature = "diagnostics")]
            dropped: Mutex::new(None),
            dropped_once: AtomicBool::new(false),
            base: Some(base.clone()),
            cold: AtomicU8::new(COLD_UNTRACKED),
            last_us: AtomicU64::new(0),
            pinned: AtomicBool::new(false),
            evicted: AtomicBool::new(false),
        }
    }

    /// What identifies it across runs ([`key_of`]).
    pub(crate) fn key(&self) -> &str {
        &self.key
    }

    /// Makes the host pipeline, and keeps it if it is a compute pipeline,
    /// if a draw has asked for it or if it cannot be made (which is kept
    /// as the answer); a graphics pipeline nothing has asked for is
    /// released, its blob on disk, and stands as not queued again. That
    /// choice is made under the queue's lock, where a first ask queues it
    /// ([`start`]): an ask before the choice is seen by it, and one after
    /// finds the pipeline not queued.
    pub(super) fn make(&self) {
        self.catch_make(|| self.make_inner());
    }

    /// `LARP_PANIC_RECOVER` (larpcity cf0996a2, GPL-3.0): a panic in the make must not kill a
    /// worker or leave a waiter asleep. The pipeline is then unavailable (as one left out), and
    /// the caller still accounts for it after this returns. Off: the panic goes on as before.
    pub(super) fn catch_make(&self, make: impl FnOnce()) {
        if !super::panic_recover() {
            return make();
        }
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(make)).is_ok() {
            return;
        }
        // With the serialization on, publish first (it returns the world-load
        // place under QUEUE, upstream PR #6886); off, the old plain set under DONE.
        let unavailable = if world_pipe_serial() {
            self.publish(None);
            matches!(self.made.get(), Some(None))
        } else if self.made.get().is_some() {
            matches!(self.made.get(), Some(None))
        } else {
            self.made.set(None).is_ok()
        };
        let (lock, done) = &DONE;
        let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
        done.notify_all();
        tracing::error!(pipeline = %self.key, unavailable, "pipeline: making panicked");
    }

    fn make_inner(&self) {
        if self.made.get().is_some() {
            return;
        }
        if let Some(why) = left_out(&self.shaders) {
            tracing::info!(pipeline = %self.key, reason = why, "pipeline: left out");
            self.publish(None);
            notify_done();
            return;
        }
        let host = || match &self.base {
            None => HostPipeline::new(&self.shaders, self.graphics.as_deref(), false),
            Some(base) => {
                let made = HostPipeline::new(&self.shaders, base.graphics.as_deref(), true);
                if let Some(p) = &made {
                    tracing::debug!(shaders = ?self.shaders, pixel_stage_added = p.quad_stage, "quad mask variant: made");
                    #[cfg(feature = "diagnostics")]
                    crate::draw::quad_variant_made(p.quad_stage);
                }
                made
            }
        };
        // A graphics pipeline nothing has asked for is made only for its
        // blob (released below), so not at all when its blob is there
        // already (`super::blobs::unless_on_disk`): at a start after the
        // first, the listed ones were all read and created from their blobs
        // and released again, 102,687 in 43 to 47 s of the menu's hold
        // (two runs: 17 GB of blobs read). A draw asking for it
        // since makes it now; one asking later finds it released.
        // In resident mode an existing blob must still become a live D3D12
        // object during warmup, including for a quad-mask variant. Graphics
        // pipelines that draws asked for in earlier runs (`drawn-pipelines.txt`)
        // are also kept resident unless opted out or Windows commit headroom is low.
        let compute = self.computes();
        // Loading draw history for the first time can publish a commit pause.
        let commit_low = DRAWN_COMMIT_LOW.load(Ordering::Relaxed);
        let keep_drawn = !compute && keep_drawn_pipeline(&self.key);
        // A quad mask variant is kept once made, under the same commit
        // guard as the drawn ones: the runs list a few hundred
        // (`super::created::note_quad`) and make them while the title is
        // held; released there, each was made again at its first draw, and
        // drawn whole with its base pipeline until then ([`ready`]), which
        // shows (dithered clouds flickering).
        let keep_quad = !compute && keeps_quad_variant(self.base.is_some(), commit_low);
        // Depth-only, culling and bake pipelines (`LARP_PRELOAD_NO_DEPTH`),
        // under a memory floor of their own, not the drawn ones' guard.
        let preload_kind = preload_kind(
            compute,
            self.shaders.iter().any(|s| s.cull) || self.lasting(),
            self.graphics.as_deref().map(|g| g.targets.NumRenderTargets),
        );
        let keep_preload = !compute && !self.used.load(Ordering::Relaxed) && preload_allowed(preload_kind);
        if keep_preload {
            PRELOAD_KEPT.fetch_add(1, Ordering::Relaxed);
        }
        // Asked for by a run of its own or the whole graphics set kept: no
        // commit guard (as before), and what the guard counts is the
        // candidates below.
        let used = self.used.load(Ordering::Relaxed);
        let keep_used = used && retain_selected(warm(), DRAWN_COMMIT_LOW.load(Ordering::Relaxed));
        let always_keep = compute || keep_used || keep_graphics_pipelines() || keep_preload;
        // One the title created during its world's load (`LARP_KEEP_WORLD_LOAD`)
        // is made and kept too, as if a draw had asked for it, under the same
        // commit guard as the drawn ones and the quad mask variants.
        let world = !compute && kept_under_commit_guard(self.world.load(Ordering::Relaxed), commit_low);
        let guarded = keep_drawn || keep_quad || world;
        let keep_resident = always_keep || guarded;
        let warming = self.needs_blob_only(keep_resident);
        // A pipeline made only for its blob, whose blob the warm manifest
        // names and is on disk, is passed over without being described
        // (`super::manifest`, `LARP_WARM_MANIFEST`): no translation, no root
        // signature.
        let expected = if warming { super::manifest::expected(&self.key) } else { None };
        let decision = super::manifest::warm_decision(
            super::manifest::mode(),
            warming,
            expected.is_some(),
            expected.as_deref().is_some_and(super::blobs::on_disk),
        );
        let skip = decision == super::manifest::Warm::Skip;
        let warmed = warm_or_make(
            skip,
            || {
                forget_described();
                let (made, passed) = super::blobs::unless_on_disk(warming, host);
                let name = super::blobs::take_last_name();
                let checked = match (decision, expected.as_deref()) {
                    (super::manifest::Warm::Verify, Some(expected)) => {
                        super::manifest::verified(&self.key, expected, name.as_deref())
                    }
                    _ => true,
                };
                if made.is_some() || passed {
                    super::manifest::note(&self.key, name, super::samplers::take_run_own());
                } else if !checked {
                    super::manifest::forget(&self.key);
                }
                (made, passed)
            },
            || self.release_if_unasked(keep_resident),
            || {
                forget_described();
                let made = host();
                if made.is_some() {
                    let name = super::blobs::take_last_name();
                    super::manifest::note(&self.key, name, super::samplers::take_run_own());
                }
                made
            },
        );
        // Passed over and released: only now is it not made.
        let (passed_over, skipped) = passed_over_counted(skip, warmed.is_none());
        if passed_over {
            super::blobs::PASSED_OVER.fetch_add(1, Ordering::Relaxed);
        }
        if skipped {
            super::manifest::SKIPPED.fetch_add(1, Ordering::Relaxed);
        }
        let Some(made) = warmed else {
            notify_done();
            return;
        };
        // bandaid (`LARP_MESH_WARM=1`, off by default): a mesh pipeline made in play on a pipeline
        // worker, and kept, is drawn with once into a list that never runs, so that the driver's
        // compile of it happens here and not at its first draw in a frame ([`warm_mesh`]).
        if let Some(p) = made.as_ref()
            && p.mesh
            && p.replay.is_none()
            && mesh_warm()
            && WORKER_THREAD.get()
            && !HOLD.load(Ordering::Relaxed)
            && (keep_resident || self.asked.load(Ordering::Relaxed) != u64::MAX)
        {
            warm_mesh(p);
        }
        // A worker or the progress thread can pause retention while the driver builds.
        // A draw that asked meanwhile still wins under the queue lock in release_if_unasked.
        // With the serialization on, the world place is re-read under QUEUE in
        // release_if_unasked, so this sample only keeps drawn/quad candidates
        // (and, through retain_built_graphics, still samples the guard for them
        // when a world pipeline is among the guarded builds); off, the old
        // snapshot above decides exactly as before.
        let keep_finished = if world_pipe_serial() {
            always_keep
                || (made.is_some()
                    && retain_built_graphics(
                        keep_drawn || keep_quad || self.world.load(Ordering::Relaxed),
                        &GUARDED_BUILDS,
                        &DRAWN_COMMIT_LOW,
                        refresh_drawn_commit_guard,
                    )
                    && (keep_drawn || keep_quad))
        } else {
            always_keep
                || (made.is_some()
                    && retain_built_graphics(guarded, &GUARDED_BUILDS, &DRAWN_COMMIT_LOW, refresh_drawn_commit_guard))
        };
        if made.is_none() || !self.release_if_unasked(keep_finished) {
            if !world_pipe_serial() && world && made.is_some() {
                WORLD_LOAD_KEPT.fetch_add(1, Ordering::Relaxed);
            }
            if !compute && self.asked.load(Ordering::Relaxed) == u64::MAX && made.is_some() {
                // A preload of the drawn tier (earlier-run drawn, bake, cull)
                // is for draws known to come: the cold book keeps it
                // ([`cold_register`]), but a tight card may unpin it after the
                // preload grace if never drawn ([`unpin_preloads`]). Other
                // preloads (no depth) enter the cold book at make
                // ([`cold_preloaded`]).
                let drawn_tier = keep_drawn || (keep_preload && preload_kind == PreloadKind::Special);
                self.pinned.store(drawn_tier, Ordering::Relaxed);
            }
            let kept = if compute { &KEPT_COMPUTE } else { &KEPT_FOR_DRAWS };
            kept.fetch_add(u64::from(made.is_some()), Ordering::Relaxed);
            self.publish(made);
        } else {
            RELEASED.fetch_add(1, Ordering::Relaxed);
            drop(made);
        }
        notify_done();
        #[cfg(feature = "diagnostics")]
        if let Some((count, first, last)) = self.dropped.lock().unwrap_or_else(|e| e.into_inner()).take() {
            tracing::debug!(
                count,
                first,
                last,
                shaders = %self.named(),
                "pipeline: made after draws or dispatches with it were dropped while it was being made"
            );
        }
    }

    /// Publishes the terminal result of a make. With
    /// `LARP_WORLD_PIPE_SERIAL` (on unless `0`/`off`; from larpcity/larp PR
    /// #6886, ExzoTikStyle, GPL-3.0-or-later) a failed make returns its
    /// world-load place under QUEUE, and a kept world-load pipeline is
    /// counted there, so an admission that saw it unfinished while holding
    /// QUEUE has finished accounting. Off: the old plain `set`.
    fn publish(&self, made: Option<HostPipeline>) {
        if !world_pipe_serial() {
            let _ = self.made.set(boxed_made(pending_pipeline_box(), made));
            return;
        }
        let available = made.is_some();
        if self.made.set(boxed_made(pending_pipeline_box(), made)).is_err() || self.computes() {
            return;
        }
        let queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
        if !available {
            queue.return_world_place(self);
        } else if self.world.load(Ordering::Relaxed) {
            WORLD_LOAD_KEPT.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Leaves a disk-warmed pipeline available to be queued by its first
    /// draw. An ask racing the warmup observes this change under QUEUE. With
    /// the serialization on, a world-load place is re-checked (the world
    /// flag and the commit guard) atomically under the same lock, and
    /// returned when the place is released for low commit headroom; off,
    /// the old check alone.
    pub(super) fn release_if_unasked(&self, keep_resident: bool) -> bool {
        if keep_resident {
            return false;
        }
        let queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
        if self.asked.load(Ordering::Relaxed) != u64::MAX {
            return false;
        }
        if world_pipe_serial() {
            if kept_under_commit_guard(
                self.world.load(Ordering::Relaxed),
                DRAWN_COMMIT_LOW.load(Ordering::Relaxed),
            ) {
                return false;
            }
            queue.return_world_place(self);
        }
        self.warmed.store(true, Ordering::Relaxed);
        self.queue_state.store(NOT_QUEUED, Ordering::Relaxed);
        true
    }

    /// Whether it is made only for its blob, not kept for a draw: not in
    /// resident mode and with nothing having asked for it yet.
    pub(super) fn needs_blob_only(&self, keep_resident: bool) -> bool {
        !keep_resident && self.asked.load(Ordering::Relaxed) == u64::MAX
    }

    /// Whether it is a compute pipeline.
    pub(super) fn computes(&self) -> bool {
        matches!(self.shaders.as_slice(), [only] if only.stage == "compute")
    }

    /// Whether it is part of the title's culling chain: never let go as cold
    /// (a masked cull draw would change what is drawn).
    fn culls(&self) -> bool {
        self.shaders.iter().any(|s| s.cull)
    }

    /// What the host driver compiles for it, one key per shader ([`Queue::pop`]):
    /// the shared container (never freed), and the low bit for a quad mask
    /// variant's pixel stage, which is a program of its own.
    fn stage_keys(&self) -> impl Iterator<Item = usize> + '_ {
        let quad = self.base.is_some();
        self.shaders
            .iter()
            .map(move |s| Arc::as_ptr(s) as usize | usize::from(quad && s.stage == "pixel"))
    }

    /// Whether what a draw or dispatch with it would have written can be
    /// lost for good when it is dropped ([`wait_lasting`]): a dispatch's
    /// results are read by later passes and frames, and the title's
    /// decoration bake draws its characters' skin once, while it loads.
    fn lasting(&self) -> bool {
        self.computes()
            || self.shaders.iter().any(|s| crate::draw::BAKE_PIXEL_SHADERS.contains(&s.hash.as_str()))
    }

    /// Its shaders with the title's names for them, from their containers
    /// (diagnostics).
    #[cfg(feature = "diagnostics")]
    fn named(&self) -> String {
        let named: Vec<String> = self
            .shaders
            .iter()
            .map(|s| format!("{} {} {}", s.stage, s.hash, entry_name(&s.container).unwrap_or("?")))
            .collect();
        named.join(", ")
    }
}

/// What identifies a title pipeline across runs: its shaders, by stage and
/// container hash, and all its graphics state holds.
pub(crate) fn key_of<'a>(shaders: impl Iterator<Item = (&'a str, &'a str)>, graphics: Option<&GraphicsState>) -> String {
    let mut key = blake3::Hasher::new();
    for (stage, hash) in shaders {
        key.update(stage.as_bytes());
        key.update(hash.as_bytes());
    }
    key.update(graphics.map(|g| g.describe()).unwrap_or_default().as_bytes());
    key.finalize().to_hex()[..32].to_owned()
}

/// The title's name of a shader (`PS_<name>_<hash>_Wrapped`), as its
/// container holds it.
pub(crate) fn entry_name(container: &[u8]) -> Option<&str> {
    const END: &[u8] = b"_Wrapped";
    let end = container.windows(END.len()).position(|w| w == END)? + END.len();
    let start = container[..end]
        .iter()
        .rposition(|b| !(b.is_ascii_alphanumeric() || *b == b'_'))
        .map_or(0, |i| i + 1);
    std::str::from_utf8(&container[start..end]).ok()
}

/// A draw or dispatch with `p` was dropped while it was being made
/// (diagnostics): its first such drop is said at once, with the shaders'
/// names; how many there were, and in which frames, when it is made. (The
/// frame lines' counts of drops by reason cover one second in five.)
#[cfg(feature = "diagnostics")]
pub(crate) fn note_dropped(p: &Pending) {
    let frame = crate::frame::current();
    let mut dropped = p.dropped.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((count, _, last)) = dropped.as_mut() {
        *count += 1;
        *last = frame;
        return;
    }
    *dropped = Some((1, frame, frame));
    drop(dropped);
    tracing::debug!(
        frame,
        lasting = p.lasting(),
        shaders = %p.named(),
        "pipeline: a draw or dispatch dropped while it is being made (the first with this pipeline)"
    );
}

/// Whether the host refused `p` for good (or a shader of it does not translate): it was made
/// and has no host pipeline.
pub(crate) fn refused(p: &Pending) -> bool {
    matches!(p.made.get(), Some(None))
}

/// Why a pipeline has no host pipeline (diagnostics): its shaders that do
/// not translate, else "refused" or "being made"; `None` if it has one.
#[cfg(feature = "diagnostics")]
pub(crate) fn missing(p: &Pending) -> Option<String> {
    match p.made.get() {
        Some(Some(_)) => None,
        None => Some("being made".into()),
        Some(None) => {
            let failed: Vec<String> = p
                .shaders
                .iter()
                .filter(|s| matches!(s.translated.get(), Some(None)))
                .map(|s| format!("{} {}", s.stage, s.hash))
                .collect();
            Some(if failed.is_empty() {
                format!("refused {:?}", p.shaders)
            } else {
                failed.join(" + ")
            })
        }
    }
}

static KEEP_GRAPHICS_PIPELINES: OnceLock<bool> = OnceLock::new();
static KEEP_DRAWN_PIPELINES: OnceLock<bool> = OnceLock::new();

// The resident gameplay run reached about 65 GiB of process private commit.
// Warn about comparable workloads at startup without imposing a hard limit.
const STARTUP_COMMIT_HEADROOM_BYTES: u64 = 64 << 30;
const LOW_COMMIT_HEADROOM_BYTES: u64 = 8 << 30;
/// Stop retaining additional previously-drawn graphics pipelines once Windows
/// commit headroom drops below 4 GiB so 16-32 GiB PCs cannot OOM.
const DRAWN_LOW_COMMIT_HEADROOM_BYTES: u64 = 4 << 30;
/// Resume that retention once the headroom is back to 6 GiB or more: 2 GiB
/// above the floor, so a reading near it does not switch the pause on and
/// off every sample.
const DRAWN_RESUME_COMMIT_HEADROOM_BYTES: u64 = 6 << 30;
const DRAWN_COMMIT_CHECK_STRIDE: u64 = 64;
const COMMIT_SAMPLE_INTERVAL: Duration = Duration::from_secs(30);

static GUARDED_BUILDS: AtomicU64 = AtomicU64::new(0);
static DRAWN_COMMIT_LOW: AtomicBool = AtomicBool::new(false);
static DRAWN_COMMIT_WARNED: AtomicBool = AtomicBool::new(false);

/// `LARP_KEEP_DRAWN_PIPELINES`: on unless it is `0`, `off`, `false` or `no`
/// (trimmed, any case). Unset is on.
fn parse_keep_drawn_pipelines(value: Option<&str>) -> bool {
    !value.is_some_and(|v| {
        matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no")
    })
}

/// Whether `LARP_PRELOAD`'s value asks for a preload run ([`preload_done`]):
/// only `1` (or `on`, `true`, `yes`), case and surrounding whitespace
/// ignored. A preload run does not keep drawn pipelines resident.
fn preload_asked(value: Option<&str>) -> bool {
    value.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"))
}

/// Whether drawn-pipeline retention is on: not turned off for this process
/// (the offline precompile), not a preload run, and not opted out.
fn drawn_enabled(configured: bool, preload: bool, value: Option<&str>) -> bool {
    configured && !preload && parse_keep_drawn_pipelines(value)
}

fn keep_drawn_pipelines_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        // The same reading as the preload run's own check (`preload_asked`),
        // so `LARP_PRELOAD=0 ` (cmd keeps the space) is a normal run here too.
        let preload = preload_asked(std::env::var("LARP_PRELOAD").ok().as_deref());
        drawn_enabled(
            KEEP_DRAWN_PIPELINES.get().copied().unwrap_or(true),
            preload,
            std::env::var("LARP_KEEP_DRAWN_PIPELINES").ok().as_deref(),
        )
    })
}

fn drawn_commit_headroom_low(headroom_bytes: u64) -> bool {
    headroom_bytes < DRAWN_LOW_COMMIT_HEADROOM_BYTES
}

/// Count only candidates subject to the commit guard. An ordinary draw on every
/// stride boundary of the overall graphics counter used to suppress every sample.
fn retain_built_graphics(guarded: bool, builds: &AtomicU64, low: &AtomicBool, refresh: impl FnOnce()) -> bool {
    if !guarded || low.load(Ordering::Relaxed) {
        return false;
    }
    let previous = builds.fetch_add(1, Ordering::Relaxed);
    if previous % DRAWN_COMMIT_CHECK_STRIDE == DRAWN_COMMIT_CHECK_STRIDE - 1 {
        refresh();
    }
    !low.load(Ordering::Relaxed)
}

/// Whether the drawn-pipeline commit guard resumes (`LARP_COMMIT_GUARD_RESUME`,
/// on; `0` or `off` restores a pause that lasts the rest of the run).
fn commit_guard_resumes() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::portswitch::env_on("LARP_COMMIT_GUARD_RESUME"))
}

/// Whether the fast commit readings are on (`LARP_COMMIT_LOAD_FAST`, on;
/// `0` or `off` restores both old paths: the `K32GetPerformanceInfo` sampler
/// and a guard refresh at every stride multiple, cap or not). From
/// larpcity/larp PR #6845 (SergeAx, GPL-3.0-or-later).
fn commit_load_fast() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::portswitch::env_on("LARP_COMMIT_LOAD_FAST"))
}

/// Whether the drawn-pipeline retention is paused after a reading of
/// `headroom_bytes`, given whether it was (`paused`): it pauses below the
/// floor, and resumes only from [`DRAWN_RESUME_COMMIT_HEADROOM_BYTES`] up.
fn drawn_commit_paused(paused: bool, headroom_bytes: u64) -> bool {
    match paused {
        true => headroom_bytes < DRAWN_RESUME_COMMIT_HEADROOM_BYTES,
        false => drawn_commit_headroom_low(headroom_bytes),
    }
}

/// Whether the progress thread samples the system commit: for the warnings
/// of full graphics retention, for drawn-pipeline retention's guard, and
/// while the guard is paused whatever the settings (a quad mask variant's
/// worker pauses it with both off, and only a sample resumes it).
fn commit_sample_wanted(keep_graphics: bool, keep_drawn: bool, paused: bool) -> bool {
    keep_graphics || keep_drawn || paused
}

/// Serializes [`refresh_drawn_commit_guard`] and the progress thread's
/// sample, so an older reading cannot clear a newer pause.
static GUARD_REFRESH: Mutex<()> = Mutex::new(());

/// Pauses retention of newly drawn graphics pipelines if Windows commit
/// headroom has fallen below the floor, and (with the resume switch on)
/// resumes it once the headroom is back ([`drawn_commit_paused`]). Already
/// resident ones stay.
fn refresh_drawn_commit_guard() {
    if !commit_guard_resumes() && DRAWN_COMMIT_LOW.load(Ordering::Relaxed) {
        return;
    }
    let _one = GUARD_REFRESH.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(commit) = SystemCommit::sample() {
        apply_drawn_commit_guard(&commit);
    }
}

/// The pause or resume [`drawn_commit_paused`] gives for `commit`, said in
/// the log when it changes. Called with [`GUARD_REFRESH`] held.
fn apply_drawn_commit_guard(commit: &SystemCommit) {
    let was = DRAWN_COMMIT_LOW.load(Ordering::Relaxed);
    let paused = if commit_guard_resumes() {
        drawn_commit_paused(was, commit.headroom())
    } else {
        was || drawn_commit_headroom_low(commit.headroom())
    };
    if paused == was {
        return;
    }
    DRAWN_COMMIT_LOW.store(paused, Ordering::Relaxed);
    if paused && !DRAWN_COMMIT_WARNED.swap(true, Ordering::Relaxed) {
        tracing::warn!(
            used_mib = commit.used >> 20,
            limit_mib = commit.limit >> 20,
            headroom_mib = commit.headroom() >> 20,
            floor_mib = DRAWN_LOW_COMMIT_HEADROOM_BYTES >> 20,
            "pipelines: Windows commit headroom fell below 4 GiB; pausing drawn-pipeline retention to avoid OOM"
        );
    } else {
        tracing::info!(
            used_mib = commit.used >> 20,
            limit_mib = commit.limit >> 20,
            headroom_mib = commit.headroom() >> 20,
            "pipelines: drawn-pipeline retention {}",
            if paused {
                "paused again (Windows commit headroom below 4 GiB)"
            } else {
                "resumed (Windows commit headroom back to 6 GiB or more)"
            }
        );
    }
}

/// Whether the graphics pipeline with `key` was drawn in an earlier run. The
/// list is read once; the commit guard is sampled before the first read.
fn drawn_before(key: &str) -> bool {
    static DRAWN: OnceLock<HashSet<String>> = OnceLock::new();
    DRAWN
        .get_or_init(|| {
            refresh_drawn_commit_guard();
            let drawn = super::created::drawn();
            tracing::info!(
                count = drawn.len(),
                "pipelines: graphics pipelines draws asked for in earlier runs are kept resident (LARP_KEEP_DRAWN_PIPELINES=0 to disable)"
            );
            drawn
        })
        .contains(key)
}

/// Whether a pipeline earlier draws used may stay resident: not opted out,
/// and Windows commit headroom not yet below the floor.
fn drawn_residency_allowed(enabled: bool, commit_low: bool) -> bool {
    enabled && !commit_low
}

/// The host pipeline [`Pending::make`] ends with for a pipeline, or `None`
/// if it was passed over for its blob and released ([`Pending::release_if_unasked`]).
///
/// `skip`: the warm manifest passes it over (`super::manifest::Warm::Skip`)
/// without describing it; otherwise `describe` makes it, loads it or passes
/// it over for its blob on disk (`super::blobs::unless_on_disk`), returning
/// what it made and whether it passed it over. Passed over either way, it is
/// released only if nothing asked for it meanwhile: the warming decision was
/// taken before (`Pending::needs_blob_only`), and a draw that asked since
/// then, under the queue's lock, makes `release` refuse, so the pipeline is
/// made here (`host`) rather than left unmade for a draw waiting for it.
fn warm_or_make<T>(
    skip: bool,
    describe: impl FnOnce() -> (Option<T>, bool),
    release: impl FnOnce() -> bool,
    host: impl FnOnce() -> Option<T>,
) -> Option<Option<T>> {
    let (made, passed) = if skip { (None, true) } else { describe() };
    if !passed {
        return Some(made);
    }
    if release() {
        return None;
    }
    Some(host())
}

/// Which counters a pipeline [`warm_or_make`] passed over adds to:
/// `super::blobs::PASSED_OVER`, and `super::manifest::SKIPPED` when the warm
/// manifest passed it over (`skip`). Neither unless it was `released`: one a
/// draw asked for meanwhile is made after all, and is counted as made.
fn passed_over_counted(skip: bool, released: bool) -> (bool, bool) {
    (released, released && skip)
}

/// Forgets what this thread's last description left for the warm manifest
/// (`super::blobs::take_last_name`, `super::samplers::take_run_own`), before
/// [`Pending::make`] describes a pipeline: what it notes is that pipeline's.
fn forget_described() {
    let _ = super::blobs::take_last_name();
    let _ = super::samplers::take_run_own();
}

/// Whether a quad mask variant is kept resident once made: yes, unless the
/// Windows commit headroom fell below the drawn-pipeline floor
/// ([`refresh_drawn_commit_guard`]), which pauses this retention as it does
/// the drawn pipelines'.
fn keeps_quad_variant(is_quad_variant: bool, commit_low: bool) -> bool {
    kept_under_commit_guard(is_quad_variant, commit_low)
}

/// Whether a pipeline `wanted` resident is kept: not while the Windows
/// commit headroom is below the drawn-pipeline floor
/// ([`refresh_drawn_commit_guard`]). The one guard of the quad mask variants
/// ([`keeps_quad_variant`]) and of the world's load (`LARP_KEEP_WORLD_LOAD`,
/// [`world_load_may_mark`]).
fn kept_under_commit_guard(wanted: bool, commit_low: bool) -> bool {
    wanted && !commit_low
}

fn keep_drawn_pipeline(key: &str) -> bool {
    drawn_residency_allowed(keep_drawn_pipelines_enabled(), DRAWN_COMMIT_LOW.load(Ordering::Relaxed))
        && drawn_before(key)
}

/// Sets the startup policy before any host pipelines are created:
/// `LARP_KEEP_GRAPHICS_PIPELINES=1` keeps every warmed graphics pipeline
/// resident, not only the ones earlier draws used.
pub fn configure_graphics_pipeline_residency(keep: bool) {
    if KEEP_GRAPHICS_PIPELINES.set(keep).is_ok() {
        tracing::info!(keep_graphics_pipelines = keep, "pipelines: graphics pipeline residency");
        if keep {
            if let Some(commit) = SystemCommit::sample() {
                commit.report(STARTUP_COMMIT_HEADROOM_BYTES, "startup");
            } else {
                tracing::warn!("resident graphics pipelines: could not read Windows system commit");
            }
        }
    }
}

fn keep_graphics_pipelines() -> bool {
    KEEP_GRAPHICS_PIPELINES.get().copied().unwrap_or(false)
}

/// Sets the drawn-pipeline policy before any host pipelines are created:
/// the offline precompile turns it off, as it fills the blob store and
/// passes over cached blobs instead of materializing them.
pub fn configure_drawn_pipeline_residency(keep: bool) {
    if KEEP_DRAWN_PIPELINES.set(keep).is_ok() {
        tracing::info!(keep_drawn_pipelines = keep, "pipelines: drawn graphics pipeline residency");
    }
}

/// `LARP_PRELOAD_NO_DEPTH` (vodka 7240810, default on; `0`, `off`, `false`, `no` or
/// `drawn` restore the old behaviour): graphics pipelines with no render target
/// (depth-only passes, the shadow casters) and the culling chain's and the
/// decoration bake's pipelines are kept resident after warmup, not only the
/// ones earlier runs drew, so their first draw does not wait for a build while
/// a shadow cache fills. Kept only while Windows commit headroom and free
/// physical memory are both over a floor: 4 GiB for the depth-only ones, 2 GiB
/// for the culling and bake ones.
fn preload_no_depth() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = preload_no_depth_value(std::env::var("LARP_PRELOAD_NO_DEPTH").ok().as_deref());
        tracing::info!(on, "pipelines: depth-only, culling and bake pipelines kept resident (LARP_PRELOAD_NO_DEPTH=0 to disable)");
        on
    })
}

fn preload_no_depth_value(value: Option<&str>) -> bool {
    !matches!(
        value.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("0" | "off" | "false" | "no" | "drawn" | "used")
    )
}

/// What a pipeline is for the preload: the culling chain and the bake (the
/// kind of pipelines that must not be dropped), or a depth-only pass.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum PreloadKind {
    None,
    Special,
    DepthOnly,
}

fn preload_kind(compute: bool, special: bool, render_targets: Option<u32>) -> PreloadKind {
    if compute {
        PreloadKind::None
    } else if special {
        PreloadKind::Special
    } else if render_targets == Some(0) {
        PreloadKind::DepthOnly
    } else {
        PreloadKind::None
    }
}

const PRELOAD_DEPTH_ONLY_FLOOR: u64 = 4 << 30;
const PRELOAD_SPECIAL_FLOOR: u64 = 2 << 30;

/// Whether both the commit headroom and the free physical memory are at
/// least `floor` (no reading: yes).
fn preload_headroom_allows(commit: Option<u64>, physical: Option<u64>, floor: u64) -> bool {
    commit.zip(physical).is_none_or(|(c, p)| c >= floor && p >= floor)
}

static PRELOAD_CHECKS: AtomicU64 = AtomicU64::new(0);
static PRELOAD_DEPTH_ONLY_STOPPED: AtomicBool = AtomicBool::new(false);
static PRELOAD_SPECIAL_STOPPED: AtomicBool = AtomicBool::new(false);
/// Pipelines kept by this preload, and passed over below the floor.
static PRELOAD_KEPT: AtomicU64 = AtomicU64::new(0);
static PRELOAD_SKIPPED: AtomicU64 = AtomicU64::new(0);

/// Whether a pipeline of `kind` is kept resident now. The memory is read for
/// one pipeline in 32; once under the floor the kind is not kept again.
fn preload_allowed(kind: PreloadKind) -> bool {
    let (floor, stopped) = match kind {
        PreloadKind::None => return false,
        PreloadKind::Special => (PRELOAD_SPECIAL_FLOOR, &PRELOAD_SPECIAL_STOPPED),
        PreloadKind::DepthOnly => (PRELOAD_DEPTH_ONLY_FLOOR, &PRELOAD_DEPTH_ONLY_STOPPED),
    };
    if !preload_no_depth() {
        return false;
    }
    if stopped.load(Ordering::Relaxed) {
        PRELOAD_SKIPPED.fetch_add(1, Ordering::Relaxed);
        return false;
    }
    if PRELOAD_CHECKS.fetch_add(1, Ordering::Relaxed).is_multiple_of(32) {
        let sample = SystemCommit::sample();
        let allowed = preload_headroom_allows(sample.as_ref().map(SystemCommit::headroom), sample.as_ref().map(|s| s.phys_free), floor);
        if !allowed {
            if !stopped.swap(true, Ordering::Relaxed) {
                tracing::info!(
                    ?kind,
                    floor_mb = floor >> 20,
                    commit_headroom_mb = sample.as_ref().map_or(0, |s| s.headroom() >> 20),
                    free_physical_mb = sample.as_ref().map_or(0, |s| s.phys_free >> 20),
                    "pipelines: memory reached the preload floor; the rest of this kind is made at its first draw"
                );
            }
            PRELOAD_SKIPPED.fetch_add(1, Ordering::Relaxed);
            return false;
        }
    }
    true
}

/// Windows' commit charge and limit: from `GlobalMemoryStatusEx` on the
/// fast path, from `K32GetPerformanceInfo` when it is off. The performance
/// call also counts every process, thread and handle (about 4 ms a call
/// with a few hundred processes upstream), so pipeline creations must not
/// be made to pay for it; the memory-status call gives the same commit
/// total and limit in about a microsecond there. All callers gain.
struct SystemCommit {
    used: u64,
    limit: u64,
    /// Physical memory not in use (`PhysicalAvailable`), for [`ram_throttled`].
    phys_free: u64,
}

/// The commit a performance-information reading describes, in bytes.
/// `None` when the page size or the commit limit is zero.
fn commit_from_performance(commit_total: u64, commit_limit: u64, phys_avail: u64, page_size: u64) -> Option<SystemCommit> {
    if page_size == 0 || commit_limit == 0 {
        return None;
    }
    Some(SystemCommit {
        used: commit_total.saturating_mul(page_size),
        limit: commit_limit.saturating_mul(page_size),
        phys_free: phys_avail.saturating_mul(page_size),
    })
}

/// The commit a memory-status reading describes, in bytes: the page-file
/// total is the commit limit and what is available of it is the headroom.
/// `None` when the total is zero.
fn commit_from_memory_status(total_page_file: u64, avail_page_file: u64, avail_phys: u64) -> Option<SystemCommit> {
    if total_page_file == 0 {
        return None;
    }
    Some(SystemCommit {
        used: total_page_file.saturating_sub(avail_page_file),
        limit: total_page_file,
        phys_free: avail_phys,
    })
}

impl SystemCommit {
    fn sample() -> Option<Self> {
        if commit_load_fast() {
            Self::sample_fast()
        } else {
            Self::sample_performance()
        }
    }

    fn sample_fast() -> Option<Self> {
        use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
        m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        // SAFETY: a sized structure the call fills in.
        if unsafe { GlobalMemoryStatusEx(&mut m) } == 0 {
            return None;
        }
        commit_from_memory_status(m.ullTotalPageFile, m.ullAvailPageFile, m.ullAvailPhys)
    }

    fn sample_performance() -> Option<Self> {
        use windows_sys::Win32::System::ProcessStatus::{K32GetPerformanceInfo, PERFORMANCE_INFORMATION};
        let size = size_of::<PERFORMANCE_INFORMATION>() as u32;
        let mut info = PERFORMANCE_INFORMATION {
            cb: size,
            ..Default::default()
        };
        // SAFETY: the buffer and its size describe a writable PERFORMANCE_INFORMATION.
        if unsafe { K32GetPerformanceInfo(&mut info, size) } == 0 {
            return None;
        }
        commit_from_performance(
            info.CommitTotal as u64,
            info.CommitLimit as u64,
            info.PhysicalAvailable as u64,
            info.PageSize as u64,
        )
    }

    fn headroom(&self) -> u64 {
        self.limit.saturating_sub(self.used)
    }

    fn report(&self, threshold: u64, phase: &str) {
        let used_mib = self.used >> 20;
        let limit_mib = self.limit >> 20;
        let headroom_mib = self.headroom() >> 20;
        if self.headroom() < threshold {
            tracing::warn!(
                phase, used_mib, limit_mib, headroom_mib,
                warning_below_mib = threshold >> 20,
                "resident graphics pipelines: Windows commit headroom is low. Close other apps, check the Windows page file, or disable pipeline retention and restart."
            );
        } else {
            tracing::info!(phase, used_mib, limit_mib, headroom_mib, "resident graphics pipelines: Windows system commit");
        }
    }
}

/// Windows commit and available physical RAM headroom in bytes
/// `(commit headroom, free physical memory)`: the RAM pressure sample for
/// the driver cache trim (`crate::drivercache::second`). Same source as
/// Tequila 0.5.0's `pipeline::avail_memory_headroom`.
pub(crate) fn avail_memory_headroom() -> Option<(u64, u64)> {
    SystemCommit::sample().map(|s| (s.headroom(), s.phys_free))
}

/// Graphics pipelines kept for the draws that asked for them, compute
/// pipelines (all kept), and the graphics pipelines released as soon as
/// made because nothing had asked ([`Pending::make`]).
static KEPT_FOR_DRAWS: AtomicU64 = AtomicU64::new(0);
static KEPT_COMPUTE: AtomicU64 = AtomicU64::new(0);
static RELEASED: AtomicU64 = AtomicU64::new(0);

/// Host pipelines retained for use: graphics kept for draws and compute kept
/// less those let go as cold (`super::host_counts` counts every one made or
/// loaded since the start, including those released unasked). From Tequila
/// v0.5.2 8dc4600.
pub(crate) fn live_count() -> u64 {
    let kept = KEPT_FOR_DRAWS.load(Ordering::Relaxed) + KEPT_COMPUTE.load(Ordering::Relaxed);
    kept.saturating_sub(EVICTED.load(Ordering::Relaxed))
}

/// Signalled whenever a worker has made a pipeline.
static DONE: (Mutex<()>, Condvar) = (Mutex::new(()), Condvar::new());
/// Threads inside a wait on [`DONE`] (entered before the wait's own check of its pipeline, left when it
/// ends), so that [`notify_done`] takes the lock only when someone sleeps on it (`LARP_DONE_WAKE`).
static DONE_WAITERS: AtomicUsize = AtomicUsize::new(0);

/// Counts one thread in [`DONE_WAITERS`] while it lives.
struct DoneWaiter;

impl DoneWaiter {
    fn enter() -> Self {
        DONE_WAITERS.fetch_add(1, Ordering::SeqCst);
        Self
    }
}

impl Drop for DoneWaiter {
    fn drop(&mut self) {
        DONE_WAITERS.fetch_sub(1, Ordering::SeqCst);
    }
}

/// `LARP_DONE_WAKE` (default on, `0`/`off` restores): a worker that has made a pipeline wakes the
/// waiters only when there is one, instead of taking the lock every time. Source VIctory-MA 23b77851
/// (MahanYTT), GPL-3.0.
fn done_wake() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::portswitch::env_on("LARP_DONE_WAKE"))
}

/// Whether [`notify_done`] must take the lock, given the switch and the waiters counted.
fn must_wake(switch: bool, waiters: usize) -> bool {
    !switch || waiters != 0
}

/// Wakes the threads waiting for a pipeline to be made (call after `made` is set). A full fence orders
/// that store before the count is read; a waiter counts itself in before it checks `made`.
fn notify_done() {
    std::sync::atomic::fence(Ordering::SeqCst);
    if must_wake(done_wake(), DONE_WAITERS.load(Ordering::SeqCst)) {
        let (lock, done) = &DONE;
        let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
        done.notify_all();
    }
}

/// Waiting allowed per title frame, over all threads.
const WAIT_BUDGET: Duration = Duration::from_millis(500);

/// Pipelines queued and not made yet.
static WAITING: AtomicU64 = AtomicU64::new(0);

/// Pipelines queued and not made yet (for the frame line).
pub(crate) fn waiting() -> u64 {
    WAITING.load(Ordering::Relaxed)
}

/// The host pipeline if it is made (or is made within the frame's budget);
/// queues it on first use.
pub(crate) fn ready(p: &Arc<Pending>) -> Option<&HostPipeline> {
    let frame = crate::frame::current();
    if p.asked.load(Ordering::Relaxed) == u64::MAX
        && p.asked.compare_exchange(u64::MAX, frame, Ordering::Relaxed, Ordering::Relaxed).is_ok()
    {
        if let Some(base) = &p.base {
            // The next start makes the variant with its pipeline ([`listed`]).
            super::created::note_quad(&base.key);
        } else {
            // And this one before the title's world, kept.
            super::created::note_used(&p.key);
        }
        if !p.computes() {
            // The next start keeps it resident once made ([`drawn_before`]).
            super::created::note_drawn(&p.key);
        }
    }
    if p.made.get().is_some() {
        if super::created::cold::enabled() && matches!(p.made.get(), Some(Some(_))) {
            cold_touch(p);
        }
        return p.made.get()?.as_deref();
    }
    start(p, REQUESTED);
    let cull = p.shaders.iter().any(|s| s.cull) && crate::cullfirst::on();
    let evicted = p.evicted.load(Ordering::Relaxed);
    if skips_while_made(p, cull) && !evicted {
        note_skip();
        return None;
    }
    // (`LARP_CULL_FIRST`) The culling chain waits however long, the title's watchdog fed or not.
    // A pipeline let go as cold and drawn again is made from its blob in
    // milliseconds and never left out: its draw waits for it as well.
    let full = waits_for_all() || cull || evicted;
    // A frame's compute dispatches wait in full only while the frame has
    // waited less than `compute_waits_most()` for them (`LARP_COMPUTE_WAIT_MS`,
    // 3 s): one cold frame that met dozens of new compute programs waited
    // over 30 s in Darner, and a title whose frame stops that long is ended
    // by its watchdog. After the cap they take the frame's budget (`wait`)
    // and the dispatch is dropped if the pipeline is not made; the
    // pipeline stays queued for the workers, and a dispatch asked for
    // again waits in full in the next frame. The culling chain is never
    // capped (it is graphics), and where the watchdog is not fed nothing
    // here changes: the budget and `wait_lasting` are as before.
    let capped = full && !cull && p.computes() && !compute_room(frame);
    // A `quad_mask` variant need not spend the frame's wait budget: its
    // draw falls back to the compiled base pipeline
    // (`draw::State::quad_pipeline`), so the budget stays for pipelines
    // that have none.
    // A non-lasting quad mask variant is drawn with its base pipeline
    // while workers make it, so it does not hold the frame even when the
    // watchdog is fed; the culling chain keeps its full wait (a masked
    // cull draw would change what is drawn).
    let budgeted = if p.base.is_some() && !p.lasting() && !quad_variant_waits() && !cull {
        BudgetedWait::SkipQuadVariant
    } else if full {
        BudgetedWait::DefaultPath
    } else {
        budgeted_wait(
            p.lasting(),
            p.base.is_some(),
            p.dropped_once.load(Ordering::Relaxed),
            pipeline_wait_budget(),
            quad_variant_waits(),
        )
    };
    match budgeted {
        BudgetedWait::SkipQuadVariant => {}
        BudgetedWait::Wait(budget) => {
            wait_budgeted(p, frame, budget);
            if p.made.get().is_none() {
                // This pipeline has now lost a draw to the budget once;
                // the next ask waits in full (below), so an unknown
                // one-time draw can only be lost once, never forever.
                p.dropped_once.store(true, Ordering::Relaxed);
            }
        }
        BudgetedWait::DefaultPath => {
            if full && !capped {
                let began = Instant::now();
                wait_for(p, frame);
                if p.computes() {
                    compute_spent(frame, began.elapsed());
                }
            } else {
                wait(p, frame);
                if !capped && p.made.get().is_none() && p.lasting() && p.asked.load(Ordering::Relaxed) == frame {
                    wait_lasting(p, frame);
                }
            }
        }
    }
    let result = p.made.get();
    if super::created::cold::enabled() && matches!(result, Some(Some(_))) {
        cold_touch(p);
    }
    result?.as_deref()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BudgetedWait {
    SkipQuadVariant,
    Wait(Duration),
    DefaultPath,
}

fn budgeted_wait(
    lasting: bool,
    is_quad_variant: bool,
    dropped_once: bool,
    budget: Option<Duration>,
    quad_variant_waits: bool,
) -> BudgetedWait {
    if lasting {
        return BudgetedWait::DefaultPath;
    }
    if is_quad_variant && !quad_variant_waits {
        return BudgetedWait::SkipQuadVariant;
    }
    match budget {
        Some(_) if !lasting && is_quad_variant => BudgetedWait::SkipQuadVariant,
        Some(d) if !lasting && !dropped_once => BudgetedWait::Wait(d),
        _ => BudgetedWait::DefaultPath,
    }
}

/// Whether a draw waits for its quad mask variant ([`Pending::base`]) being
/// made, `LARP_QUAD_VARIANT_WAIT=1` (the earlier behaviour). By default it
/// does not: a variant not made yet is made on the thread that waits for it,
/// the title's, a graphics compile of up to 2.7 s in one run at sea with the
/// whole frame held. Drawn with its base pipeline meanwhile, the draw covers
/// the pixels the mask would leave out, for the frames until the workers
/// have made the variant.
fn quad_variant_waits() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("LARP_QUAD_VARIANT_WAIT").as_deref() == Ok("1");
        if on {
            tracing::info!("pipelines: draws wait for their quad mask variant being made (LARP_QUAD_VARIANT_WAIT)");
        }
        on
    })
}

fn parse_wait_budget(raw: Option<&str>) -> Option<Duration> {
    let ms = raw?.trim().parse::<u64>().ok()?;
    (ms > 0).then(|| Duration::from_millis(ms))
}

/// Opt-in per-frame wait budget (`LARP_PIPELINE_WAIT_MS=<ms>`) for
/// non-lasting graphics pipelines. Unset or 0 keeps the default wait path.
fn pipeline_wait_budget() -> Option<Duration> {
    static BUDGET: OnceLock<Option<Duration>> = OnceLock::new();
    *BUDGET.get_or_init(|| {
        let budget = parse_wait_budget(std::env::var("LARP_PIPELINE_WAIT_MS").ok().as_deref());
        if let Some(d) = budget {
            tracing::info!(
                budget_ms = d.as_millis() as u64,
                "pipelines: graphics pipelines use opt-in per-frame wait budget (LARP_PIPELINE_WAIT_MS)"
            );
        }
        budget
    })
}

/// `LARP_DEPTH_PSO_WAIT=1` (off unless asked; VODKA 0.4.1): depth-only
/// passes wait for their pipeline rather than be skipped while it is made
/// ([`skips_while_made`]).
fn depth_only_waits() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_DEPTH_PSO_WAIT").is_ok_and(|v| v.trim() == "1"))
}

/// `LARP_COMPILE_ASYNC` (on; `=0`: every draw waits as before): an ordinary
/// draw whose pipeline is not made yet is skipped while the workers make it
/// (asked for ahead of the queue, [`start`]), so no title thread compiles
/// at a first draw (a first start's world entry: a 7.7 s frame and 108
/// frames over 50 ms in its first five minutes, LP2). What would be lost
/// for good still waits: the culling chain (`cull`, `crate::cullfirst`:
/// trees and objects flicker without it), compute and bake draws
/// ([`Pending::lasting`]), passes over the screen
/// (`GraphicsState::screen_pass`) and, asked for (`LARP_DEPTH_PSO_WAIT=1`),
/// depth-only passes (see below). A quad mask variant not made yet is drawn
/// whole meanwhile (`State::quad_pipeline`).
fn skips_while_made(p: &Pending, cull: bool) -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    let on = *ON.get_or_init(|| {
        let on = crate::switch_on("LARP_COMPILE_ASYNC");
        tracing::info!(on, "pipelines: a draw whose pipeline is not made yet is skipped while the workers make it (LARP_COMPILE_ASYNC)");
        on
    });
    let graphics = p.graphics.as_deref().or_else(|| p.base.as_ref().and_then(|b| b.graphics.as_deref()));
    // Depth-only passes (`NumRenderTargets == 0`: shadow maps and the static
    // shadow cache's cascades) wait for their pipeline instead when asked.
    // Skipping one drops its casters, and the cache keeps what it committed
    // without them for the first 15-30 s of play (VODKA 0.4.1;
    // larpcity/larp): a missing shadow, not a delayed draw. Off: skipped as
    // any other draw.
    on && !cull
        && !p.lasting()
        && graphics
            .is_some_and(|g| !g.screen_pass() && !(depth_only_waits() && g.targets.NumRenderTargets == 0))
}

/// Draws skipped while their pipeline was made ([`skips_while_made`]);
/// said at the first and then every 1,000th (their frames' drops are in the
/// frame lines' "without a host pipeline" too).
static SKIPPED: AtomicU64 = AtomicU64::new(0);

fn note_skip() {
    let n = SKIPPED.fetch_add(1, Ordering::Relaxed) + 1;
    if n == 1 || n.is_multiple_of(1000) {
        tracing::info!(skipped = n, being_made = WAITING.load(Ordering::Relaxed), "pipelines: draws skipped while their pipeline is made on the workers");
    }
}

/// Whether a draw or dispatch whose pipeline is being made waits for it,
/// however long that takes: nothing is dropped for a pipeline that is
/// being made, save a compute dispatch after its frame's compute wait cap
/// ([`compute_room`]). On where the title's watchdog can be fed
/// ([`feed_watchdog_at`]: this build of the title); otherwise the frame's
/// budget ([`wait`]) and the waits past it ([`wait_lasting`]).
///
/// Two cold runs dropped the first frames of work the title
/// sets up once and then carries from frame to frame (hair strands, the
/// sky's and the lights' caches), and stayed wrong minutes after every
/// pipeline was made (hair broken, the scene darker); a warm run,
/// same build, dropped almost nothing and was right. A warm run's late
/// pipeline is rare (18 first drops in all of it) and costs one load or
/// compile (a tenth of a second mostly; graphics ones are made on the
/// waiting thread), so it is waited for too.
fn waits_for_all() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = HEARTBEAT.load(Ordering::Relaxed) != 0;
        tracing::info!(
            on,
            "pipelines: draws and dispatches wait for every pipeline being made, however long (where the title's \
             watchdog is fed); compute dispatches within their frame's cap (LARP_COMPUTE_WAIT_MS)"
        );
        on
    })
}

/// The title's watchdog heartbeat (0: not known for this build).
static HEARTBEAT: AtomicUsize = AtomicUsize::new(0);

/// The title's watchdog heartbeat is at `at` (`larp_loader::watchdog_heartbeat`).
pub(crate) fn feed_watchdog_at(at: usize) {
    HEARTBEAT.store(at, Ordering::Relaxed);
    feeder();
}

/// Whether the watchdog is fed for the whole run and not only while a title
/// thread waits for a pipeline: with GPU-based validation on
/// (`LARP_D3D12_GBV` with the debug layer; `crate::host`). Validation
/// patches every shader, a pipeline's first use then takes a third of a
/// second to a second with no title thread in [`wait_for`], and the
/// world's first frame outlasts the watchdog's 30 seconds (one run
/// was ended by the watchdog). A frame's time under validation
/// says nothing the watchdog should judge.
fn feeds_always() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var_os("LARP_D3D12_DEBUG").is_some()
            && std::env::var_os("LARP_D3D12_GBV").is_some()
    })
}

/// `LARP_WATCHDOG_FEED_IDLE` (default on; `0` or `off` restores the old
/// behaviour): feed the watchdog also while no frame has begun for a few
/// seconds, not only during pipeline waits (VODKA PR #2983, skuza-oss/vodka,
/// GPL-3.0-or-later). A stall with the queue empty and no thread waiting
/// (the submitter between submissions, the title's main thread waiting on
/// a title-side event) otherwise lets the watchdog end the run at about
/// 30 s; feeding through it rides out the hitch, and the stall still logs.
/// `LARP_PENDING_PIPELINE_BOX` (default on; `0` or `off` restores the old
/// publication): publish a successful host pipeline boxed (VODKA PR #2976,
/// skuza-oss/vodka, GPL-3.0-or-later). The boxed slot is compile-time
/// storage either way, so off keeps old results, wait logic and terminal
/// failures exactly; on is the pointer-sized pending record, at one extra
/// allocation and lookup per retained pipeline.
fn pending_pipeline_box() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::portswitch::env_on("LARP_PENDING_PIPELINE_BOX"))
}

fn boxed_made(enabled: bool, made: Option<HostPipeline>) -> Option<Box<HostPipeline>> {
    let _ = enabled;
    made.map(Box::new)
}

fn watchdog_feed_idle() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::portswitch::env_on("LARP_WATCHDOG_FEED_IDLE"))
}

/// Feeder ticks (500 ms apart) with an unchanged frame counter that count
/// as a no-frame stall: four ticks, about 2 s.
const FRAME_STALL_TICKS: u32 = 4;

/// One feeder tick of the no-frame watch: the next (last_frame,
/// same_frames, stalled) state for a tick that observes frame_now.
/// stalled holds only with the switch on, from the fourth tick that
/// sees the frame counter unchanged, until a frame begins again.
fn frame_stall_step(
    enabled: bool,
    last_frame: u64,
    same_frames: u32,
    frame_now: u64,
) -> (u64, u32, bool) {
    let (last_frame, same_frames) = if frame_now == last_frame {
        (last_frame, same_frames.saturating_add(1))
    } else {
        (frame_now, 0)
    };
    (last_frame, same_frames, enabled && same_frames >= FRAME_STALL_TICKS)
}

/// The default of `LARP_COMPUTE_WAIT_MS`: what all of a frame's compute
/// dispatches may wait for their pipelines.
const DEFAULT_COMPUTE_WAIT_MS: u64 = 3000;

/// `LARP_COMPUTE_WAIT_MS`: how long all of a frame's compute dispatches may
/// wait for their pipelines before the rest of the frame's compute waits are
/// capped (Darner's `DARNER_PIPELINE_COMPUTE_WAIT_MS`, 3 s there); 0: no cap.
/// Unset or unreadable: [`DEFAULT_COMPUTE_WAIT_MS`].
fn compute_waits_most() -> Option<Duration> {
    static MOST: OnceLock<Option<Duration>> = OnceLock::new();
    *MOST.get_or_init(|| {
        let most = parse_compute_cap(std::env::var("LARP_COMPUTE_WAIT_MS").ok().as_deref());
        tracing::info!(
            cap_ms = most.map_or(0, |d| d.as_millis() as u64),
            "pipelines: a frame's compute dispatches wait for their pipelines this long in all, then within the \
             frame's budget (LARP_COMPUTE_WAIT_MS; 0: no cap)"
        );
        most
    })
}

/// The cap's milliseconds from the switch: unset or unreadable is the
/// default, 0 none.
fn parse_compute_cap(raw: Option<&str>) -> Option<Duration> {
    let ms = raw
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(DEFAULT_COMPUTE_WAIT_MS);
    (ms > 0).then(|| Duration::from_millis(ms))
}

/// The frame [`compute_spent`] counts for, and what its compute dispatches
/// have waited for their pipelines so far.
static COMPUTE_SPENT: Mutex<(u64, Duration)> = Mutex::new((u64::MAX, Duration::ZERO));

/// A delayed request or completion must leave a newer frame's budget intact.
fn time_for_frame(spent: &mut (u64, Duration), frame: u64) -> Option<&mut Duration> {
    if spent.0 == u64::MAX || frame > spent.0 {
        *spent = (frame, Duration::ZERO);
    }
    (spent.0 == frame).then_some(&mut spent.1)
}

/// Whether a compute dispatch of `frame` may still wait for its pipeline
/// until it is made: after the frame's completed compute waits reach
/// [`compute_waits_most`], later dispatches use the ordinary budget
/// ([`wait`]) and are dropped if the pipeline is not made.
fn compute_room(frame: u64) -> bool {
    let Some(most) = compute_waits_most() else {
        return true;
    };
    let mut spent = COMPUTE_SPENT.lock().unwrap_or_else(|e| e.into_inner());
    time_for_frame(&mut spent, frame).is_some_and(|time| *time < most)
}

/// `took` was waited by a compute dispatch of `frame` for its pipeline;
/// says it once when the frame reaches the cap.
fn compute_spent(frame: u64, took: Duration) {
    let Some(most) = compute_waits_most() else {
        return;
    };
    let mut spent = COMPUTE_SPENT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(time) = time_for_frame(&mut spent, frame) else {
        return;
    };
    *time += took;
    if *time >= most && *time - took < most {
        tracing::info!(
            frame,
            waited_ms = time.as_millis() as u64,
            "compute pipelines: this frame waited its most for them; later dispatches use the frame's budget"
        );
    }
}

/// Title threads waiting in [`wait_for`] now.
static IN_WAIT: AtomicU64 = AtomicU64::new(0);

/// A stretch of time in which title threads waited for pipelines
/// ([`wait_for`]), from the first wait to the last one's end with less
/// than a second between waits.
struct Episode {
    began: Instant,
    frame: u64,
    /// Library loads and compiles so far when it began, and those made by
    /// title threads ([`MADE_HERE`]).
    made: u64,
    here: u64,
    waits: u64,
    longest: Duration,
    /// When the last wait ended (`None` while one is under way).
    ended: Option<Instant>,
    /// When it was last said while under way ([`tell_episode`]).
    told: Option<Instant>,
}

static EPISODE: Mutex<Option<Episode>> = Mutex::new(None);

/// Library loads and compiles so far.
fn made_so_far() -> u64 {
    super::blobs::MADE.load(Ordering::Relaxed) + super::blobs::LOADED.load(Ordering::Relaxed)
}

/// Episodes under a second, and their milliseconds (said in the
/// "host pipelines: all made" line).
static SHORT: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Waits for `p` until it is made: on this thread if no worker has taken
/// it, else until the worker is done. The watchdog is fed meanwhile
/// ([`feeder`]).
///
/// A compute pipeline is made here too, not put at the front of the queue
/// for a worker: in one cold run a thread that waited hid the title's next
/// dispatch, so one pipeline was made at a time (240 compute
/// pipelines, one or two in flight, 7 of the 8 workers idle). With every
/// pipeline queued at creation ([`created`]) the workers are all busy, and
/// a pipeline put at the front waited for one of them to come free; made
/// here, the title's next need is a compiler of its own beside the
/// workers. (The budgeted waits leave compute to the workers: a compile
/// can take many seconds, and those waits can end.)
fn wait_for(p: &Arc<Pending>, frame: u64) {
    let _zone = larp_tracy::zone!("pipeline: wait until made");
    feeder();
    if IN_WAIT.fetch_add(1, Ordering::Relaxed) == 0 {
        let mut episode = EPISODE.lock().unwrap_or_else(|e| e.into_inner());
        match episode.as_mut() {
            Some(e) => e.ended = None,
            None => {
                *episode = Some(Episode {
                    began: Instant::now(),
                    frame,
                    made: made_so_far(),
                    here: MADE_HERE.load(Ordering::Relaxed),
                    waits: 0,
                    longest: Duration::ZERO,
                    ended: None,
                    told: None,
                })
            }
        }
    }
    let started = Instant::now();
    if claim(p) {
        let _noted = crate::stall::doing(crate::stall::Doing::PipelineMake, frame);
        make_here(p);
    } else {
        let _noted = crate::stall::doing(crate::stall::Doing::PipelineWait, frame);
        let _waiter = DoneWaiter::enter();
        let (lock, done) = &DONE;
        let mut held = lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut said = Duration::from_secs(60);
        while p.made.get().is_none() {
            held = done.wait_timeout(held, Duration::from_secs(1)).unwrap_or_else(|e| e.into_inner()).0;
            if started.elapsed() >= said {
                said *= 2;
                tracing::warn!(
                    s = started.elapsed().as_secs(),
                    being_made = waiting(),
                    shaders = ?p.shaders,
                    "pipeline: a draw or dispatch is still waiting for it"
                );
            }
        }
    }
    let waited = started.elapsed();
    crate::hitch::note_us(crate::hitch::PSO_WAIT, waited.as_micros() as u64);
    let mut episode = EPISODE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(e) = episode.as_mut() {
        e.waits += 1;
        e.longest = e.longest.max(waited);
        if IN_WAIT.fetch_sub(1, Ordering::Relaxed) == 1 {
            e.ended = Some(Instant::now());
        }
    } else {
        IN_WAIT.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Ends the episode if no wait is under way and the last ended a second
/// ago or more: said in a line if it took a second or more.
fn end_episode() {
    let mut episode = EPISODE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(e) = episode.as_ref() else { return };
    let Some(ended) = e.ended else { return };
    if IN_WAIT.load(Ordering::Relaxed) != 0 || ended.elapsed() < Duration::from_secs(1) {
        return;
    }
    let took = ended.duration_since(e.began);
    if took >= Duration::from_secs(1) {
        tracing::debug!(
            frames_begun_meanwhile = crate::frame::current().saturating_sub(e.frame),
            first_frame = e.frame,
            s = format_args!("{:.1}", took.as_secs_f64()),
            pipelines_made_meanwhile = made_so_far().saturating_sub(e.made),
            made_by_title_threads = MADE_HERE.load(Ordering::Relaxed).saturating_sub(e.here),
            waits = e.waits,
            longest_s = format_args!("{:.1}", e.longest.as_secs_f64()),
            still_being_made = waiting(),
            "pipelines: title threads waited for pipelines being made"
        );
    } else {
        SHORT[0].fetch_add(1, Ordering::Relaxed);
        SHORT[1].fetch_add(took.as_millis() as u64, Ordering::Relaxed);
    }
    *episode = None;
}

/// Says an episode under way every 30 s (its end is said by
/// [`end_episode`]; in one run it never ended, and no single wait reached
/// the minute that [`wait_for`] warns at): how long so far, the pipelines
/// made meanwhile (by anyone: loaded or compiled), and who is making what.
fn tell_episode() {
    const EVERY: Duration = Duration::from_secs(30);
    let mut episode = EPISODE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(e) = episode.as_mut() else { return };
    if e.told.unwrap_or(e.began).elapsed() < EVERY {
        return;
    }
    e.told = Some(Instant::now());
    let workers = WORKERS.load(Ordering::Relaxed);
    let busy = BUSY.load(Ordering::Relaxed);
    tracing::debug!(
        s = e.began.elapsed().as_secs(),
        first_frame = e.frame,
        frames_begun_meanwhile = crate::frame::current().saturating_sub(e.frame),
        pipelines_made_meanwhile = made_so_far().saturating_sub(e.made),
        made_by_title_threads = MADE_HERE.load(Ordering::Relaxed).saturating_sub(e.here),
        waits_ended = e.waits,
        title_threads_waiting = IN_WAIT.load(Ordering::Relaxed),
        title_threads_making = HERE_NOW.load(Ordering::Relaxed),
        workers_making = busy,
        workers_idle = workers.saturating_sub(busy),
        being_made = waiting(),
        "pipelines: title threads are waiting for pipelines being made (every 30 s while it lasts)"
    );
}

fn cache_needs_watchdog(warming: bool, probing: bool) -> bool {
    warming || probing
}

/// Starts, once, the thread that feeds the title's watchdog twice a second
/// while pipelines are queued or being made ([`WAITING`]) or a title thread
/// waits for one, while no frame has begun for a few seconds
/// ([`watchdog_feed_idle`]), or all the time ([`feeds_always`]) (its heartbeat
/// changes, as when the title advances: the watchdog ends the title after
/// 30 seconds without a change), and ends the wait episodes ([`end_episode`]).
///
/// The no-frame stretch: a run stalled with the queue empty and no thread
/// waiting (submitter between submissions, the title's main thread waiting
/// on a title-side event; every layer thread idle) — the feeder slept, the
/// watchdog fired at 30 s and ended the run. Feeding while the frame
/// counter is frozen covers that class too: the stall survives in the log
/// either way, and a title that recovers (streaming catch-up) is not ended
/// for it (VODKA PR #2983).
///
/// While the queue is not empty, and not only while a title thread waits
/// in here: at its start the title maps its memory pool for some hundred
/// frames' worth of time without ending a frame, in no call of ours, and
/// that stretch grows with what the workers compile beside it (2.3 s with
/// every pipeline loaded from its blob in one run; with the blobs refused
/// and compiled anew, 88 s in another, and three more were ended by
/// the watchdog 30 s into it with no wait of ours under way). Also feeds
/// while the driver cache's startup warm or live probe runs
/// ([`cache_needs_watchdog`]).
fn feeder() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let spawned = std::thread::Builder::new().name("larp-watchdog-feed".into()).spawn(|| {
            let mut fed = false;
            let feed_idle = watchdog_feed_idle();
            let mut last_frame = u64::MAX;
            let mut same_frames = 0u32;
            loop {
                std::thread::sleep(Duration::from_millis(500));
                let stalled = if feed_idle {
                    let step =
                        frame_stall_step(true, last_frame, same_frames, crate::frame::current());
                    (last_frame, same_frames) = (step.0, step.1);
                    step.2
                } else {
                    false
                };
                let at = HEARTBEAT.load(Ordering::Relaxed);
                if at != 0
                    && (WAITING.load(Ordering::Relaxed) != 0
                        || IN_WAIT.load(Ordering::Relaxed) != 0
                        || AT_PHASES.load(Ordering::Relaxed)
                        || cache_needs_watchdog(WARMING_CACHE.load(Ordering::Relaxed), crate::drivercache::is_probing())
                        || stalled
                        || feeds_always())
                {
                    // SAFETY: the heartbeat of this build of the title
                    // (`larp_loader::watchdog_heartbeat`), an aligned
                    // 8-byte value in its mapped data; the title only
                    // stores times there and compares them.
                    unsafe { (*(at as *const AtomicU64)).fetch_add(1, Ordering::Relaxed) };
                    FEEDS.fetch_add(1, Ordering::Relaxed);
                    if !fed {
                        fed = true;
                        if feeds_always() {
                            tracing::info!("title's watchdog: fed for the whole run (GPU-based validation is on)");
                        } else {
                            tracing::info!("title's watchdog: fed while pipelines are being made");
                        }
                    }
                }
                end_episode();
                tell_episode();
            }
        });
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "title's watchdog: no thread to feed it");
        }
    });
}

/// Times the watchdog was fed ([`feeder`]).
static FEEDS: AtomicU64 = AtomicU64::new(0);

/// The waits past the frame's budget ([`wait_lasting`]) go only to work
/// the title asks for once (as first made they did not):
///
/// - Only in the frame a pipeline is first asked for. A program the title
///   runs every frame asks again in the next one and loses one frame's
///   output; one it runs once has no next frame. At world entry in one cold run
///   753 pipelines' lasting work and 562 others
///   were dropped in one frame; "made after drops" showed most of them
///   running every frame (CS_ComputeImposterTransform: 16,294 dispatches
///   dropped over 54 frames), and 15 of the 17 waits were lost, at
///   4 s a frame, until the 60 s the run had were gone.
/// - The pipeline waited for goes to the front of the queue: it waited
///   behind the 1,145 asked for before it, which a 4 s wait cannot outlast.
/// - In place of 60 s per run: waits bank a quarter of the time that
///   passes, up to this, so later once-work (a character baked as it
///   streams in) still finds some, and frames are held for no more than a
///   quarter of any long stretch.
const LASTING_BANK: Duration = Duration::from_secs(8);

/// Puts `p`, asked for and not taken by a worker yet, at the front of the queue.
fn bump(p: &Arc<Pending>) {
    let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    if p.queue_state.load(Ordering::Relaxed) == REQUESTED {
        // The entry further back is passed over once a worker has taken it.
        queue.requested.push_front(p.clone());
    }
}

/// A draw or dispatch keeps what it would write when its pipeline is still
/// being made:
///
/// - A graphics pipeline no worker has taken yet is made by the title's
///   thread that waits for it, within the frame's wait ([`wait`]), not
///   behind the queued ones. In one run the workers were
///   at the compute programs a change had made new (1,757 queued), and the
///   decoration bake's first draw (`PS_BakeDecorations`) waited
///   its 500 ms for one of them to come free and was dropped: its pipeline
///   was made 0.8 s after its first bind, the driver's part in 11 ms.
///   Graphics pipelines took a driver at most 2.1 s in those runs
///   (90% under 0.45 s); compute pipelines up to 14 s (90% under 2.6 s),
///   and are left to the workers.
/// - A draw or dispatch whose loss lasts ([`Pending::lasting`]) waits on
///   past the frame's wait ([`wait_lasting`]).
///
/// Takes `p` from the queue for the calling thread to make, if it is queued
/// and no worker has taken it ([`Queue::pop`] passes it over then); whether
/// it did.
fn claim(p: &Pending) -> bool {
    let _queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let state = p.queue_state.load(Ordering::Relaxed);
    if state != QUEUED && state != REQUESTED {
        return false;
    }
    p.queue_state.store(MAKING, Ordering::Relaxed);
    true
}

/// Makes `p` on this thread ([`claim`]ed): counted as a worker counts it,
/// and the last one made says the queue ran out as a worker would (in one run
/// title threads made the last ones of world entry, and the "all
/// made" line after it never came).
fn make_here(p: &Pending) {
    HERE_NOW.fetch_add(1, Ordering::Relaxed);
    p.make();
    HERE_NOW.fetch_sub(1, Ordering::Relaxed);
    MADE_HERE.fetch_add(1, Ordering::Relaxed);
    finished();
}

/// Pipelines made by the title's threads that waited for them ([`claim`]).
static MADE_HERE: AtomicU64 = AtomicU64::new(0);
/// Title threads making a pipeline now ([`make_here`]), workers making one
/// now, and workers started ([`workers`]).
static HERE_NOW: AtomicU64 = AtomicU64::new(0);
static BUSY: AtomicU64 = AtomicU64::new(0);
static WORKERS: AtomicU64 = AtomicU64::new(0);

/// Pipelines being made now, by workers and by title threads.
pub(crate) fn making_now() -> u64 {
    BUSY.load(Ordering::Relaxed) + HERE_NOW.load(Ordering::Relaxed)
}

/// What all of a frame's waits past its budget may take ([`wait_lasting`]).
const LASTING_FRAME: Duration = Duration::from_secs(4);

/// Waits on for `p` after the frame's budget ([`wait`]) when what its draw
/// or dispatch writes would be lost for good: up to [`LASTING_FRAME`] for
/// all of a frame's such waits together, and what is banked
/// ([`LASTING_BANK`]), so no frame is held anywhere near the title's watchdog (about 30 s
/// without its main thread advancing, `larp-loader` `hooks`). A compute
/// pipeline is waited for, not made here: one can take a driver many
/// seconds, and a wait can end.
fn wait_lasting(p: &Arc<Pending>, frame: u64) {
    let _zone = larp_tracy::zone!("pipeline: wait past the frame's budget");
    /// The frame `frame_spent` is of; what was taken of it; what is
    /// banked ([`LASTING_BANK`]) and when that was last counted.
    struct Spent {
        frame: u64,
        frame_spent: Duration,
        bank: Option<(Duration, Instant)>,
    }
    static SPENT: Mutex<Spent> = Mutex::new(Spent {
        frame: u64::MAX,
        frame_spent: Duration::ZERO,
        bank: None,
    });
    let left = {
        let mut spent = SPENT.lock().unwrap_or_else(|e| e.into_inner());
        if spent.frame != frame {
            (spent.frame, spent.frame_spent) = (frame, Duration::ZERO);
        }
        let now = Instant::now();
        let (banked, at) = spent.bank.unwrap_or((LASTING_BANK, now));
        let room = (banked + now.duration_since(at) / 4).min(LASTING_BANK);
        spent.bank = Some((room, now));
        let left = LASTING_FRAME.saturating_sub(spent.frame_spent).min(room);
        spent.frame_spent += left;
        if let Some((banked, _)) = spent.bank.as_mut() {
            *banked = banked.saturating_sub(left);
        }
        left
    };
    if left.is_zero() {
        return;
    }
    let started = Instant::now();
    if !p.computes() && claim(p) {
        make_here(p);
    } else {
        bump(p);
        until_made(p, left);
    }
    let waited = started.elapsed().min(left);
    {
        let mut spent = SPENT.lock().unwrap_or_else(|e| e.into_inner());
        if spent.frame == frame {
            spent.frame_spent = spent.frame_spent.saturating_sub(left - waited);
        }
        if let Some((banked, _)) = spent.bank.as_mut() {
            *banked = (*banked + (left - waited)).min(LASTING_BANK);
        }
    }
    let kept = p.made.get().is_some();
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        tracing::debug!(
            frame,
            ms = waited.as_millis() as u64,
            kept,
            "pipeline: a draw or dispatch whose loss would last waited for it past the frame's budget (the first)"
        );
    });
    KEPT[usize::from(!kept)].fetch_add(1, Ordering::Relaxed);
    KEPT_MS.fetch_add(waited.as_millis() as u64, Ordering::Relaxed);
}

/// Waits past the frames' budgets ([`wait_lasting`]) that ended with the
/// pipeline made, and those that did not; and their milliseconds.
static KEPT: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static KEPT_MS: AtomicU64 = AtomicU64::new(0);

/// Waits until `p` is made or `left` has passed.
fn until_made(p: &Pending, left: Duration) {
    let started = Instant::now();
    let _waiter = DoneWaiter::enter();
    let (lock, done) = &DONE;
    let mut held = lock.lock().unwrap_or_else(|e| e.into_inner());
    while p.made.get().is_none() {
        let rest = left.saturating_sub(started.elapsed());
        if rest.is_zero() {
            break;
        }
        held = done.wait_timeout(held, rest).unwrap_or_else(|e| e.into_inner()).0;
    }
}

/// The key of the quad mask variant of the pipeline with `key`.
fn quad_key(key: &str) -> String {
    blake3::hash(format!("{key} quad mask").as_bytes()).to_hex()[..32].to_owned()
}

/// Title pipelines by key: the title's creation of one the list named
/// gets the one queued or made already, and so does a second creation of
/// the same.
static SHARED: Mutex<Option<HashMap<String, Arc<Pending>>>> = Mutex::new(None);

/// The one pipeline with `p`'s key.
pub(crate) fn shared(p: Pending) -> Arc<Pending> {
    let mut shared = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    shared.get_or_insert_with(HashMap::new).entry(p.key.clone()).or_insert_with(|| Arc::new(p)).clone()
}

/// Hands `p` to the workers unless it is queued or made, or one of its
/// shaders is skipped (`LARP_SKIP_PIPELINES`). With `LARP_WORLD_PIPE_SERIAL`
/// a world-load creation reserves its place here first (under QUEUE,
/// [`mark_for_world_load`]), and a pipeline the queue cannot build (no
/// shaders, or a skipped one) takes no place; off, the old body below runs
/// exactly (the caller marked it through [`world_load_admits`] first).
fn queue(p: &Arc<Pending>, world_load: bool) {
    if world_pipe_serial() {
        if p.shaders.is_empty() || super::skipped_shader(&p.shaders).is_some() {
            return;
        }
        if world_load {
            mark_for_world_load(p);
        }
        // One made and released already has its blob: its first draw makes
        // it, unless the title created it during its world's load: a blob
        // on disk is not a live pipeline, so that one is made and kept now.
        let world = p.world.load(Ordering::Relaxed);
        if queue_skips_warmed(p.warmed.load(Ordering::Relaxed), world) {
            return;
        }
        // Only the used ones ([`warm`]) and the world's load: the rest are
        // made at their first draw.
        if !p.computes() && p.base.is_none() && !is_used(p) && !world {
            return;
        }
        start(p, QUEUED);
        return;
    }
    // One made and released already has its blob: its first draw makes it,
    // unless the title created it during its world's load: a blob on disk
    // is not a live pipeline, so that one is made and kept now.
    let world = p.world.load(Ordering::Relaxed);
    if queue_skips_warmed(p.warmed.load(Ordering::Relaxed), world) {
        return;
    }
    // Only the used ones ([`warm`]) and the world's load: the rest are made
    // at their first draw.
    if !p.computes() && p.base.is_none() && !is_used(p) && !world {
        return;
    }
    if super::skipped_shader(&p.shaders).is_none() && !p.shaders.is_empty() {
        start(p, QUEUED);
    }
}

/// Whether [`queue`] leaves a pipeline to its first draw: one warmed from
/// its blob and released, unless it is kept for the world's load.
fn queue_skips_warmed(warmed: bool, world: bool) -> bool {
    warmed && !world
}

/// At the title's creation of a pipeline: the one with its key, queued for
/// the workers. The first creation starts the listed ones ([`listed`]).
pub(crate) fn created(p: Pending) -> Arc<Pending> {
    static LISTED: std::sync::Once = std::sync::Once::new();
    LISTED.call_once(listed);
    CREATED[usize::from(p.computes())].fetch_add(1, Ordering::Relaxed);
    let p = shared(p);
    // The world's load (after the menu's hold, before the render phases):
    // kept once made (`LARP_KEEP_WORLD_LOAD`, on unless `0`). Otherwise these
    // are made and let go with nothing asking, and the world's first frames
    // make them again at their draws.
    let world_load = keep_world_load()
        && !p.computes()
        && in_world_load(
            PHASES_HOOKED.load(Ordering::Relaxed),
            HOLD.load(Ordering::Relaxed),
            PHASES_DONE.load(Ordering::Relaxed),
            HOLD_ENDED_MS.load(Ordering::Relaxed),
            crate::host::now_ms(),
        );
    if world_pipe_serial() {
        // Reserve the place under QUEUE in [`queue`]; off, the old
        // mark-then-queue sequence below decides exactly as before.
        queue(&p, world_load);
    } else {
        if world_load && world_load_admits(&p) {
            p.world.store(true, Ordering::Relaxed);
        }
        queue(&p, false);
    }
    p
}

/// Pipelines made and kept because the title created them during its
/// world's load ([`Pending::world`]).
static WORLD_LOAD_KEPT: AtomicU64 = AtomicU64::new(0);

/// The fewest creations the world's load marks to keep, and the most when
/// the Windows commit headroom is under every one of [`WORLD_LOAD_TIERS`] or
/// unknown.
const WORLD_LOAD_FLOOR: usize = 256;

/// Retention tier for WORLD_LOAD_TIERS: requires Windows commit headroom
/// and, above 1024 creations, installed and available physical RAM.
/// From larpcity 79b713e0 (ExzoTikStyle, GPL-3.0-or-later).
struct WorldLoadTier {
    min_commit_headroom: u64,
    min_total_phys: u64,
    min_avail_phys: u64,
    cap: usize,
}

/// The larger caps, the highest first: from this much Windows commit
/// headroom and physical RAM (bytes), at most this many creations. Tiers
/// above 1024 also require physical RAM so a large page file on a 16-32 GiB
/// machine cannot unlock workstation retention caps.
const WORLD_LOAD_TIERS: [WorldLoadTier; 4] = [
    WorldLoadTier { min_commit_headroom: 48 << 30, min_total_phys: 46 << 30, min_avail_phys: 16 << 30, cap: 4096 },
    WorldLoadTier { min_commit_headroom: 32 << 30, min_total_phys: 30 << 30, min_avail_phys: 12 << 30, cap: 2048 },
    WorldLoadTier { min_commit_headroom: 16 << 30, min_total_phys: 0, min_avail_phys: 0, cap: 1024 },
    WorldLoadTier { min_commit_headroom: 8 << 30, min_total_phys: 0, min_avail_phys: 0, cap: 512 },
];

/// Whether the tiers above 1024 are unlocked (LARP_WORLD_LOAD_HIGH_CAP, on
/// unless 0 or off; off restores the pre-79b713e0 1024 ceiling).
fn world_load_high_cap() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::portswitch::env_on("LARP_WORLD_LOAD_HIGH_CAP"))
}

/// The most creations the world's load marks to keep, for the Windows commit
/// headroom when the menu's hold ended: the cap of the first of
/// [`WORLD_LOAD_TIERS`] it reaches, else (or unread) [`WORLD_LOAD_FLOOR`].
fn world_load_cap(
    headroom_bytes: Option<u64>,
    phys: Option<crate::host::PhysicalMemory>,
    high_cap: bool,
) -> usize {
    let Some(headroom) = headroom_bytes else {
        return WORLD_LOAD_FLOOR;
    };
    let (total_phys, avail_phys) = phys.map_or((0, 0), |m| (m.total_bytes, m.available_bytes));
    WORLD_LOAD_TIERS
        .iter()
        .find(|tier| {
            (tier.cap <= 1024 || high_cap)
                && headroom >= tier.min_commit_headroom
                && total_phys >= tier.min_total_phys
                && avail_phys >= tier.min_avail_phys
        })
        .map_or(WORLD_LOAD_FLOOR, |tier| tier.cap)
}

/// [`world_load_cap`] as read when the hold ended ([`note_hold_ended`]); the
/// floor until then.
static WORLD_LOAD_CAP: AtomicUsize = AtomicUsize::new(WORLD_LOAD_FLOOR);

/// Outstanding world-load reservations, including pipelines already
/// retained: with `LARP_WORLD_PIPE_SERIAL` a place is returned by
/// [`Pending::publish`] or [`Pending::release_if_unasked`] when a make
/// fails or is released under the commit guard, so the count is places
/// in use, not places ever taken (off: places ever taken).
static WORLD_LOAD_MARKED: AtomicU64 = AtomicU64::new(0);

/// Whether one more creation in the world's load may be marked to keep: not
/// past [`WORLD_LOAD_CAP`], and not once Windows commit headroom is low (the
/// same 4 GiB floor that pauses drawn-pipeline retention).
fn world_load_admits(p: &Pending) -> bool {
    if p.world.load(Ordering::Relaxed) {
        return true;
    }
    let cap = WORLD_LOAD_CAP.load(Ordering::Relaxed);
    let marked = WORLD_LOAD_MARKED.load(Ordering::Relaxed);
    if world_load_reads_commit(marked, cap, commit_load_fast()) {
        refresh_drawn_commit_guard();
    }
    if !world_load_may_mark(marked, cap, DRAWN_COMMIT_LOW.load(Ordering::Relaxed)) {
        return false;
    }
    take_world_load_place(&WORLD_LOAD_MARKED, cap)
}

/// Reserves one retention place per unfinished creation, under the same
/// lock as a worker deciding to release it (`LARP_WORLD_PIPE_SERIAL`, on
/// unless `0`/`off`; from larpcity/larp PR #6886, ExzoTikStyle,
/// GPL-3.0-or-later). `made`, the world flag, the commit guard and the cap
/// are re-checked atomically under QUEUE, so concurrent creations of the
/// same `Arc<Pending>` claim at most one place and a late world-load mark
/// cannot be dropped from a stale sample. The sampling stride is the
/// #6845 reading ([`world_load_reads_commit`] with [`commit_load_fast`]),
/// kept: with the fast path off it samples at every stride multiple, cap
/// or not. The pre-#6886 path is [`world_load_admits`] above, used with
/// the serialization off.
fn mark_for_world_load(p: &Pending) {
    if p.made.get().is_some() {
        return;
    }
    // Only contenders for a sampling stride serialize here. Hold SAMPLE
    // through admission so a waiter sees the new count before deciding to
    // poll again. Lock order: SAMPLE then GUARD_REFRESH (inside the
    // refresh), released before QUEUE is taken.
    static SAMPLE: Mutex<()> = Mutex::new(());
    let needs_sample = || {
        !p.world.load(Ordering::Relaxed)
            && world_load_reads_commit(
                WORLD_LOAD_MARKED.load(Ordering::Relaxed),
                WORLD_LOAD_CAP.load(Ordering::Relaxed),
                commit_load_fast(),
            )
    };
    loop {
        let sample_guard = needs_sample().then(|| SAMPLE.lock().unwrap_or_else(|e| e.into_inner()));
        let sampled = sample_guard.is_some() && p.made.get().is_none() && needs_sample();
        if sampled {
            refresh_drawn_commit_guard();
        }
        let _queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
        if p.made.get().is_some() || p.world.load(Ordering::Relaxed) {
            return;
        }
        let cap = WORLD_LOAD_CAP.load(Ordering::Relaxed);
        let marked = WORLD_LOAD_MARKED.load(Ordering::Relaxed);
        if !sampled && world_load_reads_commit(marked, cap, commit_load_fast()) {
            // A reservation or refund reached a stride while we waited.
            // Drop QUEUE (and SAMPLE) before taking either sampling lock
            // or calling the OS.
            continue;
        }
        if world_load_may_mark(marked, cap, DRAWN_COMMIT_LOW.load(Ordering::Relaxed)) {
            WORLD_LOAD_MARKED.fetch_add(1, Ordering::Relaxed);
            p.world.store(true, Ordering::Relaxed);
        }
        return;
    }
}

/// Whether [`world_load_admits`] reads the commit guard first. On the
/// fast path (`LARP_COMMIT_LOAD_FAST`, from larpcity/larp PR #6845 by
/// SergeAx, GPL-3.0-or-later): at every [`DRAWN_COMMIT_CHECK_STRIDE`]th
/// place, and not once the cap is reached, where the count stands still
/// and every creation would otherwise read it under `GUARD_REFRESH` one
/// at a time. Off: the old reading, every stride multiple whatever the
/// cap.
fn world_load_reads_commit(marked: u64, cap: usize, fast: bool) -> bool {
    marked.is_multiple_of(DRAWN_COMMIT_CHECK_STRIDE) && (!fast || under_world_load_cap(marked, cap))
}

/// Counts one more creation in `marked` if that leaves it within `cap`,
/// and says whether it did: the count never passes the cap.
fn take_world_load_place(marked: &AtomicU64, cap: usize) -> bool {
    marked
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| under_world_load_cap(n, cap).then_some(n + 1))
        .is_ok()
}

/// [`world_load_admits`] for `marked` creations so far, the cap and the
/// commit guard.
fn world_load_may_mark(marked: u64, cap: usize, commit_low: bool) -> bool {
    kept_under_commit_guard(under_world_load_cap(marked, cap), commit_low)
}

/// Whether `marked` creations so far leave room for one more under `cap`.
fn under_world_load_cap(marked: u64, cap: usize) -> bool {
    usize::try_from(marked).is_ok_and(|marked| marked < cap)
}

/// Whether world-load pipeline reservations are serialized under QUEUE
/// (`LARP_WORLD_PIPE_SERIAL`, on unless `0`/`off`; from larpcity/larp PR
/// #6886, ExzoTikStyle, GPL-3.0-or-later): place reservation
/// ([`mark_for_world_load`]) and worker completion release
/// ([`Pending::release_if_unasked`]) re-check `made`, the world flag, the
/// commit guard and the cap atomically under the same lock, and a failed
/// or low-commit release returns the place ([`Pending::publish`],
/// [`Queue::return_world_place`]). Off: the old racy mark in [`created`]
/// through [`world_load_admits`] and the plain release check.
fn world_pipe_serial() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::portswitch::env_on("LARP_WORLD_PIPE_SERIAL"))
}

/// `LARP_KEEP_WORLD_LOAD` (on unless `0` or `off`) keeps the pipelines made
/// for the world's load.
fn keep_world_load() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::portswitch::env_on("LARP_KEEP_WORLD_LOAD"))
}

/// The detour of the title's render-phase build is placed
/// ([`render_phases_hooked`]): only then does [`wait_until_all_made`] run,
/// so only then can [`PHASES_DONE`] close the world-load window.
static PHASES_HOOKED: AtomicBool = AtomicBool::new(false);

/// When (host ms) the menu's hold ended; 0 while it has not.
static HOLD_ENDED_MS: AtomicU64 = AtomicU64::new(0);

/// The longest the world-load window stays open after the hold, in case the
/// render phases are never built (a title left at its menu).
const WORLD_LOAD_WINDOW_MS: u64 = 600_000;

/// The menu's hold ended: sets the world load's cap for the commit headroom
/// now ([`world_load_cap`]) and opens the world-load window
/// ([`in_world_load`]). Neither unless `LARP_KEEP_WORLD_LOAD` is on.
fn note_hold_ended() {
    if keep_world_load() {
        let cap = world_load_cap(
            SystemCommit::sample().map(|c| c.headroom()),
            crate::host::physical_memory(),
            world_load_high_cap(),
        );
        WORLD_LOAD_CAP.store(cap, Ordering::Relaxed);
        HOLD_ENDED_MS.store(crate::host::now_ms().max(1), Ordering::Relaxed);
    }
}

/// Called when the detour of the title's render-phase build is placed.
pub(crate) fn render_phases_hooked() {
    PHASES_HOOKED.store(true, Ordering::Relaxed);
}

/// Whether a creation now falls in the world's load: the render-phase
/// detour is placed, the hold is over, the phases are not built yet, and
/// the hold ended less than [`WORLD_LOAD_WINDOW_MS`] ago. Without the
/// detour nothing would close the window, so it never opens.
fn in_world_load(hooked: bool, hold: bool, phases_done: bool, hold_ended_ms: u64, now_ms: u64) -> bool {
    hooked && !hold && !phases_done && hold_ended_ms != 0 && now_ms.saturating_sub(hold_ended_ms) < WORLD_LOAD_WINDOW_MS
}

/// The title's render phases are built ([`wait_until_all_made`] returned):
/// its creations from then are in play.
static PHASES_DONE: AtomicBool = AtomicBool::new(false);

/// Queues every pipeline the list of earlier runs names
/// (`super::created`), on a thread of its own, and starts the progress
/// ([`progress`]). The title creates its first pipelines in its first
/// seconds, before its menu; from then the workers have the whole set, the
/// second batch included, which the title itself creates only when its
/// world loads.
///
/// Prewarm quad mask variants ([`Pending::quad_of`]) only for pipeline
/// keys a previous draw requested. Many pipelines share render targets
/// with fading draws but never use the mask. A first request for a new
/// variant is handled by [`ready`], including its usual cache lookup.
fn listed() {
    HOLD.store(waits(), Ordering::Relaxed);
    let spawned = std::thread::Builder::new().name("larp-pipelines-listed".into()).spawn(|| {
        let began = Instant::now();
        if warm() == Warm::Off {
            tracing::info!("pipelines: none of the listed ones made at the start (LARP_WARM=0)");
            LISTED_QUEUED.store(true, Ordering::Relaxed);
            return;
        }
        // Before any listed pipeline is queued: those it names with a blob on
        // disk are passed over undescribed (`Pending::make`).
        super::manifest::load();
        let mut catalog = super::created::Catalog::open();
        let mut resolve = catalog.resolver();
        let with_variant = super::created::keys(super::created::QUAD);
        let [mut listed_count, mut queued, mut variants, mut without_shader] = [0u64; 4];
        let mut process = |listed: super::created::Listed| {
            listed_count += 1;
            let shaders: Option<Vec<Arc<Shader>>> = listed
                .shaders
                .iter()
                .map(|(stage, hash)| resolve(stage, hash))
                .collect();
            let Some(shaders) = shaders else {
                without_shader += 1;
                return;
            };
            let p = shared(Pending::new(shaders, listed.graphics()));
            queue(&p, false);
            if !p.computes() && used_keys().is_some() && !p.used.load(Ordering::Relaxed) {
                // Not used by any run: made at its first draw.
                return;
            }
            queued += 1;
            if p.graphics.is_some() && with_variant.contains(p.key()) {
                queue(&shared(Pending::quad_of(&p)), false);
                variants += 1;
            }
        };
        // One cached recipe at a time: the decoded catalog is not kept in
        // memory (`super::created::visit_list`).
        super::created::visit_list(&mut process);
        tracing::info!(
            listed = listed_count,
            queued,
            warm = ?warm(),
            used_listed = used_keys().map_or(0, HashSet::len),
            quad_mask_variants = variants,
            without_a_stored_shader = without_shader,
            ms = began.elapsed().as_millis() as u64,
            "pipelines: those of the title's creations in earlier runs are queued"
        );
        LISTED_QUEUED.store(true, Ordering::Relaxed);
    });
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "pipelines: no thread to queue the listed ones");
        LISTED_QUEUED.store(true, Ordering::Relaxed);
    }
    progress();
}

/// GIMZZY: whether the title waits for the pipelines (`LARP_PIPELINE_WAIT=0`: no,
/// they are made while it plays).
fn waits() -> bool {
    static WAITS: OnceLock<bool> = OnceLock::new();
    *WAITS.get_or_init(|| std::env::var_os("LARP_PIPELINE_WAIT").is_none_or(|v| v != "0"))
}

/// GIMZZY: with at most this many left and none finished for [`STUCK_AFTER`], the
/// title is no longer made to wait for them (a compile that does not end).
const STUCK_LEFT: u64 = 16;
const STUCK_AFTER: Duration = Duration::from_secs(90);

/// `LARP_PIPELINE_STUCK_S` (seconds, default 180; `0` or `off` restores the
/// rule above alone): with any number of pipelines still waiting and none
/// made for this long, the title is no longer made to wait for them, in
/// the start's wait and in the hold. The rule above covers only a handful
/// left; a longer list that stopped being made kept the title at its
/// loading screen for good. Source: VIctory Bogdy V2.2 (`BOGDY_PIPELINE_STUCK_S`).
fn stuck_any() -> Option<Duration> {
    static S: OnceLock<u64> = OnceLock::new();
    let s = *S.get_or_init(|| parse_stuck_s(std::env::var("LARP_PIPELINE_STUCK_S").ok().as_deref()));
    (s > 0).then(|| Duration::from_secs(s))
}

fn parse_stuck_s(raw: Option<&str>) -> u64 {
    match raw.map(str::trim) {
        None | Some("") => 180,
        Some(v) if v.eq_ignore_ascii_case("off") => 0,
        Some(v) => v.parse::<u64>().map_or(180, |s| if s == 0 { 0 } else { s.max(30) }),
    }
}

/// Whether `waiting` pipelines with none made for `quiet` are stuck: the
/// few-left rule, or [`stuck_any`] for any number.
fn is_stuck(waiting: u64, quiet: Duration, any: Option<Duration>) -> bool {
    waiting > 0 && ((waiting <= STUCK_LEFT && quiet >= STUCK_AFTER) || any.is_some_and(|d| quiet >= d))
}

#[cfg(test)]
mod stuck_tests {
    use super::*;

    #[test]
    fn parses_the_switch() {
        assert_eq!(parse_stuck_s(None), 180);
        assert_eq!(parse_stuck_s(Some("")), 180);
        assert_eq!(parse_stuck_s(Some("0")), 0);
        assert_eq!(parse_stuck_s(Some("OFF")), 0);
        assert_eq!(parse_stuck_s(Some("5")), 30);
        assert_eq!(parse_stuck_s(Some("240")), 240);
        assert_eq!(parse_stuck_s(Some("abc")), 180);
    }

    #[test]
    fn stuck_rules() {
        let s = Duration::from_secs;
        // Off: only the few-left rule.
        assert!(!is_stuck(100, s(1000), None));
        assert!(is_stuck(16, s(90), None));
        assert!(!is_stuck(16, s(89), None));
        assert!(!is_stuck(17, s(90), None));
        // On: any number, after the time.
        assert!(!is_stuck(100, s(179), Some(s(180))));
        assert!(is_stuck(100, s(180), Some(s(180))));
        // Nothing waiting is never stuck.
        assert!(!is_stuck(0, s(1000), Some(s(180))));
    }
}

/// Auto shortens a repeat start using the local history. A first start,
/// sparse history or explicitly resident full set keeps the full queue.
/// This only picks the starting set. The usual first-draw, world-load,
/// device, translation and blob identity checks remain in force.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Warm {
    Recent,
    Used,
    All,
    Off,
}

struct WarmPlan {
    mode: Warm,
    selected: Option<HashSet<String>>,
}

// Avoid treating a handful of menu requests from an aborted first launch
// as a useful world history. A player can still request "used" explicitly.
const HISTORY_FLOOR: usize = 1024;

fn history_key(key: &str) -> bool {
    key.len() == 32 && key.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn choose_warm(value: &str, all_resident: bool, history: impl FnOnce() -> HashSet<String>) -> WarmPlan {
    let (mode, selected) = match value.trim().to_ascii_lowercase().as_str() {
        "0" | "off" => (Warm::Off, None),
        "used" => (Warm::Used, Some(history())),
        "" | "auto" if !all_resident => {
            let mut keys = history();
            // A truncated or unrelated list must not qualify as a warm
            // history. The on-disk cache writes 128-bit lowercase hex keys.
            keys.retain(|k| history_key(k));
            if keys.len() < HISTORY_FLOOR {
                (Warm::All, None)
            } else {
                (Warm::Recent, Some(keys))
            }
        }
        _ => (Warm::All, None),
    };
    WarmPlan { mode, selected }
}

fn warm_plan() -> &'static WarmPlan {
    static PLAN: OnceLock<WarmPlan> = OnceLock::new();
    PLAN.get_or_init(|| {
        let value = std::env::var("LARP_WARM").unwrap_or_default();
        // Precompile, preload and explicit residency policies own the full
        // list. Never shorten an offline rebuild.
        let full = keep_graphics_pipelines() || !keep_drawn_pipelines_enabled();
        let mut plan = choose_warm(&value, full, || super::created::keys(super::created::USED));
        if plan.mode == Warm::Recent && let Some(keys) = plan.selected.as_mut() {
            // Last requested and actually drawn lists are not interchangeable.
            keys.extend(super::created::drawn().into_iter().filter(|k| history_key(k)));
        }
        plan
    })
}

fn warm() -> Warm {
    warm_plan().mode
}

fn retain_selected(mode: Warm, commit_low: bool) -> bool {
    mode != Warm::Recent || !commit_low
}

fn used_keys() -> Option<&'static HashSet<String>> {
    warm_plan().selected.as_ref()
}

#[test]
fn repeat_warmup_needs_history_respects_memory_and_leaves_overrides_alone() {
    let keys = |n: usize| (0..n).map(|k| format!("{k:032x}")).collect::<HashSet<_>>();
    for (value, expected) in [("0", Warm::Off), ("off", Warm::Off), ("all", Warm::All), ("other", Warm::All)] {
        let plan = choose_warm(value, false, || panic!("unnecessary history read"));
        assert_eq!(plan.mode, expected);
        assert!(plan.selected.is_none());
    }
    assert_eq!(choose_warm("", true, || panic!()).mode, Warm::All);
    assert_eq!(choose_warm("", false, || keys(HISTORY_FLOOR - 1)).mode, Warm::All);
    let mut partial = keys(HISTORY_FLOOR - 1);
    partial.extend(["a".repeat(31), "g".repeat(32), "0".repeat(33), "A".repeat(32)]);
    assert_eq!(choose_warm("auto", false, || partial).mode, Warm::All);
    assert_eq!(choose_warm("used", false, HashSet::new).mode, Warm::Used);
    let plan = choose_warm("auto", false, || keys(HISTORY_FLOOR));
    assert_eq!(plan.mode, Warm::Recent);
    assert_eq!(plan.selected.unwrap().len(), HISTORY_FLOOR);
    assert!(!retain_selected(Warm::Recent, true));
    assert!(retain_selected(Warm::Recent, false));
    assert!(retain_selected(Warm::Used, true));
}

/// Whether `p` is to be queued under the used list ([`used_keys`]), and
/// marks it used if so.
fn is_used(p: &Pending) -> bool {
    used_keys().is_none_or(|keys| {
        let used = keys.contains(&p.key);
        if used {
            p.used.store(true, Ordering::Relaxed);
        }
        used
    })
}

/// Whether [`listed`] has queued all it had.
static LISTED_QUEUED: AtomicBool = AtomicBool::new(false);

/// Whether the title is kept at its menu ([`holding_input`]).
static HOLD: AtomicBool = AtomicBool::new(false);

/// Whether the title gets no input yet: from its first creation of a
/// pipeline until the workers' queue has been empty for [`HOLD_EMPTY`]
/// with the listed pipelines queued. The title's menu shows and its world
/// does not start; the menu's own first batch is created within 4 s of
/// the first creation (58,003 graphics pipelines), far
/// faster than the workers make it, so a queue that long empty has no
/// more coming before a button is pressed. Held once: the pipelines the title creates
/// later (the second batch of a first run, with no list; tens in play)
/// are made beside the title.
pub fn holding_input() -> bool {
    HOLD.load(Ordering::Relaxed)
}

const HOLD_EMPTY: Duration = Duration::from_secs(3);

/// Whether the title stands in [`wait_until_all_made`] (its watchdog is
/// fed meanwhile, [`feeder`]).
static AT_PHASES: AtomicBool = AtomicBool::new(false);

/// The render-phase fence is over and the driver cache's startup warm still
/// runs ([`wait_until_all_made`]): the watchdog is fed meanwhile.
static WARMING_CACHE: AtomicBool = AtomicBool::new(false);

// The render-phase fence has cleared AT_PHASES and the queue can be
// empty. Keep feeding through the first clamp creation on every schedule.
fn startup_hold(adaptive: bool, warm: impl FnOnce(), clamp: impl FnOnce()) {
    struct Warming;
    impl Drop for Warming {
        fn drop(&mut self) {
            WARMING_CACHE.store(false, Ordering::Relaxed);
        }
    }
    feeder();
    WARMING_CACHE.store(true, Ordering::Relaxed);
    let _warming = Warming;
    if adaptive {
        warm();
    }
    // The clamp's OnceLock also covers a successful warm on the probe worker.
    clamp();
}

/// Returns when no pipeline is queued or being made: called on the
/// title's thread where the title itself waits for all its pipeline jobs,
/// at the end of the routine that builds its render phases
/// (`frame_render_phases_create`).
/// That routine's constructors create the
/// title's second batch, some 23,500 pipelines, after the start is
/// pressed, and then wait with no limit for the console's compiles; here
/// a creation returns at once, so that wait is over at once and the world
/// started 23 s later with the batch still being made. In a run whose
/// list named the batch ([`listed`]) the queue is empty by then, and this
/// returns at once; in a first run the title stands on its loading screen
/// until the batch is made, the count at the top ([`progress`]).
pub fn wait_until_all_made() {
    if !waits() {
        // LARP_PIPELINE_WAIT=0 keeps the old early path: no render-phase
        // fence, cache warm/startup hold or post-pipeline settle.
        // Shiraz 2.7 (VODKA 0.9.0-rc.4): even with no wait, apply it once
        // the title's phases are created.
        if let Some(h) = crate::host::host() {
            crate::host::apply_background_mode(h);
        }
        return;
    }
    let began = Instant::now();
    let waiting = WAITING.load(Ordering::Relaxed);
    feeder();
    AT_PHASES.store(true, Ordering::Relaxed);
    let mut last = (FINISHED.load(Ordering::Relaxed), Instant::now());
    while WAITING.load(Ordering::Relaxed) > 0 {
        std::thread::sleep(Duration::from_millis(50));
        let now = FINISHED.load(Ordering::Relaxed);
        if now != last.0 {
            last = (now, Instant::now());
        } else if is_stuck(WAITING.load(Ordering::Relaxed), last.1.elapsed(), stuck_any()) {
            tracing::warn!(left = WAITING.load(Ordering::Relaxed), "pipelines: stuck, the title goes on without them");
            break;
        }
    }
    AT_PHASES.store(false, Ordering::Relaxed);
    PHASES_DONE.store(true, Ordering::Relaxed);
    // Shiraz 2.7 (VODKA 0.9.0-rc.4): after the drain, so a quick start that
    // leaves pipelines to make in the world applies it too.
    if let Some(h) = crate::host::host() {
        crate::host::apply_background_mode(h);
    }
    tracing::info!(
        queued_at_its_start = waiting,
        ms = began.elapsed().as_millis() as u64,
        "pipelines: the title's render phases are built, it was held until every queued pipeline was made"
    );
    if keep_world_load() {
        tracing::info!(
            world_load_kept = WORLD_LOAD_KEPT.load(Ordering::Relaxed),
            world_load_marked = WORLD_LOAD_MARKED.load(Ordering::Relaxed),
            world_load_cap = WORLD_LOAD_CAP.load(Ordering::Relaxed),
            "pipelines: the world's load is over, no more of its pipelines are marked to keep (LARP_KEEP_WORLD_LOAD=0 to disable)"
        );
    }
    // The render-phase fence has cleared AT_PHASES and the queue can be
    // empty. Keep feeding through the cache scan and the first creation of
    // the indirect clamp; the clamp is made once even when the cache warm is
    // disabled or skipped.
    startup_hold(
        crate::drivercache::adaptive(),
        || crate::drivercache::warm_at_startup(|| crate::indirect::own_pipeline().is_some()),
        || {
            let _ = crate::indirect::own_pipeline();
        },
    );
    if WAITING.load(Ordering::Relaxed) == 0 {
        crate::drivercache::settle_after_pipelines();
    }
}

/// Pipelines made of those ever queued (by workers and by title threads).
static FINISHED: AtomicU64 = AtomicU64::new(0);

/// One left the queue made.
fn finished() {
    FINISHED.fetch_add(1, Ordering::Relaxed);
    if WAITING.fetch_sub(1, Ordering::Relaxed) == 1 {
        say_drained();
    }
}

/// `LARP_HIDE_PIPELINE_BANNER=1` (off unless `1`, `on`, `true` or `yes`; vodka v0.5.5, #223): the
/// "Compiling pipelines" banner across the top of the picture is not shown; holding the title at
/// its menu and the background compiling go on as before. Read once.
fn hide_pipeline_banner() -> bool {
    static HIDE: OnceLock<bool> = OnceLock::new();
    *HIDE.get_or_init(|| parse_hide_banner(std::env::var("LARP_HIDE_PIPELINE_BANNER").ok().as_deref()))
}

fn parse_hide_banner(value: Option<&str>) -> bool {
    value.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"))
}

/// A batch smaller than this after the hold is not shown: a handful made in
/// play would flash the bar.
const SHOWN_FROM: u64 = 10;

/// Whether the progress banner should be shown or refreshed: `shown` is the
/// last count drawn and `dismissed` is the finished count at which the stuck
/// watchdog hid it until another pipeline finishes.
fn progress_banner_wanted(
    hide: bool,
    hold: bool,
    of: u64,
    shown: Option<(u64, u64)>,
    screen: (u64, u64),
    dismissed: Option<u64>,
    finished: u64,
) -> bool {
    !hide && (hold || of >= SHOWN_FROM) && shown != Some(screen) && (hold || dismissed != Some(finished))
}

/// Starts the thread that shows the queue's progress across the top of
/// the picture while pipelines are being made, a bar and "made / of" for
/// the batch since the queue was last empty (while the title is held, and
/// later for a batch of [`SHOWN_FROM`] or more), and that ends the hold.
fn progress() {
    let spawned = std::thread::Builder::new().name("larp-pipelines-progress".into()).spawn(|| {
        // What was finished when the batch began, and since when the queue is empty.
        let mut batch_from = FINISHED.load(Ordering::Relaxed);
        let mut empty_since: Option<Instant> = None;
        let mut shown: Option<(u64, u64)> = None;
        let mut dismissed: Option<u64> = None;
        let mut last = (0, Instant::now());
        let mut last_commit_sample = Instant::now();
        let mut commit_warning_active = false;
        loop {
            std::thread::sleep(Duration::from_millis(250));
            let resumes = commit_guard_resumes();
            if (if resumes {
                commit_sample_wanted(keep_graphics_pipelines(), keep_drawn_pipelines_enabled(), DRAWN_COMMIT_LOW.load(Ordering::Relaxed))
            } else {
                keep_graphics_pipelines() || keep_drawn_pipelines_enabled()
            }) && last_commit_sample.elapsed() >= COMMIT_SAMPLE_INTERVAL
            {
                last_commit_sample = Instant::now();
                let _one = GUARD_REFRESH.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(commit) = SystemCommit::sample() {
                    if keep_graphics_pipelines() {
                        let low = commit.headroom() < LOW_COMMIT_HEADROOM_BYTES;
                        if low && !commit_warning_active {
                            commit.report(LOW_COMMIT_HEADROOM_BYTES, "running");
                        }
                        commit_warning_active = low;
                    }
                    if resumes {
                        // Every sample, not only a low one: a pause ends once
                        // the headroom is back.
                        if keep_drawn_pipelines_enabled() || DRAWN_COMMIT_LOW.load(Ordering::Relaxed) {
                            apply_drawn_commit_guard(&commit);
                        }
                    } else if keep_drawn_pipelines_enabled() && drawn_commit_headroom_low(commit.headroom()) {
                        apply_drawn_commit_guard(&commit);
                    }
                }
            }
            let waiting = WAITING.load(Ordering::Relaxed);
            let finished = FINISHED.load(Ordering::Relaxed);
            if finished != last.0 {
                last = (finished, Instant::now());
            } else if HOLD.load(Ordering::Relaxed) && is_stuck(waiting, last.1.elapsed(), stuck_any()) {
                HOLD.store(false, Ordering::Relaxed);
                // A worker can remain inside a driver compile that never returns:
                // hide the banner and leave it hidden until another pipeline finishes.
                if shown.take().is_some() {
                    crate::overlay::hide_top();
                }
                dismissed = Some(finished);
                tracing::warn!(left = waiting, "pipelines: stuck, the title gets its input without them");
            }
            let made = FINISHED.load(Ordering::Relaxed).saturating_sub(batch_from);
            let of = made + waiting;
            let hold = HOLD.load(Ordering::Relaxed);
            if waiting == 0 {
                let since = *empty_since.get_or_insert_with(Instant::now);
                if hold && LISTED_QUEUED.load(Ordering::Relaxed) && since.elapsed() >= HOLD_EMPTY {
                    note_hold_ended();
                    HOLD.store(false, Ordering::Relaxed);
                    tracing::info!(
                        made,
                        skipped_with_blob = super::blobs::PASSED_OVER.load(Ordering::Relaxed),
                        manifest_skipped = super::manifest::SKIPPED.load(Ordering::Relaxed),
                        "pipelines: every queued one is made, the title gets its input"
                    );
                    if preload_asked(std::env::var("LARP_PRELOAD").ok().as_deref()) {
                        preload_done(made);
                    }
                }
                if !HOLD.load(Ordering::Relaxed) {
                    batch_from = FINISHED.load(Ordering::Relaxed);
                    if shown.take().is_some() {
                        crate::overlay::hide_top();
                    }
                    continue;
                }
            } else {
                empty_since = None;
            }
            if progress_banner_wanted(
                hide_pipeline_banner(),
                hold,
                of,
                shown,
                (made, of),
                dismissed,
                finished,
            ) {
                shown = Some((made, of));
                crate::overlay::show_at_top(progress_panel(made, of));
            }
        }
    });
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "pipelines: no thread for their progress, the title is not held at its menu");
        note_hold_ended();
        HOLD.store(false, Ordering::Relaxed);
    }
}

/// The progress panel: the count, and a bar under it.
fn progress_panel(made: u64, of: u64) -> crate::overlay::Panel {
    use crate::overlay::{Band, Panel, Row, Span, Tone};
    const COLUMNS: u16 = 40;
    let count = format!("{made} / {of}");
    let filled = if of == 0 { u16::MAX } else { (made * u64::from(u16::MAX) / of) as u16 };
    Panel {
        columns: COLUMNS,
        rows: vec![
            Row {
                band: Band::Plain,
                spans: vec![
                    Span { column: 0, text: "Compiling pipelines".into(), tone: Tone::Text },
                    Span { column: COLUMNS - count.len() as u16, text: count, tone: Tone::Value },
                ],
            },
            Row { band: Band::Meter { parts: vec![(filled, [120, 170, 255])], mark: None, thick: 4 }, spans: Vec::new() },
        ],
    }
}

/// Title pipelines created (with shaders): graphics and mesh, compute.
static CREATED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// The frame a wait budget belongs to (none before the first wait) and what
/// was waited of it, or is taken by a thread waiting now.
type FrameSpent = (Option<u64>, Duration);

/// `LARP_PIPELINE_BUDGET_NEWEST=1` (off by default): the frame's wait budget
/// belongs to the newest frame seen, and a thread still recording an older
/// frame takes none of it. Off, a frame other than the one the count holds
/// resets it, so a late thread of the frame before got a whole budget and
/// the next thread of the frame after gave itself another, each waiting up
/// to the half second in turn (larp-xmem 0888b8d). On, the budget only ever
/// shrinks within a frame: fewer waits, and a draw or dispatch may be dropped
/// instead of waited for, which is why it is opted in and compared.
fn newest_frame_budget() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_PIPELINE_BUDGET_NEWEST").as_deref().map(str::trim) == Ok("1"))
}

/// Waits for `p` while frame `frame` has budget left ([`WAIT_BUDGET`]).
///
/// The frame's budget is one for all threads together: a thread that
/// waits takes what is left of it and gives back what it did not use.
/// Counted only when a wait had ended, the budget was one per thread: each
/// of the title's five recording threads began its first wait of a frame
/// with nothing counted yet and waited the whole half second, 2.5 s of
/// waiting in every frame in which pipelines were being made (several runs:
/// "2504 ms waiting for pipelines" in each such frame).
///
/// `f` with what is left of frame `frame`'s `budget` (counted in
/// `spent_lock`), if anything is; what `f` did not use of it is given back.
/// `newest` selects the budget's owner ([`newest_frame_budget`]): the newest
/// frame seen, or the frame that asked last.
fn run_with_frame_budget(
    spent_lock: &Mutex<FrameSpent>,
    budget: Duration,
    newest: bool,
    frame: u64,
    f: impl FnOnce(Duration),
) {
    let left = {
        let mut spent = spent_lock.lock().unwrap_or_else(|e| e.into_inner());
        if !newest {
            if spent.0 != Some(frame) {
                *spent = (Some(frame), Duration::ZERO);
            }
            let left = budget.saturating_sub(spent.1);
            spent.1 += left;
            left
        } else if let Some(held) = spent.0 && frame < held {
            Duration::ZERO
        } else if spent.0 == Some(frame) {
            let left = budget.saturating_sub(spent.1);
            spent.1 += left;
            left
        } else {
            // No frame yet, or a newer one: its budget begins, taken whole.
            *spent = (Some(frame), budget);
            budget
        }
    };
    if left.is_zero() {
        return;
    }
    let started = Instant::now();
    f(left);
    let waited = started.elapsed().min(left);
    {
        let mut spent = spent_lock.lock().unwrap_or_else(|e| e.into_inner());
        // A frame that began meanwhile has its own budget.
        if spent.0 == Some(frame) {
            spent.1 = spent.1.saturating_sub(left - waited);
        }
    }
    #[cfg(feature = "diagnostics")]
    crate::copystat::add(
        crate::copystat::C::PipelineWaitUs,
        started.elapsed().as_micros() as u64,
    );
}

fn wait(p: &Pending, frame: u64) {
    let _zone = larp_tracy::zone!("pipeline: wait in the frame's budget");
    // The frame the budget belongs to, and what was waited of it (or is
    // taken by a thread waiting now).
    static SPENT: Mutex<FrameSpent> = Mutex::new((None, Duration::ZERO));
    run_with_frame_budget(&SPENT, WAIT_BUDGET, newest_frame_budget(), frame, |left| {
        // (A graphics pipeline takes a driver well under the budget mostly;
        // one made here can take longer, and the frame's budget is spent then.)
        if !p.computes() && claim(p) {
            make_here(p);
        } else {
            until_made(p, left);
        }
    });
}

/// Waits up to `budget` per title frame (shared across all threads) for a
/// worker to finish `p`, never calling `make_here()` on the title thread.
fn wait_budgeted(p: &Pending, frame: u64, budget: Duration) {
    let _zone = larp_tracy::zone!("pipeline: budgeted worker wait");
    static SPENT: Mutex<FrameSpent> = Mutex::new((None, Duration::ZERO));
    run_with_frame_budget(&SPENT, budget, newest_frame_budget(), frame, |left| {
        until_made(p, left);
    });
}

/// Where a pipeline stands with the makers.
const NOT_QUEUED: u8 = 0;
/// Listed, or created by the title, and asked for by nothing yet.
const QUEUED: u8 = 1;
/// A draw or dispatch asks for it now ([`ready`]): ahead of the queued.
const REQUESTED: u8 = 2;
const MAKING: u8 = 3;

/// How far into the queued lane [`Queue::pop`] looks for a pipeline
/// whose new shaders no other worker is compiling: a material's variants
/// run to more than 64 in the world's load (a model of the queue over its
/// 22,882 pipelines left 441 such starts at 64, 4 at 256).
const GRAPHICS_SCAN: usize = 256;

struct Queue {
    queued: VecDeque<Arc<Pending>>,
    requested: VecDeque<Arc<Pending>>,
    /// Every shader a popped pipeline had ([`Pending::stage_keys`]): the
    /// first pipeline with one has the driver compile it.
    started: BTreeSet<usize>,
    /// Of those, the ones the first pipeline is still being made with, and
    /// by which worker: until that worker pops again ([`Queue::done`]).
    compiling: Vec<(usize, usize)>,
}

impl Queue {
    /// Returns `p`'s world-load reservation, if it holds one. Called with
    /// QUEUE held, so a place is returned at most once.
    fn return_world_place(&self, p: &Pending) {
        if p.world.load(Ordering::Relaxed) {
            p.world.store(false, Ordering::Relaxed);
            WORLD_LOAD_MARKED.fetch_sub(1, Ordering::Relaxed);
        }
    }

    const fn new() -> Self {
        Self {
            queued: VecDeque::new(),
            requested: VecDeque::new(),
            started: BTreeSet::new(),
            compiling: Vec::new(),
        }
    }

    /// Worker `worker` made what it popped last (or stands idle).
    fn done(&mut self, worker: usize) {
        self.compiling.retain(|&(w, _)| w != worker);
    }

    /// Queues a pipeline, or puts a queued one among those asked for.
    /// Returns whether it is new to the queue, or `None` if nothing changed.
    fn push(&mut self, p: &Arc<Pending>, priority: u8) -> Option<bool> {
        let prev = p.queue_state.load(Ordering::Relaxed);
        if prev >= priority {
            return None;
        }
        p.queue_state.store(priority, Ordering::Relaxed);
        if priority == REQUESTED {
            self.requested.push_back(p.clone());
        } else {
            self.queued.push_back(p.clone());
        }
        Some(prev == NOT_QUEUED)
    }

    /// The next pipeline for worker `worker` to make, marked as being made
    /// by it ([`MAKING`]) under the queue's lock.
    fn pop(&mut self, worker: usize) -> Option<Arc<Pending>> {
        self.done(worker);
        // A requested entry can have been claimed by a title thread ([`claim`]).
        let requested = std::iter::from_fn(|| self.requested.pop_front())
            .find(|p| p.queue_state.load(Ordering::Relaxed) == REQUESTED);
        let p = requested.or_else(|| self.pop_queued())?;
        for key in p.stage_keys() {
            if self.started.insert(key) {
                self.compiling.push((worker, key));
            }
        }
        p.queue_state.store(MAKING, Ordering::Relaxed);
        Some(p)
    }

    /// The first queued pipeline none of whose shaders another worker is
    /// compiling for the first time, within [`GRAPHICS_SCAN`] of the
    /// front; else the front one. (Darner keeps compute pipelines in a lane
    /// of their own ahead of this one; ours are queued here too, so this
    /// covers both.) The host driver compiles each new shader at the
    /// pipeline it first comes with and reuses it whatever the partner or
    /// state (NVIDIA, cold cache: 5.0 s for a pipeline with a new mesh and
    /// pixel shader, 37 ms with both compiled), and the title creates a
    /// material's variants one after another. Taken in order, 12 workers
    /// started 5,943 of the world load's 22,882 pipelines while one of their
    /// shaders was being compiled elsewhere, and the driver compiled it
    /// again: 8,354 s of process time; 7 such starts and 7,164 s (-14 %)
    /// with this (2,000 of them: 1,151-1,177 s against 856-907 s).
    /// Only the order changes, never what is made.
    fn pop_queued(&mut self) -> Option<Arc<Pending>> {
        // A queued entry can have been asked for since, and claimed.
        while self.queued.front().is_some_and(|p| p.queue_state.load(Ordering::Relaxed) != QUEUED) {
            self.queued.pop_front();
        }
        let compiling = &self.compiling;
        let at = if compiling.is_empty() {
            0
        } else {
            self.queued
                .iter()
                .take(GRAPHICS_SCAN)
                .position(|p| {
                    p.queue_state.load(Ordering::Relaxed) == QUEUED
                        && !p.stage_keys().any(|k| compiling.iter().any(|&(_, c)| c == k))
                })
                .unwrap_or(0)
        };
        self.queued.remove(at)
    }
}

static QUEUE: Mutex<Queue> = Mutex::new(Queue::new());
static AVAILABLE: Condvar = Condvar::new();

/// Queues `p`, or puts it ahead of the queued for a draw that asks. Queue
/// changes and worker claims happen under the same lock.
fn start(p: &Arc<Pending>, priority: u8) {
    // An ask looks under the lock ([`Queue::push`]): a worker may be about
    // to release the pipeline it is making ([`Pending::make`]).
    if priority != REQUESTED && p.queue_state.load(Ordering::Relaxed) >= priority {
        return;
    }
    if !workers() {
        if p.queue_state.swap(MAKING, Ordering::Relaxed) == NOT_QUEUED {
            p.make();
        }
        return;
    }
    let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(new) = queue.push(p, priority) {
        if new {
            PEAK.fetch_max(WAITING.fetch_add(1, Ordering::Relaxed) + 1, Ordering::Relaxed);
        }
        AVAILABLE.notify_one();
    }
}

fn next(worker: usize) -> Arc<Pending> {
    let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        if let Some(p) = queue.pop(worker) {
            return p;
        }
        queue = AVAILABLE.wait(queue).unwrap_or_else(|e| e.into_inner());
    }
}

/// How many workers make pipelines: three quarters of the logical
/// processors the process may run on ([`crate::cpus`]), 2 to
/// 24. A worker is busy for the whole of a compile (the driver's compiler
/// runs on the calling thread), and the whole set is
/// made while the title stands at its menu ([`holding_input`]), where it
/// has little to do itself. On a 32-thread PC (16 cores) the
/// driver's compiles run side by side, at a cost each: the 176 compute
/// pipelines over 0.2 s that one run made one or two at a time took 344 s
/// there, 427 s with eight in flight (1.24 times as long each)
/// and 710 s with 24 (an offline warm of that time on an empty cache, our
/// translation on the same threads, 2.06 times): 8 / 1.24 = 6.5 and
/// 24 / 2.06 = 11.7 compiles' worth at once. Offline, 32 threads made the
/// 83,579 listed pipelines anew in 253 s.
fn worker_count() -> usize {
    // `LARP_PRELOAD_THREADS` (a count or low/medium/high/max of the process's processors)
    // wins; else the pool's size from `cpus` (`LARP_THREADS_AUTO`).
    let logical = crate::cpus::usable();
    let auto = || crate::cpus::threads(crate::cpus::Pool::Pipelines);
    let env_val = std::env::var("LARP_PRELOAD_THREADS")
        .or_else(|_| std::env::var("LARP_PRELOAD_CPU"))
        .ok();
    // `LARP_PIPELINE_WORKERS=<n>` (1..=24; from vodka 5120b1b): a plain count, used only
    // where `LARP_PRELOAD_THREADS` / `LARP_PRELOAD_CPU` gave none.
    let env_val = env_val.or_else(|| pipeline_workers_override(std::env::var("LARP_PIPELINE_WORKERS").ok().as_deref()));
    let workers = match env_val.as_deref().map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("low") => (logical / 4).max(1),
        Some("medium" | "med") => (logical / 2).max(2),
        Some("high") => (logical * 3 / 4).clamp(2, 24),
        Some("max" | "full") => logical.clamp(2, 32),
        Some(n) => n.parse::<usize>().ok().map(|v| v.clamp(1, 32)).unwrap_or_else(auto),
        None => auto(),
    };
    tracing::info!(workers, "host pipeline workers: started");
    workers
}

/// `LARP_PIPELINE_WORKERS`'s value as a worker count (1..=24) in text, or `None`.
fn pipeline_workers_override(value: Option<&str>) -> Option<String> {
    value?.trim().parse::<usize>().ok().map(|n| n.clamp(1, 24).to_string())
}

/// `LARP_COMMIT_THROTTLE` (default on; `0`/`off` gives the old behaviour): see
/// [`wait_for_commit_headroom`].
fn commit_throttle_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = !std::env::var("LARP_COMMIT_THROTTLE")
            .is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"));
        crate::said_switch("LARP_COMMIT_THROTTLE", on, "pipelines: bulk compile pauses under 4 GiB commit headroom")
    })
}

/// Memory headroom thresholds for the bulk compile throttle
/// ([`wait_for_commit_headroom`]): extra workers pause while Windows commit
/// headroom is under `commit_low` (resuming at `commit_resume`) or, with
/// `LARP_RAM_GUARD`, free physical RAM is under `ram_low` (resuming at
/// `ram_resume`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BulkThresholds {
    commit_low: u64,
    commit_resume: u64,
    ram_low: u64,
    ram_resume: u64,
}

const BULK_DEFAULT: BulkThresholds = BulkThresholds {
    commit_low: 4 << 30,
    commit_resume: 6 << 30,
    ram_low: 2 << 30,
    ram_resume: 3 << 30,
};

/// On 16 GiB PCs the title and Windows leave about 1-2 GiB of free physical
/// RAM during startup, so the default thresholds held the startup pipeline
/// queue to two workers and the title waited minutes for it. Halve them
/// there: commit headroom is still several GiB and the workers' memory can
/// be paged (VODKA PR #2915, skuza-oss/vodka, GPL-3.0-or-later).
const BULK_16G: BulkThresholds = BulkThresholds {
    commit_low: 2 << 30,
    commit_resume: 3 << 30,
    ram_low: 1 << 30,
    ram_resume: 1536 << 20,
};

/// Whether a host with `total_bytes` of installed physical RAM takes the
/// halved thresholds: at most 16 GiB (a 16 GiB PC reports a little under).
fn bulk_16g_applies(total_bytes: Option<u64>) -> bool {
    total_bytes.is_some_and(|n| n > 0 && (n >> 30) <= 16)
}

/// The thresholds for a host: halved on a <=16 GiB host when the switch is on.
fn bulk_thresholds_for(enabled: bool, total_bytes: Option<u64>) -> BulkThresholds {
    if enabled && bulk_16g_applies(total_bytes) { BULK_16G } else { BULK_DEFAULT }
}

/// `LARP_BULK_16G` (default on; `0` or `off` restores the old thresholds on
/// every host): the bulk compile throttle thresholds for this host, read
/// once from its installed physical RAM ([`crate::host::physical_memory`]).
fn bulk_thresholds() -> BulkThresholds {
    static T: OnceLock<BulkThresholds> = OnceLock::new();
    *T.get_or_init(|| {
        let enabled = crate::portswitch::env_on("LARP_BULK_16G");
        let total = crate::host::physical_memory().map(|m| m.total_bytes);
        let thresholds = bulk_thresholds_for(enabled, total);
        if thresholds == BULK_16G {
            tracing::info!(
                total_gib = total.map_or(0, |n| n >> 30),
                "pipelines: a <=16 GiB host; bulk compile throttle thresholds halved so its workers keep building when RAM is low (LARP_BULK_16G=0 to disable)"
            );
        }
        thresholds
    })
}

/// Whether the bulk compile throttle is (or stays) engaged at `avail` bytes of
/// commit headroom: starts below `t.commit_low`, ends above `t.commit_resume`
/// (vodka 5120b1b, #129; halved on <=16 GiB hosts by `LARP_BULK_16G`, VODKA PR #2915).
fn commit_throttled(was: bool, avail: u64, t: BulkThresholds) -> bool {
    if was { avail < t.commit_resume } else { avail < t.commit_low }
}

/// `LARP_RAM_GUARD` (default on; `0`/`off` gives the old behaviour): the bulk compile throttle
/// ([`wait_for_commit_headroom`]) also holds the extra workers while free physical memory is low,
/// not only the commit headroom. With many workers on a 32 GB PC the commit can look healthy while
/// physical memory runs out and the page file thrashes (vodka v0.5.4, #239).
fn ram_guard_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        !std::env::var("LARP_RAM_GUARD")
            .is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
    })
}

/// Whether the throttle is (or stays) engaged at `phys_free` bytes of free physical memory:
/// starts below `t.ram_low`, ends above `t.ram_resume` (vodka v0.5.4's levels;
/// halved on <=16 GiB hosts by `LARP_BULK_16G`, VODKA PR #2915). Never with the guard off.
fn ram_throttled(guard: bool, was: bool, phys_free: u64, t: BulkThresholds) -> bool {
    guard && if was { phys_free < t.ram_resume } else { phys_free < t.ram_low }
}

/// Bulk compile (menu hold) keeps every worker busy; on a PC with many cores and
/// little commit headroom that can exhaust Windows' commit charge. A worker past
/// the first two waits here while headroom is below the thresholds' commit low,
/// until it is above its resume (and, with `LARP_RAM_GUARD`, while free physical
/// memory is below its RAM low, until it is above its resume). On a <=16 GiB host
/// both pairs are halved (`LARP_BULK_16G`, VODKA PR #2915).
fn wait_for_commit_headroom(worker: usize) {
    const SAMPLE_STRIDE: u64 = 16;
    static CHECKS: AtomicU64 = AtomicU64::new(0);
    static THROTTLED: AtomicBool = AtomicBool::new(false);
    static WARNED: AtomicBool = AtomicBool::new(false);
    if worker < 2 || !commit_throttle_enabled() {
        return;
    }
    let already = THROTTLED.load(Ordering::Relaxed);
    if !already && !CHECKS.fetch_add(1, Ordering::Relaxed).is_multiple_of(SAMPLE_STRIDE) {
        return;
    }
    let guard = ram_guard_enabled();
    let thresholds = bulk_thresholds();
    let Some(mut sample) = SystemCommit::sample() else { return };
    let mut avail = sample.headroom();
    if !commit_throttled(already, avail, thresholds) && !ram_throttled(guard, already, sample.phys_free, thresholds) {
        return;
    }
    THROTTLED.store(true, Ordering::Relaxed);
    if !WARNED.swap(true, Ordering::Relaxed) {
        tracing::warn!(
            avail_mb = avail >> 20,
            phys_free_mb = sample.phys_free >> 20,
            ram_guard = guard,
            commit_low_mb = thresholds.commit_low >> 20,
            ram_low_mb = thresholds.ram_low >> 20,
            "host pipeline workers: low Windows commit headroom or free memory; throttling bulk compile to 2 workers until memory drains"
        );
    }
    while commit_throttled(true, avail, thresholds) || ram_throttled(guard, true, sample.phys_free, thresholds) {
        std::thread::sleep(Duration::from_millis(100));
        match SystemCommit::sample() {
            Some(c) => {
                avail = c.headroom();
                sample = c;
            }
            None => break,
        }
    }
    THROTTLED.store(false, Ordering::Relaxed);
}

/// The pipeline workers' stack size, if not the default (2 MiB).
///
/// The host driver compiles on these threads: under Wine, vkd3d-proton's
/// DXIL to SPIR-V translation recurses deep enough to pass 2 MiB on some of
/// the title's programs (taken from the Darner fork, `0a7cc751e`).
/// `LARP_WORKER_STACK_MB=<n>` sets it (`0`: the default); unset is 8 MiB on
/// native Windows (LarpRTX/Clancy: translator recursion overflows 2 MiB on
/// large programs) and 64 MiB under Wine. Reserved, not committed: it costs
/// address space, not memory.
fn worker_stack_from(value: Option<&str>, wine: bool) -> Option<usize> {
    match value.and_then(|v| v.trim().parse::<usize>().ok()) {
        Some(0) => None,
        Some(mb) => Some(mb.min(1024) << 20),
        None if wine => Some(64 << 20),
        None => Some(8 << 20),
    }
}

fn worker_stack() -> Option<usize> {
    worker_stack_from(std::env::var("LARP_WORKER_STACK_MB").ok().as_deref(), crate::host::on_wine())
}

/// `LARP_MESH_WARM=1` (off by default; from bandaid 1.0.4, dasidk/bandaid, GPL-3.0): see
/// [`warm_mesh`]. Bandaid's note: in a heavy scene a frame of 2.9 s and one of 0.8 s were a
/// translating thread inside `DispatchMesh`, in the driver, for a mesh pipeline the title had made
/// in play: the driver finishes a mesh pipeline's compile at its first draw, not at its creation.
fn mesh_warm() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("LARP_MESH_WARM").is_ok_and(|v| v.trim() == "1");
        if on {
            tracing::info!(
                "pipelines: mesh pipelines made in play are drawn with once on the worker that made them (LARP_MESH_WARM=1)"
            );
        }
        on
    })
}

thread_local! {
    /// This is a pipeline worker ([`workers`]).
    static WORKER_THREAD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The worker's list for [`warm_mesh`] and its allocator's lease.
    static WARM_LIST: std::cell::RefCell<
        Option<(crate::allocators::Lease, windows::Win32::Graphics::Direct3D12::ID3D12GraphicsCommandList)>,
    > = const { std::cell::RefCell::new(None) };
}

/// Mesh pipelines warmed ([`warm_mesh`]), and their microseconds.
static WARMED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Records a mesh dispatch with `p` into this worker's own list, which is closed and never
/// executed (`LARP_MESH_WARM=1`). The list's lease is given back when the worker warms its next
/// one (the list is reset onto a fresh allocator then); nothing of it reaches a queue.
fn warm_mesh(p: &HostPipeline) {
    use windows::core::Interface;
    let Some(host) = crate::host::host() else { return };
    let began = Instant::now();
    WARM_LIST.with_borrow_mut(|slot| {
        let opened = match slot.take() {
            Some((lease, list)) => {
                drop(lease);
                crate::allocators::open(crate::allocators::DIRECT, &list).map(|lease| (lease, list))
            }
            None => crate::allocators::create(crate::allocators::DIRECT, &host.device),
        };
        let Ok((lease, list)) = opened else { return };
        // SAFETY: an open list of ours, closed below and never executed; live objects.
        unsafe {
            list.SetGraphicsRootSignature(&p.root);
            list.SetPipelineState(&p.pso);
            if let Ok(l6) = list.cast::<windows::Win32::Graphics::Direct3D12::ID3D12GraphicsCommandList6>() {
                l6.DispatchMesh(1, 1, 1);
            }
            let _ = list.Close();
        }
        lease.closed();
        *slot = Some((lease, list));
    });
    let us = u64::try_from(began.elapsed().as_micros()).unwrap_or(u64::MAX);
    let n = WARMED[0].fetch_add(1, Ordering::Relaxed) + 1;
    let total = WARMED[1].fetch_add(us, Ordering::Relaxed) + us;
    if n <= 16 || n.is_power_of_two() {
        tracing::info!(
            warmed = n,
            ms_so_far = total / 1000,
            this_ms = us / 1000,
            "pipelines: a mesh pipeline made in play drawn with once on its worker (LARP_MESH_WARM=1)"
        );
    }
}

/// `LARP_HOLD_CLOCKS=1` (off unless asked; VODKA 0.4.2 ships it on): opts
/// the process and its pipeline compile workers out of Windows 11 EcoQoS
/// power throttling (see `larp_hle::runtime::use_console_timers`). A worker
/// that compiles while the window is unfocused otherwise runs at reduced
/// clocks, so the cold cache fills that much more slowly when the player
/// alt-tabs away during loading.
fn hold_clocks_asked() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_HOLD_CLOCKS").is_ok_and(|v| v.trim() == "1"))
}

fn disable_worker_power_throttling() {
    if !hold_clocks_asked() {
        return;
    }
    // SAFETY: a plain call on our own thread; `state` outlives the call.
    unsafe {
        use windows::Win32::System::Threading::{
            GetCurrentThread, SetThreadInformation, THREAD_POWER_THROTTLING_CURRENT_VERSION,
            THREAD_POWER_THROTTLING_EXECUTION_SPEED, THREAD_POWER_THROTTLING_STATE,
            ThreadPowerThrottling,
        };
        let state = THREAD_POWER_THROTTLING_STATE {
            Version: THREAD_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: THREAD_POWER_THROTTLING_EXECUTION_SPEED,
            StateMask: 0,
        };
        let _ = SetThreadInformation(
            GetCurrentThread(),
            ThreadPowerThrottling,
            (&raw const state).cast(),
            size_of_val(&state) as u32,
        );
    }
}

/// Starts the workers ([`worker_count`]) on first use.
fn workers() -> bool {
    static RUNNING: OnceLock<bool> = OnceLock::new();
    *RUNNING.get_or_init(|| {
        let mut running = false;
        let in_play = worker_count();
        // GIMZZY: one for every processor; those past `in_play` work only while the
        // title waits at its menu.
        let all = std::thread::available_parallelism().map_or(in_play, |n| n.get()).clamp(in_play, 32);
        for i in 0..all {
            let mut builder = std::thread::Builder::new().name(format!("larp-pipelines-{i}"));
            if let Some(stack) = worker_stack() {
                builder = builder.stack_size(stack);
            }
            let spawned = builder.spawn(move || {
                    // Below the title's own threads (loading, recording);
                    // not throttled while the window is unfocused when asked.
                    disable_worker_power_throttling();
                    // SAFETY: a plain call on our own thread.
                    unsafe {
                        use windows::Win32::System::Threading::*;
                        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
                    }
                    // `LARP_BG_ECORES`: in play, on the efficiency cores (a no-op where off).
                    crate::host::background_thread(true);
                    WORKER_THREAD.set(true);
                    let mut raised = false;
                    loop {
                        let holding = holding_input();
                        if i >= in_play && !holding {
                            // Idle: its shaders are no one's to wait on.
                            QUEUE.lock().unwrap_or_else(|e| e.into_inner()).done(i);
                            std::thread::sleep(Duration::from_millis(200));
                            continue;
                        }
                        if holding != raised {
                            raised = holding;
                            // SAFETY: a plain call on our own thread.
                            unsafe {
                                use windows::Win32::System::Threading::*;
                                let priority = if raised { THREAD_PRIORITY_NORMAL } else { THREAD_PRIORITY_BELOW_NORMAL };
                                let _ = SetThreadPriority(GetCurrentThread(), priority);
                            }
                            // Held at the menu: on every core; back in play: on the E-cores.
                            crate::host::background_thread(!raised);
                        }
                        if holding {
                            wait_for_commit_headroom(i);
                        }
                        let asked = Instant::now();
                        let p = next(i);
                        let began = Instant::now();
                        BUSY.fetch_add(1, Ordering::Relaxed);
                        p.make();
                        BUSY.fetch_sub(1, Ordering::Relaxed);
                        if super::created::cold::enabled() {
                            cold_preloaded(&p, |p| matches!(p.made.get(), Some(Some(_))));
                        }
                        let ns = |d: Duration| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX);
                        WORKER_NS[0].fetch_add(ns(began - asked), Ordering::Relaxed);
                        WORKER_NS[1].fetch_add(ns(began.elapsed()), Ordering::Relaxed);
                        finished();
                    }
                });
            if let Err(e) = spawned {
                tracing::warn!(error = %e, "host pipeline workers: one not started");
            } else {
                WORKERS.fetch_add(1, Ordering::Relaxed);
                running = true;
            }
        }
        running
    })
}

/// A once-set slot that can be emptied again (Tequila Wave 6H): what
/// `OnceLock<T>` was for [`Pending::made`], with [`Slot::take_if`] beside
/// it. Reads are one acquire load, with no lock and no shared write: every
/// draw reads it.
///
/// A taken value is not freed with the slot's borrows outstanding: its box
/// is handed back to the caller, which keeps it ([`evict`]: in [`LIMBO`] for
/// [`LIMBO_US`] and [`LIMBO_FRAMES`] frames, then `crate::host::retire`
/// behind the submissions in flight) far longer than any draw holds what
/// [`Slot::get`] lent it (one list's recording).
pub(crate) struct Slot<T> {
    ptr: std::sync::atomic::AtomicPtr<T>,
    owns: std::marker::PhantomData<Box<T>>,
}

impl<T> Slot<T> {
    pub(crate) const fn new() -> Self {
        Self { ptr: std::sync::atomic::AtomicPtr::new(std::ptr::null_mut()), owns: std::marker::PhantomData }
    }

    /// The value, if set.
    pub(crate) fn get(&self) -> Option<&T> {
        // SAFETY: a published box is freed only by `Drop` (`&mut self`, no
        // borrow left) or by the owner of a box `take_if` handed out, after
        // its grace (type comment).
        unsafe { self.ptr.load(Ordering::Acquire).as_ref() }
    }

    /// Sets the value unless one is set (`OnceLock::set`): `Err(value)` then.
    pub(crate) fn set(&self, value: T) -> Result<(), T> {
        let boxed = Box::into_raw(Box::new(value));
        match self.ptr.compare_exchange(std::ptr::null_mut(), boxed, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => Ok(()),
            // SAFETY: never published, still ours alone.
            Err(_) => Err(*unsafe { Box::from_raw(boxed) }),
        }
    }

    /// Empties the slot if its value is set and `take` says so: the value's
    /// box, which the caller must keep past every borrow [`Slot::get`] lent
    /// (type comment).
    pub(crate) fn take_if(&self, take: impl FnOnce(&T) -> bool) -> Option<Box<T>> {
        let ptr = self.ptr.load(Ordering::Acquire);
        // SAFETY: as in `get`.
        let value = unsafe { ptr.as_ref() }?;
        if !take(value) {
            return None;
        }
        self.ptr
            .compare_exchange(ptr, std::ptr::null_mut(), Ordering::AcqRel, Ordering::Acquire)
            .ok()
            // SAFETY: unpublished by the exchange; the box is the caller's now.
            .map(|ptr| unsafe { Box::from_raw(ptr) })
    }
}

impl<T> Drop for Slot<T> {
    fn drop(&mut self) {
        let ptr = *self.ptr.get_mut();
        if !ptr.is_null() {
            // SAFETY: published by `set` and never taken.
            drop(unsafe { Box::from_raw(ptr) });
        }
    }
}

/// [`Pending::cold`]'s states: not in the cold book (made again, or never
/// drawn), in it, or never to be let go (compute, lasting, culling chain,
/// startup preload of the drawn tier).
const COLD_UNTRACKED: u8 = 0;
const COLD_TRACKED: u8 = 1;
const COLD_PINNED: u8 = 2;

/// A bind more recent than the last one noted by this much is noted
/// ([`cold_touch`]): one store a second at most for each drawn pipeline.
const TOUCH_EVERY_US: u64 = 1_000_000;

/// The coarse clock's frame and time ([`coarse_us`]).
static CLOCK_FRAME: AtomicU64 = AtomicU64::new(u64::MAX);
static CLOCK_US: AtomicU64 = AtomicU64::new(0);

/// `crate::host::now_us` as of the current title frame's first draw that
/// asked: one clock read a frame, for all the draws' binds ([`cold_touch`]).
fn coarse_us() -> u64 {
    let frame = crate::frame::current();
    if CLOCK_FRAME.load(Ordering::Relaxed) != frame && CLOCK_FRAME.swap(frame, Ordering::Relaxed) != frame {
        CLOCK_US.fetch_max(crate::host::now_us(), Ordering::Relaxed);
    }
    CLOCK_US.load(Ordering::Relaxed)
}

/// A draw bound `p`, made: its last bind for the cold book, a load and a
/// compare on most binds ([`TOUCH_EVERY_US`]); its first bind puts it in
/// the book ([`cold_register`]).
#[inline]
fn cold_touch(p: &Arc<Pending>) {
    match p.cold.load(Ordering::Relaxed) {
        COLD_TRACKED => {
            let now = coarse_us();
            if now.saturating_sub(p.last_us.load(Ordering::Relaxed)) >= TOUCH_EVERY_US {
                p.last_us.store(now, Ordering::Relaxed);
            }
        }
        COLD_UNTRACKED => cold_register(p),
        _ => {}
    }
}

/// Whether the cold book never lets `p` go: compute and lasting pipelines
/// (slow to make again, and what a dispatch writes is read later), the
/// culling chain, and startup preloads of the drawn tier ([`Pending::pinned`]).
fn cold_pinned(p: &Pending) -> bool {
    always_pinned(p) || p.pinned.load(Ordering::Relaxed)
}

/// [`cold_pinned`] whatever the card: what a tight card's rule for preloads
/// never drawn ([`unpin_preloads`]) leaves pinned.
fn always_pinned(p: &Pending) -> bool {
    p.computes() || p.lasting() || p.culls()
}

/// The cold book (Tequila v0.5.x `super::created::cold::Cold`, wired by
/// Wave 6H): every made graphics pipeline a draw has bound or a worker
/// preloaded, by key, and the same pipelines in a list to read their last
/// binds from before a sweep; and the pinned preloads not drawn yet, for a
/// tight card ([`unpin_preloads`]).
struct ColdBook {
    cold: super::created::cold::Cold<Arc<Pending>>,
    tracked: Vec<Arc<Pending>>,
    preloads: Vec<Arc<Pending>>,
}

static COLD: Mutex<Option<ColdBook>> = Mutex::new(None);

/// Puts `p` (made) in the cold book at its first bind, or marks it pinned
/// ([`cold_pinned`]). Starts the sweeper ([`cold_sweeper`]) with the first.
/// A title thread never waits for a sweep: busy, a later bind puts it in the
/// book.
fn cold_register(p: &Arc<Pending>) {
    if super::created::cold::enabled() {
        cold_register_as(p, false);
    }
}

/// [`cold_register`]; `wait`: for the book's lock (a worker's preload, with
/// no later bind to put it in the book).
fn cold_register_as(p: &Arc<Pending>, wait: bool) {
    let pinned = cold_pinned(p);
    let to = if pinned { COLD_PINNED } else { COLD_TRACKED };
    if p.cold.compare_exchange(COLD_UNTRACKED, to, Ordering::Relaxed, Ordering::Relaxed).is_err() {
        return;
    }
    // A pinned preload not drawn yet is listed for a tight card's rule.
    if pinned && (always_pinned(p) || p.asked.load(Ordering::Relaxed) != u64::MAX) {
        return;
    }
    let now = crate::host::now_us();
    p.last_us.store(now, Ordering::Relaxed);
    {
        let mut book = if wait {
            COLD.lock().unwrap_or_else(|e| e.into_inner())
        } else {
            match COLD.try_lock() {
                Ok(book) => book,
                Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
                Err(std::sync::TryLockError::WouldBlock) => {
                    p.cold.store(COLD_UNTRACKED, Ordering::Relaxed);
                    return;
                }
            }
        };
        let book =
            book.get_or_insert_with(|| ColdBook { cold: Default::default(), tracked: Vec::new(), preloads: Vec::new() });
        if pinned {
            book.preloads.push(p.clone());
        } else {
            book.cold.made(&p.key, p.clone(), now);
            book.tracked.push(p.clone());
        }
    }
    cold_sweeper();
}

/// A worker made `p`: a graphics preload kept for draws not asked for yet
/// enters the cold book now, its make counting as its last bind: no bind
/// may ever come to put it there, and a preload never drawn is what the
/// card can spare first. `made`: whether `p` holds a host pipeline
/// (`p.made`; a parameter for the tests).
fn cold_preloaded(p: &Arc<Pending>, made: impl FnOnce(&Pending) -> bool) {
    if p.computes()
        || p.cold.load(Ordering::Relaxed) != COLD_UNTRACKED
        || p.asked.load(Ordering::Relaxed) != u64::MAX
        || !made(p)
    {
        return;
    }
    cold_register_as(p, true);
}

/// Gameplay (`in_play_now`) this long before a tight card's sweep unpins
/// the drawn tier's preloads no draw has used yet ([`unpin_preloads`]).
const PRELOAD_GRACE_US: u64 = 120_000_000;

/// Frames presented after which the title counts as in gameplay (Tequila
/// `IN_PLAY_AFTER_PRESENTS`).
const IN_PLAY_AFTER_PRESENTS: u64 = 120;

/// Whether gameplay has begun: not held at the menu, past the startup presents.
fn in_play(bulk: bool, presented: u64) -> bool {
    !bulk && presented >= IN_PLAY_AFTER_PRESENTS
}

fn in_play_now() -> bool {
    in_play(holding_input(), crate::queue::presented())
}

/// When the cold sweeps first saw gameplay ([`played_us`]); `u64::MAX`: not yet.
static PLAY_SINCE_US: AtomicU64 = AtomicU64::new(u64::MAX);

/// How long gameplay has gone on at `now_us`, by the sweeps' looks: 0 until
/// `in_play` (`in_play_now`) first holds.
fn played_us(now_us: u64, in_play: bool) -> u64 {
    let mut since = PLAY_SINCE_US.load(Ordering::Relaxed);
    if since == u64::MAX && in_play {
        since = match PLAY_SINCE_US.compare_exchange(u64::MAX, now_us, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => now_us,
            Err(set) => set,
        };
    }
    if since == u64::MAX { 0 } else { now_us.saturating_sub(since) }
}

/// Whether a sweep unpins the drawn tier's preloads never drawn: only on a
/// `tight` card (`super::created::cold::tight`), past [`PRELOAD_GRACE_US`]
/// of gameplay. A 16 GB card keeps them all.
fn unpins_preloads(tight: bool, played_us: u64) -> bool {
    tight && played_us >= PRELOAD_GRACE_US
}

/// The tight card's rule (`unpins_preloads`): each listed pinned preload
/// still made (`made`) and never drawn leaves the list for the cold book,
/// its last bind its make, and is let go once cold as any other. One drawn
/// meanwhile stays pinned for good; one no longer made leaves the list.
/// How many were unpinned.
fn unpin_preloads(book: &mut ColdBook, made: impl Fn(&Pending) -> bool) -> usize {
    let ColdBook { cold, tracked, preloads } = book;
    let mut unpinned = 0;
    for p in preloads.drain(..) {
        if p.asked.load(Ordering::Relaxed) != u64::MAX || !made(&p) {
            continue;
        }
        if p.cold.compare_exchange(COLD_PINNED, COLD_TRACKED, Ordering::Relaxed, Ordering::Relaxed).is_ok() {
            p.pinned.store(false, Ordering::Relaxed);
            cold.made(&p.key, p.clone(), p.last_us.load(Ordering::Relaxed));
            tracked.push(p);
            unpinned += 1;
        }
    }
    unpinned
}

/// Pipelines let go as cold ([`evict`]), and those made again since.
static EVICTED: AtomicU64 = AtomicU64::new(0);

/// How long and how many title frames a let-go host pipeline stays in
/// [`LIMBO`] before `crate::host::retire` (which then waits for the
/// submissions in flight): far past any list's recording that may have
/// bound it just before it was let go. A draw borrows the host pipeline
/// from its slot ([`Slot::get`]) for the recording, before any submission
/// names it, so `retire` alone would not cover it.
const LIMBO_US: u64 = 30_000_000;
const LIMBO_FRAMES: u64 = 8;

/// A let-go host pipeline (its box, lent out by [`Slot::get`] until now).
struct Limbo(#[allow(dead_code)] Box<Option<Box<HostPipeline>>>);
// SAFETY: D3D12 objects are free-threaded (as `Pending`).
unsafe impl Send for Limbo {}

static LIMBO: Mutex<VecDeque<(u64, u64, Limbo)>> = Mutex::new(VecDeque::new());

/// Lets `chosen` go (a sweep chose them, not drawn for `after_us`), under
/// one hold of the queue's lock for all: empties each one's slot if it is
/// made and still cold, and stands it as not queued, as a released
/// pipeline, so its next draw makes it again from its blob
/// ([`Pending::evicted`]). The host pipelines go to [`LIMBO`]. How many
/// were let go. Every one leaves the book: a draw puts it back.
fn evict(chosen: &[Arc<Pending>], now_us: u64, after_us: u64) -> usize {
    let mut taken = Vec::with_capacity(chosen.len());
    {
        let _queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
        for p in chosen {
            if let Some(held) = evict_slot(&p.made, &p.queue_state, p.last_us.load(Ordering::Relaxed), now_us, after_us) {
                p.evicted.store(true, Ordering::Relaxed);
                // Made again only for a draw: an ordinary pipeline then.
                p.pinned.store(false, Ordering::Relaxed);
                if p.asked.load(Ordering::Relaxed) == u64::MAX {
                    // Preloaded or hydrated, never drawn: the title's
                    // creation does not queue it.
                    p.warmed.store(true, Ordering::Relaxed);
                }
                taken.push(held);
            }
            p.cold.store(COLD_UNTRACKED, Ordering::Relaxed);
        }
    }
    let let_go = taken.len();
    if let_go != 0 {
        let frame = crate::frame::current();
        LIMBO.lock().unwrap_or_else(|e| e.into_inner()).extend(taken.into_iter().map(|t| (now_us, frame, Limbo(t))));
        EVICTED.fetch_add(let_go as u64, Ordering::Relaxed);
    }
    let_go
}

/// [`evict`]'s slot work, under the queue's lock: takes a made value (not
/// a refusal) out of `slot` if the pipeline is retained (`MAKING`: not
/// queued, asked for or being made again) and was not bound for more than
/// `after_us` since `last_us` (a bind after the sweep chose it keeps it);
/// stands it as not queued then.
fn evict_slot<T>(
    slot: &Slot<Option<T>>, state: &AtomicU8, last_us: u64, now_us: u64, after_us: u64,
) -> Option<Box<Option<T>>> {
    if state.load(Ordering::Relaxed) != MAKING || now_us.saturating_sub(last_us) <= after_us {
        return None;
    }
    let taken = slot.take_if(Option::is_some)?;
    state.store(NOT_QUEUED, Ordering::Relaxed);
    Some(taken)
}

/// Hands what has waited in [`LIMBO`] long enough to `retire`.
fn release_limbo(now_us: u64, frame: u64, mut retire: impl FnMut(Limbo)) -> usize {
    let mut limbo = LIMBO.lock().unwrap_or_else(|e| e.into_inner());
    let mut released = 0;
    while let Some(&(at, at_frame, _)) = limbo.front() {
        if now_us.saturating_sub(at) < LIMBO_US || frame < at_frame.saturating_add(LIMBO_FRAMES) {
            break;
        }
        let (_, _, held) = limbo.pop_front().expect("front");
        retire(held);
        released += 1;
    }
    released
}

/// One cold sweep's terms ([`cold_sweep`]).
struct SweepAt {
    now_us: u64,
    /// No bind for this long, in microseconds: cold
    /// (`super::created::cold::after_us`).
    after_us: u64,
    /// The tight card's rule for preloads never drawn ([`unpins_preloads`]).
    unpin: bool,
}

/// Sweeps the cold book once if memory is short
/// (`crate::cardmem::cold_pipelines_wanted`), each pipeline chosen let go
/// ([`evict`]). Nothing is read past an empty book; with no memory pressure
/// (a 16 GB card at pressure level 0) a sweep looks at nothing.
fn cold_sweep(at: SweepAt, wanted: impl FnOnce() -> bool) -> usize {
    let empty = COLD
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .is_none_or(|b| b.tracked.is_empty() && (!at.unpin || b.preloads.is_empty()));
    // The figures are read with the book free: title threads put their
    // first binds in it meanwhile.
    if empty || !wanted() {
        return 0;
    }
    let (chosen, unpinned, tracking) = {
        let mut held = COLD.lock().unwrap_or_else(|e| e.into_inner());
        let Some(book) = held.as_mut() else { return 0 };
        let unpinned = if at.unpin { unpin_preloads(book, |p| matches!(p.made.get(), Some(Some(_)))) } else { 0 };
        let ColdBook { cold, tracked, .. } = book;
        // Those let go (or made again and put back meanwhile) once each.
        let mut seen = HashSet::with_capacity(tracked.len());
        tracked.retain(|p| p.cold.load(Ordering::Relaxed) == COLD_TRACKED && seen.insert(Arc::as_ptr(p) as usize));
        for p in tracked.iter() {
            cold.drawn(&p.key, p.last_us.load(Ordering::Relaxed));
        }
        let mut chosen = Vec::new();
        cold.sweep(at.now_us, at.after_us, true, |p| chosen.push(p));
        (chosen, unpinned, cold.len())
    };
    let let_go = evict(&chosen, at.now_us, at.after_us);
    if let_go != 0 || unpinned != 0 {
        tracing::info!(
            let_go,
            unpinned_preloads = unpinned,
            total = EVICTED.load(Ordering::Relaxed),
            tracking,
            live = live_count(),
            after_s = at.after_us / 1_000_000,
            "pipelines: cold host pipelines not drawn for minutes let go under memory pressure (made again from \
             their blobs at their next draw)"
        );
    }
    let_go
}

/// The last cold sweep's time (`crate::host::now_us`; `u64::MAX`: none yet).
static SWEPT_US: AtomicU64 = AtomicU64::new(u64::MAX);

/// `super::sweep_cold_now`: hands [`LIMBO`]'s old host pipelines on to
/// `crate::host::retire` and, with `LARP_COLD_PSO_EVICT` on and memory
/// short, sweeps the cold book ([`cold_sweep`]) by the card's cold age
/// (`LARP_COLD_PSO_AFTER_S`) and its rule for preloads. At most once a
/// second, whoever calls and however often: a load and a clock read
/// otherwise. Never on a draw thread (the memory figures, the book's lock).
pub(super) fn sweep_cold() -> usize {
    use super::created::cold;
    let now = crate::host::now_us();
    let last = SWEPT_US.load(Ordering::Relaxed);
    if (last != u64::MAX && now.saturating_sub(last) < cold::SWEEP_EVERY_US)
        || SWEPT_US.compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed).is_err()
    {
        return 0;
    }
    release_limbo(now, crate::frame::current(), crate::host::retire);
    let played = played_us(now, in_play_now());
    if !cold::enabled() {
        return 0;
    }
    let tight = crate::cardmem::figures().is_some_and(|f| cold::tight(f.budget));
    let at = SweepAt { now_us: now, after_us: cold::after_us(tight), unpin: unpins_preloads(tight, played) };
    cold_sweep(at, crate::cardmem::cold_pipelines_wanted)
}

/// Starts the cold book's sweeper once: a thread that calls
/// `super::sweep_cold_now` each second ([`sweep_cold`]).
fn cold_sweeper() {
    // The unit tests drive the book themselves, with no card to read.
    if cfg!(test) {
        return;
    }
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let spawned = std::thread::Builder::new().name("larp-pipelines-cold".into()).spawn(|| {
            // SAFETY: a plain call on our own thread.
            unsafe {
                use windows_sys::Win32::System::Threading::{
                    GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
                };
                SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
            }
            loop {
                // Past the sweep's own least interval (`SWEEP_EVERY_US`).
                std::thread::sleep(Duration::from_millis(1050));
                super::sweep_cold_now();
            }
        });
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "pipelines: the cold pipeline sweeper did not start; none is let go");
        }
    });
}

/// The workers' time since the start, in ns: waiting for a pipeline to
/// make, and making them (of which the translations' and the host's are
/// `TRANSLATION_NS` and the blobs' counts). Read by [`say_drained`].
static WORKER_NS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// The most pipelines waiting at once since the workers last ran out.
static PEAK: AtomicU64 = AtomicU64::new(0);

/// The workers ran out of work: the "host pipelines: all made" line, after
/// a batch of 10 or more.
fn say_drained() {
    use super::blobs::{LOADED, MADE};
    if PEAK.swap(0, Ordering::Relaxed) >= 10 {
        tracing::debug!(
            made = MADE.load(Ordering::Relaxed),
            loaded = LOADED.load(Ordering::Relaxed),
            made_by_title_threads = MADE_HERE.load(Ordering::Relaxed),
            kept_for_draws = KEPT_FOR_DRAWS.load(Ordering::Relaxed),
            kept_compute = KEPT_COMPUTE.load(Ordering::Relaxed),
            kept_by_preload = PRELOAD_KEPT.load(Ordering::Relaxed),
            preload_skipped = PRELOAD_SKIPPED.load(Ordering::Relaxed),
            released_unasked = RELEASED.load(Ordering::Relaxed),
            not_made_blob_on_disk = super::blobs::PASSED_OVER.load(Ordering::Relaxed),
            not_described_manifest = super::manifest::SKIPPED.load(Ordering::Relaxed),
            lasting_waits_kept = KEPT[0].load(Ordering::Relaxed),
            lasting_waits_lost = KEPT[1].load(Ordering::Relaxed),
            lasting_wait_ms = KEPT_MS.load(Ordering::Relaxed),
            created_graphics = CREATED[0].load(Ordering::Relaxed),
            created_compute = CREATED[1].load(Ordering::Relaxed),
            short_wait_episodes = SHORT[0].load(Ordering::Relaxed),
            short_wait_episode_ms = SHORT[1].load(Ordering::Relaxed),
            watchdog_feeds = FEEDS.load(Ordering::Relaxed),
            resident_gb = format_args!("{:.1}", crate::host::private_resident() as f64 / 1e9),
            workers_waiting_s = WORKER_NS[0].load(Ordering::Relaxed) / 1_000_000_000,
            workers_making_s = WORKER_NS[1].load(Ordering::Relaxed) / 1_000_000_000,
            translating_s = super::TRANSLATION_NS[0].load(Ordering::Relaxed) / 1_000_000_000,
            waiting_for_translations_s =
                super::TRANSLATION_NS[1].load(Ordering::Relaxed) / 1_000_000_000,
            "host pipelines: all made"
        );
    }
}

// The breakable glass prepass by hash (`AMD_GLASS_PREPASS`): title data (`larp_title`).
larp_title::items!("crates-larp-gpu-src-pipeline-make");

/// Shader hashes whose pipelines are skipped via `LARP_LEAVE_OUT=<hash>[,...]`.
fn leave_out() -> &'static [String] {
    static HASHES: OnceLock<Vec<String>> = OnceLock::new();
    HASHES.get_or_init(|| {
        std::env::var("LARP_LEAVE_OUT")
            .unwrap_or_default()
            .split(',')
            .map(|h| h.trim().to_ascii_lowercase())
            .filter(|h| h.len() == 16 && h.bytes().all(|b| b.is_ascii_hexdigit()))
            .collect()
    })
}

fn amd_glass_left_out(shaders: &[Arc<Shader>]) -> bool {
    static KEEP: OnceLock<bool> = OnceLock::new();
    if *KEEP.get_or_init(|| std::env::var_os("LARP_AMD_GLASS_PREPASS").is_some_and(|v| v == "1")) {
        return false;
    }
    static IS_AMD: OnceLock<bool> = OnceLock::new();
    let is_amd = *IS_AMD.get_or_init(|| crate::host::host().is_some_and(|h| h.is_amd()));
    is_amd && shaders.iter().any(|s| s.hash.eq_ignore_ascii_case(AMD_GLASS_PREPASS))
}

fn left_out(shaders: &[Arc<Shader>]) -> Option<&'static str> {
    if !leave_out().is_empty() && shaders.iter().any(|s| leave_out().contains(&s.hash)) {
        return Some("named in LARP_LEAVE_OUT");
    }
    if amd_glass_left_out(shaders) {
        return Some("AMD amdxc64 breakable-glass prepass crash workaround (LARP_AMD_GLASS_PREPASS=1 keeps it)");
    }
    None
}

/// `LARP_PRELOAD=1` (off unless set): the run only makes the pipelines the
/// list of earlier runs names, then leaves before any input, once the
/// list and the blobs are on disk; the next start finds them all and its
/// hold at the menu is short. `LARP_PRELOAD_FLUSH_S` (default 10): how long
/// it waits for the blob writer before leaving.
fn preload_done(made: u64) {
    super::blobs::save_created();
    // The blobs are written by their own thread: give it time to drain.
    std::thread::sleep(Duration::from_secs(
        std::env::var("LARP_PRELOAD_FLUSH_S").ok().and_then(|s| s.parse().ok()).unwrap_or(10),
    ));
    tracing::info!(made, "pipelines: preload done, leaving");
    std::process::exit(0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watchdog_feed_idle_stalls_only_after_four_unchanged_frame_ticks() {
        // VODKA PR #2983: the feeder ticks every 500 ms; a stall with the
        // queue empty and nobody waiting must start feeding once the frame
        // counter has not moved for four ticks, and stop the tick a frame
        // begins again. With the switch off it never stalls.
        let mut last = u64::MAX;
        let mut same = 0u32;
        let step = frame_stall_step(true, last, same, 41);
        (last, same) = (step.0, step.1);
        assert_eq!((last, same, step.2), (41, 0, false));
        for tick in 1..FRAME_STALL_TICKS {
            let step = frame_stall_step(true, last, same, 41);
            (last, same) = (step.0, step.1);
            assert!(!step.2, "tick {tick} of an unchanged frame must not stall yet");
        }
        let step = frame_stall_step(true, last, same, 41);
        (last, same) = (step.0, step.1);
        assert_eq!((last, same, step.2), (41, FRAME_STALL_TICKS, true));
        let step = frame_stall_step(true, last, same, 42);
        (last, same) = (step.0, step.1);
        assert_eq!((last, same, step.2), (42, 0, false));
        let step = frame_stall_step(true, last, u32::MAX, 42);
        assert_eq!(step, (42, u32::MAX, true));
        let mut last = u64::MAX;
        let mut same = 0u32;
        for frame in [7, 7, 7, 7, 7, 7, 7, 7] {
            let step = frame_stall_step(false, last, same, frame);
            (last, same) = (step.0, step.1);
            assert!(!step.2);
        }
        assert_eq!((last, same), (7, 7));
        assert!(crate::portswitch::on(None));
        assert!(crate::portswitch::on(Some("1")));
        assert!(!crate::portswitch::on(Some("0")));
        assert!(!crate::portswitch::on(Some("off")));
    }

    #[test]
    fn pending_pipeline_keeps_a_compact_result_even_on_failure() {
        // VODKA PR #2976: the made slot is pointer-sized even when empty
        // or failed, and a failed result is still terminal for ready().
        let p = Arc::new(Pending::new(Vec::new(), None));
        let pointer_slot = size_of::<Slot<Option<Box<HostPipeline>>>>();
        assert_eq!(std::mem::size_of_val(&p.made), pointer_slot, "the replaceable slot is one pointer");
        assert!(p.made.get().is_none());
        assert!(!refused(&p));
        p.queue_state.store(MAKING, Ordering::Relaxed);
        p.asked.store(7, Ordering::Relaxed);
        assert!(boxed_made(true, None).is_none());
        assert!(boxed_made(false, None).is_none());
        assert!(p.made.set(boxed_made(true, None)).is_ok());
        assert!(ready(&p).is_none());
        assert!(refused(&p));
        assert!(matches!(p.made.get(), Some(None)));
        assert!(crate::portswitch::on(None));
        assert!(crate::portswitch::on(Some("1")));
        assert!(!crate::portswitch::on(Some("0")));
        assert!(!crate::portswitch::on(Some("off")));
    }

    #[test]
    fn the_world_load_marks_at_most_its_cap_and_none_when_commit_is_low() {
        for cap in [256, 512, 1024, 2048, 4096] {
            let last = u64::try_from(cap).unwrap() - 1;
            assert!(world_load_may_mark(0, cap, false), "cap {cap}");
            assert!(world_load_may_mark(last, cap, false), "cap {cap}: the last one");
            assert!(!world_load_may_mark(last + 1, cap, false), "cap {cap}: past it");
            assert!(!world_load_may_mark(0, cap, true), "cap {cap}: commit low");
        }
        assert!(!world_load_may_mark(256, 256, false));
        assert!(world_load_may_mark(256, 512, false));
        assert!(!world_load_may_mark(1024, 1024, false));
        assert!(world_load_may_mark(1024, 4096, false));
    }

    #[test]
    fn world_load_places_taken_at_once_never_pass_the_cap() {
        const THREADS: usize = 8;
        for cap in [1usize, 3, 7] {
            for _ in 0..200 {
                let marked = AtomicU64::new(0);
                let start = std::sync::Barrier::new(THREADS);
                let got: usize = std::thread::scope(|s| {
                    let asking: Vec<_> = (0..THREADS)
                        .map(|_| {
                            s.spawn(|| {
                                start.wait();
                                usize::from(take_world_load_place(&marked, cap))
                            })
                        })
                        .collect();
                    asking.into_iter().map(|t| t.join().expect("a thread that asks for a place")).sum()
                });
                assert_eq!(got, cap, "cap {cap}: places given");
                assert_eq!(marked.load(Ordering::Relaxed), cap as u64, "cap {cap}: the count");
            }
        }
        let marked = AtomicU64::new(0);
        assert!(take_world_load_place(&marked, 2));
        assert!(take_world_load_place(&marked, 2));
        assert!(!take_world_load_place(&marked, 2));
        assert!(!take_world_load_place(&marked, 2));
        assert_eq!(marked.load(Ordering::Relaxed), 2);
    }

    // From larpcity/larp PR #6886 (ExzoTikStyle, GPL-3.0-or-later), adapted:
    // `pending` is the local `shader` helper plus Pending::new, there is no
    // make_with here (a failed build publishes None, as left_out/catch_make
    // do), and the child pins LARP_WORLD_PIPE_SERIAL=1. The old
    // take_world_load_place test above stays for the switch-off path.
    mod world_admission {
        use super::*;

        // The commit guard, admission count and shader skip list are process-wide.
        fn isolated(check: impl FnOnce()) {
            const CHILD: &str = "LARP_TEST_WORLD_ADMISSION";
            let thread = std::thread::current();
            let name = thread.name().expect("named libtest thread");
            if std::env::var(CHILD).as_deref() == Ok(name) {
                // One existing reservation also keeps the test off the OS sampling stride.
                WORLD_LOAD_MARKED.store(1, Ordering::Relaxed);
                check();
                return;
            }
            let out = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", name])
                .env(CHILD, name)
                .env("LARP_SKIP_PIPELINES", "0123456789abcdef")
                .env("LARP_KEEP_DRAWN_PIPELINES", "0")
                .env("LARP_WARM_MANIFEST", "0")
                .env("LARP_WORLD_PIPE_SERIAL", "1")
                .output()
                .unwrap();
            let stdout = String::from_utf8_lossy(&out.stdout);
            assert!(
                out.status.success() && stdout.contains("test result: ok. 1 passed;"),
                "{stdout}\n{}",
                String::from_utf8_lossy(&out.stderr)
            );
        }

        fn making() -> Arc<Pending> {
            let p = Arc::new(Pending::new(vec![shader("vertex", "making")], None));
            p.queue_state.store(MAKING, Ordering::Relaxed);
            p
        }

        #[test]
        fn marking_after_warmup_decided_to_release_keeps_the_pipeline() {
            isolated(|| {
                let p = making();
                assert!(p.needs_blob_only(false));
                queue(&p, true);
                assert!(!p.release_if_unasked(false));
                assert_eq!(p.queue_state.load(Ordering::Relaxed), MAKING);
                assert!(!p.warmed.load(Ordering::Relaxed));
                assert!(p.world.load(Ordering::Relaxed));
            });
        }

        #[test]
        fn two_creations_of_one_pipeline_reserve_one_place() {
            isolated(|| {
                let p = making();
                // A second admission can start as soon as the first admission returns.
                // Neither caller should have to publish the reservation afterwards.
                mark_for_world_load(&p);
                mark_for_world_load(&p);
                assert_eq!(WORLD_LOAD_MARKED.load(Ordering::Relaxed), 2);
                assert!(p.world.load(Ordering::Relaxed));

                let other = making();
                let start = std::sync::Barrier::new(4);
                std::thread::scope(|s| {
                    for _ in 0..4 {
                        s.spawn(|| {
                            start.wait();
                            queue(&other, true);
                        });
                    }
                });
                assert_eq!(WORLD_LOAD_MARKED.load(Ordering::Relaxed), 3);
                assert!(other.world.load(Ordering::Relaxed));
            });
        }

        #[test]
        fn finished_empty_and_skipped_pipelines_take_no_place() {
            isolated(|| {
                let finished = making();
                assert!(finished.made.set(None).is_ok());
                let empty = Arc::new(Pending::new(Vec::new(), None));
                let skipped = Arc::new(Pending::new(vec![shader("pixel", "0123456789abcdef")], None));
                for p in [finished, empty, skipped] {
                    queue(&p, true);
                    assert!(!p.world.load(Ordering::Relaxed), "marked {}", p.key());
                    assert_eq!(WORLD_LOAD_MARKED.load(Ordering::Relaxed), 1);
                }
                queue(&making(), true);
                assert_eq!(WORLD_LOAD_MARKED.load(Ordering::Relaxed), 2);
            });
        }

        #[test]
        fn a_failed_build_returns_its_reservation() {
            isolated(|| {
                for panics in [false, true] {
                    let p = making();
                    queue(&p, true);
                    assert_eq!(WORLD_LOAD_MARKED.load(Ordering::Relaxed), 2);
                    if panics {
                        p.catch_make(|| panic!("simulated build panic"));
                    } else {
                        p.publish(None);
                    }
                    assert!(matches!(p.made.get(), Some(None)));
                    queue(&p, true);
                    assert_eq!(WORLD_LOAD_MARKED.load(Ordering::Relaxed), 1);
                    assert!(!p.world.load(Ordering::Relaxed));
                }
            });
        }

        #[test]
        fn a_commit_release_returns_its_place_and_cannot_bypass_the_guard() {
            isolated(|| {
                let p = making();
                queue(&p, true);
                assert_eq!(WORLD_LOAD_MARKED.load(Ordering::Relaxed), 2);
                DRAWN_COMMIT_LOW.store(true, Ordering::Relaxed);
                assert!(p.release_if_unasked(false));
                assert!(!p.world.load(Ordering::Relaxed));
                queue(&p, true);
                assert_eq!(p.queue_state.load(Ordering::Relaxed), NOT_QUEUED);
                assert_eq!(WORLD_LOAD_MARKED.load(Ordering::Relaxed), 1);
                DRAWN_COMMIT_LOW.store(false, Ordering::Relaxed);
                mark_for_world_load(&p);
                assert!(p.world.load(Ordering::Relaxed));
                assert_eq!(WORLD_LOAD_MARKED.load(Ordering::Relaxed), 2);
            });
        }

        #[test]
        fn world_load_places_taken_at_once_never_pass_the_cap() {
            isolated(|| {
                for places in [1, 3, 7] {
                    WORLD_LOAD_MARKED.store(1, Ordering::Relaxed);
                    WORLD_LOAD_CAP.store(1 + places, Ordering::Relaxed);
                    let pipelines: [_; 8] = std::array::from_fn(|_| making());
                    let start = std::sync::Barrier::new(pipelines.len());
                    std::thread::scope(|s| {
                        for p in &pipelines {
                            s.spawn(|| {
                                start.wait();
                                queue(p, true);
                            });
                        }
                    });
                    assert_eq!(pipelines.iter().filter(|p| p.world.load(Ordering::Relaxed)).count(), places);
                    assert_eq!(WORLD_LOAD_MARKED.load(Ordering::Relaxed), 1 + places as u64);
                }
            });
        }
    }

    #[test]
    fn world_load_cap_scales_with_commit_headroom() {
        const GIB: u64 = 1 << 30;
        let full_ram = Some(crate::host::PhysicalMemory { total_bytes: 64 * GIB, available_bytes: 32 * GIB });
        assert_eq!(world_load_cap(None, full_ram, true), 256, "unread commit: the floor");
        assert_eq!(world_load_cap(Some(0), full_ram, true), 256);
        assert_eq!(world_load_cap(Some(8 * GIB - 1), full_ram, true), 256);
        assert_eq!(world_load_cap(Some(8 * GIB), full_ram, true), 512);
        assert_eq!(world_load_cap(Some(16 * GIB - 1), full_ram, true), 512);
        assert_eq!(world_load_cap(Some(16 * GIB), full_ram, true), 1024);
        assert_eq!(world_load_cap(Some(32 * GIB - 1), full_ram, true), 1024);
        assert_eq!(world_load_cap(Some(32 * GIB), full_ram, true), 2048);
        assert_eq!(world_load_cap(Some(48 * GIB - 1), full_ram, true), 2048);
        assert_eq!(world_load_cap(Some(48 * GIB), full_ram, true), 4096);
        assert_eq!(world_load_cap(Some(u64::MAX), full_ram, true), 4096);
        // With the high tiers switched off the old 1024 ceiling holds.
        assert_eq!(world_load_cap(Some(u64::MAX), full_ram, false), 1024);
    }

    #[test]
    fn world_load_cap_guards_high_tiers_by_physical_ram() {
        const GIB: u64 = 1 << 30;
        let ram = |total, avail| Some(crate::host::PhysicalMemory { total_bytes: total, available_bytes: avail });
        // Low physical RAM + large pagefile cannot unlock 2048 or 4096.
        assert_eq!(world_load_cap(Some(64 * GIB), ram(16 * GIB, 12 * GIB), true), 1024);
        assert_eq!(world_load_cap(Some(64 * GIB), ram(24 * GIB, 18 * GIB), true), 1024);
        assert_eq!(world_load_cap(Some(64 * GIB), ram(31 * GIB, 20 * GIB), true), 2048);
        assert_eq!(world_load_cap(Some(64 * GIB), ram(61 * GIB, 16 * GIB - 1), true), 2048);
        assert_eq!(world_load_cap(Some(64 * GIB), ram(61 * GIB, 12 * GIB - 1), true), 1024);
        assert_eq!(world_load_cap(Some(32 * GIB), ram(30 * GIB, 12 * GIB), true), 2048);
        assert_eq!(world_load_cap(Some(48 * GIB), ram(46 * GIB, 16 * GIB), true), 4096);
        // Unreadable physical RAM locks tiers above 1024.
        assert_eq!(world_load_cap(Some(64 * GIB), None, true), 1024);
        assert_eq!(world_load_cap(Some(8 * GIB), None, true), 512);
        assert_eq!(world_load_cap(None, ram(64 * GIB, 48 * GIB), true), 256);
    }

    #[test]
    fn a_warmed_pipeline_is_queued_again_only_for_the_world_load() {
        assert!(!queue_skips_warmed(false, false));
        assert!(!queue_skips_warmed(false, true));
        assert!(queue_skips_warmed(true, false));
        assert!(!queue_skips_warmed(true, true));
    }

    #[test]
    fn world_load_window_needs_the_detour_and_closes() {
        let ended = 10_000;
        assert!(in_world_load(true, false, false, ended, ended + 5_000));
        assert!(!in_world_load(false, false, false, ended, ended + 5_000));
        assert!(!in_world_load(true, true, false, ended, ended + 5_000));
        assert!(!in_world_load(true, false, false, 0, 5_000));
        assert!(!in_world_load(true, false, true, ended, ended + 5_000));
        assert!(in_world_load(true, false, false, ended, ended + WORLD_LOAD_WINDOW_MS - 1));
        assert!(!in_world_load(true, false, false, ended, ended + WORLD_LOAD_WINDOW_MS));
    }

    #[test]
    fn a_panicked_make_leaves_the_pipeline_unavailable_and_the_worker_alive() {
        // larpcity cf0996a2 (LARP_PANIC_RECOVER on, the default).
        let p = Pending::new(Vec::new(), None);
        let next = Pending::new(Vec::new(), None);
        let ran = AtomicBool::new(false);
        p.catch_make(|| std::panic::resume_unwind(Box::new("simulated pipeline panic")));
        next.catch_make(|| ran.store(true, Ordering::Relaxed));
        assert!(matches!(p.made.get(), Some(None)));
        assert!(ran.load(Ordering::Relaxed));
    }

    #[test]
    fn commit_throttle_has_hysteresis() {
        assert!(!commit_throttled(false, 5 << 30, BULK_DEFAULT));
        assert!(commit_throttled(false, 3 << 30, BULK_DEFAULT));
        assert!(commit_throttled(true, 5 << 30, BULK_DEFAULT));
        assert!(!commit_throttled(true, 7 << 30, BULK_DEFAULT));
    }

    #[test]
    fn preload_kinds_floors_and_switch() {
        assert_eq!(preload_kind(true, false, Some(0)), PreloadKind::None);
        assert_eq!(preload_kind(false, true, Some(1)), PreloadKind::Special);
        assert_eq!(preload_kind(false, false, Some(0)), PreloadKind::DepthOnly);
        assert_eq!(preload_kind(false, false, Some(2)), PreloadKind::None);
        assert_eq!(preload_kind(false, false, None), PreloadKind::None);
        assert!(preload_headroom_allows(Some(5 << 30), Some(5 << 30), PRELOAD_DEPTH_ONLY_FLOOR));
        assert!(!preload_headroom_allows(Some(5 << 30), Some(3 << 30), PRELOAD_DEPTH_ONLY_FLOOR));
        assert!(!preload_headroom_allows(Some(1 << 30), Some(9 << 30), PRELOAD_SPECIAL_FLOOR));
        assert!(preload_headroom_allows(None, Some(0), PRELOAD_DEPTH_ONLY_FLOOR));
        assert!(preload_no_depth_value(None));
        assert!(preload_no_depth_value(Some("auto")));
        for off in ["0", "off", " OFF ", "drawn"] {
            assert!(!preload_no_depth_value(Some(off)), "{off}");
        }
    }

    #[test]
    fn ram_guard_has_hysteresis_and_is_off_when_asked() {
        assert!(!ram_throttled(true, false, 2500 << 20, BULK_DEFAULT));
        assert!(ram_throttled(true, false, 1 << 30, BULK_DEFAULT));
        assert!(ram_throttled(true, true, 2500 << 20, BULK_DEFAULT));
        assert!(!ram_throttled(true, true, 4 << 30, BULK_DEFAULT));
        assert!(!ram_throttled(false, false, 0, BULK_DEFAULT));
        assert!(!ram_throttled(false, true, 0, BULK_DEFAULT));
    }

    #[test]
    fn bulk_16g_thresholds_halve_both_guards_on_small_hosts() {
        // At most 16 GiB installed takes the halved thresholds (a 16 GiB PC
        // reports a little under); larger or unknown hosts keep the defaults,
        // and the switch off restores the defaults on every host.
        assert!(bulk_16g_applies(Some(16 << 30)));
        assert!(bulk_16g_applies(Some((16 << 30) - 1)));
        assert!(bulk_16g_applies(Some(8 << 30)));
        assert!(!bulk_16g_applies(Some(17 << 30)));
        assert!(!bulk_16g_applies(Some(32 << 30)));
        assert!(!bulk_16g_applies(None));
        assert!(!bulk_16g_applies(Some(0)));
        assert_eq!(bulk_thresholds_for(true, Some(16 << 30)), BULK_16G);
        assert_eq!(bulk_thresholds_for(false, Some(16 << 30)), BULK_DEFAULT);
        assert_eq!(bulk_thresholds_for(true, Some(32 << 30)), BULK_DEFAULT);
        assert_eq!(bulk_thresholds_for(true, None), BULK_DEFAULT);
        // Commit pauses below 2 GiB and resumes at 3 GiB on a 16 GiB host.
        assert!(!commit_throttled(false, BULK_16G.commit_low, BULK_16G));
        assert!(commit_throttled(false, BULK_16G.commit_low - 1, BULK_16G));
        assert!(commit_throttled(true, BULK_16G.commit_resume - 1, BULK_16G));
        assert!(!commit_throttled(true, BULK_16G.commit_resume, BULK_16G));
        // Free RAM pauses below 1 GiB and resumes at 1.5 GiB there.
        assert!(!ram_throttled(true, false, BULK_16G.ram_low, BULK_16G));
        assert!(ram_throttled(true, false, BULK_16G.ram_low - 1, BULK_16G));
        assert!(ram_throttled(true, true, BULK_16G.ram_resume - 1, BULK_16G));
        assert!(!ram_throttled(true, true, BULK_16G.ram_resume, BULK_16G));
        assert!(!ram_throttled(false, false, 0, BULK_16G));
        // The startup case upstream reports: 1-2 GiB free physical RAM on a
        // 16 GiB PC no longer pauses the extra workers (it does by default).
        assert!(!ram_throttled(true, false, 1500 << 20, BULK_16G));
        assert!(ram_throttled(true, false, 1500 << 20, BULK_DEFAULT));
        assert!(ram_throttled(true, true, 1500 << 20, BULK_16G));
        assert!(ram_throttled(true, true, 1500 << 20, BULK_DEFAULT));
        assert!(!ram_throttled(true, true, 1600 << 20, BULK_16G));
        assert!(ram_throttled(true, true, 1600 << 20, BULK_DEFAULT));
    }

    #[test]
    fn a_pipeline_the_manifest_passes_over_is_made_if_a_draw_asks_meanwhile() {
        use super::super::manifest::{Mode, Warm, warm_decision};
        let skip = warm_decision(Mode::On, true, true, true) == Warm::Skip;
        assert!(skip);
        // Released: not made, and counted as passed over by the manifest.
        let released = warm_or_make(skip, || -> (Option<u8>, bool) { panic!("not described") }, || true, || Some(1));
        assert_eq!(released, None);
        assert_eq!(passed_over_counted(skip, released.is_none()), (true, true));
        // A draw asked meanwhile: made after all, and counted as made.
        let made = warm_or_make(skip, || -> (Option<u8>, bool) { panic!("not described") }, || false, || Some(7));
        assert_eq!(made, Some(Some(7)));
        assert_eq!(passed_over_counted(skip, made.is_none()), (false, false));
        // Described, and passed over for its blob on disk without the manifest: no manifest count.
        let described = warm_or_make(false, || (None, true), || true, || Some(1));
        assert_eq!(described, None);
        assert_eq!(passed_over_counted(false, described.is_none()), (true, false));
        // Described and made: no release is asked.
        let made = warm_or_make(false, || (Some(3u8), false), || panic!("kept"), || None);
        assert_eq!(made, Some(Some(3)));
    }

    #[test]
    fn hide_banner_is_opt_in() {
        assert!(!parse_hide_banner(None));
        assert!(!parse_hide_banner(Some("0")));
        assert!(!parse_hide_banner(Some("")));
        assert!(parse_hide_banner(Some("1")));
        assert!(parse_hide_banner(Some(" On ")));
        assert!(parse_hide_banner(Some("TRUE")));
    }

    #[test]
    fn stuck_banner_stays_hidden_until_another_pipeline_finishes() {
        let finished = 100;
        let screen = (100, 110);
        // Normal background progress of a batch of ten or more is shown once per count.
        assert!(progress_banner_wanted(false, false, 110, None, screen, None, finished));
        assert!(!progress_banner_wanted(false, false, 110, Some(screen), screen, None, finished));
        // The stuck watchdog hides it at this finished count and leaves it hidden,
        // even when more pipelines are queued...
        assert!(!progress_banner_wanted(false, false, 130, None, (100, 130), Some(finished), finished));
        // ...until another pipeline finishes, or a new held batch asks for it.
        assert!(progress_banner_wanted(false, false, 110, None, (101, 110), Some(finished), 101));
        assert!(progress_banner_wanted(false, true, 110, None, screen, Some(finished), finished));
        assert!(!progress_banner_wanted(true, true, 110, None, screen, Some(finished), finished));
        // Tiny post-hold batches still do not flash the banner.
        assert!(!progress_banner_wanted(false, false, 5, None, (5, 5), None, 5));
    }

    #[test]
    fn pipeline_workers_override_is_clamped_and_optional() {
        assert_eq!(pipeline_workers_override(None), None);
        assert_eq!(pipeline_workers_override(Some("x")), None);
        assert_eq!(pipeline_workers_override(Some(" 6 ")).as_deref(), Some("6"));
        assert_eq!(pipeline_workers_override(Some("0")).as_deref(), Some("1"));
        assert_eq!(pipeline_workers_override(Some("99")).as_deref(), Some("24"));
    }

    #[test]
    fn commit_headroom_saturates_at_zero() {
        let commit = SystemCommit { used: 60 << 30, limit: 64 << 30, phys_free: 8 << 30 };
        assert_eq!(commit.headroom(), 4 << 30);
        let over_limit = SystemCommit { used: 65 << 30, ..commit };
        assert_eq!(over_limit.headroom(), 0);
    }

    #[test]
    fn a_full_world_load_stops_reading_the_commit_on_the_fast_path() {
        // Fast path (upstream PR #6845's truth table, plus every cap).
        for cap in [256usize, 512, 1024, 2048, 4096] {
            assert!(world_load_reads_commit(0, cap, true), "cap {cap}");
            assert!(world_load_reads_commit(64, cap, true), "cap {cap}");
            assert!(!world_load_reads_commit(65, cap, true), "cap {cap}");
            assert!(!world_load_reads_commit(cap as u64, cap, true), "cap {cap}");
            assert!(!world_load_reads_commit(cap as u64 + 64, cap, true), "cap {cap}");
        }
        // Off restores the old reading exactly: every stride multiple,
        // the cap included.
        assert!(world_load_reads_commit(0, 1024, false));
        assert!(world_load_reads_commit(64, 1024, false));
        assert!(!world_load_reads_commit(65, 1024, false));
        assert!(world_load_reads_commit(1024, 1024, false));
    }

    #[test]
    fn the_memory_status_and_performance_readings_describe_the_same_commit() {
        let page = 4096u64;
        let by_perf = commit_from_performance(1000, 2000, 400, page).expect("a reading");
        let by_memory =
            commit_from_memory_status(2000 * page, 1000 * page, 400 * page).expect("a reading");
        assert_eq!(by_perf.used, by_memory.used);
        assert_eq!(by_perf.limit, by_memory.limit);
        assert_eq!(by_perf.headroom(), by_memory.headroom());
        assert_eq!(by_perf.phys_free, by_memory.phys_free);

        assert!(commit_from_performance(1000, 2000, 400, 0).is_none());
        assert!(commit_from_performance(1000, 0, 400, page).is_none());
        assert!(commit_from_memory_status(0, 0, 400 * page).is_none());
        // Available past the total saturates the charge at zero.
        let over = commit_from_memory_status(100 * page, 200 * page, 0).expect("a reading");
        assert_eq!(over.used, 0);
        assert_eq!(over.headroom(), over.limit);
    }

    fn shader(stage: &'static str, name: &str) -> Arc<Shader> {
        Arc::new(Shader {
            stage,
            hash: name.to_owned(),
            container: Default::default(),
            builder_spilled: OnceLock::new(),
            translated: OnceLock::new(),
            quad: OnceLock::new(),
            rr_raw: OnceLock::new(),
            cull: false,
            composite: false,
        })
    }

    /// What worker `worker` pops, by its shaders' names.
    fn took(queue: &mut Queue, worker: usize) -> String {
        let p = queue.pop(worker).expect("a pipeline queued");
        p.shaders.iter().map(|s| s.hash.as_str()).collect::<Vec<_>>().join("+")
    }

    #[test]
    fn queued_lane_passes_over_a_shader_another_worker_compiles_first() {
        let [m1, m2, m3, m4] = ["m1", "m2", "m3", "m4"].map(|n| shader("mesh", n));
        let [pa, pb, pc, pd, pe, pf, pg] = ["pa", "pb", "pc", "pd", "pe", "pf", "pg"].map(|n| shader("pixel", n));
        let of = |m: &Arc<Shader>, p: &Arc<Shader>| Arc::new(Pending::new(vec![m.clone(), p.clone()], None));
        let mut queue = Queue::new();
        let [a1, a2, b1, c1] = [of(&m1, &pa), of(&m1, &pb), of(&m2, &pc), of(&m3, &pd)];
        for p in [&a1, &a2, &b1, &c1] {
            queue.push(p, QUEUED);
        }
        assert_eq!(took(&mut queue, 0), "m1+pa");
        // m1 is being compiled by worker 0: a2 waits, not compiled twice.
        assert_eq!(took(&mut queue, 1), "m2+pc");
        // One asked for by a draw goes first all the same.
        let asked = of(&m1, &pe);
        queue.push(&asked, REQUESTED);
        assert_eq!(took(&mut queue, 2), "m1+pe");
        // Worker 0 made a1: m1 is compiled, a2 is next again, in order.
        assert_eq!(took(&mut queue, 0), "m1+pb");
        assert_eq!(took(&mut queue, 1), "m3+pd");
        // With none to pass to, the front one is made anyway.
        let [e1, e2] = [of(&m4, &pf), of(&m4, &pg)];
        queue.push(&e1, QUEUED);
        queue.push(&e2, QUEUED);
        assert_eq!(took(&mut queue, 0), "m4+pf");
        assert_eq!(took(&mut queue, 1), "m4+pg");
        assert!(queue.pop(2).is_none());
        // A quad mask variant shares its base's mesh program, not its pixel one.
        let quad = Pending::quad_of(&a1);
        let [base, variant] = [a1.stage_keys().collect::<Vec<_>>(), quad.stage_keys().collect::<Vec<_>>()];
        assert_eq!(base[0], variant[0]);
        assert_ne!(base[1], variant[1]);
    }

    #[test]
    fn only_disk_warmed_unasked_pipelines_become_eligible_for_recreation() {
        let base = Arc::new(Pending::new(Vec::new(), None));
        let quad = Pending::quad_of(&base);
        for pipeline in [&*base, &quad] {
            pipeline.queue_state.store(MAKING, Ordering::Relaxed);
            pipeline.asked.store(u64::MAX, Ordering::Relaxed);
            // Resident: an existing blob must become a live pipeline, not be skipped.
            assert!(!pipeline.needs_blob_only(true));
            assert!(!pipeline.release_if_unasked(true));
            assert!(!pipeline.warmed.load(Ordering::Relaxed));
            assert_eq!(pipeline.queue_state.load(Ordering::Relaxed), MAKING);

            // Default: blob-only warmup; the pipeline is released for its first
            // draw to queue again.
            assert!(pipeline.needs_blob_only(false));
            pipeline.asked.store(0, Ordering::Relaxed);
            assert!(!pipeline.release_if_unasked(false));
            assert_eq!(pipeline.queue_state.load(Ordering::Relaxed), MAKING);

            pipeline.asked.store(u64::MAX, Ordering::Relaxed);
            assert!(pipeline.release_if_unasked(false));
            assert!(pipeline.warmed.load(Ordering::Relaxed));
            assert_eq!(pipeline.queue_state.load(Ordering::Relaxed), NOT_QUEUED);
        }
    }

    #[test]
    fn guarded_pipeline_completions_sample_even_with_interleaved_demand_and_honor_a_pause() {
        let builds = AtomicU64::new(0);
        let low = AtomicBool::new(false);
        // Guarded builds take the odd slots, ordinary draws all even slots.
        // The last guarded completion samples low headroom before retaining its PSO.
        for i in 1..=DRAWN_COMMIT_CHECK_STRIDE {
            let keep = retain_built_graphics(true, &builds, &low, || low.store(true, Ordering::Relaxed));
            assert_eq!(keep, i < DRAWN_COMMIT_CHECK_STRIDE);
            assert!(!retain_built_graphics(false, &builds, &low, || panic!("ordinary draw sampled")));
        }
        assert_eq!(builds.load(Ordering::Relaxed), DRAWN_COMMIT_CHECK_STRIDE);

        // A second speculative build already in flight sees the pause at completion.
        let keep = retain_built_graphics(true, &builds, &low, || panic!("already paused"));
        let unasked = Pending::new(vec![shader("pixel", "background")], None);
        assert!(unasked.release_if_unasked(keep));
        let demanded = Pending::new(vec![shader("pixel", "a draw asked during the build")], None);
        demanded.asked.store(1, Ordering::Relaxed);
        assert!(!demanded.release_if_unasked(keep));
    }

    #[test]
    fn drawn_pipeline_residency_defaults_on_with_opt_out_and_commit_guard() {
        assert!(parse_keep_drawn_pipelines(None));
        assert!(parse_keep_drawn_pipelines(Some("")));
        assert!(parse_keep_drawn_pipelines(Some("1")));
        assert!(parse_keep_drawn_pipelines(Some("on")));
        assert!(!parse_keep_drawn_pipelines(Some("0")));
        assert!(!parse_keep_drawn_pipelines(Some("off")));
        assert!(!parse_keep_drawn_pipelines(Some("FALSE")));
        assert!(!parse_keep_drawn_pipelines(Some(" no ")));

        assert!(drawn_commit_headroom_low(DRAWN_LOW_COMMIT_HEADROOM_BYTES - 1));
        assert!(!drawn_commit_headroom_low(DRAWN_LOW_COMMIT_HEADROOM_BYTES));
        assert!(!drawn_commit_headroom_low(16 << 30));

        // Low commit headroom pauses new retention even with the list on.
        assert!(drawn_residency_allowed(true, false));
        assert!(!drawn_residency_allowed(true, true));
        assert!(!drawn_residency_allowed(false, false));

        // Off for the process (offline precompile), preload runs, and opt-out.
        assert!(drawn_enabled(true, false, None));
        assert!(!drawn_enabled(false, false, None));
        assert!(!drawn_enabled(true, true, None));
        assert!(!drawn_enabled(true, false, Some("off")));
    }

    #[test]
    fn preload_runs_only_when_asked_for() {
        assert!(!preload_asked(None));
        // `set LARP_PRELOAD=0 && larp ...` in cmd keeps the space before `&&`.
        for off in ["0", "0 ", " 0", "", " ", "off", "OFF", "false", "no"] {
            assert!(!preload_asked(Some(off)), "{off:?}");
        }
        for on in ["1", " 1 ", "on", "True", "yes"] {
            assert!(preload_asked(Some(on)), "{on:?}");
        }
    }

    #[test]
    fn parse_wait_budget_handles_opt_in_values() {
        assert_eq!(parse_wait_budget(None), None);
        assert_eq!(parse_wait_budget(Some("")), None);
        assert_eq!(parse_wait_budget(Some("0")), None);
        assert_eq!(parse_wait_budget(Some(" 0 ")), None);
        assert_eq!(parse_wait_budget(Some("-5")), None);
        assert_eq!(parse_wait_budget(Some("invalid")), None);
        assert_eq!(parse_wait_budget(Some("8")), Some(Duration::from_millis(8)));
        assert_eq!(parse_wait_budget(Some(" 12 ")), Some(Duration::from_millis(12)));
    }

    #[test]
    fn the_compute_wait_cap_reads_its_switch() {
        // Unset, empty or unreadable: the default; 0: off.
        for unset in [None, Some(""), Some("invalid"), Some("-5")] {
            assert_eq!(parse_compute_cap(unset), Some(Duration::from_millis(3000)));
        }
        assert_eq!(parse_compute_cap(Some("0")), None);
        assert_eq!(parse_compute_cap(Some(" 0 ")), None);
        assert_eq!(parse_compute_cap(Some("1500")), Some(Duration::from_millis(1500)));
        assert_eq!(parse_compute_cap(Some(" 30000 ")), Some(Duration::from_millis(30_000)));
    }

    #[test]
    fn a_frames_compute_wait_is_its_own() {
        let mut spent = (u64::MAX, Duration::ZERO);
        // The first wait of a frame starts it at zero.
        assert!(time_for_frame(&mut spent, 7).is_some_and(|time| time.is_zero()));
        *time_for_frame(&mut spent, 7).unwrap() = Duration::from_secs(2);
        assert_eq!(spent, (7, Duration::from_secs(2)));
        // A delayed request of an older frame neither counts nor resets the
        // newer frame's time.
        assert!(time_for_frame(&mut spent, 6).is_none());
        assert_eq!(spent, (7, Duration::from_secs(2)));
        // A newer frame starts at zero.
        assert!(time_for_frame(&mut spent, 8).is_some_and(|time| time.is_zero()));
        assert_eq!(spent, (8, Duration::ZERO));
    }

    #[test]
    fn quad_mask_variants_skip_wait_budget_while_normal_pipelines_keep_dropped_once_guard() {
        let b = Some(Duration::from_millis(8));
        // With LARP_QUAD_VARIANT_WAIT=1, an unset budget keeps the default path.
        for lasting in [false, true] {
            for is_quad in [false, true] {
                for dropped_once in [false, true] {
                    assert_eq!(
                        budgeted_wait(lasting, is_quad, dropped_once, None, true),
                        BudgetedWait::DefaultPath
                    );
                }
            }
        }
        // Lasting pipelines keep the default wait path.
        assert_eq!(budgeted_wait(true, false, false, b, true), BudgetedWait::DefaultPath);
        assert_eq!(budgeted_wait(true, true, false, b, true), BudgetedWait::DefaultPath);
        // Non-lasting quad_mask variants skip spending wait budget (base fallback).
        assert_eq!(budgeted_wait(false, true, false, b, true), BudgetedWait::SkipQuadVariant);
        assert_eq!(budgeted_wait(false, true, true, b, true), BudgetedWait::SkipQuadVariant);
        // Normal non-lasting pipelines spend budget once, then fall back to DefaultPath.
        assert_eq!(
            budgeted_wait(false, false, false, b, true),
            BudgetedWait::Wait(Duration::from_millis(8))
        );
        assert_eq!(budgeted_wait(false, false, true, b, true), BudgetedWait::DefaultPath);
    }

    #[test]
    fn quad_mask_variants_skip_the_wait_by_default_and_can_opt_in() {
        let b = Some(Duration::from_millis(8));
        assert_eq!(budgeted_wait(false, true, false, b, false), BudgetedWait::SkipQuadVariant);
        assert_eq!(budgeted_wait(false, true, false, None, false), BudgetedWait::SkipQuadVariant);
        assert_eq!(budgeted_wait(false, true, true, None, false), BudgetedWait::SkipQuadVariant);
        assert_eq!(budgeted_wait(false, true, false, None, true), BudgetedWait::DefaultPath);
        // Lasting variants keep the default wait even when the switch is off.
        assert_eq!(budgeted_wait(true, true, false, None, false), BudgetedWait::DefaultPath);
        // Base pipelines are unchanged.
        assert_eq!(budgeted_wait(false, false, false, b, false), BudgetedWait::Wait(Duration::from_millis(8)));
        assert_eq!(budgeted_wait(false, false, true, b, false), BudgetedWait::DefaultPath);
    }

    /// A thread still on an older frame takes none of a newer frame's
    /// budget: reset for it, it waited a whole budget and the next thread
    /// on the newer frame another.
    #[test]
    fn a_thread_still_on_an_older_frame_takes_none_of_a_newer_frames_budget() {
        let budget = Duration::from_millis(500);
        let spent: Mutex<FrameSpent> = Mutex::new((None, Duration::ZERO));
        // Frame 11 waits and uses nearly nothing: all but that is given back.
        let mut ran = 0;
        run_with_frame_budget(&spent, budget, true, 11, |left| {
            assert_eq!(left, budget);
            ran += 1;
        });
        let after_11 = *spent.lock().unwrap();
        assert_eq!(after_11.0, Some(11));
        assert!(after_11.1 < budget);
        // A late thread of frame 10 gets no wait and leaves frame 11's
        // count as it is.
        run_with_frame_budget(&spent, budget, true, 10, |_| ran += 1);
        assert_eq!(ran, 1, "the older frame waited");
        assert_eq!(*spent.lock().unwrap(), after_11);
        // Frame 11 goes on with what it has left, not a fresh budget.
        run_with_frame_budget(&spent, budget, true, 11, |left| {
            assert_eq!(left, budget - after_11.1);
            ran += 1;
        });
        assert_eq!(ran, 2);
        // A newer frame begins with a whole budget.
        run_with_frame_budget(&spent, budget, true, 12, |left| {
            assert_eq!(left, budget);
            ran += 1;
        });
        assert_eq!(ran, 3);
        assert_eq!(spent.lock().unwrap().0, Some(12));
    }

    #[test]
    fn a_frame_whose_budget_is_taken_gives_a_second_thread_nothing() {
        let budget = Duration::from_millis(500);
        let spent: Mutex<FrameSpent> = Mutex::new((None, Duration::ZERO));
        // While one thread waits with the whole budget, another of the same
        // frame finds none left and does not wait.
        run_with_frame_budget(&spent, budget, true, 7, |left| {
            assert_eq!(left, budget);
            run_with_frame_budget(&spent, budget, true, 7, |_| panic!("a second budget in one frame"));
        });
    }

    /// Off (the default), the behaviour before the port: a frame other than
    /// the one the count holds resets it, so a late thread of the previous
    /// frame waits a whole budget again.
    #[test]
    fn without_the_switch_a_late_thread_resets_the_budget() {
        let budget = Duration::from_millis(500);
        let spent: Mutex<FrameSpent> = Mutex::new((None, Duration::ZERO));
        let mut waits: Vec<Duration> = Vec::new();
        run_with_frame_budget(&spent, budget, false, 11, |left| waits.push(left));
        assert_eq!(spent.lock().unwrap().0, Some(11));
        // The older frame takes a whole budget and leaves the count on 10.
        run_with_frame_budget(&spent, budget, false, 10, |left| waits.push(left));
        assert_eq!(waits.len(), 2);
        assert_eq!(waits[1], budget);
        assert_eq!(spent.lock().unwrap().0, Some(10));
        // And the newer frame starts again with a whole budget.
        run_with_frame_budget(&spent, budget, false, 11, |left| waits.push(left));
        assert_eq!(waits[2], budget);
    }
}

#[cfg(test)]
mod driver_cache_watchdog_tests {
    use super::{WARMING_CACHE, cache_needs_watchdog, startup_hold};
    use std::sync::atomic::Ordering;

    #[test]
    fn watchdog_covers_both_the_scan_and_a_live_driver_probe() {
        assert!(!cache_needs_watchdog(false, false));
        assert!(cache_needs_watchdog(true, false));
        assert!(cache_needs_watchdog(false, true));
        assert!(cache_needs_watchdog(true, true));
    }

    #[test]
    fn startup_hold_covers_the_clamp_with_trim_disabled_or_warm_skipped_or_completed() {
        use std::cell::Cell;
        use std::sync::OnceLock;

        for (adaptive, warm_clamp) in [(false, false), (true, false), (true, true)] {
            let pipeline = OnceLock::new();
            let creations = Cell::new(0);
            let calls = Cell::new(0);
            let warmed = Cell::new(false);
            let clamp = || {
                assert!(WARMING_CACHE.load(Ordering::Relaxed));
                calls.set(calls.get() + 1);
                pipeline.get_or_init(|| creations.set(creations.get() + 1));
            };
            startup_hold(
                adaptive,
                || {
                    assert!(WARMING_CACHE.load(Ordering::Relaxed));
                    assert_eq!(calls.get(), 0);
                    warmed.set(true);
                    if warm_clamp {
                        clamp();
                    }
                },
                clamp,
            );
            assert_eq!(warmed.get(), adaptive);
            assert_eq!(calls.get(), if warm_clamp { 2 } else { 1 });
            assert_eq!(creations.get(), 1);
            assert!(!WARMING_CACHE.load(Ordering::Relaxed));
        }
    }
}

#[cfg(test)]
mod commit_guard_resume_tests {
    use super::{commit_sample_wanted, drawn_commit_paused};

    const GIB: u64 = 1 << 30;

    #[test]
    fn pause_band_pauses_below_4_and_resumes_from_6_gib() {
        assert!(!drawn_commit_paused(false, 4 * GIB));
        assert!(drawn_commit_paused(false, 4 * GIB - 1));
        assert!(drawn_commit_paused(true, 5 * GIB));
        assert!(drawn_commit_paused(true, 6 * GIB - 1));
        assert!(!drawn_commit_paused(true, 6 * GIB));
        // a reading inside the band does not flip either way
        assert!(!drawn_commit_paused(false, 5 * GIB));
    }

    #[test]
    fn a_paused_guard_is_sampled_whatever_the_settings() {
        assert!(commit_sample_wanted(false, false, true));
        assert!(!commit_sample_wanted(false, false, false));
        assert!(commit_sample_wanted(true, false, false));
        assert!(commit_sample_wanted(false, true, false));
    }
}

#[cfg(test)]
mod stack_tests {
    use super::worker_stack_from;

    #[test]
    fn worker_stack_defaults_to_8_mib_native_and_64_mib_wine() {
        assert_eq!(worker_stack_from(None, false), Some(8 << 20));
        assert_eq!(worker_stack_from(None, true), Some(64 << 20));
        assert_eq!(worker_stack_from(Some("0"), false), None);
        assert_eq!(worker_stack_from(Some(" 16 "), false), Some(16 << 20));
        assert_eq!(worker_stack_from(Some("5000"), false), Some(1024 << 20));
        assert_eq!(worker_stack_from(Some("junk"), false), Some(8 << 20));
    }
}

#[cfg(test)]
mod done_wake_tests {
    use super::must_wake;

    #[test]
    fn the_lock_is_taken_only_when_a_waiter_is_counted_or_the_switch_is_off() {
        assert!(!must_wake(true, 0));
        assert!(must_wake(true, 1));
        assert!(must_wake(true, 7));
        assert!(must_wake(false, 0));
        assert!(must_wake(false, 3));
    }
}

#[cfg(test)]
mod cold_tests {
    use super::*;

    fn test_shader(stage: &'static str, hash: &str) -> Arc<Shader> {
        Arc::new(Shader {
            stage,
            hash: hash.to_owned(),
            container: Default::default(),
            builder_spilled: OnceLock::new(),
            translated: OnceLock::new(),
            quad: OnceLock::new(),
            rr_raw: OnceLock::new(),
            cull: false,
            composite: false,
        })
    }

    #[test]
    fn a_cold_pipeline_is_let_go_and_made_again_at_its_next_draw() {
        use super::super::created::cold::{COLD_AFTER_S, Cold, SWEEP_MOST};
        const MINUTE_US: u64 = 60_000_000;
        let after = COLD_AFTER_S * 1_000_000;
        let keys = [
            "0123456789abcdef0123456789abcdef",
            "fedcba9876543210fedcba9876543210",
            "00112233445566778899aabbccddeeff",
        ];
        let slots: Vec<Slot<Option<String>>> = (0..3).map(|_| Slot::new()).collect();
        let states: Vec<AtomicU8> = (0..3).map(|_| AtomicU8::new(MAKING)).collect();
        let mut last = [0u64; 3];
        let mut cold = Cold::default();
        for (i, slot) in slots.iter().enumerate() {
            assert!(slot.set(Some(format!("pso {i}"))).is_ok());
            cold.made(keys[i], i, 0);
        }
        // 0: a cutscene's, never drawn again; 1: a street's, drawn just now;
        // 2: an interior's, drawn 6 minutes ago.
        let now = 20 * MINUTE_US;
        last[1] = now - MINUTE_US;
        last[2] = now - 6 * MINUTE_US;
        for (i, &at) in last.iter().enumerate() {
            cold.drawn(keys[i], at);
        }
        // Level 0 (a 16 GB card, no pressure): nothing is looked at.
        assert_eq!(cold.sweep(now, after, false, |_| unreachable!()), 0);
        let mut chosen = Vec::new();
        assert_eq!(cold.sweep(now, after, true, |i| chosen.push(i)), 2);
        chosen.sort_unstable();
        assert_eq!(chosen, [0, 2]);
        assert!(chosen.len() <= SWEEP_MOST);
        // Pipeline 2 was drawn again between the sweep's choice and the let-go.
        last[2] = now;
        // A recording still holds what the slot lent it before the let-go.
        let lent = slots[0].get().unwrap().as_deref().unwrap();
        let mut held = Vec::new();
        for &i in &chosen {
            if let Some(taken) = evict_slot(&slots[i], &states[i], last[i], now, after) {
                held.push(taken);
            }
        }
        assert_eq!(held.len(), 1);
        assert_eq!(held[0].as_deref(), Some("pso 0"));
        // Kept (LIMBO, then the retire queue): the borrow is still good.
        assert_eq!(lent, "pso 0");
        assert!(slots[0].get().is_none());
        assert_eq!(states[0].load(Ordering::Relaxed), NOT_QUEUED);
        // The hot one is untouched.
        assert_eq!(slots[1].get().unwrap().as_deref(), Some("pso 1"));
        assert_eq!(slots[2].get().unwrap().as_deref(), Some("pso 2"));
        assert_eq!(states[2].load(Ordering::Relaxed), MAKING);
        // Its next draw finds it not queued and a worker makes it again into
        // the same slot from its blob.
        assert_eq!(states[0].load(Ordering::Relaxed), NOT_QUEUED);
        states[0].store(MAKING, Ordering::Relaxed);
        assert!(slots[0].set(Some("pso 0 again".into())).is_ok());
        assert!(cold.made(keys[0], 0, now).is_none());
        assert_eq!(slots[0].get().unwrap().as_deref(), Some("pso 0 again"));
        // Not again for the cold age.
        assert!(evict_slot(&slots[0], &states[0], now, now + after, after).is_none());
        assert!(evict_slot(&slots[0], &states[0], now, now + after + 1, after).is_some());
        drop(held);
    }

    #[test]
    fn only_a_retained_made_pipeline_is_let_go() {
        let after = super::super::created::cold::COLD_AFTER_S * 1_000_000;
        for state in [NOT_QUEUED, QUEUED, REQUESTED] {
            let slot = Slot::new();
            assert!(slot.set(Some(1u8)).is_ok());
            let state = AtomicU8::new(state);
            assert!(evict_slot(&slot, &state, 0, after + 1, after).is_none());
            assert!(slot.get().is_some());
        }
        let refused = Slot::<Option<u8>>::new();
        assert!(refused.set(None).is_ok());
        assert!(evict_slot(&refused, &AtomicU8::new(MAKING), 0, after + 1, after).is_none());
        let empty = Slot::<Option<u8>>::new();
        assert!(evict_slot(&empty, &AtomicU8::new(MAKING), 0, after + 1, after).is_none());
    }

    #[test]
    fn pinned_pipelines_never_enter_the_cold_book() {
        let compute = Arc::new(Pending::new(vec![test_shader("compute", "0123456789abcdef")], None));
        let preload = Arc::new(Pending::new(vec![test_shader("pixel", "0123456789abcdef")], None));
        preload.pinned.store(true, Ordering::Relaxed);
        // Drawn: a pinned preload is pinned for good.
        preload.asked.store(7, Ordering::Relaxed);
        let mut cull = test_shader("pixel", "0123456789abcdef");
        Arc::get_mut(&mut cull).unwrap().cull = true;
        let culls = Arc::new(Pending::new(vec![cull], None));
        for p in [&compute, &preload, &culls] {
            assert!(cold_pinned(p));
            cold_register_as(p, false);
            assert_eq!(p.cold.load(Ordering::Relaxed), COLD_PINNED);
            // A pinned bind costs one load.
            cold_touch(p);
            assert_eq!(p.last_us.load(Ordering::Relaxed), 0);
        }
        assert!(!cold_pinned(&Pending::new(vec![test_shader("pixel", "0123456789abcdef")], None)));
        // A worker's compute pipeline is never put in the book either.
        let compute = Arc::new(Pending::new(vec![test_shader("compute", "0123456789abcdef")], None));
        cold_preloaded(&compute, |_| true);
        assert_eq!(compute.cold.load(Ordering::Relaxed), COLD_UNTRACKED);
    }

    /// A book of its own for a test (the static one is the run's).
    fn test_book() -> ColdBook {
        ColdBook { cold: Default::default(), tracked: Vec::new(), preloads: Vec::new() }
    }

    #[test]
    fn a_tight_card_unpins_the_preloads_never_drawn_after_the_grace() {
        use super::super::created::cold::{COLD_AFTER_S, TIGHT_COLD_AFTER_S};
        // Only a card of at most 12 GiB, only past 120 s of gameplay.
        assert!(!unpins_preloads(false, u64::MAX));
        assert!(!unpins_preloads(true, PRELOAD_GRACE_US - 1));
        assert!(unpins_preloads(true, PRELOAD_GRACE_US));

        let never = Arc::new(Pending::new(vec![test_shader("pixel", "0123456789abcdef")], None));
        let drawn = Arc::new(Pending::new(vec![test_shader("pixel", "fedcba9876543210")], None));
        let gone = Arc::new(Pending::new(vec![test_shader("pixel", "00112233aabbccdd")], None));
        let mut book = test_book();
        for p in [&never, &drawn, &gone] {
            p.pinned.store(true, Ordering::Relaxed);
            assert!(p.cold.compare_exchange(COLD_UNTRACKED, COLD_PINNED, Ordering::Relaxed, Ordering::Relaxed).is_ok());
            p.last_us.store(1_000, Ordering::Relaxed);
            book.preloads.push(p.clone());
        }
        drawn.asked.store(42, Ordering::Relaxed);
        let made = |p: &Pending| !std::ptr::eq(p, &*gone);
        assert_eq!(unpin_preloads(&mut book, made), 1);
        assert!(book.preloads.is_empty());
        // The one never drawn is tracked as any other, its make its last bind.
        assert_eq!(never.cold.load(Ordering::Relaxed), COLD_TRACKED);
        assert!(!never.pinned.load(Ordering::Relaxed));
        assert!(!cold_pinned(&never));
        assert_eq!(book.tracked.len(), 1);
        assert_eq!(book.cold.len(), 1);
        // The drawn one stays pinned; the one no longer made just leaves.
        assert_eq!(drawn.cold.load(Ordering::Relaxed), COLD_PINNED);
        assert!(drawn.pinned.load(Ordering::Relaxed));
        assert_eq!(gone.cold.load(Ordering::Relaxed), COLD_PINNED);
        // Cold after the tight card's 90 s, not before; a 16 GB card's 120 s later.
        let tight = TIGHT_COLD_AFTER_S * 1_000_000;
        let mut chosen = Vec::new();
        assert_eq!(book.cold.sweep(1_000 + tight, tight, true, |p| chosen.push(p)), 0);
        assert_eq!(book.cold.sweep(1_000 + tight + 2_000_000, COLD_AFTER_S * 1_000_000, true, |p| chosen.push(p)), 0);
        assert_eq!(book.cold.sweep(1_000 + tight + 4_000_000, tight, true, |p| chosen.push(p)), 1);
        assert!(Arc::ptr_eq(&chosen[0], &never));
        // Drawn once tracked: its bind keeps it (touch notes it).
        never.cold.store(COLD_TRACKED, Ordering::Relaxed);
        never.last_us.store(1, Ordering::Relaxed);
        cold_touch(&never);
        assert!(never.last_us.load(Ordering::Relaxed) >= 1);
    }

    #[test]
    fn a_workers_preload_enters_the_book_by_its_tier() {
        // Not of the drawn tier (no depth, predicted, kept extra): tracked
        // from its make, let go once cold under pressure.
        let effect = Arc::new(Pending::new(vec![test_shader("pixel", "0123456789abcdef")], None));
        // Not made (refused, released): nothing.
        cold_preloaded(&effect, |_| false);
        assert_eq!(effect.cold.load(Ordering::Relaxed), COLD_UNTRACKED);
        let before = crate::host::now_us();
        cold_preloaded(&effect, |_| true);
        assert_eq!(effect.cold.load(Ordering::Relaxed), COLD_TRACKED);
        assert!(effect.last_us.load(Ordering::Relaxed) >= before);
        // Once only.
        cold_preloaded(&effect, |_| true);
        // The drawn tier's: pinned, listed for a tight card's rule.
        let drawn_tier = Arc::new(Pending::new(vec![test_shader("pixel", "fedcba9876543210")], None));
        drawn_tier.pinned.store(true, Ordering::Relaxed);
        cold_preloaded(&drawn_tier, |_| true);
        assert_eq!(drawn_tier.cold.load(Ordering::Relaxed), COLD_PINNED);
        let held = COLD.lock().unwrap_or_else(|e| e.into_inner());
        let book = held.as_ref().expect("a book");
        assert_eq!(book.tracked.iter().filter(|p| Arc::ptr_eq(p, &effect)).count(), 1);
        assert!(book.preloads.iter().any(|p| Arc::ptr_eq(p, &drawn_tier)));
        assert!(!book.tracked.iter().any(|p| Arc::ptr_eq(p, &drawn_tier)));
        // Asked for before its make finished: its draws' binds track it.
        let asked = Arc::new(Pending::new(vec![test_shader("pixel", "00112233aabbccdd")], None));
        asked.asked.store(3, Ordering::Relaxed);
        drop(held);
        cold_preloaded(&asked, |_| true);
        assert_eq!(asked.cold.load(Ordering::Relaxed), COLD_UNTRACKED);
    }

    #[test]
    fn gameplay_time_counts_from_the_first_sweep_in_play() {
        // The run's clock (static): only its monotony and start are checked.
        let start = PLAY_SINCE_US.load(Ordering::Relaxed);
        if start == u64::MAX {
            assert_eq!(played_us(5_000_000, false), 0);
            assert_eq!(played_us(6_000_000, true), 0);
            assert_eq!(played_us(6_000_000 + PRELOAD_GRACE_US, false), PRELOAD_GRACE_US);
        } else {
            assert_eq!(played_us(start + 7, true), 7);
        }
        assert!(!in_play(true, 10_000));
        assert!(!in_play(false, IN_PLAY_AFTER_PRESENTS - 1));
        assert!(in_play(false, IN_PLAY_AFTER_PRESENTS));
    }

    #[test]
    fn an_empty_cold_book_reads_no_memory_figures() {
        // A book with nothing tracked and no unpinning: the (costly)
        // pressure gate is never asked.
        let at = SweepAt { now_us: u64::MAX, after_us: 0, unpin: false };
        let tracked = COLD.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|b| !b.tracked.is_empty());
        if !tracked {
            assert_eq!(cold_sweep(at, || unreachable!()), 0);
        }
        // With the off-switch the sweep never runs: the switch reads as off.
        assert!(!super::super::created::cold::enabled_from(Some("0")));
        assert!(!super::super::created::cold::enabled_from(None));
    }

    #[test]
    fn the_live_count_falls_with_each_pipeline_let_go() {
        let live = live_count();
        let evicted = EVICTED.load(Ordering::Relaxed);
        // A let-go with nothing kept never wraps.
        assert!(live >= KEPT_FOR_DRAWS.load(Ordering::Relaxed).saturating_sub(evicted));
        assert_eq!(evict(&[], 0, 0), 0);
        assert_eq!(EVICTED.load(Ordering::Relaxed), evicted);
    }
}
