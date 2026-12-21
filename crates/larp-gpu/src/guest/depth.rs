//! WinMac 9f4adbb9 reports a split between sampled and copied D24 data
//! on D3DMetal 3. Check the two routes separately and include a D32
//! control. Never infer success from a clear or a single sentinel pixel.
use super::*;

const WIDTH: usize = 72;
const HEIGHT: usize = 16;
const PIXELS: usize = WIDTH * HEIGHT;
const PASSES: usize = 3;
const SAMPLES: usize = PASSES * PIXELS;
const CLEAR: f32 = 0.75;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Plane {
    D32,
    D24,
}

impl Plane {
    fn formats(self) -> (DXGI_FORMAT, DXGI_FORMAT, DXGI_FORMAT) {
        match self {
            Self::D32 => (
                DXGI_FORMAT_R32_TYPELESS,
                DXGI_FORMAT_D32_FLOAT,
                DXGI_FORMAT_R32_FLOAT,
            ),
            Self::D24 => (
                DXGI_FORMAT_R24G8_TYPELESS,
                DXGI_FORMAT_D24_UNORM_S8_UINT,
                DXGI_FORMAT_R24_UNORM_X8_TYPELESS,
            ),
        }
    }

    fn bits(self, pass: usize, i: usize) -> u32 {
        // For the clear, rounding and truncation of (2^24-1)*0.75 agree.
        // The upload spans both halves of the range. Avoid zero, so a
        // discarded write cannot accidentally pass.
        let n = ((i % WIDTH) * 13 + (i / WIDTH) * 7) as u32;
        match (self, pass) {
            (Self::D32, 0) => CLEAR.to_bits(),
            (Self::D24, 0) => 0x00bf_ffff,
            (Self::D32, _) => ((((n * 3 % 1024) * 2 + 1) as f32) / 2048.).to_bits(),
            (Self::D24, _) => (n * 15319 + 98211) & 0x00ff_ffff,
        }
    }

    fn value(self, bits: u32) -> f32 {
        match self {
            Self::D32 => f32::from_bits(bits),
            Self::D24 => bits as f32 / 16_777_215.,
        }
    }

    fn matches(
        self,
        sample: u32,
        copied: u32,
        expected: u32,
        allow_rounding: bool,
    ) -> (bool, bool) {
        match self {
            Self::D32 => (sample == expected, copied == expected),
            // The X8 part of the depth copy is undefined. A UNORM read
            // can round by one f32 ulp. D3DMetal backs D24 with float
            // depth, so its copy can round the 24-bit value by one LSB.
            Self::D24 => (
                (f32::from_bits(sample) - self.value(expected)).abs() <= f32::EPSILON,
                copy_matches(copied, expected, allow_rounding),
            ),
        }
    }
}

fn byte_shift_matches(got: u32, expected: u32) -> bool {
    (got >> 8) & 0x00ff_ffff == expected
        || (got << 8) & 0x00ff_ffff == expected
        || (got >> 16) & 0x00ff_ffff == expected
}

/// A D24 copy word matches exactly, or (only with D3DMetal rounding) by one
/// LSB while not being a structural failure pattern.
fn copy_matches(copied: u32, expected: u32, allow_rounding: bool) -> bool {
    let low = copied & 0x00ff_ffff;
    if low == expected {
        return true;
    }
    if !allow_rounding
        || low.abs_diff(expected) != 1
        || copied == u32::MAX
        || low == 0
        || low == 0x00ff_ffff
        || low == Plane::D24.bits(0, 0)
        || byte_shift_matches(copied, expected)
    {
        return false;
    }
    true
}

#[derive(Debug, PartialEq, Eq)]
struct Results {
    sampled: [bool; PASSES],
    copied: [bool; PASSES],
}

impl Results {
    fn matched(&self) -> bool {
        self.sampled == [true; PASSES] && self.copied == [true; PASSES]
    }

    fn report(&self, plane: Plane) {
        let [a, b, c] = self.sampled;
        let [d, e, f] = self.copied;
        println!(
            "D3D12: {plane:?} depth, {PIXELS} texels per pass. Shader clear {a}, upload {b}, clone {c}. Copy clear {d}, upload {e}, clone {f}."
        );
    }
}

fn enabled(value: Option<&str>) -> bool {
    value.is_some_and(|v| {
        matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "1" | "on" | "true" | "yes"
        )
    })
}

