//! The card's memory as one budget for the whole layer: what the system
//! allows, what the layer aims to stay under, and what each pool may be
//! asked to give up for it.
//!
//! The system accounts a budget of the card's own memory to the process and
//! does not refuse what goes past it: it moves the excess to the PC's
//! memory, the card then reads it from there, and frames take seconds until
//! the device is removed (two release runs on a card with a budget of
//! 7.1 GB, as a Series S: 11.8 and 13.6 GB in use at the removal). Nothing
//! of the title's sizes itself by the host's card (its budgets are constants
//! by console), so the bound is the layer's to keep. `crate::hostmem` is
//! the account of what each pool holds; this module is what is done with it.
//!
//! **The figures.** The system's budget and use ([`figures`]) are asked once
//! a frame and held: every reader in a frame goes by the same figures, and
//! a copy made on a title thread costs no call into the system. The launch
//! may name a lower budget (`larp run --card-budget`, [`ask`]): for a
//! card other programs share, and for a run on a large card that is to
//! behave as a small one.
//!
//! **The target** is the budget less a margin ([`Figures::target`]): the
//! system's budget moves by hundreds of MB while a title runs, and what no
//! pool names (the runtime's and the driver's own) grows with it. The layer
//! aims to keep the use at or under the target.
//!
//! **The classes.** A pool is of one class ([`Class`]), which says what is
//! done with it when the use nears the target, in this order:
//! - a cache is dropped (the kept mip textures, `crate::mips` `Store::trim`;
//!   free space of the layer's heaps);
//! - what can be placed in the PC's memory instead is placed there
//!   ([`may_place`], asked when a copy is made);
//! - the title's own demand is left to the title, which bounds it by its
//!   stream budget: that budget stepped down while the world ran had the
//!   title retry refused loads tens of thousands of times a frame and shed
//!   slowly, so nothing here moves it; the player can ask for coarser
//!   streamed textures (the texture detail, [`ask_texture_drop`]), which the
//!   title then streams by its own level choice;
//! - the rest is required and is never refused.
//!
//! What was given up is counted in every build and said with the account's
//! line ([`line`]).

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use crate::hostmem::Pool;

/// What may be done with a pool's memory when the use nears the target
/// (module comment), in the order it is done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub(crate) enum Class {
    /// Held to save work, made again from what the title or the layer still
    /// has: dropped first.
    Cache = 0,
    /// On the card for speed, with a variant in the PC's memory.
    Placeable,
    /// What the title streams, bounded by its own stream budget.
    TitleDemand,
    /// What the title's frame cannot do without.
    Required,
}

/// Every class, in [`Class`]'s order, with its name in the line.
pub(crate) const CLASSES: [(Class, &str); 4] = [
    (Class::Cache, "cache"),
    (Class::Placeable, "placeable"),
    (Class::TitleDemand, "the title's streaming"),
    (Class::Required, "required"),
];

/// The class of `pool`'s memory on the card. The streamed textures are two
/// classes in one pool: the kept ones are a cache, counted apart by the
/// caller (`crate::mips::kept_bytes`).
pub(crate) fn class(pool: Pool) -> Class {
    match pool {
        Pool::Streamed | Pool::Geometry => Class::TitleDemand,
        Pool::Copies | Pool::Bind => Class::Placeable,
        Pool::Textures
        | Pool::FedHeap
        | Pool::RayTracing
        | Pool::FrameGen
        | Pool::Sharpen
        | Pool::Upload
        | Pool::ReadBack
        | Pool::Diagnostics
        | Pool::AliasPool => Class::Required,
    }
}

/// The budget the launch asked for, in bytes; 0: the system's.
static ASKED: AtomicU64 = AtomicU64::new(0);

