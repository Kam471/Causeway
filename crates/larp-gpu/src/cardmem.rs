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
//!   title then streams by its own level choice, and the streaming pressure
//!   ([`Pressure`]) thins the far bands first while the pool refuses loads or
//!   the use is past the target;
//! - the rest is required and is never refused.
//!
//! What was given up is counted in every build and said with the account's
//! line ([`line`]).

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::hostmem::Pool;

pub(crate) mod commit;
pub(crate) mod trim;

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
pub(crate) mod unified;

/// The launch names a budget of the card's memory (`larp run
/// --card-budget`), in bytes: it takes the place of the system's where it
/// is lower. Call before the title runs. `LARP_PRETEND_GPU=pascal` holds it
/// to an 11 GB card's (`crate::hostcaps`).
pub fn ask(budget: Option<u64>) {
    unified::configure(budget);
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

/// One DXGI sample. Keep the local budget used by the pager separate from
/// the shared segment, which can include ordinary uploads as well as evictions.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Snapshot {
    /// The local segment, with the launch budget applied.
    pub(crate) local: Figures,
    /// DXGI's budget for system memory shared with the card, in bytes.
    pub(crate) non_local_budget: u64,
    /// Bytes in use in the same segment at this look.
    pub(crate) non_local_used: u64,
    non_local_tight: bool,
}

/// Treat the last 5% of the shared budget as headroom for required uploads.
const NON_LOCAL_MARGIN_DIVISOR: u64 = 20;

impl Snapshot {
    fn from_video_memory(
        values: [u64; 4],
        asked: u64,
        uma: Option<bool>,
        enabled: bool,
    ) -> Self {
        Self::from_video_memory_with(values, asked, uma, enabled, fit_off(), fit_cap())
    }

    fn from_video_memory_with(
        [system, used, non_local_budget, non_local_used]: [u64; 4],
        asked: u64,
        uma: Option<bool>,
        enabled: bool,
        fit_off: bool,
        fit_cap: u64,
    ) -> Self {
        Self {
            local: Figures {
                budget: budget_of_with(system, asked, fit_off, fit_cap),
                system,
                used,
            },
            non_local_budget,
            non_local_used,
            // UMA may report the same RAM in both segments. Only a known
            // discrete adapter can supply a second pressure signal.
            non_local_tight: enabled
                && uma == Some(false)
                && non_local_budget != 0
                && non_local_used >= non_local_budget - non_local_budget / NON_LOCAL_MARGIN_DIVISOR,
        }
    }

    fn spill_cap(self, used: u64) -> Option<u64> {
        let threshold = self.local.budget - self.local.budget / 4;
        (self.non_local_tight && self.local.budget != 0 && used >= threshold).then_some(threshold)
    }

    fn spill_pressure(self) -> bool {
        self.spill_cap(self.local.used).is_some()
    }

    /// Near the local budget, or spilling because both segments are tight.
    fn is_pressed(self) -> bool {
        near_budget(&self.local) || self.spill_pressure()
    }

    // Refusing a copy can send it to the already tight shared segment.
    // Let one request cross 75% within the normal 80% limit, less FG
    // headroom when frame generation is active (`LARP_UPSCALER_ROOM_MB`).
    #[cfg(test)]
    fn placement_cap(self, used_before_request: u64) -> u64 {
        self.placement_cap_with(used_before_request, fg_active(), upscaler_room_asked())
    }

    fn placement_cap_with(self, used_before_request: u64, upscaler: bool, asked_room: Option<u64>) -> u64 {
        let cap = self
            .spill_cap(used_before_request)
            .unwrap_or_else(|| self.local.budget / 10 * 8);
        if upscaler {
            cap.saturating_sub(upscaler_room(self.local.budget, asked_room))
        } else {
            cap
        }
    }
}

/// Headroom inside the 80% placement cap for frame-generation input copies
/// and runtime working memory (ported from LMB v0.8.1). Default applies to
/// budgets under 16 GiB; `LARP_UPSCALER_ROOM_MB` sets it at any budget.
const UPSCALER_ROOM: u64 = 512 << 20;

fn upscaler_room(budget: u64, asked: Option<u64>) -> u64 {
    asked.unwrap_or(if budget < SHARE_BY_NEED_UNDER { UPSCALER_ROOM } else { 0 })
}

fn parse_upscaler_room_mb(value: Option<&std::ffi::OsStr>) -> Option<u64> {
    value?.to_str()?.trim().parse::<u64>().ok().map(|mb| mb.checked_mul(1 << 20).unwrap_or(u64::MAX))
}

fn upscaler_room_asked() -> Option<u64> {
    static ASKED: OnceLock<Option<u64>> = OnceLock::new();
    *ASKED.get_or_init(|| {
        let value = std::env::var_os("LARP_UPSCALER_ROOM_MB");
        let asked = parse_upscaler_room_mb(value.as_deref());
        match (&value, asked) {
            (Some(_), Some(bytes)) => tracing::info!(
                room_mb = bytes >> 20,
                "card memory: frame generation headroom under the placement cap (LARP_UPSCALER_ROOM_MB)"
            ),
            (Some(v), None) => tracing::warn!(
                value = ?v,
                "card memory: LARP_UPSCALER_ROOM_MB is not a whole number of MB; the default headroom holds"
            ),
            (None, _) => {}
        }
        asked
    })
}

fn fg_active() -> bool {
    crate::dlssfg::generated_each() > 0 || crate::dlssfg::generating()
}

/// Whether DXGI non-local (shared) pressure on a discrete adapter tightens
/// placement and the pressed look: LARP_CARD_NONLOCAL_PRESSURE=0/off
/// restores Causeway's pre-port behaviour exactly (the local figures alone).
/// Read once and said. From larpcity/larp PR #6911 (ExzoTikStyle,
/// GPL-3.0-or-later), adapted: the tight-shared signal rides pressed (the
/// near-budget look the heaps already read) and may_place's cap rather than
/// the streaming pressure.
pub(crate) fn nonlocal_pressure() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        crate::said_switch(
            "LARP_CARD_NONLOCAL_PRESSURE",
            parse_nonlocal_pressure(std::env::var("LARP_CARD_NONLOCAL_PRESSURE").ok().as_deref()),
            "DXGI non-local memory pressure on discrete adapters",
        )
    })
}

/// LARP_CARD_NONLOCAL_PRESSURE: on unless 0 or off (trimmed, any case).
fn parse_nonlocal_pressure(value: Option<&str>) -> bool {
    match value {
        None => true,
        Some(v) => {
            let v = v.trim();
            v != "0" && !v.eq_ignore_ascii_case("off")
        }
    }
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

    /// The card is within the target reserve and has a small DXGI budget.
    /// Small cards keep the reserve as recovery hysteresis; a budget of at
    /// least [`PRESSURE_HYSTERESIS_BUDGET`] recovers within the reserve.
    pub(crate) fn pressure_near_target(self) -> bool {
        self.system < PRESSURE_HYSTERESIS_BUDGET
            && self.used.saturating_add(self.reserve()) >= self.target()
    }
}

/// The least margin between the budget and the target.
const MARGIN_LEAST: u64 = 256 << 20;
/// The bounds of [`Figures::reserve`].
const RESERVE_LEAST: u64 = 256 << 20;
const RESERVE_MOST: u64 = 1 << 30;
/// The card budget under which [`Figures::pressure_near_target`] keeps the
/// reserve as recovery hysteresis (larpcity/larp #6865, livingprism).
const PRESSURE_HYSTERESIS_BUDGET: u64 = 12 << 30;

/// How long figures are held when no frame begins (a load).
const HELD: Duration = Duration::from_millis(50);

/// The last look at the system: the frame and the time of it, what it
/// gave, and the bytes of the streamed textures' heaps then.
struct Look {
    frame: u64,
    at: Option<Instant>,
    figures: Option<Snapshot>,
    heaps: u64,
}

static LOOK: Mutex<Look> = Mutex::new(Look { frame: 0, at: None, figures: None, heaps: 0 });

/// The figures of this frame and the streamed textures' heaps' bytes at the
/// look that gave them; the system is asked at the first call of a frame
/// (and after [`HELD`] where none begins). `None`: the system reports none.
fn look() -> (Option<Snapshot>, u64) {
    let frame = crate::frame::current();
    let mut l = LOOK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if l.at.is_some_and(|at| l.frame == frame && at.elapsed() < HELD) {
        return (l.figures, l.heaps);
    }
    let asked = ASKED.load(Relaxed);
    let unified = unified::active() && asked != 0;
    let host = crate::host::host();
    let values = host.and_then(|h| {
        if unified { h.video_memory_for_budget(true) } else { h.video_memory() }
    });
    let prev_system = l.figures.map(|s| s.local.system);
    let prev_pressed = l.figures.is_some_and(Snapshot::is_pressed);
    l.heaps = crate::texheap::bytes().map_or(0, |[heaps, _]| heaps);
    l.figures = host.and_then(|h| {
        if unified {
            // This same heap sample is the baseline for growth between looks.
            let tracked = crate::hostmem::unified_bytes(l.heaps);
            Some(unified::plan(asked, values, tracked))
        } else {
            values.map(|v| Snapshot::from_video_memory(v, asked, h.uma_classification(), nonlocal_pressure()))
        }
    });
    let next_system = l.figures.map(|s| s.local.system);
    let next_pressed = l.figures.is_some_and(Snapshot::is_pressed);
    let over_target = l.figures.is_some_and(|s| s.local.budget != 0 && s.local.used > s.local.target());
    PLACED_SINCE.store(0, Relaxed);
    (l.frame, l.at) = (frame, Some(Instant::now()));
    add(LOOKS, 1);
    let pressured = usable_snapshot(l.figures);
    if pressured.is_some_and(|s| s.local.used > s.local.target()) {
        add(LOOKS_OVER, 1);
    }
    note_pressure(pressured);
    let res = (l.figures, l.heaps);
    drop(l);
    if prev_system.is_some() && next_system != prev_system {
        trim::budget_moved();
    } else if (!prev_pressed && next_pressed) || over_target {
        trim::wake();
    }
    res
}

