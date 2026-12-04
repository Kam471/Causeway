//! The mesh output diet (`VICTORY_MESH_DIET=1`, off by default), and a count
//! of mesh programs by the size of their declared outputs.
//!
//! A mesh program declares how many vertices and triangles one group may
//! output and what each of them carries. The card sets that much aside for
//! every group, however little the group writes. A test program on this PC
//! (RTX 5070 Ti; `victory-rig/micro`, runs em1 and em2) drew the same
//! vertices and triangles in 56,000 groups (7,000 draws of 8) in 0.57 ms with
//! small declarations, 1.12 ms with 256 vertices of 6 float4 and 256
//! triangles declared, and 1.38 ms with 128 vertices of 14 float4 (28 KiB)
//! and 256 triangles: about twice the cost once
//! a group declares more than about 16 KiB. What this saves in the title's
//! frame is not measured.
//!
//! With the diet:
//! - every mesh program's vertex and triangle maxima come down to the lanes
//!   of its group ([`host_maxima`]), not only those whose outputs pass
//!   D3D12's 32 KiB;
//! - a mesh program is linked to the pixel program of each pipeline once its
//!   declared outputs pass 16 KiB, not 32 ([`link_floor`]): the outputs that
//!   pixel program never reads are left out (`mesh_link`).
//!
//! Unset, `0` or any other value: everything as before.
use std::ffi::OsStr;

use super::container::MESH_OUTPUT_LIMIT;
use crate::dxbc::u32_at;
use crate::native::{NativeProgram, StageIo};
use crate::{Container, FourCC, ShaderError};

/// Declared outputs past this many bytes a group link a mesh program to its
/// pixel program with the diet on.
pub const DIET_LINK_FLOOR: u64 = 16 * 1024;

/// Whether the mesh output diet is on: `VICTORY_MESH_DIET=1`.
pub fn mesh_diet() -> bool {
    #[cfg(test)]
    if let Some(on) = DIET_FOR_TEST.get() {
        return on;
    }
    diet_on(std::env::var_os("VICTORY_MESH_DIET").as_deref())
}

fn diet_on(setting: Option<&OsStr>) -> bool {
    setting.is_some_and(|v| v == "1")
}

#[cfg(test)]
thread_local! {
    static DIET_FOR_TEST: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Runs `f` with the diet on or off on this thread, whatever the
/// environment says (tests).
#[cfg(test)]
pub(crate) fn with_diet<T>(on: bool, f: impl FnOnce() -> T) -> T {
    struct Restore(Option<bool>);
    impl Drop for Restore {
        fn drop(&mut self) {
            DIET_FOR_TEST.set(self.0);
        }
    }
    let _restore = Restore(DIET_FOR_TEST.replace(Some(on)));
    f()
}

/// The output writes of the last mesh program lowered on this thread, by
/// the row they write: [the lane's own, a culled triangle past the lanes,
/// any other] (tests).
#[cfg(test)]
pub(crate) fn take_mesh_rows() -> Option<[usize; 3]> {
    super::lower::MESH_ROWS.take()
}

/// Declared outputs past this many bytes a group make a mesh program a
/// template that each pipeline links to its pixel program: D3D12's 32 KiB,
/// or 16 KiB with the diet.
pub(crate) fn link_floor(diet: bool) -> u64 {
    if diet {
        DIET_LINK_FLOOR
    } else {
        MESH_OUTPUT_LIMIT
    }
}

/// The vertex and triangle maxima the host declares for a mesh program
/// that declares `declared` and runs `lanes` lanes a group. Without the
/// diet: the title's own while its outputs fit D3D12's 32 KiB (`fits`), else
/// no more than the lanes. With the diet: no more than the lanes always.
///
/// Why no more than the lanes changes no pixel (the translation, `lower.rs`):
/// a mesh group is one-dimensional, and every `storeVertexOutput`,
/// `storePrimitiveOutput` and `emitIndices` takes the lane's
/// `flattenedThreadIdInGroup` as the vertex or triangle it writes. So lane n
/// writes vertex n and triangle n and nothing else. The prologue also
/// writes the triangles past the lanes, but only as culled ones (all three
/// indices 0: no area), and a triangle that names a vertex no lane writes is
/// culled too (`emit_indices`). Past the lanes there are only vertices that
/// nothing writes or reads and triangles with no area.
pub(crate) fn host_maxima(declared: (u32, u32), lanes: u32, fits: bool, diet: bool) -> (u32, u32) {
    if fits && !diet {
        declared
    } else {
        (declared.0.min(lanes), declared.1.min(lanes))
    }
}

/// What a translated mesh program declares: output scalars a vertex
/// (`OSG1`) and a triangle (`PSG1`), and the maxima (`PSV0`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Declared {
    pub vertex_scalars: u64,
    pub primitive_scalars: u64,
    pub max_vertices: u32,
    pub max_primitives: u32,
}

