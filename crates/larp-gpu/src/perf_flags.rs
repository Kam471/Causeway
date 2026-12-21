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
pub(crate) fn card_dirty_fast() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(
        &ON,
        "LARP_CARD_DIRTY_FAST",
        "card_dirty answers lock-free when nothing changed; watch scans reuse a buffer",
    )
}

/// A rectangle draw's vertices, read at submission from a streamed buffer's
/// system copy, are read only while that buffer is still the one recorded,
/// with its release held off through the copy (`LARP_RECT_PIECE_LIVE`).
#[inline]
pub(crate) fn rect_piece_live() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_RECT_PIECE_LIVE", "rectangle vertices read only from a piece still live")
}

/// A root constant buffer view the title did not set, or that no host copy
/// backs, reads zeros instead of what the slot last held (`LARP_ROOT_CBV_ZEROS`).
#[inline]
pub(crate) fn root_cbv_zeros() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_ROOT_CBV_ZEROS", "unset or unbacked root constant views read zeros")
}

/// A root read needs a live backing: a zero or misaligned (for a constant
/// buffer) GPU address stops the draw instead of binding it, a GPU-owned
/// constant range with no card copy stops instead of reading the stale
/// CPU copy, and a missing stride/shift heap table drops the draw
/// (LARP_ROOT_BIND_VALID, from VODKA pull request 2843).
#[inline]
pub(crate) fn root_bind_valid() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_ROOT_BIND_VALID", "root binds need live aligned backing; missing heap metadata drops the draw")
}

/// A full pager release advances every smaller slot waiter's epoch once,
/// through the last size's counter, instead of counting the release
/// twice for partial-size waiters (LARP_PAGER_EPOCH, from VODKA pull
/// request 2858).
#[inline]
pub(crate) fn pager_epoch() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_PAGER_EPOCH", "a full pager release counts once for every slot waiter")
}

/// Vertex and index views are cut to the bytes their host copy has
/// (`LARP_VIEW_CUT`).
#[inline]
pub(crate) fn view_cut() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_VIEW_CUT", "vertex and index views cut to their host copy")
}

/// A copy with a card side is listed for the sends' updates before any other
/// thread can find it (`LARP_CARDED_FIRST`).
#[inline]
pub(crate) fn carded_first() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_CARDED_FIRST", "a copy with a card side is listed before it is published")
}

/// Table constant views are read through raw views bounded by the view's
/// actual descriptor size, and a program that reads one at an offset it
/// computes or past its size keeps it out of the title-memory heap view
/// (`LARP_PROMOTED_CBV_BOUNDS`, default on; `0` or `off` restores the old
/// 256-byte-rounded raw view and in-place heap read; default-on helper
/// `env_bool`). Ported concept from Tequila v0.5.0 (abfdbaa/a777eb6/
/// 24d0938), adapted to this tree's table lists instead of promoted root
/// CBVs: the console range-checks a table CBV against its view's size and
/// reads zeros past it, whereas the old raw view rounded up to 256 bytes
/// and the title heap view had no end, returning neighbouring constants.
#[inline]
pub(crate) fn promoted_cbv_bounds() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(
        &ON,
        "LARP_PROMOTED_CBV_BOUNDS",
        "table constant views bounded by their descriptor size; unbounded reads stay out of the heap view",
    )
}

/// `LARP_SMALL_CARD_HEAPS` (default on; `0` or `off` disables; from the Des and Shy research
/// pack v5, MEM-SPEC rung 1 item 1.1, measured -2.97 ms on their 8 GB laptop): the card heaps of
/// placed buffers cut at 32 MiB instead of 128 MiB, streamed geometry's sparse chunks go in a
/// card kind of their own, the empty spare is kept only while the kind was used and it fits
/// the budget, streamed textures' heaps are cut at 32 MiB, and an idle streamed-geometry chunk
/// is unmapped after 250 ms while the card is near its budget.
#[inline]
pub(crate) fn small_card_heaps() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(
        &ON,
        "LARP_SMALL_CARD_HEAPS",
        "card heaps and streamed texture heaps cut at 32 MiB; geometry chunks in a card kind of their own; 250 ms pressure unmap",
    )
}