fn diagnostics() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| enabled(std::env::var("CAUSEWAY_DEPTH_DIAG").ok().as_deref()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FirstMismatch {
    texel: usize,
    expected: u32,
    got: u32,
    shader: u32,
    kind: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CopyStats {
    matched: usize,
    rounded: usize,
    zero: usize,
    unwritten: usize,
    stale_clear: usize,
    byte_shift: usize,
    other: usize,
    dense_rows: bool,
    first: Option<FirstMismatch>,
}

fn mismatch_kind(plane: Plane, expected: u32, got: u32, dense_rows: bool) -> &'static str {
    if plane == Plane::D32 {
        return if got == 0 {
            "zero"
        } else if got == u32::MAX {
            "unwritten 0xff"
        } else if dense_rows {
            "dense rows (row-pitch)"
        } else {
            "other"
        };
    }
    let low = got & 0x00ff_ffff;
    if low == 0 {
        "zero depth"
    } else if got == u32::MAX || low == 0x00ff_ffff {
        "unwritten 0xff"
    } else if low == Plane::D24.bits(0, 0) {
        "stale clear"
    } else if byte_shift_matches(got, expected) {
        "byte shift"
    } else if dense_rows {
        "dense rows (row-pitch)"
    } else if low.abs_diff(expected) == 1 {
        if low > expected {
            "rounding +1 LSB"
        } else {
            "rounding -1 LSB"
        }
    } else {
        "other"
    }
}

fn copy_stats(plane: Plane, pass: usize, stride: usize, words: &[u32]) -> CopyStats {
    let base = SAMPLES + pass * HEIGHT * stride;
    let clear = plane.bits(0, 0);
    let mut stats = CopyStats {
        matched: 0,
        rounded: 0,
        zero: 0,
        unwritten: 0,
        stale_clear: 0,
        byte_shift: 0,
        other: 0,
        dense_rows: true,
        first: None,
    };
    let mut first_raw = None;
    for i in 0..PIXELS {
        let expected = plane.bits(pass, i);
        let got = words[base + (i / WIDTH) * stride + i % WIDTH];
        let shader = words[pass * PIXELS + i];
        let low = got & 0x00ff_ffff;
        let ok = match plane {
            Plane::D32 => got == expected,
            Plane::D24 => low == expected,
        };
        if ok {
            stats.matched += 1;
        } else {
            if (plane == Plane::D24 && low == 0) || (plane == Plane::D32 && got == 0) {
                stats.zero += 1;
            } else if got == u32::MAX || (plane == Plane::D24 && low == 0x00ff_ffff) {
                stats.unwritten += 1;
            } else if plane == Plane::D24 && low == clear {
                stats.stale_clear += 1;
            } else if plane == Plane::D24 && byte_shift_matches(got, expected) {
                stats.byte_shift += 1;
            } else if plane == Plane::D24 && low.abs_diff(expected) == 1 {
                stats.rounded += 1;
            } else {
                stats.other += 1;
            }
            if first_raw.is_none() {
                first_raw = Some((i, expected, got, shader));
            }
        }
        let dense = words[base + i];
        let dense_ok = match plane {
            Plane::D32 => dense == expected,
            Plane::D24 => dense & 0x00ff_ffff == expected,
        };
        stats.dense_rows &= dense_ok;
    }
    if stats.dense_rows {
        stats.other += stats.rounded;
        stats.rounded = 0;
    }
    if let Some((texel, expected, got, shader)) = first_raw {
        stats.first = Some(FirstMismatch {
            texel,
            expected,
            got,
            shader,
            kind: mismatch_kind(plane, expected, got, stats.dense_rows),
        });
    }
    stats
}

fn report_copy_diagnostics(plane: Plane, stride: usize, words: &[u32]) {
    let names = ["clear", "upload", "clone"];
    for pass in 0..PASSES {
        let stats = copy_stats(plane, pass, stride, words);
        let Some(first) = stats.first else {
            continue;
        };
        let low = first.got & 0x00ff_ffff;
        println!(
            "D3D12: depth diag CAUSEWAY_DEPTH_DIAG=1 {plane:?} copy pass {pass} ({}): rowPitch={} strideWords={} matched={}/{} rounded={} zero={} unwritten={} staleClear={} byteShift={} other={} denseRows={} first=(texel {} row {} col {} expected=0x{:08x} got=0x{:08x} low24=0x{:06x} high8=0x{:02x} shader=0x{:08x} kind={}).",
            names[pass],
            stride * 4,
            stride,
            stats.matched,
            PIXELS,
            stats.rounded,
            stats.zero,
            stats.unwritten,
            stats.stale_clear,
            stats.byte_shift,
            stats.other,
            stats.dense_rows,
            first.texel,
            first.texel / WIDTH,
            first.texel % WIDTH,
            first.expected,
            first.got,
            low,
            first.got >> 24,
            first.shader,
            first.kind
        );
    }
}

fn inspect(plane: Plane, stride: usize, words: &[u32]) -> Result<Results> {
    inspect_with(plane, stride, words, false)
}

fn inspect_with(
    plane: Plane,
    stride: usize,
    words: &[u32],
    allow_rounding: bool,
) -> Result<Results> {
    ensure!(
        stride >= WIDTH && stride <= 4096 && words.len() == SAMPLES + PASSES * HEIGHT * stride,
        "unexpected depth readback dimensions"
    );
    let mut results = Results {
        sampled: [true; PASSES],
        copied: [true; PASSES],
    };
    for pass in 0..PASSES {
        let mut dense_rows = true;
        let mut exact_copy = true;
        for i in 0..PIXELS {
            let expected = plane.bits(pass, i);
            let offset = (pass * HEIGHT + i / WIDTH) * stride + i % WIDTH;
            let copied = words[SAMPLES + offset];
            let (shader, copy) = plane.matches(
                words[pass * PIXELS + i],
                copied,
                expected,
                allow_rounding,
            );
            results.sampled[pass] &= shader;
            results.copied[pass] &= copy;
            exact_copy &= match plane {
                Plane::D32 => copied == expected,
                Plane::D24 => copied & 0x00ff_ffff == expected,
            };
            let dense = words[SAMPLES + pass * HEIGHT * stride + i];
            dense_rows &= match plane {
                Plane::D32 => dense == expected,
                Plane::D24 => dense & 0x00ff_ffff == expected,
            };
        }
        if allow_rounding && dense_rows && !exact_copy {
            results.copied[pass] = false;
        }
    }
    Ok(results)
}

fn footprint(
    device: &ID3D12Device,
    desc: &D3D12_RESOURCE_DESC,
) -> Result<D3D12_PLACED_SUBRESOURCE_FOOTPRINT> {
    let mut layout = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
    let (mut rows, mut bytes, mut size) = (0, 0, 0);
    // SAFETY: one result slot for depth plane zero. Never include the
    // independently laid out stencil plane in an upload or readback.
    unsafe {
        device.GetCopyableFootprints(
            desc,
            0,
            1,
            0,
            Some(&mut layout),
            Some(&mut rows),
            Some(&mut bytes),
            Some(&mut size),
        );
    }
    let f = layout.Footprint;
    ensure!(
        layout.Offset == 0
            && f.Width == WIDTH as u32
            && f.Height == HEIGHT as u32
            && f.Depth == 1
            && f.RowPitch.is_multiple_of(256)
            && (WIDTH as u32 * 4..=16384).contains(&f.RowPitch)
            && rows == HEIGHT as u32
            && bytes == WIDTH as u64 * 4
            && (bytes..=u64::from(f.RowPitch) * rows as u64).contains(&size),
        "invalid depth plane footprint"
    );
    Ok(layout)
}

// Borrow a buffer only through the synchronous CopyTextureRegion call.
pub(super) unsafe fn rows(
    buffer: &ID3D12Resource,
    layout: D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
    offset: usize,
) -> D3D12_TEXTURE_COPY_LOCATION {
    D3D12_TEXTURE_COPY_LOCATION {
        // SAFETY: the caller retains the buffer through submission.
        pResource: unsafe { std::mem::transmute_copy(buffer) },
        Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
            PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                Offset: offset as u64,
                ..layout
            },
        },
    }
}