/// The launch names a budget of the card's memory (`larp run
/// --card-budget`), in bytes: it takes the place of the system's where it
/// is lower. Call before the title runs. `LARP_PRETEND_GPU=pascal` holds it
/// to an 11 GB card's (`crate::hostcaps`).
pub fn ask(budget: Option<u64>) {
    let pascal = crate::hostcaps::pretend_pascal().then_some(crate::hostcaps::PASCAL_BUDGET_MB << 20);
    let budget = budget.into_iter().chain(pascal).min();
    ASKED.store(budget.unwrap_or(0), Relaxed);
    if let Some(b) = budget {
        tracing::info!("card memory: budget {} MB (--card-budget); the lower of it and the system's holds", b >> 20);
    }
}

/// The card's memory as the layer goes by it, in bytes.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Figures {
    /// The budget: the system's, or the launch's where that is lower.
    pub(crate) budget: u64,
    /// The system's own budget.
    pub(crate) system: u64,
    /// The card's own memory in use, by the system's count.
    pub(crate) used: u64,
}

impl Figures {
    /// What the layer aims to stay under: the budget less a sixteenth of
    /// it, at least [`MARGIN_LEAST`].
    pub(crate) fn target(&self) -> u64 {
        self.budget.saturating_sub((self.budget / 16).max(MARGIN_LEAST))
    }

    /// The free space the streamed textures' heaps are held at while the
    /// use is near the target (`crate::mips` `Store::trim`): what the
    /// textures of the next frames take with no heap made. A sixteenth of
    /// the budget, between [`RESERVE_LEAST`] and [`RESERVE_MOST`].
    pub(crate) fn reserve(&self) -> u64 {
        (self.budget / 16).clamp(RESERVE_LEAST, RESERVE_MOST)
    }
}

/// The least margin between the budget and the target.
const MARGIN_LEAST: u64 = 256 << 20;
/// The bounds of [`Figures::reserve`].
const RESERVE_LEAST: u64 = 256 << 20;
const RESERVE_MOST: u64 = 1 << 30;

/// How long figures are held when no frame begins (a load).
const HELD: Duration = Duration::from_millis(50);

/// The last look at the system: the frame and the time of it, what it
/// gave, and the bytes of the streamed textures' heaps then.
struct Look {
    frame: u64,
    at: Option<Instant>,
    figures: Option<Figures>,
    heaps: u64,
}

static LOOK: Mutex<Look> = Mutex::new(Look { frame: 0, at: None, figures: None, heaps: 0 });

/// The figures of this frame and the streamed textures' heaps' bytes at the
/// look that gave them; the system is asked at the first call of a frame
/// (and after [`HELD`] where none begins). `None`: the system reports none.
fn look() -> (Option<Figures>, u64) {
    let frame = crate::frame::current();
    let mut l = LOOK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if l.at.is_some_and(|at| l.frame == frame && at.elapsed() < HELD) {
        return (l.figures, l.heaps);
    }
    let asked = ASKED.load(Relaxed);
    l.figures = crate::host::host().and_then(|h| h.video_memory()).map(|[system, used, ..]| Figures {
        budget: if asked == 0 { system } else { system.min(asked) },
        system,
        used,
    });
    l.heaps = crate::texheap::bytes().map_or(0, |[heaps, _]| heaps);
    PLACED_SINCE.store(0, Relaxed);
    (l.frame, l.at) = (frame, Some(Instant::now()));
    add(LOOKS, 1);
    if l.figures.is_some_and(|f| f.used > f.target()) {
        add(LOOKS_OVER, 1);
    }
    note_pressure(l.figures);
    (l.figures, l.heaps)
}

/// The share of the budget, percent, at which the card counts as near it
/// ([`near_budget`]).
pub(crate) const NEAR_PCT: u64 = 90;

/// Whether the card's use is near or over its budget: at [`NEAR_PCT`] of it,
/// or past the target (lower than that on a budget under 4 GB).
pub(crate) fn near_budget(f: &Figures) -> bool {
    f.used >= f.budget / 100 * NEAR_PCT || f.used > f.target()
}