/// Idle chunks of streamed geometry that are unmapped order the copy queue's
/// later writes to the buffer after the unmapping (`LARP_SPARSE_UNMAP_ORDER`).
#[inline]
pub(crate) fn sparse_unmap_order() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_SPARSE_UNMAP_ORDER", "copy queue waits for idle geometry chunks' unmapping")
}

/// A barrier's subresource range names only subresources of its texture
/// (`LARP_BARRIER_RANGE`).
#[inline]
pub(crate) fn barrier_range() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_BARRIER_RANGE", "barrier subresource ranges stop at the texture's own")
}

/// The title's threads that record command lists run at least at the
/// priority of its highest job threads (`LARP_RECORD_PRIORITY`).
#[inline]
pub(crate) fn record_priority() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_RECORD_PRIORITY", "the title's recording threads run as high as its job threads")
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

/// The submit thread's fast paths (`LARP_SUBMIT_FAST`, from VODKA pull
/// request 2882 by skuza-oss, GPL-3.0-or-later, adapted): batched
/// waiting-slot drains, FIFO release of the small/copy list pools, a
/// scratch-reusing `small_send` with prefix-span planning, skipping the
/// submission-time steps of a list that has none, and reused texture/mip
/// scratch. Opt-in, unlike the flags here that are on unless turned off:
/// on only for `1`, off when unset or anything else, so unset, `0` and
/// `off` all restore the old behaviour exactly.
#[inline]
pub(crate) fn submit_fast() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("LARP_SUBMIT_FAST")
            .and_then(|value| value.to_str().map(|value| value.trim() == "1"))
            .unwrap_or(false);
        tracing::info!(on, "perf: submit-thread fast paths (LARP_SUBMIT_FAST)");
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

/// Satisfied fence waits survive a deferred-signal rewind
/// (`LARP_FENCE_LATCH`, default on; `0` or `off` restores the old
/// wait-on-the-raw-value behaviour). From larpcity pull request 6859
/// (ExzoTikStyle, GPL-3.0-or-later), adapted: each pending wait registers
/// its threshold before any settle/drain, so a `10 -> 5` rewind cannot
/// hide a threshold already reached.
#[inline]
pub(crate) fn fence_latch() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(
        &ON,
        "LARP_FENCE_LATCH",
        "satisfied fence waits survive a deferred-signal rewind",
    )
}

/// Upload-byte accounting in `pieces::take` / cancellation
/// (`LARP_PIECES_UPLOAD_ACCOUNT`, default on; `0` or `off` restores the
/// old zero-across-reservations accounting with no cancellation wakeup).
/// From larpcity pull request 6855 (ExzoTikStyle, GPL-3.0-or-later),
/// adapted to Causeway's `take()` (no submission number) and `CopyUp` queue.
#[inline]
pub(crate) fn pieces_upload_account() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(
        &ON,
        "LARP_PIECES_UPLOAD_ACCOUNT",
        "pieces take deducts only queued upload bytes and cancellations wake DRAINED waiters",
    )
}

/// A pager release whose edges both sit on whole pages takes each covered
/// page's piece list once instead of re-checking every piece for overlap
/// (`LARP_PIECES_RELEASE_TAKE`, default on; `0` or `off` restores the old
/// overlap-filtered `pieces::State::meeting` scan). From VODKA pull
/// request 2844 (skuza-oss/vodka, GPL-3.0-or-later), whose `pieces.rs`
/// matches this tree's shape.
#[inline]
pub(crate) fn pieces_release_take() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(
        &ON,
        "LARP_PIECES_RELEASE_TAKE",
        "a whole-page streamed-geometry release takes each page's piece list once",
    )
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

