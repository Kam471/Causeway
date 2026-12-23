//! The title's G-buffer, watched while DLSS Ray Reconstruction is the
//! upscaler (`crate::dlss`): its guides (diffuse and specular albedo,
//! normals, roughness) come from the targets of the title's opaque deferred
//! pass. Ported from DropItLikeItsHot (`dilih-gpu` `streamline/rr.rs`).
//!
//! The set (`known-pipelines.bin`: 5,427 opaque deferred pipelines declare
//! it) is `[29, 28, 28, 28, 34, 28]` with depth: RGBA8 sRGB, RGBA8 x3,
//! RG16F, RGBA8. Read from its pixel shaders' translations:
//!
//! - 0 (sRGB): `base * (1 - metalness)`, the diffuse albedo.
//! - 1: red smoothness (`1 - roughness`); green, blue, alpha a 24-bit
//!   octahedral world normal, 12 bits a side, low byte in green.
//! - 2: `sqrt(1 - sqrt(1 - F0))` per channel: the specular albedo, encoded.
//! - 4 (RG16F): motion vectors; 3 and 5: no guide.
//!
//! Slots 0 to 2 go through [`crate::rrdecode`] before they are handed to
//! ray reconstruction.

use std::sync::{Arc, Mutex, Weak};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};

use crate::object::This;
use crate::resource::HostTexture;

// DXGI formats of the title's deferred pass.
const RGBA8_UNORM: u32 = 28;
const RGBA8_UNORM_SRGB: u32 = 29;
const RG16_FLOAT: u32 = 34;
/// The G-buffer's colour targets.
const COLOUR_TARGETS: usize = 6;
/// The slot of the motion vectors.
const MOTION_SLOT: usize = 4;
/// The slots the guides are read from: albedo, normals with smoothness,
/// specular.
const GUIDE_SLOTS: [usize; 3] = [0, 1, 2];

/// Frames a G-buffer seen stays good for the upscaling (its targets are the
/// same textures from frame to frame; this drops a set the title stopped
/// binding: a menu, a load).
pub(crate) const FRESH_FRAMES: u64 = 8;

/// What `LARP_RR_FRESH_FRAMES` gives with no number: a G-buffer seen stays good this long, so a black
/// fade or cut (no G-buffer bound for some frames) does not drop ray reconstruction to the plain
/// upscaler and back. Source recompdev/tequila 94e3ef8 (author recompdev), GPL-3.0.
const DEFAULT_FRESH_FRAMES: u64 = 30;

/// The frames a G-buffer seen stays good: `LARP_RR_FRESH_FRAMES=<1..600>`, [`DEFAULT_FRESH_FRAMES`]
/// when unset, [`FRESH_FRAMES`] (the old value) with `0` or `off`.
pub(crate) fn fresh_frames_from(value: Option<&str>) -> u64 {
    match value.map(str::trim) {
        None | Some("") => DEFAULT_FRESH_FRAMES,
        Some(v) if v == "0" || v.eq_ignore_ascii_case("off") => FRESH_FRAMES,
        Some(v) => v.parse::<u64>().map_or(DEFAULT_FRESH_FRAMES, |n| n.clamp(1, 600)),
    }
}

fn fresh_frames() -> u64 {
    static FRAMES: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *FRAMES.get_or_init(|| fresh_frames_from(std::env::var("LARP_RR_FRESH_FRAMES").ok().as_deref()))
}

/// Whether LARP_RR_KEEP_LARGER_GBUFFER opts in: only an explicit truthy
/// value (1, on, true, yes; any case, padded is fine) enables it. Unset,
/// empty and anything else (0, off, false, no, junk) is off: the default is
/// exactly the old behaviour (every bind replaces the seen G-buffer).
pub(crate) fn keep_larger_gbuffer_from(value: Option<&str>) -> bool {
    matches!(
        value.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("1" | "on" | "true" | "yes")
    )
}

fn keep_larger_gbuffer() -> bool {
    static KEEP: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *KEEP.get_or_init(|| {
        keep_larger_gbuffer_from(std::env::var("LARP_RR_KEEP_LARGER_GBUFFER").ok().as_deref())
    })
}

/// Whether a render target set (eight colour formats, then depth's) is the
/// title's G-buffer: RGBA8 (sRGB or not) in slots 0 to 3 and 5, RG16F in
/// slot 4, nothing in 6 and 7, with depth. Its blended decal pipelines draw
/// into six RGBA8 targets instead.
pub(crate) fn is_gbuffer(formats: &[u32; 9]) -> bool {
    let rgba8 = |f: u32| f == RGBA8_UNORM || f == RGBA8_UNORM_SRGB;
    (0..COLOUR_TARGETS).all(|s| {
        if s == MOTION_SLOT {
            formats[s] == RG16_FLOAT
        } else {
            rgba8(formats[s])
        }
    }) && formats[COLOUR_TARGETS..8].iter().all(|&f| f == 0)
        && formats[8] != 0
}

/// Whether a G-buffer seen at frame `seen` of `size` can guide an upscaling
/// at frame `now` of a `render`-sized scene.
pub(crate) fn usable(
    seen: u64,
    now: u64,
    size: [u32; 2],
    render: [u32; 2],
) -> Result<(), &'static str> {
    usable_within(seen, now, size, render, fresh_frames())
}

fn usable_within(
    seen: u64,
    now: u64,
    size: [u32; 2],
    render: [u32; 2],
    fresh: u64,
) -> Result<(), &'static str> {
    if now.saturating_sub(seen) > fresh {
        return Err("no G-buffer bound in the last frames");
    }
    if size[0] < render[0] || size[1] < render[1] {
        return Err("the G-buffer is smaller than the scene");
    }
    Ok(())
}