/// [`near_budget`] at the last look, and the use and budget then (bytes; 0
/// before figures): read by the layer's heaps of placed buffers
/// (`crate::heaps`, `LARP_HEAPS_GIVE_BACK`) with no lock and no call.
static NEAR: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static NEAR_USED: AtomicU64 = AtomicU64::new(0);
static NEAR_BUDGET: AtomicU64 = AtomicU64::new(0);

fn note_pressure(figures: Option<Figures>) {
    NEAR.store(figures.as_ref().is_some_and(near_budget), Relaxed);
    if let Some(f) = figures {
        NEAR_USED.store(f.used, Relaxed);
        NEAR_BUDGET.store(f.budget, Relaxed);
    }
}

/// Whether the card was near or over its budget at the last look
/// ([`near_budget`]); false with no figures. One atomic load.
pub(crate) fn pressed() -> bool {
    NEAR.load(Relaxed)
}

/// The use and the budget at the last look, bytes (0 before figures).
pub(crate) fn pressure_figures() -> (u64, u64) {
    (NEAR_USED.load(Relaxed), NEAR_BUDGET.load(Relaxed))
}

/// The card's memory as the layer goes by it this frame; `None`: the
/// system reports no figures.
pub(crate) fn figures() -> Option<Figures> {
    look().0
}

/// The texture detail the player asked for (`larp_game` `settings.rs`
/// `Target::TextureDetail`): how many levels below the title's choice every
/// streamed texture is asked for, 0 to 2. The title's own band choice is
/// replaced whole by one that takes this many bands off its answer
/// (`apps/larp` `hooks.rs` `stream_band`); the title then drops the
/// levels through its own jobs and sets its own views. Textures loaded
/// whole with their resource have no bands and keep every level.
static TEXTURE_DROP: AtomicU64 = AtomicU64::new(0);

/// Whether the title's band choice is the layer's (`stream_band` placed).
static TEXTURE_DROP_PLACED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The player's texture detail: `levels` below the title's choice.
pub fn ask_texture_drop(levels: u32) {
    let levels = levels.min(MOST_TEXTURE_DROP);
    if TEXTURE_DROP.swap(u64::from(levels), Relaxed) != u64::from(levels) {
        tracing::info!("card memory: streamed textures {levels} levels below the title's choice");
    }
}

/// The most levels [`ask_texture_drop`] takes: the bands are four, and the
/// coarsest stays.
const MOST_TEXTURE_DROP: u32 = 2;

/// The levels below the title's choice; read at every band the title
/// chooses.
pub fn texture_drop() -> u32 {
    TEXTURE_DROP.load(Relaxed) as u32
}

/// The title's band choice is the layer's: [`ask_texture_drop`] reaches it.
pub fn texture_drop_placed() {
    TEXTURE_DROP_PLACED.store(true, Relaxed);
}

/// The texture detail's line for the menu: empty when it takes effect.
pub fn texture_drop_status() -> String {
    if TEXTURE_DROP_PLACED.load(Relaxed) {
        String::new()
    } else {
        "not in effect: the title's band choice is not the layer's on this build".to_owned()
    }
}

/// Whether the streamed textures' heaps may grow by `bytes`: the use, with
/// what those heaps grew by since the frame's look, stays at or under the
/// target. With no figures, they may.
pub(crate) fn may_grow(bytes: u64) -> bool {
    let (Some(f), at_look) = look() else { return true };
    let grown = crate::texheap::bytes().map_or(0, |[heaps, _]| heaps.saturating_sub(at_look));
    f.used + grown + bytes <= f.target()
}

/// Whether a copy of title memory of `bytes` may be made in the card's
/// memory instead of the PC's (`crate::shadow`): with it the use stays
/// under four fifths of the budget. Copies are made as the world loads,
/// before its textures and targets are on the card: the fifth is theirs.
/// With no figures, it may. What was allowed since the frame's look is
/// counted with the use: a load makes many copies between two looks.
pub(crate) fn may_place(bytes: u64) -> bool {
    let Some(f) = figures() else { return true };
    let may = f.used + PLACED_SINCE.load(Relaxed) + bytes <= f.budget / 10 * 8;
    if may {
        PLACED_SINCE.fetch_add(bytes, Relaxed);
    }
    may
}

