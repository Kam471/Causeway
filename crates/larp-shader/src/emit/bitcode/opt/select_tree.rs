//! Select-tree simplification (`LARP_OPT_SELECT_TREE`, default ON; `0` disables).
//!
//! Strictly 0-ULP value-level SSA rewrites over reachable blocks:
//! - `select(true, a, b) -> a`, `select(false, a, b) -> b`
//! - `select(c, x, x) -> x`
//! - `select(c, true, false) -> c`
//! - `select(c, false, true) -> !c` (or `x` when `c` is `!x`)
//! - `select(c, select(c, a, b), d) -> select(c, a, d)`
//! - `select(c, a, select(c, b, d)) -> select(c, a, d)`
//! - `select(c, select(!c, a, b), d) -> select(c, b, d)`
//! - `select(c, a, select(!c, b, d)) -> select(c, a, b)`

use super::{Bin, Module, Op, V};
use crate::emit::bitcode::passes::switch_default_on;

pub(super) fn select_tree_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| switch_default_on("LARP_OPT_SELECT_TREE"))
}

impl Module {
    /// If `v` is a boolean negation `xor(x, true)` / `xor(true, x)`, returns `x`.
    fn bool_not_operand(&self, v: V) -> Option<V> {
        let V::Inst(i) = v else { return None };
        let Op::Bin(Bin::Xor, a, b) = self.insts[i as usize].op else {
            return None;
        };
        if self.int_k(b) == Some((1, 1)) {
            Some(a)
        } else if self.int_k(a) == Some((1, 1)) {
            Some(b)
        } else {
            None
        }
    }

    /// True if `c1` and `c2` are exact logical negations of one another.
    fn are_negated_bools(&self, c1: V, c2: V) -> bool {
        self.bool_not_operand(c1) == Some(c2) || self.bool_not_operand(c2) == Some(c1)
    }

    /// Simplifies `Op::Select` trees to fixed point across all reachable blocks.
    pub(super) fn simplify_select_trees(&mut self) -> bool {
        if self.blocks.is_empty() {
            return false;
        }
        let mut any_changed = false;
        for _ in 0..8 {
            let tree = self.dominator_tree();
            let mut repl: Vec<Option<V>> = vec![None; self.insts.len()];
            let mut round_changed = false;
            let true_i1 = self.bool(true);

            for &b in &tree.order {
                let body = self.blocks[b].body.clone();
                for i in body {
                    let Op::Select(c, mut t, mut f) = self.insts[i as usize].op else {
                        continue;
                    };
                    if let Some((_, k)) = self.int_k(c) {
                        repl[i as usize] = Some(if k != 0 { t } else { f });
                        round_changed = true;
                        continue;
                    }
                    let mut inner_changed = false;
                    loop {
                        let mut step = false;
                        if let V::Inst(ti) = t
                            && let Op::Select(c2, t2, f2) = self.insts[ti as usize].op
                        {
                            if c2 == c {
                                t = t2;
                                step = true;
                            } else if self.are_negated_bools(c, c2) {
                                t = f2;
                                step = true;
                            }
                        }
                        if let V::Inst(fi) = f
                            && let Op::Select(c2, t2, f2) = self.insts[fi as usize].op
                        {
                            if c2 == c {
                                f = f2;
                                step = true;
                            } else if self.are_negated_bools(c, c2) {
                                f = t2;
                                step = true;
                            }
                        }
                        if !step {
                            break;
                        }
                        inner_changed = true;
                    }
                    if t == f {
                        repl[i as usize] = Some(t);
                        round_changed = true;
                        continue;
                    }
                    let ty = self.insts[i as usize].ty;
                    if self.int_bits(ty) == Some(1) {
                        let tk = self.int_k(t).map(|k| k.1);
                        let fk = self.int_k(f).map(|k| k.1);
                        if tk == Some(1) && fk == Some(0) {
                            repl[i as usize] = Some(c);
                            round_changed = true;
                            continue;
                        }
                        if tk == Some(0) && fk == Some(1) {
                            if let Some(orig) = self.bool_not_operand(c) {
                                repl[i as usize] = Some(orig);
                            } else {
                                self.insts[i as usize].op = Op::Bin(Bin::Xor, c, true_i1);
                            }
                            round_changed = true;
                            continue;
                        }
                    }
                    if inner_changed {
                        self.insts[i as usize].op = Op::Select(c, t, f);
                        round_changed = true;
                    }
                }
            }

            if !round_changed {
                break;
            }
            if repl.iter().any(Option::is_some) {
                super::super::passes::apply_replacements(self, &repl);
            }
            any_changed = true;
        }
        any_changed
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Attr, Bin, Term, pred};
    use super::*;
    use crate::emit::shader::Shader;

    fn test_inputs() -> (Shader, V, V, V, V, V) {
        let mut s = Shader::new(false);
        let b = s.entry;
        let h = s.root_cbv_handle(0);
        let k0 = s.m.i32(0);
        let cb = s.op(b, "cbufferLoadLegacy.i32", Attr::ReadOnly, s.t.cbuf_ret, 59, &[h, k0]);
        let a = s.m.extract(b, cb, 0);
        let bv = s.m.extract(b, cb, 1);
        let c_src = s.m.extract(b, cb, 2);
        let d = s.m.extract(b, cb, 3);
        let cond = s.m.cmp(b, pred::NE, c_src, k0);
        (s, cond, a, bv, c_src, d)
    }