/// Descriptor record reads yield at 64 spins and sleep 1 ms after 128 failed
/// checks instead of spinning 2048 times (`LARP_DESC_SPIN_YIELD`, default on;
/// `0` or `off` restores the 2048-spin budget; source: vodka 4d323f0, whose
/// 2048-spin predecessor came from larpcity/larp#1419).
#[inline]
pub(crate) fn desc_spin_yield() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_DESC_SPIN_YIELD", "descriptor record reads yield at 64 spins and sleep after 128")
}

/// Card-side constants copies order their source and slab with scoped
/// enhanced buffer barriers instead of legacy transitions plus a UAV
/// barrier (`LARP_CARD_BARRIERS`, default on; `0` or `off` restores the
/// legacy transitions and the global-by-default UAV barrier; from vodka
/// 17b0a51 and 7e11294, GPL-3.0-or-later).
#[inline]
pub(crate) fn card_barriers() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_CARD_BARRIERS", "card constants copies use scoped buffer barriers")
}

/// A direct descriptor record write advances the persistent tables' write
/// epochs (`LARP_DESC_TABLE_EPOCH`, default on; `0` or `off` restores the
/// old copy-only publishing; from vodka 24c529a, GPL-3.0-or-later).
#[inline]
pub(crate) fn desc_table_epoch() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_DESC_TABLE_EPOCH", "direct descriptor writes advance persistent table epochs")
}

/// A buffer refresh asked outside the copy's logical extent refreshes
/// nothing, and refresh lengths clamp against that extent instead of
/// `start + len - address`, which underflows for a padded view past a
/// smaller registered buffer (`LARP_DESC_REBIND`, default on; `0` or
/// `off` restores the old unchecked clamp; from larpcity/larp pull
/// request 6873, ExzoTikStyle, GPL-3.0-or-later).
#[inline]
pub(crate) fn desc_rebind() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_DESC_REBIND", "buffer refreshes clamp to the logical extent")
}

/// The submission-time half of larpcity/larp pull request 6873
/// ('LARP_DESC_SUBMIT_REBIND', opt-in; '1' turns it on, unset/'0'/'off'
/// restore the old behaviour exactly): indexed buffer slots are
/// revalidated under their making stripe at a draw's pass, a slot another
/// open list still reads is handed off to the next submission's drain
/// instead of being rebound under it, swaps replay onto older open lists
/// at submission, replay refreshes are held apart from recording holds
/// and released on resubmission, and a placed-alias creation failure is
/// retried rather than settled as a refusal (deterministic refusals
/// settle once per (record, backing)). Opt-in, unlike 'LARP_DESC_REBIND':
/// the adaptation of the upstream handoff to this tree's submission
/// planning is not measured live yet, so unset, '0' and 'off' all keep
/// the old slot making, refresh holds and alias outcomes exactly.
#[inline]
pub(crate) fn desc_submit_rebind() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("LARP_DESC_SUBMIT_REBIND")
            .and_then(|value| value.to_str().map(|value| value.trim() == "1"))
            .unwrap_or(false);
        tracing::info!(on, "perf: indexed buffer views rebind at submission (LARP_DESC_SUBMIT_REBIND)");
        on
    })
}

/// Descriptor heap snapshots are released by reusing each recording
/// thread's range buffer under a generation counter, instead of leaking
/// a boxed copy of the range list on every heap make and drop
/// (LARP_DESC_SNAPSHOT_RELEASE, default on; `0` or `off` restores the
/// leaked whole-list publishing exactly; from VODKA pull request 2886).
#[inline]
pub(crate) fn desc_snapshot_release() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_DESC_SNAPSHOT_RELEASE", "descriptor heap range snapshots are reused per thread, not leaked per heap change")
}

/// Replaced MVFG depth/motion history copies are retired with their GPU list,
/// the MVFG context is sized from the motion grid, and mismatched depth is
/// point-resampled onto that grid instead of reused or dropped in flight
/// (`LARP_MVFG_RETIRE`, default on; `0`/off restores the old immediate
/// replacement, render-sized context and unresampled depth; from larpcity/larp
/// PR #6863, ExzoTikStyle, GPL-3.0-or-later).
#[inline]
pub(crate) fn mvfg_retire() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_MVFG_RETIRE", "MVFG history pair retired with its list, sized from the motion grid, mismatched depth resampled")
}

