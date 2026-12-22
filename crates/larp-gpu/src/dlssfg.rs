//! Frame generation between the title's presented frames, by one of two
//! generators: NVIDIA's DLSS frame generation, through NVIDIA Streamline
//! ([`crate::streamline`]), or AMD's FSR frame generation
//! ([`crate::fsrfg`]). How many frames are generated to each of
//! the title's (none, or one to five: 2x to 6x, the built-in MFG unlocker
//! raising DLSS's maximum where the card and gate allow) and by which
//! generator are asked for at any time ([`ask`], [`ask_generator`], from the
//! layer's settings: at the start and from its menu), within what the
//! generator offers ([`offered`]: DLSS up to five with the unlocker, FSR one); off until
//! asked. Unless one is named, DLSS generates where Streamline is loaded
//! and offers it, else FSR where AMD's runtime does. Either generator works
//! with either of the layer's upscalers: both answer the title's upscaler
//! dispatch, which gives frame generation its inputs.
//!
//! The two differ in who shows the frames. With DLSS, Streamline does: the
//! swap chain is its proxy, a frame's camera and inputs are given to it
//! ([`streamline_frame`]) and the title's present, made as it always is,
//! becomes the generated frames and the title's own, each shown at its time
//! by Streamline's pacing. With FSR the layer does: the context is made and
//! driven through AMD's runtime ([`crate::ffx`]), it writes into pictures of
//! ours, and a thread of ours shows them (below). Both need the same three
//! things of each of the title's frames:
//!
//! - its depth and motion vectors, which the title names in its upscaler
//!   dispatch and may write again before its present: [`dispatched`] copies
//!   them, in the title's list where the dispatch stands, into textures of
//!   ours;
//! - its camera, read from the title's viewport record at the same point
//!   (through what `apps/larp` set with [`set_camera_source`]);
//! - its final picture, which is what the title presents: [`present`].
//!
//! The title records a frame's dispatch, submits its lists and presents on
//! different threads, and it records the next frame while this one is still
//! to be presented; so what [`dispatched`] gathers waits by title list until
//! that list is submitted ([`submitted`], on the thread that also presents).
//!
//! With FSR, at a present the frames between the last picture and this one
//! are generated on a list of ours and the first is shown at once; the others
//! and the title's own picture, kept in a texture of ours, are shown at
//! even steps of the title's frame time by a thread of ours ([`pacer`]).
//! The title's present call never waits for any of it.
//!
//! Where the title presents more planes than its picture (`crate::planes`:
//! its interface, of another size), frames are generated from the picture
//! alone, at its own size. The other planes are copied into textures of
//! ours at the present, since the title draws into its own again before
//! the last of the frame's pictures is shown, and every picture shown is
//! drawn over the window with those copies blended over it: the generated
//! ones carry the interface of the frame they lead up to, and no interface
//! goes through the generation.
//!
//! A count asked for is taken at the title's next present ([`switch`]),
//! the one point where nothing of ours is between two of its frames but
//! what still waits to be shown of the last, which every present catches
//! up with:
//!
//! - FSR on: the presenting side ([`Presenting`]) is made there and the
//!   pacer started; inputs gathered before are let go, so the first frame
//!   generated to is one whose dispatch was copied after; the context is
//!   made at the first frame with inputs;
//! - FSR off: what waits of the last frame is caught up with, our lists are
//!   waited for, and the presenting side, the context, our pictures and
//!   input copies are released; the title's presents go the plain way, as
//!   in a run that never had frame generation;
//! - DLSS on, off, or from one count to another: Streamline is given the
//!   new options ([`crate::streamline::dlssg`]); it keeps its resources
//!   while off;
//! - from one generator to the other: the one before goes off first, then
//!   the other comes on as above; the generation starts anew.
//!
//! FSR given up after failures ([`give_up`]) goes off at the next
//! present and stays off: a count asked of it later is not taken, and
//! [`offered`] says why. A context AMD's runtime refuses to make is not
//! asked of it again for the same picture, render size and flags; FSR
//! steps aside meanwhile, and DLSS does not take over.

use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Once, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::{
    D3D12_COMMAND_LIST_TYPE_COMPUTE, D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_FENCE_FLAG_NONE, D3D12_HEAP_FLAG_NONE, D3D12_HEAP_PROPERTIES,
    D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_DESC, D3D12_RESOURCE_DIMENSION_TEXTURE2D,
    D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, D3D12_RESOURCE_FLAG_NONE,
    D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
    D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_PRESENT, D3D12_RESOURCE_STATE_RENDER_TARGET,
    D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATES, ID3D12CommandAllocator, ID3D12Fence,
    ID3D12GraphicsCommandList, ID3D12Resource,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_R10G10B10A2_UNORM, DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::IDXGISwapChain3;
use windows::core::Interface;

use crate::dlss::{Map, Params, succeeded};
use crate::host::{Host, HostList, transition};
use crate::object::This;

/// `LARP_FG_HDR10=1` (off unless `1`): frame generation is told the picture
/// is HDR (`DLSSG.ColorBuffersHDR`) also when it is the HDR10 (PQ, BT.2020)
/// scene in `R10G10B10A2` while the swap chain presents HDR10
/// ([`crate::hdr::hdr_active`]), not only for an scRGB `R16G16B16A16_FLOAT`
/// picture. Off: only the float picture is said to be HDR, as before, so an
/// HDR10 picture is taken for SDR. From larp-dilih 1.2.2 (GPL-3.0,
/// `color_buffers_hdr`; ZerefDragnee1l 2e9e9fd87).
fn fg_hdr10() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("LARP_FG_HDR10").is_ok_and(|v| v.trim() == "1");
        if on {
            tracing::info!("frame generation: an HDR10 picture is said to be HDR (LARP_FG_HDR10=1)");
        }
        on
    })
}

/// `DLSSG.ColorBuffersHDR` for a picture of `format`, with the swap chain
/// presenting HDR10 or not (`hdr_active`) and [`fg_hdr10`] (`hdr10`).
fn color_buffers_hdr(format: i32, hdr_active: bool, hdr10: bool) -> bool {
    format == DXGI_FORMAT_R16G16B16A16_FLOAT.0 || (hdr10 && hdr_active && format == DXGI_FORMAT_R10G10B10A2_UNORM.0)
}

#[cfg(test)]
#[test]
fn color_buffers_hdr_tracks_scrgb_and_asked_hdr10() {
    let (float, ten) = (DXGI_FORMAT_R16G16B16A16_FLOAT.0, DXGI_FORMAT_R10G10B10A2_UNORM.0);
    assert!(color_buffers_hdr(float, false, false));
    assert!(color_buffers_hdr(float, true, true));
    // Off: as before, an HDR10 picture is not said to be HDR.
    assert!(!color_buffers_hdr(ten, true, false));
    assert!(color_buffers_hdr(ten, true, true));
    assert!(!color_buffers_hdr(ten, false, true));
    assert!(!color_buffers_hdr(windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R8G8B8A8_UNORM.0, true, true));
}

/// The most frames generated to one of the title's (a 6x rate).
const MOST_GENERATED: u32 = 5;

/// Raw offered maximum clamped to the current per-title-frame cap; `LARP_MFG_BUILTIN=0`/`off`
/// restores the old 4x cap (3 generated frames). Pure, so the rollback is tested.
fn cap_most(most: u32, builtin: bool) -> u32 {
    let cap = if builtin { MOST_GENERATED } else { crate::mfg::LEGACY_MOST_GENERATED };
    most.clamp(1, cap)
}

/// The state our input copies are in between the lists that use them.
const INPUT_REST: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;

/// The state our pictures (the kept frame and the generated ones) are in
/// between the lists that use them: the two they are shown from, a copy
/// where a picture has the window's size and nothing lies over it, a draw
/// where not.
pub(crate) const PICTURE_REST: D3D12_RESOURCE_STATES =
    D3D12_RESOURCE_STATES(D3D12_RESOURCE_STATE_COPY_SOURCE.0 | D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE.0);

/// The state our copies of the planes over the picture are in between the
/// lists that use them: the one they are drawn from.
const OVER_REST: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE;

/// Evaluations that fail in a row before a generator is given up for the
/// run.
const FAILURES_TO_GIVE_UP: u32 = 8;

/// The frames FSR generates to one of the title's: the one between two of
/// them (`frame-interpolation.md`).
const FSR_MOST: u32 = 1;

/// `NVSDK_NGX_Feature_FrameGeneration`.
const NGX_FEATURE_FRAME_GENERATION: i32 = 11;

/// What generates the frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Generator {
    /// NVIDIA's, through NGX, the core the upscaler uses.
    Dlss,
    /// AMD's, through its FidelityFX runtime ([`crate::fsrfg`]).
    Fsr,
    /// The layer's own, from the title's motion vectors ([`crate::mvfg`]):
    /// on any card.
    Mvfg,
    /// NVIDIA's, through Streamline ([`crate::streamline`]), which also
    /// shows the frames.
    Streamline,
}

impl Generator {
    const BOTH: [Generator; 4] = [Generator::Dlss, Generator::Fsr, Generator::Mvfg, Generator::Streamline];

    fn index(self) -> usize {
        self as usize
    }

    // MVFG scatters one key per motion texel. The vendor contexts take the depth grid.
    // With LARP_MVFG_RETIRE off the size is the render size, as before.
    fn input_size(self, render: [u32; 2], vectors_size: [u32; 2], retire: bool) -> [u32; 2] {
        match self {
            Generator::Mvfg if retire => vectors_size,
            _ => render,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Generator::Dlss => "DLSS",
            Generator::Fsr => "FSR",
            Generator::Mvfg => "MVFG",
            Generator::Streamline => "DLSS (Streamline)",
        }
    }
}

/// The count last given to [`ask`].
static ASKED: AtomicU32 = AtomicU32::new(0);

pub(crate) mod gaps;
pub(crate) mod report;

/// The generator last given to [`ask_generator`]: 1 DLSS (NGX), 2 FSR,
/// 3 MVFG, 4 DLSS through Streamline, 0 the default.
static ASKED_GENERATOR: AtomicU32 = AtomicU32::new(0);

fn asks_dlss_at_start(_asked: u32, generator: u32) -> bool {
    generator == 4
}

/// Settings are loaded before the gameplay device is made. Streamline is
/// started only when Streamline's generator (`Generator::Streamline == 4`)
/// is explicitly chosen so F10 can turn generation on later; direct NGX
/// (`Generator::Dlss == 1`) does not need Streamline.
pub(crate) fn dlss_asked_at_start() -> bool {
    asks_dlss_at_start(ASKED.load(Relaxed), ASKED_GENERATOR.load(Relaxed))
}

/// [`prepare`]'s findings by generator: the most frames it generates to one
/// of the title's, or why it is not there.
static OFFERED: [OnceLock<Result<u32, String>>; 4] = [const { OnceLock::new() }; 4];

/// The versions of FSR frame generation AMD's runtime offers on the card,
/// newest first; and the one it runs for the last context made.
static FSR_VERSIONS: OnceLock<Vec<String>> = OnceLock::new();
static FSR_RUNS: Mutex<Option<String>> = Mutex::new(None);

/// Why a generator was given up for the run, once it was.
static GAVE_UP: [OnceLock<String>; 4] = [const { OnceLock::new() }; 4];

/// Frame generation does without [`prepare`] only where the layer does not
/// answer the title's upscaler.
const NO_UPSCALER: &str =
    "the layer does not answer the title's upscaler, and the frame's depth and motion vectors come from its dispatch";

const NO_CAMERA_HOOK: &str = "no hook for this build (the title's viewport records): no camera";

/// `generator` can generate in this run.
fn can(generator: Generator) -> bool {
    GAVE_UP[generator.index()].get().is_none() && matches!(OFFERED[generator.index()].get(), Some(Ok(_)))
}

/// The most frames `generator` can generate to one of the title's, or why
/// it cannot in this run. DLSS applies the built-in MFG unlocker's effective
/// maximum dynamically (`LARP_MFG_BUILTIN`), and Streamline respects the same
/// rollback cap.
fn offered_by(generator: Generator) -> Result<u32, String> {
    if let Some(why) = GAVE_UP[generator.index()].get() {
        return Err(format!("given up for the rest of the run: {why}"));
    }
    match OFFERED[generator.index()].get() {
        Some(Ok(_)) if generator == Generator::Streamline => {
            available_streamline().map(|most| cap_most(most, crate::mfg::builtin_on()))
        }
        Some(Ok(raw)) if generator == Generator::Dlss => {
            Ok(crate::mfg::effective_max_generated(*raw).clamp(1, MOST_GENERATED))
        }
        Some(Ok(raw)) => Ok(*raw),
        Some(Err(why)) => Err(why.clone()),
        None => Err(NO_UPSCALER.to_owned()),
    }
}

/// The most frames DLSS generates to one of the title's as Streamline last
/// said with its frame generation on (0: not said yet). [`prepare`] asks
/// before the swap chain is made, when Streamline may not know.
static DLSS_MOST: AtomicU32 = AtomicU32::new(0);

/// Whether the settings ask for Streamline's frame generation, whose swap
/// chain takes the buffers [`crate::host::buffers`] gives it.
pub(crate) fn streamline_selected() -> bool {
    chosen() == Generator::Streamline
}

/// The generator [`ask_generator`] named; unless it named one, DLSS where it
/// can generate, else FSR where it can.
fn chosen() -> Generator {
    match ASKED_GENERATOR.load(Relaxed) {
        1 if crate::vendor::vendor() == crate::vendor::NVIDIA => Generator::Dlss,
        2 => Generator::Fsr,
        3 => Generator::Mvfg,
        // Streamline only where it is there: the launcher names it in F10 but
        // starts the game without Streamline's files (LARP_STREAMLINE_DIR
        // pointing at an empty folder), and then the NGX generator is what
        // generates, not nothing. Falls through to the default below.
        4 if can(Generator::Streamline) => Generator::Streamline,
        // DLSS asked on another card (AMD, Intel), where it is not there: FSR's
        _ if !can(Generator::Dlss) && can(Generator::Fsr) => Generator::Fsr,
        // Neither vendor's is there (an RTX 20 or 30 card without AMD's runtime): the layer's own
        _ if !can(Generator::Dlss) && can(Generator::Mvfg) => Generator::Mvfg,
        _ => Generator::Dlss,
    }
}

/// The generator that generates when frames are asked for, and the most
/// frames it can generate to one of the title's (DLSS 1 to 3, FSR 1); or
/// why there is no frame generation in this run (no upscaler of the
/// layer's, no camera hook, no Streamline, no AMD runtime, given up after
/// failures, ...).
pub fn offered() -> Result<(Generator, u32), String> {
    let generator = chosen();
    offered_by(generator).map(|most| (generator, most)).map_err(|why| {
        if ASKED_GENERATOR.load(Relaxed) == 0 {
            let fsr = offered_by(Generator::Fsr).err().unwrap_or_default();
            let mvfg = offered_by(Generator::Mvfg).err().unwrap_or_default();
            format!("DLSS: {why}; FSR: {fsr}; MVFG: {mvfg}")
        } else {
            format!("{}: {why}", generator.name())
        }
    })
}

/// Asks for `count` frames generated to each of the title's (0: off), from
/// any thread at any time; taken at the title's next present. What will be
/// generated: `count` within what [`offered`] says, 0 where it offers none.
pub fn ask(count: u32) -> u32 {
    ASKED.store(count.min(MOST_GENERATED), Relaxed);
    wanted().1
}

/// Asks for a generator (1 DLSS, 2 FSR, 3 MVFG; `None`: the default, DLSS where it
/// can generate, else FSR), from any thread at any time; taken at the
/// title's next present.
pub fn ask_generator(which: Option<u32>) {
    ASKED_GENERATOR.store(
        match which {
            Some(n @ (1..=4)) => n,
            _ => 0,
        },
        Relaxed,
    );
}

/// For the settings menu: how frame generation stands against what was
/// asked for, and which generator generates; empty while none is asked for.
pub fn status() -> String {
    let asked = asked();
    if asked == 0 {
        return String::new();
    }
    let (generator, most) = match offered() {
        Ok(found) => found,
        Err(why) => return format!("Not there: {why}."),
    };
    // The layer's upscaler, whose dispatch gives the inputs: as the title
    // was last told, without fixing what it is told first.
    if !crate::dlss::on() {
        return "Needs the layer's upscaler (DLSS or FSR) on.".to_owned();
    }
    let count = asked.min(most);
    let mut said = if (running(), generated_each()) != (Some(generator), count) {
        format!("{}: taken at the title's next present.", generator.name())
    } else {
        match generator {
            Generator::Dlss => format!("DLSS generates {count} to each frame ({}x).", count + 1),
            Generator::Fsr => format!("FSR generates {count} to each frame ({}x), by {}.", count + 1, fsr_version()),
            Generator::Mvfg => format!("MVFG (the layer's own, from motion vectors) generates {count} to each frame ({}x).", count + 1),
            Generator::Streamline => format!("DLSS (Streamline) generates {count} to each frame ({}x); Streamline shows and paces them.", count + 1),
        }
    };
    if asked > most {
        said.push_str(&format!(" Its most is {}x.", most + 1));
    }
    if generator == Generator::Dlss
        && let Some(note) = crate::mfg::status_note()
    {
        said.push(' ');
        said.push_str(&note);
    }
    said
}

/// The version of FSR frame generation that runs: the one AMD's runtime
/// named for the last context made, else the newest it offers, which it
/// makes unless told otherwise.
fn fsr_version() -> String {
    held(&FSR_RUNS).clone().unwrap_or_else(|| {
        FSR_VERSIONS.get().and_then(|v| v.first()).map_or_else(|| "?".to_owned(), |v| format!("{v} (offered)"))
    })
}

/// The four-part version of a `VS_FIXEDFILEINFO`, found by its signature with
/// the structure version 1.0 behind it (`verrsrc.h`); the signature alone is
/// also in the code of a file that reads version resources itself.
pub(crate) fn file_version(file: &[u8]) -> Option<[u16; 4]> {
    // The signature, then the structure's version where the whole is sought.
    let start = [0xFEEF_04BD_u32.to_le_bytes(), 0x0001_0000_u32.to_le_bytes()].concat();
    let at = file.windows(start.len()).position(|w| w == start)?;
    let u32_at = |at: usize| Some(u32::from_le_bytes(file.get(at..at + 4)?.try_into().ok()?));
    let (most, least) = (u32_at(at + 8)?, u32_at(at + 12)?);
    Some([
        (most >> 16) as u16,
        most as u16,
        (least >> 16) as u16,
        least as u16,
    ])
}

#[cfg(test)]
#[test]
fn file_version_reads_fixed_file_info() {
    let fixed: Vec<u8> = [0xFEEF_04BD_u32, 0x0001_0000, (310 << 16) | 9, 16 << 16]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
    let mut file = vec![0u8; 16];
    file.extend_from_slice(&fixed);
    file.extend_from_slice(&[0u8; 8]);
    assert_eq!(file_version(&file), Some([310, 9, 16, 0]));
    assert_eq!(file_version(&[0u8; 32]), None);
    // The 1.0 structure version is required, not just the signature.
    let mut wrong = fixed.clone();
    wrong[4..8].copy_from_slice(&2u32.to_le_bytes());
    assert_eq!(file_version(&wrong), None);
}

#[cfg(test)]
#[test]
fn rollback_switch_and_effective_max_map_generators_to_their_cap() {
    assert_eq!(cap_most(0, true), 1);
    assert_eq!(cap_most(3, true), 3);
    assert_eq!(cap_most(5, true), 5);
    assert_eq!(cap_most(9, true), 5);
    // `LARP_MFG_BUILTIN=0`/`off`: old 4x cap (3 generated) for every generator.
    assert_eq!(cap_most(0, false), 1);
    assert_eq!(cap_most(3, false), 3);
    assert_eq!(cap_most(5, false), 3);
    // DLSS effective max mapping with the built-in unlocker on/off.
    use crate::mfg::{Arch, effective_max_generated_with};
    assert_eq!(effective_max_generated_with(5, Arch::Blackwell, true, false, false, false, false, 5, true), 5);
    assert_eq!(effective_max_generated_with(5, Arch::Ada, true, false, true, false, false, 5, true), 5);
    assert_eq!(effective_max_generated_with(3, Arch::Ada, true, false, false, true, false, 5, true), 1);
    assert_eq!(effective_max_generated_with(5, Arch::Blackwell, true, false, false, false, false, 5, false), 3);
}

/// What was asked for.
pub(crate) fn asked() -> u32 {
    ASKED.load(Relaxed)
}

/// The generator asked for, and the count asked for within what it offers.
/// Uses [`offered_by`] so the built-in MFG unlocker's effective maximum (and
/// the `LARP_MFG_BUILTIN` rollback) apply here too, and Streamline's most is
/// read again from its present-path value (`DLSS_MOST`) once it is known.
fn wanted() -> (Generator, u32) {
    let generator = chosen();
    match offered_by(generator) {
        Ok(most) if can(generator) => (generator, asked().min(most)),
        _ => (generator, 0),
    }
}

/// The frames generated to each of the title's as of its last present (0:
/// off), and the generator (its index and one; 0: off); changed only by
/// [`switch`], under the lock of [`PRESENTING`], which holds a presenting
/// side exactly while they are not 0.
static GENERATED_EACH: AtomicU32 = AtomicU32::new(0);
static RUNNING: AtomicU32 = AtomicU32::new(0);

/// The frames generated to each of the title's now (0: off).
pub fn generated_each() -> u32 {
    GENERATED_EACH.load(Relaxed)
}

/// Whether any frame generation is active at the last present (DLSS,
/// Streamline, FSR or MVFG). The frame clock suspends adaptive holds and the
/// native VSync divisor hold while true.
pub(crate) fn generating() -> bool {
    GENERATED_EACH.load(Relaxed) != 0
}

/// The generator that generates now.
pub fn running() -> Option<Generator> {
    Generator::BOTH.into_iter().find(|g| g.index() as u32 + 1 == RUNNING.load(Relaxed))
}

/// Whether a layer-managed generator (DLSS or FSR) is currently running or
/// actually available to run (including across temporary pauses). Blocked or
/// restart-pending requests, or requests while the layer upscaler is off,
/// return `false` so native pacing stays eligible.
pub(crate) fn generator_effective() -> bool {
    generator_effective_for(running().is_some(), wanted().1, crate::dlss::on())
}

fn generator_effective_for(running: bool, wanted: u32, upscaler_on: bool) -> bool {
    running || (wanted != 0 && upscaler_on)
}

fn held<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// The title's camera for the frame it is drawing: its camera matrix (rows
/// right, up, back and position in the world; a point of the camera's
/// space times the matrix is the point in the world) and its projection's
/// near and far distance, vertical field of view in degrees and aspect.
#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub matrix: [[f32; 4]; 4],
    pub near: f32,
    pub far: f32,
    pub fov_degrees: f32,
    pub aspect: f32,
}

static CAMERA_SOURCE: OnceLock<fn() -> Option<Camera>> = OnceLock::new();

/// Sets what reads the title's camera on the thread that records its
/// upscaler dispatch. Without one no frame is generated.
pub fn set_camera_source(source: fn() -> Option<Camera>) {
    let _ = CAMERA_SOURCE.set(source);
}

/// Asks each generator whether it is there, and keeps the answers for
/// [`offered`]: Streamline, set up when the host device was made, and AMD's
/// runtime, once [`crate::ffx::prepare`] loaded it. The lines to print:
/// each generator's answer, and what frame generation starts with.
pub fn prepare() -> Vec<String> {
    let mut lines = Vec::new();
    for generator in Generator::BOTH {
        let _ = OFFERED[generator.index()].get_or_init(|| match generator {
            Generator::Dlss => available_dlss(),
            Generator::Fsr => available_fsr(),
            Generator::Mvfg => available_mvfg(),
            Generator::Streamline => available_streamline(),
        });
        let found = offered_by(generator);
        let name = generator.name();
        lines.push(match found {
            Ok(most) => format!(
                "frame generation by {name} available: at most {most} generated to each frame of the title ({}x){}",
                most + 1,
                match generator {
                    Generator::Dlss | Generator::Mvfg | Generator::Streamline => String::new(),
                    Generator::Fsr => format!("; versions {}", FSR_VERSIONS.get().map_or(String::new(), |v| v.join(", "))),
                }
            ),
            Err(why) => format!("frame generation by {name} not there: {why}"),
        });
    }
    let ((generator, start), asked) = (wanted(), asked());
    let name = generator.name();
    lines.push(format!(
        "frame generation {}; changed in the layer's menu, made at the first present it is on for",
        match start {
            0 => "off at the start".to_owned(),
            n if n < asked => format!("by {name} at the start, {n} generated to each frame ({}x; asked {}x)", n + 1, asked + 1),
            n => format!("by {name} at the start, {n} generated to each frame ({}x)", n + 1),
        },
    ));
    lines
}

