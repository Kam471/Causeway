//! Alternate, uncached mesh pipeline for drivers without a native mesh
//! stage. Run the same GFX10 program as compute. Replace only its exports
//! with writes to a private group record. A vertex shader pulls one triangle
//! corner at a time from that record. The optional triangle weight path
//! recompiles the pixel stage too. All guest bindings must match.
use super::HostShader;
use super::bitcode::{Attr, Bin, Cast, Term, V, pred};
use super::container::SigElement;
use super::shader::Shader;
use crate::native::HwStage;
use std::cell::RefCell;

mod arguments;
pub(super) mod geometry;
mod vertex;
pub(super) mod weights;
pub use arguments::mesh_argument_program;

/// Separate from guest root parameters and reserved table slots. Refuse
/// a real conflict instead of moving an application's root binding.
pub const MESH_REPLAY_SLOT: u8 = super::sites::SLOT_RTAS - 1;

#[derive(Debug, PartialEq, Eq)]
pub struct MeshReplay {
    pub compute: Vec<u8>,
    pub vertex: Vec<u8>,
    /// One tightly packed, 16-byte aligned region per dispatched group.
    pub group_bytes: u32,
    /// Draw this many vertices per instance, one instance per group.
    pub corners: u32,
    /// Compute reads a base group number in the reserved replay SRV.
    pub reads_base: bool,
}

thread_local! {
    // A pipeline can be built on any compiler thread. Scope the alternate
    // export mode to exactly one request, including during unwinding.
    static REQUEST: RefCell<Option<Option<MeshReplay>>> = const { RefCell::new(None) };
}

pub(super) fn requested() -> bool {
    REQUEST.with_borrow(Option::is_some)
}

struct Reset;
impl Drop for Reset {
    fn drop(&mut self) {
        REQUEST.take();
    }
}

