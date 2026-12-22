// GIMZZY - modified build, 2026-12-05
//! NVIDIA DLSS or AMD FSR in place of the title's FidelityFX upscaler
//! (on by default; `LARP_UPSCALER=off` leaves the title as it is).
//!
//! The title calls FidelityFX through four imports of
//! `amd_fidelityfx_loader_xbox.dll`; `apps/larp` puts [`create_context`],
//! [`destroy_context`], [`query`] and [`dispatch`] in their slots, so the
//! console's FidelityFX code never runs. The descriptions are FidelityFX's
//! public API (`ffx_api.h`, `ffx_upscale.h`): a context is an object of
//! ours, made for DLSS or for FSR ([`crate::fsr`]) as the upscaler taken
//! when the title makes it. On a DLSS context the jitter queries are
//! answered as FSR answers them, and a dispatch is a DLSS evaluation
//! recorded into the title's host list where the dispatch stands; on an
//! FSR context both are AMD's runtime's. The title picks the FidelityFX path
//! only on a Series S; `apps/larp` detours its pick, after [`prepare`]
//! or [`crate::fsr::prepare`] said one of the two is ready.
//!
//! Which upscaler answers (the title's own, DLSS or FSR), and at what part
//! of the output size the title renders for DLSS or FSR, is asked for at any
//! time ([`ask_upscaler`], [`ask_scale`]: the layer's settings) and taken up
//! where the title takes up its own
//! settings: at its start and at its frame reset, which makes the
//! render-size targets, the upscaler and its context again from sizes it
//! asks for anew: every reset
//! destroys the title's FidelityFX context and makes it again (its callback
//! 18, "FidelityFX upscaler (FSR)"), so a change between DLSS and FSR is
//! a context of the other kind. The reset's
//! callback that sets those sizes is detoured ([`resetting`]) and what is
//! asked is taken there, so every size the reset reads is the new one and
//! none read before it is; outside a reset the title is answered as it was
//! at the last. A change asks the title for the reset by the request its
//! own settings raise, on the title's render thread as it begins a frame
//! ([`render_frame_begins`]). The thread matters: the render thread tests
//! the request twice at a frame's end, before and after it lets the update
//! thread go on. A reset found at the first test runs while the update
//! thread waits; one found only at the second runs while the update thread
//! builds the next frame, which is then recorded with pointers the reset
//! freed (the cascade shadows' shader instance, for one). Raised on the
//! render thread at its frame's begin, the request is there at the first test.
//!
//! NGX is called by function pointer from the driver's core library
//! (`_nvngx.dll`), not linked: nothing of NVIDIA's is part of this program.
//! Its parameter maps are a C++ interface, called through its table of
//! virtual functions, whose layout is checked at start ([`Layout`]).

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::ID3D12Resource;
use windows::core::Interface;

use crate::object::This;

#[path = "dlss/mask_combine.rs"]
mod mask_combine;

/// The title's upscaler is answered by DLSS or FSR where the host has one
/// (checked when the title loads; with neither, the title keeps its own).
/// `LARP_UPSCALER=off` leaves the title's own, unhooked.
pub fn wanted() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_UPSCALER").map_or(true, |v| !v.trim().eq_ignore_ascii_case("off")))
}

/// The upscalers: the title's own (TAA2), DLSS, FSR, and DLSS Ray
/// Reconstruction (never the default: only when asked for, `dlss-rr`).
pub const OWN: u32 = 0;
pub const DLSS: u32 = 1;
pub const FSR: u32 = 2;
pub const DLSS_RR: u32 = 3;
/// Asked for: the default ([`ask_upscaler`]).
const DEFAULT: u32 = u32::MAX;

/// What is asked for: the upscaler, and the render size as a part of the
/// output size (an `f32`'s bits).
static ASKED_UPSCALER: AtomicU32 = AtomicU32::new(DEFAULT);
static ASKED_SCALE: AtomicU32 = AtomicU32::new(0x3F00_0000);

/// What the title is answered with: the scale's bits, the upscaler above
/// them ([`UPSCALER_SHIFT`]); nothing until the title first asks.
static TAKEN: AtomicU64 = AtomicU64::new(NOT_TAKEN);
const NOT_TAKEN: u64 = u64::MAX;
const UPSCALER_SHIFT: u32 = 32;

/// Why DLSS, FSR and DLSS Ray Reconstruction, by their number less one,
/// cannot answer in this run.
static MISSING: [OnceLock<String>; 3] = [const { OnceLock::new() }; 3];

/// The title's request for its frame reset (`g_frame_reset_request`, a
/// byte), as an address; 0 where the reset is not hooked, and what is asked
/// later than the start is then for the next start.
static RESET_REQUEST: AtomicUsize = AtomicUsize::new(0);

/// The title's render thread tells its frames' begins
/// ([`render_frame_begins`]); without them the request is not raised.
static RENDER_THREAD: AtomicBool = AtomicBool::new(false);

/// Why neither DLSS nor FSR answers in this run, where neither can.
static NOT_USED: OnceLock<String> = OnceLock::new();

/// Both sides of the title's render size are multiples of this: it makes
/// targets of a half, a quarter and a sixteenth of the size rounding down
/// and counts the 16-pixel tiles they hold rounding up.
const GRID: i32 = 16;

/// The most tiles of [`GRID`] pixels a side of the render size has. The
/// title's tiled lighting lists a tile as `y << 8 | x` with nothing of `x`
/// masked: tile 256 of a row is listed as tile 0 of another, so past pixel
/// 4096 no tile is lit.
const MAX_TILES: i32 = 256;

/// Whether `upscaler` can answer in this run.
fn ready(upscaler: u32) -> bool {
    match upscaler {
        DLSS => NGX.get().is_some(),
        FSR => crate::fsr::ready(),
        DLSS_RR => NGX.get().is_some_and(|ngx| ngx.rr),
        _ => true,
    }
}

fn name(upscaler: u32) -> &'static str {
    match upscaler {
        DLSS => "DLSS",
        FSR => "FSR",
        DLSS_RR => "DLSS Ray Reconstruction",
        _ => "the title's own",
    }
}

/// The upscaler of what is asked or taken.
fn upscaler_of(taken: u64) -> u32 {
    (taken >> UPSCALER_SHIFT) as u32
}

/// The upscaler asked for, as it can answer: the default is DLSS where it
/// is ready, else FSR where it is, else the title's own; one asked that is
/// not ready is the default's choice ([`status`] says why), so DLSS asked on
/// an AMD or Intel card, a GeForce GTX card (no DLSS) or a saved setting is FSR.
fn asked_upscaler() -> u32 {
    pick(ASKED_UPSCALER.load(Relaxed), ready)
}

/// The upscaler asked for this run (ported from LMB v0.8.1 for the raw-reflection title checks).
pub fn effective_upscaler() -> u32 {
    asked_upscaler()
}

fn pick(asked: u32, ready: impl Fn(u32) -> bool) -> u32 {
    match asked {
        u if u != DEFAULT && ready(u) => u,
        _ => [DLSS, FSR].into_iter().find(|&u| ready(u)).unwrap_or(OWN),
    }
}

fn asked_for() -> u64 {
    u64::from(asked_scale().to_bits()) | u64::from(asked_upscaler()) << UPSCALER_SHIFT
}

/// The scale asked for, as the console can take it: the title asserts
/// on a Series S rendering at the output's size (Native /
/// DLAA), so there a native scale is answered as Quality (0.667).
fn asked_scale() -> f32 {
    let scale = f32::from_bits(ASKED_SCALE.load(Relaxed));
    if scale >= NATIVE && crate::console::current() == crate::console::Console::SeriesS {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!("upscaler: Native / DLAA is not supported on Series S; Quality (0.667) is used instead");
        }
        return 2.0 / 3.0;
    }
    scale
}

/// A render-to-output ratio at or above this is native (DLAA), as
/// [`perf_quality`] tells it.
const NATIVE: f32 = 0.98;

/// Asks for an upscaler: [`OWN`], [`DLSS`], [`FSR`] or [`DLSS_RR`]; `None` (or any other
/// number) for the default. From any thread, taken at the title's frame
/// reset (module comment).
pub fn ask_upscaler(which: Option<u32>) {
    let which = which.filter(|w| matches!(*w, OWN | DLSS | FSR | DLSS_RR)).unwrap_or(DEFAULT);
    if crate::rrraw::state::boot_mode() && which != DLSS_RR {
        tracing::warn!("changing the upscaler while Beer RR raw is armed requires a restart");
        return;
    }
    ASKED_UPSCALER.store(which, Relaxed);
}

/// `upscaler` ([`DLSS`] or [`FSR`]) cannot answer in this run: why, for
/// [`status`].
pub fn missing(upscaler: u32, why: &str) {
    if let Some(slot) = upscaler.checked_sub(1).and_then(|i| MISSING.get(i as usize)) {
        let _ = slot.set(why.to_owned());
    }
}

/// Asks for a render size of `scale` of the output size (to the title's
/// grid: [`render_size`]); from any thread, taken at the title's frame
/// reset.
pub fn ask_scale(scale: f64) {
    ASKED_SCALE.store((scale as f32).to_bits(), Relaxed);
}

/// The title's frame reset is hooked ([`resetting`] is called from it) and
/// its request is the byte at `request`.
pub fn reset_hooked(request: usize) {
    RESET_REQUEST.store(request, Relaxed);
}

/// The begin of the render thread's frames is hooked
/// ([`render_frame_begins`] is called from it).
pub fn render_thread_hooked() {
    RENDER_THREAD.store(true, Relaxed);
}

/// Neither DLSS nor FSR can answer in this run: why, for [`status`].
pub fn not_used(why: &str) {
    let _ = NOT_USED.set(why.to_owned());
}

/// What is asked for is taken while the title runs.
pub fn live() -> bool {
    NOT_USED.get().is_none() && RESET_REQUEST.load(Relaxed) != 0 && RENDER_THREAD.load(Relaxed)
}

/// For the settings menu: how the upscaler stands against what was asked
/// for: which answers (and FSR's version), why one asked is not there, or
/// when what is asked is taken; empty with nothing to say.
fn unavailable(asked: u32, why: &str, missing: &[OnceLock<String>]) -> String {
    let detail = asked.checked_sub(1).and_then(|i| missing.get(i as usize)).and_then(OnceLock::get);
    match detail {
        Some(error) => format!("Not there: {why}. {}: {error}.", name(asked)),
        None => format!("Not there: {why}."),
    }
}

pub fn status() -> String {
    if let Some(why) = NOT_USED.get() {
        return unavailable(ASKED_UPSCALER.load(Relaxed), why, &MISSING);
    }
    let mut said = Vec::new();
    let asked = ASKED_UPSCALER.load(Relaxed);
    if matches!(asked, DLSS | FSR | DLSS_RR) && !ready(asked) {
        // Ray reconstruction without DLSS: DLSS's reason.
        let why = MISSING[asked as usize - 1].get().or(MISSING[0].get()).map_or("not readied", String::as_str);
        said.push(format!("{} not there: {why}.", name(asked)));
    }
    match TAKEN.load(Relaxed) {
        taken if taken != NOT_TAKEN && taken != asked_for() => {
            said.push(if live() { "Waits for the title's frame reset." } else { "Taken at the next start." }.to_owned());
        }
        taken => match upscaler_of(if taken == NOT_TAKEN { asked_for() } else { taken }) {
            DLSS => said.push("DLSS answers.".to_owned()),
            DLSS_RR => said.push(match RR_FELL_BACK.lock().unwrap_or_else(|e| e.into_inner()).as_deref() {
                Some(why) => format!("DLSS Super Resolution in place of Ray Reconstruction: {why}."),
                None => "DLSS Ray Reconstruction answers.".to_owned(),
            }),
            FSR => said.push(crate::fsr::version().map_or("FSR answers.".to_owned(), |v| format!("FSR {v} answers."))),
            _ => {}
        },
    }
    said.join(" ")
}

/// What the title is answered with: at its first question what is asked,
/// from then on what its last frame reset took ([`resetting`]).
fn taken() -> u64 {
    let asked = asked_for();
    match TAKEN.compare_exchange(NOT_TAKEN, asked, Relaxed, Relaxed) {
        Ok(_) => asked,
        Err(taken) => taken,
    }
}

/// The title's render thread begins a frame: while what is asked is not
/// what the title was answered with, its request for the frame reset is
/// raised, here and on this thread so that the frame's end finds it at its
/// first test (module comment), and at every frame until the reset has
/// taken it.
pub fn render_frame_begins(token: u64) {
    if token == 0 {
        crate::rrraw::guides::surfaces::render_frame_begins();
    }
    let request = RESET_REQUEST.load(Relaxed);
    let taken = TAKEN.load(Relaxed);
    if request != 0 && taken != NOT_TAKEN && taken != asked_for() {
        // SAFETY: the title's global in its mapped image, a byte its own
        // code sets to 1 (`frame_reset_request`) and reads on its update
        // and render threads.
        unsafe { (request as *mut u8).write_volatile(1) };
    }
}

/// The upscaler that answers as the title was last told, or as asked
/// before it was told anything (for the settings menu): [`OWN`], [`DLSS`]
/// or [`FSR`].
pub(crate) fn upscaler() -> u32 {
    let told = match TAKEN.load(Relaxed) {
        NOT_TAKEN => asked_for(),
        taken => taken,
    };
    shown_as(wanted() && NOT_USED.get().is_none(), upscaler_of(told))
}

/// The upscaler shown for `told`: the title's own where the layer's is not
/// used in this run (off by the variable, or not hooked), as [`answers`] has it.
/// Mothercore d9da3bc.
fn shown_as(used: bool, told: u32) -> u32 {
    if used { told } else { OWN }
}

/// DLSS or FSR answers as the title was last told, or as asked before it
/// was told anything (for the settings menu).
pub(crate) fn on() -> bool {
    upscaler() != OWN
}

/// Whether an external PC upscaler (DLSS, FSR or DLSS ray reconstruction) is
/// enabled and ready to answer instead of the title's own temporal upscaler:
/// the title's temporal anti-aliasing pass is redundant then, and the settings
/// write `taa = 0` unless the owner set it or `LARP_KEEP_GAME_TAA=1`.
pub fn external_active() -> bool {
    NOT_USED.get().is_none() && upscaler_of(asked_for()) != OWN
}

/// Drops everything the guide/raw chain holds of the title's resources once
/// ray reconstruction is no longer the upscaler (ported from LMB v0.8.1).
fn teardown_rr_globals() {
    crate::gbuffer::watch(false);
    crate::rrhit::clear();
    crate::rrhit::clear_camera();
    clear_rr_camera();
    crate::rrdecode::clear();
    mask_combine::clear();
    crate::rrraw::clear();
    *RR_FELL_BACK.lock().unwrap_or_else(|e| e.into_inner()) = None;
    reset_rr_denoising();
}

/// The title's frame reset is about to set its output and render size, the
/// first thing it makes again: what is asked is taken from here on.
pub fn resetting() {
    crate::slotfree::frame_reset();
    crate::rrhit::invalidate();
    crate::rrhit::clear_camera();
    clear_rr_camera();
    let asked = asked_for();
    let next_upscaler = upscaler_of(asked);
    if crate::rrraw::state::boot_mode() && next_upscaler != DLSS_RR {
        crate::host::fail(format_args!("Beer RR raw lost its DLSS RR backend at frame reset"));
    }
    if next_upscaler == DLSS_RR {
        RR_BROKEN.store(false, Relaxed);
        reset_rr_denoising();
        crate::rrraw::state::reset_boot_generation();
        crate::gbuffer::watch(true);
        crate::rrdecode::prepare();
        set_live_contexts_rr(true);
    } else {
        set_live_contexts_rr(false);
        teardown_rr_globals();
    }
    let was = TAKEN.swap(asked, Relaxed);
    if was != asked {
        tracing::info!(
            upscaler = name(upscaler_of(asked)),
            scale = f32::from_bits(asked as u32),
            "upscaler: the settings' choice taken at the title's frame reset"
        );
    }
}

/// DLSS or FSR answers in place of the title's own upscaler (for the
/// detour of its pick): the layer answers the title's FidelityFX path.
pub fn answers() -> bool {
    upscaler_of(taken()) != OWN
}

/// The render size on the path DLSS or FSR answers for an output of `width` x
/// `height`: the scale taken of it ([`scaled_size`]), held (`LARP_LIT_TILES`,
/// on) so neither side passes [`MAX_TILES`] tiles.
pub fn render_size(width: i32, height: i32) -> (i32, i32) {
    let asked = f64::from(f32::from_bits(taken() as u32));
    static HOLD: OnceLock<bool> = OnceLock::new();
    let hold = *HOLD.get_or_init(|| crate::switch_on("LARP_LIT_TILES"));
    let scale = if hold { lit_scale(width, height, asked) } else { asked };
    let size = scaled_size(width, height, scale);
    if scale < asked {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::info!(
                asked,
                scale,
                output = format_args!("{width}x{height}"),
                render = format_args!("{}x{}", size.0, size.1),
                "upscaler: the render size is held to 4096 pixels a side, the most the title's tiled lighting reaches \
                 (said once; LARP_LIT_TILES=0 turns it off)"
            );
        }
    }
    size
}

/// `scale`, or the largest one that keeps both sides of the render size
/// within [`MAX_TILES`]: one scale for the two, so the picture keeps its
/// shape.
fn lit_scale(width: i32, height: i32, scale: f64) -> f64 {
    let longest = f64::from(width.max(height).max(1));
    scale.min(f64::from(MAX_TILES * GRID) / longest)
}

/// Each side `scale` of the output's, to the nearest line of the title's
/// grid ([`GRID`]) that is not past the output's.
fn scaled_size(width: i32, height: i32, scale: f64) -> (i32, i32) {
    let side = |output: i32| {
        let lines = (f64::from(output) * scale / f64::from(GRID) + 0.5).floor() as i32;
        lines.min(output / GRID).max(1) * GRID
    };
    (side(width), side(height))
}

// FidelityFX API constants (`ffx_api.h`, `ffx_upscale.h`).
const FFX_OK: u32 = 0;
const FFX_ERROR: u32 = 1;
const FFX_UNKNOWN_DESCTYPE: u32 = 2;
const FFX_PARAMETER: u32 = 6;
const CREATE_UPSCALE: u64 = 0x0001_0000;
const DISPATCH_UPSCALE: u64 = 0x0001_0001;
const QUERY_PHASE_COUNT: u64 = 0x0001_0004;
const QUERY_JITTER_OFFSET: u64 = 0x0001_0005;
const QUERY_GPU_MEMORY: u64 = 0x0001_0008;
/// `FFX_UPSCALE_ENABLE_*` create flags.
const FFX_HDR: u32 = 1 << 0;
const FFX_DISPLAY_RESOLUTION_MV: u32 = 1 << 1;
const FFX_MV_JITTERED: u32 = 1 << 2;
const FFX_DEPTH_INVERTED: u32 = 1 << 3;
const FFX_AUTO_EXPOSURE: u32 = 1 << 5;

// NGX constants (`nvsdk_ngx_defs.h`).
const NGX_VERSION_API: u32 = 0x15;
const NGX_ENGINE_CUSTOM: i32 = 0;
const NGX_FEATURE_SUPER_SAMPLING: i32 = 1;
/// `NVSDK_NGX_Feature_RayReconstruction`.
const NGX_FEATURE_RAY_RECONSTRUCTION: i32 = 13;
const DLSS_IS_HDR: i32 = 1 << 0;
const DLSS_MV_LOW_RES: i32 = 1 << 1;
const DLSS_MV_JITTERED: i32 = 1 << 2;
const DLSS_DEPTH_INVERTED: i32 = 1 << 3;
const DLSS_AUTO_EXPOSURE: i32 = 1 << 6;
/// `NVSDK_NGX_DLSS_Hint_Render_Preset_F`.
#[doc(hidden)]
pub const PRESET_F: u32 = 6;
/// `NVSDK_NGX_DLSS_Hint_Render_Preset_K`: the transformer model's default
/// for DLAA, Quality and Balanced.
const PRESET_M: u32 = 13;

/// `NVSDK_NGX_SUCCEED`.
pub(crate) fn succeeded(result: u32) -> bool {
    result & 0xFFF0_0000 != 0xBAD0_0000
}

// The core's exports (`nvsdk_ngx.h`; `__cdecl`, the Win64 convention).
type InitProjectId = unsafe extern "C" fn(
    project: *const u8,
    engine: i32,
    engine_version: *const u8,
    data_path: *const u16,
    device: *mut c_void,
    version: u32,
    info: *const CommonInfo,
) -> u32;
pub(crate) type GetParams = unsafe extern "C" fn(out: *mut *mut Params) -> u32;
pub(crate) type DestroyParams = unsafe extern "C" fn(params: *mut Params) -> u32;
pub(crate) type CreateFeature =
    unsafe extern "C" fn(list: *mut c_void, feature: i32, params: *mut Params, handle: *mut *mut c_void) -> u32;
pub(crate) type EvaluateFeature =
    unsafe extern "C" fn(list: *mut c_void, handle: *const c_void, params: *const Params, progress: *const c_void) -> u32;
pub(crate) type ReleaseFeature = unsafe extern "C" fn(handle: *mut c_void) -> u32;
type LogCallback = unsafe extern "C" fn(message: *const u8, level: u32, feature: i32);

/// `NVSDK_NGX_FeatureCommonInfo`.
#[repr(C)]
struct CommonInfo {
    paths: *const *const u16,
    path_count: u32,
    internal: *mut c_void,
    log: Option<LogCallback>,
    log_level: u32,
    other_sinks_off: bool,
}

/// `NVSDK_NGX_Parameter`: a C++ object, its virtual function table first.
#[repr(C)]
pub(crate) struct Params {
    vtable: *const usize,
}

/// Where each `Set` and `Get` overload of `NVSDK_NGX_Parameter` is in its
/// table. Declared: `Set` for u64, f32, f64, u32, i32, D3D11, D3D12,
/// pointer, the same eight `Get`, then `Reset`. MSVC places the overloads
/// of one name in reverse order of declaration; which layout the core has
/// is found at start ([`probe`]).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Layout {
    set_u32: usize,
    set_i32: usize,
    set_f32: usize,
    set_d3d12: usize,
    set_pointer: usize,
    get_u32: usize,
    get_i32: usize,
    get_f32: usize,
    name: &'static str,
}

const LAYOUTS: [Layout; 2] = [
    Layout {
        set_u32: 4,
        set_i32: 3,
        set_f32: 6,
        set_d3d12: 1,
        set_pointer: 0,
        get_u32: 12,
        get_i32: 11,
        get_f32: 14,
        name: "overloads in reverse order",
    },
    Layout {
        set_u32: 3,
        set_i32: 4,
        set_f32: 1,
        set_d3d12: 6,
        set_pointer: 7,
        get_u32: 11,
        get_i32: 12,
        get_f32: 9,
        name: "overloads in declared order",
    },
];

/// A parameter map of NGX's and the layout of its table.
#[derive(Clone, Copy)]
pub(crate) struct Map {
    pub(crate) params: *mut Params,
    pub(crate) layout: Layout,
}

impl Map {
    fn slot(&self, index: usize) -> usize {
        // SAFETY: a live map from the core; its table has 17 entries and
        // every index here is below that.
        unsafe { (*self.params).vtable.add(index).read() }
    }

    pub(crate) fn set_u32(&self, name: &std::ffi::CStr, value: u32) {
        // SAFETY: the table's entry for this overload ([`Layout`]).
        let f: unsafe extern "C" fn(*mut Params, *const u8, u32) =
            unsafe { std::mem::transmute(self.slot(self.layout.set_u32)) };
        // SAFETY: a live map and a terminated name.
        unsafe { f(self.params, name.as_ptr().cast(), value) };
    }

    pub(crate) fn set_i32(&self, name: &std::ffi::CStr, value: i32) {
        // SAFETY: as `set_u32`.
        let f: unsafe extern "C" fn(*mut Params, *const u8, i32) =
            unsafe { std::mem::transmute(self.slot(self.layout.set_i32)) };
        // SAFETY: as `set_u32`.
        unsafe { f(self.params, name.as_ptr().cast(), value) };
    }