/// The most frames NGX's feature generates to one of the title's, or why
/// it is not there.
fn available_dlss() -> Result<u32, String> {
    if crate::hostcaps::pretend_pascal() {
        return Err("LARP_PRETEND_GPU=pascal: a GeForce GTX card has no DLSS frame generation".to_owned());
    }
    let ngx = crate::dlss::ngx().ok_or("NGX is not ready (DLSS's line says why)")?;
    if CAMERA_SOURCE.get().is_none() {
        return Err(NO_CAMERA_HOOK.to_owned());
    }
    let _held = crate::dlss::lock();
    let mut caps = std::ptr::null_mut();
    // SAFETY: the core's export; it writes the map's pointer.
    let result = unsafe { (ngx.capability)(&mut caps) };
    if !succeeded(result) || caps.is_null() {
        return Err(format!("NGX gave no capability parameters ({result:#x})"));
    }
    let map = Map { params: caps, layout: ngx.layout };
    let available = map.get_i32(c"FrameGeneration.Available");
    let old_driver = map.get_i32(c"FrameGeneration.NeedsUpdatedDriver");
    let init_result = map.get_i32(c"FrameGeneration.FeatureInitResult");
    let driver = (map.get_u32(c"FrameGeneration.MinDriverVersionMajor"), map.get_u32(c"FrameGeneration.MinDriverVersionMinor"));
    let most = map.get_u32(c"DLSSG.MultiFrameCountMax");
    // SAFETY: a map from the capability call, which the caller destroys.
    unsafe { (ngx.destroy)(caps) };
    if old_driver.is_some_and(|v| v != 0) {
        return Err(format!("frame generation needs a newer driver (at least {:?}.{:?})", driver.0, driver.1));
    }
    if available != Some(1) {
        let legacy_hint = if matches!(crate::mfg::arch(), crate::mfg::Arch::AmpereTuring)
            && !crate::mfg::external_loaded()
        {
            "; RTX 20/30 lacks hardware DLSS Frame Generation - switch to FSR FG or MVFG, or enable an external MFG Unlocker DLL with Streamline"
        } else {
            ""
        };
        return Err(format!(
            "frame generation is not available (FrameGeneration.Available {available:?}, FeatureInitResult \
             {init_result:?}; the model nvngx_dlssg.dll is looked for in the model folder LARP_DLSS_PATH){legacy_hint}"
        ));
    }
    crate::mfg::try_unlock_loaded_providers();
    Ok(most.unwrap_or(1).clamp(1, MOST_GENERATED))
}

/// The most frames Streamline's frame generation makes to one of the
/// title's, or why it is not there.
fn available_streamline() -> Result<u32, String> {
    if crate::hostcaps::pretend_pascal() {
        return Err("LARP_PRETEND_GPU=pascal: a GeForce GTX card has no DLSS frame generation".to_owned());
    }
    if !crate::streamline::active() {
        return Err(crate::streamline::status().unwrap_or_else(|| "Streamline is not set up".to_owned()));
    }
    if CAMERA_SOURCE.get().is_none() {
        return Err(NO_CAMERA_HOOK.to_owned());
    }
    // Streamline's get-state is present-thread only; the present path stores
    // what it says in DLSS_MOST. One until then, so the menu never calls it
    // from its own thread while the present thread is inside Streamline.
    let said = DLSS_MOST.load(Relaxed);
    let most = if said == 0 { 1 } else { said.clamp(1, MOST_GENERATED) };
    // A count Streamline refused is not offered again (LARP_SL_STEPDOWN).
    Ok(crate::streamline::stepped_down_max().map_or(most, |cap| most.min(cap)))
}

/// The layer's own generator needs only the frame's inputs, which come with
/// the title's upscaler dispatch (and the camera that gives their view).
fn available_mvfg() -> Result<u32, String> {
    if CAMERA_SOURCE.get().is_none() {
        return Err(NO_CAMERA_HOOK.to_owned());
    }
    Ok(crate::mvfg::MOST)
}

/// The most frames FSR generates to one of the title's, or why it is not
/// there: AMD's runtime, and a version of its frame generation for the card.
fn available_fsr() -> Result<u32, String> {
    crate::ffx::prepare().map_err(|why| format!("AMD's FidelityFX runtime is not there: {why}"))?;
    if CAMERA_SOURCE.get().is_none() {
        return Err(NO_CAMERA_HOOK.to_owned());
    }
    let versions: Vec<String> = crate::ffx::versions(crate::ffx::CREATE_FRAMEGENERATION).into_iter().map(|(_, name)| name).collect();
    if versions.is_empty() {
        return Err("AMD's FidelityFX runtime offers no frame generation on this card".to_owned());
    }
    let _ = FSR_VERSIONS.set(versions);
    Ok(FSR_MOST)
}

/// What the layer's answer to the title's upscaler dispatch (DLSS's or
/// FSR's) knows of the frame.
pub(crate) struct Dispatched {
    /// The title's depth and motion vector textures.
    pub depth: This,
    pub vectors: This,
    pub render: [u32; 2],
    pub upscale: [u32; 2],
    pub vectors_scale: [f32; 2],
    /// As passed to the upscaler, in render pixels.
    pub jitter: [f32; 2],
    pub reset: bool,
    /// The two plane distances of the description (the title swaps them
    /// when its depth is inverted) and its vertical field of view, radians.
    pub planes: [f32; 2],
    pub fov: f32,
    pub depth_inverted: bool,
    pub vectors_jittered: bool,
    pub vectors_at_output: bool,
}

/// Our copies of a frame's depth and motion vectors. Whoever names them in
/// a list holds a share until the list has run.
struct InputCopies {
    depth: ID3D12Resource,
    vectors: ID3D12Resource,
    /// Width, height and format of the title's two textures.
    made_for: [(u64, u32, i32); 2],
}

fn input_sizes_fit(render: [u32; 2], vectors: [u32; 2], made_for: [(u64, u32, i32); 2]) -> bool {
    [render, vectors].into_iter().zip(made_for).all(|(size, (width, height, _))| {
        !size.contains(&0) && u64::from(size[0]) <= width && size[1] <= height
    })
}

#[cfg(test)]
#[test]
fn streamline_start_is_requested_only_for_explicit_streamline() {
    // Auto (0) and direct NGX DLSS (1) do not need Streamline at startup.
    assert!(!asks_dlss_at_start(1, 0));
    assert!(!asks_dlss_at_start(3, 1));
    assert!(!asks_dlss_at_start(0, 0));
    assert!(!asks_dlss_at_start(0, 1));
    assert!(!asks_dlss_at_start(1, 2));
    assert!(!asks_dlss_at_start(1, 3));
    // Explicit Streamline generator (4) is kept so F10 can enable it live.
    assert!(asks_dlss_at_start(0, 4));
    assert!(asks_dlss_at_start(2, 4));
}

#[test]
fn mvfg_context_matches_the_motion_grid_for_both_vector_resolutions() {
    let render = [1280, 720];
    let display = [1920, 1080];
    assert_eq!(Generator::Mvfg.input_size(render, render, true), render);
    assert_eq!(Generator::Mvfg.input_size(render, display, true), display);
    // Switch off: the old render-sized MVFG context.
    assert_eq!(Generator::Mvfg.input_size(render, display, false), render);
    for generator in [Generator::Dlss, Generator::Fsr, Generator::Streamline] {
        assert_eq!(generator.input_size(render, display, true), render);
        assert_eq!(generator.input_size(render, display, false), render);
    }
    let copies = [(1280, 720, 0), (1920, 1080, 0)];
    assert!(input_sizes_fit(render, display, copies));
    assert!(!input_sizes_fit(display, display, copies));
    assert!(!input_sizes_fit(render, [1920, 1081], copies));
    assert!(!input_sizes_fit(render, [0, 1080], copies));
}

/// A frame's inputs, from its dispatch to its present.
struct Inputs {
    copies: Arc<InputCopies>,
    render: [u32; 2],
    /// The part of the motion vector texture the frame uses.
    vectors_size: [u32; 2],
    vectors_scale: [f32; 2],
    jitter: [f32; 2],
    reset: bool,
    planes: [f32; 2],
    fov: f32,
    depth_inverted: bool,
    vectors_jittered: bool,
    vectors_at_output: bool,
    camera: Option<Camera>,
    consumed: crate::framewarp::ConsumedInput,
}

static COPIES: Mutex<Option<Arc<InputCopies>>> = Mutex::new(None);

/// Inputs by the title list their dispatch was recorded into, until that
/// list is submitted; and whether there are any.
static PENDING: Mutex<Vec<(usize, Inputs)>> = Mutex::new(Vec::new());
static PENDING_ANY: AtomicBool = AtomicBool::new(false);

// A recorder can be halfway through a dispatch when generation stops.
// A later restart must not admit inputs or misses from that dispatch.
// Bumped only by `clear_recordings` (the `LARP_FG_OFF_CLEANUP` path),
// so with the switch off the epoch never moves and captures are admitted
// exactly as before. From VODKA PR #2918 (GPL-3.0-or-later).
static INPUT_EPOCH: AtomicU64 = AtomicU64::new(0);

fn current_inputs<'a, T>(
    lock: &'a Mutex<T>,
    epoch: &AtomicU64,
    captured: u64,
) -> Option<MutexGuard<'a, T>> {
    let guard = held(lock);
    (epoch.load(Relaxed) == captured).then_some(guard)
}

/// The inputs of the dispatch last submitted, until a present takes them.
static SUBMITTED: Mutex<Option<Inputs>> = Mutex::new(None);

/// Reflex 2 Frame Warp's own pending/submitted inputs (kept apart from frame
/// generation's so either path can be off without disturbing the other).
static FW_PENDING: Mutex<Vec<(usize, Option<crate::framewarp::WarpFrameInputs>)>> = Mutex::new(Vec::new());
static FW_PENDING_ANY: AtomicBool = AtomicBool::new(false);
static FW_SUBMITTED: Mutex<Option<Option<crate::framewarp::WarpFrameInputs>>> = Mutex::new(None);

// Since the last report.
/// By generator ([`Generator::index`]).
static GENERATED: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
static PRESENTED: AtomicU64 = AtomicU64::new(0);
static TITLE_FRAMES: AtomicU64 = AtomicU64::new(0);
/// By generator.
static FAILED: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
static NO_INPUTS: AtomicU64 = AtomicU64::new(0);
static NO_CAMERA: AtomicU64 = AtomicU64::new(0);
static STEPPED_ASIDE: AtomicU64 = AtomicU64::new(0);
static RESETS: AtomicU64 = AtomicU64::new(0);
static LATE: AtomicU64 = AtomicU64::new(0);
static DROPPED: AtomicU64 = AtomicU64::new(0);
static COPIED: AtomicU64 = AtomicU64::new(0);
static UNSUBMITTED: AtomicU64 = AtomicU64::new(0);
/// Since the start; by generator.
static FEATURES: AtomicU64 = AtomicU64::new(0);
static COPIES_MADE: AtomicU64 = AtomicU64::new(0);

fn describe(texture: &ID3D12Resource) -> (D3D12_RESOURCE_DESC, (u64, u32, i32)) {
    // SAFETY: a live resource.
    let desc = unsafe { texture.GetDesc() };
    (desc, (desc.Width, desc.Height, desc.Format.0))
}

/// A texture of ours like `desc`, in `state`.
pub(crate) fn texture(desc: &D3D12_RESOURCE_DESC, state: D3D12_RESOURCE_STATES) -> Option<ID3D12Resource> {
    let host = crate::host::host()?;
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: plain creation of a texture.
    match unsafe { host.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, desc, state, None, &mut made) } {
        Ok(()) => made.inspect(|t| {
            crate::hostmem::committed(crate::hostmem::Pool::FrameGen, &heap, t);
            crate::residprio::set_resource(&host.device, t, crate::residprio::Priority::Critical);
        }),
        Err(e) => {
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Relaxed) {
                tracing::warn!(
                    error = %e,
                    width = desc.Width,
                    height = desc.Height,
                    format = desc.Format.0,
                    "frame generation: a texture of ours could not be made (said once)"
                );
            }
            None
        }
    }
}

/// Our copies for a depth and a motion vector texture of the title: the
/// ones there are if they fit, else new ones.
fn input_copies(
    epoch: u64,
    depth: &ID3D12Resource,
    vectors: &ID3D12Resource,
) -> Option<Arc<InputCopies>> {
    let (depth_desc, depth_key) = describe(depth);
    let (vectors_desc, vectors_key) = describe(vectors);
    let mut slot = current_inputs(&COPIES, &INPUT_EPOCH, epoch)?;
    if let Some(copies) = slot.as_ref().filter(|c| c.made_for == [depth_key, vectors_key]) {
        return Some(copies.clone());
    }
    // As the title's, less what only its own use needs: a copy is written
    // by copies and read by the feature.
    let like = |mut desc: D3D12_RESOURCE_DESC| {
        desc.Alignment = 0;
        desc.Flags &= D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL;
        desc
    };
    let made = Arc::new(InputCopies {
        depth: texture(&like(depth_desc), INPUT_REST)?,
        vectors: texture(&like(vectors_desc), INPUT_REST)?,
        made_for: [depth_key, vectors_key],
    });
    COPIES_MADE.fetch_add(1, Relaxed);
    tracing::debug!(
        depth = format_args!("{}x{} format {}", depth_key.0, depth_key.1, depth_key.2),
        motion_vectors = format_args!("{}x{} format {}", vectors_key.0, vectors_key.1, vectors_key.2),
        "frame generation: copies of the frame's depth and motion vectors made"
    );
    *slot = Some(made.clone());
    Some(made)
}

fn wants_inputs() -> bool {
    generated_each() != 0 || shared_inputs()
}

/// The inputs' other consumers, which can run with generation off: Frame
/// Warp (upstream VODKA PR #2918 also names XeFG and neural rendering,
/// which this tree does not have).
fn shared_inputs() -> bool {
    crate::framewarp::wants_inputs()
}

// Frame Warp may turn on, capture inputs and turn off between two
// presents. Remember even a capture that fails after allocating a pair.
// With `LARP_FG_OFF_CLEANUP` off this is exactly `wants_inputs`.
fn recording_inputs() -> bool {
    if !fg_off_cleanup() {
        return wants_inputs();
    }
    generated_each() != 0 || note_shared(&SHARED_WHILE_OFF, shared_inputs())
}

fn note_shared(seen: &AtomicBool, active: bool) -> bool {
    if active {
        seen.store(true, Relaxed);
    }
    active
}

/// Records a Frame Warp input (or an explicit miss) for `title_list`, carrying a
/// cut forward from an earlier recording of the same list. Returns whether this
/// frame is a cut (no view should be published).
fn record_fw_pending(key: usize, mut inputs: Option<crate::framewarp::WarpFrameInputs>, epoch: u64) -> bool {
    let Some(mut pending) = current_inputs(&FW_PENDING, &INPUT_EPOCH, epoch) else {
        return true;
    };
    if let Some(pos) = pending.iter().position(|(k, _)| *k == key) {
        let (_, prior) = pending.remove(pos);
        if let Some(next) = inputs.as_mut() {
            next.reset |= prior.as_ref().is_none_or(|p| p.reset);
        }
    }
    let cut = inputs.as_ref().is_none_or(|i| i.reset);
    if pending.len() >= 8 {
        pending.remove(0);
        UNSUBMITTED.fetch_add(1, Relaxed);
    }
    pending.push((key, inputs));
    FW_PENDING_ANY.store(true, Relaxed);
    cut
}

/// An upscaler dispatch whose inputs could not be copied: Frame Warp must not
/// reuse an older frame's depth with a newer camera.
fn fw_missed_upscale(epoch: u64, title_list: Option<This>) {
    if !crate::framewarp::active() {
        return;
    }
    if let Some(title_list) = title_list {
        record_fw_pending(title_list as usize, None, epoch);
    }
    crate::framewarp::publish_view(None, crate::framewarp::snapshot_consumed());
}

/// The title's upscaler dispatch was answered on `list`, the host side of
/// `title_list`: the frame's depth and motion vectors are copied where the
/// dispatch stands, and its camera is read.
pub(crate) fn dispatched(list: &HostList, title_list: This, d: &Dispatched) {
    let epoch = INPUT_EPOCH.load(std::sync::atomic::Ordering::Acquire);
    if !recording_inputs() {
        return;
    }
    let want_fw = crate::framewarp::active();
    let _zone = larp_tracy::zone!("frame generation: copy the frame's inputs");
    let (Some(depth), Some(vectors)) = (crate::resource::host_resource(d.depth), crate::resource::host_resource(d.vectors)) else {
        if want_fw {
            fw_missed_upscale(epoch, Some(title_list));
        }
        return;
    };
    let Some(copies) = input_copies(epoch, depth, vectors) else {
        if want_fw {
            fw_missed_upscale(epoch, Some(title_list));
        }
        return;
    };
    const COPY_SOURCE: u32 = 0x800;
    crate::list::uses(list, d.depth, COPY_SOURCE);
    crate::list::uses(list, d.vectors, COPY_SOURCE);
    // SAFETY: an open host list; the title's two textures in the layouts
    // it hands them to its upscaler in, which shaders read and so a copy
    // may (`crate::barriers`); our two, which every list leaves in their
    // state of rest.
    unsafe {
        list.list.ResourceBarrier(&[
            transition(&copies.depth, INPUT_REST, D3D12_RESOURCE_STATE_COPY_DEST),
            transition(&copies.vectors, INPUT_REST, D3D12_RESOURCE_STATE_COPY_DEST),
        ]);
        list.list.CopyResource(&copies.depth, depth);
        list.list.CopyResource(&copies.vectors, vectors);
        list.list.ResourceBarrier(&[
            transition(&copies.depth, D3D12_RESOURCE_STATE_COPY_DEST, INPUT_REST),
            transition(&copies.vectors, D3D12_RESOURCE_STATE_COPY_DEST, INPUT_REST),
        ]);
    }
    list.hold(Box::new(copies.clone()));
    COPIED.fetch_add(1, Relaxed);
    let inputs = Inputs {
        copies,
        render: d.render,
        vectors_size: if d.vectors_at_output { d.upscale } else { d.render },
        vectors_scale: d.vectors_scale,
        jitter: d.jitter,
        reset: d.reset,
        planes: d.planes,
        fov: d.fov,
        depth_inverted: d.depth_inverted,
        vectors_jittered: d.vectors_jittered,
        vectors_at_output: d.vectors_at_output,
        camera: CAMERA_SOURCE.get().and_then(|read| read()),
        consumed: crate::framewarp::snapshot_consumed(),
    };
    let key = title_list as usize;
    if want_fw {
        let view = if inputs.reset {
            None
        } else {
            inputs.camera.as_ref().and_then(|c| View::of(c, inputs.planes, inputs.fov, inputs.depth_inverted))
        };
        let fw = view.map(|view| crate::framewarp::WarpFrameInputs {
            depth: inputs.copies.depth.clone(),
            depth_size: inputs.render,
            depth_inverted: inputs.depth_inverted,
            reset: inputs.reset,
            view,
            consumed: inputs.consumed,
        });
        let cut = record_fw_pending(key, fw, epoch);
        crate::framewarp::publish_view(view.filter(|_| !cut), inputs.consumed);
    }
    let Some(mut pending) = current_inputs(&PENDING, &INPUT_EPOCH, epoch) else {
        return;
    };
    if fg_off_cleanup() && !recording_inputs() {
        return;
    }
    // A list recorded again without having been submitted, and lists the
    // title threw away.
    pending.retain(|(k, _)| *k != key);
    if pending.len() >= 8 {
        pending.remove(0);
        UNSUBMITTED.fetch_add(1, Relaxed);
    }
    pending.push((key, inputs));
    PENDING_ANY.store(true, Relaxed);
}

/// The title submits `lists`, in this order, on the thread that presents:
/// on the card's queue now, or held by their queue and run by the next
/// present at the latest (`crate::queue::release_held`).
pub(crate) fn submitted(lists: &[This]) {
    let fg_any = PENDING_ANY.load(Relaxed);
    let fw_any = FW_PENDING_ANY.load(Relaxed);
    if !fg_any && !fw_any {
        return;
    }
    if fg_any {
        let mut pending = held(&PENDING);
        for &list in lists {
            if let Some(i) = pending.iter().position(|(k, _)| *k == list as usize) {
                let (_, mut inputs) = pending.remove(i);
                let mut submitted = held(&SUBMITTED);
                // A dispatch no present took: its reset still counts.
                inputs.reset |= submitted.as_ref().is_some_and(|earlier| earlier.reset);
                *submitted = Some(inputs);
            }
        }
        PENDING_ANY.store(!pending.is_empty(), Relaxed);
    }
    if fw_any {
        let mut pending = held(&FW_PENDING);
        for &list in lists {
            if let Some(i) = pending.iter().position(|(k, _)| *k == list as usize) {
                let (_, mut inputs) = pending.remove(i);
                let mut submitted = held(&FW_SUBMITTED);
                // A dispatch no present took: its reset (or miss) still counts.
                if let Some(next) = inputs.as_mut()
                    && let Some(prior) = submitted.as_ref()
                {
                    next.reset |= prior.as_ref().is_none_or(|earlier| earlier.reset);
                }
                *submitted = Some(inputs);
            }
        }
        FW_PENDING_ANY.store(!pending.is_empty(), Relaxed);
    }
}

/// The submitted upscaler depth + camera inputs for Reflex 2 Frame Warp,
/// consumed at the direct present path when frame generation is not running.
pub(crate) fn take_for_framewarp() -> Option<crate::framewarp::WarpFrameInputs> {
    let submitted = held(&FW_SUBMITTED).take();
    match submitted {
        Some(None) => {
            crate::framewarp::missed_present();
            None
        }
        Some(Some(i)) => Some(i),
        None => None,
    }
}

/// Drops pending/submitted Frame Warp inputs (called when the switch turns off).
pub(crate) fn clear_framewarp_inputs() {
    held(&FW_PENDING).clear();
    FW_PENDING_ANY.store(false, Relaxed);
    *held(&FW_SUBMITTED) = None;
}

/// The warped HUD-less picture made inside `streamline_frame` when Frame Warp
/// runs alongside DLSS-G, consumed by the host present so what Streamline was
/// given and what the caller copies into the back buffer stay the same picture.
static SL_WARPED: Mutex<Option<ID3D12Resource>> = Mutex::new(None);

pub(crate) fn take_streamline_warped() -> Option<ID3D12Resource> {
    held(&SL_WARPED).take()
}

/// Drops this frame's parallel Frame Warp inputs after a frame-generation
/// present took the shared submitted inputs: the host must not warp the same
/// frame again on its direct path (double warp), and an explicit miss still
/// resets calibration.
fn drop_framewarp_inputs_for_present() {
    if let Some(v) = held(&FW_SUBMITTED).take()
        && v.is_none()
    {
        crate::framewarp::missed_present();
    }
}

/// Rollback (`LARP_FRAME_WARP_WITH_FG=0`): a present handled by frame generation
/// drops the Frame Warp inputs and resets its tracker, as before the combo.
fn framewarp_with_fg_off() {
    if crate::framewarp::active() {
        let _ = held(&FW_SUBMITTED).take();
        crate::framewarp::missed_present();
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!(
                "frame warp: combining Frame Warp with frame generation is not enabled; Frame Warp runs only with frame generation off"
            );
        }
    }
}

/// The title's camera as DLSS Ray Reconstruction takes it (`crate::dlss`),
/// read now, on the thread that records the upscaler dispatch: world to view
/// and view to clip (unjittered), row-major, row vectors (NVIDIA's DLSS-RR
/// guide: "row major order and use left multiplication"). `None` without a
/// camera hook or a camera that fits the dispatch's planes and field of view.
pub(crate) fn camera_matrices(planes: [f32; 2], fov: f32, depth_inverted: bool) -> Option<[[[f32; 4]; 4]; 2]> {
    let camera = CAMERA_SOURCE.get().and_then(|read| read())?;
    let view = View::of_parts(&camera, planes, fov, depth_inverted)?;
    Some([single(&view.from_world), single(&view.to_clip)])
}

pub(crate) type M4 = [[f64; 4]; 4];

/// Far plane past which the projection switches to the infinite-far form (ported from LMB
/// v0.8.1).
const FAR_LIMIT: f64 = 1e30;

/// Left-handed row-vector perspective (`+X` right, `+Y` up, `+Z` forward), matching NVIDIA NGX
/// DLSS-G and Streamline (`sl::Constants`) conventions. Depth maps to `[0, 1]` (or `[1, 0]` when
/// `depth_inverted` is true). Ported from LMB v0.8.1 for the raw-reflection trace camera.
pub(crate) fn perspective_lh(
    near: f64,
    far: f64,
    fov: f64,
    aspect: f64,
    depth_inverted: bool,
) -> Option<(M4, M4, f32)> {
    if !(near.is_finite()
        && !far.is_nan()
        && near > 0.0
        && near < far.min(FAR_LIMIT)
        && fov.is_finite()
        && fov > 0.01
        && fov < 3.1
        && aspect.is_finite()
        && aspect > 0.1
        && aspect < 10.0)
    {
        return None;
    }
    let sy = 1.0 / (fov * 0.5).tan();
    let sx = sy / aspect;
    let (a, b) = match (far >= FAR_LIMIT, depth_inverted) {
        (false, false) => (far / (far - near), -near * far / (far - near)),
        (false, true) => (-near / (far - near), near * far / (far - near)),
        (true, false) => (1.0, -near),
        (true, true) => (0.0, near),
    };
    let to_clip = [
        [sx, 0.0, 0.0, 0.0],
        [0.0, sy, 0.0, 0.0],
        [0.0, 0.0, a, 1.0],
        [0.0, 0.0, b, 0.0],
    ];
    let from_clip = [
        [1.0 / sx, 0.0, 0.0, 0.0],
        [0.0, 1.0 / sy, 0.0, 0.0],
        [0.0, 0.0, 0.0, 1.0 / b],
        [0.0, 0.0, 1.0, -a / b],
    ];
    if !to_clip.iter().chain(&from_clip).flatten().all(|v| v.is_finite()) {
        return None;
    }
    Some((to_clip, from_clip, far.min(FAR_LIMIT) as f32))
}