/// Retranslate just this mesh, with matching inputs. Never place these
/// two shader programs in the original single-stage translation cache.
pub fn mesh_replay(source: &[u8], original: &HostShader) -> Option<MeshReplay> {
    if original.stage != HwStage::Ms
        || original.root_uavs.contains(&MESH_REPLAY_SLOT)
        || original.root_srvs.contains(&MESH_REPLAY_SLOT)
        || requested()
    {
        return None;
    }
    REQUEST.set(Some(None));
    let _reset = Reset;
    let mut built = super::translate(source).ok()?;
    let mut pair = REQUEST.take()??;
    if !built.root_uavs.contains(&MESH_REPLAY_SLOT) {
        return None;
    }
    pair.reads_base = built.root_srvs.contains(&MESH_REPLAY_SLOT);
    built.root_uavs.retain(|&slot| slot != MESH_REPLAY_SLOT);
    built.root_srvs.retain(|&slot| slot != MESH_REPLAY_SLOT);
    pair.compute = std::mem::replace(&mut built.dxil, original.dxil.clone());
    (&built == original).then_some(pair)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Layout {
    primitive_size: u32,
    vertex_offset: u32,
    vertex_size: u32,
    vertices: u32,
    triangles: u32,
    group_bytes: u32,
}

impl Layout {
    fn new(s: &Shader) -> Option<Self> {
        let mesh = s.mesh?;
        let [threads, 1, 1] = s.threads? else {
            return None;
        };
        if !(1..=128).contains(&threads)
            || !(1..=256).contains(&mesh.max_primitives)
            || !(1..=256).contains(&mesh.max_vertices)
            || mesh.topology != 2
            || !s.inputs.is_empty()
            || s.ordered_views
        {
            return None;
        }
        let mut rows = [0u8; 32];
        let mut positions = 0;
        for e in s.outputs.iter().chain(&s.prims) {
            if !(1..=4).contains(&e.cols)
                || e.col > 4 - e.cols
                || !matches!(e.comp, 4 | 5 | 9)
                || !matches!(e.kind, 0 | 3 | 6 | 7)
            {
                return None;
            }
            let used = rows.get_mut(e.row? as usize)?;
            let mask = ((1 << e.cols) - 1) << e.col;
            if *used & mask != 0 {
                return None;
            }
            *used |= mask;
            if e.kind == 3 {
                if e.cols != 4 || e.comp != 9 {
                    return None;
                }
                positions += 1;
            }
        }
        if positions != 1 || s.prims.iter().any(|e| e.kind != 0 || e.interp != 1) {
            return None;
        }
        // A primitive starts with three packed 8-bit indices. Keep room
        // for the original prologue's culls and one slot per thread,
        // even if only a subset of the lanes can export a triangle.
        let primitive_size = 4 + bytes(&s.prims);
        let vertex_offset = primitive_size * mesh.max_primitives.max(threads);
        let vertex_size = bytes(&s.outputs);
        let vertices = threads.min(mesh.max_vertices);
        let triangles = threads.min(mesh.max_primitives);
        let group_bytes = (vertex_offset + vertex_size * vertices).next_multiple_of(16);
        Some(Self {
            primitive_size,
            vertex_offset,
            vertex_size,
            vertices,
            triangles,
            group_bytes,
        })
    }
}

fn bytes(elements: &[SigElement]) -> u32 {
    elements.iter().map(|e| u32::from(e.cols) * 4).sum()
}

fn address(s: &mut Shader, b: usize, base: V, index: V, stride: u32, offset: u32) -> V {
    let step = s.m.i32(stride);
    let relative = s.m.bin(b, Bin::Mul, index, step);
    let element = s.m.bin(b, Bin::Add, base, relative);
    if offset == 0 {
        return element;
    }
    let extra = s.m.i32(offset);
    s.m.bin(b, Bin::Add, element, extra)
}

fn read(s: &mut Shader, b: usize, buffer: V, offset: V) -> V {
    let i32t = s.t.i32;
    let ret = s.m.named_struct("dx.types.ResRet.i32", vec![i32t; 5]);
    let undef = s.m.undef(i32t);
    let one = s.m.i8(1);
    let align = s.m.i32(4);
    let data = s.op(
        b,
        "rawBufferLoad.i32",
        Attr::ReadOnly,
        ret,
        139,
        &[buffer, offset, undef, one, align],
    );
    s.m.extract(b, data, 0)
}

/// A large dispatch can be split into chunks. Guest group IDs still
/// address the original group. Scratch addresses stay local to the chunk.
pub(super) fn absolute_group(s: &mut Shader, local: V) -> V {
    let b = s.entry;
    let handle = s.root_srv_handle(MESH_REPLAY_SLOT);
    let zero = s.m.i32(0);
    let base = read(s, b, handle, zero);
    s.m.bin(b, Bin::Add, local, base)
}

#[derive(Clone, Copy)]
pub(super) struct Writer {
    layout: Layout,
    buffer: V,
    start: V,
    invalid: bool,
}

impl Writer {
    pub(super) fn begin(s: &mut Shader) -> Option<Self> {
        let layout = Layout::new(s)?;
        let b = s.entry;
        let buffer = s.root_uav_handle(MESH_REPLAY_SLOT);
        let zero = s.m.i32(0);
        let id = s.op(b, "groupId.i32", Attr::ReadNone, s.t.i32, 94, &[zero]);
        let step = s.m.i32(layout.group_bytes);
        let start = s.m.bin(b, Bin::Mul, id, step);
        Some(Self {
            layout,
            buffer,
            start,
            invalid: false,
        })
    }

    pub(super) fn write(self, s: &mut Shader, b: usize, op: u32, args: &[V]) -> V {
        if let Some(result) = self.export(s, b, op, args) {
            return result;
        }
        // The intercepted instructions have no result. Refuse the whole
        // alternative at finish, before any of its bytes reach a driver.
        s.replay = Some(Self {
            invalid: true,
            ..self
        });
        s.m.i32(0)
    }

    fn export(self, s: &mut Shader, b: usize, op: u32, args: &[V]) -> Option<V> {
        let layout = self.layout;
        let (at, value) = match (op, args) {
            (168, [_, _]) => {
                // Initialize one triangle per lane to zero area. An exact
                // count smaller than last time must never replay old data.
                let lane = s.op(
                    b,
                    "flattenedThreadIdInGroup.i32",
                    Attr::ReadNone,
                    s.t.i32,
                    96,
                    &[],
                );
                let at = address(s, b, self.start, lane, layout.primitive_size, 0);
                (at, s.m.i32(0))
            }
            (169, &[triangle, x, y, z]) => {
                let at = address(s, b, self.start, triangle, layout.primitive_size, 0);
                // emit_indices already culls corners outside the declared
                // vertex range. Each surviving index is at most 127.
                let lo = s.m.i32(8);
                let hi = s.m.i32(16);
                let y = s.m.bin(b, Bin::Shl, y, lo);
                let z = s.m.bin(b, Bin::Shl, z, hi);
                let xy = s.m.bin(b, Bin::Or, x, y);
                (at, s.m.bin(b, Bin::Or, xy, z))
            }
            (171 | 172, &[id, row, col, value, lane]) => {
                if s.m.int_value(row) != Some(0) {
                    return None;
                }
                let id = usize::try_from(s.m.int_value(id)?).ok()?;
                let col = u32::try_from(s.m.int_value(col)?).ok()?;
                let (signature, stride, base) = if op == 171 {
                    (&s.outputs, layout.vertex_size, layout.vertex_offset)
                } else {
                    (&s.prims, layout.primitive_size, 4)
                };
                if col >= u32::from(signature.get(id)?.cols) {
                    return None;
                }
                let offset = base + bytes(&signature[..id]) + col * 4;
                let at = address(s, b, self.start, lane, stride, offset);
                let value = match s.m.type_of(value) {
                    t if t == s.t.i32 => value,
                    t if t == s.t.f32 => s.m.cast(b, Cast::Bitcast, value, s.t.i32),
                    _ => return None,
                };
                (at, value)
            }
            _ => return None,
        };
        let undef = s.m.undef(s.t.i32);
        let one = s.m.i8(1);
        let align = s.m.i32(4);
        Some(s.op(
            b,
            "rawBufferStore.i32",
            Attr::NoUnwind,
            s.t.void,
            140,
            &[
                self.buffer,
                at,
                undef,
                value,
                undef,
                undef,
                undef,
                one,
                align,
            ],
        ))
    }

    pub(super) fn finish(self, s: &mut Shader) -> Option<()> {
        if self.invalid || !s.inputs.is_empty() {
            return None;
        }
        let vs = vertex::program(self.layout, &s.outputs, &s.prims)?;
        s.mesh = None;
        s.outputs.clear();
        s.prims.clear();
        REQUEST.set(Some(Some(MeshReplay {
            group_bytes: self.layout.group_bytes,
            corners: self.layout.triangles * 3,
            reads_base: false,
            compute: Vec::new(),
            vertex: vs,
        })));
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emit::{mesh_probe_source, translate, validator::Validator};

    fn stage() -> Shader {
        let mut s = Shader::new(false);
        s.mesh = Some(super::super::shader::Mesh {
            max_vertices: 256,
            max_primitives: 192,
            topology: 2,
        });
        s.threads = Some([64, 1, 1]);
        let position = SigElement {
            name: "SV_Position".into(),
            index: 0,
            kind: 3,
            comp: 9,
            interp: 4,
            row: Some(0),
            col: 0,
            cols: 4,
            usage: 15,
            half: false,
        };
        s.prims.push(SigElement {
            name: "COLOR".into(),
            kind: 0,
            comp: 5,
            interp: 1,
            row: Some(1),
            cols: 2,
            usage: 3,
            ..position.clone()
        });
        s.outputs.push(position);
        s
    }

    #[test]
    fn scratch_keeps_the_prologue_culls_past_the_lanes_away_from_vertex_data() {
        let mut s = stage();
        let l = Layout::new(&s).unwrap();
        assert_eq!((l.vertices, l.triangles), (64, 64));
        assert_eq!(l.primitive_size, 12);
        assert_eq!(l.vertex_offset, 12 * 192);
        assert_eq!(l.group_bytes, l.vertex_offset + 16 * 64);
        let mut vs = vertex::program(l, &s.outputs, &s.prims).unwrap();
        if let Ok(mut v) = Validator::load(Validator::default_path().as_deref()) {
            v.validate(&mut vs).unwrap();
        }
        s.mesh.as_mut().unwrap().max_primitives = 2;
        s.mesh.as_mut().unwrap().max_vertices = 3;
        let l = Layout::new(&s).unwrap();
        assert_eq!((l.vertices, l.triangles), (3, 2));
        assert_eq!(l.vertex_offset, 64 * 12);
        assert_eq!(l.group_bytes, l.vertex_offset + 16 * 3);
    }

    #[test]
    fn refuse_unrepresentable_semantics_and_invalid_counts() {
        for change in [
            |s: &mut Shader| s.prims[0].interp = 2,
            |s: &mut Shader| s.prims[0].row = Some(0),
            |s: &mut Shader| s.prims[0].row = Some(32),
            |s: &mut Shader| s.prims[0].col = 3,
            |s: &mut Shader| s.outputs.clear(),
            |s: &mut Shader| s.outputs[0].kind = 1,
            |s: &mut Shader| s.threads = Some([1, 2, 1]),
            |s: &mut Shader| s.threads = Some([129, 1, 1]),
            |s: &mut Shader| s.mesh.as_mut().unwrap().max_vertices = 0,
            |s: &mut Shader| s.mesh.as_mut().unwrap().max_primitives = 257,
            |s: &mut Shader| s.mesh.as_mut().unwrap().topology = 1,
            |s: &mut Shader| s.ordered_views = true,
        ] {
            let mut s = stage();
            change(&mut s);
            assert!(Layout::new(&s).is_none());
        }
    }

    #[test]
    fn group_input_uses_a_private_chunk_base() {
        let source = super::super::mesh_batch_source();
        let original = translate(&source).unwrap();
        let mut pair = mesh_replay(&source, &original).unwrap();
        assert!(pair.reads_base);
        assert!(original.root_srvs.is_empty());
        assert!(original.user_data.is_empty());
        if let Ok(mut v) = Validator::load(Validator::default_path().as_deref()) {
            v.validate(&mut pair.compute).unwrap();
            v.validate(&mut pair.vertex).unwrap();
        }
    }

    #[test]
    fn compute_and_vertex_keep_the_original_mesh_bindings() {
        assert!(!super::super::sites::is_rtas_slot(MESH_REPLAY_SLOT));
        let source = mesh_probe_source();
        let original = translate(&source).unwrap();
        let mut replay = mesh_replay(&source, &original).unwrap();
        assert!(!requested());
        assert_eq!(translate(&source).unwrap(), original);
        assert_eq!(replay.corners, 3);
        assert_eq!(replay.group_bytes, 128 * (64 * 4 + 4));
        assert!(!replay.reads_base);
        let mut validator = Validator::load(Validator::default_path().as_deref()).ok();
        for (stage, program) in [(5, &mut replay.compute), (1, &mut replay.vertex)] {
            let c = crate::Container::parse(program).unwrap();
            let data = c.part(crate::FourCC::DXIL).unwrap().data;
            assert_eq!(crate::dxbc::u32_at(data, 0).unwrap() >> 16, stage);
            if let Some(v) = &mut validator {
                v.validate(program).unwrap();
            }
        }
        let mut incompatible = original.clone();
        incompatible.root_uavs.push(MESH_REPLAY_SLOT);
        assert!(mesh_replay(&source, &incompatible).is_none());
        incompatible.root_uavs.clear();
        incompatible.root_srvs.push(0);
        assert!(mesh_replay(&source, &incompatible).is_none());
        assert!(mesh_replay(&[], &original).is_none());
        assert!(!requested());
    }
}
