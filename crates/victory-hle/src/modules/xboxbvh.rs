//! HLE replacement for `XboxBvhBuilder.dll` when hardware RT-core raytracing
//! is enabled (`VICTORY_HW_RT=1`).
//!
//! Instead of loading the Xbox software BVH compute builder DLL and dispatching
//! its ~52 spilled compute shaders, this module intercepts all 12 C++ exports
//! of `XboxBvhBuilder` and forwards BLAS/TLAS prebuild, build, rehydrate, and
//! copy operations directly to `victory_gpu::hwrt` (native host DXR 1.1).
//!
//! Ported from Leslie-d-a/VIctory-NVIDIA-HWRT 61e389e0; original by
//! dakisback2/VIctory-Nvidia-Linux ecc49d5b (GPL-3.0).
//!
//! With `VICTORY_BVH_STUB=1` and ray tracing off, the title's own library
//! stays and only the exports that make or change a structure do nothing
//! ([`stub`]).

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

use victory_gpu::hwrt::{
    XboxBatchedBuildDesc2, XboxBuildDesc, XboxBuildInputs, XboxPostbuildDesc, XboxPrebuildInfo,
};
use victory_gpu::object::{HRESULT, Object, S_OK};

type This = *const Object;

use crate::{HleExport, HleModule};

/// `XboxBvhBuilder::XboxBvhBuilder(ID3D12Device11*, bool)`.
/// Object size in `XboxBvhBuilder.dll` is 24 bytes (`[usize; 3]`).
/// MSVC x64 constructor ABI returns `this`.
extern "system" fn ctor(
    this: *mut [usize; 3],
    _device: This,
    rehydrate_only: bool,
) -> *mut [usize; 3] {
    if !this.is_null() {
        // SAFETY: title allocates the 24-byte XboxBvhBuilder object.
        unsafe { *this = [0, 0, 0] };
    }
    tracing::info!(rehydrate_only, "HLE XboxBvhBuilder constructed (hardware DXR 1.1)");
    this
}

/// `XboxBvhBuilder::~XboxBvhBuilder()`.
extern "system" fn dtor(this: *mut [usize; 3]) {
    if !this.is_null() {
        // SAFETY: title's 24-byte XboxBvhBuilder object.
        unsafe { *this = [0, 0, 0] };
    }
}

/// `XboxBvhBuilder::Set64BitMortonCodes(bool)`.
extern "system" fn set_64bit_morton(_this: *mut c_void, _enable: bool) {}

/// `XboxBvhBuilder::GetRaytracingAccelerationStructurePrebuildInfo(...)`.
extern "system" fn get_prebuild_info(
    _this: *mut c_void,
    inputs: *const XboxBuildInputs,
    stream_desc: *const u8,
    out: *mut XboxPrebuildInfo,
) {
    victory_gpu::hwrt::prebuild_info(inputs, stream_desc, out);
}

/// `XboxBvhBuilder::BuildRaytracingAccelerationStructure(...)`.
extern "system" fn build_single(
    _this: *mut c_void,
    list: This,
    desc: *const XboxBuildDesc,
    num_postbuild: u32,
    postbuild: *const XboxPostbuildDesc,
) {
    victory_gpu::hwrt::build_single(list, desc, num_postbuild, postbuild);
}

/// `XboxBvhBuilder::BuildRaytracingAccelerationStructureBatched2X(...)`.
extern "system" fn build_batched2(
    _this: *mut c_void,
    list: This,
    num_descs: u32,
    descs: *const XboxBatchedBuildDesc2,
) {
    victory_gpu::hwrt::build_batched2(list, num_descs, descs);
}

/// `XboxBvhBuilder::CopyRaytracingAccelerationStructure(...)`.
extern "system" fn copy_as(
    _this: *mut c_void,
    list: This,
    dest_va: u64,
    src_va: u64,
    mode: u32,
) {
    victory_gpu::hwrt::copy_as(list, dest_va, src_va, mode);
}

