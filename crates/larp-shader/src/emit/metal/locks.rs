//! Bounded emulation of image atomics on two-word integer UAVs. Inspired by
//! WinMac 9f4adbb9's D3DMetal results. Never spin with a lock held. Each lane
//! makes one attempt per round. All successful lanes publish and unlock before
//! the wave votes to retry. A collision costs a round, even across resources.
//! Other waves can make progress independently. Pixel helpers do no work.
//!
//! The last dword counts attempts abandoned after the limit. A failed lane
//! returns zero and drops the update. It must not modify a locked texel.
use super::super::bitcode::{Attr, Bin, Cast, Term, V, pred};
use super::super::shader::{Shader, flags};

pub const LOCK_COUNT: u32 = 1 << 18;
pub const LOCK_BYTES: u32 = 4 * (LOCK_COUNT + 1);
const COHERENT_UAV: u32 = 0x5000;

/// The same slot in every shader-visible resource heap. The two preceding
/// slots are the existing heap view and optional loop report.
pub fn metal_lock_slot() -> u32 {
    super::super::loop_report_slot() + 1
}

/// Globally coherent RWTexture<uint2>, backed by R32G32_UINT.
pub(in super::super) fn properties(kind: u32) -> (u32, u32) {
    (kind | COHERENT_UAV, 0x205)
}

pub(in super::super) struct Update {
    pub image: V,
    pub coords: [V; 3],
    pub kind: u32,
    /// DXIL atomic binop, or u32::MAX for compare/exchange.
    pub code: u32,
    pub value: V,
    pub compare: Option<V>,
}

fn next(s: &mut Shader, at: usize, old: V, update: &Update) -> V {
    let value = update.value;
    if let Some(expected) = update.compare {
        let equal = s.m.cmp(at, pred::EQ, old, expected);
        return s.m.select(at, equal, value, old);
    }
    let comparison = match update.code {
        0 => return s.m.bin(at, Bin::Add, old, value),
        1 => return s.m.bin(at, Bin::And, old, value),
        2 => return s.m.bin(at, Bin::Or, old, value),
        3 => return s.m.bin(at, Bin::Xor, old, value),
        4 => pred::SLT,
        5 => pred::SGT,
        6 => pred::IULT,
        7 => pred::IUGT,
        8 => return value,
        _ => unreachable!("image atomic operation checked by lower"),
    };
    let keep = s.m.cmp(at, comparison, old, value);
    s.m.select(at, keep, old, value)
}

/// Ignore array slices and resource indices so aliases naming the same
/// texel through different views still select the same lock.
fn offset(s: &mut Shader, at: usize, update: &Update) -> V {
    let [x, y, _] = update.coords;
    let index = if matches!(update.kind, 1 | 6) {
        x // Texture1D or Texture1DArray
    } else {
        let stride = s.m.i32(0x9e37_79b1);
        let row = s.m.bin(at, Bin::Mul, y, stride);
        s.m.bin(at, Bin::Xor, x, row)
    };
    let mask = s.m.i32(LOCK_COUNT - 1);
    let index = s.m.bin(at, Bin::And, index, mask);
    let shift = s.m.i32(2);
    s.m.bin(at, Bin::Shl, index, shift)
}

/// WinMac 9f4adbb9 reported a stalled waveAnyTrue on M1 Max in the
/// image-lock loop. Use a reconverged ballot after unlocking. Check all
/// four words so wave widths above 32 cannot leave a waiting lane behind.
fn any_pending(s: &mut Shader, at: usize, retry: V, ballot: bool) -> V {
    if !ballot {
        return s.op(at, "waveAnyTrue", Attr::NoUnwind, s.t.i1, 113, &[retry]);
    }
    let four = s.m.named_struct("dx.types.fouri32", vec![s.t.i32; 4]);
    let mask = s.op(at, "waveActiveBallot", Attr::NoUnwind, four, 116, &[retry]);
    let [a, b, c, d] = [0, 1, 2, 3].map(|i| s.m.extract(at, mask, i));
    let ab = s.m.bin(at, Bin::Or, a, b);
    let cd = s.m.bin(at, Bin::Or, c, d);
    let bits = s.m.bin(at, Bin::Or, ab, cd);
    let zero = s.m.i32(0);
    s.m.cmp(at, pred::NE, bits, zero)
}

