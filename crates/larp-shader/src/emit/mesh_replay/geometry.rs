//! Supply per-corner pixel data for triangles from a vertex shader. A
//! geometry invocation sees all three vertices in primitive order, even
//! with index reuse, a nonzero base vertex or an indirect draw. Keep the
//! vertex shader, index buffer, draw arguments and root bindings intact.
use super::{
    weights::{Extra, Source},
    *,
};
use crate::{
    dxbc::{Container, FourCC},
    emit::{mesh_link, shader::Geometry},
};

/// Only the new GS and PS belong to this pair. The VS is unchanged.
pub fn triangle_weights(
    vs: &[u8],
    pixel_source: &[u8],
    pixel: &HostShader,
    quad: bool,
) -> Option<(Vec<u8>, Vec<u8>)> {
    weights::with_pixel(vs, pixel_source, pixel, quad, |ps| {
        let vs = Container::parse(vs).ok()?;
        let ps = Container::parse(ps).ok()?;
        let token = crate::dxbc::u32_at(vs.part(FourCC::DXIL)?.data, 0).ok()?;
        if token >> 16 != 1 || vs.part(FourCC::PSG1).is_some() {
            return None;
        }
        let inputs = vertex_outputs(vs.part(FourCC::OSG1)?.data)?;
        let wanted = mesh_link::elements(ps.part(FourCC::ISG1)?.data)?;
        build(inputs, &wanted, weights::outputs()?)
    })
}

/// Restore the writer mask. The common parser clears this for translation.
/// Reject holes that an attributeAtVertex read would otherwise see as zero.
fn vertex_outputs(part: &[u8]) -> Option<Vec<SigElement>> {
    let mut elements = mesh_link::elements(part)?;
    let mut rows = [0u8; 32];
    for (e, record) in elements.iter_mut().zip(part[8..].chunks_exact(32)) {
        let occupied = rows.get_mut(e.row? as usize)?;
        let mask = record[24];
        if *occupied & mask != 0 || e.half || e.col + e.cols > 4 {
            return None;
        }
        *occupied |= mask;
        e.usage = (mask & !record[25]) >> e.col;
        // Use the vertex output interpolation modes used by rect_list_gs.
        e.interp = match (e.kind, e.comp) {
            (3, 9) if e.col == 0 && e.cols == 4 && e.usage == 15 => 4,
            (0 | 6 | 7, 9) => 2,
            (0, 4 | 5) => 1,
            _ => return None,
        };
    }
    Some(elements)
}

fn attribute(inputs: &[SigElement], request: &SigElement, usage: u8) -> Option<usize> {
    let mut found = None;
    for (id, e) in inputs.iter().enumerate() {
        if e.index == request.index && e.name.eq_ignore_ascii_case(&request.name) {
            if found.is_some() || !vertex::compatible(e, request, usage) {
                return None;
            }
            found = Some(id);
        }
    }
    found
}

fn load(s: &mut Shader, id: usize, col: u8, vertex: u8) -> V {
    let (name, ty) = match s.inputs[id].comp {
        9 => ("loadInput.f32", s.t.f32),
        _ => ("loadInput.i32", s.t.i32),
    };
    let args = [
        s.m.i32(id as u32),
        s.m.i32(0),
        s.m.i8(col),
        s.m.i32(vertex.into()),
    ];
    s.op(s.entry, name, Attr::ReadNone, ty, 4, &args)
}

fn store(s: &mut Shader, id: usize, col: u8, value: V) {
    let name = if s.outputs[id].comp == 9 {
        "storeOutput.f32"
    } else {
        "storeOutput.i32"
    };
    let args = [s.m.i32(id as u32), s.m.i32(0), s.m.i8(col), value];
    s.op(s.entry, name, Attr::NoUnwind, s.t.void, 5, &args);
}