fn test(device: &ID3D12Device, plane: Plane) -> Result<Results> {
    let (texture_format, dsv_format, srv_format) = plane.formats();
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: WIDTH as u64,
        Height: HEIGHT as u32,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: texture_format,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Flags: D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL,
        ..Default::default()
    };
    let layout = footprint(device, &desc)?;
    let stride = layout.Footprint.RowPitch as usize / 4;
    let length = SAMPLES + PASSES * HEIGHT * stride;
    let mut data = vec![0u32; HEIGHT * stride];
    for i in 0..PIXELS {
        data[i / WIDTH * stride + i % WIDTH] = plane.bits(1, i);
    }
    let input = upload(device, &data)?;
    let dst = D3D12_RESOURCE_STATE_COPY_DEST;
    let src = D3D12_RESOURCE_STATE_COPY_SOURCE;
    let sampled = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
    let depth_write = D3D12_RESOURCE_STATE_DEPTH_WRITE;
    let write = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
    let heap = D3D12_HEAP_TYPE_DEFAULT;
    let original = resource(device, heap, &desc, depth_write)?;
    let duplicate = resource(device, heap, &desc, dst)?;
    let output = buffer(device, heap, write, (SAMPLES * 4) as u64)?;
    let readback = buffer(device, D3D12_HEAP_TYPE_READBACK, dst, (length * 4) as u64)?;
    let root = images::root(device, true)?;
    let pso = compute_pipeline(device, &root, larp_shader::emit::depth_program())?;
    let direct = D3D12_COMMAND_LIST_TYPE_DIRECT;
    // SAFETY: typed views match the two identical typeless depth textures.
    // All depth copies cover a full subresource. Dispatches write disjoint
    // ranges. The texture rows follow the shader data at 512-byte aligned
    // offsets. All resources and descriptors live through the fence.
    unsafe {
        // Initialize the entire readback, including padding that a
        // texture copy can leave untouched, before GPU ownership begins.
        let mut start = std::ptr::null_mut();
        readback.Map(0, Some(&D3D12_RANGE::default()), Some(&mut start))?;
        ensure!(!start.is_null(), "cannot initialize depth results");
        start.write_bytes(0xff, length * 4);
        readback.Unmap(0, None);
        let dsv: ID3D12DescriptorHeap =
            device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_DSV,
                NumDescriptors: 1,
                ..Default::default()
            })?;
        let view = dsv.GetCPUDescriptorHandleForHeapStart();
        device.CreateDepthStencilView(
            &original,
            Some(&D3D12_DEPTH_STENCIL_VIEW_DESC {
                Format: dsv_format,
                ViewDimension: D3D12_DSV_DIMENSION_TEXTURE2D,
                ..Default::default()
            }),
            view,
        );
        let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
        let srvs: ID3D12DescriptorHeap =
            device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: kind,
                NumDescriptors: 2,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                ..Default::default()
            })?;
        let srv = D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: srv_format,
            ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Texture2D: D3D12_TEX2D_SRV {
                    MipLevels: 1,
                    ..Default::default()
                },
            },
        };
        let mut slot = srvs.GetCPUDescriptorHandleForHeapStart();
        for texture in [&original, &duplicate] {
            device.CreateShaderResourceView(texture, Some(&srv), slot);
            slot.ptr += device.GetDescriptorHandleIncrementSize(kind) as usize;
        }
        let queue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default())?;
        let fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
        let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(direct)?;
        let list: ID3D12GraphicsCommandList =
            device.CreateCommandList(0, direct, &allocator, &pso)?;
        list.SetDescriptorHeaps(&[Some(srvs.clone())]);
        list.SetComputeRootSignature(&root);
        let clear = if plane == Plane::D24 {
            D3D12_CLEAR_FLAG_DEPTH | D3D12_CLEAR_FLAG_STENCIL
        } else {
            D3D12_CLEAR_FLAG_DEPTH
        };
        list.ClearDepthStencilView(view, clear, CLEAR, 0x96, None);
        for (pass, texture) in [&original, &original, &duplicate].into_iter().enumerate() {
            if pass == 1 {
                list.ResourceBarrier(&[host::transition(texture, src, dst)]);
                list.CopyTextureRegion(
                    &images::texels(texture),
                    0,
                    0,
                    0,
                    &rows(&input, layout, 0),
                    None,
                );
            } else if pass == 2 {
                list.CopyResource(&duplicate, &original);
            }
            let before = if pass == 0 { depth_write } else { dst };
            list.ResourceBarrier(&[host::transition(texture, before, sampled)]);
            let constants = [WIDTH as u32, u32::from(pass == 2), 0, 0];
            list.SetComputeRootUnorderedAccessView(
                0,
                output.GetGPUVirtualAddress() + (pass * PIXELS * 4) as u64,
            );
            list.SetComputeRoot32BitConstants(1, 4, constants.as_ptr().cast(), 0);
            list.Dispatch(WIDTH as u32 / 8, HEIGHT as u32 / 8, 1);
            list.ResourceBarrier(&[host::transition(texture, sampled, src)]);
            let offset = (SAMPLES + pass * HEIGHT * stride) * 4;
            list.CopyTextureRegion(
                &rows(&readback, layout, offset),
                0,
                0,
                0,
                &images::texels(texture),
                None,
            );
        }
        list.ResourceBarrier(&[host::transition(&output, write, src)]);
        list.CopyBufferRegion(&readback, 0, &output, 0, (SAMPLES * 4) as u64);
        let (_, _, _, _, _, _, _, _, readback) = submit(
            queue,
            fence,
            allocator,
            list,
            (
                root, pso, dsv, srvs, input, original, duplicate, output, readback,
            ),
        )?;
        let mut ptr = std::ptr::null_mut();
        readback.Map(0, None, Some(&mut ptr))?;
        ensure!(!ptr.is_null(), "cannot map depth results");
        let words = std::slice::from_raw_parts(ptr.cast(), length);
        let allow_rounding = plane == Plane::D24
            && crate::d3dmetal::backend() == crate::d3dmetal::Backend::D3DMetal;
        let result = inspect_with(plane, stride, words, allow_rounding);
        if diagnostics() {
            report_copy_diagnostics(plane, stride, words);
        }
        readback.Unmap(0, Some(&D3D12_RANGE::default()));
        result
    }
}