/// Binds are watched (ray reconstruction was asked for and can run).
static WATCHING: AtomicBool = AtomicBool::new(false);

pub(crate) fn watch(on: bool) {
    WATCHING.store(on, Relaxed);
}

/// Whether render target binds are to be shown to [`targets_bound`].
pub(crate) fn watching() -> bool {
    WATCHING.load(Relaxed)
}

/// The last G-buffer bound: the title resources in the guide slots, whether
/// the albedo target was bound sRGB, its size, frame, and paired `(vectors, depth)` resources
/// along with weak references to their host backing textures for safe alias matching.
#[derive(Clone)]
struct Seen {
    slots: [usize; 3],
    albedo_srgb: bool,
    size: [u32; 2],
    frame: u64,
    vectors: usize,
    depth: usize,
    vectors_backing: Option<Weak<HostTexture>>,
    depth_backing: Option<Weak<HostTexture>>,
    /// The nine formats the bind was recognised by (eight colour, then
    /// depth), kept so a size change can tell a same-layout bind from a
    /// differently laid-out one without logging resource ids.
    formats: [u32; 9],
}

/// Whether a fresh, larger old should survive a smaller new bind (the
/// LARP_RR_KEEP_LARGER_GBUFFER opt-in): new must be no larger than old in
/// either dimension and smaller in at least one, old must still be within
/// fresh frames of now, and the guide slots and formats must be the same.
/// Anything else overwrites, exactly as before.
///
/// Keeping old rests on the assumption above (FRESH_FRAMES): the guide
/// targets are the same textures frame to frame, so a transient smaller
/// same-layout bind (a pause/menu pass) does not mean the scene's guides
/// shrank. The risk, why this is opt-in: if the title really does render
/// the scene at the smaller size for a while, ray reconstruction keeps
/// reading the larger bind's stale guides for up to fresh frames after it,
/// instead of falling back to Super Resolution at once.
fn should_keep_seen(old: Option<&Seen>, new: &Seen, enabled: bool, now: u64, fresh: u64) -> bool {
    let Some(old) = old else { return false };
    if !enabled {
        return false;
    }
    let smaller = new.size[0] <= old.size[0]
        && new.size[1] <= old.size[1]
        && (new.size[0] < old.size[0] || new.size[1] < old.size[1]);
    smaller
        && now.saturating_sub(old.frame) <= fresh
        && old.slots == new.slots
        && old.formats == new.formats
}

/// The seen G-buffer after a bind: old kept under should_keep_seen, else
/// the new bind (same size refreshes its frame; larger or differently laid
/// out or stale replaces it).
fn next_seen(old: Option<&Seen>, new: &Seen, enabled: bool, now: u64, fresh: u64) -> Seen {
    if should_keep_seen(old, new, enabled, now, fresh) {
        old.expect("kept seen").clone()
    } else {
        new.clone()
    }
}

/// How many frames a just-replaced larger G-buffer may still guide a
/// dispatch when the newest bind is smaller than the scene
/// (`LARP_RR_KEEP_USABLE_GBUFFER`): a short window only, so a real change
/// of the scene size falls back as before.
const USABLE_GBUFFER_FRAMES: u64 = 4;
/// How many distinct recent G-buffer binds the fallback history keeps.
const SEEN_HISTORY: usize = 8;

/// Whether `LARP_RR_KEEP_USABLE_GBUFFER` is on (the default): unset, empty
/// and anything except `0`, `off`, `false` or `no` (trimmed, any case) is on;
/// off restores the old single-seen behaviour exactly.
pub(crate) fn keep_usable_gbuffer_from(value: Option<&str>) -> bool {
    match value.map(str::trim) {
        None | Some("") => true,
        Some(v) => !matches!(v.to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"),
    }
}

fn keep_usable_gbuffer() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = keep_usable_gbuffer_from(std::env::var("LARP_RR_KEEP_USABLE_GBUFFER").ok().as_deref());
        crate::said_switch(
            "LARP_RR_KEEP_USABLE_GBUFFER",
            on,
            "DLSS Ray Reconstruction: a transient smaller G-buffer bind keeps the last usable guides for up to 4 frames",
        )
    })
}

/// The newest fresh G-buffer at least `render` in size: the latest bind when
/// it is usable, else (with `keep_usable` on) the most recent history entry
/// with the same formats, at most `window` frames old. Empty when none is
/// usable: the caller reports `usable(latest)`'s error as before.
fn usable_picks(
    history: &[Seen],
    latest: &Seen,
    now: u64,
    render: [u32; 2],
    window: u64,
    fresh: u64,
    keep_usable: bool,
) -> Vec<Seen> {
    if usable_within(latest.frame, now, latest.size, render, fresh).is_ok() {
        return vec![latest.clone()];
    }
    if !keep_usable {
        return Vec::new();
    }
    history
        .iter()
        .rev()
        .filter(|e| {
            e.formats == latest.formats
                && now.saturating_sub(e.frame) <= window
                && usable_within(e.frame, now, e.size, render, fresh).is_ok()
        })
        .cloned()
        .collect()
}