    pub(crate) fn set_f32(&self, name: &std::ffi::CStr, value: f32) {
        // SAFETY: as `set_u32`.
        let f: unsafe extern "C" fn(*mut Params, *const u8, f32) =
            unsafe { std::mem::transmute(self.slot(self.layout.set_f32)) };
        // SAFETY: as `set_u32`.
        unsafe { f(self.params, name.as_ptr().cast(), value) };
    }

    pub(crate) fn set_resource(&self, name: &std::ffi::CStr, value: *mut c_void) {
        // SAFETY: as `set_u32`.
        let f: unsafe extern "C" fn(*mut Params, *const u8, *mut c_void) =
            unsafe { std::mem::transmute(self.slot(self.layout.set_d3d12)) };
        // SAFETY: as `set_u32`; NGX holds no reference to the resource.
        unsafe { f(self.params, name.as_ptr().cast(), value) };
    }

    /// `Set(name, void*)`: NGX reads what it points at while it evaluates.
    pub(crate) fn set_pointer(&self, name: &std::ffi::CStr, value: *mut c_void) {
        // SAFETY: as `set_u32`.
        let f: unsafe extern "C" fn(*mut Params, *const u8, *mut c_void) =
            unsafe { std::mem::transmute(self.slot(self.layout.set_pointer)) };
        // SAFETY: as `set_u32`.
        unsafe { f(self.params, name.as_ptr().cast(), value) };
    }

    /// A `Get` overload into eight bytes (wider than any of the kinds read).
    fn get(&self, index: usize, name: &std::ffi::CStr) -> Option<u64> {
        let mut out = 0u64;
        // SAFETY: the table's entry; every overload takes a pointer to at
        // most eight bytes.
        let f: unsafe extern "C" fn(*const Params, *const u8, *mut u64) -> u32 =
            unsafe { std::mem::transmute(self.slot(index)) };
        // SAFETY: a live map, a terminated name and eight writable bytes.
        let result = unsafe { f(self.params, name.as_ptr().cast(), &mut out) };
        succeeded(result).then_some(out)
    }

    pub(crate) fn get_i32(&self, name: &std::ffi::CStr) -> Option<i32> {
        self.get(self.layout.get_i32, name).map(|v| v as u32 as i32)
    }

    pub(crate) fn get_u32(&self, name: &std::ffi::CStr) -> Option<u32> {
        self.get(self.layout.get_u32, name).map(|v| v as u32)
    }
}

/// The core's functions and what init gave.
pub(crate) struct Ngx {
    pub(crate) capability: GetParams,
    pub(crate) allocate: GetParams,
    pub(crate) destroy: DestroyParams,
    pub(crate) create: CreateFeature,
    pub(crate) evaluate: EvaluateFeature,
    pub(crate) release: ReleaseFeature,
    pub(crate) layout: Layout,
    preset: u32,
    negate_jitter: bool,
    /// Ray reconstruction is there (the capability parameters say so), and
    /// its preset (`LARP_DLSS_RR_PRESET`).
    rr: bool,
    rr_preset: u32,
}

// SAFETY: function pointers into the core, and plain values.
unsafe impl Send for Ngx {}
// SAFETY: as above; calls into NGX go under [`LOCK`].
unsafe impl Sync for Ngx {}

static NGX: OnceLock<Ngx> = OnceLock::new();

/// NGX, once [`prepare`] made it ready.
pub(crate) fn ngx() -> Option<&'static Ngx> {
    NGX.get()
}

/// NGX's calls are not thread-safe: every one goes under this.
static LOCK: Mutex<()> = Mutex::new(());

pub(crate) fn lock() -> std::sync::MutexGuard<'static, ()> {
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// A UTF-16 string, terminated.
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// The folders the registry names for NGX's core, in the order NVIDIA's
/// own loader reads them (`nvsdk_ngx_loader.h`): the driver's keys (a
/// driver installed into the driver store), then the older location, which
/// is the one Wine and Proton set. The loader's first source, a query of
/// the adapter for the same path, is not made.
fn core_folders() -> Vec<String> {
    [
        (r"SYSTEM\CurrentControlSet\Services\nvlddmkm\Parameters\NGXCore", "NGXPath"),
        (r"SYSTEM\CurrentControlSet\Services\nvlddmkm\NGXCore", "NGXPath"),
        (r"SOFTWARE\NVIDIA Corporation\Global\NGXCore", "FullPath"),
    ]
    .into_iter()
    .filter_map(|(key, value)| registry_text(key, value))
    .collect()
}

/// A text value under `HKEY_LOCAL_MACHINE`.
pub(crate) fn registry_text(key: &str, value: &str) -> Option<String> {
    use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    let key = wide(key);
    let value = wide(value);
    let mut buffer = vec![0u16; 1024];
    let mut bytes = (buffer.len() * 2) as u32;
    // SAFETY: terminated strings and a buffer of `bytes` bytes.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    if status != 0 {
        return None;
    }
    let len = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    Some(String::from_utf16_lossy(&buffer[..len]))
}

// GIMZZY: the settings menu's switch for the mod, and what the menu says of it.
static MFG_ALLOWED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
static MFG_LOADED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether the mod may be loaded. Counts until the card is first asked about DLSS.
pub fn allow_mfg_unlocker(on: bool) {
    MFG_ALLOWED.store(on, std::sync::atomic::Ordering::Release);
}

/// Whether the `mfg_unlocker` setting allows the built-in and external unlockers.
pub(crate) fn mfg_allowed() -> bool {
    MFG_ALLOWED.load(std::sync::atomic::Ordering::Acquire)
}

fn mfg_path_set() -> bool {
    std::env::var_os("LARP_MFG_UNLOCKER").is_some_and(|p| !p.is_empty())
}

pub fn mfg_unlocker_status() -> String {
    use std::sync::atomic::Ordering::Acquire;
    if MFG_LOADED.load(Acquire) {
        return if MFG_ALLOWED.load(Acquire) { "loaded".to_owned() } else { "loaded; off after a restart".to_owned() };
    }
    let allowed = MFG_ALLOWED.load(Acquire);
    if !allowed {
        return if crate::mfg::gate_patched() {
            "Built-in MFG Unlocker patched; off after a restart".to_owned()
        } else {
            "off".to_owned()
        };
    }
    let external = mfg_path_set();
    if let Some(note) = crate::mfg::status_note() {
        // The built-in unlocker answers; an external DLL that is configured but
        // not loaded still needs a restart to load.
        return if external { format!("{note} External DLL not loaded: restart.") } else { note };
    }
    if !external {
        "not installed: put MFGUnlocker.dll in bin\\mfg".to_owned()
    } else {
        "not loaded: restart".to_owned()
    }
}

/// Loads the mod DLL `LARP_MFG_UNLOCKER` names, before NGX's core: MFG
/// Unlocker (someone else's, not part of this program), which has NGX offer
/// more generated frames than NVIDIA does on the card.
pub(crate) fn load_mfg_unlocker() {
    if !MFG_ALLOWED.load(std::sync::atomic::Ordering::Acquire) {
        return;
    }
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let Some(path) = std::env::var_os("LARP_MFG_UNLOCKER").filter(|p| !p.is_empty()) else {
            return;
        };
        let wide: Vec<u16> = std::os::windows::ffi::OsStrExt::encode_wide(path.as_os_str()).chain([0]).collect();
        // SAFETY: a path ending in zero; loading it is what was asked for.
        let module = unsafe { windows_sys::Win32::System::LibraryLoader::LoadLibraryW(wide.as_ptr()) };
        if module.is_null() {
            tracing::warn!(path = %std::path::Path::new(&path).display(), error = %std::io::Error::last_os_error(), "MFG unlocker: not loaded");
        } else {
            MFG_LOADED.store(true, std::sync::atomic::Ordering::Release);
            crate::mfg::set_external_loaded(true);
            tracing::info!(path = %std::path::Path::new(&path).display(), "MFG unlocker: loaded (a mod; NVIDIA does not support it)");
        }
    });
}
/// Loads NGX's core: from the registry's folders, else by name.
fn load_core() -> Result<(usize, String), String> {
    use windows_sys::Win32::System::LibraryLoader::LoadLibraryW;
    load_mfg_unlocker();
    let mut tried = Vec::new();
    let named = core_folders().into_iter().map(|folder| format!(r"{}\_nvngx.dll", folder.trim_end_matches('\\')));
    for path in named.chain(["_nvngx.dll".to_owned(), "nvngx.dll".to_owned()]) {
        let w = wide(&path);
        // SAFETY: a terminated path.
        let module = unsafe { LoadLibraryW(w.as_ptr()) };
        if !module.is_null() {
            return Ok((module as usize, path));
        }
        tried.push(path);
    }
    Err(format!("no NGX core ({})", tried.join(", ")))
}

fn export(module: usize, name: &std::ffi::CStr) -> Result<usize, String> {
    use windows_sys::Win32::System::LibraryLoader::GetProcAddress;
    // SAFETY: a loaded module and a terminated name.
    match unsafe { GetProcAddress(module as _, name.as_ptr().cast()) } {
        Some(f) => Ok(f as usize),
        None => Err(format!("the NGX core has no {}", name.to_string_lossy())),
    }
}

/// NGX's own log lines (`LARP_DLSS_LOG=1`).
unsafe extern "C" fn ngx_log(message: *const u8, _level: u32, _feature: i32) {
    if message.is_null() {
        return;
    }
    // SAFETY: NGX passes a terminated string, valid for the call.
    let text = unsafe { std::ffi::CStr::from_ptr(message.cast()) };
    tracing::debug!("NGX: the library says: {}", text.to_string_lossy().trim_end());
}

/// Which layout the core's parameter maps have: an integer and a float set
/// and read back on a map of its own. None if neither layout reads them.
fn probe(allocate: GetParams, destroy: DestroyParams) -> Option<Layout> {
    for layout in LAYOUTS {
        let mut params = std::ptr::null_mut();
        // SAFETY: the core's export; it writes the map's pointer.
        if !succeeded(unsafe { allocate(&mut params) }) || params.is_null() {
            return None;
        }
        let map = Map { params, layout };
        map.set_u32(c"larp.probe.u32", 0x1234_5678);
        map.set_f32(c"larp.probe.f32", 2.5);
        let whole = map.get_u32(c"larp.probe.u32") == Some(0x1234_5678)
            && map.get(layout.get_f32, c"larp.probe.f32").map(|v| v as u32) == Some(2.5f32.to_bits());
        // SAFETY: a map from `allocate`.
        unsafe { destroy(params) };
        if whole {
            return Some(layout);
        }
    }
    None
}

/// The preset asked (`LARP_DLSS_PRESET`: a letter or the number), else M.
fn preset() -> u32 {
    match std::env::var("LARP_DLSS_PRESET") {
        Ok(v) => {
            let v = v.trim();
            match v.parse::<u32>() {
                Ok(n) => n,
                Err(_) => match v.to_ascii_uppercase().as_bytes() {
                    [c @ b'A'..=b'O'] => u32::from(c - b'A') + 1,
                    _ => PRESET_M,
                },
            }
        }
        Err(_) => PRESET_M,
    }
}

/// `LARP_DLSS_RR_PRESET` (preferred) / `LARP_RR_PRESET` (alias): ray reconstruction's model
/// (`default`, `d`, `e`, `f`; `NVSDK_NGX_RayReconstruction_Hint_Render_Preset`: A to C are gone,
/// G on revert to the default).
fn rr_preset(name: &str) -> Option<u32> {
    Some(match name.trim().to_ascii_lowercase().as_str() {
        "" | "default" | "0" => 0,
        "d" | "4" => 4,
        "e" | "5" => 5,
        "f" | "6" => 6,
        _ => return None,
    })
}

/// Resolves `LARP_DLSS_RR_PRESET` with `LARP_RR_PRESET` as fallback alias (`LARP_DLSS_RR_PRESET`
/// wins whenever it is set, even if empty or invalid, matching `std::env::var().or_else()` in LMB v0.8.1).
#[doc(hidden)]
pub fn resolve_rr_preset_env(primary: Option<&str>, alias: Option<&str>) -> Option<u32> {
    primary.or(alias).and_then(rr_preset)
}

/// `NVSDK_NGX_RayReconstruction_Hint_Render_Preset_Default` (`0`, NVIDIA RR2 Model F default).
#[doc(hidden)]
pub const RR_PRESET_DEFAULT: u32 = 0;
#[doc(hidden)]
pub const RR_PRESET_D: u32 = 4;
#[doc(hidden)]
pub const RR_PRESET_E: u32 = 5;
#[doc(hidden)]
pub const RR_PRESET_F: u32 = 6;
/// Minimum NVIDIA driver version (`580.00` = `58000`) required for RR2 `Preset_F`.
#[doc(hidden)]
pub const RR_PRESET_F_MIN_DRIVER: u32 = 580_00;

fn rr_render_preset(preset: u32) -> u32 {
    if preset == 0 { RR_PRESET_DEFAULT } else { preset }
}

/// Driver-gates RR2 `Preset_F` (`6`): requires NVIDIA driver `>= 580.00` (`58000`).
/// `"default"` (`RR_PRESET_DEFAULT = 0`) maps explicitly to `RR_PRESET_F` (`6`) on drivers
/// `>= 580.00` so NGX does not silently select Preset E. On known `< 580.00` drivers, both
/// `"default"` and `"f"` gracefully downgrade to `RR_PRESET_E` (`5`). When the driver version
/// cannot be queried (`None` / `0`), `"default"` passes `0` safely. (Ported from LMB v0.8.1.)
#[doc(hidden)]
pub fn rr_render_preset_for_driver(preset: u32, driver_version: Option<u32>) -> (u32, bool) {
    let wanted = rr_render_preset(preset);
    match wanted {
        RR_PRESET_DEFAULT => match driver_version {
            Some(v) if v >= RR_PRESET_F_MIN_DRIVER => (RR_PRESET_F, false),
            Some(v) if v > 0 => (RR_PRESET_E, true),
            _ => (RR_PRESET_DEFAULT, false),
        },
        RR_PRESET_F if driver_version.is_some_and(|v| v > 0 && v < RR_PRESET_F_MIN_DRIVER) => {
            (RR_PRESET_E, true)
        }
        _ => (wanted, false),
    }
}

/// Maps `LARP_DLSS_RR_PRESET` (`0` = default, or explicit `4`=D / `5`=E / `6`=F) to the 6 NGX
/// Ray Reconstruction render preset hints (ported from LMB v0.8.1).
#[doc(hidden)]
pub fn rr_preset_hints(preset: u32) -> [(&'static std::ffi::CStr, u32); 6] {
    let hint = rr_render_preset(preset);
    [
        (c"RayReconstruction.Hint.Render.Preset.DLAA", hint),
        (c"RayReconstruction.Hint.Render.Preset.UltraQuality", hint),
        (c"RayReconstruction.Hint.Render.Preset.Quality", hint),
        (c"RayReconstruction.Hint.Render.Preset.Balanced", hint),
        (c"RayReconstruction.Hint.Render.Preset.Performance", hint),
        (c"RayReconstruction.Hint.Render.Preset.UltraPerformance", hint),
    ]
}

fn preset_name(preset: u32) -> String {
    match preset {
        0 => "default".to_owned(),
        1..=15 => char::from(b'A' + (preset - 1) as u8).to_string(),
        n => n.to_string(),
    }
}

/// Makes NGX ready on the host device, before the title runs: loads the
/// core, initialises it with a project identifier, asks whether DLSS is
/// there and checks the parameter maps' layout. Ok: the line to print;
/// Err: why DLSS is not used.
pub fn prepare() -> Result<String, String> {
    let _zone = larp_tracy::zone!("upscaler: prepare");
    let host = crate::host::host().ok_or("no host D3D12 device")?;
    crate::vendor::nvidia_only()?;
    if crate::hostcaps::pretend_pascal() {
        return Err("LARP_PRETEND_GPU=pascal: a GeForce GTX card has no DLSS".to_owned());
    }
    let (module, core) = load_core()?;
    let init = export(module, c"NVSDK_NGX_D3D12_Init_ProjectID")?;
    let get_capability = export(module, c"NVSDK_NGX_D3D12_GetCapabilityParameters")?;
    let allocate = export(module, c"NVSDK_NGX_D3D12_AllocateParameters")?;
    let destroy = export(module, c"NVSDK_NGX_D3D12_DestroyParameters")?;
    let create = export(module, c"NVSDK_NGX_D3D12_CreateFeature")?;
    let evaluate = export(module, c"NVSDK_NGX_D3D12_EvaluateFeature")?;
    let release = export(module, c"NVSDK_NGX_D3D12_ReleaseFeature")?;
    // SAFETY: the core's exports, of these signatures (`nvsdk_ngx.h`).
    let (init, get_capability, allocate, destroy, create, evaluate, release): (
        InitProjectId,
        GetParams,
        GetParams,
        DestroyParams,
        CreateFeature,
        EvaluateFeature,
        ReleaseFeature,
    ) = unsafe {
        (
            std::mem::transmute::<usize, InitProjectId>(init),
            std::mem::transmute::<usize, GetParams>(get_capability),
            std::mem::transmute::<usize, GetParams>(allocate),
            std::mem::transmute::<usize, DestroyParams>(destroy),
            std::mem::transmute::<usize, CreateFeature>(create),
            std::mem::transmute::<usize, EvaluateFeature>(evaluate),
            std::mem::transmute::<usize, ReleaseFeature>(release),
        )
    };
    // The model's folder plus any Reflex 2 latewarp folder, searched after the program's own.
    // The explicit latewarp choice (LARP_FRAME_WARP_DLL or the folder holding the DLL) goes first so a
    // stray copy beside the exe or in the model folder cannot win; the folder is listed even when
    // Frame Warp starts off so enabling it live can still find the DLL after prepare.
    let model = std::env::var("LARP_DLSS_PATH").ok().filter(|p| !p.trim().is_empty());
    let mut search_dirs: Vec<String> = Vec::new();
    for extra in [crate::framewarp::latewarp_search_dir(), std::env::var("LARP_LATEWARP_PATH").ok(), model.clone()] {
        if let Some(t) = extra {
            let t = t.trim();
            if !t.is_empty() && !search_dirs.iter().any(|d| d.eq_ignore_ascii_case(t)) {
                search_dirs.push(t.to_owned());
            }
        }
    }
    // Kept for the run: NGX may look in these folders after init returns.
    let paths: &'static [*const u16] = Box::leak(
        search_dirs
            .iter()
            .map(|p| Box::leak(wide(p).into_boxed_slice()).as_ptr())
            .collect::<Vec<_>>()
            .into_boxed_slice(),
    );
    let log = std::env::var_os("LARP_DLSS_LOG").is_some_and(|v| v == "1");
    let info: &'static CommonInfo = Box::leak(Box::new(CommonInfo {
        paths: if paths.is_empty() { std::ptr::null() } else { paths.as_ptr() },
        path_count: paths.len() as u32,
        internal: std::ptr::null_mut(),
        log: log.then_some(ngx_log as LogCallback),
        log_level: u32::from(log),
        other_sinks_off: false,
    }));
    // NGX writes its own files (logs) under this folder.
    let data = wide(&std::env::temp_dir().to_string_lossy());
    // A project identifier of ours (GUID form), engine "custom".
    const PROJECT: &std::ffi::CStr = c"6e0c1f52-5b0a-4c1e-9d63-2f1a7c9b4d10";
    // SAFETY: the export, with terminated strings, the live host device and
    // an information block that outlives the call.
    let result = unsafe {
        init(
            PROJECT.as_ptr().cast(),
            NGX_ENGINE_CUSTOM,
            c"1.0".as_ptr().cast(),
            data.as_ptr(),
            host.device.as_raw(),
            NGX_VERSION_API,
            info,
        )
    };
    if !succeeded(result) {
        return Err(format!("NGX init refused ({result:#x}; core {core})"));
    }
    let layout = probe(allocate, destroy).ok_or("NGX's parameter maps have neither known layout")?;
    let mut caps = std::ptr::null_mut();
    // SAFETY: the export; it writes the map's pointer.
    let result = unsafe { get_capability(&mut caps) };
    if !succeeded(result) || caps.is_null() {
        return Err(format!("NGX gave no capability parameters ({result:#x})"));
    }
    let map = Map { params: caps, layout };
    let available = map.get_i32(c"SuperSampling.Available");
    let old_driver = map.get_i32(c"SuperSampling.NeedsUpdatedDriver");
    let init_result = map.get_i32(c"SuperSampling.FeatureInitResult");
    // `nvsdk_ngx_defs_dlssd.h`: ray reconstruction (`nvngx_dlssd.dll`).
    let rr_available = map.get_i32(c"SuperSamplingDenoising.Available");
    let rr_old_driver = map.get_i32(c"SuperSamplingDenoising.NeedsUpdatedDriver");
    let rr_init_result = map.get_i32(c"SuperSamplingDenoising.FeatureInitResult");
    // SAFETY: a map from `get_capability`, which the caller destroys.
    unsafe { destroy(caps) };
    if old_driver.is_some_and(|v| v != 0) {
        return Err("DLSS needs a newer driver".to_owned());
    }
    if available != Some(1) {
        return Err(format!(
            "DLSS is not available (SuperSampling.Available {available:?}, FeatureInitResult {init_result:?}; \
             model folder {})",
            model.as_deref().unwrap_or("none: LARP_DLSS_PATH unset")
        ));
    }
    let preset = preset();
    let negate_jitter = std::env::var("LARP_DLSS_JITTER").as_deref() == Ok("negate");
    let rr_why = if rr_old_driver.is_some_and(|v| v != 0) {
        Some("DLSS Ray Reconstruction needs a newer driver".to_owned())
    } else if rr_available != Some(1) {
        Some(format!(
            "DLSS Ray Reconstruction is not available (SuperSamplingDenoising.Available {rr_available:?}, \
             FeatureInitResult {rr_init_result:?}; nvngx_dlssd.dll in the model folder?)"
        ))
    } else {
        None
    };
    if let Some(why) = &rr_why {
        missing(DLSS_RR, why);
    }
    let rr_preset = match std::env::var("LARP_DLSS_RR_PRESET").or_else(|_| std::env::var("LARP_RR_PRESET")) {
        Ok(name) => rr_preset(&name).unwrap_or_else(|| {
            tracing::warn!("LARP_DLSS_RR_PRESET/LARP_RR_PRESET={name}: not one of default, d, e, f; the default taken");
            0
        }),
        Err(_) => 0,
    };
    let _ = NGX.set(Ngx {
        capability: get_capability,
        allocate,
        destroy,
        create,
        evaluate,
        release,
        layout,
        preset,
        negate_jitter,
        rr: rr_why.is_none(),
        rr_preset,
    });
    Ok(format!(
        "NGX core {core}, model folder {}, preset {}, parameter maps with {}{}; {}",
        model.as_deref().unwrap_or("none (the program's own)"),
        preset_name(preset),
        layout.name,
        if negate_jitter { ", jitter negated (LARP_DLSS_JITTER=negate)" } else { "" },
        match &rr_why {
            None => format!("Ray Reconstruction available (dlss-rr; preset {})", if rr_preset == 0 { "default".to_owned() } else { preset_name(rr_preset) }),
            Some(why) => why.clone(),
        }
    ))
}

/// The title's mode pick went through the detour: `picked` is what the
/// title's function gave, `answered` what the title is told.
pub fn mode_picked(picked: u32, answered: u32) {
    static SAID: AtomicBool = AtomicBool::new(false);
    if picked != answered && !SAID.swap(true, Relaxed) {
        tracing::debug!(picked, answered, "upscaler: the title's mode pick answered with FidelityFX in place of its own, run by DLSS or FSR");
    }
    FORCED.fetch_add(u64::from(picked != answered), Relaxed);
}

