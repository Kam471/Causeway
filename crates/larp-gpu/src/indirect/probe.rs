//! Synthetic records for the production argument clamp. No indirect
//! command is executed. Compare all output words including inactive
//! slots, padding, diagnostics and the accumulated work budget.

use super::{Budget, CHECK, IN_PARTS, make_for, record_clamp_at, split};
use crate::{guest, host};
use anyhow::{Context, Result, ensure};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;

const WORDS: usize = 1280;
const BYTES: u64 = WORDS as u64 * 4;
const COUNTERS: u64 = 40;
const UNTOUCHED: u32 = 0xa5a5_a5a5;
const COUNT: usize = 16;
const LONG: usize = 128;
const MANY: u32 = 257;

struct Case {
    start: usize,
    kind: u32,
    stride: u32,
    records: u32,
    flags: u32,
}

const CASES: [Case; 7] = [
    Case {
        start: 32,
        kind: 1,
        stride: 24,
        records: 3,
        flags: 1,
    },
    Case {
        start: 52,
        kind: 2,
        stride: 12,
        records: 1,
        flags: IN_PARTS,
    },
    Case {
        start: 52,
        kind: 2,
        stride: 12,
        records: 1,
        flags: CHECK,
    },
    Case {
        start: 72,
        kind: 10,
        stride: 12,
        records: 3,
        flags: 0,
    },
    Case {
        start: 88,
        kind: 2,
        stride: 12,
        records: 2,
        flags: 0,
    },
    Case {
        start: LONG,
        kind: 0,
        stride: 16,
        records: MANY,
        flags: 0,
    },
    Case {
        start: 112,
        kind: 0,
        stride: 16,
        records: 3,
        flags: 0,
    },
];

fn input() -> [u32; WORDS] {
    let mut words = [0; WORDS];
    words[COUNT] = 2;
    words[32..50].copy_from_slice(&[
        11,
        5,
        7,
        u32::MAX - 10,
        9,
        777,
        1 << 23,
        1,
        37,
        55,
        66,
        77,
        99,
        88,
        7,
        8,
        9,
        10,
    ]);
    words[52..55].copy_from_slice(&[100_000, 1, 1]);
    words[72..81].copy_from_slice(&[42, 17, 1, u32::MAX, 7, 1, 9, 1, 1]);
    words[88..94].copy_from_slice(&[u32::MAX, u32::MAX, 7, 6, 5, 1]);
    for i in 0..MANY as usize {
        let start = LONG + 4 * i;
        let count = if i == MANY as usize - 1 { 1 << 23 } else { 1 };
        words[start..start + 4].copy_from_slice(&[count, 1, i as u32, 2]);
    }
    words[112..124].copy_from_slice(&[1024, 1_000_000, 2, 3, 4096, 16384, 4, 5, 2, 1, 6, 7]);
    words
}

fn expected(parts: u32) -> [u32; WORDS] {
    let mut out = [UNTOUCHED; WORDS];
    // Read back the budget just before saturation, then at the end. Its
    // reserved words stay zero. The diagnostic check carries tag 37.
    let cost = 11 * 5 + 100_000 * 64 + 51 * 128 + 30 * 64 + 256;
    out[0..10].copy_from_slice(&[cost, 42, 51, 0, 0, 5, 265, 1, 100_000, 37]);
    out[10..20].copy_from_slice(&[1 << 27, 42, 51, 0, 0, 8, 268, 1, 100_000, 37]);
    out[32..44].copy_from_slice(&[11, 5, 7, u32::MAX - 10, 9, 777, 0, 0, 37, 55, 66, 77]);
    out[52..58].copy_from_slice(&[65535, 1, 1, 34465, 1, 1]);
    if parts == 4 {
        out[58..64].copy_from_slice(&[0, 1, 1, 0, 1, 1]);
    }
    out[72..81].copy_from_slice(&[42, 1, 1, 0, 0, 0, 9, 1, 1]);
    out[88..94].copy_from_slice(&[0, 0, 0, 6, 5, 1]);
    for i in 0..MANY as usize {
        let start = LONG + 4 * i;
        let count = u32::from(i < MANY as usize - 1);
        out[start..start + 4].copy_from_slice(&[count, count, i as u32, 2]);
    }
    out[112..124].copy_from_slice(&[1024, 65536, 2, 3, 0, 0, 4, 5, 0, 0, 6, 7]);
    out
}