/// `LARP_CARDMEM_ZERO_BUDGET` (on unless `0` or `off`): a zero DXGI budget
/// (seen under Wine/Proton and on some drivers early on) gave a target of
/// 0, so the card always read as over it: no room, no heap growth, every
/// look counted over, and the tight-budget check could latch tight forever.
/// With the guard on, zero-budget figures count as no figures for pressure,
/// room and growth; off restores the old arithmetic exactly. From VODKA
/// 19c68e65 (PR #2619 follow-up) / funk-larp 72572227, adapted.
fn zero_budget_ignored() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        crate::said_switch(
            "LARP_CARDMEM_ZERO_BUDGET",
            crate::switch_on("LARP_CARDMEM_ZERO_BUDGET"),
            "zero DXGI budget treated as no card figures",
        )
    })
}

fn usable_figures_when(figures: Option<Figures>, guard: bool) -> Option<Figures> {
    if guard { figures.filter(|f| f.budget != 0) } else { figures }
}

fn usable_snapshot_when(snapshot: Option<Snapshot>, guard: bool) -> Option<Snapshot> {
    if guard {
        snapshot.filter(|s| s.local.budget != 0)
    } else {
        snapshot
    }
}

fn usable_figures(figures: Option<Figures>) -> Option<Figures> {
    usable_figures_when(figures, zero_budget_ignored())
}

fn usable_snapshot(snapshot: Option<Snapshot>) -> Option<Snapshot> {
    usable_snapshot_when(snapshot, zero_budget_ignored())
}

/// `LARP_BUDGET_FIT` (default on; `0` or `off` passes the system's budget
/// through unchanged): the planning budget ([Figures::budget]) is fitted to
/// the card's headroom, adding up to 3/32 of the system's local budget (at
/// most `LARP_BUDGET_FIT_CAP_MB`, default 768 MiB). The system's figure
/// stays in [Figures::system]; only what the layer plans against moves.
/// Small cards' reported budget can sit below the card's headroom, so the
/// target derived from it thinned streamed textures while there was room.
/// Adapted from VODKA PR #4269 (GPL-3.0-or-later), open upstream.
fn fit_off() -> bool {
    static OFF: OnceLock<bool> = OnceLock::new();
    *OFF.get_or_init(|| {
        let off = parse_fit_off(std::env::var("LARP_BUDGET_FIT").ok().as_deref());
        tracing::info!(
            off,
            "card memory: budget fit to card headroom (LARP_BUDGET_FIT; 0/off passes the system budget through)"
        );
        off
    })
}

fn parse_fit_off(value: Option<&str>) -> bool {
    value.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off"))
}

fn fit_cap() -> u64 {
    static CAP: OnceLock<u64> = OnceLock::new();
    *CAP.get_or_init(|| {
        std::env::var("LARP_BUDGET_FIT_CAP_MB")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .map(|mib| mib.saturating_mul(1 << 20))
            .unwrap_or(768 << 20)
    })
}

/// Cards at or above this DXGI budget (12 GiB+) never have `LARP_BUDGET_FIT`
/// inflate the planning budget above DXGI's real limit, keeping FG/DLSS headroom.
const BUDGET_FIT_MAX_CARD: u64 = 12 << 30;

/// `real` plus up to 3/32 of it (`>> 4 + >> 5`), at most `cap`, never for a
/// budget of 1 MiB or less, and never on cards >= [`BUDGET_FIT_MAX_CARD`]
/// (12 GiB+) so the planning budget never hides DXGI's real ceiling.
fn fitted_budget_with(real: u64, off: bool, cap: u64) -> u64 {
    if off || real <= (1 << 20) || real >= BUDGET_FIT_MAX_CARD {
        return real;
    }
    let extra = ((real >> 4) + (real >> 5)).min(cap);
    real.saturating_add(extra)
}

fn budget_of_with(system: u64, asked: u64, off: bool, cap: u64) -> u64 {
    let fitted = fitted_budget_with(system, off, cap);
    if asked == 0 {
        fitted
    } else {
        fitted.min(asked)
    }
}

/// The share of the budget, percent, at which the card counts as near it
/// ([`near_budget`]).
pub(crate) const NEAR_PCT: u64 = 90;

/// Whether the card's use is near or over its budget: at [`NEAR_PCT`] of it,
/// or past the target (lower than that on a budget under 4 GB).
pub(crate) fn near_budget(f: &Figures) -> bool {
    near_budget_with(f, zero_budget_ignored())
}

fn near_budget_with(f: &Figures, guard: bool) -> bool {
    if guard && f.budget == 0 {
        return false;
    }
    f.used >= f.budget / 100 * NEAR_PCT || f.used > f.target()
}

/// [`near_budget`] at the last look, and the use and budget then (bytes; 0
/// before figures): read by the layer's heaps of placed buffers
/// (`crate::heaps`, `LARP_HEAPS_GIVE_BACK`) with no lock and no call.
static NEAR: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static NEAR_USED: AtomicU64 = AtomicU64::new(0);
static NEAR_BUDGET: AtomicU64 = AtomicU64::new(0);
static RELIEVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static PAGING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The planning allowance may exceed DXGI's local budget. Optional cached
/// data can be relinquished at that boundary without changing the planner,
/// forcing a drop, or touching resources owned by a live command list.
fn should_relieve(enabled: bool, figures: Option<Figures>) -> bool {
    enabled && figures.is_some_and(|f| f.system != 0 && f.used >= f.system)
}

/// A CPU wait alone doesn't prove memory pressure. Only skip the spare
/// grace period if DXGI agrees that the local card is short of room. Use
/// the tighter of the Windows and planning limits even with budget fit.
fn paging_tight(f: Figures) -> bool {
    let limit = f.budget.min(f.system);
    limit != 0 && f.used >= limit.saturating_sub((limit / 16).min(MARGIN_LEAST))
}

pub(crate) fn paging_pressure() -> bool {
    PAGING.load(Relaxed)
}

/// Last sampled local pressure. The mip request path must never ask DXGI
/// (or acquire the card-memory lock) itself.
pub fn relieve() -> bool {
    RELIEVE.load(Relaxed)
}

pub mod apple;

