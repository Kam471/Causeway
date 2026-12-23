//! Paired compute shaders for the volume handoff diagnostic. Keep their
//! stores and reads separate so the host can vary the native submit calls.
use super::super::bitcode::{Attr, Bin, Term};
use super::super::shader::Shader;
use super::ray::{params, store};

/// One lane per texel. Constants are width, height, salt and reserved.
/// Texture3D<uint> views are in slots 0 (write) and 1 (read).
pub fn volume_program(write: bool) -> Vec<u8> {
    let mut s = Shader::new(false);
    s.threads = Some([4, 4, 4]);
    s.user_data = 4;
    let b = s.entry;
    let ([width, height, salt, _], x) = params(&mut s);
    let [y, z] = [1, 2].map(|axis| {
        let index = s.m.i32(axis);
        s.op(b, "threadId.i32", Attr::ReadNone, s.t.i32, 93, &[index])
    });
    let layer = s.m.bin(b, Bin::Mul, z, height);
    let row = s.m.bin(b, Bin::Add, layer, y);
    let start = s.m.bin(b, Bin::Mul, row, width);
    let index = s.m.bin(b, Bin::Add, start, x);
    let slot = s.m.i32(u32::from(!write));
    let kind = if write { 0x1004 } else { 4 };
    let texture = s.heap_handle(b, slot, false, false, (kind, 0x105));
    if write {
        let factor = s.m.i32(65537);
        let spread = s.m.bin(b, Bin::Mul, index, factor);
        let value = s.m.bin(b, Bin::Add, spread, salt);
        let mask = s.m.i8(15);
        s.op(
            b,
            "textureStore.i32",
            Attr::NoUnwind,
            s.t.void,
            67,
            &[texture, x, y, z, value, value, value, value, mask],
        );
    } else {
        let zero = s.m.i32(0);
        let ty = s.m.named_struct("dx.types.ResRet.i32", vec![s.t.i32; 5]);
        let value = s.op(
            b,
            "textureLoad.i32",
            Attr::ReadOnly,
            ty,
            66,
            &[texture, zero, x, y, z, zero, zero, zero],
        );
        let word = s.m.extract(b, value, 0);
        let size = s.m.i32(4);
        let at = s.m.bin(b, Bin::Mul, index, size);
        let output = s.root_uav_handle(0);
        store(&mut s, b, output, at, &[word]);
    }
    s.m.terminate(b, Term::Ret);
    s.finish()
}

#[test]
fn distinct_writer_and_reader_containers() {
    let pair = [true, false].map(volume_program);
    assert_ne!(pair[0], pair[1]);
    for program in pair {
        assert!(program.starts_with(b"DXBC"));
    }
}
