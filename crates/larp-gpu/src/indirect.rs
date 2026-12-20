//! Indirect execution's arguments, bounded before the GPU reads them. The
//! title's own compute passes write most of them; a pass we drop or
//! translate wrongly leaves whatever the memory held, and a draw of four
//! billion vertices or a dispatch past the host's limits runs until the
//! host resets the display driver. So active records are copied and clamped
//! on the GPU into a device-local scratch buffer, just before execution, by a
//! compute shader of ours (compiled at build time or by the system),
//! leaving the title's argument and count buffers untouched.
//!
//! Each clamp of a recording writes a place of the list's scratch buffer
//! of its own (`HostList::indirect_slot`), which stays in the common state
//! as the host copies do: what orders the record's write before the
//! clamp's read is the title's barrier to execute-indirect, widened to the
//! clamp's compute read (`crate::barriers` `Read::widen`), and the clamp's
//! write before the fetch one barrier after it: the global
//! `crate::barriers::Wait::ClampAfter`, or with `LARP_CLAMP_SCOPED` the one
//! buffer barrier `crate::barriers::clamp_after` records on the scratch. The
//! budget's words are touched by atomics in the parallel shader. If
//! Wine cannot build it, the serial fallback orders the budget updates
//! using a private snapshot and explicit buffer transitions. The
//! executions that read the scratch record no barrier of their own.
//!
//! When a count buffer is given, threads at or past `min(max, count)` return
//! immediately without charging the list's budget or reading uninitialized
//! tail slots. Each list has a budget (2^27 vertex instances or threads,
//! groups counted as 64 threads, mesh groups as 128): active records past it
//! run empty, saturating without 32-bit wraparound so a list of thousands of
//! garbage records cannot run for seconds either.
//!
//! A draw record of 2^23 or more vertices or indices an instance, and a
//! mesh record over 65,535 groups, is a slot the title has not filled (it
//! leaves all ones there): such a record runs empty and charges nothing.
//!
//! shortcut: the bounds (below 2^23 vertices an instance, 2^26 vertex
//! instances, 65,535 groups per dimension and 2^20 per dispatch,
//! one-dimensional mesh dispatches, the budget) cut legitimate work beyond them; raise them if
//! the title needs more.

mod probe;
mod serial;
pub(crate) mod wide;
mod wide_probe;
pub(crate) use probe::check;
use windows::Win32::Graphics::Direct3D12::*;
use windows::core::s;

use crate::host::{HostList, host};

// Preferred on any driver that can compile and create it. Some Wine
// builds support only the raw buffer subset used by the serial shader.
const SOURCE: &str = include_str!("indirect/parallel.hlsl");

/// The serial path alone needs a second buffer. The list owns it until
/// the GPU finishes, even if it is reused in a later recording.
#[derive(Clone, Copy)]
pub(crate) struct Budget<'a> {
    pub gpu: u64,
    pub snapshot: Option<(&'a ID3D12Resource, &'a ID3D12Resource)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Parallel,
    Serial,
    #[cfg(larp_helper_dxc)]
    Precompiled,
}

struct Clamp {
    mode: Mode,
    root: ID3D12RootSignature,
    pso: ID3D12PipelineState,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Clamp {}
// SAFETY: as above.
unsafe impl Sync for Clamp {}

fn clamp() -> Option<&'static Clamp> {
    static CLAMP: std::sync::OnceLock<Option<Clamp>> = std::sync::OnceLock::new();
    CLAMP
        .get_or_init(|| match make() {
            Ok(c) => Some(c),
            Err(e) => {
                tracing::warn!(error = %e, "no argument clamp: indirect execution dropped");
                None
            }
        })
        .as_ref()
}

/// The clamp's pipeline: one of our own that any run can make, for what
/// the host says of itself in a pipeline's cached blob
/// (`crate::pipeline::blobs`).
pub(crate) fn own_pipeline() -> Option<&'static ID3D12PipelineState> {
    clamp().map(|c| &c.pso)
}

fn make() -> windows::core::Result<Clamp> {
    let device = &host().ok_or_else(windows::core::Error::empty)?.device;
    make_for(device)
}

fn make_for(device: &ID3D12Device) -> windows::core::Result<Clamp> {
    #[cfg(larp_helper_dxc)]
    if crate::wine_hlsl::enabled() {
        match precompiled(device) {
            Ok(clamp) => {
                tracing::info!("argument clamp: using the build-time 64-thread shader");
                return Ok(clamp);
            }
            Err(e) => tracing::warn!(error = %e, "argument clamp: retrying with the runtime compiler"),
        }
    }
    match make_from(device, &source_for(split())) {
        Err(_) if crate::wine_hlsl::enabled() => {
            tracing::info!("argument clamp: trying the serial Wine fallback");
            serial::make(device)
        }
        other => other,
    }
}

