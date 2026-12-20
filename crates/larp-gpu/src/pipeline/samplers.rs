//! Static samplers given to NVIDIA's Windows driver in one order in every run.
//!
//! The driver gives each distinct static sampler a place in a table of the
//! device's when a root signature with it is made, first come first served,
//! and a compiled pipeline holds its samplers' places. So does its cached
//! blob (`super::blobs`), and the driver takes the blob in a later run
//! whatever the places are then: the pipeline samples through other samplers,
//! with no error. The pipeline workers' order differs from run to run, so a
//! first start was right and the next ones showed blocky shadows and dark
//! skin (gamingwithhomie/larp #1554, #1607; Linux: #1007).
//!
//! Measured on an RTX 5080, driver 617.42: a compute pipeline loaded from its
//! blob read 0.800 for 0.500 with one to thirty other samplers made before
//! its own, and 0.500 with its samplers made first in a fixed order.
//!
//! So every listed sampler ([`LISTED`]) is made right after the device, in
//! the table's order, and kept ([`prime`]). The places are part of a blob's
//! name ([`places`]): blobs written before this are not read.
//!
//! The same idea as Darner's static sampler order (TrustNo1/Darner,
//! GPL-3.0-or-later) and its Wine version in larpcity/larp #1008.
//!
//! The player's anisotropic filtering ([`anisotropy`], `LARP_ANISOTROPY=16` or
//! `16x`) raises the title's anisotropic samplers (filter 0x55) and its
//! repeating trilinear ones ([`raises`]) when pipelines are made; their raised
//! forms are listed after [`TITLE`] ([`ANISOTROPIC_16`]), never in its place,
//! so the title's places and its blobs' names stay as they are when it is off.

use std::sync::{Mutex, OnceLock};

use larp_shader::emit::StaticSampler;
use windows::Win32::Graphics::Direct3D::ID3DBlob;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, IDXGIAdapter1, IDXGIFactory4};

/// Filter, the three address modes, LOD bias (bits), anisotropy, comparison,
/// border, least and greatest LOD (bits).
type Words = [u32; 10];

/// Every static sampler of the title's shaders and of `shaders/replace`
/// (the first 25 from larpcity/larp #1858; the last two pixel-shader samplers
/// are #3431's, added in VODKA's 0.4.1). Append only: an entry's index is its
/// place, which blobs are named by, so the two at the end leave every name
/// of the 25 before them as it was.
const TITLE: [Words; 27] = [
    [0x15, 0x3, 0x3, 0x3, 0x0, 0x1, 0x1, 0x0, 0x0, 0x41400000],
    [0x15, 0x1, 0x1, 0x1, 0x0, 0x1, 0x1, 0x0, 0x0, 0x41400000],
    [0x0, 0x3, 0x3, 0x3, 0x0, 0x1, 0x1, 0x0, 0x0, 0x41400000],
    [0x14, 0x3, 0x3, 0x3, 0x0, 0x1, 0x1, 0x0, 0x0, 0x41400000],
    [0x95, 0x4, 0x4, 0x3, 0x0, 0x1, 0x4, 0x2, 0x0, 0x41400000],
    [0x15, 0x4, 0x4, 0x3, 0x0, 0x1, 0x1, 0x2, 0x0, 0x41400000],
    [0x15, 0x4, 0x4, 0x4, 0x0, 0x1, 0x1, 0x0, 0x0, 0x41400000],
    [0x0, 0x1, 0x1, 0x1, 0x0, 0x1, 0x1, 0x0, 0x0, 0x41400000],
    [0x95, 0x3, 0x3, 0x3, 0x0, 0x1, 0x4, 0x0, 0x0, 0x41400000],
    [0x14, 0x1, 0x1, 0x1, 0x0, 0x1, 0x1, 0x0, 0x0, 0x41400000],
    [0x55, 0x1, 0x1, 0x1, 0x0, 0x4, 0x1, 0x0, 0x0, 0x41400000],
    [0x0, 0x4, 0x4, 0x4, 0x0, 0x1, 0x1, 0x0, 0x0, 0x41400000],
    [0x15, 0x3, 0x1, 0x1, 0x0, 0x1, 0x1, 0x0, 0x0, 0x41400000],
    [0x14, 0x1, 0x1, 0x4, 0x0, 0x1, 0x1, 0x0, 0x0, 0x41400000],
    [0x55, 0x4, 0x4, 0x4, 0x0, 0x4, 0x1, 0x0, 0x0, 0x41400000],
    [0x14, 0x4, 0x4, 0x4, 0x0, 0x1, 0x1, 0x0, 0x0, 0x41400000],
    [0x55, 0x3, 0x3, 0x3, 0x0, 0x4, 0x1, 0x0, 0x0, 0x41400000],
    [0x55, 0x3, 0x3, 0x3, 0x0, 0x8, 0x1, 0x0, 0x0, 0x41400000],
    [0x55, 0x1, 0x1, 0x1, 0xbfc00000, 0x2, 0x1, 0x0, 0x0, 0x41400000],
    [0x15, 0x4, 0x4, 0x4, 0x0, 0x1, 0x1, 0x2, 0x0, 0x41400000],
    [0x15, 0x1, 0x1, 0x1, 0xbf000000, 0x1, 0x1, 0x0, 0x0, 0x41400000],
    [0x15, 0x3, 0x4, 0x1, 0x0, 0x1, 0x1, 0x0, 0x0, 0x41400000],
    [0x15, 0x4, 0x4, 0x1, 0x0, 0x1, 0x1, 0x0, 0x0, 0x41400000],
    [0x0, 0x4, 0x4, 0x1, 0x0, 0x1, 0x1, 0x0, 0x0, 0x41400000],
    [0x15, 0x3, 0x3, 0x1, 0x0, 0x1, 0x1, 0x0, 0x0, 0x41400000],
    // #3431: the remaining two pixel-shader static samplers (linear mirror,
    // point clamp/clamp/wrap). Without them every pipeline that asks for one
    // is named for this run alone and compiled again at every start.
    [0x15, 0x2, 0x2, 0x2, 0x0, 0x1, 0x1, 0x0, 0x0, 0x41400000],
    [0x0, 0x3, 0x3, 0x1, 0x0, 0x1, 0x1, 0x0, 0x0, 0x41400000],
];

