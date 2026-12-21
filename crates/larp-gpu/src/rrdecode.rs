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
//! The pass also filters the reflections' hit distance (`crate::rrhit`) into
//! an R16F guide (`DLSSD.SpecularHitDistance`, `LARP_RR_HIT_FILTER`), depth-
//! aware and with sky/far misses mapped to a finite maximum.
//!
//! The math is here twice: in the shader, and in Rust (test only) to check
//! it against the title's encoding as its pixel shaders do it. Keep the two
//! alike.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Once, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::s;

/// A side of the square of pixels a thread group decodes.
const GROUP: u32 = 8;
/// Descriptor heaps in turn: one per evaluation, none rewritten while a
/// frame in flight may still read it.
const HEAPS: usize = 16;
/// Views in a heap: the three targets, the hit distance snapshot and the
/// depth (t3/t4), the colour for the reactive mask (t5), then the five
/// outputs (u0..u4).
const VIEWS: u32 = 10;
/// Root constants: the size, the flags, the planes, the hit snapshot size,
/// a pad word, then the camera axes and projection scales (see 'constants').
const WORDS: u32 = 20;
/// The reactive mask's format (one unorm channel per pixel).
const REACTIVE_FORMAT: DXGI_FORMAT = DXGI_FORMAT_R8_UNORM;
/// The reflections' hit distance format (signed metres).
const HIT_DISTANCE_FORMAT: DXGI_FORMAT = DXGI_FORMAT_R16_FLOAT;

/// The state the outputs are in between passes and when handed over.
const READ: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATES(
    D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE.0 | D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE.0,
);

const ROOT: &str = "RootConstants(num32BitConstants=20, b0), DescriptorTable(SRV(t0, numDescriptors=6), UAV(u0, numDescriptors=5))";

const SOURCE: &str = r#"
cbuffer Constants : register(b0)
{
    uint width;
    uint height;
    // bit 0: hit distance snapshot bound; bit 1: depth inverted (1 near); bit 2: depth bound;
    // bits 3..4: hit filter mode (0 = bilateral3, 1 = nearest, 2 = legacy);
    // bit 5: specular albedo is the environment BRDF; bit 6: the moire fix's signed N.V;
    // bit 7: write the reactive mask.
    uint flags;
    float near_plane;
    float far_plane;
    uint hit_width;
    uint hit_height;
    uint padding;
    float4 cam_right;   // xyz: camera right in the world; w: 1 / projection x scale
    float4 cam_up;      // xyz: camera up in the world; w: 1 / projection y scale
    float4 cam_forward; // xyz: camera forward (+Z) in the world; w: 0
};
Texture2D<float4> albedo_in : register(t0);
Texture2D<float4> normals_in : register(t1);
Texture2D<float4> specular_in : register(t2);
Texture2D<float4> hit_in : register(t3);
Texture2D<float> depth_in : register(t4);
Texture2D<float4> color_in : register(t5);
RWTexture2D<float4> albedo_out : register(u0);
RWTexture2D<float4> normal_roughness_out : register(u1);
RWTexture2D<float4> specular_out : register(u2);
RWTexture2D<float> hit_distance_out : register(u3);
RWTexture2D<unorm float> reactive_out : register(u4);

float linear_depth(float d)
{
    float rz = (flags & 2u) != 0u ? d : 1.0 - d;
    if (!(rz > 1e-6) || !isfinite(rz))
        return 0.0;
    return (near_plane * far_plane) / (near_plane + rz * (far_plane - near_plane));
}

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