fn mul(a: &M4, b: &M4) -> M4 {
    let mut out = [[0.0; 4]; 4];
    for (i, row) in out.iter_mut().enumerate() {
        for (j, v) in row.iter_mut().enumerate() {
            *v = (0..4).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    out
}

fn single(m: &M4) -> [[f32; 4]; 4] {
    m.map(|row| row.map(|v| v as f32))
}

/// A camera as the feature wants it. Vectors are rows and a matrix stands
/// to their right, as in the title: translation in the fourth row.
#[derive(Clone, Copy)]
pub(crate) struct View {
    /// Camera space to the world, and back.
    pub(crate) to_world: M4,
    pub(crate) from_world: M4,
    /// Camera space to clip space without jitter, and back.
    pub(crate) to_clip: M4,
    pub(crate) from_clip: M4,
    pub(crate) near: f32,
    pub(crate) far: f32,
    /// Radians.
    pub(crate) fov: f32,
    pub(crate) aspect: f32,
}

impl View {
    /// From the title's camera, if it is one: finite, its axes of length
    /// one and at right angles, and its projection the one the dispatch
    /// names.
    pub(crate) fn of(camera: &Camera, planes: [f32; 2], fov_given: f32, depth_inverted: bool) -> Option<View> {
        let m = camera.matrix;
        let axis = |i: usize| [f64::from(m[i][0]), f64::from(m[i][1]), f64::from(m[i][2])];
        let (right, up, back, at) = (axis(0), axis(1), axis(2), axis(3));
        let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let all = [right, up, back, at];
        if !all.iter().flatten().all(|v| v.is_finite()) {
            return None;
        }
        let unit = |a: [f64; 3]| (dot(a, a) - 1.0).abs() < 0.02;
        let square = |a: [f64; 3], b: [f64; 3]| dot(a, b).abs() < 0.02;
        if !(unit(right) && unit(up) && unit(back) && square(right, up) && square(up, back) && square(back, right)) {
            return None;
        }
        // Whichever way round the record has them (the title swaps the
        // dispatch's two when its depth is inverted).
        let (near, far) = (f64::from(camera.near.min(camera.far)), f64::from(camera.near.max(camera.far)));
        let fov = f64::from(camera.fov_degrees).to_radians();
        let aspect = f64::from(camera.aspect);
        if !(near > 0.0 && far > near && far.is_finite() && fov > 0.01 && fov < 3.1 && aspect > 0.1 && aspect < 10.0) {
            return None;
        }
        // The dispatch's planes and field of view come from this record.
        let (least, most) = (f64::from(planes[0].min(planes[1])), f64::from(planes[0].max(planes[1])));
        let close = |a: f64, b: f64| (a - b).abs() <= 1e-3 * a.abs().max(b.abs());
        if !(close(near, least) && close(far, most) && close(fov, f64::from(fov_given))) {
            return None;
        }
        let to_world = [
            [right[0], right[1], right[2], 0.0],
            [up[0], up[1], up[2], 0.0],
            [back[0], back[1], back[2], 0.0],
            [at[0], at[1], at[2], 1.0],
        ];
        // The inverse of a rotation and a translation.
        let from_world = [
            [right[0], up[0], back[0], 0.0],
            [right[1], up[1], back[1], 0.0],
            [right[2], up[2], back[2], 0.0],
            [-dot(at, right), -dot(at, up), -dot(at, back), 1.0],
        ];
        // The camera looks down its negative third axis; depth runs from 0
        // at the near plane to 1 at the far one, or the other way round.
        let (sx, sy) = (1.0 / ((fov / 2.0).tan() * aspect), 1.0 / (fov / 2.0).tan());
        let (a, b) = if depth_inverted {
            (near / (far - near), near * far / (far - near))
        } else {
            (far / (near - far), near * far / (near - far))
        };
        let to_clip = [[sx, 0.0, 0.0, 0.0], [0.0, sy, 0.0, 0.0], [0.0, 0.0, a, -1.0], [0.0, 0.0, b, 0.0]];
        let from_clip = [[1.0 / sx, 0.0, 0.0, 0.0], [0.0, 1.0 / sy, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0 / b], [0.0, 0.0, -1.0, a / b]];
        Some(View { to_world, from_world, to_clip, from_clip, near: near as f32, far: far as f32, fov: fov as f32, aspect: aspect as f32 })
    }

    /// From the title's camera parts, with left-handed `+Z` forward view space and the
    /// projection the dispatch's planes and FOV name (ported from LMB v0.8.1 for the raw
    /// reflection trace camera).
    pub(crate) fn of_parts(camera: &Camera, planes: [f32; 2], dispatch_fov: f32, depth_inverted: bool) -> Option<View> {
        let m = camera.matrix;
        let axis = |i: usize| [f64::from(m[i][0]), f64::from(m[i][1]), f64::from(m[i][2])];
        let (right, up, back, at) = (axis(0), axis(1), axis(2), axis(3));
        let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let all = [right, up, back, at];
        if !all.iter().flatten().all(|v| v.is_finite()) {
            return None;
        }
        let unit = |a: [f64; 3]| (dot(a, a) - 1.0).abs() < 0.02;
        let square = |a: [f64; 3], b: [f64; 3]| dot(a, b).abs() < 0.02;
        if !(unit(right) && unit(up) && unit(back) && square(right, up) && square(up, back) && square(back, right)) {
            return None;
        }
        // Whichever way round the record has them (the title swaps the
        // dispatch's two when its depth is inverted).
        if camera.near.is_nan() || camera.far.is_nan() || planes.iter().any(|p| p.is_nan()) {
            return None;
        }
        let (near, far) = (f64::from(camera.near.min(camera.far)), f64::from(camera.near.max(camera.far)));
        let fov = f64::from(camera.fov_degrees).to_radians();
        let aspect = f64::from(camera.aspect);
        let (least, most) = (f64::from(planes[0].min(planes[1])), f64::from(planes[0].max(planes[1])));
        let close = |a: f64, b: f64| {
            (a >= FAR_LIMIT && b >= FAR_LIMIT) || (a - b).abs() <= 1e-3 * a.abs().max(b.abs())
        };
        if !(close(near, least) && close(far, most) && close(fov, f64::from(dispatch_fov))) {
            return None;
        }
        let (to_clip, from_clip, far_clamped) = perspective_lh(near, far, fov, aspect, depth_inverted)?;
        // Convert the title's `-Z` forward basis into DLSS-G's `+Z` forward LH view space.
        let forward = [-back[0], -back[1], -back[2]];
        let to_world = [
            [right[0], right[1], right[2], 0.0],
            [up[0], up[1], up[2], 0.0],
            [forward[0], forward[1], forward[2], 0.0],
            [at[0], at[1], at[2], 1.0],
        ];
        // The inverse of an orthonormal basis and translation.
        let from_world = [
            [right[0], up[0], forward[0], 0.0],
            [right[1], up[1], forward[1], 0.0],
            [right[2], up[2], forward[2], 0.0],
            [-dot(at, right), -dot(at, up), -dot(at, forward), 1.0],
        ];
        Some(View {
            to_world,
            from_world,
            to_clip,
            from_clip,
            near: near as f32,
            far: far_clamped,
            fov: fov as f32,
            aspect: aspect as f32,
        })
    }

    /// This camera's clip space to `other`'s.
    pub(crate) fn clip_to_clip_of(&self, other: &View) -> M4 {
        mul(&mul(&mul(&self.from_clip, &self.to_world), &other.from_world), &other.to_clip)
    }

    /// The camera in the world: its right, up and forward axes and its
    /// position.
    fn axes(&self) -> [[f32; 3]; 4] {
        let row = |i: usize, sign: f64| [0, 1, 2].map(|j| (self.to_world[i][j] * sign) as f32);
        [row(0, 1.0), row(1, 1.0), row(2, -1.0), row(3, 1.0)]
    }
}

/// A list of ours and its allocator, and our fence's value behind its
/// last run.
struct OwnList {
    allocator: ID3D12CommandAllocator,
    list: ID3D12GraphicsCommandList,
    sent: u64,
}

/// The pictures of ours a frame goes through: the title's own, kept until
/// it is shown, and the generated ones; and our copies of the planes the
/// title lays over its picture, each with the format it is read in.
struct Pictures {
    kept: ID3D12Resource,
    generated: Vec<ID3D12Resource>,
    over: Vec<(ID3D12Resource, DXGI_FORMAT)>,
    made_for: (u32, u32, i32),
    /// Width, height and format of each of the title's planes over it.
    over_for: Vec<(u64, u32, i32)>,
}

/// The picture to paint into the swap chain's current back buffer, worked
/// out before a list runs: the buffer is the one current at that point, and
/// `LARP_FG_ONE_LIST` may record it into the evaluation's list.
struct Painting {
    pictures: Arc<Pictures>,
    source: ID3D12Resource,
    back: ID3D12Resource,
    whole: bool,
    size: [u32; 2],
    format: DXGI_FORMAT,
}

/// Records `painting` into an open list, leaving the back buffer in the
/// present state. The caller keeps the panel returned until the list has
/// run.
fn paint(host: &Host, list: &ID3D12GraphicsCommandList, painting: &Painting) -> Option<Vec<ID3D12Resource>> {
    let Painting { pictures, source, back, whole, size, format } = painting;
    let mut panel = None;
    let mut state = D3D12_RESOURCE_STATE_PRESENT;
    let to = |state: &mut D3D12_RESOURCE_STATES, next: D3D12_RESOURCE_STATES| {
        if *state != next {
            // SAFETY: an open list of ours and the swap chain's current
            // buffer, in the state the list left it in.
            unsafe { list.ResourceBarrier(&[transition(back, *state, next)]) };
            *state = next;
        }
    };
    // SAFETY: an open list of ours, the swap chain's current buffer
    // and textures of ours in their states of rest.
    unsafe {
        if *whole {
            to(&mut state, D3D12_RESOURCE_STATE_COPY_DEST);
            list.CopyResource(back, source);
        }
        if !*whole || !pictures.over.is_empty() {
            to(&mut state, D3D12_RESOURCE_STATE_RENDER_TARGET);
            if !*whole {
                crate::planes::record(host, list, back, *size, *format, source, DXGI_FORMAT(pictures.made_for.2), false, None);
            }
            for (plane, viewed) in &pictures.over {
                let under = Some((source, DXGI_FORMAT(pictures.made_for.2)));
                crate::planes::record(host, list, back, *size, *format, plane, *viewed, true, under);
            }
        }
        if crate::overlay::shown() {
            to(&mut state, D3D12_RESOURCE_STATE_COPY_DEST);
            panel = crate::overlay::record(host, list, back, *format, size[0], size[1]);
        }
        to(&mut state, D3D12_RESOURCE_STATE_PRESENT);
    }
    panel
}

/// What FSR's context is made for: one is made again when any of it
/// changes.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Made {
    generator: Generator,
    /// The pictures' width, height and format.
    picture: (u32, u32, i32),
    render: [u32; 2],
    /// FSR's creation flags ([`crate::fsrfg::flags`]).
    flags: u32,
}

/// FSR's context, AMD's runtime's, and what it was made for.
struct Feature {
    of: Of,
    made_for: Made,
}

/// A generator's feature: NGX's, AMD's context, or the layer's own.
enum Of {
    Ngx(NgxFeature),
    Fsr(crate::fsrfg::Context),
    Mvfg(crate::mvfg::Context),
}

/// NGX's feature and the map it is evaluated with.
struct NgxFeature {
    handle: usize,
    params: usize,
}

impl Drop for NgxFeature {
    fn drop(&mut self) {
        let Some(ngx) = crate::dlss::ngx() else { return };
        let _held = crate::dlss::lock();
        // SAFETY: a handle and a map from the core; every list of ours that
        // evaluated the feature has run.
        unsafe {
            let result = (ngx.release)(self.handle as *mut c_void);
            if !succeeded(result) {
                tracing::warn!(result = format_args!("{result:#x}"), "DLSS frame generation: the feature could not be released");
            }
            (ngx.destroy)(self.params as *mut Params);
        }
    }
}

// SAFETY: two integers that name NGX objects, used under `crate::dlss::lock`.
unsafe impl Send for NgxFeature {}
// SAFETY: as above.
unsafe impl Sync for NgxFeature {}

/// One of our pictures to show.
#[derive(Clone, Copy, PartialEq)]
enum Shown {
    Generated(usize),
    Kept,
}

/// A late pacer cannot display pictures at deadlines already passed.
/// Keep the newest one due, but never skip the title's own picture.
fn take_due(waiting: &mut VecDeque<(Instant, Shown)>, now: Instant) -> Option<(Shown, u64)> {
    let mut skipped = 0;
    while let Some(&(at, shown)) = waiting.front() {
        if at > now { break; }
        waiting.pop_front();
        if shown == Shown::Kept || waiting.front().is_none_or(|&(next, _)| next > now) {
            return Some((shown, skipped));
        }
        skipped += 1;
    }
    None
}

#[cfg(test)]
#[test]
fn late_pacer_skips_only_superseded_generated_pictures() {
    let t = Instant::now();
    let at = |ms| t + Duration::from_millis(ms);
    let batch = || VecDeque::from([(at(8), Shown::Generated(1)), (at(16), Shown::Generated(2)), (at(24), Shown::Kept)]);
    let mut q = batch();
    assert!(take_due(&mut q, at(7)).is_none());
    for (ms, want) in [(8, Shown::Generated(1)), (16, Shown::Generated(2)), (24, Shown::Kept)] {
        assert!(take_due(&mut q, at(ms)) == Some((want, 0)));
    }
    let mut q = batch();
    assert!(take_due(&mut q, at(17)) == Some((Shown::Generated(2), 1)));
    assert!(take_due(&mut q, at(24)) == Some((Shown::Kept, 0)));
    let mut q = batch();
    assert!(take_due(&mut q, at(40)) == Some((Shown::Kept, 2)));
    assert!(q.is_empty());
}

#[cfg(test)]
#[test]
fn fg_warp_whole_matches_the_hosts_gate() {
    let size = [2560, 1440];
    assert!(fg_warp_whole(size, size, &[], false));
    assert!(fg_warp_whole(size, size, &[size], false));
    assert!(!fg_warp_whole(size, [1920, 1080], &[], false));
    // A centred plane is one whose aspect differs from the picture's (place()):
    // a 4:3 plane over the 16:9 picture. (A smaller 16:9 plane covers, not centred.)
    assert!(fg_warp_whole(size, size, &[[1280, 720]], false));
    assert!(!fg_warp_whole(size, size, &[[1920, 1440]], false));
    assert!(!fg_warp_whole(size, size, &[size, [1920, 1440]], false));
    assert!(!fg_warp_whole(size, size, &[], true));
    assert!(!fg_warp_whole(size, size, &[size], true));
}

#[cfg(test)]
#[test]
fn warped_picture_is_used_only_for_the_path_that_recorded_it() {
    use crate::framewarp::WarpPath::{FrameGeneration, RotationField, WarpedInputs};
    for recorded in [true, false] {
        assert!(!use_warped_picture(None, true, recorded));
        assert!(!use_warped_picture(Some(RotationField), false, recorded));
        assert!(!use_warped_picture(Some(FrameGeneration), false, recorded));
        assert!(use_warped_picture(Some(FrameGeneration), true, recorded));
        assert_eq!(use_warped_picture(Some(RotationField), true, recorded), recorded);
        // Warped inputs (VODKA PR #2746) consume the warp like FrameGeneration:
        // the recorded warp IS the shown picture plus the tagged inputs.
        assert!(!use_warped_picture(Some(WarpedInputs), false, recorded));
        assert!(use_warped_picture(Some(WarpedInputs), true, recorded));
    }
}

#[cfg(test)]
#[test]
fn dlss_is_given_up_only_where_ngx_refuses_the_feature_at_any_size() {
    // FeatureNotSupported, FeatureNotFound.
    assert!(refused_at_any_size(0xBAD0_0001));
    assert!(refused_at_any_size(0xBAD0_0004));
    // A success, and refusals of a picture's size, format or memory.
    for result in [0x1, 0xBAD0_0000, 0xBAD0_0005, 0xBAD0_000D, 0xBAD0_000E] {
        assert!(!refused_at_any_size(result), "{result:#x}");
    }
}

#[cfg(test)]
#[test]
fn pacer_priority_is_raised_only_when_asked() {
    for off in [None, Some(""), Some("0"), Some("off"), Some("2"), Some("above")] {
        assert!(!parse_pacer_raised(off), "{off:?}");
    }
    for on in ["1", " on ", "HIGHEST"] {
        assert!(parse_pacer_raised(Some(on)), "{on:?}");
    }
}

/// Everything the presenting side has, under one lock: the thread that
/// presents the title's frames and [`pacer`] take turns.
struct Presenting {
    swap_chain: IDXGISwapChain3,
    /// The size and format of the swap chain's buffers.
    window: ([u32; 2], DXGI_FORMAT),
    fence: ID3D12Fence,
    /// The value last signalled behind a list of ours.
    sent: u64,
    lists: Vec<OwnList>,
    pictures: Option<Arc<Pictures>>,
    feature: Option<Arc<Feature>>,
    /// What a feature that could not be made was asked for: not asked again.
    refused: Option<Made>,
    /// The rotation distortion field kept for DLSS-G (`WarpPath::RotationField`).
    warp_field: Option<crate::framewarp::field::Field>,
    /// The field was refused: no warp on the FG list until a resize.
    field_refused: bool,
    /// DLSS-G depth/vectors re-projected to the warped camera (VODKA PR #2746).
    warp_inputs: crate::framewarp::reproject::Reproject,
    /// Those inputs were refused: the field choice decides until a resize.
    inputs_refused: bool,
    /// Things lists of ours name, each until our fence passes its value.
    retiring: Vec<(u64, Box<dyn std::any::Any + Send>)>,
    /// The pictures still to show of the title's last frame, with their times.
    waiting: VecDeque<(Instant, Shown)>,
    /// The title's last present, and the time between its presents.
    last: Option<Instant>,
    interval: Duration,
    /// The last frame's camera, if the frame before this one was generated to.
    earlier: Option<View>,
    /// The next evaluation starts anew: the frame before it was not given
    /// to the feature.
    anew: bool,
    /// The time between the title's last two presents.
    step: Duration,
    failures: u32,
    /// LARP_FG_ASYNC: the evaluation runs on a true COMPUTE queue.
    async_eval: bool,
    /// That queue's list and allocator (COMPUTE type).
    fg: Option<OwnList>,
    /// The graphics fence value captured at the last present entry.
    graphics_wait: u64,
    /// The first generated picture of the title's last frame, until the card
    /// has made it: our fence's value behind it, and the title's present.
    /// The pictures that wait are shown at their steps from when it is made
    /// ([`pacer`]), not from the present: it is shown the moment it is made,
    /// a generation's time after the present, and the title's own picture,
    /// ready long before its time, would otherwise follow it by that much
    /// less than a step (short and long steps in turn).
    anchor: Option<(u64, Instant)>,
    /// At most one flip can belong to the current back buffer.
    boundary: crate::ngx_present::Boundary,
    gaps: gaps::History,
}

// SAFETY: host objects that are free-threaded (a swap chain, a fence, lists
// used by whoever holds the lock) and plain values.
unsafe impl Send for Presenting {}

static PRESENTING: Mutex<Option<Presenting>> = Mutex::new(None);

/// Told when [`Presenting::waiting`] gains a picture.
static WAITING: Condvar = Condvar::new();
/// Only the producer waits here. WAITING's notify_one must always wake the pacer.
static GROUP_SHOWN: Condvar = Condvar::new();

/// Pick the queue when DXGI first needs it. By then the layer has read
/// both launch overrides and saved settings and probed the actual device.
pub(crate) fn direct_at_start() -> bool {
    !one_list() && pace_from_made() && asked() > 0 && chosen() == Generator::Dlss && can(Generator::Dlss)
}

fn direct_spacing(host: &Host) -> bool {
    host.separate_display() && running() == Some(Generator::Dlss)
}

impl Presenting {
    fn new(host: &Host, swap_chain: &IDXGISwapChain3, window: ([u32; 2], DXGI_FORMAT)) -> Option<Presenting> {
        // SAFETY: plain object creation.
        let fence = unsafe { host.device.CreateFence::<ID3D12Fence>(0, D3D12_FENCE_FLAG_NONE) }.ok()?;
        Some(Presenting {
            swap_chain: swap_chain.clone(),
            window,
            fence,
            sent: 0,
            lists: Vec::new(),
            pictures: None,
            feature: None,
            refused: None,
            warp_field: None,
            field_refused: false,
            warp_inputs: Default::default(),
            inputs_refused: false,
            retiring: Vec::new(),
            waiting: VecDeque::new(),
            last: None,
            interval: Duration::from_micros(33_333),
            earlier: None,
            anew: true,
            step: Duration::from_micros(33_333),
            failures: 0,
            async_eval: std::env::var("LARP_FG_ASYNC").is_ok_and(|v| v.trim() == "1"),
            fg: None,
            graphics_wait: 0,
            anchor: None,
            boundary: crate::ngx_present::Boundary::Idle,
            gaps: gaps::History::new(),
        })
    }

    /// Records with `record` into a list of ours whose last run has
    /// finished (a new one if none has), runs it on the graphics queue and
    /// signals our fence behind it. False if there was no list or it did
    /// not run.
    fn run(
        &mut self,
        host: &Host,
        on_fg: bool,
        reflex: Option<&mut crate::reflex::Presentation>,
        record: impl FnOnce(&ID3D12GraphicsCommandList),
    ) -> bool {
        // SAFETY: our fence.
        let finished = unsafe { self.fence.GetCompletedValue() };
        self.retiring.retain(|(value, _)| *value > finished);

        if on_fg && self.async_eval {
            // LARP_FG_ASYNC: the evaluation on a COMPUTE-type list and the
            // true compute queue, so it overlaps the next frame's raster
            // instead of time-slicing with it on the second DIRECT queue.
            if self.fg.as_ref().is_none_or(|fg| fg.sent > finished) {
                // SAFETY: plain object creation.
                let made = unsafe {
                    (|| -> windows::core::Result<OwnList> {
                        let allocator: ID3D12CommandAllocator = host.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_COMPUTE)?;
                        let list: ID3D12GraphicsCommandList =
                            host.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_COMPUTE, &allocator, None)?;
                        list.Close()?;
                        Ok(OwnList { allocator, list, sent: 0 })
                    })()
                };
                match made {
                    Ok(list) => self.fg = Some(list),
                    Err(e) => {
                        tracing::warn!(error = %e, "frame generation: no compute list");
                        return false;
                    }
                }
            }
            let own = self.fg.as_mut().expect("the list just made");
            // SAFETY: the list's last run has finished; `record` records
            // into an open list; the list is closed before it runs.
            let ran = unsafe {
                (|| -> windows::core::Result<()> {
                    own.allocator.Reset()?;
                    own.list.Reset(&own.allocator, None)?;
                    record(&own.list);
                    own.list.Close()?;
                    host.run_fg(&own.list, &self.fence, self.sent + 1, self.graphics_wait)
                })()
            };
            return match ran {
                Ok(()) => {
                    self.sent += 1;
                    own.sent = self.sent;
                    true
                }
                Err(e) => {
                    tracing::warn!(error = %e, "frame generation: the evaluation list did not run");
                    false
                }
            };
        }
        let index = match self.lists.iter().position(|l| l.sent <= finished) {
            Some(i) => i,
            None => {
                // SAFETY: plain object creation.
                let made = unsafe {
                    (|| -> windows::core::Result<OwnList> {
                        let allocator: ID3D12CommandAllocator = host.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)?;
                        let list: ID3D12GraphicsCommandList =
                            host.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None)?;
                        list.Close()?;
                        Ok(OwnList { allocator, list, sent: 0 })
                    })()
                };
                match made {
                    Ok(list) => {
                        self.lists.push(list);
                        self.lists.len() - 1
                    }
                    Err(e) => {
                        tracing::warn!(error = %e, "frame generation: no host list");
                        return false;
                    }
                }
            }
        };
        let own = &mut self.lists[index];
        // SAFETY: the list's last run has finished; `record` records into
        // an open list; the list is closed before it runs.
        let ran = unsafe {
            (|| -> windows::core::Result<()> {
                own.allocator.Reset()?;
                own.list.Reset(&own.allocator, None)?;
                crate::cardzones::layer(&own.list, false, "layer: frame generation");
                record(&own.list);
                crate::cardzones::layer_close(&own.list);
                own.list.Close()?;
                host.run_own(&own.list, &self.fence, self.sent + 1, !on_fg, reflex)
            })()
        };
        match ran {
            Ok(()) => {
                self.sent += 1;
                own.sent = self.sent;
                true
            }
            Err(e) => {
                tracing::warn!(error = %e, "frame generation: a list of ours did not run");
                false
            }
        }
    }

    /// Keeps `thing` until the list of ours run last has finished.
    fn retire(&mut self, thing: Box<dyn std::any::Any + Send>) {
        self.retiring.push((self.sent, thing));
    }

    /// Lets go what the card has finished, without running a list: how far
    /// our fence has got. While generation is off no list of ours runs to
    /// do this (the retain at the top of `run`), so a stopped side would
    /// otherwise hold its retired copies for the rest of the run.
    fn reap(&mut self) -> u64 {
        // SAFETY: our fence.
        let finished = unsafe { self.fence.GetCompletedValue() };
        self.retiring.retain(|(value, _)| *value > finished);
        finished
    }

    /// What showing one of our pictures names: the back buffer current now,
    /// the picture to copy, and whether it can be copied whole.
    fn painting(&self, shown: Shown) -> Option<Painting> {
        let pictures = self.pictures.clone()?;
        let source = match shown {
            Shown::Kept => pictures.kept.clone(),
            Shown::Generated(i) => pictures.generated[i].clone(),
        };
        // SAFETY: our swap chain.
        let back = unsafe {
            let index = self.swap_chain.GetCurrentBackBufferIndex();
            self.swap_chain.GetBuffer::<ID3D12Resource>(index)
        };
        let Ok(back) = back else { return None };
        let (size, format) = self.window;
        // Copied where it has the window's size, drawn stretched where not.
        // Drawn too under a centred plane, whose draw reads it
        // (`crate::planes::menu_sides`).
        let centred = pictures.over.iter().any(|(plane, _)| {
            // SAFETY: a live resource.
            let of = unsafe { plane.GetDesc() };
            crate::planes::centred([of.Width as u32, of.Height], size)
        });
        let whole = [pictures.made_for.0, pictures.made_for.1] == size && !centred;
        Some(Painting { pictures, source, back, whole, size, format })
    }

    /// Shows one of our pictures: put into the swap chain's buffer on a
    /// list of ours, with the planes over it, then presented.
    fn show(&mut self, host: &Host, shown: Shown, mut reflex: Option<&mut crate::reflex::Presentation>) {
        let Some(painting) = self.painting(shown) else {
            self.break_cadence();
            return;
        };
        // The layer's panel over the picture, if one shows: its buffer.
        let mut panel = None;
        let display = reflex.as_deref_mut();
        let ran = self.run(host, false, display, |list| {
            panel = paint(host, list, &painting);
        });
        if let Some(panel) = panel {
            // Until that list has run (or at once, if it did not).
            self.retire(Box::new(panel));
        }
        if ran {
            if direct_spacing(host) && crate::ngx_present::space_boundary() {
                if matches!(shown, Shown::Generated(0))
                    && self.boundary.defer(Instant::now(), self.interval, generated_each())
                {
                    // The copy is already queued. The pacer will flip the
                    // current back buffer before painting another picture.
                    return;
                }
                if matches!(shown, Shown::Kept) {
                    self.boundary = crate::ngx_present::Boundary::Kept(Instant::now());
                }
            }
            self.present(host, reflex);
        } else {
            self.break_cadence();
        }
    }

    fn break_cadence(&mut self) {
        self.gaps.reset();
        if self.boundary.cancel_pending() {
            DROPPED.fetch_add(1, Relaxed);
        }
        self.boundary = crate::ngx_present::Boundary::Idle;
    }

    fn present(&mut self, host: &Host, reflex: Option<&mut crate::reflex::Presentation>) {
        let _zone = larp_tracy::zone!("frame generation: swap chain Present");
        let mut at = None;
        let (sync_interval, flags) = crate::host::present_params();
        let hr = crate::reflex::present(reflex, || {
            if gaps::enabled() { at = Some(Instant::now()); }
            let _guard = host.present_lock.lock().unwrap_or_else(|e| e.into_inner());
            // SAFETY: our swap chain, whose current buffer a list on the queue writes.
            unsafe { self.swap_chain.Present(sync_interval, flags) }
        });
        if hr.0 != 0 {
            self.break_cadence();
        } else if let Some(t) = at {
            self.gaps.accepted(t, running(), generated_each() + 1);
        }
        crate::host::presented(hr);
        PRESENTED.fetch_add(1, Relaxed);
    }

    /// The title's next frame is here: of what still waits, the generated
    /// pictures are let go and the title's own picture is shown now.
    /// While the midframe wait bound is on and an anchor wait is pending,
    /// the anchor and the generated pictures are retained instead (the
    /// title's own picture is still shown now): the pacer shifts them
    /// when the wait resolves and `take_due` counts the superseded ones.
    /// Bound off: exactly the old clearing and letting go.
    fn catch_up(&mut self, host: &Host) {
        if self.boundary.cancel_pending() {
            DROPPED.fetch_add(1, Relaxed);
        }
        // A timeout must not allow a generated picture index to
        // outlive the current set. The next evaluation reuses that set.
        let bound_on = midframe_wait_bound() && !host.separate_display();
        self.anchor = anchor_after_catch_up(bound_on, self.anchor);
        let split = catch_up_split(
            std::mem::take(&mut self.waiting),
            catch_up_keeps_generated(bound_on, self.anchor.is_some()),
        );
        if split.dropped != 0 {
            DROPPED.fetch_add(split.dropped, Relaxed);
        }
        for _ in 0..split.kept {
            LATE.fetch_add(1, Relaxed);
            self.show(host, Shown::Kept, None);
        }
        self.waiting.extend(split.retained);
    }

    /// Waits until every list of ours has run (bounded: a removed device
    /// never signals).
    fn wait(&self) {
        let until = Instant::now() + Duration::from_secs(2);
        // SAFETY: our fence.
        while unsafe { self.fence.GetCompletedValue() } < self.sent && Instant::now() < until {
            std::thread::sleep(Duration::from_micros(200));
        }
    }

    /// Our pictures for a frame of this size and format, with `count`
    /// generated ones, and our copies for the planes `over` it.
    fn pictures_for(&mut self, size: [u32; 2], format: DXGI_FORMAT, count: usize, over: &[Over]) -> Option<Arc<Pictures>> {
        let key = (size[0], size[1], format.0);
        let (over_descs, over_for): (Vec<_>, Vec<_>) = over.iter().map(|plane| describe(&plane.0.texture)).unzip();
        if let Some(p) =
            self.pictures.as_ref().filter(|p| p.made_for == key && p.generated.len() == count && p.over_for == over_for)
        {
            return Some(p.clone());
        }
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: u64::from(size[0]),
            Height: size[1],
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            ..Default::default()
        };
        let kept = texture(&desc, PICTURE_REST)?;
        let generated = (0..count).map(|_| texture(&desc, PICTURE_REST)).collect::<Option<Vec<_>>>()?;
        // As the title's, less what only its own use needs: a copy is
        // written by copies and read by the draw.
        let over = over_descs
            .into_iter()
            .zip(over)
            .map(|(mut desc, plane)| {
                desc.Alignment = 0;
                desc.Flags = D3D12_RESOURCE_FLAG_NONE;
                Some((texture(&desc, OVER_REST)?, plane.1))
            })
            .collect::<Option<Vec<_>>>()?;
        let made = Arc::new(Pictures { kept, generated, over, made_for: key, over_for });
        if let Some(old) = self.pictures.replace(made.clone()) {
            self.retire(Box::new(old));
        }
        Some(made)
    }
}

