//! The layer's allocator of streamed memory, in place of the title's pager.
//!
//! **What it replaces.** The title's pager hands streamed resources
//! address ranges in two windows (A for the CPU, B for the GPU) and
//! maps pool pages under them with page-mapping calls on its own copy
//! queue. Here the windows are one
//! arena of ordinary title memory, write-watched like any plain reservation
//! (`crate::watch`), and nothing is mapped or unmapped in it: the
//! front end replaces the pager's entry points whole (`apps/larp`
//! `hooks::stream_pager`) and they call this module. `xmem_pager_init`
//! publishes the arena as both windows, so every address the title derives
//! from them (window B to A and back) is the arena address itself; the
//! title's own windows stay reserved and idle.
//!
//! **The arena.** A reservation of the window's size in the title's own
//! window's address range, made by the runtime as the title's plain
//! reservations are (`larp_hle` xmem `XMemVirtualAlloc`, registered in
//! `crate::regions`). Its pages are committed where the title's pager
//! mapped pool pages and decommitted where it unmapped them: a block's
//! first pages, as many as its chunk's size rounded to 64 KiB (the title
//! maps no more of a block), and a small page, at the hand-out; all of them
//! when the block or the emptied small page goes back to the free ones
//! (one a storage read still writes: when it leaves its rest). So what the
//! process has committed of the arena is what is handed out, and a title
//! or layer access to memory given back faults as it would on the console
//! once the unmap ran, where it read whatever the next owner wrote.
//!
//! **The pages kept.** Up to `LARP_ARENA_KEEP` MB of the pages a block or an
//! emptied small page gives back (0 by default, as before; `256` is upstream's; `0` gives every one of them
//! to the system, as before) stay committed, one bit each ([`keep_pages`]): a
//! hand-out that finds its pages kept takes them without a system call, which
//! a streaming session makes thousands of times. A page so kept and read by a
//! title before it is handed out again does not fault: it returns what its
//! last owner wrote, as a page the host refused to decommit does.
//!
//! The layer's own reads of title memory at an address it holds from
//! before a release go through the kernel and fail there (`crate::safecopy`).
//! Two of its accesses come after the recording. The rectangle expansion
//! (`crate::draw`) reads its vertices at the submission: a streamed
//! buffer's only where a pipeline got no rectangle stage and its vertex
//! buffer is a piece (the pieces' line counts those reads). It reads a
//! piece's system copy with a copy that fails instead of faulting
//! (`crate::safecopy` `copy_known`): a page decommitted by then leaves the
//! rectangles zeroed and not drawn (counted in the pieces' line), and one
//! handed out again holds the next owner's bytes, as on the console. A
//! read-back's rows (`crate::host` `read_backs`) are written to the
//! address of the title's buffer object, which for a streamed buffer is
//! its piece's and no memory at all (`crate::pieces`).
//!
//! **The shapes.** As the title's pager hands them out:
//! - A chunk of over 61441 bytes gets a block of its own: 64 KiB pages, a
//!   power of two of them, aligned to the block's size, from a buddy
//!   allocator over the arena's pages ([`Buddy`]); the lowest free address
//!   that fits is taken.
//! - A smaller chunk gets 4 KiB slots in a small page (one 64 KiB page of 16
//!   slots); a chunk of the CPU (a resource map's virtual chunk) and one of
//!   the GPU (a physical chunk) never share a page. The first run of free
//!   slots that fits is taken, in the lowest page that has one.
//! - A map with a page count (`small_pages`, the trim of its last virtual
//!   chunk) gives back all of that chunk but its first slots: its page
//!   becomes a small page whose first `small_pages` slots stay handed out.
//!
//! **The budget.** The title's counter `g_mem_stream_pool_used` is kept as
//! the title's pager keeps it, under the title's own lock
//! (`g_xmem_pager_lock`, through the title's lock functions): a block adds
//! its chunk's size rounded to 64 KiB at the map's success, a new small
//! page adds 64 KiB, a small page emptied takes it back. A map whose
//! estimate does not fit under `g_mem_stream_pool_budget` is refused and
//! sets `g_mem_stream_starved`; a new small page is refused when the
//! counter stands at the budget. The peak is kept. This module keeps its
//! own count from what it holds, for the frame line beside the title's.
//!
//! **The GPU side.** Nothing of the arena is on the card: a buffer whose
//! memory lies in it has a piece of the layer's buffers (`crate::pieces`),
//! made from its bytes there and released when the memory comes back here
//! (a block, a small page's slots), and the ray-tracing structures named
//! in that memory end with it (`crate::rt::released`). Mip levels hold no
//! range of the arena: they are held under handles (`crate::mips`). A
//! loaded texture's bytes come with its chunk and go to the card under a
//! handle at the place; the pages that hold nothing else stay handed out
//! and committed, their content given up (`crate::streamed::placed`). Where
//! the title's pager would have unmapped pages of window B, the texture
//! events hear it (`crate::texevents::unmapped`).
//!
//! **Reads in flight.** The title's pager counts a block's users: a storage
//! read into a block holds it from its enqueue to its batch's poll, so a
//! block released meanwhile is not handed out again until the read is done.
//! Here a block or an emptied small page that a read the layer serves still
//! writes ([`install`]'s question, answered by the storage queue) rests
//! until it does not, and is looked at again before the next block is taken.
//! The title's count leaves at the release, as the title's does.
//!
//! **Checks.** A wrong hand-out corrupts memory silently. Every hand-out is
//! taken from free space only, so two live ones cannot overlap; every
//! release is checked against what is live there (a block of that shape, or
//! slots all handed out), and one that does not match is refused and said
//! loudly ([`breach`]).
//!
//! **Refusals waited out.** The title's own pager refuses a hand-out and its
//! thread asks again at once, so a full pool or a full arena runs a core
//! flat. With `LARP_PAGER_BACKOFF=1`, a thread refused
//! [`REFUSAL_SPIN_THRESHOLD`] times in a row on one class (the budget, or a
//! run of 1 to 15 slots of the CPU's or the GPU's pages) waits [`backoff`]
//! on that class instead, with the title's pager lock and the allocator's
//! released; [`free_map`] signals the classes it freed once both are
//! dropped (with the switch on: with it off nothing waits, so nothing is
//! woken), and a generation per class keeps a free that lands between a
//! refusal and the wait from being missed.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU8, AtomicU64, AtomicUsize, Ordering::{self, Relaxed}};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::Duration;

/// The pager's page and a small page's slot.
pub const PAGE: usize = 64 << 10;
const SLOT: usize = 4 << 10;
/// The smallest chunk that gets a block of its own (the title's
/// `xmem_pager_alloc_resource_map`: a chunk of 0 to 61441 bytes gets slots).
const BIG: u64 = 61442;
/// Orders of the buddy allocator: blocks of 1 to 2^MAX_ORDER pages.
const MAX_ORDER: usize = 20;

/// Where the title keeps what the allocator works with: offsets resolved to
/// addresses in its image.
#[derive(Clone, Copy, Debug)]
pub struct Title {
    /// `g_xmem_pager_lock` and the title's functions that take and give
    /// it (`fn(&lock)`).
    pub lock: usize,
    pub lock_fn: usize,
    pub unlock_fn: usize,
    /// `g_mem_stream_pool_used`, `g_mem_stream_pool_budget` (eight bytes
    /// each), `g_mem_stream_starved` (a byte) and the peak of the used
    /// count (eight bytes).
    pub used: usize,
    pub budget: usize,
    pub starved: usize,
    pub peak: usize,
    /// `g_mem_stream_category_budgets`: [`CATEGORIES`] budgets of eight
    /// bytes each.
    pub categories: usize,
}

/// The title's streaming categories, each with a budget of its own.
const CATEGORIES: usize = 10;

/// Where the title keeps the allocator's lock and counters ([`install`]).
static TITLE: OnceLock<Title> = OnceLock::new();
/// The pool budget the launch asked for, in bytes; 0 for the title's own
/// ([`install`], [`lower_budget`]).
static ASKED: AtomicU64 = AtomicU64::new(0);
/// That same budget once it took the title's place in bytes (0 until then,
/// and whenever the title's own stays): the budget the starvation warning
/// names, so a budget that was not applied is never said to starve.
static APPLIED: AtomicU64 = AtomicU64::new(0);
/// Whether a storage read the layer serves, not finished, writes `[at, at +
/// len)` (`larp_hle` dstorage `destination_in_flight`).
static IN_FLIGHT: OnceLock<fn(usize, usize) -> bool> = OnceLock::new();
/// The arena's start and length, from [`open`].
static ARENA: [AtomicUsize; 2] = [AtomicUsize::new(0), AtomicUsize::new(0)];
/// The length of the reservation [`open`] was given, which the title is told as its windows'
/// size (the arena is its whole 64 KiB pages).
static RESERVED: AtomicUsize = AtomicUsize::new(0);

/// Whether any of `[at, at + len)` lies in the address range of streamed memory: the
/// reservation published as the pager's windows, `[base, base + its size)` as the title tests
/// an address against them (false before [`open`]). No buffer of `crate::rt` that holds
/// ray-tracing structures has a card range that meets it, so a structure's card address is
/// never a prebuilt structure's title address, nor an address the title would rebase as one
/// of its windows'.
pub(crate) fn meets_window(at: u64, len: u64) -> bool {
    // Acquire pairs with the Release stores in `open` and `clear_arena` so `ARENA[0]` is visible.
    let size = RESERVED.load(Ordering::Acquire) as u64;
    let base = ARENA[0].load(Relaxed) as u64;
    let Some(end) = base.checked_add(size) else {
        return false;
    };
    size != 0 && at < end && base < at.saturating_add(len.max(1))
}

/// Whether `[at, at + len)` lies in the arena (none before [`open`]).
pub(crate) fn in_arena(at: usize, len: usize) -> bool {
    // Acquire pairs with the Release stores in `open` and `clear_arena` so `ARENA[0]` is visible.
    let size = ARENA[1].load(Ordering::Acquire);
    let base = ARENA[0].load(Relaxed);
    let Some(end) = base.checked_add(size) else {
        return false;
    };
    size != 0 && at >= base && at.checked_add(len).is_some_and(|range_end| range_end <= end)
}

/// The front end replaced the pager's entry points; `title` is where the
/// title keeps its lock and counters, `in_flight` whether a storage read
/// still writes a range, `budget` the pool budget the launch asked for in
/// place of the title's ([`lower_budget`]). Call before the title runs.
pub fn install(title: Title, in_flight: fn(usize, usize) -> bool, budget: Option<u64>) {
    let _ = TITLE.set(title);
    let _ = IN_FLIGHT.set(in_flight);
    ASKED.store(budget.unwrap_or(0), Relaxed);
}

/// Whether the 8 GB stream-pool headroom (with the split kept-drop log)
/// is on: `LARP_STREAM_8GB_HEADROOM=0`/`off` restores Causeway's
/// pre-port behaviour exactly (no automatic pool budget -- only an
/// explicit `--stream-budget` lowers the title's -- and the kept-drop
/// counts summed into the one old line). Read once and said.
pub(crate) fn stream_8gb_headroom() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        crate::said_switch(
            "LARP_STREAM_8GB_HEADROOM",
            parse_stream_8gb_headroom(std::env::var("LARP_STREAM_8GB_HEADROOM").ok().as_deref()),
            "stream-pool 8 GB headroom and split kept-drop log",
        )
    })
}

/// `LARP_STREAM_8GB_HEADROOM`: on unless `0` or `off` (trimmed, any case).
fn parse_stream_8gb_headroom(value: Option<&str>) -> bool {
    match value {
        None => true,
        Some(v) => {
            let v = v.trim();
            v != "0" && !v.eq_ignore_ascii_case("off")
        }
    }
}

/// Automatic pool budget, or zero to keep the title's. The 10 GiB gate
/// uses dedicated memory on discrete cards. On UMA that can be just a
/// reservation, so use the WDDM local budget before `--card-budget`
/// instead. The process share uses the capped budget from the same
/// sample (larpcity/larp PR #6865, aptenstudio, GPL-3.0-or-later).
///
/// The title's budgets are sized for a console's memory and it asks the
/// system nothing, so on an 8 GB card the unasked-for budget streams past
/// what the card can hold beside the title's other memory and the
/// layer's own heaps. The room is the process budget, capped by the
/// dedicated memory on a discrete card and the system budget on UMA.
/// With `headroom` a discrete card's share is that room less
/// [`DISCRETE_REST`], which leaves a fixed amount for the title's other
/// memory and the layer's heaps rather than a part that shrinks with
/// the card, so the share grows by all the room beyond that rest.
/// Without it the share is a third of the room, as before (#6865's
/// predecessor). On UMA the share is a third either way, as the
/// system's other memory comes out of the same budget.
///
/// The share is held at [`AUTO_FLOOR`] at least: on a 6 GB card (a
/// process budget of about 5.1 GB) the room less the rest is about
/// 1.1 GB, and the title cannot fit what it must show in that. It then
/// retries refused loads without end, which burns the CPU, leaves
/// roads, faces and lights unloaded and ends in a crash. At the floor
/// the card's use can pass its budget by some hundreds of MB, which
/// the system places in the PC's memory. [`lower_budget`] still only
/// ever lowers.
fn auto_stream_budget_for_adapter(
    figures: Option<crate::cardmem::Figures>,
    dedicated: u64,
    uma: Option<bool>,
    headroom: bool,
) -> u64 {
    let (Some(figures), Some(uma)) = (figures, uma) else {
        return 0;
    };
    // A reported zero on UMA means exhaustion, even if the system budget
    // is also zero or above the gate. Missing telemetry was handled above.
    if uma && figures.budget == 0 {
        return AUTO_FLOOR;
    }
    let limit = if uma { figures.system } else { dedicated };
    if limit == 0 || limit >= (10 << 30) {
        return 0;
    }
    let room = figures.budget.min(limit);
    let third = (room / 3) & !0xFFFF;
    // Keep the discrete policy. On UMA even a sub-page share needs the
    // floor, since returning zero would leave the entire title pool intact.
    if !uma && third == 0 {
        return 0;
    }
    let share = if uma {
        third
    } else if headroom {
        room.saturating_sub(DISCRETE_REST) & !0xFFFF
    } else {
        third
    };
    share.max(AUTO_FLOOR)
}