float valid_sample(float value, float fallback)
{
    return isfinite(value) && value >= 0.0 ? value : fallback;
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

#ifndef LARP_WINE_HLSL
[RootSignature(LARP_RR_ROOT)]
#endif
[numthreads(8, 8, 1)]
void larp_rr_decode(uint3 id : SV_DispatchThreadID)
{
    if (id.x >= width || id.y >= height)
        return;
    float3 alb = albedo_in[id.xy].rgb;
    float4 t = normals_in[id.xy];
    float3 s_raw = specular_in[id.xy].rgb;
    bool with_depth = (flags & 4u) != 0u;
    float sky_rz = with_depth ? ((flags & 2u) != 0u ? depth_in[id.xy] : 1.0 - depth_in[id.xy]) : 1.0;
    bool sky = with_depth ? sky_rz <= 0.0 : (!any(alb) && !any(t) && !any(s_raw));
    if (sky)
    {
        // A clear texel has no surface. Use neutral diffuse albedo and no
        // specular or normal guide, also when these textures were used last frame.
        albedo_out[id.xy] = float4(0.5, 0.5, 0.5, 1.0);
        normal_roughness_out[id.xy] = 0.0;
        specular_out[id.xy] = float4(0.0, 0.0, 0.0, 1.0);
        if ((flags & 128u) != 0u)
            reactive_out[id.xy] = reactive_mask(color_in[id.xy].rgb);
        hit_distance_out[id.xy] = (flags & 1u) != 0u ? 65504.0 : 0.0;
        return;
    }
    alb = float3(valid_sample(alb.x, 0.0), valid_sample(alb.y, 0.0), valid_sample(alb.z, 0.0));
    albedo_out[id.xy] = float4(alb, 1.0);
    if (!all(isfinite(t)) || any(t < 0.0))
        t = float4(0.0, 0.0, 8.0 / 255.0, 128.0 / 255.0); // Rough surface, normal near +Z.
    float3 n = oct24(t);
    // Red holds smoothness.
    float roughness = saturate(1.0 - t.x);
    normal_roughness_out[id.xy] = float4(n, roughness);
    if ((flags & 128u) != 0u)
        reactive_out[id.xy] = reactive_mask(color_in[id.xy].rgb);
    float3 s = saturate(float3(valid_sample(s_raw.x, 0.0), valid_sample(s_raw.y, 0.0), valid_sample(s_raw.z, 0.0)));
    float3 a = 1.0 - s * s;
    float3 spec = 1.0 - a * a;
    if ((flags & 32u) != 0u)
    {
        // The pixel's centre in clip space (y up), then the direction from
        // it to the camera: in +Z-forward LH view space (-x / sx, -y / sy, -1),
        // turned into the world by the camera's axes. The signed N.V (Vodka
        // 8c65543); clamped here, at the BRDF's door: with the moire fix as
        // saturate(abs(NoV)), without it the old saturate.
        float2 ndc = float2((id.x + 0.5) / width * 2.0 - 1.0, 1.0 - (id.y + 0.5) / height * 2.0);
        float3 v = normalize(-cam_forward.xyz - (ndc.x * cam_right.w) * cam_right.xyz - (ndc.y * cam_up.w) * cam_up.xyz);
        float signed_nov = dot(n, v);
        float nov = (flags & 64u) != 0u ? saturate(abs(signed_nov)) : saturate(signed_nov);
        spec = env_brdf(spec, roughness, nov);
    }
    specular_out[id.xy] = float4(spec, 1.0);

    // Specular hit distance (`DLSSD.SpecularHitDistance`, `LARP_RR_HIT_FILTER`):
    //   0 = bilateral3 (default): 3x3 center-weighted linear filter stopped on BOTH depth (<= max(4%, 0.08 m))
    //       and oct24 normal similarity (dot >= 0.90), rough < 0.85. Sky/far reflection misses
    //       (`abs(raw) >= 9999.0`) map to `max_hit` (`min(far_plane, 1000.0)` or `1000.0` when
    //       `far_plane <= 1.0` / infinite reverse-Z) rather than falling back to `0.0 m`.
    //   1 = nearest: single active-guide sample, rough < 0.85, mapping `abs(raw) >= 9999.0` to `max_hit`.
    //   2 = legacy: prior 5x5 depth-only harmonic mean with rough < 0.48 -> 64.0 m.
    uint filter_mode = (flags >> 3u) & 3u;
    float max_hit = (isfinite(far_plane) && far_plane > 1.0) ? min(far_plane, 1000.0) : 1000.0;
    float hit = (filter_mode == 2u) ? 64.0 : 0.0;
    if ((flags & 1u) != 0u && hit_width > 0u && hit_height > 0u)
    {
        int2 hit_max = int2(int(hit_width) - 1, int(hit_height) - 1);
        int2 full_max = int2(int(width) - 1, int(height) - 1);
        float2 uv = (float2(id.xy) + 0.5) / float2(width, height);
        int2 hc = clamp(int2(floor(uv * float2(hit_width, hit_height))), int2(0, 0), hit_max);
        bool has_depth = (flags & 4u) != 0u;
        float zc = has_depth ? linear_depth(depth_in[id.xy]) : 0.0;
        float eps = zc > 0.0 ? max(zc * 0.04, 0.08) : 1e9;
        if (filter_mode == 2u)
        {
            if (roughness < 0.48)
            {
                float inv_sum = 0.0;
                float w_sum = 0.0;
                [unroll] for (int dy = -2; dy <= 2; ++dy)
                {
                    [unroll] for (int dx = -2; dx <= 2; ++dx)
                    {
                        int2 q = clamp(hc + int2(dx, dy), int2(0, 0), hit_max);
                        float raw = hit_in.Load(int3(q, 0)).x;
                        float d = abs(raw);
                        if (!isfinite(raw) || d <= 0.001)
                            continue;
                        float w = (dx == 0 && dy == 0) ? 3.0 : 1.0 / (1.0 + 0.5 * float(dx * dx + dy * dy));
                        if (has_depth && zc > 0.0 && (dx != 0 || dy != 0))
                        {
                            int2 dq = clamp(int2(((2u * uint2(q) + 1u) * uint2(width, height) - 1u) / (2u * uint2(hit_width, hit_height))), int2(0, 0), full_max);
                            float zq = linear_depth(depth_in.Load(int3(dq, 0)));
                            if (zq <= 0.0 || abs(zq - zc) > eps)
                                continue;
                        }
                        inv_sum += w / clamp(d, 0.12, 64.0);
                        w_sum += w;
                    }
                }
                if (inv_sum > 0.0)
                    hit = lerp(64.0, clamp(w_sum / inv_sum, 0.12, 64.0), saturate((0.48 - roughness) / 0.12));
            }
        }
        else if (roughness < 0.85)
        {
            if (filter_mode == 1u)
            {
                float raw = hit_in.Load(int3(hc, 0)).x;
                float d = abs(raw);
                if (isfinite(raw) && d > 0.001)
                    hit = (d >= 9999.0) ? max_hit : clamp(d, 0.05, max_hit);
            }
            else
            {
                float d_sum = 0.0;
                float w_sum = 0.0;
                bool center_miss = false;
                uint miss_count = 0u;
                [unroll] for (int dy = -1; dy <= 1; ++dy)
                {
                    [unroll] for (int dx = -1; dx <= 1; ++dx)
                    {
                        int2 q = hc + int2(dx, dy);
                        if (q.x < 0 || q.y < 0 || q.x > hit_max.x || q.y > hit_max.y)
                            continue;
                        float raw = hit_in.Load(int3(q, 0)).x;
                        float d = abs(raw);
                        if (!isfinite(raw) || d <= 0.001)
                            continue;
                        if (dx != 0 || dy != 0)
                        {
                            int2 dq = clamp(int2(((2u * uint2(q) + 1u) * uint2(width, height) - 1u) / (2u * uint2(hit_width, hit_height))), int2(0, 0), full_max);
                            if (has_depth && zc > 0.0)
                            {
                                float zq = linear_depth(depth_in.Load(int3(dq, 0)));
                                if (zq <= 0.0 || abs(zq - zc) > eps)
                                    continue;
                            }
                            float4 tq = normals_in.Load(int3(dq, 0));
                            if (!all(isfinite(tq)) || any(tq < 0.0))
                                continue;
                            if (!any(tq) && !any(albedo_in.Load(int3(dq, 0)).rgb) && !any(specular_in.Load(int3(dq, 0)).rgb))
                                continue;
                            if (dot(n, oct24(tq)) < 0.90)
                                continue;
                        }
                        // Keep sky misses out of the valid-hit average so real reflection hits
                        // near a sky silhouette are never smeared toward max_hit; output max_hit
                        // when the center ray missed to sky or when all surface-matched taps missed.
                        if (d >= 9999.0)
                        {
                            if (dx == 0 && dy == 0)
                                center_miss = true;
                            miss_count += 1u;
                            continue;
                        }
                        float w = (dx == 0 && dy == 0) ? 4.0 : ((dx == 0 || dy == 0) ? 2.0 : 1.0);
                        d_sum += w * clamp(d, 0.05, max_hit);
                        w_sum += w;
                    }
                }
                if (center_miss)
                    hit = max_hit;
                else if (w_sum > 0.0)
                    hit = clamp(d_sum / w_sum, 0.05, max_hit);
                else if (miss_count > 0u)
                    hit = max_hit;
            }
        }
    }
    hit_distance_out[id.xy] = hit;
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

/// Hit-distance inputs for the decode's root constants.
#[derive(Clone, Copy, Debug, PartialEq)]
struct HitPass {
    has_hit: bool,
    hit_size: [u32; 2],
    planes: [f32; 2],
    depth_inverted: bool,
    has_depth: bool,
    filter: HitFilter,
}

impl Default for HitPass {
    fn default() -> Self {
        Self {
            has_hit: false,
            hit_size: [0, 0],
            planes: [0.0; 2],
            depth_inverted: false,
            has_depth: false,
            filter: HitFilter::Bilateral3,
        }
    }
}

/// What `LARP_RR_HIT_FILTER` selects for the specular hit-distance guide (ported from LMB
/// v0.8.1): `bilateral3` (default), `nearest`, or `legacy`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HitFilter {
    Bilateral3 = 0,
    Nearest = 1,
    Legacy = 2,
}

static HIT_FILTER_MODE: AtomicU8 = AtomicU8::new(HitFilter::Bilateral3 as u8);
static HIT_FILTER_INIT: Once = Once::new();

fn hit_filter_from_u8(raw: u8) -> HitFilter {
    match raw {
        1 => HitFilter::Nearest,
        2 => HitFilter::Legacy,
        _ => HitFilter::Bilateral3,
    }
}

fn ensure_hit_filter_init() {
    HIT_FILTER_INIT.call_once(|| {
        let mode = parse_hit_filter(std::env::var("LARP_RR_HIT_FILTER").ok().as_deref());
        tracing::info!(?mode, "DLSS Ray Reconstruction: specular hit distance filter (LARP_RR_HIT_FILTER)");
        HIT_FILTER_MODE.store(mode as u8, Ordering::Relaxed);
    });
}

pub(crate) fn parse_hit_filter(raw: Option<&str>) -> HitFilter {
    match raw.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("nearest" | "point" | "vodka") => HitFilter::Nearest,
        Some("legacy" | "harmonic" | "harmonic5") => HitFilter::Legacy,
        _ => HitFilter::Bilateral3,
    }
}