fn verify(words: &[u32], parts: u32) -> Result<()> {
    ensure!(words.len() == WORDS, "short clamp readback");
    for (i, (&got, want)) in words.iter().zip(expected(parts)).enumerate() {
        ensure!(
            got == want,
            "indirect clamp word {i}: got {got}, expected {want}"
        );
    }
    Ok(())
}

fn buffer(
    device: &ID3D12Device,
    heap: D3D12_HEAP_TYPE,
    state: D3D12_RESOURCE_STATES,
    size: u64,
) -> Result<ID3D12Resource> {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: size,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: if heap == D3D12_HEAP_TYPE_DEFAULT {
            D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS
        } else {
            D3D12_RESOURCE_FLAG_NONE
        },
        ..Default::default()
    };
    guest::resource(device, heap, &desc, state)
}

pub(crate) fn check(device: &ID3D12Device) -> Result<()> {
    let clamp = make_for(device).context("create indirect clamp")?;
    exercise(device, clamp)
}

fn exercise(device: &ID3D12Device, clamp: super::Clamp) -> Result<()> {
    let serial = clamp.mode == super::Mode::Serial;
    let mode = match clamp.mode {
        super::Mode::Parallel => "parallel",
        super::Mode::Serial => "serial",
        #[cfg(larp_helper_dxc)]
        super::Mode::Precompiled => "precompiled",
    };
    let common = D3D12_RESOURCE_STATE_COMMON;
    let src = D3D12_RESOURCE_STATE_COPY_SOURCE;
    let dst = D3D12_RESOURCE_STATE_COPY_DEST;
    let write = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
    let state = if serial { common } else { write };
    let upload = buffer(
        device,
        D3D12_HEAP_TYPE_UPLOAD,
        D3D12_RESOURCE_STATE_GENERIC_READ,
        BYTES * 2,
    )?;
    let output = buffer(device, D3D12_HEAP_TYPE_DEFAULT, dst, BYTES)?;
    let current = buffer(device, D3D12_HEAP_TYPE_DEFAULT, dst, 256)?;
    let prior = buffer(device, D3D12_HEAP_TYPE_DEFAULT, common, 256)?;
    let readback = buffer(device, D3D12_HEAP_TYPE_READBACK, dst, BYTES)?;
    let direct = D3D12_COMMAND_LIST_TYPE_DIRECT;
    // SAFETY: the upload is initialized before recording, and the readback
    // is read only after completion. Each region is within its own resource.
    // All resources used by the list are moved into submit.
    unsafe {
        let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
            Type: direct,
            ..Default::default()
        })?;
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
        let alloc: ID3D12CommandAllocator = device.CreateCommandAllocator(direct)?;
        let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, direct, &alloc, None)?;
        let mut ptr = std::ptr::null_mut();
        let empty = D3D12_RANGE { Begin: 0, End: 0 };
        upload.Map(0, Some(&empty), Some(&mut ptr))?;
        ensure!(!ptr.is_null(), "null upload address");
        ptr.cast::<u32>()
            .copy_from_nonoverlapping(input().as_ptr(), WORDS);
        ptr.cast::<u32>().add(WORDS).write_bytes(0xa5, WORDS);
        upload.Unmap(0, None);
        list.CopyBufferRegion(&output, 0, &upload, BYTES, BYTES);
        list.CopyBufferRegion(&current, 0, &upload, 0, COUNTERS);
        list.ResourceBarrier(&[
            host::transition(&output, dst, write),
            host::transition(&current, dst, state),
        ]);
        let budget = Budget {
            gpu: current.GetGPUVirtualAddress(),
            snapshot: serial.then_some((&current, &prior)),
        };
        for (index, case) in CASES.iter().enumerate() {
            let at = case.start as u64 * 4;
            if case.flags == CHECK {
                let gpu = upload.GetGPUVirtualAddress();
                let params = [2, 12, 1, at as u32, CHECK, 37];
                super::record_passes(&clamp, &list, budget, &[(gpu, gpu, budget.gpu, params, 1)]);
            } else {
                let count = (case.flags == 1).then_some((&upload, COUNT as u64 * 4));
                ensure!(
                    record_clamp_at(
                        &clamp,
                        &list,
                        (&output, at),
                        budget,
                        (&upload, at),
                        count,
                        (case.kind, case.stride, case.records),
                        case.flags & IN_PARTS,
                    ),
                    "invalid clamp case {index}"
                );
            }
            // Fix the order of the parallel path's budget updates as well.
            // Every output record is disjoint. The serial path transitions
            // the budget for each snapshot internally.
            if !serial {
                list.ResourceBarrier(&[host::uav_barrier_or_global(&current)]);
            }
            if index + 2 >= CASES.len() {
                let offset = if index + 1 == CASES.len() {
                    COUNTERS
                } else {
                    0
                };
                list.ResourceBarrier(&[host::transition(&current, state, src)]);
                list.CopyBufferRegion(&readback, offset, &current, 0, COUNTERS);
                list.ResourceBarrier(&[host::transition(&current, src, state)]);
            }
        }
        list.ResourceBarrier(&[host::transition(&output, write, src)]);
        let start = 2 * COUNTERS;
        list.CopyBufferRegion(&readback, start, &output, start, BYTES - start);
        let (_, _, _, _, _, readback) = guest::submit(
            queue,
            fence,
            alloc,
            list,
            (clamp, upload, output, current, prior, readback),
        )?;
        let mut ptr = std::ptr::null_mut();
        readback.Map(0, None, Some(&mut ptr))?;
        ensure!(!ptr.is_null(), "null clamp readback address");
        let result = verify(
            std::slice::from_raw_parts(ptr.cast::<u32>(), WORDS),
            split(),
        );
        readback.Unmap(0, Some(&empty));
        result?;
    }
    println!(
        "D3D12: indirect clamp matched all {WORDS} words ({mode}, {} parts).",
        split()
    );
    Ok(())
}

