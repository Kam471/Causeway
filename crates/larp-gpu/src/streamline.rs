//! NVIDIA Streamline (`sl.interposer.dll` and its plugins): DLSS frame
//! generation, generated, presented and paced by Streamline itself, with
//! Reflex through Streamline as DLSS-G requires. It is how the layer does
//! DLSS frame generation ([`crate::dlssfg`]); pacing generated frames is
//! what Streamline is for, and the layer has no pacing of its own for them.
//!
//! Set up at the start of every run whose folder has the files, on a card
//! and driver that support DLSS frame generation: Streamline has to be
//! there before the swap chain is made, which is then made through
//! Streamline's factory and is Streamline's proxy (Present, GetBuffer,
//! ResizeBuffers and GetCurrentBackBufferIndex go through it), with frame
//! generation on or off. The integration is Streamline's "manual hooking":
//! the device and queues stay the system's; only the factory, and through
//! it the swap chain, are Streamline's. Where it is not set up (no files,
//! another card, an old driver) the swap chain is the system's, Reflex is
//! the driver's own ([`crate::reflex`]) and DLSS frame generation is not
//! offered.
//!
//! The files are looked for in `LARP_STREAMLINE_DIR`, else in the folder
//! `streamline` beside the program: `sl.interposer.dll` (its signature is
//! checked before it is loaded; it checks its plugins' itself), `sl.common`,
//! `sl.dlss_g`, `sl.reflex`, `sl.pcl` and the model `nvngx_dlssg.dll`.
//! Streamline sets NVIDIA's NGX up in the process with its plugin folders as
//! NGX's model folders, and the layer's own NGX set-up for DLSS upscaling
//! ([`crate::dlss`]) then finds its model only there: with Streamline up and
//! `nvngx_dlss.dll` in `LARP_DLSS_PATH` alone, NGX answers "feature not
//! found" (0xBAD00004). So `LARP_DLSS_PATH` is Streamline's second plugin
//! folder, after its own.
//!
//! Per frame of the title, at its present (`crate::dlssfg`): its camera as
//! Streamline's constants, its depth and motion vectors (the layer's copies
//! of them) and, where the title lays its interface over its picture as
//! planes of their own, its picture without them as the HUD-less colour,
//! tagged on a list of ours that runs before the present; then the present,
//! which Streamline turns into the title's frame and the generated ones,
//! each shown at its time. The frame's number is the one Reflex's markers
//! carry ([`crate::reflex`]), so the constants and the present match.

use std::ffi::{CStr, c_char, c_void};
use std::sync::{Mutex, OnceLock, RwLock, TryLockError};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::{ID3D12Device, ID3D12GraphicsCommandList, ID3D12Resource};
use windows::Win32::Graphics::Dxgi::IDXGIFactory2;
use windows::core::Interface;

/// Streamline 2.14.16, the SDK these structures are from.
const SDK_VERSION: u64 = (2 << 48) | (14 << 32) | (16 << 16) | 0xfedc;

const FEATURE_REFLEX: u32 = 3;
const FEATURE_PCL: u32 = 4;
const FEATURE_DLSS_G: u32 = 1000;

/// `PreferenceFlags`.
const DISABLE_CL_STATE_TRACKING: u64 = 1 << 0;
/// `PreferenceFlags::eDisableDebugText`: no on-screen debug text. Bit 1 as
/// the other forks' bindings and the SDK's enum order have it; the SDK header
/// itself is not in this tree, so this is not proven here.
const DISABLE_DEBUG_TEXT: u64 = 1 << 1;
const USE_MANUAL_HOOKING: u64 = 1 << 2;
/// Needed for slSetTagForFrame (tags by frame token); without it every tag is refused.
const USE_FRAME_BASED_RESOURCE_TAGGING: u64 = 1 << 7;

const BUFFER_DEPTH: u32 = 0;
const BUFFER_MOTION_VECTORS: u32 = 1;
const BUFFER_HUDLESS: u32 = 2;
/// The rotation distortion field Frame Warp tags for DLSS-G (SDK kind).
const BUFFER_DISTORTION: u32 = 50;
/// The back buffer: tagged with a null resource (Streamline knows the one it
/// is about to present) only to say what part of it frame generation runs on.
/// Its number is the SDK's, as the other layers that tag it have it.
const BUFFER_BACKBUFFER: u32 = 53;

/// `ResourceLifecycle::eOnlyValidNow`: Streamline copies the resource on
/// the list it is tagged with.
const ONLY_VALID_NOW: u32 = 0;

/// `DLSSGFlags::eRetainResourcesWhenOff`.
const RETAIN_RESOURCES_WHEN_OFF: u32 = 1 << 3;

const INVALID_FLOAT: f32 = f32::MAX;

#[repr(C)]
#[derive(Clone, Copy)]
struct Guid(u32, u16, u16, [u8; 8]);

/// `sl::BaseStructure`.
#[repr(C)]
struct Base {
    next: *mut c_void,
    kind: Guid,
    version: usize,
}

impl Base {
    const fn new(kind: Guid, version: usize) -> Self {
        Base { next: std::ptr::null_mut(), kind, version }
    }
}

#[repr(C)]
struct Preferences {
    base: Base,
    show_console: bool,
    log_level: u32,
    paths_to_plugins: *const *const u16,
    num_paths_to_plugins: u32,
    path_to_logs_and_data: *const u16,
    allocate_callback: *const c_void,
    release_callback: *const c_void,
    log_message_callback: Option<unsafe extern "C" fn(u32, *const c_char)>,
    flags: u64,
    features_to_load: *const u32,
    num_features_to_load: u32,
    application_id: u32,
    engine: u32,
    engine_version: *const c_char,
    project_id: *const c_char,
    render_api: u32,
}

/// `sl::AdapterInfo`.
#[repr(C)]
struct AdapterInfo {
    base: Base,
    device_luid: *mut u8,
    device_luid_size_in_bytes: u32,
    vk_physical_device: *mut c_void,
}

#[repr(C)]
struct Viewport {
    base: Base,
    value: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct Extent {
    pub top: u32,
    pub left: u32,
    pub width: u32,
    pub height: u32,
}

#[repr(C)]
struct Resource {
    base: Base,
    kind: u8,
    native: *mut c_void,
    memory: *mut c_void,
    view: *mut c_void,
    state: u32,
    width: u32,
    height: u32,
    native_format: u32,
    mip_levels: u32,
    array_layers: u32,
    gpu_virtual_address: u64,
    flags: u32,
    usage: u32,
    internal_flags: u16,
    reserved: u16,
}

#[repr(C)]
struct ResourceTag {
    base: Base,
    resource: *mut Resource,
    kind: u32,
    lifecycle: u32,
    extent: Extent,
}

/// `sl::Constants` (version 2). Matrices are row-major, without jitter.
#[repr(C)]
pub(crate) struct Constants {
    base: Base,
    pub view_to_clip: [[f32; 4]; 4],
    pub clip_to_view: [[f32; 4]; 4],
    pub clip_to_lens_clip: [[f32; 4]; 4],
    pub clip_to_prev_clip: [[f32; 4]; 4],
    pub prev_clip_to_clip: [[f32; 4]; 4],
    /// In render pixels.
    pub jitter: [f32; 2],
    pub mvec_scale: [f32; 2],
    pub pinhole_offset: [f32; 2],
    pub position: [f32; 3],
    pub up: [f32; 3],
    pub right: [f32; 3],
    pub forward: [f32; 3],
    pub near: f32,
    pub far: f32,
    /// Vertical, radians.
    pub fov: f32,
    pub aspect: f32,
    motion_vectors_invalid_value: f32,
    pub depth_inverted: u8,
    pub camera_motion_included: u8,
    pub motion_vectors_3d: u8,
    pub reset: u8,
    pub orthographic: u8,
    pub motion_vectors_dilated: u8,
    pub motion_vectors_jittered: u8,
    pub min_relative_linear_depth_object_separation: f32,
}

impl Default for Constants {
    fn default() -> Self {
        let identity = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];
        Constants {
            base: Base::new(Guid(0xdcd35ad7, 0x4e4a, 0x4bad, [0xa9, 0x0c, 0xe0, 0xc4, 0x9e, 0xb2, 0x3a, 0xfe]), 2),
            view_to_clip: identity,
            clip_to_view: identity,
            clip_to_lens_clip: identity,
            clip_to_prev_clip: identity,
            prev_clip_to_clip: identity,
            jitter: [0.0; 2],
            mvec_scale: [1.0; 2],
            pinhole_offset: [0.0; 2],
            position: [0.0; 3],
            up: [0.0, 1.0, 0.0],
            right: [1.0, 0.0, 0.0],
            forward: [0.0, 0.0, 1.0],
            near: INVALID_FLOAT,
            far: INVALID_FLOAT,
            fov: INVALID_FLOAT,
            aspect: INVALID_FLOAT,
            motion_vectors_invalid_value: INVALID_FLOAT,
            depth_inverted: 0,
            camera_motion_included: 1,
            motion_vectors_3d: 0,
            reset: 0,
            orthographic: 0,
            motion_vectors_dilated: 0,
            motion_vectors_jittered: 0,
            min_relative_linear_depth_object_separation: 40.0,
        }
    }
}

/// `sl::DLSSGOptions` (version 5).
#[repr(C)]
struct DlssgOptions {
    base: Base,
    mode: u32,
    num_frames_to_generate: u32,
    flags: u32,
    dynamic_res_width: u32,
    dynamic_res_height: u32,
    num_back_buffers: u32,
    mvec_depth_width: u32,
    mvec_depth_height: u32,
    color_width: u32,
    color_height: u32,
    color_buffer_format: u32,
    mvec_buffer_format: u32,
    depth_buffer_format: u32,
    hudless_buffer_format: u32,
    ui_buffer_format: u32,
    on_error_callback: *const c_void,
    reserved15: u8,
    queue_parallelism_mode: u32,
    enable_user_interface_recomposition: u8,
    dynamic_target_frame_rate: f32,
}

/// `sl::DLSSGState` (version 4).
#[repr(C)]
struct DlssgState {
    base: Base,
    estimated_vram_usage_in_bytes: u64,
    status: u32,
    min_width_or_height: u32,
    num_frames_actually_presented: u32,
    num_frames_to_generate_max: u32,
    reserved4: u8,
    is_vsync_support_available: u8,
    inputs_processing_completion_fence: *mut c_void,
    last_present_inputs_processing_completion_fence_value: u64,
    is_dynamic_mfg_supported: u8,
}

/// `sl::ReflexOptions`.
#[repr(C)]
struct ReflexOptions {
    base: Base,
    mode: u32,
    frame_limit_us: u32,
    use_markers_to_optimize: bool,
    virtual_key: u16,
    id_thread: u32,
}

/// `sl::ReflexReport` (`sl_reflex.h`, `kStructVersion1`): an
/// `sl::BaseStructure` of its own (`SL_STRUCT_BEGIN`), then the fields
/// NVAPI's frame report starts with (`crate::reflex::Report`).
#[repr(C)]
#[allow(dead_code)]
struct ReflexReport {
    base: Base,
    report: crate::reflex::Report,
}

/// `sl::ReflexReport2` (`sl_reflex.h`, `kStructVersion1`), the second
/// report's fields behind their own `sl::BaseStructure`: what the frame's
/// camera cost and what a copy between adapters did.
#[repr(C)]
#[allow(dead_code)]
struct ReflexReport2 {
    base: Base,
    camera_constructed_time: u64,
    cross_adapter_copy_time_us: u32,
}

/// `sl::ReflexState` (`sl_reflex.h`, `kStructVersion2`): whether Reflex is
/// there, whether `frame_report` holds data, and the report of its last 64
/// frames. Every entry of both arrays is an `sl::BaseStructure` (32 bytes)
/// before its fields, as the SDK's default constructor makes them.
#[repr(C)]
#[allow(dead_code)]
struct ReflexState {
    base: Base,
    low_latency_available: u8,
    latency_report_available: u8,
    stats_window_message: u32,
    frame_report: [ReflexReport; 64],
    flash_indicator_driver_controlled: u8,
    frame_report2: [ReflexReport2; 64],
}

const _: () = {
    assert!(size_of::<Base>() == 32);
    assert!(size_of::<Preferences>() == 144);
    assert!(size_of::<Viewport>() == 40);
    assert!(size_of::<AdapterInfo>() == 56);
    assert!(size_of::<Resource>() == 112);
    assert!(size_of::<ResourceTag>() == 64);
    assert!(size_of::<Constants>() == 456);
    assert!(size_of::<DlssgOptions>() == 120);
    assert!(size_of::<DlssgState>() == 88);
    assert!(size_of::<ReflexOptions>() == 48);
    assert!(size_of::<ReflexReport>() == 152);
    assert!(size_of::<ReflexReport2>() == 48);
    assert!(size_of::<ReflexState>() == 12848);
    assert!(std::mem::offset_of!(ReflexState, frame_report) == 40);
    assert!(std::mem::offset_of!(ReflexState, frame_report2) == 9776);
};

type Token = *const c_void;

