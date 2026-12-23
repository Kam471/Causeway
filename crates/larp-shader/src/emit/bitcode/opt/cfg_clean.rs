//! Pure, side-effect-free diamond CFG folding and linear block merging
//! (`LARP_OPT_CFG_CLEAN`, default ON; `0` disables).
//!
//! Strictly 0-ULP and control-flow safe:
//! - `fold_simple_diamonds` folds a closed or open diamond
//!   `head -> {then_b, else_b} -> join` into `select`s in `head` ONLY when
//!   both arms have `head` as their sole predecessor, have no PHIs, stay small
//!   (`<= 16` instructions combined), and contain exclusively pure,
//!   non-trapping, speculatable value instructions (never barriers, atomics,
//!   stores, loads, discards, wave/quad ops, descriptor handles, or DXIL
//!   derivatives 83..=86).
//! - `merge_linear_blocks` coalesces `a -> b` when `a` branches
//!   unconditionally to `b` and `a` is `b`'s sole predecessor, rewriting
//!   successor PHI incoming labels from `b` to `a`.

use super::{Effect, Module, Op, Term, TypeDef, V, for_each_operand, successors};
use crate::emit::bitcode::passes::switch_default_on;

/// Maximum combined instruction count of both diamond arms eligible for
/// speculative if-conversion into `select`s.
const MAX_DIAMOND_INSTS: usize = 16;

pub(super) fn cfg_clean_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| switch_default_on("LARP_OPT_CFG_CLEAN"))
}

impl Module {
    /// Whether `ty` is a scalar/handle/pointer type legal as an LLVM/DXIL
    /// `select` result.
    fn can_select_ty(&self, ty: super::Ty) -> bool {
        match &self.types[ty.0 as usize] {
            TypeDef::Int(_) | TypeDef::Float | TypeDef::Double | TypeDef::Ptr(_) => true,
            TypeDef::Struct(Some(name), _) => name == "dx.types.Handle",
            _ => false,
        }
    }