/// Alt+Enter does not put the swap chain into DXGI exclusive fullscreen:
/// the no-Alt+Enter association is made on the factory actually used (a
/// Streamline proxy may swallow it) and on the plain system factory too,
/// and a fullscreen state DXGI reaches anyway (Alt+Tab, minimize/restore)
/// is left at the next present ('LARP_ALTENTER_FIX', default on; '0' or
/// 'off' restores the old parent-only association with no recovery; from
/// vodka 30e05ef, adapted from Beer-by-Foxhound b001b2f, GPL-3.0-or-later).
#[inline]
pub(crate) fn altenter_fix() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_ALTENTER_FIX", "Alt+Enter association on the real factory plus exclusive-fullscreen recovery")
}

/// A refused buffer SRV clears its descriptor slot and publishes nothing
/// (no stale shift or kept buffer); a refused constant view recycles its
/// slot to a null-constants slot instead of dropping the draw, and a
/// refused scratch (place/heap) view caches nothing (LARP_SRV_REFUSAL_FIX,
/// default on; `0` or `off` restores the old slot-left-as-it-was publishing
/// exactly; from larpcity PR #6858, ExzoTikStyle, GPL-3.0-or-later).
#[inline]
pub(crate) fn srv_refusal_fix() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_SRV_REFUSAL_FIX", "refused buffer SRVs clear their slot; refused constants read zeros")
}

/// Hair colour-table uploads are snapshotted at recording instead of read at
/// submission (LARP_HAIR_TABLES, default on; `0` or `off` restores the old
/// deferred fill; from VODKA 31c12b6f and 2d2073ba, GPL-3.0-or-later).
#[inline]
pub(crate) fn hair_tables() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_HAIR_TABLES", "snapshot hair colour-table uploads at recording")
}

/// Unaligned fed frame-heap CBVs copy from the fed card buffer in the list's
/// prelude (or inline for GPU-written ranges) instead of deferring a title
/// read (LARP_FED_CBV_SNAPSHOT, default on; `0` or `off` restores the old
/// deferred fill; from VODKA c29e1426 and 85f93228, GPL-3.0-or-later).
#[inline]
pub(crate) fn fed_cbv_snapshot() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(
        &ON,
        "LARP_FED_CBV_SNAPSHOT",
        "snapshot fed frame-heap CBVs on the card instead of deferring title reads",
    )
}

/// When a recording thread exits, its mine's unused staging slots return
/// to the heap's free list and the sweep prunes its registry entry,
/// instead of the registry holding a strong reference (and up to a
/// block of unused slots) for every exited thread for the whole run
/// (LARP_STAGE_SLOT_RECLAIM, default on; 0 or off restores the old
/// strong-registry retention exactly; from larpcity PR #6885,
/// ExzoTikStyle, GPL-3.0-or-later).
#[inline]
pub(crate) fn stage_slot_reclaim() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_STAGE_SLOT_RECLAIM", "exited recording threads return their unused staging slots")
}

/// An ended set that published no views is given back at once instead of
/// waiting as an empty record behind the oldest live list (one such record
/// per exited thread could pile up there while a list stayed live)
/// (LARP_STAGE_EMPTY_SET_FAST, default on; 0 or off restores queueing
/// every ended set alike; the empty-set half of VODKA pull request 2855,
/// GPL-3.0-or-later).
#[inline]
pub(crate) fn stage_empty_set_fast() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_STAGE_EMPTY_SET_FAST", "empty ended staging sets are given back at once")
}

/// Once the first disk scan of this run is known, a creation the scan
/// already lists does not copy its record body into the save queue again
/// (its shaders still do, in case the separate shader file lacks them);
/// records queued before the scan are still checked by the writer
/// (LARP_CREATED_RECORD_SKIP, default on; 0 or off restores copying
/// every first-seen body; from VODKA pull request 2874, GPL-3.0-or-later).
#[inline]
pub(crate) fn created_record_skip() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_CREATED_RECORD_SKIP", "creations already on disk skip their record copy")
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