struct Api {
    upgrade_interface: unsafe extern "C" fn(*mut *mut c_void) -> i32,
    new_frame_token: unsafe extern "C" fn(*mut Token, *const u32) -> i32,
    set_constants: unsafe extern "C" fn(*const Constants, Token, *const Viewport) -> i32,
    set_tag_for_frame: unsafe extern "C" fn(Token, *const Viewport, *const ResourceTag, u32, *mut c_void) -> i32,
    dlssg_set_options: unsafe extern "C" fn(*const Viewport, *const DlssgOptions) -> i32,
    dlssg_get_state: unsafe extern "C" fn(*const Viewport, *mut DlssgState, *const DlssgOptions) -> i32,
    reflex_set_options: unsafe extern "C" fn(*const ReflexOptions) -> i32,
    // Optional (from larpcity PR #6897, adapted): only the meter needs it;
    // with the state gate on its absence no longer fails Streamline setup.
    reflex_get_state: Option<unsafe extern "C" fn(*mut ReflexState) -> i32>,
    reflex_sleep: unsafe extern "C" fn(Token) -> i32,
    pcl_set_marker: unsafe extern "C" fn(u32, Token) -> i32,
}

// SAFETY: function pointers into a library loaded for the whole run.
unsafe impl Send for Api {}
unsafe impl Sync for Api {}

/// `slInit`'s preference flags; `debug_text_off` adds [`DISABLE_DEBUG_TEXT`].
fn preference_flags(debug_text_off: bool) -> u64 {
    let base = USE_MANUAL_HOOKING | DISABLE_CL_STATE_TRACKING | USE_FRAME_BASED_RESOURCE_TAGGING;
    if debug_text_off { base | DISABLE_DEBUG_TEXT } else { base }
}

/// A port's switch: on unless the variable is `0` or `off`.
fn env_switch(name: &str) -> bool {
    !std::env::var(name).is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false"))
}

static API: OnceLock<Result<Api, String>> = OnceLock::new();

/// Whether Streamline is set up: the swap chain is its proxy, Reflex goes
/// through it and DLSS frame generation is there.
pub fn active() -> bool {
    matches!(API.get(), Some(Ok(_)))
}

fn api() -> Option<&'static Api> {
    API.get()?.as_ref().ok()
}

/// For the settings menu and the log: why Streamline is not set up, if it
/// is not.
pub fn status() -> Option<String> {
    match API.get() {
        Some(Err(why)) => Some(why.clone()),
        _ => None,
    }
}

/// `LARP_SL_PRELOAD=1`: start Streamline even when DLSS frame generation was
/// not requested at startup (diagnostics or an explicit override).
fn preload_requested_from(value: Option<&str>) -> bool {
    value.map(str::trim) == Some("1")
}

pub(crate) fn preload_requested() -> bool {
    preload_requested_from(std::env::var("LARP_SL_PRELOAD").ok().as_deref())
}

/// Leaves Streamline unloaded when frame generation was not requested at
/// startup: the swap chain stays the system's and Reflex the driver's own.
/// A later F10 change to DLSS-G needs a restart (the menu says why).
pub(crate) fn skip_for_fg_off() {
    let found = API.get_or_init(|| {
        let installed = folder().is_some_and(|d| d.join("sl.interposer.dll").is_file());
        Err(if installed {
            "skipped at startup (frame generation off; restart with frame generation on or LARP_SL_PRELOAD=1 to use Streamline)".to_owned()
        } else {
            "no sl.interposer.dll in the Streamline folder".to_owned()
        })
    });
    if let Err(why) = found {
        tracing::info!(
            "Streamline: not set up ({why}); no DLSS frame generation through Streamline, Reflex is the driver's own, \
             the swap chain the system's"
        );
    }
}

/// Sets Streamline up for `device`: right after the host device is made,
/// before any swap chain.
pub(crate) fn init(device: &ID3D12Device) {
    let found = API.get_or_init(|| load(device));
    match found {
        Ok(_) => tracing::info!(
            "Streamline: on; DLSS frame generation and Reflex go through it, the swap chain is its proxy"
        ),
        Err(why) => tracing::info!(
            "Streamline: not set up ({why}); no DLSS frame generation, Reflex is the driver's own, the swap chain \
             the system's"
        ),
    }
}

/// The log level Streamline is given: 1, its default, says warnings; with
/// `LARP_SL_VERBOSE=1` it is 2, verbose, which says what DLSS-G decides for
/// each present (its interpolation state and mode, bypass mode, a present it
/// skipped and why, its flip metering) — the lines a present that shows one
/// frame per title frame has to be read from.
fn log_level() -> u32 {
    if std::env::var("LARP_SL_VERBOSE").is_ok_and(|v| v.trim() == "1") { 2 } else { 1 }
}


/// The folder of Streamline's files.
fn folder() -> Option<std::path::PathBuf> {
    if let Some(dir) = larp_core::config::env_path("LARP_STREAMLINE_DIR") {
        return Some(dir);
    }
    Some(std::env::current_exe().ok()?.parent()?.join("streamline"))
}

fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    s.encode_wide().chain(Some(0)).collect()
}

unsafe extern "C" fn log_message(kind: u32, message: *const c_char) {
    if message.is_null() {
        return;
    }
    // SAFETY: Streamline's terminated message, for the call.
    let text = unsafe { CStr::from_ptr(message) }.to_string_lossy();
    let text = text.trim_end();
    match kind {
        2 => tracing::error!("Streamline: {text}"),
        1 => tracing::warn!("Streamline: {text}"),
        _ => tracing::debug!("Streamline: {text}"),
    }
}

/// `LARP_SL_NGX_CHECK` (on): before `slInit`, the NVIDIA NGX model cache is probed, and when
/// Windows denies access to it Streamline is not started (DLSS upscaling stays available).
/// `0` or `off` restores the old path. Source vodka 0.7.1 (adapted from timorjay, VODKA #979).
fn ngx_cache_check_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::switch_on("LARP_SL_NGX_CHECK"))
}

/// Streamline resolves each local plugin relative to its OTA cache during `slInit`; an access
/// denial there can leave the plugin uninitialized and crash the interposer. A missing cache is
/// normal: its nearest existing ancestor is checked, and unrelated errors are left to Streamline.
fn check_ngx_path(
    path: &std::path::Path,
    mut resolve: impl FnMut(&std::path::Path) -> std::io::Result<std::path::PathBuf>,
) -> Result<(), String> {
    use std::io::ErrorKind;
    for parent in path.ancestors() {
        match resolve(parent) {
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(e) if e.kind() == ErrorKind::PermissionDenied => {
                return Err(format!("cannot access the NVIDIA NGX model cache ({e})"));
            }
            _ => break,
        }
    }
    Ok(())
}

fn load(device: &ID3D12Device) -> Result<Api, String> {
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    crate::vendor::nvidia_only()?;
    let dir = folder().ok_or("no folder for its files")?;
    let interposer = dir.join("sl.interposer.dll");
    if !interposer.is_file() {
        return Err(format!("no {}", interposer.display()));
    }
    verify_signature(&interposer)?;
    if ngx_cache_check_on() && !crate::host::on_wine() {
        let cache = crate::dlss::registry_text(r"SOFTWARE\NVIDIA Corporation\Global\NGXCore", "OTACachePath")
            .filter(|path| !path.is_empty())
            .map(std::path::PathBuf::from)
            .or_else(|| std::env::var_os("ProgramData").map(|p| std::path::PathBuf::from(p).join("NVIDIA/NGX/models")));
        if let Some(cache) = cache {
            check_ngx_path(&cache, std::path::Path::canonicalize)?;
        }
    }
    let path = wide(interposer.as_os_str());
    // SAFETY: a terminated full path to a signed library.
    let module = unsafe { LoadLibraryW(path.as_ptr()) };
    if module.is_null() {
        return Err(format!("{} would not load", interposer.display()));
    }
    let export = |name: &CStr| {
        // SAFETY: a loaded module and a terminated name.
        unsafe { GetProcAddress(module, name.as_ptr().cast()) }
            .map(|f| f as *mut c_void)
            .ok_or_else(|| format!("sl.interposer.dll has no {}", name.to_string_lossy()))
    };
    type Init = unsafe extern "C" fn(*const Preferences, u64) -> i32;
    type SetDevice = unsafe extern "C" fn(*mut c_void) -> i32;
    type FeatureFunction = unsafe extern "C" fn(u32, *const c_char, *mut *mut c_void) -> i32;
    type FeatureSupported = unsafe extern "C" fn(u32, *const AdapterInfo) -> i32;
    type Shutdown = unsafe extern "C" fn() -> i32;
    // SAFETY: each export is Streamline's function of that name, with its
    // signature from the SDK's `sl_core_api.h`.
    let (sl_init, shutdown, supported, set_device, feature_function, upgrade_interface, new_frame_token, set_constants, set_tag_for_frame) = unsafe {
        (
            std::mem::transmute::<*mut c_void, Init>(export(c"slInit")?),
            std::mem::transmute::<*mut c_void, Shutdown>(export(c"slShutdown")?),
            std::mem::transmute::<*mut c_void, FeatureSupported>(export(c"slIsFeatureSupported")?),
            std::mem::transmute::<*mut c_void, SetDevice>(export(c"slSetD3DDevice")?),
            std::mem::transmute::<*mut c_void, FeatureFunction>(export(c"slGetFeatureFunction")?),
            std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut *mut c_void) -> i32>(export(c"slUpgradeInterface")?),
            std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut Token, *const u32) -> i32>(export(c"slGetNewFrameToken")?),
            std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*const Constants, Token, *const Viewport) -> i32>(export(
                c"slSetConstants",
            )?),
            std::mem::transmute::<*mut c_void, unsafe extern "C" fn(Token, *const Viewport, *const ResourceTag, u32, *mut c_void) -> i32>(
                export(c"slSetTagForFrame")?,
            ),
        )
    };
    // Kept for the run: Streamline may read the preferences' strings later.
    // Its own folder first, then DLSS's (the module's comment).
    let dlss = larp_core::config::env_path("LARP_DLSS_PATH").map(std::path::PathBuf::into_os_string);
    let paths: &'static [*const u16] = Box::leak(
        std::iter::once(dir.as_os_str())
            .chain(dlss.as_deref())
            .map(|p| Box::leak(wide(p).into_boxed_slice()).as_ptr())
            .collect::<Vec<_>>()
            .into_boxed_slice(),
    );
    let features: &'static [u32; 3] = &[FEATURE_DLSS_G, FEATURE_REFLEX, FEATURE_PCL];
    let preferences = Preferences {
        base: Base::new(Guid(0x1ca10965, 0xbf8e, 0x432b, [0x8d, 0xa1, 0x67, 0x16, 0xd8, 0x79, 0xfb, 0x14]), 1),
        show_console: false,
        log_level: log_level(),
        paths_to_plugins: paths.as_ptr(),
        num_paths_to_plugins: paths.len() as u32,
        path_to_logs_and_data: std::ptr::null(),
        allocate_callback: std::ptr::null(),
        release_callback: std::ptr::null(),
        log_message_callback: Some(log_message),
        // No over-the-air updates: only the signed files in the folder.
        flags: preference_flags(crate::said_switch(
            "LARP_SL_DISABLE_DEBUG_TEXT",
            env_switch("LARP_SL_DISABLE_DEBUG_TEXT"),
            "Streamline: debug text off",
        )),
        features_to_load: features.as_ptr(),
        num_features_to_load: features.len() as u32,
        application_id: 0,
        engine: 0,
        engine_version: c"1.0".as_ptr(),
        project_id: c"6f1a7c9e-2b54-4d3f-9a1e-7c2d5b8e4f31".as_ptr(),
        render_api: 1,
    };
    // SAFETY: preferences of the SDK's layout, alive for the call (its
    // pointers for the run).
    let result = unsafe { sl_init(&preferences, SDK_VERSION) };
    if result != 0 {
        return Err(format!("slInit: result {result} (sl_result.h)"));
    }
    // From here Streamline is initialised: all of it is there, or it is
    // shut down again and the run goes on without it.
    let set_up = || -> Result<Api, String> {
        // Frame generation on this card, system and driver, before anything
        // is made for it: the card the host device is on.
        // SAFETY: the host device.
        let mut luid = unsafe { device.GetAdapterLuid() };
        let adapter = AdapterInfo {
            base: Base::new(Guid(0x0677315f, 0xa746, 0x4492, [0x9f, 0x42, 0xcb, 0x61, 0x42, 0xc9, 0xc3, 0xd4]), 1),
            device_luid: std::ptr::from_mut(&mut luid).cast(),
            device_luid_size_in_bytes: size_of_val(&luid) as u32,
            vk_physical_device: std::ptr::null_mut(),
        };
        // SAFETY: an adapter description of the SDK's layout, alive for the call.
        let result = unsafe { supported(FEATURE_DLSS_G, &adapter) };
        if result != 0 {
            return Err(format!(
                "DLSS frame generation is not supported here: slIsFeatureSupported result {result} (sl_result.h: 2 the \
                 driver is too old, 3 the system is, 4 hardware-accelerated GPU scheduling is off, 6 or 7 not on this \
                 card)"
            ));
        }
        // SAFETY: the host device, which lives as long as the process.
        let result = unsafe { set_device(device.as_raw()) };
        if result != 0 {
            return Err(format!("slSetD3DDevice: result {result}"));
        }
        let function = |feature: u32, name: &CStr| {
            let mut f = std::ptr::null_mut();
            // SAFETY: a feature number, a terminated name and the out pointer.
            let result = unsafe { feature_function(feature, name.as_ptr(), &mut f) };
            if result != 0 || f.is_null() {
                Err(format!("{}: result {result} (is its plugin in the folder?)", name.to_string_lossy()))
            } else {
                Ok(f)
            }
        };
        // SAFETY: each is the feature's function of that name, with its
        // signature from the SDK's `sl_dlss_g.h`, `sl_reflex.h` and `sl_pcl.h`.
        let api = unsafe {
            Api {
                upgrade_interface,
                new_frame_token,
                set_constants,
                set_tag_for_frame,
                dlssg_set_options: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*const Viewport, *const DlssgOptions) -> i32>(
                    function(FEATURE_DLSS_G, c"slDLSSGSetOptions")?,
                ),
                dlssg_get_state: std::mem::transmute::<
                    *mut c_void,
                    unsafe extern "C" fn(*const Viewport, *mut DlssgState, *const DlssgOptions) -> i32,
                >(function(FEATURE_DLSS_G, c"slDLSSGGetState")?),
                reflex_set_options: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*const ReflexOptions) -> i32>(function(
                    FEATURE_REFLEX,
                    c"slReflexSetOptions",
                )?),
                // With the gate on GetState is optional (only the meter needs
                // it); off it is required again, exactly as before.
                reflex_get_state: if reflex_state_gate_on() {
                    function(FEATURE_REFLEX, c"slReflexGetState").ok().map(|f| {
                        std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut ReflexState) -> i32>(f)
                    })
                } else {
                    Some(std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut ReflexState) -> i32>(
                        function(FEATURE_REFLEX, c"slReflexGetState")?,
                    ))
                },
                reflex_sleep: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(Token) -> i32>(function(
                    FEATURE_REFLEX,
                    c"slReflexSleep",
                )?),
                pcl_set_marker: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(u32, Token) -> i32>(function(
                    FEATURE_PCL,
                    c"slPCLSetMarker",
                )?),
            }
        };
        Ok(api)
    };
    let api = set_up();
    if api.is_err() {
        clear_frame_token_cache();
        // SAFETY: Streamline's own shutdown, after its init; nothing of ours holds anything of it.
        unsafe { shutdown() };
    }
    api
}

