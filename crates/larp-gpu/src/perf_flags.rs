//! Environment-variable feature flags for GPU CPU-overhead optimizations.
//! Every optimization defaults to ON; set `<FLAG>=0` or `<FLAG>=off` to
//! disable it for A/B testing without rebuilding.

use std::sync::OnceLock;

#[inline]
pub(crate) fn env_bool(cell: &OnceLock<bool>, var: &str, label: &str) -> bool {
    *cell.get_or_init(|| {
        let on = flag_on(std::env::var_os(var).as_deref());
        tracing::info!(on, "perf: {label} ({var})");
        on
    })
}

/// Whether a flag's value leaves its optimization on: unset, or anything but
/// `0` / `off`. The value is trimmed first: `set LARP_OPT_COPY_BATCH=0 ` in a
/// `.cmd` keeps the space, and the switch must still turn the path off.
fn flag_on(value: Option<&std::ffi::OsStr>) -> bool {
    value
        .and_then(|v| v.to_str())
        .map(str::trim)
        .is_none_or(|v| v != "0" && !v.eq_ignore_ascii_case("off"))
}

#[inline]
pub(crate) fn fast_heap_tables() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_FAST_HEAP_TABLES", "fast heap table cache")
}

#[inline]
pub(crate) fn wide_fills() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_WIDE_FILLS", "fills of upload memory done together")
}

#[inline]
pub(crate) fn opt_copy_batch() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_OPT_COPY_BATCH", "copy-upload batching & coalescing")
}

#[inline]
pub(crate) fn opt_copy_signal() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(
        &ON,
        "LARP_OPT_COPY_SIGNAL",
        "copy fence signalled right after uploads (overlaps prep)",
    )
}

/// Whether the layer's helper lists recorded ahead of a submission on the
/// graphics queue (uploads into texture objects, the texture events'
/// uploads, the mip handles' copies, readback objects' bytes up) go into the
/// submission's own `ExecuteCommandLists` call instead of one call each
/// (`LARP_COALESCE_SENDS`). Opt-in, unlike the flags here that are on unless
/// turned off: on for `1`, `on`, `true` or `yes`, off when unset or anything
/// else.
#[inline]
pub(crate) fn coalesce_sends() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("LARP_COALESCE_SENDS")
            .and_then(|value| value.to_str().map(|value| value.trim().to_ascii_lowercase()))
            .is_some_and(|value| matches!(value.as_str(), "1" | "on" | "true" | "yes"));
        tracing::info!(on, "perf: helper lists coalesced into the submission (LARP_COALESCE_SENDS)");
        on
    })
}

#[inline]
pub(crate) fn opt_view_mirror() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_OPT_VIEW_MIRROR", "descriptor view mirror fast path")
}

#[inline]
pub(crate) fn opt_list_reuse() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_OPT_LIST_REUSE", "command-list reset/recycle fast path")
}

#[inline]
pub(crate) fn opt_release_held() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(
        &ON,
        "LARP_OPT_RELEASE_HELD",
        "non-blocking release_held + bounded COM reaper",
    )
}

/// `LARP_DRAW_SCRATCH=1` (off unless asked; the thanos build's
/// `OPT_DRAW_SCRATCH`): a bind's half twins, their kinds and byte-addressed
/// slot views come from the list's scratch instead of a vector made per
/// table.
#[inline]
pub(crate) fn draw_scratch() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("LARP_DRAW_SCRATCH").is_ok_and(|v| v.trim() == "1");
        tracing::info!(on, "perf: per-list draw staging scratch (LARP_DRAW_SCRATCH)");
        on
    })
}

/// `LARP_BARRIER_BATCH=1` (off unless asked; the thanos build's
/// `OPT_BARRIER_BATCH`): a `Barrier` call's texture entries take the list's
/// two bookkeeping locks once, a close's up-to-eight textures of ours go
/// back in one stack-array call, and adjacent barriers of a copy are one.
#[inline]
pub(crate) fn barrier_batch() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("LARP_BARRIER_BATCH").is_ok_and(|v| v.trim() == "1");
        tracing::info!(on, "perf: batched resource & UAV barriers (LARP_BARRIER_BATCH)");
        on
    })
}

/// `LARP_BUFOBJ_DIFF=1` (off unless asked; the thanos build's
/// `OPT_BUFOBJ_DIFF`): a written buffer object of 4 KiB..=4 MiB keeps a CPU
/// copy of its last bytes sent, and only the 256-byte chunks that changed
/// go up again.
#[inline]
pub(crate) fn bufobj_diff() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("LARP_BUFOBJ_DIFF").is_ok_and(|v| v.trim() == "1");
        tracing::info!(on, "perf: dirty-chunk diffing of buffer object uploads (LARP_BUFOBJ_DIFF)");
        on
    })
}