/// VODKA wave 1 (vodka 8d16ed3), on unless `LARP_CPU_WAVE1=0`: a hash tag
/// in each placed-view shape index entry (a probe past another shape is
/// rejected without reading its page), a 2-way per-thread shape cache, buffer
/// spans in the draw state's memo (any offset inside the same buffer is
/// answered without `crate::shadow::find`), and persistent table lists by
/// index instead of through a map.
#[inline]
pub(crate) fn cpu_wave1() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    on_with_info(
        &ON,
        "LARP_CPU_WAVE1",
        "perf: VODKA wave 1 on: tagged shape index, 2-way shape cache, memo buffer spans, direct persistent tables (LARP_CPU_WAVE1=0 turns it off)",
    )
}

/// VODKA wave 2 (vodka 45c0aaf), on unless `LARP_CPU_WAVE2=0`: draws and
/// dispatches counted in per-thread shards of their own cache line, and the
/// constant-view counters only the host meter's debug lines read left
/// uncounted while those lines are off.
#[inline]
pub(crate) fn cpu_wave2() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    on_with_info(
        &ON,
        "LARP_CPU_WAVE2",
        "perf: VODKA wave 2 on: sharded draw/dispatch counters, debug-only constant-view counters (LARP_CPU_WAVE2=0 turns it off)",
    )
}

/// VODKA wave 3 (vodka 6ccc959), on unless `LARP_CPU_WAVE3=0`: a bind of a
/// standing table list with nothing owed, read whole with no twin or bytes'
/// view, is placed where the list lies with no lend of the list and no call
/// of `stand` (release builds; diagnostics builds keep the full path).
#[inline]
pub(crate) fn cpu_wave3() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    on_with_info(
        &ON,
        "LARP_CPU_WAVE3",
        "perf: VODKA wave 3 on: standing table lists placed with no stand walk (LARP_CPU_WAVE3=0 turns it off)",
    )
}

/// An on-unless-`0` switch that writes one info line when it is on (and
/// nothing when it is off).
fn on_with_info(cell: &OnceLock<bool>, var: &str, line: &'static str) -> bool {
    *cell.get_or_init(|| {
        let on = flag_on(std::env::var_os(var).as_deref());
        if on {
            tracing::info!("{line}");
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

/// `LARP_SHORT_SPIN` (on; `=0` the waits as before): a paced wait with a spin tail
/// ([`crate::frame`]'s `LARP_FRAME_SPIN`) sleeps to [`SHORT_TAIL`] short of its time and
/// yields the processor for the rest ([`wait_until`]), instead of spinning the last
/// part: a spin before every wait is a processor taken from the title's threads (its
/// audio among them) on a busy CPU. From DILIH larp-dilih 1.3 (`perf_flags`).
pub(crate) fn short_spin() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_SHORT_SPIN", "paced waits sleep to 0.25 ms short, then yield")
}

/// What [`wait_until`] does not sleep of a wait: std's sleep is a
/// high-resolution waitable timer (`CREATE_WAITABLE_TIMER_HIGH_RESOLUTION`,
/// Rust 1.75 on), which wakes within about this.
pub(crate) const SHORT_TAIL: std::time::Duration = std::time::Duration::from_micros(250);

/// How much of a wait with `left` to go [`wait_until`] sleeps.
fn sleep_part(left: std::time::Duration) -> std::time::Duration {
    left.saturating_sub(SHORT_TAIL)
}

/// Sleeps to [`SHORT_TAIL`] short of `due`, then yields until it: a thread
/// ready on this processor runs in the tail where a spin held it.
pub(crate) fn wait_until(due: std::time::Instant) {
    let sleep = sleep_part(due.saturating_duration_since(std::time::Instant::now()));
    if !sleep.is_zero() {
        std::thread::sleep(sleep);
    }
    while std::time::Instant::now() < due {
        std::thread::yield_now();
    }
}

/// Whether a fed-heap bytes entry's view is made once per list and found
/// again by its record words (`LARP_VODKA_BYTE_VIEWS`; source: vodka 2d1dc51).
#[inline]
pub(crate) fn vodka_byte_views() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_VODKA_BYTE_VIEWS", "bytes-entry view cache per list")
}

/// Whether setting the same vertex or index buffer view again leaves the
/// host list's recording as it stands (`LARP_VODKA_VBIB_DEDUP`; source:
/// vodka 2d1dc51).
#[inline]
pub(crate) fn vodka_vbib_dedup() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_VODKA_VBIB_DEDUP", "vertex and index buffer set dedup")
}

/// Texture events' upload arenas (`crate::texevents`): one thread makes the
/// next arena while the others wait for it, arenas made and not needed are
/// kept as spares (`LARP_UPLOAD_ARENA_SHARED`, default on; source: vodka a3afc7a).
/// Off: every thread short of room makes an arena of its own and all but one
/// are let go.
#[inline]
pub(crate) fn upload_arena_shared() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_UPLOAD_ARENA_SHARED", "shared texture upload arenas")
}

