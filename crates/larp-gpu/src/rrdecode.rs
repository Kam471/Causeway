//! The decode pass of DLSS Ray Reconstruction's guides (`crate::gbuffer`):
//! the title's G-buffer holds its albedo as sRGB, its normal as 24-bit
//! octahedral bytes beside smoothness, and its specular albedo encoded; ray
//! reconstruction takes linear albedo (no sRGB formats), world normals in
//! `[-1, 1]` with roughness in their alpha (packed) and linear specular
//! albedo. A compute shader of ours, recorded on the host list just before
//! the evaluation, writes the three into textures of ours (RGBA16F, the
//! G-buffer's size), which are handed over in place of the targets. Ported
//! from DropItLikeItsHot (`dilih-gpu` `streamline/rr_decode.rs`), the albedo
//! copy added.
//!
//! Three opt-in experiments sit on top of this decode, all off by default
//! (the decode above, byte for byte, is what runs then):
//!
//! - 'LARP_RR_SPEC_ALBEDO=envbrdf' hands over the pre-integrated environment
//!   BRDF of (F0, roughness, N.V) -- Karis's analytic fit -- instead of the
//!   bare F0 (from OP-lite aac3f7b; unset/'f0' is the old bare F0).
//! - 'LARP_RR_REACTIVE_MASK=1' also writes a reactive-mask guide from the
//!   upscaler's colour, saturate((luma - 4) / 12) * 0.85, handed over as
//!   'DLSS.Input.Bias.Current.Color.Mask' (from Vodka 08aa0a4's car-glass fix).
//! - 'LARP_RR_MOIRE_FIX=1' keeps the signed N.V and clamps
//!   saturate(abs(NoV)) only inside the environment BRDF, so back-facing
//!   normals do not collapse to grazing angles (from Vodka 8c65543, PR #242).
//!   It only changes anything together with 'envbrdf' above.
//!
//! The math is here twice: in the shader, and in Rust (test only) to check
//! it against the title's encoding as its pixel shaders do it. Keep the two
//! alike.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::s;

/// A side of the square of pixels a thread group decodes.
const GROUP: u32 = 8;
/// Descriptor heaps in turn: one per evaluation, none rewritten while a
/// frame in flight may still read it.
const HEAPS: usize = 16;
/// Views in a heap: the four inputs (the colour last, for the reactive
/// mask), then the four outputs.
const VIEWS: u32 = 8;
/// Root constants: the size, the specular albedo's form, the experiment
/// flags, then the camera (see 'constants').
const WORDS: u32 = 16;
/// The reactive mask's format (one unorm channel per pixel).
const REACTIVE_FORMAT: DXGI_FORMAT = DXGI_FORMAT_R8_UNORM;

/// The state the outputs are in between passes and when handed over.
const READ: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATES(
    D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE.0 | D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE.0,
);

const ROOT: &str = "RootConstants(num32BitConstants=16, b0), DescriptorTable(SRV(t0, numDescriptors=4), UAV(u0, numDescriptors=4))";

const SOURCE: &str = r#"
cbuffer Constants : register(b0)
{
    uint width;
    uint height;
    // 0: the decoded F0 (the old bare decode); 1: the environment BRDF.
    uint spec_envbrdf;
    // Bit 0: write the reactive mask. Bit 1: the moire fix's signed N.V.
    uint flags;
    // The camera's right, up and back axes in the world (it looks down
    // minus back); in w, 1 / the projection's x and y scales.
    float4 cam_right;
    float4 cam_up;
    float4 cam_back;
};
Texture2D<float4> albedo_in : register(t0);
Texture2D<float4> normals_in : register(t1);
Texture2D<float4> specular_in : register(t2);
Texture2D<float4> color_in : register(t3);
RWTexture2D<float4> albedo_out : register(u0);
RWTexture2D<float4> normal_roughness_out : register(u1);
RWTexture2D<float4> specular_out : register(u2);
RWTexture2D<unorm float> reactive_out : register(u3);

// The title's 24-bit octahedral normal: green, blue, alpha bytes; 12 bits
// of u, then 12 of v, low byte first.
float3 oct24(float4 t)
{
    uint3 b = (uint3)round(saturate(t.yzw) * 255.0);
    uint u = b.x | ((b.y & 15u) << 8);
    uint v = (b.y >> 4) | (b.z << 4);
    float2 e = float2(u, v) * (2.0 / 4095.0) - 1.0;
    float3 n = float3(e, 1.0 - abs(e.x) - abs(e.y));
    float f = saturate(-n.z);
    n.x += n.x >= 0.0 ? -f : f;
    n.y += n.y >= 0.0 ? -f : f;
    return normalize(n);
}

