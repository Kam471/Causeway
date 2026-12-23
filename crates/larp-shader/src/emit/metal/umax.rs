//! Combine contending unsigned maxima before taking image locks. Inspired by
//! WinMac 9f4adbb9. A GLC-clear update needs no prior value. Every fold is
//! equivalent to placing two consecutive updates to one texel in the order
//! observed by the other waves. Never fold rasterizer-ordered operations.
//!
//! Compare the final heap index and every used coordinate, including array
//! slices. A collision on the much smaller lock table does not imply aliasing.
//! Fixed pairs cost extra shuffles on sparse waves, so this path is opt-in.
use super::super::bitcode::{Attr, Bin, Cast, V, pred};
use super::super::shader::Shader;
use super::locks::Update;

const PAIRS: [u32; 5] = [1, 2, 4, 8, 16];

fn dimensions(kind: u32) -> Option<usize> {
    match kind {
        1 => Some(1),     // Texture1D
        2 | 6 => Some(2), // Texture2D or Texture1DArray
        4 | 7 => Some(3), // Texture3D or Texture2DArray
        _ => None,
    }
}

fn read(s: &mut Shader, at: usize, value: V, source: V) -> V {
    s.op(
        at,
        "waveReadLaneAt.i32",
        Attr::NoUnwind,
        s.t.i32,
        117,
        &[value, source],
    )
}

/// Return the lanes to exclude from lock acquisition. Each representative
/// carries the maximum of its inputs, even if a later pair does not match.
/// Groups of 32 never exchange values. Ballots still cover all 128 lanes.
pub(super) fn fold(s: &mut Shader, at: usize, update: &mut Update, helper: V) -> V {
    if s.ordered_views || update.code != 7 || update.compare.is_some() {
        return helper;
    }
    let Some(descriptor) = s.m.annotated_heap_index(update.image) else {
        return helper;
    };
    let Some(n) = dimensions(update.kind) else {
        return helper;
    };

    let lane = s.op(at, "waveGetLaneIndex", Attr::ReadOnly, s.t.i32, 111, &[]);
    let wide = s.m.int(64);
    let shift = s.m.int_const(wide, 32);
    let zero = s.m.i32(0);
    let one = s.m.i32(1);
    let mask = s.m.i32(31);
    let five = s.m.i32(5);
    let part = s.m.bin(at, Bin::LShr, lane, five);
    let word = [1, 2, 3].map(|index| {
        let i = s.m.i32(index);
        s.m.cmp(at, pred::EQ, part, i)
    });
    let four = s.m.named_struct("dx.types.fouri32", vec![s.t.i32; 4]);
    let yes = s.m.bool(true);
    let mut done = helper;
    for step in PAIRS {
        // All lanes reach the same wave ops before entering the divergent
        // lock loop. Do not read an inactive lane or a pixel helper.
        let live = s.m.bin(at, Bin::Xor, done, yes);
        let votes = s.op(at, "waveActiveBallot", Attr::NoUnwind, four, 116, &[live]);
        let mut bits = s.m.extract(at, votes, 0);
        for (i, &select) in word.iter().enumerate() {
            let group = s.m.extract(at, votes, i as u32 + 1);
            bits = s.m.select(at, select, group, bits);
        }

        let delta = s.m.i32(step);
        let peer = s.m.bin(at, Bin::Xor, lane, delta);
        let low = s.m.bin(at, Bin::And, peer, mask);
        let bit = s.m.bin(at, Bin::Shl, one, low);
        let present = s.m.bin(at, Bin::And, bits, bit);
        let active = s.m.cmp(at, pred::NE, present, zero);
        let pair = s.m.bin(at, Bin::And, live, active);
        let source = s.m.select(at, pair, peer, lane);
        let mut matched = pair;
        for &field in std::iter::once(&descriptor).chain(&update.coords[..n]) {
            let other = read(s, at, field, source);
            let same = s.m.cmp(at, pred::EQ, field, other);
            matched = s.m.bin(at, Bin::And, matched, same);
        }

        let [lo, hi] = super::atomic::halves(s, at, update.value).map(|v| {
            let half = read(s, at, v, source);
            s.m.cast(at, Cast::ZExt, half, wide)
        });
        let upper = s.m.bin(at, Bin::Shl, hi, shift);
        let other = s.m.bin(at, Bin::Or, lo, upper);
        let greater = s.m.cmp(at, pred::IUGT, other, update.value);
        let take = s.m.bin(at, Bin::And, matched, greater);
        update.value = s.m.select(at, take, other, update.value);

        // Break ties by lane number so exactly one side survives.
        let upper_lane = s.m.cmp(at, pred::IUGT, lane, peer);
        let finish = s.m.bin(at, Bin::And, matched, upper_lane);
        done = s.m.bin(at, Bin::Or, done, finish);
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    // descriptor, x, y, z and an unsigned payload
    type Lane = Option<([u32; 4], u64)>;

    fn reduce(mut lanes: [Lane; 128], kind: u32) -> [Lane; 128] {
        let n = dimensions(kind).unwrap();
        for delta in PAIRS {
            let prior = lanes;
            for (i, slot) in lanes.iter_mut().enumerate() {
                let j = i ^ delta as usize;
                if let (Some((a, x)), Some((b, y))) = (prior[i], prior[j])
                    && a[..=n] == b[..=n]
                {
                    *slot = (i < j).then_some((a, x.max(y)));
                }
            }
        }
        lanes
    }

    fn final_values(lanes: &[Lane], kind: u32) -> BTreeMap<Vec<u32>, u64> {
        let n = dimensions(kind).unwrap();
        let mut result = BTreeMap::new();
        for &(address, value) in lanes.iter().flatten() {
            let texel = result.entry(address[..=n].to_vec()).or_insert(0);
            *texel = value.max(*texel);
        }
        result
    }

    #[test]
    fn partial_waves_match_the_original_updates_for_every_texel() {
        for kind in [1, 2, 4, 6, 7] {
            for mask in 0..=255 {
                let lanes = std::array::from_fn(|i| {
                    let key = [0, 1 << 63, u64::MAX, 7, 7, 1, 1 << 32, 9][i % 8];
                    let addr = [i / 64, i / 32, (i / 4) % 2, i % 2].map(|v| v as u32);
                    (mask & (1 << (i % 8)) != 0).then_some((addr, key))
                });
                let folded = reduce(lanes, kind);
                assert_eq!(final_values(&lanes, kind), final_values(&folded, kind));
            }
        }
        assert!(dimensions(3).is_none());
    }

    #[test]
    fn duplicate_keys_leave_one_representative_per_active_group_of_32() {
        for width in [4, 8, 16, 32, 64, 128] {
            let lanes = std::array::from_fn(|i| (i < width).then_some(([9; 4], 13)));
            let reduced = reduce(lanes, 7);
            assert_eq!(reduced.iter().flatten().count(), width.div_ceil(32));
        }
        for field in 0..4 {
            let mut lanes = [Some(([0; 4], 99)); 128];
            lanes[1].as_mut().unwrap().0[field] = 1;
            assert_eq!(reduce(lanes, 7).iter().flatten().count(), 5);
        }
    }
}
