//! Reflex (NVIDIA's low latency mode): the driver holds the title's update
//! thread at the start of a game tick until the card can take the frame that
//! tick makes, so the frame's input is read as late as it can be and no
//! frame waits in the queue behind another.
//!
//! The driver needs two things from an application: a call in which it may
//! sleep, just before a frame's simulation reads its input, and markers that
//! say where a frame's simulation, its submission and its present begin and
//! end, each with the frame's number. The title has neither (a console has
//! no such driver), so the layer gives both from what it knows of the
//! title's frame:
//!
//! - The sleep and the simulation's start stand at the title's in-game tick
//!   (`larp_game::hooks::Hooks::ingame_tick`), on its update thread. The
//!   simulation ends at the frame heap flip when the tick builds a frame, or
//!   at tick return when it builds none (`LARP_REFLEX_FIRST_FLIP`, default
//!   on; `0` restores the old end at tick return).
//! - The submission begins where the title's submit thread begins a frame
//!   (the origin event, [`crate::frame`]) and ends at its present; the
//!   present's markers stand around the layer's present of it. With frame
//!   generation that is where the frame is handed over: the driver puts the
//!   number on the swap chain's next present, whichever picture that shows.
//!
//! A frame's number is given at its tick and has to stand on its present,
//! which another thread makes a tick or two later. It goes there with the
//! frame, by the three places where the title hands a frame on:
//!
//! - The update thread flips the frame heaps once in the tick, when the
//!   render thread has finished the frame before and before it is let into
//!   this one ([`frame_built`]): the tick's number waits there for the
//!   render thread. A number still waiting from an earlier flip is of a
//!   frame the render thread never began.
//! - The render thread begins a frame by posting its token item to the
//!   submit thread ([`frame_posted`], `Hooks::post_frame_token`): the
//!   number joins a queue in the items' order, or with no number waiting
//!   (a frame no tick built: the loading screen) a new one does.
//! - The submit thread runs that item as the origin event and takes the
//!   queue's oldest number; the present that follows carries it.
//!
//! A tick that builds no frame (a change of the game's state) marks a
//! simulation whose number no present takes.
//!
//! The calls are NVAPI's (`nvapi64.dll`): the driver's own on Windows, and
//! under Proton dxvk-nvapi's, which hands them to vkd3d-proton's low latency
//! device (`VK_NV_low_latency2`). dxvk-nvapi numbers the frames anew in the
//! order it first sees each; vkd3d-proton takes the number 0 as none,
//! expects the presents' numbers to rise, and gives each submission the
//! lowest number of a simulation start above the last present's end. Numbers
//! from one counter, first marked at their ticks and presented in the ticks'
//! order, meet all of it; where frames of ticks and frames of none mix (into
//! and out of the loading screen) a present can come out of order, and
//! vkd3d-proton then leaves it without a number.
//!
//! The mode is asked for ([`set`]: off, on, or on with boost, which also
//! holds the card at its highest clock whatever the load) by the layer's
//! settings, at the start and from its menu while the title runs. What is
//! asked for is given to the driver by the title's thread that next comes
//! to a tick, an origin event or a present, so these calls are first made
//! where the host device is sure to be there. Under Proton NVAPI is not
//! loaded at all while the mode stays off; on Windows the driver profile
//! has loaded it before the device (`crate::nvprofile`).

use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64};
use std::sync::{LazyLock, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use windows::core::Interface;

/// NVAPI's functions, by their numbers for `nvapi_QueryInterface`.
const INITIALIZE: u32 = 0x0150_E828;
const SET_SLEEP_MODE: u32 = 0xAC1C_A9E0;
const SLEEP: u32 = 0x852C_D1D2;
const SET_LATENCY_MARKER: u32 = 0xD998_4C05;
const GET_LATENCY: u32 = 0x1A58_7F9C;

/// `NV_SET_SLEEP_MODE_PARAMS_V1`.
#[repr(C)]
struct SleepMode {
    version: u32,
    low_latency: u8,
    boost: u8,
    /// The shortest frame the driver's sleep allows, 0 for no limit.
    minimum_interval_us: u32,
    use_markers: u8,
    use_min_queue_time: u8,
    reserved: [u8; 30],
}

/// `NV_LATENCY_MARKER_PARAMS_V1`.
#[repr(C)]
struct Marker {
    version: u32,
    frame: u64,
    kind: u32,
    reserved0: u64,
    reserved: [u8; 56],
}

const _: () = assert!(size_of::<SleepMode>() == 44 && size_of::<Marker>() == 88);

/// One frame of the driver's latency report, in microseconds: when its
/// input was sampled, its simulation ran, its submission was made, it was
/// presented and the card drew it. The fields Streamline's `sl::ReflexReport`
/// (`sl_reflex.h`, `kStructVersion1`, behind its own `sl::BaseStructure`:
/// `crate::streamline::ReflexReport`) and NVAPI's
/// `NV_LATENCY_RESULT_PARAMS_V1::FrameReport` (`nvapi.h`) share, in the
/// same order.
#[repr(C)]
#[derive(Clone, Copy, Default)]
#[allow(dead_code)] // The layout is the header's; the line below reads part of it.
pub(crate) struct Report {
    frame_id: u64,
    input_sample_time: u64,
    sim_start_time: u64,
    sim_end_time: u64,
    render_submit_start_time: u64,
    render_submit_end_time: u64,
    present_start_time: u64,
    present_end_time: u64,
    driver_start_time: u64,
    driver_end_time: u64,
    os_render_queue_start_time: u64,
    os_render_queue_end_time: u64,
    gpu_render_start_time: u64,
    gpu_render_end_time: u64,
    gpu_active_render_time_us: u32,
    gpu_frame_time_us: u32,
}

/// `NV_LATENCY_RESULT_PARAMS_V1::FrameReport`: [`Report`], then what only
/// its own header has, up to the 240 bytes of one entry.
#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)]
struct NvReport {
    report: Report,
    camera_constructed_time: u64,
    cross_adapter_copy_time_us: u32,
    ai_frame_time_us: u32,
    reserved: [u8; 104],
}

// By hand: `Default` is derived for arrays of up to 32 only.
impl Default for NvReport {
    fn default() -> Self {
        NvReport {
            report: Report::default(),
            camera_constructed_time: 0,
            cross_adapter_copy_time_us: 0,
            ai_frame_time_us: 0,
            reserved: [0; 104],
        }
    }
}

/// `NV_LATENCY_RESULT_PARAMS_V1` (`nvapi.h`): the report of the last 64
/// frames.
#[repr(C)]
#[allow(dead_code)]
struct NvLatency {
    version: u32,
    frame_report: [NvReport; 64],
    reserved: [u8; 32],
}

const _: () = assert!(
    size_of::<Report>() == 120 && size_of::<NvReport>() == 240 && size_of::<NvLatency>() == 15400
);

/// A structure's version word: its size, and version 1 above it.
pub(crate) const fn version<T>() -> u32 {
    size_of::<T>() as u32 | 1 << 16
}

/// `NV_LATENCY_MARKER_TYPE`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
enum Kind {
    SimulationStart = 0,
    SimulationEnd = 1,
    SubmitStart = 2,
    SubmitEnd = 3,
    PresentStart = 4,
    PresentEnd = 5,
}

struct Api {
    /// The host device (it lives as long as the process), as NVAPI takes it.
    device: usize,
    set_sleep_mode: unsafe extern "C" fn(*mut c_void, *mut SleepMode) -> i32,
    sleep: unsafe extern "C" fn(*mut c_void) -> i32,
    marker: unsafe extern "C" fn(*mut c_void, *mut Marker) -> i32,
    /// `NvAPI_D3D_GetLatency`, where the driver has it: the NGX path's
    /// frame latency report ([`latency_line`]).
    get_latency: Option<unsafe extern "C" fn(*mut c_void, *mut NvLatency) -> i32>,
}

/// What the driver's low latency mode is asked to be.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Mode {
    Off = 0,
    On = 1,
    /// On, and the card held at its highest clock.
    Boost = 2,
}

/// NVAPI's calls, or why there are none; looked for when the mode is first
/// asked to be on.
static API: OnceLock<Result<Api, String>> = OnceLock::new();
/// The mode asked for, the one last given to the driver (`NONE` before the
/// first), and whether the driver has the mode on.
static WANTED: AtomicU8 = AtomicU8::new(Mode::On as u8);
static GIVEN: AtomicU8 = AtomicU8::new(NONE);
static ACTIVE: AtomicBool = AtomicBool::new(false);
const NONE: u8 = u8::MAX;

/// The mode-change lock: held while a change is given to the driver
/// (from larpcity PR #6864, adapted): a marker takes it to recheck its
/// frame's number, so a change cannot land between the check and the
/// driver call. Lock order is this lock, then the submitting lock; no
/// path takes this lock while holding the submitting one.
static GIVING: Mutex<()> = Mutex::new(());

/// The last frame a mode change invalidated (0: none yet): a marker for
/// a frame at or below it is dropped, never sent under the new mode.
static INVALID_THROUGH: AtomicU64 = AtomicU64::new(0);

/// Whether a `LARP_REFLEX_SUBMIT_FINAL` value leaves the final-signal
/// submission end on: only `1`, `on`, `true` or `yes` do (it is off by
/// default: it moves `SubmitEnd` on the success path, after the final
/// display list is signalled, across the frame-generation, Streamline
/// and Frame Warp paths, which no run here has verified).
fn parse_default_off(value: Option<&str>) -> bool {
    value.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"))
}

/// `LARP_REFLEX_RESET_DEFER` (default on): a mode or limit change is
/// deferred, retried at the next `api` call, while a frame token is
/// pinned or in flight, instead of landing between a sleep, a tag and
/// its present. With no token in flight the driver sees exactly the
/// old sequence; `0`/`off`/`false`/`no` restores the old give at once.
pub(crate) fn reset_defer() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = parse_sleep_enabled(std::env::var("LARP_REFLEX_RESET_DEFER").ok().as_deref());
        if !on {
            tracing::info!("Reflex: mode changes land at once, even with a frame token in flight (LARP_REFLEX_RESET_DEFER=0)");
        }
        on
    })
}

/// `LARP_REFLEX_SUBMIT_FINAL`: end a frame's submission only after its
/// final display list has been signalled, instead of at the present's
/// entry. Off by default (see `parse_default_off`); `1`/`on` takes the
/// `Presentation` path, anything else is the old `present_begin` /
/// `present_end` bracketing exactly.
pub(crate) fn submit_final() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = parse_default_off(std::env::var("LARP_REFLEX_SUBMIT_FINAL").ok().as_deref());
        if on {
            tracing::info!("Reflex: submission ends at the final display list's signal (LARP_REFLEX_SUBMIT_FINAL)");
        }
        on
    })
}

/// Whether a marker for `frame` may still be sent: frames a mode
/// change invalidated (at or below `invalid_through`) may not.
fn marker_allowed(frame: u64, invalid_through: u64) -> bool {
    frame > invalid_through
}

/// Whether a mode change may land: only with no token pinned or in flight.
fn can_reset(users: usize) -> bool {
    users == 0
}

/// Whether `SubmitEnd` is due: the final list's signal succeeded, it
/// was not emitted yet, and the frame is still the presenting one.
fn submit_end_due(signal_ok: bool, emitted: bool, frame_valid: bool) -> bool {
    signal_ok && !emitted && frame_valid
}

/// A frame token reserving the mode: while one is held, a mode change
/// under `reset_defer` is deferred. Taken under the submitting lock,
/// the same one a reset checks, so a reset cannot slip between
/// reading a frame and using it.
struct Token;

impl Token {
    fn acquire() -> Option<Self> {
        let mut submitting = submitting();
        if !ACTIVE.load(Relaxed) {
            return None;
        }
        submitting.users += 1;
        Some(Self)
    }
}

impl Drop for Token {
    fn drop(&mut self) {
        submitting().users -= 1;
    }
}

/// Asks for `mode`, from any thread at any time.
pub fn set(mode: Mode) {
    WANTED.store(mode as u8, Relaxed);
}

// The opt-in Reflex frame limiter (CNF's, ported from Delusion): the
// driver's sleep keeps each frame at least an interval long, so the card
// never has frames queued ahead of it and a frame's input is read as late
// as it can be. `LARP_REFLEX_LIMIT=1` takes the base rate from the title's
// frame-rate cap ([`set_frame_cap`]); `LARP_REFLEX_LIMIT_FPS=<n>` (10 to
// 240) gives it instead, for a card that cannot reach the cap (a limit at
// the cap does nothing there). The title's own cap is left as it is. With
// neither, the interval is 0 (no limit), as before.

/// The title's frame-rate cap as last applied (0: not yet, or the limiter
/// is off), and the interval last given to the driver in microseconds.
static TITLE_CAP: AtomicU32 = AtomicU32::new(0);
static LIMIT_GIVEN: AtomicU32 = AtomicU32::new(0);

/// `LARP_REFLEX_LIMIT` exactly "1", and `LARP_REFLEX_LIMIT_FPS` where it
/// parses to 10..=240; read once.
fn switches() -> (bool, Option<u32>) {
    static SWITCHES: OnceLock<(bool, Option<u32>)> = OnceLock::new();
    *SWITCHES.get_or_init(|| {
        let limit = std::env::var("LARP_REFLEX_LIMIT").is_ok_and(|v| v == "1");
        let fps = std::env::var("LARP_REFLEX_LIMIT_FPS").ok().and_then(|v| parse_fps(&v));
        (limit, fps)
    })
}

fn parse_fps(text: &str) -> Option<u32> {
    text.trim().parse::<u32>().ok().filter(|fps| (10..=240).contains(fps))
}

/// The title's frame-rate cap, at each apply of its settings; kept only
/// with `LARP_REFLEX_LIMIT=1`.
pub fn set_frame_cap(fps: f64) {
    if switches().0 {
        TITLE_CAP.store(if fps.is_finite() && fps > 0.0 { fps.min(1000.0) as u32 } else { 0 }, Relaxed);
    }
}

