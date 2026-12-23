//! Xbox Series shaders to host shaders.
//!
//! An Xbox Series shader is a standard DXBC container ([`dxbc`]). Its `DXIL`
//! part ([`dxil`]) may carry Xbox additions around the LLVM bitcode: an
//! `XDAT` table before it indexing blobs after it, among them `xbop`
//! (compiler options) and the zlib-compressed GFX10 code. The bitcode may use
//! console-only intrinsics, so the GFX10 code is translated in general.

/// `eprintln!` for this crate without the standard one's panic when the
/// write fails (a closed pipe, a full disk): this crate runs in the
/// title's process, where that panic ends the game. As `larp_core::out`,
/// which this crate does not depend on (`LARP_CONSOLE_SAFE=0` gives back the panic).
#[cfg(not(test))]
#[allow(unused_macros)]
macro_rules! eprintln {
    () => {
        eprintln!("")
    };
    ($($line:tt)*) => {{
        use ::std::io::Write as _;
        let r = ::std::writeln!(::std::io::stderr().lock(), $($line)*);
        if r.is_err() && !crate::console_safe() {
            panic!("failed printing to stderr");
        }
    }};
}

/// `LARP_CONSOLE_SAFE` (on unless `0` or `off`).
#[cfg(not(test))]
#[allow(dead_code)]
fn console_safe() -> bool {
    static ON: ::std::sync::OnceLock<bool> = ::std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        ::std::env::var("LARP_CONSOLE_SAFE").map_or(true, |v| {
            let v = v.trim();
            v != "0" && !v.eq_ignore_ascii_case("off")
        })
    })
}

pub mod bvh;
pub mod dxbc;
pub mod dxil;
pub mod emit;
pub mod gfx10;
pub mod io;
pub mod ir;
pub mod native;
pub mod resource;
pub(crate) mod scope;
pub mod spill;
pub mod structure;

