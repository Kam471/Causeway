//! Dynamic weather progression and seasonal schedule fixes, installed before
//! the title runs (`larp_game::hooks::Weather`).
//!
//! All seasonal weather equivalences and cycle/subseason hashes are discovered
//! at runtime from the title's own loaded in-memory `SetEntry` / `CycleEntry` /
//! `DayPattern` tables — no title data tables or asset strings are embedded.
//!
//! It also carries the rain-preset fix (`LARP_RAIN_FIX`): a port of KetcappDev's
//! Larp-Universal-Rain-Fix (MIT, 2026-12-08), which pointed the running game's
//! rainy weather types at precipitation presets that rain. Its precipitation
//! intensity and atmosphere sync is a port of VODKA PR #4407
//! (GPL-3.0-or-later), on by default and off when
//! `LARP_RAIN_ATMOSPHERE_SYNC` is `0`, `off`, `false` or `no`. See
//! "Rain-preset fix" below.
//!
//! `LARP_WEATHER_FIX` and `LARP_RAIN_FIX` are off unless `1` (`on`, `true`,
//! `yes`): the fixes above and the rain presets. Unset or `0` leaves the title
//! as it is.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use larp_game::hooks::{Function, Weather};
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE,
    PAGE_EXECUTE_WRITECOPY, PAGE_GUARD, PAGE_NOACCESS, PAGE_READONLY, PAGE_READWRITE,
    PAGE_WRITECOPY, VirtualQuery,
};

const MAX_WEATHER_TYPES: usize = 256;
const MAX_SUBSEASONS: usize = 8;

const POST_MISSION_GRACE_SEC: f32 = 15.0;
const POST_SAVE_GRACE_SEC: f32 = 30.0;
const FREEROAM_TIMEOUT_SEC: f32 = 120.0;
const RECENT_WINDOW: Duration = Duration::from_secs(600);
const CLOCK_RUNNING_WINDOW: Duration = Duration::from_secs(5);

struct At {
    w: Weather,
    base: usize,
}

static AT: OnceLock<At> = OnceLock::new();

fn at() -> &'static At {
    AT.get().expect("weather hooks installed before title runs")
}

// Original trampolines populated by `larp_loader::detour`.
static ORIG_CLEAR_WEATHER_PERSIST: AtomicUsize = AtomicUsize::new(0);
static ORIG_RESET_WEATHER_OVERRIDES: AtomicUsize = AtomicUsize::new(0);
static ORIG_FIND_WEATHER_IN_SEASON: AtomicUsize = AtomicUsize::new(0);
static ORIG_HANDOFF_TO_DYNAMIC: AtomicUsize = AtomicUsize::new(0);
static ORIG_EVAL_OFFSET_HOURS: AtomicUsize = AtomicUsize::new(0);
static ORIG_GET_PREV_DAY_PATTERN: AtomicUsize = AtomicUsize::new(0);
static ORIG_UPDATE_DYNAMIC: AtomicUsize = AtomicUsize::new(0);
static ORIG_UPDATE_OVERTIME: AtomicUsize = AtomicUsize::new(0);
static ORIG_WEATHER_CLOCK_SAVE: AtomicUsize = AtomicUsize::new(0);
static ORIG_WEATHER_CLOCK_LOAD: AtomicUsize = AtomicUsize::new(0);

/// Set once all eleven are placed: the hold-timer check, the season sync and
/// the free-roam lock release in `hook_update_dynamic` run only then.
static ALL_PLACED: AtomicBool = AtomicBool::new(false);
/// Cleared at each save load: the next ready update logs the weather state once.
static STATE_LOGGED: AtomicBool = AtomicBool::new(false);

/// What to call for the title's function `f` as it was: the detour's copy or,
/// where that detour was not placed (a failed detour leaves the function as it
/// was), the function itself. For calls into another hook's original, whose
/// detour may be missing when the caller's is placed.
fn original(slot: &AtomicUsize, f: Function) -> usize {
    match slot.load(Ordering::Acquire) {
        0 => at().base + f.rva,
        p => p,
    }
}

// Runtime equivalence map built once from the title's loaded `DayPattern` tables.
struct RuntimeSeasonMap {
    /// Generic (`arr_a`) index for a given seasonal (`arr_b`) index, or `-1`.
    b_to_a: [i16; MAX_WEATHER_TYPES],
    /// Seasonal (`arr_b`) index for `(generic_idx, subseason_rank)`, or `-1`.
    a_to_b: [[i16; MAX_SUBSEASONS]; MAX_WEATHER_TYPES],
}

static SEASON_MAP: OnceLock<RuntimeSeasonMap> = OnceLock::new();

// Diagnostic counters (logged at powers of two / milestones).
static DAY0_WRAPS_FIXED: AtomicU32 = AtomicU32::new(0);

// Game-thread state.
static PENDING_SEASON_SYNC: AtomicBool = AtomicBool::new(true);

struct WatchdogState {
    last_story_rank: i32,
    prev_on_mission: u8,
    prev_active_presets: u32,
    mission_ended_at: Option<Instant>,
    last_save_at: Option<Instant>,
    last_clock_sec_key: i32,
    last_clock_adv_at: Option<Instant>,
    last_tick_at: Option<Instant>,
    lock_accum_sec: f32,
    tracked_lock_type: i32,
    tracked_frozen: u8,
}

impl Default for WatchdogState {
    fn default() -> Self {
        Self {
            last_story_rank: -2,
            prev_on_mission: 0,
            prev_active_presets: 0,
            mission_ended_at: None,
            last_save_at: None,
            last_clock_sec_key: -1,
            last_clock_adv_at: None,
            last_tick_at: None,
            lock_accum_sec: 0.0,
            tracked_lock_type: -2,
            tracked_frozen: 0,
        }
    }
}

static WATCHDOG: OnceLock<Mutex<WatchdogState>> = OnceLock::new();

fn watchdog() -> &'static Mutex<WatchdogState> {
    WATCHDOG.get_or_init(|| Mutex::new(WatchdogState::default()))
}