/// Makes the feature `made` names (NGX's on `list`).
fn make_feature(list: &ID3D12GraphicsCommandList, made: Made) -> Option<Feature> {
    let _zone = larp_tracy::zone!("frame generation: make the feature");
    let (picture, render) = (made.picture, made.render);
    // (What the context takes of the card is in no pool of the account:
    // the system's figures around its making say it.)
    let memory = |when| {
        if let Some(host) = crate::host::host() {
            host.log_video_memory(when);
        }
    };
    memory("right before the frame generation feature is made");
    let of = match made.generator {
        Generator::Dlss => make_ngx(list, picture, render).map(Of::Ngx),
        // Streamline makes its own: never asked here.
        Generator::Streamline => None,
        Generator::Mvfg => match crate::mvfg::Context::make([picture.0, picture.1], DXGI_FORMAT(picture.2), render) {
            Ok(context) => Some(Of::Mvfg(context)),
            Err(why) => {
                tracing::error!(
                    picture = format_args!("{}x{} format {}", picture.0, picture.1, picture.2),
                    render = format_args!("{}x{}", render[0], render[1]),
                    "MVFG frame generation: {why}; the title's frames are presented as they are"
                );
                None
            }
        },
        Generator::Fsr => match crate::fsrfg::Context::make([picture.0, picture.1], DXGI_FORMAT(picture.2), render, made.flags) {
            Ok(context) => Some(Of::Fsr(context)),
            Err(why) => {
                tracing::error!(
                    picture = format_args!("{}x{} format {}", picture.0, picture.1, picture.2),
                    render = format_args!("{}x{}", render[0], render[1]),
                    flags = format_args!("{:#x}", made.flags),
                    "FSR frame generation: {why}; the title's frames are presented as they are"
                );
                None
            }
        },
    };
    memory("right after the frame generation feature is made");
    let of = of?;
    FEATURES.fetch_add(1, Relaxed);
    match &of {
        Of::Ngx(_) => tracing::info!(
            picture = format_args!("{}x{} format {}", picture.0, picture.1, picture.2),
            render = format_args!("{}x{}", render[0], render[1]),
            generated_each = generated_each(),
            "DLSS frame generation: feature made"
        ),
        Of::Fsr(context) => {
            *held(&FSR_RUNS) = Some(context.provider.clone());
            tracing::info!(
                picture = format_args!("{}x{} format {}", picture.0, picture.1, picture.2),
                render = format_args!("{}x{}", render[0], render[1]),
                flags = format_args!("{:#x}", made.flags),
                version = %context.provider,
                card_memory_mb = context.memory / (1 << 20),
                "FSR frame generation: context made"
            );
        }
        // With the retire fix on, MVFG can allocate depth on its first generation; its
        // memory is reported after recording (in present). Off keeps the old line here.
        Of::Mvfg(context) if !crate::perf_flags::mvfg_retire() => tracing::info!(
            picture = format_args!("{}x{} format {}", picture.0, picture.1, picture.2),
            render = format_args!("{}x{}", render[0], render[1]),
            card_memory_mb = context.memory() / (1 << 20),
            "MVFG frame generation: context made"
        ),
        Of::Mvfg(_) => {}
    }
    Some(Feature { of, made_for: made })
}

/// Makes NGX's feature on `list` for pictures of `picture` and inputs of
/// `render`.
fn make_ngx(list: &ID3D12GraphicsCommandList, picture: (u32, u32, i32), render: [u32; 2]) -> Option<NgxFeature> {
    let ngx = crate::dlss::ngx()?;
    let _held = crate::dlss::lock();
    let mut params = std::ptr::null_mut();
    // SAFETY: the export; it writes the map's pointer.
    let result = unsafe { (ngx.allocate)(&mut params) };
    if !succeeded(result) || params.is_null() {
        tracing::error!(result = format_args!("{result:#x}"), "DLSS frame generation: no parameter map");
        return None;
    }
    let map = Map { params, layout: ngx.layout };
    map.set_u32(c"CreationNodeMask", 1);
    map.set_u32(c"VisibilityNodeMask", 1);
    map.set_u32(c"Width", picture.0);
    map.set_u32(c"Height", picture.1);
    map.set_u32(c"DLSSG.BackbufferFormat", picture.2 as u32);
    map.set_u32(c"DLSSG.InternalWidth", render[0]);
    map.set_u32(c"DLSSG.InternalHeight", render[1]);
    map.set_u32(c"DLSSG.DynamicResolution", 0);
    crate::mfg::try_unlock_loaded_providers();
    let mut handle = std::ptr::null_mut();
    // SAFETY: an open list of ours, a map of the core's and its out pointer.
    let result = unsafe { (ngx.create)(list.as_raw(), NGX_FEATURE_FRAME_GENERATION, params, &mut handle) };
    crate::mfg::try_unlock_loaded_providers();
    if !succeeded(result) || handle.is_null() {
        // SAFETY: a map from `allocate`.
        unsafe { (ngx.destroy)(params) };
        tracing::error!(
            result = format_args!("{result:#x}"),
            picture = format_args!("{}x{} format {}", picture.0, picture.1, picture.2),
            render = format_args!("{}x{}", render[0], render[1]),
            "DLSS frame generation: the feature could not be made; the title's frames are presented as they are"
        );
        if refused_at_any_size(result) {
            give_up(
                Generator::Dlss,
                format_args!("NGX would not make the feature ({result:#x})"),
            );
        }
        return None;
    }
    Some(NgxFeature { handle: handle as usize, params: params as usize })
}

/// Whether NGX's `result` for making the frame generation feature says this
/// system cannot run it at any size or format (`FeatureNotSupported`,
/// `FeatureNotFound`): then it is given up for the run, where other refusals
/// are kept for the pictures they were for, as other ones may be made.
fn refused_at_any_size(result: u32) -> bool {
    matches!(result, 0xBAD0_0001 | 0xBAD0_0004)
}

/// What one of NGX's evaluations is told, besides its index.
struct Evaluation<'a> {
    feature: &'a NgxFeature,
    pictures: &'a Pictures,
    inputs: &'a Inputs,
    view: &'a View,
    clip_to_earlier: [[f32; 4]; 4],
    earlier_to_clip: [[f32; 4]; 4],
    reset: bool,
    count: u32,
}

/// Evaluates NGX's generated frame `index` (from 1) on `list`; the result
/// code.
fn evaluate(list: &ID3D12GraphicsCommandList, e: &Evaluation, index: u32) -> u32 {
    let Some(ngx) = crate::dlss::ngx() else { return 0xBAD0_0000 };
    let map = Map { params: e.feature.params as *mut Params, layout: ngx.layout };
    let (inputs, view) = (e.inputs, e.view);
    let to_clip = single(&view.to_clip);
    let from_clip = single(&view.from_clip);
    let identity = single(&[[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]]);
    let [right, up, forward, at] = view.axes();
    let (width, height) = (inputs.render[0].max(1) as f32, inputs.render[1].max(1) as f32);
    let scale = |v: f32| if v == 0.0 { 1.0 } else { v };
    let _held = crate::dlss::lock();
    map.set_resource(c"DLSSG.Backbuffer", e.pictures.kept.as_raw());
    map.set_resource(c"DLSSG.MVecs", inputs.copies.vectors.as_raw());
    map.set_resource(c"DLSSG.Depth", inputs.copies.depth.as_raw());
    map.set_resource(c"DLSSG.HUDLess", std::ptr::null_mut());
    map.set_resource(c"DLSSG.UI", std::ptr::null_mut());
    map.set_resource(c"DLSSG.UIAlpha", std::ptr::null_mut());
    map.set_resource(c"DLSSG.BidirectionalDistortionField", std::ptr::null_mut());
    map.set_resource(c"DLSSG.OutputInterpolated", e.pictures.generated[index as usize - 1].as_raw());
    map.set_resource(c"DLSSG.OutputReal", std::ptr::null_mut());
    map.set_resource(c"DLSSG.OutputDisableInterpolation", std::ptr::null_mut());
    map.set_u32(c"DLSSG.MultiFrameCount", e.count);
    map.set_u32(c"DLSSG.MultiFrameIndex", index);
    map.set_pointer(c"DLSSG.CameraViewToClip", to_clip.as_ptr().cast::<c_void>() as *mut c_void);
    map.set_pointer(c"DLSSG.ClipToCameraView", from_clip.as_ptr().cast::<c_void>() as *mut c_void);
    map.set_pointer(c"DLSSG.ClipToLensClip", identity.as_ptr().cast::<c_void>() as *mut c_void);
    map.set_pointer(c"DLSSG.ClipToPrevClip", e.clip_to_earlier.as_ptr().cast::<c_void>() as *mut c_void);
    map.set_pointer(c"DLSSG.PrevClipToClip", e.earlier_to_clip.as_ptr().cast::<c_void>() as *mut c_void);
    // The upscaler's jitter is in render pixels; in clip space as the title
    // gives it to its shaders: twice it, with y down, over the size.
    map.set_f32(c"DLSSG.JitterOffsetX", 2.0 * inputs.jitter[0] / width);
    map.set_f32(c"DLSSG.JitterOffsetY", -2.0 * inputs.jitter[1] / height);
    map.set_f32(c"DLSSG.MvecScaleX", scale(inputs.vectors_scale[0]));
    map.set_f32(c"DLSSG.MvecScaleY", scale(inputs.vectors_scale[1]));
    map.set_f32(c"DLSSG.CameraPinholeOffsetX", 0.0);
    map.set_f32(c"DLSSG.CameraPinholeOffsetY", 0.0);
    for (names, v) in [
        ([c"DLSSG.CameraPosX", c"DLSSG.CameraPosY", c"DLSSG.CameraPosZ"], at),
        ([c"DLSSG.CameraUpX", c"DLSSG.CameraUpY", c"DLSSG.CameraUpZ"], up),
        ([c"DLSSG.CameraRightX", c"DLSSG.CameraRightY", c"DLSSG.CameraRightZ"], right),
        ([c"DLSSG.CameraFwdX", c"DLSSG.CameraFwdY", c"DLSSG.CameraFwdZ"], forward),
    ] {
        for (name, value) in names.into_iter().zip(v) {
            map.set_f32(name, value);
        }
    }
    map.set_f32(c"DLSSG.CameraNear", view.near);
    map.set_f32(c"DLSSG.CameraFar", view.far);
    map.set_f32(c"DLSSG.CameraFOV", view.fov);
    map.set_f32(c"DLSSG.CameraAspectRatio", view.aspect);
    map.set_u32(
        c"DLSSG.ColorBuffersHDR",
        u32::from(color_buffers_hdr(e.pictures.made_for.2, crate::hdr::hdr_active(), fg_hdr10())),
    );
    map.set_u32(c"DLSSG.DepthInverted", u32::from(inputs.depth_inverted));
    map.set_u32(c"DLSSG.CameraMotionIncluded", 1);
    map.set_u32(c"DLSSG.Reset", u32::from(e.reset && index == 1));
    map.set_u32(c"DLSSG.NotRenderingGameFrames", 0);
    map.set_u32(c"DLSSG.OrthoProjection", 0);
    map.set_u32(c"DLSSG.MvecDilated", 0);
    map.set_u32(c"DLSSG.MvecJittered", u32::from(inputs.vectors_jittered));
    map.set_u32(c"DLSSG.MenuDetectionEnabled", 0);
    // The title's textures may be larger than the part a frame uses.
    for (base, size, used) in [
        ([c"DLSSG.MVecsSubrectBaseX", c"DLSSG.MVecsSubrectBaseY"], [c"DLSSG.MVecsSubrectWidth", c"DLSSG.MVecsSubrectHeight"], inputs.vectors_size),
        ([c"DLSSG.DepthSubrectBaseX", c"DLSSG.DepthSubrectBaseY"], [c"DLSSG.DepthSubrectWidth", c"DLSSG.DepthSubrectHeight"], inputs.render),
    ] {
        map.set_u32(base[0], 0);
        map.set_u32(base[1], 0);
        map.set_u32(size[0], used[0]);
        map.set_u32(size[1], used[1]);
    }
    // SAFETY: an open list of ours, a live feature and its map; the
    // matrices the map points to live until the call returns.
    unsafe { (ngx.evaluate)(list.as_raw(), e.feature.handle as *const c_void, map.params, std::ptr::null()) }
}

/// A plane the title lays over its picture (a title texture's host copy)
/// and the format it is read in.
pub(crate) type Over<'a> = (&'a crate::resource::HostTexture, DXGI_FORMAT);

/// `generator` goes off at the title's next present ([`switch`]) and stays
/// off: what failed would fail again.
fn give_up(generator: Generator, why: std::fmt::Arguments) {
    if GAVE_UP[generator.index()].set(why.to_string()).is_ok() {
        let after = if ASKED_GENERATOR.load(Relaxed) == 0 {
            "the other generator takes over where it can"
        } else {
            "the title's frames are presented as they are"
        };
        tracing::error!("{} frame generation is off for the rest of the run: {why}; {after}", generator.name());
    }
}

/// Inputs gathered so far are let go: no present takes them.
fn forget_inputs() {
    held(&PENDING).clear();
    PENDING_ANY.store(false, Relaxed);
    *held(&SUBMITTED) = None;
    clear_framewarp_inputs();
    *held(&COPIES) = None;
}

fn clear_recordings() {
    {
        let mut pending = held(&PENDING);
        // A recorder that sees the new epoch must also see the stop.
        INPUT_EPOCH.fetch_add(1, std::sync::atomic::Ordering::Release);
        pending.clear();
    }
    PENDING_ANY.store(false, Relaxed);
    *held(&SUBMITTED) = None;
    clear_framewarp_inputs();
}

// A generator can stop before its last fence or a recording holding
// input copies finishes. Only the presenting thread updates this flag,
// and `SHARED_WHILE_OFF` remembers a shared capture between presents.
static CLEANUP_PENDING: AtomicBool = AtomicBool::new(false);
static SHARED_WHILE_OFF: AtomicBool = AtomicBool::new(false);

fn stop_inputs(shared: bool) {
    if !fg_off_cleanup() {
        forget_inputs();
        return;
    }
    // Reset before advancing the epoch so a new capture can rearm cleanup.
    SHARED_WHILE_OFF.store(shared, Relaxed);
    if !shared {
        clear_recordings();
        trim_copies(&COPIES);
    }
    CLEANUP_PENDING.store(true, Relaxed);
}

/// Reap the tag lists first. They can hold the last reference to a pair
/// outside the pool. Keep Streamline's own resources warm while it is off.
fn cleanup_stopped<T>(
    pending: &AtomicBool,
    copies: &Mutex<Option<Arc<T>>>,
    reap: impl FnOnce() -> bool,
    shared: bool,
) {
    if !pending.load(Relaxed) {
        return;
    }
    let waiting = reap();
    let busy = !shared && trim_copies(copies);
    pending.store(waiting || busy, Relaxed);
}

/// Whether the pool copy may still need trimming on a later present: this
/// tree keeps one copy slot, let go only when the pool is its last owner.
fn trim_copies<T>(copies: &Mutex<Option<Arc<T>>>) -> bool {
    // A recording may still be allocating its pair in the driver.
    // Retry next present instead of waiting for it on the display path.
    let taken = {
        let mut slot = match copies.try_lock() {
            Ok(slot) => slot,
            Err(std::sync::TryLockError::WouldBlock) => return true,
            Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
        };
        if slot.as_ref().is_some_and(|pair| Arc::strong_count(pair) == 1) {
            slot.take()
        } else {
            None
        }
    };
    drop(taken);
    held(copies).is_some()
}

/// Releases stopped state only after its last submitted list finishes.
fn drop_finished(presenting: &mut Option<Presenting>) {
    if presenting.as_mut().is_some_and(|p| p.reap() >= p.sent) {
        *presenting = None;
    }
}

/// Takes up `wanted`, the generator and count asked for, at this present
/// of the title's where they are not the ones in use (the module's comment
/// says what each change does); the count in use after.
fn switch(
    presenting: &mut Option<Presenting>,
    host: &Host,
    swap_chain: &IDXGISwapChain3,
    window: ([u32; 2], DXGI_FORMAT),
    (generator, wanted): (Generator, u32),
) -> u32 {
    let current = generated_each();
    if wanted == current && (wanted == 0 || running() == Some(generator)) {
        return current;
    }
    if wanted == 0 {
        if let Some(mut p) = presenting.take() {
            // The last frame's own picture before the caller presents this
            // one; then nothing of ours runs when all of it is released.
            p.catch_up(host);
            // Generated pictures a bounded anchor wait retained are let
            // go with the presenting side here, counted as dropped.
            if !p.waiting.is_empty() {
                DROPPED.fetch_add(p.waiting.len() as u64, Relaxed);
            }
            p.wait();
        }
        GENERATED_EACH.store(0, Relaxed);
        RUNNING.store(0, Relaxed);
        if fg_off_cleanup() {
            stop_inputs(shared_inputs());
        } else {
            forget_inputs();
        }
        tracing::info!("frame generation: off; the title's frames are presented as they are");
        return 0;
    }
    match presenting {
        Some(p) => {
            p.anew = true;
            p.earlier = None;
            p.failures = 0;
        }
        None => {
            // Of frames before it was on, and maybe of one long before.
            forget_inputs();
            let Some(made) = Presenting::new(host, swap_chain, window) else {
                give_up(generator, format_args!("no fence"));
                return 0;
            };
            *presenting = Some(made);
            static PACER: Once = Once::new();
            PACER.call_once(|| {
                let _ = std::thread::Builder::new().name("larp-frame-pacer".into()).spawn(pacer);
            });
        }
    }
    GENERATED_EACH.store(wanted, Relaxed);
    RUNNING.store(generator.index() as u32 + 1, Relaxed);
    tracing::info!(
        generated_each = wanted,
        "{} frame generation: on, {wanted} generated to each frame of the title ({}x)",
        generator.name(),
        wanted + 1
    );
    wanted
}