pub(in super::super) fn emulate(
    s: &mut Shader,
    cur: &mut usize,
    slot: u32,
    mut update: Update,
    ballot: bool,
    fold_max: bool,
) -> V {
    let first = *cur;
    let i32t = s.t.i32;
    let i1t = s.t.i1;
    let wide = s.m.int(64);
    let zero = s.m.i32(0);
    let one = s.m.i32(1);
    let empty = s.m.int_const(wide, 0);
    let undef = s.m.undef(i32t);
    let yes = s.m.bool(true);
    let no = s.m.bool(false);
    // Only a statically bound raw resource needs RAW_BUFFERS. DXIL
    // rejects it for a heap-only shader like the one below.
    s.flags |= flags::INT64 | flags::TYPED_UAV_LOADS | flags::WAVE_OPS;
    let slot = s.m.i32(slot);
    let words = s.heap_handle(first, slot, false, false, (COHERENT_UAV | 11, 0));
    let addr = offset(s, first, &update);
    let helper = if s.pixel {
        s.op(first, "isHelperLane.i1", Attr::ReadOnly, i1t, 221, &[])
    } else {
        no
    };
    let done_initially = if fold_max && ballot {
        super::umax::fold(s, first, &mut update, helper)
    } else {
        helper
    };
    let head = s.m.new_block();
    let attempt = s.m.new_block();
    let join = s.m.new_block();
    let acquired = s.m.new_block();
    let publish = s.m.new_block();
    let unlock = s.m.new_block();
    let gather = s.m.new_block();
    let finished = s.m.new_block();
    let failed = s.m.new_block();
    let end = s.m.new_block();
    s.m.terminate(first, Term::Br(head));
    let done = s.m.phi(head, i1t);
    let round = s.m.phi(head, i32t);
    let result = s.m.phi(head, wide);
    s.m.terminate(head, Term::CondBr(done, join, attempt));
    let before = s.op(
        attempt,
        "atomicCompareExchange.i32",
        Attr::NoUnwind,
        i32t,
        79,
        &[words, addr, undef, undef, zero, one],
    );
    let success = s.m.cmp(attempt, pred::EQ, before, zero);
    s.m.terminate(attempt, Term::Br(join));

    // Every active lane reaches both device fences in each round.
    // Inside the winner branch a lock holder can stall at a fence while
    // the other lanes retry all the way to the bound. Neither fence
    // waits for a full group, which may have divergent control flow.
    let won = s.m.phi(join, i1t);
    s.m.set_phi(won, vec![(no, head), (success, attempt)]);
    let fence = s.m.i32(2);
    s.op(join, "barrier", Attr::NoDuplicate, s.t.void, 80, &[fence]);
    s.m.terminate(join, Term::CondBr(won, acquired, publish));
    let [x, y, z] = update.coords;
    let ret = s.m.named_struct("dx.types.ResRet.i32", vec![i32t; 5]);
    let pair = s.op(
        acquired,
        "textureLoad.i32",
        Attr::ReadOnly,
        ret,
        66,
        &[update.image, undef, x, y, z, undef, undef, undef],
    );
    let lower = s.m.extract(acquired, pair, 0);
    let upper = s.m.extract(acquired, pair, 1);
    let lower = s.m.cast(acquired, Cast::ZExt, lower, wide);
    let upper = s.m.cast(acquired, Cast::ZExt, upper, wide);
    let shift = s.m.int_const(wide, 32);
    let upper = s.m.bin(acquired, Bin::Shl, upper, shift);
    let old = s.m.bin(acquired, Bin::Or, lower, upper);
    let updated = next(s, acquired, old, &update);
    let [lo, hi] = super::atomic::halves(s, acquired, updated);
    let mask = s.m.i8(15);
    s.op(
        acquired,
        "textureStore.i32",
        Attr::NoUnwind,
        s.t.void,
        67,
        &[update.image, x, y, z, lo, hi, lo, lo, mask],
    );
    s.m.terminate(acquired, Term::Br(publish));
    let observed = s.m.phi(publish, wide);
    s.m.set_phi(observed, vec![(result, join), (old, acquired)]);
    s.op(
        publish,
        "barrier",
        Attr::NoDuplicate,
        s.t.void,
        80,
        &[fence],
    );
    s.m.terminate(publish, Term::CondBr(won, unlock, gather));
    let exchange = s.m.i32(8);
    s.op(
        unlock,
        "atomicBinOp.i32",
        Attr::NoUnwind,
        i32t,
        78,
        &[words, exchange, addr, undef, undef, zero],
    );
    s.m.terminate(unlock, Term::Br(gather));

    let complete = s.m.bin(gather, Bin::Or, done, won);
    let retry = s.m.bin(gather, Bin::Xor, complete, yes);
    let any = any_pending(s, gather, retry, ballot);
    let count = s.m.bin(gather, Bin::Add, round, one);
    // Four lanes still expired at 1M attempts in the WARP stress check,
    // with every word free at readback. Use WinMac 9f4adbb9's larger
    // bounds. Pixel shaders have a shorter driver timeout. Keep a hard
    // limit even in compute: a reset can strand the owning wave.
    let limit = s.m.i32(if s.pixel { 1 << 16 } else { 1 << 22 });
    let room = s.m.cmp(gather, pred::IULT, count, limit);
    let again = s.m.bin(gather, Bin::And, any, room);
    s.m.terminate(gather, Term::CondBr(again, head, finished));
    s.m.set_phi(done, vec![(done_initially, first), (complete, gather)]);
    s.m.set_phi(round, vec![(zero, first), (count, gather)]);
    s.m.set_phi(result, vec![(empty, first), (observed, gather)]);
    s.m.terminate(finished, Term::CondBr(retry, failed, end));
    let failures = s.m.i32(LOCK_COUNT * 4);
    s.op(
        failed,
        "atomicBinOp.i32",
        Attr::NoUnwind,
        i32t,
        78,
        &[words, zero, failures, undef, undef, one],
    );
    s.m.terminate(failed, Term::Br(end));
    *cur = end;
    observed
}

