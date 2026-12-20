//! Probe the two integer words of each R32G32_UINT texel through an
//! SM 6.6 heap UAV. Return values go to a separate byte address buffer,
//! so a driver cannot satisfy the check by forwarding the local value.
use super::super::bitcode::{Attr, Bin, Cast, Term, V};
use super::super::shader::{Shader, flags};

/// Dispatch eight groups of 32. Every column has 32 competing threads.
/// Row 0 exercises carries, row 1 unsigned order across bit 63, and row 2
/// compare/exchange with one winning lane per column.
pub fn image_atomic_probe() -> Vec<u8> {
    let mut s = Shader::new(false);
    s.threads = Some([32, 1, 1]);
    s.flags |= flags::INT64 | flags::ATOMIC_TYPED64 | flags::ATOMIC_HEAP64;
    let b = s.entry;
    let result = s.root_uav_handle(0);
    let zero = s.m.i32(0);
    let one = s.m.i32(1);
    let two = s.m.i32(2);
    let undef = s.m.undef(s.t.i32);
    let wide = s.m.int(64);
    let image = s.heap_handle(b, zero, false, false, (2 | 0x1000, 0x107));
    let tid = s.op(b, "threadId.i32", Attr::ReadNone, s.t.i32, 93, &[zero]);
    let mask = s.m.i32(7);
    let x = s.m.bin(b, Bin::And, tid, mask);
    let add = s.m.int_const(wide, 0x1_8000_0003);
    let first = s.op(
        b,
        "atomicBinOp.i64",
        Attr::NoUnwind,
        wide,
        78,
        &[image, zero, x, zero, undef, add],
    );
    let base = s.m.int_const(wide, 0x7fff_ff80_ffff_ffff);
    let step = s.m.int_const(wide, 0xffff_ffff);
    let id = s.m.cast(b, Cast::ZExt, tid, wide);
    let delta = s.m.bin(b, Bin::Mul, id, step);
    let key = s.m.bin(b, Bin::Add, base, delta);
    let max = s.m.i32(7);
    s.op(
        b,
        "atomicBinOp.i64",
        Attr::NoUnwind,
        wide,
        78,
        &[image, max, x, one, undef, key],
    );
    let empty = s.m.int_const(wide, 0);
    let winner = s.op(
        b,
        "atomicCompareExchange.i64",
        Attr::NoUnwind,
        wide,
        79,
        &[image, x, two, undef, empty, key],
    );
    let stride = s.m.i32(16);
    let offset = s.m.bin(b, Bin::Mul, tid, stride);
    let [lo, hi] = halves(&mut s, b, first);
    let [cl, ch] = halves(&mut s, b, winner);
    let all = s.m.i8(15);
    let align = s.m.i32(4);
    s.op(
        b,
        "rawBufferStore.i32",
        Attr::NoUnwind,
        s.t.void,
        140,
        &[result, offset, undef, lo, hi, cl, ch, all, align],
    );
    s.m.terminate(b, Term::Ret);
    s.finish()
}

fn halves(s: &mut Shader, b: usize, pair: V) -> [V; 2] {
    let ty = s.m.int(64);
    let shift = s.m.int_const(ty, 32);
    let hi = s.m.bin(b, Bin::LShr, pair, shift);
    [pair, hi].map(|v| s.m.cast(b, Cast::Trunc, v, s.t.i32))
}

#[test]
fn atomic_probe_is_well_formed() {
    let mut image = image_atomic_probe();
    assert!(crate::Container::parse(&image).is_ok());
    use super::super::validator::Validator;
    if let Ok(mut validator) = Validator::load(Validator::default_path().as_deref()) {
        validator.validate(&mut image).expect("atomic image DXIL");
    }
}
