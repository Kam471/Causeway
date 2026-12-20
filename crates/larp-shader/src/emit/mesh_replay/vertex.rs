//! Expand a group record into a triangle list without a fixed vertex
//! layout. One instance per group keeps indices local to that group.
//! Constant primitive attributes are copied to all three corners.
use super::*;

pub(super) fn system_id(s: &mut Shader, kind: u8, name: &str) -> V {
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

    let mut clip_w = None;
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
                if el.kind == 3 && col == 3 {
                    clip_w = Some(value);
                }
                let col = s.m.i8(col);
                s.op(b, op, Attr::NoUnwind, s.t.void, 5, &[id, zero, col, value]);
            }
        }
    }
    for extra in weights::outputs()? {
        let id = s.m.i32(s.outputs.len() as u32);
        let mut target = extra.target;
        let screen = matches!(extra.source, weights::Source::Basis { screen: true });
        let source = match extra.source {
            weights::Source::Basis { .. } => {
                // Fill the entire basis for the rasterizer, including any
                // component the fragment shader never reads.
                target.usage = 7;
                None
            }
            weights::Source::Corner { input, corner } => {
                // Each of the three expanded corners reads the same named
                // source vertex. Clipping cannot change a constant value.
                let (primitive, offset) = locate(&input, target.usage, vertices, prims)?;
                let origin = if primitive {
                    prim
                } else {
                    let shift = s.m.i32(u32::from(corner) * 8);
                    let shifted = s.m.bin(b, Bin::LShr, packed, shift);
                    let raw = s.m.bin(b, Bin::And, shifted, byte);
                    let ok = s.m.cmp(b, pred::IULT, raw, limit);
                    let index = s.m.select(b, ok, raw, zero);
                    address(
                        &mut s,
                        b,
                        start,
                        index,
                        layout.vertex_size,
                        layout.vertex_offset,
                    )
                };
                Some((origin, offset))
            }
        };
        for channel in 0..target.cols {
            if target.usage & (1 << channel) == 0 {
                continue;
            }
            let (op, value) = if let Some((base, offset)) = source {
                let bytes = s.m.i32(offset + u32::from(channel) * 4);
                let at = s.m.bin(b, Bin::Add, base, bytes);
                ("storeOutput.i32", read(&mut s, b, buffer, at))
            } else {
                let index = s.m.i32(u32::from(channel));
                let selected = s.m.cmp(b, pred::EQ, corner, index);
                let one = if screen {
                    clip_w?
                } else {
                    s.m.f32(1.0f32.to_bits())
                };
                let none = s.m.f32(0);
                ("storeOutput.f32", s.m.select(b, selected, one, none))
            };
            let col = s.m.i8(channel);
            s.op(b, op, Attr::NoUnwind, s.t.void, 5, &[id, zero, col, value]);
        }
        s.outputs.push(target);
    }
    s.m.terminate(b, Term::Ret);
    Some(s.finish())
}

pub(super) fn compatible(el: &SigElement, input: &SigElement, usage: u8) -> bool {
    el.kind == 0
        && !el.half
        && el.comp == input.comp
        && el.cols >= input.cols
        && el.col == input.col
        && el.usage & usage == usage
}

/// Match by semantic, as D3D12 does. A primitive record starts with its
/// packed corner indices. A vertex record starts with the first attribute.
fn locate(
    input: &SigElement,
    usage: u8,
    vertices: &[SigElement],
    prims: &[SigElement],
) -> Option<(bool, u32)> {
    let mut found = None;
    for (sig, primitive) in [(vertices, false), (prims, true)] {
        for (position, el) in sig.iter().enumerate() {
            if el.index != input.index || !el.name.eq_ignore_ascii_case(&input.name) {
                continue;
            }
            if found.is_some() || !compatible(el, input, usage) {
                return None;
            }
            found = Some((
                primitive,
                bytes(&sig[..position]) + u32::from(primitive) * 4,
            ));
        }
    }
    found
}

#[test]
fn weights_need_one_matching_producer_with_every_requested_component() {
    let input = SigElement {
        name: "Color".into(),
        index: 1,
        kind: 0,
        comp: 9,
        interp: 1,
        row: Some(0),
        col: 0,
        cols: 3,
        usage: 0,
        half: false,
    };
    let attr = SigElement {
        name: "COLOR".into(),
        usage: 5,
        ..input.clone()
    };
    let attrs = std::slice::from_ref(&attr);
    let previous = SigElement {
        index: 0,
        ..attr.clone()
    };
    assert_eq!(
        locate(&input, 5, &[previous, attr.clone()], &[]),
        Some((false, 12))
    );
    assert_eq!(locate(&input, 4, &[], attrs), Some((true, 4)));
    assert!(locate(&input, 2, attrs, &[]).is_none());
    assert!(locate(&input, 1, attrs, attrs).is_none());
    assert!(locate(&input, 1, &[], &[]).is_none());
    for unsupported in [
        SigElement {
            col: 1,
            ..attr.clone()
        },
        SigElement {
            comp: 5,
            ..attr.clone()
        },
        SigElement {
            half: true,
            ..attr.clone()
        },
        SigElement { cols: 2, ..attr },
    ] {
        assert!(locate(&input, 1, &[unsupported], &[]).is_none());
    }
}