/// A limit for the driver: its interval, and what it was made of.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Limit {
    interval_us: u32,
    base_fps: u32,
    generated: u32,
}

const NO_LIMIT: Limit = Limit { interval_us: 0, base_fps: 0, generated: 0 };

/// The shortest frame, in microseconds, for `base_fps` of the title's
/// frames a second with `generated` frames generated to each (0: no
/// limit). Streamline's limiter counts the generated presents too.
fn interval_us(base_fps: u32, generated: u32) -> u32 {
    if base_fps == 0 {
        return 0;
    }
    (1_000_000.0 / (f64::from(base_fps) * (f64::from(generated) + 1.0))).round() as u32
}

/// The limit for mode `wanted` now.
fn wanted_limit(wanted: u8) -> Limit {
    let (limit, fps) = switches();
    if wanted == Mode::Off as u8 || (!limit && fps.is_none()) {
        return NO_LIMIT;
    }
    let base_fps = fps.unwrap_or_else(|| TITLE_CAP.load(Relaxed));
    if base_fps == 0 {
        return NO_LIMIT;
    }
    // Only Streamline counts generated presents in its limiter; NVAPI's
    // sleep is between the title's own frames.
    let generated = if crate::streamline::active()
        && crate::dlssfg::running() == Some(crate::dlssfg::Generator::Streamline)
    {
        crate::dlssfg::generated_each()
    } else {
        0
    };
    Limit { interval_us: interval_us(base_fps, generated), base_fps, generated }
}

/// One line when a limit is given.
fn said_limit(limit: Limit, through: &str) {
    if limit.interval_us != 0 {
        tracing::info!(
            interval_us = limit.interval_us,
            base_fps = limit.base_fps,
            generated = limit.generated,
            "Reflex: frame limiter through {through} (LARP_REFLEX_LIMIT / LARP_REFLEX_LIMIT_FPS)"
        );
    }
}

/// For the settings menu: how the mode stands now.
pub fn status() -> String {
    let wanted = WANTED.load(Relaxed);
    if GIVEN.load(Relaxed) != wanted {
        return "Given to the driver at the title's next frame.".to_owned();
    }
    match API.get() {
        Some(Err(why)) if wanted != Mode::Off as u8 => format!("Not there: {why}."),
        _ if wanted != Mode::Off as u8 && !ACTIVE.load(Relaxed) => "The driver refused the mode.".to_owned(),
        _ => String::new(),
    }
}

/// Where the calls go: Streamline's where it is set up
/// (`crate::streamline`: DLSS frame generation needs Reflex to go through
/// it), else NVAPI's.
#[derive(Clone, Copy)]
enum Backend {
    Nvapi(&'static Api),
    Streamline,
}

/// The calls while the mode is on. A change of what is asked for is given
/// to the driver first.
fn api() -> Option<Backend> {
    let wanted = WANTED.load(Relaxed);
    if GIVEN.load(Relaxed) != wanted || LIMIT_GIVEN.load(Relaxed) != wanted_limit(wanted).interval_us {
        give(wanted);
    }
    if !ACTIVE.load(Relaxed) {
        return None;
    }
    if crate::streamline::active() {
        return Some(Backend::Streamline);
    }
    API.get()?.as_ref().ok().map(Backend::Nvapi)
}

/// The frame the present being made carries (0: none), for its constants
/// (`crate::dlssfg`, with Streamline).
static PRESENTING: AtomicU64 = AtomicU64::new(0);

pub(crate) fn presenting_frame() -> u64 {
    PRESENTING.load(Relaxed)
}

/// Gives the mode asked for to the driver: one thread at a time.
#[cold]
fn give(wanted: u8) {
    let _one = GIVING.lock().unwrap_or_else(PoisonError::into_inner);
    let limit = wanted_limit(wanted);
    if GIVEN.load(Relaxed) == wanted && LIMIT_GIVEN.load(Relaxed) == limit.interval_us {
        return;
    }
    if reset_defer() {
        // Defer while a token is pinned or in flight: GIVEN and
        // LIMIT_GIVEN stay, so the next api() retries. A reset that
        // lands invalidates every frame numbered so far and drops the
        // queued ones, so no stale frame is marked under the new mode;
        // numbers are never reused (LAST only rises).
        let invalidated = {
            let mut submitting = submitting();
            if !can_reset(submitting.users) {
                return;
            }
            submitting.posted.clear();
            submitting.current = None;
            LAST.load(Relaxed)
        };
        INVALID_THROUGH.store(invalidated, Relaxed);
        TICK.store(0, Relaxed);
        FLIPPED.store(0, Relaxed);
        BUILT.store(0, Relaxed);
        PRESENTING.store(0, Relaxed);
    }
    // A mode given to the driver starts a new generation: the CPU-bound
    // verdict and the per-frame waits of the old one no longer count.
    GENERATION.fetch_add(1, Relaxed);
    SINCE.store(LAST.load(Relaxed), Relaxed);
    PAUSED.store(false, Relaxed);
    CPU_BOUND.store(0, Relaxed);
    reset_load_counters();
    let on = wanted != Mode::Off as u8;
    if crate::streamline::active() {
        // Through Streamline, whose markers DLSS-G needs whatever the mode:
        // they are given with the mode off too.
        let given = crate::streamline::reflex_mode(u32::from(wanted), limit.interval_us);
        if given {
            said_limit(limit, "Streamline");
        }
        if given {
            tracing::info!(
                mode = ?[Mode::Off, Mode::On, Mode::Boost][usize::from(wanted.min(2))],
                "Reflex: through Streamline; the update thread sleeps before each game tick as it says"
            );
        } else {
            tracing::warn!("Reflex: Streamline refused the mode; no sleep and no markers");
        }
        ACTIVE.store(given, Relaxed);
        LIMIT_GIVEN.store(limit.interval_us, Relaxed);
        *sleep_guard() = SleepGuard::default();
        GIVEN.store(wanted, Relaxed);
        return;
    }
    // Off with NVAPI never loaded: nothing to tell the driver.
    let api = if on { Some(API.get_or_init(load)) } else { API.get() };
    let active = match api {
        None => false,
        Some(Err(why)) => {
            if on {
                tracing::info!("Reflex: not available: {why}");
            }
            false
        }
        Some(Ok(api)) => {
            let boost = wanted == Mode::Boost as u8;
            let mut mode = SleepMode {
                version: version::<SleepMode>(),
                low_latency: u8::from(on),
                boost: u8::from(boost),
                minimum_interval_us: limit.interval_us,
                use_markers: 1,
                use_min_queue_time: 0,
                reserved: [0; 30],
            };
            // SAFETY: the host device and a structure of the version it
            // names. The mode is the device's: a swap chain made later
            // takes it.
            let status = unsafe { (api.set_sleep_mode)(api.device as *mut c_void, &mut mode) };
            if status != 0 {
                tracing::warn!(status, "Reflex: NvAPI_D3D_SetSleepMode refused the low latency mode (status -3: the driver has none)");
                false
            } else if on {
                tracing::info!(
                    boost,
                    "Reflex: low latency mode on; the update thread sleeps before each game tick for as long as the driver says"
                );
                said_limit(limit, "NVAPI");
                true
            } else {
                tracing::info!("Reflex: low latency mode off");
                false
            }
        }
    };
    ACTIVE.store(active, Relaxed);
    LIMIT_GIVEN.store(limit.interval_us, Relaxed);
    *sleep_guard() = SleepGuard::default();
    GIVEN.store(wanted, Relaxed);
}

/// NVAPI's one export, which takes a function's number and returns the
/// function or null.
pub(crate) type Query = unsafe extern "C" fn(u32) -> *mut c_void;

/// NVAPI (`nvapi64.dll`), loaded and initialised: its export, for this
/// module's calls and the driver profile's (`crate::nvprofile`). `Err`
/// where the library or its driver is not there.
pub(crate) fn interface() -> Result<Query, String> {
    static QUERY: OnceLock<Result<Query, String>> = OnceLock::new();
    QUERY
        .get_or_init(|| {
            use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
            let name: Vec<u16> = "nvapi64.dll\0".encode_utf16().collect();
            // The driver's own, from System32 (and, for Proton, dxvk-nvapi's
            // there too): the plain search starts in the program's folder,
            // where a mod's proxy DLL could come in through it. Adapted from
            // Legend 670542c9 (GPL-3.0-or-later).
            // SAFETY: a terminated name and no file handle.
            let module = unsafe { LoadLibraryExW(name.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
            if module.is_null() {
                return Err("no nvapi64.dll: the card's driver is not NVIDIA's".into());
            }
            // SAFETY: a loaded module and a terminated name.
            let query = unsafe { GetProcAddress(module, c"nvapi_QueryInterface".as_ptr().cast()) }
                .ok_or("nvapi64.dll has no nvapi_QueryInterface")?;
            // SAFETY: the export is of that signature.
            let query: Query = unsafe { std::mem::transmute(query) };
            // SAFETY: as above.
            let initialize = unsafe { query(INITIALIZE) };
            if initialize.is_null() {
                return Err("NVAPI has no NvAPI_Initialize".into());
            }
            // SAFETY: NVAPI's initialisation, which takes nothing.
            let status = unsafe { std::mem::transmute::<*mut c_void, unsafe extern "C" fn() -> i32>(initialize)() };
            if status != 0 {
                return Err(format!("NvAPI_Initialize: status {status}"));
            }
            Ok(query)
        })
        .clone()
}

fn load() -> Result<Api, String> {
    let host = crate::host::host().ok_or("no host device")?;
    crate::vendor::nvidia_only()?;
    let query = interface()?;
    let find = |id: u32, name: &str| {
        // SAFETY: NVAPI's export ([`Query`]).
        let f = unsafe { query(id) };
        if f.is_null() { Err(format!("NVAPI has no {name}")) } else { Ok(f) }
    };
    // SAFETY: each is NVAPI's function of that number, with its signature
    // from NVAPI's header.
    let (set_sleep_mode, sleep, marker) = unsafe {
        (
            std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void, *mut SleepMode) -> i32>(find(
                SET_SLEEP_MODE,
                "NvAPI_D3D_SetSleepMode",
            )?),
            std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void) -> i32>(find(SLEEP, "NvAPI_D3D_Sleep")?),
            std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void, *mut Marker) -> i32>(find(
                SET_LATENCY_MARKER,
                "NvAPI_D3D_SetLatencyMarker",
            )?),
        )
    };
    // Optional: a driver without it still has the mode, and only the
    // latency line goes without.
    let get_latency = find(GET_LATENCY, "NvAPI_D3D_GetLatency").ok().map(|f| {
        // SAFETY: NVAPI's function of that number, with its signature from
        // NVAPI's header.
        unsafe { std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void, *mut NvLatency) -> i32>(f) }
    });
    Ok(Api { device: host.device.as_raw() as usize, set_sleep_mode, sleep, marker, get_latency })
}

/// The counter the frames' numbers come from (the first is 1).
static LAST: AtomicU64 = AtomicU64::new(0);

fn number() -> u64 {
    LAST.fetch_add(1, Relaxed) + 1
}

/// The frames whose present has ended. With [`LAST`], what a tick's number
/// minus this leaves are the frames in flight: ticked and not yet presented.
/// Depth mode's trigger (`LARP_REFLEX_SLEEP=depth`).
static PRESENTED: AtomicU64 = AtomicU64::new(0);

/// The frame of the tick being run (only the update thread ticks), and the
/// last one whose heaps flipped.
static TICK: AtomicU64 = AtomicU64::new(0);
static FLIPPED: AtomicU64 = AtomicU64::new(0);

/// The frame the update thread has built and the render thread has not
/// begun, 0 for none.
static BUILT: AtomicU64 = AtomicU64::new(0);

/// A frame's number, and whether a tick gave it.
type Frame = (u64, bool);

/// Frames whose token item the render thread has posted and the submit
/// thread has not run, oldest first, and the frame the submit thread is in.
#[derive(Default)]
struct Submitting {
    posted: VecDeque<Frame>,
    current: Option<Frame>,
    /// Tokens pinning the mode (a pre-tick sleep, a present): a mode
    /// change is deferred while any is held (`reset_defer`).
    users: usize,
}

/// The render thread ends a frame only when the submit thread has made the
/// present before last (one present is in flight), so more posted frames
/// than this are of items that did not come to the origin event.
const POSTED: usize = 4;

fn submitting() -> std::sync::MutexGuard<'static, Submitting> {
    static SUBMITTING: OnceLock<Mutex<Submitting>> = OnceLock::new();
    SUBMITTING.get_or_init(Mutex::default).lock().unwrap_or_else(PoisonError::into_inner)
}

/// Since the last line: sleeps, the ticks the depth gate skipped, their
/// microseconds and the longest; presents that carried a tick's number and
/// those that carried their own; built frames the render thread did not begin
/// and posted ones the submit thread did not; calls NVAPI refused.
static SLEEPS: AtomicU64 = AtomicU64::new(0);
static SKIPPED: AtomicU64 = AtomicU64::new(0);
static SLEPT_US: AtomicU64 = AtomicU64::new(0);
static LONGEST_US: AtomicU64 = AtomicU64::new(0);
static OF_A_TICK: AtomicU64 = AtomicU64::new(0);
static OF_THEIR_OWN: AtomicU64 = AtomicU64::new(0);
static NOT_BEGUN: AtomicU64 = AtomicU64::new(0);
static NOT_RUN: AtomicU64 = AtomicU64::new(0);
static REFUSED: AtomicU64 = AtomicU64::new(0);

fn mark(api: Backend, frame: u64, kind: Kind) {
    // Held to the end of the call: a mode change cannot land between
    // the recheck and the driver call (see `GIVING`).
    let _mode = reset_defer().then(|| GIVING.lock().unwrap_or_else(PoisonError::into_inner));
    if reset_defer() && !marker_allowed(frame, INVALID_THROUGH.load(Relaxed)) {
        return;
    }
    let given = match api {
        Backend::Streamline => crate::streamline::marker(kind as u32, frame),
        Backend::Nvapi(api) => {
            let mut marker = Marker { version: version::<Marker>(), frame, kind: kind as u32, reserved0: 0, reserved: [0; 56] };
            // SAFETY: the host device and a structure of the version it names.
            unsafe { (api.marker)(api.device as *mut c_void, &mut marker) == 0 }
        }
    };
    if !given {
        REFUSED.fetch_add(1, Relaxed);
    }
}