impl Declared {
    pub(crate) fn of(dxil: &[u8]) -> Result<Self, ShaderError> {
        let c = Container::parse(dxil)?;
        let p = c
            .part(FourCC::PSV0)
            .ok_or(ShaderError::Malformed("missing mesh PSV"))?
            .data;
        let limits = u32_at(p, 16)?;
        let scalars = |tag| -> Result<u64, ShaderError> {
            let Some(part) = c.part(tag) else {
                return Ok(0);
            };
            let data = part.data;
            let count = u32_at(data, 0)? as usize;
            let start = u32_at(data, 4)? as usize;
            let rows = data
                .get(start..)
                .and_then(|s| s.get(..count.checked_mul(32)?))
                .ok_or(ShaderError::Malformed("truncated mesh signature"))?;
            Ok(rows
                .chunks_exact(32)
                .map(|r| u64::from(r[24].count_ones()))
                .sum())
        };
        Ok(Self {
            vertex_scalars: scalars(FourCC::OSG1)?,
            primitive_scalars: scalars(FourCC::PSG1)?,
            max_vertices: limits & 0xffff,
            max_primitives: limits >> 16,
        })
    }

    /// Output bytes a group at these maxima, as the DXIL validator counts
    /// them: 4 bytes a scalar, the maxima in whole 32s.
    pub(crate) fn bytes_at(&self, max_vertices: u32, max_primitives: u32) -> u64 {
        let align = |n: u32| u64::from(n).next_multiple_of(32);
        4 * (self.vertex_scalars * align(max_vertices)
            + self.primitive_scalars * align(max_primitives))
    }

    pub(crate) fn bytes(&self) -> u64 {
        self.bytes_at(self.max_vertices, self.max_primitives)
    }
}

/// A translated mesh program's declared output bytes a group.
pub fn declared_mesh_bytes(dxil: &[u8]) -> Result<u64, ShaderError> {
    Ok(Declared::of(dxil)?.bytes())
}

/// The buckets of the count, by declared output bytes a group: up to
/// 16 KiB, up to 24, up to 32 (D3D12's limit, which still fits), past 32.
pub const MESH_BUCKETS: [&str; 4] = ["<=16", "16-24", "24-32", ">32"];

/// The bucket ([`MESH_BUCKETS`]) of `bytes` declared outputs a group.
pub fn mesh_bucket(bytes: u64) -> usize {
    const KIB: u64 = 1024;
    match bytes {
        b if b <= 16 * KIB => 0,
        b if b <= 24 * KIB => 1,
        b if b <= 32 * KIB => 2,
        _ => 3,
    }
}

/// A translated mesh program against the title's program it came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MeshShape {
    /// Declared output bytes a group at the title's maxima.
    pub declared: u64,
    /// Declared output bytes a group at the maxima the host gets.
    pub host: u64,
    /// The title's vertex or triangle maximum is above the group's lanes.
    pub past_lanes: bool,
}