/// The title presents `shown` (a title texture's host copy of `size`)
/// with the planes `over` it, in a window of `window`; `format` is the
/// swap chain's, which fits `shown`. True: its picture is shown by us,
/// after the frames generated before it. False: the caller presents it as
/// it always did (`plain`: it has to, the frame is read back at once), and
/// nothing of ours waits to be shown.
pub(crate) fn present(
    host: &Host,
    swap_chain: &IDXGISwapChain3,
    shown: &crate::resource::HostTexture,
    over: &[Over],
    size: [u32; 2],
    window: [u32; 2],
    format: DXGI_FORMAT,
    plain: bool,
    reflex: &mut crate::reflex::Presentation,
) -> bool {
    let target = wanted();
    if fg_off_cleanup() && target.1 == 0 && generated_each() == 0 {
        // Generation off: keep reaping the stopped sides and trimming the
        // input copies from here, on presents that would otherwise return
        // before ever looking at the fence again (VODKA PR #2918).
        drop_finished(&mut held(&PRESENTING));
        // Shared inputs can outlive the last tag list.
        let shared = note_shared(&SHARED_WHILE_OFF, shared_inputs());
        if !shared && SHARED_WHILE_OFF.load(Relaxed) {
            SHARED_WHILE_OFF.store(false, Relaxed);
            clear_recordings();
            CLEANUP_PENDING.store(true, Relaxed);
        }
        cleanup_stopped(
            &CLEANUP_PENDING,
            &COPIES,
            || {
                held(&SL_SIDE).as_mut().is_some_and(|side| {
                    if !side.retiring.is_empty() {
                        side.reap();
                    }
                    !side.retiring.is_empty()
                })
            },
            shared,
        );
        return false;
    }
    let graphics_wait = host.signalled_value(crate::queues::GRAPHICS);
    // DLSS through Streamline: it generates, presents and paces.
    if target.0 == Generator::Streamline {
        {
            // The layer's own generation goes off first.
            let mut presenting = held(&PRESENTING);
    if let Some(p) = presenting.as_mut() { p.graphics_wait = graphics_wait; }
            if presenting.is_some() {
                switch(&mut presenting, host, swap_chain, (window, format), (Generator::Fsr, 0));
            }
        }
        if (target.1 != 0 || generated_each() != 0) && !crate::framewarp::with_fg_active() {
            framewarp_with_fg_off();
        }
        return streamline_frame(host, swap_chain, shown, over, size, window, format, plain, target.1, reflex);
    }
    // NGX, FSR or MVFG, shown by the layer; Streamline's goes off first.
    if SL_EACH.load(Relaxed) != 0 {
        streamline_off();
    }
    if target.1 == 0 && generated_each() == 0 {
        // Off, and nothing of ours is left.
        return false;
    }
    if !crate::framewarp::with_fg_active() {
        framewarp_with_fg_off();
    }
    let mut presenting = held(&PRESENTING);
    let _zone = larp_tracy::zone!("frame generation: present");
    // Allow the pacer to finish this picture group before reusing its
    // textures. The wait releases PRESENTING and is capped even if the GPU
    // stalls. catch_up below handles a timeout or an interrupted group.
    if direct_spacing(host) && target.0 == Generator::Dlss && target.1 != 0
        && let Some(p) = presenting.as_ref()
        && !p.waiting.is_empty()
    {
        let budget = crate::ngx_present::budget(p.interval);
        presenting = GROUP_SHOWN
            .wait_timeout_while(presenting, budget, |s| s.as_ref().is_some_and(|p| !p.waiting.is_empty()))
            .unwrap_or_else(|e| e.into_inner()).0;
    }
    let each = switch(&mut presenting, host, swap_chain, (window, format), target);
    if each == 0 {
        return false;
    }
    let generator = target.0;
    let Some(p) = presenting.as_mut() else { return false };
    if p.swap_chain != *swap_chain {
        p.swap_chain = swap_chain.clone();
        p.break_cadence();
    }
    // What still waits is shown in the window as it was when it was made.
    p.catch_up(host);
    // A provider or multiplier switch can flush an old kept picture.
    // Start both the next deadline and the samples from the new group.
    if p.anew {
        p.break_cadence();
    }
    p.window = (window, format);
    TITLE_FRAMES.fetch_add(1, Relaxed);
    let now = Instant::now();
    if let Some(last) = p.last.replace(now) {
        p.step = now.duration_since(last);
        // Half the last step and half the one before: one long frame does
        // not double the next frame's steps.
        let step = p.step.clamp(Duration::from_millis(4), Duration::from_millis(100));
        p.interval = if direct_spacing(host) {
            // Smooth short CPU bursts without following a long pause.
            crate::ngx_present::smooth(p.interval, p.step)
        } else {
            (p.interval + step) / 2
        };
    }
    let inputs = held(&SUBMITTED).take();
    // The layer's own generators do not warp (upstream falls back cleanly): this
    // frame's parallel Frame Warp inputs are spent with the submitted ones, so
    // the host's direct path cannot warp the frame a second time.
    drop_framewarp_inputs_for_present();
    // Why this frame is presented as it is, if it is.
    let aside = |p: &mut Presenting, counter: &AtomicU64| {
        counter.fetch_add(1, Relaxed);
        p.break_cadence();
        p.anew = true;
        p.earlier = None;
        false
    };
    if plain {
        return aside(p, &STEPPED_ASIDE);
    }
    let Some(inputs) = inputs else { return aside(p, &NO_INPUTS) };
    let mvfg_retire = crate::perf_flags::mvfg_retire();
    if mvfg_retire && generator == Generator::Mvfg && !input_sizes_fit(inputs.render, inputs.vectors_size, inputs.copies.made_for) {
        return aside(p, &NO_INPUTS);
    }
    let Some(view) = inputs.camera.as_ref().and_then(|camera| View::of(camera, inputs.planes, inputs.fov, inputs.depth_inverted)) else {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!(
                camera = ?inputs.camera,
                planes = ?inputs.planes,
                fov = inputs.fov,
                "frame generation: the title's viewport record is not the camera of its upscaler dispatch (no \
                 record, axes not of length one and at right angles, or other planes or field of view); such frames \
                 are presented as they are (said once; counted)"
            );
        }
        return aside(p, &NO_CAMERA);
    };
    {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::debug!(
                camera = ?inputs.camera,
                render = format_args!("{}x{}", inputs.render[0], inputs.render[1]),
                motion_vectors = format_args!("{}x{} scale {} {}", inputs.vectors_size[0], inputs.vectors_size[1], inputs.vectors_scale[0], inputs.vectors_scale[1]),
                jitter = format_args!("{} {}", inputs.jitter[0], inputs.jitter[1]),
                depth_inverted = inputs.depth_inverted,
                picture = format_args!("{}x{} format {}", size[0], size[1], format.0),
                window = format_args!("{}x{}", window[0], window[1]),
                planes_over = over.len(),
                "frame generation: the first frame with inputs"
            );
        }
    }
    let failed = &FAILED[generator.index()];
    let picture = (size[0], size[1], format.0);
    let wanted = Made {
        generator,
        picture,
        render: generator.input_size(inputs.render, inputs.vectors_size, mvfg_retire),
        flags: match generator {
            Generator::Mvfg | Generator::Dlss => 0,
            _ => crate::fsrfg::flags(inputs.depth_inverted, inputs.vectors_jittered, inputs.vectors_at_output, format),
        },
    };
    if p.refused == Some(wanted) {
        return aside(p, failed);
    }
    let Some(pictures) = p.pictures_for(size, format, each as usize, over) else {
        give_up(generator, format_args!("no textures for the generated frames"));
        return aside(p, failed);
    };
    let reset = p.anew || inputs.reset || p.earlier.is_none();
    // `LARP_FG_RESET_KEPT`: at a reset (camera cut, a frame before that was
    // not generated, the title's own reset) show the title's own picture,
    // not a generated one that may hold the old shot.
    let kept = kept_at_reset(reset, reset_shows_kept());
    let mut feature = p.feature.clone().filter(|f| f.made_for == wanted);
    let mut made = None;
    // Why the generation failed, if it did.
    let mut failure: Option<String> = None;
    let swap_chain = p.swap_chain.as_raw();
    let frame_ms = p.step.as_secs_f32() * 1000.0;
    let earlier = p.earlier.unwrap_or(view);
    // With one list, the back buffer the first generated picture goes into
    // is named before the list runs. A reset that shows the title's picture
    // does not paint a generated one there.
    let painting = (!kept && one_list()).then(|| p.painting(Shown::Generated(0))).flatten();
    // The panel the list names, and whether the first picture is in it.
    let mut panel = None;
    let mut painted = false;
    let mut replaced_history = None;
    let ran = p.run(host, true, None, |list| {
        if feature.is_none() {
            made = Some(make_feature(list, wanted).map(Arc::new));
            feature = made.clone().flatten();
        }
        // SAFETY: an open list of ours; the title's textures, read where
        // the layouts they have hold a copy's read or bracketed to where
        // one does (`crate::barriers::bracket`); our pictures and copies in
        // their states of rest, which they are left in.
        unsafe {
            let (mut read, mut unread) = crate::barriers::bracket(shown, crate::barriers::ACCESS_COPY_SOURCE);
            for plane in over {
                let (there, from) = crate::barriers::bracket(plane.0, crate::barriers::ACCESS_COPY_SOURCE);
                read.extend(there);
                unread.extend(from);
            }
            crate::barriers::record_textures(list, &read);
            list.ResourceBarrier(&[transition(&pictures.kept, PICTURE_REST, D3D12_RESOURCE_STATE_COPY_DEST)]);
            list.CopyResource(&pictures.kept, &shown.texture);
            for ((ours, _), plane) in pictures.over.iter().zip(over) {
                list.ResourceBarrier(&[transition(ours, OVER_REST, D3D12_RESOURCE_STATE_COPY_DEST)]);
                list.CopyResource(ours, &plane.0.texture);
                list.ResourceBarrier(&[transition(ours, D3D12_RESOURCE_STATE_COPY_DEST, OVER_REST)]);
            }
            crate::barriers::record_textures(list, &unread);
            list.ResourceBarrier(&[transition(
                &pictures.kept,
                D3D12_RESOURCE_STATE_COPY_DEST,
                D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
            )]);
            if let Some(feature) = &feature {
                let to_write: Vec<_> = pictures
                    .generated
                    .iter()
                    .map(|g| transition(g, PICTURE_REST, D3D12_RESOURCE_STATE_UNORDERED_ACCESS))
                    .collect();
                list.ResourceBarrier(&to_write);
                match &feature.of {
                    Of::Ngx(ngx) => {
                        let evaluation = Evaluation {
                            feature: ngx,
                            pictures: &pictures,
                            inputs: &inputs,
                            view: &view,
                            clip_to_earlier: single(&view.clip_to_clip_of(&earlier)),
                            earlier_to_clip: single(&earlier.clip_to_clip_of(&view)),
                            reset,
                            count: each,
                        };
                        for index in 1..=each {
                            let result = evaluate(list, &evaluation, index);
                            if !succeeded(result) {
                                failure = Some(format!("an evaluation returned {result:#x}"));
                                break;
                            }
                        }
                    }
                    Of::Fsr(context) => {
                        let [right, up, forward, position] = view.axes();
                        let frame = crate::fsrfg::Frame {
                            swap_chain,
                            depth: &inputs.copies.depth,
                            vectors: &inputs.copies.vectors,
                            picture: &pictures.kept,
                            output: &pictures.generated[0],
                            size,
                            format,
                            render: inputs.render,
                            jitter: inputs.jitter,
                            vectors_scale: inputs.vectors_scale,
                            planes: inputs.planes,
                            fov: inputs.fov,
                            frame_ms,
                            reset,
                            position,
                            up,
                            right,
                            forward,
                        };
                        failure = context.generate(list, &frame).err();
                    }
                    Of::Mvfg(context) => {
                        let frame = crate::mvfg::Frame {
                            depth: &inputs.copies.depth,
                            vectors: &inputs.copies.vectors,
                            picture: &pictures.kept,
                            outputs: &pictures.generated,
                            size,
                            format,
                            // On: the context's motion grid. Off: the old vectors_size,
                            // which the render-sized context then had to fit (or refuse).
                            render: if mvfg_retire { feature.made_for.render } else { inputs.vectors_size },
                            depth_size: inputs.render,
                            vectors_scale: inputs.vectors_scale,
                            planes: inputs.planes,
                            depth_inverted: inputs.depth_inverted,
                            reset,
                        };
                        match context.generate(list, &frame) {
                            Ok(old) => replaced_history = old,
                            Err(why) => failure = Some(why),
                        }
                    }
                }
                let to_show: Vec<_> = pictures
                    .generated
                    .iter()
                    .map(|g| transition(g, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, PICTURE_REST))
                    .collect();
                list.ResourceBarrier(&to_show);
            }
            list.ResourceBarrier(&[transition(&pictures.kept, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, PICTURE_REST)]);
        }
        // LARP_FG_ONE_LIST: the first generated picture is shown from this
        // same list. On failure the caller's kept picture is shown instead.
        if let Some(painting) = &painting
            && feature.is_some()
            && failure.is_none()
        {
            panel = paint(host, list, painting);
            painted = true;
        }
    });
    // What the list names, until it has run.
    p.retire(Box::new((pictures.clone(), inputs.copies.clone(), feature.clone())));
    // Earlier lists can still name these even though the same MVFG context now owns new copies.
    if mvfg_retire {
        if let Some(old) = replaced_history {
            p.retire(Box::new(old));
        }
    }
    if let Some(panel) = panel {
        // Until that list has run (or at once, if it did not).
        p.retire(Box::new(panel));
    }
    match made {
        Some(Some(new)) => {
            if mvfg_retire {
                if let Of::Mvfg(context) = &new.of {
                    let [w, h] = new.made_for.render;
                    tracing::info!(
                        picture = format_args!("{}x{} format {}", picture.0, picture.1, picture.2),
                        render = format_args!("{w}x{h}"),
                        card_memory_mb = context.memory() / (1 << 20),
                        generated_each = generated_each(),
                        "MVFG frame generation: context made"
                    );
                }
            }
            if let Some(old) = p.feature.replace(new) {
                p.retire(Box::new(old));
            }
        }
        Some(None) => p.refused = Some(wanted),
        None => {}
    }
    if !ran {
        // Nothing of ours ran: the caller's copy shows the frame.
        give_up(generator, format_args!("a list of ours did not run"));
        return aside(p, failed);
    }
    if feature.is_none() || failure.is_some() {
        failed.fetch_add(1, Relaxed);
        if let Some(why) = failure {
            static SAID: [AtomicBool; 4] = [const { AtomicBool::new(false) }; 4];
            if !SAID[generator.index()].swap(true, Relaxed) {
                tracing::error!(
                    "{} frame generation: {why}; the frame is presented as it is (said once; counted)",
                    generator.name()
                );
            }
            p.failures += 1;
            if p.failures >= FAILURES_TO_GIVE_UP {
                give_up(generator, format_args!("{FAILURES_TO_GIVE_UP} generations failed in a row, the last: {why}"));
            }
        }
        // The title's picture is in ours: shown from there, once.
        p.anew = true;
        p.earlier = None;
        p.break_cadence();
        p.show(host, Shown::Kept, Some(reflex));
        return true;
    }
    p.failures = 0;
    p.anew = false;
    p.earlier = Some(view);
    RESETS.fetch_add(u64::from(reset), Relaxed);
    // A reset (a camera cut, a frame before that was not generated, the
    // title's own reset): the generator was told to start over and may
    // leave the generated pictures as they were, holding an older frame,
    // which would flash. The title's own is shown, now. From clancy-larp
    // 553853386 (ka1qux, GPL-3.0-or-later) via Shiraz c1f0512.
    if kept {
        p.show(host, Shown::Kept, Some(reflex));
        return true;
    }
    GENERATED[generator.index()].fetch_add(u64::from(each), Relaxed);
    crate::host::frames_generated();
    // The first generated frame now; the others and the title's own at
    // even steps of its frame time. With one list it is already in the
    // evaluation's list, submitted and signed once above: only present.
    if !painted {
        p.show(host, Shown::Generated(0), Some(reflex));
    } else {
        // The evaluation list itself painted the first picture into the
        // back buffer: its signal already stood, so submission ends here.
        reflex.submitted();
        p.present(host, Some(reflex));
    }
    // The steps start when the card has made that picture (`pacer`). While
    // the midframe wait bound is on, an earlier pending anchor is
    // retained, so its age reaches the bound under continued presenting.
    p.anchor = anchor_at_present(midframe_wait_bound(), pace_from_made(), p.anchor, (p.sent, now));
    let step = p.interval / (each + 1);
    for k in 1..each {
        p.waiting.push_back((now + step * k, Shown::Generated(k as usize)));
    }
    p.waiting.push_back((now + step * each, Shown::Kept));
    drop(presenting);
    WAITING.notify_one();
    true
}

/// DLSS, through Streamline: the frames generated to each of the title's
/// as last given to it (0: off); the camera of the last frame given to
/// DLSS-G; our lists (and the HUD-less picture) for the tags, which are not
/// shown by us and start no pacer.
static SL_EACH: AtomicU32 = AtomicU32::new(0);
static SL_EARLIER: Mutex<Option<View>> = Mutex::new(None);
static SL_SIDE: Mutex<Option<Presenting>> = Mutex::new(None);

/// Whether the last present was made with DLSS-G on: Streamline's state is
/// of the present before, so the first after one without is not read.
static SL_GIVEN_LAST: AtomicBool = AtomicBool::new(false);

/// Presents DLSS-G stays off after a switch-off before it is asked on again
/// (vodka pull request 2725, GPL-3.0-or-later, adapted): an off followed by
/// an on at the very next present (a one-frame pause, or the stuck
/// watchdog's own toggle below) can leave DLSS-G reporting on while showing
/// one frame a present, and the toggle then repeats the same cycle. While
/// held, the present goes out without generation; DLSS-G is already off and
/// keeps its resources, and no switch-on call is made.
const SL_OFF_HOLD: u32 = 3;
static SL_OFF_LEFT: AtomicU32 = AtomicU32::new(0);

/// `LARP_FG_OFF_CLEANUP` (default on; `0`/`off`/`false`/`no` restores the old
/// behaviour): after generation switches off, later presents keep reaping
/// the stopped sides' tag lists and let go the depth/motion input copies
/// once the lists holding them have finished, instead of leaving them in
/// the pool for the rest of the run. Shared consumers (Frame Warp here)
/// keep the copies until they too stop. From VODKA PR #2918
/// (GPL-3.0-or-later), adapted to this tree's single copy slot.
fn fg_off_cleanup_from(value: Option<&str>) -> bool {
    !matches!(
        value.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("0" | "off" | "false" | "no")
    )
}

fn fg_off_cleanup() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = fg_off_cleanup_from(std::env::var("LARP_FG_OFF_CLEANUP").ok().as_deref());
        crate::said_switch(
            "LARP_FG_OFF_CLEANUP",
            on,
            "frame generation: completed input copies are released after switching off, retried on later presents",
        )
    })
}

/// Whether a frame the generator was told to start over at (`reset`) shows
/// the title's own picture in place of the generated ones, with the switch
/// on (`on`, [`reset_shows_kept`]).
fn kept_at_reset(reset: bool, on: bool) -> bool {
    reset && on
}

/// `LARP_FG_RESET_KEPT` (default on; `0`/`off`/`false`/`no` restores the old
/// behaviour): the layer's own frame generation (NGX, FSR and MVFG) shows
/// the title's picture at a reset (a camera cut), not a generated picture
/// that may hold the older shot. From clancy-larp 553853386 (ka1qux,
/// GPL-3.0-or-later) via Shiraz c1f0512. Streamline's own path is unchanged.
/// Read once.
fn reset_shows_kept() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch_on("LARP_FG_RESET_KEPT");
        crate::said_switch(
            "LARP_FG_RESET_KEPT",
            on,
            "frame generation: a reset frame (a camera cut) shows the title's own picture, not an older generated one",
        )
    })
}

/// LARP_FG_OFF_HOLD (default on; 0/off/false/no gives the old immediate
/// re-enable): the hold-off above.
fn fg_off_hold_from(value: Option<&str>) -> bool {
    !matches!(
        value.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("0" | "off" | "false" | "no")
    )
}

fn fg_off_hold() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = fg_off_hold_from(std::env::var("LARP_FG_OFF_HOLD").ok().as_deref());
        crate::said_switch(
            "LARP_FG_OFF_HOLD",
            on,
            "frame generation: DLSS-G stays off a few presents after a switch-off before it is asked on again",
        )
    })
}

/// `LARP_SL_STALL_RESTART` (default on; `0`/`off`/`false`/`no` restores the
/// slow 600-present wait with one fast try): a silent Streamline stall
/// (status 0, one frame shown a present, game in front, DLSS-G on) is
/// retried after 90 presents (~3 s at 30 fps) up to three times, as
/// larpcity #124 (542dfac3, GPL-3.0-or-later; from larpcity PR #6097) does.
fn stall_restart_from(value: Option<&str>) -> bool {
    !matches!(
        value.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("0" | "off" | "false" | "no")
    )
}

fn stall_restart_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = stall_restart_from(std::env::var("LARP_SL_STALL_RESTART").ok().as_deref());
        crate::said_switch(
            "LARP_SL_STALL_RESTART",
            on,
            "frame generation: a silent one-frame-a-present stall is retried after 90 presents (~3 s at 30 fps), three times before slowing down",
        )
    })
}

/// What a switch-off arms: the hold length when on, nothing when off (the
/// old immediate re-enable).
fn fg_off_hold_arm(enabled: bool) -> u32 {
    if enabled { SL_OFF_HOLD } else { 0 }
}

/// One present reaching the switch-on: (left, held) -- held while a hold
/// remains, counting this present down. Off, or nothing left: not held and
/// the count is untouched.
fn fg_off_hold_step(left: u32, enabled: bool) -> (u32, bool) {
    if enabled && left > 0 {
        (left - 1, true)
    } else {
        (left, false)
    }
}

/// Streamline's presents seen for generated frames, said when they stop and
/// start ([`crate::fgresume`]).
static SL_WATCH: Mutex<crate::fgresume::Watch> = Mutex::new(crate::fgresume::Watch::new());

/// A best-effort reading for the panel worker. Never wait on the render
/// thread or call the provider from the overlay.
pub(crate) fn panel_pause() -> Option<crate::fgresume::Why> {
    if running() != Some(Generator::Streamline) {
        return None;
    }
    SL_WATCH.try_lock().ok()?.current_pause()
}
/// Presents in a row DLSS-G on showed one frame, and the times it was
/// switched off for it, since it last showed more (or, with
/// `LARP_FG_RESUME`, since the last map or pause).
static SL_STUCK: AtomicU32 = AtomicU32::new(0);
static SL_TRIES: AtomicU32 = AtomicU32::new(0);
/// Presents in a row showing one frame a present that make the stuck
/// watchdog toggle DLSS-G off and on: the old slow wait and the fast one
/// (`LARP_SL_STALL_RESTART`, ~3 s at 30 fps), and their fast-try budgets.
const SL_STUCK_AFTER: u32 = 600;
const SL_STUCK_TRIES: u32 = 1;
const SL_STUCK_AFTER_FAST: u32 = 90;
const SL_STUCK_TRIES_FAST: u32 = 3;

/// The stuck watchdog's (presents until a restart, fast restarts before the
/// ten-times slower retry).
fn stall_recovery(fast: bool) -> (u32, u32) {
    if fast {
        (SL_STUCK_AFTER_FAST, SL_STUCK_TRIES_FAST)
    } else {
        (SL_STUCK_AFTER, SL_STUCK_TRIES)
    }
}

/// Presents in a row of one-frame-a-present before the watchdog's next
/// restart: the fast wait for the first fast tries, then the old slow
/// ten-times wait (6000 presents, ~200 s at 30 fps) so a card that stays at
/// one frame a present is not toggled more often than before.
fn stall_wait(tries: u32, fast: bool) -> u32 {
    let (after, tries_fast) = stall_recovery(fast);
    if tries < tries_fast { after } else { SL_STUCK_AFTER * 10 }
}
/// When the last tagged present was given to Streamline, and accepted
/// (`LARP_SL_RESUME_RESET`): a tagged gap over 100 ms since it breaks
/// continuity, so the constants reset as they do after a title reset.
static SL_LAST_TAGGED: Mutex<Option<Instant>> = Mutex::new(None);
/// Recovery counters for the periodic running line: stuck-detector
/// off/on toggles and toggles skipped under a result-39 refusal, presents
/// whose constants reset under `LARP_SL_RESUME_RESET` (and the long-gap
/// subset of them), switch-ons Streamline refused (which clear the
/// continuity above), and resizes that cleared the recovery accounting
/// under `LARP_SL_RESIZE_RESET`. Measurement only.
static FG_TOGGLES: AtomicU64 = AtomicU64::new(0);
static FG_TOGGLES_SKIPPED_39: AtomicU64 = AtomicU64::new(0);
static SL_RESUME_RESETS: AtomicU64 = AtomicU64::new(0);
static SL_GAP_RESETS: AtomicU64 = AtomicU64::new(0);
static SL_REJECTED_ON_CLEARS: AtomicU64 = AtomicU64::new(0);
static SL_RESIZE_RESETS: AtomicU64 = AtomicU64::new(0);

/// The recovery counters as one compact field on the running line, so a
/// play log shows whether the backoff, the toggle skip and the continuity
/// resets fire - without a line per present.
struct RecoverySnapshot {
    backoff_suppressed: u64,
    set_options_calls: u64,
    toggles: u64,
    toggles_skipped_39: u64,
    resume_resets: u64,
    gap_resets: u64,
    rejected_on_clears: u64,
    resize_resets: u64,
    rearm_armed: u64,
    rearm_off_ok: u64,
    rearm_on_ok: u64,
    rearm_pending_now: u64,
}

impl RecoverySnapshot {
    fn text(&self) -> String {
        format!(
            "backoff_suppressed={} set_calls={} toggles={} skips39={} resume_resets={} gap_resets={} rejected_clears={} resize_resets={} rearm_armed={} rearm_off_ok={} rearm_on_ok={} rearm_pending={}",
            self.backoff_suppressed,
            self.set_options_calls,
            self.toggles,
            self.toggles_skipped_39,
            self.resume_resets,
            self.gap_resets,
            self.rejected_on_clears,
            self.resize_resets,
            self.rearm_armed,
            self.rearm_off_ok,
            self.rearm_on_ok,
            self.rearm_pending_now
        )
    }
}

fn recovery_snapshot() -> RecoverySnapshot {
    RecoverySnapshot {
        backoff_suppressed: crate::streamline::backoff_suppressed(),
        set_options_calls: crate::streamline::set_options_calls(),
        toggles: FG_TOGGLES.load(Relaxed),
        toggles_skipped_39: FG_TOGGLES_SKIPPED_39.load(Relaxed),
        resume_resets: SL_RESUME_RESETS.load(Relaxed),
        gap_resets: SL_GAP_RESETS.load(Relaxed),
        rejected_on_clears: SL_REJECTED_ON_CLEARS.load(Relaxed),
        resize_resets: SL_RESIZE_RESETS.load(Relaxed),
        rearm_armed: crate::streamline::rearm_armed(),
        rearm_off_ok: crate::streamline::rearm_off_ok(),
        rearm_on_ok: crate::streamline::rearm_on_ok(),
        rearm_pending_now: u64::from(crate::streamline::rearm_pending()),
    }
}

/// A tagged gap longer than this breaks DLSS-G continuity
/// (`LARP_SL_RESUME_RESET`, from the reset ideas in larpcity PR #6097).
const SL_RESUME_GAP: Duration = Duration::from_millis(100);

/// Whether this present's constants reset. Off: exactly the old rule
/// (the title reset, or no earlier tagged frame). On: the old rule, or a
/// tagged gap over `SL_RESUME_GAP` since the last accepted tagged present.
fn resume_reset(enabled: bool, earlier_none: bool, inputs_reset: bool, gap: Option<Duration>) -> bool {
    inputs_reset || earlier_none || (enabled && gap.is_some_and(|g| g > SL_RESUME_GAP))
}

/// Whether the earlier tagged frame is kept after asking Streamline to
/// switch on. On: only where it accepted - a refused or backed-off on is
/// not a continuous tagged frame, so the next present resets. Off: kept
/// unconditionally, as before.
fn keeps_earlier_after_on(enabled: bool, accepted: bool) -> bool {
    !enabled || accepted
}