#[cfg(larp_helper_dxc)]
fn precompiled(device: &ID3D12Device) -> windows::core::Result<Clamp> {
    let bytes: &[u8] = match split() {
        2 => include_bytes!(concat!(env!("OUT_DIR"), "/clamp-2.dxil")),
        4 => include_bytes!(concat!(env!("OUT_DIR"), "/clamp-4.dxil")),
        _ => unreachable!("the number of parts comes from parts_for"),
    };
    create_pipeline(device, root_signature(device)?, bytes, Mode::Precompiled)
}

/// The clamp's source for `split` parts of a dispatch.
fn source_for(split: u32) -> String {
    SOURCE.replacen("static const uint SPLIT = 2;", &format!("static const uint SPLIT = {split};"), 1)
}

/// The clamp compiled from `source`.
fn make_from(device: &ID3D12Device, source: &str) -> windows::core::Result<Clamp> {
    let code = crate::host::compile(source, s!("main"), s!("cs_5_1"))?;
    create_pipeline(device, root_signature(device)?, &code, Mode::Parallel)
}

fn create_pipeline(
    device: &ID3D12Device,
    root: ID3D12RootSignature,
    bytes: &[u8],
    mode: Mode,
) -> windows::core::Result<Clamp> {
    // SAFETY: the signature and the compiler's bytecode outlive the call.
    unsafe {
        let pso = device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::transmute_copy(&root),
            CS: D3D12_SHADER_BYTECODE {
                pShaderBytecode: bytes.as_ptr().cast(),
                BytecodeLength: bytes.len(),
            },
            ..Default::default()
        })?;
        Ok(Clamp { root, pso, mode })
    }
}

/// Constants b0 (six words), SRVs t0..t1, and UAVs u0..u1.
fn root_signature(device: &ID3D12Device) -> windows::core::Result<ID3D12RootSignature> {
    crate::host::root_signature_from_params(
        device,
        &[
            crate::host::root_param_constants(0, 6),
            crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, 0),
            crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, 1),
            crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 0),
            crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 1),
        ],
    )
}

/// Minimum record byte stride for a supported PC indirect argument `kind`.
fn min_stride(kind: u32) -> Option<u32> {
    match kind {
        0 => Some(16),
        1 => Some(20),
        2 | 10 => Some(12),
        _ => None,
    }
}

/// Validates record alignment and returns the scratch byte size `stride * records`.
fn validate_layout(
    (kind, stride, records): (u32, u32, u32),
    src_offset: u64,
    count_offset: Option<u64>,
) -> Option<u64> {
    let min = min_stride(kind)?;
    if stride < min || !stride.is_multiple_of(4) || !src_offset.is_multiple_of(4) {
        return None;
    }
    if count_offset.is_some_and(|off| !off.is_multiple_of(4)) {
        return None;
    }
    let bytes = u64::from(stride).checked_mul(u64::from(records))?;
    (bytes <= u64::from(u32::MAX)).then_some(bytes)
}

/// The parts [`bound_split`] makes of a dispatch, the most groups of each,
/// and the bytes between them.
///
/// Four parts (`LARP_INDIRECT_SPLIT4`, on; `0` or `off` restores two) hold
/// the final gather at every render size the layer gives: 8 groups for each
/// 16x16 tile are 115,200 at 2560x1440, 153,920 at 2960x1664 and 259,200 at
/// 3840x2160. A record over what the parts hold (131,070 for two) runs its
/// first 65,535 groups alone, and the tiles after them keep what they showed
/// before.
pub(crate) fn split() -> u32 {
    static SPLIT_PARTS: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *SPLIT_PARTS.get_or_init(|| parts_for(crate::portswitch::env_on("LARP_INDIRECT_SPLIT4")))
}

/// The parts of a split dispatch with the switch `on` or off.
const fn parts_for(on: bool) -> u32 {
    if on { 4 } else { 2 }
}
pub(crate) const PART: u32 = 65_535;
pub(crate) const PART_BYTES: u64 = 12;