/// A DLSS feature and the parameter map it is evaluated with. Released
/// when the last share goes: the context's, and each host list's that
/// evaluated it ([`crate::host::HostList::hold`]), let go once it has run.
struct Feature {
    handle: usize,
    params: usize,
    /// Render and output size it was made for.
    render: [u32; 2],
    output: [u32; 2],
    /// Made to find the exposure itself (the context's flag, or a dispatch
    /// without an exposure texture).
    auto_exposure: bool,
    /// Ray reconstruction's (else Super Resolution's), and the camera its
    /// map points at (world to view, view to clip), kept while it lives.
    rr: bool,
    camera: Mutex<[[[f32; 4]; 4]; 2]>,
}

/// Releases one NGX feature and its parameter map under the module's lock.
fn release_ngx_feature(handle: usize, params: usize) {
    let Some(ngx) = NGX.get() else { return };
    let _held = lock();
    // SAFETY: a handle and a map from the core, used by nothing that is
    // still to run (every list that evaluated it held a share).
    unsafe {
        let result = (ngx.release)(handle as *mut c_void);
        if !succeeded(result) {
            tracing::warn!(result = format_args!("{result:#x}"), "DLSS: a feature could not be released");
        }
        (ngx.destroy)(params as *mut Params);
    }
    RELEASED.fetch_add(1, Relaxed);
}

/// `LARP_NGX_RELEASE_ASYNC` (default on; `0`/`off`/`false`/`no` restores the
/// synchronous Drop and immediate drop of a replaced feature): NGX feature
/// release/destroy run on a dedicated normal-priority worker and a replaced
/// feature is retired past in-flight lists, so the recording thread does not
/// stall on NGX's lock. From VIctory-MA b3816bd1 (GPL-3.0-or-later), adapted.
fn ngx_release_async_from(value: Option<&str>) -> bool {
    !matches!(
        value.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("0" | "off" | "false" | "no")
    )
}

fn ngx_release_async_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = ngx_release_async_from(std::env::var("LARP_NGX_RELEASE_ASYNC").ok().as_deref());
        crate::said_switch(
            "LARP_NGX_RELEASE_ASYNC",
            on,
            "DLSS: NGX feature release/destroy runs on a dedicated worker and replaced features retire past in-flight lists",
        )
    })
}

/// The NGX feature release worker's queue, made once on first use. A worker
/// of normal priority (the larp-reaper note: below-normal starved under city
/// load). `None` if the thread could not start: releases run synchronously.
fn release_queue() -> Option<&'static std::sync::mpsc::Sender<(usize, usize)>> {
    static QUEUE: OnceLock<Option<std::sync::mpsc::Sender<(usize, usize)>>> = OnceLock::new();
    QUEUE
        .get_or_init(|| {
            let (tx, rx) = std::sync::mpsc::channel::<(usize, usize)>();
            match std::thread::Builder::new().name("larp-ngx-release".into()).spawn(move || {
                for (handle, params) in rx {
                    release_ngx_feature(handle, params);
                }
            }) {
                Ok(_) => Some(tx),
                Err(e) => {
                    tracing::warn!(error = %e, "DLSS: the NGX release worker did not start; releasing synchronously");
                    None
                }
            }
        })
        .as_ref()
}

/// Hands `(handle, params)` to `queue` when `async_on` and the send succeeds;
/// otherwise runs `sync` with them. Pure routing, so the fallback is tested.
fn dispatch_release(
    handle: usize,
    params: usize,
    async_on: bool,
    queue: impl FnOnce() -> Option<&'static std::sync::mpsc::Sender<(usize, usize)>>,
    sync: impl FnOnce(usize, usize),
) {
    if async_on && queue().is_some_and(|tx| tx.send((handle, params)).is_ok()) {
        return;
    }
    sync(handle, params);
}

impl Drop for Feature {
    fn drop(&mut self) {
        dispatch_release(
            self.handle,
            self.params,
            ngx_release_async_on(),
            release_queue,
            release_ngx_feature,
        );
    }
}

/// A context the title made.
struct Context {
    flags: u32,
    max_render: [u32; 2],
    max_upscale: [u32; 2],
    feature: Mutex<Option<Arc<Feature>>>,
    /// What the last feature that could not be made was asked for (render
    /// and output size, auto exposure): not tried again as long as the
    /// title asks the same.
    refused: Mutex<Option<([u32; 2], [u32; 2], bool, bool)>>,
    /// Made for FSR: the runtime's side ([`crate::fsr`]); none, for DLSS.
    fsr: Option<crate::fsr::Context>,
    /// Made for DLSS Ray Reconstruction: Super Resolution stands in for
    /// frames without guides or camera.
    rr: bool,
    /// Dispatches this context has seen, and the last one Ray
    /// Reconstruction evaluated with the output it wrote
    /// (`LARP_RR_HOLD_FRAMES`).
    dispatches: AtomicU64,
    last_rr: AtomicU64,
    last_rr_out: AtomicUsize,
    /// A held miss asks the next ray reconstruction evaluation to reset its
    /// history, as after any skipped dispatch.
    hold_reset: AtomicBool,
}

/// Since the start: features made and released, the detour's answers that
/// were not the title's.
static CREATED: AtomicU64 = AtomicU64::new(0);
static RELEASED: AtomicU64 = AtomicU64::new(0);
static FORCED: AtomicU64 = AtomicU64::new(0);
/// Since the last report: evaluations, failed evaluations or creations,
/// resets asked, dispatches with nothing recorded (no host list or
/// resource), dispatches without an exposure texture, queries by type
/// (phase count, jitter, memory, other), and descriptions not known.
static EVALUATED: AtomicU64 = AtomicU64::new(0);
static FAILED: AtomicU64 = AtomicU64::new(0);
static RESETS: AtomicU64 = AtomicU64::new(0);
static SKIPPED: AtomicU64 = AtomicU64::new(0);
static NO_EXPOSURE: AtomicU64 = AtomicU64::new(0);
static QUERIES: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
/// The last dispatch's render and output size.
static SIZES: [AtomicU32; 4] = [const { AtomicU32::new(0) }; 4];
/// The jitter passed since the last report: x and y, least and most.
static JITTER: Mutex<Option<[f32; 4]>> = Mutex::new(None);
/// Diagnostics: the pre-exposure passed since the last report, least and
/// most, and how many were not finite.
#[cfg(feature = "diagnostics")]
static PRE_EXPOSURE: Mutex<Option<([f32; 2], u64)>> = Mutex::new(None);

/// Diagnostics: what a dispatch asks, as far as it stays the same from
/// frame to frame: the five resources (colour, depth, motion vectors,
/// exposure, output), the render and output sizes, a reset, and whether
/// the pre-exposure and the frame's time are finite and above 0.
#[cfg(feature = "diagnostics")]
#[derive(Clone, Copy, PartialEq, Eq)]
struct Asked {
    resources: [usize; 5],
    sizes: [u32; 4],
    reset: bool,
    sound: [bool; 2],
}

/// Diagnostics: a line at each dispatch that asks something other than the
/// one before it ([`Asked`]), the first 200: the log then has the frame at
/// which the title changed a resource, asked a reset or passed a value no
/// evaluation can use (a picture that goes black and stays so after a
/// change of scene is one of these, or is not the upscaler's).
#[cfg(feature = "diagnostics")]
fn asked(now: Asked, pre_exposure: f32, frame_ms: f32) {
    static LAST: Mutex<Option<Asked>> = Mutex::new(None);
    static SAID: AtomicU64 = AtomicU64::new(0);
    {
        let mut p = PRE_EXPOSURE.lock().unwrap_or_else(|e| e.into_inner());
        let p = p.get_or_insert(([f32::MAX, f32::MIN], 0));
        if pre_exposure.is_finite() {
            p.0 = [p.0[0].min(pre_exposure), p.0[1].max(pre_exposure)];
        } else {
            p.1 += 1;
        }
    }
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if *last == Some(now) {
        return;
    }
    let first = last.is_none();
    *last = Some(now);
    drop(last);
    if first || SAID.fetch_add(1, Relaxed) >= 200 {
        return;
    }
    let [colour, depth, vectors, exposure, output] = now.resources;
    tracing::debug!(
        frame = crate::frame::current(),
        colour = format_args!("{colour:#x}"),
        depth = format_args!("{depth:#x}"),
        motion_vectors = format_args!("{vectors:#x}"),
        exposure = format_args!("{exposure:#x}"),
        output = format_args!("{output:#x}"),
        render = format_args!("{}x{}", now.sizes[0], now.sizes[1]),
        upscale = format_args!("{}x{}", now.sizes[2], now.sizes[3]),
        reset = now.reset,
        pre_exposure,
        frame_ms,
        "upscaler: a dispatch asks other than the one before it"
    );
}

/// How long without a good evaluation makes the upscaler's history old:
/// longer than any hitch in play, shorter than a pause or a loading screen.
const HISTORY_KEPT: std::time::Duration = std::time::Duration::from_secs(1);

/// Whether history is too old to build on, `since` the last good evaluation
/// (`None`: there was none, which needs no reset of its own).
fn history_is_old(since: Option<std::time::Duration>) -> bool {
    since.is_some_and(|gap| gap > HISTORY_KEPT)
}

/// `LARP_DLSS_PAUSE_RESET` (default on, `0` or `off` restores): the title's
/// own reset flag is the only reset the upscaler gets otherwise. Source:
/// VIvidia f96e81f (RedLightDOWN), GPL-3.0.
fn pause_reset_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::said_switch("LARP_DLSS_PAUSE_RESET", crate::switch_on("LARP_DLSS_PAUSE_RESET"), "DLSS history reset after a pause"))
}

/// When the last good DLSS evaluation ran.
static LAST_GOOD: Mutex<Option<std::time::Instant>> = Mutex::new(None);

/// Whether this evaluation should reset the history because the last good
/// one was more than [`HISTORY_KEPT`] ago.
fn pause_reset_due() -> bool {
    if !pause_reset_on() {
        return false;
    }
    let last = LAST_GOOD.lock().unwrap_or_else(|e| e.into_inner());
    history_is_old(last.map(|at| at.elapsed()))
}

/// Notes whether the evaluation just made was good.
fn pause_history_noted(good: bool) {
    if pause_reset_on() {
        *LAST_GOOD.lock().unwrap_or_else(|e| e.into_inner()) = good.then(std::time::Instant::now);
    }
}

#[cfg(test)]
mod pause_reset_tests {
    use super::{HISTORY_KEPT, history_is_old};
    use std::time::Duration;

    #[test]
    fn history_is_old_after_a_break_and_not_after_a_hitch() {
        assert!(!history_is_old(None));
        assert!(!history_is_old(Some(Duration::from_millis(33))));
        assert!(!history_is_old(Some(Duration::from_millis(520))));
        assert!(!history_is_old(Some(HISTORY_KEPT)));
        assert!(history_is_old(Some(HISTORY_KEPT + Duration::from_millis(1))));
        assert!(history_is_old(Some(Duration::from_secs(30))));
    }
}

fn header_type(desc: *const u8) -> u64 {
    // SAFETY: the title passes a description, its type first.
    unsafe { desc.cast::<u64>().read_unaligned() }
}

fn read<T: Copy>(desc: *const u8, offset: usize) -> T {
    // SAFETY: a field of the description the title passed, by the layout
    // of `ffx_upscale.h`.
    unsafe { desc.add(offset).cast::<T>().read_unaligned() }
}

/// `ffxCreateContext(context, description, allocator)`: a context for the
/// upscaler taken ([`upscaler_of`]), fixed for its life; with the title's
/// own taken (the title took the FidelityFX path itself), for the default.
/// A context is written whatever the runtime answered: the title does not
/// test the result (`gctx_ffx_fsr_create_context_q`).
pub extern "system" fn create_context(context: *mut *mut c_void, desc: *const u8, _alloc: *const c_void) -> u32 {
    let _zone = larp_tracy::zone!("upscaler: create context");
    if context.is_null() || desc.is_null() {
        return FFX_PARAMETER;
    }
    if header_type(desc) != CREATE_UPSCALE {
        once_unknown("create", header_type(desc));
        return FFX_UNKNOWN_DESCTYPE;
    }
    let upscaler = match upscaler_of(taken()) {
        OWN => [DLSS, FSR].into_iter().find(|&u| ready(u)).unwrap_or(DLSS),
        u => u,
    };
    let (fsr, code) = match upscaler {
        FSR => {
            let (fsr, code) = crate::fsr::create(desc);
            (Some(fsr), code)
        }
        _ => (None, FFX_OK),
    };
    let ctx = Context {
        flags: read(desc, 0x10),
        max_render: [read(desc, 0x14), read(desc, 0x18)],
        max_upscale: [read(desc, 0x1C), read(desc, 0x20)],
        feature: Mutex::new(None),
        refused: Mutex::new(None),
        fsr,
        rr: upscaler == DLSS_RR,
        dispatches: AtomicU64::new(0),
        last_rr: AtomicU64::new(0),
        last_rr_out: AtomicUsize::new(0),
        hold_reset: AtomicBool::new(false),
    };
    // The guide decode pass is made only for ray reconstruction; the G-buffer
    // watch follows the live contexts in `register_live_context`.
    if ctx.rr {
        crate::rrdecode::prepare();
    }
    tracing::info!(
        upscaler = name(upscaler),
        flags = format_args!("{:#x}", ctx.flags),
        hdr = ctx.flags & FFX_HDR != 0,
        depth_inverted = ctx.flags & FFX_DEPTH_INVERTED != 0,
        auto_exposure = ctx.flags & FFX_AUTO_EXPOSURE != 0,
        max_render = format_args!("{}x{}", ctx.max_render[0], ctx.max_render[1]),
        max_upscale = format_args!("{}x{}", ctx.max_upscale[0], ctx.max_upscale[1]),
        "upscaler: the title made its FidelityFX context"
    );
    let (max_render, max_upscale, rr) = (ctx.max_render, ctx.max_upscale, ctx.rr);
    let raw = Box::into_raw(Box::new(ctx));
    register_live_context(raw as usize, max_render, max_upscale, rr);
    // SAFETY: the title's slot for the context.
    unsafe { context.write(raw.cast()) };
    code
}

/// `ffxDestroyContext(context, allocator)`.
pub extern "system" fn destroy_context(context: *mut *mut c_void, _alloc: *const c_void) -> u32 {
    if context.is_null() {
        return FFX_PARAMETER;
    }
    // SAFETY: the title's slot, holding what `create_context` wrote.
    let ctx = unsafe { context.read() };
    if ctx.is_null() {
        return FFX_PARAMETER;
    }
    unregister_live_context(ctx as usize);
    // SAFETY: made by `create_context`; the title destroys it once.
    let ctx = unsafe { Box::from_raw(ctx.cast::<Context>()) };
    if ctx.rr {
        crate::rrdecode::release_unused_targets();
    }
    drop(ctx);
    // SAFETY: the title's slot.
    unsafe { context.write(std::ptr::null_mut()) };
    tracing::debug!("upscaler: the title destroyed its FidelityFX context");
    FFX_OK
}

/// FSR's Halton number (`ffx_fsr3upscaler.cpp` `halton`).
fn halton(index: i32, base: i32) -> f32 {
    let (mut f, mut result) = (1.0f32, 0.0f32);
    let mut current = index;
    while current > 0 {
        f /= base as f32;
        result += f * (current % base) as f32;
        current = (current as f32 / base as f32).floor() as i32;
    }
    result
}

/// `ffxQuery(context, description)`: on an FSR context the runtime's
/// answer ([`crate::fsr::query`]), else answered here.
pub extern "system" fn query(context: *mut *mut c_void, desc: *mut u8) -> u32 {
    if desc.is_null() {
        return FFX_PARAMETER;
    }
    // SAFETY: the title's slot, holding what `create_context` wrote.
    let ctx = if context.is_null() { std::ptr::null_mut() } else { unsafe { context.read() } };
    if !ctx.is_null() {
        // SAFETY: made by `create_context`, alive until the title destroys
        // it.
        let ctx = unsafe { &*ctx.cast::<Context>() };
        if let Some(fsr) = &ctx.fsr
            && let Some(code) = crate::fsr::query(fsr, desc)
        {
            let i = match header_type(desc) {
                QUERY_PHASE_COUNT => 0,
                QUERY_JITTER_OFFSET => 1,
                _ => 2,
            };
            QUERIES[i].fetch_add(1, Relaxed);
            return code;
        }
    }
    let desc = desc.cast_const();
    match header_type(desc) {
        QUERY_PHASE_COUNT => {
            QUERIES[0].fetch_add(1, Relaxed);
            let render: u32 = read(desc, 0x10);
            let display: u32 = read(desc, 0x14);
            let out: *mut i32 = read(desc, 0x18);
            if render == 0 || out.is_null() {
                return FFX_PARAMETER;
            }
            let ctx_rr = if !ctx.is_null() {
                // SAFETY: made by `create_context`, alive until the title destroys it.
                unsafe { (*ctx.cast::<Context>()).rr }
            } else {
                asked_upscaler() == DLSS_RR || upscaler() == DLSS_RR
            };
            let count = jitter_phase_count_for(render, display, true, ctx_rr);
            // SAFETY: the title's out pointer.
            unsafe { out.write(count) };
            FFX_OK
        }
        QUERY_JITTER_OFFSET => {
            QUERIES[1].fetch_add(1, Relaxed);
            let index: i32 = read(desc, 0x10);
            let count: i32 = read(desc, 0x14);
            let (x, y): (*mut f32, *mut f32) = (read(desc, 0x18), read(desc, 0x20));
            if count <= 0 || x.is_null() || y.is_null() {
                return FFX_PARAMETER;
            }
            let i = index.rem_euclid(count) + 1;
            // SAFETY: the title's out pointers.
            unsafe {
                x.write(halton(i, 2) - 0.5);
                y.write(halton(i, 3) - 0.5);
            }
            FFX_OK
        }
        QUERY_GPU_MEMORY => {
            QUERIES[2].fetch_add(1, Relaxed);
            let out: *mut u64 = read(desc, 0x10);
            if out.is_null() {
                return FFX_PARAMETER;
            }
            // SAFETY: `FfxApiEffectMemoryUsage`: total, aliasable.
            unsafe {
                out.write_unaligned(0);
                out.add(1).write_unaligned(0);
            }
            FFX_OK
        }
        other => {
            QUERIES[3].fetch_add(1, Relaxed);
            once_unknown("query", other);
            FFX_UNKNOWN_DESCTYPE
        }
    }
}

/// Jitter phases for a render width and an output width: 8 times the ratio
/// of the pixel areas, rounded up. NVIDIA's DLSS guide lists 18 for Quality,
/// 24 for Balanced and 32 for Performance; rounded down, Quality had 17 and
/// Balanced 23. In whole numbers, so an exact ratio stays exact.
/// From act-mandy 4a3b82255 (Darner b5efc9e3).
fn phase_count(render: u32, display: u32) -> i32 {
    let phases = (8 * u128::from(display).pow(2)).div_ceil(u128::from(render).pow(2));
    i32::try_from(phases).unwrap_or(i32::MAX)
}

const RR_MIN_PHASES: i32 = 32;
const LEGACY_MIN_PHASES: i32 = 8;

/// Computes the Halton jitter phase count with a 32-phase floor for DLSS Ray
/// Reconstruction (ported from LMB v0.8.1). `LARP_DLSS_JITTER_32=0|off|false`
/// restores the 8-phase floor.
#[doc(hidden)]
pub fn jitter_phase_count_for(render: u32, display: u32, dlss_active: bool, rr: bool) -> i32 {
    jitter_phase_count_with(render, display, dlss_active, jitter_32_override().unwrap_or(rr))
}

fn jitter_phase_count_with(render: u32, display: u32, dlss: bool, floor_32: bool) -> i32 {
    let ratio = display as f32 / render.max(1) as f32;
    let area = 8.0f32 * ratio * ratio;
    if !dlss {
        return (area as i32).max(LEGACY_MIN_PHASES);
    }
    let min_phases = if floor_32 { RR_MIN_PHASES } else { LEGACY_MIN_PHASES };
    (area.ceil() as i32).max(min_phases)
}

fn jitter_32_override() -> Option<bool> {
    static ASKED: OnceLock<Option<bool>> = OnceLock::new();
    *ASKED.get_or_init(|| parse_jitter_32(std::env::var("LARP_DLSS_JITTER_32").ok().as_deref()))
}

fn parse_jitter_32(value: Option<&str>) -> Option<bool> {
    match value?.trim().to_ascii_lowercase().as_str() {
        "1" | "on" | "true" => Some(true),
        "0" | "off" | "false" => Some(false),
        _ => None,
    }
}

/// Official Streamline RR exposure contract (ported from LMB v0.8.1):
/// returns `(set_dlss_auto_exposure_flag, bind_exposure_texture)`.
/// For DLSS-RR (`rr == true`), never sets `DLSS_AUTO_EXPOSURE` (`0x40`); binds
/// `ExposureTexture` when provided and passes `NULL` when absent so RR2
/// internal auto-exposure operates without conflicting flags.
#[doc(hidden)]
pub fn resolve_exposure_contract(
    rr: bool,
    ctx_auto_exposure: bool,
    exposure_given: bool,
    sr_auto_exposure: bool,
) -> (bool, bool) {
    if rr {
        (false, exposure_given)
    } else {
        let auto_exp = ctx_auto_exposure || !exposure_given || sr_auto_exposure;
        let bind_tex = exposure_given && !sr_auto_exposure;
        (auto_exp, bind_tex)
    }
}

/// When the title's reactive/transparency masks reach `DLSS.Input.Bias.Current.Color.Mask`
/// (DLSS Programming Guide §3.15: Preset F only, not for the latest models).
/// Decoupled from RR's `LARP_DLSS_RR_MASK` (ported from LMB v0.8.1).
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReactiveMode {
    Off,
    PresetF,
    Force,
}

impl ReactiveMode {
    /// Whether the bias mask is bound on an SR (`rr == false`) or RR evaluation whose SR preset is `sr_preset`.
    #[doc(hidden)]
    pub fn binds(self, rr: bool, sr_preset: u32) -> bool {
        match self {
            Self::Off => false,
            Self::PresetF => !rr && sr_preset == PRESET_F,
            Self::Force => true,
        }
    }
}

/// `LARP_DLSS_REACTIVE`: unset/empty/`0`/`off`/`false` -> [`ReactiveMode::Off`], `1`/`on`/`true`/`yes`
/// -> [`ReactiveMode::PresetF`], `force`/`all` -> [`ReactiveMode::Force`] on any preset for A/B tests.
#[doc(hidden)]
pub fn parse_reactive_env(value: Option<&str>) -> ReactiveMode {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("1" | "on" | "true" | "yes") => ReactiveMode::PresetF,
        Some("force" | "all") => ReactiveMode::Force,
        _ => ReactiveMode::Off,
    }
}

/// Returns the live opt-in DLSS SR reactive mask mode (`LARP_DLSS_REACTIVE`, default `Off`).
pub fn reactive_mode() -> ReactiveMode {
    static MODE: OnceLock<ReactiveMode> = OnceLock::new();
    *MODE.get_or_init(|| {
        let raw = std::env::var("LARP_DLSS_REACTIVE").ok();
        let mode = parse_reactive_env(raw.as_deref());
        tracing::info!(?mode, "DLSS: title reactive + transparency masks as DLSS current-color bias (LARP_DLSS_REACTIVE)");
        mode
    })
}

/// DLSS Ray Reconstruction current-color bias / responsivity mask mode (`LARP_DLSS_RR_MASK`).
/// Ported from LMB v0.8.1.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RrMaskMode {
    /// Default: continuous `[0, 1]` `R8_UNORM` mask (`max(title_mask, firefly)`) -> `DLSS.Input.Bias.Current.Color.Mask`.
    Bias,
    /// Continuous `[-1, 1]` `R16_FLOAT` mask -> `DLSSD.ResponsivityMask`.
    Responsivity,
    /// Disabled (`NULL` for both RR mask parameters).
    Off,
}

#[doc(hidden)]
pub fn parse_rr_mask_env(value: Option<&str>) -> RrMaskMode {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("0" | "off" | "false" | "none") => RrMaskMode::Off,
        Some("responsivity" | "resp" | "r16f") => RrMaskMode::Responsivity,
        _ => RrMaskMode::Bias,
    }
}