/// The title's samplers raised at 16x ([`raised`]), each once, in [`TITLE`]'s
/// order: 1 and 10 (one at 16x), 14, 16 and 17 (one), 18, 20. Listed after
/// [`TITLE`] ([`LISTED`]); append only, as it.
const ANISOTROPIC_16: [Words; 5] = [
    [0x55, 0x1, 0x1, 0x1, 0x0, 0x10, 0x1, 0x0, 0x0, 0x41400000],
    [0x55, 0x4, 0x4, 0x4, 0x0, 0x10, 0x1, 0x0, 0x0, 0x41400000],
    [0x55, 0x3, 0x3, 0x3, 0x0, 0x10, 0x1, 0x0, 0x0, 0x41400000],
    [0x55, 0x1, 0x1, 0x1, 0xbfc00000, 0x10, 0x1, 0x0, 0x0, 0x41400000],
    [0x55, 0x1, 0x1, 0x1, 0xbf000000, 0x10, 0x1, 0x0, 0x0, 0x41400000],
];

/// Every sampler made first, by place: [`TITLE`], then [`ANISOTROPIC_16`].
const LISTED: [Words; TITLE.len() + ANISOTROPIC_16.len()] = {
    let mut out = [[0; 10]; TITLE.len() + ANISOTROPIC_16.len()];
    let mut i = 0;
    while i < out.len() {
        out[i] = if i < TITLE.len() { TITLE[i] } else { ANISOTROPIC_16[i - TITLE.len()] };
        i += 1;
    }
    out
};

/// The run's anisotropy from `LARP_ANISOTROPY` (`16` or `16x`): 0 is the
/// title's own, 16 raises the samplers [`raises`] takes. Fixed at the first
/// read, for the run. Part of the warm manifest's identity
/// (`super::manifest`): it changes blobs' names.
pub(crate) fn anisotropy() -> u32 {
    static RUN: OnceLock<u32> = OnceLock::new();
    *RUN.get_or_init(|| {
        let most = asked(std::env::var("LARP_ANISOTROPY").ok().as_deref());
        if most != 0 {
            tracing::info!(most, "static samplers: the title's anisotropic ones raised");
        }
        most
    })
}

/// `LARP_ANISOTROPY`: `16` or `16x` raises; unset, `0`, `off` and anything
/// else leave the title's own.
fn asked(raw: Option<&str>) -> u32 {
    let Some(text) = raw.map(str::trim) else { return 0 };
    let value = text.strip_suffix(['x', 'X']).unwrap_or(text);
    if value == "16" { 16 } else { 0 }
}

