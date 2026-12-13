//! The console's integer dot products of four signed bytes,
//! `v_dot4_i32_i8` (VOP3P) and `v_dot4c_i32_i8` (VOP2), as byte extracts and
//! float multiply-adds: the host has no such instruction either.
//!
//! The four products and their sum are exact in `f32` (a byte product is at
//! most 2^14 and the sum of four at most 2^16). Switch `LARP_DOT4_I8`
//! (larpcity 9e562c07, Weslley Couto / Ueslii, from the VIctory rdna1 fork; GPL-3.0):
//! off, the two instructions are refused as before.

use super::super::bitcode::{Bin, Cast, V};
use super::{Fields, Inst, Lower, Operand, Reg, Why};

impl<'a> Lower<'a> {
    /// The four signed byte products of src0 and src1 added to src2 (VOP3P)
    /// or to the destination (the VOP2 `c` form), wrapping at 32 bits.
    pub(super) fn dot4_i8(&mut self, inst: &Inst) -> Result<V, Why> {
        let Fields::Valu(v) = &inst.fields else {
            unreachable!()
        };
        if v.clamp || v.neg != 0 || v.neg_hi != 0 {
            return Err("modifiers on an integer dot product");
        }
        let c = self.cur;
        let (a, b, acc) = if inst.name() == "v_dot4_i32_i8" {
            // op_sel / op_sel_hi pick each 16-bit half of a source, as for
            // the other packed instructions.
            let mut ab = [None; 2];
            for (k, x) in ab.iter_mut().enumerate() {
                let lo = self.packed_src(inst, k, false, false)?;
                let hi = self.packed_src(inst, k, true, false)?;
                let k16 = self.s.m.i32(16);
                let hi = self.s.m.bin(c, Bin::Shl, hi, k16);
                *x = Some(self.s.m.bin(c, Bin::Or, lo, hi));
            }
            let [Some(a), Some(b)] = ab else {
                unreachable!()
            };
            (a, b, self.src(inst, 2)?)
        } else {
            let Some(Operand::Vector { reg, .. }) = v.dst else {
                return Err("an accumulator");
            };
            let acc = inst.read(Reg::V(reg)).ok_or("an accumulator")?;
            let acc = self.i32_of(acc)?;
            (self.src(inst, 0)?, self.src(inst, 1)?, acc)
        };
        // The four products and their sum in floats.
        let k24 = self.s.m.i32(24);
        let f32t = self.s.t.f32;
        let mut sum: Option<V> = None;
        for i in 0..4u32 {
            let byte = |l: &mut Self, x: V| {
                let up = l.s.m.i32(24 - 8 * i);
                let t = l.s.m.bin(c, Bin::Shl, x, up);
                let s = l.s.m.bin(c, Bin::AShr, t, k24);
                l.s.m.cast(c, Cast::SiToFp, s, f32t)
            };
            let (x, y) = (byte(self, a), byte(self, b));
            sum = Some(match sum {
                None => self.s.m.bin(c, Bin::Mul, x, y),
                Some(s) => self.fmad(x, y, s),
            });
        }
        let sum = self
            .s
            .m
            .cast(c, Cast::FpToSi, sum.expect("four products"), self.s.t.i32);
        Ok(self.s.m.bin(c, Bin::Add, acc, sum))
    }
}

/// The reference the lowering computes: four signed byte products plus the accumulator,
/// wrapping, through `f32` as the emitted code does.
#[cfg(test)]
fn dot4_model(a: u32, b: u32, acc: i32) -> i32 {
    let mut sum = 0f32;
    for i in 0..4 {
        let x = (a << (24 - 8 * i)) as i32 >> 24;
        let y = (b << (24 - 8 * i)) as i32 >> 24;
        sum += x as f32 * y as f32;
    }
    acc.wrapping_add(sum as i32)
}

#[cfg(test)]
mod tests {
    use super::dot4_model;

    #[test]
    fn float_form_equals_integer_dot_for_all_extremes() {
        let vals = [0u32, 0x7f7f7f7f, 0x80808080, 0xff01_80fe, 0x0102_0304, 0xffff_ffff];
        for &a in &vals {
            for &b in &vals {
                let exact: i32 = (0..4)
                    .map(|i| ((a >> (8 * i)) as u8 as i8 as i32) * ((b >> (8 * i)) as u8 as i8 as i32))
                    .sum();
                assert_eq!(dot4_model(a, b, 5), 5i32.wrapping_add(exact));
                assert_eq!(dot4_model(a, b, i32::MAX), i32::MAX.wrapping_add(exact));
            }
        }
    }
}