/// Whether the host copies of the title's alias pool share memory as the
/// title's resources share pages (`crate::poolheap`): never by default,
/// including on cards whose budget is under [`SHARE_UNDER`]. It was on by
/// itself on those small cards, and there a pass read a target another had
/// written over: water reflections in coloured blocks and speckles, and an
/// 8 GB card's waterfall pond corrupted (larp frontier RC11; CNF-Inevitable-
/// Build v1.0.10). Sharing saves memory and nothing else. `LARP_ALIAS_SHARE=1`
/// opts in for the run; `0` keeps it off.
pub(crate) fn share_pool() -> bool {
    static ON: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| parse_share_pool(std::env::var("LARP_ALIAS_SHARE").ok().as_deref()));
    *ON
}

/// Only `LARP_ALIAS_SHARE=1` turns alias-pool sharing on.
fn parse_share_pool(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim() == "1")
}

/// The budget under which the alias pool's host copies shared memory before
/// sharing became opt-in ([`share_pool`]): as a Series S, with a host copy
/// each, the layer held 9.4 to 9.7 GB on the card. (The system's budget is
/// under the card's size: a card of 10 GB has about 9.)
#[allow(dead_code)]
const SHARE_UNDER: u64 = 10 << 30;

/// The bytes [`may_place`] allowed since the last look at the system.
static PLACED_SINCE: AtomicU64 = AtomicU64::new(0);

// What was given up and what went past the target, since the last line.
const LOOKS: usize = 0;
const LOOKS_OVER: usize = 1;
/// Kept textures dropped for the target, and their bytes ([`KeptDrop`]).
const KEPT_DROPPED: usize = 2;
const KEPT_DROPPED_BYTES: usize = 3;
/// Textures placed in a heap made past the target (no room in the heaps
/// there were), and textures larger than a heap, given one of their own.
pub(crate) const PAST_TARGET: usize = 4;
pub(crate) const OWN_HEAP: usize = 5;
/// Streamed textures placed; those of them placed on 4 KiB, and the bytes
/// that took less than the default alignment would have
/// (`crate::texheap`).
pub(crate) const PLACED: usize = 6;
pub(crate) const PLACED_SMALL: usize = 7;
pub(crate) const PLACED_SMALL_SAVED: usize = 8;
/// Kept textures dropped because the kept side was over its own ceiling,
/// and their bytes ([`KeptDrop`]).
const KEPT_CEILING: usize = 9;
const KEPT_CEILING_BYTES: usize = 10;
const COUNTS: usize = 11;

static COUNT: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];

/// Counts `n` of `what` (one of the constants above).
pub(crate) fn add(what: usize, n: u64) {
    COUNT[what].fetch_add(n, Relaxed);
}

/// Why a kept texture (`crate::mips` `Store::trim`) left the store: each
/// reason has its own counts on the line, so drops for the card's target
/// are told apart from the kept side's own trimming (larpcity/larp
/// PR #6865, aptenstudio, GPL-3.0-or-later).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeptDrop {
    /// The card's use or its target asked for the room.
    Target,
    /// The kept side was over its ceiling, whatever the card's use.
    Ceiling,
}

impl KeptDrop {
    /// Its count of textures and its count of their bytes.
    fn counts(self) -> [usize; 2] {
        match self {
            KeptDrop::Target => [KEPT_DROPPED, KEPT_DROPPED_BYTES],
            KeptDrop::Ceiling => [KEPT_CEILING, KEPT_CEILING_BYTES],
        }
    }
}

/// Counts a kept texture of `bytes` dropped for `why`.
pub(crate) fn kept_dropped(why: KeptDrop, bytes: u64) {
    count_kept_drop(&COUNT, why, bytes);
}