    /// True if instruction `i` is safe to execute unconditionally in a diamond
    /// head when flattening a diamond arm: pure, non-trapping, speculatable,
    /// and never a load, barrier, atomic, store, discard, wave/quad op, or
    /// screen-space derivative (83..=86).
    fn is_diamond_safe(&self, effects: &[Effect], i: u32) -> bool {
        if self.class(effects, i) != Effect::Pure {
            return false;
        }
        match &self.insts[i as usize].op {
            Op::Load(_) | Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) | Op::Phi(_) => {
                false
            }
            Op::Call(f, args) => {
                if self.is_derivative_call(*f, args) {
                    return false;
                }
                self.can_hoist(effects, i, false)
            }
            _ => self.can_hoist(effects, i, false),
        }
    }

    /// Runs `fold_simple_diamonds` and `merge_linear_blocks` to fixed point
    /// (bounded to prevent pathological churn).
    pub(super) fn cfg_clean(&mut self) -> bool {
        if self.blocks.len() < 2 {
            return false;
        }
        let mut any_changed = false;
        for _ in 0..8 {
            let mut changed = self.fold_simple_diamonds();
            changed |= self.merge_linear_blocks();
            if !changed {
                break;
            }
            any_changed = true;
        }
        any_changed
    }

    /// Folds trivial pure side-effect-free diamond CFGs into `select`s.
    pub(super) fn fold_simple_diamonds(&mut self) -> bool {
        if self.blocks.len() < 4 {
            return false;
        }
        let effects = self.effects();
        let mut any_changed = false;

        loop {
            let tree = self.dominator_tree();
            let n = self.blocks.len();
            let mut dirty = vec![false; n];
            let mut repl: Vec<Option<V>> = vec![None; self.insts.len()];
            let mut folded_any = false;

            // Precompute uses of instructions defined in candidate arm blocks
            // only if we actually encounter an open diamond (`preds[join] > 2`).
            let mut use_locs: Option<Vec<Vec<(usize, bool, Option<usize>)>>> = None;

            for &head in &tree.order {
                if dirty[head] {
                    continue;
                }
                let Some(Term::CondBr(cond, then_b, else_b)) = self.blocks[head].term else {
                    continue;
                };
                if then_b == else_b
                    || then_b == 0
                    || else_b == 0
                    || then_b == head
                    || else_b == head
                    || dirty[then_b]
                    || dirty[else_b]
                {
                    continue;
                }
                if tree.preds[then_b].len() != 1
                    || tree.preds[then_b][0] != head
                    || tree.preds[else_b].len() != 1
                    || tree.preds[else_b][0] != head
                {
                    continue;
                }
                if !self.blocks[then_b].phis.is_empty() || !self.blocks[else_b].phis.is_empty() {
                    continue;
                }
                let (Some(Term::Br(join_t)), Some(Term::Br(join_e))) =
                    (self.blocks[then_b].term, self.blocks[else_b].term)
                else {
                    continue;
                };
                if join_t != join_e {
                    continue;
                }
                let join = join_t;
                if join == head || join == then_b || join == else_b || dirty[join] {
                    continue;
                }
                let arm_insts = self.blocks[then_b].body.len() + self.blocks[else_b].body.len();
                if arm_insts > MAX_DIAMOND_INSTS {
                    continue;
                }
                let arms_safe = self.blocks[then_b]
                    .body
                    .iter()
                    .chain(&self.blocks[else_b].body)
                    .all(|&i| self.is_diamond_safe(&effects, i));
                if !arms_safe {
                    continue;
                }

                let closed_diamond = tree.preds[join].len() == 2
                    && tree.preds[join].contains(&then_b)
                    && tree.preds[join].contains(&else_b);

                // For open diamonds (`join` has other predecessors besides
                // `then_b` / `else_b`), ensure arm defs are ONLY consumed by
                // their own arm or by the matching incoming edge of `join`'s PHIs.
                if !closed_diamond && (then_b < n && else_b < n) {
                    if tree.preds[join].contains(&head) {
                        continue;
                    }
                    let locs = use_locs.get_or_insert_with(|| {
                        let mut v = vec![Vec::new(); self.insts.len()];
                        for &b in &tree.order {
                            for &p in &self.blocks[b].phis {
                                if let Op::Phi(inc) = &self.insts[p as usize].op {
                                    for &(val, from) in inc {
                                        if let V::Inst(id) = val {
                                            v[id as usize].push((b, true, Some(from)));
                                        }
                                    }
                                }
                            }
                            for &i in &self.blocks[b].body {
                                for_each_operand(&self.insts[i as usize].op, |val| {
                                    if let V::Inst(id) = val {
                                        v[id as usize].push((b, false, None));
                                    }
                                });
                            }
                            if let Some(Term::CondBr(V::Inst(id), ..)) = self.blocks[b].term {
                                v[id as usize].push((b, false, None));
                            }
                        }
                        v
                    });
                    let arm_ok = |arm: usize| {
                        self.blocks[arm].body.iter().all(|&def_id| {
                            locs.get(def_id as usize).is_some_and(|uses| {
                                uses.iter().all(|&(ub, is_phi, from)| {
                                    ub == arm || (ub == join && is_phi && from == Some(arm))
                                })
                            })
                        })
                    };
                    if !arm_ok(then_b) || !arm_ok(else_b) {
                        continue;
                    }
                }

                // Validate join PHIs: every PHI must carry exactly one edge from
                // `then_b` and one edge from `else_b`, and have a legal `select`
                // type whenever the two arm values differ.
                let mut phi_pairs: Vec<(u32, V, V)> = Vec::with_capacity(self.blocks[join].phis.len());
                let mut phis_ok = true;
                for &p in &self.blocks[join].phis {
                    let Op::Phi(inc) = &self.insts[p as usize].op else {
                        phis_ok = false;
                        break;
                    };
                    let mut vt = None;
                    let mut ve = None;
                    for &(val, from) in inc {
                        if from == then_b {
                            if vt.is_some() {
                                phis_ok = false;
                                break;
                            }
                            vt = Some(val);
                        } else if from == else_b {
                            if ve.is_some() {
                                phis_ok = false;
                                break;
                            }
                            ve = Some(val);
                        }
                    }
                    let (Some(vt), Some(ve)) = (vt, ve) else {
                        phis_ok = false;
                        break;
                    };
                    let ty = self.insts[p as usize].ty;
                    if vt != ve && !self.can_select_ty(ty) {
                        phis_ok = false;
                        break;
                    }
                    phi_pairs.push((p, vt, ve));
                }
                if !phis_ok {
                    continue;
                }

                // Hoist both pure arm bodies into `head` before creating selects.
                let then_body = std::mem::take(&mut self.blocks[then_b].body);
                let else_body = std::mem::take(&mut self.blocks[else_b].body);
                self.blocks[head].body.extend(then_body);
                self.blocks[head].body.extend(else_body);
                self.blocks[then_b].term = None;
                self.blocks[else_b].term = None;
                self.blocks[head].term = Some(Term::Br(join));

                for (p, vt, ve) in phi_pairs {
                    let merged = if vt == ve {
                        vt
                    } else {
                        let sel = self.select(head, cond, vt, ve);
                        if let V::Inst(sid) = sel
                            && sid as usize >= repl.len()
                        {
                            repl.resize(sid as usize + 1, None);
                        }
                        sel
                    };
                    if closed_diamond {
                        repl[p as usize] = Some(merged);
                    } else if let Op::Phi(inc) = &mut self.insts[p as usize].op {
                        inc.retain(|&(_, from)| from != then_b && from != else_b);
                        inc.push((merged, head));
                    }
                }
                if closed_diamond {
                    let removed: Vec<u32> = self.blocks[join].phis.clone();
                    self.blocks[join].phis.retain(|&p| repl[p as usize].is_none());
                    let _ = removed;
                }

                dirty[head] = true;
                dirty[then_b] = true;
                dirty[else_b] = true;
                dirty[join] = true;
                folded_any = true;
            }

            if !folded_any {
                break;
            }
            if repl.iter().any(Option::is_some) {
                super::super::passes::apply_replacements(self, &repl);
            }
            any_changed = true;
        }
        any_changed
    }

    /// Merges linear single-predecessor block chains `a -> b` into `a`.
    pub(super) fn merge_linear_blocks(&mut self) -> bool {
        if self.blocks.len() < 2 {
            return false;
        }
        let mut any_changed = false;
        loop {
            let tree = self.dominator_tree();
            let n = self.blocks.len();
            let mut dirty = vec![false; n];
            let mut repl: Vec<Option<V>> = vec![None; self.insts.len()];
            let mut merged_any = false;

            for &a in &tree.order {
                if dirty[a] {
                    continue;
                }
                let Some(Term::Br(b)) = self.blocks[a].term else {
                    continue;
                };
                if b == 0 || b == a || dirty[b] {
                    continue;
                }
                if tree.preds[b].len() != 1 || tree.preds[b][0] != a {
                    continue;
                }
                let Some(b_term) = self.blocks[b].term else {
                    continue;
                };
                let succs = successors(Some(b_term));
                if succs.iter().any(|&s| dirty[s]) {
                    continue;
                }
                // Verify any PHIs in `b` are trivial single-edge PHIs from `a`
                // with no intra-block self/cycle dependency.
                let b_phis = &self.blocks[b].phis;
                let mut phis_ok = true;
                let mut trivial = Vec::with_capacity(b_phis.len());
                for &p in b_phis {
                    let Op::Phi(inc) = &self.insts[p as usize].op else {
                        phis_ok = false;
                        break;
                    };
                    if inc.len() != 1 || inc[0].1 != a {
                        phis_ok = false;
                        break;
                    }
                    let v = inc[0].0;
                    if matches!(v, V::Inst(id) if b_phis.contains(&id)) {
                        phis_ok = false;
                        break;
                    }
                    trivial.push((p, v));
                }
                if !phis_ok {
                    continue;
                }

                for (p, v) in trivial {
                    repl[p as usize] = Some(v);
                }
                self.blocks[b].phis.clear();
                let b_body = std::mem::take(&mut self.blocks[b].body);
                self.blocks[a].body.extend(b_body);
                self.blocks[a].term = Some(b_term);
                self.blocks[b].term = None;

                // Rewrite successor PHI incoming labels from `b` to `a`.
                for &s in succs.iter() {
                    let s_phis = self.blocks[s].phis.clone();
                    for p in s_phis {
                        if let Op::Phi(inc) = &mut self.insts[p as usize].op {
                            for (_, from) in inc {
                                if *from == b {
                                    *from = a;
                                }
                            }
                        }
                    }
                    dirty[s] = true;
                }
                dirty[a] = true;
                dirty[b] = true;
                merged_any = true;
            }

            if !merged_any {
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
    use super::super::{Attr, Bin, Cast, pred};
    use super::*;
    use crate::emit::shader::Shader;

    #[test]
    fn fold_simple_diamond_converts_pure_arms_to_select() {
        let mut s = Shader::new(false);
        let head = s.entry;
        let then_b = s.m.new_block();
        let else_b = s.m.new_block();
        let join = s.m.new_block();

        let h = s.root_cbv_handle(0);
        let k0 = s.m.i32(0);
        let k1 = s.m.i32(1);
        let k2 = s.m.i32(2);
        let cb = s.op(head, "cbufferLoadLegacy.i32", Attr::ReadOnly, s.t.cbuf_ret, 59, &[h, k0]);
        let x = s.m.extract(head, cb, 0);
        let cond = s.m.cmp(head, pred::NE, x, k0);
        s.m.terminate(head, Term::CondBr(cond, then_b, else_b));

        let vt = s.m.bin(then_b, Bin::Add, x, k1);
        s.m.terminate(then_b, Term::Br(join));

        let ve = s.m.bin(else_b, Bin::Add, x, k2);
        s.m.terminate(else_b, Term::Br(join));

        let phi = s.m.phi(join, s.t.i32);
        s.m.set_phi(phi, vec![(vt, then_b), (ve, else_b)]);
        let out = s.m.global("out", s.t.i32, 3);
        s.m.store(join, out, phi);
        s.m.terminate(join, Term::Ret);

        assert!(s.m.cfg_clean());
        assert!(s.m.well_formed().is_ok());
        // Diamond and linear tail merge into entry.
        assert!(matches!(s.m.blocks[head].term, Some(Term::Ret)));
        assert!(
            s.m.blocks[head]
                .body
                .iter()
                .any(|&i| matches!(s.m.insts[i as usize].op, Op::Select(c, a, b) if c == cond && a == vt && b == ve))
        );
    }

    #[test]
    fn fold_simple_diamond_skips_barriers_stores_atomics_discards_and_derivatives() {
        for kind in ["barrier", "store", "atomic", "discard", "deriv"] {
            let mut s = Shader::new(false);
            let head = s.entry;
            let then_b = s.m.new_block();
            let else_b = s.m.new_block();
            let join = s.m.new_block();

            let h = s.root_cbv_handle(0);
            let k0 = s.m.i32(0);
            let k1 = s.m.i32(1);
            let cb = s.op(head, "cbufferLoadLegacy.i32", Attr::ReadOnly, s.t.cbuf_ret, 59, &[h, k0]);
            let x = s.m.extract(head, cb, 0);
            let xf = s.m.cast(head, Cast::Bitcast, x, s.t.f32);
            let cond = s.m.cmp(head, pred::NE, x, k0);
            let ptr = s.m.global("lds", s.t.i32, 3);
            s.m.terminate(head, Term::CondBr(cond, then_b, else_b));

            let vt = match kind {
                "barrier" => {
                    let k9 = s.m.i32(9);
                    s.op(then_b, "barrier", Attr::NoUnwind, s.t.void, 80, &[k9]);
                    s.m.bin(then_b, Bin::Add, x, k1)
                }
                "store" => {
                    s.m.store(then_b, ptr, x);
                    s.m.bin(then_b, Bin::Add, x, k1)
                }
                "atomic" => {
                    s.m.atomic_rmw(then_b, 1, ptr, k1);
                    s.m.bin(then_b, Bin::Add, x, k1)
                }
                "discard" => {
                    s.op(then_b, "discard", Attr::NoUnwind, s.t.void, 82, &[cond]);
                    s.m.bin(then_b, Bin::Add, x, k1)
                }
                "deriv" => {
                    let d = s.op(then_b, "unary.f32", Attr::ReadNone, s.t.f32, 83, &[xf]);
                    s.m.cast(then_b, Cast::Bitcast, d, s.t.i32)
                }
                _ => unreachable!(),
            };
            s.m.terminate(then_b, Term::Br(join));

            let ve = s.m.bin(else_b, Bin::Xor, x, k1);
            s.m.terminate(else_b, Term::Br(join));

            let phi = s.m.phi(join, s.t.i32);
            s.m.set_phi(phi, vec![(vt, then_b), (ve, else_b)]);
            s.m.store(join, ptr, phi);
            s.m.terminate(join, Term::Ret);

            assert!(!s.m.cfg_clean(), "diamond containing {kind} must NOT be folded");
            assert!(matches!(s.m.blocks[head].term, Some(Term::CondBr(..))));
        }
    }

    #[test]
    fn merge_linear_blocks_rewrites_successor_phi_labels() {
        let mut s = Shader::new(false);
        let a = s.entry;
        let b = s.m.new_block();
        let c = s.m.new_block();
        let d = s.m.new_block();
        let h = s.root_cbv_handle(0);
        let k0 = s.m.i32(0);
        let k1 = s.m.i32(1);
        let k2 = s.m.i32(2);
        let cb = s.op(a, "cbufferLoadLegacy.i32", Attr::ReadOnly, s.t.cbuf_ret, 59, &[h, k0]);
        let x = s.m.extract(a, cb, 0);
        let cond = s.m.cmp(a, pred::NE, x, k0);
        s.m.terminate(a, Term::CondBr(cond, b, d));

        let b_mid = s.m.new_block();
        s.m.terminate(b, Term::Br(b_mid));
        let vb = s.m.bin(b_mid, Bin::Add, x, k1);
        s.m.terminate(b_mid, Term::Br(c));

        let vd = s.m.bin(d, Bin::Add, x, k2);
        s.m.terminate(d, Term::Br(c));

        let phi = s.m.phi(c, s.t.i32);
        s.m.set_phi(phi, vec![(vb, b_mid), (vd, d)]);
        let ptr = s.m.global("out", s.t.i32, 3);
        s.m.store(c, ptr, phi);
        s.m.terminate(c, Term::Ret);

        assert!(s.m.merge_linear_blocks());
        assert!(s.m.well_formed().is_ok());
        assert!(matches!(s.m.blocks[b].term, Some(Term::Br(target)) if target == c));
        let Op::Phi(inc) = &s.m.insts[match phi { V::Inst(i) => i as usize, _ => unreachable!() }].op else {
            panic!("phi expected");
        };
        assert!(inc.contains(&(vb, b)));
        assert!(!inc.iter().any(|&(_, from)| from == b_mid));
    }

    #[test]
    fn fold_open_diamond_preserves_other_predecessor_phi_edge() {
        let mut s = Shader::new(false);
        let entry = s.entry;
        let head = s.m.new_block();
        let then_b = s.m.new_block();
        let else_b = s.m.new_block();
        let join = s.m.new_block();

        let h = s.root_cbv_handle(0);
        let k0 = s.m.i32(0);
        let k1 = s.m.i32(1);
        let k2 = s.m.i32(2);
        let k3 = s.m.i32(3);
        let cb = s.op(entry, "cbufferLoadLegacy.i32", Attr::ReadOnly, s.t.cbuf_ret, 59, &[h, k0]);
        let x = s.m.extract(entry, cb, 0);
        let c0 = s.m.cmp(entry, pred::NE, x, k0);
        s.m.terminate(entry, Term::CondBr(c0, head, join));

        let c1 = s.m.cmp(head, pred::NE, x, k1);
        s.m.terminate(head, Term::CondBr(c1, then_b, else_b));

        let vt = s.m.bin(then_b, Bin::Add, x, k2);
        s.m.terminate(then_b, Term::Br(join));

        let ve = s.m.bin(else_b, Bin::Add, x, k3);
        s.m.terminate(else_b, Term::Br(join));

        let phi = s.m.phi(join, s.t.i32);
        s.m.set_phi(phi, vec![(x, entry), (vt, then_b), (ve, else_b)]);
        let ptr = s.m.global("out", s.t.i32, 3);
        s.m.store(join, ptr, phi);
        s.m.terminate(join, Term::Ret);

        assert!(s.m.fold_simple_diamonds());
        assert!(s.m.well_formed().is_ok());
        assert!(matches!(s.m.blocks[head].term, Some(Term::Br(t)) if t == join));
        let V::Inst(pid) = phi else { unreachable!() };
        let Op::Phi(inc) = &s.m.insts[pid as usize].op else { panic!("phi expected") };
        assert_eq!(inc.len(), 2);
        assert!(inc.contains(&(x, entry)));
        assert!(inc.iter().any(|&(_, from)| from == head));
    }
}