/// One recorded bind: refreshes an existing entry matching `(size, vectors, depth)`
/// (LMB v0.8.1 pairing), else pushes it; bounded to [`SEEN_HISTORY`].
fn record_history(history: &mut Vec<Seen>, seen: Seen) {
    if let Some(at) = history
        .iter()
        .position(|s| s.size == seen.size && s.vectors == seen.vectors && s.depth == seen.depth)
    {
        history[at] = seen;
        return;
    }
    if history.len() >= SEEN_HISTORY
        && let Some((at, evicted)) = history
            .iter()
            .enumerate()
            .min_by_key(|(_, s)| (s.frame, area(s.size)))
    {
        if evicted.frame == seen.frame && area(evicted.size) > area(seen.size) {
            return;
        }
        history.swap_remove(at);
    }
    history.push(seen);
}

fn area(size: [u32; 2]) -> u64 {
    u64::from(size[0]) * u64::from(size[1])
}

#[cfg(test)]
fn same_target(seen: usize, named: usize) -> bool {
    seen != 0 && seen == named
}

fn same_target_backing(
    seen: usize,
    seen_backing: Option<&Weak<HostTexture>>,
    named: usize,
    named_backing: Option<&Arc<HostTexture>>,
) -> bool {
    if seen == 0 || named == 0 {
        return false;
    }
    if seen == named {
        return true;
    }
    let (Some(seen_weak), Some(named_arc)) = (seen_backing, named_backing) else {
        return false;
    };
    seen_weak.upgrade().is_some_and(|seen_arc| Arc::ptr_eq(&seen_arc, named_arc))
}

#[cfg(test)]
fn pairs(seen: (usize, usize), dispatch: (usize, usize)) -> bool {
    same_target(seen.0, dispatch.0) && same_target(seen.1, dispatch.1)
}

/// Like [`pairs`], but when the caller (`draw.rs`) has not yet passed the bound
/// depth (`seen.depth == 0`), matches on `vectors` alone so transient secondary
/// passes with different motion vectors cannot hijack the main scene G-buffer.
#[cfg(test)]
fn pairs_or_vectors(seen: (usize, usize), dispatch: (usize, usize)) -> bool {
    if seen.1 != 0 {
        pairs(seen, dispatch)
    } else {
        same_target(seen.0, dispatch.0)
    }
}

fn pairs_or_vectors_backing(
    seen: &Seen,
    dispatch: (usize, usize),
    dispatch_backings: (Option<&Arc<HostTexture>>, Option<&Arc<HostTexture>>),
) -> bool {
    let v_match = same_target_backing(
        seen.vectors,
        seen.vectors_backing.as_ref(),
        dispatch.0,
        dispatch_backings.0,
    );
    if !v_match {
        return false;
    }
    if seen.depth != 0 {
        same_target_backing(
            seen.depth,
            seen.depth_backing.as_ref(),
            dispatch.1,
            dispatch_backings.1,
        )
    } else {
        true
    }
}

/// Weak backing pair for the last matched main scene G-buffer dispatch.
#[derive(Clone)]
struct MainPair {
    vectors: usize,
    depth: usize,
    vectors_backing: Option<Weak<HostTexture>>,
    depth_backing: Option<Weak<HostTexture>>,
}

impl MainPair {
    fn matches(&self, seen: &Seen) -> bool {
        let v_live = seen.vectors_backing.as_ref().and_then(Weak::upgrade);
        let d_live = seen.depth_backing.as_ref().and_then(Weak::upgrade);
        let v_match = same_target_backing(
            self.vectors,
            self.vectors_backing.as_ref(),
            seen.vectors,
            v_live.as_ref(),
        );
        if !v_match {
            return false;
        }
        if self.depth != 0 && seen.depth != 0 {
            same_target_backing(
                self.depth,
                self.depth_backing.as_ref(),
                seen.depth,
                d_live.as_ref(),
            )
        } else {
            true
        }
    }
}

/// True when `new` is a transient secondary bind (different `(vectors, depth)` pair)
/// while a fresh `prior` matching the active main scene pair is already tracked.
fn is_secondary_bind(
    prior: Option<&Seen>,
    new: &Seen,
    main: Option<&MainPair>,
    now: u64,
    fresh: u64,
) -> bool {
    let (Some(prior), Some(main)) = (prior, main) else {
        return false;
    };
    now.saturating_sub(prior.frame) <= fresh && main.matches(prior) && !main.matches(new)
}

#[derive(Clone, Copy)]
struct Sighting {
    frame: u64,
    size: [u32; 2],
    own: bool,
}

fn pick(seen: &[Sighting], now: u64, render: [u32; 2], fresh: u64) -> Result<usize, &'static str> {
    let is_fresh = |s: &Sighting| usable_within(s.frame, now, s.size, render, fresh).is_ok();
    let best = seen
        .iter()
        .enumerate()
        .filter(|(_, s)| s.own && is_fresh(s))
        .min_by_key(|(_, s)| (now.saturating_sub(s.frame), area(s.size)));
    if let Some((at, _)) = best {
        return Ok(at);
    }
    if seen.is_empty() {
        return Err("no G-buffer bound yet");
    }
    if let Some(s) = seen.iter().filter(|s| s.own).max_by_key(|s| s.frame) {
        return usable_within(s.frame, now, s.size, render, fresh)
            .and(Err("no G-buffer bound in the last frames"));
    }
    seen.iter()
        .enumerate()
        .filter(|(_, s)| is_fresh(s))
        .min_by_key(|(_, s)| (now.saturating_sub(s.frame), std::cmp::Reverse(area(s.size))))
        .map(|(at, _)| at)
        .ok_or("no G-buffer pass wrote the dispatch's motion vectors and depth")
}

static NOT_OWN_TAKEN: AtomicU64 = AtomicU64::new(0);
static GUIDE_TARGETS: [AtomicUsize; 3] = [const { AtomicUsize::new(0) }; 3];
static GUIDES_PLANNED: AtomicU64 = AtomicU64::new(u64::MAX);

