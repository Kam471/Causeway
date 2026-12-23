//! The system HLSL compiler on Wine 10 cannot read a raw UAV or
//! increment a counter in it. Emit exactly the two affected kernels in
//! SM 6.6 using the same binary layout as the layer's HLSL helpers.
use super::super::bitcode::{Attr, Bin, Term, V, pred};
use super::super::shader::Shader;

pub(in crate::emit) fn compute() -> Shader {
    let mut s = Shader::new(false);
    s.threads = Some([64, 1, 1]);
    s.user_data = 4;
    s
}

pub(in crate::emit) fn params(s: &mut Shader) -> ([V; 4], V) {
    let b = s.entry;
    let handle = s.user_data_handle();
    let zero = s.m.i32(0);
    let values = s.op(
        b,
        "cbufferLoadLegacy.i32",
        Attr::ReadOnly,
        s.t.cbuf_ret,
        59,
        &[handle, zero],
    );
    let tid = s.op(b, "threadId.i32", Attr::ReadNone, s.t.i32, 93, &[zero]);
    (
        std::array::from_fn(|i| s.m.extract(b, values, i as u32)),
        tid,
    )
}

pub(in crate::emit) fn load<const N: usize>(s: &mut Shader, b: usize, handle: V, at: V) -> [V; N] {
    assert!((1..=4).contains(&N));
    let ret = s.m.named_struct("dx.types.ResRet.i32", vec![s.t.i32; 5]);
    let undef = s.m.undef(s.t.i32);
    let mask = s.m.i8((1 << N) - 1);
    let align = s.m.i32(4);
    let words = s.op(
        b,
        "rawBufferLoad.i32",
        Attr::ReadOnly,
        ret,
        139,
        &[handle, at, undef, mask, align],
    );
    std::array::from_fn(|i| s.m.extract(b, words, i as u32))
}

pub(in crate::emit) fn store(s: &mut Shader, b: usize, handle: V, at: V, words: &[V]) {
    assert!((1..=4).contains(&words.len()));
    let undef = s.m.undef(s.t.i32);
    let mask = s.m.i8((1 << words.len()) - 1);
    let align = s.m.i32(4);
    let mut args = [handle, at, undef, undef, undef, undef, undef, mask, align];
    args[3..3 + words.len()].copy_from_slice(words);
    s.op(
        b,
        "rawBufferStore.i32",
        Attr::NoUnwind,
        s.t.void,
        140,
        &args,
    );
}

fn scale(s: &mut Shader, b: usize, value: V, bytes: u32) -> V {
    let stride = s.m.i32(bytes);
    s.m.bin(b, Bin::Mul, value, stride)
}

pub(in crate::emit) fn offset(s: &mut Shader, b: usize, at: V, bytes: u32) -> V {
    let n = s.m.i32(bytes);
    s.m.bin(b, Bin::Add, at, n)
}

/// Copy non-overlapping ranges of a single raw UAV. With a large range
/// the host caps the dispatch and each thread handles a strided sequence.
pub fn ray_copy_program() -> Vec<u8> {
    let mut s = compute();
    let first = s.entry;
    let head = s.m.new_block();
    let body = s.m.new_block();
    let done = s.m.new_block();
    let pool = s.root_uav_handle(0);
    let ([source, dest, quads, step], id) = params(&mut s);
    let zero = s.m.i32(0);
    let valid = s.m.cmp(first, pred::NE, step, zero);
    s.m.terminate(first, Term::CondBr(valid, head, done));
    let q = s.m.phi(head, s.t.i32);
    let active = s.m.cmp(head, pred::IULT, q, quads);
    s.m.terminate(head, Term::CondBr(active, body, done));
    let stride = scale(&mut s, body, q, 16);
    let src = s.m.bin(body, Bin::Add, source, stride);
    let dst = s.m.bin(body, Bin::Add, dest, stride);
    let block = load::<4>(&mut s, body, pool, src);
    store(&mut s, body, pool, dst, &block);
    let next = s.m.bin(body, Bin::Add, q, step);
    s.m.set_phi(q, vec![(id, first), (next, body)]);
    s.m.terminate(body, Term::Br(head));
    s.m.terminate(done, Term::Ret);
    s.finish()
}

