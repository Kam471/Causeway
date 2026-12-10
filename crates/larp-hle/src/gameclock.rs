//! Live in-game time of day and weather set/cycle steps, from
//! SomeRandomGame's debug tools (993f131, GPL-3.0-or-later), adapted to
//! this tree: the classic-weather patch it carries is already ours
//! (`apps/larp` `weather.rs`, `LARP_WEATHER_FIX`), so only the clock and
//! the weather state steps are ported, and nothing here runs unless the
//! player uses a clock row of the settings menu.
//!
//! Offsets are build 1.0.2.1's, verified twice before anything is written:
//! the BLAKE3 of the title ([`crate::mouselook::BUILD`], checked in
//! [`install`]) and the instruction bytes that read the clock
//! (`vmovups ymm1, [rip + disp32]`). The clock global is
//! the `DateTime` this tree's weather hooks already name
//! (`larp_game::hooks::WeatherGlobals::clock`); the weather
//! set/cycle globals are its `active_cycle_idx` / `active_season_idx`.
//!
//! Weather steps are clamped to the title's own counts (its weather set
//! count, and the current set's cycle count), not to the fixed ranges the
//! fork stepped by: a set past the count is a read past the title's table.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

// The instruction that reads the clock (checked first) and the clock global: title data (`larp_title`).
larp_title::items!("crates-larp-hle-src-gameclock");
const OFF_CLOCK_HOUR: usize = OFF_CLOCK_BASE + 0x10; // i32 (0..23)
const OFF_CLOCK_MIN: usize = OFF_CLOCK_BASE + 0x14; // i32 (0..59)
const OFF_CLOCK_SEC: usize = OFF_CLOCK_BASE + 0x18; // i32 (0..59)

// The weather manager globals stepped here: title data (`larp_title`).
larp_title::items!("crates-larp-hle-src-gameclock--2");
/// A weather set record (`SetEntry` in `apps/larp` `weather.rs`): its cycle
/// table and how many cycles it holds, at these offsets in the record.
const SET_STRIDE: usize = 24;
const SET_CYCLES: usize = 8;
const SET_CYCLES_COUNT: usize = 0x10;

/// Jump-to times of day, in the order a preset step walks them.
pub const PRESETS: [(&str, i32, i32); 4] = [("Dawn", 6, 0), ("Noon", 12, 0), ("Sunset", 18, 30), ("Night", 23, 0)];

struct ImageState {
    base: usize,
    size: usize,
}

static IMAGE: Mutex<Option<ImageState>> = Mutex::new(None);
static FREEZE_TIME: AtomicBool = AtomicBool::new(false);
static FROZEN_HMS: Mutex<(i32, i32, i32)> = Mutex::new((12, 0, 0));
static FREEZE_THREAD_STARTED: std::sync::Once = std::sync::Once::new();

/// The image's base and size, once [`install`] verified the build.
fn image() -> Option<(usize, usize)> {
    let guard = IMAGE.lock().unwrap_or_else(|e| e.into_inner());
    guard.as_ref().map(|i| (i.base, i.size))
}

fn bytes_match(base: usize, size: usize, at: usize, want: &[u8]) -> bool {
    if at.checked_add(want.len()).is_none_or(|end| end > size) {
        return false;
    }
    // SAFETY: range `[base + at, base + at + want.len())` is within the mapped title image.
    unsafe { std::slice::from_raw_parts((base + at) as *const u8, want.len()) == want }
}

/// Registers the mapped title image for the live clock rows when it is
/// build 1.0.2.1 and the clock-reading instruction is as this build has
/// it; anything else is left alone and the rows say so.
///
/// # Safety
/// `base` is the mapped, relocated title image of `size` bytes and no
/// title thread runs yet.
pub unsafe fn install(blake3_hex: &str, base: usize, size: usize) {
    if blake3_hex != crate::mouselook::BUILD {
        tracing::warn!("live clock: game build is not 1.0.2.1; the clock rows are left alone");
        return;
    }
    if size <= OFF_CLOCK_SEC + 4 || !bytes_match(base, size, OFF_CLOCK_VERIFY, &CLOCK_VERIFY_BYTES) {
        tracing::warn!("live clock: the clock offsets do not match this title image; the clock rows are left alone");
        return;
    }
    let mut guard = IMAGE.lock().unwrap_or_else(|e| e.into_inner());
    *guard = Some(ImageState { base, size });
    tracing::info!("live clock: time of day and weather set/cycle rows ready (build 1.0.2.1 verified)");
}

