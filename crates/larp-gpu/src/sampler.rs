//! Samplers as the host describes them, from the console's sampler
//! description (`CreateSamplerX`), which names the hardware's sampler
//! fields. (Immediate samplers in shader code come decoded with the
//! translation.)

use std::sync::OnceLock;

use windows::Win32::Graphics::Direct3D12::*;

/// The fields both forms share.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Fields {
    /// Point 0, bilinear 1, anisotropic point 2, anisotropic bilinear 3.
    mag: u32,
    min: u32,
    /// None 0, point 1, linear 2.
    mip: u32,
    /// Plain 0, minimum 1, maximum 2.
    mode: u32,
    /// Host address modes.
    address: [u32; 3],
    anisotropy: u32,
    /// Host comparison function.
    compare: u32,
    min_lod: f32,
    max_lod: f32,
    bias: f32,
    border: [f32; 4],
}

impl Fields {
    /// Whether this sampler is the console's one-tap point sampler:
    /// CreateSamplerX encodes point sampling as anisotropic point on both
    /// axes. At 1x this is one point tap; D3D12's anisotropic filter would
    /// blend neighbouring texels and force linear mip filtering.
    /// (Legend v0.3.0 / GimzzyLarp V4.8, GPL-3.0-or-later.)
    fn is_point_1x(&self) -> bool {
        self.mag == 2 && self.min == 2 && self.anisotropy == 1
    }

    /// Converts console sampler fields into a sanitized D3D12 descriptor.
    ///
    /// `aniso_point_mip`: whether the host supports anisotropic filtering
    /// with point mips ([`aniso_point_mip`]).
    fn host(&self, aniso_point_mip: bool) -> D3D12_SAMPLER_DESC {
        if !sanitize_on() {
            return self.host_plain();
        }
        self.sanitized(aniso_point_mip, point_1x_on())
    }

    /// The sanitized descriptor; `point_1x` lets a one-tap point sampler
    /// stay a point sampler rather than become anisotropic.
    fn sanitized(&self, aniso_point_mip: bool, point_1x: bool) -> D3D12_SAMPLER_DESC {
        let linear = |f: u32| u32::from(f == 1 || f == 3);
        let point_1x = point_1x && self.is_point_1x();
        let aniso = !point_1x && (self.mag >= 2 || self.min >= 2);
        // The console compares when the instruction says so, with the
        // sampler's function; the host needs a comparison sampler for that.
        // A sampler given a real test (less ... greater-or-equal) is one;
        // never, always and none are plain samplers.
        const LESS: u32 = 2;
        const GREATER_EQUAL: u32 = 7;
        let compares = (LESS..=GREATER_EQUAL).contains(&self.compare);
        let reduction = match self.mode {
            1 => 2,
            2 => 3,
            _ => u32::from(compares),
        };
        let filter = if aniso {
            // Anisotropic with point mips where the host supports it
            // (`D3D12_OPTIONS19::AnisoFilterWithPointMipSupported`); else
            // with linear mips (`0x55`), the nearest legal filter.
            0x54 | u32::from(self.mip == 2 || !aniso_point_mip)
        } else {
            linear(self.min) << 4 | linear(self.mag) << 2 | u32::from(self.mip == 2)
        };
        let min_lod = finite_lod(self.min_lod, 0.0);
        // Without a mip filter the console clamps sampling to `min_lod`.
        let max_lod = if self.mip == 0 {
            min_lod
        } else {
            finite_lod(self.max_lod, min_lod).max(min_lod)
        };
        D3D12_SAMPLER_DESC {
            Filter: D3D12_FILTER((reduction << 7 | filter) as i32),
            AddressU: address_mode(self.address[0]),
            AddressV: address_mode(self.address[1]),
            AddressW: address_mode(self.address[2]),
            MipLODBias: if self.bias.is_nan() {
                0.0
            } else {
                self.bias
                    .clamp(D3D12_MIP_LOD_BIAS_MIN, D3D12_MIP_LOD_BIAS_MAX)
            },
            MaxAnisotropy: if aniso {
                self.anisotropy.clamp(1, 16)
            } else {
                1
            },
            ComparisonFunc: if reduction == 1 {
                comparison_func(self.compare)
            } else {
                D3D12_COMPARISON_FUNC_NEVER
            },
            BorderColor: self.border.map(border_component),
            MinLOD: min_lod,
            MaxLOD: max_lod,
        }
    }
}