pub(crate) fn guides_planned() {
    GUIDES_PLANNED.store(crate::frame::current(), Relaxed);
}

fn not_own_taken(seen: (usize, usize), dispatch: (usize, usize), size: [u32; 2]) {
    let taken = NOT_OWN_TAKEN.fetch_add(1, Relaxed);
    if taken < 8 || taken % 4096 == 0 {
        tracing::warn!(
            seen_vectors = format_args!("{:#x}", seen.0),
            seen_depth = format_args!("{:#x}", seen.1),
            dispatch_vectors = format_args!("{:#x}", dispatch.0),
            dispatch_depth = format_args!("{:#x}", dispatch.1),
            ?size,
            taken = taken + 1,
            "DLSS Ray Reconstruction: no G-buffer pass wrote the dispatch's motion vectors and depth; the freshest \
             largest pass is taken"
        );
    }
}

/// What the bind history holds: the last seen main G-buffer, the recent binds,
/// and the last matched main scene `(vectors, depth)` pair.
struct SeenState {
    latest: Option<Seen>,
    history: Vec<Seen>,
    main: Option<MainPair>,
}

static SEEN: Mutex<SeenState> = Mutex::new(SeenState { latest: None, history: Vec::new(), main: None });

/// What the size-change logger remembers: under `LARP_RR_GBUFFER_LOG_MS=0`
/// only the last key (old behaviour: a repeated kept-larger bind logs once);
/// with a cooldown, the last time each (old, new, kept) key was logged.
#[derive(Default)]
struct SizeChangeLog {
    keys: Vec<(([u32; 2], [u32; 2], bool), u64)>,
}

static SIZE_CHANGE_LOGGED: Mutex<SizeChangeLog> = Mutex::new(SizeChangeLog { keys: Vec::new() });

/// `LARP_RR_GBUFFER_LOG_MS` (default 5000; 0 restores one line per flip):
/// how long each (old size, new size, kept) change is quiet after logging.
fn parse_gbuffer_log_ms(value: Option<&str>) -> u64 {
    match value.map(str::trim) {
        None | Some("") => 5000,
        Some(v) => v.parse::<u64>().map_or(5000, |ms| ms.min(600_000)),
    }
}

fn gbuffer_log_ms() -> u64 {
    static MS: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *MS.get_or_init(|| parse_gbuffer_log_ms(std::env::var("LARP_RR_GBUFFER_LOG_MS").ok().as_deref()))
}

fn log_clock_ms() -> u64 {
    static T0: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    T0.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64
}

/// Whether this size change still needs its log line, marking it logged.
/// With `cooldown_ms == 0` this is the old behaviour exactly: only the same
/// key logged immediately before is suppressed. With a cooldown, each key
/// is logged at most once per cooldown, so a 720<->736 burst does not write
/// hundreds of alternating lines a second.
fn size_change_to_log(
    log: &mut SizeChangeLog,
    key: ([u32; 2], [u32; 2], bool),
    now_ms: u64,
    cooldown_ms: u64,
) -> bool {
    if cooldown_ms == 0 {
        let repeated = log.keys.len() == 1 && log.keys[0].0 == key;
        if repeated {
            false
        } else {
            log.keys.clear();
            log.keys.push((key, now_ms));
            true
        }
    } else if let Some((_, at)) = log.keys.iter_mut().find(|(k, _)| *k == key) {
        if now_ms.saturating_sub(*at) < cooldown_ms {
            false
        } else {
            *at = now_ms;
            true
        }
    } else {
        if log.keys.len() >= 32 {
            log.keys.remove(0);
        }
        log.keys.push((key, now_ms));
        true
    }
}

/// Render targets were bound (`crate::draw`): forwards to
/// [`targets_bound_with_depth`] with `depth = 0` so callers outside this module
/// keep compiling until wired to pass `self.depth`.
#[allow(dead_code)]
pub(crate) fn targets_bound(formats: &[u32; 9], slots: &[usize; 8]) {
    targets_bound_with_depth(formats, slots, 0);
}