/// Returns the live specular hit-distance filter mode (`LARP_RR_HIT_FILTER`, default `Bilateral3`).
pub fn hit_filter() -> HitFilter {
    ensure_hit_filter_init();
    hit_filter_from_u8(HIT_FILTER_MODE.load(Ordering::Relaxed))
}

/// Live-updates the specular hit-distance filter mode.
#[allow(dead_code)]
pub fn set_hit_filter(mode: HitFilter) {
    ensure_hit_filter_init();
    HIT_FILTER_MODE.store(mode as u8, Ordering::Relaxed);
}

/// Canonical string representation of [`HitFilter`].
#[allow(dead_code)]
pub fn hit_filter_name(mode: HitFilter) -> &'static str {
    match mode {
        HitFilter::Bilateral3 => "bilateral3",
        HitFilter::Nearest => "nearest",
        HitFilter::Legacy => "legacy",
    }
}

/// The rotation of the row-vector world-to-view matrix is orthonormal.
/// Its columns are the camera's right, up and forward (+Z) vectors in world
/// space (ported from LMB v0.8.1).
fn camera_constants([to_view, to_clip]: &[[[f32; 4]; 4]; 2]) -> [u32; 12] {
    [
        to_view[0][0], to_view[1][0], to_view[2][0], to_clip[0][0],
        to_view[0][1], to_view[1][1], to_view[2][1], to_clip[1][1],
        to_view[0][2], to_view[1][2], to_view[2][2], 0.0,
    ]
    .map(f32::to_bits)
}