impl Fields {
    /// The descriptor as before the sanitizing port (`LARP_SAMPLER_SANITIZE=0`).
    fn host_plain(&self) -> D3D12_SAMPLER_DESC {
        self.plain(point_1x_on())
    }

    /// The plain descriptor, `point_1x` choosing one-tap point handling.
    fn plain(&self, point_1x: bool) -> D3D12_SAMPLER_DESC {
        let linear = |f: u32| u32::from(f == 1 || f == 3);
        let point_1x = point_1x && self.is_point_1x();
        let aniso = !point_1x && (self.mag >= 2 || self.min >= 2);
        const LESS: u32 = 2;
        const GREATER_EQUAL: u32 = 7;
        let compares = (LESS..=GREATER_EQUAL).contains(&self.compare);
        let reduction = match self.mode {
            1 => 2,
            2 => 3,
            _ => u32::from(compares),
        };
        let filter = if aniso {
            0x55
        } else {
            linear(self.min) << 4 | linear(self.mag) << 2 | u32::from(self.mip == 2)
        };
        D3D12_SAMPLER_DESC {
            Filter: D3D12_FILTER((reduction << 7 | filter) as i32),
            AddressU: D3D12_TEXTURE_ADDRESS_MODE(self.address[0] as i32),
            AddressV: D3D12_TEXTURE_ADDRESS_MODE(self.address[1] as i32),
            AddressW: D3D12_TEXTURE_ADDRESS_MODE(self.address[2] as i32),
            MipLODBias: self.bias,
            MaxAnisotropy: if aniso { self.anisotropy.clamp(1, 16) } else { 1 },
            ComparisonFunc: D3D12_COMPARISON_FUNC(self.compare.max(1) as i32),
            BorderColor: self.border,
            MinLOD: self.min_lod,
            MaxLOD: if self.mip == 0 { self.min_lod } else { self.max_lod },
        }
    }
}

/// `LARP_SAMPLER_SANITIZE` (default on, `0`/`off` restores): sanitized sampler descriptors
/// and anisotropic filtering with point mips where the host supports it. Read once.
fn sanitize_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::said_switch("LARP_SAMPLER_SANITIZE", crate::switch_on("LARP_SAMPLER_SANITIZE"), "sampler sanitizing"))
}

/// `LARP_SAMPLER_POINT_1X` (default on, `0`/`off` restores): a console point
/// sampler at 1x anisotropy (both axes anisotropic point, anisotropy 1) is a
/// single point tap, not an anisotropic filter, in both descriptor paths.
/// Source: Legend v0.3.0 (4357d25), GimzzyLarp V4.8, GPL-3.0-or-later. Read once.
fn point_1x_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::said_switch("LARP_SAMPLER_POINT_1X", crate::switch_on("LARP_SAMPLER_POINT_1X"), "sampler one-tap point"))
}

/// Queries `device` directly for `D3D12_OPTIONS19::AnisoFilterWithPointMipSupported`.
/// Older runtimes may reject `D3D12_FEATURE_D3D12_OPTIONS19`, which means no.
fn query_aniso_point_mip(device: &ID3D12Device) -> bool {
    let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS19::default();
    // SAFETY: `device` is a live shared `ID3D12Device` COM reference upheld by
    // the caller, `options` is an initialized stack-local
    // `D3D12_FEATURE_DATA_D3D12_OPTIONS19` exclusively owned here, and the
    // `D3D12_FEATURE_D3D12_OPTIONS19` query matches its exact type and byte
    // size. Older runtimes may fail the query, which maps to unsupported.
    unsafe {
        device.CheckFeatureSupport(
            D3D12_FEATURE_D3D12_OPTIONS19,
            (&raw mut options).cast(),
            size_of_val(&options) as u32,
        )
    }
    .is_ok()
        && options.AnisoFilterWithPointMipSupported.as_bool()
}

