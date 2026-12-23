//! The layer can run a flat dispatch in pieces when the shader receives
//! its first group in user data. Unclassified programs have no proof the
//! record fits in 65,535 groups. Keep each command within the D3D12 limit.
use super::{Bound, PART, PART_BYTES, split};
use windows::Win32::Graphics::Direct3D12::*;

pub(super) fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    crate::d3dmetal::backend() == crate::d3dmetal::Backend::D3DMetal
        && crate::perf_flags::env_bool(
            &ON,
            "LARP_METAL_SPLIT_UNKNOWN",
            "split unclassified flat indirect dispatches",
        )
}

pub(super) fn exempt(bound: Bound, protect: bool) -> Option<Bound> {
    (bound != Bound::Unread || !protect).then_some(bound)
}

/// # Safety
/// The list has the compute pipeline, user-data word and all bindings
/// for a based dispatch. The signature reads one dispatch per PART_BYTES.
/// The arguments contain split() complete records from the clamp and
/// remain valid in INDIRECT_ARGUMENT state through execution.
pub(crate) unsafe fn execute(
    list: &ID3D12GraphicsCommandList,
    signature: &ID3D12CommandSignature,
    arguments: &ID3D12Resource,
    at: u64,
    param: u32,
    dword: u32,
) {
    // SAFETY: Each base corresponds to one clamped record in the region
    // described by the caller. Restore group zero before the next command.
    unsafe {
        for part in 0..split() {
            list.SetComputeRoot32BitConstant(param, part * PART, dword);
            let offset = at + u64::from(part) * PART_BYTES;
            list.ExecuteIndirect(signature, 1, arguments, offset, None, 0);
        }
        list.SetComputeRoot32BitConstant(param, 0, dword);
    }
}

#[test]
fn split_only_the_based_dispatches_without_a_known_bound() {
    for reason in [Bound::Cpu, Bound::Writer, Bound::Screen] {
        assert_eq!(exempt(reason, true), Some(reason));
        assert_eq!(exempt(reason, false), Some(reason));
    }
    assert_eq!(exempt(Bound::Unread, true), None);
    assert_eq!(exempt(Bound::Unread, false), Some(Bound::Unread));
}
