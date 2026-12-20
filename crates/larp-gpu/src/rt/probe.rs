//! Exercise the same seven layer-owned compute passes used to prepare ray
//! tracing geometry. No acceleration structures or game inputs are needed.
//! Keys below are synthetic sort keys. They are never dereferenced.
use super::helpers::{Kernel, Mode};
use crate::guest::{buffer, submit};
use crate::host::transition;
use anyhow::{Context, Result, ensure};
use windows::Win32::Graphics::Direct3D12::*;

const GUARD: u32 = 0xabad_cafe;

struct Case<K = Kernel> {
    kernel: K,
    constants: Vec<u32>,
    groups: [u32; 2],
    inputs: Vec<Vec<u32>>,
    outputs: Vec<Output>,
}

struct Output {
    initial: Vec<u32>,
    expected: Vec<u32>,
}

impl Output {
    fn filled(expected: Vec<u32>) -> Self {
        Self::new(vec![GUARD; expected.len()], expected)
    }

    fn new(mut initial: Vec<u32>, mut expected: Vec<u32>) -> Self {
        assert_eq!(initial.len(), expected.len());
        // Catch an overrun into the first inactive lane.
        initial.extend([GUARD; 16]);
        expected.extend([GUARD; 16]);
        Self { initial, expected }
    }
}

fn copies() -> Case {
    // A single group must loop to copy two groups plus a partial third.
    let quads = 131;
    let start = 4;
    let end = start + 4 * quads;
    let dest = end + 12;
    let mut pool = vec![GUARD; dest + 4 * quads];
    for (i, word) in pool[start..end].iter_mut().enumerate() {
        *word = (i as u32).wrapping_mul(65537) ^ 71;
    }
    let mut result = pool.clone();
    result.copy_within(start..end, dest);
    Case {
        kernel: Kernel::Copy,
        constants: vec![4 * start as u32, 4 * dest as u32, quads as u32, 64],
        groups: [1, 1],
        inputs: vec![],
        outputs: vec![Output::new(pool, result)],
    }
}

fn instances(clean: bool) -> Case {
    let keys = [
        [7, 0],
        [u32::MAX, 0],
        [1, 1],
        [2, 1],
        [3, 1 << 31],
        [4, u32::MAX],
    ];
    let values: Vec<_> = (0..keys.len() as u32)
        .map(|i| [200 + i, 300 + i, 400 + i])
        .collect();
    let mut lookup = vec![];
    let mut offsets = vec![];
    for (key, [lo, hi, copy]) in keys.iter().zip(&values) {
        lookup.extend_from_slice(key);
        lookup.extend([lo, hi]);
        offsets.push(*copy);
    }
    let mut rows = vec![GUARD; 4];
    let mut output = vec![];
    let mut copies = vec![];
    let mut misses = 13;
    let count = 97;
    let unit = [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0.].map(f32::to_bits);
    for i in 0..count {
        let key = match i % 10 {
            6 => [0, 0], // intentionally inactive
            7 => [2, 0],
            8 => [u32::MAX, u32::MAX],
            9 => [3, 1],
            j => keys[j as usize],
        };
        let mut transform = unit;
        transform[3] = (i as f32 + 0.5).to_bits();
        match i % 7 {
            1 => transform[2] = f32::NAN.to_bits(),
            2 => transform[11] = f32::NEG_INFINITY.to_bits(),
            3 => transform[5] = (-0.0f32).to_bits(),
            4 => transform[0] = 0,
            5 => transform[10] = 0,
            _ => {}
        }
        let mut info = [0xff00_0000 | i, 0xfa00_0000 | i, key[0], key[1]];
        rows.extend(transform);
        rows.extend(info);
        info[1] &= 0x0fff_ffff;
        let mut copy = u32::MAX;
        if clean && matches!(i % 7, 1..=5) {
            transform = unit;
            info[0] &= 0x00ff_ffff;
            info[2..].fill(0);
        } else if key != [0, 0] {
            if let Some(index) = keys.iter().position(|k| k == &key) {
                info[2..].copy_from_slice(&values[index][..2]);
                copy = values[index][2];
            } else {
                info[0] &= 0x00ff_ffff;
                info[2..].fill(0);
                misses += 1;
            }
        }
        output.extend(transform);
        output.extend(info);
        copies.push(copy);
    }
    Case {
        kernel: if clean {
            Kernel::Sanitized
        } else {
            Kernel::Instances
        },
        constants: vec![count, keys.len() as u32, 16, 0],
        groups: [count.div_ceil(64), 1],
        inputs: vec![rows, lookup, offsets],
        outputs: vec![
            Output::filled(output),
            Output::new(vec![13], vec![misses]),
            Output::filled(copies),
        ],
    }
}