/// Whether `device` filters anisotropically with point mips
/// (`D3D12_OPTIONS19`, optional): queried once for the host device. Older
/// runtimes do not know the query, which means no.
pub(crate) fn aniso_point_mip(device: &ID3D12Device) -> bool {
    if !sanitize_on() {
        return false;
    }
    static SUPPORTED: OnceLock<bool> = OnceLock::new();
    *SUPPORTED.get_or_init(|| query_aniso_point_mip(device))
}

/// Maps a console address mode (`1..=5`) to host D3D12, falling back to `CLAMP`.
fn address_mode(mode: u32) -> D3D12_TEXTURE_ADDRESS_MODE {
    match mode {
        1..=5 => D3D12_TEXTURE_ADDRESS_MODE(mode as i32),
        _ => D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
    }
}

/// Maps a console comparison function (`1..=8`) to host D3D12, falling back to `NEVER`.
fn comparison_func(func: u32) -> D3D12_COMPARISON_FUNC {
    match func {
        1..=8 => D3D12_COMPARISON_FUNC(func as i32),
        _ => D3D12_COMPARISON_FUNC_NEVER,
    }
}

/// Sanitizes an LOD bound for D3D12, substituting `fallback` for `NaN` and clamping infinities.
fn finite_lod(value: f32, fallback: f32) -> f32 {
    if value.is_nan() {
        fallback
    } else {
        value.clamp(-D3D12_FLOAT32_MAX, D3D12_FLOAT32_MAX)
    }
}

/// Sanitizes a border color component for D3D12, replacing `NaN` with `0.0` and clamping to `[0.0, 1.0]`.
fn border_component(value: f32) -> f32 {
    if value.is_nan() {
        0.0
    } else {
        value.clamp(
            D3D12_MIN_BORDER_COLOR_COMPONENT,
            D3D12_MAX_BORDER_COLOR_COMPONENT,
        )
    }
}

/// `LARP_SAMPLER_UPSCALER_BIAS` (default off; `1`/`on`/`true`/`yes` enables):
/// the console sampler's second LOD bias is added to the first. Source: VIvidia
/// f96e81f (RedLightDOWN), GPL-3.0; only that fork reads the word, and the
/// effect on the picture is not checked on the rig.
fn parse_upscaler_bias(value: Option<&str>) -> bool {
    matches!(
        value.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("1" | "on" | "true" | "yes")
    )
}

fn upscaler_bias_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = parse_upscaler_bias(std::env::var("LARP_SAMPLER_UPSCALER_BIAS").ok().as_deref());
        crate::said_switch("LARP_SAMPLER_UPSCALER_BIAS", on, "sampler second LOD bias")
    })
}

/// The host's LOD bias for a console sampler's two: VIvidia found the title
/// puts its upscaler's bias in the second (about -1.58 at two thirds scale,
/// -2 at half), which was dropped, so textures were soft under an upscaler.
/// The second is held to the console field's range and the sum to the host's;
/// a second that is not a number adds nothing.
fn level_bias(first: f32, second: f32) -> f32 {
    let second = if second.is_nan() { 0.0 } else { second.clamp(-2.0, 1.9375) };
    if second == 0.0 {
        return first;
    }
    (first + second).clamp(-16.0, 15.99)
}

/// The console's sampler description (27 words): flags, magnification,
/// minification, mip and depth filters, filter mode, three address modes,
/// minimum and maximum LOD, LOD bias, secondary bias, anisotropy, its bias
/// and threshold, comparison, border color, then tuning words.
fn console_fields(words: &[u32; 27]) -> Fields {
    let f = |i: usize| f32::from_bits(words[i]);
    Fields {
        mag: words[1],
        min: words[2],
        mip: words[3],
        mode: words[5],
        address: [words[6], words[7], words[8]],
        min_lod: f(9),
        max_lod: f(10),
        bias: if upscaler_bias_on() { level_bias(f(11), f(12)) } else { f(11) },
        anisotropy: words[13],
        compare: words[16],
        border: [f(17), f(18), f(19), f(20)],
    }
}

