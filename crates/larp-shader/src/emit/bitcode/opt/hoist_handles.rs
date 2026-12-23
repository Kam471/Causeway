//! Loop-invariant descriptor heap handle hoisting
//! (`LARP_OPT_HOIST_HANDLES`, default ON; `0` disables).
//!
//! Hoists pure loop-invariant `dx.op.createHandleFromHeap` and
//! `dx.op.annotateHandle` calls out of single-entry natural loops into their
//! preheader when:
//! - The call sits on the unconditional single-pred/single-succ entry chain
//!   from the loop header before any barrier, discard, or whole-memory write
//!   (so the active wave mask at the preheader equals the active wave mask at
//!   the call site — exact wave uniformity safety).
//! - All operands are constant or defined outside the loop and dominate the
//!   preheader.

use super::{
    Effect, FxHashMap, Module, NaturalLoop, Op, Term, V, WriteKind, dominates, successors,
    write_kind,
};
use crate::emit::bitcode::passes::switch_default_on;

pub(super) fn hoist_handles_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| switch_default_on("LARP_OPT_HOIST_HANDLES"))
}

pub(super) fn is_heap_handle_op(name: &str) -> bool {
    matches!(
        name,
        "dx.op.createHandleFromHeap" | "dx.op.annotateHandle"
    )
}

impl Module {
    /// Hoists pure loop-invariant `dx.op.createHandleFromHeap` and
    /// `dx.op.annotateHandle` calls out of single-entry natural loops into
    /// their preheader.
    pub(super) fn hoist_heap_handles(&mut self) -> bool {
        if self.blocks.len() < 2 {
            return false;
        }
        let has_handle_fn = self
            .funcs
            .iter()
            .any(|f| is_heap_handle_op(f.name.as_str()));
        if !has_handle_fn {
            return false;
        }
        let effects = self.effects();
        let mut tree = self.dominator_tree();
        let mut latches_by_header: FxHashMap<usize, Vec<usize>> = FxHashMap::default();
        for &b in &tree.order {
            for &s in successors(self.blocks[b].term).iter() {
                if dominates(&tree.idom, s, b) {
                    latches_by_header.entry(s).or_default().push(b);
                }
            }
        }
        if latches_by_header.is_empty() {
            return false;
        }
        let n_blocks = self.blocks.len();
        let mut loops: Vec<NaturalLoop> = Vec::with_capacity(latches_by_header.len());
        for (header, latches) in latches_by_header {
            if header == 0 {
                continue;
            }
            let mut in_loop = vec![false; n_blocks];
            in_loop[header] = true;
            let mut work = Vec::new();
            for latch in latches {
                if !in_loop[latch] {
                    in_loop[latch] = true;
                    work.push(latch);
                }
            }
            while let Some(b) = work.pop() {
                for &p in &tree.preds[b] {
                    if !in_loop[p] {
                        in_loop[p] = true;
                        work.push(p);
                    }
                }
            }
            let size = in_loop.iter().filter(|&&x| x).count();
            loops.push(NaturalLoop {
                header,
                in_loop,
                size,
            });
        }
        loops.sort_by_key(|l| (l.size, l.header));

        let mut def_block = vec![usize::MAX; self.insts.len()];
        for &b in &tree.order {
            for &i in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                def_block[i as usize] = b;
            }
        }