fn positions() -> Case {
    // The coordinate split crosses a word boundary. Swizzle after scaling.
    let mut words = vec![GUARD; 4];
    words.extend([0.5, -2., 8.].map(f32::to_bits));
    words.push(1);
    words.extend([2., -1., 0.25].map(f32::to_bits));
    words.push(GUARD);
    let mut expected = vec![];
    for i in 0..67 {
        let [x, y, z] = [i * 2 + 5, i * 8193 + 3, i * 53 + 1];
        words.extend([(x << 8) | (y & 255), (y >> 8) | (z << 16), GUARD]);
        expected.extend(
            [-(y as f32) - 2., z as f32 * 0.25 + 8., x as f32 * 2. + 0.5].map(f32::to_bits),
        );
    }
    Case {
        kernel: Kernel::Positions,
        constants: vec![67, 12, 16, 1],
        groups: [2, 1],
        inputs: vec![words],
        outputs: vec![Output::filled(expected)],
    }
}

fn decode() -> Case {
    // Three triangles, reversed winding, one out-of-range corner and an
    // odd tail. The header and the valid index stream are both biased.
    let mut words = vec![GUARD; 4];
    words.extend([1, 3, 0, 0, 0, 0, 0]);
    words.extend([
        (1 << 7) | (2 << 14),
        1 | (2 << 7) | (3 << 14),
        2 | (1 << 14),
    ]);
    words.extend([12 | (34 << 16), 56 | (78 << 16)]);
    Case {
        kernel: Kernel::Decode,
        constants: vec![3, 1, 16, 60, 4 * (words.len() as u32 - 4)],
        groups: [1, 1],
        inputs: vec![words],
        outputs: vec![Output::filled(vec![
            56 | (34 << 16),
            12,
            0,
            34 | (12 << 16),
            56,
            0,
        ])],
    }
}

fn triangles(paired: bool) -> Case {
    let mut vb = vec![GUARD; 4];
    let points = [[1., 2., 3.], [-2., 4., 8.], [8., 2., -1.], [4., 3., 7.]];
    for p in points {
        vb.extend(p.map(f32::to_bits));
        vb.push(GUARD);
    }
    let ib = vec![GUARD, 2 | (1 << 16), 3];
    let mut extra = vec![GUARD; 4];
    let mut expected = if paired {
        extra.extend([1, 2]);
        vec![2, 0, 1, 2]
    } else {
        extra.extend([1., 0., 0., 4., 0., 1., 0., 5., 0., 0., 1., 6.].map(f32::to_bits));
        vec![1, 0, 1]
    };
    for i in [2, 1, 3] {
        let [x, y, z] = points[i];
        let p = if paired {
            points[i]
        } else {
            [x + 4., y + 5., z + 6.]
        };
        expected.extend(p.map(f32::to_bits));
    }
    if paired {
        for i in [1, 0, 2] {
            expected.extend(points[i].map(f32::to_bits));
        }
    }
    let geometries = 1 + u32::from(paired);
    Case {
        kernel: if paired {
            Kernel::Paired
        } else {
            Kernel::Triangles
        },
        constants: vec![
            1,
            0,
            0,
            geometries,
            6,
            16,
            4,
            16,
            2,
            4,
            u32::from(!paired),
            16,
            64,
            1,
            0,
            0,
        ],
        groups: [1, geometries],
        inputs: vec![vb, ib, extra],
        outputs: vec![Output::filled(expected)],
    }
}

fn cases() -> [Case; 7] {
    [
        decode(),
        positions(),
        triangles(false),
        triangles(true),
        copies(),
        instances(false),
        instances(true),
    ]
}

fn upload(device: &ID3D12Device, words: &[u32]) -> Result<ID3D12Resource> {
    let result = buffer(
        device,
        D3D12_HEAP_TYPE_UPLOAD,
        D3D12_RESOURCE_STATE_GENERIC_READ,
        std::mem::size_of_val(words) as u64,
    )?;
    let mut ptr = std::ptr::null_mut();
    // SAFETY: a newly allocated, write-only upload buffer of exactly this size.
    unsafe {
        result.Map(0, Some(&D3D12_RANGE::default()), Some(&mut ptr))?;
        ensure!(!ptr.is_null(), "missing ray tracing helper upload");
        std::ptr::copy_nonoverlapping(words.as_ptr(), ptr.cast(), words.len());
        result.Unmap(0, None);
    }
    Ok(result)
}

fn run(device: &ID3D12Device, case: &Case, mode: Option<Mode>) -> Result<usize> {
    let pass = match mode {
        Some(mode) => case.kernel.pipeline(device, mode)?,
        None => case.kernel.preferred(device)?,
    };
    dispatch(device, case, pass)
}