fn note_pressure(snapshot: Option<Snapshot>) {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    let enabled = crate::perf_flags::env_bool(&ENABLED, "LARP_PRESSURE_RELIEF", "release optional caches at the Windows VRAM budget");
    let figures = snapshot.map(|s| s.local);
    let paging = figures.is_some_and(paging_tight) && crate::paging::recent();
    PAGING.store(paging, Relaxed);
    let apple = apple::current();
    RELIEVE.store(should_relieve(enabled, figures) || (enabled && (paging || apple.critical())), Relaxed);
    match snapshot {
        Some(s) => {
            NEAR.store(s.is_pressed() || apple.pressed(), Relaxed);
            NEAR_USED.store(s.local.used, Relaxed);
            NEAR_BUDGET.store(s.local.budget, Relaxed);
        }
        None => {
            NEAR.store(apple.pressed(), Relaxed);
            NEAR_USED.store(0, Relaxed);
            NEAR_BUDGET.store(0, Relaxed);
        }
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

/// Both DXGI segments from this frame's look, if the system reported them
/// and the budget is usable (a zero budget is no limit with the guard on).
pub(crate) fn snapshot() -> Option<Snapshot> {
    usable_snapshot(look().0)
}

/// The card's memory as the layer goes by it this frame; `None`: the
/// system reports no figures.
pub(crate) fn figures() -> Option<Figures> {
    usable_figures(look().0.map(|s| s.local))
}

/// Non-blocking snapshot reader for the background trimmer thread.
/// When `refresh` is false, returns the last cached figures without calling
/// DXGI or holding `LOOK` across slow driver queries.
pub(crate) fn figures_readonly(refresh: bool) -> Option<Figures> {
    if refresh {
        return figures();
    }
    let l = LOOK.try_lock().ok()?;
    usable_figures(l.figures.map(|s| s.local))
}

/// Minimum empty texture heap reserve kept during steady-state trims.
pub(crate) fn spare_least() -> u64 {
    64 << 20
}

/// Cards whose budget is at most this may let cold host pipelines go for
/// what no pool names alone ([`cold_pipelines_wanted_for`]).
const COLD_PIPELINES_CARD: u64 = 12 << 30;
/// What no pool names, in thousandths of the budget, past which such a card
/// lets cold host pipelines go at pressure level 0.
const COLD_PIPELINES_NO_POOL_MILLI: u64 = 300;

/// Tequila v0.5.x `cardmem::cold_pipelines_wanted_for` (Wave 5L, wired by
/// f1b0334): whether host pipelines no draw has used for minutes may be let
/// go (`crate::pipeline` `created::cold`). Each one drawn holds the driver's
/// shader code in the card's memory in no pool. Only under the local card
/// pressure (`crate::cardmem::pressed`), or, on a card of at most 12 GiB,
/// what no pool names past 30% of the budget; never on a card with room at
/// pressure level 0. `named` is what the account names on the card
/// (`crate::hostmem` `Account::total`).
pub(crate) fn cold_pipelines_wanted_for(pressed: bool, f: Figures, named: u64) -> bool {
    if f.budget == 0 {
        return false;
    }
    let no_pool = f.used.saturating_sub(named);
    pressed
        || (f.budget <= COLD_PIPELINES_CARD
            && u128::from(no_pool) * 1000 > u128::from(f.budget) * u128::from(COLD_PIPELINES_NO_POOL_MILLI))
}

/// [`cold_pipelines_wanted_for`] now. Reads the account (atomics and the
/// texture allocator's counts): for a sweep a second, not a draw.
pub(crate) fn cold_pipelines_wanted() -> bool {
    let pressed = self::pressed();
    figures().is_some_and(|f| {
        if f.budget == 0 {
            return false;
        }
        if pressed {
            return true;
        }
        let named = crate::hostmem::now().total(crate::hostmem::Place::Card);
        cold_pipelines_wanted_for(pressed, f, named)
    })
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

/// The levels below the title's choice for a texture the title put in
/// `band` (0 the coarsest, 3 the finest and nearest): the player's texture
/// detail, or the streaming pressure's where that asks for more
/// ([`Pressure`]). Read at every band the title chooses; with the pressure
/// switch off, or at pressure level 0, it is [`texture_drop`].
pub fn band_drop(band: u32) -> u32 {
    let level = PRESSURE_LEVEL.load(Relaxed);
    if level == 0 || !pressure_on() {
        return texture_drop();
    }
    band_drop_with(texture_drop(), level, band)
}

fn band_drop_with(user: u32, level: u32, band: u32) -> u32 {
    user.max(adaptive_drop(level, band))
}

/// The levels the streaming pressure `level` takes off a texture in `band`:
/// the farthest bands first, the nearest last, so what is in front of the
/// camera keeps its detail longest.
///
/// | level | bands 0-1 (far) | band 2 | band 3 (near) |
/// |-------|-----------------|--------|---------------|
/// | 0     | 0               | 0      | 0             |
/// | 1     | 1               | 0      | 0             |
/// | 2     | 1               | 1      | 0             |
/// | 3     | 2               | 1      | 1             |
/// | 4     | 2               | 2      | 2             |
fn adaptive_drop(level: u32, band: u32) -> u32 {
    let far = band <= 1;
    match level {
        0 => 0,
        1 => u32::from(far),
        2 => u32::from(band <= 2),
        3 => 1 + u32::from(far),
        _ => MOST_TEXTURE_DROP,
    }
}

/// The streaming pressure: how far the streamed textures are thinned below
/// the title's choice, by distance ([`adaptive_drop`]), so the title's
/// streamed pool and the card hold what is near and needed now.
///
/// The title's streaming is sized for a console's memory. On a small card
/// its pool fills and the title retries the loads refused at the pool's
/// budget without end, or the card's use passes the system's budget and the
/// system moves the excess to the PC's memory. Thinning far textures gives
/// that room back to what is near, which the title then streams by its own
/// jobs.
///
/// Stepped once a frame ([`pressure_tick`]): up one level after
/// [`RAISE_FRAMES`] frames in a row with refusals or the use past the target,
/// up to [`CARD_OVER_MOST`], so the nearest band stays whole on a card with
/// room whose pool refuses; past [`CARD_OVER_MOST`] up to [`MOST_PRESSURE`]
/// only while the use is past the budget; down one after a calm of
/// [`LOWER_FRAMES`] frames, the calm asked for doubling each time a lowering
/// is undone within [`BOUNCE_FRAMES`], up to [`MOST_BOUNCES`] doublings. A
/// card with room stays at level 0, where nothing changes.
///
/// Ported from larpcity (#6865), with livingprism's step past the budget;
/// v0.8.1 tuning from larpcity/larp 82a3657.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Pressure {
    pub(crate) level: u32,
    hot: u32,
    calm: u32,
    bounces: u32,
    since_lower: u32,
}

/// One frame's figures for [`Pressure::step`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct Sample {
    /// Hand-outs refused by the streamed pool since the last step.
    pub(crate) refused: u64,
    /// The card's use is past the layer's target.
    pub(crate) card_over_target: bool,
    /// The card's use is past the budget, where the system starts paging.
    pub(crate) card_over_budget: bool,
    /// The card is within the target reserve and has a small DXGI budget.
    pub(crate) card_near_target: bool,
}

const MOST_PRESSURE: u32 = 4;
/// The most refusals or the use past the target raise the pressure to: the
/// far and middle bands thinned, the nearest whole. Only the use past the
/// budget, where the system pages, thins the nearest band.
const CARD_OVER_MOST: u32 = 2;
const RAISE_FRAMES: u32 = 8;
const LOWER_FRAMES: u32 = 150;
const BOUNCE_FRAMES: u32 = 300;
const MOST_BOUNCES: u32 = 3;

impl Default for Pressure {
    fn default() -> Self {
        Self::NEW
    }
}

impl Pressure {
    const NEW: Pressure = Pressure { level: 0, hot: 0, calm: 0, bounces: 0, since_lower: u32::MAX };

    /// Steps by one frame's figures; the new level if it changed.
    pub(crate) fn step(&mut self, s: Sample) -> Option<u32> {
        self.since_lower = self.since_lower.saturating_add(1);
        let cap = if s.card_over_budget { MOST_PRESSURE } else { CARD_OVER_MOST };
        let pressed = s.refused > 0 || s.card_over_target || s.card_over_budget;
        if pressed && self.level < cap {
            self.calm = 0;
            self.hot += 1;
            if self.hot >= RAISE_FRAMES {
                self.hot = 0;
                if self.since_lower <= BOUNCE_FRAMES {
                    self.bounces = (self.bounces + 1).min(MOST_BOUNCES);
                }
                self.level += 1;
                return Some(self.level);
            }
            return None;
        }
        self.hot = 0;
        if pressed && self.level <= cap {
            self.calm = 0;
            return None;
        }
        if s.card_near_target && self.level > 0 && self.level <= CARD_OVER_MOST {
            self.calm = 0;
            return None;
        }
        self.calm += 1;
        if self.level > 0 && self.calm >= LOWER_FRAMES << self.bounces {
            self.calm = 0;
            self.level -= 1;
            self.since_lower = 0;
            if self.level == 0 {
                self.bounces = self.bounces.saturating_sub(1);
            }
            return Some(self.level);
        }
        None
    }
}

/// [`Pressure::level`], read at every band ([`band_drop`]).
static PRESSURE_LEVEL: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// The frame the pressure was last stepped in.
static PRESSURE_FRAME: AtomicU64 = AtomicU64::new(u64::MAX);
/// The pressure and the refusal count at its last step.
static PRESSURE: Mutex<(Pressure, u64)> = Mutex::new((Pressure::NEW, 0));

/// `LARP_VRAM_PRESSURE`: on unless `0`/`off`/`false`/`no` (trimmed, any case).
fn parse_pressure(value: Option<&std::ffi::OsStr>) -> bool {
    match value.and_then(|v| v.to_str()) {
        Some(v) => !matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "0" | "off" | "false" | "no"
        ),
        None => true,
    }
}

/// `LARP_VRAM_PRESSURE=0` (or `off`/`false`/`no`): the pressure is never
/// stepped and every band keeps the player's texture detail alone.
fn pressure_on() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        let on = parse_pressure(std::env::var_os("LARP_VRAM_PRESSURE").as_deref());
        crate::said_switch(
            "LARP_VRAM_PRESSURE",
            on,
            "streaming card-memory pressure (far streamed textures thinned under refusal or VRAM pressure)",
        )
    });
    *ON
}

/// One frame's pressure inputs derived from Causeway's [`figures`]:
/// `(card_over_target, card_over_budget, card_near_target)`. With no usable
/// figures the card is calm and not near its target.
fn pressure_look(figures: Option<Figures>) -> (bool, bool, bool) {
    match figures {
        None => (false, false, false),
        Some(f) => {
            let card_over_budget = f.used > f.budget;
            let card_over_target = card_over_budget || f.used > f.target();
            (card_over_target, card_over_budget, f.pressure_near_target())
        }
    }
}

/// Steps the pressure once for the title's frame `frame`, as the frame
/// begins (`crate::frame`), by the streamed pool's refusals
/// (`crate::pager::pressure_sample`) and the last look's state derived from
/// [`figures`]. A second call for the same frame does nothing.
pub(crate) fn pressure_tick(frame: u64) {
    pressure_tick_with(
        pressure_on(),
        frame,
        &PRESSURE_FRAME,
        &PRESSURE,
        &PRESSURE_LEVEL,
        crate::pager::pressure_sample,
        || pressure_look(figures()),
    );
}