/// Checks the Authenticode signature of `path` (`WinVerifyTrust`, no
/// prompt, no revocation lookup).
fn verify_signature(path: &std::path::Path) -> Result<(), String> {
    #[repr(C)]
    struct FileInfo {
        size: u32,
        path: *const u16,
        file: *mut c_void,
        subject: *const Guid,
    }
    #[repr(C)]
    struct TrustData {
        size: u32,
        policy_callback_data: *mut c_void,
        sip_client_data: *mut c_void,
        ui_choice: u32,
        revocation_checks: u32,
        union_choice: u32,
        file: *mut FileInfo,
        state_action: u32,
        state_data: *mut c_void,
        url_reference: *const u16,
        provider_flags: u32,
        ui_context: u32,
        signature_settings: *mut c_void,
    }
    #[link(name = "wintrust")]
    unsafe extern "system" {
        fn WinVerifyTrust(window: *mut c_void, action: *const Guid, data: *mut TrustData) -> i32;
    }
    const GENERIC_VERIFY_V2: Guid = Guid(0x00aac56b, 0xcd44, 0x11d0, [0x8c, 0xc2, 0x00, 0xc0, 0x4f, 0xc2, 0x95, 0xee]);
    let name = wide(path.as_os_str());
    let mut file = FileInfo { size: size_of::<FileInfo>() as u32, path: name.as_ptr(), file: std::ptr::null_mut(), subject: std::ptr::null() };
    let mut data = TrustData {
        size: size_of::<TrustData>() as u32,
        policy_callback_data: std::ptr::null_mut(),
        sip_client_data: std::ptr::null_mut(),
        ui_choice: 2,        // WTD_UI_NONE
        revocation_checks: 0, // WTD_REVOKE_NONE
        union_choice: 1,     // WTD_CHOICE_FILE
        file: &mut file,
        state_action: 1, // WTD_STATEACTION_VERIFY
        state_data: std::ptr::null_mut(),
        url_reference: std::ptr::null(),
        provider_flags: 0x10, // WTD_REVOCATION_CHECK_NONE
        ui_context: 0,
        signature_settings: std::ptr::null_mut(),
    };
    // SAFETY: structures of the layouts `wintrust.h` gives, alive for the
    // calls; the state is closed again.
    let status = unsafe {
        let status = WinVerifyTrust(std::ptr::null_mut(), &GENERIC_VERIFY_V2, &mut data);
        data.state_action = 2; // WTD_STATEACTION_CLOSE
        WinVerifyTrust(std::ptr::null_mut(), &GENERIC_VERIFY_V2, &mut data);
        status
    };
    if status != 0 {
        return Err(format!("{} is not validly signed (WinVerifyTrust {:#010x})", path.display(), status as u32));
    }
    Ok(())
}

/// `factory` as Streamline's proxy, through which the swap chain is made;
/// `None` without Streamline or if it refused.
pub(crate) fn upgrade_factory(factory: &IDXGIFactory2) -> Option<IDXGIFactory2> {
    let api = api()?;
    // The proxy takes over this reference.
    let mut raw = factory.clone().into_raw();
    // SAFETY: a DXGI factory's pointer with a reference of its own.
    let result = unsafe { (api.upgrade_interface)(&mut raw) };
    // SAFETY: on success the proxy, else the factory, each with that reference.
    let upgraded = unsafe { IDXGIFactory2::from_raw(raw) };
    if result != 0 {
        tracing::error!(result, "Streamline: slUpgradeInterface refused the factory; the swap chain is the system's and DLSS frame generation shows no frames of its own");
        return None;
    }
    Some(upgraded)
}

/// How many frame tokens remembered (`LARP_SL_TOKEN_CACHE`).
const TOKEN_CACHE_CAP: usize = 8;

/// Frame index to Streamline frame token: `slGetNewFrameToken` keeps a
/// six-slot ring and only reuses the slot of the same index while it is
/// the current one, so update and submit threads interleaving two frame
/// indices advance the ring and can overwrite the active frame's token.
/// Remembering `(index, token)` avoids those extra ring advances. Ported
/// from VODKA PR #3905 (xicvz, GPL-3.0-or-later).
struct TokenCache {
    slots: [(u32, usize); TOKEN_CACHE_CAP],
    next: usize,
}

impl TokenCache {
    const fn new() -> Self {
        Self { slots: [(0, 0); TOKEN_CACHE_CAP], next: 0 }
    }

    fn clear(&mut self) {
        self.slots = [(0, 0); TOKEN_CACHE_CAP];
        self.next = 0;
    }

    fn get_or_fetch(&mut self, index: u32, fetch: impl FnOnce(u32) -> Option<Token>) -> Option<Token> {
        if let Some((_, ptr)) = self.slots.iter().copied().find(|&(cached, p)| p != 0 && cached == index) {
            return Some(ptr as Token);
        }
        let token = fetch(index)?;
        let ptr = token as usize;
        if ptr == 0 {
            return None;
        }
        if let Some(slot) = self.slots.iter_mut().find(|(cached, _)| *cached == index) {
            slot.1 = ptr;
        } else {
            self.slots[self.next] = (index, ptr);
            self.next = (self.next + 1) % TOKEN_CACHE_CAP;
        }
        Some(token)
    }
}

static TOKEN_CACHE: std::sync::Mutex<TokenCache> = std::sync::Mutex::new(TokenCache::new());

/// Forget every remembered frame token (Streamline setup failure, a
/// swap-chain resize about to be made again, shutdown): a re-asked index
/// fetches a fresh token.
pub(crate) fn clear_frame_token_cache() {
    TOKEN_CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clear();
}

/// `LARP_SL_TOKEN_CACHE` (default on; `0`/`off`/`false` restores the direct
/// `slGetNewFrameToken` call every time): frame tokens remembered by frame
/// index so interleaved update/submit lookups do not advance Streamline's
/// token ring under an active frame.
fn token_cache_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = env_switch("LARP_SL_TOKEN_CACHE");
        crate::said_switch(
            "LARP_SL_TOKEN_CACHE",
            on,
            "Streamline: frame tokens remembered by frame index (no ring advance on interleaved lookups)",
        )
    })
}

fn token(api: &Api, frame: u64) -> Option<Token> {
    if !token_cache_enabled() {
        let index = frame as u32;
        let mut token: Token = std::ptr::null();
        // SAFETY: the out pointer and the frame's number.
        let result = unsafe { (api.new_frame_token)(&mut token, &index) };
        return (result == 0 && !token.is_null()).then_some(token);
    }
    let index = (frame as u32).max(1);
    let mut cache = TOKEN_CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    cache.get_or_fetch(index, |idx| {
        let mut token: Token = std::ptr::null();
        // SAFETY: the out pointer and the frame's number.
        let result = unsafe { (api.new_frame_token)(&mut token, &idx) };
        (result == 0 && !token.is_null()).then_some(token)
    })
}

fn viewport() -> Viewport {
    Viewport { base: Base::new(Guid(0x171b6435, 0x9b3c, 0x4fc8, [0x99, 0x94, 0xfb, 0xe5, 0x25, 0x69, 0xaa, 0xa4]), 1), value: 0 }
}

/// Results other than success, said once each per call.
fn said(call: &'static str, result: i32) {
    use std::sync::Mutex;
    static SAID: Mutex<Vec<(&str, i32)>> = Mutex::new(Vec::new());
    if result == 0 {
        return;
    }
    let mut seen = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if !seen.contains(&(call, result)) {
        seen.push((call, result));
        tracing::warn!(result, "Streamline: {call} did not succeed (sl_result.h; said once per result)");
    }
}

/// Whether a `LARP_REFLEX_STATE_GATE` value leaves the gate on: unset and
/// every word but `0`, `off`, `false` and `no` (trimmed, any case) do.
fn parse_state_gate(value: Option<&str>) -> bool {
    !value.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
}

/// `LARP_REFLEX_STATE_GATE` (default on; from larpcity PR #6897 by
/// ExzoTikStyle, GPL-3.0-or-later, adapted): Streamline's Reflex calls are
/// serialized, and `slReflexGetState` is optional. `0`/`off` restores the
/// old behaviour exactly: no locks anywhere and a missing GetState
/// fails Streamline setup again. Read once.
pub(crate) fn reflex_state_gate_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = parse_state_gate(std::env::var("LARP_REFLEX_STATE_GATE").ok().as_deref());
        if !on {
            tracing::info!(
                "Streamline: Reflex calls run unserialized and slReflexGetState is required again (LARP_REFLEX_STATE_GATE=0)"
            );
        }
        on
    })
}

// GetState writes state PCL markers read via Reflex, and Sleep and
// SetOptions share plugin state, but markers must not wait for Sleep.
// Order: `reflex::GIVING` (SetOptions and markers) ->
// REFLEX_STATE_GATE.read() -> REFLEX_DIRECT.lock() (SetOptions and
// Sleep). GetState takes only REFLEX_STATE_GATE.try_write() and skips
// the sample when busy. With the gate off none of this is taken.
static REFLEX_STATE_GATE: RwLock<()> = RwLock::new(());
static REFLEX_DIRECT: Mutex<()> = Mutex::new(());

fn with_reflex_direct<R>(call: impl FnOnce() -> R) -> R {
    if !reflex_state_gate_on() {
        return call();
    }
    let _state = REFLEX_STATE_GATE.read().unwrap_or_else(|e| e.into_inner());
    let _direct = REFLEX_DIRECT.lock().unwrap_or_else(|e| e.into_inner());
    call()
}

fn with_pcl_marker<R>(call: impl FnOnce() -> R) -> R {
    if !reflex_state_gate_on() {
        return call();
    }
    let _state = REFLEX_STATE_GATE.read().unwrap_or_else(|e| e.into_inner());
    call()
}

/// `call` under the gate's write side, or `None` (the call not made at
/// all) when a marker, Sleep or SetOptions holds it: the meter's sample
/// is skipped rather than delayed. With the gate off the call runs
/// unguarded, as before.
fn try_reflex_state<R>(call: impl FnOnce() -> R) -> Option<R> {
    if !reflex_state_gate_on() {
        return Some(call());
    }
    match REFLEX_STATE_GATE.try_write() {
        Ok(_guard) => Some(call()),
        Err(TryLockError::WouldBlock) => None,
        Err(TryLockError::Poisoned(e)) => {
            let _guard = e.into_inner();
            Some(call())
        }
    }
}

/// Reflex's mode through Streamline: 0 off, 1 low latency, 2 with boost;
/// and its frame limiter's shortest frame in microseconds, generated
/// presents counted (0: none; `crate::reflex`). False if Streamline refused
/// it.
pub(crate) fn reflex_mode(mode: u32, frame_limit_us: u32) -> bool {
    let Some(api) = api() else { return false };
    let options = ReflexOptions {
        base: Base::new(Guid(0xf03af81a, 0x6d0b, 0x4902, [0xa6, 0x51, 0xc4, 0x96, 0x5e, 0x21, 0x54, 0x34]), 1),
        mode,
        frame_limit_us,
        use_markers_to_optimize: true,
        virtual_key: 0,
        id_thread: 0,
    };
    // SAFETY: options of the SDK's layout, alive for the call.
    let result = with_reflex_direct(|| unsafe { (api.reflex_set_options)(&options) });
    said("slReflexSetOptions", result);
    result == 0
}