/// The shape of `dxil`, the translation of the title's mesh program
/// `native`; `None` if `native` is not a mesh program.
pub fn mesh_shape(dxil: &[u8], native: &NativeProgram) -> Result<Option<MeshShape>, ShaderError> {
    let StageIo::Ms(ms) = &native.io else {
        return Ok(None);
    };
    let d = Declared::of(dxil)?;
    // The lanes as the translation counts them (`lower.rs`).
    let lanes = ms
        .threads
        .next_multiple_of(if native.wave64 { 64 } else { 32 });
    Ok(Some(MeshShape {
        declared: d.bytes_at(ms.max_vertices, ms.max_primitives),
        host: d.bytes(),
        past_lanes: ms.max_vertices > lanes || ms.max_primitives > lanes,
    }))
}

/// Mesh programs and linked mesh+pixel pairs, counted by bucket.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MeshCounts {
    pub programs: u64,
    /// Programs by their outputs at the title's maxima.
    pub declared: [u64; 4],
    /// Programs by their outputs at the maxima the host gets.
    pub host: [u64; 4],
    /// Programs with a vertex or triangle maximum above their lanes.
    pub past_lanes: u64,
    /// Pairs linked, by the linked mesh program's outputs.
    pub linked: [u64; 4],
    /// Pairs whose mesh link failed (drawn with the program as translated).
    pub not_linked: u64,
}

impl MeshCounts {
    pub fn add_program(&mut self, shape: MeshShape) {
        self.programs += 1;
        self.declared[mesh_bucket(shape.declared)] += 1;
        self.host[mesh_bucket(shape.host)] += 1;
        self.past_lanes += u64::from(shape.past_lanes);
    }

    /// A pair linked with `linked` output bytes, or `None` if it failed.
    pub fn add_link(&mut self, linked: Option<u64>) {
        match linked {
            Some(bytes) => self.linked[mesh_bucket(bytes)] += 1,
            None => self.not_linked += 1,
        }
    }