fn pressure_tick_with(
    enabled: bool,
    frame: u64,
    last_frame: &AtomicU64,
    pressure: &Mutex<(Pressure, u64)>,
    level_out: &std::sync::atomic::AtomicU32,
    sample_refused: impl FnOnce() -> Option<u64>,
    sample_state: impl FnOnce() -> (bool, bool, bool),
) {
    if !enabled {
        return;
    }
    let last = last_frame.load(Relaxed);
    if last == frame || last_frame.compare_exchange(last, frame, Relaxed, Relaxed).is_err() {
        return;
    }
    let Ok(mut g) = pressure.try_lock() else { return };
    let Some(refused_total) = sample_refused() else { return };
    let (p, seen) = &mut *g;
    let refused = refusals_since(seen, refused_total);
    let (card_over_target, card_over_budget, card_near_target) = sample_state();
    let prev_level = p.level;
    if let Some(level) = p.step(Sample { refused, card_over_target, card_over_budget, card_near_target }) {
        level_out.store(level, Relaxed);
        if level > prev_level {
            tracing::info!(
                level,
                refused,
                card_over_target,
                card_over_budget,
                "card memory: far streamed textures thinned to pressure level {level} of {MOST_PRESSURE}; the nearest keep \
                 their detail longest"
            );
        }
    }
}

fn refusals_since(seen: &mut u64, total: u64) -> u64 {
    let refused = total.saturating_sub(*seen);
    *seen = (*seen).max(total);
    refused
}

/// Free bytes inside the streamed textures' retained heaps (`texheap::bytes`).
pub(crate) fn pool_free_bytes() -> u64 {
    crate::texheap::bytes().map_or(0, |[heaps, taken]| heaps.saturating_sub(taken))
}

/// Room available to streaming without deadlocking at `0 MB` when the budget
/// headroom is exhausted while retained texture heaps still hold free space
/// (`pool_free`). Ported from larpcity/larp e7b350ea.
pub(crate) fn stream_room(figures: Option<Figures>, pool_free: u64) -> Option<u64> {
    let f = usable_figures(figures)?;
    Some(f.target().saturating_sub(f.used).saturating_add(pool_free))
}

#[cfg(test)]
fn stream_room_with(figures: Option<Figures>, pool_free: u64, guard: bool) -> Option<u64> {
    let f = usable_figures_when(figures, guard)?;
    Some(f.target().saturating_sub(f.used).saturating_add(pool_free))
}

#[allow(dead_code)]
pub(crate) fn stream_room_now() -> Option<u64> {
    stream_room(figures(), pool_free_bytes())
}

/// Whether the streamed textures' heaps may grow by `bytes`: the use, with
/// what those heaps grew by since the frame's look, stays at or under the
/// target. With no figures, they may.
pub(crate) fn may_grow(bytes: u64) -> bool {
    may_grow_after(
        look(),
        crate::texheap::bytes().map(|[heaps, _]| heaps),
        bytes,
    )
}

/// [`may_grow`] given the look (snapshot, heaps' bytes then) and the heaps'
/// bytes now.
fn may_grow_after((snapshot, at_look): (Option<Snapshot>, u64), heaps: Option<u64>, bytes: u64) -> bool {
    may_grow_with((snapshot, at_look), heaps, bytes, zero_budget_ignored())
}

/// [`may_grow_after`] with the guard passed in; on sums in `u128` so no figure
/// can wrap, off keeps the old wrapping arithmetic exactly.
fn may_grow_with(
    (snapshot, at_look): (Option<Snapshot>, u64),
    heaps: Option<u64>,
    bytes: u64,
    guard: bool,
) -> bool {
    let Some(snapshot) = usable_snapshot_when(snapshot, guard) else {
        return true;
    };
    let f = snapshot.local;
    let grown = heaps.map_or(0, |heaps| heaps.saturating_sub(at_look));
    if guard {
        u128::from(f.used) + u128::from(grown) + u128::from(bytes) <= u128::from(f.target())
    } else {
        f.used + grown + bytes <= f.target()
    }
}

/// Whether a copy of title memory of `bytes` may be made in the card's
/// memory instead of the PC's (`crate::shadow`): with it the use stays
/// under four fifths of the budget. Copies are made as the world loads,
/// before its textures and targets are on the card: the fifth is theirs.
/// With no figures, it may. What was allowed since the frame's look is
/// counted with the use: a load makes many copies between two looks.
pub(crate) fn may_place(bytes: u64) -> bool {
    let Some(s) = snapshot() else { return true };
    let may = placement_allows(s, PLACED_SINCE.load(Relaxed), bytes);
    if may {
        PLACED_SINCE.fetch_add(bytes, Relaxed);
    }
    may
}

/// Whether a copy of bytes fits under the placement cap when placed_since
/// bytes were already allowed since the look: the normal four fifths of the
/// local budget, or three quarters of it once the use before this request
/// has reached that mark under tight shared memory, less FG headroom when
/// frame generation is active (`Snapshot::placement_cap`).
fn placement_allows(snapshot: Snapshot, placed_since: u64, bytes: u64) -> bool {
    let used_before = snapshot.local.used.saturating_add(placed_since);
    used_before.saturating_add(bytes) <= snapshot.placement_cap_with(used_before, fg_active(), upscaler_room_asked())
}

/// Whether the host copies of the title's alias pool share memory as the
/// title's resources share pages (`crate::poolheap`): explicit
/// `LARP_ALIAS_SHARE=1` turns it on, `0`/`off` keeps it off; unset stays
/// off by default on Causeway unless a size/pressure `shares_by_need` safety
/// valve trips (`BY_NEED`).
pub fn share_pool() -> bool {
    if let Some(asked) = share_asked() {
        return asked;
    }
    BY_NEED.get().is_some()
}

/// Only `LARP_ALIAS_SHARE=1` turns alias-pool sharing on explicitly.
#[cfg(test)]
fn parse_share_pool(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim() == "1")
}

fn parse_alias_share_override(value: Option<&std::ffi::OsStr>) -> Option<bool> {
    match value.and_then(|v| v.to_str()).map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("1" | "true" | "on" | "yes") => Some(true),
        Some("0" | "false" | "off" | "no") => Some(false),
        _ => None,
    }
}

fn share_asked() -> Option<bool> {
    static ASKED: OnceLock<Option<bool>> = OnceLock::new();
    *ASKED.get_or_init(|| parse_alias_share_override(std::env::var_os("LARP_ALIAS_SHARE").as_deref()))
}

static BY_NEED: OnceLock<&'static str> = OnceLock::new();

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ShareNeed {
    Size,
    Headroom,
    WorldReserve,
}

impl ShareNeed {
    pub(crate) fn why(self) -> &'static str {
        match self {
            Self::Size => "unshared members exceed their share of the local budget",
            Self::Headroom => "unshared members leave too little local budget headroom",
            Self::WorldReserve => "unshared members leave less than 3 GiB for world data",
        }
    }
}

fn by_need_budget(native_auto: bool, budget: u64) -> bool {
    native_auto && budget < SHARE_BY_NEED_UNDER
}

/// LMB v0.8.1 alias-pool safety valve: on native Windows cards under 16 GiB
/// without an explicit override, stay unshared below 85% when Beer RR raw
/// mode is armed, and automatically fall back to sharing past 85% budget
/// (`Headroom`) or when `<9 GiB` leaves under 3 GiB for world data.
pub(crate) fn shares_by_need(
    native_auto: bool,
    budget: u64,
    own: u64,
    non_alias_local: u64,
    raw_title_armed: bool,
) -> Option<ShareNeed> {
    if !by_need_budget(native_auto, budget) {
        return None;
    }
    if !raw_title_armed && own > budget * SHARE_OVER / 100 {
        return Some(ShareNeed::Size);
    }
    let total = own.saturating_add(non_alias_local);
    if total > budget * 85 / 100 {
        return Some(ShareNeed::Headroom);
    }
    if budget < 9 << 30 && total.saturating_add(3 << 30) > budget {
        return Some(ShareNeed::WorldReserve);
    }
    None
}

pub(crate) fn share_pool_of(own: u64, figures: Option<Figures>, non_alias_local: u64) -> Option<&'static str> {
    if let Some(asked) = share_asked() {
        return asked.then_some("LARP_ALIAS_SHARE");
    }
    if let Some(&why) = BY_NEED.get() {
        return Some(why);
    }
    let need = shares_by_need(
        !crate::host::on_wine(),
        figures?.budget,
        own,
        non_alias_local,
        crate::rrraw::replaces_hit(),
    )?;
    let why = need.why();
    Some(if need == ShareNeed::Size { *BY_NEED.get_or_init(|| why) } else { why })
}

/// The budget under which the alias pool's host copies shared memory before
/// sharing became opt-in ([`share_pool`]).
#[allow(dead_code)]
const SHARE_UNDER: u64 = 10 << 30;
/// The percentage of the budget past which the members of the alias pool
/// share memory on a constrained native Windows card ([`shares_by_need`]).
const SHARE_OVER: u64 = 20;
/// The budget from which the alias pool no longer shares by what it needs
/// ([`shares_by_need`]): 16 GB cards have budgets under this line.
const SHARE_BY_NEED_UNDER: u64 = 16 << 30;