/// A depth texture's format as a compute shader reads its depth (ported from LMB v0.8.1).
fn depth_view_format(format: DXGI_FORMAT) -> Option<DXGI_FORMAT> {
    Some(match format {
        DXGI_FORMAT_R32G8X24_TYPELESS | DXGI_FORMAT_D32_FLOAT_S8X24_UINT => DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS,
        DXGI_FORMAT_R32_TYPELESS | DXGI_FORMAT_D32_FLOAT | DXGI_FORMAT_R32_FLOAT => DXGI_FORMAT_R32_FLOAT,
        DXGI_FORMAT_R24G8_TYPELESS | DXGI_FORMAT_D24_UNORM_S8_UINT => DXGI_FORMAT_R24_UNORM_X8_TYPELESS,
        DXGI_FORMAT_R16_TYPELESS | DXGI_FORMAT_D16_UNORM | DXGI_FORMAT_R16_UNORM => DXGI_FORMAT_R16_UNORM,
        _ => return None,
    })
}

/// The pass's root constants for a 'size' scene: the size, the combined flags, the planes,
/// the hit snapshot size and pad, then the camera as `crate::dlssfg::camera_matrices` gives it
/// (row-major, row vectors, translation in the fourth row: the world-to-view one's first three
/// columns are the camera's right, up and forward axes in the world; the view-to-clip one's
/// [0][0] and [1][1] are the x and y scales).
fn constants(
    size: [u32; 2],
    camera: &[[[f32; 4]; 4]; 2],
    modes: Modes,
    reactive_active: bool,
    hit: HitPass,
) -> [u32; WORDS as usize] {
    let flags = u32::from(hit.has_hit)
        | (u32::from(hit.depth_inverted) << 1)
        | (u32::from(hit.has_depth) << 2)
        | ((hit.filter as u32 & 3) << 3)
        | (u32::from(modes.envbrdf) << 5)
        | (u32::from(modes.moire) << 6)
        | (u32::from(reactive_active) << 7);
    let mut words = [0u32; WORDS as usize];
    words[..8].copy_from_slice(&[
        size[0],
        size[1],
        flags,
        hit.planes[0].to_bits(),
        hit.planes[1].to_bits(),
        hit.hit_size[0],
        hit.hit_size[1],
        0,
    ]);
    words[8..].copy_from_slice(&camera_constants(camera));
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
static MADE: OnceLock<Option<Pass>> = OnceLock::new();
static STARTED: AtomicBool = AtomicBool::new(false);

fn pass() -> Option<&'static Pass> {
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

fn root_signature(device: &ID3D12Device, code: &[u8]) -> windows::core::Result<ID3D12RootSignature> {
    if !crate::wine_hlsl::enabled() {
        // SAFETY: the compiled shader includes ROOT.
        return unsafe { device.CreateRootSignature(0, code) };
    }
    // Mirror ROOT above. The table is four input views followed by four
    // output views. Both ranges remain alive through serialization.
    let range = |kind, offset| D3D12_DESCRIPTOR_RANGE {
        RangeType: kind,
        NumDescriptors: VIEWS / 2,
        BaseShaderRegister: 0,
        RegisterSpace: 0,
        OffsetInDescriptorsFromTableStart: offset,
    };
    let ranges = [
        range(D3D12_DESCRIPTOR_RANGE_TYPE_SRV, 0),
        range(D3D12_DESCRIPTOR_RANGE_TYPE_UAV, VIEWS / 2),
    ];
    let table = D3D12_ROOT_PARAMETER {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
        Anonymous: D3D12_ROOT_PARAMETER_0 {
            DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                NumDescriptorRanges: ranges.len() as u32,
                pDescriptorRanges: ranges.as_ptr(),
            },
        },
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
    };
    crate::host::root_signature_from_params(device, &[crate::host::root_param_constants(0, WORDS), table])
}