/// Whether the clock offsets match the loaded title build.
pub fn clock_supported() -> bool {
    image().is_some()
}

/// Reads the live in-game time of day `(hour, minute, second)`.
pub fn read_clock() -> Option<(i32, i32, i32)> {
    let (base, size) = image()?;
    if size <= OFF_CLOCK_SEC + 4 {
        return None;
    }
    // SAFETY: verified CClock offsets inside the mapped title image.
    unsafe {
        let h = std::ptr::read_volatile((base + OFF_CLOCK_HOUR) as *const i32).clamp(0, 23);
        let m = std::ptr::read_volatile((base + OFF_CLOCK_MIN) as *const i32).clamp(0, 59);
        let s = std::ptr::read_volatile((base + OFF_CLOCK_SEC) as *const i32).clamp(0, 59);
        Some((h, m, s))
    }
}

/// `(hour, minute, second)` each wrapped into its day's range.
fn norm_hms(hour: i32, minute: i32, second: i32) -> (i32, i32, i32) {
    (hour.rem_euclid(24), minute.rem_euclid(60), second.rem_euclid(60))
}

/// Writes the in-game time of day `(hour, minute, second)`.
pub fn set_clock_hms(hour: i32, minute: i32, second: i32) -> Result<(i32, i32, i32), String> {
    let (h, m, s) = norm_hms(hour, minute, second);
    let Some((base, _)) = image() else {
        return Err("Clock controls unavailable on this build.".into());
    };
    // SAFETY: aligned i32 writes into verified CClock globals.
    unsafe {
        std::ptr::write_volatile((base + OFF_CLOCK_HOUR) as *mut i32, h);
        std::ptr::write_volatile((base + OFF_CLOCK_MIN) as *mut i32, m);
        std::ptr::write_volatile((base + OFF_CLOCK_SEC) as *mut i32, s);
    }
    *FROZEN_HMS.lock().unwrap_or_else(|e| e.into_inner()) = (h, m, s);
    Ok((h, m, s))
}

/// `(hour, minute)` stepped by `delta_minutes`, wrapping over 24 hours.
fn stepped_hm(hour: i32, minute: i32, delta_minutes: i32) -> (i32, i32) {
    let total = (hour * 60 + minute + delta_minutes).rem_euclid(24 * 60);
    (total / 60, total % 60)
}

/// Steps the in-game clock by `delta_minutes` (wrapping across 24 hours).
pub fn step_clock_minutes(delta_minutes: i32) -> Result<(i32, i32, i32), String> {
    let (h, m, _s) = read_clock().ok_or_else(|| "Clock controls unavailable on this build.".to_owned())?;
    let (h, m) = stepped_hm(h, m, delta_minutes);
    set_clock_hms(h, m, 0)
}

/// The next preset after hour `cur_h`: the first preset later than it,
/// wrapping to dawn past the last one.
pub fn next_preset(cur_h: i32) -> (&'static str, i32, i32) {
    PRESETS.iter().copied().find(|&(_, h, _)| h > cur_h).unwrap_or(PRESETS[0])
}

/// Whether time-of-day freeze is currently active.
pub fn freeze_time_enabled() -> bool {
    FREEZE_TIME.load(Ordering::Relaxed)
}