pub(super) fn check(device: &ID3D12Device) -> Result<bool> {
    let mut ok = true;
    for plane in [Plane::D32, Plane::D24] {
        let result = test(device, plane).with_context(|| format!("{plane:?} depth probe"))?;
        result.report(plane);
        ok &= result.matched();
    }
    Ok(ok)
}

#[cfg(test)]
mod tests {
    use super::*;

    const STRIDE: usize = 128;
    fn reference(plane: Plane) -> Vec<u32> {
        let mut data = vec![u32::MAX; SAMPLES + PASSES * HEIGHT * STRIDE];
        for pass in 0..PASSES {
            for i in 0..PIXELS {
                let bits = plane.bits(pass, i);
                data[pass * PIXELS + i] = plane.value(bits).to_bits();
                let high = if plane == Plane::D24 { 0xb300_0000 } else { 0 };
                data[SAMPLES + (pass * HEIGHT + i / WIDTH) * STRIDE + i % WIDTH] = bits | high;
            }
        }
        data
    }

    #[test]
    fn copy_and_sample_checks_report_each_failure_independently() {
        for plane in [Plane::D24, Plane::D32] {
            let mut data = reference(plane);
            assert!(inspect(plane, STRIDE, &data).unwrap().matched());
            data[PIXELS - 1] = f32::NAN.to_bits();
            data[2 * PIXELS] = 0;
            data[SAMPLES + HEIGHT * STRIDE + WIDTH - 1] = 0;
            let observed = inspect(plane, STRIDE, &data).unwrap();
            assert!(!observed.matched());
            assert_eq!(observed.sampled, [false, true, false]);
            assert_eq!(observed.copied, [true, false, true]);
            assert!(inspect(plane, WIDTH - 1, &data).is_err());
            assert!(inspect(plane, STRIDE, &data[1..]).is_err());
        }
    }