    /// The log line. No program is named.
    pub fn line(&self, diet: bool) -> String {
        let buckets = |n: &[u64; 4]| {
            MESH_BUCKETS
                .iter()
                .zip(n)
                .map(|(b, n)| format!("{b} KiB {n}"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        format!(
            "{} mesh programs; declared outputs a group at the title's maxima: {}; as the host declares them: {}; {} declare more vertices or triangles than their lanes; mesh+pixel pairs linked: {} ({}), link failed: {}; VICTORY_MESH_DIET {}",
            self.programs,
            buckets(&self.declared),
            buckets(&self.host),
            self.past_lanes,
            self.linked.iter().sum::<u64>(),
            buckets(&self.linked),
            self.not_linked,
            if diet { "on" } else { "off" },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_diet_is_on_only_at_1() {
        assert!(!diet_on(None));
        assert!(!diet_on(Some(OsStr::new("0"))));
        assert!(!diet_on(Some(OsStr::new(""))));
        assert!(!diet_on(Some(OsStr::new("yes"))));
        assert!(diet_on(Some(OsStr::new("1"))));
    }

    #[test]
    fn the_link_floor_is_32_kib_without_the_diet() {
        assert_eq!(link_floor(false), MESH_OUTPUT_LIMIT);
        assert_eq!(link_floor(false), 32 * 1024);
        assert_eq!(link_floor(true), 16 * 1024);
    }

    /// Without the diet only outputs past 32 KiB bring the maxima down to
    /// the lanes, as before; with it every program's do. Maxima at or under
    /// the lanes stay as they are either way.
    #[test]
    fn maxima_come_down_to_the_lanes() {
        // 256 vertices and triangles, 128 lanes, outputs that fit.
        assert_eq!(host_maxima((256, 256), 128, true, false), (256, 256));
        assert_eq!(host_maxima((256, 256), 128, true, true), (128, 128));
        // Outputs past 32 KiB: the lanes either way.
        assert_eq!(host_maxima((256, 256), 128, false, false), (128, 128));
        assert_eq!(host_maxima((256, 256), 128, false, true), (128, 128));
        // Only the maximum above the lanes moves.
        assert_eq!(host_maxima((256, 64), 128, true, true), (128, 64));
        assert_eq!(host_maxima((64, 256), 128, true, true), (64, 128));
        // The title's 71 large programs: 128 of each at 128 lanes.
        assert_eq!(host_maxima((128, 128), 128, false, true), (128, 128));
        assert_eq!(host_maxima((96, 32), 128, true, true), (96, 32));
    }

    #[test]
    fn buckets_split_at_16_24_and_32_kib() {
        assert_eq!(mesh_bucket(0), 0);
        assert_eq!(mesh_bucket(16 * 1024), 0);
        assert_eq!(mesh_bucket(16 * 1024 + 1), 1);
        assert_eq!(mesh_bucket(24 * 1024), 1);
        assert_eq!(mesh_bucket(24 * 1024 + 1), 2);
        // D3D12's limit itself fits.
        assert_eq!(mesh_bucket(32 * 1024), 2);
        assert_eq!(mesh_bucket(32 * 1024 + 1), 3);
        // The title's large programs: 65 to 71 scalars at 128 vertices.
        assert_eq!(mesh_bucket(4 * 65 * 128), 3);
        assert_eq!(MESH_BUCKETS.len(), 4);
    }

    #[test]
    fn bytes_round_the_maxima_up_to_32() {
        let d = Declared {
            vertex_scalars: 40,
            primitive_scalars: 1,
            max_vertices: 97,
            max_primitives: 1,
        };
        assert_eq!(d.bytes(), 4 * (40 * 128 + 32));
        assert_eq!(d.bytes_at(128, 32), d.bytes());
        assert_eq!(d.bytes_at(0, 0), 0);
    }

    #[test]
    fn counts_by_bucket_and_line() {
        let mut c = MeshCounts::default();
        // One program the lane clamp moves down a bucket, one past 32 KiB,
        // one small.
        c.add_program(MeshShape {
            declared: 30 * 1024,
            host: 20 * 1024,
            past_lanes: true,
        });
        c.add_program(MeshShape {
            declared: 4 * 70 * 128,
            host: 4 * 70 * 128,
            past_lanes: false,
        });
        c.add_program(MeshShape {
            declared: 1024,
            host: 1024,
            past_lanes: false,
        });
        c.add_link(Some(8 * 1024));
        c.add_link(Some(17 * 1024));
        c.add_link(None);
        assert_eq!(c.programs, 3);
        assert_eq!(c.declared, [1, 0, 1, 1]);
        assert_eq!(c.host, [1, 1, 0, 1]);
        assert_eq!(c.past_lanes, 1);
        assert_eq!(c.linked, [1, 1, 0, 0]);
        assert_eq!(c.not_linked, 1);
        let line = c.line(true);
        assert!(line.starts_with("3 mesh programs; "), "{line}");
        assert!(
            line.contains("title's maxima: <=16 KiB 1, 16-24 KiB 0, 24-32 KiB 1, >32 KiB 1;"),
            "{line}"
        );
        assert!(
            line.contains(
                "as the host declares them: <=16 KiB 1, 16-24 KiB 1, 24-32 KiB 0, >32 KiB 1;"
            ),
            "{line}"
        );
        assert!(
            line.contains("1 declare more vertices or triangles than their lanes"),
            "{line}"
        );
        assert!(
            line.contains(
                "pairs linked: 2 (<=16 KiB 1, 16-24 KiB 1, 24-32 KiB 0, >32 KiB 0), link failed: 1"
            ),
            "{line}"
        );
        assert!(line.ends_with("VICTORY_MESH_DIET on"), "{line}");
        assert!(c.line(false).ends_with("VICTORY_MESH_DIET off"));
    }
}