/// Whether background compilation finished and permanently failed (ported from LMB v0.8.1).
#[allow(dead_code)]
pub(crate) fn failed() -> bool {
    MADE.get().is_some_and(Option::is_none)
}

/// Retires cached RR decode output textures through the host GPU fence when
/// the last upscaler context is destroyed (ported from LMB v0.8.1).
pub(crate) fn clear() {
    TARGETS_LIVE.store(false, Ordering::Relaxed);
    let old = OUTPUTS.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(old) = old {
        crate::host::retire(old);
    }
}

fn make() -> Option<Pass> {
    let host = crate::host::host()?;
    let code = match crate::wine_hlsl::compile(&source(), s!("larp_rr_decode"), crate::wine_hlsl::Stage::Compute) {
        Ok(code) => code,
        Err(e) => {
            tracing::warn!(error = %e, "DLSS Ray Reconstruction: the guide decode shader did not compile");
            return None;
        }
    };
    // SAFETY: the code and matching root signature stay alive through creation.
    let made = unsafe {
        root_signature(&host.device, &code)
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
    /// The reflections' hit distance in metres (R16F; `DLSSD.SpecularHitDistance`, `crate::rrhit`).
    pub hit_distance: ID3D12Resource,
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

/// Records the decode, returns the outputs and whether a hit-distance snapshot was bound.
/// `depth`, `planes` and `depth_inverted` feed the hit-distance filter and the sky test;
/// `color` feeds the reactive mask.
pub(crate) fn record(
    list: &crate::host::HostList,
    inputs: [&ID3D12Resource; 3],
    albedo_srgb: bool,
    color: Option<&ID3D12Resource>,
    camera: &[[[f32; 4]; 4]; 2],
    size: [u32; 2],
    depth: Option<&ID3D12Resource>,
    planes: [f32; 2],
    depth_inverted: bool,
) -> Result<(Arc<Outputs>, bool), &'static str> {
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
                        hit_distance: o.hit_distance.clone(),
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
                    hit_distance: output(device, size, HIT_DISTANCE_FORMAT)?,
                    reactive: if plan.allocate { Some(output(device, size, REACTIVE_FORMAT)?) } else { None },
                });
                // The old ones go once the lists that named them have run.
                *slot = Some(made.clone());
                made
            }
        }
    };
    // The reflections' hit distance (`crate::rrhit`), Direct-queue serialized single snapshot, and the depth it is filtered by.
    let hit = crate::rrhit::take_for_decode().filter(|h| h.size[0] > 0 && h.size[1] > 0);
    let hit_size = hit.as_ref().map_or([0, 0], |h| h.size);
    let has_hit = hit.is_some();
    let depth_format = depth.and_then(|d| {
        // SAFETY: a live texture's description.
        let desc = unsafe { d.GetDesc() };
        if desc.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D
            || desc.DepthOrArraySize != 1
            || desc.SampleDesc.Count != 1
            || (desc.Flags & D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE) != D3D12_RESOURCE_FLAG_NONE
            || desc.Width < u64::from(size[0])
            || desc.Height < size[1]
        {
            return None;
        }
        depth_view_format(desc.Format)
    });
    let depth = depth.filter(|_| depth_format.is_some());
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
    let hit_pass = HitPass {
        has_hit,
        hit_size,
        planes,
        depth_inverted,
        has_depth: depth.is_some(),
        filter: hit_filter(),
    };
    let words = constants(size, camera, modes, reactive_active, hit_pass);
    let outs: [&ID3D12Resource; 5] = [
        &outputs.albedo,
        &outputs.normal_roughness,
        &outputs.specular,
        &outputs.hit_distance,
        // Bound as a null view when the mask is off: never written then.
        outputs.reactive.as_ref().unwrap_or(&outputs.specular),
    ];
    let present: Vec<&ID3D12Resource> = outs[..4]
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
        // t3 the hit distance snapshot, t4 the depth (null views when absent: they read zero).
        let hit_fmt = hit.as_ref().map_or(DXGI_FORMAT_R16G16B16A16_FLOAT, |h| h.format);
        device.CreateShaderResourceView(hit.as_ref().map(|h| &h.texture), Some(&srv(hit_fmt)), at(3));
        device.CreateShaderResourceView(depth, Some(&srv(depth_format.unwrap_or(DXGI_FORMAT_R32_FLOAT))), at(4));
        // t5 the colour for the reactive mask, a null view when there is none
        // (or the mask is off): the shader reads it only under its flag.
        let color_desc = srv(color.map_or(DXGI_FORMAT_R16G16B16A16_FLOAT, |c| srv_format(c.GetDesc().Format)));
        device.CreateShaderResourceView(color, Some(&color_desc), at(5));
        for (i, out) in outs.iter().enumerate() {
            let desc = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                Format: match i {
                    3 => HIT_DISTANCE_FORMAT,
                    4 => REACTIVE_FORMAT,
                    _ => DXGI_FORMAT_R16G16B16A16_FLOAT,
                },
                ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
                Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                    Texture2D: D3D12_TEX2D_UAV {
                        MipSlice: 0,
                        PlaneSlice: 0,
                    },
                },
            };
            // The mask's slot is a null view when the mask is off.
            let resource = if i == 4 && outputs.reactive.is_none() { None } else { Some(*out) };
            device.CreateUnorderedAccessView(resource, None::<&ID3D12Resource>, Some(&desc), at(5 + i));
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
    if let Some(hit) = hit {
        list.keep(&hit.texture);
    }
    // Hand over the mask only when this call wrote it: a cached mask
    // texture must not be mapped stale on a later colour-less frame.
    if reactive_active || outputs.reactive.is_none() {
        Ok((outputs, has_hit))
    } else {
        Ok((
            Arc::new(Outputs {
                size: outputs.size,
                albedo: outputs.albedo.clone(),
                normal_roughness: outputs.normal_roughness.clone(),
                specular: outputs.specular.clone(),
                hit_distance: outputs.hit_distance.clone(),
                reactive: None,
            }),
            has_hit,
        ))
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
        // forward is +x. World to view is the rotation's transpose.
        let from_world = [[0.0, 0.0, 1.0, 0.0], [0.0, 1.0, 0.0, 0.0], [-1.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0]];
        let to_clip = [[2.0, 0.0, 0.0, 0.0], [0.0, 4.0, 0.0, 0.0], [0.0, 0.0, 0.1, -1.0], [0.0, 0.0, 0.5, 0.0]];
        let m = Modes { envbrdf: true, reactive: true, moire: true };
        let w = constants([1920, 1080], &[from_world, to_clip], m, true, HitPass::default());
        let f = |i: usize| f32::from_bits(w[i]);
        assert_eq!(&w[..8], &[1920, 1080, 0xe0, 0, 0, 0, 0, 0]);
        assert_eq!([f(8), f(9), f(10), f(11)], [0.0, 0.0, -1.0, 2.0]);
        assert_eq!([f(12), f(13), f(14), f(15)], [0.0, 1.0, 0.0, 4.0]);
        assert_eq!([f(16), f(17), f(18), f(19)], [1.0, 0.0, 0.0, 0.0]);
        // Defaults: bare F0, no flags.
        let w = constants([1920, 1080], &[from_world, to_clip], Modes::default(), false, HitPass::default());
        assert_eq!(&w[..8], &[1920, 1080, 0, 0, 0, 0, 0, 0]);
        // Hit/depth/filter bits and planes.
        let hit = HitPass {
            has_hit: true,
            hit_size: [960, 540],
            planes: [0.1, 1000.0],
            depth_inverted: true,
            has_depth: true,
            filter: HitFilter::Legacy,
        };
        let w = constants([1920, 1080], &[from_world, to_clip], Modes::default(), false, hit);
        assert_eq!(w[2], 1 | 2 | 4 | (2 << 3), "hit, inverted, depth, legacy filter");
        assert_eq!(f32::from_bits(w[3]), 0.1);
        assert_eq!(f32::from_bits(w[4]), 1000.0);
        assert_eq!(&w[5..7], &[960, 540]);
        assert_eq!(w[7], 0);
    }

    #[test]
    fn decode_camera_constants_use_world_axes_and_clip_scale() {
        let to_view = [
            [0.0, 0.0, 1.0, 0.0],
            [-1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [12.0, 34.0, 56.0, 1.0],
        ];
        let mut to_clip = [[0.0; 4]; 4];
        to_clip[0][0] = 1.25;
        to_clip[1][1] = 2.5;
        assert_eq!(
            camera_constants(&[to_view, to_clip]).map(f32::from_bits),
            [0.0, -1.0, 0.0, 1.25, 0.0, 0.0, 1.0, 2.5, 1.0, 0.0, 0.0, 0.0],
        );
    }

    #[test]
    fn hit_filter_env_parser_defaults_to_bilateral3_and_supports_nearest_and_legacy() {
        assert_eq!(parse_hit_filter(None), HitFilter::Bilateral3);
        assert_eq!(parse_hit_filter(Some("")), HitFilter::Bilateral3);
        assert_eq!(parse_hit_filter(Some("bilateral3")), HitFilter::Bilateral3);
        assert_eq!(parse_hit_filter(Some("nearest")), HitFilter::Nearest);
        assert_eq!(parse_hit_filter(Some("LEGACY")), HitFilter::Legacy);
        assert_eq!(hit_filter_from_u8(0), HitFilter::Bilateral3);
        assert_eq!(hit_filter_from_u8(1), HitFilter::Nearest);
        assert_eq!(hit_filter_from_u8(2), HitFilter::Legacy);
        assert_eq!(hit_filter_from_u8(9), HitFilter::Bilateral3);
        for (mode, name) in [
            (HitFilter::Bilateral3, "bilateral3"),
            (HitFilter::Nearest, "nearest"),
            (HitFilter::Legacy, "legacy"),
        ] {
            assert_eq!(hit_filter_name(mode), name);
        }
    }

    #[test]
    fn depth_view_format_maps_every_supported_depth_encoding() {
        assert_eq!(depth_view_format(DXGI_FORMAT_R32_TYPELESS), Some(DXGI_FORMAT_R32_FLOAT));
        assert_eq!(depth_view_format(DXGI_FORMAT_D32_FLOAT), Some(DXGI_FORMAT_R32_FLOAT));
        assert_eq!(depth_view_format(DXGI_FORMAT_D32_FLOAT_S8X24_UINT), Some(DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS));
        assert_eq!(depth_view_format(DXGI_FORMAT_R24G8_TYPELESS), Some(DXGI_FORMAT_R24_UNORM_X8_TYPELESS));
        assert_eq!(depth_view_format(DXGI_FORMAT_D16_UNORM), Some(DXGI_FORMAT_R16_UNORM));
        assert_eq!(depth_view_format(DXGI_FORMAT_R8G8B8A8_UNORM), None);
    }

    /// Rust mirror of the shader's active-guide coordinate mapping (`hc`) and depth tap (`dq`).
    fn hit_sample_coord(pixel: [u32; 2], full: [u32; 2], hit: [u32; 2]) -> [u32; 2] {
        let hit_max = [hit[0].saturating_sub(1), hit[1].saturating_sub(1)];
        let map = |p: u32, f: u32, h: u32, m: u32| {
            let uv = (p as f32 + 0.5) / (f as f32);
            ((uv * (h as f32)).floor() as i32).clamp(0, m as i32) as u32
        };
        [
            map(pixel[0], full[0], hit[0], hit_max[0]),
            map(pixel[1], full[1], hit[1], hit_max[1]),
        ]
    }

    fn depth_tap_coord(q: [u32; 2], full: [u32; 2], hit: [u32; 2]) -> [u32; 2] {
        let full_max = [full[0].saturating_sub(1), full[1].saturating_sub(1)];
        let map = |qi: u32, f: u32, h: u32, m: u32| {
            (((2u64 * u64::from(qi) + 1) * u64::from(f) - 1) / (2 * u64::from(h))).min(u64::from(m)) as u32
        };
        [
            map(q[0], full[0], hit[0], full_max[0]),
            map(q[1], full[1], hit[1], full_max[1]),
        ]
    }

    #[test]
    fn hit_guide_uv_mapping_covers_half_res_full_res_and_all_four_quadrants() {
        let full = [1920, 1080];
        let half = [960, 540];
        for px in [0, 1, 479, 480, 959, 960, 1440, 1918, 1919] {
            for py in [0, 1, 269, 270, 539, 540, 810, 1078, 1079] {
                let hc = hit_sample_coord([px, py], full, half);
                assert_eq!(hc, [px >> 1, py >> 1], "half-res mismatch at ({px},{py})");
                assert_eq!(depth_tap_coord(hc, full, half), [hc[0] * 2, hc[1] * 2]);
            }
        }
        for &(full_res, q_points) in &[
            ([1920, 1080], [(100, 100), (1800, 100), (100, 980), (1800, 980), (1919, 1079)]),
            ([2688, 1560], [(10, 10), (2600, 10), (10, 1500), (2600, 1500), (2687, 1559)]),
            ([3840, 2160], [(0, 0), (3839, 0), (0, 2159), (3839, 2159), (2500, 1500)]),
        ] {
            for (px, py) in q_points {
                let hc = hit_sample_coord([px, py], full_res, full_res);
                assert_eq!(hc, [px, py], "full-res quadrant mismatch at ({px},{py})");
                assert_eq!(depth_tap_coord(hc, full_res, full_res), [px, py]);
            }
        }
        for &(fw, fh, hw, hh) in &[
            (1920u32, 1080u32, 960u32, 540u32),
            (1919, 1079, 959, 539),
            (1919, 1079, 960, 540),
            (2689, 1561, 1344, 780),
            (2688, 1560, 2688, 1560),
            (3840, 2160, 3840, 2160),
        ] {
            for qx in 0..hw {
                let dq = depth_tap_coord([qx, 0], [fw, fh], [hw, hh]);
                assert_eq!(hit_sample_coord(dq, [fw, fh], [hw, hh])[0], qx, "roundtrip X failed for {fw}/{hw} at qx={qx}");
            }
            for qy in 0..hh {
                let dq = depth_tap_coord([0, qy], [fw, fh], [hw, hh]);
                assert_eq!(hit_sample_coord(dq, [fw, fh], [hw, hh])[1], qy, "roundtrip Y failed for {fh}/{hh} at qy={qy}");
            }
        }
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
        assert!(s.contains("hit_in : register(t3)") && s.contains("depth_in : register(t4)"));
        assert!(s.contains("hit_distance_out : register(u3)") && s.contains("reactive_out : register(u4)"));
        assert!(s.contains("color_in : register(t5)"));
        assert!(ROOT.contains("numDescriptors=6") && ROOT.contains("numDescriptors=5"));
        assert!(s.contains("flags & 32u") && s.contains("flags & 64u") && s.contains("flags & 128u"));
        assert!(s.contains("hit_distance_out[id.xy] = hit") && s.contains("hit_distance_out[id.xy] = (flags & 1u) != 0u ? 65504.0 : 0.0"));
        assert_eq!(HIT_DISTANCE_FORMAT, DXGI_FORMAT_R16_FLOAT);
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
        crate::wine_hlsl::compile(&source(), s!("larp_rr_decode"), crate::wine_hlsl::Stage::Compute).expect("rrdecode shader compiles");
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