static RR_MASK_MODE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
static RR_MASK_INIT: std::sync::Once = std::sync::Once::new();

fn rr_mask_to_u8(mode: RrMaskMode) -> u8 {
    match mode {
        RrMaskMode::Bias => 0,
        RrMaskMode::Responsivity => 1,
        RrMaskMode::Off => 2,
    }
}

fn rr_mask_from_u8(raw: u8) -> RrMaskMode {
    match raw {
        1 => RrMaskMode::Responsivity,
        2 => RrMaskMode::Off,
        _ => RrMaskMode::Bias,
    }
}

fn ensure_rr_mask_init() {
    RR_MASK_INIT.call_once(|| {
        let raw = std::env::var("LARP_DLSS_RR_MASK").ok();
        let mode = parse_rr_mask_env(raw.as_deref());
        tracing::info!(?mode, "DLSS Ray Reconstruction: bias/responsivity mask mode (LARP_DLSS_RR_MASK)");
        RR_MASK_MODE.store(rr_mask_to_u8(mode), Relaxed);
    });
}

/// Returns the live DLSS Ray Reconstruction mask mode (`LARP_DLSS_RR_MASK`, default `Bias`).
pub fn rr_mask_mode() -> RrMaskMode {
    ensure_rr_mask_init();
    rr_mask_from_u8(RR_MASK_MODE.load(Relaxed))
}

/// `LARP_RR_SANITIZE_COLOR` (default `1` / ON): sanitizes `InColor` (`!isfinite(c) || c < 0 -> 0`, `min(c, 65000.0)`)
/// before DLSS-RR evaluation so NaN/Inf/negative HDR values cannot poison denoiser history.
#[doc(hidden)]
pub fn parse_rr_sanitize_color_env(value: Option<&str>) -> bool {
    !matches!(
        value.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("0" | "off" | "false" | "no")
    )
}

fn rr_sanitize_color() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = parse_rr_sanitize_color_env(std::env::var("LARP_RR_SANITIZE_COLOR").ok().as_deref());
        if !on {
            tracing::info!("DLSS Ray Reconstruction: InColor NaN/Inf sanitization disabled (LARP_RR_SANITIZE_COLOR=0)");
        }
        on
    })
}

/// Routes the RR mask pointer to `(DLSS.Input.Bias.Current.Color.Mask, DLSSD.ResponsivityMask)`
/// according to `mode` (mutually exclusive: `Bias` uses `R8_UNORM`, `Responsivity` uses `R16_FLOAT`).
#[doc(hidden)]
pub fn rr_mask_binding(mode: RrMaskMode, mask_ptr: *mut c_void) -> (*mut c_void, *mut c_void) {
    match mode {
        RrMaskMode::Bias => (mask_ptr, std::ptr::null_mut()),
        RrMaskMode::Responsivity => (std::ptr::null_mut(), mask_ptr),
        RrMaskMode::Off => (std::ptr::null_mut(), std::ptr::null_mut()),
    }
}

const MASK_READ: u32 = 0x40; // D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE
#[doc(hidden)]
pub const REACTIVE_MASK_OFFSET: usize = 0xD8;
const MASK_STATE: usize = REACTIVE_MASK_OFFSET + 0x28;
const _: () = assert!(MASK_STATE == 0x100);
#[doc(hidden)]
pub const TRANSPARENCY_AND_COMPOSITION_OFFSET: usize = 0x108;
const TRANSPARENCY_MASK_STATE: usize = TRANSPARENCY_AND_COMPOSITION_OFFSET + 0x28;
const _: () = assert!(TRANSPARENCY_MASK_STATE == 0x130);

fn ffx_texture_legacy_state(state: u32) -> Option<u32> {
    const STATE_UAV: u32 = 1 << 1;
    const STATE_CS_READ: u32 = 1 << 2;
    const STATE_PS_CS_READ: u32 = (1 << 3) | (1 << 2);
    const READS: u32 = STATE_PS_CS_READ | (1 << 4);
    const SINGLE: u32 = (1 << 0) | STATE_UAV | (1 << 5) | (1 << 8) | (1 << 9);
    let readable = state != 0 && state & !READS == 0;
    if !(readable || (state.is_power_of_two() && state & SINGLE != 0)) {
        return None;
    }
    const MAP: [(u32, u32); 9] = [
        (STATE_UAV, 0x8),
        (STATE_CS_READ, 0x40),
        (1 << 3, 0x80),
        (1 << 4, 0x800),
        (1 << 5, 0x400),
        (1 << 6, 0x200),
        (1 << 8, 0x4),
        (1 << 9, 0x10),
        (1 << 0, 0),
    ];
    Some(MAP.iter().filter(|(bit, _)| state & bit != 0).fold(0, |s, (_, legacy)| s | legacy))
}

struct RestoreMask<F: Fn(u32, u32)> {
    transition: F,
    before: u32,
}

impl<F: Fn(u32, u32)> Drop for RestoreMask<F> {
    fn drop(&mut self) {
        (self.transition)(MASK_READ, self.before);
    }
}

fn reactive_input<T, F: Fn(u32, u32)>(
    state: Option<u32>,
    placed_alias: bool,
    transition: F,
    input: impl FnOnce() -> Option<T>,
) -> (Option<T>, Option<RestoreMask<F>>) {
    let Some(state) = state else { return (None, None) };
    let Some(before) = ffx_texture_legacy_state(state) else {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!(
                state = format_args!("{state:#x}"),
                "DLSS: skipping title reactive mask with unsupported texture state (said once)"
            );
        }
        return (None, None);
    };
    let restore = (!placed_alias && before & MASK_READ == 0).then(|| {
        transition(before, MASK_READ);
        RestoreMask { transition, before }
    });
    match input() {
        Some(resource) => (Some(resource), restore),
        None => (None, None),
    }
}

struct RestoreGuideBarriers<'a> {
    list: &'a crate::host::HostList,
    back: Vec<crate::barriers::Texture>,
}

impl Drop for RestoreGuideBarriers<'_> {
    fn drop(&mut self) {
        if !self.back.is_empty() {
            crate::barriers::record_textures7(&self.list.list7, &self.back);
        }
    }
}

const GUIDE_SAMPLED_SUB: [u32; 6] = [0, 0, 0, 0, 0, 0];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct GuideUndefined {
    slot: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct GuideStep {
    at: usize,
    before: u32,
}

fn plan_guide_steps(guides: &[Option<(usize, bool, Option<u32>)>]) -> Result<Vec<GuideStep>, GuideUndefined> {
    let mut steps: Vec<GuideStep> = Vec::with_capacity(guides.len());
    let mut seen: Vec<usize> = Vec::with_capacity(guides.len());
    for (at, guide) in guides.iter().enumerate() {
        let Some((resource, placed_alias, layout)) = *guide else { continue };
        if placed_alias {
            continue;
        }
        let Some(before) = layout else { continue };
        if before == crate::barriers::LAYOUT_UNDEFINED {
            return Err(GuideUndefined { slot: at });
        }
        if seen.contains(&resource) {
            continue;
        }
        seen.push(resource);
        steps.push(GuideStep { at, before });
    }
    Ok(steps)
}

#[derive(Default)]
struct GuidePlan {
    textures: Vec<(ID3D12Resource, u32)>,
}

fn plan_rr_guides(list: &crate::host::HostList, targets: [This; 3]) -> Result<GuidePlan, GuideUndefined> {
    crate::gbuffer::guides_planned();
    let copies = targets.map(|target| {
        if target.is_null() {
            return None;
        }
        let placed_alias = crate::resource::alias_of(target).is_some();
        let copy = crate::resource::host_copy(target)?;
        let layout = list.guide_layout_of_now(&copy, 0);
        Some((copy, placed_alias, layout))
    });
    let keys = copies
        .each_ref()
        .map(|c| c.as_ref().map(|(copy, alias, layout)| (copy.texture.as_raw() as usize, *alias, *layout)));
    let steps = plan_guide_steps(&keys).inspect_err(|undefined| {
        static SEEN: AtomicU64 = AtomicU64::new(0);
        let seen = SEEN.fetch_add(1, Relaxed);
        if seen < 8 || seen.is_power_of_two() {
            let (placed_alias, pooled, layout) = copies[undefined.slot]
                .as_ref()
                .map_or((false, false, None), |(copy, alias, layout)| (*alias, copy.pooled(), *layout));
            tracing::warn!(
                slot = undefined.slot,
                placed_alias,
                pooled,
                ?layout,
                seen = seen + 1,
                "DLSS Ray Reconstruction: guide (0 albedo, 1 normals, 2 specular) has no defined layout"
            );
        }
    })?;
    let textures = steps
        .into_iter()
        .filter_map(|step| copies[step.at].as_ref().map(|(copy, _, _)| (copy.texture.clone(), step.before)))
        .collect();
    Ok(GuidePlan { textures })
}

fn guide_barriers(plan: &GuidePlan) -> (Vec<crate::barriers::Texture>, Vec<crate::barriers::Texture>) {
    plan.textures
        .iter()
        .map(|(texture, before)| {
            let [enter, leave] =
                crate::barriers::around(texture, GUIDE_SAMPLED_SUB, *before, crate::barriers::ACCESS_SHADER_RESOURCE);
            (enter, leave)
        })
        .unzip()
}

fn transition_rr_guides<'a>(list: &'a crate::host::HostList, plan: &GuidePlan) -> RestoreGuideBarriers<'a> {
    crate::barriers::flush(list);
    let (to, back) = guide_barriers(plan);
    if !to.is_empty() {
        list.mark_work();
        crate::barriers::record_textures7(&list.list7, &to);
    }
    RestoreGuideBarriers { list, back }
}

fn once_unknown(call: &str, kind: u64) {
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Relaxed) {
        tracing::warn!(call, kind = format_args!("{kind:#x}"), "DLSS: a FidelityFX description of a kind not answered (said once)");
    }
}

fn once_failed(what: &str, result: u32) {
    FAILED.fetch_add(1, Relaxed);
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Relaxed) {
        tracing::error!(
            what,
            result = format_args!("{result:#x}"),
            "DLSS: a call failed; the title's upscaled picture is not written (said once; counted)"
        );
    }
}

/// The perf-quality value for a render-to-output ratio. A size on the
/// title's grid ([`GRID`]) lies a little to either side of its mode's
/// ratio. Ultra Quality (0.77) is told as MaxQuality: NGX has a value for
/// UltraQuality (4) but refuses to make a feature with it (0xBAD00010, for
/// DLSS and Ray Reconstruction alike), and takes any render size up to the
/// output's under MaxQuality.
fn perf_quality(ratio: f32) -> i32 {
    match ratio {
        r if r >= NATIVE => 5, // DLAA
        r if r >= 0.65 => 2,  // MaxQuality (0.667; Ultra Quality's 0.77 too)
        r if r >= 0.57 => 1,  // Balanced (0.58)
        r if r >= 0.49 => 0,  // MaxPerf (0.5)
        _ => 3,               // UltraPerformance (0.333)
    }
}

/// Makes a feature on `list` for a render size up to `render` and an output
/// of `output`.
fn make_feature(
    ngx: &Ngx,
    ctx: &Context,
    list: *mut c_void,
    render: [u32; 2],
    output: [u32; 2],
    auto_exposure: bool,
    rr: bool,
) -> Option<Feature> {
    let _zone = larp_tracy::zone!("upscaler: make the feature");
    let mut params = std::ptr::null_mut();
    // SAFETY: the export; it writes the map's pointer.
    let result = unsafe { (ngx.allocate)(&mut params) };
    if !succeeded(result) || params.is_null() {
        once_failed("allocating a parameter map", result);
        return None;
    }
    let map = Map { params, layout: ngx.layout };
    let quality = perf_quality(render[0] as f32 / output[0].max(1) as f32);
    let mut flags = 0;
    if ctx.flags & FFX_HDR != 0 {
        flags |= DLSS_IS_HDR;
    }
    if ctx.flags & FFX_DISPLAY_RESOLUTION_MV == 0 {
        flags |= DLSS_MV_LOW_RES;
    }
    if ctx.flags & FFX_MV_JITTERED != 0 {
        flags |= DLSS_MV_JITTERED;
    }
    if ctx.flags & FFX_DEPTH_INVERTED != 0 {
        flags |= DLSS_DEPTH_INVERTED;
    }
    if auto_exposure {
        flags |= DLSS_AUTO_EXPOSURE;
    }
    map.set_u32(c"CreationNodeMask", 1);
    map.set_u32(c"VisibilityNodeMask", 1);
    map.set_u32(c"Width", render[0]);
    map.set_u32(c"Height", render[1]);
    map.set_u32(c"OutWidth", output[0]);
    map.set_u32(c"OutHeight", output[1]);
    map.set_i32(c"PerfQualityValue", quality);
    map.set_i32(c"DLSS.Feature.Create.Flags", flags);
    map.set_i32(c"DLSS.Enable.Output.Subrects", 0);
    map.set_i32(c"FreeMemOnReleaseFeature", 1);
    let driver_version = crate::host::host().and_then(|h| h.nvidia_driver_version());
    let preset = if rr {
        let (effective_rr_preset, rr_downgraded) = rr_render_preset_for_driver(ngx.rr_preset, driver_version);
        if rr_downgraded {
            let drv = driver_version.unwrap_or(0);
            tracing::info!(
                driver_version = format_args!("{}.{:02}", drv / 100, drv % 100),
                requested = %preset_name(ngx.rr_preset),
                effective = %preset_name(effective_rr_preset),
                "DLSS Ray Reconstruction: Preset F (RR2) requires NVIDIA driver >= 580.00; downgrading to Preset E"
            );
        }
        // `NGX_D3D12_CREATE_DLSSD_EXT` (`nvsdk_ngx_helpers_dlssd_d3d.h`):
        // denoising on, roughness in the normals' alpha, the title's depth
        // as the card wrote it.
        map.set_i32(c"DLSS.Denoise.Mode", 1);
        map.set_u32(c"DLSS.Roughness.Mode", 1);
        map.set_u32(c"DLSS.Use.HW.Depth", 1);
        for (hint, value) in rr_preset_hints(effective_rr_preset) {
            map.set_u32(hint, value);
        }
        effective_rr_preset
    } else {
        let hints = [
            c"DLSS.Hint.Render.Preset.DLAA",
            c"DLSS.Hint.Render.Preset.Quality",
            c"DLSS.Hint.Render.Preset.Balanced",
            c"DLSS.Hint.Render.Preset.Performance",
            c"DLSS.Hint.Render.Preset.UltraPerformance",
            c"DLSS.Hint.Render.Preset.UltraQuality",
        ];
        for hint in hints {
            map.set_u32(hint, ngx.preset);
        }
        ngx.preset
    };
    let mut handle = std::ptr::null_mut();
    // (What the feature takes of the card is in no pool of the account:
    // the system's figures around its making say it.)
    let memory = |when| {
        if let Some(host) = crate::host::host() {
            host.log_video_memory(when);
        }
    };
    memory("right before the DLSS feature is made");
    // SAFETY: an open host list, a map of the core's and its out pointer.
    let feature = if rr { NGX_FEATURE_RAY_RECONSTRUCTION } else { NGX_FEATURE_SUPER_SAMPLING };
    let result = unsafe { (ngx.create)(list, feature, params, &mut handle) };
    memory("right after the DLSS feature is made");
    if !succeeded(result) || handle.is_null() {
        // SAFETY: a map from `allocate`.
        unsafe { (ngx.destroy)(params) };
        once_failed("creating the feature", result);
        return None;
    }
    CREATED.fetch_add(1, Relaxed);
    tracing::info!(
        render = format_args!("{}x{}", render[0], render[1]),
        output = format_args!("{}x{}", output[0], output[1]),
        perf_quality = quality,
        preset = preset_name(preset),
        flags = format_args!("{flags:#x}"),
        ray_reconstruction = rr,
        "DLSS: feature made"
    );
    Some(Feature {
        handle: handle as usize,
        params: params as usize,
        render,
        output,
        auto_exposure,
        rr,
        camera: Mutex::new([[[0.0; 4]; 4]; 2]),
    })
}

/// A title resource's host copy, made readable as a draw's shader view is
/// (`draw.rs` `readable`): the title hands its upscaler inputs in a layout
/// shaders read them in.
fn input(list: &crate::host::HostList, resource: This) -> Option<*mut c_void> {
    input_resource(list, resource).map(ID3D12Resource::as_raw)
}

/// As [`input`], the host copy itself (for [`crate::fsr`]).
pub(crate) fn input_resource<'a>(list: &crate::host::HostList, resource: This) -> Option<&'a ID3D12Resource> {
    const NON_PIXEL_SHADER_RESOURCE: u32 = 0x40;
    if resource.is_null() {
        return None;
    }
    let aliased = crate::resource::alias_of(resource).is_some_and(|source| crate::texture::alias(list, resource, source));
    #[cfg(feature = "diagnostics")]
    if !aliased
        && let Some(t) = crate::resource::host_resource(resource)
        && crate::texture::title_written(t)
    {
        crate::texture::used(resource);
    }
    #[cfg(not(feature = "diagnostics"))]
    let _ = aliased;
    crate::list::uses(list, resource, NON_PIXEL_SHADER_RESOURCE);
    crate::resource::host_resource(resource)
}

/// The output's host copy: the title hands its upscaler an output in the
/// unordered access layout.
fn output(list: &crate::host::HostList, resource: This) -> Option<*mut c_void> {
    output_resource(list, resource).map(ID3D12Resource::as_raw)
}

/// As [`output`], the host copy itself (for [`crate::fsr`]).
pub(crate) fn output_resource<'a>(list: &crate::host::HostList, resource: This) -> Option<&'a ID3D12Resource> {
    const UNORDERED_ACCESS: u32 = 0x8;
    if resource.is_null() {
        return None;
    }
    crate::list::uses(list, resource, UNORDERED_ACCESS);
    crate::resource::host_resource(resource)
}