fn dispatch<K>(device: &ID3D12Device, case: &Case<K>, pass: super::Pass) -> Result<usize> {
    let direct = D3D12_COMMAND_LIST_TYPE_DIRECT;
    let dst = D3D12_RESOURCE_STATE_COPY_DEST;
    let write = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
    let src = D3D12_RESOURCE_STATE_COPY_SOURCE;
    let total: usize = case.outputs.iter().map(|o| o.expected.len()).sum();
    let readback = buffer(device, D3D12_HEAP_TYPE_READBACK, dst, 4 * total as u64)?;
    let mut resources = Vec::new();
    let mut outputs = Vec::new();
    // SAFETY: all descriptors and GPU addresses reference live resources,
    // and all root arguments conform to the kernel's shape. Keep the root,
    // pipeline, uploads, outputs and readback alive through fence completion.
    unsafe {
        let queue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
            Type: direct,
            ..Default::default()
        })?;
        let fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
        let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(direct)?;
        let list: ID3D12GraphicsCommandList =
            device.CreateCommandList(0, direct, &allocator, &pass.pso)?;
        list.SetComputeRootSignature(&pass.root);
        list.SetComputeRoot32BitConstants(
            0,
            case.constants.len() as u32,
            case.constants.as_ptr().cast(),
            0,
        );
        let mut index = 1;
        for input in &case.inputs {
            let words = upload(device, input)?;
            list.SetComputeRootShaderResourceView(index, words.GetGPUVirtualAddress());
            index += 1;
            resources.push(words);
        }
        for output in &case.outputs {
            let words = upload(device, &output.initial)?;
            let size = 4 * output.initial.len() as u64;
            let buffer = buffer(device, D3D12_HEAP_TYPE_DEFAULT, dst, size)?;
            list.CopyBufferRegion(&buffer, 0, &words, 0, size);
            list.ResourceBarrier(&[transition(&buffer, dst, write)]);
            list.SetComputeRootUnorderedAccessView(index, buffer.GetGPUVirtualAddress());
            index += 1;
            resources.push(words);
            outputs.push((buffer, size));
        }
        list.Dispatch(case.groups[0], case.groups[1], 1);
        let mut offset = 0;
        for (output, size) in &outputs {
            list.ResourceBarrier(&[transition(output, write, src)]);
            list.CopyBufferRegion(&readback, offset, output, 0, *size);
            offset += size;
        }
        let (_, _, _, readback) = submit(
            queue,
            fence,
            allocator,
            list,
            (pass, resources, outputs, readback),
        )?;
        let mut address = std::ptr::null_mut();
        readback.Map(0, None, Some(&mut address))?;
        ensure!(!address.is_null(), "missing ray tracing helper readback");
        let actual = std::slice::from_raw_parts(address.cast::<u32>(), total);
        let mismatch = actual
            .iter()
            .copied()
            .zip(case.outputs.iter().flat_map(|o| o.expected.iter().copied()))
            .enumerate()
            .find(|(_, (actual, expected))| actual != expected);
        readback.Unmap(0, Some(&D3D12_RANGE::default()));
        if let Some((i, (actual, expected))) = mismatch {
            anyhow::bail!("word {i} was {actual}, expected {expected}");
        }
    }
    Ok(total)
}

mod walk;
pub(crate) use walk::software;

pub(crate) fn check(device: &ID3D12Device) -> Result<()> {
    suite(device, None)
}

fn suite(device: &ID3D12Device, mode: Option<Mode>) -> Result<()> {
    let mut total = 0;
    let cases = cases();
    for case in &cases {
        total += run(device, case, mode)
            .with_context(|| format!("ray tracing helper {:?} ({mode:?})", case.kernel))?;
    }
    println!(
        "D3D12: ray tracing helpers matched all {total} words across {} passes.",
        cases.len()
    );
    Ok(())
}

#[cfg(test)]
pub(crate) fn warp(device: &ID3D12Device) -> Result<()> {
    software(device)?;
    suite(device, Some(Mode::Windows))?;
    suite(device, Some(Mode::Wine))?;
    #[cfg(larp_helper_dxc)]
    suite(device, Some(Mode::Precompiled))?;
    Ok(())
}

#[test]
fn cases_cover_the_live_root_shapes_and_both_instance_policies() {
    for case in cases() {
        let shape = case.kernel.shape();
        assert_eq!(shape.constants as usize, case.constants.len());
        assert_eq!(shape.srvs as usize, case.inputs.len());
        assert_eq!(shape.uavs as usize, case.outputs.len());
        for output in &case.outputs {
            assert_ne!(output.initial, output.expected);
            assert_eq!(output.initial.len(), output.expected.len());
        }
    }
    let misses = |clean| instances(clean).outputs[1].expected[0];
    assert!(misses(false) > misses(true));
    assert!(misses(true) > 13);
}
