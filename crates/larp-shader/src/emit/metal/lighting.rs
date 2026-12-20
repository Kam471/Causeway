//! Paired R32_UINT write and R9G9B9E5 load for the packed light check.
//! Each dispatch covers one mip exactly. Constants are width, view index,
//! first texel in the result, and reserved. Write and read views can be
//! of a single castable resource or of two textures joined by a copy.
use super::super::bitcode::{Attr, Bin, Cast, Term};
use super::super::shader::Shader;
use super::ray::{params, store};

pub fn lighting_program(write: bool) -> Vec<u8> {
    let mut s = Shader::new(false);
    s.threads = Some([8, 8, 1]);
    s.user_data = 4;
    let b = s.entry;
    let ([width, slot, first, _], x) = params(&mut s);
    let one = s.m.i32(1);
    let y = s.op(b, "threadId.i32", Attr::ReadNone, s.t.i32, 93, &[one]);
    let row = s.m.bin(b, Bin::Mul, y, width);
    let local = s.m.bin(b, Bin::Add, row, x);
    let index = s.m.bin(b, Bin::Add, first, local);
    let u = s.m.undef(s.t.i32);
    if write {
        let image = s.heap_handle(b, slot, false, false, (0x1002, 0x105));
        // Walk all exponent ranges and avoid repeating the input per mip.
        let factor = s.m.i32(2_654_435_761);
        let word = s.m.bin(b, Bin::Mul, index, factor);
        let mask = s.m.i8(15);
        s.op(
            b,
            "textureStore.i32",
            Attr::NoUnwind,
            s.t.void,
            67,
            &[image, x, y, u, word, word, word, word, mask],
        );
    } else {
        let image = s.heap_handle(b, slot, false, false, (2, 0x409));
        let zero = s.m.i32(0);
        let texel = s.op(
            b,
            "textureLoad.f32",
            Attr::ReadOnly,
            s.t.res_ret,
            66,
            &[image, zero, x, y, u, u, u, u],
        );
        let bits = [0, 1, 2, 3].map(|channel| {
            let value = s.m.extract(b, texel, channel);
            s.m.cast(b, Cast::Bitcast, value, s.t.i32)
        });
        let size = s.m.i32(16);
        let at = s.m.bin(b, Bin::Mul, index, size);
        let output = s.root_uav_handle(0);
        store(&mut s, b, output, at, &bits);
    }
    s.m.terminate(b, Term::Ret);
    s.finish()
}