/// The least automatic pool budget (a multiple of 64 KiB).
const AUTO_FLOOR: u64 = larp_core::config::STREAM_FLOOR_MIB << 20;

/// What a discrete card's automatic budget leaves of the room: the
/// title's memory outside the pool, the layer's own heaps and a reserve.
const DISCRETE_REST: u64 = 4 << 30;

/// Where the title's pool budget came from: [`BUDGET_TITLES`] until
/// [`lower_budget`] lowers it.
static BUDGET_FROM: AtomicU8 = AtomicU8::new(BUDGET_TITLES);
const BUDGET_TITLES: u8 = 0;
const BUDGET_ASKED: u8 = 1;
const BUDGET_AUTO: u8 = 2;

/// Only lower a nonempty pool when a smaller, nonzero budget was selected.
fn lower_pool_budget(own: u64, asked: u64) -> Option<u64> {
    (asked != 0 && own != 0 && asked < own).then_some(asked)
}
/// The budget the launch asked for (`larp run --stream-budget`) takes
/// the place of the title's, with the category budgets lowered in its
/// ratio.
///
/// The title's budgets are constants its graphics init sets by the console
/// it sees (`xmem_set_stream_budgets`: the pool's and one for each
/// category), sized for a console's memory; it asks the system nothing.
/// The card's memory the layer takes for streamed textures and buffers
/// follows what the title streams, so a card with less memory than the
/// console needs the title to stream less, and the budgets are the title's
/// own means for that: its fit lowers the level caps of the lowest
/// priority owners of a category that is over its budget, and a hand-out
/// past the pool's is refused. Lowering the pool's alone would refuse
/// loads without telling the fit what to thin, hence the categories.
///
/// Called from [`open`]: the title's init calls the pager's init right
/// after it has set the budgets and has read the pool's for nothing but
/// that call's arguments, and no hand-out comes before it. A budget is a
/// multiple of 64 KiB, as the title counts its use (a small page is
/// refused where the use equals the budget). Only lower: one at or above
/// the title's leaves the title's.
fn lower_budget() {
    let requested = ASKED.load(Relaxed) & !0xFFFF;
    let (asked, from, source) = if requested != 0 {
        (requested, BUDGET_ASKED, "--stream-budget")
    } else if !stream_8gb_headroom() {
        return;
    } else {
        let Some(host) = crate::host::host() else { return };
        let uma = host.uma_classification();
        let dedicated = if uma == Some(false) { host.adapter_memory() } else { 0 };
        let asked = auto_stream_budget_for_adapter(crate::cardmem::figures(), dedicated, uma, true);
        if asked == 0 {
            return;
        }
        let source = if uma == Some(true) {
            "auto for this UMA adapter's WDDM memory budget"
        } else {
            "auto for this card's memory"
        };
        (asked, BUDGET_AUTO, source)
    };
    let t = title();
    // SAFETY: the title's pool budget, eight bytes in its mapped image.
    let own = unsafe { (t.budget as *const u64).read_volatile() };
    let Some(asked) = lower_pool_budget(own, asked) else {
        // Only a launch option that cannot take effect is worth a warning;
        // an automatic share at or above the title's pool is expected on
        // cards with the room for it.
        if from == BUDGET_ASKED {
            tracing::warn!(
                asked_mb = asked >> 20,
                title_mb = own >> 20,
                "streamed memory: the budget asked for ({}) is not below the title's, which stays",
                source
            );
        } else {
            tracing::info!(
                asked_mb = asked >> 20,
                title_mb = own >> 20,
                "streamed memory: the budget asked for ({}) is not below the title's, which stays",
                source
            );
        }
        return;
    };
    let at = |i: usize| (t.categories + i * 8) as *mut u64;
    // SAFETY: the title's ten budgets, eight bytes each, in its mapped
    // image; its init thread is in the pager's init and nothing reads
    // them before a hand-out.
    let titles: [u64; CATEGORIES] = std::array::from_fn(|i| unsafe { at(i).read_volatile() });
    let lowered = if small_category_budgets() {
        category_budgets(titles, asked, own)
    } else {
        titles.map(|c| ((u128::from(c) * u128::from(asked) / u128::from(own)) as u64) & !0xFFFF)
    };
    let mut categories = [[0u64; 2]; CATEGORIES];
    for (i, c) in categories.iter_mut().enumerate() {
        *c = [titles[i], lowered[i]];
        if c[1] != c[0] {
            // SAFETY: as above.
            unsafe { at(i).write_volatile(c[1]) };
        }
    }
    // SAFETY: the title's pool budget, as above.
    unsafe { (t.budget as *mut u64).write_volatile(asked) };
    APPLIED.store(asked, Relaxed);
    BUDGET_FROM.store(from, Relaxed);
    let mb = |i: usize| categories.iter().map(|c| format!("{:.1}", c[i] as f64 / 1048576.0)).collect::<Vec<_>>().join(", ");
    tracing::info!(
        "streamed memory: the title's pool budget lowered from {} MB to {} MB ({}), its category budgets from {} MB to {} MB",
        own >> 20,
        asked >> 20,
        source,
        mb(0),
        mb(1)
    );
}

/// `LARP_PAGER_SMALL_BUDGETS` (default on; `0`/`off`/`false`/`no` restores
/// scaling every category in the pool's ratio): when the stream pool budget
/// is lowered, categories of at most [`SMALL_CATEGORY`] keep the title's
/// budget and the larger ones absorb the difference. From larpcity 6d2d5b59
/// (gamingwithhomie / Akspro2006, GPL-3.0-or-later; also VODKA PR #4615).
fn small_category_budgets() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch_on("LARP_PAGER_SMALL_BUDGETS");
        crate::said_switch(
            "LARP_PAGER_SMALL_BUDGETS",
            on,
            "streamed memory: small stream category budgets are kept when the pool budget is lowered",
        )
    })
}

/// The largest of the title's category budgets [`lower_budget`] leaves at
/// the title's size. The title sets categories 5 to 8 to 16, 8, 16 and
/// 1 MiB on Series S and 64, 8, 64 and 1 MiB on Series X, what the map
/// and the interface stream; the world's five are 80 MiB and more on
/// both.
const SMALL_CATEGORY: u64 = 64 << 20;

/// The title's category budgets (`title`) once the pool's goes from `own`
/// to `asked` ([`lower_budget`]), each a multiple of 64 KiB where lowered.
///
/// A small category (at most [`SMALL_CATEGORY`]) keeps the title's budget:
/// lowering those with the pool (1 to 16 MB at the title's, halved at a
/// 2000 MB pool) left the map screen on its loading screen for good, for
/// at most some tens of MB saved. A larger one is lowered by the pool's
/// ratio, so that the largest does not take most of a lowered pool, and
/// further where that and the kept small ones together would pass the
/// lowered pool: the large ones absorb what the small ones keep, and the
/// budgets never add up to more than the pool's. A pool too small for the
/// small ones alone lowers all of them in its ratio, as before.
fn category_budgets(title: [u64; CATEGORIES], asked: u64, own: u64) -> [u64; CATEGORIES] {
    let ratio =
        |c: u64, to: u64, from: u64| (u128::from(c) * u128::from(to) / u128::from(from)) as u64;
    let sum = |small: bool| {
        let them = title.iter().filter(|&&c| (c <= SMALL_CATEGORY) == small);
        them.fold(0u64, |s, &c| s.saturating_add(c))
    };
    let (kept, large) = (sum(true), sum(false));
    if own == 0 {
        return title;
    }
    if kept >= asked {
        return title.map(|c| ratio(c, asked, own) & !0xFFFF);
    }
    // The large ones in the pool's ratio, or in that of what the small
    // ones leave of the pool where the pool's would pass it.
    let (to, from) = if ratio(large, asked, own) <= asked - kept {
        (asked, own)
    } else {
        (asked - kept, large)
    };
    title.map(|c| if c <= SMALL_CATEGORY { c } else { ratio(c, to, from) & !0xFFFF })
}

/// Whole 64 KiB pages for a non-empty arena reservation that fits `u32` page indices.
fn arena_pages(len: usize) -> Option<u32> {
    let pages = u32::try_from(len / PAGE).ok()?;
    (pages > 0).then_some(pages)
}

fn clear_arena() {
    // Release pairs with Acquire loads of `RESERVED` and `ARENA[1]` in window/arena queries.
    RESERVED.store(0, Ordering::Release);
    ARENA[1].store(0, Ordering::Release);
    ARENA[0].store(0, Relaxed);
    *state() = None;
}

/// The arena `[base, base + len)` was reserved (in place of
/// `xmem_pager_init`): hand-outs come from it from now on.
/// `LARP_PAGER_HARDEN` (default on, `0`/`off` restores): an arena that is empty, wraps the address
/// space or exceeds the page-index range stays closed; a map whose chunk estimates overflow, a
/// zero or oversized block and a block that overflows 64 KiB rounding are refused (not wrapped).
/// The other arithmetic in the pager is saturating or checked either way and gives the same
/// answers for sane values. Source larp-city 308ebaca (ExzoTikStyle), GPL-3.0. Read once.
fn harden() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::said_switch("LARP_PAGER_HARDEN", crate::switch_on("LARP_PAGER_HARDEN"), "pager bounds hardening"))
}

pub fn open(base: usize, len: usize) {
    if !harden() {
        let pages = (len / PAGE) as u32;
        RESERVED.store(len, Relaxed);
        ARENA[0].store(base, Relaxed);
        ARENA[1].store(pages as usize * PAGE, Relaxed);
        *state() = Some(State::new(base, pages));
        lower_budget();
        crate::rt::window_opened(base as u64, len as u64);
        return;
    }
    let Some(pages) = base.checked_add(len).and_then(|_| arena_pages(len)) else {
        tracing::error!(
            base = format_args!("{base:#x}"),
            len = format_args!("{len:#x}"),
            "streamed memory: the pager arena is empty, exceeds the address space, or exceeds the page limit; it stays closed"
        );
        clear_arena();
        return;
    };
    let arena_len = (pages as usize).saturating_mul(PAGE);
    // Publish `ARENA[0]` before the lengths so Acquire readers of `ARENA[1]` or
    // `RESERVED` see the matching base.
    ARENA[0].store(base, Relaxed);
    ARENA[1].store(arena_len, Ordering::Release);
    RESERVED.store(len, Ordering::Release);
    *state() = Some(State::new(base, pages));
    lower_budget();
    tracing::debug!(
        base = format_args!("{base:#x}"),
        len = format_args!("{arena_len:#x}"),
        "streamed memory: the layer's allocator serves the pager's hand-outs from this arena (both of the pager's \
         windows)"
    );
    // A structure buffer made before the range was known may meet it (counted).
    crate::rt::window_opened(base as u64, len as u64);
}

/// The arena of `len` bytes could not be reserved: the pager's windows
/// stay unset (said).
pub fn not_reserved(len: usize) {
    clear_arena();
    tracing::error!(
        len = format_args!("{len:#x}"),
        "streamed memory: the arena could not be reserved; the pager's windows stay unset"
    );
}

fn title() -> &'static Title {
    TITLE.get().expect("the allocator is installed before the title runs")
}

/// The title's lock, held while this lives.
struct Locked(&'static Title);

impl Locked {
    fn take() -> Locked {
        let t = title();
        // SAFETY: the title's lock function on its lock, as its pager calls it.
        let lock: extern "system" fn(usize) = unsafe { std::mem::transmute(t.lock_fn) };
        lock(t.lock);
        Locked(t)
    }
}

impl Drop for Locked {
    fn drop(&mut self) {
        // SAFETY: as above.
        let unlock: extern "system" fn(usize) = unsafe { std::mem::transmute(self.0.unlock_fn) };
        unlock(self.0.lock);
    }
}

impl Locked {
    fn used(&self) -> u64 {
        // SAFETY: the title's counter, eight bytes in its image; written
        // under the lock this holds.
        unsafe { (self.0.used as *const u64).read_volatile() }
    }
    fn set_used(&self, v: u64) {
        // SAFETY: as above.
        unsafe { (self.0.used as *mut u64).write_volatile(v) }
    }
    fn budget(&self) -> u64 {
        // SAFETY: as above.
        unsafe { (self.0.budget as *const u64).read_volatile() }
    }
    fn starve(&self) {
        // SAFETY: the title's flag, a byte in its image.
        unsafe { (self.0.starved as *mut u8).write_volatile(1) }
    }
    fn peak(&self) {
        let used = self.used();
        // SAFETY: the title's peak, eight bytes in its image.
        unsafe {
            let peak = self.0.peak as *mut u64;
            if peak.read_volatile() < used {
                peak.write_volatile(used);
            }
        }
    }
}

/// What a block was handed out for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    /// A resource map's virtual chunk: the CPU's.
    Cpu,
    /// A physical chunk: the GPU's.
    Gpu,
}

#[derive(Clone, Copy, Debug)]
struct Block {
    order: u8,
    kind: Kind,
    /// Its first pages that are committed: its chunk's.
    committed: u32,
}

/// A small page: whether it holds GPU chunks, which of its 16 slots are
/// handed out (`used`), and which released slots still have pending storage
/// writes (`resting`) so they are not reused prematurely (VODKA PR #4232,
/// GPL-3.0-or-later). Runs, allocation and wakeups see only `used`; a
/// resting slot returns to the free runs once its write has finished.
#[derive(Clone, Copy, Debug)]
struct Small {
    gpu: bool,
    used: u16,
    resting: u16,
}

impl Small {
    #[inline]
    fn occupied(self) -> u16 {
        self.used | self.resting
    }
}

/// The longest run of free slots in a small page's bitmap: its start and
/// length.
fn longest_free(used: u16) -> (u32, u32) {
    let (mut best, mut at, mut run) = ((0, 0), 0, 0);
    for slot in 0..16 {
        if used >> slot & 1 == 0 {
            if run == 0 {
                at = slot;
            }
            run += 1;
            if run > best.1 {
                best = (at, run);
            }
        } else {
            run = 0;
        }
    }
    best
}

/// The first run of `n` free slots in a small page's bitmap.
fn first_fit(used: u16, n: u32) -> Option<u32> {
    let mask = ((1u32 << n) - 1) as u16;
    (0..=16 - n).find(|&slot| used & (mask << slot) == 0)
}

/// The buddy allocator over the arena's pages: free blocks by order, each
/// at a page aligned to its size.
struct Buddy {
    free: Vec<BTreeSet<u32>>,
}