    #[test]
    fn clear_rounding_agrees_and_no_upload_texel_can_match_a_clear_or_zero() {
        let exact = f64::from(CLEAR) * f64::from(0xff_ffff);
        assert_eq!(exact.trunc(), exact.round());
        assert_eq!(Plane::D24.bits(0, 0), exact as u32);
        for plane in [Plane::D24, Plane::D32] {
            for i in 0..PIXELS {
                let value = plane.value(plane.bits(1, i));
                assert!(value > 0. && value < 1. && value != CLEAR);
            }
        }
    }

    #[test]
    fn diagnostics_identify_d24_copy_failure_patterns() {
        assert!(enabled(Some("1")) && enabled(Some(" on ")));
        assert!(!enabled(None) && !enabled(Some("0")) && !enabled(Some("off")));
        let base = SAMPLES + HEIGHT * STRIDE;
        let mut data = reference(Plane::D24);
        data[base] = 0;
        let zero = copy_stats(Plane::D24, 1, STRIDE, &data);
        assert_eq!(zero.matched, PIXELS - 1);
        assert_eq!(zero.zero, 1);
        assert_eq!(zero.first.unwrap().kind, "zero depth");
        assert_eq!(zero.first.unwrap().texel, 0);

        let mut data = reference(Plane::D24);
        data[base] = Plane::D24.bits(0, 0) | 0xb300_0000;
        let stale = copy_stats(Plane::D24, 1, STRIDE, &data);
        assert_eq!(stale.stale_clear, 1);
        assert_eq!(stale.first.unwrap().kind, "stale clear");

        let mut data = reference(Plane::D24);
        data[base + STRIDE] = u32::MAX;
        let unwritten = copy_stats(Plane::D24, 1, STRIDE, &data);
        assert_eq!(unwritten.unwritten, 1);
        assert_eq!(unwritten.first.unwrap().kind, "unwritten 0xff");
        assert_eq!(unwritten.first.unwrap().texel, WIDTH);

        let mut dense = reference(Plane::D24);
        for i in 0..PIXELS {
            dense[base + i] = Plane::D24.bits(1, i) | 0xb300_0000;
        }
        let layout = copy_stats(Plane::D24, 1, STRIDE, &dense);
        assert!(layout.dense_rows);
        assert_eq!(layout.first.unwrap().kind, "dense rows (row-pitch)");
        assert_eq!(layout.first.unwrap().texel, WIDTH);
    }