/// Reflex's own report of its last frames and whether it says the report
/// holds data (`slReflexGetState`; `ReflexState.latencyReportAvailable`).
/// `None` without Streamline, without GetState (gate on), if it refused
/// the call, or if the gate is busy with a marker, Sleep or SetOptions
/// (the sample is skipped, never waited for).
///
/// The call is Streamline's and not thread safe: the meter makes it once
/// every 5 s (`crate::reflex::latency_line`), under the gate's write
/// side; the gate off path is the old unguarded call.
pub(crate) fn reflex_state() -> Option<(bool, [crate::reflex::Report; 64])> {
    let api = api()?;
    let get_state = api.reflex_get_state?;
    try_reflex_state(|| {
    // Boxed: 12.5 KiB, off the meter thread's stack.
    let mut state = Box::new(ReflexState {
        base: Base::new(Guid(0xf0bb5985, 0xdaf9, 0x4728, [0xb2, 0xfd, 0xae, 0x80, 0xa2, 0xbd, 0x79, 0x89]), 2),
        low_latency_available: 0,
        latency_report_available: 0,
        stats_window_message: 0,
        frame_report: std::array::from_fn(|_| ReflexReport {
            base: Base::new(Guid(0x0d569b37, 0xa1c8, 0x4453, [0xbe, 0x4d, 0x40, 0xf4, 0xde, 0x57, 0x95, 0x2b]), 1),
            report: crate::reflex::Report::default(),
        }),
        flash_indicator_driver_controlled: 0,
        frame_report2: std::array::from_fn(|_| ReflexReport2 {
            base: Base::new(Guid(0x68bb0632, 0x5e1c, 0x402b, [0x89, 0x9d, 0xb4, 0x9f, 0x63, 0x3c, 0x56, 0xc2]), 1),
            camera_constructed_time: 0,
            cross_adapter_copy_time_us: 0,
        }),
    });
    // SAFETY: a state of the SDK's layout for Streamline to write.
    let result = unsafe { get_state(&mut *state) };
    said("slReflexGetState", result);
    (result == 0).then(|| (state.latency_report_available != 0, std::array::from_fn(|i| state.frame_report[i].report)))
    }).flatten()
}

/// Reflex's sleep before the simulation of frame `frame`.
pub(crate) fn reflex_sleep(frame: u64) -> bool {
    let Some(api) = api() else { return false };
    let Some(token) = token(api, frame) else { return false };
    // SAFETY: a token Streamline gave.
    let result = with_reflex_direct(|| unsafe { (api.reflex_sleep)(token) });
    said("slReflexSleep", result);
    result == 0
}

/// A latency marker (`PCLMarker`: 0 simulation start .. 5 present end) for
/// frame `frame`.
pub(crate) fn marker(kind: u32, frame: u64) -> bool {
    let Some(api) = api() else { return false };
    let Some(token) = token(api, frame) else { return false };
    // SAFETY: a marker of the enum and a token Streamline gave.
    let result = with_pcl_marker(|| unsafe { (api.pcl_set_marker)(kind, token) });
    said("slPCLSetMarker", result);
    result == 0
}

/// The camera of frame `frame`.
pub(crate) fn set_constants(frame: u64, constants: &Constants) -> bool {
    let Some(api) = api() else { return false };
    let Some(token) = token(api, frame) else { return false };
    let viewport = viewport();
    // SAFETY: constants of the SDK's layout and a token Streamline gave.
    let result = unsafe { (api.set_constants)(constants, token, &viewport) };
    said("slSetConstants", result);
    result == 0
}

/// One of frame `frame`'s inputs: a texture of ours in legacy state
/// `state`, and the part of it the frame uses.
pub(crate) struct Tag<'a> {
    pub texture: &'a ID3D12Resource,
    pub state: u32,
    pub extent: Extent,
}

/// Tags frame `frame`'s depth, motion vectors and (if there is one) its
/// HUD-less picture on `list`, which runs before its present: Streamline
/// copies each there.
pub(crate) fn tag(
    frame: u64,
    list: &ID3D12GraphicsCommandList,
    depth: Tag,
    vectors: Tag,
    hudless: Option<Tag>,
    distortion: Option<Tag>,
    backbuffer: Extent,
) -> bool {
    let Some(api) = api() else { return false };
    let Some(token) = token(api, frame) else { return false };
    let resource = |t: &Tag| {
        // SAFETY: a live texture of ours.
        let desc = unsafe { t.texture.GetDesc() };
        Resource {
            base: Base::new(Guid(0x3a9d70cf, 0x2418, 0x4b72, [0x83, 0x91, 0x13, 0xf8, 0x72, 0x1c, 0x72, 0x61]), 1),
            kind: 0,
            native: t.texture.as_raw(),
            memory: std::ptr::null_mut(),
            view: std::ptr::null_mut(),
            state: t.state,
            width: desc.Width as u32,
            height: desc.Height,
            native_format: desc.Format.0 as u32,
            mip_levels: u32::from(desc.MipLevels),
            array_layers: u32::from(desc.DepthOrArraySize),
            gpu_virtual_address: 0,
            flags: desc.Flags.0 as u32,
            usage: 0,
            internal_flags: 0,
            reserved: 0,
        }
    };
    let mut resources: Vec<(Resource, u32, Extent)> =
        vec![(resource(&depth), BUFFER_DEPTH, depth.extent), (resource(&vectors), BUFFER_MOTION_VECTORS, vectors.extent)];
    if let Some(h) = &hudless {
        resources.push((resource(h), BUFFER_HUDLESS, h.extent));
    }
    if let Some(d) = &distortion {
        resources.push((resource(d), BUFFER_DISTORTION, d.extent));
    }
    let mut tags: Vec<ResourceTag> = resources
        .iter_mut()
        .map(|(r, kind, extent)| ResourceTag {
            base: Base::new(Guid(0x4c6a5aad, 0xb445, 0x496c, [0x87, 0xff, 0x1a, 0xf3, 0x84, 0x5b, 0xe6, 0x53]), 1),
            resource: r,
            kind: *kind,
            lifecycle: ONLY_VALID_NOW,
            extent: *extent,
        })
        .collect();
    // The whole of the back buffer, said every frame: without this tag
    // Streamline resets a back-buffer extent it was never given on each
    // present ("sanitizeResourceExtent", dlfgPresent.cpp), which is the one
    // input the guide requires and this layer never sent. Fall back to the
    // remembered swap-chain extent so a transient 0x0 extent never triggers a
    // sanitizeResourceExtent warning.
    let resolved_backbuffer = resolve_backbuffer_extent(backbuffer, *frame_held());
    if resolved_backbuffer.width > 0 && resolved_backbuffer.height > 0 {
        tags.push(ResourceTag {
            base: Base::new(Guid(0x4c6a5aad, 0xb445, 0x496c, [0x87, 0xff, 0x1a, 0xf3, 0x84, 0x5b, 0xe6, 0x53]), 1),
            resource: std::ptr::null_mut(),
            kind: BUFFER_BACKBUFFER,
            lifecycle: ONLY_VALID_NOW,
            extent: resolved_backbuffer,
        });
    }
    let viewport = viewport();
    // SAFETY: tags of the SDK's layout over resources alive for the call;
    // an open list of ours.
    let result = unsafe { (api.set_tag_for_frame)(token, &viewport, tags.as_ptr(), tags.len() as u32, list.as_raw()) };
    said("slSetTagForFrame", result);
    result == 0
}

/// The swap chain and frame the DLSS-G options describe, given by
/// `crate::dlssfg` before the first `dlssg` call. Streamline treats these
/// fields as optional, but leaving the colour extent and buffer count at
/// zero makes it reset them every time and is not what its own samples do.
/// Causeway-original, from the reset ideas in larpcity PR #6097: with
/// `LARP_SL_RESIZE_RESET` on (the default) a later call refreshes these
/// after a resize or format change; off keeps the first frame latched, as
/// before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Frame {
    window: [u32; 2],
    format: u32,
    back_buffers: u32,
    render: [u32; 2],
}

static FRAME: Mutex<Option<Frame>> = Mutex::new(None);

fn frame_held() -> std::sync::MutexGuard<'static, Option<Frame>> {
    FRAME.lock().unwrap_or_else(|e| e.into_inner())
}

/// Resolves the back-buffer extent sent to `slSetTagForFrame`, falling back
/// to the remembered swap-chain dimensions when the caller passes `0 x 0`.
fn resolve_backbuffer_extent(given: Extent, frame: Option<Frame>) -> Extent {
    if given.width > 0 && given.height > 0 {
        return given;
    }
    match frame {
        Some(f) if f.window[0] > 0 && f.window[1] > 0 => Extent {
            top: 0,
            left: 0,
            width: f.window[0],
            height: f.window[1],
        },
        _ => given,
    }
}

/// The frame stored after a `set_frame` call: refreshed when the resize
/// reset is on, the first one kept when it is off.
fn refresh_frame(enabled: bool, current: Option<Frame>, next: Frame) -> Option<Frame> {
    if enabled { Some(next) } else { Some(current.unwrap_or(next)) }
}

/// Gives DLSS-G the swap chain's size, format and buffer count, and the
/// depth/vector size, before it is switched on.
pub(crate) fn set_frame(window: [u32; 2], format: u32, back_buffers: u32, render: [u32; 2]) {
    let next = Frame { window, format, back_buffers, render };
    let enabled = resize_reset_enabled();
    let changed = {
        let mut frame = frame_held();
        let prev = *frame;
        let updated = refresh_frame(enabled, prev, next);
        *frame = updated;
        enabled && prev.is_some() && prev != updated
    };
    if changed {
        clear_stepped_down();
    }
}

/// The DLSS-G options last given: 0 for none yet, else 1 + mode * 8 +
/// frames generated.
static GIVEN: AtomicU32 = AtomicU32::new(0);
// The result of the last SDK request is independent of the last accepted
// key. After a refused off, the key can still say on even though the SDK
// is presenting one frame. Keep retries on the existing bounded path.
static LAST_REQUEST: AtomicU32 = AtomicU32::new(0);
static REFUSED_OFFS: AtomicU64 = AtomicU64::new(0);
static RETRIED_AFTER_OFF: AtomicU64 = AtomicU64::new(0);

pub(crate) fn option_stats() -> (&'static str, u64, u64) {
    let direction = match LAST_REQUEST.load(Relaxed) {
        1 => "off",
        2 => "on",
        _ => "none",
    };
    (direction, REFUSED_OFFS.load(Relaxed), RETRIED_AFTER_OFF.load(Relaxed))
}

fn fresh_options() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::said_switch("LARP_SL_FRESH_OPTIONS", env_switch("LARP_SL_FRESH_OPTIONS"),
        "Streamline: confirm DLSS-G options again after a refused request"))
}

fn already_given(given: u32, requested: u32, last_result: i32, fresh: bool) -> bool {
    given == requested && (!fresh || last_result == 0)
}

/// The highest `num_frames_to_generate` Streamline accepted after refusing a
/// higher one (0: none refused). Kept so a card or driver capped below the
/// asked count is not asked again on every present (vodka v0.5.2), and
/// cleared on pause/resume/resize or once VRAM stays comfortably below target
/// so a transient spike never permanently locks 4x FG down to 2x.
static STEPPED_DOWN_MAX: AtomicU32 = AtomicU32::new(0);
static STEPPED_DOWN_AT: Mutex<Option<Instant>> = Mutex::new(None);
/// Sustained consecutive `result 39` (`eWarnOutOfVRAM`) count across
/// `slDLSSGSetOptions` calls; cleared when an options call succeeds.
static RESULT_39_STREAK: AtomicU32 = AtomicU32::new(0);
/// Consecutive refused `OFF` requests; after `OFF_REFUSAL_BACKOFF_AFTER`,
/// further identical `OFF` calls back off for [`REFUSAL_39_BACKOFF`].
static OFF_REFUSALS: AtomicU32 = AtomicU32::new(0);
/// Last frame index that sent `slDLSSGSetOptions` (at most one call per frame
/// during step-down so Streamline never warns `Repeated slDLSSGSetOptions()`).
static LAST_OPTIONS_FRAME: AtomicU64 = AtomicU64::new(u64::MAX);
/// Set when `slDLSSGGetState` accepts minimal `DlssgOptions` (zeroed
/// mvec/format fields) after rejecting the full struct.
static MINIMAL_STATE_OPTIONS: AtomicBool = AtomicBool::new(false);

const OFF_REFUSAL_BACKOFF_AFTER: u32 = 3;
const STEP_DOWN_RECOVER_AFTER: Duration = Duration::from_secs(10);
const STEP_DOWN_RECOVER_HEADROOM: u64 = 512 << 20;
const SUSTAINED_39_RELEASE_AFTER: u32 = 2;