impl Buddy {
    fn new(pages: u32) -> Buddy {
        let mut free = vec![BTreeSet::new(); MAX_ORDER + 1];
        let mut at = 0u32;
        while at < pages {
            let order = (0..=MAX_ORDER as u32)
                .rev()
                .find(|&k| at % (1 << k) == 0 && at as u64 + (1u64 << k) <= pages as u64)
                .unwrap_or(0);
            free[order as usize].insert(at);
            at += 1 << order;
        }
        Buddy { free }
    }

    /// A block of 2^`order` pages: the lowest free one that fits.
    fn take(&mut self, order: usize) -> Option<u32> {
        if order > MAX_ORDER {
            return None;
        }
        let (mut k, at) =
            (order..=MAX_ORDER).filter_map(|k| Some((k, *self.free[k].first()?))).min_by_key(|&(_, at)| at)?;
        self.free[k].remove(&at);
        while k > order {
            k -= 1;
            self.free[k].insert(at + (1 << k));
        }
        Some(at)
    }

    fn give(&mut self, mut at: u32, mut order: usize) {
        if order > MAX_ORDER {
            return;
        }
        while order < MAX_ORDER {
            let buddy = at ^ (1 << order);
            if !self.free[order].remove(&buddy) {
                break;
            }
            at = at.min(buddy);
            order += 1;
        }
        self.free[order].insert(at);
    }
}

/// The order of the block for `bytes`: the power of two of pages that holds
/// them (`MAX_ORDER + 1` when it exceeds `MAX_ORDER`).
fn order_for(bytes: u64) -> usize {
    let pages = bytes.div_ceil(PAGE as u64).max(1);
    pages
        .checked_next_power_of_two()
        .map_or(MAX_ORDER + 1, |p| (p.trailing_zeros() as usize).min(MAX_ORDER + 1))
}

/// Rounds `bytes` up to a 64 KiB multiple, or `None` on `u64` overflow.
fn round64k_checked(bytes: u64) -> Option<u64> {
    bytes.checked_add(0xFFFF).map(|n| n & !0xFFFF)
}

fn round64k(bytes: u64) -> u64 {
    round64k_checked(bytes).unwrap_or(!0xFFFF)
}

struct State {
    base: usize,
    pages: u32,
    buddy: Buddy,
    /// Live blocks by first page.
    blocks: BTreeMap<u32, Block>,
    /// Small pages by page, and per class (CPU 0, GPU 1) and longest free
    /// run (1 to 16) the pages that have it.
    small: BTreeMap<u32, Small>,
    runs: [[BTreeSet<u32>; 17]; 2],
    /// Shared small pages with at least one resting slot, once per page.
    resting_small: Vec<u32>,
    /// Blocks given back while a storage read still wrote them (first
    /// page, order and committed pages): free again once it does not
    /// ([`State::settle`]).
    resting: Vec<(u32, usize, u32)>,
    /// What is handed out, by the allocator's own count: blocks of chunks
    /// (their chunks' bytes rounded to 64 KiB), small pages (64 KiB each).
    counted: u64,
    /// Pages kept committed after being given back ([`keep_pages`]): one bit
    /// per arena page, plus the count of the pages kept.
    kept_bits: Vec<u64>,
    kept: u32,
}

/// Up to this many arena pages a block or an emptied small page gives back
/// stay committed instead of going to the system (`VirtualFree`) and being
/// committed again on the next hand-out (`LARP_ARENA_KEEP`, MB: 0 by
/// default, upstream 256).
fn keep_pages() -> u32 {
    static PAGES: OnceLock<u32> = OnceLock::new();
    *PAGES.get_or_init(|| {
        let mb: u64 = std::env::var("LARP_ARENA_KEEP")
            .ok()
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0);
        let pages = (mb.min(1 << 20) << 20) / PAGE as u64;
        if pages > 0 {
            tracing::info!(
                mb,
                "streamed memory: up to {mb} MB of given-back arena pages stay committed (LARP_ARENA_KEEP=0 turns \
                 this off)"
            );
        }
        pages as u32
    })
}

/// Settles resting blocks in place, keeping the vector's allocation for later waits.
fn settle_resting(
    resting: &mut Vec<(u32, usize, u32)>,
    mut written: impl FnMut(u32, usize) -> bool,
    mut release: impl FnMut(u32, usize, u32),
) {
    let mut i = 0;
    while i < resting.len() {
        let (page, order, committed) = resting[i];
        if written(page, order) {
            i += 1;
        } else {
            // Resting ranges are independent; their order does not affect release.
            resting.swap_remove(i);
            release(page, order, committed);
        }
    }
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn state() -> std::sync::MutexGuard<'static, Option<State>> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

impl State {
    fn new(base: usize, pages: u32) -> State {
        State {
            base,
            pages,
            buddy: Buddy::new(pages),
            blocks: BTreeMap::new(),
            small: BTreeMap::new(),
            runs: std::array::from_fn(|_| std::array::from_fn(|_| BTreeSet::new())),
            resting_small: Vec::new(),
            resting: Vec::new(),
            counted: 0,
            kept_bits: vec![0; (pages as usize).div_ceil(64)],
            kept: 0,
        }
    }

    /// `pages` pages from `page`, of a block that goes back to the free ones,
    /// stay committed if the budget of [`keep_pages`] has room for them;
    /// else they go to the system.
    fn let_go_at(base: usize, kept_bits: &mut [u64], kept: &mut u32, page: u32, pages: u32) {
        let limit = keep_pages();
        if limit > 0 && *kept + pages <= limit {
            for p in page..page + pages {
                let (w, b) = ((p / 64) as usize, p % 64);
                if let Some(word) = kept_bits.get_mut(w)
                    && *word & (1 << b) == 0
                {
                    *word |= 1 << b;
                    *kept += 1;
                }
            }
            return;
        }
        Self::decommit_at(base, page, pages);
    }

    /// Whether all of `pages` pages from `page` were kept at their give-back:
    /// a hand-out of them commits nothing.
    fn all_kept(&self, page: u32, pages: u32) -> bool {
        if self.kept < pages {
            return false;
        }
        for p in page..page + pages {
            let (w, b) = ((p / 64) as usize, p % 64);
            if self.kept_bits.get(w).is_none_or(|word| *word & (1 << b) == 0) {
                return false;
            }
        }
        true
    }

    /// The kept pages among `pages` from `page` are handed out again: their
    /// bits go, and their count with them. The count of kept pages taken.
    fn unkeep(&mut self, page: u32, pages: u32) -> u32 {
        if self.kept == 0 {
            return 0;
        }
        let mut taken = 0u32;
        for p in page..page + pages {
            let (w, b) = ((p / 64) as usize, p % 64);
            if let Some(word) = self.kept_bits.get_mut(w)
                && *word & (1 << b) != 0
            {
                *word &= !(1 << b);
                self.kept -= 1;
                taken += 1;
            }
        }
        taken
    }

    fn address(&self, page: u32) -> usize {
        self.base.saturating_add((page as usize).saturating_mul(PAGE))
    }

    /// The arena page of `address`, if it lies in the arena.
    fn page_of(&self, address: usize) -> Option<u32> {
        let off = address.checked_sub(self.base)?;
        let page = u32::try_from(off / PAGE).ok()?;
        (page < self.pages).then_some(page)
    }

    /// Whether a storage read still writes the block of 2^`order` pages at
    /// `page`. Asks the scheduler's destination index with the allocator's
    /// lock held: counted, with its time.
    fn written(&self, page: u32, order: usize) -> bool {
        Self::written_at(self.base, page, order)
    }

    fn written_at(base: usize, page: u32, order: usize) -> bool {
        let at = base.saturating_add((page as usize).saturating_mul(PAGE));
        let len = u32::try_from(order).ok().and_then(|o| PAGE.checked_shl(o)).unwrap_or(usize::MAX);
        Self::written_range(at, len)
    }

    /// Whether a storage read still writes the range `[at, at + len)`.
    fn written_range(at: usize, len: usize) -> bool {
        let Some(f) = IN_FLIGHT.get() else { return false };
        let started = std::time::Instant::now();
        let written = f(at, len);
        add(IN_FLIGHT_ASKS, 1);
        add(IN_FLIGHT_NS, started.elapsed().as_nanos() as u64);
        written
    }

    /// A block nothing holds any more, its first `committed` pages
    /// committed, goes back to the free ones and its pages to the system
    /// (or to the kept ones, [`keep_pages`]), unless a storage read still
    /// writes it: then it rests as it is.
    fn give(&mut self, page: u32, order: usize, committed: u32) {
        if self.written(page, order) {
            self.resting.push((page, order, committed));
            add(RESTED, 1);
        } else {
            Self::let_go_at(self.base, &mut self.kept_bits, &mut self.kept, page, committed);
            self.buddy.give(page, order);
        }
    }

    /// The resting blocks whose reads are done go back to the free ones.
    fn settle(&mut self) {
        let base = self.base;
        let (resting, buddy, kept_bits, kept) =
            (&mut self.resting, &mut self.buddy, &mut self.kept_bits, &mut self.kept);
        settle_resting(
            resting,
            |page, order| Self::written_at(base, page, order),
            |page, order, committed| {
                Self::let_go_at(base, kept_bits, kept, page, committed);
                buddy.give(page, order);
            },
        );
    }

    /// Commits `pages` pages from `page`, which a hand-out takes from the
    /// free ones (none of them committed); why, if the host refused. Pages
    /// kept at their give-back ([`keep_pages`]) are taken back as they are.
    /// With `LARP_COMMIT_LIMIT_SURVIVE` off a commit-limit refusal is
    /// `Refusal::Room` and said as before, exactly the old behaviour.
    fn commit(&mut self, page: u32, pages: u32) -> Result<(), Refusal> {
        if self.all_kept(page, pages) {
            self.unkeep(page, pages);
            return Ok(());
        }
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, PAGE_READWRITE, VirtualAlloc};
        let _zone = larp_tracy::zone_fine!("streamed: arena pages committed");
        let started = std::time::Instant::now();
        let Some(len) = (pages as usize).checked_mul(PAGE).filter(|&n| n != 0) else {
            return Err(Refusal::Room);
        };
        let Some(at) = (page as usize).checked_mul(PAGE).and_then(|off| self.base.checked_add(off)) else {
            return Err(Refusal::Room);
        };
        // SAFETY: inside the arena's reservation, which is ours.
        let done = unsafe { VirtualAlloc(at as *const _, len, MEM_COMMIT, PAGE_READWRITE) };
        // Read before anything else can set the thread's last error.
        let error = done.is_null().then(std::io::Error::last_os_error);
        add(SYSTEM_NS, started.elapsed().as_nanos() as u64);
        if let Some(error) = error {
            return Err(commit_refused(at, len, &error));
        }
        add(COMMITS, 1);
        // The pages of them that were kept are already counted.
        let kept_taken = self.unkeep(page, pages);
        COMMITTED.fetch_add(len as u64 - u64::from(kept_taken) * PAGE as u64, Relaxed);
        Ok(())
    }

    fn decommit_at(base: usize, page: u32, pages: u32) {
        use windows_sys::Win32::System::Memory::{MEM_DECOMMIT, VirtualFree};
        let _zone = larp_tracy::zone_fine!("streamed: arena pages decommitted");
        let started = std::time::Instant::now();
        let Some(len) = (pages as usize).checked_mul(PAGE).filter(|&n| n != 0) else {
            return;
        };
        let Some(at) = (page as usize).checked_mul(PAGE).and_then(|off| base.checked_add(off)) else {
            return;
        };
        // SAFETY: pages of the arena's reservation that nothing is handed
        // out in and no storage read writes (`give`, `settle`).
        let done = unsafe { VirtualFree(at as *mut _, len, MEM_DECOMMIT) } != 0;
        add(SYSTEM_NS, started.elapsed().as_nanos() as u64);
        if !done {
            tracing::error!(
                at = format_args!("{at:#x}"),
                len = format_args!("{len:#x}"),
                error = std::io::Error::last_os_error().to_string(),
                "streamed memory: the host refused to decommit pages of the arena; they stay committed"
            );
            return;
        }
        add(DECOMMITS, 1);
        COMMITTED.fetch_sub(len as u64, Relaxed);
    }

    /// A block that holds `bytes`, handed out as `kind`: it counts `bytes`
    /// (a multiple of 64 KiB).
    fn block(&mut self, bytes: u64, kind: Kind) -> Result<usize, Refusal> {
        let order = order_for(bytes);
        let rounded = if harden() {
            if bytes == 0 || order > MAX_ORDER {
                add(REFUSED_ROOM, 1);
                return Err(Refusal::Room);
            }
            let Some(rounded) = round64k_checked(bytes) else {
                add(REFUSED_ROOM, 1);
                return Err(Refusal::Room);
            };
            rounded
        } else {
            round64k(bytes)
        };
        self.settle();
        let Some(page) = self.buddy.take(order) else {
            add(REFUSED_ROOM, 1);
            return Err(Refusal::Room);
        };
        let Some(committed) = u32::try_from(rounded / PAGE as u64).ok().or_else(|| (!harden()).then(|| (rounded / PAGE as u64) as u32)) else {
            self.buddy.give(page, order);
            add(REFUSED_ROOM, 1);
            return Err(Refusal::Room);
        };
        if let Err(why) = self.commit(page, committed) {
            self.buddy.give(page, order);
            refuse(why);
            return Err(why);
        }
        self.blocks.insert(page, Block { order: order as u8, kind, committed });
        self.counted = self.counted.saturating_add(rounded);
        Ok(self.address(page))
    }

    /// Gives back the block at `address` that was handed out as `kind` for
    /// `bytes`: its bytes counted, or None (said) if no such block is live.
    fn unblock(&mut self, address: usize, bytes: u64, kind: Kind, what: &str) -> Option<Block> {
        let page = self.page_of(address).filter(|&p| self.address(p) == address);
        let Some((page, b)) = page.and_then(|p| Some((p, *self.blocks.get(&p)?))) else {
            breach(format_args!("{what}: {address:#x}+{bytes:#x} is no block handed out; nothing is given back"));
            return None;
        };
        if b.kind != kind
            || round64k_checked(bytes).is_none_or(|rounded| rounded == 0 || ((PAGE as u64) << b.order) < rounded)
        {
            breach(format_args!(
                "{what}: {address:#x}+{bytes:#x} does not match the block handed out there ({:?}, {:#x} bytes); \
                 nothing is given back",
                b.kind,
                PAGE << b.order
            ));
            return None;
        }
        // `LARP_RECT_PIECE_LIVE`: the buffers whose memory lies in it have their pieces
        // released before the block is given back (decommitted, or free to hand out): a
        // read of a piece's copy made at a submission holds the pieces' lock and is waited
        // for here (lock order: this one, then the pieces').
        let pieces_first = crate::perf_flags::rect_piece_live();
        if pieces_first {
            crate::pieces::released(address, PAGE << b.order);
        }
        self.blocks.remove(&page);
        self.give(page, b.order as usize, b.committed);
        self.counted = self.counted.saturating_sub(round64k(bytes));
        // The buffers whose memory lies in it have their pieces released, and the
        // ray-tracing structures named in it end.
        if !pieces_first {
            crate::pieces::released(address, PAGE << b.order);
        }
        crate::rt::released(address, PAGE << b.order);
        Some(b)
    }

    fn index(&mut self, page: u32, s: Small, on: bool) {
        let occupied = s.occupied();
        let run = if occupied == u16::MAX { 0 } else { longest_free(occupied).1 } as usize;
        if run == 0 {
            return;
        }
        let set = &mut self.runs[usize::from(s.gpu)][run];
        if on {
            set.insert(page);
        } else {
            set.remove(&page);
        }
    }

    fn set_small(&mut self, page: u32, s: Small) {
        if let Some(old) = self.small.insert(page, s) {
            self.index(page, old, false);
        }
        self.index(page, s, true);
    }

    /// Only split an overlapping range so unrelated slots stay reusable.
    fn written_slots_with(&self, page: u32, mask: u16, mut written: impl FnMut(usize, usize) -> bool) -> u16 {
        debug_assert_ne!(mask, 0);
        let base = self.address(page);
        let first = mask.trailing_zeros() as usize;
        let end = 16 - mask.leading_zeros() as usize;
        if !written(base + first * SLOT, (end - first) * SLOT) {
            return 0;
        }
        if end == first + 1 {
            return mask;
        }
        let mut kept = 0;
        for i in first..end {
            let bit = 1 << i;
            if mask & bit != 0 && written(base + i * SLOT, SLOT) {
                kept |= bit;
            }
        }
        kept
    }

    fn written_slots(&self, page: u32, mask: u16) -> u16 {
        self.written_slots_with(page, mask, Self::written_range)
    }

    /// Rechecks the resting slots of pages of class `gpu` (through `written`),
    /// keeping in the resting list only those still written. With `written`
    /// answering false everywhere (no read in flight, or a test) all resting
    /// slots of the class return to the free runs.
    fn settle_slots_with(&mut self, gpu: bool, mut written: impl FnMut(usize, usize) -> bool) {
        let mut pages = std::mem::take(&mut self.resting_small);
        pages.retain(|&page| {
            let mut s = self.small[&page];
            if s.gpu == gpu && s.resting != 0 {
                let still = self.written_slots_with(page, s.resting, &mut written);
                if still != s.resting {
                    s.resting = still;
                    self.set_small(page, s);
                }
            }
            s.resting != 0
        });
        self.resting_small = pages;
    }

    fn settle_slots(&mut self, gpu: bool) {
        self.settle_slots_with(gpu, Self::written_range);
    }

    fn slot_rest_on() -> bool {
        static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| crate::portswitch::env_on("LARP_PAGER_SLOT_REST"));
        *ON
    }

    /// `n` slots (1 to 16) in a small page of the class, from an existing
    /// page if one has them; a new page adds 64 KiB to the title's count,
    /// unless it stands at the budget.
    fn slots(&mut self, t: &Locked, n: u32, gpu: bool) -> Result<usize, Refusal> {
        if n <= 15 {
            // Recheck shared pages whose released slots still have pending
            // storage writes before handing any slot of them out again.
            if !self.resting_small.is_empty() {
                self.settle_slots(gpu);
            }
            let found = (n as usize..=16)
                .filter_map(|run| self.runs[usize::from(gpu)][run].first().copied())
                .min();
            if let Some(page) = found {
                let mut s = self.small[&page];
                let slot = first_fit(s.occupied(), n).expect("a page indexed by its longest free run has it");
                s.used |= (((1u32 << n) - 1) as u16) << slot;
                self.set_small(page, s);
                return Ok(self.address(page) + slot as usize * SLOT);
            }
        }
        if t.used() == t.budget() {
            add(REFUSED_BUDGET, 1);
            return Err(Refusal::Budget);
        }
        self.settle();
        let Some(page) = self.buddy.take(0) else {
            add(REFUSED_ROOM, 1);
            return Err(Refusal::Room);
        };
        if let Err(why) = self.commit(page, 1) {
            self.buddy.give(page, 0);
            refuse(why);
            return Err(why);
        }
        t.set_used(t.used().saturating_add(PAGE as u64));
        self.counted = self.counted.saturating_add(PAGE as u64);
        self.set_small(page, Small { gpu, used: ((1u32 << n) - 1) as u16, resting: 0 });
        add(SMALL_PAGES, 1);
        Ok(self.address(page))
    }

    /// Gives back `n` slots from `address` (the title's
    /// `xmem_pager_free_small`): a page handed out as a one-page block
    /// becomes a small page first, all of its slots handed out; a small page
    /// emptied goes back, and takes 64 KiB from the title's count. The
    /// longest free run it leaves in a page of that class, for the waiters of
    /// [`notify_freed`].
    fn unslot(&mut self, t: &Locked, address: usize, n: u32, what: &str) -> FreedSlots {
        let Some(page) = self.page_of(address) else {
            breach(format_args!("{what}: {address:#x} is outside the arena; nothing is given back"));
            return FreedSlots::default();
        };
        let slot = address
            .checked_sub(self.address(page))
            .and_then(|off| u32::try_from(off / SLOT).ok());
        if n == 0 || address % SLOT != 0 || slot.is_none_or(|s| s.checked_add(n).is_none_or(|end| end > 16)) {
            breach(format_args!(
                "{what}: {n} slots from {address:#x} do not lie in one small page; nothing is given back"
            ));
            return FreedSlots::default();
        }
        let slot = slot.expect("slot verified above");
        if !self.small.contains_key(&page) {
            match self.blocks.get(&page) {
                Some(b) if b.order == 0 => {
                    let gpu = b.kind == Kind::Gpu;
                    self.blocks.remove(&page);
                    // Its 64 KiB stay counted, as the small page's.
                    self.set_small(page, Small { gpu, used: u16::MAX, resting: 0 });
                    add(MADE_SMALL, 1);
                }
                _ => {
                    breach(format_args!(
                        "{what}: {n} slots from {address:#x}, a page that is no small page; nothing is given back"
                    ));
                    return FreedSlots::default();
                }
            }
        }
        let mut s = self.small[&page];
        let mask = (((1u32 << n) - 1) as u16) << slot;
        if s.used & mask != mask {
            breach(format_args!(
                "{what}: {n} slots from {address:#x}, of which some were not handed out (page {:#06x}); nothing is \
                 given back",
                s.used
            ));
            return FreedSlots::default();
        }
        s.used &= !mask;
        // The buffers whose memory lies in the slots have their pieces
        // released, and the ray-tracing structures named in them end.
        crate::pieces::released(address, (n as usize) << 12);
        crate::rt::released(address, (n as usize) << 12);
        if Self::slot_rest_on() {
            let written = self.written_slots(page, mask);
            if written != 0 {
                if s.resting == 0 {
                    self.resting_small.push(page);
                }
                s.resting |= written;
                RESTED_SLOTS.fetch_add(u64::from(written.count_ones()), Relaxed);
            }
        }
        if s.used != 0 {
            self.set_small(page, s);
            return FreedSlots::single(s.gpu, longest_free(s.occupied()).1);
        }
        // The whole page empties: drop it from the shared resting list, then
        // the usual whole-page give handles any pending writes.
        if s.resting != 0 {
            self.resting_small.retain(|&p| p != page);
        }
        self.index(page, self.small[&page], false);
        self.small.remove(&page);
        self.give(page, 0, 1);
        t.set_used(t.used().saturating_sub(PAGE as u64));
        self.counted = self.counted.saturating_sub(PAGE as u64);
        add(SMALL_EMPTIED, 1);
        // The title's pager unmaps it for both processors.
        let at = self.address(page);
        crate::texevents::unmapped(at, PAGE);
        // A fresh page of that class has all 16 slots free.
        FreedSlots::single(s.gpu, MAX_REUSABLE_SLOTS as u32)
    }
}