#[test]
fn compare_catches_damage_to_counters_records_padding_and_unused_tail() {
    for parts in [2, 4] {
        let mut words = expected(parts);
        verify(&words, parts).unwrap();
        assert!(verify(&words[..WORDS - 1], parts).is_err());
        assert!(verify(&words, 6 - parts).is_err());
        for index in [0, 8, 10, 33, 37, 45, 52, 76, 120, LONG + 4 * 256, WORDS - 1] {
            words[index] ^= 1;
            assert!(verify(&words, parts).is_err());
            words[index] ^= 1;
        }
    }
}

/// Exercise both real pipelines on the Windows software adapter. This
/// deliberately fails when requested on a machine without WARP.
#[test]
#[ignore = "requires the Windows WARP adapter"]
fn warp_checks_both_indirect_pipelines() -> Result<()> {
    use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_11_0;
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, IDXGIAdapter1, IDXGIFactory4,
    };
    let mut device: Option<ID3D12Device> = None;
    // SAFETY: the adapter lives through device creation and the output
    // is a valid COM slot. No process-wide host state is initialized.
    unsafe {
        let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
        let warp: IDXGIAdapter1 = factory.EnumWarpAdapter()?;
        D3D12CreateDevice(&warp, D3D_FEATURE_LEVEL_11_0, &mut device)?;
    }
    let device = device.context("no WARP device")?;
    exercise(
        &device,
        super::make_from(&device, &super::source_for(split()))?,
    )?;
    exercise(&device, super::serial::make(&device)?)?;
    #[cfg(larp_helper_dxc)]
    exercise(&device, super::precompiled(&device)?)?;
    Ok(())
}