/// Toggles time-of-day freeze at the current in-game time: while it is on,
/// a thread of its own rewrites the frozen time every 50 ms, so lighting
/// and sun position never drift (the title's own clock keeps being put
/// back). The thread is made once, the first time freeze is turned on.
pub fn toggle_freeze_time() -> Result<bool, String> {
    if !clock_supported() {
        return Err("Clock controls unavailable on this build.".into());
    }
    let next = !FREEZE_TIME.load(Ordering::Relaxed);
    if next {
        if let Some(hms) = read_clock() {
            *FROZEN_HMS.lock().unwrap_or_else(|e| e.into_inner()) = hms;
        }
        FREEZE_THREAD_STARTED.call_once(|| {
            let _ = std::thread::Builder::new().name("larp-clock-freeze".into()).spawn(|| loop {
                std::thread::sleep(Duration::from_millis(50));
                if !FREEZE_TIME.load(Ordering::Relaxed) {
                    continue;
                }
                let (h, m, s) = *FROZEN_HMS.lock().unwrap_or_else(|e| e.into_inner());
                if let Some((base, _)) = image() {
                    // SAFETY: aligned i32 writes inside verified CClock globals.
                    unsafe {
                        std::ptr::write_volatile((base + OFF_CLOCK_HOUR) as *mut i32, h);
                        std::ptr::write_volatile((base + OFF_CLOCK_MIN) as *mut i32, m);
                        std::ptr::write_volatile((base + OFF_CLOCK_SEC) as *mut i32, s);
                    }
                }
            });
        });
    }
    FREEZE_TIME.store(next, Ordering::Relaxed);
    Ok(next)
}

/// The weather manager's active set and cycle (season within the set).
#[derive(Debug, Clone, Copy)]
pub struct WeatherState {
    pub set: u32,
    pub cycle: u32,
}

/// The highest set index the title has (`None` with no sets loaded).
fn set_limit(base: usize) -> Option<u32> {
    // SAFETY: a u16 inside the verified title image.
    let count = unsafe { std::ptr::read_volatile((base + OFF_WEATHER_SET_COUNT) as *const u16) };
    (count > 0).then_some(u32::from(count) - 1)
}

/// The highest cycle index of set `set` (`None` if the table or the set's
/// cycles are not there).
fn cycles_of(base: usize, set: u32) -> Option<u32> {
    // SAFETY: aligned reads inside the verified title image; the sets table
    // is the title's own, null- and count-checked (as in `apps/larp`
    // `weather.rs`).
    unsafe {
        let count = std::ptr::read_volatile((base + OFF_WEATHER_SET_COUNT) as *const u16);
        if set >= u32::from(count) {
            return None;
        }
        let sets = std::ptr::read_volatile((base + OFF_WEATHER_SETS_PTR) as *const usize);
        if sets == 0 {
            return None;
        }
        let entry = sets + set as usize * SET_STRIDE;
        if std::ptr::read_volatile((entry + SET_CYCLES) as *const usize) == 0 {
            return None;
        }
        let n = std::ptr::read_volatile((entry + SET_CYCLES_COUNT) as *const u16);
        (n > 0).then(|| u32::from(n) - 1)
    }
}

/// The highest cycle index of the active set (`None` until the title's
/// weather tables are loaded).
fn cycle_limit(base: usize) -> Option<u32> {
    // SAFETY: an aligned u32 inside the verified title image.
    let active = unsafe { std::ptr::read_volatile((base + OFF_ACTIVE_SET) as *const u32) };
    cycles_of(base, active)
}

/// Whether the weather set/cycle rows have a title table to step.
pub fn weather_supported() -> bool {
    image().is_some_and(|(base, _)| set_limit(base).is_some())
}

/// Reads the active weather set and cycle, if the build is supported.
pub fn read_weather() -> Option<WeatherState> {
    let (base, size) = image()?;
    if size <= OFF_ACTIVE_CYCLE + 4 {
        return None;
    }
    // SAFETY: aligned u32 reads inside the verified title image.
    unsafe {
        Some(WeatherState {
            set: std::ptr::read_volatile((base + OFF_ACTIVE_SET) as *const u32),
            cycle: std::ptr::read_volatile((base + OFF_ACTIVE_CYCLE) as *const u32),
        })
    }
}

/// `cur` stepped by `delta`, clamped to `0..=limit`.
fn clamp_step(cur: u32, delta: i32, limit: u32) -> u32 {
    (i64::from(cur) + i64::from(delta)).clamp(0, i64::from(limit)) as u32
}