        let mut any_changed = false;
        for idx in 0..loops.len() {
            let header = loops[idx].header;
            let outside_preds: Vec<usize> = tree.preds[header]
                .iter()
                .copied()
                .filter(|&p| !loops[idx].in_loop[p])
                .collect();
            if outside_preds.len() != 1 {
                continue;
            }
            let entry_pred = outside_preds[0];
            let mut preheader = match self.blocks[entry_pred].term {
                Some(Term::Br(t)) if t == header => Some(entry_pred),
                Some(Term::CondBr(_, t, f)) if (t == header) != (f == header) => None,
                _ => continue,
            };

            let mut guaranteed_blocks = vec![false; self.blocks.len()];
            let mut cur = header;
            loop {
                if guaranteed_blocks[cur] {
                    break;
                }
                guaranteed_blocks[cur] = true;
                let has_stop = self.blocks[cur].body.iter().any(|&inst_id| {
                    matches!(self.insts[inst_id as usize].op, Op::Call(f, _)
                        if effects[f as usize] == Effect::Writes
                            && matches!(
                                write_kind(&self.funcs[f as usize]),
                                WriteKind::All | WriteKind::Barrier
                            ))
                });
                if has_stop {
                    break;
                }
                match self.blocks[cur].term {
                    Some(Term::Br(next))
                        if loops[idx].in_loop[next]
                            && next != header
                            && tree.preds[next].len() == 1
                            && tree.preds[next][0] == cur =>
                    {
                        cur = next;
                    }
                    _ => break,
                }
            }
            let loop_blocks: Vec<usize> = tree
                .order
                .iter()
                .copied()
                .filter(|&b| loops[idx].in_loop[b] && guaranteed_blocks[b])
                .collect();

            loop {
                let mut round_changed = false;
                for &b in &loop_blocks {
                    let mut guaranteed = true;
                    let body = std::mem::take(&mut self.blocks[b].body);
                    let mut kept = Vec::with_capacity(body.len());
                    for i in body {
                        if let Op::Call(f, _) = self.insts[i as usize].op
                            && effects[f as usize] == Effect::Writes
                            && matches!(
                                write_kind(&self.funcs[f as usize]),
                                WriteKind::All | WriteKind::Barrier
                            )
                        {
                            guaranteed = false;
                        }
                        let eligible = guaranteed
                            && self.class(&effects, i) == Effect::Pure
                            && match &self.insts[i as usize].op {
                                Op::Call(f, args) => match self.funcs[*f as usize].name.as_str() {
                                    "dx.op.createHandleFromHeap" => {
                                        args.len() >= 4
                                            && self.int_k(args[2]).is_some()
                                            && self.int_k(args[3]).is_some()
                                    }
                                    "dx.op.annotateHandle" => {
                                        args.len() >= 3 && matches!(args[2], V::Const(_))
                                    }
                                    _ => false,
                                },
                                _ => false,
                            };
                        let dom_target = preheader.unwrap_or(entry_pred);
                        if eligible
                            && self.operands_invariant(
                                i,
                                &loops[idx].in_loop,
                                &def_block,
                                &tree.idom,
                                dom_target,
                            )
                        {
                            let ph = match preheader {
                                Some(ph) => ph,
                                None => {
                                    let ph = self.split_preheader(
                                        entry_pred,
                                        header,
                                        &mut tree,
                                        &mut loops,
                                        idx,
                                    );
                                    preheader = Some(ph);
                                    ph
                                }
                            };
                            self.blocks[ph].body.push(i);
                            def_block[i as usize] = ph;
                            round_changed = true;
                            any_changed = true;
                        } else {
                            kept.push(i);
                        }
                    }
                    self.blocks[b].body = kept;
                }
                if !round_changed {
                    break;
                }
            }
        }
        any_changed
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Attr, Bin, Const, pred};
    use super::*;
    use crate::emit::shader::Shader;

    fn res_props(s: &mut Shader) -> V {
        let i32t = s.t.i32;
        let k11 = s.m.i32(11);
        let k0 = s.m.i32(0);
        let props_ty = s.m.struct_ty(Some("dx.types.ResProps"), vec![i32t, i32t]);
        let fields = match (k11, k0) {
            (V::Const(a), V::Const(b)) => vec![a, b],
            _ => unreachable!(),
        };
        s.m.const_val(props_ty, Const::Aggregate(fields))
    }

    #[test]
    fn hoists_invariant_heap_and_annotate_handles_to_preheader() {
        let mut s = Shader::new(false);
        let pre = s.entry;
        let hdr = s.m.new_block();
        let exit = s.m.new_block();

        let k0 = s.m.i32(0);
        let k1 = s.m.i32(1);
        let k4 = s.m.i32(4);
        let k7 = s.m.i32(7);
        let f_false = s.m.bool(false);
        let props = res_props(&mut s);
        s.m.terminate(pre, Term::Br(hdr));

        let i = s.m.phi(hdr, s.t.i32);
        let h_raw = s.op(
            hdr,
            "createHandleFromHeap",
            Attr::ReadNone,
            s.t.handle,
            66,
            &[k7, f_false, f_false],
        );
        let h_ann = s.op(
            hdr,
            "annotateHandle",
            Attr::ReadNone,
            s.t.handle,
            216,
            &[h_raw, props],
        );
        let undef = s.m.undef(s.t.i32);
        let m1 = s.m.i8(1);
        let a4 = s.m.i32(4);
        let ld = s.op(
            hdr,
            "rawBufferLoad.i32",
            Attr::ReadOnly,
            s.t.res_ret,
            139,
            &[h_ann, i, undef, m1, a4],
        );
        let v = s.m.extract(hdr, ld, 0);
        let next_i = s.m.bin(hdr, Bin::Add, i, k1);
        s.m.set_phi(i, vec![(k0, pre), (next_i, hdr)]);
        let done = s.m.cmp(hdr, pred::EQ, next_i, k4);
        s.m.terminate(hdr, Term::CondBr(done, exit, hdr));

        let ptr = s.m.global("out", s.t.i32, 3);
        s.m.store(exit, ptr, v);
        s.m.terminate(exit, Term::Ret);

        let V::Inst(raw_id) = h_raw else { unreachable!() };
        let V::Inst(ann_id) = h_ann else { unreachable!() };
        assert!(s.m.hoist_heap_handles());
        assert!(s.m.well_formed().is_ok());
        assert!(s.m.blocks[pre].body.contains(&raw_id));
        assert!(s.m.blocks[pre].body.contains(&ann_id));
        assert!(!s.m.blocks[hdr].body.contains(&raw_id));
        assert!(!s.m.blocks[hdr].body.contains(&ann_id));
    }

    #[test]
    fn keeps_loop_varying_or_post_barrier_heap_handles_in_loop() {
        let mut s = Shader::new(false);
        let pre = s.entry;
        let hdr = s.m.new_block();
        let exit = s.m.new_block();

        let k0 = s.m.i32(0);
        let k1 = s.m.i32(1);
        let k4 = s.m.i32(4);
        let k7 = s.m.i32(7);
        let k9 = s.m.i32(9);
        let f_false = s.m.bool(false);
        s.m.terminate(pre, Term::Br(hdr));

        let i = s.m.phi(hdr, s.t.i32);
        let h_var = s.op(
            hdr,
            "createHandleFromHeap",
            Attr::ReadNone,
            s.t.handle,
            66,
            &[i, f_false, f_false],
        );
        s.op(hdr, "barrier", Attr::NoUnwind, s.t.void, 80, &[k9]);
        let h_post = s.op(
            hdr,
            "createHandleFromHeap",
            Attr::ReadNone,
            s.t.handle,
            66,
            &[k7, f_false, f_false],
        );
        let next_i = s.m.bin(hdr, Bin::Add, i, k1);
        s.m.set_phi(i, vec![(k0, pre), (next_i, hdr)]);
        let done = s.m.cmp(hdr, pred::EQ, next_i, k4);
        s.m.terminate(hdr, Term::CondBr(done, exit, hdr));
        s.m.terminate(exit, Term::Ret);

        let V::Inst(var_id) = h_var else { unreachable!() };
        let V::Inst(post_id) = h_post else { unreachable!() };
        assert!(!s.m.hoist_heap_handles());
        assert!(s.m.blocks[hdr].body.contains(&var_id));
        assert!(s.m.blocks[hdr].body.contains(&post_id));
        let _ = (h_var, h_post);
    }
}