// Karis's analytic fit of the pre-integrated environment BRDF (perceptual
// roughness), clamped to [0, 1]. The caller hands it N.V already clamped
// the way the moire fix asks (or not).
float3 env_brdf(float3 f0, float roughness, float nov)
{
    const float4 c0 = float4(-1.0, -0.0275, -0.572, 0.022);
    const float4 c1 = float4(1.0, 0.0425, 1.04, -0.04);
    float4 r = roughness * c0 + c1;
    float a004 = min(r.x * r.x, exp2(-9.28 * nov)) * r.x + r.y;
    float2 ab = float2(-1.04, 1.04) * a004 + r.zw;
    return saturate(f0 * ab.x + ab.y);
}

// The reactive mask from the upscaler's colour (Vodka 08aa0a4): bright
// pixels (sunlit paint, glass highlights) ask ray reconstruction to trust
// the current colour there over its history.
float reactive_mask(float3 c)
{
    float3 safe = all(isfinite(c)) ? max(c, 0.0) : float3(0.0, 0.0, 0.0);
    float luma = dot(safe, float3(0.2126, 0.7152, 0.0722));
    return saturate((luma - 4.0) / 12.0) * 0.85;
}

[RootSignature(LARP_RR_ROOT)]
[numthreads(8, 8, 1)]
void larp_rr_decode(uint3 id : SV_DispatchThreadID)
{
    if (id.x >= width || id.y >= height)
        return;
    albedo_out[id.xy] = float4(albedo_in[id.xy].rgb, 1.0);
    float4 t = normals_in[id.xy];
    // Red holds smoothness.
    float3 n = oct24(t);
    float roughness = saturate(1.0 - t.x);
    normal_roughness_out[id.xy] = float4(n, roughness);
    if ((flags & 1u) != 0u)
        reactive_out[id.xy] = reactive_mask(color_in[id.xy].rgb);
    float3 s = saturate(specular_in[id.xy].rgb);
    float3 a = 1.0 - s * s;
    float3 spec = 1.0 - a * a;
    if (spec_envbrdf != 0u)
    {
        // The pixel's centre in clip space (y up), then the direction from
        // it to the camera: in view space (-x / sx, -y / sy, 1) for any
        // depth, turned into the world by the camera's axes. The signed
        // N.V (Vodka 8c65543); clamped here, at the BRDF's door: with the
        // moire fix as saturate(abs(NoV)), without it the old saturate.
        float2 ndc = float2((id.x + 0.5) / width * 2.0 - 1.0, 1.0 - (id.y + 0.5) / height * 2.0);
        float3 v = normalize(cam_back.xyz - (ndc.x * cam_right.w) * cam_right.xyz - (ndc.y * cam_up.w) * cam_up.xyz);
        float signed_nov = dot(n, v);
        float nov = (flags & 2u) != 0u ? saturate(abs(signed_nov)) : saturate(signed_nov);
        spec = env_brdf(spec, roughness, nov);
    }
    specular_out[id.xy] = float4(spec, 1.0);
}
"#;

/// The three guide experiments' switches, read once. All off by default:
/// the decode then writes exactly what it always wrote.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Modes {
    /// LARP_RR_SPEC_ALBEDO=envbrdf: specular albedo is the environment BRDF.
    pub envbrdf: bool,
    /// LARP_RR_REACTIVE_MASK=1: also write the reactive mask.
    pub reactive: bool,
    /// LARP_RR_MOIRE_FIX=1: signed N.V, clamped saturate(abs()) in the BRDF.
    pub moire: bool,
}

/// The switches from their variable values (testable without the environment).
fn modes_from(spec: Option<&str>, reactive: Option<&str>, moire: Option<&str>) -> Modes {
    let one = |v: Option<&str>| v.is_some_and(|v| v.trim() == "1");
    Modes {
        envbrdf: spec.is_some_and(|v| v.trim().eq_ignore_ascii_case("envbrdf")),
        reactive: one(reactive),
        moire: one(moire),
    }
}

fn modes() -> Modes {
    static MODES: OnceLock<Modes> = OnceLock::new();
    *MODES.get_or_init(|| {
        let m = modes_from(
            std::env::var("LARP_RR_SPEC_ALBEDO").ok().as_deref(),
            std::env::var("LARP_RR_REACTIVE_MASK").ok().as_deref(),
            std::env::var("LARP_RR_MOIRE_FIX").ok().as_deref(),
        );
        tracing::info!(
            spec = if m.envbrdf { "envbrdf" } else { "f0" },
            reactive = m.reactive,
            moire_fix = m.moire,
            "DLSS Ray Reconstruction guide experiments (LARP_RR_SPEC_ALBEDO=envbrdf|f0, LARP_RR_REACTIVE_MASK=1, LARP_RR_MOIRE_FIX=1; all off by default)"
        );
        m
    })
}