/// `XboxBvhBuilder::RehydrateRaytracingAccelerationStructureBatched2X(...)`.
extern "system" fn rehydrate_batched2(
    _this: *mut c_void,
    list: This,
    num_descs: u32,
    descs: *const XboxBuildDesc,
    src_vas: *const u64,
) -> HRESULT {
    victory_gpu::hwrt::rehydrate_batched2(list, num_descs, descs, src_vas)
}

/// `XboxBvhBuilder::RehydrateRaytracingAccelerationStructureBatchedX(...)`.
extern "system" fn rehydrate_batched(
    _this: *mut c_void,
    list: This,
    num_descs: u32,
    descs: *const XboxBuildDesc,
) -> HRESULT {
    victory_gpu::hwrt::rehydrate_batched2(list, num_descs, descs, std::ptr::null())
}

/// `XboxBvhBuilder::RehydrateRaytracingAccelerationStructureX(...)`.
extern "system" fn rehydrate_cpu(
    _this: *mut c_void,
    _device: This,
    _desc: *const XboxBuildDesc,
) -> HRESULT {
    S_OK
}

/// `XboxBvhBuilder::ValidateRehydrateAccelerationStructureBuildDesc(...)`.
extern "system" fn validate_rehydrate(_this: *mut c_void, _desc: *const XboxBuildDesc) -> HRESULT {
    S_OK
}

/// `XboxBvhBuilder::CpuValidateResultX(...)`.
extern "system" fn cpu_validate(_this: *mut c_void, _list: This, _desc: *const XboxBuildDesc) {}

/// The library's file name.
const BUILDER_DLL: &str = "XboxBvhBuilder.dll";

/// Whether the title's builder library is kept from its work
/// (`VICTORY_BVH_STUB=1`; off without it): its builds, copies, rehydrations
/// and validations do nothing. Only while nothing uses what they make: not
/// with the builder's programs (`VICTORY_BVH_BUILDER=1`) and not with
/// hardware ray tracing (`VICTORY_HW_RT=1`, where the library is ours).
///
/// Why (foxhound PR #418 by wellisrite, commit 467bbf6; GPL-3.0, as this):
/// with the builder's programs off the dispatches the library records are
/// dropped anyway (320 to 357 a frame in a busy street there), while it still
/// takes upload memory and descriptors for them. The constructor, the
/// destructor and the prebuild information stay the library's: the title
/// sizes its memory by the last.
///
/// What may differ: a build asked for post-build information (a compacted
/// size) leaves the slot unwritten. That is so without this switch too, since
/// the program that would write it is dropped and sizes are answered only
/// with the builder on (`victory_gpu::dxr::answers`). A copy copies nothing.
/// The first of each is logged once a run.
pub fn stub() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        // First: it turns `VICTORY_BVH_BUILDER` off where both are asked for.
        let hardware = victory_gpu::hwrt::requested();
        let var = |name: &str| std::env::var(name).ok();
        let on = stub_rule(var("VICTORY_BVH_STUB").as_deref(), var("VICTORY_BVH_BUILDER").as_deref(), hardware);
        if !on && var("VICTORY_BVH_STUB").is_some_and(|v| v.trim() == "1") {
            tracing::info!("structure builder: VICTORY_BVH_STUB=1 does nothing, ray tracing is on");
        }
        on
    })
}

/// [`stub`]'s rule. (The builder's switch is read as
/// `victory_gpu::pipeline::builder_allowed` does, hardware ray tracing's by
/// `victory_gpu::hwrt::requested`.)
fn stub_rule(asked: Option<&str>, builder: Option<&str>, hardware: bool) -> bool {
    asked.is_some_and(|v| v.trim() == "1") && builder != Some("1") && !hardware
}

/// What a skipped export does instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Skip {
    /// Nothing; a request for post-build information is noted.
    Build,
    /// The same, for a batch.
    Batched,
    /// Nothing; noted.
    Copy,
    /// `S_OK`.
    Rehydrate,
    /// Nothing.
    Validate,
    /// `S_OK`.
    ValidateDesc,
}