/// With shared arenas, the next arena is made in the background once a
/// quarter of the current one is used (`LARP_UPLOAD_ARENA_AHEAD`, default on).
#[inline]
pub(crate) fn upload_arena_ahead() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_UPLOAD_ARENA_AHEAD", "background texture upload arena refill")
}

/// Read-only title textures committed not resident and made resident by the
/// paging queue, the host queues waiting for it (`crate::residency`,
/// `LARP_ASYNC_RESIDENT`, default on; source: vodka a3afc7a).
#[inline]
pub(crate) fn async_resident() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(&ON, "LARP_ASYNC_RESIDENT", "asynchronous residency of new read-only textures")
}

/// Texture read-backs honor the destination corner and the source box or
/// selected mip footprint, and land only the copied rows so untouched
/// destination bytes survive (`LARP_READBACK_BOX`, default on; `0`/`off`
/// restores the old whole-footprint read-back that refused a destination
/// corner and overwrote the full rows). From recompdev/tequila 702ab48 and
/// 4c2fc50, GPL-3.0-or-later.
#[inline]
pub(crate) fn readback_box() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(
        &ON,
        "LARP_READBACK_BOX",
        "texture read-backs honor destination corner and source box",
    )
}

/// Cached texture shapes are bounded with FIFO eviction and evicted
/// footprints release outside the lock (`LARP_TEX_SHAPE_CACHE`, default on;
/// `0`/`off` restores the unbounded shape map). From recompdev/tequila
/// 0f20cf2, GPL-3.0-or-later.
#[inline]
pub(crate) fn texture_shape_cache() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    env_bool(
        &ON,
        "LARP_TEX_SHAPE_CACHE",
        "bounded cached texture shapes, released outside the lock",
    )
}

#[cfg(test)]
mod tests {
    use super::{flag_on, opt_in_on};
    use std::ffi::OsStr;

    #[test]
    fn wait_until_sleeps_all_but_the_tail() {
        use std::time::Duration;
        let ms = Duration::from_millis;
        assert_eq!(super::sleep_part(ms(3)), Duration::from_micros(2750));
        // Inside the tail (or past the time): no sleep, only yields.
        assert_eq!(super::sleep_part(Duration::from_micros(200)), Duration::ZERO);
        assert_eq!(super::sleep_part(Duration::ZERO), Duration::ZERO);
        let due = std::time::Instant::now() + ms(3);
        super::wait_until(due);
        assert!(std::time::Instant::now() >= due);
    }

    #[test]
    fn promoted_cbv_bounds_stays_on_unless_explicitly_off() {
        for off in ["0", "off", "OFF", " 0 ", "off\r\n"] {
            assert!(!flag_on(Some(OsStr::new(off))), "{off:?}");
        }
        for on in ["1", "on", "", "auto"] {
            assert!(flag_on(Some(OsStr::new(on))), "{on:?}");
        }
    }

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