/// Steps the active weather set index by `delta`, clamped to the sets the
/// title has; a cycle index past the new set's cycles is lowered to its last.
pub fn step_weather_set(delta: i32) -> Result<u32, String> {
    let Some((base, _)) = image() else {
        return Err("Weather state unavailable on this build.".into());
    };
    let Some(limit) = set_limit(base) else {
        return Err("Weather state unavailable: no weather sets are loaded.".into());
    };
    // SAFETY: aligned u32 reads and writes inside the verified title globals.
    unsafe {
        let cur = std::ptr::read_volatile((base + OFF_ACTIVE_SET) as *const u32);
        let next = clamp_step(cur, delta, limit);
        if next != cur {
            let Some(cycles) = cycles_of(base, next) else {
                return Err("Weather state unavailable: that set has no cycles loaded.".into());
            };
            let cycle = std::ptr::read_volatile((base + OFF_ACTIVE_CYCLE) as *const u32);
            if cycle > cycles {
                // Lowered first: valid for the old set and the new one.
                std::ptr::write_volatile((base + OFF_ACTIVE_CYCLE) as *mut u32, cycles);
            }
            std::ptr::write_volatile((base + OFF_ACTIVE_SET) as *mut u32, next);
        }
        Ok(next)
    }
}

/// Steps the active weather cycle (season) index by `delta`, clamped to
/// the cycles of the active set.
pub fn step_weather_cycle(delta: i32) -> Result<u32, String> {
    let Some((base, _)) = image() else {
        return Err("Weather state unavailable on this build.".into());
    };
    let Some(limit) = cycle_limit(base) else {
        return Err("Weather state unavailable: no weather cycles are loaded.".into());
    };
    // SAFETY: aligned u32 read and write inside the verified title globals.
    unsafe {
        let cur = std::ptr::read_volatile((base + OFF_ACTIVE_CYCLE) as *const u32);
        let next = clamp_step(cur, delta, limit);
        std::ptr::write_volatile((base + OFF_ACTIVE_CYCLE) as *mut u32, next);
        Ok(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The hooks table's offsets the test expects: title data (`larp_title`).
    #[cfg(larp_title_data)]
    larp_title::items!("crates-larp-hle-src-gameclock--tests");

    /// The clock fields are the `DateTime`'s hour, minute and second, and
    /// the weather globals are the hooks table's offsets (title data).
    #[cfg(larp_title_data)]
    #[test]
    fn the_offsets_are_the_hooked_globals() {
        assert_eq!(OFF_CLOCK_HOUR - OFF_CLOCK_BASE, 0x10);
        assert_eq!(OFF_CLOCK_MIN - OFF_CLOCK_BASE, 0x14);
        assert_eq!(OFF_CLOCK_SEC - OFF_CLOCK_BASE, 0x18);
        assert_eq!(OFF_ACTIVE_SET, ACTIVE_SET);
        assert_eq!(OFF_ACTIVE_CYCLE, ACTIVE_CYCLE);
    }

    #[test]
    fn stepping_wraps_over_midnight() {
        assert_eq!(stepped_hm(23, 45, 30), (0, 15));
        assert_eq!(stepped_hm(0, 15, -30), (23, 45));
        assert_eq!(stepped_hm(12, 0, 60), (13, 0));
        assert_eq!(stepped_hm(12, 0, -15), (11, 45));
    }

    #[test]
    fn presets_walk_dawn_noon_sunset_night_then_wrap() {
        assert_eq!(next_preset(5), ("Dawn", 6, 0));
        assert_eq!(next_preset(6), ("Noon", 12, 0));
        assert_eq!(next_preset(12), ("Sunset", 18, 30));
        assert_eq!(next_preset(18), ("Night", 23, 0));
        assert_eq!(next_preset(23), ("Dawn", 6, 0));
    }

    #[test]
    fn times_are_wrapped_into_the_day() {
        assert_eq!(norm_hms(24, 60, 60), (0, 0, 0));
        assert_eq!(norm_hms(-1, -1, -1), (23, 59, 59));
        assert_eq!(norm_hms(18, 30, 0), (18, 30, 0));
    }

    /// A step past either end of the title's own ranges stays inside them.
    #[test]
    fn weather_steps_clamp_to_the_titles_counts() {
        assert_eq!(clamp_step(0, -1, 3), 0);
        assert_eq!(clamp_step(3, 1, 3), 3);
        assert_eq!(clamp_step(1, 1, 3), 2);
        assert_eq!(clamp_step(1, -5, 3), 0);
        assert_eq!(clamp_step(0, 1, 0), 0);
    }
}