/// The exports skipped with [`stub`]. Not among them: the constructor, the
/// destructor, `Set64BitMortonCodes` and the prebuild information.
static SKIPPED: [(&str, Skip); 8] = [
    (
        "?BuildRaytracingAccelerationStructure@XboxBvhBuilder@@QEAAXPEAUID3D12GraphicsCommandList4@@PEBUD3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC@@IPEBUD3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_DESC@@@Z",
        Skip::Build,
    ),
    (
        "?BuildRaytracingAccelerationStructureBatched2X@XboxBvhBuilder@@QEAAXPEAUID3D12GraphicsCommandList6@@IPEBUD3D12XBOX_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_BATCHED_DESC2@@@Z",
        Skip::Batched,
    ),
    (
        "?CopyRaytracingAccelerationStructure@XboxBvhBuilder@@QEAAXPEAUID3D12GraphicsCommandList4@@_K1W4D3D12_RAYTRACING_ACCELERATION_STRUCTURE_COPY_MODE@@@Z",
        Skip::Copy,
    ),
    (
        "?RehydrateRaytracingAccelerationStructureBatched2X@XboxBvhBuilder@@QEAAJPEAUID3D12GraphicsCommandList8@@IPEBUD3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC@@PEB_K@Z",
        Skip::Rehydrate,
    ),
    (
        "?RehydrateRaytracingAccelerationStructureBatchedX@XboxBvhBuilder@@QEAAJPEAUID3D12GraphicsCommandList8@@IPEBUD3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC@@@Z",
        Skip::Rehydrate,
    ),
    (
        "?RehydrateRaytracingAccelerationStructureX@XboxBvhBuilder@@QEAAJPEAUID3D12Device11@@PEBUD3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC@@@Z",
        Skip::Rehydrate,
    ),
    (
        "?CpuValidateResultX@XboxBvhBuilder@@QEAAXPEAUID3D12GraphicsCommandList4@@PEBUD3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC@@@Z",
        Skip::Validate,
    ),
    (
        "?ValidateRehydrateAccelerationStructureBuildDesc@XboxBvhBuilder@@QEAAJPEBUD3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC@@@Z",
        Skip::ValidateDesc,
    ),
];

/// Calls skipped since the start: builds (both kinds), copies, rehydrations,
/// validations.
static COUNTS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// Calls skipped since the start, for a line: builds, copies, rehydrations,
/// validations.
pub fn skipped() -> [u64; 4] {
    COUNTS.each_ref().map(|n| n.load(Relaxed))
}

fn skip(kind: usize) {
    COUNTS[kind].fetch_add(1, Relaxed);
}

/// Our function for the title's import of `name` from `dll`, if it is one of
/// those skipped and they are ([`stub`]).
pub fn stub_import(dll: &str, name: &str) -> Option<usize> {
    let ours = skip_of(dll, name).filter(|_| stub())?;
    tracing::info!(name, "structure builder: this call does nothing (VICTORY_BVH_STUB)");
    Some(match ours {
        Skip::Build => skip_build as *const () as usize,
        Skip::Batched => skip_batched as *const () as usize,
        Skip::Copy => skip_copy as *const () as usize,
        Skip::Rehydrate => skip_rehydrate as *const () as usize,
        Skip::Validate => skip_validate as *const () as usize,
        Skip::ValidateDesc => skip_validate_desc as *const () as usize,
    })
}

fn skip_of(dll: &str, name: &str) -> Option<Skip> {
    if !dll.eq_ignore_ascii_case(BUILDER_DLL) {
        return None;
    }
    SKIPPED.iter().find(|(n, _)| *n == name).map(|(_, kind)| *kind)
}

/// A skipped build asked for `posts` pieces of post-build information: said
/// once a run.
fn post_build_asked(posts: u32) {
    static SAID: AtomicBool = AtomicBool::new(false);
    if posts > 0 && !SAID.load(Relaxed) && !SAID.swap(true, Relaxed) {
        tracing::warn!(posts, "structure builder: a skipped build asked for post-build information, which stays unwritten (VICTORY_BVH_STUB; said once)");
    }
}

extern "system" fn skip_build(_this: *mut c_void, _list: This, _desc: *const XboxBuildDesc, posts: u32, _post: *const XboxPostbuildDesc) {
    post_build_asked(posts);
    skip(0);
}