/// Whether a `LARP_REFLEX_SLEEP` value leaves the pre-tick sleep on: unset,
/// empty and every word but `0`, `off`, `false` and `no` do.
fn parse_sleep_enabled(value: Option<&str>) -> bool {
    !value.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
}

/// Whether a `LARP_REFLEX_SLEEP` value is `depth`: the sleep only while the
/// pipeline already holds frames ahead of the card.
fn parse_sleep_depth(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim().eq_ignore_ascii_case("depth"))
}

/// The frames already in flight at which `LARP_REFLEX_SLEEP=depth` sleeps
/// again (`LARP_REFLEX_SLEEP_DEPTH`, 0 to 4, default 1): 0 is every tick, as
/// without the switch, and a value it cannot read stays 1.
fn parse_depth_k(value: Option<&str>) -> u64 {
    value.and_then(|v| v.trim().parse::<u64>().ok()).filter(|k| *k <= 4).unwrap_or(1)
}

/// `LARP_REFLEX_SLEEP_TARGET_MS` in microseconds, 0 for unset: with it set,
/// depth mode also sleeps while the PC latency the report last gave is above
/// it, for a queue of the driver's that the ticks' and presents' count cannot
/// see. The report is read only with `LARP_LATENCY_REPORT=1`.
fn parse_target_us(value: Option<&str>) -> u64 {
    value
        .and_then(|v| v.trim().parse::<u64>().ok())
        .and_then(|ms| ms.checked_mul(1_000))
        .unwrap_or(0)
}

/// What `LARP_REFLEX_SLEEP` asks of the pre-tick sleep.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Sleep {
    /// Unset, empty or any value but the two below: every tick.
    Always,
    /// `0`, `off`, `false`, `no`: none at all.
    Off,
    /// `depth`: only while the pipeline already holds `k` frames ahead.
    Depth { k: u64, target_us: u64 },
}

/// Whether a tick at `depth` frames already in flight takes the pre-tick
/// sleep: always, never, or — in depth mode — from the `k`th frame ahead on,
/// and there also while the PC latency the report last gave is above the
/// target (0 for no such arm, and 0 before the first line).
fn sleeps(mode: Sleep, depth: u64, last_pc_us: u64) -> bool {
    match mode {
        Sleep::Always => true,
        Sleep::Off => false,
        Sleep::Depth { k, target_us } => depth >= k || (target_us != 0 && last_pc_us > target_us),
    }
}

/// What [`tick_begin`] does before a tick (`LARP_REFLEX_SLEEP`, default on).
/// `LARP_REFLEX_SLEEP=0` skips the sleep alone; `LARP_REFLEX_SLEEP=depth`
/// sleeps only on the ticks whose frame has one or more already in flight
/// ahead of the card (`LARP_REFLEX_SLEEP_DEPTH`, default 1; 0 is every tick,
/// as without the switch), so the update thread first fills an empty pipeline
/// and the sleep then overlaps the frame before instead of running in series.
/// Whatever is chosen, the low latency mode stays as it was asked for and
/// every PCL marker is sent where it was, since DLSS frame generation needs
/// Reflex seen to be active (it fails with status 0x2, Reflex not detected,
/// when the mode is off). Read once.
fn sleep_mode() -> Sleep {
    static MODE: OnceLock<Sleep> = OnceLock::new();
    *MODE.get_or_init(|| {
        let raw = std::env::var("LARP_REFLEX_SLEEP").ok();
        if parse_sleep_depth(raw.as_deref()) {
            let k = parse_depth_k(std::env::var("LARP_REFLEX_SLEEP_DEPTH").ok().as_deref());
            let target_us =
                parse_target_us(std::env::var("LARP_REFLEX_SLEEP_TARGET_MS").ok().as_deref());
            if target_us == 0 {
                tracing::info!(
                    "Reflex: pre-tick CPU sleep only when the pipeline already holds {k} frame(s) ahead (LARP_REFLEX_SLEEP=depth); the low latency mode and every PCL marker stay as they are"
                );
            } else {
                tracing::info!(
                    "Reflex: pre-tick CPU sleep only when the pipeline already holds {k} frame(s) ahead or the reported PC latency is above {target_us} us (LARP_REFLEX_SLEEP=depth, LARP_REFLEX_SLEEP_TARGET_MS); the low latency mode and every PCL marker stay as they are"
                );
            }
            return Sleep::Depth { k, target_us };
        }
        if parse_sleep_enabled(raw.as_deref()) {
            return Sleep::Always;
        }
        tracing::info!(
            "Reflex: pre-tick CPU sleep disabled (LARP_REFLEX_SLEEP=0); the low latency mode and every PCL marker stay as they are, so frame generation still sees Reflex"
        );
        Sleep::Off
    })
}

/// A sleep longer than this is not pacing any more: the driver sleeps for a
/// part of a frame (33 ms was the longest of all our measured runs), and this
/// is the whole of one at 4 fps.
const LONG_SLEEP: Duration = Duration::from_millis(250);
/// So many long sleeps in a row and the driver is taken to hang. One alone,
/// or a few with others between them, also comes of a loading screen or a
/// window being moved.
const LONG_SLEEPS: u32 = 5;

/// Looks after the driver's sleep: where it holds the title's update thread
/// for long again and again, the game is better off without it. (A sleep that
/// never returns cannot be helped here: its thread is in the driver.)
/// `LARP_REFLEX_SLEEP_GUARD` (default on; `0`/`off` restores old behaviour):
/// adapted from Legend `94d6d58b`/`f43baaa6`/`0ce9ab04`/`37df2b61`
/// (GPL-3.0-or-later).
#[derive(Debug, Default, PartialEq, Eq)]
struct SleepGuard {
    /// Long sleeps since the last that was not.
    long: u32,
    /// No sleeps any more, until the mode changes or they are asked for anew.
    given_up: bool,
    /// Whether frame generation was running when the sleeps were last asked for.
    generating: bool,
}

impl SleepGuard {
    /// A sleep of `took` is over. True for the one that has the sleeps given up.
    fn slept(&mut self, took: Duration) -> bool {
        self.long = if took > LONG_SLEEP { self.long + 1 } else { 0 };
        let give_up = !self.given_up && self.long >= LONG_SLEEPS;
        self.given_up |= give_up;
        give_up
    }

    /// Whether the driver may sleep now. Sleeps nobody asks for are over, and
    /// so are those before frame generation was turned on or off: the next
    /// ones are a new chance.
    fn may_sleep(&mut self, asked: bool, generating: bool) -> bool {
        if !asked || generating != self.generating {
            *self = Self { generating, ..Self::default() };
        }
        asked && !self.given_up
    }
}

fn sleep_guard() -> std::sync::MutexGuard<'static, SleepGuard> {
    static GUARD: Mutex<SleepGuard> = Mutex::new(SleepGuard { long: 0, given_up: false, generating: false });
    GUARD.lock().unwrap_or_else(PoisonError::into_inner)
}

fn sleep_guard_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::portswitch::env_on("LARP_REFLEX_SLEEP_GUARD"))
}

// CPU-load adaptive sleep (Tequila v0.5.0, adapted). While the processor
// limits the frame rate there is no queue in front of the card to keep
// short, and the driver's sleep only delays the next frame. When the
// driver's own reports show the card idle, the tick goes without the sleep
// and the driver's low latency mode is paused with it; the markers go on.

/// Generation of the mode as given to the driver, the last frame number
/// before it, and the highest frame number whose present has begun.
static GENERATION: AtomicU64 = AtomicU64::new(0);
static SINCE: AtomicU64 = AtomicU64::new(0);
static PRESENTED_FRAME: AtomicU64 = AtomicU64::new(0);

/// The generation whose ticks go without the driver's sleep; 0 for none.
static CPU_BOUND: AtomicU64 = AtomicU64::new(0);
/// Whether the driver's low latency mode is paused for a CPU-bound stretch.
static PAUSED: AtomicBool = AtomicBool::new(false);

/// Waits of the frame being presented, in microseconds.
static GPU_WAIT_US: AtomicU64 = AtomicU64::new(0);
static DXGI_US: AtomicU64 = AtomicU64::new(0);
static PACED_US: AtomicU64 = AtomicU64::new(0);
static PRESENT_STARTED: Mutex<Option<(u64, Instant)>> = Mutex::new(None);

/// `LARP_REFLEX_CPU_SLEEP`: the driver's sleep while the processor limits
/// the frame rate, through NVAPI only (`auto` default, `always` restores
/// the old sleep every tick, `never` skips it unless frame generation or a
/// limit needs it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CpuSleep {
    Auto,
    Always,
    Never,
}

fn parse_cpu_sleep(value: &str) -> CpuSleep {
    match value.trim().to_ascii_lowercase().as_str() {
        "" | "auto" => CpuSleep::Auto,
        "always" => CpuSleep::Always,
        "never" => CpuSleep::Never,
        _ => {
            tracing::warn!(value, "Invalid LARP_REFLEX_CPU_SLEEP, using auto");
            CpuSleep::Auto
        }
    }
}

fn cpu_sleep_policy() -> CpuSleep {
    static POLICY: OnceLock<CpuSleep> = OnceLock::new();
    *POLICY.get_or_init(|| parse_cpu_sleep(&std::env::var("LARP_REFLEX_CPU_SLEEP").unwrap_or_default()))
}

/// Whether a tick sleeps through NVAPI. `held`: frame generation or a limit
/// paces the frames by this sleep, so it stays in every policy.
const fn should_sleep(policy: CpuSleep, cpu_bound: bool, held: bool) -> bool {
    held || match policy {
        CpuSleep::Auto => !cpu_bound,
        CpuSleep::Always => true,
        CpuSleep::Never => false,
    }
}

fn sleep_held() -> bool {
    LIMIT_GIVEN.load(Relaxed) != 0 || crate::dlssfg::running().is_some()
}

/// One presented frame's waits, in microseconds.
#[derive(Clone, Copy, Default)]
pub(crate) struct Load {
    gpu_wait_us: u64,
    present_us: u64,
    paced_us: u64,
}

/// The card's busy share by the driver's reports of its last frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Reading {
    busy: u64,
    newest: u64,
    behind: u64,
}