/// Why a hand-out was refused, for its count ([`refuse`]) and for what the
/// map's refusal tells the title (`alloc_map_under`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Refusal {
    /// The title's budget has no room for it.
    Budget,
    /// The arena has no free range for it, or the host refused its commit
    /// for a reason other than the commit limit (or the switch is off).
    Room,
    /// The host refused its commit at the system's commit limit
    /// (`larp_core::commit`).
    CommitLimit,
}

/// Whether the first commit refused at the limit was said ([`commit_refused`]).
static COMMIT_LIMIT_SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A commit of the arena's `[at, at + len)` the host refused with `error`:
/// said, and (at the commit limit, switch on) recorded for the crash report.
/// The first refusal at the limit is said in full; the rest are counted
/// ([`refuse`]). With the switch off this is the old behaviour exactly:
/// every refusal said, counted as room.
fn commit_refused(at: usize, len: usize, error: &std::io::Error) -> Refusal {
    use larp_core::commit;
    if !commit::survive_on() || !commit::is_commitment_limit(error) {
        tracing::error!(
            at = format_args!("{at:#x}"),
            len = format_args!("{len:#x}"),
            error = error.to_string(),
            "streamed memory: the host refused to commit pages of the arena; the hand-out is refused"
        );
        return Refusal::Room;
    }
    commit::record_failure(commit::Subsystem::Pager, at, len, commit::ERROR_COMMITMENT_LIMIT);
    if !COMMIT_LIMIT_SAID.swap(true, Relaxed) {
        let figures = commit::system_commit_mib();
        tracing::error!(
            at = format_args!("{at:#x}"),
            len = format_args!("{len:#x}"),
            error = error.to_string(),
            committed_mib = figures.map(|f| f.committed_mib),
            limit_mib = figures.map(|f| f.limit_mib),
            "streamed memory: Windows refused to commit pages of the arena at its commit limit; the hand-out is \
             refused and the title told to evict streamed data. Close other applications, free disk space on the \
             page file drive, or increase the Windows paging file size (said once; further refusals are counted \
             in the per-frame line)"
        );
    }
    Refusal::CommitLimit
}

/// A hand-out refused for `why` by a commit: counted. (A budget refusal
/// counts itself where it refuses without trying a commit.)
fn refuse(why: Refusal) {
    match why {
        Refusal::Budget => {}
        Refusal::Room => add(REFUSED_ROOM, 1),
        Refusal::CommitLimit => add(REFUSED_COMMIT, 1),
    }
}

/// A chunk of a resource map, 24 bytes from +16: `{source, destination,
/// size}`; the virtual chunks first.
///
/// # Safety
/// `map` is a live resource map with at least `i + 1` chunks.
unsafe fn chunk(map: *mut u8, i: usize) -> *mut u64 {
    // SAFETY: by the contract.
    unsafe { map.add(16 + 24 * i).cast::<u64>() }
}

/// The longest run of free slots a page already charged can offer: a request
/// of 16 slots (61441 bytes) always needs a fresh 64 KiB page, and so waits
/// on the budget's class rather than on a slot release.
const MAX_REUSABLE_SLOTS: usize = 15;
/// The refusal classes: the budget, then a CPU run of 1 to 15 slots, then a
/// GPU run.
const REFUSAL_KINDS: usize = 1 + 2 * MAX_REUSABLE_SLOTS;

/// The longest free slot run left in the pages [`unslot`](State::unslot) and
/// [`trim`] touched, by class: CPU (`gpu = false`), GPU (`gpu = true`).
#[derive(Clone, Copy, Default)]
struct FreedSlots {
    cpu_run: u32,
    gpu_run: u32,
}

impl FreedSlots {
    fn single(gpu: bool, run: u32) -> Self {
        if gpu {
            Self { cpu_run: 0, gpu_run: run }
        } else {
            Self { cpu_run: run, gpu_run: 0 }
        }
    }

    fn merge(&mut self, other: Self) {
        self.cpu_run = self.cpu_run.max(other.cpu_run);
        self.gpu_run = self.gpu_run.max(other.gpu_run);
    }
}

/// A generation, a waiter count and one condition variable per refusal class
/// (larpcity #3746): [`free_map`] signals the classes it freed once it has
/// dropped the title's pager lock, and a thread that was refused too often on
/// a class waits on it instead of asking again at once.
struct FreeSignal<const N: usize> {
    generations: [AtomicU64; N],
    waiters: [AtomicUsize; N],
    wait: (Mutex<u64>, Condvar),
}

/// One class's epoch from the last size's counter (`last`) and its own
/// (`own`). With LARP_PAGER_EPOCH on, the last size can only be satisfied
/// by a release covering every size, so its counter is shared by all
/// classes and the earlier counters count partial releases only: each
/// applicable release advances exactly the terms it should. With it off,
/// the class's own counter alone, exactly as before.
fn epoch_of(idx: usize, n: usize, last: u64, own: u64, on: bool) -> u64 {
    if !on {
        own
    } else if idx + 1 == n {
        last
    } else {
        last.wrapping_add(own)
    }
}

/// The counters a release of classes 0 to `limit` - 1 advances. A full
/// release (limit == n) already advances every smaller epoch through the
/// shared last counter, so only that counter moves; any other release
/// moves the counters it covers. Off: every covered counter, as before.
fn notify_range(limit: usize, n: usize, on: bool) -> std::ops::Range<usize> {
    let first = if on && limit == n { n - 1 } else { 0 };
    first..limit
}

impl<const N: usize> FreeSignal<N> {
    const fn new() -> Self {
        Self {
            generations: [const { AtomicU64::new(0) }; N],
            waiters: [const { AtomicUsize::new(0) }; N],
            wait: (Mutex::new(0), Condvar::new()),
        }
    }

    fn epoch(&self, idx: usize) -> u64 {
        self.load_epoch_on(idx, Ordering::Acquire, crate::perf_flags::pager_epoch())
    }