fn clear_stepped_down() {
    if STEPPED_DOWN_MAX.swap(0, Relaxed) != 0 {
        *STEPPED_DOWN_AT.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

fn note_stepped_down(next_cap: u32, now: Instant) {
    STEPPED_DOWN_MAX.store(next_cap, Relaxed);
    *STEPPED_DOWN_AT.lock().unwrap_or_else(|e| e.into_inner()) = Some(now);
}

fn should_clear_stepped_down_for_vram(
    cap: u32,
    stepped_at: Option<Instant>,
    now: Instant,
    pressed: bool,
    used: u64,
    target: u64,
) -> bool {
    cap > 0
        && !pressed
        && target > 0
        && used.saturating_add(STEP_DOWN_RECOVER_HEADROOM) <= target
        && stepped_at.is_some_and(|at| now.duration_since(at) >= STEP_DOWN_RECOVER_AFTER)
}

fn maybe_clear_stepped_down_for_vram(now: Instant) {
    let cap = STEPPED_DOWN_MAX.load(Relaxed);
    if cap == 0 {
        return;
    }
    let Some(f) = crate::cardmem::figures() else { return };
    let stepped_at = *STEPPED_DOWN_AT.lock().unwrap_or_else(|e| e.into_inner());
    if should_clear_stepped_down_for_vram(cap, stepped_at, now, crate::cardmem::pressed(), f.used, f.target()) {
        tracing::info!(previous_cap = cap, used_mb = f.used >> 20, target_mb = f.target() >> 20, "Streamline: VRAM headroom recovered; clearing DLSS-G step-down cap");
        clear_stepped_down();
    }
}

/// Whether `dlssg(false, ...)` should clear `REFUSED_39`. Never clear while
/// the last `slDLSSGSetOptions` returned result 39 (`eWarnOutOfVRAM`), or a
/// pause/menu frame defeats the 1 s backoff on the very next world frame.
fn should_clear_refused_39(on: bool, last_result: i32) -> bool {
    !on && last_result != crate::fgresume::OUT_OF_VRAM
}

/// Whether sustained result-39 offs may drop `RETAIN_RESOURCES_WHEN_OFF`.
/// Default on unless `LARP_SL_REARM_RELEASE` is explicitly `0`/`off`/`false`/`no`.
fn sustained_39_release_from(value: Option<&str>) -> bool {
    !value.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
}

fn sustained_39_release_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| sustained_39_release_from(std::env::var("LARP_SL_REARM_RELEASE").ok().as_deref()))
}

/// Flags for a normal `dlssg(false, ...)` call: keep resources on normal
/// menu/map/load transitions, drop `RETAIN_RESOURCES_WHEN_OFF` on sustained
/// result-39 VRAM exhaustion so Streamline frees its FG buffers.
fn normal_off_flags(last_result: i32, streak_39: u32, release_on_39: bool) -> u32 {
    if release_on_39
        && last_result == crate::fgresume::OUT_OF_VRAM
        && streak_39 >= SUSTAINED_39_RELEASE_AFTER
    {
        0
    } else {
        RETAIN_RESOURCES_WHEN_OFF
    }
}

/// Whether an `OFF` request should be suppressed by the repeated-refusal backoff.
fn off_backoff_suppresses(
    enabled: bool,
    on: bool,
    off_refusals: u32,
    stored: Option<(u32, Instant)>,
    key: u32,
    now: Instant,
) -> bool {
    enabled
        && !on
        && off_refusals >= OFF_REFUSAL_BACKOFF_AFTER
        && stored.is_some_and(|(k, at)| k == key && !retry_due(now.duration_since(at)))
}

/// Outcome of a single `slDLSSGSetOptions` attempt (no same-frame loop).
/// Returns `(next_step_down_cap, record_backoff)`.
fn step_down_after_failure(stepping: bool, on: bool, count: u32, result: i32) -> (Option<u32>, bool) {
    if stepping && on && count > 1 {
        return (Some(count - 1), false);
    }
    if on && result == crate::fgresume::OUT_OF_VRAM {
        return (None, true);
    }
    (None, false)
}

/// Builds `DlssgOptions` from the remembered frame description (minimal zeros
/// mvec/depth/format fields for legacy plugins / external unlockers).
fn build_dlssg_options(
    on: bool,
    count: u32,
    flags: u32,
    frame: Option<Frame>,
    minimal: bool,
) -> DlssgOptions {
    DlssgOptions {
        base: Base::new(Guid(0xfac5f1cb, 0x2dfd, 0x4f36, [0xa1, 0xe6, 0x3a, 0x9e, 0x86, 0x52, 0x56, 0xc5]), 5),
        mode: u32::from(on),
        num_frames_to_generate: count.max(1),
        flags,
        dynamic_res_width: 0,
        dynamic_res_height: 0,
        num_back_buffers: frame.map_or(0, |f| f.back_buffers),
        mvec_depth_width: if minimal { 0 } else { frame.map_or(0, |f| f.render[0]) },
        mvec_depth_height: if minimal { 0 } else { frame.map_or(0, |f| f.render[1]) },
        color_width: frame.map_or(0, |f| f.window[0]),
        color_height: frame.map_or(0, |f| f.window[1]),
        color_buffer_format: if minimal { 0 } else { frame.map_or(0, |f| f.format) },
        mvec_buffer_format: 0,
        depth_buffer_format: 0,
        hudless_buffer_format: 0,
        ui_buffer_format: 0,
        on_error_callback: std::ptr::null(),
        reserved15: 2,
        queue_parallelism_mode: 0,
        enable_user_interface_recomposition: 0,
        dynamic_target_frame_rate: 0.0,
    }
}

/// `LARP_SL_STEPDOWN` (default on; `0`/`off` gives the old behaviour: a
/// refused count is asked again each present, no step-down).
fn step_down_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::said_switch("LARP_SL_STEPDOWN", env_switch("LARP_SL_STEPDOWN"), "Streamline: a refused DLSS-G count steps down"))
}

/// The frame count Streamline has stepped down to, if it did.
pub(crate) fn stepped_down_max() -> Option<u32> {
    let cap = STEPPED_DOWN_MAX.load(Relaxed);
    (step_down_enabled() && cap > 0).then_some(cap)
}

/// `count` held to a remembered step-down `cap` (0: none) when `on`.
fn capped_count(on: bool, count: u32, cap: u32) -> u32 {
    if on && cap > 0 { count.min(cap) } else { count }
}

/// How long a result-39 refusal of DLSS-G on is left alone before it is
/// asked again: retrying every present re-runs the whole step-down ladder
/// (and the off/on toggle that follows a refusal stalls for seconds)
/// while the card is over Streamline's budget, which no retry frees.
const REFUSAL_39_BACKOFF: Duration = Duration::from_secs(1);

/// The last result-39 refusal of DLSS-G on or repeated refused off: its
/// options key and when the backoff began. A non-39 off clears it (a menu
/// toggle, a map or pause, a resize); a result-39 off keeps it so pause/map
/// frames never defeat the backoff.
static REFUSED_39: Mutex<Option<(u32, Instant)>> = Mutex::new(None);
static REFUSED_OFF: Mutex<Option<(u32, Instant)>> = Mutex::new(None);

fn refused_off_held() -> std::sync::MutexGuard<'static, Option<(u32, Instant)>> {
    REFUSED_OFF.lock().unwrap_or_else(|e| e.into_inner())
}

/// `LARP_SL_39_BACKOFF` (default on; `0`/`off` is the old behaviour: a
/// refused count is asked again on the next present).
pub(crate) fn backoff_39_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::said_switch("LARP_SL_39_BACKOFF", env_switch("LARP_SL_39_BACKOFF"), "Streamline: a result-39 refusal of DLSS-G on backs off 1 s"))
}

/// `LARP_SL_RESUME_RESET` (default on; `0`/`off`/`false` is the old
/// behaviour): a tagged present more than 100 ms after the last one, or
/// one after Streamline refused switch-on, resets DLSS-G's constants
/// (Causeway-original, from the reset ideas in larpcity PR #6097).
pub(crate) fn resume_reset_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::said_switch("LARP_SL_RESUME_RESET", env_switch("LARP_SL_RESUME_RESET"), "Streamline: a long tagged gap or a refused switch-on resets DLSS-G continuity"))
}

/// `LARP_SL_RESIZE_RESET` (default on; `0`/`off`/`false` is the old
/// behaviour): a resize refreshes the stored frame sizes and clears the
/// stale one-frame recovery accounting (Causeway-original, from the
/// resize ideas in larpcity PR #6097).
pub(crate) fn resize_reset_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::said_switch("LARP_SL_RESIZE_RESET", env_switch("LARP_SL_RESIZE_RESET"), "Streamline: a resize refreshes the DLSS-G frame and clears stale recovery state"))
}

/// `LARP_SL_SETOPTIONS_STRICT` (default on; `0`/`off`/`false` is the old
/// behaviour): a switch-off for a resize must be accepted cleanly
/// (`slDLSSGSetOptions` result `RESULT_OK`; `crate::streamline::dlssg`
/// already reports only that, never the out-of-VRAM warning) before the
/// swap chain's buffers are made again. Refused: the change is deferred
/// and retried at the next present, with DLSS-G state kept. Adapted from
/// larpcity/larp PR #6869 (ExzoTikStyle, GPL-3.0-or-later).
pub(crate) fn setoptions_strict_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::said_switch("LARP_SL_SETOPTIONS_STRICT", env_switch("LARP_SL_SETOPTIONS_STRICT"), "Streamline: a refused DLSS-G switch-off defers the resize"))
}

/// `LARP_SL_REARM_RELEASE` (default off; only an explicit `1`/`on`/`true`/`yes` turns it on;
/// unset, `0` or anything else is the old behaviour exactly): when the stuck
/// detector would switch a one-frame DLSS-G off and on again, the off
/// releases its resources (no `RETAIN_RESOURCES_WHEN_OFF`) and the cycle is
/// pending state, so a refused off is retried and a refused on is
/// retried without another off (Causeway-original, from the
/// non-retaining rearm idea in larpcity PR #6097).
fn rearm_release_from(value: Option<&str>) -> bool {
    value.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"))
}

pub(crate) fn rearm_release_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = rearm_release_from(std::env::var("LARP_SL_REARM_RELEASE").ok().as_deref());
        if on {
            tracing::info!("Streamline: a stuck one-frame DLSS-G rearms with a non-retaining switch-off, retried until it takes (LARP_SL_REARM_RELEASE=1; off by default)");
        }
        on
    })
}

/// A pending non-retaining rearm (`LARP_SL_REARM_RELEASE`), as a pure state
/// machine. `NeedOff`: the releasing off has not been accepted yet, so the
/// next step asks off again, never on. `AwaitOn`: the releasing off was
/// accepted; the next step asks on (normal retain flags) and a refused
/// on leaves the machine here, retrying on only.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum RearmState {
    Idle,
    NeedOff,
    AwaitOn,
}

/// What is asking the machine for options on this present.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum RearmAction {
    /// A tagged present asking DLSS-G on.
    Tagged,
    /// An untagged, user, resize or count-change off (`dlssg(false, ..)`).
    UserOff,
    /// The stuck-detector trigger: arm, and this present is the off.
    RearmOff,
}

#[derive(Clone, Copy, Debug)]
struct Rearm {
    state: RearmState,
}

impl Rearm {
    const fn new() -> Self {
        Rearm { state: RearmState::Idle }
    }

    fn pending(&self) -> bool {
        self.state != RearmState::Idle
    }

    /// Arms the cycle where the switch is on, the caller's gate is open
    /// (the stuck toggle is allowed: never under a result-39 refusal
    /// with under two presented a present) and no cycle is pending.
    fn arm(&mut self, enabled: bool, gate_open: bool) -> bool {
        if enabled && gate_open && self.state == RearmState::Idle {
            self.state = RearmState::NeedOff;
            true
        } else {
            false
        }
    }

    /// One present's options step, through `try_set(on, count, flags) -> result`
    /// (0: accepted). Returns whether DLSS-G was given on for this
    /// present. A `NeedOff` step never returns that: at most it moves to
    /// `AwaitOn`, so a refused off cannot be mistaken for a given on
    /// through the options cache.
    fn step<F: FnMut(bool, u32, u32) -> i32>(&mut self, enabled: bool, action: RearmAction, count: u32, try_set: &mut F) -> bool {
        match (enabled, action, self.state) {
            (true, RearmAction::RearmOff, _) => {
                self.arm(true, true);
                match self.state {
                    RearmState::NeedOff => {
                        if try_set(false, count, 0) == 0 {
                            self.state = RearmState::AwaitOn;
                            true
                        } else {
                            false
                        }
                    }
                    RearmState::AwaitOn => {
                        // The off was already accepted; asking off again
                        // here is a user off, which clears the cycle.
                        if try_set(false, count, 0) == 0 {
                            self.state = RearmState::Idle;
                            true
                        } else {
                            false
                        }
                    }
                    RearmState::Idle => false,
                }
            }
            (true, RearmAction::UserOff, RearmState::NeedOff) | (true, RearmAction::UserOff, RearmState::AwaitOn) => {
                // While pending, any off releases resources and clears
                // the cycle only where it was accepted.
                if try_set(false, count, 0) == 0 {
                    self.state = RearmState::Idle;
                    true
                } else {
                    false
                }
            }
            (true, RearmAction::Tagged, RearmState::NeedOff) => {
                if try_set(false, count, 0) == 0 {
                    self.state = RearmState::AwaitOn;
                }
                false
            }
            (true, RearmAction::Tagged, RearmState::AwaitOn) => {
                if try_set(true, count, RETAIN_RESOURCES_WHEN_OFF) == 0 {
                    self.state = RearmState::Idle;
                    true
                } else {
                    false
                }
            }
            _ => {
                // Idle, or the switch off: the normal request, with the
                // retaining flag exactly as before.
                let on = action == RearmAction::Tagged;
                try_set(on, count, RETAIN_RESOURCES_WHEN_OFF) == 0
            }
        }
    }
}

static REARM: Mutex<Rearm> = Mutex::new(Rearm::new());

fn rearm_held() -> std::sync::MutexGuard<'static, Rearm> {
    REARM.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether a non-retaining rearm cycle is pending (`LARP_SL_REARM_RELEASE`).
pub(crate) fn rearm_pending() -> bool {
    rearm_held().pending()
}

/// Rearm outcomes for the periodic running line (`crate::dlssfg`):
/// cycles armed, releasing offs accepted (including a user off that
/// cleared a pending cycle) and switch-ons accepted after one.
/// Measurement only.
static REARM_ARMED: AtomicU64 = AtomicU64::new(0);
static REARM_OFF_OK: AtomicU64 = AtomicU64::new(0);
static REARM_ON_OK: AtomicU64 = AtomicU64::new(0);

