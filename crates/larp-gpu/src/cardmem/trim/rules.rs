//! Proactive age-tiered VRAM trim policy rules: 5-tier pressure curve,
//! downward hysteresis, precise byte goal, candidate selection, and thrash
//! backoff (`stretch`).
//!
//! Adapted from larp-more-better v0.8.1 / Kelvaroq (GPL-3.0-or-later),
//! with zero-work `Calm` gating below target so GPUs with headroom incur
//! zero steady-state eviction work.

/// 5-tier VRAM pressure curve over card VRAM usage vs effective OS budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub(crate) enum Tier {
    /// `< 70%` of budget (below target: `goal == 0`, zero work).
    Calm = 0,
    /// `>= 70%` of budget: trim items untouched for `60 s`.
    Steady,
    /// `>= 80%` of budget: trim items untouched for `20 s`.
    Warm,
    /// `>= 88%` of budget: trim items untouched for `5 s`.
    Critical,
    /// `>= 100%` of budget (or draining back to target): trim items untouched
    /// for `2 s`, bypassing thrash backoff when un-thrashed.
    Over,
}

impl Tier {
    pub(crate) const ALL: [Tier; 5] = [
        Tier::Calm,
        Tier::Steady,
        Tier::Warm,
        Tier::Critical,
        Tier::Over,
    ];

    pub(crate) fn of(level: u8) -> Tier {
        Tier::ALL[usize::from(level).min(Tier::ALL.len() - 1)]
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Tier::Calm => "calm",
            Tier::Steady => "steady",
            Tier::Warm => "warm",
            Tier::Critical => "critical",
            Tier::Over => "over-budget",
        }
    }

    /// Entry percentage threshold of effective budget.
    pub(crate) const fn entry(self) -> u64 {
        match self {
            Tier::Calm => 0,
            Tier::Steady => 70,
            Tier::Warm => 80,
            Tier::Critical => 88,
            Tier::Over => 100,
        }
    }

    /// Per-pass age threshold, per-pass eviction caps, and tick cadence.
    pub(crate) const fn pass(self) -> Pass {
        const MB: u64 = 1 << 20;
        match self {
            Tier::Calm => Pass {
                idle_ms: 300_000,
                idle_frames: 9_000,
                most: 4,
                most_bytes: 64 * MB,
                every: 4,
            },
            Tier::Steady => Pass {
                idle_ms: 60_000,
                idle_frames: 1_800,
                most: 8,
                most_bytes: 64 * MB,
                every: 4,
            },
            Tier::Warm => Pass {
                idle_ms: 20_000,
                idle_frames: 600,
                most: 16,
                most_bytes: 128 * MB,
                every: 2,
            },
            Tier::Critical => Pass {
                idle_ms: 5_000,
                idle_frames: 150,
                most: 32,
                most_bytes: 256 * MB,
                every: 1,
            },
            Tier::Over => Pass {
                idle_ms: 2_000,
                idle_frames: 60,
                most: 64,
                most_bytes: 512 * MB,
                every: 1,
            },
        }
    }
}

/// Downward hysteresis margin in percentage points so boundary noise never
/// chatters between adjacent tiers.
pub(crate) const GAP: u64 = 4;

/// Background worker park interval in milliseconds.
pub(crate) const TICK_MS: u64 = 250;

/// Per-tier pass parameters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Pass {
    pub(crate) idle_ms: u64,
    pub(crate) idle_frames: u64,
    pub(crate) most: usize,
    pub(crate) most_bytes: u64,
    pub(crate) every: u32,
}

/// Instantaneous VRAM load sample evaluated by [`tier`] and [`goal`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Load {
    pub(crate) used: u64,
    pub(crate) kept: u64,
    pub(crate) budget: u64,
}

impl Load {
    /// Percentage of effective budget currently in use (`0..=u64::MAX`).
    pub(crate) fn used_pct(&self) -> u64 {
        if self.budget == 0 {
            return 0;
        }
        (u128::from(self.used).saturating_mul(100) / u128::from(self.budget)) as u64
    }

    /// Card memory target matching `cardmem::Figures::target()`.
    pub(crate) fn target(&self) -> u64 {
        self.budget
            .saturating_sub((self.budget / 16).max(super::super::MARGIN_LEAST))
    }
}

#[inline]
fn pct_bytes(budget: u64, pct: u64) -> u64 {
    (u128::from(budget).saturating_mul(u128::from(pct)) / 100) as u64
}

/// Computes the next pressure tier with clean downward hysteresis.
pub(crate) fn tier(load: &Load, was: Tier) -> Tier {
    if load.budget == 0 {
        return Tier::Calm;
    }
    let target = load.target();
    if load.used >= load.budget || (was == Tier::Over && load.used > target) {
        return Tier::Over;
    }
    let pct = load.used_pct();
    let reached = [Tier::Critical, Tier::Warm, Tier::Steady]
        .into_iter()
        .find(|t| pct >= t.entry())
        .unwrap_or(Tier::Calm);
    let held = was.min(Tier::Critical);
    if reached < held && pct.saturating_add(GAP) >= held.entry() {
        held
    } else {
        reached
    }
}

