//! Apple Silicon shares physical memory with the CPU and other processes.
//! Wine's adapter figures cannot account for all of it. Take an additional
//! pressure signal from the launcher without changing the DXGI accounting.
use larp_core::apple_pressure::{EXPIRY_MS, Level};
use std::sync::{
    OnceLock,
    atomic::{AtomicU64, Ordering},
};
use std::time::Instant;

static ALERT: AtomicU64 = AtomicU64::new(0);

fn ticks() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

fn encode(level: Level, now: u64) -> u64 {
    if !level.pressed() || now > (u64::MAX >> 2) {
        return 0;
    }
    (now << 2) | level as u64
}

fn decode(sample: u64, now: u64) -> Level {
    match now.checked_sub(sample >> 2) {
        Some(age) if age <= EXPIRY_MS => Level::decode((sample & 3) as u8).unwrap_or_default(),
        _ => Level::Normal,
    }
}

/// Called by the Wine pipe reader. Refresh only the alert timestamp.
/// A disconnected reader clears it, and a suspended reader ages out.
pub fn update(level: Level) {
    ALERT.store(
        if level.pressed() {
            encode(level, ticks())
        } else {
            0
        },
        Ordering::Relaxed,
    );
}

pub(super) fn current() -> Level {
    match ALERT.load(Ordering::Relaxed) {
        0 => Level::Normal,
        sample => decode(sample, ticks()),
    }
}

/// Exercise the real pressure flags with no DXGI sample. Only used by
/// guest-check in a fresh process, before creating a device.
pub fn probe(level: Level) -> bool {
    update(level);
    super::note_pressure(None);
    super::pressed() == level.pressed()
        && super::relieve() == (level.critical() && larp_core::switch_on("LARP_PRESSURE_RELIEF"))
        && !super::paging_pressure()
}

#[test]
fn stale_alerts_expire_without_a_wall_clock_or_a_worker() {
    for level in larp_core::apple_pressure::CHECKS {
        let sample = encode(level, 20);
        assert_eq!(decode(sample, 20), level);
        assert_eq!(decode(sample, 20 + EXPIRY_MS), level);
        assert_eq!(decode(sample, 21 + EXPIRY_MS), Level::Normal);
        assert_eq!(decode(sample, 19), Level::Normal);
        assert_eq!(encode(level, u64::MAX), 0);
    }
}