fn build(inputs: Vec<SigElement>, wanted: &[SigElement], extra: Vec<Extra>) -> Option<Vec<u8>> {
    let mut positions = inputs.iter().enumerate().filter(|(_, e)| e.kind == 3);
    let position = positions.next()?.0;
    if positions.next().is_some() || extra.is_empty() {
        return None;
    }
    let mut s = Shader::new(false);
    s.geometry = Some(Geometry { max_vertices: 3 });
    s.outputs = inputs.clone();
    s.inputs = inputs;
    let b = s.entry;
    // A GS takes over the rasterizer's duty to supply SV_PrimitiveID.
    // Do not silently emit zero or overlap another output.
    let mut primitive = None;
    for id in wanted.iter().filter(|e| e.kind == 10) {
        let row = id.row?;
        if primitive.is_some()
            || row >= 32
            || id.comp != 5
            || id.half
            || id.cols != 1
            || s.outputs.iter().any(|o| o.row == Some(row))
        {
            return None;
        }
        let number = s.op(b, "primitiveID.i32", Attr::ReadNone, s.t.i32, 108, &[]);
        primitive = Some((s.outputs.len(), number));
        s.outputs.push(SigElement {
            interp: 1,
            usage: 1,
            ..id.clone()
        });
    }
    let start = s.outputs.len();
    let mut sources = Vec::new();
    for Extra { mut target, source } in extra {
        let row = target.row?;
        if row >= 32 || s.outputs.iter().any(|o| o.row == Some(row)) {
            return None;
        }
        let value = match source {
            Source::Basis { screen } => {
                target.usage = 7;
                Value::Basis { screen }
            }
            Source::Corner { input, corner } => {
                let id = attribute(&s.inputs, &input, target.usage)?;
                Value::Corner { id, corner }
            }
        };
        s.outputs.push(target);
        sources.push(value);
    }

    // At most 32 four-component outputs x 3 vertices, within the GS
    // limits of 128 components per vertex and 1024 per invocation.
    let stream = s.m.i8(0);
    for vertex in 0..3 {
        for id in 0..s.inputs.len() {
            for col in 0..s.inputs[id].cols {
                if s.inputs[id].usage & (1 << col) != 0 {
                    let value = load(&mut s, id, col, vertex);
                    store(&mut s, id, col, value);
                }
            }
        }
        if let Some((id, number)) = primitive {
            store(&mut s, id, 0, number);
        }
        for (index, &source) in sources.iter().enumerate() {
            let output = start + index;
            for col in 0..s.outputs[output].cols {
                if s.outputs[output].usage & (1 << col) == 0 {
                    continue;
                }
                let value = match source {
                    Value::Basis { .. } if vertex != col => s.m.f32(0),
                    Value::Basis { screen: true } => load(&mut s, position, 3, vertex),
                    Value::Basis { screen: false } => s.m.f32(1.0f32.to_bits()),
                    Value::Corner { id, corner } => {
                        let v = load(&mut s, id, col, corner);
                        if s.inputs[id].comp == 9 {
                            s.m.cast(b, Cast::Bitcast, v, s.t.i32)
                        } else {
                            v
                        }
                    }
                };
                store(&mut s, output, col, value);
            }
        }
        s.op(b, "emitStream", Attr::NoUnwind, s.t.void, 97, &[stream]);
    }
    s.op(b, "cutStream", Attr::NoUnwind, s.t.void, 98, &[stream]);
    s.m.terminate(b, Term::Ret);
    Some(s.finish())
}

#[derive(Clone, Copy)]
enum Value {
    Basis { screen: bool },
    Corner { id: usize, corner: u8 },
}