/// Computes how many bytes a trim pass should reclaim to bring usage back to
/// the tier's hysteresis target line.
///
/// In `Tier::Calm` below target, returns `0` so the trimmer performs zero
/// candidate scans and zero evictions.
pub(crate) fn goal(load: &Load, tier: Tier) -> u64 {
    if load.budget == 0 {
        return 0;
    }
    let line = |pct: u64| load.used.saturating_sub(pct_bytes(load.budget, pct));
    let target = load.target();
    match tier {
        Tier::Calm => load.used.saturating_sub(target),
        Tier::Steady | Tier::Warm | Tier::Critical => line(tier.entry().saturating_sub(GAP)),
        Tier::Over => load
            .used
            .saturating_sub(target)
            .max(line(Tier::Critical.entry().saturating_sub(GAP))),
    }
}

/// Coordinated VRAM trim sources.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub(crate) enum Kind {
    Texture = 0,
    Shadow = 1,
    Mips = 2,
}

impl Kind {
    pub(crate) const ALL: [Kind; 3] = [Kind::Texture, Kind::Shadow, Kind::Mips];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Kind::Texture => "textures",
            Kind::Shadow => "shadows",
            Kind::Mips => "kept-mips",
        }
    }
}

/// One candidate object offered by a trim source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Candidate {
    pub(crate) kind: Kind,
    pub(crate) key: [u64; 2],
    pub(crate) used: u64,
    pub(crate) bytes: u64,
    pub(crate) held: bool,
    pub(crate) back: bool,
}

/// Extra idle-age protection granted to objects that previously had to be
/// re-created after a trim.
pub(crate) const PROTECT_MS: u64 = 60_000;
pub(crate) const PROTECT_FRAMES: u64 = 1_800;
/// Reduced (non-zero) protection floor at `Tier::Over` so emergency reclaim can
/// still drop genuinely stale objects without thrashing active assets every 2 s.
pub(crate) const OVER_PROTECT_MS: u64 = 15_000;
pub(crate) const OVER_PROTECT_FRAMES: u64 = 450;

/// Minimum age floor for kept mip textures below `Tier::Over`.
pub(crate) const KEPT_FLOOR_MS: u64 = 10_000;
/// Reduced (non-zero) kept-mip age floor at `Tier::Over`.
pub(crate) const OVER_KEPT_FLOOR_MS: u64 = 5_000;

/// Effective thrash-backoff stretch multiplier (`1x..=STRETCH_MOST`).
pub(crate) fn effective_stretch(_tier: Tier, stretch: u64) -> u64 {
    stretch.clamp(1, STRETCH_MOST)
}

/// Returns whether packed `(frame << 32) | tenths` timestamp `used` is at
/// least `ms` milliseconds and `frames` frames older than `now`.
pub(crate) fn idle(now: u64, used: u64, ms: u64, frames: u64) -> bool {
    let tenths = (now & 0xffff_ffff).saturating_sub(used & 0xffff_ffff);
    (now >> 32).saturating_sub(used >> 32) >= frames && tenths.saturating_mul(100) >= ms
}

/// Selects oldest, largest eligible candidates up to `goal`, `pass.most_bytes`,
/// and `pass.most`.
pub(crate) fn choose(
    offered: &[Candidate],
    now: u64,
    tier: Tier,
    stretch: u64,
    goal: u64,
) -> Vec<Candidate> {
    if goal == 0 {
        return Vec::new();
    }
    let pass = tier.pass();
    let over = tier == Tier::Over;
    let stretch = effective_stretch(tier, stretch);
    let (ms, frames) = (
        pass.idle_ms.saturating_mul(stretch),
        pass.idle_frames.saturating_mul(stretch),
    );
    let (protect_ms, protect_frames) = if over {
        (OVER_PROTECT_MS, OVER_PROTECT_FRAMES)
    } else {
        (PROTECT_MS, PROTECT_FRAMES)
    };
    let kept_floor_ms = if over { OVER_KEPT_FLOOR_MS } else { KEPT_FLOOR_MS };
    let mut eligible: Vec<Candidate> = offered
        .iter()
        .copied()
        .filter(|c| {
            !c.held
                && idle(now, c.used, ms, frames)
                && (!c.back || idle(now, c.used, protect_ms, protect_frames))
                && (c.kind != Kind::Mips || idle(now, c.used, kept_floor_ms, 0))
        })
        .collect();
    eligible.sort_by(|a, b| a.used.cmp(&b.used).then(b.bytes.cmp(&a.bytes)));
    let (mut chosen, mut bytes) = (Vec::new(), 0u64);
    for c in eligible {
        if bytes >= goal || bytes >= pass.most_bytes || chosen.len() >= pass.most {
            break;
        }
        bytes = bytes.saturating_add(c.bytes);
        chosen.push(c);
    }
    chosen
}

/// Maximum thrash-backoff idle multiplier (`1x -> 2x -> 4x`).
pub(crate) const STRETCH_MOST: u64 = 4;
/// A re-creation within this window after eviction counts as `back_soon`.
pub(crate) const SOON_MS: u64 = 30_000;
/// Rolling window (in seconds) over which `let_go` vs `back_soon` is evaluated.
pub(crate) const WINDOW_S: usize = 10;
/// Quiet seconds without `back_soon` events before `stretch` decays by half.
pub(crate) const EASE_S: u64 = 30;

