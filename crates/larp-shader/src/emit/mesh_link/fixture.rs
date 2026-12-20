//! Synthetic input shared by the mesh linking tests and guest-check.
//! Built using GFX10 fields and the native.rs container layout.
use crate::emit::{
    bitcode::{Attr, Term},
    container::{self, SigElement},
    shader::Shader,
};

pub(super) fn output(index: u32, cols: u8) -> SigElement {
    SigElement {
        name: "COLOR".to_owned(),
        index,
        row: Some(index + 1),
        kind: 0,
        cols,
        col: 0,
        comp: 9,
        interp: 2,
        half: false,
        usage: (1 << cols) - 1,
    }
}

fn put(dst: &mut [u8], at: usize, word: u32) {
    dst[at..at + 4].copy_from_slice(&word.to_le_bytes());
}

/// A synthetic GFX10 group with 128 lanes, 128 vertices and one
/// triangle. Only the first three positions are indexed. The outputs
/// total 32 KiB packed and an estimated 38 KiB behind D3DMetal.
/// Do not submit the unlinked version to the driver.
pub fn mesh_probe_source() -> Vec<u8> {
    mesh(false)
}

/// The green component is bit 1 of the absolute group number. With
/// three groups in batches of two, only the final group renders green.
pub fn mesh_batch_source() -> Vec<u8> {
    mesh(true)
}

