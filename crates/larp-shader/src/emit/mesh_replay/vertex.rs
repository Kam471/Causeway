//! Expand a group record into a triangle list without a fixed vertex
//! layout. One instance per group keeps indices local to that group.
//! Constant primitive attributes are copied to all three corners.
use super::*;

fn system_id(s: &mut Shader, kind: u8, name: &str) -> V {
    let id = s.inputs.len() as u32;
    s.inputs.push(SigElement {
        name: name.into(),
        index: 0,
        kind,
        comp: 5,
        interp: 0,
        row: Some(id),
        col: 0,
        cols: 1,
        usage: 1,
        half: false,
    });
    let args = [s.m.i32(id), s.m.i32(0), s.m.i8(0), s.m.undef(s.t.i32)];
    s.op(s.entry, "loadInput.i32", Attr::ReadNone, s.t.i32, 4, &args)
}

pub(super) fn program(
    layout: Layout,
    vertices: &[SigElement],
    prims: &[SigElement],
) -> Option<Vec<u8>> {
    let mut s = Shader::new(false);
    let b = s.entry;
    let buffer = s.root_srv_handle(MESH_REPLAY_SLOT);
    let id = system_id(&mut s, 1, "SV_VertexID");
    let instance = system_id(&mut s, 2, "SV_InstanceID");
    let stride = s.m.i32(layout.group_bytes);
    let start = s.m.bin(b, Bin::Mul, instance, stride);
    let three = s.m.i32(3);
    let triangle = s.m.bin(b, Bin::UDiv, id, three);
    let corner = s.m.bin(b, Bin::URem, id, three);
    let prim = address(&mut s, b, start, triangle, layout.primitive_size, 0);
    let packed = read(&mut s, b, buffer, prim);
    let eight = s.m.i32(8);
    let shift = s.m.bin(b, Bin::Mul, corner, eight);
    let shifted = s.m.bin(b, Bin::LShr, packed, shift);
    let byte = s.m.i32(255);
    let index = s.m.bin(b, Bin::And, shifted, byte);
    let zero = s.m.i32(0);
    let limit = s.m.i32(layout.vertices);
    let inside = s.m.cmp(b, pred::IULT, index, limit);
    let index = s.m.select(b, inside, index, zero);
    let at = address(
        &mut s,
        b,
        start,
        index,
        layout.vertex_size,
        layout.vertex_offset,
    );
    let culled = s.m.cmp(b, pred::EQ, packed, zero);

    for (signature, origin, mut offset) in [(vertices, at, 0), (prims, prim, 4)] {
        for el in signature {
            let id = s.m.i32(s.outputs.len() as u32);
            if el.kind == 3 && el.usage != 15 {
                return None;
            }
            s.outputs.push(el.clone());
            for col in 0..el.cols {
                let bytes = s.m.i32(offset);
                offset += 4;
                if el.usage & (1 << col) == 0 {
                    continue;
                }
                let address = s.m.bin(b, Bin::Add, origin, bytes);
                let mut bits = read(&mut s, b, buffer, address);
                if el.kind == 3 {
                    // An unused triangle may have no initialized vertices.
                    // Force the three clip-space positions to coincide.
                    let safe = s.m.i32(if col == 3 { 1.0f32.to_bits() } else { 0 });
                    bits = s.m.select(b, culled, safe, bits);
                }
                let (op, value) = if el.comp == 9 {
                    ("storeOutput.f32", s.m.cast(b, Cast::Bitcast, bits, s.t.f32))
                } else {
                    ("storeOutput.i32", bits)
                };
                let col = s.m.i8(col);
                s.op(b, op, Attr::NoUnwind, s.t.void, 5, &[id, zero, col, value]);
            }
        }
    }
    s.m.terminate(b, Term::Ret);
    Some(s.finish())
}