extern "system" fn skip_batched(_this: *mut c_void, _list: This, count: u32, descs: *const XboxBatchedBuildDesc2) {
    if !descs.is_null() {
        // SAFETY: the title's array of `count` descs, which the library itself
        // would read in this call.
        let posts = (0..count as usize).map(|i| unsafe { (&raw const (*descs.add(i)).num_postbuild_info_descs).read_unaligned() });
        post_build_asked(posts.max().unwrap_or(0));
    }
    skip(0);
}

extern "system" fn skip_copy(_this: *mut c_void, _list: This, _dest: u64, _source: u64, mode: u32) {
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.load(Relaxed) && !SAID.swap(true, Relaxed) {
        tracing::warn!(mode, "structure builder: a copy of a skipped build copies nothing (VICTORY_BVH_STUB; said once)");
    }
    skip(1);
}

extern "system" fn skip_rehydrate(_this: *mut c_void, _a: *mut c_void, _b: u64, _c: *const c_void, _d: *const c_void) -> HRESULT {
    skip(2);
    S_OK
}

extern "system" fn skip_validate(_this: *mut c_void, _list: This, _desc: *const XboxBuildDesc) {
    skip(3);
}

extern "system" fn skip_validate_desc(_this: *mut c_void, _desc: *const XboxBuildDesc) -> HRESULT {
    skip(3);
    S_OK
}

