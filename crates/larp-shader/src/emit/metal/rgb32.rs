//! RGB32 views on D3DMetal (WinMac 9f4adbb9). An aligned raw view keeps
//! the exact storage, including for overlapping SRVs, UAVs and copies.
//! A descriptor can be selected per lane. Keep both operations behind
//! their own branches, so an unselected handle never reaches a load,
//! store or dimension query with the wrong resource type.

use super::{Attr, Bin, Inst, Lower, Reg, Site, Source, Term, V, Why, pred};
use crate::emit::metal::{RGB32_BIAS, RGB32_FLOAT, RGB32_KIND, RGB32_SINT, rgb32_lowering};

struct Raw {
    ordinary: usize,
    bias: V,
    kind: V,
    count: V,
}

pub(super) struct Join {
    raw_block: usize,
    values: Vec<V>,
    pub(super) ordinary: Vec<V>,
}

impl Lower<'_> {
    fn rgb_branch(&mut self, src: &Source) -> Result<Option<Raw>, Why> {
        if !rgb32_lowering() {
            return Ok(None);
        }
        let Some(word) = self.view_word(src)? else {
            return Ok(None);
        };
        let mask = self.s.m.i32(RGB32_KIND);
        let kind = self.s.m.bin(self.cur, Bin::And, word, mask);
        let zero = self.s.m.i32(0);
        let tagged = self.s.m.cmp(self.cur, pred::NE, kind, zero);
        let [raw, ordinary] = [(); 2].map(|()| self.s.m.new_block());
        self.s
            .m
            .terminate(self.cur, Term::CondBr(tagged, raw, ordinary));
        self.cur = raw;
        let mask = self.s.m.i32(RGB32_BIAS);
        let bias = self.s.m.bin(raw, Bin::And, word, mask);
        // Inverse of metal::rgb32_meta. A driver's raw getDimensions
        // can include trailing padding, including a whole extra record.
        let four = self.s.m.i32(4);
        let five = self.s.m.i32(5);
        let seven = self.s.m.i32(7);
        let lo = self.s.m.bin(raw, Bin::LShr, word, four);
        let lo = self.s.m.bin(raw, Bin::And, lo, seven);
        let hi = self.s.m.bin(raw, Bin::LShr, word, five);
        let mask = self.s.m.i32(!7);
        let hi = self.s.m.bin(raw, Bin::And, hi, mask);
        let value = self.s.m.bin(raw, Bin::Or, hi, lo);
        let one = self.s.m.i32(1);
        let count = self.s.m.bin(raw, Bin::Add, value, one);
        Ok(Some(Raw {
            ordinary,
            bias,
            kind,
            count,
        }))
    }

    fn rgb_else(&mut self, raw: Raw, values: Vec<V>) -> Join {
        let raw_block = self.cur;
        self.cur = raw.ordinary;
        Join {
            raw_block,
            values,
            ordinary: Vec::new(),
        }
    }

    pub(super) fn rgb_join(&mut self, join: Join) -> Vec<V> {
        let other = self.cur;
        self.cur = self.s.m.new_block();
        self.s.m.terminate(join.raw_block, Term::Br(self.cur));
        self.s.m.terminate(other, Term::Br(self.cur));
        debug_assert_eq!(join.values.len(), join.ordinary.len());
        join.values
            .into_iter()
            .zip(join.ordinary)
            .map(|(raw, typed)| {
                let v = self.s.m.phi(self.cur, self.s.t.i32);
                self.s
                    .m
                    .set_phi(v, vec![(raw, join.raw_block), (typed, other)]);
                v
            })
            .collect()
    }

    pub(super) fn rgb_result(&mut self, join: Join, inst: &Inst, reg: u8, guard: Option<V>) {
        for (k, value) in self.rgb_join(join).into_iter().enumerate() {
            self.write(inst, Reg::V(reg + k as u8), value, guard);
        }
    }

    pub(super) fn rgb_measure(&mut self, src: &Source) -> Result<Option<Join>, Why> {
        let Some(raw) = self.rgb_branch(src)? else {
            return Ok(None);
        };
        let count = raw.count;
        Ok(Some(self.rgb_else(raw, vec![count])))
    }

    /// Test the logical index before the multiply can wrap. In particular
    /// an out-of-range read returns four zeroes, including the default W.
    fn rgb_address(&mut self, count: V, bias: V, index: V) -> (V, V) {
        let inside = self.s.m.cmp(self.cur, pred::IULT, index, count);
        let step = self.s.m.i32(12);
        let delta = self.s.m.bin(self.cur, Bin::Mul, index, step);
        (self.s.m.bin(self.cur, Bin::Add, delta, bias), inside)
    }

    pub(super) fn rgb_load(
        &mut self,
        site: Site,
        src: &Source,
        u: u32,
        index: V,
        count: u32,
        d16: bool,
    ) -> Result<Option<Join>, Why> {
        let Some(raw) = self.rgb_branch(src)? else {
            return Ok(None);
        };
        let h = self.handle(site, src, false, (11 | u, 0))?;
        let (byte, inside) = self.rgb_address(raw.count, raw.bias, index);
        let at = self.begin_guarded(Some(inside));
        let c = self.cur;
        let i = self.s.t.i32;
        let ret = self.s.m.named_struct("dx.types.ResRet.i32", vec![i; 5]);
        let unused = self.s.m.undef(i);
        let mask = self.s.m.i8((1 << count.min(3)) - 1);
        let align = self.s.m.i32(4);
        let loaded = self.s.op(
            c,
            "rawBufferLoad.i32",
            Attr::ReadOnly,
            ret,
            139,
            &[h, byte, unused, mask, align],
        );
        let zero = self.s.m.i32(0);
        let tag = self.s.m.i32(RGB32_FLOAT);
        let float = self.s.m.cmp(c, pred::EQ, raw.kind, tag);
        let mut values = Vec::new();
        for k in 0..count {
            let mut bits = if k < 3 {
                self.s.m.extract(c, loaded, k)
            } else {
                let one = self.s.m.i32(1);
                let one_f = self.s.m.i32(1f32.to_bits());
                self.s.m.select(c, float, one_f, one)
            };
            if d16 {
                let f = self.as_float(bits);
                let half = self.f16_bits(f, false);
                let low = self.s.m.i32(0xffff);
                let integer = self.s.m.bin(c, Bin::And, bits, low);
                bits = self.s.m.select(c, float, half, integer);
                if k % 2 == 1 {
                    let shift = self.s.m.i32(16);
                    let high = self.s.m.bin(c, Bin::Shl, bits, shift);
                    let (low, _) = values.pop().expect("low channel");
                    bits = self.s.m.bin(c, Bin::Or, low, high);
                }
            }
            values.push((bits, zero));
        }
        let values = self.end_guarded(at, &values);
        Ok(Some(self.rgb_else(raw, values)))
    }

    pub(super) fn rgb_store(
        &mut self,
        site: Site,
        src: &Source,
        index: V,
        vals: &[V],
        d16: bool,
        guard: Option<V>,
    ) -> Result<Option<Join>, Why> {
        let Some(raw) = self.rgb_branch(src)? else {
            return Ok(None);
        };
        let h = self.handle(site, src, false, (11 | 0x1000, 0))?;
        let (byte, inside) = self.rgb_address(raw.count, raw.bias, index);
        let active = guard.map_or(inside, |g| self.s.m.bin(self.cur, Bin::And, g, inside));
        let at = self.begin_guarded(Some(active));
        let c = self.cur;
        let unused = self.s.m.undef(self.s.t.i32);
        let mut xyz = [unused; 3];
        if d16 {
            let tag_f = self.s.m.i32(RGB32_FLOAT);
            let tag_s = self.s.m.i32(RGB32_SINT);
            let float = self.s.m.cmp(c, pred::EQ, raw.kind, tag_f);
            let signed = self.s.m.cmp(c, pred::EQ, raw.kind, tag_s);
            let shift = self.s.m.i32(16);
            let mask = self.s.m.i32(0xffff);
            for (k, value) in xyz.iter_mut().enumerate() {
                let mut lane = vals[k / 2];
                if k % 2 == 1 {
                    lane = self.s.m.bin(c, Bin::LShr, lane, shift);
                }
                let f = self.s.op(
                    c,
                    "legacyF16ToF32",
                    Attr::ReadNone,
                    self.s.t.f32,
                    131,
                    &[lane],
                );
                let bits = self.as_int(f);
                let zero_ext = self.s.m.bin(c, Bin::And, lane, mask);
                let up = self.s.m.bin(c, Bin::Shl, lane, shift);
                let sign_ext = self.s.m.bin(c, Bin::AShr, up, shift);
                let integer = self.s.m.select(c, signed, sign_ext, zero_ext);
                *value = self.s.m.select(c, float, bits, integer);
            }
        } else {
            xyz.copy_from_slice(&vals[..3]);
        }
        let mask = self.s.m.i8(7);
        let align = self.s.m.i32(4);
        self.s.op(
            c,
            "rawBufferStore.i32",
            Attr::NoUnwind,
            self.s.t.void,
            140,
            &[h, byte, unused, xyz[0], xyz[1], xyz[2], unused, mask, align],
        );
        self.end_guarded(at, &[]);
        Ok(Some(self.rgb_else(raw, Vec::new())))
    }
}