/// The static samplers of a stage as pipelines are made with them this run
/// ([`raised`]). A replacement shader's (`shaders/replace`) stay as written.
pub(crate) fn applied(samplers: &[StaticSampler], replaced: bool) -> Vec<StaticSampler> {
    applied_at(samplers, replaced, anisotropy())
}

/// [`applied`] at `most`.
fn applied_at(samplers: &[StaticSampler], replaced: bool, most: u32) -> Vec<StaticSampler> {
    let most = if replaced { 0 } else { most };
    samplers.iter().map(|s| raised(*s, most)).collect()
}

/// Whether `most` raises `s` ([`raised`]): an anisotropic sampler (filter
/// 0x55) below it, whatever its address modes, or a trilinear one (0x15) on a
/// surface texture: repeating in U and V, comparing never or always, with at
/// least one mip to filter. The trilinear rule is adapted from hodenbaer's
/// (#1578); point, comparison and other samplers stay.
fn raises(s: &StaticSampler, most: u32) -> bool {
    most != 0
        && match s.filter {
            0x55 => s.max_anisotropy < most,
            0x15 => {
                s.address[..2] == [1, 1]
                    && matches!(s.comparison, 1 | 8)
                    && s.min_lod.is_finite()
                    && s.max_lod.is_finite()
                    && s.max_lod - s.min_lod >= 1.0
            }
            _ => false,
        }
}

/// `s` made anisotropic at `most` where it [`raises`] it, its other fields
/// (mip bias, LODs) kept; others, and all at `most` 0, as they are.
fn raised(mut s: StaticSampler, most: u32) -> StaticSampler {
    if raises(&s, most) {
        s.filter = 0x55;
        s.max_anisotropy = most;
    }
    s
}

/// The samplers made, by place, and their root signatures: kept, so that the
/// driver keeps the places.
struct Made {
    samplers: Vec<Words>,
    _roots: Vec<ID3D12RootSignature>,
}

// SAFETY: D3D12 objects are free-threaded; these are only held.
unsafe impl Send for Made {}

/// Set by [`prime`] where the order matters (NVIDIA, native Windows).
static MADE: OnceLock<Mutex<Made>> = OnceLock::new();

/// Makes the title's samplers in their order. Called right after the device
/// is made, before anything else has a static sampler.
pub(crate) fn prime(device: &ID3D12Device) {
    if crate::host::on_wine() || !nvidia(device) {
        return;
    }
    let mut roots = Vec::with_capacity(LISTED.len());
    for w in &LISTED {
        match root_with(device, w) {
            Ok(root) => roots.push(root),
            Err(e) => {
                // The places after it would be off: [`places`] then names
                // every blob for this run alone.
                tracing::warn!(error = %e, sampler = ?w, "static samplers: one was refused, pipelines with any are not kept");
                let _ = MADE.set(Mutex::new(Made { samplers: Vec::new(), _roots: roots }));
                return;
            }
        }
    }
    tracing::info!(samplers = roots.len(), "static samplers: made first, in a fixed order (NVIDIA)");
    let _ = MADE.set(Mutex::new(Made { samplers: LISTED.to_vec(), _roots: roots }));
}

/// What the name of a blob takes besides its root signature: the places of
/// its samplers. Empty without samplers and where the order does not matter.
/// For a sampler not in [`LISTED`] the place is this run's own, and so is the
/// name: a later run never reads the blob. Call before the root signature is
/// made.
pub(crate) fn places(device: &ID3D12Device, samplers: &[StaticSampler]) -> Vec<u8> {
    let Some(made) = MADE.get().filter(|_| !samplers.is_empty()) else {
        return Vec::new();
    };
    let mut made = made.lock().unwrap_or_else(|e| e.into_inner());
    let Made { samplers: list, _roots: roots } = &mut *made;
    places_in(
        list,
        samplers,
        || {
            RUN_OWN.set(true);
            run()
        },
        |w| match root_with(device, w) {
            Ok(root) => roots.push(root),
            Err(e) => tracing::warn!(error = %e, "static samplers: refused"),
        },
    )
}

