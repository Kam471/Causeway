//! All stages here are synthetic. Build a small GFX10 mesh in the same
//! container layout as the page-boundary compute fixture.
use super::*;
use super::fixture::{mesh_probe_source as mesh, output};
use crate::emit::{container, translate};
use crate::native::VsOutput;

fn put(dst: &mut [u8], at: usize, word: u32) {
    dst[at..at + 4].copy_from_slice(&word.to_le_bytes());
}

fn pixel(inputs: &[SigElement]) -> Vec<u8> {
    let mut psv = vec![0; 52];
    put(&mut psv, 0, 48);
    psv[4 + 28] = inputs.len() as u8;
    container::build(&[
        (b"PSV0", &psv),
        (b"ISG1", &container::signature(inputs, true)),
    ])
}

fn outputs(code: &[u8]) -> Vec<SigElement> {
    let c = Container::parse(code).unwrap();
    elements(c.part(FourCC::OSG1).unwrap().data).unwrap()
}

#[test]
fn link_keeps_system_values_and_inputs_by_semantic_without_renumbering() {
    let source = mesh();
    let original = translate(&source).unwrap();
    let before = outputs(&original.dxil);
    assert_eq!(before.len(), 19);
    assert_eq!(before.iter().map(|e| u32::from(e.cols)).sum::<u32>(), 64);
    let mut input = output(13, 4);
    input.name.make_ascii_lowercase();
    let pixel = pixel(&[input]);
    let linked = link_mesh(&source, &original, Some(&pixel)).unwrap();
    let depth = link_mesh(&source, &original, None).unwrap();
    let real_pixel = fixture::mesh_probe_pixel();
    assert_eq!(
        link_mesh(&source, &original, Some(&real_pixel)).unwrap(),
        linked
    );
    if let Ok(mut validator) = crate::emit::validator::Validator::load(
        crate::emit::validator::Validator::default_path().as_deref(),
    ) {
        for code in [&original.dxil, &linked, &depth, &real_pixel] {
            validator.validate(&mut code.clone()).expect("valid DXIL");
        }
    }
    for code in [&original.dxil, &linked, &depth, &real_pixel] {
        let c = Container::parse(code).unwrap();
        let table = c.part(FourCC::OSG1).unwrap().data;
        for i in 0..crate::dxbc::u32_at(table, 0).unwrap() as usize {
            // Component mask against the never-written mask. Every
            // retained channel still has a store.
            let at = 8 + i * 32 + 24;
            assert_eq!(table[at] & table[at + 1], 0);
        }
    }
    let after = outputs(&linked);
    assert_eq!(after, [before[0].clone(), before[14].clone()]);
    assert_eq!(outputs(&depth), [before[0].clone()]);
    assert_eq!(original, translate(&source).unwrap());
    assert_eq!(linked, link_mesh(&source, &original, Some(&pixel)).unwrap());
}

#[test]
fn refuse_unknown_consumers_and_changed_bindings() {
    let source = mesh();
    let mut original = translate(&source).unwrap();
    assert!(link_mesh(&source, &original, Some(&[])).is_none());
    assert!(link_mesh(&source, &original, Some(&original.dxil)).is_none());
    let all = outputs(&original.dxil);
    assert!(link_mesh(&source, &original, Some(&pixel(&all))).is_none());
    original.root_cbvs.push(1);
    assert!(link_mesh(&source, &original, None).is_none());
}

#[test]
fn never_remove_unnamed_or_packed_exports_or_primitive_semantics_seen_by_the_consumer() {
    let mut io = MeshIo {
        outputs: vec![VsOutput {
            usage: Usage::Generic,
            param: 0x80,
            row: 1,
            fp16: false,
            pack2: false,
        }],
        clip_cntl: 0,
        threads: 32,
        max_vertices: 32,
        max_primitives: 32,
        topology: 2,
        lds_bytes: 0,
    };
    let mut e = output(0, 4);
    assert!(required(&e, false, &io, &[]));
    assert!(!required(&e, true, &io, &[]));
    assert!(required(&e, true, &io, &[output(0, 1)]));
    io.outputs[0].pack2 = true;
    assert!(required(&e, true, &io, &[]));
    io.outputs[0].pack2 = false;
    e.half = true;
    assert!(required(&e, true, &io, &[]));
}

#[test]
fn reject_invalid_signature_tables() {
    let mut table = container::signature(&[output(1, 4)], true);
    for len in 0..table.len() {
        assert!(elements(&table[..len]).is_none());
    }
    table[8 + 24] = 5;
    assert!(elements(&table).is_none());
    put(&mut table, 0, u32::MAX);
    assert!(elements(&table).is_none());
}
