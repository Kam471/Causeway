//! Read the depth plane through the same float SRV type for D24 and D32.
//! A shader load and a raw D3D12 copy can disagree on translation layers.
use super::super::bitcode::{Attr, Bin, Cast, Term};
use super::super::shader::Shader;
use super::ray::{params, store};

/// One thread per texel, dispatch exact multiples of 8 by 8. Root UAV
/// zero holds float bits. The first two constants are width and SRV index.
pub fn depth_program() -> Vec<u8> {
    let mut s = Shader::new(false);
    s.threads = Some([8, 8, 1]);
    s.user_data = 4;
    let b = s.entry;
    let ([width, slot, _, _], x) = params(&mut s);
    let one = s.m.i32(1);
    let y = s.op(b, "threadId.i32", Attr::ReadNone, s.t.i32, 93, &[one]);
    let texture = s.heap_handle(b, slot, false, false, (2, 0x109));
    let zero = s.m.i32(0);
    let u = s.m.undef(s.t.i32);
    let texel = s.op(
        b,
        "textureLoad.f32",
        Attr::ReadOnly,
        s.t.res_ret,
        66,
        &[texture, zero, x, y, u, u, u, u],
    );
    let depth = s.m.extract(b, texel, 0);
    let bits = s.m.cast(b, Cast::Bitcast, depth, s.t.i32);
    let row = s.m.bin(b, Bin::Mul, y, width);
    let index = s.m.bin(b, Bin::Add, row, x);
    let size = s.m.i32(4);
    let at = s.m.bin(b, Bin::Mul, index, size);
    let output = s.root_uav_handle(0);
    store(&mut s, b, output, at, &[bits]);
    s.m.terminate(b, Term::Ret);
    s.finish()
}