/// Records, in `list`, the non-destructive clamp of the record at `src` of
/// one dispatch that a program with a group base runs
/// (`larp_shader::emit::USER_GROUP_BASE`), including [`OVER`], into a
/// device-local scratch buffer ([`record_clamp_at`]): [`split`]
/// records follow each
/// other in the scratch buffer, of which the first has the first [`PART`]
/// groups in x and the next the ones after (empty if there are none). The
/// console runs 115,200 groups in one dispatch (the title's final
/// gather of indirect light: 8 for each 16x16 tile of 2560x1440); clamped
/// to what the host runs, the tiles at the bottom of the screen kept what
/// they showed before. The scratch buffer, and where in it the records are.
pub(crate) fn bound_split(list: &HostList, src: (&ID3D12Resource, u64)) -> Option<(ID3D12Resource, u64)> {
    let spec = (2, 12, 1);
    validate_layout(spec, src.1, None)?;
    let c = clamp()?;
    let budget = list.budget(c.mode == Mode::Serial)?;
    let bytes = u64::from(split()) * PART_BYTES;
    let (dst, at) = list.indirect_slot(bytes)?;
    clamp_into_at(list, c, (&dst, at), budget, src, None, spec, IN_PARTS).then_some((dst, at))
}

/// Set once a dispatch of a compute program the host refused was dropped ([`guard`]).
static GUARDED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A dispatch of a compute program the host refused (`shaders`, as named) was dropped:
/// what it would have written – indirect arguments and counts among them – holds another
/// frame's values or whatever the memory held, and the title's later indirect executions
/// read it as made. From now on every indirect execution's records are bounded by the clamp
/// ([`bound`]) before the GPU reads them, as this module's notes describe, so a record nothing
/// wrote cannot run the card until the display driver resets.
pub(crate) fn guard(shaders: &str) {
    if !GUARDED.swap(true, std::sync::atomic::Ordering::Relaxed) {
        tracing::error!(
            shaders,
            "indirect execution: a dispatch of a program the host refused was dropped; every indirect              execution's records are bounded from now on (their work capped, records nothing wrote cannot run              away)"
        );
    }
}

/// Whether [`guard`] has been called.
pub(crate) fn guarded() -> bool {
    GUARDED.load(std::sync::atomic::Ordering::Relaxed)
}

/// Records, in `list`, the clamp of the `records` records of PC kind `kind`
/// (0 draw, 1 indexed draw, 2 dispatch, 10 mesh dispatch) `stride` bytes apart at `src`,
/// counted by the word at `count` if given, into a place of the list's scratch buffer
/// ([`clamp_into_at`]): where they are then, for an execution with the same count.
pub(crate) fn bound(
    list: &HostList,
    src: (&ID3D12Resource, u64),
    count: Option<(&ID3D12Resource, u64)>,
    spec: (u32, u32, u32),
) -> Option<(ID3D12Resource, u64)> {
    let bytes = validate_layout(spec, src.1, count.map(|c| c.1))?;
    let c = clamp()?;
    let budget = list.budget(c.mode == Mode::Serial)?;
    let (dst, at) = list.indirect_slot(bytes)?;
    clamp_into_at(list, c, (&dst, at), budget, src, count, spec, 0).then_some((dst, at))
}

/// Bits of the clamp's `has_count`.
const IN_PARTS: u32 = 4;
/// The check of a record executed as made (`record_check`).
const CHECK: u32 = 8;

/// Why an indirect dispatch of a program with a group base is executed as
/// the title made it, not in parts ([`bounded`]): what keeps its record at
/// or below [`PART`] groups in x at every render size the layer gives (at
/// most 3840x2160: 240 x 136 tiles of 16 pixels), or that nothing read
/// says it can pass them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[cfg_attr(not(larp_title_data), allow(dead_code))]
pub(crate) enum Bound {
    /// The CPU writes the count and caps it: the batch cull's blocks
    /// (at most 17 and 1,024).
    Cpu = 0,
    /// The writer adds a fixed amount once per group of a dispatch of its
    /// own (the classified gathers, at most 9,180 at 2160p; the
    /// reconstruction, 1,170 at 1080p; the water simulation, 1,024).
    Writer = 1,
    /// The writer adds once per 16x16 tile of the screen (at most 32,640).
    Screen = 2,
    /// No bound is read for it, and nothing read says its record can pass
    /// the limit (it is not one of [`OVER`]); a diagnostics build checks
    /// every such record ([`record_check`]).
    Unread = 3,
}

// The programs by hash (`OVER`, `BOUNDED`): title data (`larp_title`).
larp_title::items!("crates-larp-gpu-src-indirect");

/// Whether an indirect dispatch of program `hash` is executed as the title
/// made it, and why. A flat program with an unknown bound can opt into
/// the existing split path on D3DMetal even without a private list.
pub(crate) fn bounded(hash: &str) -> Option<Bound> {
    if OVER.binary_search(&hash).is_ok() {
        return None;
    }
    let reason = BOUNDED.binary_search_by(|(h, _)| (*h).cmp(hash)).map_or(Bound::Unread, |i| BOUNDED[i].1);
    wide::exempt(reason, wide::enabled())
}