    #[test]
    fn simplifies_identical_and_boolean_selects() {
        let (mut s, c, a, _, _, _) = test_inputs();
        let b = s.entry;
        let t = s.m.bool(true);
        let f = s.m.bool(false);
        let ptr = s.m.global("out", s.t.i32, 3);
        let same = s.m.select(b, c, a, a);
        let id = s.m.select(b, c, t, f);
        let inv = s.m.select(b, c, f, t);
        let double_inv = s.m.select(b, inv, f, t);
        let z_id = s.m.cast(b, super::super::Cast::ZExt, id, s.t.i32);
        let z_inv = s.m.cast(b, super::super::Cast::ZExt, inv, s.t.i32);
        let z_dbl = s.m.cast(b, super::super::Cast::ZExt, double_inv, s.t.i32);
        let sum0 = s.m.bin(b, Bin::Add, same, z_id);
        let sum1 = s.m.bin(b, Bin::Add, z_inv, z_dbl);
        let out = s.m.bin(b, Bin::Add, sum0, sum1);
        s.m.store(b, ptr, out);
        s.m.terminate(b, Term::Ret);

        assert!(s.m.simplify_select_trees());
        assert!(s.m.well_formed().is_ok());
        // `same` -> `a`, `id` -> `c`, `inv` -> `xor(c, true)`, `double_inv` -> `c`.
        let V::Inst(zid) = z_id else { unreachable!() };
        assert!(matches!(s.m.insts[zid as usize].op, Op::Cast(_, v) if v == c));
        let V::Inst(zinv) = z_inv else { unreachable!() };
        let Op::Cast(_, V::Inst(inv_id)) = s.m.insts[zinv as usize].op else { panic!() };
        assert!(matches!(s.m.insts[inv_id as usize].op, Op::Bin(Bin::Xor, x, k) if x == c && s.m.int_k(k) == Some((1, 1))));
        let V::Inst(zdbl) = z_dbl else { unreachable!() };
        assert!(matches!(s.m.insts[zdbl as usize].op, Op::Cast(_, v) if v == c));
        let V::Inst(s0) = sum0 else { unreachable!() };
        assert!(matches!(s.m.insts[s0 as usize].op, Op::Bin(Bin::Add, x, _) if x == a));
    }

    #[test]
    fn simplifies_nested_same_and_negated_condition_selects() {
        let (mut s, c, a, bv, _, d) = test_inputs();
        let b = s.entry;
        let t = s.m.bool(true);
        let not_c = s.m.bin(b, Bin::Xor, c, t);
        let ptr = s.m.global("out", s.t.i32, 3);

        let inner_t = s.m.select(b, c, a, bv);
        let nested_t = s.m.select(b, c, inner_t, d);

        let inner_f = s.m.select(b, c, bv, d);
        let nested_f = s.m.select(b, c, a, inner_f);

        let inner_nt = s.m.select(b, not_c, bv, a);
        let nested_nt = s.m.select(b, c, inner_nt, d);

        let inner_nf = s.m.select(b, not_c, d, bv);
        let nested_nf = s.m.select(b, c, a, inner_nf);

        let s0 = s.m.bin(b, Bin::Add, nested_t, nested_f);
        let s1 = s.m.bin(b, Bin::Add, nested_nt, nested_nf);
        let out = s.m.bin(b, Bin::Add, s0, s1);
        s.m.store(b, ptr, out);
        s.m.terminate(b, Term::Ret);

        assert!(s.m.simplify_select_trees());
        assert!(s.m.well_formed().is_ok());
        for (v, exp_t, exp_f) in [
            (nested_t, a, d),
            (nested_f, a, d),
            (nested_nt, a, d),
            (nested_nf, a, d),
        ] {
            let V::Inst(id) = v else { unreachable!() };
            assert!(
                matches!(s.m.insts[id as usize].op, Op::Select(cc, tt, ff) if cc == c && tt == exp_t && ff == exp_f),
                "unexpected select rewrite for {v:?}: {:?}",
                s.m.insts[id as usize].op
            );
        }
    }

    #[test]
    fn simplifies_constant_condition_selects() {
        let (mut s, _, a, bv, _, _) = test_inputs();
        let b = s.entry;
        let t = s.m.bool(true);
        let f = s.m.bool(false);
        let ptr = s.m.global("out", s.t.i32, 3);
        let st = s.m.select(b, t, a, bv);
        let sf = s.m.select(b, f, a, bv);
        let sum = s.m.bin(b, Bin::Add, st, sf);
        s.m.store(b, ptr, sum);
        s.m.terminate(b, Term::Ret);

        assert!(s.m.simplify_select_trees());
        let V::Inst(sid) = sum else { unreachable!() };
        assert!(matches!(s.m.insts[sid as usize].op, Op::Bin(Bin::Add, x, y) if x == a && y == bv));
    }
}