/// Dynamic descriptors only. The upstream idea is from VIctory Bogdy via
/// ka1qux/clancy-larp 305adda and 7e77c9c1 (GPL-3.0). Opt in at launch.
/// Apply after the point-tap correction and the device capability check, so the
/// floor cannot turn a point or linear lookup into an anisotropic one.
pub(crate) fn dynamic(words: &[u32; 27], aniso_point_mip: bool) -> D3D12_SAMPLER_DESC {
    static FLOOR: OnceLock<u32> = OnceLock::new();
    let floor = *FLOOR.get_or_init(|| {
        let value = requested_floor(std::env::var("LARP_ANISOTROPY").ok().as_deref());
        if value > 0 {
            tracing::info!(floor = value, "dynamic texture sampler anisotropy floor");
        }
        value
    });
    let fields = console_fields(words);
    with_floor(&fields, fields.host(aniso_point_mip), floor)
}

fn requested_floor(raw: Option<&str>) -> u32 {
    let Some(text) = raw.map(str::trim) else { return 0 };
    let value = text.strip_suffix(['x', 'X']).unwrap_or(text);
    value.parse::<u32>().ok().filter(|n| (2..=16).contains(n)).unwrap_or(0)
}

fn with_floor(fields: &Fields, mut desc: D3D12_SAMPLER_DESC, floor: u32) -> D3D12_SAMPLER_DESC {
    // Ordinary anisotropy with point or linear mip selection. Comparison, minimum
    // and maximum reduction have different filter codes and keep the original.
    // Keep the original point tap even when LARP_SAMPLER_POINT_1X=0 lets
    // the host encode it as a one-tap anisotropic sampler.
    if floor > 0 && !fields.is_point_1x() && matches!(desc.Filter.0, 0x54 | 0x55) {
        desc.MaxAnisotropy = desc.MaxAnisotropy.max(floor.min(16));
    }
    desc
}

#[cfg(test)]
mod tests {
    use super::*;

    fn console(words: &[u32; 27], aniso_point_mip: bool) -> D3D12_SAMPLER_DESC {
        console_fields(words).host(aniso_point_mip)
    }