/// Diagnostics: in `list`, before the execution of the record at `src` of a
/// program [`bounded`] exempts, one group of the clamp's pipeline that reads
/// the record and notes in the list's budget words whether a dimension
/// passes [`PART`] (word 7) and the largest x (word 8). It writes no record
/// and charges no budget. The title's barrier that
/// orders the clamp's read of a record (`crate::barriers` `Read::widen`)
/// orders it. Replaces the list's compute root signature and pipeline
/// (callers bind theirs after). False, with nothing recorded, if the
/// record or the clamp is not there.
#[cfg(feature = "diagnostics")]
pub(crate) fn record_check(list: &HostList, (src, src_offset): (&ID3D12Resource, u64), tag: u32) -> bool {
    let Some(bytes) = validate_layout((2, 12, 1), src_offset, None) else { return false };
    let Some(c) = clamp() else { return false };
    let Some(budget) = list.budget(c.mode == Mode::Serial) else { return false };
    // SAFETY: a live D3D12 buffer resource.
    let base = unsafe { src.GetGPUVirtualAddress() };
    let (src_gpu, args_offset) = match src_offset.checked_add(bytes).filter(|&end| end <= u64::from(u32::MAX)) {
        Some(_) => (base, src_offset as u32),
        None => (base + src_offset, 0),
    };
    if !src_gpu.is_multiple_of(4) || !budget.gpu.is_multiple_of(4) {
        return false;
    }
    list.note_op(|| "check (ours, the group counts of a record executed as made by its count's bound)".to_owned());
    let constants = [2u32, 12, 1, args_offset, CHECK, tag];
    // The check only touches diagnostic budget words. Bind a valid UAV
    // for the (unused) record destination as in the regular path.
    record_passes(c, &list.list, budget, &[(src_gpu, src_gpu, budget.gpu, constants, 1)]);
    true
}

/// Diagnostics, from the budget words of a list's last run (word 7: exempt
/// records that asked more than [`PART`] groups in a dimension; word 8: the
/// largest x one asked; word 9: the tag of a program one of them was of,
/// its hash's first eight digits), since the last report.
#[cfg(feature = "diagnostics")]
pub(crate) static EXEMPT_ASKED: [std::sync::atomic::AtomicU64; 3] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 3];

/// The clamp into `list`'s scratch buffer `dst` from `at` bytes on, a place
/// no earlier clamp of the recording wrote (`HostList::indirect_slot`):
/// the scratch stays common, nothing orders the clamp's write after earlier
/// work (the title's barrier, widened, orders the record it reads), and one
/// global barrier orders it before the fetch.
#[allow(clippy::too_many_arguments)]
fn clamp_into_at(
    list: &HostList,
    c: &Clamp,
    (dst, at): (&ID3D12Resource, u64),
    budget: Budget<'_>,
    src: (&ID3D12Resource, u64),
    count: Option<(&ID3D12Resource, u64)>,
    spec: (u32, u32, u32),
    how: u32,
) -> bool {
    // (`LARP_NARROW_INDIRECT`: the title's barriers are not widened to the clamp's read; it waits itself)
    if crate::barriers::narrow_indirect() {
        crate::barriers::wait(list, crate::barriers::Wait::ClampBefore);
    }
    let recorded = record_clamp_at(c, &list.list, (dst, at), budget, src, count, spec, how);
    if recorded {
        if crate::perf_flags::clamp_scoped() {
            crate::barriers::clamp_after(list, dst);
        } else {
            crate::barriers::wait(list, crate::barriers::Wait::ClampAfter);
        }
    }
    recorded
}