/// `ffxDispatch(context, description)`: on an FSR context the runtime's
/// dispatch ([`crate::fsr::dispatch`]), else DLSS evaluated where the
/// title's list stands.
pub extern "system" fn dispatch(context: *mut *mut c_void, desc: *const u8) -> u32 {
    let _zone = larp_tracy::zone!("upscaler: evaluate");
    if context.is_null() || desc.is_null() {
        return FFX_PARAMETER;
    }
    if header_type(desc) != DISPATCH_UPSCALE {
        once_unknown("dispatch", header_type(desc));
        return FFX_UNKNOWN_DESCTYPE;
    }
    // SAFETY: the title's slot, holding what `create_context` wrote.
    let ctx = unsafe { context.read() };
    if ctx.is_null() {
        return FFX_PARAMETER;
    }
    // SAFETY: made by `create_context`, alive until the title destroys it.
    let ctx = unsafe { &*ctx.cast::<Context>() };
    let dispatch_no = ctx.dispatches.fetch_add(1, Relaxed) + 1;
    let title_list = read::<usize>(desc, 0x10) as This;
    // `FfxApiResource`: the resource first, 0x30 bytes each.
    let resource = |offset: usize| read::<usize>(desc, offset) as This;
    let (color, depth, vectors, exposure, out) =
        (resource(0x18), resource(0x48), resource(0x78), resource(0xA8), resource(0x138));
    let rr_mask_mode = rr_mask_mode();
    let rr_masks_enabled = ctx.fsr.is_none() && ctx.rr && rr_mask_mode != RrMaskMode::Off;
    let sr_reactive_enabled =
        ctx.fsr.is_none() && NGX.get().is_some_and(|n| reactive_mode().binds(false, n.preset));
    let any_masks_enabled = rr_masks_enabled || sr_reactive_enabled;
    let reactive = if any_masks_enabled { resource(REACTIVE_MASK_OFFSET) } else { std::ptr::null_mut() };
    let reactive_state: u32 = read(desc, MASK_STATE);
    let raw_transparency = if any_masks_enabled {
        resource(TRANSPARENCY_AND_COMPOSITION_OFFSET)
    } else {
        std::ptr::null_mut()
    };
    let transparency = if raw_transparency == reactive { std::ptr::null_mut() } else { raw_transparency };
    let transparency_state: u32 = read(desc, TRANSPARENCY_MASK_STATE);
    let mut title_jitter: [f32; 2] = [read(desc, 0x168), read(desc, 0x16C)];
    for j in &mut title_jitter {
        if !j.is_finite() {
            *j = 0.0;
        }
    }
    let mut jitter = title_jitter;
    if ctx.fsr.is_none() && NGX.get().is_some_and(|ngx| ngx.negate_jitter) {
        jitter = [-jitter[0], -jitter[1]];
    }
    let scale: [f32; 2] = [read(desc, 0x170), read(desc, 0x174)];
    let render: [u32; 2] = [read(desc, 0x178), read(desc, 0x17C)];
    let upscale: [u32; 2] = [read(desc, 0x180), read(desc, 0x184)];
    let frame_ms: f32 = read(desc, 0x190);
    let pre_exposure: f32 = read(desc, 0x194);
    let title_reset = read::<u8>(desc, 0x198) != 0;
    let dispatch_flags: u32 = read(desc, 0x1AC);
    if dispatch_flags != 0 && ctx.fsr.is_none() {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!(flags = format_args!("{dispatch_flags:#x}"), "DLSS: a dispatch has FidelityFX flags DLSS has no input for (said once)");
        }
    }
    // The raw-reflection chain's frame decision (ported from LMB v0.8.1): `raw_exit`
    // reports the evaluate's outcome exactly once on any path out of this dispatch.
    let boot_raw = if ctx.rr && ctx.fsr.is_none() {
        crate::rrraw::state::boot_frame()
    } else {
        None
    };
    let raw_eval = if boot_raw.is_some() {
        crate::rrraw::state::Eval::STOCK
    } else {
        crate::rrraw::begin_eval(ctx.fsr.is_none())
    };
    let surface_key = boot_raw
        .filter(|frame| frame.token.knobs.guides)
        .and_then(crate::rrraw::guides::surfaces::capture_key_for);
    let raw_route = boot_raw.is_some() || raw_eval.raw;
    let mut raw_exit = RawExit::new(raw_eval != crate::rrraw::state::Eval::STOCK, crate::rrraw::evaluated);
    raw_exit.boot = boot_raw;
    let raw_reset = boot_raw.is_some() && crate::rrraw::state::boot_eval_reset();
    let reset = title_reset || raw_eval.reset || raw_reset;
    for (i, v) in render.iter().chain(&upscale).enumerate() {
        SIZES[i].store(*v, Relaxed);
    }
    record_dispatched_sizes(render, upscale);
    {
        let mut j = JITTER.lock().unwrap_or_else(|e| e.into_inner());
        let j = j.get_or_insert([f32::MAX, f32::MIN, f32::MAX, f32::MIN]);
        *j = [j[0].min(jitter[0]), j[1].max(jitter[0]), j[2].min(jitter[1]), j[3].max(jitter[1])];
    }
    {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::debug!(
                render = format_args!("{}x{}", render[0], render[1]),
                upscale = format_args!("{}x{}", upscale[0], upscale[1]),
                jitter = format_args!("{} {}", jitter[0], jitter[1]),
                motion_scale = format_args!("{} {}", scale[0], scale[1]),
                frame_ms,
                pre_exposure,
                reset,
                exposure_given = !exposure.is_null(),
                upscaler = if ctx.fsr.is_some() { "FSR" } else { "DLSS" },
                "upscaler: the title's first upscaler dispatch"
            );
        }
    }
    #[cfg(feature = "diagnostics")]
    asked(
        Asked {
            resources: [color, depth, vectors, exposure, out].map(|r| r as usize),
            sizes: [render[0], render[1], upscale[0], upscale[1]],
            reset,
            sound: [pre_exposure.is_finite() && pre_exposure > 0.0, frame_ms.is_finite() && frame_ms > 0.0],
        },
        pre_exposure,
        frame_ms,
    );
    if let Some(fsr) = &ctx.fsr {
        return crate::fsr::dispatch(fsr, ctx.flags, desc, title_list);
    }
    let Some(ngx) = NGX.get() else { return FFX_ERROR };
    // `LARP_DLSS_PAUSE_RESET`: history older than a pause or a loading screen is dropped.
    let reset = reset || pause_reset_due();
    let mut code = FFX_ERROR;
    let mut ran = false;
    let (title_color, title_depth, title_vectors) = (color, depth, vectors);
    let planes: [f32; 2] = [read(desc, 0x19C), read(desc, 0x1A0)];
    let fov: f32 = read(desc, 0x1A4);
    let depth_inverted = ctx.flags & FFX_DEPTH_INVERTED != 0;
    crate::list::with_state(title_list, |list, state| {
        ran = true;
        let found = (input(list, color), input(list, depth), input(list, vectors), output(list, out));
        let (Some(color), Some(depth), Some(vectors), Some(out)) = found else {
            SKIPPED.fetch_add(1, Relaxed);
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Relaxed) {
                tracing::warn!(
                    colour = found.0.is_some(),
                    depth = found.1.is_some(),
                    motion_vectors = found.2.is_some(),
                    output = found.3.is_some(),
                    "DLSS: a dispatch recorded nothing; a resource the title named has no host copy (false), and the \
                     output keeps what it had (said once; counted)"
                );
            }
            return;
        };
        let exposure = input(list, exposure);
        if exposure.is_none() {
            NO_EXPOSURE.fetch_add(1, Relaxed);
        }
        list.mark_work();
        if reset {
            crate::rrhit::clear_camera();
            clear_rr_camera();
            // Drop any stale hit-distance snapshot across a scene cut if not captured this frame.
            if !crate::rrhit::has_fresh() {
                crate::rrhit::invalidate();
            }
        }
        let raw_depth = boot_raw.and_then(|_| input_resource(list, title_depth));
        let trace_camera = boot_raw.zip(raw_depth).and_then(|(frame, depth)| {
            crate::rrraw::boot_trace_camera(frame, depth, render, title_jitter)
        });
        let raw_matrices = boot_raw.map(|_| {
            let mut hint = None;
            let mut viewport_matrices = || {
                *hint.get_or_insert_with(|| crate::dlssfg::camera_matrices(planes, fov, depth_inverted))
            };
            trace_camera
                .and_then(|camera| {
                    note_raw_camera_origin(&camera, || viewport_matrices().map(|matrices| matrices[0]));
                    raw_trace_camera_matrices(camera, render, planes, fov, depth_inverted)
                })
                .or_else(viewport_matrices)
                .ok_or(RR_NO_CAMERA)
        });
        let raw = list.list.as_raw();
        let wanted_render = feature_render(ctx.max_render, render, upscale, dlss_input_guards());
        // Ray reconstruction where its guides and the title's camera are
        // there, else Super Resolution. A change of kind is a feature made
        // anew: its history starts over (the camera came or went). A short
        // miss while the RR feature still answers holds the last RR picture
        // instead of making Super Resolution (`LARP_RR_HOLD_FRAMES`).
        let rr_inputs = ctx.rr.then(|| {
            rr_inputs(
                [render, upscale],
                planes,
                fov,
                depth_inverted,
                title_vectors as usize,
                title_depth as usize,
                raw_matrices,
            )
        });
        if ctx.rr && rr_inputs.as_ref().is_some_and(|r| r.is_err()) {
            let feature_is_rr = ctx
                .feature
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
                .is_some_and(|f| f.rr);
            let last_rr = ctx.last_rr.load(Relaxed);
            if hold_rr_miss(
                rr_hold_frames(),
                last_rr,
                dispatch_no,
                ctx.last_rr_out.load(Relaxed) == out as usize,
                crate::rrdecode::ready(),
                !feature_is_rr,
            ) {
                ctx.hold_reset.store(true, Relaxed);
                let held = RR_HELD.fetch_add(1, Relaxed) + 1;
                if held <= 5 || held.is_multiple_of(100) {
                    tracing::info!(
                        held,
                        since_rr = dispatch_no.saturating_sub(last_rr),
                        "DLSS: Ray Reconstruction missed this frame; the last picture held instead of making DLSS Super Resolution"
                    );
                }
                code = FFX_OK;
                return;
            }
        }
        if let Some(inputs) = &rr_inputs {
            let why = inputs.as_ref().err().copied();
            let seen = if why.is_some() {
                crate::gbuffer::last_seen().map(|(size, frame)| {
                    (size, crate::frame::current().saturating_sub(frame))
                })
            } else {
                None
            };
            rr_fell_back(why, render, seen);
        }
        let rr_inputs = rr_inputs.and_then(Result::ok);
        let rr = rr_inputs.is_some();
        // The feature for these sizes, made on this list if it is not yet.
        // NGX's creation records into the list (`make_feature`), failed or
        // not: the list's state is NGX's from then on.
        let mut made_here = false;
        let (feature, old) = {
            let mut slot = ctx.feature.lock().unwrap_or_else(|e| e.into_inner());
            let (auto_exposure, _) = resolve_exposure_contract(
                rr,
                ctx.flags & FFX_AUTO_EXPOSURE != 0,
                exposure.is_some(),
                false,
            );
            let fits = slot.as_ref().is_some_and(|f| {
                f.output == upscale
                    && feature_size_fits(rr, f.render, if rr { wanted_render } else { render })
                    && (f.auto_exposure || !auto_exposure)
                    && f.rr == rr
            });
            let asked = (wanted_render, upscale, auto_exposure, rr);
            let mut refused = ctx.refused.lock().unwrap_or_else(|e| e.into_inner());
            if fits {
                (slot.clone(), None)
            } else if *refused == Some(asked) {
                (None, slot.take())
            } else {
                // Under LARP_DLSS_SR_IDLE_RELEASE / LARP_LOW_MEMORY on tight or pressed cards,
                // release the idle SR feature before creating RR so both scratch heaps never overlap.
                let displaced_sr = if rr && slot.as_ref().is_some_and(|f| !f.rr) {
                    let mib = dedicated_mib();
                    let tight = vram_tight_for(render, upscale, mib);
                    let room = sr_room_now(render, upscale, mib);
                    if should_release_sr_before_rr_create(sr_idle_release_on(), room, tight) {
                        slot.take().inspect(|old_sr| {
                            tracing::info!(
                                ?room,
                                tight,
                                dedicated_mib = mib,
                                sr_render = format_args!("{}x{}", old_sr.render[0], old_sr.render[1]),
                                rr_render = format_args!("{}x{}", wanted_render[0], wanted_render[1]),
                                "DLSS: releasing idle Super Resolution feature before creating Ray Reconstruction (LARP_DLSS_SR_IDLE_RELEASE / LARP_LOW_MEMORY)"
                            );
                        })
                    } else {
                        None
                    }
                } else {
                    None
                };
                if let Some(old_sr) = displaced_sr {
                    if ngx_release_async_on() {
                        crate::host::retire(old_sr);
                    } else {
                        drop(old_sr);
                    }
                }
                made_here = true;
                let made = {
                    let _held = lock();
                    make_feature(ngx, ctx, raw, wanted_render, upscale, auto_exposure, rr)
                };
                *refused = made.is_none().then_some(asked);
                let feature = made.map(Arc::new);
                let old = std::mem::replace(&mut *slot, feature.clone());
                (feature, old)
            }
        };
        // The context's share of a feature replaced goes outside the lock:
        // retired past in-flight lists with the async teardown, else dropped
        // at once as before.
        if ngx_release_async_on() {
            if let Some(old) = old {
                crate::host::retire(old);
            }
        } else {
            drop(old);
        }
        let Some(feature) = feature else {
            if rr {
                if raw_route {
                    raw_rr_failed("its feature could not be made", None);
                } else {
                    // Super Resolution from the next frame on, not no picture.
                    rr_broke("its feature could not be made");
                }
            }
            // Tequila v0.5.0: a refused or failed RR feature leaves no guide
            // targets resident; lists that decoded them keep their own share.
            if ctx.rr {
                crate::rrdecode::release_unused_targets();
            }
            if made_here {
                // A failed creation may have set heaps, a root signature or
                // a pipeline of NGX's: the title's next draw sets its own.
                state.after_foreign(list);
            }
            return;
        };
        if !feature.rr {
            crate::rrdecode::release_unused_targets();
        }
        // A held miss leaves the picture untouched, and a freshly made RR
        // feature starts with no history of its own (`LARP_RR_FEATURE_RESET`,
        // Vertex 3.1.2 G3): both ask this evaluation to reset RR history.
        let held_reset = rr && ctx.hold_reset.swap(false, Relaxed);
        let eval_reset = eval_reset_for(reset, rr, held_reset, made_here, rr_feature_reset_on());
        let safe_scale = sanitize_mv_scale(scale);
        let motion_scale_uv = [
            safe_scale[0] / render[0].max(1) as f32,
            safe_scale[1] / render[1].max(1) as f32,
        ];
        // Prepare RR reactive/bias mask + HDR firefly sanitization (or SR reactive mask when
        // `LARP_DLSS_REACTIVE` is enabled) BEFORE `rr_guides` so mask barriers flush cleanly.
        let sr_reactive_bind = !rr && reactive_mode().binds(false, ngx.preset);
        let rr_mask_fmt = if rr {
            match rr_mask_mode {
                RrMaskMode::Bias => Some(mask_combine::RrMaskFormat::BiasR8Unorm),
                RrMaskMode::Responsivity => Some(mask_combine::RrMaskFormat::ResponsivityR16Float),
                RrMaskMode::Off => None,
            }
        } else {
            None
        };
        let want_title_masks = rr_mask_fmt.is_some() || sr_reactive_bind;
        let reactive_valid = (want_title_masks
            && !reactive.is_null()
            && crate::resource::host_side(reactive).is_some())
        .then_some(reactive_state);
        let reactive_alias = reactive_valid.and_then(|_| crate::resource::alias_of(reactive));
        let (reactive_tex, _restore_reactive) = reactive_input(
            reactive_valid,
            reactive_alias.is_some(),
            |from, to| crate::barriers::title_transition(list, reactive as usize, u32::MAX, from, to),
            || input_resource(list, reactive),
        );
        let transparency_valid = (want_title_masks
            && !transparency.is_null()
            && crate::resource::host_side(transparency).is_some())
        .then_some(transparency_state);
        let transparency_alias = transparency_valid.and_then(|_| crate::resource::alias_of(transparency));
        let (transparency_tex, _restore_transparency) = reactive_input(
            transparency_valid,
            transparency_alias.is_some(),
            |from, to| crate::barriers::title_transition(list, transparency as usize, u32::MAX, from, to),
            || input_resource(list, transparency),
        );
        let mut rr_mask_ptr: *mut c_void = std::ptr::null_mut();
        let mut rr_color_ptr: *mut c_void = color;
        let mut sr_reactive_ptr: *mut c_void = std::ptr::null_mut();
        if rr {
            let color_res = input_resource(list, title_color);
            let rr_sanitize = rr_sanitize_color();
            crate::barriers::flush(list);
            if let Some(color_tex) = color_res
                && (rr_mask_fmt.is_some() || rr_sanitize)
            {
                let prep = mask_combine::record_rr(
                    list,
                    state,
                    reactive_tex,
                    transparency_tex,
                    color_tex,
                    rr_mask_fmt,
                    rr_sanitize,
                    render,
                    wanted_render,
                );
                if let Some(m) = prep.mask {
                    rr_mask_ptr = m;
                }
                if let Some(c) = prep.color {
                    rr_color_ptr = c;
                }
                static GIVEN_RR: AtomicBool = AtomicBool::new(false);
                if (prep.mask.is_some() || prep.color.is_some()) && !GIVEN_RR.swap(true, Relaxed) {
                    tracing::info!(
                        reactive = reactive_tex.is_some(),
                        transparency = transparency_tex.is_some(),
                        ?rr_mask_mode,
                        rr_mask_bound = prep.mask.is_some(),
                        rr_color_sanitized = prep.color.is_some(),
                        "DLSS Ray Reconstruction: continuous RR mask + HDR firefly guard active (LARP_DLSS_RR_MASK / LARP_RR_SANITIZE_COLOR)"
                    );
                }
                crate::barriers::flush(list);
            }
        } else if sr_reactive_bind && (reactive_tex.is_some() || transparency_tex.is_some()) {
            crate::barriers::flush(list);
            if let Some(m) = mask_combine::record(
                list,
                state,
                reactive_tex,
                transparency_tex,
                render,
                wanted_render,
            ) {
                sr_reactive_ptr = m;
                static GIVEN_SR: AtomicBool = AtomicBool::new(false);
                if !GIVEN_SR.swap(true, Relaxed) {
                    tracing::info!(
                        reactive = reactive_tex.is_some(),
                        transparency = transparency_tex.is_some(),
                        preset = preset_name(ngx.preset),
                        "DLSS Super Resolution: title reactive/transparency mask active (LARP_DLSS_REACTIVE)"
                    );
                }
                crate::barriers::flush(list);
            }
        }
        // The guides, decoded on this list right before the evaluation.
        let mut raw_hit_recorded = false;
        let guides = match &rr_inputs {
            Some((guides, camera)) => {
                let call = GuideCall {
                    camera,
                    color: input_resource(list, title_color),
                    render,
                    depth: input_resource(list, title_depth),
                    vectors: input_resource(list, title_vectors),
                    motion_scale_uv,
                    eval_reset,
                    planes,
                    depth_inverted,
                    title_depth,
                    title_jitter,
                    raw_route,
                    boot_raw,
                    raw_depth,
                    trace_camera,
                    surface_key,
                };
                match rr_guides(list, guides, &call) {
                    Ok((outputs, has_hit, specmv)) => {
                        if raw_route {
                            raw_hit_recorded = has_hit;
                        }
                        Some((outputs, has_hit, specmv))
                    }
                    Err(error) => {
                        let why = error.why();
                        // A raw evaluate that fails leaves stock Ray Reconstruction
                        // alone; a boot raw failure also taints its boot frame.
                        if let Some(frame) = boot_raw {
                            crate::rrraw::state::boot_refused(frame, why);
                            raw_rr_failed(why, None);
                        } else if raw_route {
                            raw_rr_failed(why, None);
                        } else {
                            handle_rrdecode_error(
                                error,
                                |why| rr_broke(why),
                                |why| rr_fell_back(Some(why), render, None),
                            );
                        }
                        state.after_foreign(list);
                        return;
                    }
                }
            }
            None => None,
        };
        let (_, bind_exposure) = resolve_exposure_contract(
            rr,
            ctx.flags & FFX_AUTO_EXPOSURE != 0,
            exposure.is_some(),
            false,
        );
        let exposure_for_eval = if bind_exposure { exposure.unwrap_or(std::ptr::null_mut()) } else { std::ptr::null_mut() };
        let map = Map { params: feature.params as *mut Params, layout: ngx.layout };
        // The card's time by what ran: DLSS's own evaluation, not the draw before it.
        crate::cardzones::own(list, "layer: upscaler (DLSS)");
        let result = {
            let _held = lock();
            if let (Some((outputs, has_hit, specmv)), Some((_, camera))) = (&guides, &rr_inputs) {
                let reactive = outputs.reactive.as_ref().map(ID3D12Resource::as_raw);
                let mut kept = feature.camera.lock().unwrap_or_else(|e| e.into_inner());
                *kept = if rr_camera_rh() { apply_rr_camera_rh(*camera) } else { *camera };
                // The feature's own copy: it lives as long as the map.
                bind_rr_guide_params(
                    &map,
                    [outputs.albedo.as_raw(), outputs.specular.as_raw(), outputs.normal_roughness.as_raw()],
                    outputs.hit_distance.as_raw(),
                    raw_route || crate::rrhit::wanted(),
                    *has_hit,
                    &mut *kept,
                );
                let specmv_ptr = specmv.as_ref().map_or(std::ptr::null_mut(), ID3D12Resource::as_raw);
                map.set_resource(c"MotionVectorsReflection", specmv_ptr);
                if let Some(specmv_res) = specmv {
                    list.keep(specmv_res);
                }
                let effective_mask = if !rr_mask_ptr.is_null() {
                    rr_mask_ptr
                } else {
                    reactive.unwrap_or(std::ptr::null_mut())
                };
                let (bias_ptr, resp_ptr) = rr_mask_binding(rr_mask_mode, effective_mask);
                map.set_resource(c"DLSS.Input.Bias.Current.Color.Mask", bias_ptr);
                map.set_resource(c"DLSSD.ResponsivityMask", resp_ptr);
            } else {
                map.set_resource(c"DLSS.Input.Bias.Current.Color.Mask", sr_reactive_ptr);
            }
            map.set_resource(c"Color", if rr { rr_color_ptr } else { color });
            map.set_resource(c"Output", out);
            map.set_resource(c"Depth", depth);
            map.set_resource(c"MotionVectors", vectors);
            map.set_resource(c"ExposureTexture", exposure_for_eval);
            let safe_jitter = sanitize_jitter(jitter);
            let (safe_pre_exposure, safe_frame_ms) = sanitize_scalars(pre_exposure, frame_ms);
            map.set_f32(c"Jitter.Offset.X", safe_jitter[0]);
            map.set_f32(c"Jitter.Offset.Y", safe_jitter[1]);
            map.set_f32(c"MV.Scale.X", safe_scale[0]);
            map.set_f32(c"MV.Scale.Y", safe_scale[1]);
            map.set_i32(c"Reset", i32::from(eval_reset));
            map.set_f32(c"Sharpness", 0.0);
            map.set_u32(c"DLSS.Render.Subrect.Dimensions.Width", render[0]);
            map.set_u32(c"DLSS.Render.Subrect.Dimensions.Height", render[1]);
            map.set_f32(c"DLSS.Pre.Exposure", safe_pre_exposure);
            map.set_f32(c"DLSS.Exposure.Scale", 1.0);
            map.set_f32(c"FrameTimeDeltaInMsec", safe_frame_ms);
            // SAFETY: an open host list, a live feature and its map.
            unsafe { (ngx.evaluate)(raw, feature.handle as *const c_void, map.params, std::ptr::null()) }
        };
        // NGX left the list in a state of its own.
        state.after_foreign(list);
        // The list's run needs the feature: released only after it.
        list.hold(Box::new(feature));
        let reconstructed = succeeded(result).then_some(rr);
        if let Some(frame) = raw_exit.boot.take() {
            list.after_signal(move |fence| {
                let submitted = fence.queue == crate::queues::GRAPHICS && fence.value != u64::MAX;
                crate::rrraw::state::boot_evaluated(
                    frame,
                    raw_hit_recorded && submitted,
                    reconstructed == Some(true) && submitted,
                    submitted,
                );
            });
        }
        let raw_result = if raw_eval.raw { reconstructed.map(|r| r && raw_hit_recorded) } else { reconstructed };
        let counts_as_fallback = raw_exit.report(raw_result);
        if let Some(rr_reconstructed) = reconstructed
            && rr_active()
            && (rr_reconstructed || counts_as_fallback)
        {
            note_rr_evaluated(rr_reconstructed);
        }
        pause_history_noted(succeeded(result));
        if succeeded(result) {
            EVALUATED.fetch_add(1, Relaxed);
            RECONSTRUCTED.fetch_add(u64::from(rr), Relaxed);
            RESETS.fetch_add(u64::from(eval_reset), Relaxed);
            if rr {
                ctx.last_rr.store(dispatch_no, Relaxed);
                ctx.last_rr_out.store(out as usize, Relaxed);
            }
            code = FFX_OK;
            crate::sharpen::record(list, state, out, ctx.flags & FFX_HDR != 0);
            // The frame's depth, motion vectors and camera, for the frame
            // generated at its present.
            crate::dlssfg::dispatched(
                list,
                title_list,
                &crate::dlssfg::Dispatched {
                    depth: title_depth,
                    vectors: title_vectors,
                    render,
                    upscale,
                    vectors_scale: scale,
                    jitter,
                    reset: eval_reset,
                    planes,
                    fov,
                    depth_inverted,
                    vectors_jittered: ctx.flags & FFX_MV_JITTERED != 0,
                    vectors_at_output: ctx.flags & FFX_DISPLAY_RESOLUTION_MV != 0,
                },
            );
        } else if rr {
            if raw_route {
                raw_rr_failed("an evaluation failed", Some(result));
            } else {
                rr_broke("an evaluation failed");
            }
        } else {
            once_failed("evaluating", result);
        }
    });
    if !ran {
        SKIPPED.fetch_add(1, Relaxed);
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!(
                list = format_args!("{:#x}", title_list as usize),
                "DLSS: a dispatch recorded nothing; the list the title named has no host list, and the output keeps \
                 what it had (said once; counted)"
            );
        }
    }
    code
}