    fn load_epoch(&self, idx: usize, order: Ordering) -> u64 {
        self.load_epoch_on(idx, order, crate::perf_flags::pager_epoch())
    }

    fn load_epoch_on(&self, idx: usize, order: Ordering, on: bool) -> u64 {
        epoch_of(idx, N, self.generations[N - 1].load(order), self.generations[idx].load(order), on)
    }

    /// Classes 0 to `count` - 1 were freed.
    fn notify_up_to(&self, count: usize) {
        self.notify_up_to_on(count, crate::perf_flags::pager_epoch());
    }

    fn notify_up_to_on(&self, count: usize, on: bool) {
        let limit = count.min(N);
        if limit == 0 {
            return;
        }
        let mut last = 0u64;
        for g in &self.generations[notify_range(limit, N, on)] {
            last = g.fetch_add(1, Ordering::SeqCst).wrapping_add(1);
        }
        if self.waiters[..limit].iter().any(|w| w.load(Ordering::SeqCst) != 0) {
            let mut guard = self.wait.0.lock().unwrap_or_else(|e| e.into_inner());
            *guard = last;
            self.wait.1.notify_all();
        }
    }

    /// Waits until class `idx` has moved past `epoch`, or `backoff` has
    /// passed. The waiter is counted and the generation looked at again with
    /// the wait's lock held, so a free between the caller's refusal and the
    /// wait here is never missed.
    fn wait_timeout_with_hook(&self, idx: usize, epoch: u64, backoff: Duration, on_enter_wait: impl FnOnce()) {
        let guard = self.wait.0.lock().unwrap_or_else(|e| e.into_inner());
        let waiter = WaiterGuard::enter(&self.waiters[idx]);
        if self.load_epoch(idx, Ordering::SeqCst) == epoch {
            on_enter_wait();
            let (guard, _) = self
                .wait
                .1
                .wait_timeout_while(guard, backoff, |_| self.epoch(idx) == epoch)
                .unwrap_or_else(|e| e.into_inner());
            drop(waiter);
            drop(guard);
        } else {
            drop(waiter);
            drop(guard);
        }
    }
}

static BUDGET_FREE: FreeSignal<1> = FreeSignal::new();
static CPU_SLOT_FREE: FreeSignal<MAX_REUSABLE_SLOTS> = FreeSignal::new();
static GPU_SLOT_FREE: FreeSignal<MAX_REUSABLE_SLOTS> = FreeSignal::new();

/// What a refused hand-out was waiting for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum RefusalKind {
    Budget,
    CpuSlots(u32),
    GpuSlots(u32),
}

impl RefusalKind {
    /// The class of the chunk at index `i` of a map that could not be
    /// handed out whole ([`alloc_map`]).
    fn for_failed_chunk(size: u64, gpu: bool) -> Self {
        if size >= BIG {
            return Self::Budget;
        }
        let slots = slots_for(size);
        if slots > MAX_REUSABLE_SLOTS as u32 {
            return Self::Budget;
        }
        if gpu { Self::GpuSlots(slots) } else { Self::CpuSlots(slots) }
    }

    fn slot_index(n: u32) -> usize {
        (n as usize).saturating_sub(1).min(MAX_REUSABLE_SLOTS - 1)
    }

    fn spin_index(self) -> usize {
        match self {
            Self::Budget => 0,
            Self::CpuSlots(n) => 1 + Self::slot_index(n),
            Self::GpuSlots(n) => 1 + MAX_REUSABLE_SLOTS + Self::slot_index(n),
        }
    }

    fn epoch(self) -> u64 {
        match self {
            Self::Budget => BUDGET_FREE.epoch(0),
            Self::CpuSlots(n) => CPU_SLOT_FREE.epoch(Self::slot_index(n)),
            Self::GpuSlots(n) => GPU_SLOT_FREE.epoch(Self::slot_index(n)),
        }
    }

    fn wait_timeout_with_hook(self, epoch: u64, backoff: Duration, on_enter_wait: impl FnOnce()) {
        match self {
            Self::Budget => BUDGET_FREE.wait_timeout_with_hook(0, epoch, backoff, on_enter_wait),
            Self::CpuSlots(n) => {
                CPU_SLOT_FREE.wait_timeout_with_hook(Self::slot_index(n), epoch, backoff, on_enter_wait)
            }
            Self::GpuSlots(n) => {
                GPU_SLOT_FREE.wait_timeout_with_hook(Self::slot_index(n), epoch, backoff, on_enter_wait)
            }
        }
    }
}

/// Refusals of one class in a row before a thread waits ([`backoff`]).
const REFUSAL_SPIN_THRESHOLD: u32 = 16;
/// How long it waits then.
const REFUSAL_BACKOFF: Duration = Duration::from_millis(1);

/// The pause a thread takes after it was refused on one class
/// `REFUSAL_SPIN_THRESHOLD` times in a row without the class moving
/// (`LARP_PAGER_BACKOFF=1`); none, as before, with the variable unset or
/// anything else, where a refusal is answered at once.
fn backoff() -> Duration {
    static BACKOFF: OnceLock<Duration> = OnceLock::new();
    *BACKOFF.get_or_init(|| {
        if std::env::var("LARP_PAGER_BACKOFF").is_ok_and(|v| v.trim() == "1") {
            tracing::info!(
                "streamed memory: a title thread whose hand-out was refused {} times in a row on the same class \
                 waits {} ms instead of asking again (LARP_PAGER_BACKOFF)",
                REFUSAL_SPIN_THRESHOLD,
                REFUSAL_BACKOFF.as_millis()
            );
            REFUSAL_BACKOFF
        } else {
            Duration::ZERO
        }
    })
}

fn notify_freed(freed_budget: bool, freed_slots: FreedSlots) {
    if freed_budget {
        BUDGET_FREE.notify_up_to(1);
        CPU_SLOT_FREE.notify_up_to(MAX_REUSABLE_SLOTS);
        GPU_SLOT_FREE.notify_up_to(MAX_REUSABLE_SLOTS);
    } else {
        CPU_SLOT_FREE.notify_up_to(freed_slots.cpu_run as usize);
        GPU_SLOT_FREE.notify_up_to(freed_slots.gpu_run as usize);
    }
}

/// A thread's refusals on one class: the generation they were on, and how
/// many in a row.
#[derive(Clone, Copy, Default)]
struct RefusalSpin {
    epoch: u64,
    streak: u32,
}

thread_local! {
    static REFUSAL_SPIN: std::cell::RefCell<[RefusalSpin; REFUSAL_KINDS]> = const {
        std::cell::RefCell::new([RefusalSpin { epoch: 0, streak: 0 }; REFUSAL_KINDS])
    };
    static REFUSAL_SPIN_ACTIVE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A hand-out succeeded: the thread's streaks start over.
fn reset_refusal_spin() {
    if REFUSAL_SPIN_ACTIVE.replace(false) {
        REFUSAL_SPIN.with(|cell| {
            for spin in cell.borrow_mut().iter_mut() {
                spin.streak = 0;
            }
        });
    }
}

/// One thread waiting on a class.
struct WaiterGuard<'a>(&'a AtomicUsize);

impl<'a> WaiterGuard<'a> {
    fn enter(waiters: &'a AtomicUsize) -> Self {
        waiters.fetch_add(1, Ordering::SeqCst);
        Self(waiters)
    }
}

impl Drop for WaiterGuard<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Release);
    }
}

/// Waits out a refusal on `kind` where the thread has been refused on it too
/// often in a row. Called after [`Locked`] and [`state`] are dropped: the
/// title's pager lock must not be held while waiting.
fn backoff_refusal_with_hook(kind: RefusalKind, backoff: Duration, on_enter_wait: impl FnOnce()) {
    if backoff.is_zero() {
        return;
    }
    // The generation is read before the wait, and compared with the one the
    // thread's streak is on: a free since the last refusal starts the streak
    // over rather than being waited past. The waiter then counts itself and
    // looks at the generation again with the wait's lock held, so a free that
    // lands in between ends the wait at once instead of going unheard.
    let epoch = kind.epoch();
    let idx = kind.spin_index();
    let should_wait = REFUSAL_SPIN.with(|cell| {
        let mut spins = cell.borrow_mut();
        let spin = &mut spins[idx];
        if spin.streak == 0 || spin.epoch != epoch {
            spin.epoch = epoch;
            spin.streak = 1;
            false
        } else {
            spin.streak = spin.streak.saturating_add(1);
            spin.streak > REFUSAL_SPIN_THRESHOLD
        }
    });
    REFUSAL_SPIN_ACTIVE.set(true);
    if !should_wait {
        return;
    }
    kind.wait_timeout_with_hook(epoch, backoff, on_enter_wait);
}

fn backoff_refusal_with(kind: RefusalKind, backoff: Duration) {
    backoff_refusal_with_hook(kind, backoff, || {});
}

fn backoff_refusal(kind: RefusalKind) {
    backoff_refusal_with(kind, backoff());
}

/// In place of `xmem_pager_alloc_resource_map(cmds, map)`: every chunk of
/// the map gets its memory (the destination of each written in the map,
/// the map's base the first chunk's), or none does. True if they did.
///
/// A refusal waits the class out where [`backoff`] says so, with the title's
/// pager lock and the allocator's own released: the title's threads ask
/// again at once, and without the wait they run a core flat while the pool or
/// the arena is full.
///
/// # Safety
/// `map` is the title's resource map (`virtual_count` at +0,
/// `physical_count` at +1, the base at +8, the chunks from +16), alive and
/// the caller's for the call.
pub unsafe fn alloc_map(map: *mut u8) -> bool {
    let t = Locked::take();
    // SAFETY: the caller's map, alive for the call; the title's lock is held
    // here and the allocator's is taken inside, and both are dropped before a
    // refusal is waited out.
    let refusal = unsafe { alloc_map_under(&t, map) };
    drop(t);
    match refusal {
        Ok(()) => {
            reset_refusal_spin();
            true
        }
        Err(kind) => {
            backoff_refusal(kind);
            false
        }
    }
}

/// [`alloc_map`] with the title's pager lock held: what the map could not
/// have, if anything, for the wait after the locks are dropped. The
/// allocator's own lock is taken here, after the estimate that needs
/// nothing of it, and released before this returns.
///
/// # Safety
/// As [`alloc_map`].
unsafe fn alloc_map_under(t: &Locked, map: *mut u8) -> Result<(), RefusalKind> {
    // SAFETY: the map's header and chunks, by the contract.
    let (virtuals, physicals) = unsafe { (usize::from(map.read()), usize::from(map.add(1).read())) };
    let count = virtuals + physicals;
    // SAFETY: as above.
    let size = |i: usize| unsafe { chunk(map, i).add(2).read_unaligned() };
    // The title's estimate before any hand-out: blocks by their 64 KiB, the
    // slots of the small chunks (4 KiB each, summed in 32 bits) by the 64
    // KiB pages they would fill together.
    let (mut slots, mut blocks) = (0u32, 0u64);
    let hard = harden();
    for i in 0..count {
        let s = size(i);
        if s.wrapping_add(4095) < 0x10000 {
            let add_slots = (s.wrapping_add(4095) & 0xF000) as u32;
            if hard {
                let Some(next) = slots.checked_add(add_slots) else {
                    breach(format_args!("a resource map's small-page estimate overflows; it is refused"));
                    return Err(RefusalKind::Budget);
                };
                slots = next;
            } else {
                slots = slots.wrapping_add(add_slots);
            }
        } else if hard {
            let Some(next) = round64k_checked(s).and_then(|r| blocks.checked_add(r)) else {
                breach(format_args!("a resource map's block estimate overflows; it is refused"));
                return Err(RefusalKind::Budget);
            };
            blocks = next;
        } else {
            blocks = blocks.wrapping_add(round64k(s));
        }
    }
    let total = if hard {
        let Some(total) = slots
            .checked_add(0xFFFF)
            .and_then(|r| blocks.checked_add(u64::from(r & 0xFFFF_0000)))
        else {
            breach(format_args!("a resource map's total estimate overflows; it is refused"));
            return Err(RefusalKind::Budget);
        };
        total
    } else {
        blocks.wrapping_add(u64::from(slots.wrapping_add(0xFFFF) & 0xFFFF_0000))
    };
    let over = if hard { t.used().checked_add(total).is_none_or(|need| need > t.budget()) } else { t.used().wrapping_add(total) > t.budget() };
    if over {
        t.starve();
        add(REFUSED_BUDGET, 1);
        return Err(RefusalKind::Budget);
    }
    let mut g = state();
    let Some(st) = g.as_mut() else {
        breach(format_args!("a resource map's hand-out before the arena was opened; it is refused"));
        return Err(RefusalKind::Budget);
    };
    let mut done = 0;
    let mut commit_limit_refused = false;
    for i in 0..count {
        let s = size(i);
        let gpu = i >= virtuals;
        let at = if s < BIG {
            st.slots(t, slots_for(s), gpu)
        } else {
            st.block(round64k(s), if gpu { Kind::Gpu } else { Kind::Cpu })
        };
        let at = match at {
            Ok(at) => at,
            Err(why) => {
                commit_limit_refused |= why == Refusal::CommitLimit;
                break;
            }
        };
        // SAFETY: as above.
        unsafe { chunk(map, i).add(1).write_unaligned(at as u64) };
        done += 1;
    }
    if done < count {
        let refusal_kind = RefusalKind::for_failed_chunk(size(done), done >= virtuals);
        // What was handed out goes back, the last first; the title's count
        // keeps only what its small pages did.
        for i in (0..done).rev() {
            let s = size(i);
            // SAFETY: as above.
            let at = unsafe { chunk(map, i).add(1).read_unaligned() } as usize;
            if s < BIG {
                let _ = st.unslot(t, at, slots_for(s), "a refused map's hand-out back");
            } else {
                let kind = if i >= virtuals { Kind::Gpu } else { Kind::Cpu };
                let _ = st.unblock(at, round64k(s), kind, "a refused map's hand-out back");
            }
        }
        add(REFUSED_MAPS, 1);
        // The host is at its commit limit: tell the title its pool is
        // starved so its streaming evicts what it holds and the returned
        // blocks decommit back to the system (the budget path above starves
        // it the same way; this tree has no streaming pause to wait out, so
        // there is no pause to spare). The arena's room alone does not
        // starve it. With the switch off the refusal is `Refusal::Room` and
        // nothing is starved, exactly as before.
        if commit_limit_refused {
            t.starve();
        }
        return Err(refusal_kind);
    }
    for i in 0..count {
        let s = size(i);
        let gpu = i >= virtuals;
        if s >= BIG {
            t.set_used(t.used().saturating_add(round64k(s)));
            add(if gpu { BLOCKS_GPU } else { BLOCKS_CPU }, 1);
        } else {
            add(if gpu { SLOTS_GPU } else { SLOTS_CPU }, 1);
        }
    }
    t.peak();
    // SAFETY: as above; the title's map takes its first chunk's address as
    // its base (whatever +24 holds when the map is empty).
    unsafe { map.add(8).cast::<u64>().write_unaligned(map.add(24).cast::<u64>().read_unaligned()) };
    Ok(())
}