/// The pass's root constants for a 'size' scene: the camera as
/// 'crate::dlssfg::camera_matrices' gives it (row-major, row vectors,
/// translation in the fourth row: the world-to-view one's first three
/// columns are the camera's right, up and back axes in the world; the
/// view-to-clip one's [0][0] and [1][1] are the x and y scales), the
/// specular form and the flags. Depth plays no part: the direction to the
/// camera from a pixel of a perspective camera is the same at every depth.
fn constants(size: [u32; 2], camera: &[[[f32; 4]; 4]; 2], modes: Modes, reactive_active: bool) -> [u32; WORDS as usize] {
    let [from_world, to_clip] = camera;
    let inv = |v: f32| if v.is_finite() && v != 0.0 { 1.0 / v } else { 0.0 };
    let axis = |j: usize, w: f32| [from_world[0][j], from_world[1][j], from_world[2][j], w];
    let right = axis(0, inv(to_clip[0][0]));
    let up = axis(1, inv(to_clip[1][1]));
    let back = axis(2, 0.0);
    let flags = u32::from(reactive_active) | (u32::from(modes.moire) << 1);
    let mut words = [0u32; WORDS as usize];
    words[..4].copy_from_slice(&[size[0], size[1], u32::from(modes.envbrdf), flags]);
    for (i, v) in right.iter().chain(&up).chain(&back).enumerate() {
        words[4 + i] = v.to_bits();
    }
    words
}

fn source() -> String {
    format!("#define LARP_RR_ROOT \"{ROOT}\"\n{SOURCE}")
}

/// The compiled pass.
struct Pass {
    root: ID3D12RootSignature,
    pso: ID3D12PipelineState,
}
// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Pass {}
// SAFETY: as above.
unsafe impl Sync for Pass {}

/// The pass once it is made; the first ask starts making it on a thread of
/// its own (until then the upscaling falls back to Super Resolution), and a
/// pass that fails to make stays absent (said once).
fn pass() -> Option<&'static Pass> {
    static MADE: OnceLock<Option<Pass>> = OnceLock::new();
    static STARTED: AtomicBool = AtomicBool::new(false);
    if let Some(made) = MADE.get() {
        return made.as_ref();
    }
    if !STARTED.swap(true, Ordering::AcqRel) {
        let spawned = std::thread::Builder::new()
            .name("larp-rr-decode-compile".into())
            .spawn(|| {
                let _ = MADE.set(make());
            });
        if spawned.is_err() {
            let _ = MADE.set(None);
        }
    }
    None
}

/// Starts making the pass (the upscaler was set to ray reconstruction).
pub(crate) fn prepare() {
    let _ = pass();
}

/// Whether the pass is made.
pub(crate) fn ready() -> bool {
    pass().is_some()
}

fn make() -> Option<Pass> {
    let host = crate::host::host()?;
    let code = match crate::host::compile(&source(), s!("larp_rr_decode"), s!("cs_5_1")) {
        Ok(code) => code,
        Err(e) => {
            tracing::warn!(error = %e, "DLSS Ray Reconstruction: the guide decode shader did not compile");
            return None;
        }
    };
    // SAFETY: the code's own bytes, the root signature inside it; plain creations.
    let made = unsafe {
        host.device
            .CreateRootSignature::<ID3D12RootSignature>(0, &code)
            .and_then(|root| {
                let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    CS: D3D12_SHADER_BYTECODE {
                        pShaderBytecode: code.as_ptr().cast(),
                        BytecodeLength: code.len(),
                    },
                    ..Default::default()
                };
                let pso = host
                    .device
                    .CreateComputePipelineState::<ID3D12PipelineState>(&desc)?;
                Ok(Pass { root, pso })
            })
    };
    match made {
        Ok(pass) => {
            tracing::info!("DLSS Ray Reconstruction: the guide decode pass is made");
            Some(pass)
        }
        Err(e) => {
            tracing::warn!(error = %e, "DLSS Ray Reconstruction: the guide decode pass was not made");
            None
        }
    }
}

/// Our outputs at a size: albedo, normals with roughness, specular albedo.
/// Every list that names them holds a share until it has run.
pub(crate) struct Outputs {
    size: [u32; 2],
    pub albedo: ID3D12Resource,
    pub normal_roughness: ID3D12Resource,
    pub specular: ID3D12Resource,
    /// The reactive mask, made only when LARP_RR_REACTIVE_MASK=1.
    pub reactive: Option<ID3D12Resource>,
}
// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Outputs {}
// SAFETY: as above.
unsafe impl Sync for Outputs {}

static OUTPUTS: Mutex<Option<Arc<Outputs>>> = Mutex::new(None);
/// Whether converted guide targets may be resident (Tequila v0.5.0, adapted).
static TARGETS_LIVE: AtomicBool = AtomicBool::new(false);

/// `LARP_RR_IDLE_GUIDES` (default on; `0`/`off` restores keeping decoded
/// guide targets cached while RR is not using them).
fn idle_guides_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch_on("LARP_RR_IDLE_GUIDES");
        crate::said_switch(
            "LARP_RR_IDLE_GUIDES",
            on,
            "DLSS Ray Reconstruction: unused decoded guide targets are released while RR is not using them",
        )
    })
}

fn release_if_live(live: &AtomicBool) -> bool {
    live.load(Ordering::Relaxed) && live.swap(false, Ordering::Relaxed)
}

