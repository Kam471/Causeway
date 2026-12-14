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

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use crate::object::This;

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
/// the albedo target was bound sRGB, its size and the frame.
#[derive(Clone, Copy)]
struct Seen {
    slots: [usize; 3],
    albedo_srgb: bool,
    size: [u32; 2],
    frame: u64,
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
fn next_seen(old: Option<Seen>, new: Seen, enabled: bool, now: u64, fresh: u64) -> Seen {
    if should_keep_seen(old.as_ref(), &new, enabled, now, fresh) {
        old.expect("kept seen")
    } else {
        new
    }
}

static SEEN: Mutex<Option<Seen>> = Mutex::new(None);

/// The last size-change line logged ((old size, new size, kept)): while the
/// opt-in keeps a larger seen, every repeated smaller bind would otherwise
/// log the same change again.
static SIZE_CHANGE_LOGGED: Mutex<Option<([u32; 2], [u32; 2], bool)>> = Mutex::new(None);

/// Whether this size change still needs its log line, marking it logged:
/// while the opt-in keeps a larger seen, repeated smaller binds of the
/// same size are the same change again and log only once (a different
/// old/new pair, or the same pair once it is no longer kept, logs again).
fn size_change_to_log(key: ([u32; 2], [u32; 2], bool)) -> bool {
    let mut logged = SIZE_CHANGE_LOGGED.lock().unwrap_or_else(|e| e.into_inner());
    if *logged == Some(key) {
        false
    } else {
        *logged = Some(key);
        true
    }
}

/// Render targets were bound (`crate::draw`): `formats` as [`is_gbuffer`]
/// takes them, `slots` the title's resources in the colour slots (0 where
/// none). Kept if they are the G-buffer.
pub(crate) fn targets_bound(formats: &[u32; 9], slots: &[usize; 8]) {
    if !watching() || !is_gbuffer(formats) {
        return;
    }
    let Some(first) = crate::resource::host_resource(slots[0] as This) else {
        return;
    };
    // SAFETY: a live texture.
    let desc = unsafe { first.GetDesc() };
    let seen = Seen {
        slots: GUIDE_SLOTS.map(|s| slots[s]),
        albedo_srgb: formats[0] == RGBA8_UNORM_SRGB,
        size: [desc.Width as u32, desc.Height],
        frame: crate::frame::current(),
        formats: *formats,
    };
    let mut slot = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let prior = *slot;
    match prior {
        None => {
            tracing::info!(size = ?seen.size, ?formats, "DLSS Ray Reconstruction: the title's G-buffer found (its guides come from it)");
        }
        Some(old) if old.size != seen.size => {
            let keep = should_keep_seen(Some(&old), &seen, keep_larger_gbuffer(), seen.frame, fresh_frames());
            if size_change_to_log((old.size, seen.size, keep)) {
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
    *slot = Some(next_seen(prior, seen, keep_larger_gbuffer(), seen.frame, fresh_frames()));
}

/// The last seen G-buffer's size and frame, for fallback diagnostics (no
/// resource ids: sizes and frame numbers only).
pub(crate) fn last_seen() -> Option<([u32; 2], u64)> {
    SEEN.lock()
        .unwrap_or_else(|e| e.into_inner())
        .map(|s| (s.size, s.frame))
}

/// The G-buffer targets the guides come from.
pub(crate) struct Guides {
    /// Title resources: albedo, normals with smoothness, specular.
    pub targets: [This; 3],
    /// The albedo target was bound sRGB (read through an sRGB view).
    pub albedo_srgb: bool,
}

/// The guides for a `render`-sized scene; why not if there are none.
pub(crate) fn guides(render: [u32; 2]) -> Result<Guides, &'static str> {
    let seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let seen = seen.as_ref().ok_or("no G-buffer bound yet")?;
    usable(seen.frame, crate::frame::current(), seen.size, render)?;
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
            formats,
        }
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
        assert_eq!(next_seen(None, small, true, 105, 30).size, small.size);
        // Larger then smaller, fresh and on: the larger seen survives,
        // with its own frame (not refreshed by the smaller bind).
        let kept = next_seen(Some(old), small, true, 105, 30);
        assert_eq!((kept.size, kept.frame), (old.size, old.frame));
        // Switch off: the smaller bind overwrites, as before.
        let replaced = next_seen(Some(old), small, false, 105, 30);
        assert_eq!((replaced.size, replaced.frame), (small.size, small.frame));
        // Stale larger seen (older than fresh): overwritten.
        let stale = seen_at([2560, 720], 100, slots, formats);
        assert_eq!(next_seen(Some(stale), small, true, 100 + 31, 30).size, small.size);
        // Exactly at the freshness edge it is still kept.
        assert_eq!(next_seen(Some(stale), small, true, 100 + 30, 30).size, old.size);
        // Smaller then larger: always overwritten by the larger bind.
        let big = seen_at([2560, 720], 105, slots, formats);
        assert_eq!(next_seen(Some(small), big, true, 105, 30).frame, 105);
        // Same size: overwritten, refreshing the frame.
        let same = seen_at([2560, 720], 120, slots, formats);
        assert_eq!(next_seen(Some(old), same, true, 120, 30).frame, 120);
        // Wider but shorter is not "smaller": overwritten.
        let mixed = seen_at([3000, 600], 105, slots, formats);
        assert_eq!(next_seen(Some(old), mixed, true, 105, 30).size, [3000, 600]);
        // Differing guide slots or formats: overwritten, opt-in or not.
        let other_slots = seen_at([1280, 720], 105, [21, 22, 23], formats);
        assert_eq!(next_seen(Some(old), other_slots, true, 105, 30).size, other_slots.size);
        let mut other_formats = formats;
        other_formats[0] = RGBA8_UNORM;
        let other_layout = seen_at([1280, 720], 105, slots, other_formats);
        assert_eq!(next_seen(Some(old), other_layout, true, 105, 30).size, other_layout.size);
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
}