/// The one-frame recovery accounting a resize leaves behind, as plain
/// values so the rule is testable without the statics.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct ResizeRecovery {
    stuck: u32,
    tries: u32,
    given_last: bool,
    has_timestamp: bool,
}

/// `LARP_SL_RESIZE_RESET`: a resize clears the stuck and tries counters,
/// the "given last present" flag and the last-tagged timestamp (the
/// wanted generated count is untouched). Off: everything carries over.
fn reset_on_resize(enabled: bool, recovery: ResizeRecovery) -> ResizeRecovery {
    if enabled {
        ResizeRecovery { stuck: 0, tries: 0, given_last: false, has_timestamp: false }
    } else {
        recovery
    }
}

/// Whether the swap chain may change after the resize switch-off attempt.
/// Strict (`LARP_SL_SETOPTIONS_STRICT`): only where no generation is active
/// or the off was accepted cleanly (from larpcity/larp PR #6869). Off: the
/// old proceed-anyway, whatever the off answered.
fn resize_may_proceed(strict: bool, fg_active: bool, off_ok: bool) -> bool {
    !strict || !fg_active || off_ok
}

/// A present through Streamline: `None` with generated frames, else why
/// not; `world` where the title drew its world for it. Says what changed.
/// (DILIH larp-dilih 1.3, `fgresume`.)
fn sl_watch(why: Option<crate::fgresume::Why>, world: bool) {
    use crate::fgresume::{Said, Why};
    let mut watch = held(&SL_WATCH);
    let renew = || {
        if crate::fgresume::on() {
            SL_STUCK.store(0, Relaxed);
            SL_TRIES.store(0, Relaxed);
        }
    };
    match watch.see(Instant::now(), why, world) {
        Said::Nothing => {}
        Said::Paused(why) => {
            if why == Why::NoWorld {
                renew();
            }
            tracing::info!("DLSS frame generation: paused ({}); the title's frames are presented as they are", why.says());
        }
        Said::Resumed { after, presents } => {
            renew();
            tracing::info!(
                "DLSS frame generation: resumed after {:.1} s ({presents} presents without generated frames)",
                after.as_secs_f64()
            );
        }
        Said::StillOff { why, world } => {
            let [no_world, no_camera, read_back, failed, refused, no_state, one_frame] = watch.counts();
            tracing::warn!(
                no_world,
                no_camera,
                read_back,
                failed,
                refused,
                no_state,
                one_frame,
                "DLSS frame generation: still off after {:.0} s of world frames ({}); presents without generated \
                 frames by reason since it last generated",
                world.as_secs_f64(),
                why.says()
            );
        }
    }
}

/// Streamline's frame generation off; user off or switching generator frees
/// its resources once (VODKA #4814 / act-mandy eacde9d81). Menu/load frames
/// still call `dlssg(false, count)` with the retaining flag and keep them.
fn streamline_off() {
    crate::streamline::dlssg_let_go();
    SL_OFF_LEFT.store(fg_off_hold_arm(fg_off_hold()), Relaxed);
    SL_GIVEN_LAST.store(false, Relaxed);
    SL_EACH.store(0, Relaxed);
    GENERATED_EACH.store(0, Relaxed);
    RUNNING.store(0, Relaxed);
    if fg_off_cleanup() {
        stop_inputs(shared_inputs());
    } else {
        forget_inputs();
    }
    *held(&SL_EARLIER) = None;
    *held(&SL_LAST_TAGGED) = None;
    *held(&SL_WARPED) = None;
    tracing::info!("DLSS frame generation: off; the title's frames are presented as they are");
}

/// The HUD-less picture for Streamline where the title's picture is
/// stretched to the window: a render target of the window's size and
/// format, in [`PICTURE_REST`] between uses, made again when either changes.
fn sl_stretched(side: &mut Presenting, window: [u32; 2], format: DXGI_FORMAT) -> Option<ID3D12Resource> {
    static MADE: Mutex<Option<(ID3D12Resource, [u32; 2], i32)>> = Mutex::new(None);
    let mut made = held(&MADE);
    if let Some((t, w, f)) = made.as_ref()
        && *w == window
        && *f == format.0
    {
        return Some(t.clone());
    }
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: u64::from(window[0]),
        Height: window[1],
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Flags: windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
        ..Default::default()
    };
    let t = texture(&desc, PICTURE_REST)?;
    // The one made before may still be read by lists in flight.
    if let Some((old, _, _)) = made.replace((t.clone(), window, format.0)) {
        side.retire(Box::new(old));
    }
    Some(t)
}

/// Whether a stuck one-frame-a-present DLSS-G is switched off to be
/// switched on again. A result-39 refusal is not a bypass: switching it
/// off and on cannot free the card's memory and stalls for seconds, and
/// with `LARP_SL_39_BACKOFF` the refusal itself is only re-asked once a
/// second, so there is nothing to toggle. Off (`backoff_on` false) keeps
/// the old always-toggle behaviour.
fn should_toggle(set_result: i32, presented: u32, backoff_on: bool) -> bool {
    !(backoff_on && presented < 2 && set_result == crate::fgresume::OUT_OF_VRAM)
}

/// Why one frame a present is stuck, for the warning in `streamline_frame`:
/// the reason with the higher present count this episode, or the last
/// `slDLSSGSetOptions` result on a tie (a refused count is only claimed
/// with a non-zero result to name). `None` >= 2 frames a present.
fn stuck_why(set_result: i32, presented: u32, refused: u64, one_frame: u64) -> Option<crate::fgresume::Why> {
    use crate::fgresume::Why;
    if presented >= 2 {
        return None;
    }
    if refused > one_frame && set_result != 0 {
        Some(Why::Refused(set_result))
    } else if one_frame > refused || set_result == 0 {
        Some(Why::OneFrame)
    } else {
        Some(Why::Refused(set_result))
    }
}

// A field describes this frame's warp only. An unsuccessful warp can still
// have recorded GPU work, but its output must never reach either picture.
/// Whether the host will consume this FG present's warped picture (`SL_WARPED`):
/// the host's `whole` (`host.rs` present): the picture is window-sized, no
/// plane over it is centred (a menu/interface shape), and no exposure offset
/// is active. The FG-list warp/tag must use the same gate, or DLSS-G would
/// generate from the warped picture while the host shows the unwarped one.
fn fg_warp_whole(size: [u32; 2], window: [u32; 2], over_sizes: &[[u32; 2]], exposure_active: bool) -> bool {
    size == window && !exposure_active && !over_sizes.iter().any(|s| crate::planes::centred(*s, size))
}

fn use_warped_picture(path: Option<crate::framewarp::WarpPath>, warped: bool, recorded: bool) -> bool {
    use crate::framewarp::WarpPath;
    warped && match path {
        Some(WarpPath::FrameGeneration | WarpPath::WarpedInputs) => true,
        Some(WarpPath::RotationField) => recorded,
        _ => false,
    }
}

/// The panel's extra generated frames for the last DLSS-G present: only
/// when the preceding swap-chain Present plainly succeeded (`S_OK`), so an
/// occluded or failed base Present never fabricates generated frames on F9.
fn shown_extra(accepted: bool, status: u32, presented: u32) -> u32 {
    if accepted && status == 0 { presented.saturating_sub(1) } else { 0 }
}

/// `LARP_FG_F9_ACCEPTED_PRESENT` (default on; `0` or `off` restores the old
/// unconditional F9 accounting from the reported present count).
fn f9_accepted_from(value: Option<&str>) -> bool {
    crate::portswitch::on(value)
}

fn f9_accepted_present() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = f9_accepted_from(std::env::var("LARP_FG_F9_ACCEPTED_PRESENT").ok().as_deref());
        crate::said_switch(
            "LARP_FG_F9_ACCEPTED_PRESENT",
            on,
            "DLSS frame generation: F9 counts generated frames only after an accepted Present",
        );
        on
    })
}

/// The title presents a frame with DLSS chosen, `count` frames to be
/// generated to each (0: off): its camera and inputs are given to Streamline
/// for the present the caller then makes as it always does (false: the
/// caller presents), which Streamline turns into the generated frames and
/// this one, each shown at its time. A frame without inputs (a menu, the
/// loading screen, one read back at once) has DLSS-G off for its present.
#[allow(clippy::too_many_arguments)]
fn streamline_frame(
    host: &Host,
    swap_chain: &IDXGISwapChain3,
    shown: &crate::resource::HostTexture,
    over: &[Over],
    size: [u32; 2],
    window: [u32; 2],
    format: DXGI_FORMAT,
    plain: bool,
    count: u32,
    reflex: &mut crate::reflex::Presentation,
) -> bool {
    let _zone = larp_tracy::zone!("frame generation: Streamline's inputs");
    // DLSS-G takes a 10-bit picture as HDR10 only with this: the swap chain
    // presenting in the HDR10 colour space and the back buffer R10G10B10A2.
    let hdr10 = crate::hdr::hdr_active()
        && format == windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R10G10B10A2_UNORM;
    if count != SL_EACH.load(Relaxed) {
        if count == 0 {
            streamline_off();
            return false;
        }
        SL_EACH.store(count, Relaxed);
        GENERATED_EACH.store(count, Relaxed);
        // Streamline is the one running: recorded as itself, so F10's status
        // and `switch` see the generator they asked for (it used to be
        // recorded as NGX's DLSS, which sent `switch` round every present).
        RUNNING.store(Generator::Streamline.index() as u32 + 1, Relaxed);
        tracing::info!(
            generated_each = count,
            format = format.0,
            hdr10,
            buffers = crate::host::buffers(),
            "DLSS frame generation: on, {count} generated to each frame of the title ({}x); Streamline presents \
             and paces",
            count + 1
        );
    }
    if count == 0 {
        return false;
    }
    TITLE_FRAMES.fetch_add(1, Relaxed);
    let inputs = held(&SUBMITTED).take();
    // The title drew its world for this present: it dispatched its upscaler.
    let world = inputs.is_some();
    // On the final-signal path the tag pins the frame, so no mode change
    // lands between it and the present; off it, the old read.
    let frame = if crate::reflex::submit_final() {
        reflex.pin()
    } else {
        crate::reflex::presenting_frame()
    };
    let mut earlier = held(&SL_EARLIER);
    use crate::fgresume::Why;
    let off = |earlier: &mut Option<View>, counter: &AtomicU64, why: Why| {
        counter.fetch_add(1, Relaxed);
        *earlier = None;
        *held(&SL_LAST_TAGGED) = None;
        crate::streamline::dlssg(false, count);
        SL_GIVEN_LAST.store(false, Relaxed);
        sl_watch(Some(why), world);
        false
    };
    if plain {
        return off(&mut earlier, &STEPPED_ASIDE, Why::ReadBack);
    }
    let Some(inputs) = inputs else { return off(&mut earlier, &NO_INPUTS, Why::NoWorld) };
    crate::streamline::set_frame(window, format.0 as u32, crate::host::buffers(), inputs.render);
    let Some(view) = inputs.camera.as_ref().and_then(|camera| View::of(camera, inputs.planes, inputs.fov, inputs.depth_inverted)) else {
        return off(&mut earlier, &NO_CAMERA, Why::NoCamera);
    };
    if frame == 0 {
        // No Reflex marker carries this present: its constants would
        // match none.
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!("DLSS frame generation: a present without a Reflex frame; such frames are not generated to (said once)");
        }
        return off(&mut earlier, &FAILED[Generator::Dlss.index()], Why::Failed);
    }
    let resume_reset_on = crate::streamline::resume_reset_enabled();
    let now = Instant::now();
    let gap = held(&SL_LAST_TAGGED).and_then(|t| now.checked_duration_since(t));
    let reset = resume_reset(resume_reset_on, earlier.is_none(), inputs.reset, gap);
    if resume_reset_on && reset {
        SL_RESUME_RESETS.fetch_add(1, Relaxed);
        if gap.is_some_and(|g| g > SL_RESUME_GAP) {
            SL_GAP_RESETS.fetch_add(1, Relaxed);
        }
    }
    let mut side = held(&SL_SIDE);
    if side.is_none() {
        *side = Presenting::new(host, swap_chain, (window, format));
    }
    let Some(p) = side.as_mut() else { return off(&mut earlier, &FAILED[Generator::Dlss.index()], Why::Failed) };
    // The HUD-less colour, at the back buffer's size: the title's picture
    // before its interface planes and our panel go over it (a copy where it
    // has the window's size, drawn stretched where not). With it DLSS-G
    // leaves the interface and the panel out of what it moves. Made before
    // the constants (VODKA PR #2746) so a warped-inputs warp can be decided
    // here and the constants name the camera the warped picture shows.
    let hudless: Option<ID3D12Resource> = if size == window {
        p.pictures_for(size, format, 0, &[]).map(|pictures| pictures.kept.clone())
    } else {
        sl_stretched(p, window, format)
    };
    let stretch = size != window;
    let mut tagged = false;
    let mut warped_for_present: Option<ID3D12Resource> = None;
    // The host consumes SL_WARPED only on a whole present (see fg_warp_whole);
    // warping/tagging the FG picture on any other present would tear DLSS-G's
    // input from the picture actually shown. Plane sizes as the host reads them.
    let over_sizes: Vec<[u32; 2]> = over
        .iter()
        .map(|(tex, _)| {
            // SAFETY: a live resource (the planes laid over `shown`).
            let desc = unsafe { tex.texture.GetDesc() };
            [desc.Width as u32, desc.Height]
        })
        .collect();
    let whole = fg_warp_whole(size, window, &over_sizes, crate::planes::exposure_active());
    let wanted_path = crate::framewarp::generation_path(p.field_refused, p.inputs_refused);
    // Single-plane present (no separate UI plane): never warp or tag a
    // warped picture for DLSS-G, because the HUD is baked into the scene
    // picture (VODKA PR #2808, LARP_FW_UI_PLANE; off restores the old path).
    let path = if whole && !crate::framewarp::single_plane_blocks_warp(over.is_empty()) {
        wanted_path
    } else {
        None
    };
    let scale = |v: f32| if v == 0.0 { 1.0 } else { v };
    // Streamline wants the vectors normalised (a screen's width is 1): the
    // upscaler's scale (to pixels of the vectors' texture) over that size,
    // as Darner gives it.
    let mvec_scale = [
        scale(inputs.vectors_scale[0]) / inputs.vectors_size[0].max(1) as f32,
        scale(inputs.vectors_scale[1]) / inputs.vectors_size[1].max(1) as f32,
    ];
    // Causeway's `reset` (the resume-reset superset of upstream's inputs.reset
    // with no earlier frame) drives the predictor on every path, as before.
    let fw_in = crate::framewarp::WarpFrameInputs {
        depth: inputs.copies.depth.clone(),
        depth_size: inputs.render,
        depth_inverted: inputs.depth_inverted,
        reset,
        view,
        consumed: inputs.consumed,
    };
    // With warped inputs the warp is decided here, before the constants, which
    // then name the camera the warped picture shows. Everything that can fail
    // is readied first. A frame that cannot be readied stays as rendered: its
    // constants name `view`, exactly as the old paths did.
    let warped_before = p.warp_inputs.before.take().filter(|_| !fw_in.reset);
    let mut warped_inputs_now = None;
    let mut reproject = None;
    let mut reprojected = None;
    let mut plan = None;
    if path == Some(crate::framewarp::WarpPath::WarpedInputs) && hudless.is_some() && !stretch {
        match p.warp_inputs.ready(
            &host.device,
            &inputs.copies.depth,
            inputs.render,
            &inputs.copies.vectors,
            inputs.vectors_size,
            mvec_scale,
        ) {
            Ok(ready) => {
                plan = ready.as_ref().and_then(|_| {
                    crate::framewarp::plan_warp(host, window, format, &fw_in, crate::framewarp::WarpPath::WarpedInputs)
                });
                reproject = ready;
            }
            Err(error) => {
                tracing::warn!(%error, "frame warp: DLSS-G inputs cannot follow the warp, using the distortion field until resize");
                p.inputs_refused = true;
            }
        }
    }
    let fg_view = plan.as_ref().map_or(view, |plan| plan.target);
    let before = earlier.unwrap_or(fg_view);
    let [right, up, forward, position] = fg_view.axes();
    let mut constants = crate::streamline::Constants::default();
    constants.view_to_clip = single(&fg_view.to_clip);
    constants.clip_to_view = single(&fg_view.from_clip);
    constants.clip_to_prev_clip = single(&fg_view.clip_to_clip_of(&before));
    constants.prev_clip_to_clip = single(&before.clip_to_clip_of(&fg_view));
    constants.jitter = inputs.jitter;
    constants.mvec_scale = mvec_scale;
    constants.position = position;
    constants.up = up;
    constants.right = right;
    constants.forward = forward;
    constants.near = fg_view.near;
    constants.far = fg_view.far;
    constants.fov = fg_view.fov;
    constants.aspect = fg_view.aspect;
    constants.depth_inverted = u8::from(inputs.depth_inverted);
    constants.camera_motion_included = 1;
    constants.motion_vectors_3d = 0;
    constants.reset = u8::from(reset);
    constants.motion_vectors_jittered = u8::from(inputs.vectors_jittered);
    if !crate::streamline::set_constants(frame, &constants) {
        return off(&mut earlier, &FAILED[Generator::Dlss.index()], Why::Failed);
    }
    let mut work = crate::framewarp::WarpWork::default();
    let mut field = p.warp_field.take();
    let mut field_recorded = false;
    let mut field_failed = false;
    let mut field_reason: Option<String> = None;
    let ran = p.run(host, false, None, |list| {
        // SAFETY: an open list of ours; the title's picture read where its
        // layout holds a copy's read or bracketed to where one does; our
        // picture and input copies in their states of rest, left in them.
        unsafe {
            if let Some(kept) = &hudless {
                if stretch {
                    let (read, unread) = crate::barriers::bracket(shown, crate::barriers::ACCESS_SHADER_RESOURCE);
                    crate::barriers::record_textures(list, &read);
                    list.ResourceBarrier(&[transition(kept, PICTURE_REST, D3D12_RESOURCE_STATE_RENDER_TARGET)]);
                    crate::planes::record(host, list, kept, window, format, &shown.texture, format, false, None);
                    list.ResourceBarrier(&[transition(kept, D3D12_RESOURCE_STATE_RENDER_TARGET, PICTURE_REST)]);
                    crate::barriers::record_textures(list, &unread);
                } else {
                    let target = match path {
                        Some(crate::framewarp::WarpPath::WarpedInputs) => plan.as_ref().and_then(|plan| {
                            crate::framewarp::record_planned(host, list, shown, window, &fw_in, plan, &mut work)
                        }),
                        Some(path) => crate::framewarp::record_warp(host, list, shown, window, format, &fw_in, path, &mut work),
                        None => None,
                    };
                    if let Some(ready) = reproject.take() {
                        (warped_inputs_now, reprojected) = ready.record(
                            &host.device,
                            list,
                            &inputs.copies.depth,
                            &inputs.copies.vectors,
                            &view,
                            target.as_ref(),
                            warped_before,
                            mvec_scale,
                        );
                    }
                    // After the first warp explicitly write a zero field on
                    // still frames. Never recycle the preceding rotation.
                    if path == Some(crate::framewarp::WarpPath::RotationField) && (target.is_some() || field.is_some()) {
                        match crate::framewarp::field::Field::ensure(&mut field, &host.device, window) {
                            Ok(()) => {
                                field_recorded = field.as_ref().is_some_and(|f| f.record(list, &view, &target.unwrap_or(view), constants.mvec_scale));
                                field_failed = !field_recorded;
                                if field_failed {
                                    field_reason = Some("constants rejected (the turn is not a pure rotation about the eye, or the view is invalid)".to_owned());
                                }
                            }
                            Err(error) => {
                                tracing::warn!(%error, "frame warp: could not create the DLSS-G distortion field");
                                field_reason = Some(format!("create field failed: {error}"));
                                field_failed = true;
                            }
                        }
                    }
                    let fw_src = work.output.as_ref().filter(|_| use_warped_picture(path, target.is_some(), field_recorded));
                    let (read, unread) = if fw_src.is_none() {
                        crate::barriers::bracket(shown, crate::barriers::ACCESS_COPY_SOURCE)
                    } else {
                        Default::default()
                    };
                    crate::barriers::record_textures(list, &read);
                    list.ResourceBarrier(&[transition(kept, PICTURE_REST, D3D12_RESOURCE_STATE_COPY_DEST)]);
                    list.CopyResource(kept, fw_src.unwrap_or(&shown.texture));
                    list.ResourceBarrier(&[transition(kept, D3D12_RESOURCE_STATE_COPY_DEST, PICTURE_REST)]);
                    crate::barriers::record_textures(list, &unread);
                    if fw_src.is_some() {
                        warped_for_present = Some(kept.clone());
                    }
                }
            }
        }
        let extent = |w: u32, h: u32| crate::streamline::Extent { top: 0, left: 0, width: w, height: h };
        // The picture's rectangle inside the back buffer: both the back-buffer
        // tag and the HUD-less tag use it, so bars are left out of DLSS-G's
        // HUD-less inputs too when the window has bars (Mandy 5308cefc5,
        // GPL-3.0-or-later). With LARP_SL_PICTURE_EXTENT off it is the whole
        // window, as before.
        let picture = picture_in(
            if picture_extent_on() { crate::planes::aspect_viewport(window) } else { None },
            window,
        );
        const _: () = assert!(INPUT_REST.0 == crate::framewarp::reproject::REST.0);
        let (tag_depth, tag_vectors) = match &reprojected {
            Some(output) => (&output.depth, &output.vectors),
            None => (&inputs.copies.depth, &inputs.copies.vectors),
        };
        tagged = crate::streamline::tag(
            frame,
            list,
            crate::streamline::Tag {
                texture: tag_depth,
                state: INPUT_REST.0 as u32,
                extent: extent(inputs.render[0], inputs.render[1]),
            },
            crate::streamline::Tag {
                texture: tag_vectors,
                state: INPUT_REST.0 as u32,
                extent: extent(inputs.vectors_size[0], inputs.vectors_size[1]),
            },
            hudless.as_ref().map(|kept| crate::streamline::Tag {
                texture: kept,
                state: PICTURE_REST.0 as u32,
                extent: picture,
            }),
            field.as_ref().filter(|_| field_recorded).map(|f| crate::streamline::Tag {
                texture: &f.texture,
                state: crate::framewarp::field::REST.0 as u32,
                extent: extent(f.size[0], f.size[1]),
            }),
            picture,
        );
    });
    p.retire(Box::new((hudless.clone(), inputs.copies.clone())));
    if let Some(output) = reprojected {
        p.retire(Box::new(output));
    }
    p.warp_inputs.before = warped_inputs_now;
    // Unconditional (as Vodka retires): the work and, only when it recorded, the
    // field clone are held to this present's fence on every path, so no queued
    // command can ever name a resource dropped at scope end.
    p.retire(Box::new((work, field.as_ref().filter(|_| field_recorded).cloned())));
    if field_failed || (field_recorded && !tagged) {
        p.field_refused = true;
        crate::framewarp::set_field_refused(true);
        tracing::warn!(
            reason = field_reason.as_deref().unwrap_or("field could not be tagged for this frame"),
            "frame warp: distortion field unavailable, leaving DLSS-G unwarped until resize"
        );
    } else {
        if field_recorded {
            crate::framewarp::set_field_refused(false);
        }
        p.warp_field = field;
    }
    if !ran || !tagged {
        *held(&SL_WARPED) = None;
        return off(&mut earlier, &FAILED[Generator::Dlss.index()], Why::Failed);
    }
    // The HUD-less list is signalled and tagged: on the final-signal
    // path the submission ends here (Streamline makes the presented
    // frames itself; there is no Present call of ours to bracket).
    reflex.submitted();
    // This frame's Frame Warp inputs were spent on the FG list above: the host's
    // direct path must not warp the same frame again into the back buffer.
    drop_framewarp_inputs_for_present();
    let warped_now = warped_for_present.is_some();
    *held(&SL_WARPED) = warped_for_present;
    // Greppable combo decision: the first decision is said at info, later
    // flips only at debug (the outcome can alternate frame to frame, and a
    // warn per flip floods the default log without saying anything new).
    static LAST_FG_WARPED: AtomicBool = AtomicBool::new(false);
    static FG_WARP_SEEN: AtomicBool = AtomicBool::new(false);
    let changed = LAST_FG_WARPED.swap(warped_now, Relaxed) != warped_now;
    let first = !FG_WARP_SEEN.swap(true, Relaxed);
    if first || changed {
        if warped_now {
            if first {
                tracing::info!(path = ?path, "frame warp: FG present warped; warped picture tagged for DLSS-G and handed to the host (SL_WARPED set)");
            } else {
                tracing::debug!(path = ?path, "frame warp: FG present warped; warped picture tagged for DLSS-G and handed to the host (SL_WARPED set)");
            }
        } else if first {
            tracing::info!(path = ?path, wanted_path = ?wanted_path, whole, "frame warp: FG present not warped (DLSS-G and the host both use the unwarped picture)");
        } else {
            tracing::debug!(path = ?path, wanted_path = ?wanted_path, whole, "frame warp: FG present not warped (DLSS-G and the host both use the unwarped picture)");
        }
    }
    // Held off after a switch-off (LARP_FG_OFF_HOLD, vodka pull request
    // 2725): the present goes out without generation, as the off paths
    // above do. A pending rearm cycle (LARP_SL_REARM_RELEASE) owns the
    // next switch-on and is not held: its off is already the recovery.
    let hold_on = fg_off_hold();
    if hold_on && !crate::streamline::rearm_pending() {
        let (left, held_off) = fg_off_hold_step(SL_OFF_LEFT.load(Relaxed), hold_on);
        if held_off {
            SL_OFF_LEFT.store(left, Relaxed);
            *earlier = None;
            *held(&SL_LAST_TAGGED) = None;
            SL_GIVEN_LAST.store(false, Relaxed);
            return false;
        }
    }
    let accepted = crate::streamline::dlssg(true, count);
    if keeps_earlier_after_on(resume_reset_on, accepted) {
        *earlier = Some(fg_view);
        if resume_reset_on {
            *held(&SL_LAST_TAGGED) = Some(now);
        }
    } else {
        // Streamline refused (or backed off) this switch-on: this present
        // is not continuous with the next, so the next one's constants
        // reset. `SL_GIVEN_LAST` below is still set, as before, so its
        // state is read and feeds the resume accounting.
        *earlier = None;
        *held(&SL_LAST_TAGGED) = None;
        SL_REJECTED_ON_CLEARS.fetch_add(1, Relaxed);
    }
    // The state read below is of the present before this one: of none of
    // DLSS-G's where that was made without it (`LARP_FG_RESUME`).
    let resume = crate::fgresume::on();
    let lagging = !SL_GIVEN_LAST.swap(true, Relaxed) && resume;
    RESETS.fetch_add(u64::from(reset), Relaxed);
    GENERATED[Generator::Dlss.index()].fetch_add(u64::from(count), Relaxed);
    // How DLSS-G stands (as of the last present), each frame: a change of
    // status is said at once, the rest every ten seconds or so. As Darner
    // does: on, asked for 2 or more, yet showing one frame a present for
    // SL_STUCK_AFTER presents in a row, it is switched off (on again at the
    // next frame), at most SL_STUCK_TRIES times until it shows more again
    // (with `LARP_FG_RESUME`: then every ten times that, and counted anew
    // after each map or pause).
    let state = crate::streamline::dlssg_state();
    let (set_result, state_result) = crate::streamline::dlssg_results();
    if state.is_none() && !lagging {
        sl_watch(Some(Why::NoState(state_result)), true);
    }
    if let Some((status, presented, most, est_vram_bytes, min_width_or_height)) = state {
        // The panel's shown rate (F9) counts the frames Streamline added to the last present.
        let extra = if f9_accepted_present() {
            shown_extra(crate::host::last_present_accepted(), status, presented)
        } else if status == 0 {
            presented.saturating_sub(1)
        } else {
            0
        };
        crate::overlay::perf::presented_more(u64::from(extra));
        // What the menu offers and a count asked for is held to.
        DLSS_MOST.store(most, Relaxed);
        static STATUS: AtomicU32 = AtomicU32::new(0);
        if STATUS.swap(status, Relaxed) != status {
            tracing::warn!(
                status = format_args!("{status:#x}"),
                "DLSS frame generation: DLSS-G status changed (0 fine; bits: 1 resolution too low, \
                 2 Reflex not seen, 4 HDR format, 8 constants invalid, 16 GetCurrentBackBufferIndex not called)"
            );
        }
        // The first present after one made without DLSS-G: its state is of that one.
        if lagging {
            return false;
        }
        sl_watch(
            match (presented >= 2, set_result) {
                (true, _) => None,
                (false, 0) => Some(Why::OneFrame),
                (false, r) => Some(Why::Refused(r)),
            },
            true,
        );
        // GIMZZY: each switch off and on of the generator stalls the game for
        // seconds (4.3 s seen), so the old wait was long (600 presents, ~20 s
        // at 30 fps) with one try; larpcity #124 retries a silent stall after
        // 90 presents (~3 s), up to three times (LARP_SL_STALL_RESTART, on).
        // With `LARP_FG_RESUME` the tries come again after every map or pause,
        // and after the fast tries, once every ten times the wait.
        let fast_stall = stall_restart_on();
        let (_, stuck_tries) = stall_recovery(fast_stall);
        let stall_counts = !fast_stall || (status == 0 && crate::dlssfg::report::foreground() != Some(false));
        let tries = SL_TRIES.load(Relaxed);
        if presented >= 2 {
            SL_STUCK.store(0, Relaxed);
            SL_TRIES.store(0, Relaxed);
        // A hidden window or a non-zero DLSS-G status is not a silent stall.
        } else if !stall_counts {
            SL_STUCK.store(0, Relaxed);
        // While a rearm cycle is pending (LARP_SL_REARM_RELEASE) no new
        // watchdog cycle is armed and no retry budget is consumed; the
        // pending off/on under way is the recovery.
        } else if !crate::streamline::rearm_pending() && (tries < stuck_tries || resume) {
            let stuck = SL_STUCK.fetch_add(1, Relaxed) + 1;
            if stuck >= stall_wait(tries, fast_stall) {
                SL_STUCK.store(0, Relaxed);
                let tries = SL_TRIES.fetch_add(1, Relaxed) + 1;
                let counts = held(&SL_WATCH).counts();
                let [_, _, _, _, refused, _, one_frame] = counts;
                static SAID_STUCK: AtomicBool = AtomicBool::new(false);
                if !SAID_STUCK.swap(true, Relaxed) {
                    tracing::warn!(
                        hdr10,
                        set_result,
                        state_result,
                        status = format_args!("{status:#x}"),
                        est_vram_mb = crate::streamline::est_vram_mb(est_vram_bytes),
                        min_width_or_height,
                        buffers = crate::host::buffers(),
                        refused,
                        one_frame,
                        "DLSS frame generation: Streamline is showing one frame a present ({}); if this \
                         persists run with LARP_SL_VERBOSE=1 and check the card budget against \
                         Streamline's allowance",
                        stuck_why(set_result, presented, refused, one_frame)
                            .map(|why| why.says())
                            .unwrap_or_default()
                    );
                }
                if should_toggle(set_result, presented, crate::streamline::backoff_39_enabled()) {
                    FG_TOGGLES.fetch_add(1, Relaxed);
                    if crate::streamline::rearm_release_enabled() && !crate::streamline::rearm_pending() {
                        // LARP_SL_REARM_RELEASE: this present is the releasing
                        // off (resources freed, not retained). Continuity is
                        // cleared at the trigger, so the next tagged presents
                        // retry the off until it takes, then send on; the
                        // wanted count (SL_EACH/GENERATED_EACH) is kept.
                        *earlier = None;
                        *held(&SL_LAST_TAGGED) = None;
                        SL_GIVEN_LAST.store(false, Relaxed);
                        crate::streamline::dlssg_rearm_off(count);
                    } else {
                        crate::streamline::dlssg(false, count);
                        SL_OFF_LEFT.store(fg_off_hold_arm(fg_off_hold()), Relaxed);
                        SL_GIVEN_LAST.store(false, Relaxed);
                    }
                    tracing::warn!(
                        presents = stuck,
                        tries,
                        status = format_args!("{status:#x}"),
                        hdr10,
                        set_result,
                        state_result,
                        est_vram_mb = crate::streamline::est_vram_mb(est_vram_bytes),
                        min_width_or_height,
                        buffers = crate::host::buffers(),
                        refused,
                        one_frame,
                        "DLSS frame generation: showed one frame a present that long; switched off to be \
                         switched on again"
                    );
                } else {
                    FG_TOGGLES_SKIPPED_39.fetch_add(1, Relaxed);
                    // Refused (result 39), not bypassing: an off/on toggle
                    // frees nothing and stalls, so none is made. SL_STUCK
                    // was reset above and the tries counted, which bounds
                    // this line's cadence; DLSS-G is simply re-asked once
                    // the backoff is due and takes effect when 39 clears.
                    tracing::debug!(
                        presents = stuck,
                        tries,
                        set_result,
                        state_result,
                        "DLSS frame generation: showed one frame a present that long, but Streamline refused switch-on (result 39); not toggling off and on"
                    );
                }
            }
        }
        static LAST: Mutex<report::Window> = Mutex::new(report::Window::new());
        let details = report::enabled();
        // dlssg_state has already rejected empty states. A filled state
        // under result 39 still carries the actual count, including 4x.
        let reading = report::reading(details, status, presented);
        let summary = held(&LAST).observe(Instant::now(), reading);
        if let Some(summary) = summary {
            let (last_request, refused_offs, retried_after_off) = crate::streamline::option_stats();
            tracing::info!(
                status = format_args!("{status:#x}"),
                presented_each = presented,
                recent_samples = details.then_some(summary.total),
                recent_1x = details.then_some(summary.single),
                foreground_now = details.then(report::foreground).flatten(),
                most_generated = most,
                hudless = hudless.is_some(),
                est_vram_mb = crate::streamline::est_vram_mb(est_vram_bytes),
                min_width_or_height,
                set_result,
                state_result,
                last_request,
                refused_offs,
                retried_after_off,
                buffers = crate::host::buffers(),
                recovery = recovery_snapshot().text(),
                "DLSS frame generation: running"
            );
        }
    }
    false
}