/// The slots of a small chunk of `size` bytes; a chunk of no bytes takes
/// one, so that its address is its own.
fn slots_for(size: u64) -> u32 {
    size.checked_add(4095)
        .map_or(16, |rounded| (rounded >> 12).clamp(1, 16) as u32)
}

/// In place of `xmem_pager_free_resource_map(cmds, map)`: the map's chunks
/// go back, but with a page count at +2 (`small_pages`) the last virtual
/// chunk keeps its first `small_pages` slots (as a small page), and the
/// title's loop then walks one chunk fewer from the first.
///
/// The classes this frees are signalled once the title's pager lock and the
/// allocator's are dropped ([`notify_freed`]).
///
/// # Safety
/// As [`alloc_map`].
pub unsafe fn free_map(map: *mut u8) {
    let t = Locked::take();
    // SAFETY: the map's header, by the contract.
    let (mut virtuals, physicals, kept) =
        unsafe { (usize::from(map.read()), usize::from(map.add(1).read()), map.add(2).cast::<u16>().read_unaligned()) };
    // SAFETY: the map's chunks.
    let field = |i: usize, f: usize| unsafe { chunk(map, i).add(f).read_unaligned() };
    let mut g = state();
    let Some(st) = g.as_mut() else {
        breach(format_args!("a resource map's release before the arena was opened; nothing is given back"));
        return;
    };
    let used_before = t.used();
    let mut freed_slots = FreedSlots::default();
    // The first physical chunk, as the header says.
    let first_physical = virtuals;
    if kept != 0 && virtuals != 0 {
        let i = virtuals - 1;
        let (at, size) = (field(i, 1) as usize, field(i, 2));
        freed_slots.merge(trim(st, &t, at, size, kept));
        virtuals -= 1;
    } else if kept != 0 {
        breach(format_args!("a map with a page count and no virtual chunk; the count is not read"));
    }
    if kept != 0 && physicals != 0 {
        breach(format_args!(
            "a map with a page count and {physicals} physical chunks: the title's release walks its chunks from the \
             first to one before the last, as here"
        ));
    }
    for i in 0..virtuals + physicals {
        let (at, size) = (field(i, 1) as usize, field(i, 2));
        let gpu = i >= first_physical;
        if size < BIG {
            freed_slots.merge(st.unslot(&t, at, slots_for(size), "a map's small chunk"));
            add(if gpu { FREED_SLOTS_GPU } else { FREED_SLOTS_CPU }, 1);
            continue;
        }
        let Some(bytes) = round64k_checked(size) else {
            breach(format_args!("a map's chunk {at:#x}+{size:#x} has an overflowing size; nothing is given back"));
            continue;
        };
        if st.unblock(at, bytes, if gpu { Kind::Gpu } else { Kind::Cpu }, "a map's chunk").is_none() {
            continue;
        }
        t.set_used(t.used().saturating_sub(bytes));
        add(if gpu { FREED_GPU } else { FREED_CPU }, 1);
        if gpu {
            crate::texevents::unmapped(at, bytes as usize);
        }
    }
    // A block or an emptied small page gave the title's count back: every
    // class can move. Only slots of a page that is still handed out: the
    // classes of that run and below wait no longer than their pause anyway.
    let freed_budget = t.used() < used_before;
    drop(g);
    drop(t);
    // Nothing ever waits with the switch off, so nothing is woken either.
    if !backoff().is_zero() {
        notify_freed(freed_budget, freed_slots);
    }
}

/// The trim of the chunk at `at`, `size` bytes, to its first `kept` slots
/// (the title's release of a map with a page count): the 64 KiB pages past
/// the kept slots' go back (and leave the title's count), and the kept
/// slots' last page becomes a small page whose slots past them go back. The
/// longest free run it leaves, for [`notify_freed`].
fn trim(st: &mut State, t: &Locked, at: usize, size: u64, kept: u16) -> FreedSlots {
    add(TRIMS, 1);
    let keep = (u64::from(kept) << 12).wrapping_add(0xFFFF) & 0x1FFF_0000;
    let gone = size
        .checked_add(4095)
        .map(|rounded| rounded & !0xFFFF)
        .and_then(|rounded| rounded.checked_sub(keep));
    if size >= BIG {
        let Some(page) = st.page_of(at).filter(|&p| st.address(p) == at) else {
            breach(format_args!("a trim of {at:#x}+{size:#x}, which is no block; nothing is given back"));
            return FreedSlots::default();
        };
        let Some(b) = st.blocks.get(&page).copied() else {
            breach(format_args!("a trim of {at:#x}+{size:#x}, which is no block; nothing is given back"));
            return FreedSlots::default();
        };
        if b.order != 0 || gone != Some(0) {
            // The title's trim writer trims chunks of at most 64 KiB, which
            // are one page.
            breach(format_args!(
                "a trim of {at:#x}+{size:#x} to {kept} slots, a block of {} pages: not a shape the title makes; the \
                 chunk is kept whole",
                1u32 << b.order
            ));
            return FreedSlots::default();
        }
        if kept & 0xF != 0 {
            let Some(trim_at) = at.checked_add(usize::from(kept) << 12) else {
                breach(format_args!("a trim address overflows; the kept slots are not changed"));
                return FreedSlots::default();
            };
            return st.unslot(t, trim_at, 16 - u32::from(kept & 0xF), "a trim");
        }
        return FreedSlots::default();
    }
    // A chunk of slots: the slots past the kept ones go back. Under 61441
    // bytes the title's own arithmetic would also give back a range of
    // pages that is not there (its 64 KiB rounding of the size is 0 and of
    // the kept slots is not).
    if gone != Some(0) {
        breach(format_args!(
            "a trim of the small chunk {at:#x}+{size:#x} to {kept} slots, which the title's release would mishandle; \
             its slots past those go back"
        ));
    }
    let n = slots_for(size);
    if u32::from(kept) < n {
        let Some(trim_at) = at.checked_add(usize::from(kept) << 12) else {
            breach(format_args!("a small-trim address overflows; its kept slots are not changed"));
            return FreedSlots::default();
        };
        return st.unslot(t, trim_at, n - u32::from(kept), "a trim of a small chunk");
    }
    FreedSlots::default()
}

/// Something the allocator was asked that does not match what it holds:
/// said loudly (the first [`SAID`] of them), counted for the report.
fn breach(what: std::fmt::Arguments) {
    const SAID: u64 = 64;
    let n = BREACHES.fetch_add(1, Relaxed);
    if n < SAID {
        tracing::error!("streamed memory: {what} (an invariant of the allocator broken; {} so far)", n + 1);
    } else if n == SAID {
        tracing::error!("streamed memory: further broken invariants are counted in the report only");
    }
}

// Per-frame counts.
const BLOCKS_CPU: usize = 0;
const BLOCKS_GPU: usize = 1;
const SLOTS_CPU: usize = 2;
const SLOTS_GPU: usize = 3;
const FREED_CPU: usize = 5;
const FREED_GPU: usize = 6;
const FREED_SLOTS_CPU: usize = 7;
const FREED_SLOTS_GPU: usize = 8;
const SMALL_PAGES: usize = 10;
const SMALL_EMPTIED: usize = 11;
const MADE_SMALL: usize = 12;
const TRIMS: usize = 13;
const REFUSED_BUDGET: usize = 14;
const REFUSED_MAPS: usize = 15;
const REFUSED_ROOM: usize = 16;
const RESTED: usize = 21;
const COMMITS: usize = 22;
const DECOMMITS: usize = 23;
/// Nanoseconds in the system's commits and decommits.
const SYSTEM_NS: usize = 24;
/// Asks whether a storage read writes a block ([`State::written`]), and
/// the nanoseconds in them.
const IN_FLIGHT_ASKS: usize = 25;
const IN_FLIGHT_NS: usize = 26;
/// Hand-outs refused at the host's commit limit ([`Refusal::CommitLimit`]).
const REFUSED_COMMIT: usize = 27;
const COUNTS: usize = 28;

static FRAME: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];
/// Slots held back from reuse for pending storage writes since the last line.
static RESTED_SLOTS: AtomicU64 = AtomicU64::new(0);
static BREACHES: AtomicU64 = AtomicU64::new(0);
/// Bytes of the arena committed now.
static COMMITTED: AtomicU64 = AtomicU64::new(0);

/// Hand-outs refused since the start, for any reason, counted as they are
/// refused and never reset: the streaming pressure takes differences
/// (`crate::cardmem` `pressure_tick`).
static REFUSED_TOTAL: AtomicU64 = AtomicU64::new(0);

/// The pressure sample from the given readiness state and refusal total:
/// `None` until the arena is open and the title's counters are installed.
fn pressure_sample_when(arena_len: usize, installed: bool, refused_total: u64) -> Option<u64> {
    (arena_len != 0 && installed).then_some(refused_total)
}

/// Hand-outs refused since the start, or `None` until the pager serves the
/// title (arena reserved and the title's counters installed).
pub(crate) fn pressure_sample() -> Option<u64> {
    pressure_sample_when(
        ARENA[1].load(Ordering::Acquire),
        TITLE.get().is_some(),
        REFUSED_TOTAL.load(Relaxed),
    )
}

fn add(i: usize, n: u64) {
    FRAME[i].fetch_add(n, Relaxed);
    if matches!(i, REFUSED_BUDGET | REFUSED_MAPS | REFUSED_ROOM | REFUSED_COMMIT) {
        REFUSED_TOTAL.fetch_add(n, Relaxed);
    }
}

/// Refusals for the budget in one line's period from which a budget asked for
/// at launch is said to keep the pool full; a start-up blip is a few
/// (larpcity 1bbec0a, #4320: 7 to 28 million a minute).
const STARVED_REFUSALS: f64 = 10_000.0;

/// Whether [`budget_starved`] has said its line.
static STARVED_SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether `refused` hand-outs in one period show a budget asked for at
/// launch (`from` is [`BUDGET_ASKED`]; an automatic or the title's own
/// budget never warns) keeping the pool full.
fn starved_by_asked(from: u8, refused: f64) -> bool {
    from == BUDGET_ASKED && refused >= STARVED_REFUSALS
}

/// Says once, as a warning, that the budget asked for at launch
/// (`--stream-budget`) refuses the title's streamed loads by the thousands: the
/// title asks for them again, so models and textures stay low-detail or
/// missing. `LARP_BUDGET_WARN=0` keeps it quiet.
fn budget_starved(refused: f64) {
    let asked = APPLIED.load(Relaxed);
    if !starved_by_asked(BUDGET_FROM.load(Relaxed), refused) || STARVED_SAID.load(Relaxed) {
        return;
    }
    if std::env::var("LARP_BUDGET_WARN").is_ok_and(|v| v.trim() == "0") {
        return;
    }
    STARVED_SAID.store(true, Relaxed);
    tracing::warn!("{}", starved_line(asked, refused));
}

/// The line [`budget_starved`] says once: the budget `asked` (bytes) and the
/// loads it refused in the report (`refused`).
fn starved_line(asked: u64, refused: f64) -> String {
    format!(
        concat!(
            "streamed memory: the budget of {} MB asked for at launch refused {:.0} streamed loads in the last ",
            "report; the title asks for them again, so models and textures stay lower-detail or missing. ",
            "If the card has the memory, raise the budget (--stream-budget) or leave it at default ",
            "(LARP_BUDGET_WARN=0 hides this)"
        ),
        asked >> 20,
        refused
    )
}

/// The allocator's frame line, in every build, beside the line of changes
/// of title memory's mapping (`crate::host`).
pub(crate) fn line(frames: f64) {
    if ARENA[1].load(Relaxed) == 0 {
        return;
    }
    let c: [f64; COUNTS] = std::array::from_fn(|i| FRAME[i].swap(0, Relaxed) as f64 / frames);
    let rested_slots = RESTED_SLOTS.swap(0, Relaxed);
    if rested_slots != 0 {
        tracing::info!(slots = rested_slots, "streamed memory: held shared slots for pending storage writes");
    }
    // A budget asked for at launch that refuses the title's loads by the
    // thousands is a warning, in every build; the line below is debug.
    budget_starved(c[REFUSED_BUDGET] * frames);
    // The registry walk and allocator lock below are only for the debug
    // line. Do not stop a title present or streaming worker for a hidden line.
    if !tracing::enabled!(tracing::Level::DEBUG) { return; }
    let (counted, resting) = state().as_ref().map_or((0, 0), |s| (s.counted, s.resting.len()));
    let t = title();
    // SAFETY: the title's counters, eight bytes each in its image; read
    // without its lock, for the log.
    let (used, budget) =
        unsafe { ((t.used as *const u64).read_volatile(), (t.budget as *const u64).read_volatile()) };
    let mb = |b: u64| b as f64 / (1 << 20) as f64;
    let (textures, texture_bytes, texture_pages) =
        crate::texevents::placed_in(ARENA[0].load(Relaxed) as u64, ARENA[1].load(Relaxed) as u64);
    tracing::debug!(
        "streamed memory per frame (the layer's allocator): handed out {:.1} CPU blocks, {:.1} GPU blocks, {:.1} CPU \
         slot runs, {:.1} GPU slot runs ({:.1} new small pages); given back {:.1} CPU blocks, {:.1} GPU blocks, \
         {:.1} CPU slot runs, {:.1} GPU slot runs ({:.1} small pages emptied, {:.2} trims, {:.2} blocks made small \
         pages); refused {:.2} for the budget, {:.2} maps undone, {:.2} for room in the arena, {:.2} at the host's \
         commit limit; blocks given back \
         under a read {:.2} (resting now {}); now in use {:.1} MB by its count, {:.1} MB by the title's \
         (g_mem_stream_pool_used, budget {:.1} MB), arena committed {:.1} MB ({:.1} commits and {:.1} decommits a \
         frame, {:.3} ms in them); {:.1} asks whether a storage read writes a block, {:.3} ms in them; \
         textures placed in it now {} of \
         {:.1} MB, {:.1} MB of that on pages that hold nothing else; loaded textures' pages given up to the system \
         since the start {:.1} MB; broken invariants since the start {}",
        c[BLOCKS_CPU],
        c[BLOCKS_GPU],
        c[SLOTS_CPU],
        c[SLOTS_GPU],
        c[SMALL_PAGES],
        c[FREED_CPU],
        c[FREED_GPU],
        c[FREED_SLOTS_CPU],
        c[FREED_SLOTS_GPU],
        c[SMALL_EMPTIED],
        c[TRIMS],
        c[MADE_SMALL],
        c[REFUSED_BUDGET],
        c[REFUSED_MAPS],
        c[REFUSED_ROOM],
        c[REFUSED_COMMIT],
        c[RESTED],
        resting,
        mb(counted),
        mb(used),
        mb(budget),
        mb(COMMITTED.load(Relaxed)),
        c[COMMITS],
        c[DECOMMITS],
        c[SYSTEM_NS] / 1e6,
        c[IN_FLIGHT_ASKS],
        c[IN_FLIGHT_NS] / 1e6,
        textures,
        mb(texture_bytes),
        mb(texture_pages),
        mb(crate::mips::given_up_bytes()),
        BREACHES.load(Relaxed),
    );
}