/// A rectangle made of two indexed triangles with varying W. Vertices
/// 1 and 2 are reused in the second primitive. No vertex buffer needed.
pub fn triangle_weights_vertex() -> Vec<u8> {
    let mut s = Shader::new(false);
    let b = s.entry;
    let id = vertex::system_id(&mut s, 1, "SV_VertexID");
    let zero = s.m.i32(0);
    let one = s.m.i32(1);
    let first = s.m.cmp(b, pred::EQ, id, zero);
    let second = s.m.cmp(b, pred::EQ, id, one);
    let two = s.m.i32(2);
    let third = s.m.cmp(b, pred::EQ, id, two);
    let mut position = mesh_link::fixture::output(0, 4);
    position.name = "SV_Position".into();
    position.row = Some(0);
    position.kind = 3;
    position.interp = 4;
    s.outputs.push(position);
    s.outputs.push(mesh_link::fixture::output(0, 1));
    for (output, col, values) in [
        (0, 0, [-1.0f32, 2.0, -3.0, 4.0]),
        (0, 1, [-1.0, -2.0, 3.0, 4.0]),
        (0, 2, [0.0; 4]),
        (0, 3, [1.0, 2.0, 3.0, 4.0]),
        (1, 0, [0.25, 0.5, 0.75, 1.0]),
    ] {
        let [a, c, d, e] = values.map(|v| s.m.f32(v.to_bits()));
        let end = s.m.select(b, third, d, e);
        let later = s.m.select(b, second, c, end);
        let v = s.m.select(b, first, a, later);
        store(&mut s, output, col, v);
    }
    s.m.terminate(b, Term::Ret);
    s.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emit::{mesh_weights_pixel, translate, translate_quad_masked, validator::Validator};

    #[test]
    fn triangle_pair_links_all_modes_with_and_without_explicit_corners() {
        let mut vs = triangle_weights_vertex();
        let mut validator = Validator::load(Validator::default_path().as_deref()).ok();
        if let Some(v) = &mut validator {
            v.validate(&mut vs).unwrap();
        }
        let mut programs = vec![mesh_weights_pixel()];
        for mode in [0, 1, 2, 4, 5, 6] {
            for attribute in [false, true] {
                programs.push(mesh_link::fixture::weights_pixel(mode, attribute));
            }
        }
        for ps in &programs {
            for masked in [false, true] {
                let original = if masked {
                    translate_quad_masked(ps).unwrap()
                } else {
                    translate(ps).unwrap()
                };
                let (mut gs, mut pixel) = triangle_weights(&vs, ps, &original, masked).unwrap();
                if let Some(v) = &mut validator {
                    v.validate(&mut gs).unwrap();
                    v.validate(&mut pixel).unwrap();
                }
                let geometry = Container::parse(&gs).unwrap();
                let fragment = Container::parse(&pixel).unwrap();
                let outputs =
                    mesh_link::elements(geometry.part(FourCC::OSG1).unwrap().data).unwrap();
                let inputs =
                    mesh_link::elements(fragment.part(FourCC::ISG1).unwrap().data).unwrap();
                assert_eq!(fragment.part(FourCC::SFI0).unwrap().data[2] & 2, 0);
                for el in inputs.iter().filter(|e| e.kind == 0) {
                    assert!(outputs.iter().any(|o| o.name == el.name
                        && o.index == el.index
                        && (o.row, o.col, o.cols, o.comp) == (el.row, el.col, el.cols, el.comp)));
                }
            }
        }
    }

    #[test]
    fn explicit_primitive_numbers_get_a_free_flat_register_or_the_draw_is_refused() {
        let vs = triangle_weights_vertex();
        let c = Container::parse(&vs).unwrap();
        let outputs = vertex_outputs(c.part(FourCC::OSG1).unwrap().data).unwrap();
        let mut primitive = SigElement {
            kind: 10,
            comp: 5,
            interp: 1,
            name: "SV_PrimitiveID".into(),
            row: Some(2),
            ..mesh_link::fixture::output(0, 1)
        };
        let mut target = mesh_link::fixture::output(0, 3);
        target.row = Some(3);
        target.name = "CAUSEWAY_TRIANGLE".into();
        let extra = vec![Extra {
            target,
            source: Source::Basis { screen: false },
        }];
        let mut program = build(outputs.clone(), &[primitive.clone()], extra.clone()).unwrap();
        if let Ok(mut v) = Validator::load(Validator::default_path().as_deref()) {
            v.validate(&mut program).unwrap();
        }
        let gs = Container::parse(&program).unwrap();
        let sig = mesh_link::elements(gs.part(FourCC::OSG1).unwrap().data).unwrap();
        assert!(sig.iter().any(|el| el.kind == 10 && el.row == Some(2)));
        for row in [None, Some(0), Some(1), Some(3), Some(32)] {
            primitive.row = row;
            assert!(build(outputs.clone(), &[primitive.clone()], extra.clone()).is_none());
        }
    }

    #[test]
    fn geometry_rejects_another_stage_missing_w_or_a_missing_attribute_lane() {
        let vs = triangle_weights_vertex();
        let ps = mesh_weights_pixel();
        let original = translate(&ps).unwrap();
        let c = Container::parse(&vs).unwrap();
        let mut table = c.part(FourCC::OSG1).unwrap().data.to_vec();
        let mut outputs = vertex_outputs(&table).unwrap();
        let color = outputs[1].clone();
        assert_eq!(attribute(&outputs, &color, 1), Some(1));
        outputs.push(color.clone());
        assert!(attribute(&outputs, &color, 1).is_none());
        table[8 + 32 + 25] |= 1;
        let outputs = vertex_outputs(&table).unwrap();
        assert!(attribute(&outputs, &color, 1).is_none());
        table[8 + 25] |= 8;
        assert!(vertex_outputs(&table).is_none());
        assert!(triangle_weights(&original.dxil, &ps, &original, false).is_none());
        assert!(triangle_weights(&vs[..7], &ps, &original, false).is_none());
        assert!(triangle_weights(&vs, &ps, &original, true).is_none());
        assert!(triangle_weights(&vs, &ps, &original, false).is_some());
    }
}