// ---------------------------------------------------------------------------
// Title binary layouts (verified against the 1.0.2.1 retail build)
// ---------------------------------------------------------------------------

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct DateTime {
    weekday: i32,
    day: i32,    // 1..=31
    month: i32,  // 0..=11
    year: i32,   // >= 1970
    hour: i32,   // 0..=23
    minute: i32, // 0..=59
    second: i32, // 0..=59
    ms: i32,     // 0..=999
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SeasonDayState {
    cycle_idx: u32,
    season_idx: u32,
    day_idx: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct WeatherEvalOut {
    prev_type: u32,
    next_type: u32,
    interp: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CycleEntry {
    hash: u32,
    day_of_year: i32,
    days: *const u32,
    count: u16,
    capacity: u16,
    _pad: [u8; 16],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SetEntry {
    hash: u32,
    _pad0: u32,
    cycles: *const CycleEntry,
    count: u16,
    capacity: u16,
    _pad1: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct DayPattern {
    _header: [u8; 16],
    arr_a: *const u32,
    count_a: u16,
    _cap_a: u16,
    _pad_a: u32,
    arr_b: *const u32,
    count_b: u16,
    _cap_b: u16,
    _pad_b: u32,
    cum_times: *const f32,
    count_t: u16,
    _cap_t: u16,
    _pad_t: u32,
    _tail: [u8; 16],
}

const _: () = assert!(std::mem::size_of::<DateTime>() == 32);
const _: () = assert!(std::mem::size_of::<CycleEntry>() == 40);
const _: () = assert!(std::mem::size_of::<SetEntry>() == 24);
const _: () = assert!(std::mem::size_of::<DayPattern>() == 80);

// ---------------------------------------------------------------------------
// Memory & title call helpers
// ---------------------------------------------------------------------------

/// # Safety
/// `addr` must be readable for `T`.
unsafe fn get<T: Copy>(addr: usize) -> T {
    unsafe { (addr as *const T).read_unaligned() }
}

/// # Safety
/// `addr` must be writable for `T`.
unsafe fn put<T>(addr: usize, value: T) {
    unsafe { (addr as *mut T).write_unaligned(value) }
}

impl At {
    fn g(&self, rva: usize) -> usize {
        self.base + rva
    }

    fn f(&self, rva: usize) -> usize {
        self.base + rva
    }

    unsafe fn lock_mutex(&self) {
        let f: extern "system" fn(usize) =
            unsafe { std::mem::transmute(self.f(self.w.calls.lock_mutex)) };
        f(self.g(self.w.globals.script_mutex));
    }

    unsafe fn unlock_mutex(&self) {
        let f: extern "system" fn(usize) =
            unsafe { std::mem::transmute(self.f(self.w.calls.unlock_mutex)) };
        f(self.g(self.w.globals.script_mutex));
    }

    unsafe fn condition_is_active(&self, hash: u32) -> bool {
        let f: extern "system" fn(u32) -> u8 =
            unsafe { std::mem::transmute(self.f(self.w.calls.condition_is_active)) };
        f(hash) != 0
    }

    unsafe fn get_ms_per_game_min(&self) -> i32 {
        let f: extern "system" fn() -> i32 =
            unsafe { std::mem::transmute(self.f(self.w.calls.get_ms_per_game_min)) };
        f()
    }

    unsafe fn eval_dynamic_at_date(
        &self,
        dt: *mut DateTime,
        sd: *mut SeasonDayState,
        out: *mut WeatherEvalOut,
    ) {
        let f: extern "system" fn(*mut DateTime, *mut SeasonDayState, *mut WeatherEvalOut) -> u64 =
            unsafe { std::mem::transmute(self.f(self.w.calls.eval_dynamic_at_date)) };
        f(dt, sd, out);
    }

    unsafe fn set_weather_cycle_season(&self, cycle_hash: u32, season_hash: u32) {
        let f: extern "system" fn(u32, u32) =
            unsafe { std::mem::transmute(self.f(self.w.calls.set_weather_cycle_season)) };
        f(cycle_hash, season_hash);
    }

    unsafe fn clear_forced_weather(&self) {
        let f: extern "system" fn() -> u64 =
            unsafe { std::mem::transmute(self.f(self.w.calls.clear_forced_weather)) };
        f();
    }

    unsafe fn start_overtime_weather(&self, type_idx: u32, dur_sec: f32, persist_after: u8) {
        let f: extern "system" fn(u32, f32, u8) =
            unsafe { std::mem::transmute(self.f(self.w.calls.start_overtime_weather)) };
        f(type_idx, dur_sec, persist_after);
    }

    unsafe fn find_segment_end_time(&self, state: *const SeasonDayState, frac_day: f32) -> f32 {
        let f: extern "system" fn(*const SeasonDayState, f32) -> f32 =
            unsafe { std::mem::transmute(self.f(self.w.calls.find_segment_end_time)) };
        f(state, frac_day)
    }

    unsafe fn find_segment_start_time(&self, state: *const SeasonDayState, frac_day: f32) -> f32 {
        let f: extern "system" fn(*const SeasonDayState, f32) -> f32 =
            unsafe { std::mem::transmute(self.f(self.w.calls.find_segment_start_time)) };
        f(state, frac_day)
    }

    unsafe fn get_time_scale_for_tod(&self, frac_day: f32) -> f32 {
        let f: extern "system" fn(f32) -> f32 =
            unsafe { std::mem::transmute(self.f(self.w.calls.get_time_scale_for_tod)) };
        f(frac_day)
    }

    unsafe fn frac_day_to_hms(&self, frac_day: f32, h: *mut u32, m: *mut u32, s: *mut u32) {
        let f: extern "system" fn(f32, *mut u32, *mut u32, *mut u32) =
            unsafe { std::mem::transmute(self.f(self.w.calls.frac_day_to_hms)) };
        f(frac_day, h, m, s);
    }

    unsafe fn diff_seconds(&self, a: *const DateTime, b: *const DateTime) -> i32 {
        let f: extern "system" fn(*const DateTime, *const DateTime) -> i32 =
            unsafe { std::mem::transmute(self.f(self.w.calls.diff_seconds)) };
        f(a, b)
    }

    unsafe fn add_seconds(&self, dt: *mut DateTime, seconds: i32) {
        let f: extern "system" fn(*mut DateTime, i32) -> u64 =
            unsafe { std::mem::transmute(self.f(self.w.calls.add_seconds)) };
        f(dt, seconds);
    }

    unsafe fn add_days(&self, dt: *mut DateTime, days: i32) {
        let f: extern "system" fn(*mut DateTime, i32) -> u64 =
            unsafe { std::mem::transmute(self.f(self.w.calls.add_days)) };
        f(dt, days);
    }

    unsafe fn epoch_seconds(&self, dt: *const DateTime, epoch_year: u32) -> i32 {
        let f: extern "system" fn(*const DateTime, u32) -> i32 =
            unsafe { std::mem::transmute(self.f(self.w.calls.epoch_seconds)) };
        f(dt, epoch_year)
    }

    unsafe fn days_since_year(&self, dt: *const DateTime, epoch_year: u32) -> i32 {
        let f: extern "system" fn(*const DateTime, u32) -> i32 =
            unsafe { std::mem::transmute(self.f(self.w.calls.days_since_year)) };
        f(dt, epoch_year)
    }
}

fn time_of_day_fraction(dt: &DateTime) -> f32 {
    let h = dt.hour as f32
        + (dt.minute as f32) / 60.0
        + (dt.second as f32) / 3600.0
        + (dt.ms as f32) / 3_600_000.0;
    h / 24.0
}

fn clock_is_valid(c: &DateTime) -> bool {
    (1970..2600).contains(&c.year)
        && (0..12).contains(&c.month)
        && (1..=31).contains(&c.day)
        && (0..24).contains(&c.hour)
        && (0..60).contains(&c.minute)
        && (0..60).contains(&c.second)
}

unsafe fn weather_tables_ready(t: &At) -> bool {
    let g = &t.w.globals;
    let set_count = unsafe { get::<u16>(t.g(g.weather_set_count)) };
    let pat_count = unsafe { get::<u16>(t.g(g.day_patterns_count)) };
    let sets = unsafe { get::<*const SetEntry>(t.g(g.weather_sets_ptr)) };
    let pats = unsafe { get::<*const DayPattern>(t.g(g.day_patterns_ptr)) };
    if set_count < 4 || pat_count == 0 || sets.is_null() || pats.is_null() {
        return false;
    }
    let ci = unsafe { get::<u32>(t.g(g.active_cycle_idx)) };
    let si = unsafe { get::<u32>(t.g(g.active_season_idx)) };
    if ci >= u32::from(set_count) {
        return false;
    }
    let set = unsafe { *sets.add(ci as usize) };
    if set.cycles.is_null() || si >= u32::from(set.count) {
        return false;
    }
    let cyc = unsafe { *set.cycles.add(si as usize) };
    !cyc.days.is_null() && cyc.count > 0
}

unsafe fn get_active_preset_count(t: &At) -> u32 {
    let mgr = unsafe { get::<usize>(t.g(t.w.globals.atmos_preset_mgr_ptr)) };
    if mgr == 0 {
        return 0;
    }
    unsafe { get::<u32>(mgr + 4) }
}

/// Builds the generic <-> seasonal weather equivalence map once from the
/// title's loaded in-memory `DayPattern` `arr_a` / `arr_b` pairs.
unsafe fn ensure_season_map(t: &At) -> &'static RuntimeSeasonMap {
    SEASON_MAP.get_or_init(|| {
        let mut map = RuntimeSeasonMap {
            b_to_a: [-1; MAX_WEATHER_TYPES],
            a_to_b: [[-1; MAX_SUBSEASONS]; MAX_WEATHER_TYPES],
        };
        let g = &t.w.globals;
        let set_count = unsafe { get::<u16>(t.g(g.weather_set_count)) }.min(4);
        let pat_count = usize::from(unsafe { get::<u16>(t.g(g.day_patterns_count)) });
        let sets = unsafe { get::<*const SetEntry>(t.g(g.weather_sets_ptr)) };
        let pats = unsafe { get::<*const DayPattern>(t.g(g.day_patterns_ptr)) };
        if sets.is_null() || pats.is_null() || pat_count == 0 {
            return map;
        }
        for ci in 0..usize::from(set_count) {
            let set = unsafe { *sets.add(ci) };
            if set.cycles.is_null() {
                continue;
            }
            let sub_count = usize::from(set.count).min(2);
            for si in 0..sub_count {
                let rank = ci * 2 + si;
                if rank >= MAX_SUBSEASONS {
                    continue;
                }
                let cyc = unsafe { *set.cycles.add(si) };
                if cyc.days.is_null() {
                    continue;
                }
                for d in 0..usize::from(cyc.count) {
                    let pat_idx = unsafe { *cyc.days.add(d) } as usize;
                    if pat_idx >= pat_count {
                        continue;
                    }
                    let pat = unsafe { *pats.add(pat_idx) };
                    if pat.arr_a.is_null() || pat.arr_b.is_null() {
                        continue;
                    }
                    let n = usize::from(pat.count_a.min(pat.count_b));
                    for j in 0..n {
                        let a = unsafe { *pat.arr_a.add(j) } as usize;
                        let b = unsafe { *pat.arr_b.add(j) } as usize;
                        if a < MAX_WEATHER_TYPES && b < MAX_WEATHER_TYPES {
                            if map.b_to_a[b] < 0 {
                                map.b_to_a[b] = a as i16;
                            }
                            if map.a_to_b[a][rank] < 0 {
                                map.a_to_b[a][rank] = b as i16;
                            }
                        }
                    }
                }
            }
        }
        map
    })
}

/// Scans the active subseason's generic `arr_a` slots directly for `type_idx`.
unsafe fn find_in_season_array_a(
    t: &At,
    type_idx: i32,
    out_day_off: *mut i32,
    out_time_off: *mut f32,
) -> bool {
    if type_idx < 0
        || out_day_off.is_null()
        || out_time_off.is_null()
        || !unsafe { weather_tables_ready(t) }
    {
        return false;
    }
    let g = &t.w.globals;
    let ci = unsafe { get::<u32>(t.g(g.active_cycle_idx)) } as usize;
    let si = unsafe { get::<u32>(t.g(g.active_season_idx)) } as usize;
    let sets = unsafe { get::<*const SetEntry>(t.g(g.weather_sets_ptr)) };
    let pats = unsafe { get::<*const DayPattern>(t.g(g.day_patterns_ptr)) };
    let pat_count = usize::from(unsafe { get::<u16>(t.g(g.day_patterns_count)) });
    let cyc = unsafe { *(*sets.add(ci)).cycles.add(si) };
    let num_days = u32::from(cyc.count);
    if num_days == 0 {
        return false;
    }

    let clk = unsafe { get::<DateTime>(t.g(g.clock)) };
    if !clock_is_valid(&clk) {
        return false;
    }
    let raw_days = unsafe { t.days_since_year(&clk, 1970) }.max(0);
    let base_idx = (raw_days as u32) % num_days;
    let cur_frac = time_of_day_fraction(&clk);

    for d in 0..num_days {
        let idx = ((base_idx + d) % num_days) as usize;
        let pat_idx = unsafe { *cyc.days.add(idx) } as usize;
        if pat_idx >= pat_count {
            continue;
        }
        let pat = unsafe { *pats.add(pat_idx) };
        if pat.arr_a.is_null()
            || pat.cum_times.is_null()
            || pat.count_a == 0
            || pat.count_t < pat.count_a
        {
            continue;
        }
        let mut found = false;
        let mut best_time = 0.0f32;
        let mut best_dist = 2.0f32;
        for j in 0..usize::from(pat.count_a) {
            if unsafe { *pat.arr_a.add(j) } as i32 == type_idx {
                let frac = unsafe { *pat.cum_times.add(j) };
                let dist = (frac - cur_frac).abs();
                if dist < best_dist {
                    best_dist = dist;
                    best_time = frac;
                    found = true;
                }
            }
        }
        if found {
            let mut diff = best_time - cur_frac;
            if diff.abs() < 0.01 {
                diff = 0.0;
            }
            unsafe {
                *out_day_off = d as i32;
                *out_time_off = diff;
            }
            return true;
        }
    }
    false
}

unsafe fn query_story_min_rank(t: &At) -> i32 {
    let g = &t.w.globals;
    let slots = unsafe { get::<u32>(t.g(g.story_cond_slots)) };
    let table = unsafe { get::<usize>(t.g(g.story_cond_table_ptr)) };
    if slots == 0 || table == 0 {
        return 0;
    }
    for &(cond_hash, ci, si) in &t.w.story_stages {
        if unsafe { t.condition_is_active(cond_hash) } {
            return (ci * 2 + si) as i32;
        }
    }
    0
}

// ---------------------------------------------------------------------------
// Detour implementations
// ---------------------------------------------------------------------------

/// Fix 2a: Season-suffix / runtime `DayPattern` lookup + non-negative `day_offset`.
extern "system" fn hook_find_weather_in_season(
    type_idx: i32,
    out_day_off: *mut i32,
    out_time_off: *mut f32,
) -> u8 {
    let t = at();
    let orig: extern "system" fn(i32, *mut i32, *mut f32) -> u8 =
        unsafe { std::mem::transmute(ORIG_FIND_WEATHER_IN_SEASON.load(Ordering::Acquire)) };
    let mut ok = orig(type_idx, out_day_off, out_time_off);

    unsafe {
        if ok == 0 && weather_tables_ready(t) {
            let g = &t.w.globals;
            let ci = get::<u32>(t.g(g.active_cycle_idx)) as usize;
            let si = get::<u32>(t.g(g.active_season_idx)) as usize;
            let rank = ci * 2 + si;

            // 1. Direct scan of the active subseason's generic `arr_a` slots.
            if find_in_season_array_a(t, type_idx, out_day_off, out_time_off) {
                ok = 1;
                tracing::debug!(
                    "weather: matched type #{type_idx} via active subseason arr_a (cycle={ci}, sub={si})"
                );
            }

            // 2. Runtime equivalence graph across loaded `DayPattern` tables.
            if ok == 0
                && type_idx >= 0
                && (type_idx as usize) < MAX_WEATHER_TYPES
                && rank < MAX_SUBSEASONS
            {
                let map = ensure_season_map(t);
                let mut candidate = i32::from(map.a_to_b[type_idx as usize][rank]);
                if candidate < 0 {
                    let canon = map.b_to_a[type_idx as usize];
                    if canon >= 0 && (canon as usize) < MAX_WEATHER_TYPES {
                        candidate = i32::from(map.a_to_b[canon as usize][rank]);
                        if candidate < 0
                            && find_in_season_array_a(
                                t,
                                i32::from(canon),
                                out_day_off,
                                out_time_off,
                            )
                        {
                            ok = 1;
                            tracing::debug!(
                                "weather: remapped type #{type_idx} via canonical #{canon} in arr_a (cycle={ci}, sub={si})"
                            );
                        }
                    }
                }
                if ok == 0 && candidate >= 0 && candidate != type_idx {
                    ok = orig(candidate, out_day_off, out_time_off);
                    if ok != 0 {
                        tracing::debug!(
                            "weather: remapped type #{type_idx} -> #{candidate} (cycle={ci}, sub={si})"
                        );
                    }
                }
            }
        }

        // Keep `*out_day_off >= 0` so negative offsets never push 1970-01-XX
        // into 1969 inside `days_since_year(..., 1970)`.
        if ok != 0 && !out_day_off.is_null() && !out_time_off.is_null() && weather_tables_ready(t) {
            let g = &t.w.globals;
            let ci = get::<u32>(t.g(g.active_cycle_idx)) as usize;
            let si = get::<u32>(t.g(g.active_season_idx)) as usize;
            let sets = get::<*const SetEntry>(t.g(g.weather_sets_ptr));
            let num_days = i32::from((*(*sets.add(ci)).cycles.add(si)).count);
            if num_days > 0 {
                let mut day_off = *out_day_off;
                while day_off < 0 {
                    day_off += num_days;
                }
                let clk = get::<DateTime>(t.g(g.clock));
                let raw_days = t.days_since_year(&clk, 1970);
                if raw_days + day_off <= 0 && *out_time_off < 0.0 {
                    day_off += num_days;
                }
                *out_day_off = day_off;
            }
        }
    }
    ok
}

/// Fix 2b: Never leave `force_type_idx` stuck when `allow_fallback == 0` fails lookup.
extern "system" fn hook_handoff_to_dynamic(type_idx: i32, allow_fallback: u8) {
    let t = at();
    let orig: extern "system" fn(i32, u8) =
        unsafe { std::mem::transmute(ORIG_HANDOFF_TO_DYNAMIC.load(Ordering::Acquire)) };
    orig(type_idx, allow_fallback);

    unsafe {
        let g = &t.w.globals;
        let force = get::<i32>(t.g(g.force_type_idx));
        let over = get::<i32>(t.g(g.over_type_idx));
        if allow_fallback == 0 && force >= 0 && over == -1 {
            tracing::debug!(
                "weather: unmapped handoff for type #{type_idx}, falling back to dynamic"
            );
            orig(type_idx, 1);
            if get::<i32>(t.g(g.force_type_idx)) >= 0 && get::<i32>(t.g(g.over_type_idx)) == -1 {
                t.clear_forced_weather();
            }
        }
    }
}

/// Fix 2c: Also clear `persist_after_over` when `CLEAR_WEATHER_TYPE_PERSIST`
/// runs mid-overtime transition.
extern "system" fn hook_clear_weather_persist() {
    let t = at();
    unsafe {
        let g = &t.w.globals;
        let force = get::<i32>(t.g(g.force_type_idx));
        let over = get::<i32>(t.g(g.over_type_idx));
        let pers_after = get::<u8>(t.g(g.persist_after_over));
        if force < 0 && over != -1 && pers_after == 1 {
            put::<u8>(t.g(g.persist_after_over), 0);
            tracing::debug!("weather: cleared mid-overtime persist flag for type #{over}");
        }
    }
    // Also called directly by the reset hook and the watchdog, which may be
    // placed when this detour is not.
    let orig: extern "system" fn() = unsafe {
        std::mem::transmute(original(
            &ORIG_CLEAR_WEATHER_PERSIST,
            t.w.clear_weather_persist,
        ))
    };
    orig();
}

/// Fix 5: Implement `_RESET_WEATHER_OVERRIDES` (empty lock/unlock stub in this build).
extern "system" fn hook_reset_weather_overrides(ctx: usize) -> i64 {
    let t = at();
    let orig: extern "system" fn(usize) -> i64 =
        unsafe { std::mem::transmute(ORIG_RESET_WEATHER_OVERRIDES.load(Ordering::Acquire)) };
    let ret = orig(ctx);
    if ctx == 0 {
        return ret;
    }

    unsafe {
        // Negative arg count at ctx+16 is a native-ID discovery query, not a script call.
        let arg_count = get::<i32>(ctx + 16);
        if arg_count < 0 {
            return ret;
        }
        t.lock_mutex();
        let g = &t.w.globals;
        let force = get::<i32>(t.g(g.force_type_idx));
        let over = get::<i32>(t.g(g.over_type_idx));
        let freeze = get::<u8>(t.g(g.freeze_weather));
        let pers_after = get::<u8>(t.g(g.persist_after_over));
        if force >= 0 || freeze != 0 || (over != -1 && pers_after == 1) {
            put::<u8>(t.g(g.freeze_weather), 0);
            if over != -1 && pers_after == 1 {
                put::<u8>(t.g(g.persist_after_over), 0);
            }
            hook_clear_weather_persist();
            if get::<i32>(t.g(g.force_type_idx)) >= 0 && get::<i32>(t.g(g.over_type_idx)) == -1 {
                t.clear_forced_weather();
            }
            tracing::debug!("weather: _RESET_WEATHER_OVERRIDES cleared residual lock/freeze");
        }
        t.unlock_mutex();
    }
    ret
}

/// Fix 4: Fix unsigned `(day_idx - 1) % num_days` wraparound on day 0.
extern "system" fn hook_get_prev_day_pattern(state: *const SeasonDayState) -> usize {
    let t = at();
    let orig: extern "system" fn(*const SeasonDayState) -> usize =
        unsafe { std::mem::transmute(ORIG_GET_PREV_DAY_PATTERN.load(Ordering::Acquire)) };
    if state.is_null() || !unsafe { weather_tables_ready(t) } {
        return orig(state);
    }

    unsafe {
        let g = &t.w.globals;
        let s = *state;
        let set_count = get::<u16>(t.g(g.weather_set_count));
        if s.cycle_idx >= u32::from(set_count) {
            return orig(state);
        }
        let sets = get::<*const SetEntry>(t.g(g.weather_sets_ptr));
        let set = *sets.add(s.cycle_idx as usize);
        if set.cycles.is_null() || s.season_idx >= u32::from(set.count) {
            return orig(state);
        }
        let cyc = *set.cycles.add(s.season_idx as usize);
        let num_days = u32::from(cyc.count);
        if cyc.days.is_null() || num_days == 0 {
            return orig(state);
        }

        if s.day_idx == 0 {
            let n = DAY0_WRAPS_FIXED.fetch_add(1, Ordering::Relaxed) + 1;
            if n == 1 || n.is_power_of_two() {
                tracing::debug!("weather: day-0 previous-day wraparound prevented ({n}x)");
            }
        }
        let prev_idx = (s.day_idx + num_days - 1) % num_days;
        let pat_idx = *cyc.days.add(prev_idx as usize) as usize;
        let pat_count = usize::from(get::<u16>(t.g(g.day_patterns_count)));
        if pat_idx >= pat_count {
            return orig(state);
        }
        let pat_base = get::<usize>(t.g(g.day_patterns_ptr));
        pat_base + pat_idx * std::mem::size_of::<DayPattern>()
    }
}

/// Fix 3c: Align forecast/check queries with `time_offset`.
extern "system" fn hook_eval_offset_hours(hours_ahead: f32, out: *mut WeatherEvalOut) {
    let t = at();
    let time_off_hours = unsafe { get::<f32>(t.g(t.w.globals.time_offset)) } * 24.0;
    let orig: extern "system" fn(f32, *mut WeatherEvalOut) =
        unsafe { std::mem::transmute(ORIG_EVAL_OFFSET_HOURS.load(Ordering::Acquire)) };
    orig(hours_ahead + time_off_hours, out);
}

/// Fix 3a: Align Stage-2 overtime release probe and `hold_until_epoch_sec` to
/// the shifted `(clock + day_offset + time_offset)` domain.
extern "system" fn hook_update_overtime(allow_complete: u8) -> u8 {
    let t = at();
    let orig: extern "system" fn(u8) -> u8 =
        unsafe { std::mem::transmute(ORIG_UPDATE_OVERTIME.load(Ordering::Acquire)) };

    unsafe {
        let g = &t.w.globals;
        let over_before = get::<i32>(t.g(g.over_type_idx));
        if over_before == -1 {
            return 0;
        }

        // Guard against 0/0 NaN if duration <= 0 or NaN.
        let mut dur_ms = get::<f32>(t.g(g.over_dur_ms));
        if !(dur_ms > 0.0) {
            dur_ms = 1.0;
            put::<f32>(t.g(g.over_dur_ms), dur_ms);
            put::<f32>(t.g(g.over_rem_ms), 0.0);
        }

        let pers_before = get::<u8>(t.g(g.persist_after_over));
        let rel_pending_before = get::<u8>(t.g(g.release_pending));

        if allow_complete == 0 || rel_pending_before != 1 {
            let done = orig(allow_complete);
            // Fix 2b (overtime completion path): if Stage 1 finished with
            // persist_after_over == 0 and HandoffToDynamic(over_before, 0)
            // left force_type_idx set, release smoothly now that over_type_idx is -1.
            if done != 0
                && allow_complete != 0
                && rel_pending_before == 0
                && pers_before == 0
                && get::<i32>(t.g(g.force_type_idx)) >= 0
                && get::<i32>(t.g(g.over_type_idx)) == -1
            {
                let handoff: extern "system" fn(i32, u8) =
                    std::mem::transmute(original(&ORIG_HANDOFF_TO_DYNAMIC, t.w.handoff_to_dynamic));
                handoff(over_before, 1);
                if get::<i32>(t.g(g.force_type_idx)) >= 0 && get::<i32>(t.g(g.over_type_idx)) == -1
                {
                    t.clear_forced_weather();
                }
                tracing::debug!(
                    "weather: released unmapped overtime handoff for type #{over_before}"
                );
            }
            return done;
        }

        let dt = get::<f32>(t.g(g.frame_dt));
        let next_rem = get::<f32>(t.g(g.over_rem_ms)) - 1000.0 * dt;
        // Match the title's exact completion threshold (`1.0 - min(1.0, next_rem / dur_ms) >= 1.0`).
        if (1.0f32 - (next_rem / dur_ms).min(1.0f32)) < 1.0f32 {
            return orig(allow_complete);
        }

        // Let the title finish Stage 1 cleanly without running its mismatched Stage-2 block.
        let rel_dur = get::<f32>(t.g(g.release_dur));
        put::<u8>(t.g(g.release_pending), 0);
        let done = orig(allow_complete);
        if done == 0 {
            put::<u8>(t.g(g.release_pending), 1);
            return 0;
        }

        let cur_clock = get::<DateTime>(t.g(g.clock));
        if !clock_is_valid(&cur_clock) {
            return 1;
        }

        let mut ms_per_min = t.get_ms_per_game_min();
        if ms_per_min <= 0 {
            ms_per_min = 5000;
        }
        let base_game_sec = (rel_dur * 60_000.0) / (ms_per_min as f32);
        let mut cur_scale = get::<f32>(t.g(g.clock_time_scale));
        if cur_scale <= 0.0 {
            cur_scale = 1.0;
        }

        let day_off = get::<i32>(t.g(g.day_offset));
        let time_off = get::<f32>(t.g(g.time_offset));
        let time_off_sec = (time_off * 86_400.0) as i32;

        let mut probe = cur_clock;
        t.add_seconds(&mut probe, (cur_scale * base_game_sec) as i32);
        let future_scale = t.get_time_scale_for_tod(time_of_day_fraction(&probe));
        if future_scale > cur_scale {
            probe = cur_clock;
            t.add_seconds(&mut probe, (future_scale * base_game_sec) as i32);
        }

        // Include `time_offset` before probing dynamic weather.
        t.add_seconds(&mut probe, time_off_sec);
        let mut probe_copy = probe;
        let mut sd_state = SeasonDayState::default();
        let mut eval_out = WeatherEvalOut::default();
        t.eval_dynamic_at_date(&mut probe_copy, &mut sd_state, &mut eval_out);

        t.start_overtime_weather(eval_out.next_type, rel_dur, 0);
        put::<u8>(t.g(g.release_pending), 0);
        put::<i32>(t.g(g.hold_until_epoch_sec), 0);

        if eval_out.interp < 1.0 {
            let shifted_frac = time_of_day_fraction(&probe_copy);
            let seg_end = t.find_segment_end_time(&sd_state, shifted_frac);
            let seg_start = t.find_segment_start_time(&sd_state, shifted_frac);
            let trans_frac = get::<f32>(t.g(g.transition_frac));
            let hold_frac = (seg_start + trans_frac * (seg_end - seg_start)).clamp(0.0, 0.9999);

            let (mut h, mut m, mut s) = (0u32, 0u32, 0u32);
            t.frac_day_to_hms(hold_frac, &mut h, &mut m, &mut s);

            // Compute `hold_until` in the same shifted clock domain as expiry checks.
            let mut shifted_now = cur_clock;
            t.add_days(&mut shifted_now, day_off);
            t.add_seconds(&mut shifted_now, time_off_sec);

            let mut hold_date = shifted_now;
            hold_date.hour = h.min(23) as i32;
            hold_date.minute = m.min(59) as i32;
            hold_date.second = s.min(59) as i32;
            hold_date.ms = 0;

            if t.diff_seconds(&shifted_now, &hold_date) < 0 {
                t.add_days(&mut hold_date, 1);
            }
            put::<i32>(
                t.g(g.hold_until_epoch_sec),
                t.epoch_seconds(&hold_date, 1970),
            );
        }

        tracing::debug!(
            "weather: synced Stage-2 release -> type #{} (rel={rel_dur:.0}s, hold={})",
            eval_out.next_type,
            get::<i32>(t.g(g.hold_until_epoch_sec))
        );
    }
    1
}

extern "system" fn hook_weather_clock_save(save_buf: usize) -> i64 {
    let orig: extern "system" fn(usize) -> i64 =
        unsafe { std::mem::transmute(ORIG_WEATHER_CLOCK_SAVE.load(Ordering::Acquire)) };
    let ret = orig(save_buf);
    if let Ok(mut wd) = watchdog().lock() {
        wd.last_save_at = Some(Instant::now());
    }
    ret
}

extern "system" fn hook_weather_clock_load(save_buf: usize) -> u64 {
    let orig: extern "system" fn(usize) -> u64 =
        unsafe { std::mem::transmute(ORIG_WEATHER_CLOCK_LOAD.load(Ordering::Acquire)) };
    let ret = orig(save_buf);
    PENDING_SEASON_SYNC.store(true, Ordering::Release);
    STATE_LOGGED.store(false, Ordering::Relaxed);
    if let Ok(mut wd) = watchdog().lock() {
        wd.lock_accum_sec = 0.0;
        wd.mission_ended_at = None;
    }
    ret
}

unsafe fn release_weather_lock_on_game_thread(t: &At, reason: &str) {
    unsafe {
        t.lock_mutex();
        let g = &t.w.globals;
        let old_force = get::<i32>(t.g(g.force_type_idx));
        let old_freeze = get::<u8>(t.g(g.freeze_weather));

        put::<u8>(t.g(g.freeze_weather), 0);
        put::<i32>(t.g(g.override_type_idx), -1);
        put::<u8>(t.g(g.release_pending), 0);
        if get::<i32>(t.g(g.over_type_idx)) != -1 && get::<u8>(t.g(g.persist_after_over)) == 1 {
            put::<u8>(t.g(g.persist_after_over), 0);
        }
        if get::<i32>(t.g(g.force_type_idx)) >= 0 {
            hook_clear_weather_persist();
            if get::<i32>(t.g(g.force_type_idx)) >= 0 && get::<i32>(t.g(g.over_type_idx)) == -1 {
                t.clear_forced_weather();
            }
        }
        t.unlock_mutex();
        tracing::info!(
            "weather: released orphaned lock (force=#{old_force}, frozen={old_freeze}) — {reason}"
        );
    }
}

unsafe fn sync_season_on_game_thread(t: &At, target_rank: i32) {
    if !(0..MAX_SUBSEASONS as i32).contains(&target_rank) {
        return;
    }
    let dst_ci = (target_rank as usize) / 2;
    let dst_si = (target_rank as usize) % 2;
    unsafe {
        let g = &t.w.globals;
        let set_count = usize::from(get::<u16>(t.g(g.weather_set_count)));
        let sets = get::<*const SetEntry>(t.g(g.weather_sets_ptr));
        if sets.is_null() || dst_ci >= set_count {
            return;
        }
        let set = *sets.add(dst_ci);
        if set.cycles.is_null() || dst_si >= usize::from(set.count) {
            return;
        }
        let cyc = *set.cycles.add(dst_si);
        let cur_ci = get::<u32>(t.g(g.active_cycle_idx));
        let cur_si = get::<u32>(t.g(g.active_season_idx));

        t.lock_mutex();
        t.set_weather_cycle_season(set.hash, cyc.hash);
        t.unlock_mutex();
        tracing::info!(
            "weather: synced season ({cur_ci}, {cur_si}) -> ({dst_ci}, {dst_si}) (DOY {})",
            cyc.day_of_year
        );
    }
}

/// Fix 3b (stale hold timer), Fix 6 (monotonic season sync), and Fix 7
/// (free-roam orphaned-lock watchdog).
extern "system" fn hook_update_dynamic() {
    let t = at();
    let orig: extern "system" fn() =
        unsafe { std::mem::transmute(ORIG_UPDATE_DYNAMIC.load(Ordering::Acquire)) };
    // The rain-preset repair rides this tick (the one hook `LARP_RAIN_FIX`
    // places on its own when the weather fix is off). Its table is made again
    // at a load, so it looks again every couple of seconds — with reads alone
    // while the table the last pass repaired is still the one loaded, and a
    // walk (once) when it is not.
    if RAIN_FIX.load(Ordering::Acquire) && rain_due() {
        // SAFETY: the title's structures, on the game thread, inside its own
        // weather update.
        unsafe { apply_rain_fix(t) };
    }
    // With a hook missing, the title's own update alone: the checks below
    // assume all eleven (a half-patched title is not driven).
    if !ALL_PLACED.load(Ordering::Acquire) {
        orig();
        return;
    }

    // Fix 3b: Clear expired or mismatched hold timer before dynamic evaluation.
    unsafe {
        let g = &t.w.globals;
        let hold = get::<i32>(t.g(g.hold_until_epoch_sec));
        if hold > 0 {
            let clk = get::<DateTime>(t.g(g.clock));
            if clock_is_valid(&clk) {
                let mut shifted = clk;
                let day_off = get::<i32>(t.g(g.day_offset));
                let time_off = get::<f32>(t.g(g.time_offset));
                t.add_days(&mut shifted, day_off);
                t.add_seconds(&mut shifted, (time_off * 86_400.0) as i32);
                let now_sec = i64::from(t.epoch_seconds(&shifted, 1970));
                let hold64 = i64::from(hold);
                if hold64 < now_sec || hold64 > now_sec + 86_400 {
                    put::<i32>(t.g(g.hold_until_epoch_sec), 0);
                    tracing::debug!(
                        "weather: cleared stale/mismatched hold timer ({:+}h)",
                        (hold64 - now_sec) / 3600
                    );
                }
            }
        }
    }

    orig();

    unsafe {
        if !weather_tables_ready(t) {
            return;
        }
        let g = &t.w.globals;
        let clk = get::<DateTime>(t.g(g.clock));
        if !clock_is_valid(&clk) {
            return;
        }

        // Prime the runtime `DayPattern` map once tables are populated.
        let _ = ensure_season_map(t);

        let now = Instant::now();
        let on_mission = get::<u8>(t.g(g.on_mission_flag));
        let active_presets = get_active_preset_count(t);
        let clock_paused = get::<u8>(t.g(g.clock_paused_flag));
        let force_type = get::<i32>(t.g(g.force_type_idx));
        let over_type = get::<i32>(t.g(g.over_type_idx));
        let pers_after = get::<u8>(t.g(g.persist_after_over));
        let rel_pending = get::<u8>(t.g(g.release_pending));
        let frozen = get::<u8>(t.g(g.freeze_weather));
        let script_prev = get::<i32>(t.g(g.script_trans_prev));
        let script_next = get::<i32>(t.g(g.script_trans_next));
        let cur_ci = get::<u32>(t.g(g.active_cycle_idx));
        let cur_si = get::<u32>(t.g(g.active_season_idx));
        let cur_rank = (cur_ci * 2 + cur_si) as i32;
        let story_min_rank = query_story_min_rank(t);
        if !STATE_LOGGED.swap(true, Ordering::Relaxed) {
            // Once per start and per save load: whether a lock or a stale
            // season holds the weather (-1: no forced or timed type).
            tracing::info!(
                "weather: state: season ({cur_ci}, {cur_si}) rank {cur_rank}, story rank {story_min_rank}, forced type {force_type}, frozen {frozen}, timed type {over_type}, on mission {on_mission}, presets {active_presets}"
            );
        }

        let release_in_flight = rel_pending != 0 || (over_type != -1 && pers_after == 0);
        let script_trans_active = script_prev != -1 && script_next != -1;

        let mut release_reason: Option<&'static str> = None;
        let mut sync_target: Option<i32> = None;

        if let Ok(mut wd) = watchdog().lock() {
            let elapsed_sec = wd
                .last_tick_at
                .map(|prev| now.saturating_duration_since(prev).as_secs_f32().min(0.25))
                .unwrap_or(0.0);
            wd.last_tick_at = Some(now);

            let sec_key = clk.hour * 3600 + clk.minute * 60 + clk.second;
            if sec_key != wd.last_clock_sec_key {
                wd.last_clock_sec_key = sec_key;
                wd.last_clock_adv_at = Some(now);
            }
            let clock_running = clock_paused == 0
                && wd
                    .last_clock_adv_at
                    .is_some_and(|t0| now.saturating_duration_since(t0) < CLOCK_RUNNING_WINDOW);

            if (wd.prev_on_mission != 0 && on_mission == 0)
                || (wd.prev_active_presets > 0 && active_presets == 0)
            {
                wd.mission_ended_at = Some(now);
                wd.lock_accum_sec = 0.0;
            }
            wd.prev_on_mission = on_mission;
            wd.prev_active_presets = active_presets;

            if story_min_rank != wd.last_story_rank {
                if wd.last_story_rank >= 0 && story_min_rank > wd.last_story_rank {
                    PENDING_SEASON_SYNC.store(true, Ordering::Release);
                }
                wd.last_story_rank = story_min_rank;
            }

            // Fix 6: Monotonic season reconciliation (never demotes subseasons).
            if PENDING_SEASON_SYNC.load(Ordering::Acquire) {
                if story_min_rank <= cur_rank {
                    PENDING_SEASON_SYNC.store(false, Ordering::Release);
                } else if on_mission == 0
                    && active_presets == 0
                    && force_type < 0
                    && frozen == 0
                    && over_type == -1
                    && !script_trans_active
                {
                    PENDING_SEASON_SYNC.store(false, Ordering::Release);
                    sync_target = Some(story_min_rank);
                }
            }

            // Fix 7: Free-roam orphaned-lock / freeze watchdog.
            let has_lock = force_type >= 0 || frozen != 0;
            let in_freeroam = on_mission == 0
                && active_presets == 0
                && !release_in_flight
                && !script_trans_active;
            if has_lock && in_freeroam {
                if force_type != wd.tracked_lock_type || frozen != wd.tracked_frozen {
                    wd.tracked_lock_type = force_type;
                    wd.tracked_frozen = frozen;
                    wd.lock_accum_sec = 0.0;
                }
                let recent_mission = wd
                    .mission_ended_at
                    .is_some_and(|t0| now.saturating_duration_since(t0) < RECENT_WINDOW);
                let recent_save = wd
                    .last_save_at
                    .is_some_and(|t0| now.saturating_duration_since(t0) < RECENT_WINDOW);
                let (target_sec, why) = if recent_mission {
                    (POST_MISSION_GRACE_SEC, "post-mission grace elapsed")
                } else if recent_save {
                    (POST_SAVE_GRACE_SEC, "post-save grace elapsed")
                } else {
                    (FREEROAM_TIMEOUT_SEC, "free-roam timeout elapsed")
                };
                if clock_running {
                    wd.lock_accum_sec += elapsed_sec;
                    if wd.lock_accum_sec >= target_sec {
                        wd.lock_accum_sec = 0.0;
                        wd.tracked_lock_type = -2;
                        wd.tracked_frozen = 0;
                        wd.mission_ended_at = None;
                        release_reason = Some(why);
                    }
                }
            } else {
                wd.lock_accum_sec = 0.0;
                wd.tracked_lock_type = -2;
                wd.tracked_frozen = 0;
            }
        }

        if let Some(target_rank) = sync_target {
            sync_season_on_game_thread(t, target_rank);
        }
        if let Some(why) = release_reason {
            release_weather_lock_on_game_thread(t, why);
        }
    }
}

// ---------------------------------------------------------------------------
// Rain-preset fix (`LARP_RAIN_FIX`)
//
// Ported from KetcappDev's Larp-Universal-Rain-Fix (MIT, 2026-12-08), an
// external PowerShell script that wrote the running game's memory. The logic
// is the same: every weather type names a precipitation preset, and the rainy
// types the cycle uses point at regional presets with no rainfall, so clouds
// roll in and nothing falls. Types whose kind is rainy are pointed at the
// game's own wet preset for that kind. Nothing here touches the season.
//
// The precipitation-intensity base choice and atmosphere-modifier sync are
// adapted from VODKA PR #4407 (GPL-3.0-or-later). Unlike upstream's dynamic
// state machine, this fix keeps its static patch: it never restores a dry
// preset, and it does not write a rainfall amount into a shared preset.
// ---------------------------------------------------------------------------

/// Weather-type record stride in the loaded table.
const TYPE_STRIDE: usize = 0x38;
/// The type's `ModAtmosphere` timecycle modifier hash (0 when it has none).
const TYPE_ATMOSPHERE: usize = 0x04;
/// Precipitation preset pointer, in a weather-type record.
const TYPE_PRESET: usize = 0x28;
/// Kind-name record pointer, in a weather-type record.
const TYPE_KIND: usize = 0x30;
/// The eight Mod* modifier words after the record's name hash.
const MODIFIER_WORDS: usize = 8;
/// Rainfall, in a precipitation preset.
const PRESET_RAIN: usize = 0x18;
/// The first types are the built-in kinds, among them the five wet presets
/// this fix copies (`8` rain, `10` thunderstorm, `11` hurricane, `12` shower,
/// `7` drizzle); the cycle's own types follow them.
const FIRST_CYCLED_TYPE: u32 = 17;
const MAX_TYPE_COUNT: u32 = 512;
const MAX_RAINY_TYPES: usize = 128;
const RAIN_RECHECK: Duration = Duration::from_secs(2);
/// The built-in types whose wet presets and atmospheres the fix copies.
const RAIN_BASES: [u32; 5] = [7, 8, 10, 11, 12];

#[derive(Clone, Copy)]
struct RainBase {
    preset: usize,
    atmosphere: u32,
}

/// Kind-name hash -> the built-in type whose precipitation preset rains like
/// it. Heavy rain and thunderstorms take the thunderstorm preset and a
/// tropical storm the hurricane's, as in KetcappDev's fix; those presets lose
/// their regional wind, and the type keeps its own kind.
const RAINY_KINDS: [(u32, u32); 6] = [
    (0x54a6_9840, 8),  // rain
    (0x7d71_0bf6, 10), // heavy rain
    (0xe726_79d5, 12), // shower
    (0x995c_7f44, 7),  // drizzle
    (0x7c1c_4a13, 10), // thunderstorm
    (0x6515_d1fa, 11), // tropical storm
];

/// The base type that rains for a wet kind (its name hash), if it is one.
fn rainy_base(kind: u32) -> Option<usize> {
    RAINY_KINDS
        .iter()
        .find(|&&(hash, _)| hash == kind)
        .map(|&(_, base)| base as usize)
}

/// The rain strength encoded in a `ModPrecipitation` tag (0 for `W_MOD_precip_0`).
fn precipitation_intensity(tag: u32) -> Option<f32> {
    Some(match tag {
        0x03AB_85B6 => 0.0,                             // W_MOD_precip_0
        0xCCF4_59BC | 0x2F81_3006 | 0xF959_E7D1 => 0.2, // *_20_*
        0x342D_C4B6 | 0xDAB7_C79C | 0xE45B_8E26 => 0.4, // *_40_*
        0x2C20_7B4E | 0x7534_96AE | 0xF10E_1333 => 0.6, // *_60_*
        0xCE5F_F86F | 0x341E_67D4 | 0x2574_1297 => 0.8, // *_80_*
        0x2ADD_2736 | 0x2045_4440 | 0x60CE_51BB => 1.0, // *_100_*
        _ => return None,
    })
}

/// The first of the type's eight modifier words that names a precipitation
/// strength. Unknown words are skipped; no match leaves the old mapping.
fn precipitation_tag(words: &[u32; MODIFIER_WORDS]) -> Option<u32> {
    words
        .iter()
        .copied()
        .find(|&v| precipitation_intensity(v).is_some())
}

/// The rainy base type for a wet kind, using the type's `ModPrecipitation` tag
/// for showers so the visible rain matches the stronger rain-audio modifier:
/// 60/80/100 rain -> RAIN, 40 rain -> DRIZZLE, HeavyRain -> THUNDERSTORM.
fn rainy_base_for(kind: u32, precipitation: Option<u32>) -> Option<usize> {
    let base = rainy_base(kind)?;
    if base != 12 {
        return Some(base);
    }
    let Some(tag) = precipitation else {
        return Some(base);
    };
    Some(match tag {
        0xF959_E7D1 | 0xE45B_8E26 | 0xF10E_1333 | 0x2574_1297 | 0x60CE_51BB => 10,
        0x7534_96AE | 0x341E_67D4 | 0x2045_4440 => 8,
        0xDAB7_C79C => 7,
        _ => base,
    })
}

/// The base the pass picks: the tag-aware choice when the atmosphere sync is
/// on, and the original kind-only mapping when it is off.
fn rainy_base_selected(kind: u32, precipitation: Option<u32>, sync: bool) -> Option<usize> {
    if sync {
        rainy_base_for(kind, precipitation)
    } else {
        rainy_base(kind)
    }
}

/// The atmosphere word to write into a rainy type: the base's word when sync
/// is on and the type's own differs. `None` leaves the word alone (already
/// matching, or the sync is off).
fn rain_atmosphere_sync(current: u32, base: u32, sync: bool) -> Option<u32> {
    (sync && current != base).then_some(base)
}

/// `LARP_RAIN_FIX=1` (`on`, `true`, `yes`), read once at install.
static RAIN_FIX: AtomicBool = AtomicBool::new(false);
/// `LARP_RAIN_ATMOSPHERE_SYNC`: on unless `0`, `off`, `false` or `no`.
static RAIN_ATMOSPHERE_SYNC: AtomicBool = AtomicBool::new(true);
/// One warning for a table that is not the layout this fix was made for.
static RAIN_WARNED: AtomicBool = AtomicBool::new(false);
static RAIN_START: OnceLock<Instant> = OnceLock::new();
static RAIN_LAST_CHECK_MS: AtomicU64 = AtomicU64::new(u64::MAX);

fn rain_enabled() -> bool {
    matches!(
        std::env::var("LARP_RAIN_FIX")
            .ok()
            .as_deref()
            .map(|s| s.trim().to_ascii_lowercase())
            .as_deref(),
        Some("1" | "on" | "true" | "yes")
    )
}

/// Whether a `LARP_RAIN_ATMOSPHERE_SYNC` value leaves the sync on: unset, empty
/// or anything but `0`, `off`, `false` and `no` keeps it on.
fn rain_atmosphere_sync_is_on(value: Option<&str>) -> bool {
    !matches!(
        value.map(|s| s.trim().to_ascii_lowercase()).as_deref(),
        Some("0" | "off" | "false" | "no")
    )
}

fn rain_atmosphere_sync_enabled() -> bool {
    rain_atmosphere_sync_is_on(std::env::var("LARP_RAIN_ATMOSPHERE_SYNC").ok().as_deref())
}

/// Every two seconds, as the script's own loop did: the table is only made
/// again at a load, so this is how a rebuilt table is noticed — and while it is
/// not rebuilt the check is reads alone (`rain_repair_stands`), not a walk.
fn rain_due() -> bool {
    let start = RAIN_START.get_or_init(Instant::now);
    let now = start.elapsed().as_millis() as u64;
    let last = RAIN_LAST_CHECK_MS.load(Ordering::Relaxed);
    if last != u64::MAX && now.saturating_sub(last) < RAIN_RECHECK.as_millis() as u64 {
        return false;
    }
    RAIN_LAST_CHECK_MS.store(now, Ordering::Relaxed);
    true
}

fn warn_rain_layout() {
    if !RAIN_WARNED.swap(true, Ordering::Relaxed) {
        tracing::warn!(
            "weather: rain fix: the weather type table is not the layout this fix was made for; nothing changed"
        );
    }
}

/// The lowest address title data can be at: below the first 64 KiB is the null
/// page, never a table.
const NULL_FLOOR: usize = 0x1_0000;
/// The x86-64 canonical user-space limit (exclusive); above it lie the
/// kernel's addresses, which a user read must never follow.
const USER_LIMIT: usize = 0x0000_7FFF_FFFF_0000;
const PAGE: usize = 0x1000;

/// The end of a read that the address space cannot refuse: `None` for an
/// address below the null-page floor or above the canonical user limit, one the
/// alignment rule refuses, or a length that runs off the address space.
fn read_end(address: usize, len: usize, align: usize) -> Option<usize> {
    if address == 0 || address < NULL_FLOOR || address % align != 0 {
        return None;
    }
    let end = address.checked_add(len)?;
    (end <= USER_LIMIT).then_some(end)
}

/// One region the title's memory manager reported: a run of pages with one
/// state and one protection, so what was said of it holds for every address
/// inside it.
#[derive(Clone, Copy, Default)]
struct Readable {
    base: usize,
    end: usize,
}

/// The region containing `page`, its end, and whether it may be read; `None`
/// when the query itself failed.
fn query_region(page: usize) -> Option<(usize, usize, bool)> {
    // SAFETY: MEMORY_BASIC_INFORMATION is plain data.
    let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: VirtualQuery only reports on the range asked about; it does not
    // read the queried memory.
    let asked = unsafe {
        VirtualQuery(
            page as *const std::ffi::c_void,
            &mut info,
            std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
        )
    };
    if asked == 0 {
        return None;
    }
    let readable = info.State == MEM_COMMIT
        && info.Protect & (PAGE_GUARD | PAGE_NOACCESS) == 0
        && [
            PAGE_READONLY,
            PAGE_READWRITE,
            PAGE_EXECUTE_READ,
            PAGE_EXECUTE_READWRITE,
            PAGE_WRITECOPY,
            PAGE_EXECUTE_WRITECOPY,
        ]
        .contains(&(info.Protect & 0xff));
    let base = info.BaseAddress as usize;
    Some((base, base.saturating_add(info.RegionSize), readable))
}

/// Regions one pass has already had reported readable. A type table holds
/// hundreds of pointers into a handful of regions (the table, its kind records,
/// its presets), so this answers a walk with a query a region instead of a
/// query a record. Only the pass that fills it uses it: an answer is good for
/// as long as the protection it was given under.
const READABLE_REGIONS: usize = 4;

#[derive(Default)]
struct ReadableRegions {
    slots: [Readable; READABLE_REGIONS],
    next: usize,
}

impl ReadableRegions {
    /// Whether `len` bytes at `address` may be read, answering from a region
    /// this pass already had reported readable and asking for the rest.
    fn readable(&mut self, address: usize, len: usize, align: usize) -> bool {
        let Some(end) = read_end(address, len, align) else {
            return false;
        };
        for slot in &self.slots {
            if slot.base < slot.end && address >= slot.base && end <= slot.end {
                return true;
            }
        }
        let mut page = address & !(PAGE - 1);
        let mut first: Option<Readable> = None;
        while page < end {
            let Some((base, region_end, readable)) = query_region(page) else {
                return false;
            };
            if !readable || region_end <= page {
                return false;
            }
            if first.is_none() {
                first = Some(Readable {
                    base,
                    end: region_end,
                });
            }
            page = region_end;
        }
        if let Some(region) = first {
            self.slots[self.next] = region;
            self.next = (self.next + 1) % READABLE_REGIONS;
        }
        true
    }
}

/// Whether `len` bytes at `address` may be read: above the null-page floor,
/// below the canonical user limit, aligned to `align`, and every page they
/// touch committed and readable (not `PAGE_NOACCESS`, not `PAGE_GUARD`). A
/// table a load is rebuilding fails one of these; the pass is skipped and
/// tried again on the next tick.
fn range_readable(address: usize, len: usize, align: usize) -> bool {
    ReadableRegions::default().readable(address, len, align)
}

#[cfg(test)]
mod bounds_tests {
    use super::*;

    #[repr(align(8))]
    struct Good([u8; 16]);

    #[test]
    fn rain_bounds_reject_null_low_high_and_misaligned() {
        static GOOD: Good = Good([7; 16]);
        let good = GOOD.0.as_ptr() as usize;
        assert!(range_readable(good, 8, 8));
        assert!(range_readable(good, 4, 4));
        assert!(!range_readable(0, 8, 8));
        assert!(!range_readable(NULL_FLOOR - 8, 8, 8));
        assert!(!range_readable(USER_LIMIT, 8, 8));
        assert!(!range_readable(0xFFFF_8000_0000_0000, 8, 8));
        assert!(!range_readable(good + 1, 4, 8));
    }

    /// The per-pass region cache answers the second read inside a region the
    /// first one queried, and refuses everything the plain check refuses: one
    /// pass over a table must not change what the pass may read.
    #[test]
    fn readable_regions_agree_with_a_fresh_check() {
        static GOOD: Good = Good([3; 16]);
        static OTHER: Good = Good([4; 16]);
        let good = GOOD.0.as_ptr() as usize;
        let other = OTHER.0.as_ptr() as usize;
        let mut regions = ReadableRegions::default();
        for &(at, len, align) in &[
            (good, 8usize, 8usize),
            (good + 8, 8, 8),
            (good, 16, 8),
            (other, 4, 4),
            (other + 1, 4, 8),
            (0, 8, 8),
            (NULL_FLOOR - 8, 8, 8),
            (USER_LIMIT, 8, 8),
            (0xFFFF_8000_0000_0000, 8, 8),
            (usize::MAX & !7, 8, 8),
        ] {
            assert_eq!(
                regions.readable(at, len, align),
                range_readable(at, len, align),
                "address {at:#x} length {len} align {align}"
            );
        }
        // Answered from the cached region now, not asked again.
        assert!(regions.readable(good + 4, 4, 4));
    }
}

#[cfg(test)]
mod rain_tests {
    use super::*;

    const SHOWER: u32 = 0xE726_79D5;

    #[test]
    fn precipitation_intensity_table_and_unknown_tags() {
        for (tag, expected) in [
            (0x03AB_85B6, Some(0.0)),
            (0xCCF4_59BC, Some(0.2)),
            (0x2F81_3006, Some(0.2)),
            (0xF959_E7D1, Some(0.2)),
            (0x342D_C4B6, Some(0.4)),
            (0xDAB7_C79C, Some(0.4)),
            (0xE45B_8E26, Some(0.4)),
            (0x2C20_7B4E, Some(0.6)),
            (0x7534_96AE, Some(0.6)),
            (0xF10E_1333, Some(0.6)),
            (0xCE5F_F86F, Some(0.8)),
            (0x341E_67D4, Some(0.8)),
            (0x2574_1297, Some(0.8)),
            (0x2ADD_2736, Some(1.0)),
            (0x2045_4440, Some(1.0)),
            (0x60CE_51BB, Some(1.0)),
        ] {
            assert_eq!(precipitation_intensity(tag), expected, "tag {tag:#010x}");
        }
        for tag in [0, 1, 0x1234_5678, u32::MAX] {
            assert_eq!(precipitation_intensity(tag), None, "tag {tag:#010x}");
        }
    }

    #[test]
    fn shower_precipitation_tags_pick_a_matching_base() {
        // 100/60/80_rain and 100_HeavyRain map to RAIN or THUNDERSTORM.
        for tag in [0x7534_96AE, 0x341E_67D4, 0x2045_4440] {
            assert_eq!(rainy_base_for(SHOWER, Some(tag)), Some(8));
        }
        for tag in [
            0xF959_E7D1,
            0xE45B_8E26,
            0xF10E_1333,
            0x2574_1297,
            0x60CE_51BB,
        ] {
            assert_eq!(rainy_base_for(SHOWER, Some(tag)), Some(10));
        }
        // 40_rain -> DRIZZLE (0.4); 20_rain stays SHOWER (0.2).
        assert_eq!(rainy_base_for(SHOWER, Some(0xDAB7_C79C)), Some(7));
        assert_eq!(rainy_base_for(SHOWER, Some(0x2F81_3006)), Some(12));
    }

    #[test]
    fn rainy_kinds_mapping_is_unchanged_when_sync_is_off() {
        for &(kind, default) in &RAINY_KINDS {
            assert_eq!(rainy_base(kind), Some(default as usize));
            for precipitation in [
                None,
                Some(0xF959_E7D1),
                Some(0x2045_4440),
                Some(0xDAB7_C79C),
                Some(0x2F81_3006),
                Some(0x03AB_85B6),
            ] {
                assert_eq!(
                    rainy_base_selected(kind, precipitation, false),
                    Some(default as usize)
                );
            }
        }
        // On, only the shower base follows the tag; other kinds keep theirs.
        assert_eq!(
            rainy_base_selected(SHOWER, Some(0x2045_4440), true),
            Some(8)
        );
        assert_eq!(
            rainy_base_selected(0x54a6_9840, Some(0x2045_4440), true),
            Some(8)
        );
        assert_eq!(
            rainy_base_selected(0x7d71_0bf6, Some(0x2F81_3006), true),
            Some(10)
        );
        assert_eq!(
            rainy_base_selected(0x995c_7f44, Some(0x2045_4440), true),
            Some(7)
        );
        assert_eq!(
            rainy_base_selected(0x7c1c_4a13, Some(0x2F81_3006), true),
            Some(10)
        );
        assert_eq!(
            rainy_base_selected(0x6515_d1fa, Some(0x2045_4440), true),
            Some(11)
        );
    }

    #[test]
    fn precipitation_tag_missing_or_unknown_falls_back() {
        let words = [0u32; MODIFIER_WORDS];
        assert_eq!(precipitation_tag(&words), None);
        assert_eq!(precipitation_tag(&[0x1234_5678; MODIFIER_WORDS]), None);
        let mut found = words;
        found[0] = 0x1234_5678;
        found[5] = 0x2045_4440;
        assert_eq!(precipitation_tag(&found), Some(0x2045_4440));
        // Missing or zero-strength precipitation leaves the shower base.
        assert_eq!(rainy_base_for(SHOWER, None), Some(12));
        assert_eq!(rainy_base_for(SHOWER, Some(0x03AB_85B6)), Some(12));
        assert_eq!(rainy_base_for(0, Some(0x2045_4440)), None);
        // The eight modifier words lie inside the record, before the preset.
        assert_eq!(TYPE_ATMOSPHERE + MODIFIER_WORDS * 4, 0x24);
        assert!(TYPE_ATMOSPHERE + MODIFIER_WORDS * 4 <= TYPE_PRESET);
        assert!(TYPE_PRESET + std::mem::size_of::<usize>() <= TYPE_KIND);
        assert!(TYPE_ATMOSPHERE + std::mem::size_of::<u32>() <= TYPE_STRIDE);
    }

    #[test]
    fn atmosphere_word_is_copied_kept_and_left_alone_when_off() {
        let own = 0x0000_00A1u32;
        let base = 0x0000_00B2u32;
        // Copied when it differs, kept (no write) when it already matches.
        assert_eq!(rain_atmosphere_sync(own, base, true), Some(base));
        assert_eq!(rain_atmosphere_sync(base, base, true), None);
        // Off restores the old mapping: never touch the type's atmosphere.
        assert_eq!(rain_atmosphere_sync(own, base, false), None);
        assert_eq!(rain_atmosphere_sync(own, 0, true), Some(0));
        assert_eq!(rain_atmosphere_sync(0, base, true), Some(base));
    }

    #[test]
    fn rain_switch_defaults_on_and_disabled_values_turn_it_off() {
        assert!(rain_atmosphere_sync_is_on(None));
        assert!(rain_atmosphere_sync_is_on(Some("")));
        for value in ["0", "off", "false", "no", " OFF ", "False", "NO"] {
            assert!(!rain_atmosphere_sync_is_on(Some(value)), "{value:?}");
        }
        for value in ["1", "on", "true", "yes", "anything"] {
            assert!(rain_atmosphere_sync_is_on(Some(value)), "{value:?}");
        }
    }

    #[test]
    fn reset_atmosphere_word_sends_the_next_check_back_to_the_walk() {
        #[repr(align(8))]
        struct Owned {
            preset: usize,
            atmosphere: u32,
        }
        let mut owned = Owned {
            preset: 0x1234,
            atmosphere: 0x0000_00B2,
        };
        let preset_at = std::ptr::addr_of_mut!(owned.preset) as usize;
        let atmosphere_at = std::ptr::addr_of_mut!(owned.atmosphere) as usize;
        let mut fixed = [(0usize, 0usize); MAX_RAINY_TYPES];
        fixed[0] = (preset_at, 0x1234);
        let mut fixed_atmosphere = [(0usize, 0u32); MAX_RAINY_TYPES];
        fixed_atmosphere[0] = (atmosphere_at, 0x0000_00B2);
        let repaired = RainRepair {
            valid: true,
            count: 20,
            table: 0,
            table_len: 0,
            fixed,
            fixed_count: 1,
            fixed_atmosphere,
            fixed_atmosphere_count: 1,
        };
        // SAFETY: the test owns the two live fields the record names.
        unsafe {
            assert!(rain_owned_fields_stand(&repaired));
            // A rebuilt table puts the type's own atmosphere back: the check
            // fails so the next tick walks and copies the base word again.
            put::<u32>(atmosphere_at, 0x0000_00A1);
            assert!(!rain_owned_fields_stand(&repaired));
            put::<u32>(atmosphere_at, 0x0000_00B2);
            assert!(rain_owned_fields_stand(&repaired));
            // A reset preset is detected the same way.
            put::<usize>(preset_at, 0x5678);
            assert!(!rain_owned_fields_stand(&repaired));
        }
    }
}

/// What the last finished pass left behind: the table it repaired and every
/// preset it owns there. The repair rides a check that runs every two seconds,
/// and walking a few hundred records — asking the address space about each
/// record, its kind and its preset — on the title's weather thread every two
/// seconds is what a hitch every two seconds was. With this, a check over a
/// table already repaired reads the two globals and one word a type changed.
struct RainRepair {
    /// Set only by a pass that finished over a whole table; a pass that stopped
    /// early leaves it false, so the next check walks again.
    valid: bool,
    count: u32,
    table: usize,
    table_len: usize,
    /// `(preset field, the preset that field holds)` for every rainy type it
    /// owns: the ones it wrote and the ones already pointing at the target.
    fixed: [(usize, usize); MAX_RAINY_TYPES],
    fixed_count: usize,
    /// `(atmosphere field, the atmosphere word that field holds)` for every
    /// rainy type whose atmosphere it synced to its base type's.
    fixed_atmosphere: [(usize, u32); MAX_RAINY_TYPES],
    fixed_atmosphere_count: usize,
}

impl Default for RainRepair {
    fn default() -> Self {
        Self {
            valid: false,
            count: 0,
            table: 0,
            table_len: 0,
            fixed: [(0, 0); MAX_RAINY_TYPES],
            fixed_count: 0,
            fixed_atmosphere: [(0, 0); MAX_RAINY_TYPES],
            fixed_atmosphere_count: 0,
        }
    }
}

/// Checks in a row a table may be read with a rainy type still unreadable
/// before the repair records what it has. A table a load is making settles in a
/// check or two; a pointer that never becomes readable must not keep the walk
/// running every two seconds, which is the hitch this fix removes.
const RAIN_UNDECIDED_TRIES: u32 = 4;
static RAIN_UNDECIDED_RUNS: AtomicU32 = AtomicU32::new(0);
static RAIN_UNREADABLE_LOGGED: AtomicBool = AtomicBool::new(false);

static RAIN_REPAIR: OnceLock<Mutex<RainRepair>> = OnceLock::new();

fn rain_repair() -> &'static Mutex<RainRepair> {
    RAIN_REPAIR.get_or_init(|| Mutex::new(RainRepair::default()))
}

/// Records the table a pass has just looked at whole — its identity, which is
/// what a load changes, and the presets and synced atmospheres it owns there.
/// An empty `fixed` is a pass with no rainy type to hold: a table whose rainy
/// types already rain with presets of their own.
fn rain_remember(
    count: u32,
    table: usize,
    table_len: usize,
    fixed: &[(usize, usize)],
    fixed_atmosphere: &[(usize, u32)],
) {
    let fixed = &fixed[..fixed.len().min(MAX_RAINY_TYPES)];
    let fixed_atmosphere = &fixed_atmosphere[..fixed_atmosphere.len().min(MAX_RAINY_TYPES)];
    let mut repaired = rain_repair().lock().unwrap_or_else(|e| e.into_inner());
    repaired.count = count;
    repaired.table = table;
    repaired.table_len = table_len;
    repaired.fixed[..fixed.len()].copy_from_slice(fixed);
    repaired.fixed_count = fixed.len();
    repaired.fixed_atmosphere[..fixed_atmosphere.len()].copy_from_slice(fixed_atmosphere);
    repaired.fixed_atmosphere_count = fixed_atmosphere.len();
    repaired.valid = true;
}

/// Whether every field the repair owns still holds the word it left — each
/// preset pointer and each synced atmosphere word. Reads alone; a reset
/// preset or atmosphere sends the next check back to the walk.
///
/// # Safety
/// Every owned field must be readable. Each was checked before writing, and
/// the table they lie in passed the pass and [`rain_repair_stands`] bounds
/// checks.
unsafe fn rain_owned_fields_stand(repaired: &RainRepair) -> bool {
    // SAFETY: the caller and the pass checked the fields readable, on the game
    // thread inside the title's weather update.
    unsafe {
        for &(field, preset) in &repaired.fixed[..repaired.fixed_count] {
            if get::<usize>(field) != preset {
                return false;
            }
        }
        for &(field, atmosphere) in &repaired.fixed_atmosphere[..repaired.fixed_atmosphere_count] {
            if get::<u32>(field) != atmosphere {
                return false;
            }
        }
        true
    }
}

/// Whether the table the last pass repaired is still the table the title has,
/// and still holds every preset that pass owns. Reads alone: the two globals,
/// the table's own bytes, and one word per type it owns. A load or a mission
/// restart that makes the table again fails this either way — a new count or
/// pointer, or a preset back at the one it was loaded with — and the walk runs
/// again then.
///
/// # Safety
/// Runs on the game thread inside the title's weather update, as the pass does.
unsafe fn rain_repair_stands(t: &At, repaired: &RainRepair) -> bool {
    let g = &t.w.globals;
    // SAFETY: the title's own globals and table, read on the game thread inside
    // the weather update; the table's bytes passed the bounds check when the
    // pass read them.
    unsafe {
        if get::<u32>(t.g(g.weather_type_count)) != repaired.count
            || get::<usize>(t.g(g.weather_types_ptr)) != repaired.table
        {
            return false;
        }
        if !range_readable(repaired.table, repaired.table_len, 8) {
            return false;
        }
        // SAFETY: the owned fields lie inside the table just checked readable.
        rain_owned_fields_stand(repaired)
    }
}

/// Points every rainy weather type that points at a dry preset at its kind's
/// wet preset, at most once a table: while the table the last pass repaired is
/// still loaded as it left it, the check is two globals and one word per type
/// it owns, and nothing is walked or written.
///
/// # Safety
/// Runs on the game thread inside the title's weather update.
unsafe fn apply_rain_fix(t: &At) {
    {
        let repaired = rain_repair().lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: the title's structures, on the thread that owns them.
        if repaired.valid && unsafe { rain_repair_stands(t, &repaired) } {
            return;
        }
    }
    // SAFETY: as above.
    unsafe { apply_rain_pass(t) }
}

/// The walk: reads every type after the built-in ones, collects the dry rainy
/// ones and writes their presets, but only after every bound and every source
/// preset passed. Reads are bounded by the count the title reports; a table
/// that does not fit the known layout is left untouched. Records the repair for
/// the checks that follow when it finished over a whole table.
///
/// # Safety
/// Runs on the game thread inside the title's weather update.
unsafe fn apply_rain_pass(t: &At) {
    // A pass that stops early must not leave the last one's record standing.
    {
        let mut repaired = rain_repair().lock().unwrap_or_else(|e| e.into_inner());
        repaired.valid = false;
    }

    let g = &t.w.globals;
    // SAFETY: the title's own globals, read on the game thread inside the
    // weather update, the thread that builds and reads these tables.
    unsafe {
        // One region cache for the pass: the table, its kind records and its
        // presets are a handful of regions, not one a pointer.
        let mut readable = ReadableRegions::default();
        let count_at = t.g(g.weather_type_count);
        let table_at = t.g(g.weather_types_ptr);
        // The globals themselves: committed and readable, or no pass yet.
        if !readable.readable(count_at, std::mem::size_of::<u32>(), 4)
            || !readable.readable(table_at, std::mem::size_of::<usize>(), 8)
        {
            return;
        }
        let count = get::<u32>(count_at);
        let table = get::<usize>(table_at);
        // A count the title has not filled in is a table still being built:
        // skipped silently this pass and looked at again next.
        if count <= FIRST_CYCLED_TYPE {
            return;
        }
        if count > MAX_TYPE_COUNT {
            warn_rain_layout();
            return;
        }
        let Some(table_len) = (count as usize).checked_mul(TYPE_STRIDE) else {
            warn_rain_layout();
            return;
        };
        // The whole type table's bytes, and the table pointer's alignment.
        // Every record below lies inside this span, which is what makes the
        // per-record check a cache hit rather than another query.
        if !readable.readable(table, table_len, 8) {
            return;
        }
        // Debug only: a walk is now the exception (a load, a mission restart,
        // a preset changed under us), not something that happens every 2 s.
        tracing::debug!("weather: rain fix: walking the weather type table (count {count})");
        let record = |i: u32| table + i as usize * TYPE_STRIDE;

        let sync = RAIN_ATMOSPHERE_SYNC.load(Ordering::Acquire);
        // The wet presets and atmospheres to copy from, per built-in base:
        // in the table, and wet.
        let mut bases = [RainBase {
            preset: 0,
            atmosphere: 0,
        }; RAIN_BASES.len()];
        for (slot, &builtin) in bases.iter_mut().zip(&RAIN_BASES) {
            if builtin >= count {
                warn_rain_layout();
                return;
            }
            let base_record = record(builtin);
            let preset = get::<usize>(base_record + TYPE_PRESET);
            // The preset pointer and the f32 read through it, checked; a
            // partly built preset is skipped this pass.
            if !readable.readable(preset, PRESET_RAIN + std::mem::size_of::<f32>(), 8) {
                return;
            }
            if !(get::<f32>(preset + PRESET_RAIN) > 0.0) {
                warn_rain_layout();
                return;
            }
            let atmosphere_at = base_record + TYPE_ATMOSPHERE;
            if sync && !readable.readable(atmosphere_at, std::mem::size_of::<u32>(), 4) {
                return;
            }
            *slot = RainBase {
                preset,
                atmosphere: if sync { get::<u32>(atmosphere_at) } else { 0 },
            };
        }

        // The fields to write, and the fields this fix owns once the pass is
        // done: every rainy type that points at the target, written now or
        // already there (a table made again puts them back where they were, so
        // they are what the next checks read), plus the atmosphere words synced
        // from the chosen base.
        let mut changes = [(0usize, 0usize); MAX_RAINY_TYPES];
        let mut owned = [(0usize, 0usize); MAX_RAINY_TYPES];
        let mut atmo_changes = [(0usize, 0u32); MAX_RAINY_TYPES];
        let mut atmo_owned = [(0usize, 0u32); MAX_RAINY_TYPES];
        let mut changed = 0usize;
        let mut held = 0usize;
        let mut atmo_changed = 0usize;
        let mut atmo_held = 0usize;
        let mut matched = 0usize;
        // Rainy types whose kind or preset could not be read yet. A table read
        // with one of these is a table still being built: it is not recorded,
        // so the next check looks again.
        let mut undecided = 0usize;
        for i in FIRST_CYCLED_TYPE..count {
            let record_at = record(i);
            // The record's own bytes: a table rebuilt under us is skipped.
            if !readable.readable(record_at, TYPE_STRIDE, 8) {
                return;
            }
            let kind_ptr = get::<usize>(record_at + TYPE_KIND);
            // The kind-name record and the word read through it: a record not
            // built yet is left for the next pass.
            if !readable.readable(kind_ptr, std::mem::size_of::<u32>(), 8) {
                undecided += 1;
                continue;
            }
            let kind = get::<u32>(kind_ptr);
            if !RAINY_KINDS.iter().any(|&(hash, _)| hash == kind) {
                continue;
            }
            matched += 1;
            let at = record_at + TYPE_PRESET;
            let preset = get::<usize>(at);
            let current_atmosphere = if sync {
                get::<u32>(record_at + TYPE_ATMOSPHERE)
            } else {
                0
            };
            let precipitation = if sync {
                let mut words = [0u32; MODIFIER_WORDS];
                for (i, word) in words.iter_mut().enumerate() {
                    *word = get::<u32>(record_at + TYPE_ATMOSPHERE + i * 4);
                }
                precipitation_tag(&words)
            } else {
                None
            };
            let Some(base_index) = rainy_base_selected(kind, precipitation, sync) else {
                continue;
            };
            let Some(base_slot) = RAIN_BASES.iter().position(|&b| b as usize == base_index) else {
                warn_rain_layout();
                return;
            };
            let base = bases[base_slot];
            let atmo_write = rain_atmosphere_sync(current_atmosphere, base.atmosphere, sync);
            if preset == base.preset {
                if held == owned.len()
                    || (atmo_write.is_some()
                        && (atmo_changed == atmo_changes.len() || atmo_held == atmo_owned.len()))
                {
                    warn_rain_layout();
                    return;
                }
                owned[held] = (at, base.preset);
                held += 1;
                if let Some(atmosphere) = atmo_write {
                    let atmo_at = record_at + TYPE_ATMOSPHERE;
                    atmo_changes[atmo_changed] = (atmo_at, atmosphere);
                    atmo_changed += 1;
                    atmo_owned[atmo_held] = (atmo_at, atmosphere);
                    atmo_held += 1;
                }
                continue;
            }
            // The dry preset this type names, checked before its f32 rain.
            if !readable.readable(preset, PRESET_RAIN + std::mem::size_of::<f32>(), 8) {
                undecided += 1;
                continue;
            }
            if get::<f32>(preset + PRESET_RAIN) > 0.0 {
                continue; // wet already: a preset of its own, left alone
            }
            if changed == changes.len()
                || held == owned.len()
                || (atmo_write.is_some()
                    && (atmo_changed == atmo_changes.len() || atmo_held == atmo_owned.len()))
            {
                warn_rain_layout();
                return;
            }
            changes[changed] = (at, base.preset);
            changed += 1;
            owned[held] = (at, base.preset);
            held += 1;
            if let Some(atmosphere) = atmo_write {
                let atmo_at = record_at + TYPE_ATMOSPHERE;
                atmo_changes[atmo_changed] = (atmo_at, atmosphere);
                atmo_changed += 1;
                atmo_owned[atmo_held] = (atmo_at, atmosphere);
                atmo_held += 1;
            }
        }

        // No type carries a rainy kind at all: not the table this fix knows.
        // A table still being built is not a mismatch; only a full one is.
        if matched == 0 {
            if count >= 64 {
                warn_rain_layout();
            }
            return;
        }
        // Every field to write is checked before any is written, so a late
        // refusal leaves the whole table untouched.
        for &(at, _) in &changes[..changed] {
            if !readable.readable(at, std::mem::size_of::<usize>(), 8) {
                return;
            }
        }
        for &(at, _) in &atmo_changes[..atmo_changed] {
            if !readable.readable(at, std::mem::size_of::<u32>(), 4) {
                return;
            }
        }
        for &(at, preset) in &changes[..changed] {
            put::<usize>(at, preset);
        }
        for &(at, atmosphere) in &atmo_changes[..atmo_changed] {
            put::<u32>(at, atmosphere);
        }
        if changed > 0 {
            tracing::info!(
                "weather: rain fix: {changed} rainy weather types given a precipitation preset that rains"
            );
        }
        if atmo_changed > 0 {
            tracing::info!(
                "weather: rain fix: {atmo_changed} rainy weather types given their base type's atmosphere"
            );
        }

        // The walk finished over this whole table: the checks that follow can
        // confirm the repair with reads until the table or an owned word
        // changes. A rainy type left undecided (a table a load is still
        // building) is looked at again on the next checks; one that never
        // becomes readable is left alone rather than walked off every two
        // seconds forever.
        let tries = RAIN_UNDECIDED_RUNS.fetch_add(1, Ordering::Relaxed) + 1;
        if undecided == 0 || tries >= RAIN_UNDECIDED_TRIES {
            RAIN_UNDECIDED_RUNS.store(0, Ordering::Relaxed);
            if undecided > 0 && !RAIN_UNREADABLE_LOGGED.swap(true, Ordering::Relaxed) {
                tracing::info!(
                    "weather: rain fix: {undecided} rainy type(s) not readable; left alone until the table is made again"
                );
            }
            rain_remember(
                count,
                table,
                table_len,
                &owned[..held],
                &atmo_owned[..atmo_held],
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Installation
// ---------------------------------------------------------------------------

/// `LARP_WEATHER_FIX=1` (`on`, `true`, `yes`) turns the fix on. Unset, empty or
/// anything else leaves it off: today's behaviour, with nothing of the title's
/// read and nothing placed (the switch's default is off until the A/B run and a
/// save backup; the launcher turns it on).
fn enabled() -> bool {
    matches!(
        std::env::var("LARP_WEATHER_FIX")
            .ok()
            .as_deref()
            .map(|s| s.trim().to_ascii_lowercase())
            .as_deref(),
        Some("1" | "on" | "true" | "yes")
    )
}

/// Installs the weather fixes in the mapped image at `base` if this build has a
/// weather hook table (`larp_game::hooks::Hooks::weather`): the dynamic weather
/// and season fixes when `LARP_WEATHER_FIX` is on, the rain-preset fix when
/// `LARP_RAIN_FIX` is on, with its precipitation and atmosphere sync unless
/// `LARP_RAIN_ATMOSPHERE_SYNC` is off. Call before the title runs.
pub fn install(blake3_hex: &str, base: usize) {
    let weather = enabled();
    let rain = rain_enabled();
    RAIN_FIX.store(rain, Ordering::Release);
    RAIN_ATMOSPHERE_SYNC.store(rain_atmosphere_sync_enabled(), Ordering::Release);
    if !weather && !rain {
        tracing::info!(
            "weather: off (LARP_WEATHER_FIX and LARP_RAIN_FIX unset or not 1); nothing placed"
        );
        return;
    }
    let Some(w) = larp_game::hooks::hooks(blake3_hex).and_then(|h| h.weather) else {
        tracing::debug!("weather: no hook table for this build");
        return;
    };
    if !weather {
        // The rain fix alone: the one hook it repairs from, no weather fix.
        install_rain_only(w, base);
        return;
    }

    let p = w.overtime_persist_patch;
    let detours: [(&str, Function, usize, &AtomicUsize); 10] = [
        (
            "clear_weather_persist",
            w.clear_weather_persist,
            hook_clear_weather_persist as *const () as usize,
            &ORIG_CLEAR_WEATHER_PERSIST,
        ),
        (
            "reset_weather_overrides",
            w.reset_weather_overrides,
            hook_reset_weather_overrides as *const () as usize,
            &ORIG_RESET_WEATHER_OVERRIDES,
        ),
        (
            "find_weather_in_season",
            w.find_weather_in_season,
            hook_find_weather_in_season as *const () as usize,
            &ORIG_FIND_WEATHER_IN_SEASON,
        ),
        (
            "handoff_to_dynamic",
            w.handoff_to_dynamic,
            hook_handoff_to_dynamic as *const () as usize,
            &ORIG_HANDOFF_TO_DYNAMIC,
        ),
        (
            "eval_offset_hours",
            w.eval_offset_hours,
            hook_eval_offset_hours as *const () as usize,
            &ORIG_EVAL_OFFSET_HOURS,
        ),
        (
            "get_prev_day_pattern",
            w.get_prev_day_pattern,
            hook_get_prev_day_pattern as *const () as usize,
            &ORIG_GET_PREV_DAY_PATTERN,
        ),
        (
            "update_dynamic",
            w.update_dynamic,
            hook_update_dynamic as *const () as usize,
            &ORIG_UPDATE_DYNAMIC,
        ),
        (
            "update_overtime",
            w.update_overtime,
            hook_update_overtime as *const () as usize,
            &ORIG_UPDATE_OVERTIME,
        ),
        (
            "weather_clock_save",
            w.weather_clock_save,
            hook_weather_clock_save as *const () as usize,
            &ORIG_WEATHER_CLOCK_SAVE,
        ),
        (
            "weather_clock_load",
            w.weather_clock_load,
            hook_weather_clock_load as *const () as usize,
            &ORIG_WEATHER_CLOCK_LOAD,
        ),
    ];

    // Every site before any is written: one that is not the code this table
    // was made for leaves the whole fix out, so the title never runs half
    // patched. The shapes `larp_loader::detour` and `patch` accept: 5 to 19
    // displaced bytes with each displacement inside them, or a same-length
    // rewrite.
    // SAFETY: mapped code of the image this table is for (its hash), only read.
    let fits = |rva: usize, bytes: &[u8]| unsafe {
        std::slice::from_raw_parts((base + rva) as *const u8, bytes.len()) == bytes
    };
    let misfit = if p.old.is_empty() || p.old.len() != p.new.len() || !fits(p.rva, p.old) {
        Some(("overtime_persist_patch", p.rva))
    } else {
        detours
            .iter()
            .find(|(_, f, _, _)| {
                !(5..=19).contains(&f.entry.len())
                    || f.rip_relative.iter().any(|&at| at + 4 > f.entry.len())
                    || !fits(f.rva, f.entry)
            })
            .map(|&(name, f, _, _)| (name, f.rva))
    };
    if let Some((name, rva)) = misfit {
        tracing::warn!(
            "weather: {name} at title+{rva:#x} is not the code this table was made for; the weather fix is left out"
        );
        if rain {
            install_rain_only(w, base);
        }
        return;
    }

    let _ = AT.set(At { w, base });

    // Fix 1: 3-byte surgical patch (`mov r8b, 1` -> `mov r8b, bl`).
    let mut placed = 0usize;
    // SAFETY: the table is for this exact image (its BLAKE3 hash), mapped at
    // `base`, and no title code runs yet; `patch` checks `p.old` before writing.
    match unsafe { larp_loader::patch(base + p.rva, p.old, p.new) } {
        Ok(()) => placed += 1,
        Err(e) => tracing::warn!(
            "weather: overtime persist patch at title+{:#x} skipped: {e}",
            p.rva
        ),
    }

    for (name, f, hook, slot) in detours {
        // SAFETY: exact build image mapped at `base`, before any title thread
        // starts; `detour` verifies `f.entry` before patching.
        match unsafe { larp_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, slot) } {
            Ok(()) => placed += 1,
            Err(e) => tracing::warn!("weather: {name} at title+{:#x} not detoured: {e}", f.rva),
        }
    }

    // A hook that failed after the checks above (no room for its copy, or the
    // code not writable) leaves its function as it was; the others then call
    // it through `original`, and `hook_update_dynamic` does only the title's
    // own update.
    ALL_PLACED.store(placed == 11, Ordering::Release);
    if rain && ORIG_UPDATE_DYNAMIC.load(Ordering::Acquire) == 0 {
        tracing::warn!(
            "weather: rain fix: the weather update is not hooked, so the rain fix cannot run"
        );
    }
    if placed == 11 {
        tracing::info!("weather: dynamic weather & season fixes installed ({placed}/11 hooks)");
    } else {
        tracing::warn!(
            "weather: dynamic weather & season fixes installed ({placed}/11 hooks); the hold-timer check, season sync and free-roam lock release stay off"
        );
    }
}

/// One entry against `larp_loader::detour`'s shapes: 5 to 19 displaced bytes
/// with each displacement inside them, and exactly the code this table was
/// made for.
fn entry_fits(base: usize, f: &Function) -> bool {
    (5..=19).contains(&f.entry.len())
        && !f.rip_relative.iter().any(|&at| at + 4 > f.entry.len())
        // SAFETY: mapped code of the image this table is for (its hash), only read.
        && unsafe {
            std::slice::from_raw_parts((base + f.rva) as *const u8, f.entry.len()) == f.entry
        }
}

/// `LARP_RAIN_FIX` without `LARP_WEATHER_FIX`: places the one detour the
/// rain-preset repair needs, on the title's weather update, so it runs again
/// after each table rebuild (a save load, a mission restart). The same check
/// as the full install's, and nothing written unless it passes.
fn install_rain_only(w: Weather, base: usize) {
    let f = w.update_dynamic;
    if !entry_fits(base, &f) {
        tracing::warn!(
            "weather: rain fix: the weather update at title+{:#x} is not the code this table was made for; nothing placed",
            f.rva
        );
        return;
    }
    let _ = AT.set(At { w, base });
    // SAFETY: the table is for this exact image (its BLAKE3 hash), mapped at
    // `base`, and no title code runs yet; `detour` checks `f.entry` before
    // writing.
    match unsafe {
        larp_loader::detour(
            base + f.rva,
            f.entry,
            f.rip_relative,
            hook_update_dynamic as *const () as usize,
            &ORIG_UPDATE_DYNAMIC,
        )
    } {
        Ok(()) => tracing::debug!("weather: rain fix: installed on the weather update"),
        Err(e) => tracing::warn!(
            "weather: rain fix: the weather update at title+{:#x} not detoured: {e}",
            f.rva
        ),
    }
}