/// The swap chain's buffers are about to be made again: nothing of ours
/// waits to be shown, and no list of ours that names a buffer still runs.
/// Returns whether the change may proceed: under
/// `LARP_SL_SETOPTIONS_STRICT` a refused switch-off (Streamline did not
/// answer `RESULT_OK`) keeps every piece of DLSS-G state and defers the
/// change to the next present, whose size/window check retries it
/// (larpcity/larp PR #6869). Switch off: the old proceed-anyway.
pub(crate) fn before_resize() -> bool {
    crate::streamline::clear_frame_token_cache();
    let fg_active = crate::streamline::active() && SL_EACH.load(Relaxed) != 0;
    if fg_active {
        // Off for the resize (DLSS-G presents on a thread of its own while
        // on); the next frame with inputs turns it on again.
        let off_ok = crate::streamline::dlssg(false, SL_EACH.load(Relaxed));
        if !resize_may_proceed(crate::streamline::setoptions_strict_enabled(), fg_active, off_ok) {
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Relaxed) {
                tracing::warn!("DLSS frame generation: switch-off for a resize was refused; the swap chain change is deferred and retried at the next present (said once; LARP_SL_SETOPTIONS_STRICT=0 restores continuing)");
            }
            return false;
        }
        if !off_ok && crate::streamline::rearm_release_enabled() && !crate::streamline::rearm_pending() {
            // This sends the releasing off now; a refused one is retried
            // on the next tagged frames, then on is sent (see rearm_step).
            crate::streamline::dlssg_rearm_off(SL_EACH.load(Relaxed));
            tracing::debug!("DLSS frame generation: switch-off for a resize was refused; a rearm cycle now retries it");
        } else if !off_ok {
            tracing::debug!("DLSS frame generation: switch-off for a resize was refused; continuing with the resize");
        }
    }
    // `LARP_SL_RESIZE_RESET`: stale one-frame accounting must not carry
    // over a resize, and the next tagged frame refreshes the stored
    // Streamline frame sizes (`crate::streamline::set_frame`). With the
    // rearm-release follow-up off, a failed resize off keeps today's
    // path: the counters are still cleared here. With it on, a failed
    // resize off arms the same pending rearm cycle, so the next tagged
    // frames retry the releasing off and then send on.
    let resize_reset_on = crate::streamline::resize_reset_enabled();
    let recovery = reset_on_resize(
        resize_reset_on,
        ResizeRecovery {
            stuck: SL_STUCK.load(Relaxed),
            tries: SL_TRIES.load(Relaxed),
            given_last: SL_GIVEN_LAST.load(Relaxed),
            has_timestamp: held(&SL_LAST_TAGGED).is_some(),
        },
    );
    if resize_reset_on {
        SL_STUCK.store(recovery.stuck, Relaxed);
        SL_TRIES.store(recovery.tries, Relaxed);
        SL_GIVEN_LAST.store(recovery.given_last, Relaxed);
        if !recovery.has_timestamp {
            *held(&SL_LAST_TAGGED) = None;
        }
        SL_RESIZE_RESETS.fetch_add(1, Relaxed);
    }
    if fg_active {
        *held(&SL_EARLIER) = None;
        *held(&SL_LAST_TAGGED) = None;
    }
    *held(&SL_WARPED) = None;
    if let Some(p) = held(&SL_SIDE).as_mut() {
        p.wait();
        p.warp_field = None;
        p.field_refused = false;
        p.warp_inputs = Default::default();
        p.inputs_refused = false;
        crate::framewarp::set_field_refused(false);
    }
    let mut presenting = held(&PRESENTING);
    let Some(p) = presenting.as_mut() else { return true };
    DROPPED.fetch_add(p.waiting.len() as u64, Relaxed);
    p.waiting.clear();
    p.break_cadence();
    p.anchor = None;
    p.anew = true;
    p.earlier = None;
    p.wait();
    true
}

/// Whether a successful frame's generation and first shown picture go
/// into one list and one present (`LARP_FG_ONE_LIST=1`; off unless exactly
/// `1`).
fn one_list() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_FG_ONE_LIST").is_ok_and(|v| v.trim() == "1"))
}

/// Whether the steps between shown pictures start when the card has made
/// the first generated one (`LARP_FG_PACE_MADE`, on unless `0`) or at the
/// title's present, as before.
fn pace_from_made() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_FG_PACE_MADE").map_or(true, |v| v.trim() != "0"))
}

/// Whether `LARP_SL_MIDFRAME_WAIT_BOUND` leaves the bounded armed anchor
/// wait on: unset, or anything but `0` / `off` / `false` (any case).
fn midframe_wait_bound_from(value: Option<&str>) -> bool {
    !value.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false"))
}

/// `LARP_SL_MIDFRAME_WAIT_BOUND` (default on; `0`/`off`/`false` restores
/// the plain anchor cap): when the pacer is armed on the first generated
/// picture (`pace_from_made` set the anchor), a fence that never signals
/// ends the wait at the longest of the plain cap, four title frame
/// intervals and 250 ms, instead of the plain cap alone. Adapted from
/// larpcity/larp issue #6879 and its `fix/refresh-midframe-wait` branch
/// (chrisohearn, 3f1a41e7; GPL-3.0-or-later): upstream's midframe pacer
/// waits unbounded while armed (`made || (!mid_armed && took >= most)`),
/// which this tree does not have - here the anchor exists only while
/// pacing-from-made is armed, so that is the armed case. The scheduled
/// pictures still shift by at most the plain cap, exactly as before.
/// While the bound is on, the earliest pending anchor is retained across
/// presents (in `catch_up` and at the per-present anchor set), so
/// continuing to present cannot restart the wait; generated waiting
/// pictures stay queued until it resolves.
fn midframe_wait_bound() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = midframe_wait_bound_from(std::env::var("LARP_SL_MIDFRAME_WAIT_BOUND").ok().as_deref());
        crate::said_switch(
            "LARP_SL_MIDFRAME_WAIT_BOUND",
            on,
            "frame generation: an armed anchor wait is bounded by four frame intervals / 250 ms",
        )
    })
}

/// The floor of the armed anchor wait (`LARP_SL_MIDFRAME_WAIT_BOUND`).
const MIDFRAME_WAIT_FLOOR: Duration = Duration::from_millis(250);

/// How long the pacer may wait for the first generated picture's fence:
/// the plain cap `most` unless pacing-from-made is armed and the bound
/// is on, when it is the longest of `most`, four frame intervals and
/// [`MIDFRAME_WAIT_FLOOR`]. `interval.saturating_mul(4)` saturates
/// instead of overflowing on a huge interval; a `Duration` has no
/// non-finite value to clamp.
fn anchor_wait_limit(interval: Duration, most: Duration, armed: bool, bound_on: bool) -> Duration {
    if armed && bound_on {
        interval.saturating_mul(4).max(most).max(MIDFRAME_WAIT_FLOOR)
    } else {
        most
    }
}

/// What one look at the anchor fence comes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AnchorWait {
    Made,
    Wait,
    TimedOut,
}

/// `made` always ends the wait, whenever it signals; otherwise the wait
/// ends at `limit`. A signal landing after the plain cap ends the wait
/// then, and superseded generated pictures are skipped and counted as
/// any late pictures are; a signal within the plain cap is timed
/// exactly as before.
fn anchor_wait_decision(made: bool, took: Duration, limit: Duration) -> AnchorWait {
    if made {
        AnchorWait::Made
    } else if took >= limit {
        AnchorWait::TimedOut
    } else {
        AnchorWait::Wait
    }
}

/// A timed-out anchor wait, as the fields said once per stall in the log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct AnchorStall {
    fence: u64,
    waited: Duration,
    bound: Duration,
}

/// The stall to report for this look, if it timed out unverified.
fn anchor_stall(fence: u64, made: bool, took: Duration, limit: Duration) -> Option<AnchorStall> {
    match anchor_wait_decision(made, took, limit) {
        AnchorWait::TimedOut => Some(AnchorStall { fence, waited: took, bound: limit }),
        AnchorWait::Made | AnchorWait::Wait => None,
    }
}

/// The anchor `catch_up` (run at every present) leaves behind: while the
/// bound is on, a pending anchor survives, so its age reaches the bound
/// under continuous presenting; off, it is cleared exactly as before.
fn anchor_after_catch_up(bound_on: bool, pending: Option<(u64, Instant)>) -> Option<(u64, Instant)> {
    if bound_on { pending } else { None }
}

/// The anchor a present leaves behind. Pacing-from-made off: none, as
/// before. Bound on: the earliest pending anchor is retained (fence
/// values are monotonic, so its completion is the first signal worth
/// waiting on) and a fresh one is set only when none is pending. Bound
/// off: the fresh anchor replaces any pending one, exactly as before.
fn anchor_at_present(
    bound_on: bool,
    pace_armed: bool,
    pending: Option<(u64, Instant)>,
    fresh: (u64, Instant),
) -> Option<(u64, Instant)> {
    if !pace_armed {
        None
    } else if bound_on {
        Some(pending.unwrap_or(fresh))
    } else {
        Some(fresh)
    }
}

/// Whether `catch_up` keeps generated waiting pictures queued while an
/// anchor wait is pending and bounded, instead of letting them go: the
/// pacer then shifts them at the resolution and `take_due` shows the
/// newest due one, counting the superseded ones.
fn catch_up_keeps_generated(bound_on: bool, anchor_pending: bool) -> bool {
    bound_on && anchor_pending
}

/// What a `catch_up` does with the pictures that still wait: the
/// generated ones retained for the pacer (while bounded and pending),
/// how many were let go, and how many of the title's own pictures it
/// shows now.
struct CatchUp {
    retained: VecDeque<(Instant, Shown)>,
    dropped: u64,
    kept: u64,
}

/// Splits one `catch_up`'s waiting pictures: `Kept` is shown now (never
/// retained - its texture is rewritten by the next frame), `Generated`
/// is retained only while `keep_generated`, else let go.
fn catch_up_split(waiting: VecDeque<(Instant, Shown)>, keep_generated: bool) -> CatchUp {
    let mut split = CatchUp { retained: VecDeque::new(), dropped: 0, kept: 0 };
    for (at, shown) in waiting {
        match shown {
            Shown::Generated(_) if keep_generated => split.retained.push_back((at, shown)),
            Shown::Generated(_) => split.dropped += 1,
            Shown::Kept => split.kept += 1,
        }
    }
    split
}

/// Whether the pacer thread runs at `THREAD_PRIORITY_HIGHEST`
/// (`LARP_FG_PACER_PRIORITY=1`, from LarpCeption `7c8c211`, GPL-3.0): it
/// shows the title's own picture at 2x (and every waiting one at more), and
/// at normal priority it queues behind the title's workers on the cores
/// they share, so a picture can reach the screen late. Unset or `0`: the
/// thread keeps the priority it started with, as before. Read once.
fn pacer_raised() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        parse_pacer_raised(std::env::var("LARP_FG_PACER_PRIORITY").ok().as_deref())
    })
}

fn parse_pacer_raised(value: Option<&str>) -> bool {
    value.is_some_and(|v| {
        matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "highest")
    })
}

/// The thread that shows the pictures that wait, each at its time.
fn pacer() {
    crate::host::frame_thread();
    if pacer_raised() {
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::Threading::{
                GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST,
            };
            // SAFETY: this thread's own pseudo-handle.
            let raised =
                unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) } != 0;
            tracing::info!(
                raised,
                "frame generation: the pacer thread asked for the highest priority \
                 (LARP_FG_PACER_PRIORITY=1)"
            );
        }
    }
    let Some(host) = crate::host::host() else { return };
    let mut presenting = held(&PRESENTING);
    let mut wake = None;
    loop {
        if let Some(p) = presenting.as_mut()
            && let crate::ngx_present::Boundary::Due(at) = p.boundary
        {
            if at > Instant::now() {
                // Never stall the render thread. A catch-up or resize can
                // invalidate the back buffer while we wait. Read it again.
                drop(presenting);
                crate::perf_flags::wait_until(at);
                presenting = held(&PRESENTING);
                continue;
            }
            p.boundary = crate::ngx_present::Boundary::Submitted(Instant::now());
            p.present(host, None);
        }
        // The first generated picture not yet made: once the card has made
        // it, the pictures that wait move by the time that took, so that
        // each follows the one before by a whole step. Looked at every half
        // millisecond; at most a quarter of the title's frame time is
        // added, so the title's own picture stays ahead of its next
        // present. While pacing-from-made is armed the wait itself may
        // run to the `LARP_SL_MIDFRAME_WAIT_BOUND` bound (the longest of
        // that quarter, four frame intervals and 250 ms) before the
        // same capped shift is applied.
        if let Some(p) = presenting.as_mut()
            && let Some((value, since)) = p.anchor
        {
            // SAFETY: our fence.
            let made = unsafe { p.fence.GetCompletedValue() } >= value;
            let took = since.elapsed();
            let most = p.interval / 4;
            let bound_on = midframe_wait_bound();
            let limit = anchor_wait_limit(p.interval, most, pace_from_made(), bound_on);
            if anchor_wait_decision(made, took, limit) != AnchorWait::Wait {
                p.anchor = None;
                if bound_on
                    && let Some(stall) = anchor_stall(value, made, took, limit)
                {
                    tracing::warn!(
                        fence = stall.fence,
                        waited = ?stall.waited,
                        bound = ?stall.bound,
                        "frame generation: timed out waiting for the first generated picture"
                    );
                }
                if made && direct_spacing(host) && !p.waiting.is_empty() {
                    // Anchor the remaining deadlines only after the first
                    // copy finishes. Credit any bounded overlap once.
                    let count = p.waiting.len() as u32;
                    let start = since + crate::ngx_present::group_anchor(
                        p.interval, count, took, p.boundary.submitted_after(since),
                    );
                    for (n, (at, _)) in p.waiting.iter_mut().enumerate() {
                        *at = start + crate::ngx_present::deadline(p.interval, count, n as u32);
                    }
                } else {
                    let shift = took.min(most);
                    for (at, _) in p.waiting.iter_mut() {
                        *at += shift;
                    }
                }
            } else if direct_spacing(host) {
                let fence = p.fence.clone();
                drop(presenting);
                wake.get_or_insert_with(crate::ngx_present::Wake::new).wait(&fence, value);
                presenting = held(&PRESENTING);
                continue;
            } else {
                presenting = WAITING
                    .wait_timeout(presenting, Duration::from_micros(500))
                    .unwrap_or_else(|e| e.into_inner())
                    .0;
                continue;
            }
        }
        let due = presenting.as_ref().and_then(|p| p.waiting.front().map(|(at, _)| *at));
        presenting = match due {
            None => WAITING.wait(presenting).unwrap_or_else(|e| e.into_inner()),
            Some(at) => {
                let now = Instant::now();
                if at > now && direct_spacing(host) {
                    // Neither the sleep nor its short yield tail holds the
                    // lock. Recheck the queue on wake after a resize or reset.
                    drop(presenting);
                    crate::perf_flags::wait_until(at.min(now + Duration::from_millis(11)));
                    held(&PRESENTING)
                } else if at > now {
                    WAITING.wait_timeout(presenting, at - now).unwrap_or_else(|e| e.into_inner()).0
                } else {
                    if let Some(p) = presenting.as_mut()
                        && let Some((shown, skipped)) = take_due(&mut p.waiting, now)
                    {
                        if skipped != 0 { DROPPED.fetch_add(skipped, Relaxed); }
                        let _zone = larp_tracy::zone!("frame generation: show a waiting picture");
                        p.show(host, shown, None);
                        if p.waiting.is_empty() && direct_spacing(host) {
                            GROUP_SHOWN.notify_one();
                        }
                    }
                    presenting
                }
            }
        };
    }
}

/// The report's line (diagnostics builds): what was counted since the last;
/// none for a stretch it was off all through.
#[cfg(feature = "diagnostics")]
pub(crate) fn report(frames: f64) {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let seconds = held(&LAST).replace(Instant::now()).map_or(0.0, |last| last.elapsed().as_secs_f64());
    if generated_each() == 0 && TITLE_FRAMES.load(Relaxed) == 0 {
        return;
    }
    let take = |v: &AtomicU64| v.swap(0, Relaxed) as f64;
    let per_second = |v: f64| if seconds > 0.0 { v / seconds } else { 0.0 };
    let [dlss, fsr, mvfg] = [Generator::Dlss, Generator::Fsr, Generator::Mvfg].map(|g| g.index());
    let (presented, title) = (take(&PRESENTED), take(&TITLE_FRAMES));
    tracing::debug!(
        "  frame generation {}: per second {:.1} frames generated by DLSS, {:.1} by FSR and {:.1} by MVFG, {:.1} presented by \
         it, {:.1} of the title's frames; per frame of the title {:.2} input copies, {:.2} presented as they are \
         for no submitted dispatch, {:.2} for no camera, {:.2} read back at once, {:.2} failed with DLSS, \
         {:.2} with FSR and {:.2} with MVFG (generation, feature or list), {:.2} resets, {:.2} of its own pictures shown late (the \
         next frame was there), {:.2} generated pictures let go; {} inputs of lists never submitted; since the \
         start {} FSR contexts made, {} input copy pairs",
        match (running(), generated_each()) {
            (Some(generator), n) if n != 0 => format!("{} {}x", generator.name(), n + 1),
            _ => "off".to_owned(),
        },
        per_second(take(&GENERATED[dlss])),
        per_second(take(&GENERATED[fsr])),
        per_second(take(&GENERATED[mvfg])),
        per_second(presented),
        per_second(title),
        take(&COPIED) / frames,
        take(&NO_INPUTS) / frames,
        take(&NO_CAMERA) / frames,
        take(&STEPPED_ASIDE) / frames,
        take(&FAILED[dlss]) / frames,
        take(&FAILED[fsr]) / frames,
        take(&FAILED[mvfg]) / frames,
        take(&RESETS) / frames,
        take(&LATE) / frames,
        take(&DROPPED) / frames,
        UNSUBMITTED.swap(0, Relaxed),
        FEATURES.load(Relaxed),
        COPIES_MADE.load(Relaxed),
    );
}