/// Records the clamp, the records written from `dst_at` bytes into `dst`,
/// with no barrier and no transition ([`record_passes`]). `how`:
/// [`IN_PARTS`], one dispatch in parts ([`bound_split`]); 0, not. False,
/// with nothing recorded, if the layout or the addresses do not fit the
/// clamp.
#[allow(clippy::too_many_arguments)]
fn record_clamp_at(
    c: &Clamp,
    l: &ID3D12GraphicsCommandList,
    (dst, dst_at): (&ID3D12Resource, u64),
    budget: Budget<'_>,
    (src, src_offset): (&ID3D12Resource, u64),
    count: Option<(&ID3D12Resource, u64)>,
    (kind, stride, records): (u32, u32, u32),
    how: u32,
) -> bool {
    let Some(bytes) = validate_layout(
        (kind, stride, records),
        src_offset,
        count.map(|(_, off)| off),
    ) else {
        return false;
    };
    // SAFETY: live D3D12 buffer resources.
    let (src_base, dst_gpu) = unsafe { (src.GetGPUVirtualAddress(), dst.GetGPUVirtualAddress() + dst_at) };
    if !src_base.is_multiple_of(4) || !dst_gpu.is_multiple_of(4) || !budget.gpu.is_multiple_of(4) {
        return false;
    }
    let (src_gpu, args_offset) = match src_offset
        .checked_add(bytes)
        .filter(|&end| end <= u64::from(u32::MAX))
    {
        Some(_) => (src_base, src_offset as u32),
        None => {
            let Some(rebased) = src_base.checked_add(src_offset) else {
                return false;
            };
            (rebased, 0)
        }
    };
    let (count_gpu, has_count, count_offset) = match count {
        Some((buf, off)) => {
            // SAFETY: a live D3D12 buffer resource.
            let base = unsafe { buf.GetGPUVirtualAddress() };
            if !base.is_multiple_of(4) {
                return false;
            }
            match off.checked_add(4).filter(|&end| end <= u64::from(u32::MAX)) {
                Some(_) => (base, 1u32, off as u32),
                None => {
                    let Some(rebased) = base.checked_add(off) else {
                        return false;
                    };
                    (rebased, 1u32, 0u32)
                }
            }
        }
        None => (src_gpu, 0u32, 0u32),
    };
    let constants = [kind, stride, records, args_offset, has_count | how, count_offset];
    record_passes(c, l, budget, &[(src_gpu, count_gpu, dst_gpu, constants, records)]);
    true
}

/// One pass of the clamp: the source, count (or table) and destination
/// GPU addresses, its constants, and its records.
type Pass = (u64, u64, u64, [u32; 6], u32);

/// Records `passes` into `l`, the passes alone (the caller orders them,
/// [`clamp_into_at`]).
fn record_passes(c: &Clamp, l: &ID3D12GraphicsCommandList, budget: Budget<'_>, passes: &[Pass]) {
    // Diagnostics: counted.
    #[cfg(feature = "diagnostics")]
    if passes.iter().any(|pass| pass.3[4] & CHECK == 0) {
        crate::copystat::add(crate::copystat::C::IndirectBounded, 1);
    }
    // SAFETY: an open list; our root signature and pipeline; live source,
    // count, scratch destination, and budget buffers. `src` and `count` stay
    // in `COMMON` / `GENERIC_READ` via implicit buffer promotion, and the
    // scratch destination stays `COMMON`, as the host copies do.
    unsafe {
        let mut bound = false;
        debug_assert_eq!(c.mode == Mode::Serial, budget.snapshot.is_some());
        for &(src_gpu, count_gpu, dst_gpu, constants, records) in passes {
            if records == 0 {
                continue;
            }
            if !bound {
                l.SetComputeRootSignature(&c.root);
                l.SetPipelineState(&c.pso);
                l.SetComputeRootUnorderedAccessView(4, budget.gpu);
                bound = true;
            }
            l.SetComputeRoot32BitConstants(0, 6, constants.as_ptr().cast(), 0);
            l.SetComputeRootShaderResourceView(1, src_gpu);
            l.SetComputeRootShaderResourceView(2, count_gpu);
            l.SetComputeRootUnorderedAccessView(3, dst_gpu);
            if let Some((current, prior)) = budget.snapshot {
                serial::record(l, current, prior, records);
            } else {
                l.Dispatch(records.div_ceil(64), 1, 1);
            }
        }
    }
}

#[cfg(test)]
mod split_tests {
    use super::*;

    #[test]
    fn four_parts_hold_the_final_gather_at_3840x2160_and_two_do_not() {
        let groups = |w: u32, h: u32| w.div_ceil(16) * h.div_ceil(16) * 8;
        assert_eq!(groups(2560, 1440), 115_200);
        assert_eq!(groups(3840, 2160), 259_200);
        assert!(groups(3840, 2160) <= parts_for(true) * PART);
        assert!(groups(3840, 2160) > parts_for(false) * PART);
        assert!(groups(2560, 1440) <= parts_for(false) * PART);
    }

    #[test]
    fn the_source_carries_the_number_of_parts() {
        assert!(source_for(4).contains("static const uint SPLIT = 4;"));
        assert!(source_for(2).contains("static const uint SPLIT = 2;"));
        assert_eq!(source_for(2), SOURCE);
    }
}