/// Match the HLSL finite and nonzero-row tests without relying on fast
/// math. A floating-point comparison with zero flushes denormals in SM6.
fn sanitize(s: &mut Shader, b: usize, transform: &mut [[V; 4]; 3], header: &mut [V; 4]) {
    let zero = s.m.i32(0);
    let mask = s.m.i32(0x7f80_0000);
    let mut valid = s.m.bool(true);
    for row in &*transform {
        let mut nonzero = s.m.bool(false);
        for (i, &bits) in row.iter().enumerate() {
            let exponent = s.m.bin(b, Bin::And, bits, mask);
            let finite = s.m.cmp(b, pred::NE, exponent, mask);
            valid = s.m.bin(b, Bin::And, valid, finite);
            if i < 3 {
                let normal = s.m.cmp(b, pred::NE, exponent, zero);
                nonzero = s.m.bin(b, Bin::Or, nonzero, normal);
            }
        }
        valid = s.m.bin(b, Bin::And, valid, nonzero);
    }
    let unit = s.m.i32(1f32.to_bits());
    for (i, row) in transform.iter_mut().enumerate() {
        for (j, value) in row.iter_mut().enumerate() {
            *value =
                s.m.select(b, valid, *value, if i == j { unit } else { zero });
        }
    }
    let keep = s.m.i32(0x00ff_ffff);
    let masked = s.m.bin(b, Bin::And, header[0], keep);
    header[0] = s.m.select(b, valid, header[0], masked);
    for part in &mut header[2..] {
        *part = s.m.select(b, valid, *part, zero);
    }
}

/// The table is sorted by unsigned 64-bit address. Keep the two words
/// separate for drivers without fast 64-bit integer comparisons.
fn before(s: &mut Shader, b: usize, a: [V; 2], key: [V; 2]) -> V {
    let low = s.m.cmp(b, pred::IULT, a[0], key[0]);
    let same = s.m.cmp(b, pred::EQ, a[1], key[1]);
    let high = s.m.cmp(b, pred::IULT, a[1], key[1]);
    let lower = s.m.bin(b, Bin::And, low, same);
    s.m.bin(b, Bin::Or, lower, high)
}