impl Reading {
    fn at(self, presented: u64) -> Result<Self, Unread> {
        let behind = presented.wrapping_sub(self.newest);
        if behind > STALE {
            Err(Unread::Stale(behind))
        } else {
            Ok(Self { behind, ..self })
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unread {
    Not,
    NoFunction,
    Refused(i32),
    Few,
    Stale(u64),
    Frozen(u64),
    Disordered,
    Untimed,
}

const STALE: u64 = 32;

/// The card's busy share from the driver's reports: active microseconds
/// over frame microseconds, over the newest [`WINDOW`] reports past `since`.
fn gpu_busy(reports: &[Report; 64], since: u64, presented: u64) -> Result<Reading, Unread> {
    let newest = &reports[64 - WINDOW..];
    if newest.iter().any(|r| r.frame_id <= since) {
        return Err(Unread::Few);
    }
    if newest.windows(2).any(|pair| pair[0].frame_id >= pair[1].frame_id)
        || newest.iter().any(|r| r.frame_id > presented)
    {
        return Err(Unread::Disordered);
    }
    let untimed = |r: &Report| {
        r.gpu_render_start_time == 0
            || r.gpu_render_end_time <= r.gpu_render_start_time
            || r.gpu_active_render_time_us == 0
            || r.gpu_frame_time_us == 0
    };
    if newest.iter().any(untimed) {
        return Err(Unread::Untimed);
    }
    let sum = |of: fn(&Report) -> u32| newest.iter().map(|r| u64::from(of(r))).sum::<u64>();
    let busy = sum(|r| r.gpu_active_render_time_us) * 100 / sum(|r| r.gpu_frame_time_us);
    Reading { busy: busy.min(100), newest: newest[WINDOW - 1].frame_id, behind: 0 }.at(presented)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Keeps {
    Pacing = 0,
    Unread = 1,
    GpuBusy = 2,
    GpuWait = 3,
    Present = 4,
    Cap = 5,
}

impl Keeps {
    const fn card(self) -> bool {
        !matches!(self, Self::Pacing | Self::Cap)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Change {
    Begins,
    Ends(Keeps),
}

/// Tells the stretches in which the processor limits the frame rate.
struct CpuBound {
    presents: [u64; WINDOW],
    at: usize,
    calm: u32,
    need: u32,
    without: Option<u32>,
    kept: [u32; 6],
}

const WINDOW: usize = 4;
const CALM_FRAMES: u32 = 16;
const SHORT_STRETCH: u32 = 240;
const CALM_MOST: u32 = 512;
const BUSY_PERCENT: [u64; 2] = [88, 96];
const WAIT_US: [u64; 2] = [500, 2_000];
const PRESENT_US: [u64; 2] = [2_000, 5_000];

impl CpuBound {
    const fn new() -> Self {
        Self { presents: [0; WINDOW], at: 0, calm: 0, need: CALM_FRAMES, without: None, kept: [0; 6] }
    }

    fn present_us(&self) -> u64 {
        self.presents.iter().sum::<u64>() / WINDOW as u64
    }

    fn keeps(&self, load: Load, busy: Option<u64>, held: bool) -> Option<Keeps> {
        let level = usize::from(self.without.is_some());
        if held {
            return Some(Keeps::Pacing);
        }
        let Some(busy) = busy else { return Some(Keeps::Unread) };
        [
            (busy >= BUSY_PERCENT[level], Keeps::GpuBusy),
            (load.gpu_wait_us >= WAIT_US[level], Keeps::GpuWait),
            (self.present_us() >= PRESENT_US[level], Keeps::Present),
            (load.paced_us >= WAIT_US[level], Keeps::Cap),
        ]
        .into_iter()
        .find_map(|(over, why)| over.then_some(why))
    }

    fn frame(&mut self, load: Load, busy: Option<u64>, held: bool) -> Option<Change> {
        self.presents[self.at] = load.present_us;
        self.at = (self.at + 1) % WINDOW;
        let keeps = self.keeps(load, busy, held);
        if let Some(why) = keeps {
            self.kept[why as usize] += 1;
        }
        let Some(frames) = self.without else {
            self.calm = if keeps.is_none() { self.calm + 1 } else { 0 };
            if self.calm < self.need {
                return None;
            }
            self.calm = 0;
            self.without = Some(0);
            return Some(Change::Begins);
        };
        let Some(why) = keeps else {
            let frames = frames.saturating_add(1);
            self.without = Some(frames);
            if frames >= SHORT_STRETCH {
                self.need = CALM_FRAMES;
            }
            return None;
        };
        if why.card() && frames < SHORT_STRETCH {
            self.need = (self.need * 2).min(CALM_MOST);
        }
        self.without = None;
        Some(Change::Ends(why))
    }
}

struct Watch {
    generation: u64,
    bound: CpuBound,
    reading: Result<Reading, Unread>,
    seen: u64,
    next: usize,
    since: u64,
    readings: u64,
    usable: u64,
    busy_sum: u64,
    read_us: u64,
    read_longest_us: u64,
    results: Option<Box<NvLatency>>,
}

static WATCH: Mutex<Watch> = Mutex::new(Watch::new());

impl Watch {
    const fn new() -> Self {
        Self {
            generation: 0,
            bound: CpuBound::new(),
            reading: Err(Unread::Not),
            seen: 0,
            next: 0,
            since: 0,
            readings: 0,
            usable: 0,
            busy_sum: 0,
            read_us: 0,
            read_longest_us: 0,
            results: None,
        }
    }

    fn reset(&mut self, generation: u64, since: u64) {
        self.generation = generation;
        self.bound = CpuBound::new();
        self.reading = Err(Unread::Not);
        self.seen = 0;
        self.next = 0;
        self.since = self.since.max(since);
    }

    fn due(&mut self) -> bool {
        let due = self.next == 0;
        self.next = if due { WINDOW - 1 } else { self.next - 1 };
        due
    }

    fn read(&mut self, api: &Api, presented: u64) {
        let Some(latency) = api.get_latency else {
            self.reading = Err(Unread::NoFunction);
            return;
        };
        let params = self.results.get_or_insert_with(|| {
            Box::new(NvLatency { version: 0, frame_report: [NvReport::default(); 64], reserved: [0; 32] })
        });
        let ptr: *mut NvLatency = &mut **params;
        // SAFETY: integer-only layout; clear stale rows and reserved fields
        // before restoring the version word.
        unsafe { std::ptr::write_bytes(ptr, 0, 1) };
        params.version = version::<NvLatency>();
        let before = Instant::now();
        // SAFETY: the host device and a structure of the version it names.
        let status = unsafe { latency(api.device as *mut c_void, ptr) };
        let us = before.elapsed().as_micros() as u64;
        self.read_us += us;
        self.read_longest_us = self.read_longest_us.max(us);
        self.readings += 1;
        self.reading = if status == 0 {
            let mut reports = [Report::default(); 64];
            for (report, frame) in reports.iter_mut().zip(&params.frame_report) {
                *report = frame.report;
            }
            gpu_busy(&reports, self.since, presented)
        } else {
            Err(Unread::Refused(status))
        };
        let Ok(reading) = self.reading else { return };
        if reading.newest <= self.seen && self.bound.without.is_none() {
            self.reading = Err(Unread::Frozen(reading.newest));
            return;
        }
        self.seen = self.seen.max(reading.newest);
        self.usable += 1;
        self.busy_sum += reading.busy;
    }

    fn frame(
        &mut self,
        api: &Api,
        load: Load,
        held: bool,
        stamp: impl Fn() -> (u64, u64, u64),
    ) -> Option<Change> {
        let (generation, since, presented) = stamp();
        if self.generation != generation {
            self.reset(generation, since);
        }
        if self.due() {
            self.read(api, presented);
            let after = stamp();
            if self.generation != after.0 {
                self.reset(after.0, after.1);
                return None;
            }
        }
        self.reading = self.reading.and_then(|r| r.at(presented));
        self.bound.frame(load, self.reading.ok().map(|r| r.busy), held)
    }
}

const fn cpu_bound_in(verdict: u64, generation: u64) -> bool {
    generation != 0 && verdict == generation
}

const fn follows_cpu_bound(active: bool, streamline: bool, policy: CpuSleep) -> bool {
    active && !streamline && matches!(policy, CpuSleep::Auto)
}

fn follows_cpu_bound_now() -> bool {
    follows_cpu_bound(ACTIVE.load(Relaxed), crate::streamline::active(), cpu_sleep_policy())
}

fn current_stamp() -> (u64, u64, u64) {
    (
        GENERATION.load(Relaxed),
        SINCE.load(Relaxed),
        PRESENTED_FRAME.load(Relaxed),
    )
}

/// One presented frame: advance the automatic CPU-bound watch and pause or
/// resume the driver's low latency mode as needed.
pub(crate) fn frame_load(load: Load) {
    if cpu_sleep_policy() != CpuSleep::Auto {
        return;
    }
    let mut watch = WATCH.lock().unwrap_or_else(PoisonError::into_inner);
    let api = if follows_cpu_bound_now() {
        API.get().and_then(|api| api.as_ref().ok())
    } else {
        None
    };
    let Some(api) = api else {
        CPU_BOUND.store(0, Relaxed);
        watch.reset(0, LAST.load(Relaxed));
        return;
    };
    let held = sleep_held();
    let Some(change) = watch.frame(api, load, held, current_stamp) else { return };
    CPU_BOUND.store(if change == Change::Begins { watch.generation } else { 0 }, Relaxed);
    let reading = watch.reading;
    let present_us = watch.bound.present_us();
    let need = watch.bound.need;
    drop(watch);
    let sleeps = pace_nvapi(api, false);
    match (change, sleeps) {
        (Change::Begins, false) => tracing::info!(
            ?reading,
            present_us,
            "Reflex: the processor limits the frame rate; low latency mode paused, game ticks go without the driver's sleep"
        ),
        (Change::Ends(why), true) => tracing::info!(
            ?why,
            ?reading,
            present_us,
            gpu_wait_us = load.gpu_wait_us,
            paced_us = load.paced_us,
            next = need,
            "Reflex: low latency mode resumed, the driver's sleep is back before each game tick"
        ),
        _ => tracing::warn!(
            ?change,
            sleeps,
            ?reading,
            present_us,
            "Reflex: the driver refused the low latency mode transition, retrying next tick"
        ),
    }
}

/// Pause or resume the driver's low latency mode for the automatic policy;
/// returns whether its ticks sleep now (the state the driver really has).
fn pace_nvapi(api: &Api, log_transition: bool) -> bool {
    let held = sleep_held();
    let policy = cpu_sleep_policy();
    let verdict = CPU_BOUND.load(Relaxed);
    let generation = GENERATION.load(Relaxed);
    let sleeps = should_sleep(policy, cpu_bound_in(verdict, generation), held);
    let _one = GIVING.lock().unwrap_or_else(PoisonError::into_inner);
    if !ACTIVE.load(Relaxed) {
        return sleeps;
    }
    let paused = PAUSED.load(Relaxed);
    if sleeps == paused {
        let boost = GIVEN.load(Relaxed) == Mode::Boost as u8;
        let limit = LIMIT_GIVEN.load(Relaxed);
        let mut mode = SleepMode {
            version: version::<SleepMode>(),
            low_latency: u8::from(sleeps),
            boost: u8::from(sleeps && boost),
            minimum_interval_us: if sleeps { limit } else { 0 },
            use_markers: 1,
            use_min_queue_time: 0,
            reserved: [0; 30],
        };
        // SAFETY: the host device and a structure of the version it names.
        let status = unsafe { (api.set_sleep_mode)(api.device as *mut c_void, &mut mode) };
        if status == 0 {
            PAUSED.store(!sleeps, Relaxed);
            if log_transition {
                if sleeps {
                    tracing::info!("Reflex: low latency mode resumed, the driver's sleep is back before each game tick");
                } else {
                    tracing::info!(
                        "Reflex: the processor limits the frame rate; low latency mode paused, game ticks go without the driver's sleep"
                    );
                }
            }
        } else {
            REFUSED.fetch_add(1, Relaxed);
        }
    }
    !PAUSED.load(Relaxed)
}

/// Waits of the frame's presentation, counted independently of the optional
/// hitch diagnostics (`crate::hitch::note_us` forwards them before its gate).
pub(crate) fn note_wait(slot: usize, us: u64) {
    if us != 0 && ACTIVE.load(Relaxed) && !crate::streamline::active() {
        match slot {
            crate::hitch::GPU_WAIT => &GPU_WAIT_US,
            crate::hitch::PRESENT => &DXGI_US,
            crate::hitch::FRAME_WAIT => &PACED_US,
            _ => return,
        }
        .fetch_add(us, Relaxed);
    }
}

fn load_after_present(elapsed_us: u64) {
    if !ACTIVE.load(Relaxed) || crate::streamline::active() {
        return;
    }
    let dxgi = DXGI_US.swap(0, Relaxed);
    frame_load(Load {
        gpu_wait_us: GPU_WAIT_US.swap(0, Relaxed),
        present_us: if dxgi == 0 { elapsed_us } else { dxgi },
        paced_us: PACED_US.swap(0, Relaxed),
    });
}

fn reset_load_counters() {
    GPU_WAIT_US.store(0, Relaxed);
    DXGI_US.store(0, Relaxed);
    PACED_US.store(0, Relaxed);
    *PRESENT_STARTED.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

/// The title's update thread is about to run a game tick: the driver's
/// sleep, then the simulation of a new frame begins.
pub fn tick_begin() {
    let Some(api) = api() else { return };
    // Pause/resume the driver's low latency mode for the automatic CPU-load
    // policy before taking any token (lock order: GIVING alone).
    let driver_sleeps = match api {
        Backend::Nvapi(api) => pace_nvapi(api, true),
        Backend::Streamline => true,
    };
    // Sampled before this tick's number: the frames ticked and not yet
    // presented, i.e. those the sleep would have to overlap.
    let depth = LAST.load(Relaxed).saturating_sub(PRESENTED.load(Relaxed));
    let mode = sleep_mode();
    // Numbered first: Streamline's sleep is for the frame about to begin.
    // The token is taken before the number, in the submitting lock a
    // reset checks, and held over the sleep and the first marker.
    let _token = reset_defer().then(Token::acquire).flatten();
    let frame = number();
    let asked = sleeps(mode, depth, LAST_PC_US.load(Relaxed)) && driver_sleeps;
    let generating = crate::dlssfg::running().is_some();
    let guard = sleep_guard_on();
    let may_sleep = if guard { sleep_guard().may_sleep(asked, generating) } else { asked };
    if may_sleep {
        let _zone = larp_tracy::zone!("Reflex: the driver's sleep before the game tick");
        let before = Instant::now();
        let slept_ok = match api {
            Backend::Streamline => crate::streamline::reflex_sleep(frame),
            // SAFETY: the host device.
            Backend::Nvapi(api) => unsafe { (api.sleep)(api.device as *mut c_void) == 0 },
        };
        if !slept_ok {
            REFUSED.fetch_add(1, Relaxed);
        }
        let took = before.elapsed();
        let slept = took.as_micros() as u64;
        SLEEPS.fetch_add(1, Relaxed);
        SLEPT_US.fetch_add(slept, Relaxed);
        LONGEST_US.fetch_max(slept, Relaxed);
        if guard && sleep_guard().slept(took) {
            tracing::warn!(
                "Reflex: the driver held the update thread for more than {} ms {LONG_SLEEPS} times in a row (the last \
                 for {:.0} ms); no more sleeps before a game tick until the mode or frame generation changes, the \
                 markers go on",
                LONG_SLEEP.as_millis(),
                took.as_secs_f64() * 1e3,
            );
        }
    } else if matches!(mode, Sleep::Depth { .. }) {
        SKIPPED.fetch_add(1, Relaxed);
    }
    TICK.store(frame, Relaxed);
    mark(api, frame, Kind::SimulationStart);
}

/// Whether the first heap flip ends the simulation (`LARP_REFLEX_FIRST_FLIP`,
/// default on; `0` or `off` restores simulation end at tick return). Adapted
/// from VODKA 3b363637 (which adapted larp-more-better v0.8.0).
fn first_flip_ends_simulation() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch_on("LARP_REFLEX_FIRST_FLIP");
        tracing::info!(
            on,
            "Reflex: simulation ends at the first frame heap flip, or at tick return when a tick builds no frame (LARP_REFLEX_FIRST_FLIP)"
        );
        on
    })
}

/// Takes the open tick a simulation end closes: the first heap flip or tick
/// return consumes it once, and a second flip or tick return finds none.
fn take_simulation_end(tick: &AtomicU64) -> Option<u64> {
    match tick.swap(0, Relaxed) {
        0 => None,
        frame => Some(frame),
    }
}

/// The game tick [`tick_begin`] opened has returned.
pub fn tick_end() {
    let frame = take_simulation_end(&TICK);
    if let (Some(frame), Some(api)) = (frame, api()) {
        mark(api, frame, Kind::SimulationEnd);
    }
}

/// The update thread flips the frame heaps: the tick it is in has a frame
/// for the render thread. Outside a tick (the title's start and end) and at
/// a tick's second flip, nothing. With `LARP_REFLEX_FIRST_FLIP` on, the first
/// flip also ends the open simulation before the render wait.
pub fn frame_built() {
    if first_flip_ends_simulation() {
        if let Some(frame) = take_simulation_end(&TICK) {
            if let Some(api) = api() {
                mark(api, frame, Kind::SimulationEnd);
            }
            if FLIPPED.swap(frame, Relaxed) != frame && BUILT.swap(frame, Relaxed) != 0 {
                NOT_BEGUN.fetch_add(1, Relaxed);
            }
        }
        return;
    }
    let frame = TICK.load(Relaxed);
    if frame != 0 && FLIPPED.swap(frame, Relaxed) != frame && BUILT.swap(frame, Relaxed) != 0 {
        NOT_BEGUN.fetch_add(1, Relaxed);
    }
}

/// The render thread posts a frame's token item, with the token the frame's
/// record has: 0 for a new frame, whose item the submit thread runs as the
/// origin event. A record that has its token is shown again with no origin
/// event; its present takes a number of its own.
pub fn frame_posted(token: u64) {
    let built = BUILT.swap(0, Relaxed);
    if token != 0 {
        NOT_BEGUN.fetch_add(u64::from(built != 0), Relaxed);
        return;
    }
    if !ACTIVE.load(Relaxed) {
        return;
    }
    let frame = if built != 0 { (built, true) } else { (number(), false) };
    let mut submitting = submitting();
    submitting.posted.push_back(frame);
    while submitting.posted.len() > POSTED {
        submitting.posted.pop_front();
        NOT_RUN.fetch_add(1, Relaxed);
    }
}

/// The title's submit thread begins a frame at the origin event: the oldest
/// posted one, or with none posted one of its own.
pub(crate) fn submit_begin() {
    let Some(api) = api() else { return };
    let frame = {
        let mut submitting = submitting();
        let frame = submitting.posted.pop_front().unwrap_or_else(|| (number(), false));
        submitting.current = Some(frame);
        frame.0
    };
    mark(api, frame, Kind::SubmitStart);
}

/// Whether `PRESENTING`'s present has its start marked (legacy path).
static STARTED: AtomicBool = AtomicBool::new(true);

/// The title presents: the frame its submission ends with, for
/// [`present_end`]; 0 without the mode. Its present's start is marked
/// later, by [`present_start`] (or in [`present_end`] if never called).
pub(crate) fn present_begin() -> u64 {
    let Some(api) = api() else { return 0 };
    let (frame, ticked) = submitting().current.take().unwrap_or_else(|| (number(), false));
    if ticked { &OF_A_TICK } else { &OF_THEIR_OWN }.fetch_add(1, Relaxed);
    mark(api, frame, Kind::SubmitEnd);
    PRESENTING.store(frame, Relaxed);
    PRESENTED_FRAME.fetch_max(frame, Relaxed);
    STARTED.store(false, Relaxed);
    *PRESENT_STARTED.lock().unwrap_or_else(PoisonError::into_inner) = Some((frame, Instant::now()));
    frame
}

/// Marks the legacy present's start once, right before the swap chain call.
#[allow(dead_code)]
pub(crate) fn present_start() {
    let frame = PRESENTING.load(Relaxed);
    if frame != 0
        && !STARTED.swap(true, Relaxed)
        && let Some(api) = api()
    {
        mark(api, frame, Kind::PresentStart);
    }
}

/// The present [`present_begin`] opened has been made.
pub(crate) fn present_end(frame: u64) {
    PRESENTING.store(0, Relaxed);
    if frame != 0 {
        PRESENTED.fetch_add(1, Relaxed);
        let elapsed_us = {
            let mut started = PRESENT_STARTED.lock().unwrap_or_else(PoisonError::into_inner);
            match *started {
                Some((f, at)) if f == frame => {
                    *started = None;
                    at.elapsed().as_micros() as u64
                }
                _ => 0,
            }
        };
        if let Some(api) = api() {
            if !STARTED.swap(true, Relaxed) {
                mark(api, frame, Kind::PresentStart);
            }
            mark(api, frame, Kind::PresentEnd);
            if matches!(api, Backend::Nvapi(_)) {
                load_after_present(elapsed_us);
            }
        }
    }
}

/// A frame reserved for composition, so its submission can end at the
/// final display list's signal instead of at the present's entry
/// (`LARP_REFLEX_SUBMIT_FINAL`, from larpcity PR #6864, adapted to the
/// atomics this module keeps). Created by [`presentation`] at the
/// present's start; the final list's sender calls `submitted` after
/// its signal succeeds, and the swap chain call is bracketed by
/// [`Presentation::present`]. Frames with no list of their own
/// (catch-up and paced pictures) carry no `Presentation` at all.
pub(crate) struct Presentation {
    frame: u64,
    token: Option<Token>,
    submitted: bool,
    counted: bool,
    load_us: Option<u64>,
}

impl Presentation {
    fn empty() -> Self {
        Self { frame: 0, token: None, submitted: false, counted: false, load_us: None }
    }

    /// The frame, while it is still the presenting one (0: none, or a
    /// mode change took it).
    fn id(&self) -> u64 {
        if self.frame != 0 && PRESENTING.load(Relaxed) == self.frame {
            self.frame
        } else {
            0
        }
    }

    /// Pins the mode from Streamline tagging through the present's
    /// end, returning the frame (0 without one): a reset before
    /// tagging leaves the tags and the markers without a token. With
    /// `reset_defer` off this is the old presenting-frame read.
    pub(crate) fn pin(&mut self) -> u64 {
        if self.token.is_none() && self.frame != 0 && reset_defer() {
            self.token = Token::acquire();
        }
        self.id()
    }

    /// Ends submission: once, and only while the frame still stands.
    /// Callers invoke it only after the final list's signal succeeded,
    /// so a failed signal leaves no `SubmitEnd` behind.
    pub(crate) fn submitted(&mut self) {
        if submit_end_due(true, self.submitted, self.id() != 0)
            && let Some(api) = api()
        {
            mark(api, self.frame, Kind::SubmitEnd);
        }
        self.submitted = true;
    }

    /// Brackets only the swap chain call with the present markers,
    /// even on a failed result, and releases the frame at the end.
    pub(crate) fn present<R>(&mut self, call: impl FnOnce() -> R) -> R {
        if self.pin() == 0 {
            self.clear();
            return call();
        }
        if let Some(api) = api() {
            mark(api, self.frame, Kind::PresentStart);
        }
        let started = Instant::now();
        let result = call();
        let elapsed_us = started.elapsed().as_micros() as u64;
        let backend = api();
        if let Some(api) = backend {
            mark(api, self.frame, Kind::PresentEnd);
        }
        if matches!(backend, Some(Backend::Nvapi(_))) {
            self.load_us = Some(elapsed_us);
        }
        self.clear();
        result
    }

    fn clear(&mut self) {
        if self.frame != 0 {
            if PRESENTING.load(Relaxed) == self.frame {
                PRESENTING.store(0, Relaxed);
            }
            // Counted presented for the depth gate, as `present_end`
            // counted it: a frame abandoned on an early return from
            // the present still leaves the pipeline.
            if !self.counted {
                PRESENTED.fetch_add(1, Relaxed);
                self.counted = true;
            }
            self.frame = 0;
        }
        self.token = None;
    }
}

impl Drop for Presentation {
    fn drop(&mut self) {
        self.clear();
        // Deferred to the drop, at the end of the host's present: the host
        // records the DXGI Present wait after `present()` returns, so the
        // per-frame wait is read here, after it.
        if let Some(us) = self.load_us.take() {
            load_after_present(us);
        }
    }
}

/// Reserves the present's frame without ending its submission; empty
/// (no frame, no markers) while `submit_final` is off, so every caller
/// on the old path is untouched.
pub(crate) fn presentation() -> Presentation {
    if !submit_final() {
        return Presentation::empty();
    }
    let Some(_api) = api() else {
        return Presentation::empty();
    };
    let (frame, ticked) = submitting().current.take().unwrap_or_else(|| (number(), false));
    if ticked { &OF_A_TICK } else { &OF_THEIR_OWN }.fetch_add(1, Relaxed);
    PRESENTING.store(frame, Relaxed);
    PRESENTED_FRAME.fetch_max(frame, Relaxed);
    Presentation { frame, token: None, submitted: false, counted: false, load_us: None }
}

/// Marks the final list only after its signal succeeds, before the
/// caller registers its wait: on a failed signal `register` never runs.
pub(crate) fn before_fence<T, E>(
    signal: Result<T, E>,
    reflex: Option<&mut Presentation>,
    register: impl FnOnce(T) -> Result<(), E>,
) -> Result<(), E> {
    let value = signal?;
    if let Some(frame) = reflex {
        frame.submitted();
    }
    register(value)
}

/// Brackets `call` with the present markers when it carries a frame;
/// catch-up and paced pictures have no frame of their own to mark.
pub(crate) fn present<R>(frame: Option<&mut Presentation>, call: impl FnOnce() -> R) -> R {
    match frame {
        Some(frame) => frame.present(call),
        None => call(),
    }
}

/// The log's line of what was counted since the last, while the mode is on.
pub(crate) fn line() {
    if !ACTIVE.load(Relaxed) {
        return;
    }
    let sleeps = SLEEPS.swap(0, Relaxed);
    let skipped = SKIPPED.swap(0, Relaxed);
    let slept = SLEPT_US.swap(0, Relaxed);
    tracing::debug!(
        "Reflex since the last line: {} sleeps before a game tick and {} skipped by the depth gate, {:.1} ms on average, the longest {:.1} ms; presents with a tick's frame number {} and with one of their own {}; built frames the render thread did not begin {} and posted ones the submit thread did not {}; calls refused {}",
        sleeps,
        skipped,
        slept as f64 / 1e3 / sleeps.max(1) as f64,
        LONGEST_US.swap(0, Relaxed) as f64 / 1e3,
        OF_A_TICK.swap(0, Relaxed),
        OF_THEIR_OWN.swap(0, Relaxed),
        NOT_BEGUN.swap(0, Relaxed),
        NOT_RUN.swap(0, Relaxed),
        REFUSED.swap(0, Relaxed),
    );
}

#[cfg(test)]
mod limit_tests {
    use super::{interval_us, parse_fps};

    #[test]
    fn interval_is_the_base_frame_over_the_presents_of_each() {
        assert_eq!(interval_us(0, 0), 0);
        assert_eq!(interval_us(0, 3), 0);
        assert_eq!(interval_us(60, 0), 16_667);
        assert_eq!(interval_us(60, 1), 8_333);
        assert_eq!(interval_us(32, 0), 31_250);
        assert_eq!(interval_us(32, 1), 15_625);
        assert_eq!(interval_us(32, 3), 7_813);
        assert_eq!(interval_us(30, 2), 11_111);
    }

    #[test]
    fn fps_switch_takes_10_to_240_only() {
        assert_eq!(parse_fps("32"), Some(32));
        assert_eq!(parse_fps(" 10 "), Some(10));
        assert_eq!(parse_fps("240"), Some(240));
        assert_eq!(parse_fps("9"), None);
        assert_eq!(parse_fps("241"), None);
        assert_eq!(parse_fps("32.5"), None);
        assert_eq!(parse_fps(""), None);
        assert_eq!(parse_fps("-30"), None);
    }
}

/// Reads `LARP_LATENCY_REPORT` once: the latency line is logged only with
/// it set to 1.
fn report_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var("LARP_LATENCY_REPORT").is_ok_and(|v| v.trim() == "1"))
}

/// The newest frame's number the latency line has taken from the report:
/// the driver's report holds the last 64 frames, so most of them were
/// logged in the window before.
static REPORTED: AtomicU64 = AtomicU64::new(0);

/// The median PC latency (simulation start to the card's end of the render)
/// of the reports the latency line last read, 0 before the first: depth
/// mode's second trigger (`LARP_REFLEX_SLEEP_TARGET_MS`).
static LAST_PC_US: AtomicU64 = AtomicU64::new(0);

/// The overlay is a reader of the existing reports. Never ask the
/// driver for timing on a paint, or wait for the thread writing it.
/// Keep this separate from the sleep controller's last good value.
static PANEL_TIMING: Mutex<Option<(Instant, u64)>> = Mutex::new(None);

fn useful_window(n: usize, us: u64) -> bool {
    (16..=64).contains(&n) && (1..=1_000_000).contains(&us)
}

fn panel_window(value: Option<(Instant, u64)>, now: Instant) -> Option<f64> {
    let (at, us) = value?;
    (now.checked_duration_since(at)?.as_millis() <= 7500).then_some(us as f64 / 1000.)
}

pub(crate) fn panel_ms() -> Option<f64> {
    if !report_enabled() {
        return None;
    }
    let value = *PANEL_TIMING.try_lock().ok()?;
    panel_window(value, Instant::now())
}

/// How long from `from` to `to`, in microseconds: `None` where the driver
/// did not mark that time (0) or marked them in that frame's order no more
/// (a report of a frame not yet presented, or one ten seconds or more long,
/// which is not a frame's path).
fn span(from: u64, to: u64) -> Option<u64> {
    (from != 0 && to > from && to - from < 10_000_000).then(|| to - from)
}

/// The median and 95th percentile of the first `count` of `values`.
fn median_p95(mut values: [u64; 64], count: usize) -> (u64, u64) {
    let sorted = &mut values[..count];
    sorted.sort_unstable();
    let median = if count % 2 == 0 {
        (sorted[count / 2 - 1] + sorted[count / 2]) / 2
    } else {
        sorted[count / 2]
    };
    // Nearest rank: the least value 95% of the samples are at or below.
    let p95 = sorted[(count * 95).div_ceil(100).saturating_sub(1)];
    (median, p95)
}

/// One stage's samples: only its own nonzero, strictly increasing
/// timestamp pairs count (from larpcity PR #6897 by ExzoTikStyle,
/// GPL-3.0-or-later, adapted to this tree's [`Report`]).
#[derive(Default)]
struct Stage {
    count: usize,
    sum_us: u128,
    max_us: u64,
}

impl Stage {
    fn add(&mut self, [start, end]: [u64; 2]) -> bool {
        let us = end.saturating_sub(start);
        if start == 0 || us == 0 {
            return false;
        }
        self.count += 1;
        self.sum_us += u128::from(us);
        self.max_us = self.max_us.max(us);
        true
    }

    fn millis(&self) -> Option<(usize, f64, f64)> {
        (self.count != 0).then(|| (self.count, self.sum_us as f64 / self.count as f64 / 1e3, self.max_us as f64 / 1e3))
    }
}

/// The per-stage averages and maxima of one report window.
#[derive(Default)]
struct Latency {
    frames: usize,
    sim: Stage,
    submit: Stage,
    driver_present: Stage,
    // The OS render-queue interval, counted independently (upstream fix
    // 7232ca9a, ExzoTikStyle): a frame whose only valid pair is its queue
    // pair still counts, instead of vanishing from the line.
    queue: Stage,
    gpu: Stage,
    total: Stage,
}

/// The per-stage line's figures over the reports past `since` (the
/// watermark the median line above already uses, rewind included):
/// each stage counts its own valid pairs, a frame counts once when at
/// least one stage is valid, and `driver_present` takes the driver pair
/// when valid, else the present pair (the two can overlap; never summed).
/// `queue` (the OS render-queue pair) is its own stage, so a queue-only
/// frame counts too (upstream fix 7232ca9a, ExzoTikStyle).
/// `total` runs from the input sample to the render's end on the card:
/// the only endpoint on that clock (`gpu_active_render_time_us` is a
/// duration). A frame the ring holds twice counts once.
fn stage_stats(reports: &[Report; 64], since: u64) -> Option<Latency> {
    let mut rows: Vec<Report> = reports.iter().copied().filter(|r| r.frame_id != 0 && r.frame_id > since).collect();
    rows.sort_unstable_by_key(|r| r.frame_id);
    let mut stats = Latency::default();
    let mut previous = 0;
    for r in &rows {
        if r.frame_id == previous {
            continue;
        }
        previous = r.frame_id;
        let mut valid = stats.sim.add([r.sim_start_time, r.sim_end_time]);
        valid |= stats.submit.add([r.render_submit_start_time, r.render_submit_end_time]);
        valid |= stats.driver_present.add([r.driver_start_time, r.driver_end_time])
            || stats.driver_present.add([r.present_start_time, r.present_end_time]);
        valid |= stats.queue.add([r.os_render_queue_start_time, r.os_render_queue_end_time]);
        valid |= stats.gpu.add([r.gpu_render_start_time, r.gpu_render_end_time]);
        valid |= stats.total.add([r.input_sample_time, r.gpu_render_end_time]);
        if valid {
            stats.frames += 1;
        }
    }
    (stats.frames != 0).then_some(stats)
}

impl std::fmt::Display for Latency {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "frames={}", self.frames)?;
        for (name, stage) in [("sim", &self.sim), ("submit", &self.submit), ("driver_present", &self.driver_present), ("queue", &self.queue), ("gpu", &self.gpu), ("total", &self.total)] {
            if let Some((count, avg, max)) = stage.millis() {
                write!(f, ", {name} n={count} avg={avg:.2} ms max={max:.2} ms")?;
            }
        }
        Ok(())
    }
}