/// Why the last dispatch of a ray reconstruction context went to Super
/// Resolution (`None`: it did not), for [`status`].
static RR_FELL_BACK: Mutex<Option<&'static str>> = Mutex::new(None);
/// The last fallback detail logged ((reason, seen size, render size); the
/// seen size is the stored G-buffer's at that dispatch): a repeated reason
/// with the same sizes does not log again.
static RR_FELL_BACK_DETAIL: Mutex<Option<(&'static str, Option<[u32; 2]>, [u32; 2])>> =
    Mutex::new(None);
/// A ray reconstruction call failed: Super Resolution for the rest of the run.
static RR_BROKEN: AtomicBool = AtomicBool::new(false);
/// A ray reconstruction call failed at any point in this boot, which a later frame reset does not forget.
static RR_EVER_BROKEN: AtomicBool = AtomicBool::new(false);
/// Since the last report: evaluations by ray reconstruction.
static RECONSTRUCTED: AtomicU64 = AtomicU64::new(0);

/// Notes why this dispatch is not ray reconstruction's; a line when that
/// changes, plus a detail line (seen G-buffer size, render size, frame
/// age) once per reason/sizes combination: sizes and ages only, so a
/// fallback episode shows which bind fell short without per-frame spam.
fn rr_fell_back(why: Option<&'static str>, render: [u32; 2], seen: Option<([u32; 2], u64)>) {
    let was = std::mem::replace(&mut *RR_FELL_BACK.lock().unwrap_or_else(|e| e.into_inner()), why);
    if was != why {
        match why {
            Some(why) => tracing::info!("DLSS Ray Reconstruction: Super Resolution in its place ({why})"),
            None => tracing::info!("DLSS Ray Reconstruction: it does the upscaling"),
        }
    }
    match why {
        Some(reason) => {
            let key = (reason, seen.map(|(size, _)| size), render);
            let mut detail = RR_FELL_BACK_DETAIL.lock().unwrap_or_else(|e| e.into_inner());
            if detail.as_ref() != Some(&key) {
                *detail = Some(key);
                match seen {
                    Some((size, age)) => tracing::info!(
                        seen_size = ?size,
                        render_size = ?render,
                        frame_age = age,
                        "DLSS Ray Reconstruction: the G-buffer seen at this fallback"
                    ),
                    None => tracing::info!(
                        render_size = ?render,
                        "DLSS Ray Reconstruction: no G-buffer seen at this fallback"
                    ),
                }
            }
        }
        None => {
            *RR_FELL_BACK_DETAIL.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
    }
}

fn latch_rr_broken(raw: bool, broken: &AtomicBool, ever: &AtomicBool) -> bool {
    if raw {
        return false;
    }
    ever.store(true, Relaxed);
    !broken.swap(true, Relaxed)
}

fn rr_broke(why: &'static str) {
    crate::rrdecode::release_unused_targets();
    if latch_rr_broken(false, &RR_BROKEN, &RR_EVER_BROKEN) {
        tracing::warn!("DLSS Ray Reconstruction failed ({why}); DLSS Super Resolution does the upscaling from now on");
    }
}

/// Routes a guide decode failure: transient allocation/readiness misses fall
/// back for this frame without latching RR broken; compile failures latch it
/// (LMB v0.8.1 `RecordError` split).
fn handle_rrdecode_error(
    error: crate::rrdecode::RecordError,
    on_permanent: impl FnOnce(&'static str),
    on_transient: impl FnOnce(&'static str),
) {
    match error {
        crate::rrdecode::RecordError::Transient(why) => on_transient(why),
        crate::rrdecode::RecordError::Permanent(why) => on_permanent(why),
    }
}

/// Whether DLSS Ray Reconstruction is actively denoising this run (ported from LMB v0.8.1).
pub fn rr_active() -> bool {
    crate::gbuffer::watching() && !RR_BROKEN.load(Relaxed)
}

/// Whether a Ray Reconstruction call has failed at any point in this boot, which a later frame
/// reset does not forget (ported from LMB v0.8.1).
pub(crate) fn rr_broken() -> bool {
    RR_EVER_BROKEN.load(Relaxed)
}

const RR_STOCK_AFTER_FALLBACKS: u32 = 4;
const RR_RAW_AFTER_RECONSTRUCTIONS: u32 = 16;

static RR_DENOISING: AtomicBool = AtomicBool::new(true);
static RR_FALLBACK_TOTAL: AtomicU32 = AtomicU32::new(0);
static RR_DENOISE_RUNS: Mutex<RrDenoiseRuns> = Mutex::new(RrDenoiseRuns::new());

/// Cumulative count of Ray Reconstruction evaluations that fell back to Super Resolution.
#[allow(dead_code)]
pub(crate) fn rr_fallback_total() -> u32 {
    RR_FALLBACK_TOTAL.load(Relaxed)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RrDenoiseRuns {
    denoising: bool,
    fallbacks: u32,
    reconstructions: u32,
}

impl RrDenoiseRuns {
    const fn new() -> Self {
        Self { denoising: true, fallbacks: 0, reconstructions: 0 }
    }

    fn evaluated(&mut self, reconstructed: bool) -> bool {
        if reconstructed {
            self.fallbacks = 0;
            self.reconstructions = self.reconstructions.saturating_add(1);
            if !self.denoising && self.reconstructions >= RR_RAW_AFTER_RECONSTRUCTIONS {
                self.denoising = true;
            }
        } else {
            self.reconstructions = 0;
            self.fallbacks = self.fallbacks.saturating_add(1);
            if self.denoising && self.fallbacks > RR_STOCK_AFTER_FALLBACKS {
                self.denoising = false;
            }
        }
        self.denoising
    }
}

fn note_rr_evaluated(reconstructed: bool) {
    if !reconstructed {
        RR_FALLBACK_TOTAL.fetch_add(1, Relaxed);
    }
    let mut runs = RR_DENOISE_RUNS.lock().unwrap_or_else(|e| e.into_inner());
    let was = runs.denoising;
    let now = runs.evaluated(reconstructed);
    RR_DENOISING.store(now, Relaxed);
    if was != now {
        if now {
            tracing::info!(frames = runs.reconstructions, "DLSS Ray Reconstruction: denoising again; title reflection denoisers bypassed");
        } else {
            tracing::info!(frames = runs.fallbacks, "DLSS Ray Reconstruction: sustained Super Resolution fallback; title reflection denoisers restored");
        }
    }
}

fn reset_rr_denoising() {
    *RR_DENOISE_RUNS.lock().unwrap_or_else(|e| e.into_inner()) = RrDenoiseRuns::new();
    RR_DENOISING.store(true, Relaxed);
}

/// Whether Ray Reconstruction is denoising the frames right now (ported from LMB v0.8.1):
/// [`rr_active`], and not held in a sustained Super Resolution fallback, so the title's own
/// reflection denoisers can stand in.
pub fn rr_denoising() -> bool {
    rr_active() && RR_DENOISING.load(Relaxed)
}

static LIVE_CONTEXTS: Mutex<Vec<(usize, [u32; 2], [u32; 2], bool)>> = Mutex::new(Vec::new());
static LIVE_MAX_RENDER_DIMS: AtomicU64 = AtomicU64::new(0);
static LIVE_MAX_OUTPUT_DIMS: AtomicU64 = AtomicU64::new(0);
static LAST_DISPATCH_RENDER_DIMS: AtomicU64 = AtomicU64::new(0);
static LAST_DISPATCH_OUTPUT_DIMS: AtomicU64 = AtomicU64::new(0);

fn pack_dims(dims: [u32; 2]) -> u64 {
    (u64::from(dims[0]) << 32) | u64::from(dims[1])
}

fn unpack_dims(packed: u64) -> [u32; 2] {
    [(packed >> 32) as u32, packed as u32]
}

/// Recomputes the live contexts' largest render and output sizes (ported from LMB v0.8.1).
fn sync_live_max_sizes(contexts: &[(usize, [u32; 2], [u32; 2], bool)]) {
    let mut mr = [0u32; 2];
    let mut mo = [0u32; 2];
    for &(_, r, o, _) in contexts {
        mr[0] = mr[0].max(r[0]);
        mr[1] = mr[1].max(r[1]);
        mo[0] = mo[0].max(o[0]);
        mo[1] = mo[1].max(o[1]);
    }
    if crate::rrraw::state::boot_mode() {
        let old = LIVE_MAX_RENDER_DIMS.load(std::sync::atomic::Ordering::Acquire);
        if old != 0 && old != pack_dims(mr) {
            crate::rrraw::state::reset_boot_generation();
        }
    }
    LIVE_MAX_RENDER_DIMS.store(pack_dims(mr), std::sync::atomic::Ordering::Release);
    LIVE_MAX_OUTPUT_DIMS.store(pack_dims(mo), std::sync::atomic::Ordering::Release);
    if contexts.is_empty() {
        LAST_DISPATCH_OUTPUT_DIMS.store(0, std::sync::atomic::Ordering::Release);
        LAST_DISPATCH_RENDER_DIMS.store(0, std::sync::atomic::Ordering::Release);
    }
}

fn record_dispatched_sizes(render: [u32; 2], upscale: [u32; 2]) {
    if render[0] == 0 || render[1] == 0 || upscale[0] == 0 || upscale[1] == 0 {
        return;
    }
    LAST_DISPATCH_OUTPUT_DIMS.store(pack_dims(upscale), std::sync::atomic::Ordering::Release);
    LAST_DISPATCH_RENDER_DIMS.store(pack_dims(render), std::sync::atomic::Ordering::Release);
}

fn set_live_contexts_rr(rr: bool) {
    let mut guard = LIVE_CONTEXTS.lock().unwrap_or_else(|e| e.into_inner());
    for entry in guard.iter_mut() {
        entry.3 = rr;
    }
}

fn register_live_context(ptr: usize, render: [u32; 2], output: [u32; 2], rr: bool) {
    let (had_rr, watching) = {
        let mut guard = LIVE_CONTEXTS.lock().unwrap_or_else(|e| e.into_inner());
        let had_rr = guard.iter().any(|&(_, _, _, live_rr)| live_rr);
        guard.retain(|&(p, _, _, _)| p != ptr);
        guard.push((ptr, render, output, rr));
        sync_live_max_sizes(&guard);
        (had_rr, guard.iter().any(|&(_, _, _, live_rr)| live_rr))
    };
    crate::gbuffer::watch(watching);
    if rr {
        crate::rrdecode::prepare();
    }
    if had_rr && !watching {
        teardown_rr_globals();
    }
}

fn unregister_live_context(ptr: usize) {
    let (any_rr, was_rr) = {
        let mut guard = LIVE_CONTEXTS.lock().unwrap_or_else(|e| e.into_inner());
        let was_rr = guard.iter().any(|&(p, _, _, rr)| p == ptr && rr);
        guard.retain(|&(p, _, _, _)| p != ptr);
        sync_live_max_sizes(&guard);
        (guard.iter().any(|&(_, _, _, rr)| rr), was_rr)
    };
    if was_rr && !any_rr {
        teardown_rr_globals();
    }
}

/// Returns the actively dispatched `(render, upscale)` dimensions (clamped up to live context
/// maxima) only when a live upscaler context has dispatched (ported from LMB v0.8.1).
pub(crate) fn live_sizes() -> Option<([u32; 2], [u32; 2])> {
    let lr = LIVE_MAX_RENDER_DIMS.load(std::sync::atomic::Ordering::Acquire);
    let lo = LIVE_MAX_OUTPUT_DIMS.load(std::sync::atomic::Ordering::Acquire);
    let dr = LAST_DISPATCH_RENDER_DIMS.load(std::sync::atomic::Ordering::Acquire);
    let do_ = LAST_DISPATCH_OUTPUT_DIMS.load(std::sync::atomic::Ordering::Acquire);
    if lr == 0 || lo == 0 || dr == 0 || do_ == 0 {
        return None;
    }
    let l_render = unpack_dims(lr);
    let d_render = unpack_dims(dr);
    let output = unpack_dims(do_);
    let render = [l_render[0].max(d_render[0]), l_render[1].max(d_render[1])];
    (render[0] > 0 && render[1] > 0 && output[0] > 0 && output[1] > 0).then_some((render, output))
}

/// The last dispatched render size, else the live contexts' largest render size (ported from LMB
/// v0.8.1).
pub(crate) fn raw_render() -> Option<[u32; 2]> {
    let dispatched = LAST_DISPATCH_RENDER_DIMS.load(std::sync::atomic::Ordering::Acquire);
    let live = LIVE_MAX_RENDER_DIMS.load(std::sync::atomic::Ordering::Acquire);
    if dispatched != 0 {
        Some(unpack_dims(dispatched))
    } else {
        (live != 0).then(|| unpack_dims(live))
    }
}

type RrCameraMatrices = [[[f32; 4]; 4]; 2];

/// The last valid RR camera pair, carried over one missed camera read (ported from LMB v0.8.1).
#[derive(Default)]
struct RrCameraCarry(Option<([[u32; 2]; 2], RrCameraMatrices)>);

impl RrCameraCarry {
    fn resolve(&mut self, sizes: [[u32; 2]; 2], fresh: Option<RrCameraMatrices>) -> Option<RrCameraMatrices> {
        if let Some(matrices) = fresh {
            self.0 = Some((sizes, matrices));
            return Some(matrices);
        }
        // Taking the slot limits carry to one miss, even if the size changed.
        self.0.take().filter(|&(previous, _)| previous == sizes).map(|(_, matrices)| matrices)
    }
}

static LAST_VALID_RR_CAMERA: Mutex<RrCameraCarry> = Mutex::new(RrCameraCarry(None));

/// Clears the cached last-valid RR camera (called on a frame reset, teardown and a raw camera).
pub fn clear_rr_camera() {
    LAST_VALID_RR_CAMERA.lock().unwrap_or_else(|e| e.into_inner()).0 = None;
}

fn gpu_camera_matrices(
    cam: crate::rrhit::GpuCamera,
    render: [u32; 2],
    planes: [f32; 2],
    fov: f32,
    depth_inverted: bool,
) -> Option<RrCameraMatrices> {
    if planes.iter().any(|p| p.is_nan()) || render[0] == 0 || render[1] == 0 {
        return None;
    }
    let near = f64::from(planes[0].min(planes[1]));
    let far = f64::from(planes[0].max(planes[1]));
    let aspect = if cam.scale[0] > 0.0 && cam.scale[1] > 0.0 {
        f64::from(cam.scale[1] / cam.scale[0])
    } else {
        f64::from(render[0]) / f64::from(render[1])
    };
    let (to_clip_f64, _, _) = crate::dlssfg::perspective_lh(near, far, f64::from(fov), aspect, depth_inverted)?;
    let to_clip = to_clip_f64.map(|row| row.map(|v| v as f32));
    Some([cam.world_to_view_lh, to_clip])
}

#[doc(hidden)]
pub fn rr_camera_matrices(
    render: [u32; 2],
    planes: [f32; 2],
    fov: f32,
    depth_inverted: bool,
) -> Result<RrCameraMatrices, &'static str> {
    stock_rr_camera_matrices([render, render], planes, fov, depth_inverted)
}

fn stock_rr_camera_matrices(
    sizes: [[u32; 2]; 2],
    planes: [f32; 2],
    fov: f32,
    depth_inverted: bool,
) -> Result<RrCameraMatrices, &'static str> {
    let [render, _] = sizes;
    if planes.iter().any(|p| p.is_nan()) || sizes.iter().flatten().any(|&extent| extent == 0) {
        clear_rr_camera();
        return Err(RR_NO_CAMERA);
    }
    // Primary: the GPU-synchronous camera from the resolve's CBV (zero CPU-vs-GPU drift), with
    // the calling thread's viewport camera disambiguating pipelined inversions and as fallback.
    let mut cpu_cached: Option<Option<RrCameraMatrices>> = None;
    let mut cpu_matrices = || -> Option<RrCameraMatrices> {
        *cpu_cached.get_or_insert_with(|| crate::dlssfg::camera_matrices(planes, fov, depth_inverted))
    };
    let fresh = crate::rrhit::take_camera_for_frame(crate::frame::current(), || cpu_matrices().map(|m| m[0]))
        .and_then(|cam| gpu_camera_matrices(cam, render, planes, fov, depth_inverted))
        .or_else(cpu_matrices);
    LAST_VALID_RR_CAMERA
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .resolve(sizes, fresh)
        .ok_or(RR_NO_CAMERA)
}

/// Converts the trace pose through the same handedness and translation path as the stock resolve
/// camera (ported from LMB v0.8.1).
pub(crate) fn raw_trace_camera_matrices(
    camera: crate::rrraw::hit::Camera,
    render: [u32; 2],
    planes: [f32; 2],
    fov: f32,
    depth_inverted: bool,
) -> Option<[[[f32; 4]; 4]; 2]> {
    if (camera.projection[3][2] > 0.0) != depth_inverted {
        return None;
    }
    let scale = [camera.projection[0][0], camera.projection[1][1]];
    let camera = crate::rrhit::GpuCamera::from_rh_pose(camera.world_to_view, camera.position, scale)?;
    gpu_camera_matrices(camera, render, planes, fov, depth_inverted)
}

/// `LARP_RR_HOLD_FRAMES`: while the RR feature still answers (Super
/// Resolution is not resident in this context's single slot), a Ray
/// Reconstruction miss within this many of the context's dispatches after
/// the last RR one holds the last picture instead of creating SR for it
/// (default 8, at most 60, 0 turns it off). Adapted from VODKA PR #4202
/// (ryacos, GPL-3.0-or-later).
fn rr_hold_frames_from(value: Option<&str>) -> u64 {
    match value.map(str::trim) {
        None | Some("") => 8,
        Some(v) => v.parse::<u64>().map_or(8, |n| n.min(60)),
    }
}

fn rr_hold_frames() -> u64 {
    static FRAMES: OnceLock<u64> = OnceLock::new();
    *FRAMES.get_or_init(|| rr_hold_frames_from(std::env::var("LARP_RR_HOLD_FRAMES").ok().as_deref()))
}

/// `LARP_RR_FEATURE_RESET` (default on; `0`/`off`/`false`/`no` restores the
/// old behaviour): a freshly created Ray Reconstruction feature resets its
/// history on its first evaluation, so a camera or surface left over from a
/// replaced feature cannot ghost into the new one. From Vertex 3.1.2
/// `source` G3 (GPL-3.0-or-later), adapted. Separate from the hold flag.
fn rr_feature_reset_from(value: Option<&str>) -> bool {
    !matches!(
        value.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("0" | "off" | "false" | "no")
    )
}

fn rr_feature_reset_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = rr_feature_reset_from(std::env::var("LARP_RR_FEATURE_RESET").ok().as_deref());
        crate::said_switch(
            "LARP_RR_FEATURE_RESET",
            on,
            "DLSS Ray Reconstruction: a freshly made RR feature resets its history on its first evaluation",
        )
    })
}

/// Whether this evaluation asks NGX for a history reset: the title's reset
/// or pause reset, a previous held miss, or a newly made RR feature when
/// `feature_reset` is on.
fn eval_reset_for(reset: bool, rr: bool, held_reset: bool, made_here: bool, feature_reset: bool) -> bool {
    reset || (rr && (held_reset || (feature_reset && made_here)))
}

/// Dispatches held on a skipped picture since the start.
static RR_HELD: AtomicU64 = AtomicU64::new(0);

/// Whether a dispatch without RR guides is skipped and the last RR picture
/// kept: only into the output RR last wrote, only while RR can still run,
/// only while Super Resolution is not resident, and only within `hold`
/// dispatches of the last RR evaluation. Adapted from VODKA PR #4202.
fn hold_rr_miss(
    hold: u64,
    last_rr: u64,
    dispatch: u64,
    same_output: bool,
    rr_ready: bool,
    sr_resident: bool,
) -> bool {
    hold > 0
        && last_rr != 0
        && same_output
        && rr_ready
        && !sr_resident
        && dispatch.saturating_sub(last_rr) <= hold
}

const RR_NO_CAMERA: &str = "no matching camera record (camera hook)";

/// Logs the raw chain's first Ray Reconstruction failure without latching stock
/// RR broken (ported from LMB v0.8.1).
fn raw_rr_failed(why: &'static str, result: Option<u32>) {
    static SAID: AtomicBool = AtomicBool::new(false);
    static COUNT: AtomicU64 = AtomicU64::new(0);
    COUNT.fetch_add(1, Relaxed);
    if !SAID.swap(true, Relaxed) {
        tracing::warn!(
            ngx = ?result.map(|r| format!("{r:#x}")),
            fails = COUNT.load(Relaxed),
            "LARP_RR_RAW_RR_FAILED why=\"{why}\" (said once; the raw chain stands down, stock Ray Reconstruction is left as it was)"
        );
    }
}

/// Reports a raw-chain evaluate's outcome exactly once on every exit out of
/// the dispatch (ported from LMB v0.8.1).
struct RawExit {
    owed: bool,
    boot: Option<crate::rrraw::state::BootFrame>,
    report: fn(Option<bool>) -> bool,
}

impl RawExit {
    fn new(owed: bool, report: fn(Option<bool>) -> bool) -> Self {
        Self { owed, report, boot: None }
    }

    fn report(&mut self, reconstructed: Option<bool>) -> bool {
        self.owed = false;
        (self.report)(reconstructed)
    }
}

impl Drop for RawExit {
    fn drop(&mut self) {
        if let Some(frame) = self.boot.take() {
            crate::rrraw::state::boot_evaluated(frame, false, false, false);
        }
        if self.owed {
            (self.report)(None);
        }
    }
}

/// One-shot diagnostic of the raw trace camera's eye origin against the title's
/// viewport camera (`LARP_RR_RAW_CAMERA_ORIGIN`, ported from LMB v0.8.1).
fn note_raw_camera_origin(
    camera: &crate::rrraw::hit::Camera,
    hint: impl FnOnce() -> Option<[[f32; 4]; 4]>,
) {
    static REPORTED: AtomicBool = AtomicBool::new(false);
    static PREVIOUS_POSITION: Mutex<Option<[f32; 3]>> = Mutex::new(None);
    if REPORTED.load(Relaxed) {
        return;
    }
    let previous = PREVIOUS_POSITION.lock().unwrap_or_else(|e| e.into_inner()).replace(camera.position);
    if previous.is_some_and(|prior| camera.position.iter().zip(prior).any(|(at, prior)| (at - prior).abs() > 0.01))
        && let Some(hint) = hint()
        && let Some(origin) = crate::rrraw::guides::surfaces::eye_origin_from_hint(camera, &hint)
        && !REPORTED.swap(true, Relaxed)
    {
        tracing::info!("LARP_RR_RAW_CAMERA_ORIGIN origin={origin:?}");
    }
}

/// Unconditionally writes `DLSSD.SpecularHitDistance` (to null when the
/// hit-distance guide is disabled or unavailable this frame) so stale bindings
/// never persist across frames or resizes (ported from LMB v0.8.1).
/// `LARP_RR_CAMERA_RH=1`: opt-in right-handed (`-Z` forward) view/clip
/// matrix sanity check for A/B testing (LMB v0.8.1).
#[doc(hidden)]
pub fn parse_rr_camera_rh(value: Option<&str>) -> bool {
    matches!(
        value.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("1" | "on" | "true" | "yes" | "rh")
    )
}

fn rr_camera_rh() -> bool {
    static RH: OnceLock<bool> = OnceLock::new();
    *RH.get_or_init(|| {
        let on = parse_rr_camera_rh(std::env::var("LARP_RR_CAMERA_RH").ok().as_deref());
        if on {
            tracing::info!("DLSS Ray Reconstruction: using right-handed camera convention (LARP_RR_CAMERA_RH=1)");
        }
        on
    })
}

/// Converts a left-handed row-vector `[WorldToView, ViewToClip]` pair into an
/// algebraically equivalent right-handed pair by multiplying by
/// `diag(1, 1, -1, 1)` (LMB v0.8.1).
#[doc(hidden)]
pub fn apply_rr_camera_rh([mut to_view, mut to_clip]: [[[f32; 4]; 4]; 2]) -> [[[f32; 4]; 4]; 2] {
    for row in &mut to_view {
        row[2] = -row[2];
    }
    for col in &mut to_clip[2] {
        *col = -*col;
    }
    [to_view, to_clip]
}

fn bind_rr_guide_params(
    map: &Map,
    guides: [*mut std::ffi::c_void; 3],
    hit_distance_raw: *mut std::ffi::c_void,
    wanted: bool,
    has_hit: bool,
    camera: &mut [[[f32; 4]; 4]; 2],
) {
    map.set_resource(c"DLSS.Input.DiffuseAlbedo", guides[0]);
    map.set_resource(c"DLSS.Input.SpecularAlbedo", guides[1]);
    map.set_resource(c"GBuffer.Normals", guides[2]);
    let hit = if wanted && has_hit {
        hit_distance_raw
    } else {
        std::ptr::null_mut()
    };
    map.set_resource(c"DLSSD.SpecularHitDistance", hit);
    let [to_view, to_clip] = camera;
    map.set_pointer(c"WorldToViewMatrix", to_view.as_mut_ptr().cast());
    map.set_pointer(c"ViewToClipMatrix", to_clip.as_mut_ptr().cast());
}

/// The G-buffer's guide targets and the title's camera (world to view, view
/// to clip) for a `render`-sized dispatch, or why ray reconstruction cannot
/// do it.
fn rr_inputs(
    sizes: [[u32; 2]; 2],
    planes: [f32; 2],
    fov: f32,
    depth_inverted: bool,
    vectors: usize,
    depth: usize,
    raw_matrices: Option<Result<[[[f32; 4]; 4]; 2], &'static str>>,
) -> Result<(crate::gbuffer::Guides, [[[f32; 4]; 4]; 2]), &'static str> {
    if RR_BROKEN.load(Relaxed) {
        crate::rrhit::clear_camera();
        clear_rr_camera();
        return Err("a ray reconstruction call failed earlier in the run");
    }
    if crate::rrdecode::failed() {
        crate::rrhit::clear_camera();
        clear_rr_camera();
        rr_broke("the guide decode pass failed to compile");
        return Err("a ray reconstruction call failed earlier in the run");
    }
    if !crate::rrdecode::ready() {
        crate::rrhit::clear_camera();
        clear_rr_camera();
        return Err("the guide decode pass is not made (yet)");
    }
    let guides = match crate::gbuffer::guides_for(sizes[0], vectors, depth) {
        Ok(guides) => guides,
        Err(why) => {
            crate::rrhit::clear_camera();
            clear_rr_camera();
            return Err(why);
        }
    };
    let camera = match raw_matrices {
        Some(result) => {
            clear_rr_camera();
            result?
        }
        None => stock_rr_camera_matrices(sizes, planes, fov, depth_inverted)?,
    };
    Ok((guides, camera))
}

const SR_RESIDENT_LEAST_MIB: u64 = 14 * 1024;
const TIGHT_VRAM_MIB: u64 = 17_408;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SrRoom {
    Resident,
    Release,
    Pressed,
}

fn feature_size_fits(rr: bool, made: [u32; 2], asked: [u32; 2]) -> bool {
    if rr {
        made == asked
    } else {
        asked[0] <= made[0] && asked[1] <= made[1]
    }
}

fn sr_idle_release_flag(value: Option<&str>) -> bool {
    !matches!(
        value.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("0" | "off" | "false" | "no")
    )
}

