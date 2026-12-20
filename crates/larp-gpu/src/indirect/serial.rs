//! Compatibility shader for Wine compilers without structured stores,
//! UAV loads, group sync or interlocked operations. Each dispatch visits
//! a bounded range in lane order with the same saturating list budget.
//! Take a private snapshot of that budget before each range. The input
//! and output cannot be the same buffer in conflicting access states.

use super::*;
use crate::host::transition;

const SOURCE: &str = include_str!("serial.hlsl");
const WINDOW: u32 = 256;
const WORD_BYTES: u64 = 10 * 4;

fn source(parts: u32) -> String {
    SOURCE.replacen(
        "static const uint SPLIT = 2;",
        &format!("static const uint SPLIT = {parts};"),
        1,
    )
}

pub(super) fn make(device: &ID3D12Device) -> windows::core::Result<Clamp> {
    let code = crate::host::compile(&source(split()), s!("main"), s!("cs_5_0"))?;
    let root = crate::host::root_signature_from_params(
        device,
        &[
            crate::host::root_param_constants(0, 8),
            crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, 0),
            crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, 1),
            crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 0),
            crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 1),
            crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, 2),
        ],
    )?;
    create_pipeline(device, root, &code, Mode::Serial)
}

fn ranges(records: u32) -> impl Iterator<Item = [u32; 2]> {
    (0..records)
        .step_by(WINDOW as usize)
        .map(move |first| [first, first.saturating_add(WINDOW).min(records)])
}

pub(super) fn record(
    l: &ID3D12GraphicsCommandList,
    current: &ID3D12Resource,
    prior: &ID3D12Resource,
    records: u32,
) {
    let common = D3D12_RESOURCE_STATE_COMMON;
    let read = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
    let write = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
    let src = D3D12_RESOURCE_STATE_COPY_SOURCE;
    let dst = D3D12_RESOURCE_STATE_COPY_DEST;
    // SAFETY: the list owns both buffers, at least ten words each.
    // Only this path touches them while recording. Leave both in COMMON
    // so list reuse and the next CPU initialization require no state.
    unsafe {
        l.SetComputeRootShaderResourceView(5, prior.GetGPUVirtualAddress());
        for range in ranges(records) {
            l.ResourceBarrier(&[
                transition(current, common, src),
                transition(prior, common, dst),
            ]);
            l.CopyBufferRegion(prior, 0, current, 0, WORD_BYTES);
            l.ResourceBarrier(&[
                transition(current, src, write),
                transition(prior, dst, read),
            ]);
            l.SetComputeRoot32BitConstants(0, 2, range.as_ptr().cast(), 6);
            l.Dispatch(1, 1, 1);
            l.ResourceBarrier(&[
                transition(current, write, common),
                transition(prior, read, common),
            ]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_cover_records_once_and_preserve_a_partial_tail() {
        for n in [0, 1, 255, 256, 257, 65535, 65536] {
            let mut next = 0;
            for [begin, end] in ranges(n) {
                assert_eq!(begin, next);
                assert!((1..=WINDOW).contains(&(end - begin)));
                next = end;
            }
            assert_eq!(next, n);
        }
    }

    #[test]
    fn both_split_sizes_compile_for_the_builtin_shader_compiler() {
        for parts in [2, 4] {
            let source = source(parts);
            assert!(source.contains(&format!("static const uint SPLIT = {parts};")));
            crate::host::compile(&source, s!("main"), s!("cs_5_0")).unwrap();
        }
    }
}