/// `LARP_CLAMP_SCOPED=1` (off unless asked; OceanDrive cda1c7c): the wait
/// after an indirect-argument clamp is a buffer barrier scoped to the
/// clamp's own scratch buffer, not a global one.
#[inline]
pub(crate) fn clamp_scoped() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("LARP_CLAMP_SCOPED").is_ok_and(|v| v.trim() == "1");
        tracing::info!(on, "perf: barrier after a clamp scoped to its buffer (LARP_CLAMP_SCOPED)");
        on
    })
}

/// `LARP_ROOTSIG_CACHE=1` (off unless asked; OceanDrive 4c0173d): one root
/// signature per distinct description, shared by every pipeline that
/// serialises the same bytes, instead of one each.
#[inline]
pub(crate) fn rootsig_cache() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("LARP_ROOTSIG_CACHE").is_ok_and(|v| v.trim() == "1");
        tracing::info!(on, "perf: one root signature per distinct description (LARP_ROOTSIG_CACHE)");
        on
    })
}

/// `LARP_MAINT_BATCH=1` (off unless asked; OceanDrive 1dc6364 and 794dd21):
/// the submission's send-up of host copies in the card's memory and its copies
/// between host copies go to `ExecuteCommandLists` once, as two closed lists,
/// when they touch no buffer in common; else one call each, as before.
#[inline]
pub(crate) fn maint_batch() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("LARP_MAINT_BATCH").is_ok_and(|v| v.trim() == "1");
        tracing::info!(on, "perf: one ExecuteCommandLists for the maintenance lists (LARP_MAINT_BATCH)");
        on
    })
}

#[inline]
pub(crate) fn texture_due_index() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_TEXTURE_DUE_INDEX", "texture due index (when cheaper than the scan)")
}

/// Whether a value turns an opt-in flag on: only `1`, `on` or `true`
/// (any case, trimmed). Unset, `0` and anything else leave it off.
fn opt_in_on(value: Option<&std::ffi::OsStr>) -> bool {
    value.and_then(|v| v.to_str()).map(str::trim).is_some_and(|v| {
        v == "1" || v.eq_ignore_ascii_case("on") || v.eq_ignore_ascii_case("true")
    })
}

/// Opt-in recording and submission fast paths (`LARP_DRAW_FAST=1`, off by
/// default): calls the cached `HostList::list7` directly instead of
/// per-call COM `QueryInterface` casts, keeps a pipeline and its root
/// signature under one lock, and reuses the per-submission `sent_objects`
/// set. Ported from jaxe's `JAXE_DRAW_FAST` (GPL-3.0, jaxe v2026.12.08.4).
#[inline]
pub(crate) fn draw_fast() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = opt_in_on(std::env::var_os("LARP_DRAW_FAST").as_deref());
        if on {
            tracing::info!("gpu: cached list7 calls, paired keeps, and reused submit set enabled (LARP_DRAW_FAST)");
        }
        on
    })
}

/// Counts a call taken on the fast path; says the total at each power of two.
pub(crate) fn note_fast() {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    if n.is_power_of_two() {
        tracing::info!(taken = n, "gpu: LARP_DRAW_FAST calls taken on the fast path");
    }
}

#[cfg(test)]
mod tests {
    use super::{flag_on, opt_in_on};
    use std::ffi::OsStr;

    #[test]
    fn unset_or_other_values_leave_the_optimization_on() {
        assert!(flag_on(None));
        assert!(flag_on(Some(OsStr::new("1"))));
        assert!(flag_on(Some(OsStr::new("on"))));
        assert!(flag_on(Some(OsStr::new(""))));
    }

    #[test]
    fn opt_in_is_off_unless_asked() {
        assert!(!opt_in_on(None));
        for v in ["", "0", "off", "no", "2", "yes"] {
            assert!(!opt_in_on(Some(OsStr::new(v))), "{v:?}");
        }
        for v in ["1", " 1 ", "on", "ON", "true", "TRUE", "1\r\n"] {
            assert!(opt_in_on(Some(OsStr::new(v))), "{v:?}");
        }
    }

    #[test]
    fn zero_or_off_turn_it_off_even_with_spaces() {
        for v in ["0", "off", "OFF", "Off", "0 ", " 0", "off ", "\t0\r\n"] {
            assert!(
                !flag_on(Some(OsStr::new(v))),
                "{v:?} should turn the flag off"
            );
        }
    }
}