/// `LARP_MID_TIER_COMPACT` (default ON unless `0`/`off`/`false`/`no`):
/// enables 32 MiB texture heaps and live heap compaction on `< 16 GiB` cards
/// (including RTX 5070 Ti 15,995 MiB).
fn parse_mid_tier(value: Option<&std::ffi::OsStr>) -> bool {
    match value.and_then(|v| v.to_str()) {
        Some(v) => !matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "0" | "off" | "false" | "no"
        ),
        None => true,
    }
}

pub(crate) fn mid_tier() -> bool {
    static ON: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| parse_mid_tier(std::env::var_os("LARP_MID_TIER_COMPACT").as_deref()));
    *ON
}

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
    let Some(snapshot) = snapshot() else {
        return "; the card's budget: the system reports no figures, so nothing is bounded".to_owned();
    };
    let f = snapshot.local;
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
    let mut text = format_budget_line(
        snapshot,
        &classes,
        &heaps,
        c,
        crate::pager::stream_8gb_headroom(),
        nonlocal_pressure(),
    );
    text.push_str(&trim::summary_line());
    text.push_str(&commit::summary_line());
    text
}

/// The budget part of line: the local target against the use, then the
/// counts. With show_non_local the shared segment's sample from the same
/// look is said too; without it the line is the old one exactly.
fn format_budget_line(
    snapshot: Snapshot,
    classes: &str,
    heaps: &str,
    c: [u64; COUNTS],
    split: bool,
    show_non_local: bool,
) -> String {
    let f = snapshot.local;
    let mb = |b: u64| b >> 20;
    let mut text = format!(
        "; the card's budget: target {} of a budget of {}{}, the use {} it by {}; by class: {classes} (what no pool names \
         is with the required){heaps}; {}",
        mb(f.target()),
        mb(f.budget),
        if f.budget < f.system { " (--card-budget)" } else { "" },
        if f.used > f.target() { "over" } else { "under" },
        mb(f.used.abs_diff(f.target())),
        since_line(&c, split),
    );
    if show_non_local {
        text.push_str(&format!(
            "; non-local memory: {} MB in use of {} MB",
            mb(snapshot.non_local_used),
            mb(snapshot.non_local_budget),
        ));
    }
    text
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

    #[test]
    fn paging_needs_a_real_limit_and_very_little_free_space() {
        let card = Figures { used: 11744 << 20, budget: 13000 << 20, system: 12000 << 20 };
        assert!(paging_tight(card));
        assert!(paging_tight(Figures { used: card.system, ..card }));
        assert!(!paging_tight(Figures { used: card.used - 1, ..card }));
        assert!(paging_tight(Figures { budget: 11000 << 20, ..card }));
        assert!(!paging_tight(Figures { budget: 0, ..card }));
        assert!(!paging_tight(Figures { system: 0, ..card }));
        assert!(!paging_tight(Figures { used: 0, system: 1, ..card }));
    }

    #[test]
    fn optional_retention_obeys_the_raw_windows_limit_even_with_budget_fit() {
        let f = Figures { used: 13441 << 20, system: 13264 << 20, budget: 13824 << 20 };
        assert!(f.used < f.budget);
        assert!(should_relieve(true, Some(f)));
        assert!(should_relieve(true, Some(Figures { used: f.system, ..f })));
        assert!(!should_relieve(true, Some(Figures { used: f.system - 1, ..f })));
        assert!(!should_relieve(true, Some(Figures { system: 0, ..f })));
        assert!(!should_relieve(true, None));
        assert!(!should_relieve(false, Some(f)));
    }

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

#[cfg(test)]
mod nonlocal_tests {
    use super::*;

    const GB: u64 = 1 << 30;
    const MB: u64 = 1 << 20;

    fn sample(budget: u64, used: u64, shared_budget: u64, shared_used: u64) -> Snapshot {
        Snapshot::from_video_memory_with(
            [budget, used, shared_budget, shared_used],
            0,
            Some(false),
            true,
            true,
            0,
        )
    }

    fn local_sample(budget: u64, used: u64) -> Snapshot {
        sample(budget, used, 0, 0)
    }

    #[test]
    fn nonlocal_pressure_is_on_unless_zero_or_off() {
        assert!(parse_nonlocal_pressure(None));
        assert!(parse_nonlocal_pressure(Some("1")));
        assert!(!parse_nonlocal_pressure(Some("0")));
        assert!(!parse_nonlocal_pressure(Some("off")));
        assert!(!parse_nonlocal_pressure(Some(" OFF ")));
    }

    #[test]
    fn a_sample_preserves_both_segments_and_applies_the_asked_budget() {
        let s = Snapshot::from_video_memory_with(
            [12 * GB, 6 * GB, 10 * GB, 9 * GB],
            8 * GB,
            Some(false),
            true,
            true,
            0,
        );
        assert_eq!(
            (s.local.system, s.local.budget, s.local.used),
            (12 * GB, 8 * GB, 6 * GB)
        );
        assert_eq!((s.non_local_budget, s.non_local_used), (10 * GB, 9 * GB));
        assert_eq!(s.local.target(), 7680 * MB);
    }

    #[test]
    fn tight_shared_memory_allows_one_placement_across_three_quarters() {
        let s = sample(8 * GB, 5632 * MB, 1000 * MB, 950 * MB);
        assert!(!s.spill_pressure(), "below 75% local: no spill yet");
        assert!(
            !placement_allows(s, 0, GB),
            "6.5 GiB exceeds the normal 80% limit"
        );
        assert!(placement_allows(s, 0, 640 * MB), "6.125 GiB fits under 80%");
        assert!(
            !placement_allows(s, 640 * MB, 1),
            "the previous placement already crossed 75%"
        );
    }

    #[test]
    fn at_three_quarters_local_tight_shared_memory_caps_at_three_quarters() {
        let s = sample(8 * GB, 6 * GB, 1000 * MB, 950 * MB);
        assert!(s.spill_pressure());
        assert!(
            s.is_pressed(),
            "pressed although local use is under the near mark"
        );
        assert!(!near_budget(&s.local));
        assert_eq!(s.placement_cap(6 * GB), 6 * GB);
        assert!(!placement_allows(s, 0, 1));
        assert!(!placement_allows(s, 0, 32 * MB));
    }

    #[test]
    fn one_byte_below_three_quarters_keeps_the_normal_room() {
        for (budget, used) in [(8 * GB, 6 * GB - 1), (8 * GB + 1, 6 * GB)] {
            let s = sample(budget, used, GB, GB);
            assert!(!s.spill_pressure(), "budget {budget} used {used}");
            assert_eq!(s.placement_cap(used), budget / 10 * 8);
            assert!(placement_allows(s, 0, 1));
            let to_threshold = (budget - budget / 4) - used;
            assert!(
                !placement_allows(s, to_threshold, 1),
                "at 75% the cap is 75%"
            );
        }
    }

    #[test]
    fn tight_shared_memory_needs_95_percent_a_discrete_adapter_and_the_switch() {
        let cases: [(u64, u64, u64, Option<bool>, bool); 6] = [
            (6 * GB, 1000 * MB, 950 * MB - 1, Some(false), true),
            (6 * GB, 0, u64::MAX, Some(false), true),
            (6 * GB, 1000 * MB, 1100 * MB, Some(true), true),
            (6 * GB, 1000 * MB, 1100 * MB, None, true),
            (6 * GB, 1000 * MB, 1100 * MB, Some(false), false),
            (4 * GB, 1000 * MB, 1100 * MB, Some(false), true),
        ];
        for (used, shared_budget, shared_used, uma, enabled) in cases {
            let s = Snapshot::from_video_memory_with(
                [8 * GB, used, shared_budget, shared_used],
                0,
                uma,
                enabled,
                true,
                0,
            );
            assert!(!s.spill_pressure(), "{s:?}");
            assert!(!s.is_pressed(), "{s:?}");
            assert_eq!(s.placement_cap(used), 8 * GB / 10 * 8);
            assert!(placement_allows(s, 0, 32 * MB), "{s:?}");
        }
    }

    #[test]
    fn local_near_budget_alone_still_presses() {
        assert!(!local_sample(8 * GB, 6 * GB).is_pressed());
        assert!(local_sample(8 * GB, 8 * GB / 100 * 90).is_pressed());
        assert!(local_sample(8 * GB, 8 * GB).is_pressed());
    }

    #[test]
    fn the_budget_line_says_both_segments_only_when_asked() {
        let s = Snapshot::from_video_memory_with(
            [12 * GB, 6 * GB, 10 * GB, 9 * GB],
            8 * GB,
            Some(false),
            true,
            true,
            0,
        );
        let counts = [17, 4, 5, 6 * MB, 7, 8, 19, 10, 11 * MB, 12, 13 * MB];
        let on = format_budget_line(s, "cache 0", "; heaps", counts, true, true);
        let off = format_budget_line(s, "cache 0", "; heaps", counts, true, false);
        assert!(
            on.contains(
                "target 7680 of a budget of 8192 (--card-budget), the use under it by 1536"
            ),
            "{on}"
        );
        assert!(
            on.contains(
                "5 kept textures dropped for it (6 MB) and 12 for the kept side's ceiling (13 MB)"
            ),
            "{on}"
        );
        assert_eq!(
            on,
            format!("{off}; non-local memory: 9216 MB in use of 10240 MB")
        );
        assert!(off.ends_with("11 MB less than at 64 KiB"), "{off}");
    }

    #[test]
    fn budget_fit_adds_up_to_a_thirty_second_and_keeps_asked_lower() {
        const MIB: u64 = 1 << 20;
        assert_eq!(fitted_budget_with(5152 * MIB, false, 768 * MIB), 5152 * MIB + 483 * MIB);
        // 12 GiB+ cards never inflate planning budget above DXGI's real limit.
        assert_eq!(fitted_budget_with(12288 * MIB, false, 768 * MIB), 12288 * MIB);
        assert_eq!(fitted_budget_with(13139 * MIB, false, 768 * MIB), 13139 * MIB);
        assert_eq!(fitted_budget_with(5152 * MIB, true, 768 * MIB), 5152 * MIB);
        assert_eq!(fitted_budget_with(MIB, false, 768 * MIB), MIB);
        assert_eq!(fitted_budget_with(0, false, 768 * MIB), 0);
        assert_eq!(budget_of_with(5152 * MIB, 0, false, 768 * MIB), 5635 * MIB);
        assert_eq!(budget_of_with(5152 * MIB, 4800 * MIB, false, 768 * MIB), 4800 * MIB);
        for off in ["0", "off", " OFF "] {
            assert!(parse_fit_off(Some(off)), "{off}");
        }
        for on in [None, Some(""), Some("1"), Some("on"), Some("anything")] {
            assert!(!parse_fit_off(on), "{on:?}");
        }
        // The system figure is kept and never inflated on a 12 GiB card.
        let s = Snapshot::from_video_memory_with(
            [12 * GB, 6 * GB, 0, 0],
            0,
            Some(false),
            true,
            false,
            768 * MB,
        );
        assert_eq!((s.local.budget, s.local.system), (12 * GB, 12 * GB));
        assert_eq!(s.local.target(), 12 * GB - (12 * GB) / 16);
        let asked = Snapshot::from_video_memory_with(
            [12 * GB, 6 * GB, 0, 0],
            8 * GB,
            Some(false),
            true,
            false,
            768 * MB,
        );
        assert_eq!(asked.local.budget, 8 * GB);
    }

    #[test]
    fn upscaler_room_reserves_fg_headroom_under_placement_cap() {
        let s = sample(14 * GB, 10 * GB, 0, 0);
        let base_cap = 14 * GB / 10 * 8;
        assert_eq!(s.placement_cap_with(10 * GB, false, None), base_cap);
        assert_eq!(s.placement_cap_with(10 * GB, true, None), base_cap - UPSCALER_ROOM);
        // Cards >= 16 GiB default to 0 headroom unless explicitly asked.
        let big = sample(24 * GB, 10 * GB, 0, 0);
        let big_cap = 24 * GB / 10 * 8;
        assert_eq!(big.placement_cap_with(10 * GB, true, None), big_cap);
        assert_eq!(big.placement_cap_with(10 * GB, true, Some(256 * MB)), big_cap - 256 * MB);
        assert_eq!(parse_upscaler_room_mb(Some(std::ffi::OsStr::new(" 512 "))), Some(512 * MB));
        assert_eq!(parse_upscaler_room_mb(Some(std::ffi::OsStr::new("bad"))), None);
    }

    #[test]
    fn shares_by_need_protects_rr_under_85_and_shares_past_it() {
        let b14 = 14 * GB;
        // Raw title armed below 85%: stays unshared even if own > 20%.
        assert_eq!(shares_by_need(true, b14, 4 * GB, 4 * GB, true), None);
        // Raw title NOT armed and own > 20%: Size.
        assert_eq!(shares_by_need(true, b14, 4 * GB, 4 * GB, false), Some(ShareNeed::Size));
        // Past 85% total: Headroom even when raw title is armed!
        assert_eq!(shares_by_need(true, b14, 4 * GB, 9 * GB, true), Some(ShareNeed::Headroom));
        // Under 9 GiB leaving < 3 GiB for world data: WorldReserve.
        assert_eq!(shares_by_need(true, 8 * GB, 2 * GB, 3500 * MB, true), Some(ShareNeed::WorldReserve));
        // >= 16 GiB or non-auto: never shares by need.
        assert_eq!(shares_by_need(true, 16 * GB, 15 * GB, 0, false), None);
        assert_eq!(shares_by_need(false, b14, 13 * GB, 0, false), None);
    }

    #[test]
    fn zero_budget_fit_stays_zero() {
        let s = Snapshot::from_video_memory_with([0, 0, 0, 0], 0, Some(false), true, false, 768 * MB);
        assert_eq!(s.local.budget, 0);
        assert!(usable_snapshot_when(Some(s), true).is_none());
    }
}

#[cfg(test)]
mod zero_budget_tests {
    use super::*;

    const GB: u64 = 1 << 30;
    const MB: u64 = 1 << 20;

    fn snapshot(budget: u64, used: u64) -> Snapshot {
        Snapshot::from_video_memory_with([budget, used, 0, 0], 0, Some(false), true, true, 0)
    }

    /// A zero DXGI budget is no card figures for pressure when the guard is
    /// on; off keeps the old zero-target behaviour (the rollback switch).
    #[test]
    fn zero_budget_gives_no_pressure_figures() {
        let invalid = Figures { budget: 0, system: 0, used: 6 * GB };
        assert!(usable_figures_when(Some(invalid), true).is_none());
        assert!(usable_figures_when(None, true).is_none());
        assert!(usable_figures_when(Some(invalid), false).is_some());
        let valid = Figures { budget: 3 * GB, system: 3 * GB, ..invalid };
        assert!(usable_figures_when(Some(valid), true).is_some_and(|f| f.used > f.target()));
        // Zero-budget snapshots filtered too; valid ones kept.
        let zero = snapshot(0, 6 * GB);
        assert!(usable_snapshot_when(Some(zero), true).is_none());
        assert!(usable_snapshot_when(Some(zero), false).is_some());
        assert!(usable_snapshot_when(Some(snapshot(8 * GB, 6 * GB)), true).is_some());
        // near_budget does not read a zero budget as always near.
        assert!(!near_budget_with(&invalid, true));
        assert!(near_budget_with(&invalid, false));
        assert!(near_budget_with(&valid, true));
    }

    /// A zero budget used to refuse every heap growth (target 0). With the
    /// guard on growth is allowed; real budgets still bound it; the sum is
    /// wide enough not to wrap.
    #[test]
    fn stream_room_counts_retained_texture_heap_free_space() {
        const MB: u64 = 1 << 20;
        let full = Figures { budget: 8192 * MB, system: 8192 * MB, used: 8192 * MB };
        assert_eq!(full.target().saturating_sub(full.used), 0);
        // Without pool_free it reads as 0 MB; with retained free space it never deadlocks.
        assert_eq!(stream_room_with(Some(full), 0, true), Some(0));
        assert_eq!(stream_room_with(Some(full), 256 * MB, true), Some(256 * MB));
        // Below target adds both budget headroom and retained heap free space.
        let roomy = Figures { budget: 8192 * MB, system: 8192 * MB, used: 7000 * MB };
        assert_eq!(
            stream_room_with(Some(roomy), 128 * MB, true),
            Some(roomy.target() - roomy.used + 128 * MB)
        );
        // Zero-budget guard reports None rather than deadlocking at 0.
        let zero = Figures { budget: 0, system: 0, used: 6000 * MB };
        assert_eq!(stream_room_with(Some(zero), 128 * MB, true), None);
        assert_eq!(stream_room_with(None, 128 * MB, true), None);
    }

    #[test]
    fn zero_budget_allows_heap_growth_and_never_wraps() {
        let at_look = GB;
        let grown = 64 * MB;
        let heaps = Some(at_look + grown);
        let zero = snapshot(0, 6 * GB);
        assert!(may_grow_with((Some(zero), at_look), heaps, GB, true));
        assert!(!may_grow_with((Some(zero), at_look), heaps, GB, false));
        let f = snapshot(8 * GB, 6 * GB);
        let room = f.local.target() - f.local.used;
        assert!(may_grow_with((Some(f), at_look), heaps, room - grown, true));
        assert!(!may_grow_with((Some(f), at_look), heaps, room - grown + 1, true));
        assert!(may_grow_with((Some(f), at_look), heaps, room - grown, false));
        assert!(!may_grow_with((Some(f), at_look), heaps, room - grown + 1, false));
        assert!(may_grow_with((None, at_look), heaps, u64::MAX, true));
        let huge = snapshot(u64::MAX, u64::MAX - 1);
        assert!(!may_grow_with((Some(huge), 0), Some(u64::MAX), u64::MAX, true));
    }
}

#[cfg(test)]
mod cold_pipelines_tests {
    use super::{COLD_PIPELINES_CARD, COLD_PIPELINES_NO_POOL_MILLI, Figures, cold_pipelines_wanted_for};

    const GIB: u64 = 1 << 30;

    #[test]
    fn cold_pipelines_go_only_under_pressure_or_with_no_pool_past_its_share_on_small_cards() {
        let small = Figures { budget: 7 * GIB, system: 7 * GIB, used: 6 * GIB };
        let roomy = Figures { budget: 15 * GIB, system: 15 * GIB, used: 12 * GIB };
        let share = |f: Figures| f.budget / 1000 * COLD_PIPELINES_NO_POOL_MILLI;
        // No pressure, what no pool names under its share: never.
        assert!(!cold_pipelines_wanted_for(false, small, small.used - share(small) + (1 << 20)));
        assert!(!cold_pipelines_wanted_for(false, small, small.used));
        // A 16 GB card at pressure level 0 keeps them whatever no pool names.
        assert!(!cold_pipelines_wanted_for(false, roomy, 0));
        // Pressure: any card.
        for f in [small, roomy] {
            assert!(cold_pipelines_wanted_for(true, f, f.used));
        }
        // What no pool names past 30% of a small card's budget.
        assert!(cold_pipelines_wanted_for(false, small, small.used - share(small) - (1 << 20)));
        let twelve = Figures { budget: COLD_PIPELINES_CARD, system: COLD_PIPELINES_CARD, used: 11 * GIB };
        assert!(cold_pipelines_wanted_for(false, twelve, twelve.used - share(twelve) - (1 << 20)));
        let over = Figures { budget: COLD_PIPELINES_CARD + 1, ..twelve };
        assert!(!cold_pipelines_wanted_for(false, over, 0));
        // No usable budget: never.
        assert!(!cold_pipelines_wanted_for(true, Figures { budget: 0, system: 0, used: GIB }, 0));
    }
}

#[cfg(test)]
mod pressure_tests {
    use std::ffi::OsStr;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};

    use super::{
        BOUNCE_FRAMES, CARD_OVER_MOST, Figures, LOWER_FRAMES, MOST_BOUNCES, MOST_PRESSURE, PRESSURE_HYSTERESIS_BUDGET,
        Pressure, RAISE_FRAMES, Sample, adaptive_drop, band_drop_with, parse_pressure, pressure_look,
        pressure_tick_with, refusals_since,
    };

    const GIB: u64 = 1 << 30;
    const PRESSED: Sample = Sample { refused: 1000, card_over_target: false, card_over_budget: false, card_near_target: false };
    const CALM: Sample = Sample { refused: 0, card_over_target: false, card_over_budget: false, card_near_target: false };
    const NEAR: Sample = Sample { refused: 0, card_over_target: false, card_over_budget: false, card_near_target: true };
    const OVER_TARGET: Sample = Sample { refused: 0, card_over_target: true, card_over_budget: false, card_near_target: true };
    const OVER_BUDGET: Sample = Sample { refused: 0, card_over_target: true, card_over_budget: true, card_near_target: true };

    fn run(p: &mut Pressure, s: Sample, frames: u32) -> Vec<u32> {
        (0..frames).filter_map(|_| p.step(s)).collect()
    }

    fn card(budget: u64, used: u64) -> Figures {
        Figures { budget, system: budget, used }
    }

    #[test]
    fn far_bands_are_thinned_first_and_the_nearest_last() {
        for level in 0..=MOST_PRESSURE {
            for band in 0..3 {
                assert!(adaptive_drop(level, band) >= adaptive_drop(level, band + 1), "level {level} band {band}");
            }
            if level < MOST_PRESSURE {
                for band in 0..=3 {
                    assert!(adaptive_drop(level, band) <= adaptive_drop(level + 1, band));
                }
            }
        }
        let table: Vec<Vec<u32>> =
            (0..=MOST_PRESSURE).map(|level| (0..=3).map(|band| adaptive_drop(level, band)).collect()).collect();
        assert_eq!(table, [[0, 0, 0, 0], [1, 1, 0, 0], [1, 1, 1, 0], [2, 2, 1, 1], [2, 2, 2, 2]]);
    }

    #[test]
    fn the_band_drop_is_the_players_detail_or_the_pressures_where_larger() {
        for user in 0..=2 {
            for band in 0..=3 {
                assert_eq!(band_drop_with(user, 0, band), user, "level 0 keeps the player's detail");
            }
        }
        assert_eq!((0..=3).map(|b| band_drop_with(0, 1, b)).collect::<Vec<_>>(), [1, 1, 0, 0]);
        assert_eq!((0..=3).map(|b| band_drop_with(1, 1, b)).collect::<Vec<_>>(), [1, 1, 1, 1]);
        assert_eq!((0..=3).map(|b| band_drop_with(1, 3, b)).collect::<Vec<_>>(), [2, 2, 1, 1]);
        assert_eq!((0..=3).map(|b| band_drop_with(2, 2, b)).collect::<Vec<_>>(), [2, 2, 2, 2]);
    }

    #[test]
    fn the_pressure_switch_is_on_unless_turned_off() {
        for on in [None, Some(""), Some("1"), Some("on"), Some("yes"), Some("junk")] {
            assert!(parse_pressure(on.map(OsStr::new)), "{on:?}");
        }
        for off in ["0", "off", "false", "no", " OFF ", "False", "NO"] {
            assert!(!parse_pressure(Some(OsStr::new(off))), "{off:?}");
        }
    }

    #[test]
    fn a_card_with_room_is_never_thinned() {
        let mut p = Pressure::default();
        assert!(run(&mut p, CALM, 100_000).is_empty());
        assert_eq!(p.level, 0);
    }

    #[test]
    fn refusals_raise_fast_to_the_card_over_most_and_calm_lowers_slowly() {
        let mut p = Pressure::default();
        assert!(run(&mut p, PRESSED, RAISE_FRAMES - 1).is_empty());
        assert_eq!(run(&mut p, PRESSED, 1), [1]);
        assert_eq!(run(&mut p, PRESSED, 1_000_000), [CARD_OVER_MOST]);
        assert_eq!(p.level, CARD_OVER_MOST);
        assert!(run(&mut p, CALM, LOWER_FRAMES - 1).is_empty());
        assert_eq!(run(&mut p, CALM, 1), [1]);
        assert_eq!(run(&mut p, CALM, LOWER_FRAMES), [0]);
        assert!(run(&mut p, CALM, 100_000).is_empty());
        assert_eq!(p.level, 0);
    }

    #[test]
    fn refusals_on_a_card_with_room_keep_the_nearest_band_whole() {
        let mut p = Pressure::default();
        let levels = run(&mut p, PRESSED, 1_000_000);
        assert!(levels.iter().all(|&l| l <= CARD_OVER_MOST));
        assert_eq!(p.level, 2);
        assert_eq!((0..=3).map(|b| adaptive_drop(p.level, b)).collect::<Vec<_>>(), [1, 1, 1, 0]);
        let hot_over_target = Sample { refused: 5, ..OVER_TARGET };
        assert!(run(&mut p, hot_over_target, 1_000_000).is_empty());
        assert_eq!(p.level, CARD_OVER_MOST);
    }

    #[test]
    fn only_the_use_past_the_budget_thins_the_nearest_band() {
        let mut p = Pressure::default();
        assert_eq!(run(&mut p, PRESSED, RAISE_FRAMES * 2), [1, 2]);
        let hot_over_budget = Sample { refused: 5, ..OVER_BUDGET };
        assert_eq!(run(&mut p, hot_over_budget, RAISE_FRAMES * 2), [3, 4]);
        assert!(run(&mut p, hot_over_budget, 10_000).is_empty());
        assert_eq!((0..=3).map(|b| adaptive_drop(p.level, b)).collect::<Vec<_>>(), [2, 2, 2, 2]);
        assert_eq!(run(&mut p, PRESSED, 1_000_000), [3, 2]);
        assert_eq!(p.level, CARD_OVER_MOST);
        assert_eq!(run(&mut p, CALM, 1_000_000), [1, 0]);
    }

    #[test]
    fn a_pressed_frame_restarts_the_count_of_calm_and_hot_frames() {
        let mut p = Pressure::default();
        for _ in 0..100 {
            assert!(run(&mut p, PRESSED, RAISE_FRAMES - 1).is_empty());
            assert!(run(&mut p, CALM, 1).is_empty());
        }
        assert_eq!(p.level, 0);
    }

    #[test]
    fn the_card_past_its_target_thins_far_bands_only_and_holds() {
        let mut p = Pressure::default();
        assert_eq!(run(&mut p, OVER_TARGET, 100_000), (1..=CARD_OVER_MOST).collect::<Vec<_>>());
        assert_eq!(run(&mut p, OVER_BUDGET, RAISE_FRAMES * 2), [3, 4]);
        let levels = run(&mut p, OVER_TARGET, 1_000_000);
        assert_eq!(levels, [3, CARD_OVER_MOST]);
        assert_eq!(run(&mut p, CALM, 1_000_000).last(), Some(&0));
    }

    #[test]
    fn the_card_past_its_budget_steps_to_the_most_and_recovers() {
        let mut p = Pressure::default();
        assert_eq!(run(&mut p, OVER_BUDGET, RAISE_FRAMES * MOST_PRESSURE), [1, 2, 3, 4]);
        assert!(run(&mut p, OVER_BUDGET, 10_000).is_empty());
        assert_eq!(run(&mut p, OVER_TARGET, 1_000_000).last(), Some(&CARD_OVER_MOST));
        assert_eq!(run(&mut p, CALM, 1_000_000).last(), Some(&0));
        assert_eq!(p.level, 0);
    }

    #[test]
    fn a_lowering_undone_soon_after_asks_for_a_longer_calm() {
        let mut p = Pressure::default();
        run(&mut p, PRESSED, RAISE_FRAMES * 2);
        assert_eq!(p.level, 2);
        for bounce in 1..=MOST_BOUNCES + 2 {
            let calm = LOWER_FRAMES << p.bounces;
            assert!(run(&mut p, CALM, calm - 1).is_empty());
            assert_eq!(run(&mut p, CALM, 1), [1]);
            assert_eq!(run(&mut p, PRESSED, RAISE_FRAMES), [2]);
            assert_eq!(p.bounces, bounce.min(MOST_BOUNCES));
        }
        assert!(run(&mut p, CALM, (LOWER_FRAMES << MOST_BOUNCES) - 1).is_empty());
        assert_eq!(run(&mut p, CALM, 1), [1]);
        assert_eq!(run(&mut p, CALM, 1_000_000), [0]);
        assert_eq!(p.bounces, MOST_BOUNCES - 1);
    }

    #[test]
    fn a_raise_long_after_a_lowering_is_no_bounce() {
        let mut p = Pressure::default();
        run(&mut p, PRESSED, RAISE_FRAMES * 2);
        assert_eq!(run(&mut p, CALM, LOWER_FRAMES), [1]);
        assert!(run(&mut p, NEAR, BOUNCE_FRAMES).is_empty());
        assert_eq!(run(&mut p, PRESSED, RAISE_FRAMES), [2]);
        assert_eq!(p.bounces, 0);
    }

    #[test]
    fn an_8_gib_card_within_the_reserve_holds_the_level() {
        let f = card(8 * GIB, 7 * GIB);
        assert!(f.used.saturating_add(f.reserve()) >= f.target() && f.used < f.target());
        let near = Sample { card_near_target: f.pressure_near_target(), ..CALM };
        let mut p = Pressure::default();
        assert!(run(&mut p, near, 100_000).is_empty());
        assert_eq!(p.level, 0);
        assert_eq!(run(&mut p, PRESSED, RAISE_FRAMES * 2), [1, 2]);
        assert!(run(&mut p, near, 100_000).is_empty());
        assert_eq!(p.level, CARD_OVER_MOST);
        assert!(run(&mut p, CALM, LOWER_FRAMES - 1).is_empty());
        assert!(run(&mut p, near, 1).is_empty());
        assert!(run(&mut p, CALM, LOWER_FRAMES - 1).is_empty());
    }

    #[test]
    fn a_budget_of_at_least_12_gib_recovers_within_the_reserve() {
        assert_eq!(PRESSURE_HYSTERESIS_BUDGET, 12 * GIB);
        for budget in [12 * GIB - 1, 12 * GIB, 16 * GIB] {
            let f = card(budget, 0);
            let f = card(budget, f.target() - f.reserve());
            assert!(f.used.saturating_add(f.reserve()) >= f.target() && f.used < f.target());
            let near = Sample { card_near_target: f.pressure_near_target(), ..CALM };
            let mut p = Pressure::default();
            assert_eq!(run(&mut p, OVER_TARGET, RAISE_FRAMES * 2), [1, 2]);
            assert!(run(&mut p, near, LOWER_FRAMES - 1).is_empty());
            assert_eq!(p.step(near), (budget >= 12 * GIB).then_some(1));
        }
    }

    #[test]
    fn the_use_below_the_reserve_under_the_target_steps_down_one_level_per_calm() {
        let mut p = Pressure::default();
        assert_eq!(run(&mut p, PRESSED, RAISE_FRAMES * 2), [1, 2]);
        assert!(run(&mut p, NEAR, 10_000).is_empty());
        assert!(run(&mut p, CALM, LOWER_FRAMES - 1).is_empty());
        assert_eq!(run(&mut p, CALM, 1), [1]);
        assert!(run(&mut p, CALM, LOWER_FRAMES - 1).is_empty());
        assert_eq!(run(&mut p, CALM, 1), [0]);
        assert_eq!(p.bounces, 0);
        assert!(run(&mut p, CALM, 100_000).is_empty());
    }

    #[test]
    fn the_use_near_the_target_holds_no_level_past_the_card_over_most() {
        let mut p = Pressure::default();
        assert_eq!(run(&mut p, OVER_BUDGET, RAISE_FRAMES * MOST_PRESSURE), [1, 2, 3, 4]);
        assert_eq!(run(&mut p, NEAR, 1_000_000), [3, CARD_OVER_MOST]);
        assert_eq!(p.level, CARD_OVER_MOST);
    }

    #[test]
    fn a_lowering_undone_at_the_bounce_deadline_is_a_bounce() {
        let mut p = Pressure::default();
        assert_eq!(run(&mut p, PRESSED, RAISE_FRAMES), [1]);
        assert_eq!(run(&mut p, CALM, LOWER_FRAMES), [0]);
        assert!(run(&mut p, CALM, BOUNCE_FRAMES - RAISE_FRAMES).is_empty());
        assert_eq!(run(&mut p, PRESSED, RAISE_FRAMES), [1]);
        assert_eq!(p.bounces, 1);
        assert!(run(&mut p, CALM, (LOWER_FRAMES << 1) - 1).is_empty());
        assert_eq!(run(&mut p, CALM, 1), [0]);
    }

    #[test]
    fn the_near_target_flag_is_the_use_within_the_reserve_of_the_target() {
        for budget in [6 * GIB, 10 * GIB] {
            let f = card(budget, 0);
            let edge = f.target() - f.reserve();
            assert!(!card(budget, edge - 1).pressure_near_target());
            assert!(card(budget, edge).pressure_near_target());
            assert!(card(budget, f.target() + 1).pressure_near_target());
        }
        let f = card(16 * GIB, 0);
        assert!(!card(16 * GIB, f.target() + 1).pressure_near_target());
    }

    #[test]
    fn a_stale_refusal_total_never_moves_the_baseline_back_or_counts_twice() {
        let mut seen = 10;
        assert_eq!(refusals_since(&mut seen, 15), 5);
        assert_eq!(seen, 15);
        assert_eq!(refusals_since(&mut seen, 12), 0);
        assert_eq!(seen, 15);
        assert_eq!(refusals_since(&mut seen, 15), 0);
        assert_eq!(refusals_since(&mut seen, 21), 6);
        assert_eq!(seen, 21);
    }

    #[test]
    fn pressure_look_reads_target_budget_and_near_target_from_figures() {
        let budget = 8 * GIB;
        let target = card(budget, 0).target();
        let reserve = card(budget, 0).reserve();
        assert_eq!(pressure_look(None), (false, false, false));
        assert_eq!(pressure_look(Some(card(budget, 0))), (false, false, false));
        assert_eq!(pressure_look(Some(card(budget, target))), (false, false, true));
        assert_eq!(pressure_look(Some(card(budget, target + 1))), (true, false, true));
        assert_eq!(pressure_look(Some(card(budget, budget))), (true, false, true));
        assert_eq!(pressure_look(Some(card(budget, budget + 1))), (true, true, true));
        assert_eq!(pressure_look(Some(card(budget, target - reserve))), (false, false, true));
        assert_eq!(pressure_look(Some(card(budget, target - reserve - 1))), (false, false, false));
    }

    #[test]
    fn larp_vram_pressure_zero_gates_pressure_tick_and_duplicate_frames_do_nothing() {
        // Disabled (LARP_VRAM_PRESSURE=0): 100 frames of PastBudget + refusals do nothing.
        let last_off = AtomicU64::new(u64::MAX);
        let pressure_off = Mutex::new((Pressure::NEW, 0u64));
        let level_off = AtomicU32::new(0);
        for frame in 1..=100u64 {
            pressure_tick_with(
                false,
                frame,
                &last_off,
                &pressure_off,
                &level_off,
                || Some(frame * 10),
                || (true, true, true),
            );
        }
        assert_eq!(level_off.load(Relaxed), 0, "LARP_VRAM_PRESSURE=0 must hold level at 0");
        assert_eq!(pressure_off.lock().unwrap().0.level, 0);

        // Enabled: the same frame stepped repeatedly counts once.
        let last_on = AtomicU64::new(u64::MAX);
        let pressure_on = Mutex::new((Pressure::NEW, 0u64));
        let level_on = AtomicU32::new(0);
        for _ in 0..(RAISE_FRAMES + 10) {
            pressure_tick_with(
                true,
                1,
                &last_on,
                &pressure_on,
                &level_on,
                || Some(1),
                || (true, true, true),
            );
        }
        assert_eq!(level_on.load(Relaxed), 0, "duplicate calls for one frame must not step pressure");

        // RAISE_FRAMES distinct frames of over-budget step to level 1.
        for frame in 2..=u64::from(RAISE_FRAMES) + 1 {
            pressure_tick_with(
                true,
                frame,
                &last_on,
                &pressure_on,
                &level_on,
                || Some(frame),
                || (true, true, true),
            );
        }
        assert_eq!(level_on.load(Relaxed), 1);
    }

    #[test]
    fn mid_tier_compact_switch_parses_its_words() {
        use super::parse_mid_tier;
        use std::ffi::OsStr;
        assert!(parse_mid_tier(None));
        assert!(parse_mid_tier(Some(OsStr::new("1"))));
        assert!(parse_mid_tier(Some(OsStr::new(" ON "))));
        assert!(parse_mid_tier(Some(OsStr::new("true"))));
        assert!(parse_mid_tier(Some(OsStr::new("yes"))));
        for off in ["0", "OFF", "false", "no", " No "] {
            assert!(!parse_mid_tier(Some(OsStr::new(off))), "{off}");
        }
    }
}