/// Render targets were bound with the associated depth resource for exact
/// `(vectors, depth)` G-buffer pairing (ported from LMB v0.8.1).
pub(crate) fn targets_bound_with_depth(formats: &[u32; 9], slots: &[usize; 8], depth: usize) {
    if !watching() || !is_gbuffer(formats) {
        return;
    }
    let Some(first) = crate::resource::host_resource(slots[0] as This) else {
        return;
    };
    // SAFETY: a live texture.
    let desc = unsafe { first.GetDesc() };
    let live_backing = |handle: usize| {
        if handle == 0 {
            None
        } else {
            crate::resource::host_copy(handle as This).map(|copy| Arc::downgrade(&copy))
        }
    };
    let seen = Seen {
        slots: GUIDE_SLOTS.map(|s| slots[s]),
        albedo_srgb: formats[0] == RGBA8_UNORM_SRGB,
        size: [desc.Width as u32, desc.Height],
        frame: crate::frame::current(),
        vectors: slots[MOTION_SLOT],
        depth,
        vectors_backing: live_backing(slots[MOTION_SLOT]),
        depth_backing: live_backing(depth),
        formats: *formats,
    };
    let fresh = fresh_frames();
    let mut state = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    record_history(&mut state.history, seen.clone());
    // Transient secondary binds (e.g. [2560,736] or [1024,1024] with different
    // motion vectors/depth) stay in history for explicit queries without displacing
    // the fresh main scene G-buffer or spamming size-change logs.
    if is_secondary_bind(state.latest.as_ref(), &seen, state.main.as_ref(), seen.frame, fresh) {
        return;
    }
    let prior = state.latest.clone();
    match prior.as_ref() {
        None => {
            tracing::info!(size = ?seen.size, ?formats, "DLSS Ray Reconstruction: the title's G-buffer found (its guides come from it)");
        }
        Some(old) if old.size != seen.size => {
            let keep = should_keep_seen(Some(old), &seen, keep_larger_gbuffer(), seen.frame, fresh);
            let key = (old.size, seen.size, keep);
            let log = size_change_to_log(
                &mut SIZE_CHANGE_LOGGED.lock().unwrap_or_else(|e| e.into_inner()),
                key,
                log_clock_ms(),
                gbuffer_log_ms(),
            );
            if log {
                tracing::info!(
                    old_size = ?old.size,
                    new_size = ?seen.size,
                    frame_age = seen.frame.saturating_sub(old.frame),
                    kept_larger = keep,
                    same_slots = old.slots == seen.slots,
                    same_formats = old.formats == seen.formats,
                    "DLSS Ray Reconstruction: the title's G-buffer size changed"
                );
            }
        }
        Some(_) => {}
    }
    let keep = should_keep_seen(prior.as_ref(), &seen, keep_larger_gbuffer(), seen.frame, fresh);
    if !keep {
        for (target, &resource) in GUIDE_TARGETS.iter().zip(&seen.slots) {
            target.store(resource, Relaxed);
        }
    }
    state.latest = Some(next_seen(prior.as_ref(), &seen, keep_larger_gbuffer(), crate::frame::current(), fresh));
}

/// The last seen G-buffer's size and frame, for fallback diagnostics (no
/// resource ids: sizes and frame numbers only).
pub(crate) fn last_seen() -> Option<([u32; 2], u64)> {
    SEEN.lock()
        .unwrap_or_else(|e| e.into_inner())
        .latest
        .as_ref()
        .map(|s| (s.size, s.frame))
}

/// The G-buffer targets the guides come from.
pub(crate) struct Guides {
    /// Title resources: albedo, normals with smoothness, specular.
    pub targets: [This; 3],
    /// The albedo target was bound sRGB (read through an sRGB view).
    pub albedo_srgb: bool,
}

/// Guides from one seen bind, if its target resources are still live.
fn guides_from(seen: &Seen) -> Result<Guides, &'static str> {
    let targets = seen.slots.map(|s| s as This);
    // The title may have let a target go since (a slot is a resource noted
    // up to [`FRESH_FRAMES`] ago).
    if targets.iter().any(|&t| !crate::resource::is_resource(t)) {
        return Err("a G-buffer target of a guide is gone");
    }
    Ok(Guides {
        targets,
        albedo_srgb: seen.albedo_srgb,
    })
}

/// The guides for a `render`-sized scene paired against `(vectors, depth)`
/// (ported from LMB v0.8.1); transient secondary passes with different motion
/// vectors/depth cannot hijack the main scene G-buffer.
pub(crate) fn guides_for(render: [u32; 2], vectors: usize, depth: usize) -> Result<Guides, &'static str> {
    let now = crate::frame::current();
    let fresh = fresh_frames();
    // Resolve live dispatch backing copies outside SEEN lock.
    let vectors_copy = (vectors != 0).then(|| crate::resource::host_copy(vectors as This)).flatten();
    let depth_copy = (depth != 0).then(|| crate::resource::host_copy(depth as This)).flatten();
    let mut state = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if state.history.is_empty() {
        return Err("no G-buffer bound yet");
    }
    let sightings: Vec<Sighting> = state
        .history
        .iter()
        .map(|s| Sighting {
            frame: s.frame,
            size: s.size,
            own: pairs_or_vectors_backing(
                s,
                (vectors, depth),
                (vectors_copy.as_ref(), depth_copy.as_ref()),
            ),
        })
        .collect();
    let at = pick(&sightings, now, render, fresh)?;
    let (seen_vectors, seen_depth, seen_size, seen_slots) = {
        let seen = &state.history[at];
        (seen.vectors, seen.depth, seen.size, seen.slots)
    };
    let g = guides_from(&state.history[at])?;
    if sightings[at].own {
        state.main = Some(MainPair {
            vectors,
            depth,
            vectors_backing: vectors_copy.as_ref().map(Arc::downgrade),
            depth_backing: depth_copy.as_ref().map(Arc::downgrade),
        });
    } else {
        not_own_taken((seen_vectors, seen_depth), (vectors, depth), seen_size);
    }
    for (target, &resource) in GUIDE_TARGETS.iter().zip(&seen_slots) {
        target.store(resource, Relaxed);
    }
    Ok(g)
}