/// Replace each nonzero BLAS address using a sorted key/value table.
/// Keep every instance record, including null and missing keys, to
/// preserve the order and the separate position-copy indices.
pub fn ray_instances_program(clean: bool) -> Vec<u8> {
    let mut s = compute();
    let first = s.entry;
    let active = s.m.new_block();
    let head = s.m.new_block();
    let step = s.m.new_block();
    let bounds = s.m.new_block();
    let compare = s.m.new_block();
    let found = s.m.new_block();
    let missing = s.m.new_block();
    let output = s.m.new_block();
    let done = s.m.new_block();
    let [src, table, copies] = [0, 1, 2].map(|slot| s.root_srv_handle(slot));
    let [dst, misses, array] = [0, 1, 2].map(|slot| s.root_uav_handle(slot));
    let ([count, entries, bias, _], id) = params(&mut s);
    let zero = s.m.i32(0);
    let one = s.m.i32(1);
    let invalid = s.m.i32(u32::MAX);
    let live = s.m.cmp(first, pred::IULT, id, count);
    s.m.terminate(first, Term::CondBr(live, active, done));

    let index = scale(&mut s, active, id, 64);
    let base = s.m.bin(active, Bin::Add, bias, index);
    let mut transform = [0, 16, 32].map(|n| {
        let at = offset(&mut s, active, base, n);
        load::<4>(&mut s, active, src, at)
    });
    let at = offset(&mut s, active, base, 48);
    let mut hdr = load::<4>(&mut s, active, src, at);
    let flags = s.m.i32(0x0fff_ffff);
    hdr[1] = s.m.bin(active, Bin::And, hdr[1], flags);
    if clean {
        sanitize(&mut s, active, &mut transform, &mut hdr);
    }
    let key = [hdr[2], hdr[3]];
    let bits = s.m.bin(active, Bin::Or, key[0], key[1]);
    let seek = s.m.cmp(active, pred::NE, bits, zero);
    s.m.terminate(active, Term::CondBr(seek, head, output));

    let lo = s.m.phi(head, s.t.i32);
    let hi = s.m.phi(head, s.t.i32);
    let more = s.m.cmp(head, pred::IULT, lo, hi);
    s.m.terminate(head, Term::CondBr(more, step, bounds));
    let width = s.m.bin(step, Bin::Sub, hi, lo);
    let half = s.m.bin(step, Bin::LShr, width, one);
    let mid = s.m.bin(step, Bin::Add, lo, half);
    let at = scale(&mut s, step, mid, 16);
    let current = load::<2>(&mut s, step, table, at);
    let less = before(&mut s, step, current, key);
    let next = s.m.bin(step, Bin::Add, mid, one);
    let left = s.m.select(step, less, next, lo);
    let right = s.m.select(step, less, hi, mid);
    s.m.set_phi(lo, vec![(zero, active), (left, step)]);
    s.m.set_phi(hi, vec![(entries, active), (right, step)]);
    s.m.terminate(step, Term::Br(head));

    let inside = s.m.cmp(bounds, pred::IULT, lo, entries);
    s.m.terminate(bounds, Term::CondBr(inside, compare, missing));
    let at = scale(&mut s, compare, lo, 16);
    let [k0, k1, v0, v1] = load::<4>(&mut s, compare, table, at);
    let a = s.m.cmp(compare, pred::EQ, k0, key[0]);
    let b = s.m.cmp(compare, pred::EQ, k1, key[1]);
    let equal = s.m.bin(compare, Bin::And, a, b);
    s.m.terminate(compare, Term::CondBr(equal, found, missing));
    let at = scale(&mut s, found, lo, 4);
    let [copy] = load::<1>(&mut s, found, copies, at);
    s.m.terminate(found, Term::Br(output));

    let undef = s.m.undef(s.t.i32);
    s.op(
        missing,
        "atomicBinOp.i32",
        Attr::NoUnwind,
        s.t.i32,
        78,
        &[misses, zero, zero, undef, undef, one],
    );
    let keep = s.m.i32(0x00ff_ffff);
    let masked = s.m.bin(missing, Bin::And, hdr[0], keep);
    s.m.terminate(missing, Term::Br(output));

    let mut value = |yes, no, null| {
        let out = s.m.phi(output, s.t.i32);
        s.m.set_phi(out, vec![(yes, found), (no, missing), (null, active)]);
        out
    };
    let id_mask = value(hdr[0], masked, hdr[0]);
    let low = value(v0, zero, zero);
    let high = value(v1, zero, zero);
    let which = value(copy, invalid, invalid);
    for (i, row) in transform.iter().enumerate() {
        let at = offset(&mut s, output, index, 16 * i as u32);
        store(&mut s, output, dst, at, row);
    }
    let at = offset(&mut s, output, index, 48);
    store(&mut s, output, dst, at, &[id_mask, hdr[1], low, high]);
    let at = scale(&mut s, output, id, 4);
    store(&mut s, output, array, at, &[which]);
    s.m.terminate(output, Term::Br(done));
    s.m.terminate(done, Term::Ret);
    s.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_and_both_instance_programs_are_distinct_compute_shaders() {
        let mut programs = [
            ray_copy_program(),
            ray_instances_program(false),
            ray_instances_program(true),
        ];
        assert_ne!(programs[1], programs[2]);
        use crate::emit::validator::Validator;
        let mut validator = Validator::load(Validator::default_path().as_deref()).ok();
        for bytes in &mut programs {
            let c = crate::Container::parse(bytes).unwrap();
            let header = c.part(crate::FourCC::DXIL).unwrap().data;
            assert_eq!(crate::dxbc::u32_at(header, 0).unwrap() >> 16, 5);
            if let Some(v) = &mut validator {
                v.validate(bytes).unwrap();
            }
        }
    }
}