/// One NVAPI query into `params`: cleared and re-versioned first, so a
/// refused query leaves no stale rows behind (from larpcity PR #6897,
/// adapted). `None` where the query refused.
fn query_latency(params: &mut NvLatency, query: impl FnOnce(&mut NvLatency) -> i32) -> Option<[Report; 64]> {
    // SAFETY: the layout is integers only; clear stale rows and reserved
    // fields before restoring the version word.
    unsafe { std::ptr::write_bytes(params, 0, 1) };
    params.version = version::<NvLatency>();
    (query(params) == 0).then(|| {
        let mut reports = [Report::default(); 64];
        for (report, frame) in reports.iter_mut().zip(&params.frame_report) {
            *report = frame.report;
        }
        reports
    })
}

/// Reflex's report of its last frames, from whichever path marks them, and
/// whether it says the report holds data. `None` without either path (or
/// where the driver has no report).
fn reports() -> Option<(bool, [Report; 64])> {
    if crate::streamline::active() {
        return crate::streamline::reflex_state();
    }
    let api = API.get()?.as_ref().ok()?;
    let get_latency = api.get_latency?;
    if crate::streamline::reflex_state_gate_on() {
        // A heap buffer under try_lock (from larpcity PR #6897, adapted):
        // the 15,400-byte result stays off the meter thread's stack and a
        // busy buffer skips the sample instead of waiting. The gate off
        // path below builds it fresh on the stack, exactly as before.
        static BUFFER: LazyLock<Mutex<Box<NvLatency>>> = LazyLock::new(|| {
            // SAFETY: integer-only layout; all-zero is a valid value.
            Mutex::new(unsafe { Box::<NvLatency>::new_zeroed().assume_init() })
        });
        let mut params = BUFFER.try_lock().ok()?;
        // SAFETY: the host device and exclusive v1 output storage, valid
        // for the duration of this synchronous call.
        return query_latency(&mut params, |p| unsafe { get_latency(api.device as *mut c_void, p) }).map(|r| (true, r));
    }
    let mut params = NvLatency {
        version: version::<NvLatency>(),
        frame_report: [NvReport::default(); 64],
        reserved: [0; 32],
    };
    // SAFETY: the host device and a structure of the version it names.
    let status = unsafe { get_latency(api.device as *mut c_void, &mut params) };
    if status != 0 {
        return None;
    }
    let mut reports = [Report::default(); 64];
    for (report, frame) in reports.iter_mut().zip(&params.frame_report) {
        *report = frame.report;
    }
    Some((true, reports))
}