#[cfg(test)]
mod pressure_sample_tests {
    use super::{pressure_sample, pressure_sample_when};

    #[test]
    fn the_pressure_sample_is_none_until_the_pager_is_ready_and_then_monotonic() {
        assert_eq!(pressure_sample_when(0, false, 0), None);
        assert_eq!(pressure_sample_when(0, true, 9), None);
        assert_eq!(pressure_sample_when(64 << 10, false, 9), None);
        assert_eq!(pressure_sample_when(64 << 10, true, 0), Some(0));
        assert_eq!(pressure_sample_when(64 << 10, true, 42), Some(42));
        assert_eq!(pressure_sample_when(usize::MAX, true, u64::MAX), Some(u64::MAX));
        // Before any arena is opened the live sample is absent.
        assert_eq!(pressure_sample(), None);
    }
}

#[cfg(test)]
mod resting_slot_tests {
    use super::{PAGE, SLOT, State, Small, longest_free};

    #[test]
    fn resting_slots_are_indexed_out_then_return_once_written() {
        let mut st = State::new(0, 4);
        // Page 2: slot 0 live, slot 15 resting; the free run is 15 slots, not 16.
        let s = Small { gpu: false, used: 1, resting: 1 << 15 };
        st.set_small(2, s);
        assert_eq!(longest_free(s.occupied()).1, 14);
        assert_eq!(st.runs[0][14].first().copied(), Some(2), "slots 1..14 are the longest free run");
        assert!(st.runs[0][15].is_empty(), "a resting slot is not free yet");
        // A pending write on slot 15 keeps it resting after settling.
        let slot15 = 2 * PAGE as usize + 15 * SLOT as usize;
        st.resting_small.push(2);
        st.settle_slots_with(false, |at, len| at < slot15 + SLOT as usize && slot15 < at + len);
        let after = st.small[&2];
        assert_eq!((after.used, after.resting), (1, 1 << 15));
        assert_eq!(st.resting_small, vec![2]);
        assert_eq!(st.runs[0][14].first().copied(), Some(2));
        // Once no write is in flight all resting slots return to the free runs.
        st.settle_slots_with(false, |_, _| false);
        let done = st.small[&2];
        assert_eq!((done.used, done.resting), (1, 0));
        assert!(st.resting_small.is_empty());
        assert_eq!(st.runs[0][15].first().copied(), Some(2));
    }

    #[test]
    fn written_slots_splits_only_the_part_still_written() {
        let st = State::new(0, 4);
        // Page 1 covers [PAGE, PAGE + 16 * SLOT); mask covers slots 2..6.
        let mask = 0b0011_1100u16;
        let base = PAGE as usize;
        let slot = SLOT as usize;
        // The storage queue says some write overlaps the range: check slots.
        assert_eq!(st.written_slots_with(1, mask, |_, _| true), mask);
        // Only slots 2 and 5 are written: those two bits remain resting.
        let written = [base + 2 * slot, base + 5 * slot];
        let overlaps = |at: usize, len: usize| written.iter().any(|&w| at < w + slot && w < at + len);
        assert_eq!(st.written_slots_with(1, mask, overlaps), (1 << 2) | (1 << 5));
        // Nothing written: no slot rests (whole-range peek false).
        assert_eq!(st.written_slots_with(1, mask, |_, _| false), 0);
        // A single-slot range short-circuits to the mask when written.
        assert_eq!(st.written_slots_with(1, 1 << 7, |_, _| true), 1 << 7);
    }
}

#[cfg(test)]
mod settle_resting_tests {
    use super::settle_resting;

    #[test]
    fn settling_resting_entries_reuses_capacity_while_reads_remain_in_flight() {
        let mut resting = Vec::with_capacity(8);
        resting.extend([(1u32, 0usize, 1u32), (2, 0, 1), (3, 0, 1), (4, 0, 1)]);
        let capacity = resting.capacity();
        let mut released = [0u32; 2];
        let mut released_count = 0;

        settle_resting(
            &mut resting,
            |page, _| page % 2 == 0,
            |page, _, _| {
                released[released_count] = page;
                released_count += 1;
            },
        );

        released.sort_unstable();
        assert_eq!(released, [1, 3]);
        assert_eq!(resting.len(), 2);
        assert!(resting.iter().all(|(page, _, _)| page % 2 == 0));
        assert_eq!(resting.capacity(), capacity);

        for _ in 0..32 {
            settle_resting(
                &mut resting,
                |_, _| true,
                |_, _, _| panic!("in-flight entries must remain"),
            );
            assert_eq!(resting.capacity(), capacity);
        }
    }
}

#[cfg(test)]
mod kept_tests {
    use super::State;

    /// The kept pages are a group: a hand-out of pages some of which were
    /// kept takes those, and the count of kept pages follows the bits.
    #[test]
    fn kept_pages_are_found_and_taken_by_their_bits() {
        let mut st = State::new(0, 128);
        // Pages 5 and 6 kept.
        st.kept_bits[0] = 0b0110_0000;
        st.kept = 2;
        assert!(st.all_kept(5, 2));
        assert!(!st.all_kept(4, 2));
        assert!(!st.all_kept(5, 3));
        // A hand-out of pages 4 and 5 takes only the one that was kept.
        assert_eq!(st.unkeep(4, 2), 1);
        assert_eq!(st.kept, 1);
        assert!(!st.all_kept(5, 2));
        // Page 6 is still kept; page 5 went with the hand-out above.
        assert_eq!(st.unkeep(5, 1), 0);
        assert_eq!(st.unkeep(6, 1), 1);
        assert_eq!(st.kept, 0);
        assert_eq!(st.unkeep(6, 1), 0);
        // A page past the arena's bits is not kept, and panics nothing.
        st.kept = 1;
        assert!(!st.all_kept(200, 1));
        assert_eq!(st.unkeep(200, 1), 0);
        assert_eq!(st.kept, 1);
    }
}

#[cfg(test)]
mod starved_tests {
    use super::{BUDGET_ASKED, BUDGET_AUTO, BUDGET_TITLES, starved_by_asked, starved_line};

    #[test]
    fn only_a_budget_asked_for_and_thousands_refused_warn() {
        // #4320's report: 28,034,417 refusals a minute under 2600 MB asked for.
        assert!(starved_by_asked(BUDGET_ASKED, 28_034_417.0));
        // A budget the user did not ask for never warns.
        assert!(!starved_by_asked(BUDGET_AUTO, 28_034_417.0));
        assert!(!starved_by_asked(BUDGET_TITLES, 28_034_417.0));
        // A start-up blip, and the boundary.
        assert!(!starved_by_asked(BUDGET_ASKED, 9_999.0));
        assert!(starved_by_asked(BUDGET_ASKED, 10_000.0));

        let line = starved_line(2600 << 20, 28_034_417.0);
        assert!(line.contains("2600 MB"), "{line}");
        assert!(line.contains("28034417 streamed loads"), "{line}");
        assert!(line.contains("--stream-budget"), "{line}");
        assert!(line.contains("LARP_BUDGET_WARN=0"), "{line}");
    }
}

#[cfg(test)]
mod auto_budget_tests {
    use super::{AUTO_FLOOR, auto_stream_budget_for_adapter, lower_pool_budget, parse_stream_8gb_headroom};

    const MIB: u64 = 1 << 20;

    fn sample(system: u64, budget: u64) -> Option<crate::cardmem::Figures> {
        Some(crate::cardmem::Figures { budget, system, used: 0 })
    }

    fn discrete(dedicated_mib: u64, budget_mib: u64, headroom: bool) -> u64 {
        auto_stream_budget_for_adapter(sample(9 << 30, budget_mib * MIB), dedicated_mib * MIB, Some(false), headroom)
    }

    #[test]
    fn headroom_switch_is_on_unless_zero_or_off() {
        assert!(parse_stream_8gb_headroom(None));
        assert!(parse_stream_8gb_headroom(Some("1")));
        assert!(!parse_stream_8gb_headroom(Some("0")));
        assert!(!parse_stream_8gb_headroom(Some("off")));
        assert!(!parse_stream_8gb_headroom(Some(" OFF ")));
    }

    /// The budget table (larpcity/larp PR #6865, aptenstudio): a discrete
    /// card under the 10 GiB gate gets the room (the lesser of the
    /// process budget and the dedicated memory) less 4 GiB with the
    /// headroom on, a third of the room with it off, never below the
    /// floor; at or over the gate the title's own budget stays.
    #[test]
    fn discrete_budget_table_6_7_8_10_16_gb() {
        // 6 GB: the room less the rest is about 1.1 GB, so the floor holds either way.
        assert_eq!(discrete(6_144, 5_226, true), AUTO_FLOOR);
        assert_eq!(discrete(6_144, 5_226, false), AUTO_FLOOR);
        // 7 GB.
        assert_eq!(discrete(7_168, 6_500, true), 2_404 << 20);
        assert_eq!(discrete(7_168, 6_500, false), AUTO_FLOOR);
        // 8 GB: a third of 7,188 is 2,396, under the floor; the headroom clears it.
        assert_eq!(discrete(7_956, 7_188, true), 3_092 << 20);
        assert_eq!(discrete(7_956, 7_188, false), AUTO_FLOOR);
        // The room is capped by the dedicated memory as well as the budget.
        assert_eq!(discrete(7_956, 9_000, true), (7_956 - 4_096) << 20);
        // Exactly the floor at 6,496 MiB of room.
        assert_eq!(discrete(7_956, 6_496, true), AUTO_FLOOR);
        // 10 GB and 16 GB: over the gate, nothing automatic.
        assert_eq!(discrete(10_240, 9_100, true), 0);
        assert_eq!(discrete(10_240, 9_100, false), 0);
        assert_eq!(discrete(16_384, 15_000, true), 0);
        assert_eq!(AUTO_FLOOR & 0xFFFF, 0);
    }

    #[test]
    fn discrete_budget_aligns_and_handles_missing_figures() {
        let raw = |dedicated_bytes: u64, budget_bytes: u64| {
            auto_stream_budget_for_adapter(sample(9 << 30, budget_bytes), dedicated_bytes, Some(false), true)
        };
        // Unaligned OS budgets round down to whole 64 KiB pages.
        assert_eq!(raw(7_956 * MIB, 7_188 * MIB + 0x1234), 3_092 << 20);
        assert_eq!(raw(7_956 * MIB, 7_188 * MIB + 0x1_0000), (3_092 << 20) + 0x1_0000);
        assert_eq!(auto_stream_budget_for_adapter(None, 8 << 30, Some(false), true), 0);
        assert_eq!(auto_stream_budget_for_adapter(sample(9 << 30, 8 << 30), 8 << 30, None, true), 0);
        assert_eq!(discrete(0, 8_192, true), 0);
        // A discrete share that rounds to zero stays zero (the old policy):
        // a room under three 64 KiB pages thirds to nothing.
        assert_eq!(raw(100_000, 100_000), 0);
    }

    #[test]
    fn discrete_headroom_never_falls_below_a_third_or_the_floor() {
        let mut previous = 0;
        for room_mib in (64..10_240).step_by(64) {
            let room = room_mib * MIB;
            let least = ((room / 3) & !0xFFFF).max(AUTO_FLOOR);
            let asked = discrete(room_mib, room_mib, true);
            assert!(asked >= least, "room {room_mib} MiB: {asked} below {least}");
            assert_eq!(asked & 0xFFFF, 0, "room {room_mib} MiB: not whole 64 KiB pages");
            assert!(asked >= previous, "room {room_mib} MiB: {asked} below {previous}");
            previous = asked;
        }
    }

    #[test]
    fn uma_budget_is_a_third_either_way() {
        let uma = |system: u64, budget: u64, headroom: bool| {
            auto_stream_budget_for_adapter(sample(system, budget), 128 << 20, Some(true), headroom)
        };
        assert_eq!(uma(9 << 30, 9 << 30, true), 3 << 30);
        assert_eq!(uma(9 << 30, 9 << 30, false), 3 << 30);
        assert_eq!(uma(6 << 30, 6 << 30, true), AUTO_FLOOR);
        // The gate is the uncapped system budget on UMA.
        assert_eq!(uma(10 << 30, 6 << 30, true), 0);
        // A reported zero process budget on UMA means exhaustion: the floor.
        assert_eq!(uma(9 << 30, 0, true), AUTO_FLOOR);
    }