/// The guides for a `render`-sized scene; why not if there are none.
#[allow(dead_code)]
pub(crate) fn guides(render: [u32; 2]) -> Result<Guides, &'static str> {
    let now = crate::frame::current();
    let state = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let latest = state.latest.clone().ok_or("no G-buffer bound yet")?;
    let picks = usable_picks(
        &state.history,
        &latest,
        now,
        render,
        USABLE_GBUFFER_FRAMES,
        fresh_frames(),
        keep_usable_gbuffer(),
    );
    if picks.is_empty() {
        return Err(usable(latest.frame, now, latest.size, render).err().unwrap_or("the G-buffer is smaller than the scene"));
    }
    let mut first_err = None;
    for pick in &picks {
        match guides_from(pick) {
            Ok(g) => return Ok(g),
            Err(e) => {
                first_err.get_or_insert(e);
            }
        }
    }
    Err(first_err.unwrap_or("a G-buffer target of a guide is gone"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gbuffer_is_recognised() {
        let mut f = [29, 28, 28, 28, 34, 28, 0, 0, 45];
        assert!(is_gbuffer(&f));
        f[0] = 28;
        assert!(is_gbuffer(&f));
        // Without depth, a seventh target, RG16F last, the decals' six
        // RGBA8, the lit scene's targets: not it.
        assert!(!is_gbuffer(&[29, 28, 28, 28, 34, 28, 0, 0, 0]));
        assert!(!is_gbuffer(&[29, 28, 28, 28, 34, 28, 28, 0, 45]));
        assert!(!is_gbuffer(&[28, 28, 28, 28, 28, 34, 0, 0, 45]));
        assert!(!is_gbuffer(&[29, 28, 28, 28, 28, 28, 0, 0, 45]));
        assert!(!is_gbuffer(&[10, 42, 0, 0, 0, 0, 0, 0, 45]));
    }

    #[test]
    fn a_gbuffer_guides_while_fresh_and_large_enough() {
        let ok = |now, size, fresh| usable_within(100, now, size, [1707, 960], fresh).is_ok();
        assert!(ok(100, [1707, 960], FRESH_FRAMES));
        assert!(ok(100 + FRESH_FRAMES, [2560, 1440], FRESH_FRAMES));
        assert!(!ok(101 + FRESH_FRAMES, [2560, 1440], FRESH_FRAMES));
        assert!(!ok(100, [1280, 720], FRESH_FRAMES));
        assert!(ok(130, [2560, 1440], DEFAULT_FRESH_FRAMES));
        assert!(!ok(131, [2560, 1440], DEFAULT_FRESH_FRAMES));
    }

    fn seen_at(size: [u32; 2], frame: u64, slots: [usize; 3], formats: [u32; 9]) -> Seen {
        Seen {
            slots,
            albedo_srgb: formats[0] == RGBA8_UNORM_SRGB,
            size,
            frame,
            vectors: slots[0] + 0x100,
            depth: slots[0] + 0x200,
            vectors_backing: None,
            depth_backing: None,
            formats,
        }
    }

    #[test]
    fn a_pass_pairs_only_by_the_dispatchs_vectors_and_depth() {
        assert!(pairs((0x40, 0x80), (0x40, 0x80)));
        assert!(!pairs((0x40, 0x81), (0x40, 0x80)));
        assert!(!pairs((0x41, 0x80), (0x40, 0x80)));
        assert!(!pairs((0x41, 0x81), (0x40, 0x80)));
        assert!(!pairs((0, 0x80), (0, 0x80)));
        assert!(pairs_or_vectors((0x40, 0), (0x40, 0x80)));
        assert!(!pairs_or_vectors((0x41, 0), (0x40, 0x80)));
    }

    #[test]
    fn an_own_pass_beats_a_newer_or_larger_secondary_pass() {
        let render = [2560, 720];
        let at = |frame, size, own| Sighting { frame, size, own };
        // A transient 2560x736 secondary pass cannot hijack the paired 2560x720 scene G-buffer.
        assert_eq!(pick(&[at(100, [2560, 736], false), at(100, [2560, 720], true)], 100, render, 8), Ok(1));
        assert_eq!(pick(&[at(99, [2560, 720], true), at(100, [2560, 736], false)], 100, render, 8), Ok(0));
        assert_eq!(pick(&[at(100, [2560, 736], false), at(100, [2560, 720], false)], 100, render, 8), Ok(0));
    }

    #[test]
    fn the_keep_larger_switch_needs_an_explicit_truthy_value() {
        for on in ["1", "on", "ON", " true ", "Yes"] {
            assert!(keep_larger_gbuffer_from(Some(on)), "{on:?} enables");
        }
        for off in [None, Some(""), Some("0"), Some("off"), Some("FALSE"), Some("no"), Some("junk"), Some("2")] {
            assert!(!keep_larger_gbuffer_from(off), "{off:?} stays off");
        }
    }

    #[test]
    fn a_smaller_bind_keeps_a_fresh_larger_seen_only_when_switched_on() {
        let formats = [29, 28, 28, 28, 34, 28, 0, 0, 45];
        let slots = [11, 12, 13];
        let old = seen_at([2560, 720], 100, slots, formats);
        let small = seen_at([1280, 720], 105, slots, formats);
        // First bind: nothing to keep.
        assert_eq!(next_seen(None, &small, true, 105, 30).size, small.size);
        // Larger then smaller, fresh and on: the larger seen survives,
        // with its own frame (not refreshed by the smaller bind).
        let kept = next_seen(Some(&old), &small, true, 105, 30);
        assert_eq!((kept.size, kept.frame), (old.size, old.frame));
        // Switch off: the smaller bind overwrites, as before.
        let replaced = next_seen(Some(&old), &small, false, 105, 30);
        assert_eq!((replaced.size, replaced.frame), (small.size, small.frame));
        // Stale larger seen (older than fresh): overwritten.
        let stale = seen_at([2560, 720], 100, slots, formats);
        assert_eq!(next_seen(Some(&stale), &small, true, 100 + 31, 30).size, small.size);
        // Exactly at the freshness edge it is still kept.
        assert_eq!(next_seen(Some(&stale), &small, true, 100 + 30, 30).size, old.size);
        // Smaller then larger: always overwritten by the larger bind.
        let big = seen_at([2560, 720], 105, slots, formats);
        assert_eq!(next_seen(Some(&small), &big, true, 105, 30).frame, 105);
        // Same size: overwritten, refreshing the frame.
        let same = seen_at([2560, 720], 120, slots, formats);
        assert_eq!(next_seen(Some(&old), &same, true, 120, 30).frame, 120);
        // Wider but shorter is not "smaller": overwritten.
        let mixed = seen_at([3000, 600], 105, slots, formats);
        assert_eq!(next_seen(Some(&old), &mixed, true, 105, 30).size, [3000, 600]);
        // Differing guide slots or formats: overwritten, opt-in or not.
        let other_slots = seen_at([1280, 720], 105, [21, 22, 23], formats);
        assert_eq!(next_seen(Some(&old), &other_slots, true, 105, 30).size, other_slots.size);
        let mut other_formats = formats;
        other_formats[0] = RGBA8_UNORM;
        let other_layout = seen_at([1280, 720], 105, slots, other_formats);
        assert_eq!(next_seen(Some(&old), &other_layout, true, 105, 30).size, other_layout.size);
    }

    #[test]
    fn the_freshness_switch_reads_a_number_off_or_nothing() {
        assert_eq!(fresh_frames_from(None), 30);
        assert_eq!(fresh_frames_from(Some(" 12 ")), 12);
        assert_eq!(fresh_frames_from(Some("0")), FRESH_FRAMES);
        assert_eq!(fresh_frames_from(Some("OFF")), FRESH_FRAMES);
        assert_eq!(fresh_frames_from(Some("9999")), 600);
        assert_eq!(fresh_frames_from(Some("junk")), 30);
    }

    #[test]
    fn keep_usable_defaults_on_and_turns_off_only_explicitly() {
        for off in ["0", "off", " OFF ", "false", "no", "No"] {
            assert!(!keep_usable_gbuffer_from(Some(off)), "{off:?} stays off");
        }
        for on in [None, Some(""), Some("1"), Some("on"), Some("true"), Some("yes"), Some("junk")] {
            assert!(keep_usable_gbuffer_from(on), "{on:?} is on");
        }
    }

    #[test]
    fn a_transient_smaller_bind_picks_the_last_usable_history_entry() {
        let formats = [29, 28, 28, 28, 34, 28, 0, 0, 45];
        let scene = seen_at([2560, 720], 100, [11, 12, 13], formats);
        let scene_aux = seen_at([2560, 736], 104, [31, 32, 33], formats);
        let probe = seen_at([1024, 1024], 105, [41, 42, 43], formats);
        let history = [scene.clone(), scene_aux, probe.clone()];
        // Latest usable: only the latest bind is picked (old behaviour).
        let picks = usable_picks(&history, &scene, 105, [2560, 720], USABLE_GBUFFER_FRAMES, 30, true);
        assert_eq!(picks.len(), 1);
        assert_eq!(picks[0].size, [2560, 720]);
        // A 1024x1024 blip: the newest history bind at least the scene's
        // size (the 736 aux, bound in frame 104) is picked, not the probe.
        let picks = usable_picks(&history, &probe, 105, [2560, 720], USABLE_GBUFFER_FRAMES, 30, true);
        assert_eq!(picks.len(), 1);
        assert_eq!(picks[0].size, [2560, 736]);
        assert_eq!(picks[0].slots, [31, 32, 33]);
        // With the switch off: no fallback at all.
        assert!(usable_picks(&history, &probe, 105, [2560, 720], USABLE_GBUFFER_FRAMES, 30, false).is_empty());
        // A real lower resolution: the old larger bind is used only inside
        // the short window; past it, fall back to Super Resolution as before.
        let scene_recent = [seen_at([2560, 720], 101, [11, 12, 13], formats)];
        assert!(!usable_picks(&scene_recent, &probe, 105, [2560, 720], USABLE_GBUFFER_FRAMES, 30, true).is_empty());
        assert!(!usable_picks(&scene_recent, &probe, 101 + USABLE_GBUFFER_FRAMES, [2560, 720], USABLE_GBUFFER_FRAMES, 30, true).is_empty());
        assert!(usable_picks(&scene_recent, &probe, 101 + USABLE_GBUFFER_FRAMES + 1, [2560, 720], USABLE_GBUFFER_FRAMES, 30, true).is_empty());
        // Different layout: not used as a substitute.
        let mut other_formats = formats;
        other_formats[0] = RGBA8_UNORM;
        let other = seen_at([2560, 720], 104, [11, 12, 13], other_formats);
        let probe_srgb = seen_at([1024, 1024], 105, [41, 42, 43], formats);
        assert!(usable_picks(&[other], &probe_srgb, 105, [2560, 720], USABLE_GBUFFER_FRAMES, 30, true).is_empty());
        // Stale latest beyond fresh frames stays unusable.
        assert!(usable_picks(&[], &scene, 100 + 31, [2560, 720], USABLE_GBUFFER_FRAMES, 30, true).is_empty());
    }

    #[test]
    fn aliased_views_match_via_shared_host_copy_backing() {
        use windows::Win32::Graphics::Direct3D12::*;
        use windows::Win32::Graphics::Dxgi::Common::*;
        let host = crate::host::host().unwrap();
        let make_tex = || {
            let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: 4,
                Height: 4,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: DXGI_FORMAT_R16G16_FLOAT,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                ..Default::default()
            };
            let mut resource = None;
            unsafe {
                host.device
                    .CreateCommittedResource(
                        &heap,
                        D3D12_HEAP_FLAG_NONE,
                        &desc,
                        D3D12_RESOURCE_STATE_COMMON,
                        None,
                        &mut resource,
                    )
                    .unwrap();
            }
            resource.unwrap()
        };
        let tex_a = make_tex();
        let tex_b = make_tex();
        let shared = Arc::new(HostTexture::new_for_test(tex_a, crate::barriers::LAYOUT_COMMON));
        let other = Arc::new(HostTexture::new_for_test(tex_b, crate::barriers::LAYOUT_COMMON));
        let weak_shared = Arc::downgrade(&shared);
        // Different title handles sharing the same HostTexture match via Arc::ptr_eq.
        assert!(same_target_backing(0x100, Some(&weak_shared), 0x200, Some(&shared)));
        // Different HostTextures do not match.
        assert!(!same_target_backing(0x100, Some(&weak_shared), 0x200, Some(&other)));
        // Dropped HostTexture never matches a different handle.
        let dropped_weak = {
            let temp = Arc::new(HostTexture::new_for_test(other.texture.clone(), crate::barriers::LAYOUT_COMMON));
            Arc::downgrade(&temp)
        };
        assert!(!same_target_backing(0x100, Some(&dropped_weak), 0x200, Some(&other)));
        // Exact handle match still succeeds without backing.
        assert!(same_target_backing(0x100, None, 0x100, None));
        assert!(!same_target_backing(0, None, 0, None));
    }

    #[test]
    fn secondary_736_and_1024_binds_do_not_displace_fresh_main_720_gbuffer() {
        let formats = [29, 28, 28, 28, 34, 28, 0, 0, 45];
        let main_720 = seen_at([2560, 720], 100, [11, 12, 13], formats);
        let aux_736 = seen_at([2560, 736], 100, [31, 32, 33], formats);
        let aux_1024 = seen_at([1024, 1024], 100, [41, 42, 43], formats);
        let main = MainPair {
            vectors: main_720.vectors,
            depth: main_720.depth,
            vectors_backing: None,
            depth_backing: None,
        };
        // Transient 2560x736 and 1024x1024 with different (vectors, depth) are classified as secondary.
        assert!(is_secondary_bind(Some(&main_720), &aux_736, Some(&main), 100, 30));
        assert!(is_secondary_bind(Some(&main_720), &aux_1024, Some(&main), 100, 30));
        // Another bind of the main pair itself is NOT secondary (refreshes main).
        let main_next = seen_at([2560, 720], 101, [11, 12, 13], formats);
        assert!(!is_secondary_bind(Some(&main_720), &main_next, Some(&main), 101, 30));
        // Once the main G-buffer goes stale past fresh frames, a new bind may replace it.
        assert!(!is_secondary_bind(Some(&main_720), &aux_736, Some(&main), 131, 30));
        // Before the first matched dispatch (main == None), do not suppress binds.
        assert!(!is_secondary_bind(Some(&main_720), &aux_736, None, 100, 30));
    }

    #[test]
    fn history_keeps_distinct_binds_bounded_and_refreshes_repeats() {
        let formats = [29, 28, 28, 28, 34, 28, 0, 0, 45];
        let mut history = Vec::new();
        let a = seen_at([2560, 720], 1, [1, 2, 3], formats);
        record_history(&mut history, a);
        record_history(&mut history, seen_at([2560, 720], 2, [1, 2, 3], formats));
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].frame, 2);
        for f in 3..20 {
            record_history(&mut history, seen_at([2560, 736], f, [4, 5, 6], formats));
            record_history(&mut history, seen_at([2560, 720], f, [1, 2, 3], formats));
        }
        assert!(history.len() <= SEEN_HISTORY);
        assert_eq!(history.last().unwrap().frame, 19);
    }

    #[test]
    fn gbuffer_size_change_logging_is_throttled_by_key() {
        let a = ([2560, 720], [2560, 736], false);
        let b = ([2560, 736], [2560, 720], false);
        let mut log = SizeChangeLog::default();
        // Default 5 s cooldown: first of each pair logs, repeats inside the
        // window do not, and each logs again after 5000 ms.
        assert!(size_change_to_log(&mut log, a, 0, 5000));
        assert!(size_change_to_log(&mut log, b, 0, 5000)); // b is a new key: logs
        assert!(!size_change_to_log(&mut log, a, 1, 5000));
        assert!(!size_change_to_log(&mut log, b, 1000, 5000));
        assert!(!size_change_to_log(&mut log, a, 4999, 5000));
        assert!(size_change_to_log(&mut log, a, 5000, 5000));
        assert!(size_change_to_log(&mut log, b, 5000, 5000));
        // Cooldown 0: old behaviour exactly: immediate repeats suppressed,
        // alternating pairs log every time.
        let mut log = SizeChangeLog::default();
        assert!(size_change_to_log(&mut log, a, 0, 0));
        assert!(!size_change_to_log(&mut log, a, 1, 0));
        assert!(size_change_to_log(&mut log, b, 2, 0));
        assert!(size_change_to_log(&mut log, a, 3, 0));
        assert!(!size_change_to_log(&mut log, a, 4, 0));
    }

    #[test]
    fn gbuffer_log_ms_defaults_to_5000_and_zero_disables_throttle() {
        assert_eq!(parse_gbuffer_log_ms(None), 5000);
        assert_eq!(parse_gbuffer_log_ms(Some("")), 5000);
        assert_eq!(parse_gbuffer_log_ms(Some(" 0 ")), 0);
        assert_eq!(parse_gbuffer_log_ms(Some("2500")), 2500);
        assert_eq!(parse_gbuffer_log_ms(Some("junk")), 5000);
        assert_eq!(parse_gbuffer_log_ms(Some("9999999")), 600_000);
    }
}