pub(crate) fn rearm_armed() -> u64 {
    REARM_ARMED.load(Relaxed)
}

pub(crate) fn rearm_off_ok() -> u64 {
    REARM_OFF_OK.load(Relaxed)
}

pub(crate) fn rearm_on_ok() -> u64 {
    REARM_ON_OK.load(Relaxed)
}

/// One machine step through the real options path, counting the
/// transition it made. `try_set_options` forces the call: while pending
/// the options cache must not answer for a step the machine has not
/// taken (a refused off leaves the cache holding the old on key, so an
/// on asked through it would be a false success).
/// Which recovery counters one machine step counts: a cycle can arm and
/// have its releasing off accepted on the same present, so these are
/// independent (not an else-if chain).
fn rearm_counts(before: RearmState, after: RearmState, action: RearmAction) -> (u64, u64, u64) {
    let armed = u64::from(before == RearmState::Idle && after != RearmState::Idle);
    let off_ok = u64::from(
        (before == RearmState::NeedOff && after == RearmState::AwaitOn)
            || (action == RearmAction::RearmOff && before == RearmState::Idle && after == RearmState::AwaitOn)
            || (action == RearmAction::UserOff && before != RearmState::Idle && after == RearmState::Idle),
    );
    let on_ok = u64::from(action == RearmAction::Tagged && before == RearmState::AwaitOn && after == RearmState::Idle);
    (armed, off_ok, on_ok)
}

fn rearm_step(action: RearmAction, count: u32) -> bool {
    let mut machine = rearm_held();
    let before = machine.state;
    let accepted = machine.step(rearm_release_enabled(), action, count, &mut |on, c, flags| try_set_options(on, c, flags));
    let after = machine.state;
    drop(machine);
    let (armed, off_ok, on_ok) = rearm_counts(before, after, action);
    if armed != 0 {
        REARM_ARMED.fetch_add(armed, Relaxed);
    }
    if off_ok != 0 {
        REARM_OFF_OK.fetch_add(off_ok, Relaxed);
    }
    if on_ok != 0 {
        REARM_ON_OK.fetch_add(on_ok, Relaxed);
    }
    accepted
}

/// Arms a rearm cycle and makes this present its non-retaining off.
/// Where Streamline is not set up nothing is armed. The caller gates
/// the trigger (the stuck toggle must be allowed, and no cycle pending).
pub(crate) fn dlssg_rearm_off(count: u32) -> bool {
    if api().is_none() {
        return false;
    }
    if !rearm_release_enabled() {
        return dlssg(false, count);
    }
    rearm_step(RearmAction::RearmOff, count)
}

/// Recovery counters for the periodic running line (`crate::dlssfg`):
/// switch-ons held back by the result-39 backoff, and the
/// `slDLSSGSetOptions` calls actually made. Measurement only.
static BACKOFF_SUPPRESSED: AtomicU64 = AtomicU64::new(0);
static SET_OPTIONS_CALLS: AtomicU64 = AtomicU64::new(0);

pub(crate) fn backoff_suppressed() -> u64 {
    BACKOFF_SUPPRESSED.load(Relaxed)
}

pub(crate) fn set_options_calls() -> u64 {
    SET_OPTIONS_CALLS.load(Relaxed)
}

fn refused_39_held() -> std::sync::MutexGuard<'static, Option<(u32, Instant)>> {
    REFUSED_39.lock().unwrap_or_else(|e| e.into_inner())
}

/// A refused on may be asked again once this long has passed.
fn retry_due(elapsed: Duration) -> bool {
    elapsed >= REFUSAL_39_BACKOFF
}

/// Whether an on for `key` at `now` is still inside the backoff of the
/// last refusal of that same key.
fn backoff_suppresses(enabled: bool, stored: Option<(u32, Instant)>, key: u32, now: Instant) -> bool {
    enabled && stored.is_some_and(|(k, at)| k == key && !retry_due(now.duration_since(at)))
}

/// Whether DLSS-G's state is filled: cleanly, or under result 39, Streamline's
/// out-of-memory warning, which still writes the state (the most it can
/// generate is never 0 then) - so `state_result=39` beside a healthy
/// presented count is Streamline warning on that very call, not a stale
/// readout. Without `LARP_FG_RESUME` the warning is not taken as filled.
fn state_accepted(result: i32, most: u32, resume_on: bool) -> bool {
    result == 0 || (result == crate::fgresume::OUT_OF_VRAM && most != 0 && resume_on)
}

/// DLSS-G's resources freed when frame generation is no longer asked for
/// (VODKA #4814 / act-mandy eacde9d81): off without the retaining flag once.
/// Menus, loads and off-and-on cycles still use [`dlssg`] with the retaining
/// flag, so it comes back without a stall.
fn let_go_flags() -> u32 {
    0
}

pub(crate) fn dlssg_let_go() -> bool {
    if rearm_release_enabled() && rearm_pending() {
        return dlssg(false, 1);
    }
    try_set_options(false, 1, let_go_flags()) == 0
}

/// DLSS-G on (`count` frames generated to each of the title's) or off,
/// for the presents after this; given only where it changes. Its resources
/// are kept while it is off, so it comes back without a stall. When Streamline
/// refuses a count above 1, the next lower is tried and the one it takes is
/// remembered ([`stepped_down_max`]).
pub(crate) fn dlssg(on: bool, count: u32) -> bool {
    if api().is_none() {
        return false;
    }
    // A pending rearm cycle owns the next options request: a tagged
    // present retries its off, then its on; any off while pending is
    // the releasing off. Handled before the cache below, so a refused
    // off (cache still holding the old on key) is never answered as a
    // given on. With the switch off nothing is ever pending here.
    if rearm_release_enabled() && rearm_pending() {
        return rearm_step(if on { RearmAction::Tagged } else { RearmAction::UserOff }, count);
    }
    let last_result = SET_RESULT.load(Relaxed);
    let now = Instant::now();
    if should_clear_refused_39(on, last_result) {
        // Off for a non-VRAM reason (menu, map/pause, resize): the next on is
        // for a fresh start, so clear remembered refusals and any step-down.
        *refused_39_held() = None;
        clear_stepped_down();
    } else if on {
        maybe_clear_stepped_down_for_vram(now);
    }
    let stepping = step_down_enabled();
    let capped = if stepping { capped_count(on, count, STEPPED_DOWN_MAX.load(Relaxed)) } else { count };
    let key = 1 + u32::from(on) * 8 + capped;
    if already_given(GIVEN.load(Relaxed), key, last_result, fresh_options()) {
        return true;
    }
    let flags = if on {
        RETAIN_RESOURCES_WHEN_OFF
    } else {
        normal_off_flags(last_result, RESULT_39_STREAK.load(Relaxed), sustained_39_release_enabled())
    };
    try_set_options(on, count, flags) == 0
}

/// One `slDLSSGSetOptions` request for `on` at `count` with `flags`,
/// without the `GIVEN` cache. Never calls `slDLSSGSetOptions` more than once
/// per frame during step-down (avoiding `Repeated slDLSSGSetOptions()` spam):
/// when a higher count fails, `STEPPED_DOWN_MAX` is lowered by one so the
/// next frame attempts the lower count cleanly. Repeated `OFF` refusals back
/// off after [`OFF_REFUSAL_BACKOFF_AFTER`] consecutive failures.
fn try_set_options(on: bool, count: u32, flags: u32) -> i32 {
    let Some(api) = api() else { return -1 };
    let last_result = SET_RESULT.load(Relaxed);
    let now = Instant::now();
    if should_clear_refused_39(on, last_result) {
        *refused_39_held() = None;
        clear_stepped_down();
    }
    let stepping = step_down_enabled();
    let requested = count;
    let count = if stepping { capped_count(on, count, STEPPED_DOWN_MAX.load(Relaxed)) } else { count };
    let key = 1 + u32::from(on) * 8 + count;
    // Inside the backoff of the same key's result-39 refusal or repeated OFF
    // refusal: ask nothing this present.
    if on && backoff_suppresses(backoff_39_enabled(), *refused_39_held(), key, now) {
        BACKOFF_SUPPRESSED.fetch_add(1, Relaxed);
        return crate::fgresume::OUT_OF_VRAM;
    }
    if off_backoff_suppresses(backoff_39_enabled(), on, OFF_REFUSALS.load(Relaxed), *refused_off_held(), key, now) {
        BACKOFF_SUPPRESSED.fetch_add(1, Relaxed);
        return last_result;
    }
    let cur_frame = crate::frame::current();
    if on && stepping && LAST_OPTIONS_FRAME.load(Relaxed) == cur_frame && count < requested {
        // Already sent an options call this frame; defer the stepped-down
        // count to the next frame so Streamline never flags repeated calls.
        return last_result;
    }
    let frame = *frame_held();
    let viewport = viewport();
    let options = build_dlssg_options(on, count, flags, frame, false);
    if on && LAST_REQUEST.load(Relaxed) == 1 && last_result != 0 {
        RETRIED_AFTER_OFF.fetch_add(1, Relaxed);
    }
    LAST_REQUEST.store(if on { 2 } else { 1 }, Relaxed);
    LAST_OPTIONS_FRAME.store(cur_frame, Relaxed);
    SET_OPTIONS_CALLS.fetch_add(1, Relaxed);
    // SAFETY: options of the SDK's layout, alive for the call.
    let result = unsafe { (api.dlssg_set_options)(&viewport, &options) };
    SET_RESULT.store(result, Relaxed);
    if result == crate::fgresume::OUT_OF_VRAM {
        RESULT_39_STREAK.fetch_add(1, Relaxed);
    } else if result == 0 {
        RESULT_39_STREAK.store(0, Relaxed);
    }
    if result == 0 {
        OFF_REFUSALS.store(0, Relaxed);
        *refused_off_held() = None;
        if stepping && on && count < requested {
            tracing::info!(requested, active = count, "Streamline: stepped DLSS-G generated frames down to what it accepts");
        }
        GIVEN.store(1 + u32::from(on) * 8 + count, Relaxed);
        *refused_39_held() = None;
        tracing::debug!(on, count, flags, "Streamline: DLSS-G options given");
        return 0;
    }
    if !on {
        REFUSED_OFFS.fetch_add(1, Relaxed);
        let refusals = OFF_REFUSALS.fetch_add(1, Relaxed).saturating_add(1);
        if refusals >= OFF_REFUSAL_BACKOFF_AFTER {
            *refused_off_held() = Some((key, now));
        }
    }
    let (next_cap, record_backoff) = step_down_after_failure(stepping, on, count, result);
    if let Some(next) = next_cap {
        note_stepped_down(next, now);
    }
    if record_backoff {
        *refused_39_held() = Some((key, now));
    }
    said("slDLSSGSetOptions", result);
    result
}

/// The results of the last `slDLSSGSetOptions` and `slDLSSGGetState` (0:
/// success): why DLSS-G shows no generated frames (`crate::fgresume`).
static SET_RESULT: AtomicI32 = AtomicI32::new(0);
static STATE_RESULT: AtomicI32 = AtomicI32::new(0);

pub(crate) fn dlssg_results() -> (i32, i32) {
    (SET_RESULT.load(Relaxed), STATE_RESULT.load(Relaxed))
}

/// A byte count as MB, as `crate::cardmem` counts them (>> 20).
pub(crate) fn est_vram_mb(bytes: u64) -> u64 {
    bytes >> 20
}

/// DLSS-G's state: its status bits (`DLSSGStatus`, 0 fine), the frames it
/// presented to each of the title's since the last ask, the most it can
/// generate to one, its estimated VRAM usage in bytes, and its minimum
/// width or height.
pub(crate) fn dlssg_state() -> Option<(u32, u32, u32, u64, u32)> {
    let api = api()?;
    let blank_state = || DlssgState {
        base: Base::new(Guid(0xcc8ac8e1, 0xa179, 0x44f5, [0x97, 0xfa, 0xe7, 0x41, 0x12, 0xf9, 0xbc, 0x61]), 4),
        estimated_vram_usage_in_bytes: 0,
        status: 0,
        min_width_or_height: 0,
        num_frames_actually_presented: 0,
        num_frames_to_generate_max: 0,
        reserved4: 0,
        is_vsync_support_available: 0,
        inputs_processing_completion_fence: std::ptr::null_mut(),
        last_present_inputs_processing_completion_fence_value: 0,
        is_dynamic_mfg_supported: 0,
    };
    let mut state = blank_state();
    let viewport = viewport();
    let frame = *frame_held();
    let minimal = MINIMAL_STATE_OPTIONS.load(Relaxed);
    let options = build_dlssg_options(true, 1, RETAIN_RESOURCES_WHEN_OFF, frame, minimal);
    // SAFETY: state and filled options of the SDK's layout for the call.
    let mut result = unsafe { (api.dlssg_get_state)(&viewport, &mut state, &options) };
    if result != 0 && result != crate::fgresume::OUT_OF_VRAM && !minimal {
        let min_options = build_dlssg_options(true, 1, RETAIN_RESOURCES_WHEN_OFF, frame, true);
        let mut s_min = blank_state();
        // SAFETY: minimal options retry for legacy plugins / external unlockers.
        let retry = unsafe { (api.dlssg_get_state)(&viewport, &mut s_min, &min_options) };
        if retry == 0 || (retry == crate::fgresume::OUT_OF_VRAM && s_min.num_frames_to_generate_max != 0) {
            result = retry;
            state = s_min;
            MINIMAL_STATE_OPTIONS.store(true, Relaxed);
            tracing::info!("Streamline: slDLSSGGetState accepted minimal DlssgOptions");
        }
    }
    said("slDLSSGGetState", result);
    STATE_RESULT.store(result, Relaxed);
    // Out of memory is a warning: the state is still written (its most is
    // never 0 when it is), and without it every present looks like one frame.
    state_accepted(result, state.num_frames_to_generate_max, crate::fgresume::on()).then_some((
        state.status,
        state.num_frames_actually_presented,
        state.num_frames_to_generate_max,
        state.estimated_vram_usage_in_bytes,
        state.min_width_or_height,
    ))
}