/// Lets the cached decoded guide targets go while no Ray Reconstruction
/// feature reads them (not ready, refused or turned off). Lists that
/// recorded a decode keep their own references through `list.hold`.
pub(crate) fn release_unused_targets() {
    if idle_guides_on() && release_if_live(&TARGETS_LIVE) {
        *OUTPUTS.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

struct Heaps(Vec<ID3D12DescriptorHeap>);
// SAFETY: as above.
unsafe impl Send for Heaps {}
static HEAP_LIST: Mutex<Heaps> = Mutex::new(Heaps(Vec::new()));
static NEXT_HEAP: AtomicUsize = AtomicUsize::new(0);

fn output(device: &ID3D12Device, size: [u32; 2], format: DXGI_FORMAT) -> Result<ID3D12Resource, &'static str> {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: u64::from(size[0]),
        Height: size[1],
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ..Default::default()
    };
    let heap = D3D12_HEAP_PROPERTIES {
        Type: D3D12_HEAP_TYPE_DEFAULT,
        ..Default::default()
    };
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: plain creation into our own out value.
    unsafe {
        device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, READ, None, &mut made)
    }
    .map_err(|_| "no texture for the decoded guides")?;
    let made = made.ok_or("no texture for the decoded guides")?;
    crate::hostmem::committed(crate::hostmem::Pool::Sharpen, &heap, &made);
    Ok(made)
}

/// A G-buffer target's format as the pass views it: its bytes as they are,
/// or decoded from sRGB for `srgb` (the albedo bound sRGB).
fn view_format(format: DXGI_FORMAT, srgb: bool) -> DXGI_FORMAT {
    match format {
        // (A UNORM texture cannot be viewed sRGB, nor bound so.)
        DXGI_FORMAT_R8G8B8A8_TYPELESS | DXGI_FORMAT_R8G8B8A8_UNORM_SRGB if srgb => {
            DXGI_FORMAT_R8G8B8A8_UNORM_SRGB
        }
        DXGI_FORMAT_R8G8B8A8_TYPELESS | DXGI_FORMAT_R8G8B8A8_UNORM_SRGB => {
            DXGI_FORMAT_R8G8B8A8_UNORM
        }
        other => other,
    }
}

/// Records the decode of `inputs` (host textures of the albedo, normals and
/// specular targets, in a state a compute shader reads) into `list` for a
/// `size` scene. Leaves the list's heaps, root signature and pipeline
/// changed: the caller restores the title's state. The outputs are in
/// [`READ`] and held by `list`.
/// A format a shader-resource view can be made with: the colour target's
/// typeless formats get their float/unorm twin (the reactive mask reads
/// it as float4 colour).
fn srv_format(format: DXGI_FORMAT) -> DXGI_FORMAT {
    match format {
        DXGI_FORMAT_R16G16B16A16_TYPELESS => DXGI_FORMAT_R16G16B16A16_FLOAT,
        DXGI_FORMAT_R8G8B8A8_TYPELESS => DXGI_FORMAT_R8G8B8A8_UNORM,
        DXGI_FORMAT_R16_TYPELESS => DXGI_FORMAT_R16_FLOAT,
        DXGI_FORMAT_R32G32B32A32_TYPELESS => DXGI_FORMAT_R32G32B32A32_FLOAT,
        DXGI_FORMAT_R32_TYPELESS => DXGI_FORMAT_R32_FLOAT,
        other => other,
    }
}

/// What to do about the reactive mask on one call: allocate a texture
/// when it is wanted but the cached set (at this size) has none, write it
/// only when the switch is on and a colour is there to read this call, and
/// expose it to the caller only then -- never a stale mask from an
/// earlier frame. Default-off (switch off) allocates, writes and exposes
/// nothing, exactly as before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ReactivePlan {
    allocate: bool,
    write: bool,
    expose: bool,
}

fn reactive_plan(switch_on: bool, colour_present: bool, cached_size_matches: bool, cached_reactive: bool) -> ReactivePlan {
    let want = switch_on && colour_present;
    ReactivePlan {
        allocate: want && !(cached_size_matches && cached_reactive),
        write: want,
        expose: want,
    }
}