/// The latency line: once every 5 s, beside the mode's own (the meter's,
/// `crate::host`), the median and 95th percentile of what Reflex's report
/// says of the frames it holds, while `LARP_LATENCY_REPORT=1`:
///
/// - simulation start to the card's end of the render: the PC's part of
///   the frame, from the game's tick to the picture;
/// - simulation start to the present's start;
/// - the present's end to the card's end of the render.
///
/// The report is the driver's, filled by Streamline's `slReflexGetState`
/// or NVAPI's `NvAPI_D3D_GetLatency`. Reflex's own markers must be there:
/// with Streamline they are sent whatever the mode, the driver's alone
/// (no Streamline) only while it is on. Nothing at all with the switch
/// unset. With `LARP_REFLEX_STATE_GATE` on (the default) a second line
/// follows with the per-stage averages and maxima of `stage_stats` over
/// the same reports; the gate off leaves this line exactly as it was.
/// The median above still feeds `LAST_PC_US` in both shapes.
/// Tracks consecutive `reports()` misses so transient startup warmup gaps do
/// not latch a spurious permanent `WARN Reflex latency: no report`.
#[derive(Default)]
struct LatencyMissState {
    miss_streak: u32,
    warned_none: bool,
    warned_unavailable: bool,
}

const LATENCY_MISS_WARN_AFTER: u32 = 3;

impl LatencyMissState {
    fn on_none(&mut self) -> bool {
        self.miss_streak = self.miss_streak.saturating_add(1);
        if self.miss_streak >= LATENCY_MISS_WARN_AFTER && !self.warned_none {
            self.warned_none = true;
            true
        } else {
            false
        }
    }

    fn on_unavailable(&mut self) -> bool {
        self.miss_streak = self.miss_streak.saturating_add(1);
        if self.miss_streak >= LATENCY_MISS_WARN_AFTER && !self.warned_unavailable {
            self.warned_unavailable = true;
            true
        } else {
            false
        }
    }

    fn on_reports(&mut self) {
        self.miss_streak = 0;
        self.warned_none = false;
        self.warned_unavailable = false;
    }
}