fn picture_extent_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::portswitch::env_on("LARP_SL_PICTURE_EXTENT"))
}

/// Where the picture is in a back buffer of `size`: the part `bars` (the
/// window's aspect viewport, [`crate::planes::aspect_viewport`]) covers, or
/// all of it where there are no bars. Told to Streamline as the back
/// buffer's extent so DLSS-G lays depth and motion vectors over the picture
/// and not over the bars (`LARP_SL_PICTURE_EXTENT`, on).
fn picture_in(bars: Option<windows::Win32::Graphics::Direct3D12::D3D12_VIEWPORT>, size: [u32; 2]) -> crate::streamline::Extent {
    let Some(v) = bars else {
        return crate::streamline::Extent { top: 0, left: 0, width: size[0], height: size[1] };
    };
    // The pixels whose centres are inside the viewport.
    let edge = |x: f32| (x - 0.5).ceil().max(0.0) as u32;
    let (left, top) = (edge(v.TopLeftX), edge(v.TopLeftY));
    crate::streamline::Extent {
        top,
        left,
        width: edge(v.TopLeftX + v.Width).saturating_sub(left),
        height: edge(v.TopLeftY + v.Height).saturating_sub(top),
    }
}

#[cfg(test)]
mod picture_extent_tests {
    use super::*;

    use windows::Win32::Graphics::Direct3D12::D3D12_VIEWPORT;

    fn vp(x: f32, y: f32, w: f32, h: f32) -> D3D12_VIEWPORT {
        D3D12_VIEWPORT { TopLeftX: x, TopLeftY: y, Width: w, Height: h, MinDepth: 0.0, MaxDepth: 1.0 }
    }

    #[test]
    fn a_barred_picture_is_its_part_of_the_back_buffer() {
        let w = 2560.0 * (2560.0 / 1440.0) / (3440.0 / 1440.0);
        let e = picture_in(Some(vp((2560.0 - w) / 2.0, 0.0, w, 1440.0)), [2560, 1440]);
        assert_eq!((e.top, e.height), (0, 1440));
        assert!(e.width == 1905 || e.width == 1906);
        assert!(e.left.abs_diff(2560 - e.left - e.width) <= 1);
        let e = picture_in(Some(vp(0.0, 72.0, 2560.0, 1296.0)), [2560, 1440]);
        assert_eq!((e.top, e.left, e.width, e.height), (72, 0, 2560, 1296));
    }

    #[test]
    fn no_bars_is_the_whole_buffer() {
        let e = picture_in(None, [5120, 1440]);
        assert_eq!((e.top, e.left, e.width, e.height), (0, 0, 5120, 1440));
        let e = picture_in(Some(vp(0.0, 0.0, 5120.0, 1440.0)), [5120, 1440]);
        assert_eq!((e.top, e.left, e.width, e.height), (0, 0, 5120, 1440));
    }

    #[test]
    fn a_barred_hudless_tag_gets_the_same_picture_rectangle_as_the_back_buffer() {
        // Streamline HUD-less uses `picture` too: with bars it is a strict
        // sub-rectangle (letterbox/pillarbox), without bars the whole window.
        let barred = picture_in(Some(vp(0.0, 72.0, 2560.0, 1296.0)), [2560, 1440]);
        assert_eq!((barred.top, barred.left, barred.width, barred.height), (72, 0, 2560, 1296));
        let none = picture_in(None, [2560, 1440]);
        assert_eq!((none.top, none.left, none.width, none.height), (0, 0, 2560, 1440));
        // Source pin: the HUD-less tag uses the same rectangle variable as the
        // back-buffer tag and no longer `extent(window[0], window[1])`.
        let source = include_str!("dlssfg.rs");
        assert!(source.contains("extent: picture,"));
        assert!(!source.contains(concat!("extent: extent(window[0], window[", "1])")));
    }
}

#[cfg(test)]
mod stuck_why_tests {
    use super::*;
    use crate::fgresume::{OUT_OF_VRAM, Why};

    #[test]
    fn generating_presents_have_no_stuck_reason() {
        assert_eq!(stuck_why(0, 2, 0, 0), None);
        assert_eq!(stuck_why(OUT_OF_VRAM, 4, 10, 0), None);
    }

    #[test]
    fn the_dominant_reason_is_the_stuck_reason() {
        assert_eq!(stuck_why(OUT_OF_VRAM, 1, 247, 0), Some(Why::Refused(OUT_OF_VRAM)));
        assert_eq!(stuck_why(5, 1, 10, 3), Some(Why::Refused(5)));
        assert_eq!(stuck_why(0, 1, 0, 10), Some(Why::OneFrame));
        assert_eq!(stuck_why(0, 1, 3, 10), Some(Why::OneFrame));
    }

    #[test]
    fn a_refusal_is_not_toggled_but_a_bypass_is() {
        // Backoff on: only 39 with under two presented a present refuses the toggle.
        assert!(!should_toggle(OUT_OF_VRAM, 1, true));
        assert!(!should_toggle(OUT_OF_VRAM, 0, true));
        assert!(should_toggle(OUT_OF_VRAM, 2, true));
        assert!(should_toggle(OUT_OF_VRAM, 4, true));
        assert!(should_toggle(0, 1, true));
        assert!(should_toggle(5, 1, true));
        // Backoff off (LARP_SL_39_BACKOFF=0): today's always-toggle.
        assert!(should_toggle(OUT_OF_VRAM, 1, false));
    }

    #[test]
    fn the_fast_stall_watchdog_retries_at_90_presents_three_times() {
        assert_eq!(stall_recovery(true), (90, 3));
        assert_eq!(stall_recovery(false), (600, 1));
        assert_eq!(stall_wait(0, true), 90);
        assert_eq!(stall_wait(1, true), 90);
        assert_eq!(stall_wait(2, true), 90);
        assert_eq!(stall_wait(3, true), 6000, "after the fast tries, the old slow retry");
        assert_eq!(stall_wait(0, false), 600);
        assert_eq!(stall_wait(1, false), 6000);
        for off in ["0", "off", " OFF ", "false", "no", "No"] {
            assert!(!stall_restart_from(Some(off)), "{off:?} stays off");
        }
        for on in [None, Some(""), Some("1"), Some("on"), Some("true"), Some("yes"), Some("junk")] {
            assert!(stall_restart_from(on), "{on:?} is on");
        }
    }

    #[test]
    fn a_tagged_gap_over_100ms_resets_only_when_resume_reset_is_on() {
        use std::time::Duration;
        // Off: exactly the old rule (title reset, or no earlier frame); a
        // long gap alone changes nothing.
        assert!(!resume_reset(false, false, false, Some(Duration::from_millis(101))));
        assert!(!resume_reset(false, false, false, Some(Duration::from_secs(5))));
        assert!(resume_reset(false, true, false, None));
        assert!(resume_reset(false, false, true, None));
        // On: 99 ms and exactly 100 ms keep continuity, 101 ms resets.
        assert!(!resume_reset(true, false, false, Some(Duration::from_millis(99))));
        assert!(!resume_reset(true, false, false, Some(Duration::from_millis(100))));
        assert!(resume_reset(true, false, false, Some(Duration::from_millis(101))));
        // On: no earlier frame (e.g. after a rejected switch-on cleared
        // it) and a title reset still reset, and no timestamp alone does not.
        assert!(resume_reset(true, true, false, None));
        assert!(resume_reset(true, false, true, None));
        assert!(!resume_reset(true, false, false, None));
    }

    #[test]
    fn a_rejected_switch_on_clears_continuity_only_when_resume_reset_is_on() {
        // Accepted: the earlier frame and timestamp are kept (the next
        // present measures its gap from this one).
        assert!(keeps_earlier_after_on(true, true));
        // Rejected or backed off: cleared, so the next present resets.
        assert!(!keeps_earlier_after_on(true, false));
        // Off: the old unconditional keep, accepted or not.
        assert!(keeps_earlier_after_on(false, true));
        assert!(keeps_earlier_after_on(false, false));
    }

    #[test]
    fn the_fg_off_hold_counts_down_present_by_present() {
        let mut left = fg_off_hold_arm(true);
        for expected in [SL_OFF_HOLD - 1, SL_OFF_HOLD - 2, 0] {
            let (next, held_off) = fg_off_hold_step(left, true);
            assert!(held_off);
            assert_eq!(next, expected);
            left = next;
        }
        assert_eq!(fg_off_hold_step(left, true), (0, false));
        assert_eq!(fg_off_hold_arm(false), 0);
        assert_eq!(fg_off_hold_step(2, false), (2, false));
        assert!(fg_off_hold_from(None));
        assert!(fg_off_hold_from(Some("1")));
        assert!(fg_off_hold_from(Some("anything else")));
        assert!(!fg_off_hold_from(Some("0")));
        assert!(!fg_off_hold_from(Some(" OFF ")));
        assert!(!fg_off_hold_from(Some("false")));
        assert!(!fg_off_hold_from(Some("no")));
    }

    #[test]
    fn recorder_from_before_shutdown_cannot_refill_either_queue_after_restart() {
        use std::sync::Mutex;
        let epoch = AtomicU64::new(7);
        let pool = Mutex::new(Some(Arc::new(1)));
        let pending = Mutex::new(Vec::new());
        let captured = epoch.load(Relaxed);
        {
            let mut queue = held(&pending);
            epoch.fetch_add(1, std::sync::atomic::Ordering::Release);
            queue.clear();
        }
        assert!(super::current_inputs(&pool, &epoch, captured).is_none());
        assert!(super::current_inputs(&pending, &epoch, captured).is_none());
        super::current_inputs(&pending, &epoch, 8).unwrap().push(2);
        assert_eq!(*pending.lock().unwrap(), [2]);
    }

    #[test]
    fn stopped_generation_reaps_before_trimming_and_retries_held_copies() {
        use std::sync::Mutex;
        let pending = AtomicBool::new(true);
        let recording = Arc::new(1);
        let mut tagged = Some(recording.clone());
        let pool = Mutex::new(Some(recording.clone()));

        // Still reaping, and the list still holds the pair: nothing trimmed.
        super::cleanup_stopped(&pending, &pool, || true, false);
        assert!(pending.load(Relaxed));
        assert!(pool.lock().unwrap().is_some());
        // Reaped, but the recording presenting side still holds it: retry.
        super::cleanup_stopped(
            &pending,
            &pool,
            || {
                tagged.take();
                false
            },
            false,
        );
        assert!(pending.load(Relaxed));
        assert!(pool.lock().unwrap().is_some());
        // A busy pool lock retries next present instead of waiting.
        drop(recording);
        let pool_lock = pool.lock().unwrap();
        super::cleanup_stopped(&pending, &pool, || false, false);
        assert_eq!(pool_lock.as_ref().map(Arc::strong_count), Some(1));
        drop(pool_lock);
        super::cleanup_stopped(&pending, &pool, || false, false);
        assert!(pool.lock().unwrap().is_none());
        // Nothing pending: the reap closure is not even called.
        super::cleanup_stopped(&pending, &pool, || panic!(), false);
    }

    #[test]
    fn shared_inputs_do_not_prevent_stopped_lists_from_retiring() {
        let pending = AtomicBool::new(true);
        let pool = Mutex::new(Some(Arc::new(7)));
        super::cleanup_stopped(&pending, &pool, || true, true);
        assert!(pending.load(Relaxed));
        super::cleanup_stopped(&pending, &pool, || false, true);
        assert!(!pending.load(Relaxed));
        assert_eq!(pool.lock().unwrap().as_ref().map(|pair| **pair), Some(7));
    }

    #[test]
    fn shared_capture_between_presents_still_needs_cleanup() {
        let seen = AtomicBool::new(false);
        assert!(super::note_shared(&seen, true));
        let shared = super::note_shared(&seen, false);
        assert!(!shared && seen.load(Relaxed));
    }

    #[test]
    fn fg_off_cleanup_parses_like_the_other_fg_switches() {
        assert!(fg_off_cleanup_from(None));
        assert!(fg_off_cleanup_from(Some("1")));
        assert!(fg_off_cleanup_from(Some("anything else")));
        assert!(!fg_off_cleanup_from(Some("0")));
        assert!(!fg_off_cleanup_from(Some(" OFF ")));
        assert!(!fg_off_cleanup_from(Some("false")));
        assert!(!fg_off_cleanup_from(Some("no")));
    }


    #[test]
    fn a_resize_clears_stale_recovery_only_when_resize_reset_is_on() {
        let stale = ResizeRecovery { stuck: 599, tries: 1, given_last: true, has_timestamp: true };
        assert_eq!(
            reset_on_resize(true, stale),
            ResizeRecovery { stuck: 0, tries: 0, given_last: false, has_timestamp: false }
        );
        // Off: the old carryover, untouched.
        assert_eq!(reset_on_resize(false, stale), stale);
    }

    #[test]
    fn a_refused_resize_off_defers_only_under_strict() {
        // Strict: active generation with a refused off defers the change.
        assert!(!resize_may_proceed(true, true, false));
        // Strict: an accepted off, or no active generation, proceeds.
        assert!(resize_may_proceed(true, true, true));
        assert!(resize_may_proceed(true, false, false));
        assert!(resize_may_proceed(true, false, true));
        // Off: the old proceed-anyway, whatever the off answered.
        assert!(resize_may_proceed(false, true, false));
        assert!(resize_may_proceed(false, true, true));
        assert!(resize_may_proceed(false, false, false));
    }

    #[test]
    fn the_recovery_snapshot_names_every_counter() {
        let text = RecoverySnapshot {
            backoff_suppressed: 12,
            set_options_calls: 34,
            toggles: 2,
            toggles_skipped_39: 3,
            resume_resets: 40,
            gap_resets: 5,
            rejected_on_clears: 6,
            resize_resets: 1,
            rearm_armed: 2,
            rearm_off_ok: 3,
            rearm_on_ok: 4,
            rearm_pending_now: 1,
        }
        .text();
        assert_eq!(
            text,
            "backoff_suppressed=12 set_calls=34 toggles=2 skips39=3 resume_resets=40 gap_resets=5 rejected_clears=6 resize_resets=1 rearm_armed=2 rearm_off_ok=3 rearm_on_ok=4 rearm_pending=1"
        );
    }

    #[test]
    fn a_tie_follows_the_last_result() {
        assert_eq!(stuck_why(OUT_OF_VRAM, 1, 5, 5), Some(Why::Refused(OUT_OF_VRAM)));
        assert_eq!(stuck_why(OUT_OF_VRAM, 1, 0, 0), Some(Why::Refused(OUT_OF_VRAM)));
        assert_eq!(stuck_why(0, 1, 0, 0), Some(Why::OneFrame));
        // Refused counts with a clean last result claim no result.
        assert_eq!(stuck_why(0, 1, 10, 0), Some(Why::OneFrame));
    }
}

#[cfg(test)]
mod midframe_wait_tests {
    use super::{
        AnchorStall, AnchorWait, Duration, Instant, Shown, VecDeque, anchor_after_catch_up,
        anchor_at_present, anchor_stall, anchor_wait_decision, anchor_wait_limit, catch_up_keeps_generated,
        catch_up_split, kept_at_reset, midframe_wait_bound_from, take_due,
    };

    #[test]
    fn a_reset_shows_the_titles_picture_unless_switched_off() {
        assert!(kept_at_reset(true, true));
        assert!(!kept_at_reset(false, true));
        assert!(!kept_at_reset(true, false));
        assert!(!kept_at_reset(false, false));
    }

    #[test]
    fn an_armed_never_signalling_wait_is_bounded() {
        let interval = Duration::from_micros(33_333);
        let most = interval / 4;
        let limit = anchor_wait_limit(interval, most, true, true);
        assert_eq!(limit, Duration::from_millis(250));
        assert!(limit > most);
        assert_eq!(
            anchor_wait_decision(false, limit - Duration::from_millis(1), limit),
            AnchorWait::Wait
        );
        assert_eq!(anchor_wait_decision(false, limit, limit), AnchorWait::TimedOut);
        assert_eq!(anchor_wait_decision(false, limit * 2, limit), AnchorWait::TimedOut);
    }

    #[test]
    fn an_armed_wait_that_signals_early_returns_made() {
        let limit = Duration::from_millis(250);
        assert_eq!(anchor_wait_decision(true, Duration::ZERO, limit), AnchorWait::Made);
        assert_eq!(anchor_wait_decision(true, Duration::from_millis(1), limit), AnchorWait::Made);
        // Made wins whenever it lands, even past the bound: no behaviour
        // change on the made path.
        assert_eq!(anchor_wait_decision(true, limit * 10, limit), AnchorWait::Made);
    }

    #[test]
    fn a_not_armed_wait_keeps_the_plain_cap() {
        let interval = Duration::from_micros(33_333);
        let most = interval / 4;
        assert_eq!(anchor_wait_limit(interval, most, false, true), most);
        assert_eq!(anchor_wait_decision(false, most, most), AnchorWait::TimedOut);
    }

    #[test]
    fn the_switch_off_restores_the_plain_cap_and_parses() {
        assert!(midframe_wait_bound_from(None));
        assert!(midframe_wait_bound_from(Some("1")));
        assert!(midframe_wait_bound_from(Some("on")));
        for off in ["0", "off", "OFF", " false ", " False"] {
            assert!(!midframe_wait_bound_from(Some(off)), "{off:?}");
        }
        let interval = Duration::from_micros(33_333);
        let most = interval / 4;
        assert_eq!(anchor_wait_limit(interval, most, true, false), most);
        assert_eq!(anchor_wait_limit(interval, most, false, false), most);
    }

    #[test]
    fn unusual_intervals_clamp_without_overflow() {
        // Zero interval: the 250 ms floor alone bounds the armed wait.
        assert_eq!(
            anchor_wait_limit(Duration::ZERO, Duration::ZERO, true, true),
            Duration::from_millis(250)
        );
        // Four frame intervals wins over the floor and over the cap.
        assert_eq!(
            anchor_wait_limit(Duration::from_millis(100), Duration::from_millis(45), true, true),
            Duration::from_millis(400)
        );
        // A plain cap above both wins over both, as upstream.
        assert_eq!(
            anchor_wait_limit(Duration::from_millis(33), Duration::from_millis(500), true, true),
            Duration::from_millis(500)
        );
        // Huge interval: saturating multiplication, no overflow panic.
        // A Duration has no non-finite (inf/NaN) value to clamp.
        assert_eq!(
            anchor_wait_limit(Duration::MAX, Duration::from_secs(500), true, true),
            Duration::MAX
        );
    }

    #[test]
    fn a_stall_reports_fence_waited_and_bound_once_on_timeout() {
        let limit = Duration::from_millis(250);
        assert_eq!(
            anchor_stall(7, false, Duration::from_millis(260), limit),
            Some(AnchorStall { fence: 7, waited: Duration::from_millis(260), bound: limit })
        );
        assert_eq!(anchor_stall(7, true, Duration::from_millis(260), limit), None);
        assert_eq!(anchor_stall(7, false, Duration::from_millis(10), limit), None);
    }

    #[test]
    fn continuous_presenting_keeps_the_earliest_anchor_until_the_bound() {
        // Regression (adv-fgwait): catch_up at every present plus a fresh
        // anchor per present reset the stall clock, so the bound could
        // never fire while presenting continued. With the bound on, the
        // earliest pending anchor must survive every intervening present
        // until its age reaches the limit, and then time out once.
        let t0 = Instant::now();
        let interval = Duration::from_millis(33);
        let limit = anchor_wait_limit(interval, interval / 4, true, true);
        assert_eq!(limit, Duration::from_millis(250));
        let mut pending = anchor_at_present(true, true, None, (41, t0));
        for i in 1..=8u32 {
            let now = t0 + interval * i;
            // The next present runs catch_up first, then sets its anchor.
            pending = anchor_after_catch_up(true, pending);
            pending = anchor_at_present(true, true, pending, (41 + u64::from(i), now));
            assert_eq!(pending, Some((41, t0)), "present {i} must not refresh the pending anchor");
            let took = now.duration_since(t0);
            let want = if took < limit { AnchorWait::Wait } else { AnchorWait::TimedOut };
            assert_eq!(anchor_wait_decision(false, took, limit), want, "present {i}");
        }
        let took = interval * 8;
        assert_eq!(
            anchor_stall(41, false, took, limit),
            Some(AnchorStall { fence: 41, waited: took, bound: limit })
        );
    }

    #[test]
    fn switch_off_clears_and_refreshes_the_anchor_as_before() {
        let t0 = Instant::now();
        let fresh = (43, t0 + Duration::from_millis(33));
        // catch_up: bound on retains a pending anchor, off clears it.
        assert_eq!(anchor_after_catch_up(true, Some((41, t0))), Some((41, t0)));
        assert_eq!(anchor_after_catch_up(true, None), None);
        assert_eq!(anchor_after_catch_up(false, Some((41, t0))), None);
        // Present: bound on retains the earliest pending anchor, takes
        // the fresh one only when none is pending; bound off always
        // takes the fresh one; pacing-from-made off takes none.
        assert_eq!(anchor_at_present(true, true, Some((41, t0)), fresh), Some((41, t0)));
        assert_eq!(anchor_at_present(true, true, None, fresh), Some(fresh));
        assert_eq!(anchor_at_present(false, true, Some((41, t0)), fresh), Some(fresh));
        assert_eq!(anchor_at_present(true, false, Some((41, t0)), fresh), None);
        assert_eq!(anchor_at_present(false, false, None, fresh), None);
    }

    #[test]
    fn catch_up_retains_generated_pictures_while_the_bound_wait_is_pending() {
        assert!(catch_up_keeps_generated(true, true));
        assert!(!catch_up_keeps_generated(true, false));
        assert!(!catch_up_keeps_generated(false, true));
        assert!(!catch_up_keeps_generated(false, false));

        let t0 = Instant::now();
        let batch = || {
            VecDeque::from([
                (t0 + Duration::from_millis(8), Shown::Generated(1)),
                (t0 + Duration::from_millis(16), Shown::Generated(2)),
                (t0 + Duration::from_millis(24), Shown::Kept),
            ])
        };
        let kept = catch_up_split(batch(), true);
        assert_eq!((kept.kept, kept.dropped, kept.retained.len()), (1, 0, 2));
        let dropped = catch_up_split(batch(), false);
        assert_eq!((dropped.kept, dropped.dropped, dropped.retained.len()), (1, 2, 0));

        // Across repeated presents the retained generated pictures stay
        // queued (the title's own picture is shown each time) until the
        // bound resolves; take_due then shows the newest due one and
        // counts every superseded one, instead of catch_up silently
        // letting them all go before the bound.
        let interval = Duration::from_millis(33);
        let mut queue = VecDeque::new();
        let mut dropped_by_catch_up = 0u64;
        for present in 0..3u32 {
            let base = t0 + interval * present;
            queue.push_back((base + Duration::from_millis(8), Shown::Generated(1)));
            queue.push_back((base + Duration::from_millis(16), Shown::Generated(2)));
            queue.push_back((base + Duration::from_millis(24), Shown::Kept));
            let split = catch_up_split(std::mem::take(&mut queue), true);
            dropped_by_catch_up += split.dropped;
            assert_eq!(split.kept, 1, "present {present} shows its kept picture");
            queue = split.retained;
        }
        assert_eq!(dropped_by_catch_up, 0);
        assert_eq!(queue.len(), 6);
        let Some((shown, skipped)) = take_due(&mut queue, t0 + Duration::from_millis(250)) else {
            panic!("a due generated picture");
        };
        assert!(shown == Shown::Generated(2));
        assert_eq!(skipped, 5);
    }
}

#[cfg(test)]
mod f9_accounting_tests {
    use super::{f9_accepted_from, generator_effective_for, shown_extra};

    #[test]
    fn shown_extra_requires_an_accepted_base_present() {
        assert_eq!(shown_extra(true, 0, 2), 1);
        assert_eq!(shown_extra(true, 0, 1), 0);
        assert_eq!(shown_extra(true, 0, 4), 3);
        // A non-zero DLSS-G status or an occluded/failed base Present must
        // never fabricate generated frames on F9.
        assert_eq!(shown_extra(false, 0, 2), 0);
        assert_eq!(shown_extra(false, 0, 4), 0);
        assert_eq!(shown_extra(true, 1, 4), 0);
    }

    #[test]
    fn f9_accepted_switch_defaults_on_and_turns_off_only_explicitly() {
        for on in [None, Some(""), Some("1"), Some("on"), Some("true"), Some("junk")] {
            assert!(f9_accepted_from(on), "{on:?}");
        }
        for off in ["0", "off", " OFF ", " 0 "] {
            assert!(!f9_accepted_from(Some(off)), "{off:?}");
        }
    }

    #[test]
    fn generator_effective_follows_running_or_available_with_upscaler() {
        assert!(!generator_effective_for(false, 0, false));
        assert!(!generator_effective_for(false, 0, true));
        assert!(!generator_effective_for(false, 2, false));
        assert!(generator_effective_for(false, 2, true));
        assert!(generator_effective_for(true, 0, false));
        assert!(generator_effective_for(true, 0, true));
    }
}