fn sr_idle_release_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = sr_idle_release_flag(std::env::var("LARP_DLSS_SR_IDLE_RELEASE").ok().as_deref());
        tracing::info!(
            on,
            "DLSS: idle Super Resolution release under Ray Reconstruction (LARP_DLSS_SR_IDLE_RELEASE)"
        );
        on
    })
}

fn low_memory_flag(value: Option<&str>) -> bool {
    matches!(
        value.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("1" | "on" | "true" | "yes")
    )
}

fn low_memory_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let low_memory = low_memory_flag(std::env::var("LARP_LOW_MEMORY").ok().as_deref());
        let dedicated_mib = dedicated_mib();
        tracing::info!(
            low_memory,
            dedicated_mib,
            resident_above_mib = SR_RESIDENT_LEAST_MIB,
            resident = sr_room(low_memory, dedicated_mib, false, true, false) == SrRoom::Resident,
            "DLSS: idle Super Resolution stays resident only with verified VRAM headroom (LARP_LOW_MEMORY)"
        );
        low_memory
    })
}

fn near_native(render: [u32; 2], upscale: [u32; 2]) -> bool {
    u64::from(render[0]) * 10 >= u64::from(upscale[0].max(1)) * 9
}

fn vram_tight_for(render: [u32; 2], upscale: [u32; 2], dedicated_mib: u64) -> bool {
    near_native(render, upscale) && dedicated_mib > 0 && dedicated_mib <= TIGHT_VRAM_MIB
}

fn dedicated_mib() -> u64 {
    static MIB: AtomicU64 = AtomicU64::new(0);
    match MIB.load(Relaxed) {
        0 => {
            let mib = crate::host::host().map_or(0, |h| h.adapter_memory() >> 20);
            MIB.store(mib, Relaxed);
            mib
        }
        mib => mib,
    }
}

fn sr_room(low_memory: bool, dedicated_mib: u64, pressed: bool, has_figures: bool, vram_tight: bool) -> SrRoom {
    if pressed {
        SrRoom::Pressed
    } else if has_figures && !low_memory && !vram_tight && dedicated_mib > SR_RESIDENT_LEAST_MIB {
        SrRoom::Resident
    } else {
        SrRoom::Release
    }
}

fn sr_room_now(render: [u32; 2], upscale: [u32; 2], dedicated_mib: u64) -> SrRoom {
    let has_figures = crate::cardmem::figures().is_some();
    let pressed = has_figures && crate::cardmem::pressed();
    sr_room(
        low_memory_on(),
        dedicated_mib,
        pressed,
        has_figures,
        vram_tight_for(render, upscale, dedicated_mib),
    )
}

fn should_release_sr_before_rr_create(enabled: bool, room: SrRoom, vram_tight: bool) -> bool {
    enabled && (room != SrRoom::Resident || vram_tight)
}

/// Everything the guide decode and the raw guide chain need for one evaluate.
struct GuideCall<'a> {
    camera: &'a [[[f32; 4]; 4]; 2],
    color: Option<&'a ID3D12Resource>,
    render: [u32; 2],
    depth: Option<&'a ID3D12Resource>,
    vectors: Option<&'a ID3D12Resource>,
    motion_scale_uv: [f32; 2],
    eval_reset: bool,
    planes: [f32; 2],
    depth_inverted: bool,
    title_depth: This,
    title_jitter: [f32; 2],
    raw_route: bool,
    boot_raw: Option<crate::rrraw::state::BootFrame>,
    raw_depth: Option<&'a ID3D12Resource>,
    trace_camera: Option<crate::rrraw::hit::Camera>,
    surface_key: Option<crate::rrraw::guides::surfaces::FrameKey>,
}

/// The guides decoded on `list` from the G-buffer's targets, plus the raw
/// hit-distance/surface chain when the raw route runs; returns the outputs,
/// whether the hit-distance guide is bound this frame, and optional specular motion vectors.
fn rr_guides(
    list: &crate::host::HostList,
    guides: &crate::gbuffer::Guides,
    call: &GuideCall<'_>,
) -> Result<(Arc<crate::rrdecode::Outputs>, bool, Option<ID3D12Resource>), crate::rrdecode::RecordError> {
    use crate::rrdecode::RecordError;
    let transient = RecordError::Transient;
    let guide_plan = plan_rr_guides(list, guides.targets)
        .map_err(|_| transient("a guide has no defined layout this frame"))?;
    let [albedo, normals, specular] = guides.targets.map(|t| input_resource(list, t));
    let (Some(albedo), Some(normals), Some(specular)) = (albedo, normals, specular) else {
        return Err(transient("a G-buffer target has no host copy"));
    };
    let _restore_guides = transition_rr_guides(list, &guide_plan);
    let (outputs, decoded_hit) = crate::rrdecode::record(
        list,
        [albedo, normals, specular],
        guides.albedo_srgb,
        call.color,
        call.camera,
        call.render,
        call.depth,
        call.planes,
        call.depth_inverted,
    )?;
    drop(_restore_guides);
    if !call.raw_route {
        return Ok((outputs, decoded_hit, None));
    }
    let targets = crate::rrraw::guides::Targets {
        specular: &outputs.specular,
        normals: &outputs.normal_roughness,
        hit: &outputs.hit_distance,
    };
    let (has_hit, specmv) = if let Some(frame) = call.boot_raw {
        let depth = call.raw_depth.ok_or_else(|| transient("the raw evaluate has no scene depth"))?;
        let trace = crate::rrraw::boot_hit_trace(
            frame,
            depth,
            call.render,
            call.trace_camera.unwrap_or_else(|| crate::rrraw::hit::Camera::from_lh(*call.camera)),
        )
        .map_err(transient)?;
        let motion_input = call.vectors.map(|primary_motion| crate::rrraw::ChainMotionInput {
            primary_motion,
            motion_scale_uv: call.motion_scale_uv,
            eval_reset: call.eval_reset,
            generation: frame.generation,
        });
        let specmv = crate::rrraw::record_surface_chain_with_motion(
            list,
            &trace,
            depth,
            &outputs.albedo,
            targets,
            call.title_jitter,
            frame.token,
            call.surface_key,
            motion_input,
        )
        .map_err(transient)?;
        (true, specmv)
    } else {
        let has_hit = crate::rrraw::guide_hit(
            list,
            input_resource(list, call.title_depth),
            &outputs.albedo,
            targets,
            call.render,
            call.title_jitter,
        );
        (has_hit, None)
    };
    Ok((outputs, has_hit, specmv))
}

// SAFETY: two integers that name NGX objects; they are used under `LOCK`.
unsafe impl Send for Feature {}
// SAFETY: as above.
unsafe impl Sync for Feature {}

/// The report's line (diagnostics builds): what was counted since the last.
#[cfg(feature = "diagnostics")]
pub(crate) fn report(frames: f64) {
    if NGX.get().is_none() && !crate::fsr::ready() {
        return;
    }
    let per = |v: &AtomicU64| v.swap(0, Relaxed) as f64 / frames;
    let jitter = JITTER.lock().unwrap_or_else(|e| e.into_inner()).take();
    let jitter = jitter.map_or("none".to_owned(), |j| format!("x {:.3}..{:.3}, y {:.3}..{:.3}", j[0], j[1], j[2], j[3]));
    let s: Vec<u32> = SIZES.iter().map(|v| v.load(Relaxed)).collect();
    let pre = PRE_EXPOSURE.lock().unwrap_or_else(|e| e.into_inner()).take();
    let pre = pre.map_or("none".to_owned(), |(p, bad)| format!("{}..{}, {bad} not finite", p[0], p[1]));
    let fsr = crate::fsr::report(frames);
    tracing::debug!(
        "  upscaler (LARP_UPSCALER) per frame: DLSS {:.2} evaluated ({:.2} by Ray Reconstruction), {:.2} failed, {:.2} resets, {:.2} dispatches \
         with nothing recorded (no host list or resource), {:.2} without an exposure texture; {fsr}; queries {:.2} \
         phase counts, {:.2} jitters, {:.2} memory, {:.2} other; jitter passed {jitter}; pre-exposure passed {pre}; \
         last render {}x{}, output {}x{}; since the start {} DLSS features made, {} released, {} mode picks answered \
         with FidelityFX",
        per(&EVALUATED),
        per(&RECONSTRUCTED),
        per(&FAILED),
        per(&RESETS),
        per(&SKIPPED),
        per(&NO_EXPOSURE),
        per(&QUERIES[0]),
        per(&QUERIES[1]),
        per(&QUERIES[2]),
        per(&QUERIES[3]),
        s[0],
        s[1],
        s[2],
        s[3],
        CREATED.load(Relaxed),
        RELEASED.load(Relaxed),
        FORCED.load(Relaxed),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jitter_phases_are_rounded_up_as_nvidia_lists_them() {
        assert_eq!(phase_count(1280, 2560), 32);
        assert_eq!(phase_count(1485, 2560), 24);
        assert_eq!(phase_count(1707, 2560), 18);
        assert_eq!(phase_count(1712, 2560), 18);
        assert_eq!(phase_count(2560, 2560), 8);
        assert_eq!(phase_count(1280, 3840), 72);
        assert_eq!(phase_count(1478, 2560), 25);
        assert_eq!(phase_count(1, u32::MAX), i32::MAX);
    }

    #[test]
    fn right_handed_camera_splice_keeps_the_matrix_product_and_is_opt_in() {
        assert!(!parse_rr_camera_rh(None));
        assert!(!parse_rr_camera_rh(Some("0")));
        for on in ["1", "on", "TRUE", "yes", "rh"] {
            assert!(parse_rr_camera_rh(Some(on)), "{on}");
        }
        let lh: [[[f32; 4]; 4]; 2] = [
            [[0.8, 0.1, -0.3, 0.0], [-0.2, 0.9, 0.4, 0.0], [0.5, -0.2, 0.7, 0.0], [12.0, 3.0, -4.0, 1.0]],
            [[1.3, 0.0, 0.0, 0.0], [0.0, 1.8, 0.0, 0.0], [0.0, 0.0, -1.002, -1.0], [0.0, 0.0, -0.2, 0.0]],
        ];
        let rh = apply_rr_camera_rh(lh);
        for i in 0..4 {
            for j in 0..4 {
                let prod_lh: f32 = (0..4).map(|k| lh[0][i][k] * lh[1][k][j]).sum();
                let prod_rh: f32 = (0..4).map(|k| rh[0][i][k] * rh[1][k][j]).sum();
                assert!((prod_lh - prod_rh).abs() < 1e-4, "WTV*VTC mismatch at ({i},{j}): {prod_lh} vs {prod_rh}");
            }
        }
        assert_eq!(apply_rr_camera_rh(lh), rh, "transform is deterministic");
    }

    #[test]
    fn transient_rrdecode_failure_does_not_latch_rr_broken() {
        let (mut permanent, mut transient) = (None, None);
        handle_rrdecode_error(
            crate::rrdecode::RecordError::Transient("no texture for the decoded guides"),
            |why| permanent = Some(why),
            |why| transient = Some(why),
        );
        assert_eq!(permanent, None);
        assert_eq!(transient, Some("no texture for the decoded guides"));
        let (mut permanent, mut transient) = (None, None);
        handle_rrdecode_error(
            crate::rrdecode::RecordError::Permanent("the guide decode pass failed to compile"),
            |why| permanent = Some(why),
            |why| transient = Some(why),
        );
        assert_eq!(permanent, Some("the guide decode pass failed to compile"));
        assert_eq!(transient, None);
    }

    #[test]
    fn an_unused_upscaler_is_shown_as_the_titles_own() {
        assert_eq!(shown_as(false, DLSS), OWN);
        assert_eq!(shown_as(false, FSR), OWN);
        assert_eq!(shown_as(true, DLSS), DLSS);
        assert_eq!(shown_as(true, OWN), OWN);
    }

    #[test]
    fn unavailable_reports_only_the_selected_runtime_error() {
        let errors = ["ngx", "ffx", "intel"].map(|s| OnceLock::from(s.to_owned()));
        for (backend, detail) in [(DLSS, "DLSS: ngx"), (FSR, "FSR: ffx"), (DLSS_RR, "DLSS Ray Reconstruction: intel")] {
            assert_eq!(unavailable(backend, "none", &errors), format!("Not there: none. {detail}."));
        }
        for backend in [DEFAULT, OWN, 4] {
            assert_eq!(unavailable(backend, "none", &errors), "Not there: none.");
        }
        assert_eq!(unavailable(DLSS, "no hooks", &[OnceLock::new()]), "Not there: no hooks.");
    }

    #[test]
    fn rr_broken_latches_for_the_boot_and_raw_failures_do_not() {
        let broken = AtomicBool::new(false);
        let ever = AtomicBool::new(false);
        assert!(!latch_rr_broken(true, &broken, &ever));
        assert!(!broken.load(Relaxed) && !ever.load(Relaxed));
        assert!(latch_rr_broken(false, &broken, &ever));
        assert!(broken.load(Relaxed) && ever.load(Relaxed));
        // A frame reset clears `broken` for a retry but never forgets the boot's failure.
        broken.store(false, Relaxed);
        assert!(ever.load(Relaxed));
        assert!(latch_rr_broken(false, &broken, &ever));
    }

    #[test]
    fn rr_denoising_hands_back_to_stock_only_after_a_sustained_sr_fallback() {
        let mut runs = RrDenoiseRuns::new();
        for _ in 0..RR_STOCK_AFTER_FALLBACKS {
            assert!(runs.evaluated(false));
        }
        assert!(!runs.evaluated(false), "the fifth consecutive fallback restores the stock denoisers");
        for _ in 1..RR_RAW_AFTER_RECONSTRUCTIONS {
            assert!(!runs.evaluated(true));
        }
        assert!(runs.evaluated(true), "sixteen reconstructed frames bypass the stock denoisers again");

        let mut flicker = RrDenoiseRuns::new();
        for _ in 0..40 {
            for _ in 0..RR_STOCK_AFTER_FALLBACKS {
                assert!(flicker.evaluated(false));
            }
            assert!(flicker.evaluated(true), "a single RR frame resets the fallback run");
        }
    }

    #[test]
    fn rr_camera_carries_once_and_expires_on_resize() {
        let mut carry = RrCameraCarry::default();
        let sizes = [[1280, 720], [2560, 1440]];
        let matrices = [[[1.0; 4]; 4]; 2];
        assert_eq!(carry.resolve(sizes, Some(matrices)), Some(matrices));
        assert_eq!(carry.resolve(sizes, None), Some(matrices));
        assert_eq!(carry.resolve(sizes, None), None);
        for resized in [[[1920, 1080], sizes[1]], [sizes[0], [3840, 2160]]] {
            assert_eq!(carry.resolve(sizes, Some(matrices)), Some(matrices));
            assert_eq!(carry.resolve(resized, None), None);
            assert_eq!(carry.resolve(sizes, None), None);
        }
    }

    #[test]
    fn rr_camera_prefers_gpu_cbv_and_validates_degenerate_planes() {
        crate::rrhit::clear_camera();
        clear_rr_camera();
        // Without a GPU CBV or CPU camera hook, RR skips instead of feeding identity matrices.
        assert_eq!(rr_camera_matrices([2560, 1440], [0.1, 1000.0], 1.0472, true), Err(RR_NO_CAMERA));

        let cam = crate::rrhit::GpuCamera {
            world_to_view_lh: [
                [0.0, 0.0, -1.0, 0.0],
                [-1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [10.0, -20.0, 30.0, 1.0],
            ],
            scale: [1.0, 16.0 / 9.0],
        };
        crate::rrhit::note_camera(cam, crate::frame::current());

        // Degenerate NaN planes or zero render dimensions still return Err(RR_NO_CAMERA).
        assert_eq!(rr_camera_matrices([0, 1440], [0.1, 100.0], 1.0, true), Err(RR_NO_CAMERA));
        assert_eq!(rr_camera_matrices([1920, 1080], [f32::NAN, 100.0], 1.0, true), Err(RR_NO_CAMERA));

        // A valid GPU CBV produces finite non-identity matrices and caches the last valid camera.
        let lh = rr_camera_matrices([2560, 1440], [0.1, 1000.0], 1.0472, true).expect("GPU CBV camera");
        assert_eq!(lh[0], cam.world_to_view_lh);
        assert!(lh[1].iter().flatten().all(|v| v.is_finite()));
        assert!(lh[1][0][0] > 0.0 && lh[1][1][1] > 0.0);

        // Clearing the GPU camera without a reset holds the last valid non-identity camera.
        crate::rrhit::clear_camera();
        assert_eq!(rr_camera_matrices([2560, 1440], [0.1, 1000.0], 1.0472, true), Ok(lh));

        // A reset clears the last-valid cache: Err again instead of identity.
        clear_rr_camera();
        assert_eq!(rr_camera_matrices([2560, 1440], [0.1, 1000.0], 1.0472, true), Err(RR_NO_CAMERA));
    }

    /// The render size for an output and a scale asked for.
    fn rendered(width: i32, height: i32, scale: f64) -> (i32, i32) {
        scaled_size(width, height, lit_scale(width, height, scale))
    }

    #[test]
    fn a_render_size_stays_within_the_tiles_the_lighting_lists() {
        assert_eq!(rendered(5120, 1440, 1.0), (4096, 1152));
        assert_eq!(rendered(5120, 2880, 1.0), (4096, 2304));
        assert_eq!(rendered(7680, 2160, 2.0 / 3.0), (4096, 1152));
        for (width, height) in [(5120, 1440), (5120, 2160), (5120, 2880), (7680, 2160), (7680, 4320), (2160, 5120)] {
            for scale in [1.0, 0.95, 0.81, 0.8, 0.77, 0.58, 1.0 / 3.0] {
                let (w, h) = rendered(width, height, scale);
                let tile = [(w - 1) / GRID, (h - 1) / GRID];
                assert!(tile.iter().all(|&t| t < MAX_TILES), "{width}x{height} at {scale}: {w}x{h}");
            }
        }
    }

    #[test]
    fn a_render_size_the_lighting_reaches_is_the_one_asked_for() {
        assert_eq!(rendered(5120, 1440, f64::from(0.77f32)), (3936, 1104));
        assert_eq!(rendered(5120, 1440, f64::from(2.0f32 / 3.0)), (3408, 960));
        assert_eq!(rendered(5120, 1440, 0.5), (2560, 720));
        for (width, height) in [(1920, 1080), (2560, 1440), (3440, 1440), (3840, 2160)] {
            for scale in [1.0, 0.77, 0.5] {
                assert_eq!(lit_scale(width, height, scale), scale);
            }
        }
        assert_eq!(rendered(3840, 2160, 1.0), (3840, 2160));
    }

    /// Each mode's render width on the title's grid, at the common output
    /// widths, gives that mode's perf-quality value.
    #[test]
    fn perf_quality_by_mode_on_the_grid() {
        // Ultra Quality is told as MaxQuality: NGX refuses 4.
        let modes = [(1.0, 5), (0.77, 2), (2.0 / 3.0, 2), (0.58, 1), (0.5, 0), (1.0 / 3.0, 3)];
        for output in [1280, 1920, 2560, 3440, 3840] {
            for (scale, expected) in modes {
                let lines = (f64::from(output) * scale / f64::from(GRID) + 0.5).floor() as i32;
                let width = lines.min(output / GRID).max(1) * GRID;
                assert_eq!(perf_quality(width as f32 / output as f32), expected, "{output} at {scale}");
            }
        }
    }

    #[test]
    fn rr_presets_follow_the_header() {
        assert_eq!(rr_preset("default"), Some(0));
        assert_eq!(rr_preset(""), Some(0));
        assert_eq!(rr_preset("D"), Some(4));
        assert_eq!(rr_preset(" f "), Some(6));
        // A to C are gone, G on revert to the default: refused.
        assert_eq!(rr_preset("a"), None);
        assert_eq!(rr_preset("g"), None);
    }

    #[test]
    fn rr_preset_alias_precedence() {
        assert_eq!(resolve_rr_preset_env(None, None), None);
        assert_eq!(resolve_rr_preset_env(None, Some("f")), Some(RR_PRESET_F));
        assert_eq!(resolve_rr_preset_env(None, Some("E")), Some(RR_PRESET_E));
        assert_eq!(resolve_rr_preset_env(None, Some("default")), Some(RR_PRESET_DEFAULT));
        assert_eq!(resolve_rr_preset_env(None, Some("invalid")), None);
        // Primary LARP_DLSS_RR_PRESET always takes precedence over LARP_RR_PRESET.
        assert_eq!(resolve_rr_preset_env(Some("d"), Some("f")), Some(RR_PRESET_D));
        assert_eq!(resolve_rr_preset_env(Some("default"), Some("e")), Some(RR_PRESET_DEFAULT));
        assert_eq!(resolve_rr_preset_env(Some(""), Some("f")), Some(RR_PRESET_DEFAULT));
        assert_eq!(resolve_rr_preset_env(Some("invalid"), Some("f")), None);
    }

    #[test]
    fn reactive_mode_env_parsing_and_binding_are_decoupled_from_rr() {
        assert_eq!(parse_reactive_env(None), ReactiveMode::Off);
        assert_eq!(parse_reactive_env(Some("")), ReactiveMode::Off);
        assert_eq!(parse_reactive_env(Some("0")), ReactiveMode::Off);
        assert_eq!(parse_reactive_env(Some("off")), ReactiveMode::Off);
        assert_eq!(parse_reactive_env(Some("false")), ReactiveMode::Off);
        for on in ["1", "on", "TRUE", "yes"] {
            assert_eq!(parse_reactive_env(Some(on)), ReactiveMode::PresetF, "{on}");
        }
        for force in ["force", "FORCE", "all"] {
            assert_eq!(parse_reactive_env(Some(force)), ReactiveMode::Force, "{force}");
        }
        assert!(!ReactiveMode::Off.binds(false, PRESET_F));
        assert!(!ReactiveMode::Off.binds(true, PRESET_F));
        assert!(ReactiveMode::PresetF.binds(false, PRESET_F));
        assert!(!ReactiveMode::PresetF.binds(false, PRESET_M));
        assert!(!ReactiveMode::PresetF.binds(true, PRESET_F));
        assert!(ReactiveMode::Force.binds(false, PRESET_M));
        assert!(ReactiveMode::Force.binds(true, PRESET_M));
    }

    #[test]
    fn the_pointer_overload_is_last_declared() {
        // `nvsdk_ngx_params.h` declares Set for u64, f32, f64, u32, i32,
        // D3D11, D3D12, void*: the pointer's slot is the last in declared
        // order and the first in reverse.
        let [reverse, declared] = LAYOUTS;
        assert_eq!((reverse.set_pointer, reverse.set_d3d12, reverse.set_i32), (0, 1, 3));
        assert_eq!((declared.set_pointer, declared.set_d3d12, declared.set_i32), (7, 6, 4));
    }

    #[test]
    fn an_upscaler_not_there_falls_back_to_fsr() {
        // An AMD or Intel card: no NGX, FSR's runtime there.
        let fsr_only = |u: u32| u == FSR || u == OWN;
        for asked in [DEFAULT, DLSS, DLSS_RR, FSR] {
            assert_eq!(pick(asked, fsr_only), FSR);
        }
        assert_eq!(pick(OWN, fsr_only), OWN);
        // NVIDIA: DLSS by default, RR only when asked, RR without its model is DLSS.
        let all = |_: u32| true;
        assert_eq!(pick(DEFAULT, all), DLSS);
        assert_eq!(pick(DLSS_RR, all), DLSS_RR);
        assert_eq!(pick(FSR, all), FSR);
        assert_eq!(pick(DLSS_RR, |u: u32| u != DLSS_RR), DLSS);
        // Neither: the title's own.
        assert_eq!(pick(DLSS, |u: u32| u == OWN), OWN);
    }

    #[test]
    fn rr_is_asked_only_by_name() {
        ask_upscaler(Some(DLSS_RR));
        assert_eq!(ASKED_UPSCALER.load(Relaxed), DLSS_RR);
        ask_upscaler(Some(9));
        assert_eq!(ASKED_UPSCALER.load(Relaxed), DEFAULT);
        assert_eq!(name(DLSS_RR), "DLSS Ray Reconstruction");
    }

    #[test]
    fn upscaler_picked_by_what_is_ready() {
        let gtx = |u| u == FSR || u == OWN;
        let rtx = |_| true;
        let none = |u| u == OWN;
        assert_eq!(pick(DEFAULT, rtx), DLSS);
        assert_eq!(pick(DEFAULT, gtx), FSR);
        assert_eq!(pick(DEFAULT, none), OWN);
        assert_eq!(pick(DLSS, gtx), FSR);
        assert_eq!(pick(DLSS, none), OWN);
        assert_eq!(pick(FSR, none), OWN);
        assert_eq!(pick(OWN, rtx), OWN);
    }

    #[test]
    fn sanitizes_nonfinite_and_out_of_range_dlss_scalars() {
        assert_eq!(sanitize_jitter([0.25, -0.5]), [0.25, -0.5]);
        assert_eq!(sanitize_jitter([f32::NAN, f32::INFINITY]), [0.0, 0.0]);
        assert_eq!(sanitize_jitter([f32::NEG_INFINITY, 0.125]), [0.0, 0.125]);

        assert_eq!(sanitize_mv_scale([1.0, 2.0]), [1.0, 2.0]);
        assert_eq!(sanitize_mv_scale([-1.0, -0.5]), [-1.0, -0.5]);
        assert_eq!(sanitize_mv_scale([0.0, -0.0]), [1.0, 1.0]);
        assert_eq!(sanitize_mv_scale([f32::NAN, f32::INFINITY]), [1.0, 1.0]);
        assert_eq!(sanitize_mv_scale([f32::NEG_INFINITY, -0.25]), [1.0, -0.25]);

        assert_eq!(sanitize_scalars(2.5, 8.3), (2.5, 8.3));
        assert_eq!(sanitize_scalars(1.0, 0.0), (1.0, 0.0));
        assert_eq!(sanitize_scalars(0.0, -1.0), (1.0, 16.667));
        assert_eq!(sanitize_scalars(-0.5, f32::NAN), (1.0, 16.667));
        assert_eq!(sanitize_scalars(f32::NAN, f32::INFINITY), (1.0, 16.667));
        assert_eq!(sanitize_scalars(f32::INFINITY, f32::NEG_INFINITY), (1.0, 16.667));
    }

    #[test]
    fn only_a_finite_positive_pre_exposure_reaches_dlss() {
        // Upstream larpcity PR 6894's cases, on this tree's existing
        // sanitize_scalars (the pre-exposure half was already here).
        assert_eq!(sanitize_scalars(0.25, 16.0).0, 0.25);
        assert_eq!(sanitize_scalars(4.0, 16.0).0, 4.0);
        for bad in [0.0, -0.0, -1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(sanitize_scalars(bad, 16.0).0, 1.0, "{bad}");
        }
    }

    #[test]
    fn a_feature_renders_at_most_the_output_and_at_least_the_dispatch() {
        // The usual case: the context's largest render size, under the output.
        assert_eq!(feature_render([1707, 960], [1280, 720], [2560, 1440], true), [1707, 960]);
        // A context declared larger than its output: held to the output.
        assert_eq!(feature_render([3840, 2160], [1707, 960], [2560, 1440], true), [2560, 1440]);
        // A dispatch past the context's largest: the dispatch's size.
        assert_eq!(feature_render([1280, 720], [1707, 960], [2560, 1440], true), [1707, 960]);
        // Native: the output.
        assert_eq!(feature_render([2560, 1440], [2560, 1440], [2560, 1440], true), [2560, 1440]);
    }

    #[test]
    fn feature_render_with_the_guards_off_is_the_old_largest_size() {
        assert_eq!(feature_render([3840, 2160], [1707, 960], [2560, 1440], false), [3840, 2160]);
        assert_eq!(feature_render([1707, 960], [1280, 720], [2560, 1440], false), [1707, 960]);
        assert_eq!(feature_render([1280, 720], [1707, 960], [2560, 1440], false), [1707, 960]);
    }

    #[test]
    fn dlss_input_guards_on_unless_turned_off() {
        assert!(dlss_input_guards_from(None));
        assert!(dlss_input_guards_from(Some("1")));
        assert!(dlss_input_guards_from(Some("yes")));
        for off in ["0", "off", "OFF", " false ", "False"] {
            assert!(!dlss_input_guards_from(Some(off)), "{off}");
        }
    }

    #[test]
    fn rr_hold_frames_reads_default_clamps_and_zero_off() {
        assert_eq!(rr_hold_frames_from(None), 8);
        assert_eq!(rr_hold_frames_from(Some("")), 8);
        assert_eq!(rr_hold_frames_from(Some(" 12 ")), 12);
        assert_eq!(rr_hold_frames_from(Some("0")), 0);
        assert_eq!(rr_hold_frames_from(Some("999")), 60);
        assert_eq!(rr_hold_frames_from(Some("junk")), 8);
    }

    #[test]
    fn ngx_release_async_defaults_on_and_falls_back_when_nothing_takes_it() {
        for on in [None, Some(""), Some("1"), Some("on"), Some("yes"), Some("junk")] {
            assert!(ngx_release_async_from(on), "{on:?}");
        }
        for off in ["0", "off", " OFF ", "false", "no", "No"] {
            assert!(!ngx_release_async_from(Some(off)), "{off:?}");
        }
        use std::cell::RefCell;
        // Async with a live receiver: queued, sync not called.
        let (tx, rx) = std::sync::mpsc::channel::<(usize, usize)>();
        let tx = Box::leak(Box::new(tx));
        let synced = RefCell::new(Vec::new());
        dispatch_release(11, 22, true, || Some(tx), |h, p| synced.borrow_mut().push((h, p)));
        assert!(synced.borrow().is_empty());
        assert_eq!(rx.try_recv(), Ok((11, 22)));
        // No queue or a dead receiver: synchronous fallback.
        dispatch_release(3, 4, true, || None, |h, p| synced.borrow_mut().push((h, p)));
        drop(rx);
        dispatch_release(5, 6, true, || Some(&*tx), |h, p| synced.borrow_mut().push((h, p)));
        dispatch_release(7, 8, false, || Some(&*tx), |h, p| synced.borrow_mut().push((h, p)));
        assert_eq!(*synced.borrow(), [(3, 4), (5, 6), (7, 8)]);
    }

    #[test]
    fn rr_feature_reset_is_on_by_default_and_switchable() {
        for on in [None, Some(""), Some("1"), Some("on"), Some("yes"), Some("junk")] {
            assert!(rr_feature_reset_from(on), "{on:?}");
        }
        for off in ["0", "off", " OFF ", "false", "no", "No"] {
            assert!(!rr_feature_reset_from(Some(off)), "{off:?}");
        }
        // A newly made RR feature resets; SR features and off keep old behaviour.
        assert!(eval_reset_for(false, true, false, true, true));
        assert!(!eval_reset_for(false, true, false, true, false));
        assert!(!eval_reset_for(false, false, false, true, true));
        assert!(eval_reset_for(false, true, true, false, false));
        assert!(eval_reset_for(true, false, false, false, false));
        // A held reset is consumed for RR, not for SR.
        assert!(eval_reset_for(false, true, true, true, true));
    }

    #[test]
    fn rr_miss_hold_only_takes_short_misses_while_sr_is_not_resident() {
        // (hold, last RR dispatch, this dispatch, same output, RR ready, SR resident), held
        let cases = [
            ((8, 100, 101, true, true, false), true),
            ((8, 100, 108, true, true, false), true),
            ((8, 100, 109, true, true, false), false), // longer miss: SR as before
            ((8, 100, 101, false, true, false), false), // another output
            ((8, 100, 101, true, true, true), false),  // SR resident: used
            ((0, 100, 101, true, true, false), false), // switched off
            ((8, 0, 1, true, true, false), false),     // no RR frame yet
            ((8, 100, 101, true, false, false), false), // RR cannot run
        ];
        for ((hold, last, at, same, ready, resident), held) in cases {
            let got = hold_rr_miss(hold, last, at, same, ready, resident);
            assert_eq!(got, held, "{hold} {last} {at} {same} {ready} {resident}");
        }
    }
}

#[cfg(test)]
mod rr_raw_tests {
    use super::*;

    thread_local! {
        static RAW_REPORTS: std::cell::RefCell<Vec<Option<bool>>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    fn record_raw_report(reconstructed: Option<bool>) -> bool {
        RAW_REPORTS.with(|reports| reports.borrow_mut().push(reconstructed));
        reconstructed == Some(true)
    }

    fn raw_reports() -> Vec<Option<bool>> {
        RAW_REPORTS.with(|reports| std::mem::take(&mut *reports.borrow_mut()))
    }

    #[test]
    fn rr_raw_evaluate_that_leaves_by_any_exit_reports_exactly_once() {
        let early_return = || {
            let _exit = RawExit::new(true, record_raw_report);
        };
        early_return();
        assert_eq!(raw_reports(), [None], "an exit that never reached the evaluate reports that nothing ran");

        let mut exit = RawExit::new(true, record_raw_report);
        assert!(exit.report(Some(true)));
        drop(exit);
        assert_eq!(raw_reports(), [Some(true)], "a reported evaluate is not reported again on the way out");

        let mut refused = RawExit::new(true, record_raw_report);
        assert!(!refused.report(Some(false)));
        drop(refused);
        assert_eq!(raw_reports(), [Some(false)]);

        drop(RawExit::new(false, record_raw_report));
        assert_eq!(raw_reports(), [], "the control: an evaluate that owes no report sends none");
        let mut stock = RawExit::new(false, record_raw_report);
        stock.report(Some(true));
        drop(stock);
        assert_eq!(raw_reports(), [Some(true)], "its own result still goes through the one report call");
    }

    #[test]
    fn rr_hit_distance_param_explicitly_clears_persistent_ngx_map_when_missing_or_unwanted() {
        use std::collections::HashMap;
        use std::ffi::{CStr, c_void};

        #[repr(C)]
        struct FakeParams {
            head: Params,
            entries: HashMap<String, usize>,
        }

        unsafe extern "C" fn fake_set_d3d12(params: *mut Params, name: *const u8, value: *mut c_void) {
            let fake = unsafe { &mut *(params as *mut FakeParams) };
            let key = unsafe { CStr::from_ptr(name.cast()) }.to_string_lossy().into_owned();
            fake.entries.insert(key, value as usize);
        }

        unsafe extern "C" fn fake_set_ptr(params: *mut Params, name: *const u8, value: *mut c_void) {
            let fake = unsafe { &mut *(params as *mut FakeParams) };
            let key = unsafe { CStr::from_ptr(name.cast()) }.to_string_lossy().into_owned();
            fake.entries.insert(key, value as usize);
        }

        let mut vtable = [0usize; 17];
        let layout = LAYOUTS[0];
        vtable[layout.set_d3d12] = fake_set_d3d12 as *const () as usize;
        vtable[layout.set_pointer] = fake_set_ptr as *const () as usize;
        let mut fake = FakeParams {
            head: Params { vtable: vtable.as_ptr() },
            entries: HashMap::new(),
        };
        let map = Map { params: (&raw mut fake.head), layout };

        let guides = [0xA100usize as *mut c_void, 0xA200usize as *mut c_void, 0xA300usize as *mut c_void];
        let mut camera = [[[0.0f32; 4]; 4]; 2];
        let tex_a = 0x1000_1000usize as *mut c_void;
        let tex_b = 0x2000_2000usize as *mut c_void;
        let tex_c = 0x3000_3000usize as *mut c_void;

        // Frame 1: valid guide -> binds guides, camera matrices, and tex_a.
        bind_rr_guide_params(&map, guides, tex_a, true, true, &mut camera);
        assert_eq!(fake.entries.get("DLSS.Input.DiffuseAlbedo").copied(), Some(guides[0] as usize));
        assert_eq!(fake.entries.get("DLSS.Input.SpecularAlbedo").copied(), Some(guides[1] as usize));
        assert_eq!(fake.entries.get("GBuffer.Normals").copied(), Some(guides[2] as usize));
        assert_eq!(fake.entries.get("DLSSD.SpecularHitDistance").copied(), Some(tex_a as usize));
        assert_eq!(fake.entries.get("WorldToViewMatrix").copied(), Some(camera[0].as_ptr() as usize));
        assert_eq!(fake.entries.get("ViewToClipMatrix").copied(), Some(camera[1].as_ptr() as usize));

        // Frame 2: failed snapshot -> MUST explicitly clear persistent map entry to null (not retain tex_a).
        bind_rr_guide_params(&map, guides, tex_a, true, false, &mut camera);
        assert_eq!(fake.entries.get("DLSSD.SpecularHitDistance").copied(), Some(0));

        // Frame 3: valid guide after recovery -> binds tex_b.
        bind_rr_guide_params(&map, guides, tex_b, true, true, &mut camera);
        assert_eq!(fake.entries.get("DLSSD.SpecularHitDistance").copied(), Some(tex_b as usize));

        // Frame 4: resize allocates new output tex_c, followed by failed snapshot -> clears to null.
        bind_rr_guide_params(&map, guides, tex_c, true, true, &mut camera);
        assert_eq!(fake.entries.get("DLSSD.SpecularHitDistance").copied(), Some(tex_c as usize));
        bind_rr_guide_params(&map, guides, tex_c, true, false, &mut camera);
        assert_eq!(fake.entries.get("DLSSD.SpecularHitDistance").copied(), Some(0));

        // Frame 5: wanted=false even with has_hit=true -> explicitly null.
        bind_rr_guide_params(&map, guides, tex_c, true, true, &mut camera);
        bind_rr_guide_params(&map, guides, tex_c, false, true, &mut camera);
        assert_eq!(fake.entries.get("DLSSD.SpecularHitDistance").copied(), Some(0));
    }
}

/// Replaces non-finite jitter offsets with `0.0` before passing to NGX.
fn sanitize_jitter(jitter: [f32; 2]) -> [f32; 2] {
    jitter.map(|v| if v.is_finite() { v } else { 0.0 })
}

/// Replaces zero (`±0.0`) or non-finite motion-vector scale components with `1.0`
/// before passing to NGX, preserving valid negative scales.
fn sanitize_mv_scale(scale: [f32; 2]) -> [f32; 2] {
    scale.map(|v| if v.is_finite() && v != 0.0 { v } else { 1.0 })
}

/// Replaces non-positive/non-finite pre-exposure and negative/non-finite frame deltas.
fn sanitize_scalars(pre_exposure: f32, frame_ms: f32) -> (f32, f32) {
    let pre = if pre_exposure.is_finite() && pre_exposure > 0.0 {
        pre_exposure
    } else {
        1.0
    };
    let delta = if frame_ms.is_finite() && frame_ms >= 0.0 {
        frame_ms
    } else {
        16.667
    };
    (pre, delta)
}

/// Whether `LARP_DLSS_INPUT_GUARDS` leaves the guards on: unset, or anything
/// but `0` / `off` / `false` (trimmed, any case).
fn dlss_input_guards_from(value: Option<&str>) -> bool {
    !value.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false"))
}

/// `LARP_DLSS_INPUT_GUARDS` (default on; `0`/`off`/`false` restores the old
/// feature render size exactly): the render size a DLSS feature is made for
/// is held to the output (NGX refuses a feature whose render size is larger
/// than its output), and never below the dispatch's own render size.
/// Adapted from larpcity/larp PR 6894 (gamingwithhomie, GPL-3.0-or-later;
/// from VODKA). The PR's pre-exposure guard needs no switch here:
/// [`sanitize_scalars`] already sends only a finite, above-0 pre-exposure
/// (else 1) and predates this port, so it stays on in both states.
fn dlss_input_guards() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = dlss_input_guards_from(std::env::var("LARP_DLSS_INPUT_GUARDS").ok().as_deref());
        crate::said_switch(
            "LARP_DLSS_INPUT_GUARDS",
            on,
            "DLSS: the feature render size is held to the output size",
        )
    })
}