pub(crate) fn latency_line() {
    if !report_enabled() {
        return;
    }
    static MISS_STATE: Mutex<LatencyMissState> = Mutex::new(LatencyMissState {
        miss_streak: 0,
        warned_none: false,
        warned_unavailable: false,
    });
    let Some((available, reports)) = reports() else {
        if MISS_STATE.lock().unwrap_or_else(PoisonError::into_inner).on_none() {
            tracing::warn!("Reflex latency: no report after sustained misses: neither Streamline's Reflex nor the driver's is there");
        }
        return;
    };
    if !available {
        if MISS_STATE.lock().unwrap_or_else(PoisonError::into_inner).on_unavailable() {
            tracing::warn!(
                "Reflex latency: Reflex keeps no report of its frames (its markers are not there: without Streamline \
                 the driver's mode has to be on)"
            );
        }
        return;
    }
    MISS_STATE.lock().unwrap_or_else(PoisonError::into_inner).on_reports();
    let newest = reports.iter().map(|r| r.frame_id).max().unwrap_or(0);
    let last = REPORTED.load(Relaxed);
    // The report is a window of the last 64 frames: those from the window
    // before are not counted twice. A newest far below the last is the
    // driver's count begun anew (a new swap chain), not an old report.
    let since = if newest > last { last } else if newest < last / 2 { 0 } else { last };
    let mut game = [0; 64];
    let mut to_present = [0; 64];
    let mut after_present = [0; 64];
    let (mut games, mut presents, mut afters, mut count) = (0, 0, 0, 0);
    for report in &reports {
        if report.frame_id == 0 || report.frame_id <= since {
            continue;
        }
        count += 1;
        if let Some(us) = span(report.sim_start_time, report.gpu_render_end_time) {
            game[games] = us;
            games += 1;
        }
        if let Some(us) = span(report.sim_start_time, report.present_start_time) {
            to_present[presents] = us;
            presents += 1;
        }
        if let Some(us) = span(report.present_end_time, report.gpu_render_end_time) {
            after_present[afters] = us;
            afters += 1;
        }
    }
    if newest != 0 {
        REPORTED.store(newest, Relaxed);
    }
    if games != 0 {
        let median = median_p95(game, games).0;
        LAST_PC_US.store(median, Relaxed);
        if let Ok(mut view) = PANEL_TIMING.try_lock() {
            *view = useful_window(games, median).then(|| (Instant::now(), median));
        }
    } else if let Ok(mut view) = PANEL_TIMING.try_lock() {
        *view = None;
    }
    let at = |values: [u64; 64], count: usize| {
        if count == 0 {
            "no samples".to_owned()
        } else {
            let (median, p95) = median_p95(values, count);
            format!("median {median} us, p95 {p95} us")
        }
    };
    tracing::info!(
        "Reflex latency over {count} reports: PC latency, the game's part (sim start to GPU render end) {}; sim start to \
         present start {}; present end to GPU render end {}",
        at(game, games),
        at(to_present, presents),
        at(after_present, afters),
    );
    if crate::streamline::reflex_state_gate_on()
        && let Some(stats) = stage_stats(&reports, since)
    {
        tracing::info!("Reflex latency stages: {stats}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_simulation_end_is_consumed_once_by_the_first_flip_or_tick_return() {
        // No open tick: a load-screen flip or tick return marks nothing.
        let none = AtomicU64::new(0);
        assert_eq!(take_simulation_end(&none), None);
        // A tick with a first flip: the flip closes it and a second flip or
        // tick return afterwards finds no open simulation to end again.
        let flipped = AtomicU64::new(7);
        assert_eq!(take_simulation_end(&flipped), Some(7));
        assert_eq!(take_simulation_end(&flipped), None);
        assert_eq!(flipped.load(Relaxed), 0);
        // A tick without a flip stays open until tick return closes it once.
        let returned = AtomicU64::new(9);
        assert_eq!(take_simulation_end(&returned), Some(9));
        assert_eq!(take_simulation_end(&returned), None);
    }

    #[test]
    fn pc_window_clears_stale_or_incomplete_driver_readings() {
        let now = Instant::now();
        let reading = Some((now, 49_500));
        assert!(useful_window(64, 49_500));
        assert!(!useful_window(8, 49_500));
        assert!(!useful_window(64, 0));
        assert!(!useful_window(64, 1_000_001));
        assert_eq!(panel_window(None, now), None);
        assert_eq!(panel_window(reading, now), Some(49.5));
        assert_eq!(panel_window(reading, now + std::time::Duration::from_secs(8)), None);
    }

    /// 1, 2, .., `count` in an array of 64.
    fn up_to(count: usize) -> [u64; 64] {
        let mut values = [0; 64];
        for (i, value) in values[..count].iter_mut().enumerate() {
            *value = i as u64 + 1;
        }
        values
    }

    #[test]
    fn the_middle_of_a_window() {
        assert_eq!(median_p95(up_to(1), 1), (1, 1));
        assert_eq!(median_p95(up_to(5), 5), (3, 5));
        // Even: the mean of the two middle values, rounded down.
        assert_eq!(median_p95(up_to(10), 10), (5, 10));
        assert_eq!(median_p95(up_to(20), 20), (10, 19));
    }

    #[test]
    fn a_span_needs_both_ends_and_the_frame_order() {
        assert_eq!(span(10, 20), Some(10));
        assert_eq!(span(20, 10), None);
        assert_eq!(span(0, 10), None);
        assert_eq!(span(10, 10), None);
        assert_eq!(span(10, 10_000_010), None);
    }

    #[test]
    fn stage_stats_counts_each_stage_on_its_own_valid_pairs() {
        // From larpcity PR #6897 by ExzoTikStyle, adapted to `Report`:
        // frame 7 falls back to its present pair, frame 8's submit pair
        // starts at 0 and its total has no input sample, frame 9 has no
        // valid pair at all and is not counted.
        let frame = |report: Report| report;
        let mut reports = [Report::default(); 64];
        reports[..3].copy_from_slice(&[
            frame(Report { frame_id: 7, input_sample_time: 500, sim_start_time: 1_000, sim_end_time: 2_500, render_submit_start_time: 3_000, render_submit_end_time: 4_000, present_start_time: 5_000, present_end_time: 5_250, gpu_render_start_time: 6_000, gpu_render_end_time: 9_000, ..Default::default() }),
            frame(Report { frame_id: 8, sim_start_time: 3_500, sim_end_time: 7_000, render_submit_start_time: 0, render_submit_end_time: u64::MAX, driver_start_time: 8_000, driver_end_time: 8_750, gpu_render_start_time: 9_000, gpu_render_end_time: 10_000, ..Default::default() }),
            frame(Report { frame_id: 9, input_sample_time: u64::MAX, sim_start_time: 1, sim_end_time: 1, render_submit_start_time: 4, render_submit_end_time: 3, present_start_time: 5, present_end_time: 0, gpu_render_start_time: 10, gpu_render_end_time: 9, ..Default::default() }),
        ]);
        let stats = stage_stats(&reports, 0).unwrap();
        assert_eq!(stats.frames, 2);
        assert_eq!(stats.sim.millis(), Some((2, 2.5, 3.5)));
        assert_eq!(stats.submit.millis(), Some((1, 1.0, 1.0)));
        assert_eq!(stats.driver_present.millis(), Some((2, 0.5, 0.75)));
        assert_eq!(stats.gpu.millis(), Some((2, 2.0, 3.0)));
        assert_eq!(stats.total.millis(), Some((1, 8.5, 8.5)));
        assert_eq!(stats.queue.millis(), None, "no queue pair was marked on either frame");
    }

    #[test]
    fn stage_stats_counts_a_frame_once_in_any_ring_order_past_the_watermark() {
        let gpu_frame = |id: u64| Report { frame_id: id, gpu_render_start_time: 1_000, gpu_render_end_time: 2_000, ..Default::default() };
        let mut reports: [Report; 64] = std::array::from_fn(|i| gpu_frame(64 - i as u64));
        let stats = stage_stats(&reports, 32).unwrap();
        assert_eq!(stats.frames, 32, "only frames past the watermark");
        assert_eq!(stats.gpu.millis(), Some((32, 1.0, 1.0)));
        reports[63] = gpu_frame(64);
        assert_eq!(stage_stats(&reports, 32).unwrap().frames, 32, "a repeated row counts once");
        assert!(stage_stats(&reports, 64).is_none(), "nothing past the newest frame");
    }

    #[test]
    fn stage_stats_needs_a_valid_new_sample() {
        let mut reports = [Report::default(); 64];
        assert!(stage_stats(&reports, 0).is_none());
        reports[1] = Report { frame_id: 1, gpu_render_start_time: 1, gpu_render_end_time: 21, ..Default::default() };
        let stats = stage_stats(&reports, 0).unwrap();
        assert_eq!(stats.frames, 1);
        assert_eq!(stats.gpu.millis(), Some((1, 0.02, 0.02)));
        assert_eq!(stats.total.millis(), None);
        assert_eq!(stats.to_string(), "frames=1, gpu n=1 avg=0.02 ms max=0.02 ms");
    }

    #[test]
    fn stage_stats_reports_a_queue_only_frame_and_skips_invalid_queue_pairs() {
        // Upstream fix 7232ca9a (ExzoTikStyle; found by hol0slic3r),
        // adapted: both backends (NVAPI's NvReport and Streamline's
        // ReflexReport) land in this same `Report`, so one aggregation
        // test covers both, as upstream's twin backend tests do there.
        for os_queue in [[0, 7_500], [5_000, 5_000], [7_500, 5_000]] {
            let mut reports = [Report::default(); 64];
            reports[0] = Report { frame_id: 1, os_render_queue_start_time: os_queue[0], os_render_queue_end_time: os_queue[1], ..Default::default() };
            assert!(stage_stats(&reports, 0).is_none(), "invalid queue pair {os_queue:?} alone reports nothing");
        }
        let frame = Report { frame_id: 1, os_render_queue_start_time: 5_000, os_render_queue_end_time: 7_500, ..Default::default() };
        let mut reports = [Report::default(); 64];
        reports[0] = frame;
        reports[1] = frame; // the ring holds it twice: counted once
        let stats = stage_stats(&reports, 0).unwrap();
        assert_eq!(stats.frames, 1);
        assert_eq!(stats.queue.millis(), Some((1, 2.5, 2.5)));
        assert_eq!(stats.to_string(), "frames=1, queue n=1 avg=2.50 ms max=2.50 ms");
        assert!(stage_stats(&reports, 1).is_none(), "past the watermark nothing is new");
    }

    #[test]
    fn stage_stats_counts_the_queue_stage_per_valid_pair_in_mixed_reports() {
        let frame = |frame_id: u64, os_queue: [u64; 2]| Report { frame_id, os_render_queue_start_time: os_queue[0], os_render_queue_end_time: os_queue[1], gpu_render_start_time: 8_000, gpu_render_end_time: 9_000, ..Default::default() };
        let mut reports = [Report::default(); 64];
        reports[..3].copy_from_slice(&[frame(1, [5_000, 7_500]), frame(2, [6_000, 7_500]), frame(3, [0, 7_500])]);
        let stats = stage_stats(&reports, 0).unwrap();
        assert_eq!(stats.frames, 3);
        assert_eq!(stats.queue.millis(), Some((2, 2.0, 2.5)), "frame 3's zero-start queue pair is skipped");
        assert_eq!(stats.gpu.millis(), Some((3, 1.0, 1.0)));
        assert_eq!(stats.to_string(), "frames=3, queue n=2 avg=2.00 ms max=2.50 ms, gpu n=3 avg=1.00 ms max=1.00 ms");
    }

    #[test]
    fn nvapi_query_clears_stale_rows_and_ignores_failed_queries() {
        // From larpcity PR #6897, adapted to this tree's `NvLatency`.
        let mut params = NvLatency { version: version::<NvLatency>(), frame_report: [NvReport::default(); 64], reserved: [0; 32] };
        let refused = query_latency(&mut params, |p| {
            assert_eq!(p.version, 0x0001_3c28);
            p.frame_report[63].report.frame_id = 90;
            p.frame_report[63].report.gpu_render_start_time = 1_000;
            p.frame_report[63].report.gpu_render_end_time = 1_500;
            p.reserved.fill(255);
            -1
        });
        assert!(refused.is_none());
        let reports = query_latency(&mut params, |p| {
            assert_eq!(p.version, 0x0001_3c28);
            assert_eq!(p.frame_report[63].report.frame_id, 0, "stale rows cleared");
            assert_eq!(p.reserved, [0; 32]);
            p.frame_report[0].report.frame_id = 91;
            p.frame_report[0].report.gpu_render_start_time = 3_000;
            p.frame_report[0].report.gpu_render_end_time = 4_250;
            0
        }).unwrap();
        assert_eq!(reports[0].frame_id, 91);
        let stats = stage_stats(&reports, 0).unwrap();
        assert_eq!(stats.gpu.millis(), Some((1, 1.25, 1.25)));
    }

    #[test]
    fn reset_defer_switch_is_default_on_and_0_off_restores() {
        for on in [None, Some(""), Some("1"), Some("on"), Some(" ON "), Some("yes"), Some("anything")] {
            assert!(parse_sleep_enabled(on), "{on:?}");
        }
        for off in [Some("0"), Some("off"), Some("OFF"), Some(" false "), Some("no")] {
            assert!(!parse_sleep_enabled(off), "{off:?}");
        }
    }

    #[test]
    fn submit_final_switch_is_default_off_and_only_opt_in_words_turn_it_on() {
        for off in [None, Some(""), Some("0"), Some("off"), Some("anything")] {
            assert!(!parse_default_off(off), "{off:?}");
        }
        for on in [Some("1"), Some("on"), Some(" ON "), Some("true"), Some("yes")] {
            assert!(parse_default_off(on), "{on:?}");
        }
    }

    #[test]
    fn a_mode_change_blocks_only_the_frames_it_invalidated() {
        assert!(marker_allowed(7, 0));
        assert!(marker_allowed(7, 6));
        assert!(!marker_allowed(6, 6));
        assert!(!marker_allowed(1, 6));
        assert!(can_reset(0));
        assert!(!can_reset(1));
        assert!(!can_reset(3));
    }

    #[test]
    fn submit_end_is_due_once_on_a_good_signal_with_a_live_frame() {
        assert!(submit_end_due(true, false, true));
        assert!(!submit_end_due(false, false, true), "a failed signal ends nothing");
        assert!(!submit_end_due(true, true, true), "once only");
        assert!(!submit_end_due(true, false, false), "a taken frame ends nothing");
    }

    #[test]
    fn submit_end_precedes_the_wait_registration_only_on_success() {
        // A failed signal: nothing is emitted and the wait's registration
        // never runs (the old code had already marked SubmitEnd by then).
        let mut frame = Presentation::empty();
        let failed = before_fence(Err("signal"), Some(&mut frame), |()| panic!("wait after a failed signal"));
        assert_eq!(failed, Err("signal"));
        assert!(!frame.submitted, "a failed signal submitted nothing: the fallback copy may still end it");
        // A good signal: the frame is submitted and the wait registers
        // with the signal's value.
        let mut frame = Presentation::empty();
        let ok = before_fence(Ok::<_, &'static str>(19), Some(&mut frame), |value| {
            assert_eq!(value, 19);
            Ok(())
        });
        assert_eq!(ok, Ok(()));
        assert!(frame.submitted, "the good signal submitted the frame");
        // No frame (a paced or catch-up picture): the signal alone decides.
        assert_eq!(before_fence(Ok::<_, ()>(()), None, |()| Ok(())), Ok(()));
        assert_eq!(before_fence(Err::<(), _>(()), None, |()| panic!("wait after a failed signal")), Err(()));
    }

    /// Source/flow checks for the wiring the pure tests cannot reach: the
    /// real D3D12 and Reflex calls need a device and a driver.
    #[test]
    fn the_present_paths_carry_the_frame_to_the_final_signal() {
        let host = include_str!("host.rs");
        let dlssfg = include_str!("dlssfg.rs");
        let queue = include_str!("queue.rs");

        // The queue takes the old bracketing only off the new path.
        let branch = queue.find("submit_final()").expect("queue branches on submit_final");
        let old = queue.find("present_begin()").expect("old present_begin kept");
        assert!(branch < old, "the old bracketing stands behind the switch");

        // The host reserves the frame at its present, hands it to frame
        // generation, and the present's own copy ends it after sending.
        let reserved = host.find("reflex::presentation()").expect("host reserves the frame");
        let handed = host.find("dlssfg::present(self, &p.swap_chain").expect("host hands over");
        assert!(reserved < handed, "reserved before frame generation");
        assert!(host.contains("execute_own(copy, &mut reflex)"), "the ahead copy carries it");
        assert!(host.contains("reflex.submitted()"), "the present copy ends submission");
        let own = &host[host.find("pub(crate) fn run_own").unwrap()..];
        let own = &own[..own.find("pub(crate) fn run_fg").unwrap()];
        assert!(own.find("Signal(fence, value)").unwrap() < own.find("before_fence").unwrap(), "SubmitEnd after the signal in run_own");
        assert!(host.contains("reflex::present(Some(&mut reflex)"), "PresentStart/End bracket the host Present");

        // Frame generation: the first generated (or the kept fallback)
        // picture's list carries the frame; paced pictures carry none.
        assert!(dlssfg.contains("Shown::Generated(0), Some(reflex)"), "first generated carries it");
        assert!(dlssfg.contains("Shown::Kept, Some(reflex)"), "the fallback carries it");
        assert!(dlssfg.contains("p.show(host, shown, None)"), "paced pictures carry none");
        // Streamline tagging pins the same frame the markers carry.
        assert!(dlssfg.contains("reflex.pin()"), "Streamline tags pin the frame");
    }

    #[test]
    fn latency_miss_state_ignores_warmup_and_resets_when_reports_flow() {
        let mut state = super::LatencyMissState::default();
        assert!(!state.on_none(), "first warmup miss must not warn");
        assert!(!state.on_none(), "second warmup miss must not warn");
        assert!(state.on_none(), "third consecutive miss warns once");
        assert!(!state.on_none(), "repeat miss does not spam");
        // Reports flowing resets both streak and latch.
        state.on_reports();
        assert!(!state.on_unavailable());
        assert!(!state.on_unavailable());
        assert!(state.on_unavailable());
        assert!(!state.on_unavailable());
    }
}

#[cfg(test)]
mod sleep_tests {
    use super::{
        Sleep, parse_depth_k, parse_sleep_depth, parse_sleep_enabled, parse_target_us, sleeps,
    };

    #[test]
    fn the_pre_tick_sleep_is_on_unless_asked_off() {
        assert!(parse_sleep_enabled(None));
        assert!(parse_sleep_enabled(Some("")));
        assert!(parse_sleep_enabled(Some("1")));
        assert!(parse_sleep_enabled(Some("true")));
        assert!(!parse_sleep_enabled(Some("0")));
        assert!(!parse_sleep_enabled(Some("off")));
        assert!(!parse_sleep_enabled(Some("FALSE")));
        assert!(!parse_sleep_enabled(Some(" no ")));
    }

    #[test]
    fn depth_is_its_own_value_one_to_four_frames_ahead() {
        assert!(parse_sleep_depth(Some("depth")));
        assert!(parse_sleep_depth(Some(" DEPTH ")));
        assert!(!parse_sleep_depth(None));
        assert!(!parse_sleep_depth(Some("")));
        assert!(!parse_sleep_depth(Some("1")));
        assert!(!parse_sleep_depth(Some("0")));
        assert_eq!(parse_depth_k(None), 1);
        assert_eq!(parse_depth_k(Some("2")), 2);
        assert_eq!(parse_depth_k(Some(" 4 ")), 4);
        // 0 is every tick, as without the switch; past 4 is past a frame
        // or two of queue.
        assert_eq!(parse_depth_k(Some("0")), 0);
        assert_eq!(parse_depth_k(Some("5")), 1);
        assert_eq!(parse_depth_k(Some("two")), 1);
        assert_eq!(parse_target_us(None), 0);
        assert_eq!(parse_target_us(Some("60")), 60_000);
        assert_eq!(parse_target_us(Some("ms")), 0);
    }