pub(crate) fn record(
    list: &crate::host::HostList,
    inputs: [&ID3D12Resource; 3],
    albedo_srgb: bool,
    color: Option<&ID3D12Resource>,
    camera: &[[[f32; 4]; 4]; 2],
    size: [u32; 2],
) -> Result<Arc<Outputs>, &'static str> {
    let pass = pass().ok_or("the guide decode pass is not made (yet)")?;
    let host = crate::host::host().ok_or("no host device")?;
    let device = &host.device;
    let modes = modes();
    // Set before recording: a failed record may already have made targets.
    TARGETS_LIVE.store(true, Ordering::Relaxed);
    let outputs = {
        let mut slot = OUTPUTS.lock().unwrap_or_else(|e| e.into_inner());
        match slot.as_ref().filter(|o| o.size == size) {
            Some(o) => {
                // A set made without the mask (no colour on its first
                // frame) gains one now that there is colour to read, so
                // the experiment is not silently off until a resize. The
                // other guides are shared with the cached set.
                let plan = reactive_plan(modes.reactive, color.is_some(), true, o.reactive.is_some());
                if plan.allocate {
                    let made = Arc::new(Outputs {
                        size,
                        albedo: o.albedo.clone(),
                        normal_roughness: o.normal_roughness.clone(),
                        specular: o.specular.clone(),
                        reactive: Some(output(device, size, REACTIVE_FORMAT)?),
                    });
                    *slot = Some(made.clone());
                    made
                } else {
                    o.clone()
                }
            }
            None => {
                let plan = reactive_plan(modes.reactive, color.is_some(), false, false);
                let made = Arc::new(Outputs {
                    size,
                    albedo: output(device, size, DXGI_FORMAT_R16G16B16A16_FLOAT)?,
                    normal_roughness: output(device, size, DXGI_FORMAT_R16G16B16A16_FLOAT)?,
                    specular: output(device, size, DXGI_FORMAT_R16G16B16A16_FLOAT)?,
                    reactive: if plan.allocate { Some(output(device, size, REACTIVE_FORMAT)?) } else { None },
                });
                // The old ones go once the lists that named them have run.
                *slot = Some(made.clone());
                made
            }
        }
    };
    let heap = {
        let mut heaps = HEAP_LIST.lock().unwrap_or_else(|e| e.into_inner());
        while heaps.0.len() < HEAPS {
            // SAFETY: plain creation.
            let made = unsafe {
                device.CreateDescriptorHeap::<ID3D12DescriptorHeap>(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                    NumDescriptors: VIEWS,
                    Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                    NodeMask: 0,
                })
            };
            let made = made.map_err(|_| "no descriptor heap for the guide decode")?;
            crate::hostmem::descriptor_heap(device, &made);
            heaps.0.push(made);
        }
        heaps.0[NEXT_HEAP.fetch_add(1, Ordering::Relaxed) % HEAPS].clone()
    };
    // Written only when asked, colour is there this call, and a mask
    // texture exists (allocated above when it was wanted and missing).
    let reactive_active = modes.reactive && color.is_some() && outputs.reactive.is_some();
    let words = constants(size, camera, modes, reactive_active);
    let outs: [&ID3D12Resource; 4] = [
        &outputs.albedo,
        &outputs.normal_roughness,
        &outputs.specular,
        // Bound as a null view when the mask is off: never written then.
        outputs.reactive.as_ref().unwrap_or(&outputs.specular),
    ];
    let present: Vec<&ID3D12Resource> = outs[..3]
        .iter()
        .copied()
        .chain(outputs.reactive.iter())
        .collect();
    let l = &list.list;
    // SAFETY: an open list; views of live textures in a heap no frame in
    // flight reads (taken in turn); the outputs go from READ to unordered
    // access and back around the dispatch.
    unsafe {
        let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV)
            as usize;
        let cpu = heap.GetCPUDescriptorHandleForHeapStart();
        let at = |i: usize| D3D12_CPU_DESCRIPTOR_HANDLE {
            ptr: cpu.ptr + i * step,
        };
        let srv = |format: DXGI_FORMAT| D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: format,
            ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Texture2D: D3D12_TEX2D_SRV {
                    MipLevels: 1,
                    ..Default::default()
                },
            },
        };
        for (i, input) in inputs.iter().enumerate() {
            let desc = srv(view_format(input.GetDesc().Format, i == 0 && albedo_srgb));
            device.CreateShaderResourceView(Some(*input), Some(&desc), at(i));
        }
        // The colour for the reactive mask, a null view when there is none
        // (or the mask is off): the shader reads it only under its flag.
        let color_desc = srv(color.map_or(DXGI_FORMAT_R16G16B16A16_FLOAT, |c| srv_format(c.GetDesc().Format)));
        device.CreateShaderResourceView(color, Some(&color_desc), at(3));
        for (i, out) in outs.iter().enumerate() {
            let desc = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                Format: if i == 3 { REACTIVE_FORMAT } else { DXGI_FORMAT_R16G16B16A16_FLOAT },
                ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
                Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                    Texture2D: D3D12_TEX2D_UAV {
                        MipSlice: 0,
                        PlaneSlice: 0,
                    },
                },
            };
            // The mask's slot is a null view when the mask is off.
            let resource = if i == 3 && outputs.reactive.is_none() { None } else { Some(*out) };
            device.CreateUnorderedAccessView(resource, None::<&ID3D12Resource>, Some(&desc), at(4 + i));
        }
        let uav = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
        l.ResourceBarrier(&present.iter().map(|o| crate::host::transition(o, READ, uav)).collect::<Vec<_>>());
        l.SetDescriptorHeaps(&[Some(heap.clone())]);
        l.SetComputeRootSignature(&pass.root);
        l.SetPipelineState(&pass.pso);
        l.SetComputeRoot32BitConstants(0, WORDS, words.as_ptr().cast(), 0);
        l.SetComputeRootDescriptorTable(1, heap.GetGPUDescriptorHandleForHeapStart());
        l.Dispatch(size[0].div_ceil(GROUP), size[1].div_ceil(GROUP), 1);
        l.ResourceBarrier(&present.iter().map(|o| crate::host::transition(o, uav, READ)).collect::<Vec<_>>());
    }
    list.hold(Box::new(outputs.clone()));
    // Hand over the mask only when this call wrote it: a cached mask
    // texture must not be mapped stale on a later colour-less frame.
    if reactive_active || outputs.reactive.is_none() {
        Ok(outputs)
    } else {
        Ok(Arc::new(Outputs {
            size: outputs.size,
            albedo: outputs.albedo.clone(),
            normal_roughness: outputs.normal_roughness.clone(),
            specular: outputs.specular.clone(),
            reactive: None,
        }))
    }
}