pub(crate) fn module() -> HleModule {
    HleModule {
        name: "xboxbvh",
        dlls: &["xboxbvhbuilder.dll"],
        exports: vec![
            HleExport {
                name: "??0XboxBvhBuilder@@QEAA@PEAUID3D12Device11@@_N@Z",
                address: ctor as *const () as usize,
            },
            HleExport {
                name: "??1XboxBvhBuilder@@QEAA@XZ",
                address: dtor as *const () as usize,
            },
            HleExport {
                name: "?Set64BitMortonCodes@XboxBvhBuilder@@QEAAX_N@Z",
                address: set_64bit_morton as *const () as usize,
            },
            HleExport {
                name: "?GetRaytracingAccelerationStructurePrebuildInfo@XboxBvhBuilder@@QEAAXPEBUD3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS@@PEBUD3D12XBOX_XDXR_STREAM_DESC@@PEAUD3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO@@@Z",
                address: get_prebuild_info as *const () as usize,
            },
            HleExport {
                name: "?BuildRaytracingAccelerationStructure@XboxBvhBuilder@@QEAAXPEAUID3D12GraphicsCommandList4@@PEBUD3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC@@IPEBUD3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_DESC@@@Z",
                address: build_single as *const () as usize,
            },
            HleExport {
                name: "?BuildRaytracingAccelerationStructureBatched2X@XboxBvhBuilder@@QEAAXPEAUID3D12GraphicsCommandList6@@IPEBUD3D12XBOX_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_BATCHED_DESC2@@@Z",
                address: build_batched2 as *const () as usize,
            },
            HleExport {
                name: "?CopyRaytracingAccelerationStructure@XboxBvhBuilder@@QEAAXPEAUID3D12GraphicsCommandList4@@_K1W4D3D12_RAYTRACING_ACCELERATION_STRUCTURE_COPY_MODE@@@Z",
                address: copy_as as *const () as usize,
            },
            HleExport {
                name: "?RehydrateRaytracingAccelerationStructureBatched2X@XboxBvhBuilder@@QEAAJPEAUID3D12GraphicsCommandList8@@IPEBUD3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC@@PEB_K@Z",
                address: rehydrate_batched2 as *const () as usize,
            },
            HleExport {
                name: "?RehydrateRaytracingAccelerationStructureBatchedX@XboxBvhBuilder@@QEAAJPEAUID3D12GraphicsCommandList8@@IPEBUD3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC@@@Z",
                address: rehydrate_batched as *const () as usize,
            },
            HleExport {
                name: "?RehydrateRaytracingAccelerationStructureX@XboxBvhBuilder@@QEAAJPEAUID3D12Device11@@PEBUD3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC@@@Z",
                address: rehydrate_cpu as *const () as usize,
            },
            HleExport {
                name: "?ValidateRehydrateAccelerationStructureBuildDesc@XboxBvhBuilder@@QEAAJPEBUD3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC@@@Z",
                address: validate_rehydrate as *const () as usize,
            },
            HleExport {
                name: "?CpuValidateResultX@XboxBvhBuilder@@QEAAXPEAUID3D12GraphicsCommandList4@@PEBUD3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC@@@Z",
                address: cpu_validate as *const () as usize,
            },
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_work_is_skipped_only_with_ray_tracing_off() {
        assert!(stub_rule(Some("1"), None, false));
        assert!(stub_rule(Some(" 1 "), Some("0"), false));
        // Not asked for.
        assert!(!stub_rule(None, None, false));
        assert!(!stub_rule(Some("0"), None, false));
        assert!(!stub_rule(Some(""), None, false));
        // The title's builder, hardware ray tracing.
        assert!(!stub_rule(Some("1"), Some("1"), false));
        assert!(!stub_rule(Some("1"), None, true));
        assert!(!stub_rule(Some("1"), Some("0"), true));
    }

    #[test]
    fn what_makes_a_structure_is_skipped_and_the_rest_is_the_librarys() {
        let kind = |part: &str| {
            let names: Vec<_> = SKIPPED.iter().filter(|(n, _)| n.starts_with(part)).collect();
            assert_eq!(names.len(), 1, "{part}");
            skip_of("xboxbvhbuilder.DLL", names[0].0).unwrap()
        };
        assert_eq!(kind("?BuildRaytracingAccelerationStructure@"), Skip::Build);
        assert_eq!(kind("?BuildRaytracingAccelerationStructureBatched2X@"), Skip::Batched);
        assert_eq!(kind("?CopyRaytracingAccelerationStructure@"), Skip::Copy);
        assert_eq!(kind("?RehydrateRaytracingAccelerationStructureBatched2X@"), Skip::Rehydrate);
        assert_eq!(kind("?RehydrateRaytracingAccelerationStructureBatchedX@"), Skip::Rehydrate);
        assert_eq!(kind("?RehydrateRaytracingAccelerationStructureX@"), Skip::Rehydrate);
        assert_eq!(kind("?CpuValidateResultX@"), Skip::Validate);
        assert_eq!(kind("?ValidateRehydrateAccelerationStructureBuildDesc@"), Skip::ValidateDesc);
        // Every name is one of the library's as our own replacement has them, and what is left
        // of those is the constructor, the destructor, the Morton codes and the prebuild sizes.
        let exports: Vec<_> = module().exports.iter().map(|e| e.name).collect();
        assert!(SKIPPED.iter().all(|(n, _)| exports.contains(n)));
        let mut left: Vec<_> = exports.iter().filter(|n| skip_of(BUILDER_DLL, n).is_none()).map(|n| n.split('@').next().unwrap()).collect();
        left.sort_unstable();
        assert_eq!(left, ["??0XboxBvhBuilder", "??1XboxBvhBuilder", "?GetRaytracingAccelerationStructurePrebuildInfo", "?Set64BitMortonCodes"]);
        // Another library's function of the same name.
        assert_eq!(skip_of("Bink2Scarlett.dll", SKIPPED[0].0), None);
        assert_eq!(skip_of(BUILDER_DLL, "DllMain"), None);
    }

    #[test]
    fn skipped_calls_are_counted_and_say_ok() {
        let null = std::ptr::null_mut::<c_void>();
        let before = skipped();
        // SAFETY: integers and a pointer, for which zero is a value.
        let descs: [XboxBatchedBuildDesc2; 2] = unsafe { std::mem::zeroed() };
        skip_build(null, std::ptr::null(), std::ptr::null(), 0, std::ptr::null());
        skip_batched(null, std::ptr::null(), 2, descs.as_ptr());
        skip_batched(null, std::ptr::null(), 2, std::ptr::null());
        skip_copy(null, std::ptr::null(), 0, 0, 0);
        assert_eq!(skip_rehydrate(null, null, 0, null, null), S_OK);
        skip_validate(null, std::ptr::null(), std::ptr::null());
        assert_eq!(skip_validate_desc(null, std::ptr::null()), S_OK);
        let after = skipped();
        assert_eq!([0, 1, 2, 3].map(|k| after[k] - before[k]), [3, 1, 1, 2]);
    }
}