/// [`kept_dropped`] into the counts `count`.
fn count_kept_drop(count: &[AtomicU64; COUNTS], why: KeptDrop, bytes: u64) {
    let [textures, of_bytes] = why.counts();
    count[textures].fetch_add(1, Relaxed);
    count[of_bytes].fetch_add(bytes, Relaxed);
}
/// The budget's part of the account's line (`crate::hostmem` `line`), with
/// `kept` bytes of kept textures and the account `a`; the counts are since
/// the last call.
pub(crate) fn line(a: &crate::hostmem::Account, kept: u64) -> String {
    let c: [u64; COUNTS] = std::array::from_fn(|i| COUNT[i].swap(0, Relaxed));
    let mb = |b: u64| b >> 20;
    let Some(f) = figures() else {
        return "; the card's budget: the system reports no figures, so nothing is bounded".to_owned();
    };
    let mut by = [0u64; CLASSES.len()];
    for (pool, bytes) in a.largest(crate::hostmem::Place::Card) {
        by[class(pool) as usize] += bytes;
    }
    // The kept textures are the streamed pool's cache; the heaps' free
    // space is nobody's.
    let kept = kept.min(by[Class::TitleDemand as usize]);
    by[Class::TitleDemand as usize] -= kept;
    by[Class::Cache as usize] += kept + a.free[crate::hostmem::Place::Card as usize];
    let named: u64 = by.iter().sum();
    by[Class::Required as usize] += f.used.saturating_sub(named);
    let classes = CLASSES.iter().map(|&(class, name)| format!("{name} {}", mb(by[class as usize]))).collect::<Vec<_>>().join(", ");
    let heaps = crate::texheap::blocks().map_or(String::new(), |[blocks, pooled, all]| {
        format!(
            "; the streamed textures' heaps: {blocks} of {} MB, {} MB in heaps of one texture",
            mb(crate::texheap::block()),
            mb(all.saturating_sub(pooled))
        )
    });
    format!(
        "; the card's budget: target {} of a budget of {}{}, the use {} it by {}; by class: {classes} (what no pool names \
         is with the required){heaps}; {}",
        mb(f.target()),
        mb(f.budget),
        if f.budget < f.system { " (--card-budget)" } else { "" },
        if f.used > f.target() { "over" } else { "under" },
        mb(f.used.abs_diff(f.target())),
        since_line(&c, crate::pager::stream_8gb_headroom()),
    )
}

/// The counts `c` of [`line`], taken since the last line. With the split
/// on (`LARP_STREAM_8GB_HEADROOM`) the target's drops and the ceiling's
/// are said apart, each with its own MB; with it off they are summed
/// into the one old clause exactly.
fn since_line(c: &[u64; COUNTS], split: bool) -> String {
    let mb = |b: u64| b >> 20;
    if split {
        format!(
            "since the last line: {} of {} looks over the target, {} kept textures dropped for it ({} MB) and {} for the \
             kept side's ceiling ({} MB), {} textures placed in a heap made past it, {} given a heap of their own; of {} \
             streamed textures placed {} on 4 KiB, {} MB less than at 64 KiB",
            c[LOOKS_OVER],
            c[LOOKS],
            c[KEPT_DROPPED],
            mb(c[KEPT_DROPPED_BYTES]),
            c[KEPT_CEILING],
            mb(c[KEPT_CEILING_BYTES]),
            c[PAST_TARGET],
            c[OWN_HEAP],
            c[PLACED],
            c[PLACED_SMALL],
            mb(c[PLACED_SMALL_SAVED]),
        )
    } else {
        format!(
            "since the last line: {} of {} looks over the target, {} kept textures dropped for \
             it ({} MB), {} textures placed in a heap made past it, {} given a heap of their own; of {} streamed textures \
             placed {} on 4 KiB, {} MB less than at 64 KiB",
            c[LOOKS_OVER],
            c[LOOKS],
            c[KEPT_DROPPED] + c[KEPT_CEILING],
            mb(c[KEPT_DROPPED_BYTES] + c[KEPT_CEILING_BYTES]),
            c[PAST_TARGET],
            c[OWN_HEAP],
            c[PLACED],
            c[PLACED_SMALL],
            mb(c[PLACED_SMALL_SAVED]),
        )
    }
}