pub use dxbc::{Container, FourCC, Part};
pub use dxil::{DxilProgram, ShaderKind, XboxExtras};
pub use native::{
    HwStage, NativeProgram, ResourceType, RootParam, RootType, UsedResource, native_programs,
};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ShaderError {
    #[error("not a DXBC container")]
    NotDxbc,
    #[error("malformed shader: {0}")]
    Malformed(&'static str),
    #[error("GFX10 code at {offset:#x}: {reason}")]
    Isa { offset: usize, reason: &'static str },
    /// Valid code the translator cannot handle yet: an opcode name or a construct.
    #[error("GFX10 code at {offset:#x}: {what} is not supported")]
    Unsupported { offset: usize, what: &'static str },
}

/// The translator's own sources, by which translations kept on disk tell
/// whether this translator made them (`larp-gpu` `shader_cache`): a
/// rebuild that changed no file here keeps them (the fork larp-amd,
/// 4436f8f1). Every source file of the crate but the data files of the
/// rules by hash (title data, `larp_title`: the tables read by the code of
/// `emit::by_hash` and `emit::sites`): each translation is kept by what of
/// them applies to its program instead ([`emit::rules_for`]). The lists
/// by hash that the code reads outside those tables (`by_hash::LOOPS_OPEN`,
/// `levers::TILE_BALANCE`, `lower::FACE_PROGRAMS`) are title data too, and are among the sources:
/// a build without the title data does not take a build's translations
/// that had it.
pub fn sources() -> &'static [&'static str] {
    &[
        include_str!("bvh.rs"),
        include_str!("dxbc.rs"),
        include_str!("dxil.rs"),
        include_str!("emit/alike.rs"),
        include_str!("emit/bitcode.rs"),
        include_str!("emit/bitcode/load_vec.rs"),
        include_str!("emit/bitcode/opt.rs"),
        include_str!("emit/bitcode/opt/cbv_remat.rs"),
        include_str!("emit/bitcode/opt/certain_loads.rs"),
        include_str!("emit/bitcode/opt/cfg_clean.rs"),
        include_str!("emit/bitcode/opt/dedup_barriers.rs"),
        include_str!("emit/bitcode/opt/hoist_handles.rs"),
        include_str!("emit/bitcode/opt/phi_forwarders.rs"),
        include_str!("emit/bitcode/opt/pressure.rs"),
        include_str!("emit/bitcode/opt/select_tree.rs"),
        include_str!("emit/bitcode/pairs.rs"),
        include_str!("emit/bitcode/passes.rs"),
        include_str!("emit/buffer_tests.rs"),
        include_str!("emit/by_hash.rs"),
        include_str!("emit/by_hash/rr_raw.rs"),
        larp_title::text!("crates-larp-shader-src-emit-by_hash"),
        include_str!("emit/container.rs"),
        include_str!("emit/dot4.rs"),
        include_str!("emit/counted.rs"),
        include_str!("emit/f16native.rs"),
        include_str!("emit/halves.rs"),
        include_str!("emit/host.rs"),
        include_str!("emit/intersect.rs"),
        include_str!("emit/levers.rs"),
        larp_title::text!("crates-larp-shader-src-emit-levers"),
        include_str!("emit/lower.rs"),
        include_str!("emit/lower/rr_raw.rs"),
        larp_title::text!("crates-larp-shader-src-emit-lower"),
        include_str!("emit/made.rs"),
        include_str!("emit/meshexact.rs"),
        include_str!("emit/meshcounts.rs"),
        include_str!("emit/mod.rs"),
        include_str!("emit/own_bits.rs"),
        include_str!("emit/rect.rs"),
        include_str!("emit/rayquery.rs"),
        include_str!("emit/sampler.rs"),
        include_str!("emit/shader.rs"),
        include_str!("emit/sites.rs"),
        include_str!("emit/threading.rs"),
        include_str!("emit/tile_balance.rs"),
        include_str!("emit/validator.rs"),
        include_str!("emit/wave.rs"),
        include_str!("gfx10/fields.rs"),
        include_str!("gfx10/mod.rs"),
        include_str!("gfx10/opcodes.rs"),
        include_str!("gfx10/sp3.rs"),
        include_str!("io.rs"),
        include_str!("ir.rs"),
        include_str!("lib.rs"),
        include_str!("native.rs"),
        include_str!("resource.rs"),
        include_str!("scope.rs"),
        include_str!("spill.rs"),
        include_str!("structure.rs"),
    ]
}

/// The switches the translation of a shader reads (`LARP_...`): part of
/// what a kept translation was made with.
pub const SWITCHES: &[&str] = &[
    "LARP_BARRIER_UAV",
    "LARP_BFE_NATIVE",
    "LARP_BOUNDED_SCALAR_READS",
    "LARP_BVH_FENCES",
    "LARP_COLOUR_GUARD",
    "LARP_COMPACT_EXPORTS",
    "LARP_EXCHANGE_BANKS",
    "LARP_F16_NATIVE",
    "LARP_FAST_FP",
    "LARP_FINITE_LEGACY_MUL",
    "LARP_FMA_SPLIT",
    "LARP_IDLE_LDS_LOCAL",
    "LARP_INT16_INLINE_F32",
    "LARP_DECODE_FIXES",
    "LARP_DECAL_FINITE_MATH",
    "LARP_DPP_ROW_MASK_CONSOLE",
    "LARP_INLINE_F64_BITS",
    "LARP_JOIN_EDGES",
    "LARP_LANE_PAIRS_NVIDIA",
    "LARP_LANE_UNIFORM_IMPLICIT",
    "LARP_LDS_BOUNDS",
    "LARP_LDS_BOUNDS_EXEMPT",
    "LARP_LEGACY_FINITE",
    "LARP_READFIRSTLANE_ONE_SELECT",
    "LARP_LEGACY_NEUTRAL",
    "LARP_LOOP_EXIT",
    "LARP_LOOP_REPORT",
    "LARP_MAD64_CARRY_DWORDS",
    "LARP_PAIRS_FIXES",
    "LARP_MESH_EDGE_FLAGS",
    "LARP_MESH_EXACT",
    "LARP_MESH_FOLD",
    "LARP_MINMAX_NONZERO",
    "LARP_MOVREL_WATERFALL",
    "LARP_NV_USER_ZERO",
    "LARP_OPT_CANON_CMP",
    "LARP_OPT_CFG_CLEAN",
    "LARP_OPT_DEDUP_BARRIERS",
    "LARP_OPT_HOIST_HANDLES",
    "LARP_OPT_SELECT_TREE",
    "LARP_ROUNDED_POINT_SAMPLES",
    "LARP_ROAD_NORMAL_GRADIENTS",
    "LARP_REG_OPT",
    "LARP_RR_RT_BLEND",
    "LARP_SOFT_RT",
    "LARP_SOUND_LEGACY_MULS",
    "LARP_SHADER_LOOP_LIMIT",
    "LARP_WAVEC_BARRIERS",
    "LARP_WIDEN_BARRIER_REFUSE",
    "LARP_SHADER_OPT",
    "LARP_TILE_BALANCE_CAP",
    "LARP_TILE_BALANCE_CLAMP",
    "LARP_INT_MEDIAN_BOUNDS",
    "LARP_F16_RNE_FAST",
    "LARP_TYPED_HEAP_ATOMICS",
    "LARP_IMAGE_G16_ADDR",
    "LARP_DS_WRAP_DATA",
    "LARP_RAY_EXTENT_BITS",
    "LARP_RAY_TMIN_CLAMP",
    "LARP_SCALAR_ADD_SCC",
    "LARP_GET_LOD_COORDS",
    "LARP_PERMLANE_LANES",
    "LARP_CVT_RPI_EXACT",
    "LARP_ISA_BITWISE_MODS",
    "LARP_CUBE_LEAST_LEVEL",
    "LARP_DOT4_I8",
    "LARP_CBV_REMAT",
    "LARP_FUSE_CBV_ROWS",
    "LARP_LOAD_VEC",
    "LARP_LOCAL_SCHED",
    "LARP_PHI_FORWARDERS",
];