#[cfg(test)]
mod tests {
    use super::super::super::{shader::Mesh, validator::Validator};
    use super::*;

    #[derive(Clone, Copy, Debug)]
    enum Stage {
        Compute,
        Mesh,
        Pixel,
    }

    fn program(stage: Stage, kind: u32, code: u32, ballot: bool, fold: bool) -> Vec<u8> {
        let mut s = Shader::new(matches!(stage, Stage::Pixel));
        let mut block = s.entry;
        let zero = s.m.i32(0);
        let undef = s.m.undef(s.t.i32);
        if !s.pixel {
            s.threads = Some([32, 1, 1]);
        }
        if matches!(stage, Stage::Mesh) {
            s.mesh = Some(Mesh {
                max_vertices: 3,
                max_primitives: 1,
                topology: 2,
            });
            s.op(
                block,
                "setMeshOutputCounts",
                Attr::NoUnwind,
                s.t.void,
                168,
                &[zero, zero],
            );
        }
        let coords = match kind {
            1 => [zero, undef, undef],
            2 | 6 => [zero, zero, undef],
            4 | 7 => [zero; 3],
            _ => unreachable!(),
        };
        // Keep all three resources in the descriptor heap so a root
        // raw buffer cannot mask an erroneous feature declaration.
        let index = s.m.i32(2);
        let output = s.heap_handle(block, index, false, false, (0x100b, 0));
        let image = s.heap_handle(block, zero, false, false, properties(kind));
        let wide = s.m.int(64);
        let value = s.m.int_const(wide, -0x7fff_ffff_ff00_0001);
        let compare = (code == u32::MAX).then(|| s.m.int_const(wide, 1));
        let old = emulate(
            &mut s,
            &mut block,
            1,
            Update {
                kind,
                image,
                coords,
                code,
                value,
                compare,
            },
            ballot,
            fold,
        );
        let [lo, hi] = super::super::atomic::halves(&mut s, block, old);
        let xy = s.m.i8(3);
        let align = s.m.i32(4);
        s.op(
            block,
            "rawBufferStore.i32",
            Attr::NoUnwind,
            s.t.void,
            140,
            &[output, zero, undef, lo, hi, undef, undef, xy, align],
        );
        s.m.terminate(block, Term::Ret);
        s.finish()
    }

    #[test]
    fn every_emulated_opcode_and_image_dimension_validates() {
        let mut validator = Validator::load(Validator::default_path().as_deref()).ok();
        for stage in [Stage::Compute, Stage::Mesh, Stage::Pixel] {
            for kind in [1, 2, 4, 6, 7] {
                for code in (0..=8).chain([u32::MAX]) {
                    for (ballot, fold) in [(true, false), (false, false), (true, true)] {
                        let mut bytes = program(stage, kind, code, ballot, fold);
                        if fold {
                            assert_eq!(
                                bytes != program(stage, kind, code, ballot, false),
                                code == 7
                            );
                        }
                        let image = crate::Container::parse(&bytes).unwrap();
                        let flags = image.part(crate::FourCC::SFI0).unwrap().data;
                        let features = u64::from_le_bytes(flags.try_into().unwrap());
                        // Wave ops and two-word UAV loads, no native 64-bit atomics.
                        assert_eq!(features & 0x1040_4800, 0x4800);
                        if let Some(v) = &mut validator {
                            v.validate(&mut bytes).unwrap_or_else(|e| {
                                panic!("{stage:?} kind {kind}, op {code}, ballot {ballot}, fold {fold}: {e}")
                            });
                        }
                    }
                }
            }
        }
    }
}