/// The render size a DLSS feature is made for: with the guards on, the
/// context's largest render size held to the output (an upscaler never
/// renders more than it shows) and never smaller than this dispatch's
/// render size; with them off, the old largest-of-context-and-dispatch.
fn feature_render(max_render: [u32; 2], render: [u32; 2], output: [u32; 2], guards_on: bool) -> [u32; 2] {
    if guards_on {
        std::array::from_fn(|i| max_render[i].min(output[i]).max(render[i]))
    } else {
        std::array::from_fn(|i| max_render[i].max(render[i]))
    }
}

#[cfg(test)]
mod beer_rr_contract_tests {
    use super::*;

    #[test]
    fn rr_exposure_contract_aligns_with_streamline_dlss_d_entry() {
        // RR never sets DLSS_AUTO_EXPOSURE (0x40); binds ExposureTexture when present and NULL when absent.
        assert_eq!(resolve_exposure_contract(true, true, true, false), (false, true));
        assert_eq!(resolve_exposure_contract(true, true, false, false), (false, false));
        assert_eq!(resolve_exposure_contract(true, false, true, false), (false, true));
        assert_eq!(resolve_exposure_contract(true, false, false, false), (false, false));
        // SR preserves FFX_AUTO_EXPOSURE and auto-exposure behavior.
        assert_eq!(resolve_exposure_contract(false, true, true, false), (true, true));
        assert_eq!(resolve_exposure_contract(false, false, false, false), (true, false));
        assert_eq!(resolve_exposure_contract(false, false, true, true), (true, false));
        assert_eq!(resolve_exposure_contract(false, false, true, false), (false, true));
    }

    #[test]
    fn rr_preset_f_is_driver_gated_at_580() {
        assert_eq!(rr_render_preset_for_driver(RR_PRESET_DEFAULT, Some(580_00)), (RR_PRESET_F, false));
        assert_eq!(rr_render_preset_for_driver(RR_PRESET_DEFAULT, Some(591_44)), (RR_PRESET_F, false));
        assert_eq!(rr_render_preset_for_driver(RR_PRESET_DEFAULT, Some(576_80)), (RR_PRESET_E, true));
        assert_eq!(rr_render_preset_for_driver(RR_PRESET_DEFAULT, None), (RR_PRESET_DEFAULT, false));
        assert_eq!(rr_render_preset_for_driver(RR_PRESET_F, Some(579_99)), (RR_PRESET_E, true));
        assert_eq!(rr_render_preset_for_driver(RR_PRESET_F, Some(580_00)), (RR_PRESET_F, false));
        assert_eq!(rr_render_preset_for_driver(RR_PRESET_D, Some(576_80)), (RR_PRESET_D, false));
        let hints = rr_preset_hints(RR_PRESET_F);
        assert_eq!(hints.len(), 6);
        assert!(hints.iter().all(|(_, v)| *v == RR_PRESET_F));
    }

    #[test]
    fn jitter_phase_count_enforces_32_floor_for_rr_and_8_when_disabled() {
        // Default RR: 32-phase floor even at DLAA / Quality.
        assert_eq!(jitter_phase_count_with(2560, 2560, true, true), 32);
        assert_eq!(jitter_phase_count_with(1707, 2560, true, true), 32);
        assert_eq!(jitter_phase_count_with(1280, 3840, true, true), 72);
        // Opt-out (LARP_DLSS_JITTER_32=0/off/false): restores 8-phase floor.
        assert_eq!(jitter_phase_count_with(2560, 2560, true, false), 8);
        assert_eq!(jitter_phase_count_with(1707, 2560, true, false), 18);
        assert_eq!(parse_jitter_32(Some("1")), Some(true));
        assert_eq!(parse_jitter_32(Some("off")), Some(false));
        assert_eq!(parse_jitter_32(Some("0")), Some(false));
        assert_eq!(parse_jitter_32(Some("false")), Some(false));
        assert_eq!(parse_jitter_32(None), None);
    }

    #[test]
    fn rr_mask_mode_defaults_to_bias_supports_responsivity_and_off() {
        assert_eq!(parse_rr_mask_env(None), RrMaskMode::Bias);
        assert_eq!(parse_rr_mask_env(Some("")), RrMaskMode::Bias);
        assert_eq!(parse_rr_mask_env(Some("bias")), RrMaskMode::Bias);
        assert_eq!(parse_rr_mask_env(Some("resp")), RrMaskMode::Responsivity);
        assert_eq!(parse_rr_mask_env(Some("responsivity")), RrMaskMode::Responsivity);
        assert_eq!(parse_rr_mask_env(Some("off")), RrMaskMode::Off);
        assert_eq!(parse_rr_mask_env(Some("0")), RrMaskMode::Off);
        assert!(parse_rr_sanitize_color_env(None));
        assert!(!parse_rr_sanitize_color_env(Some("0")));
        assert!(!parse_rr_sanitize_color_env(Some("off")));
        assert!(!parse_rr_sanitize_color_env(Some("false")));
        let dummy = 0x1234usize as *mut c_void;
        assert_eq!(rr_mask_binding(RrMaskMode::Bias, dummy), (dummy, std::ptr::null_mut()));
        assert_eq!(rr_mask_binding(RrMaskMode::Responsivity, dummy), (std::ptr::null_mut(), dummy));
        assert_eq!(rr_mask_binding(RrMaskMode::Off, dummy), (std::ptr::null_mut(), std::ptr::null_mut()));
    }

    #[test]
    fn plan_guide_steps_deduplicates_skips_aliases_and_rejects_undefined() {
        let ok = plan_guide_steps(&[
            Some((10, false, Some(1))),
            Some((10, false, Some(1))),
            Some((20, true, Some(crate::barriers::LAYOUT_UNDEFINED))),
            Some((30, false, None)),
        ]);
        assert_eq!(ok, Ok(vec![GuideStep { at: 0, before: 1 }]));
        let err = plan_guide_steps(&[
            Some((10, false, Some(1))),
            Some((20, false, Some(crate::barriers::LAYOUT_UNDEFINED))),
        ]);
        assert_eq!(err, Err(GuideUndefined { slot: 1 }));
    }

    #[test]
    fn rr_feature_reuse_requires_exact_render_size() {
        assert!(feature_size_fits(true, [1707, 960], [1707, 960]));
        assert!(!feature_size_fits(true, [1920, 1080], [1707, 960]));
        assert!(!feature_size_fits(true, [1707, 960], [1920, 1080]));
        // SR may still reuse a larger feature for a smaller render rect.
        assert!(feature_size_fits(false, [1920, 1080], [1707, 960]));
        assert!(!feature_size_fits(false, [1280, 720], [1707, 960]));
    }

    #[test]
    fn sr_idle_release_and_low_memory_follow_lmb_rules() {
        for on in [None, Some(""), Some("1"), Some("on"), Some("true"), Some("yes")] {
            assert!(sr_idle_release_flag(on), "{on:?}");
        }
        for off in ["0", "off", "OFF", "false", "no"] {
            assert!(!sr_idle_release_flag(Some(off)), "{off:?}");
        }
        for on in ["1", "on", "TRUE", "yes"] {
            assert!(low_memory_flag(Some(on)), "{on:?}");
        }
        for off in [None, Some(""), Some("0"), Some("off"), Some("false"), Some("no")] {
            assert!(!low_memory_flag(off), "{off:?}");
        }
        assert_eq!(sr_room(false, 24 * 1024, false, true, false), SrRoom::Resident);
        assert_eq!(sr_room(false, 12 * 1024, false, true, false), SrRoom::Release);
        assert_eq!(sr_room(true, 24 * 1024, false, true, false), SrRoom::Release);
        assert_eq!(sr_room(false, 24 * 1024, false, false, false), SrRoom::Release);
        assert_eq!(sr_room(false, 16 * 1024, false, true, true), SrRoom::Release);
        assert_eq!(sr_room(false, 24 * 1024, true, true, false), SrRoom::Pressed);
        assert!(should_release_sr_before_rr_create(true, SrRoom::Release, false));
        assert!(should_release_sr_before_rr_create(true, SrRoom::Pressed, false));
        assert!(should_release_sr_before_rr_create(true, SrRoom::Resident, true));
        assert!(!should_release_sr_before_rr_create(true, SrRoom::Resident, false));
        assert!(!should_release_sr_before_rr_create(false, SrRoom::Pressed, true));
    }
}