#[cfg(test)]
mod kept_drop_tests {
    use super::*;
    use std::sync::atomic::Ordering::Relaxed;

    /// A kept texture dropped for the card's target and those dropped for
    /// the kept side's own ceiling land in counts of their own, of sizes
    /// that differ per reason, so one counted under the other shows.
    #[test]
    fn kept_drops_are_counted_by_their_reason() {
        let count: [AtomicU64; COUNTS] = std::array::from_fn(|_| AtomicU64::new(0));
        count_kept_drop(&count, KeptDrop::Target, 5 << 20);
        count_kept_drop(&count, KeptDrop::Ceiling, 3 << 20);
        count_kept_drop(&count, KeptDrop::Ceiling, 4 << 20);
        let c: [u64; COUNTS] = std::array::from_fn(|i| count[i].load(Relaxed));
        let mut want = [0u64; COUNTS];
        want[KEPT_DROPPED] = 1;
        want[KEPT_DROPPED_BYTES] = 5 << 20;
        want[KEPT_CEILING] = 2;
        want[KEPT_CEILING_BYTES] = 7 << 20;
        assert_eq!(c, want);
    }

    fn counts() -> [u64; COUNTS] {
        let mut c: [u64; COUNTS] = std::array::from_fn(|i| 100 + i as u64);
        c[KEPT_DROPPED] = 2;
        c[KEPT_DROPPED_BYTES] = 11 << 20;
        c[KEPT_CEILING] = 7;
        c[KEPT_CEILING_BYTES] = 13 << 20;
        c
    }

    /// The line says the target's drops "for it" and the ceiling's apart,
    /// each with its own MB, among counts that all differ.
    #[test]
    fn the_line_says_the_targets_and_the_ceilings_drops_apart() {
        let text = since_line(&counts(), true);
        assert!(
            text.contains("2 kept textures dropped for it (11 MB) and 7 for the kept side's ceiling (13 MB), "),
            "{text}"
        );
        assert!(text.starts_with("since the last line: 101 of 100 looks over the target, "), "{text}");
    }

    /// With the split off the two reasons are summed into the one old
    /// clause, as before the port.
    #[test]
    fn the_line_sums_both_reasons_when_the_split_is_off() {
        let text = since_line(&counts(), false);
        assert!(text.contains("9 kept textures dropped for it (24 MB), "), "{text}");
        assert!(!text.contains("ceiling"), "{text}");
    }
}
#[cfg(test)]
mod near_tests {
    use super::*;

    const GB: u64 = 1 << 30;

    fn near(budget: u64, used: u64) -> bool {
        near_budget(&Figures { budget, system: budget, used })
    }

    #[test]
    fn near_the_budget_from_90_percent_or_past_the_target() {
        assert!(!near(16 * GB, 16 * GB / 100 * 89));
        assert!(near(16 * GB, 16 * GB / 100 * 90));
        assert!(near(16 * GB, 17 * GB), "over the budget");
        // A card over its budget by 485 MB of 7,250.
        assert!(near(7_250 << 20, 7_735 << 20));
        // A budget held at the use (the memory watch's hold) is near.
        assert!(near(9 * GB, 9 * GB));
        // Past the target is near even where 90% is not reached.
        let f = Figures { budget: GB, system: GB, used: GB - 1 };
        assert!(f.used > f.target() && near_budget(&f));
    }

    #[test]
    fn alias_share_is_off_unless_explicitly_one() {
        assert!(!parse_share_pool(None));
        assert!(!parse_share_pool(Some("")));
        assert!(!parse_share_pool(Some("0")));
        assert!(!parse_share_pool(Some("off")));
        assert!(parse_share_pool(Some("1")));
        assert!(parse_share_pool(Some(" 1 ")));
    }
}