fn places_in(
    made: &mut Vec<Words>,
    samplers: &[StaticSampler],
    run: impl Fn() -> u128,
    mut unlisted: impl FnMut(&Words),
) -> Vec<u8> {
    if samplers.is_empty() {
        return Vec::new();
    }
    let mut name = b"sampler places".to_vec();
    for s in samplers {
        let w = words(s);
        let place = made.iter().position(|m| *m == w).unwrap_or_else(|| {
            tracing::warn!(sampler = ?w, "static samplers: one not in the list, its pipelines are compiled at every start");
            unlisted(&w);
            made.push(w);
            made.len() - 1
        });
        name.extend((place as u32).to_le_bytes());
        if LISTED.get(place) != Some(&w) {
            name.extend(run().to_le_bytes());
        }
    }
    name
}

thread_local! {
    /// A name [`places`] made on this thread since [`take_run_own`] holds
    /// this run's own number.
    static RUN_OWN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether a name [`places`] made on this thread since the last call holds
/// this run's own number: its blob is never read in a later run, which must
/// not pass the pipeline over for it (`super::manifest`).
pub(crate) fn take_run_own() -> bool {
    RUN_OWN.replace(false)
}

/// What [`places`] puts in this run's names, for the identity of the
/// pipelines' warm manifest (`super::manifest`): nothing where the order does
/// not matter, the places of [`LISTED`] when [`prime`] made it whole, or this
/// run's own places when it refused one or a sampler is not in the list.
pub(crate) fn identity() -> &'static [u8] {
    let Some(made) = MADE.get() else {
        return b"unordered";
    };
    let made = made.lock().unwrap_or_else(|e| e.into_inner());
    if made.samplers.starts_with(&LISTED) {
        b"title places"
    } else {
        b"this run's places"
    }
}

/// A number of this run's own.
fn run() -> u128 {
    static RUN: OnceLock<u128> = OnceLock::new();
    *RUN.get_or_init(|| std::time::UNIX_EPOCH.elapsed().map_or(0, |t| t.as_nanos()) ^ u128::from(std::process::id()) << 96)
}

fn nvidia(device: &ID3D12Device) -> bool {
    // SAFETY: plain calls on live objects.
    unsafe {
        CreateDXGIFactory2::<IDXGIFactory4>(DXGI_CREATE_FACTORY_FLAGS(0))
            .and_then(|f| f.EnumAdapterByLuid::<IDXGIAdapter1>(device.GetAdapterLuid()))
            .and_then(|a| a.GetDesc1())
            .is_ok_and(|d| d.VendorId == 0x10de)
    }
}

fn words(s: &StaticSampler) -> Words {
    let [u, v, w] = s.address;
    [
        s.filter,
        u,
        v,
        w,
        s.mip_lod_bias.to_bits(),
        s.max_anisotropy,
        s.comparison,
        s.border,
        s.min_lod.to_bits(),
        s.max_lod.to_bits(),
    ]
}

