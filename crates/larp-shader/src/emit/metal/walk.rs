//! Synthetic dispatch of the actual node tests used to lower both widths
//! of image_bvh_intersect_ray. No shader or descriptor from a title.
use super::{Bin, Lower, NodeAt, Ray, Term};
use crate::emit::lower::Parts;
use crate::emit::metal::ray::{compute, load, offset, params, store};
use crate::native::{ComputeIo, HwStage, NativeProgram, StageIo};
use crate::{ShaderError, io, ir, resource, structure};

/// Each of the 64 lanes consumes a 256-byte record with a ray, a triangle
/// node and a box node. Write the four sorted children, the four children
/// in storage order and the four intersection results to the UAV.
pub fn software_ray_program() -> Result<Vec<u8>, ShaderError> {
    // Lower needs live analysis tables even for a stand-alone operation.
    // Use an empty compute program with only s_endpgm as its context.
    let native = NativeProgram {
        stage: HwStage::Cs,
        wave64: false,
        vgprs: 16,
        layout: Vec::new(),
        used: Vec::new(),
        io: StageIo::Cs(ComputeIo {
            rsrc2: 0,
            threads: [64, 1, 1],
        }),
        code: 0xbf81_0000u32.to_le_bytes().to_vec(),
    };
    let p = ir::build(&native.code, native.wave64, native.vgprs)?;
    let st = structure::structure(&p)?;
    let res = resource::track(&p, &native.layout, native.stage, Some(&st))?;
    let io = io::raise(&p, &native)?;
    let parts = Parts {
        native: &native,
        p: &p,
        st: &st,
        io: &io,
        res: &res,
        inputs: Vec::new(),
        outputs: Vec::new(),
        prims: Vec::new(),
        mesh_stride: 0,
    };
    let bad = Default::default();
    let empty = Default::default();
    let mut l = Lower::new(&parts, &bad, &empty, &empty, &empty);
    l.s = compute();
    let s = &mut l.s;
    let b = s.entry;
    let src = s.root_srv_handle(0);
    let dst = s.root_uav_handle(0);
    let ([step, tri, boxes, out], id) = params(s);
    let base = s.m.bin(b, Bin::Mul, id, step);
    let tri = s.m.bin(b, Bin::Add, base, tri);
    let boxes = s.m.bin(b, Bin::Add, base, boxes);
    let at = s.m.bin(b, Bin::Mul, id, out);
    let at1 = offset(s, b, at, 16);
    let at2 = offset(s, b, at, 32);
    let mut data = vec![];
    for off in [0, 16, 32] {
        let addr = offset(s, b, base, off);
        data.extend(load::<4>(s, b, src, addr));
    }
    let [leaf_kind, box_kind] = [data[0], data[1]];
    l.cur = b;
    let mut floats = data[2..].iter().map(|&x| l.as_float(x));
    let mut read = || floats.next().unwrap();
    let ray = Ray {
        extent: read(),
        origin: [read(), read(), read()],
        direction: [read(), read(), read()],
        inverse: [read(), read(), read()],
    };
    let boxes = NodeAt::Buffer {
        handle: src,
        byte: boxes,
    };
    let sorted = l.bvh_boxes(boxes, box_kind, &ray, true);
    let unsorted = l.bvh_boxes(boxes, box_kind, &ray, false);
    let hit = l.bvh_triangle(
        NodeAt::Buffer {
            handle: src,
            byte: tri,
        },
        leaf_kind,
        &ray,
    );
    let b = l.cur;
    store(&mut l.s, b, dst, at, &sorted);
    store(&mut l.s, b, dst, at1, &unsorted);
    store(&mut l.s, b, dst, at2, &hit);
    l.s.m.terminate(b, Term::Ret);
    Ok(l.s.finish())
}

#[test]
fn software_probe_accepts_a_minimal_translation_context() {
    let bytes = software_ray_program().unwrap();
    assert!(bytes.starts_with(b"DXBC"));
}