    #[test]
    fn clean_reference_has_no_copy_mismatch() {
        let data = reference(Plane::D24);
        let stats = copy_stats(Plane::D24, 1, STRIDE, &data);
        assert_eq!(stats.matched, PIXELS);
        assert!(stats.first.is_none());
        assert!(!stats.dense_rows);
    }

    #[test]
    fn d24_copy_rounding_is_scoped_and_structural_failures_still_fail() {
        let at = |pass: usize, i: usize| SAMPLES + (pass * HEIGHT + i / WIDTH) * STRIDE + i % WIDTH;
        let mut data = reference(Plane::D24);
        data[at(1, 0)] = (data[at(1, 0)] & 0xff00_0000)
            | (Plane::D24.bits(1, 0) + 1);
        data[at(2, 5)] = (data[at(2, 5)] & 0xff00_0000)
            | (Plane::D24.bits(2, 5) - 1);
        for pass in 1..=2 {
            let stats = copy_stats(Plane::D24, pass, STRIDE, &data);
            assert_eq!(stats.rounded, 1);
            assert_eq!(stats.matched, PIXELS - 1);
            assert!(!stats.dense_rows);
            let first = stats.first.unwrap();
            assert_eq!(
                first.kind,
                if pass == 1 { "rounding +1 LSB" } else { "rounding -1 LSB" }
            );
        }
        assert!(!inspect(Plane::D24, STRIDE, &data).unwrap().matched());
        assert!(!inspect_with(Plane::D24, STRIDE, &data, false).unwrap().matched());
        assert!(inspect_with(Plane::D24, STRIDE, &data, true).unwrap().matched());

        // D32 keeps exact copy checks even when rounding is requested.
        let mut d32 = reference(Plane::D32);
        d32[at(1, 0)] = Plane::D32.bits(1, 0).wrapping_add(1);
        assert!(!inspect_with(Plane::D32, STRIDE, &d32, true).unwrap().matched());

        // Structural or larger failures never become rounding successes.
        let expected = Plane::D24.bits(1, 0);
        for bad in [
            0,
            u32::MAX,
            Plane::D24.bits(0, 0) | 0xb300_0000,
            (expected << 8) | 0xb300_0000,
            expected + 2,
        ] {
            let mut data = reference(Plane::D24);
            data[at(1, 0)] = bad;
            assert!(
                !inspect_with(Plane::D24, STRIDE, &data, true).unwrap().matched(),
                "unexpected pass for {bad:#x}"
            );
        }
        let mut dense = reference(Plane::D24);
        let base = SAMPLES + HEIGHT * STRIDE;
        for i in 0..PIXELS {
            dense[base + i] = Plane::D24.bits(1, i) | 0xb300_0000;
        }
        let stats = copy_stats(Plane::D24, 1, STRIDE, &dense);
        assert!(stats.dense_rows);
        assert_eq!(stats.rounded, 0);
        assert_eq!(stats.first.unwrap().kind, "dense rows (row-pitch)");
        assert!(!inspect_with(Plane::D24, STRIDE, &dense, true).unwrap().matched());
    }
}