    #[test]
    fn the_depth_gate_sleeps_only_once_the_pipeline_holds_k_frames() {
        let depth = |k, target_us| Sleep::Depth { k, target_us };
        // Unset, as today: every tick, whatever the queue.
        assert!(sleeps(Sleep::Always, 0, 0));
        assert!(sleeps(Sleep::Always, 9, 90_000));
        assert!(!sleeps(Sleep::Off, 0, 0));
        assert!(!sleeps(Sleep::Off, 9, 90_000));
        // K=0 is every tick again, as without the switch.
        assert!(sleeps(depth(0, 0), 0, 0));
        // K=1: an empty pipeline has nothing for the sleep to overlap.
        assert!(!sleeps(depth(1, 0), 0, 0));
        assert!(sleeps(depth(1, 0), 1, 0));
        assert!(sleeps(depth(1, 0), 3, 0));
        // K=2: one frame ahead is still let through.
        assert!(!sleeps(depth(2, 0), 1, 0));
        assert!(sleeps(depth(2, 0), 2, 0));
        // The target arm: the sleep is back above the latency asked for, and
        // a report that gave none (0) never triggers it.
        assert!(sleeps(depth(1, 60_000), 0, 60_001));
        assert!(!sleeps(depth(1, 60_000), 0, 60_000));
        assert!(!sleeps(depth(1, 60_000), 0, 0));
    }

    #[test]
    fn only_a_sleep_that_hangs_again_and_again_is_given_up() {
        use super::{LONG_SLEEP, LONG_SLEEPS, SleepGuard};
        use std::time::Duration;
        let mut guard = SleepGuard::default();
        // Pacing, also that of generated frames and at a low frame rate, for an hour and more.
        for i in 0..500_000u64 {
            assert!(!guard.slept(Duration::from_micros(i % 250_001)));
        }
        assert_eq!(guard, SleepGuard::default());
        // Single long ones, and rows one short of it.
        for _ in 0..100 {
            for _ in 1..LONG_SLEEPS {
                assert!(!guard.slept(Duration::from_secs(2)));
            }
            assert!(!guard.slept(LONG_SLEEP), "the limit itself is not over it");
            assert!(!guard.given_up);
        }
        // A row of them: given up, and said once.
        let said: Vec<bool> = (0..LONG_SLEEPS + 2).map(|_| guard.slept(Duration::from_millis(251))).collect();
        assert_eq!(said.iter().position(|&s| s), Some(LONG_SLEEPS as usize - 1));
        assert_eq!(said.iter().filter(|&&s| s).count(), 1);
        assert!(guard.given_up);
        // A short one after it changes nothing.
        assert!(!guard.slept(Duration::ZERO) && guard.given_up);
        // The switch is on by default and 0/off restores the old unguarded path.
        assert!(crate::portswitch::on(None));
        assert!(!crate::portswitch::on(Some("0")));
        assert!(!crate::portswitch::on(Some("off")));
    }

    #[test]
    fn sleeps_asked_for_anew_are_a_new_chance() {
        use super::{LONG_SLEEPS, SleepGuard};
        use std::time::Duration;
        let mut guard = SleepGuard::default();
        assert!(guard.may_sleep(true, true) && !guard.may_sleep(false, true));
        let hang = |guard: &mut SleepGuard, generating| {
            for _ in 0..LONG_SLEEPS {
                assert!(guard.may_sleep(true, generating));
                guard.slept(Duration::from_secs(1));
            }
            assert!(!guard.may_sleep(true, generating) && !guard.may_sleep(true, generating), "for as long as they are asked for");
        };
        // Frame generation on: off, nobody asks for them.
        hang(&mut guard, true);
        assert!(!guard.may_sleep(false, false));
        assert!(guard.may_sleep(true, true));
        // In a mode where sleeps are always asked for, turning frame generation off is a new chance.
        hang(&mut guard, true);
        assert!(guard.may_sleep(true, false));
        hang(&mut guard, false);
        assert!(guard.may_sleep(true, true));
    }
}

#[cfg(test)]
mod cpu_sleep_tests {
    use super::*;

    const FREE: Load = Load { gpu_wait_us: 0, present_us: 400, paced_us: 0 };

    fn reports(newest: u64, active: u32) -> [Report; 64] {
        std::array::from_fn(|i| {
            let frame = newest + 1 + i as u64 - 64;
            let gpu_end = 1_000_000 + frame * 25_000;
            Report {
                frame_id: frame,
                gpu_render_start_time: gpu_end - 24_500,
                gpu_render_end_time: gpu_end,
                gpu_active_render_time_us: active,
                gpu_frame_time_us: 25_000,
                ..Default::default()
            }
        })
    }

    fn until(state: &mut CpuBound, load: Load, busy: u64, most: u32) -> Option<(u32, Change)> {
        (1..=most).find_map(|n| state.frame(load, Some(busy), false).map(|to| (n, to)))
    }

    fn begun() -> CpuBound {
        let mut s = CpuBound::new();
        assert_eq!(until(&mut s, FREE, 50, 40), Some((CALM_FRAMES, Change::Begins)));
        s
    }

    #[test]
    fn cpu_sleep_policy_preserves_generation_and_limit() {
        for (value, policy) in [
            ("", CpuSleep::Auto),
            (" AUTO ", CpuSleep::Auto),
            ("0", CpuSleep::Auto),
            ("Always", CpuSleep::Always),
            ("never", CpuSleep::Never),
        ] {
            assert_eq!(parse_cpu_sleep(value), policy, "{value}");
        }
        for policy in [CpuSleep::Auto, CpuSleep::Always, CpuSleep::Never] {
            assert!(should_sleep(policy, true, true) && should_sleep(policy, false, true));
        }
        assert!(should_sleep(CpuSleep::Auto, false, false) && !should_sleep(CpuSleep::Auto, true, false));
        assert!(should_sleep(CpuSleep::Always, true, false) && !should_sleep(CpuSleep::Never, false, false));
    }

    #[test]
    fn only_nvapi_in_the_automatic_policy_follows_the_cpu_limit() {
        assert!(follows_cpu_bound(true, false, CpuSleep::Auto));
        for policy in [CpuSleep::Auto, CpuSleep::Always, CpuSleep::Never] {
            assert!(!follows_cpu_bound(true, true, policy));
            assert!(!follows_cpu_bound(false, false, policy));
        }
        assert!(!follows_cpu_bound(true, false, CpuSleep::Always));
        assert!(!follows_cpu_bound(true, false, CpuSleep::Never));
    }

    #[test]
    fn busy_share_is_active_time_whatever_the_span_of_a_split_frame() {
        assert_eq!(gpu_busy(&reports(200, 8_750), 0, 203), Ok(Reading { busy: 35, newest: 200, behind: 3 }));
        assert_eq!(gpu_busy(&reports(200, 24_250), 0, 200), Ok(Reading { busy: 97, newest: 200, behind: 0 }));
        assert_eq!(gpu_busy(&reports(200, 40_000), 0, 200).map(|r| r.busy), Ok(100));
        let mut mixed = reports(200, 25_000);
        for (r, frame) in mixed[64 - WINDOW..].iter_mut().zip([10_000, 10_000, 10_000, 70_000]) {
            (r.gpu_active_render_time_us, r.gpu_frame_time_us) = (5_000, frame);
        }
        assert_eq!(gpu_busy(&mixed, 0, 200).map(|r| r.busy), Ok(20));
    }

    #[test]
    fn reports_that_say_nothing_sure_give_no_busy_share() {
        let good = reports(200, 5_000);
        assert_eq!(gpu_busy(&[Report::default(); 64], 0, 200), Err(Unread::Few));
        assert!(gpu_busy(&good, 0, 200 + STALE).is_ok());
        assert_eq!(gpu_busy(&good, 0, 201 + STALE), Err(Unread::Stale(STALE + 1)));
        assert_eq!(gpu_busy(&good, 197, 201), Err(Unread::Few));
        assert!(gpu_busy(&good, 196, 201).is_ok());
        let spoils: [fn(&mut Report); 5] = [
            |r| r.gpu_render_start_time = 0,
            |r| r.gpu_active_render_time_us = 0,
            |r| r.gpu_frame_time_us = 0,
            |r| r.gpu_render_end_time = r.gpu_render_start_time,
            |r| (r.gpu_active_render_time_us, r.gpu_render_start_time, r.gpu_render_end_time) = (0, 0, 0),
        ];
        for spoil in spoils {
            for at in 64 - WINDOW..64 {
                let mut bad = good;
                spoil(&mut bad[at]);
                assert_eq!(gpu_busy(&bad, 0, 200), Err(Unread::Untimed));
            }
        }
    }

    #[test]
    fn reports_out_of_order_twice_or_of_the_future_give_no_busy_share() {
        let good = reports(200, 5_000);
        let window = |frames: [u64; WINDOW], presented| {
            let mut reports = good;
            for (r, frame) in reports[64 - WINDOW..].iter_mut().zip(frames) {
                r.frame_id = frame;
            }
            gpu_busy(&reports, 0, presented)
        };
        assert!(window([195, 197, 198, 200], 201).is_ok());
        for frames in [[200, 199, 198, 197], [197, 199, 198, 200], [197, 198, 198, 200], [200; 4], [201, 198, 199, 200]] {
            assert_eq!(window(frames, 201), Err(Unread::Disordered), "{frames:?}");
        }
        assert_eq!(window([197, 198, 199, 200], 199), Err(Unread::Disordered));
        assert_eq!(window([197, 198, 199, u64::MAX], 200), Err(Unread::Disordered));
        assert_eq!(gpu_busy(&good, 0, 100), Err(Unread::Disordered));
    }

    #[test]
    fn reports_are_read_at_every_fourth_frame_and_at_once_after_a_reset() {
        let mut w = Watch::new();
        let due: Vec<bool> = (0..9).map(|_| w.due()).collect();
        assert_eq!(due, [true, false, false, false, true, false, false, false, true]);
        w.reading = Ok(Reading { busy: 10, newest: 70, behind: 1 });
        w.reset(3, 77);
        assert!(w.due());
        assert_eq!((w.generation, w.reading, w.since), (3, Err(Unread::Not), 77));
    }

    #[test]
    fn a_verdict_belongs_to_the_generation_it_was_made_in() {
        assert!(!cpu_bound_in(0, 0));
        assert!(cpu_bound_in(1, 1) && !cpu_bound_in(0, 1));
        assert!(!cpu_bound_in(1, 2));
    }

    #[test]
    fn an_unknown_card_keeps_or_returns_the_sleep() {
        let mut s = CpuBound::new();
        assert!((0..2000).all(|_| s.frame(FREE, None, false).is_none()));
        assert_eq!(s.kept[Keeps::Unread as usize], 2000);
        assert_eq!(begun().frame(FREE, None, false), Some(Change::Ends(Keeps::Unread)));
    }

    #[test]
    fn cpu_bound_frames_drop_the_sleep_and_a_busy_card_returns_it() {
        let mut s = begun();
        assert_eq!(until(&mut s, FREE, 92, 1000), None);
        assert_eq!(until(&mut s, FREE, 96, 1000), Some((1, Change::Ends(Keeps::GpuBusy))));
        assert_eq!(until(&mut s, FREE, 92, 1000), None);
        assert_eq!(until(&mut CpuBound::new(), FREE, 97, 2000), None);
    }

    #[test]
    fn one_waiting_frame_returns_the_sleep_at_once_and_restarts_the_count() {
        for (waited, why) in [
            (Load { gpu_wait_us: 2_000, ..FREE }, Keeps::GpuWait),
            (Load { paced_us: 2_000, ..FREE }, Keeps::Cap),
        ] {
            let mut s = begun();
            assert_eq!(s.frame(waited, Some(50), false), Some(Change::Ends(why)));
            for _ in 0..200 {
                assert_eq!(until(&mut s, FREE, 50, CALM_FRAMES - 1), None);
                assert_eq!(s.frame(waited, Some(50), false), None);
            }
        }
    }

    #[test]
    fn the_frame_cap_ends_a_stretch_without_a_longer_wait_for_the_next() {
        let capped = Load { paced_us: 2_270, ..FREE };
        let mut s = CpuBound::new();
        for _ in 0..20 {
            assert_eq!(until(&mut s, FREE, 25, 40), Some((CALM_FRAMES, Change::Begins)));
            assert_eq!(s.frame(capped, Some(25), false), Some(Change::Ends(Keeps::Cap)));
            assert_eq!(s.need, CALM_FRAMES);
        }
        let mut s = begun();
        assert_eq!(s.frame(capped, Some(97), false), Some(Change::Ends(Keeps::GpuBusy)));
        assert_eq!(s.need, 2 * CALM_FRAMES);
        let mut s = begun();
        assert!(s.frame(Load { gpu_wait_us: 2_000, ..FREE }, Some(25), false).is_some());
        assert_eq!(s.need, 2 * CALM_FRAMES);
    }

    #[test]
    fn presents_held_by_the_screen_keep_the_sleep() {
        let blocked = Load { present_us: 6_000, ..FREE };
        assert_eq!(until(&mut CpuBound::new(), blocked, 50, 1000), None);
        assert_eq!(until(&mut begun(), blocked, 50, 10).map(|r| r.1), Some(Change::Ends(Keeps::Present)));
    }

    #[test]
    fn generation_or_a_limit_returns_the_sleep_without_a_penalty() {
        let mut s = CpuBound::new();
        assert!((0..1000).all(|_| s.frame(FREE, Some(40), true).is_none()));
        assert_eq!(until(&mut s, FREE, 40, 40), Some((CALM_FRAMES, Change::Begins)));
        assert_eq!(s.frame(FREE, Some(40), true), Some(Change::Ends(Keeps::Pacing)));
        assert_eq!(s.need, CALM_FRAMES);
    }

    #[test]
    fn a_scene_at_the_edge_of_both_limits_switches_ever_less() {
        let mut s = CpuBound::new();
        let mut switches = 0;
        for _ in 0..10_000 {
            let busy = if s.without.is_some() { 97 } else { 70 };
            switches += u32::from(s.frame(FREE, Some(busy), false).is_some());
        }
        assert_eq!(s.need, CALM_MOST);
        assert!(switches < 60, "{switches}");
        assert!(until(&mut s, FREE, 50, 2 * CALM_MOST).is_some() || s.without.is_some());
        until(&mut s, FREE, 50, SHORT_STRETCH + 1);
        assert_eq!(s.need, CALM_FRAMES);
    }
}