#[cfg(test)]
mod port_tests {
    use super::*;

    #[test]
    fn ngx_cache_check_refuses_only_on_access_denial() {
        use std::io::ErrorKind::{Interrupted, NotFound, PermissionDenied};
        use std::path::Path;
        let path = Path::new(r"C:\ProgramData\NVIDIA\NGX\models");
        assert!(check_ngx_path(path, |_| Err(PermissionDenied.into())).unwrap_err().contains("NGX"));
        assert!(check_ngx_path(path, |_| Err(Interrupted.into())).is_ok());
        assert!(check_ngx_path(path, |_| Err(NotFound.into())).is_ok());
        assert!(check_ngx_path(path, |p| Ok(p.to_owned())).is_ok());
        // a missing leaf still checks the nearest existing parent
        let result = check_ngx_path(path, |p| Err(if p == path { NotFound } else { PermissionDenied }.into()));
        assert!(result.is_err());
    }

    #[test]
    fn preload_requires_exactly_one() {
        assert!(preload_requested_from(Some("1")));
        assert!(preload_requested_from(Some(" 1 ")));
        for other in [None, Some(""), Some("0"), Some("on"), Some("true"), Some("2")] {
            assert!(!preload_requested_from(other), "{other:?}");
        }
    }

    #[test]
    fn debug_text_flag_is_added_only_when_asked() {
        assert_eq!(preference_flags(false) & DISABLE_DEBUG_TEXT, 0);
        assert_eq!(preference_flags(true) & DISABLE_DEBUG_TEXT, DISABLE_DEBUG_TEXT);
        assert_eq!(preference_flags(true) & !DISABLE_DEBUG_TEXT, preference_flags(false));
    }

    #[test]
    fn est_vram_mb_counts_mebibytes() {
        assert_eq!(est_vram_mb(0), 0);
        assert_eq!(est_vram_mb((1 << 20) - 1), 0);
        assert_eq!(est_vram_mb(1 << 20), 1);
        assert_eq!(est_vram_mb((13 << 20) + 999), 13);
        assert_eq!(est_vram_mb(u64::MAX), u64::MAX >> 20);
    }

    #[test]
    fn refused_off_cannot_hide_a_fresh_on_or_a_refused_on_a_fresh_off() {
        let on = 1 + 8 + 3;
        let off = 1 + 3;
        for (old, attempted) in [(on, off), (off, on)] {
            assert!(!already_given(old, attempted, 0, true));
            for error in [crate::fgresume::OUT_OF_VRAM, -1] {
                assert!(!already_given(old, old, error, true));
                assert!(already_given(old, old, error, false));
                assert!(!already_given(old, attempted, error, true));
            }
            // Only a clean SetOptions permits reuse. A later GetState
            // warning cannot invalidate a successful request.
            assert!(already_given(old, old, 0, true));
            assert!(!already_given(0, old, 0, true));
        }
    }

    #[test]
    fn a_result_39_refusal_backs_off_for_one_second() {
        assert!(!retry_due(Duration::ZERO));
        assert!(!retry_due(Duration::from_millis(999)));
        assert!(retry_due(Duration::from_secs(1)));
        assert!(retry_due(Duration::from_secs(30)));
        let at = Instant::now();
        let key = 1 + 8 + 3;
        // Same key, fresh: held back. Due, another key, nothing stored, or
        // the switch off: asked again at once (a count change or a menu
        // toggle, which clears REFUSED_39 through an off call, bypasses).
        assert!(backoff_suppresses(true, Some((key, at)), key, at));
        assert!(backoff_suppresses(true, Some((key, at)), key, at + Duration::from_millis(999)));
        assert!(!backoff_suppresses(true, Some((key, at)), key, at + Duration::from_secs(1)));
        assert!(!backoff_suppresses(true, Some((key, at)), key + 1, at));
        assert!(!backoff_suppresses(true, None, key, at));
        assert!(!backoff_suppresses(false, Some((key, at)), key, at));
    }

    #[test]
    fn token_cache_reuses_interleaved_frames_without_extra_fetches() {
        let mut cache = TokenCache::new();
        let mut fetched = Vec::new();
        let mut next = 0x1000usize;
        let (update, submit) = {
            let mut fetch = |idx: u32| {
                fetched.push(idx);
                next += 0x10;
                Some(next as Token)
            };
            let update = cache.get_or_fetch(7, &mut fetch).unwrap();
            let submit = cache.get_or_fetch(6, &mut fetch).unwrap();
            assert_ne!(update, submit);
            for _ in 0..20 {
                assert_eq!(cache.get_or_fetch(7, &mut fetch).unwrap(), update);
                assert_eq!(cache.get_or_fetch(6, &mut fetch).unwrap(), submit);
            }
            (update, submit)
        };
        assert_ne!(update, submit);
        assert_eq!(fetched, vec![7, 6]);
    }

    #[test]
    fn token_cache_evicts_round_robin_and_clear_drops_everything() {
        let mut cache = TokenCache::new();
        let calls = std::cell::Cell::new(0usize);
        let mut fetch = |_idx: u32| {
            let n = calls.get() + 1;
            calls.set(n);
            Some((0x2000 + n * 0x10) as Token)
        };
        for idx in 1..=TOKEN_CACHE_CAP as u32 {
            assert!(cache.get_or_fetch(idx, &mut fetch).is_some());
        }
        assert_eq!(calls.get(), TOKEN_CACHE_CAP);
        // A ninth index takes the oldest slot; the oldest is fetched again.
        assert!(cache.get_or_fetch(9, &mut fetch).is_some());
        assert_eq!(calls.get(), TOKEN_CACHE_CAP + 1);
        assert!(cache.get_or_fetch(1, &mut fetch).is_some());
        assert_eq!(calls.get(), TOKEN_CACHE_CAP + 2);
        // Index 2 was evicted by index 1's refetch; index 3 is still cached.
        let before = calls.get();
        assert!(cache.get_or_fetch(3, &mut fetch).is_some());
        assert_eq!(calls.get(), before);
        assert!(cache.get_or_fetch(2, &mut fetch).is_some());
        assert_eq!(calls.get(), before + 1);
        cache.clear();
        let before = calls.get();
        assert!(cache.get_or_fetch(1, &mut fetch).is_some());
        assert_eq!(calls.get(), before + 1);
        assert!(cache.get_or_fetch(1, &mut fetch).is_some());
        assert_eq!(calls.get(), before + 1);
    }

    #[test]
    fn token_cache_does_not_remember_a_failed_or_null_token() {
        let mut cache = TokenCache::new();
        let calls = std::cell::Cell::new(0usize);
        let mut fail = |_idx: u32| {
            calls.set(calls.get() + 1);
            None
        };
        assert!(cache.get_or_fetch(3, &mut fail).is_none());
        assert!(cache.get_or_fetch(3, |_| Some(std::ptr::null_mut())).is_none());
        assert_eq!(calls.get(), 1);
        let ok = cache.get_or_fetch(3, |_| Some(0x3000 as Token));
        assert!(ok.is_some());
        assert_eq!(calls.get(), 1);
        // The null answer was not cached either: a later good fetch fills it.
        assert_eq!(cache.get_or_fetch(3, |_| None), Some(0x3000 as Token));
    }

    #[test]
    fn a_state_is_filled_cleanly_or_under_a_39_warning() {
        // 39 with a filled state: presented counts from this same call are
        // real beside state_result=39, not stale.
        assert!(state_accepted(0, 0, false));
        assert!(state_accepted(crate::fgresume::OUT_OF_VRAM, 5, true));
        assert!(!state_accepted(crate::fgresume::OUT_OF_VRAM, 0, true));
        assert!(!state_accepted(crate::fgresume::OUT_OF_VRAM, 5, false));
        assert!(!state_accepted(1, 5, true));
    }

    #[test]
    fn a_frame_is_refreshed_only_when_resize_reset_is_on() {
        let first = Frame { window: [1920, 1080], format: 28, back_buffers: 3, render: [1280, 720] };
        let resized = Frame { window: [2560, 1440], format: 10, back_buffers: 2, render: [1707, 960] };
        // On: every call refreshes window, format, buffers and render size.
        assert_eq!(refresh_frame(true, None, first), Some(first));
        assert_eq!(refresh_frame(true, Some(first), resized), Some(resized));
        // Off: the first frame is latched, as before.
        assert_eq!(refresh_frame(false, None, first), Some(first));
        assert_eq!(refresh_frame(false, Some(first), resized), Some(first));
    }

    /// A fake slDLSSGSetOptions: records (on, count, flags) and returns
    /// the scripted results in order (0 once they run out).
    struct FakeSet {
        calls: Vec<(bool, u32, u32)>,
        results: std::collections::VecDeque<i32>,
    }

    impl FakeSet {
        fn new(results: &[i32]) -> Self {
            FakeSet { calls: Vec::new(), results: results.iter().copied().collect() }
        }
        fn call(&mut self, on: bool, count: u32, flags: u32) -> i32 {
            self.calls.push((on, count, flags));
            self.results.pop_front().unwrap_or(0)
        }
    }

    #[test]
    fn rearm_release_is_on_only_for_an_explicit_on_value() {
        // Default off: unset, 0 and anything else keep the old behaviour.
        assert!(!rearm_release_from(None));
        assert!(!rearm_release_from(Some("")));
        assert!(!rearm_release_from(Some("0")));
        assert!(!rearm_release_from(Some("off")));
        assert!(!rearm_release_from(Some("false")));
        assert!(!rearm_release_from(Some("2")));
        assert!(!rearm_release_from(Some("enabled")));
        // Only an explicit on turns it on.
        assert!(rearm_release_from(Some("1")));
        assert!(rearm_release_from(Some("on")));
        assert!(rearm_release_from(Some("ON")));
        assert!(rearm_release_from(Some(" true ")));
        assert!(rearm_release_from(Some("yes")));
    }

    #[test]
    fn a_pending_rearm_sends_a_releasing_off_then_a_retaining_on() {
        let mut machine = Rearm::new();
        let mut fake = FakeSet::new(&[0, 0]);
        assert!(machine.arm(true, true));
        assert_eq!(machine.state, RearmState::NeedOff);
        // NeedOff: a tagged step sends the non-retaining off and is not
        // a given on for this present, even where the off is accepted.
        assert!(!machine.step(true, RearmAction::Tagged, 2, &mut |on, c, f| fake.call(on, c, f)));
        assert_eq!(machine.state, RearmState::AwaitOn);
        assert_eq!(fake.calls, [(false, 2, 0)]);
        // AwaitOn: a tagged step sends on with the normal retain flag.
        assert!(machine.step(true, RearmAction::Tagged, 2, &mut |on, c, f| fake.call(on, c, f)));
        assert_eq!(machine.state, RearmState::Idle);
        assert_eq!(fake.calls, [(false, 2, 0), (true, 2, RETAIN_RESOURCES_WHEN_OFF)]);
    }

    #[test]
    fn rearm_counts_one_change_per_step_including_trigger_and_off_together() {
        use RearmState::*;
        assert_eq!(rearm_counts(Idle, NeedOff, RearmAction::RearmOff), (1, 0, 0));
        assert_eq!(rearm_counts(Idle, AwaitOn, RearmAction::RearmOff), (1, 1, 0));
        assert_eq!(rearm_counts(NeedOff, NeedOff, RearmAction::Tagged), (0, 0, 0));
        assert_eq!(rearm_counts(NeedOff, AwaitOn, RearmAction::Tagged), (0, 1, 0));
        assert_eq!(rearm_counts(AwaitOn, AwaitOn, RearmAction::Tagged), (0, 0, 0));
        assert_eq!(rearm_counts(AwaitOn, Idle, RearmAction::Tagged), (0, 0, 1));
        assert_eq!(rearm_counts(AwaitOn, Idle, RearmAction::UserOff), (0, 1, 0));
        assert_eq!(rearm_counts(NeedOff, Idle, RearmAction::UserOff), (0, 1, 0));
        assert_eq!(rearm_counts(Idle, Idle, RearmAction::UserOff), (0, 0, 0));
    }

    #[test]
    fn the_trigger_present_is_the_releasing_off() {
        let mut machine = Rearm::new();
        let mut fake = FakeSet::new(&[0]);
        assert!(machine.step(true, RearmAction::RearmOff, 3, &mut |on, c, f| fake.call(on, c, f)));
        assert_eq!(machine.state, RearmState::AwaitOn);
        assert_eq!(fake.calls, [(false, 3, 0)]);
    }