#[cfg(test)]
mod idle_guide_tests {
    use super::*;

    #[test]
    fn release_only_reports_live_targets_once() {
        let live = AtomicBool::new(false);
        assert!(!release_if_live(&live));
        live.store(true, Ordering::Relaxed);
        assert!(release_if_live(&live));
        assert!(!release_if_live(&live));
        assert!(!live.load(Ordering::Relaxed));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shader's normal decode, in Rust.
    fn oct24(t: [f32; 4]) -> [f32; 3] {
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
        let (b0, b1, b2) = (byte(t[1]), byte(t[2]), byte(t[3]));
        let u = b0 | ((b1 & 15) << 8);
        let v = (b1 >> 4) | (b2 << 4);
        let (mut x, mut y) = (
            u as f32 * (2.0 / 4095.0) - 1.0,
            v as f32 * (2.0 / 4095.0) - 1.0,
        );
        let z = 1.0 - x.abs() - y.abs();
        let f = (-z).clamp(0.0, 1.0);
        x += if x >= 0.0 { -f } else { f };
        y += if y >= 0.0 { -f } else { f };
        let l = (x * x + y * y + z * z).sqrt();
        [x / l, y / l, z / l]
    }

    /// The shader's specular decode of one channel.
    fn specular(t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        let a = 1.0 - t * t;
        1.0 - a * a
    }

    /// The shader's environment BRDF of one channel, in Rust.
    fn env_brdf(f0: f32, roughness: f32, nov: f32) -> f32 {
        let c0 = [-1.0, -0.0275, -0.572, 0.022];
        let c1 = [1.0, 0.0425, 1.04, -0.04];
        let r: Vec<f32> = (0..4).map(|i| roughness * c0[i] + c1[i]).collect();
        let a004 = (r[0] * r[0]).min((-9.28 * nov).exp2()) * r[0] + r[1];
        let ab = [-1.04 * a004 + r[2], 1.04 * a004 + r[3]];
        (f0 * ab[0] + ab[1]).clamp(0.0, 1.0)
    }

    /// The shader's N.V clamp at the BRDF's door, in Rust.
    fn nov_for_env_brdf(signed_nov: f32, moire_fix: bool) -> f32 {
        if moire_fix {
            signed_nov.abs().clamp(0.0, 1.0)
        } else {
            signed_nov.clamp(0.0, 1.0)
        }
    }

    /// The shader's reactive mask of one colour, in Rust.
    fn reactive_mask(c: [f32; 3]) -> f32 {
        if !c.iter().all(|v| v.is_finite()) {
            return 0.0;
        }
        let luma = 0.2126 * c[0].max(0.0) + 0.7152 * c[1].max(0.0) + 0.0722 * c[2].max(0.0);
        ((luma - 4.0) / 12.0).clamp(0.0, 1.0) * 0.85
    }

    /// The title's encoding of a unit normal: octahedral, 12 bits an axis
    /// (`2047.5 * o + 2047.5`, truncated), as UNORM green, blue, alpha.
    fn title_oct24(n: [f32; 3]) -> [f32; 4] {
        let l1 = n[0].abs() + n[1].abs() + n[2].abs();
        let (x, y, z) = (n[0] / l1, n[1] / l1, n[2] / l1);
        let sign = |v: f32| if v >= 0.0 { 1.0 } else { -1.0 };
        let (ox, oy) = if z >= 0.0 {
            (x, y)
        } else {
            ((1.0 - y.abs()) * sign(x), (1.0 - x.abs()) * sign(y))
        };
        let bits = (2047.5 * ox + 2047.5) as u32 | ((2047.5 * oy + 2047.5) as u32) << 12;
        let byte = |shift: u32| ((bits >> shift) & 255) as f32 / 255.0;
        [0.0, byte(0), byte(8), byte(16)]
    }

    #[test]
    fn the_title_normals_come_back() {
        let n = 4000;
        let mut worst = 0.0f32;
        for i in 0..n {
            let z = 1.0 - 2.0 * (i as f32 + 0.5) / n as f32;
            let r = (1.0 - z * z).sqrt();
            let phi = i as f32 * 2.399_963;
            let d = [r * phi.cos(), r * phi.sin(), z];
            let back = oct24(title_oct24(d));
            let dot = (d[0] * back[0] + d[1] * back[1] + d[2] * back[2]).clamp(-1.0, 1.0);
            worst = worst.max(dot.acos());
        }
        // 12 bits an axis, truncated: within a fifth of a degree.
        assert!(worst < 0.003, "worst {worst} rad");
        assert!(oct24(title_oct24([0.0, 0.0, 1.0]))[2] > 0.9999);
        assert!(oct24(title_oct24([0.0, 0.0, -1.0]))[2] < -0.9999);
        // A cleared target decodes to a unit normal (straight down).
        assert!(oct24([0.0; 4])[2] < -0.9999);
    }

    #[test]
    fn specular_albedo_comes_back() {
        for i in 0..=100 {
            let f0 = i as f32 / 100.0;
            let stored = (1.0 - (1.0 - f0).sqrt()).sqrt();
            assert!((specular(stored) - f0).abs() < 1e-5, "{f0}");
        }
    }

    #[test]
    fn the_switches_default_to_the_old_decode() {
        assert_eq!(modes_from(None, None, None), Modes::default());
        assert_eq!(modes_from(Some("f0"), Some("0"), Some("0")), Modes::default());
        assert_eq!(modes_from(Some("F0"), Some("yes"), Some("on")), Modes::default());
        assert_eq!(
            modes_from(Some("envbrdf"), Some("1"), Some(" 1 ")),
            Modes { envbrdf: true, reactive: true, moire: true }
        );
        assert_eq!(
            modes_from(Some("ENVBRDF"), Some("1"), None),
            Modes { envbrdf: true, reactive: true, moire: false }
        );
    }

    #[test]
    fn the_environment_brdf_stays_in_range_and_meets_f0_head_on() {
        for f in 0..=10 {
            for g in 0..=10 {
                for c in 0..=10 {
                    let v = env_brdf(f as f32 / 10.0, g as f32 / 10.0, c as f32 / 10.0);
                    assert!((0.0..=1.0).contains(&v), "{f} {g} {c}: {v}");
                }
            }
        }
        // Smooth, seen head on: about F0.
        assert!((env_brdf(1.0, 0.0, 1.0) - 1.0).abs() < 0.01);
        assert!((env_brdf(0.04, 0.0, 1.0) - 0.04).abs() < 0.01);
        // Rough and grazing: below the bare F0 for a metal, and not F0 for a dielectric.
        assert!(env_brdf(1.0, 1.0, 0.05) < 0.9);
        assert!((env_brdf(0.04, 0.5, 0.5) - 0.04).abs() > 0.005);
    }

    #[test]
    fn the_moire_fix_keeps_back_facing_normals_off_grazing() {
        // Without it, a back-facing normal collapses to grazing (N.V = 0).
        assert_eq!(nov_for_env_brdf(-0.5, false), 0.0);
        // With it, the magnitude survives into the BRDF.
        assert_eq!(nov_for_env_brdf(-0.5, true), 0.5);
        assert_eq!(nov_for_env_brdf(0.3, false), 0.3);
        assert_eq!(nov_for_env_brdf(0.3, true), 0.3);
        assert_eq!(nov_for_env_brdf(1.4, true), 1.0);
        assert_eq!(nov_for_env_brdf(-1.4, true), 1.0);
    }

    #[test]
    fn the_reactive_mask_only_asks_for_bright_pixels() {
        assert_eq!(reactive_mask([0.0, 0.0, 0.0]), 0.0);
        assert_eq!(reactive_mask([4.0, 4.0, 4.0]), 0.0);
        assert!((reactive_mask([10.0, 10.0, 10.0]) - 0.425).abs() < 1e-6);
        assert!((reactive_mask([16.0, 16.0, 16.0]) - 0.85).abs() < 1e-6);
        assert!((reactive_mask([100.0, 100.0, 100.0]) - 0.85).abs() < 1e-6);
        // Negative and non-finite colour asks for nothing.
        assert_eq!(reactive_mask([-5.0, -5.0, -5.0]), 0.0);
        assert_eq!(reactive_mask([f32::NAN, 0.0, 0.0]), 0.0);
    }

    #[test]
    fn the_constants_carry_the_camera_axes_and_scales() {
        // A camera turned a quarter about the world's up (y): right is -z,
        // back is +x. World to view is the rotation's transpose.
        let from_world = [[0.0, 0.0, 1.0, 0.0], [0.0, 1.0, 0.0, 0.0], [-1.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0]];
        let to_clip = [[2.0, 0.0, 0.0, 0.0], [0.0, 4.0, 0.0, 0.0], [0.0, 0.0, 0.1, -1.0], [0.0, 0.0, 0.5, 0.0]];
        let m = Modes { envbrdf: true, reactive: true, moire: true };
        let w = constants([1920, 1080], &[from_world, to_clip], m, true);
        let f = |i: usize| f32::from_bits(w[i]);
        assert_eq!(&w[..4], &[1920, 1080, 1, 3]);
        assert_eq!([f(4), f(5), f(6), f(7)], [0.0, 0.0, -1.0, 0.5]);
        assert_eq!([f(8), f(9), f(10), f(11)], [0.0, 1.0, 0.0, 0.25]);
        assert_eq!([f(12), f(13), f(14), f(15)], [1.0, 0.0, 0.0, 0.0]);
        // Defaults: bare F0, no flags.
        let w = constants([1920, 1080], &[from_world, to_clip], Modes::default(), false);
        assert_eq!(&w[..4], &[1920, 1080, 0, 0]);
    }

    #[test]
    fn the_shader_matches_and_views_decode_srgb_albedo_only() {
        let s = source();
        assert!(s.contains(&format!("#define LARP_RR_ROOT \"{ROOT}\"")));
        assert!(
            s.contains("2.0 / 4095.0")
                && s.contains("(b.y & 15u) << 8")
                && s.contains("(b.z << 4)")
        );
        assert!(s.contains(&format!("[numthreads({GROUP}, {GROUP}, 1)]")));
        assert!(ROOT.contains(&format!("num32BitConstants={WORDS},")));
        assert!(s.contains("-9.28 * nov") && s.contains("float2(-1.04, 1.04)"));
        assert!(s.contains("saturate((luma - 4.0) / 12.0) * 0.85"));
        assert!(s.contains("saturate(abs(signed_nov))") && s.contains("saturate(signed_nov)"));
        assert!(s.contains("register(t3)") && s.contains("register(u3)"));
        assert_eq!(srv_format(DXGI_FORMAT_R16G16B16A16_TYPELESS), DXGI_FORMAT_R16G16B16A16_FLOAT);
        assert_eq!(srv_format(DXGI_FORMAT_R8G8B8A8_TYPELESS), DXGI_FORMAT_R8G8B8A8_UNORM);
        assert_eq!(srv_format(DXGI_FORMAT_R16G16B16A16_FLOAT), DXGI_FORMAT_R16G16B16A16_FLOAT);
        assert_eq!(
            view_format(DXGI_FORMAT_R8G8B8A8_TYPELESS, true),
            DXGI_FORMAT_R8G8B8A8_UNORM_SRGB
        );
        assert_eq!(
            view_format(DXGI_FORMAT_R8G8B8A8_UNORM_SRGB, false),
            DXGI_FORMAT_R8G8B8A8_UNORM
        );
        assert_eq!(
            view_format(DXGI_FORMAT_R8G8B8A8_TYPELESS, false),
            DXGI_FORMAT_R8G8B8A8_UNORM
        );
        assert_eq!(
            view_format(DXGI_FORMAT_R8G8B8A8_UNORM, true),
            DXGI_FORMAT_R8G8B8A8_UNORM
        );
    }

    /// Production compiles via `crate::host::compile` (D3DCompile, cs_5_1)
    /// on a background thread; a failure there silently falls back to
    /// Super Resolution. Compile the exact `source()` output here so a
    /// broken HLSL fails the test suite instead of a run.
    #[test]
    fn the_decode_shader_compiles() {
        use windows::core::s;
        crate::host::compile(&source(), s!("larp_rr_decode"), s!("cs_5_1")).expect("rrdecode shader compiles");
    }

    #[test]
    fn reactive_mask_is_exposed_only_when_written_this_call() {
        // Switch off: never allocated, written or exposed, even with colour
        // and a cached mask texture.
        assert_eq!(reactive_plan(false, true, true, true), ReactivePlan { allocate: false, write: false, expose: false });
        assert_eq!(reactive_plan(false, true, false, false), ReactivePlan { allocate: false, write: false, expose: false });
        // On but no colour this frame: no stale mask is exposed.
        assert_eq!(reactive_plan(true, false, true, true), ReactivePlan { allocate: false, write: false, expose: false });
        assert_eq!(reactive_plan(true, false, false, false), ReactivePlan { allocate: false, write: false, expose: false });
        // On, colour present, cached set at this size has no mask yet:
        // allocate it, then write and expose it this call.
        assert_eq!(reactive_plan(true, true, true, false), ReactivePlan { allocate: true, write: true, expose: true });
        // On, colour present, mask already there: reuse, write, expose.
        assert_eq!(reactive_plan(true, true, true, true), ReactivePlan { allocate: false, write: true, expose: true });
        // Resize (cached size does not match): a fresh set is allocated,
        // with a mask when wanted and colour is present.
        assert_eq!(reactive_plan(true, true, false, false), ReactivePlan { allocate: true, write: true, expose: true });
    }
}