fn mesh(group: bool) -> Vec<u8> {
    const RECORD: usize = 0x68;
    const STAGE: usize = RECORD + 0x54;
    const CODE: usize = STAGE + 0x450;
    let mut payload = vec![0; CODE];
    put(&mut payload, 0, 6);
    for slot in [8, 16, 24, 32, 40, 48, 96] {
        payload[slot..slot + 8].copy_from_slice(&0xDEAD_BEEF_DEAD_BEEFu64.to_le_bytes());
    }
    put(&mut payload, 0x48, RECORD as u32);
    put(&mut payload, RECORD, CODE as u32);
    put(&mut payload, RECORD + 0x14, 1 << 5); // wave32
    put(&mut payload, RECORD + 0x50, 8);
    put(&mut payload, STAGE + 0x448, 128 | (128 << 16));
    put(&mut payload, STAGE + 0x44c, 1 | (2 << 24)); // triangles
    let mut outputs = vec![SigElement {
        name: "SV_Position".to_owned(),
        row: Some(0),
        kind: 3,
        ..output(0, 4)
    }];
    // 64 components per vertex. Alternating one and four component
    // fields introduce extra alignment gaps on D3DMetal.
    let widths = [1, 4, 1, 4, 1, 4, 1, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4];
    put(&mut payload, STAGE + 0x188, widths.len() as u32);
    for (i, width) in widths.into_iter().enumerate() {
        let entry = STAGE + 0xc8 + 6 * i;
        payload[entry..entry + 3].copy_from_slice(&[6, i as u8 + 1, i as u8]);
        outputs.push(output(i as u32, width));
    }
    // Generate positions (-1,-1), (3,-1), (-1,3) from the two low
    // lane bits. VOP2 src0 is an inline constant and src1 a VGPR.
    let vop2 = |op: u32, dst: u32, constant: u32, reg: u32| {
        (op << 25) | (dst << 17) | (reg << 9) | constant
    };
    let mut code = vec![
        0xd765_0000,
        193 | (128 << 9),    // v_mbcnt_lo_u32_b32 v0, -1, 0
        vop2(27, 1, 129, 0), // v_and_b32 v1, 1, v0
        vop2(27, 2, 130, 0), // v_and_b32 v2, 2, v0
        0x7e02_0d01,
        0x7e04_0d02,        // v_cvt_f32_u32 v1/v2
        vop2(8, 1, 246, 1), // v_mul_f32 v1, 4.0, v1
        vop2(8, 2, 244, 2), // v_mul_f32 v2, 2.0, v2
        vop2(3, 1, 243, 1), // v_add_f32 v1, -1.0, v1
        vop2(3, 2, 243, 2), // v_add_f32 v2, -1.0, v2
        0x7e06_0280,
        0x7e08_02f2, // v3 = 0, v4 = 1.0
        0x7e0c_02ff,
        (1 << 10) | (2 << 20), // v6 = packed indices 0, 1, 2
        0xf800_0141,
        6, // exp prim v6
        0xf800_08cf,
        0x0403_0201, // exp pos0 v1, v2, v3, v4
    ];
    if group {
        code.extend([
            0x7e00_0505,         // v_readfirstlane_b32 s0, v5
            0x7e0e_0200,         // v_mov_b32 v7, s0
            vop2(22, 7, 136, 7), // v_lshrrev_b32 v7, 8, v7 (128 * group)
            vop2(27, 7, 129, 7), // v_and_b32 v7, 1, v7
            0x7e0e_0d07,         // v_cvt_f32_u32 v7, v7
        ]);
    }
    for (i, width) in widths.into_iter().enumerate() {
        let exp = 0xf800_0000 | ((32 + i as u32) << 4) | ((1 << width) - 1);
        let color = match (i, group) {
            (13, true) => 0x0403_0703,
            (13, false) => 0x0403_0403,
            _ => 0x0403_0304,
        };
        code.extend([exp, color]); // COLOR13 green, other rows red
    }
    code.push(0xbf81_0000); // s_endpgm
    put(&mut payload, RECORD + 8, (code.len() * 4) as u32);
    payload.extend(code.into_iter().flat_map(u32::to_le_bytes));

    let mut fssm = b"FSSM".to_vec();
    fssm.extend(0x101u32.to_le_bytes());
    fssm.extend((payload.len() as u64).to_le_bytes());
    fssm.extend(payload);
    let mut compressed = vec![0; zlib_rs::compress_bound(fssm.len())];
    let (packed, status) = zlib_rs::compress_slice(&mut compressed, &fssm, Default::default());
    assert_eq!(status, zlib_rs::ReturnCode::Ok);
    let mut dxil = vec![0; 48];
    put(&mut dxil, 0, 0xd0066);
    dxil[8..12].copy_from_slice(b"DXIL");
    put(&mut dxil, 12, 0x106);
    dxil[24..28].copy_from_slice(b"XDAT");
    put(&mut dxil, 28, 1);
    put(&mut dxil, 32, 0x24);
    put(&mut dxil, 36, 0xd);
    put(&mut dxil, 40, 48);
    put(&mut dxil, 44, (24 + packed.len()) as u32);
    dxil.extend(b"XBCH");
    dxil.extend(3u32.to_le_bytes());
    dxil.extend((packed.len() as u64).to_le_bytes());
    dxil.extend((fssm.len() as u64).to_le_bytes());
    dxil.extend_from_slice(packed);
    let size = dxil.len().next_multiple_of(4);
    dxil.resize(size, 0);
    put(&mut dxil, 4, (size / 4) as u32);
    container::build(&[
        (b"DXIL", &dxil),
        (b"OSG1", &container::signature(&outputs, false)),
    ])
}

/// Return the interpolated COLOR13. A link to the wrong output
/// produces red or a missing channel instead of solid green.
pub fn mesh_probe_pixel() -> Vec<u8> {
    let mut ps = Shader::new(true);
    ps.inputs = vec![
        SigElement {
            name: "SV_Position".into(),
            kind: 3,
            row: Some(0),
            usage: 0,
            interp: 4,
            ..output(0, 4)
        },
        output(13, 4),
    ];
    ps.outputs = vec![SigElement {
        name: "SV_Target".into(),
        kind: 16,
        row: Some(0),
        interp: 0,
        ..output(0, 4)
    }];
    for channel in 0..4 {
        let load = [
            ps.m.i32(1),
            ps.m.i32(0),
            ps.m.i8(channel),
            ps.m.undef(ps.t.i32),
        ];
        let value = ps.op(
            ps.entry,
            "loadInput.f32",
            Attr::ReadNone,
            ps.t.f32,
            4,
            &load,
        );
        let store = [ps.m.i32(0), ps.m.i32(0), ps.m.i8(channel), value];
        ps.op(
            ps.entry,
            "storeOutput.f32",
            Attr::NoUnwind,
            ps.t.void,
            5,
            &store,
        );
    }
    ps.m.terminate(ps.entry, Term::Ret);
    ps.finish()
}