/// Updates the thrash-backoff multiplier (`1x -> 2x -> 4x`) from rolling
/// window counts and quiet seconds. Returns `(next_stretch, eased_down)`.
pub(crate) fn stretch(was: u64, let_go: u64, back: u64, quiet_s: u64) -> (u64, bool) {
    let was = was.clamp(1, STRETCH_MOST);
    if back >= 4 && back.saturating_mul(4) >= let_go {
        ((was.saturating_mul(2)).min(STRETCH_MOST), false)
    } else if quiet_s >= EASE_S && was > 1 {
        ((was / 2).max(1), true)
    } else {
        (was, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1 << 30;
    const MIB: u64 = 1 << 20;

    fn pack(frame: u64, tenths: u64) -> u64 {
        (frame << 32) | (tenths & 0xffff_ffff)
    }

    #[test]
    fn calm_below_target_has_zero_goal_and_zero_chosen() {
        let load = Load { used: 8 * GIB, kept: 0, budget: 14 * GIB };
        assert_eq!(tier(&load, Tier::Calm), Tier::Calm);
        assert_eq!(goal(&load, Tier::Calm), 0);
        let c = Candidate { kind: Kind::Mips, key: [1, 0], used: pack(0, 0), bytes: 16 * MIB, held: false, back: false };
        assert!(choose(&[c], pack(10_000, 10_000), Tier::Calm, 1, 0).is_empty());
    }

    #[test]
    fn tier_entries_and_hysteresis_prevent_chatter() {
        let budget = 10 * GIB;
        let at_pct = |p: u64| Load { used: (budget * p).div_ceil(100), kept: 0, budget };
        assert_eq!(tier(&at_pct(69), Tier::Calm), Tier::Calm);
        assert_eq!(tier(&at_pct(70), Tier::Calm), Tier::Steady);
        assert_eq!(tier(&at_pct(66), Tier::Steady), Tier::Steady);
        assert_eq!(tier(&at_pct(65), Tier::Steady), Tier::Calm);
        assert_eq!(tier(&at_pct(80), Tier::Steady), Tier::Warm);
        assert_eq!(tier(&at_pct(76), Tier::Warm), Tier::Warm);
        assert_eq!(tier(&at_pct(75), Tier::Warm), Tier::Steady);
        assert_eq!(tier(&at_pct(88), Tier::Warm), Tier::Critical);
        assert_eq!(tier(&at_pct(100), Tier::Critical), Tier::Over);
        // Over stays sticky until usage falls back to target (93.75% of 10 GiB).
        assert_eq!(tier(&at_pct(95), Tier::Over), Tier::Over);
        assert_eq!(tier(&at_pct(93), Tier::Over), Tier::Critical);
    }

    #[test]
    fn choose_respects_held_protection_kept_floor_and_orders_oldest_largest() {
        let now = pack(5000, 1000); // 100s
        let held = Candidate { kind: Kind::Texture, key: [1, 0], used: pack(0, 0), bytes: 64 * MIB, held: true, back: false };
        let too_fresh_back = Candidate { kind: Kind::Texture, key: [2, 0], used: pack(4900, 900), bytes: 64 * MIB, held: false, back: true };
        let old_small = Candidate { kind: Kind::Mips, key: [3, 0], used: pack(100, 100), bytes: 8 * MIB, held: false, back: false };
        let old_big = Candidate { kind: Kind::Mips, key: [4, 0], used: pack(100, 100), bytes: 32 * MIB, held: false, back: false };
        let oldest = Candidate { kind: Kind::Shadow, key: [5, 0], used: pack(50, 50), bytes: 4 * MIB, held: false, back: false };
        let chosen = choose(&[held, too_fresh_back, old_small, old_big, oldest], now, Tier::Over, 1, 40 * MIB);
        assert_eq!(chosen.iter().map(|c| c.key[0]).collect::<Vec<_>>(), vec![5, 4, 3]);
    }

    #[test]
    fn stretch_doubles_on_thrash_and_eases_after_quiet() {
        assert_eq!(stretch(1, 10, 4, 0), (2, false));
        assert_eq!(stretch(2, 16, 4, 0), (4, false));
        assert_eq!(stretch(4, 16, 4, 0), (4, false));
        assert_eq!(stretch(4, 0, 0, EASE_S), (2, true));
        assert_eq!(stretch(2, 0, 0, EASE_S), (1, true));
        assert_eq!(stretch(1, 0, 0, EASE_S), (1, false));
    }

    #[test]
    fn goal_targets_hysteresis_line_per_tier() {
        let budget = 10 * GIB;
        let load = Load { used: 10 * GIB, kept: 512 * MIB, budget };
        assert!(goal(&load, Tier::Over) >= load.used - load.target());
        let warm = Load { used: budget * 82 / 100, kept: 0, budget };
        assert_eq!(goal(&warm, Tier::Warm), warm.used - pct_bytes(budget, 76));
    }
}