    /// Creates an isolated D3D12 device (default adapter, then WARP) without
    /// touching `crate::host` or `aniso_point_mip`'s `OnceLock`, returning
    /// `None` when no D3D12 device is available.
    fn bare_d3d12_device() -> Option<ID3D12Device> {
        use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
        use windows::Win32::Graphics::Dxgi::{
            CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, IDXGIAdapter1, IDXGIFactory4,
        };

        let mut device: Option<ID3D12Device> = None;
        // SAFETY: `None` selects the default adapter and `&mut device` is a
        // valid stack out-pointer for the newly created COM interface.
        if unsafe { D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_0, &mut device) }.is_ok()
            && let Some(device) = device
        {
            return Some(device);
        }
        let mut warp: Option<ID3D12Device> = None;
        // SAFETY: valid DXGI flags and stack out-pointers; `adapter` stays
        // live through `D3D12CreateDevice`.
        unsafe {
            let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).ok()?;
            let adapter: IDXGIAdapter1 = factory.EnumWarpAdapter().ok()?;
            D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_12_0, &mut warp).ok()?;
        }
        warp
    }

    #[test]
    fn console_descriptions_decode() {
        let mut w = [0u32; 27];
        w[1] = 1; // bilinear magnification
        w[2] = 0; // point minification
        w[3] = 2; // linear mips
        w[6..9].copy_from_slice(&[3, 3, 3]);
        w[10] = 1000.0f32.to_bits();
        let d = console(&w, true);
        assert_eq!(d.Filter.0, 0x5, "min point, mag and mip linear");
        assert_eq!(d.AddressW, D3D12_TEXTURE_ADDRESS_MODE_CLAMP);
        assert_eq!(d.MaxLOD, 1000.0);
        // A less-or-equal test makes a comparison sampler; never and always do not.
        w[16] = 4;
        assert_eq!(console(&w, true).Filter.0, 0x85);
        assert_eq!(
            console(&w, true).ComparisonFunc,
            D3D12_COMPARISON_FUNC_LESS_EQUAL
        );
        w[16] = 1;
        assert_eq!(console(&w, true).Filter.0, 0x5);
        w[16] = 8;
        assert_eq!(console(&w, true).Filter.0, 0x5);
        assert_eq!(console(&w, true).ComparisonFunc, D3D12_COMPARISON_FUNC_NEVER);
    }

    #[test]
    fn upscaler_bias_is_opt_in_default_off() {
        for off in [None, Some(""), Some("0"), Some("off"), Some("FALSE"), Some(" no "), Some("2")] {
            assert!(!parse_upscaler_bias(off), "{off:?}");
        }
        for on in [Some("1"), Some(" on "), Some("TRUE"), Some("Yes")] {
            assert!(parse_upscaler_bias(on), "{on:?}");
        }
    }

    #[test]
    fn the_second_bias_is_added_within_its_range() {
        assert_eq!(level_bias(0.0, 0.0), 0.0);
        assert_eq!(level_bias(-0.5, -1.5), -2.0);
        assert_eq!(level_bias(0.0, -9.0), -2.0);
        assert_eq!(level_bias(0.0, 9.0), 1.9375);
        assert_eq!(level_bias(1.0, f32::NAN), 1.0);
        assert_eq!(level_bias(-15.5, -2.0), -16.0);
    }

    #[test]
    fn texture_floor_is_opt_in_and_has_no_effect_on_special_samplers() {
        assert_eq!(requested_floor(None), 0);
        for off in ["0", "off", "title", "1", "17", "8xx", "2 x", "-1", ""] {
            assert_eq!(requested_floor(Some(off)), 0);
        }
        for (text, n) in [(" 2 ", 2), ("4X", 4), ("8x", 8), ("16", 16)] {
            assert_eq!(requested_floor(Some(text)), n);
        }
        let mut words = [0u32; 27];
        (words[1], words[2], words[3], words[13]) = (3, 3, 1, 4);
        for supported in [true, false] {
            let original = console(&words, supported);
            assert_eq!(with_floor(&console_fields(&words), original, 0), original);
            assert_eq!(with_floor(&console_fields(&words), original, 2), original);
            for floor in [8, 16, u32::MAX] {
                let mut expected = original;
                expected.MaxAnisotropy = floor.min(16);
                assert_eq!(with_floor(&console_fields(&words), original, floor), expected);
            }
        }
        for (xy, mode, compare, taps) in [
            (0, 0, 0, 1), (1, 0, 0, 1), (2, 0, 0, 1),
            (3, 1, 0, 2), (3, 2, 0, 2), (3, 0, 4, 2),
        ] {
            (words[1], words[2], words[5], words[16], words[13]) = (xy, xy, mode, compare, taps);
            let original = console(&words, true);
            assert_eq!(with_floor(&console_fields(&words), original, 16), original);
        }
    }

    #[test]
    fn texture_floor_respects_point_taps_even_with_the_legacy_mapping() {
        let fields = one_tap_fields();
        for point_1x in [true, false] {
            for desc in [fields.sanitized(true, point_1x), fields.plain(point_1x)] {
                assert_eq!(with_floor(&fields, desc, 16), desc);
            }
        }
    }

    #[test]
    fn anisotropy_is_clamped_to_d3d12_limits() {
        let mut w = [0u32; 27];
        w[1] = 2; // anisotropic magnification
        for (requested, expected) in [(0, 1), (1, 1), (16, 16), (17, 16)] {
            w[13] = requested;
            assert_eq!(console(&w, true).MaxAnisotropy, expected);
        }

        w[1] = 1; // non-anisotropic filters always use the D3D12 minimum
        w[13] = 17;
        assert_eq!(console(&w, true).MaxAnisotropy, 1);
    }

    #[test]
    fn anisotropic_samplers_keep_point_mips_where_the_host_can() {
        let mut w = [0u32; 27];
        w[1] = 3; // anisotropic bilinear magnification
        w[2] = 3; // and minification
        w[13] = 8;
        for (mip, supported, filter) in [
            (1, true, 0x54),
            (1, false, 0x55),
            (2, true, 0x55),
            (2, false, 0x55),
            (0, true, 0x54),
            (0, false, 0x55),
        ] {
            w[3] = mip;
            let d = console(&w, supported);
            assert_eq!(
                d.Filter.0, filter,
                "mip filter {mip}, point-mip support {supported}"
            );
            assert_eq!(d.MaxAnisotropy, 8);
        }
        w[3] = 1;
        w[16] = 4; // less or equal: a comparison sampler
        assert_eq!(console(&w, true).Filter.0, 0xd4);
        assert_eq!(console(&w, false).Filter.0, 0xd5);
        w[16] = 0;
        w[5] = 2; // maximum reduction
        assert_eq!(console(&w, true).Filter.0, 0x1d4);
        assert_eq!(console(&w, false).Filter.0, 0x1d5);
        w[5] = 1; // minimum reduction
        assert_eq!(console(&w, true).Filter.0, 0x154);
        assert_eq!(console(&w, false).Filter.0, 0x155);
    }

    #[test]
    fn the_host_takes_its_anisotropic_samplers() {
        let Some(device) = bare_d3d12_device() else {
            eprintln!("skipped: no D3D12 device available");
            return;
        };
        let supported = query_aniso_point_mip(&device);
        let mut w = [0u32; 27];
        (w[1], w[2], w[3], w[13]) = (3, 3, 1, 4);
        let point_fields = console_fields(&w);
        let point_mip = console(&w, supported);
        assert_eq!(point_mip.Filter.0, if supported { 0x54 } else { 0x55 });

        w[3] = 2;
        let linear_mip = console(&w, supported);
        assert_eq!(linear_mip.Filter.0, 0x55);

        let mut bad = [0u32; 27];
        bad[6..9].copy_from_slice(&[0, 6, 99]);
        bad[9] = f32::NAN.to_bits();
        bad[10] = f32::INFINITY.to_bits();
        bad[11] = f32::NAN.to_bits();
        bad[16] = u32::MAX;
        let sanitized = console(&bad, supported);

        let heap_desc = D3D12_DESCRIPTOR_HEAP_DESC {
            Type: D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER,
            NumDescriptors: 1,
            Flags: D3D12_DESCRIPTOR_HEAP_FLAG_NONE,
            NodeMask: 0,
        };
        // SAFETY: `device` is a live `ID3D12Device` created above, and `heap`
        // owns a 1-slot sampler heap whose start handle is valid for
        // `CreateSampler`.
        unsafe {
            let heap: ID3D12DescriptorHeap = device
                .CreateDescriptorHeap(&heap_desc)
                .expect("create sampler descriptor heap");
            let slot = heap.GetCPUDescriptorHandleForHeapStart();
            device.CreateSampler(&point_mip, slot);
            device.CreateSampler(&linear_mip, slot);
            device.CreateSampler(&with_floor(&point_fields, point_mip, 16), slot);
            device.CreateSampler(&with_floor(&console_fields(&w), linear_mip, 16), slot);
            device.CreateSampler(&sanitized, slot);
            let reason = device.GetDeviceRemovedReason();
            assert!(
                reason.is_ok(),
                "point-mip support {supported}: {reason:?}"
            );
        }
    }

    #[test]
    fn mip_none_clamps_to_min_lod_and_inverted_lod_range_clamps() {
        let mut w = [0u32; 27];
        w[3] = 0; // mip none
        w[9] = 3.0f32.to_bits();
        w[10] = 8.0f32.to_bits();
        let d = console(&w, true);
        assert_eq!((d.MinLOD, d.MaxLOD), (3.0, 3.0));

        w[9] = f32::NAN.to_bits();
        w[10] = 8.0f32.to_bits();
        let d = console(&w, true);
        assert_eq!((d.MinLOD, d.MaxLOD), (0.0, 0.0));

        w[9] = f32::INFINITY.to_bits();
        w[10] = 8.0f32.to_bits();
        let d = console(&w, true);
        assert_eq!((d.MinLOD, d.MaxLOD), (D3D12_FLOAT32_MAX, D3D12_FLOAT32_MAX));

        w[3] = 2; // linear mips
        w[9] = 4.0f32.to_bits();
        w[10] = 1.0f32.to_bits();
        let d = console(&w, true);
        assert_eq!((d.MinLOD, d.MaxLOD), (4.0, 4.0));

        w[9] = f32::NAN.to_bits();
        w[10] = f32::INFINITY.to_bits();
        let d = console(&w, true);
        assert_eq!((d.MinLOD, d.MaxLOD), (0.0, D3D12_FLOAT32_MAX));

        w[9] = 2.5f32.to_bits();
        w[10] = f32::NAN.to_bits();
        let d = console(&w, true);
        assert_eq!((d.MinLOD, d.MaxLOD), (2.5, 2.5));

        w[9] = f32::NEG_INFINITY.to_bits();
        w[10] = f32::NEG_INFINITY.to_bits();
        let d = console(&w, true);
        assert_eq!(
            (d.MinLOD, d.MaxLOD),
            (-D3D12_FLOAT32_MAX, -D3D12_FLOAT32_MAX)
        );
    }

    #[test]
    fn bias_address_and_comparison_stay_in_host_bounds() {
        let mut w = [0u32; 27];
        w[6..9].copy_from_slice(&[0, 6, 3]);
        w[11] = 24.0f32.to_bits();
        w[16] = 99;
        let d = console(&w, true);
        assert_eq!(d.MipLODBias, D3D12_MIP_LOD_BIAS_MAX);
        assert_eq!(
            [d.AddressU, d.AddressV, d.AddressW],
            [D3D12_TEXTURE_ADDRESS_MODE_CLAMP; 3]
        );
        assert_eq!(d.ComparisonFunc, D3D12_COMPARISON_FUNC_NEVER);

        w[11] = (-24.0f32).to_bits();
        w[5] = 1; // minimum reduction
        w[16] = 4; // less-or-equal, ignored when reduction != 1
        let d = console(&w, true);
        assert_eq!(d.MipLODBias, D3D12_MIP_LOD_BIAS_MIN);
        assert_eq!(d.ComparisonFunc, D3D12_COMPARISON_FUNC_NEVER);

        w[11] = f32::NAN.to_bits();
        w[5] = 0; // plain mode, reduction == 1 from compare == 4
        w[6..9].copy_from_slice(&[1, 4, 5]);
        w[16] = 4;
        let d = console(&w, true);
        assert_eq!(d.MipLODBias, 0.0);
        assert_eq!(
            [d.AddressU, d.AddressV, d.AddressW],
            [
                D3D12_TEXTURE_ADDRESS_MODE_WRAP,
                D3D12_TEXTURE_ADDRESS_MODE_BORDER,
                D3D12_TEXTURE_ADDRESS_MODE_MIRROR_ONCE,
            ]
        );
        assert_eq!(d.ComparisonFunc, D3D12_COMPARISON_FUNC_LESS_EQUAL);
    }

    #[test]
    fn comparison_func_rejects_out_of_range_values() {
        assert_eq!(comparison_func(0), D3D12_COMPARISON_FUNC_NEVER);
        for valid in 1..=8 {
            assert_eq!(comparison_func(valid), D3D12_COMPARISON_FUNC(valid as i32));
        }
        assert_eq!(comparison_func(9), D3D12_COMPARISON_FUNC_NEVER);
        assert_eq!(comparison_func(u32::MAX), D3D12_COMPARISON_FUNC_NEVER);

        let mut w = [0u32; 27];
        for valid_compare in 2..=7 {
            w[16] = valid_compare;
            let d = console(&w, true);
            assert_eq!(
                d.ComparisonFunc,
                D3D12_COMPARISON_FUNC(valid_compare as i32)
            );
            assert_eq!(
                (d.Filter.0 >> 7) & 3,
                1,
                "compare={valid_compare} must select comparison reduction"
            );
        }
        for invalid in [0u32, 1, 8, 9, 10, u32::MAX] {
            w[16] = invalid;
            let d = console(&w, true);
            assert_eq!(d.ComparisonFunc, D3D12_COMPARISON_FUNC_NEVER);
            assert_eq!(
                (d.Filter.0 >> 7) & 3,
                0,
                "compare={invalid} must not set comparison reduction"
            );
        }
    }

    #[test]
    fn border_color_components_sanitize_nan_inf_and_out_of_range() {
        let mut w = [0u32; 27];
        w[6..9].copy_from_slice(&[4, 4, 4]); // BORDER
        for (i, value) in [f32::NAN, f32::NEG_INFINITY, f32::INFINITY, 2.5]
            .into_iter()
            .enumerate()
        {
            w[17 + i] = value.to_bits();
        }
        let d = console(&w, true);
        assert_eq!(
            [d.AddressU, d.AddressV, d.AddressW],
            [D3D12_TEXTURE_ADDRESS_MODE_BORDER; 3]
        );
        assert_eq!(d.BorderColor, [0.0, 0.0, 1.0, 1.0]);

        for (i, value) in [-0.25f32, 0.0, 0.5, 1.0].into_iter().enumerate() {
            w[17 + i] = value.to_bits();
        }
        let d = console(&w, true);
        assert_eq!(d.BorderColor, [0.0, 0.0, 0.5, 1.0]);
    }

    #[test]
    fn max_anisotropy_clamps_boundary_values() {
        let mut w = [0u32; 27];
        w[1] = 3; // anisotropic bilinear magnification
        w[2] = 3; // and minification
        for (raw, expected) in [(0, 1), (1, 1), (16, 16), (17, 16)] {
            w[13] = raw;
            assert_eq!(
                console(&w, true).MaxAnisotropy,
                expected,
                "anisotropic raw anisotropy {raw}"
            );
        }

        // Non-anisotropic samplers ignore console anisotropy and clamp to 1.
        w[1] = 1; // bilinear
        w[2] = 1;
        w[13] = 16;
        assert_eq!(console(&w, true).MaxAnisotropy, 1);
    }

    fn one_tap_fields() -> Fields {
        Fields {
            mag: 2,
            min: 2,
            mip: 1,
            mode: 0,
            address: [1, 1, 1],
            anisotropy: 1,
            compare: 0,
            min_lod: 0.0,
            max_lod: 12.0,
            bias: 0.0,
            border: [0.0; 4],
        }
    }

    #[test]
    fn one_tap_point_is_point_in_both_paths_and_the_switch_restores_anisotropy() {
        let f = one_tap_fields();
        assert!(f.is_point_1x());
        // On: one point tap, anisotropy 1, requested mip filter and LOD range kept.
        for desc in [f.sanitized(true, true), f.plain(true)] {
            assert_eq!(desc.Filter, D3D12_FILTER_MIN_MAG_MIP_POINT);
            assert_eq!(desc.MaxAnisotropy, 1);
            assert_eq!((desc.MinLOD, desc.MaxLOD), (0.0, 12.0));
        }
        let mut linear_mip = f;
        linear_mip.mip = 2;
        for desc in [linear_mip.sanitized(true, true), linear_mip.plain(true)] {
            assert_eq!(desc.Filter, D3D12_FILTER_MIN_MAG_POINT_MIP_LINEAR);
            assert_eq!(desc.MaxAnisotropy, 1);
        }
        // Off: the old descriptors (sanitized anisotropic with point mip when
        // supported, else 0x55; plain always 0x55).
        assert_eq!(f.sanitized(true, false).Filter.0, 0x54);
        assert_eq!(f.sanitized(false, false).Filter.0, 0x55);
        assert_eq!(f.plain(false).Filter.0, 0x55);
        // Mip filter none clamps MaxLOD to MinLOD in both paths.
        let mut none = one_tap_fields();
        none.mip = 0;
        let (a, b) = (none.sanitized(true, true), none.plain(true));
        assert_eq!((a.MinLOD, a.MaxLOD), (0.0, 0.0));
        assert_eq!((b.MinLOD, b.MaxLOD), (0.0, 0.0));
        // Anisotropic linear or more than one tap stays anisotropic.
        for (xy, ratio) in [(3u32, 1u32), (3, 4), (3, 16), (2, 4)] {
            let mut a = one_tap_fields();
            a.mag = xy;
            a.min = xy;
            a.mip = 2;
            a.anisotropy = ratio;
            assert!(!a.is_point_1x());
            let d = a.sanitized(true, true);
            assert_eq!(d.Filter.0, 0x55);
            assert_eq!(d.MaxAnisotropy, ratio);
        }
        // A comparison test keeps its reduction with one-tap point.
        let mut c = one_tap_fields();
        c.compare = 4;
        let d = c.sanitized(true, true);
        assert_eq!(d.Filter.0, 0x80);
        assert_eq!(d.ComparisonFunc, D3D12_COMPARISON_FUNC_LESS_EQUAL);
    }
}
