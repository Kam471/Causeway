//! Probe the two integer words of each R32G32_UINT texel through an
//! SM 6.6 heap UAV. Return values go to a separate byte address buffer,
//! so a driver cannot satisfy the check by forwarding the local value.
use super::super::bitcode::{Attr, Bin, Cast, Term, V};
use super::super::shader::{Shader, flags};
use super::locks;

/// Dispatch eight groups of 32. Every column has 32 competing threads.
/// Row 0 exercises carries, row 1 unsigned order across bit 63, and row 2
/// compare/exchange with one winning lane per column.
/// In emulated mode a zeroed raw UAV of size LOCK_BYTES is required at slot 1.
pub fn image_atomic_probe(locked: bool) -> Vec<u8> {
    probe(locked, super::metal_lock_ballot())
}

fn probe(locked: bool, ballot: bool) -> Vec<u8> {
    let mut s = Shader::new(false);
    s.threads = Some([32, 1, 1]);
    let mut b = s.entry;
    let result = s.root_uav_handle(0);
    let zero = s.m.i32(0);
    let one = s.m.i32(1);
    let two = s.m.i32(2);
    let undef = s.m.undef(s.t.i32);
    let wide = s.m.int(64);
    let props = if locked {
        locks::properties(2)
    } else {
        s.flags |= flags::INT64 | flags::ATOMIC_TYPED64 | flags::ATOMIC_HEAP64;
        (2 | 0x1000, 0x107)
    };
    let image = s.heap_handle(b, zero, false, false, props);
    let tid = s.op(b, "threadId.i32", Attr::ReadNone, s.t.i32, 93, &[zero]);
    let mask = s.m.i32(7);
    let x = s.m.bin(b, Bin::And, tid, mask);
    let add = s.m.int_const(wide, 0x1_8000_0003);
    let base = s.m.int_const(wide, 0x7fff_ff80_ffff_ffff);
    let step = s.m.int_const(wide, 0xffff_ffff);
    let id = s.m.cast(b, Cast::ZExt, tid, wide);
    let delta = s.m.bin(b, Bin::Mul, id, step);
    let key = s.m.bin(b, Bin::Add, base, delta);
    let empty = s.m.int_const(wide, 0);
    let (first, winner) = if locked {
        let mut update = |y, code, value, compare| {
            locks::emulate(
                &mut s,
                &mut b,
                1,
                locks::Update {
                    image,
                    coords: [x, y, undef],
                    kind: 2,
                    code,
                    value,
                    compare,
                },
                ballot,
            )
        };
        let first = update(zero, 0, add, None);
        update(one, 7, key, None);
        let winner = update(two, u32::MAX, key, Some(empty));
        (first, winner)
    } else {
        let max = s.m.i32(7);
        let first = s.op(
            b,
            "atomicBinOp.i64",
            Attr::NoUnwind,
            wide,
            78,
            &[image, zero, x, zero, undef, add],
        );
        s.op(
            b,
            "atomicBinOp.i64",
            Attr::NoUnwind,
            wide,
            78,
            &[image, max, x, one, undef, key],
        );
        let winner = s.op(
            b,
            "atomicCompareExchange.i64",
            Attr::NoUnwind,
            wide,
            79,
            &[image, x, two, undef, empty, key],
        );
        (first, winner)
    };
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

pub(super) fn halves(s: &mut Shader, b: usize, pair: V) -> [V; 2] {
    let ty = s.m.int(64);
    let shift = s.m.int_const(ty, 32);
    let hi = s.m.bin(b, Bin::LShr, pair, shift);
    [pair, hi].map(|v| s.m.cast(b, Cast::Trunc, v, s.t.i32))
}

#[test]
fn atomic_probe_is_well_formed() {
    assert_eq!(probe(false, true), probe(false, false));
    assert_ne!(probe(true, true), probe(true, false));
    for (locked, ballot) in [(false, true), (true, true), (true, false)] {
        let mut image = probe(locked, ballot);
        let container = crate::Container::parse(&image).unwrap();
        let flags = container.part(crate::FourCC::SFI0).unwrap().data;
        let features = u64::from_le_bytes(flags.try_into().unwrap());
        let native = 0x1040_0000;
        assert_eq!(features & native, if locked { 0 } else { native });
        use super::super::validator::Validator;
        if let Ok(mut validator) = Validator::load(Validator::default_path().as_deref()) {
            validator.validate(&mut image).expect("atomic image DXIL");
        }
    }
}