/// A root signature with the one static sampler `w`.
fn root_with(device: &ID3D12Device, w: &Words) -> windows::core::Result<ID3D12RootSignature> {
    let sampler = D3D12_STATIC_SAMPLER_DESC {
        Filter: D3D12_FILTER(w[0] as i32),
        AddressU: D3D12_TEXTURE_ADDRESS_MODE(w[1] as i32),
        AddressV: D3D12_TEXTURE_ADDRESS_MODE(w[2] as i32),
        AddressW: D3D12_TEXTURE_ADDRESS_MODE(w[3] as i32),
        MipLODBias: f32::from_bits(w[4]),
        MaxAnisotropy: w[5],
        ComparisonFunc: D3D12_COMPARISON_FUNC(w[6] as i32),
        BorderColor: D3D12_STATIC_BORDER_COLOR(w[7] as i32),
        MinLOD: f32::from_bits(w[8]),
        MaxLOD: f32::from_bits(w[9]),
        ShaderRegister: 0,
        RegisterSpace: 0,
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
    };
    let desc = D3D12_ROOT_SIGNATURE_DESC { NumStaticSamplers: 1, pStaticSamplers: &sampler, ..Default::default() };
    // SAFETY: the description points at `sampler`, which lives through the
    // call; the blob is read before it is released.
    unsafe {
        let mut blob: Option<ID3DBlob> = None;
        D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None)?;
        let blob = blob.ok_or_else(windows::core::Error::empty)?;
        let bytes = std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
        device.CreateRootSignature(0, bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sampler(w: &Words) -> StaticSampler {
        StaticSampler {
            filter: w[0],
            address: [w[1], w[2], w[3]],
            mip_lod_bias: f32::from_bits(w[4]),
            max_anisotropy: w[5],
            comparison: w[6],
            border: w[7],
            min_lod: f32::from_bits(w[8]),
            max_lod: f32::from_bits(w[9]),
        }
    }

    #[test]
    fn the_titles_samplers_are_distinct() {
        let distinct: std::collections::HashSet<_> = TITLE.iter().collect();
        assert_eq!(distinct.len(), TITLE.len());
    }

    /// Needs an NVIDIA card: every listed sampler is accepted and has its
    /// index as its place; one not listed gets a name of this run's own.
    #[test]
    #[ignore = "needs an NVIDIA card"]
    fn places_are_the_lists() {
        let device = &crate::host::host().expect("a device").device;
        for (i, w) in LISTED.iter().enumerate() {
            let name = places(device, &[sampler(w)]);
            assert_eq!(name, [b"sampler places".as_slice(), &(i as u32).to_le_bytes()].concat());
        }
        let mut other = TITLE[0];
        other[4] = 0.25f32.to_bits();
        let name = places(device, &[sampler(&other)]);
        assert_eq!(name.len(), 14 + 4 + 16);
        assert_eq!(name, places(device, &[sampler(&other)]));
        assert!(places(device, &[]).is_empty());
    }

    #[test]
    fn raised_samplers_are_listed_after_the_titles_whose_places_stay() {
        // The title's places are its own, first; the raised forms follow, each once.
        assert_eq!(LISTED[..TITLE.len()], TITLE);
        let mut expected: Vec<Words> = Vec::new();
        for w in TITLE.iter().map(|w| words(&raised(sampler(w), 16))).filter(|w| !TITLE.contains(w)) {
            if !expected.contains(&w) {
                expected.push(w);
            }
        }
        assert_eq!(expected, ANISOTROPIC_16);
        let distinct: std::collections::HashSet<_> = LISTED.iter().collect();
        assert_eq!(distinct.len(), LISTED.len());
        // Which of the title's are raised: its anisotropic ones, and its
        // trilinear ones that repeat in U and V; all stay at 0.
        let raised_at: Vec<usize> = (0..TITLE.len()).filter(|&i| raises(&sampler(&TITLE[i]), 16)).collect();
        assert_eq!(raised_at, [1, 10, 14, 16, 17, 18, 20]);
        for (i, w) in TITLE.iter().enumerate() {
            let mut expected = *w;
            if raised_at.contains(&i) {
                (expected[0], expected[5]) = (0x55, 16);
            }
            assert_eq!(words(&raised(sampler(w), 16)), expected, "{i}");
            assert_eq!(words(&raised(sampler(w), 0)), *w);
        }
        // A trilinear one without a mip to filter, or comparing, stays.
        let mut short = sampler(&TITLE[1]);
        short.max_lod = 0.5;
        let mut comparing = sampler(&TITLE[1]);
        comparing.comparison = 4;
        assert!(!raises(&short, 16) && !raises(&comparing, 16));
        // At 16x a replacement shader's stay as written, the title's do not.
        let all = TITLE.map(|w| sampler(&w));
        assert_eq!(applied_at(&all, true, 16), all);
        assert_ne!(applied_at(&all, false, 16), all);
        // Every raised sampler has a listed place: no run's own number, nothing made.
        let mut made = LISTED.to_vec();
        for (i, w) in TITLE.iter().enumerate() {
            let up = raised(sampler(w), 16);
            let name = places_in(&mut made, &[up], || unreachable!(), |_| unreachable!());
            let place = LISTED.iter().position(|l| *l == words(&up)).unwrap();
            assert_eq!(place == i, !raised_at.contains(&i));
            assert!(name.ends_with(&(place as u32).to_le_bytes()));
            assert_eq!(name.len(), b"sampler places".len() + 4);
        }
        assert_eq!(made.len(), LISTED.len());
    }

    #[test]
    fn anisotropy_is_16_for_16_or_16x_only() {
        for raw in ["16", "16x", "16X", " 16 ", " 16x "] {
            assert_eq!(asked(Some(raw)), 16, "{raw:?}");
        }
        for raw in [
            None,
            Some(""),
            Some("0"),
            Some("off"),
            Some("2"),
            Some("4"),
            Some("8"),
            Some("32"),
            Some("16xx"),
            Some("auto"),
        ] {
            assert_eq!(asked(raw), 0, "{raw:?}");
        }
    }
}