    #[test]
    fn only_a_lower_nonzero_budget_takes_the_title_pools_place() {
        let share = discrete(7_956, 7_188, true);
        // Just under the gate the share can exceed a title's pool: then
        // the title's stays (logged at info when automatic), while a
        // larger pool still lowers to it.
        let big = discrete(10_200, 9_100, true);
        assert_eq!(big, (9_100 - 4_096) * MIB);
        assert_eq!(lower_pool_budget(4_000 * MIB, big), None);
        assert_eq!(lower_pool_budget(6_000 * MIB, big), Some(big));
        assert_eq!(lower_pool_budget(share, share), None);
        assert_eq!(lower_pool_budget(6_000 * MIB, share), Some(share));
        assert_eq!(lower_pool_budget(6_000 * MIB, 0), None);
        assert_eq!(lower_pool_budget(0, share), None);
    }
}
#[cfg(test)]
mod backoff_tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use super::{
        BUDGET_FREE, CPU_SLOT_FREE, GPU_SLOT_FREE, FreedSlots, FreeSignal, MAX_REUSABLE_SLOTS, REFUSAL_SPIN_THRESHOLD,
        RefusalKind, backoff_refusal_with, backoff_refusal_with_hook, epoch_of, notify_freed, notify_range,
        reset_refusal_spin,
    };

    /// The tests below park threads on the same classes.
    static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

    impl RefusalKind {
        fn waiters(self) -> &'static AtomicUsize {
            match self {
                Self::Budget => &BUDGET_FREE.waiters[0],
                Self::CpuSlots(n) => &CPU_SLOT_FREE.waiters[Self::slot_index(n)],
                Self::GpuSlots(n) => &GPU_SLOT_FREE.waiters[Self::slot_index(n)],
            }
        }

        fn wait_lock(self) -> &'static std::sync::Mutex<u64> {
            match self {
                Self::Budget => &BUDGET_FREE.wait.0,
                Self::CpuSlots(_) => &CPU_SLOT_FREE.wait.0,
                Self::GpuSlots(_) => &GPU_SLOT_FREE.wait.0,
            }
        }
    }

    /// A thread parked in [`RefusalKind::wait_timeout_with_hook`], let go by
    /// its drop if the test did not wake it.
    struct ParkedWaiter {
        kind: RefusalKind,
        handle: Option<std::thread::JoinHandle<Duration>>,
    }

    impl ParkedWaiter {
        fn join(mut self) -> Duration {
            self.handle.take().expect("waiter already joined").join().expect("waiter thread should join")
        }
    }

    impl Drop for ParkedWaiter {
        fn drop(&mut self) {
            if let Some(handle) = self.handle.take() {
                match self.kind {
                    RefusalKind::Budget => BUDGET_FREE.notify_up_to(1),
                    RefusalKind::CpuSlots(_) => CPU_SLOT_FREE.notify_up_to(MAX_REUSABLE_SLOTS),
                    RefusalKind::GpuSlots(_) => GPU_SLOT_FREE.notify_up_to(MAX_REUSABLE_SLOTS),
                }
                let _ = handle.join();
            }
        }
    }

    const WAIT_READY_TIMEOUT: Duration = Duration::from_secs(5);

    /// A thread refused on `kind` until it waits, with the wait's lock held by
    /// the test when this returns: the waiter is counted and parked.
    fn spawn_parked_waiter(kind: RefusalKind, backoff: Duration) -> ParkedWaiter {
        let waiters_before = kind.waiters().load(Ordering::SeqCst);
        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel(1);
        let handle = std::thread::spawn(move || {
            reset_refusal_spin();
            for _ in 0..REFUSAL_SPIN_THRESHOLD {
                backoff_refusal_with(kind, backoff);
            }
            let wait_start = std::time::Instant::now();
            backoff_refusal_with_hook(kind, backoff, move || {
                let _ = ready_tx.send(());
            });
            wait_start.elapsed()
        });
        let waiter = ParkedWaiter { kind, handle: Some(handle) };
        ready_rx
            .recv_timeout(WAIT_READY_TIMEOUT)
            .expect("the waiter should be parked at the condition variable before the timeout");
        let _guard = kind.wait_lock().lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(
            kind.waiters().load(Ordering::SeqCst),
            waiters_before + 1,
            "the waiter left the condition variable before the test thread took its lock"
        );
        waiter
    }

    fn assert_all_waiters_zero() {
        assert_eq!(BUDGET_FREE.waiters[0].load(Ordering::SeqCst), 0);
        assert!(CPU_SLOT_FREE.waiters.iter().all(|w| w.load(Ordering::SeqCst) == 0));
        assert!(GPU_SLOT_FREE.waiters.iter().all(|w| w.load(Ordering::SeqCst) == 0));
    }

    /// A short burst of refusals never sleeps; the one past the threshold
    /// parks for the pause; and a free starts the burst over.
    #[test]
    fn a_burst_is_waited_out_only_past_the_threshold() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        reset_refusal_spin();

        let started = std::time::Instant::now();
        for _ in 0..REFUSAL_SPIN_THRESHOLD {
            backoff_refusal_with(RefusalKind::Budget, Duration::from_millis(200));
        }
        assert!(started.elapsed() < Duration::from_millis(50), "a short burst must not sleep");

        reset_refusal_spin();
        let started = std::time::Instant::now();
        for _ in 0..REFUSAL_SPIN_THRESHOLD {
            backoff_refusal_with(RefusalKind::Budget, Duration::from_millis(200));
        }
        assert!(started.elapsed() < Duration::from_millis(50), "reset_refusal_spin must restore the burst");

        notify_freed(true, FreedSlots::default());
        let started = std::time::Instant::now();
        for _ in 0..REFUSAL_SPIN_THRESHOLD {
            backoff_refusal_with(RefusalKind::Budget, Duration::from_millis(200));
        }
        assert!(started.elapsed() < Duration::from_millis(50), "a free must restore the budget's burst");

        let started = std::time::Instant::now();
        backoff_refusal_with(RefusalKind::Budget, Duration::from_millis(60));
        let waited = started.elapsed();
        assert!(
            waited >= Duration::from_millis(35),
            "the past-threshold refusal must park for the pause (waited {waited:?})"
        );
        assert_all_waiters_zero();
    }

    /// A parked thread is woken by the free, not by its pause running out.
    #[test]
    fn a_free_wakes_a_parked_thread_at_once() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        assert_all_waiters_zero();

        let waiter = spawn_parked_waiter(RefusalKind::Budget, Duration::from_secs(5));
        notify_freed(true, FreedSlots::default());

        let waited = waiter.join();
        assert!(waited < Duration::from_secs(1), "a free should wake a parked thread at once (waited {waited:?})");
        assert_all_waiters_zero();
    }

    /// Pure form of both modes (VODKA PR 2858): whatever the counters a
    /// release moves, class idx's epoch advances by one exactly when the
    /// release covered it.
    #[test]
    fn pager_epoch_counts_each_release_once_for_eligible_sizes() {
        for on in [true, false] {
            let mut counters = [0u64; MAX_REUSABLE_SLOTS];
            let mut expected = [0u64; MAX_REUSABLE_SLOTS];
            for n in (0..=MAX_REUSABLE_SLOTS + 1).chain((0..=MAX_REUSABLE_SLOTS).rev()) {
                for g in notify_range(n.min(MAX_REUSABLE_SLOTS), MAX_REUSABLE_SLOTS, on) {
                    counters[g] += 1;
                }
                for (idx, value) in expected.iter_mut().enumerate() {
                    *value += u64::from(idx < n);
                    assert_eq!(
                        epoch_of(idx, MAX_REUSABLE_SLOTS, counters[MAX_REUSABLE_SLOTS - 1], counters[idx], on),
                        *value,
                        "on={on} idx={idx} n={n}"
                    );
                }
            }
        }
    }

    #[test]
    fn partial_and_full_releases_advance_exactly_the_eligible_sizes() {
        let signal = FreeSignal::<MAX_REUSABLE_SLOTS>::new();
        let mut expected = [0u64; MAX_REUSABLE_SLOTS];
        for n in (0..=MAX_REUSABLE_SLOTS + 1).chain((0..=MAX_REUSABLE_SLOTS).rev()) {
            signal.notify_up_to_on(n, true);
            for (idx, value) in expected.iter_mut().enumerate() {
                *value += u64::from(idx < n);
                assert_eq!(signal.load_epoch_on(idx, Ordering::Acquire, true), *value);
            }
        }
        // Switch off: each class's own counter, exactly as before.
        let signal = FreeSignal::<MAX_REUSABLE_SLOTS>::new();
        let mut expected = [0u64; MAX_REUSABLE_SLOTS];
        for n in (0..=MAX_REUSABLE_SLOTS + 1).chain((0..=MAX_REUSABLE_SLOTS).rev()) {
            signal.notify_up_to_on(n, false);
            for (idx, value) in expected.iter_mut().enumerate() {
                *value += u64::from(idx < n);
                assert_eq!(signal.load_epoch_on(idx, Ordering::Acquire, false), *value);
            }
        }
    }

    #[test]
    fn concurrent_partial_and_full_releases_keep_their_counts() {
        let signal = FreeSignal::<MAX_REUSABLE_SLOTS>::new();
        std::thread::scope(|scope| {
            for size in [1, 7, 14, 15, 15] {
                let s = &signal;
                scope.spawn(move || {
                    for _ in 0..4096 {
                        s.notify_up_to_on(size, true);
                    }
                });
            }
        });
        for idx in 0..MAX_REUSABLE_SLOTS {
            let count = [1, 7, 14, 15, 15].iter().filter(|&&size| size > idx).count();
            assert_eq!(signal.load_epoch_on(idx, Ordering::Acquire, true), 4096 * count as u64);
        }
    }

    #[test]
    fn budget_release_wakes_small_and_large_slot_waiters() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let kinds = [
            RefusalKind::CpuSlots(1),
            RefusalKind::CpuSlots(15),
            RefusalKind::GpuSlots(7),
            RefusalKind::GpuSlots(15),
        ];
        let waiters = kinds.map(|kind| spawn_parked_waiter(kind, Duration::from_secs(5)));
        notify_freed(true, FreedSlots::default());
        for waiter in waiters {
            assert!(waiter.join() < Duration::from_secs(2));
        }
        assert_all_waiters_zero();
    }

    #[test]
    fn rounding_and_orders_do_not_wrap() {
        use crate::pager::{MAX_ORDER, PAGE, arena_pages, order_for, round64k, round64k_checked};
        assert_eq!(round64k_checked(1), Some(0x10000));
        assert_eq!(round64k_checked(u64::MAX), None);
        assert_eq!(round64k(u64::MAX), !0xFFFF);
        assert_eq!(order_for(1), 0);
        assert_eq!(order_for(u64::MAX), MAX_ORDER + 1);
        assert_eq!(arena_pages(0), None);
        assert_eq!(arena_pages(PAGE), Some(1));
        assert_eq!(arena_pages(usize::MAX), None);
    }
}

#[cfg(test)]
mod commit_limit_tests {
    use super::{Refusal, commit_refused};

    #[test]
    fn only_a_commit_limit_refusal_is_told_apart_from_room() {
        // ERROR_COMMITMENT_LIMIT is 1455 (winerror.h); 487
        // (ERROR_INVALID_ADDRESS) is a decoy.
        let other = std::io::Error::from_raw_os_error(487);
        assert_eq!(commit_refused(0x1000, 0x1000, &other), Refusal::Room);
        let limit = std::io::Error::from_raw_os_error(1455);
        assert_eq!(commit_refused(0x2000, 0x1000, &limit), Refusal::CommitLimit);
    }
}

#[cfg(test)]
mod category_budget_tests {
    use super::{CATEGORIES, category_budgets};

    #[test]
    fn small_category_budgets_keep_the_titles_and_large_ones_scale() {
        const MB: u64 = 1 << 20;
        // The title's ten budgets on Series S, and a pool lowered from its
        // 3977 MB to 2000 MB.
        let title = [1029, 96, 100, 80, 100, 16, 8, 16, 1, 0].map(|c| c * MB);
        let (own, asked) = (3977 * MB, 2000 * MB);
        let got = category_budgets(title, asked, own);
        assert_eq!(got[5..], title[5..], "a small category keeps the title's");
        for (c, got) in title[..5].iter().zip(&got[..5]) {
            let exact = c * (asked / MB) / (own / MB);
            assert!(*got <= exact && exact - got < 64 * 1024, "{c}: {got} is not {exact} to 64 KiB");
            assert_eq!(got & 0xFFFF, 0, "a multiple of 64 KiB");
        }
        // Series X's small ones (64, 8, 64 and 1 MiB) are kept too.
        let x = [1029, 96, 100, 80, 100, 64, 8, 64, 1, 0].map(|c| c * MB);
        let got_x = category_budgets(x, asked, own);
        assert_eq!(got_x[5..], x[5..]);
        assert_eq!(got_x[..5], got[..5], "the large ones as on Series S");
        // A pool at the title's (no lowering asked) changes nothing.
        assert_eq!(category_budgets(title, own, own), title.map(|c| c & !0xFFFF));
    }

    #[test]
    fn category_budgets_stay_within_the_lowered_pool() {
        const MB: u64 = 1 << 20;
        let title = [1029, 96, 100, 80, 100, 64, 8, 64, 1, 0].map(|c| c * MB);
        let sum = |b: [u64; CATEGORIES]| b.iter().sum::<u64>();
        for own in [3977 * MB, sum(title)] {
            for asked in (138 * MB..own).step_by(37 * MB as usize) {
                let got = category_budgets(title, asked, own);
                assert!(sum(got) <= asked, "{own} to {asked}: {} past the pool", sum(got));
                assert_eq!(got[5..], title[5..], "{own} to {asked}: the small ones kept");
                for (c, got) in title[..5].iter().zip(&got[..5]) {
                    let ratio = (u128::from(*c) * u128::from(asked) / u128::from(own)) as u64;
                    let ratio = ratio & !0xFFFF;
                    assert!(*got <= ratio, "{own} to {asked}: {got} above the ratio's {ratio}");
                }
            }
        }
        // The title's pool, and a pool too small for the kept small ones
        // alone: all ten are lowered in the ratio.
        let got = category_budgets(title, 2000 * MB, 3977 * MB);
        assert_eq!(got[5..], title[5..]);
        let tiny = category_budgets(title, 100 * MB, 3977 * MB);
        for (c, got) in title.iter().zip(&tiny) {
            let ratio = ((u128::from(*c) * 100 * MB as u128 / (3977 * MB as u128)) as u64) & !0xFFFF;
            assert_eq!(*got, ratio, "tiny pool lowers all ten");
        }
        assert_eq!(category_budgets(title, 0, 0), title, "zero pool leaves the title's");
    }
}