    #[test]
    fn a_refused_releasing_off_stays_needoff_and_retries_off_never_on() {
        let mut machine = Rearm::new();
        let mut fake = FakeSet::new(&[5, 0, 0]);
        assert!(machine.arm(true, true));
        // The off is refused: still NeedOff, and the step is no success
        // (it must never come back as a given on through the cache).
        assert!(!machine.step(true, RearmAction::Tagged, 2, &mut |on, c, f| fake.call(on, c, f)));
        assert_eq!(machine.state, RearmState::NeedOff);
        assert_eq!(fake.calls, [(false, 2, 0)]);
        // The next tagged step retries the off, again not an on.
        assert!(!machine.step(true, RearmAction::Tagged, 2, &mut |on, c, f| fake.call(on, c, f)));
        assert_eq!(machine.state, RearmState::AwaitOn);
        assert_eq!(fake.calls, [(false, 2, 0), (false, 2, 0)]);
        assert!(machine.step(true, RearmAction::Tagged, 2, &mut |on, c, f| fake.call(on, c, f)));
        assert_eq!(machine.state, RearmState::Idle);
    }

    #[test]
    fn a_refused_on_after_an_accepted_off_retries_on_only() {
        let mut machine = Rearm::new();
        let mut fake = FakeSet::new(&[0, 7, 0]);
        assert!(machine.arm(true, true));
        assert!(!machine.step(true, RearmAction::Tagged, 2, &mut |on, c, f| fake.call(on, c, f)));
        assert_eq!(machine.state, RearmState::AwaitOn);
        // The on is refused: stay AwaitOn...
        assert!(!machine.step(true, RearmAction::Tagged, 2, &mut |on, c, f| fake.call(on, c, f)));
        assert_eq!(machine.state, RearmState::AwaitOn);
        // ...and the next step sends on again, with no second off.
        assert!(machine.step(true, RearmAction::Tagged, 2, &mut |on, c, f| fake.call(on, c, f)));
        assert_eq!(machine.state, RearmState::Idle);
        assert_eq!(fake.calls, [(false, 2, 0), (true, 2, RETAIN_RESOURCES_WHEN_OFF), (true, 2, RETAIN_RESOURCES_WHEN_OFF)]);
    }

    #[test]
    fn a_user_off_while_pending_releases_and_clears_only_on_success() {
        let mut machine = Rearm::new();
        let mut fake = FakeSet::new(&[5, 0]);
        assert!(machine.arm(true, true));
        // Refused: the cycle is still pending, the off released resources.
        assert!(!machine.step(true, RearmAction::UserOff, 2, &mut |on, c, f| fake.call(on, c, f)));
        assert_eq!(machine.state, RearmState::NeedOff);
        assert_eq!(fake.calls, [(false, 2, 0)]);
        // Accepted: the cycle clears.
        assert!(machine.step(true, RearmAction::UserOff, 2, &mut |on, c, f| fake.call(on, c, f)));
        assert_eq!(machine.state, RearmState::Idle);
        assert_eq!(fake.calls, [(false, 2, 0), (false, 2, 0)]);
        // The same from AwaitOn (the off already accepted once).
        let mut machine = Rearm::new();
        let mut fake = FakeSet::new(&[0, 0]);
        assert!(machine.arm(true, true));
        assert!(!machine.step(true, RearmAction::Tagged, 2, &mut |on, c, f| fake.call(on, c, f)));
        assert_eq!(machine.state, RearmState::AwaitOn);
        assert!(machine.step(true, RearmAction::UserOff, 2, &mut |on, c, f| fake.call(on, c, f)));
        assert_eq!(machine.state, RearmState::Idle);
        assert_eq!(fake.calls, [(false, 2, 0), (false, 2, 0)]);
    }

    #[test]
    fn a_refusal_at_the_trigger_does_not_arm_the_rearm() {
        // The gate is the stuck toggle's verdict (should_toggle in
        // dlssfg): under a result-39 refusal with under two presented
        // it is closed, and the machine stays idle. The switch off and
        // an already pending cycle likewise never arm.
        let mut machine = Rearm::new();
        assert!(!machine.arm(true, false));
        assert_eq!(machine.state, RearmState::Idle);
        assert!(!machine.arm(false, true));
        assert_eq!(machine.state, RearmState::Idle);
        assert!(machine.arm(true, true));
        assert!(!machine.arm(true, true));
        assert_eq!(machine.state, RearmState::NeedOff);
    }

    #[test]
    fn released_off_does_not_keep_dlssg_resources() {
        assert_eq!(super::let_go_flags() & super::RETAIN_RESOURCES_WHEN_OFF, 0);
        assert_eq!(super::RETAIN_RESOURCES_WHEN_OFF, 1 << 3);
    }

    #[test]
    fn normal_requests_keep_the_retaining_flag() {
        // Idle user off: the retaining off, as before, and no cycle.
        let mut machine = Rearm::new();
        let mut fake = FakeSet::new(&[0]);
        assert!(machine.step(true, RearmAction::UserOff, 2, &mut |on, c, f| fake.call(on, c, f)));
        assert_eq!(machine.state, RearmState::Idle);
        assert_eq!(fake.calls, [(false, 2, RETAIN_RESOURCES_WHEN_OFF)]);
        // Idle tagged on: the retaining on.
        let mut fake = FakeSet::new(&[0]);
        assert!(machine.step(true, RearmAction::Tagged, 2, &mut |on, c, f| fake.call(on, c, f)));
        assert_eq!(fake.calls, [(true, 2, RETAIN_RESOURCES_WHEN_OFF)]);
        // Switch off: a rearm trigger is the old retaining off.
        let mut fake = FakeSet::new(&[0]);
        assert!(machine.step(false, RearmAction::RearmOff, 2, &mut |on, c, f| fake.call(on, c, f)));
        assert_eq!(machine.state, RearmState::Idle);
        assert_eq!(fake.calls, [(false, 2, RETAIN_RESOURCES_WHEN_OFF)]);
    }


    #[test]
    fn reflex_state_gate_switch_is_default_on_and_0_off_restores() {
        for on in [None, Some(""), Some("1"), Some("on"), Some(" ON "), Some("yes"), Some("anything")] {
            assert!(parse_state_gate(on), "{on:?}");
        }
        for off in [Some("0"), Some("off"), Some("OFF"), Some(" false "), Some("no")] {
            assert!(!parse_state_gate(off), "{off:?}");
        }
    }

    #[test]
    fn reflex_state_gate_skips_the_sample_while_direct_calls_or_markers_run() {
        // From larpcity PR #6897 by ExzoTikStyle, adapted to this tree's
        // helpers: during Sleep/SetOptions (direct) the meter's sample is
        // skipped without running and a marker still goes through at
        // once; during a marker the sample is skipped too. Once both
        // release, the sample runs again.
        std::thread::scope(|scope| {
            let probe = |also_mark: bool| {
                let (tx, rx) = std::sync::mpsc::channel();
                scope.spawn(move || {
                    if also_mark {
                        assert!(matches!(REFLEX_DIRECT.try_lock(), Err(TryLockError::WouldBlock)));
                    }
                    let mut called = false;
                    let sampled = try_reflex_state(|| {
                        called = true;
                        7
                    });
                    let marker = also_mark.then(|| with_pcl_marker(|| 9));
                    let _ = tx.send((called, sampled, marker));
                });
                // Release the outer gate before joining even if a call blocks.
                rx.recv_timeout(std::time::Duration::from_secs(5))
            };
            let direct = with_reflex_direct(|| probe(true));
            assert_eq!(direct, Ok((false, None, Some(9))), "sample during Sleep/SetOptions");
            let marker = with_pcl_marker(|| probe(false));
            assert_eq!(marker, Ok((false, None, None)), "sample during a PCL marker");
        });
        assert_eq!(try_reflex_state(|| 42), Some(42), "sample after all readers release");
    }

    #[test]
    fn reflex_state_is_none_when_streamline_was_never_set_up() {
        // The absent path (no API, or GetState not offered with the gate
        // on): no sample, no panic; the latency line tolerates it.
        assert!(reflex_state().is_none());
    }

    #[test]
    fn step_down_cap_applies_only_when_on() {
        assert_eq!(capped_count(true, 3, 0), 3);
        assert_eq!(capped_count(true, 3, 1), 1);
        assert_eq!(capped_count(true, 1, 2), 1);
        assert_eq!(capped_count(false, 3, 1), 3);
    }

    #[test]
    fn off_does_not_clear_refused_39_while_last_result_is_39() {
        assert!(!should_clear_refused_39(false, crate::fgresume::OUT_OF_VRAM));
        assert!(should_clear_refused_39(false, 0));
        assert!(should_clear_refused_39(false, -1));
        assert!(!should_clear_refused_39(true, 0));
    }

    #[test]
    fn repeated_off_refusals_back_off_after_three_failures() {
        let at = Instant::now();
        let off_key = 1 + 3;
        assert!(!off_backoff_suppresses(true, false, 0, Some((off_key, at)), off_key, at));
        assert!(!off_backoff_suppresses(true, false, 2, Some((off_key, at)), off_key, at));
        assert!(off_backoff_suppresses(true, false, 3, Some((off_key, at)), off_key, at));
        assert!(off_backoff_suppresses(true, false, 18_000, Some((off_key, at)), off_key, at + Duration::from_millis(999)));
        assert!(!off_backoff_suppresses(true, false, 3, Some((off_key, at)), off_key, at + Duration::from_secs(1)));
        assert!(!off_backoff_suppresses(true, true, 3, Some((off_key, at)), off_key, at));
        assert!(!off_backoff_suppresses(false, false, 3, Some((off_key, at)), off_key, at));
    }

    #[test]
    fn step_down_defers_lower_count_instead_of_retrying_same_frame() {
        assert_eq!(step_down_after_failure(true, true, 3, crate::fgresume::OUT_OF_VRAM), (Some(2), false));
        assert_eq!(step_down_after_failure(true, true, 2, crate::fgresume::OUT_OF_VRAM), (Some(1), false));
        assert_eq!(step_down_after_failure(true, true, 1, crate::fgresume::OUT_OF_VRAM), (None, true));
        assert_eq!(step_down_after_failure(true, true, 1, -1), (None, false));
        assert_eq!(step_down_after_failure(false, true, 3, crate::fgresume::OUT_OF_VRAM), (None, true));
        assert_eq!(step_down_after_failure(true, false, 3, crate::fgresume::OUT_OF_VRAM), (None, false));
    }

    #[test]
    fn stepped_down_cap_clears_when_vram_recovers_after_cooldown() {
        let now = Instant::now();
        let target = 13_000 << 20;
        let comfortably_under = target - (600 << 20);
        let tight = target - (100 << 20);
        let old = Some(now - Duration::from_secs(10));
        let fresh = Some(now - Duration::from_secs(9));
        assert!(should_clear_stepped_down_for_vram(2, old, now, false, comfortably_under, target));
        assert!(!should_clear_stepped_down_for_vram(0, old, now, false, comfortably_under, target));
        assert!(!should_clear_stepped_down_for_vram(2, fresh, now, false, comfortably_under, target));
        assert!(!should_clear_stepped_down_for_vram(2, old, now, true, comfortably_under, target));
        assert!(!should_clear_stepped_down_for_vram(2, old, now, false, tight, target));
        assert!(!should_clear_stepped_down_for_vram(2, old, now, false, comfortably_under, 0));
    }

    #[test]
    fn backbuffer_extent_falls_back_from_zero_to_remembered_window() {
        let zero = Extent { top: 0, left: 0, width: 0, height: 0 };
        let frame = Some(Frame { window: [2560, 1440], format: 28, back_buffers: 3, render: [1280, 720] });
        let resolved = resolve_backbuffer_extent(zero, frame);
        assert_eq!((resolved.width, resolved.height), (2560, 1440));
        let explicit = Extent { top: 0, left: 0, width: 1920, height: 1080 };
        assert_eq!(resolve_backbuffer_extent(explicit, frame).width, 1920);
        assert_eq!(resolve_backbuffer_extent(zero, None).width, 0);
    }

    #[test]
    fn sustained_result_39_drops_retain_flag_unless_opted_out() {
        assert!(sustained_39_release_from(None));
        assert!(sustained_39_release_from(Some("1")));
        assert!(!sustained_39_release_from(Some("0")));
        assert!(!sustained_39_release_from(Some("off")));
        assert_eq!(normal_off_flags(0, 5, true), RETAIN_RESOURCES_WHEN_OFF);
        assert_eq!(normal_off_flags(crate::fgresume::OUT_OF_VRAM, 1, true), RETAIN_RESOURCES_WHEN_OFF);
        assert_eq!(normal_off_flags(crate::fgresume::OUT_OF_VRAM, 2, true), 0);
        assert_eq!(normal_off_flags(crate::fgresume::OUT_OF_VRAM, 5, false), RETAIN_RESOURCES_WHEN_OFF);
    }

    #[test]
    fn get_state_options_fill_full_and_minimal_layouts() {
        let f = Frame { window: [5120, 1440], format: 24, back_buffers: 4, render: [2560, 720] };
        let full = build_dlssg_options(true, 1, RETAIN_RESOURCES_WHEN_OFF, Some(f), false);
        assert_eq!(full.mode, 1);
        assert_eq!((full.color_width, full.color_height, full.num_back_buffers), (5120, 1440, 4));
        assert_eq!((full.mvec_depth_width, full.mvec_depth_height, full.color_buffer_format), (2560, 720, 24));
        let min = build_dlssg_options(true, 1, RETAIN_RESOURCES_WHEN_OFF, Some(f), true);
        assert_eq!((min.color_width, min.color_height, min.num_back_buffers), (5120, 1440, 4));
        assert_eq!((min.mvec_depth_width, min.mvec_depth_height, min.color_buffer_format), (0, 0, 0));
    }
}
