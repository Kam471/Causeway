//! Zero-ALU constant-bank `cbufferLoadLegacy` and single-op constant-offset
//! integer rematerialization across high-pressure (`>= 120r`) blocks.
//!
//! Strictly bit-exact (`0` ULP):
//! - Class 1 clones only invocation-immutable host constant-bank
//!   `dx.op.cbufferLoadLegacy.*` (`ResBind` class == CBV `2` AND `space == 0`
//!   (`cb0` root constants) or `space == 3` (host flat descriptor table),
//!   never writable/volatile guest `space 1`/`space 2` buffers) together with
//!   its `Op::Extract` lanes right before the first use in each distant target block.
//! - Class 2 clones single-op integer `Bin(Add|Sub|Or|And|Shl|LShr, base, const)`
//!   only when `base` is already live through the use position in `use_b`
//!   (never extends `base`'s live range) and the original instruction has no
//!   PHI-edge uses (never overlaps a PHI-kept copy).
//! - Both classes reject any `use_b` reachable from itself without revisiting
//!   `def_b` (blocks both deeper natural loops and irreducible multi-entry cycles).

use std::collections::{BTreeMap, BTreeSet, HashSet};

use super::pressure::{HALF_REG, Pressure, natural_loops};
use super::*;

const CLIFF_THRESHOLD: usize = 120 * HALF_REG;

pub(super) fn is_immutable_host_cbv_handle(m: &Module, mut v: V) -> bool {
    let mut hops = 0usize;
    while let V::Inst(id) = v {
        if hops >= 4 {
            return false;
        }
        hops += 1;
        match &m.insts[id as usize].op {
            Op::Call(f, args) => match m.funcs[*f as usize].name.as_str() {
                "dx.op.annotateHandle" => {
                    let Some(&inner) = args.get(1) else {
                        return false;
                    };
                    v = inner;
                }
                "dx.op.createHandleFromBinding" => {
                    let Some(&V::Const(c)) = args.get(1) else {
                        return false;
                    };
                    let Const::Aggregate(fields) = &m.consts[c as usize].1 else {
                        return false;
                    };
                    // ResBind fields: [lower, upper, space, class].
                    // Class 2 == CBV; restrict strictly to invocation-immutable host spaces:
                    // space 0 (`cb0` root user data) and space 3 (host flat descriptor table).
                    let is_cbv = fields
                        .get(3)
                        .and_then(|&fc| m.int_k(V::Const(fc)))
                        .is_some_and(|(_, cls)| cls == 2);
                    let is_host_const_space = fields
                        .get(2)
                        .and_then(|&fc| m.int_k(V::Const(fc)))
                        .is_some_and(|(_, sp)| sp == 0 || sp == 3);
                    return is_cbv && is_host_const_space;
                }
                _ => return false,
            },
            _ => return false,
        }
    }
    false
}

fn is_remat_cbv_load(m: &Module, id: u32) -> Option<u32> {
    let Op::Call(f, args) = &m.insts[id as usize].op else {
        return None;
    };
    if !m.funcs[*f as usize]
        .name
        .starts_with("dx.op.cbufferLoadLegacy.")
    {
        return None;
    }
    if args.len() < 3 || m.int_k(args[2]).is_none() {
        return None;
    }
    let V::Inst(h_id) = args[1] else {
        return None;
    };
    if !is_immutable_host_cbv_handle(m, V::Inst(h_id)) {
        return None;
    }
    Some(h_id)
}

fn is_single_op_const_offset(m: &Module, id: u32) -> Option<u32> {
    let inst = &m.insts[id as usize];
    m.int_bits(inst.ty)?;
    let Op::Bin(op, a, b) = &inst.op else {
        return None;
    };
    match (op, a, b) {
        (
            Bin::Add | Bin::Sub | Bin::Or | Bin::And | Bin::Shl | Bin::LShr,
            V::Inst(base),
            V::Const(_),
        ) => Some(*base),
        (Bin::Add | Bin::Or | Bin::And, V::Const(_), V::Inst(base)) => Some(*base),
        _ => None,
    }
}

fn dominates(idom: &[usize], a: usize, mut b: usize) -> bool {
    let mut steps = 0usize;
    let n = idom.len();
    while b < n && steps <= n {
        if b == a {
            return true;
        }
        let next = idom[b];
        if next == b || next == usize::MAX {
            break;
        }
        b = next;
        steps += 1;
    }
    false
}

/// Returns `true` if `use_b` can reach itself again along CFG edges without
/// revisiting `def_b` (blocks both deeper natural loops and irreducible cycles).
pub(super) fn can_revisit_without(m: &Module, use_b: usize, def_b: usize) -> bool {
    let n = m.blocks.len();
    let mut seen = vec![false; n];
    let mut stack = Vec::new();
    for &s in successors(m.blocks[use_b].term).iter() {
        if s == use_b {
            return true;
        }
        if s != def_b && !seen[s] {
            seen[s] = true;
            stack.push(s);
        }
    }
    while let Some(cur) = stack.pop() {
        for &s in successors(m.blocks[cur].term).iter() {
            if s == use_b {
                return true;
            }
            if s != def_b && !seen[s] {
                seen[s] = true;
                stack.push(s);
            }
        }
    }
    false
}

impl Module {
    pub(super) fn pass_w32_cbv_remat(&mut self) -> bool {
        self.pass_w32_cbv_remat_threshold(CLIFF_THRESHOLD)
    }

    pub(super) fn pass_w32_cbv_remat_threshold(&mut self, cliff_threshold: usize) -> bool {
        if self.blocks.len() < 2 || self.insts.is_empty() {
            return false;
        }
        let Some(p) = Pressure::new(self) else {
            return false;
        };
        if p.peak < cliff_threshold {
            return false;
        }

        let n_blocks = self.blocks.len();
        let n_insts = self.insts.len();
        let loops = natural_loops(&p.tree);
        let loops_of: Vec<Vec<usize>> = (0..n_blocks)
            .map(|b| (0..loops.len()).filter(|&l| loops[l][b]).collect())
            .collect();
        let mut revisit_cache: FxHashMap<(usize, usize), bool> = FxHashMap::default();
        let mut safe_freq = |def_b: usize, use_b: usize| -> bool {
            if !loops_of[use_b]
                .iter()
                .all(|l| loops_of[def_b].binary_search(l).is_ok())
            {
                return false;
            }
            !*revisit_cache
                .entry((use_b, def_b))
                .or_insert_with(|| can_revisit_without(self, use_b, def_b))
        };

        // Track which values cross at least one hot block (peak >= cliff_threshold).
        let mut crosses_hot = vec![false; n_insts];
        for &b in &p.tree.order {
            if p.peaks[b] >= cliff_threshold {
                for &v in &p.live_in[b] {
                    if (v as usize) < n_insts {
                        crosses_hot[v as usize] = true;
                    }
                }
            }
        }

        // Track values referenced by any Op::Phi (so Class 2 never overlaps a PHI-kept original).
        let mut has_phi_use = vec![false; n_insts];
        for &b in &p.tree.order {
            for &phi_id in &self.blocks[b].phis {
                if let Op::Phi(ref inc) = self.insts[phi_id as usize].op {
                    for &(v, _) in inc {
                        if let V::Inst(u) = v
                            && (u as usize) < n_insts
                        {
                            has_phi_use[u as usize] = true;
                        }
                    }
                }
            }
        }

        // Collect per-block non-PHI uses: map (val_id, use_b) -> (first_pos, last_pos).
        let mut non_phi_use_pos: FxHashMap<(u32, usize), (usize, usize)> = FxHashMap::default();
        for &b in &p.tree.order {
            let term_pos = self.blocks[b].body.len();
            for (pos, &inst_id) in self.blocks[b].body.iter().enumerate() {
                for_each_operand(&self.insts[inst_id as usize].op, |v| {
                    if let V::Inst(u) = v
                        && (u as usize) < n_insts
                    {
                        non_phi_use_pos
                            .entry((u, b))
                            .and_modify(|e| {
                                e.0 = e.0.min(pos);
                                e.1 = e.1.max(pos);
                            })
                            .or_insert((pos, pos));
                    }
                });
            }
            if let Some(Term::CondBr(V::Inst(u), _, _)) = self.blocks[b].term
                && (u as usize) < n_insts
            {
                non_phi_use_pos
                    .entry((u, b))
                    .and_modify(|e| e.1 = e.1.max(term_pos))
                    .or_insert((usize::MAX, term_pos));
            }
        }

        // Helper: is `val_id` already live through position `pos` in `use_b`?
        let live_at_pos = |val_id: u32, use_b: usize, pos: usize| -> bool {
            let pt = if pos == usize::MAX {
                self.blocks[use_b].body.len()
            } else {
                pos + 1
            };
            p.spans[val_id as usize]
                .iter()
                .any(|(sb, r)| *sb == use_b && r.start <= pt && pt <= r.end)
        };

        // Index Class 1: immutable host CBV loads (`space 0` / `space 3`) and their Extracts.
        let mut cbv_handle: FxHashMap<u32, u32> = FxHashMap::default();
        for id in 0..n_insts as u32 {
            if p.defs[id as usize] != usize::MAX
                && let Some(h_id) = is_remat_cbv_load(self, id)
            {
                cbv_handle.insert(id, h_id);
            }
        }

        // Plan Class 1 clones: (use_b, cb_id) -> (earliest_pos, BTreeSet<(extract_id, lane)>)
        let mut cbv_plans: BTreeMap<(usize, u32), (usize, BTreeSet<(u32, u32)>)> = BTreeMap::new();
        for id in 0..n_insts as u32 {
            let def_b = p.defs[id as usize];
            if def_b == usize::MAX || !crosses_hot[id as usize] {
                continue;
            }
            let Op::Extract(V::Inst(cb_id), lane) = self.insts[id as usize].op else {
                continue;
            };
            let Some(&h_id) = cbv_handle.get(&cb_id) else {
                continue;
            };
            let cb_def_b = p.defs[cb_id as usize];
            let h_def_b = p.defs[h_id as usize];
            if cb_def_b == usize::MAX || h_def_b == usize::MAX {
                continue;
            }
            for u in &p.uses[id as usize] {
                let use_b = u.block;
                if use_b == def_b || use_b == cb_def_b {
                    continue;
                }
                if !safe_freq(cb_def_b, use_b) {
                    continue;
                }
                if !dominates(&p.tree.idom, h_def_b, use_b) {
                    continue;
                }
                // Handle must already be live at use_b (or defined in block 0).
                if h_def_b != 0 && !p.live_in[use_b].contains(&h_id) {
                    continue;
                }
                let Some(&(first_pos, _)) = non_phi_use_pos.get(&(id, use_b)) else {
                    continue;
                };
                let entry = cbv_plans
                    .entry((use_b, cb_id))
                    .or_insert_with(|| (first_pos, BTreeSet::new()));
                entry.0 = entry.0.min(first_pos);
                entry.1.insert((id, lane));
            }
        }

        // Plan Class 2 clones: (use_b, bin_id) -> earliest_pos
        let mut bin_plans: BTreeMap<(usize, u32), usize> = BTreeMap::new();
        for id in 0..n_insts as u32 {
            let def_b = p.defs[id as usize];
            if def_b == usize::MAX || !crosses_hot[id as usize] || has_phi_use[id as usize] {
                continue;
            }
            let Some(base_id) = is_single_op_const_offset(self, id) else {
                continue;
            };
            let base_def_b = p.defs[base_id as usize];
            if base_def_b == usize::MAX {
                continue;
            }
            for u in &p.uses[id as usize] {
                let use_b = u.block;
                if use_b == def_b || !safe_freq(def_b, use_b) {
                    continue;
                }
                if !dominates(&p.tree.idom, base_def_b, use_b) {
                    continue;
                }
                let Some(&(first_pos, _)) = non_phi_use_pos.get(&(id, use_b)) else {
                    continue;
                };
                // Strict register reduction: base must already be live through first_pos in use_b.
                if !p.live_in[use_b].contains(&base_id) || !live_at_pos(base_id, use_b, first_pos) {
                    continue;
                }
                bin_plans
                    .entry((use_b, id))
                    .and_modify(|e| *e = (*e).min(first_pos))
                    .or_insert(first_pos);
            }
        }

        // Avoid cloning chained single-op offsets in the same block.
        let planned_bins: HashSet<(usize, u32)> = bin_plans.keys().copied().collect();
        bin_plans.retain(|&(use_b, bin_id), _| {
            is_single_op_const_offset(self, bin_id)
                .is_none_or(|base_id| !planned_bins.contains(&(use_b, base_id)))
        });

        if cbv_plans.is_empty() && bin_plans.is_empty() {
            return false;
        }

        // Materialize clones per block, inserting immediately before earliest use position.
        let mut inserts_by_blk: BTreeMap<usize, Vec<(usize, Vec<u32>)>> = BTreeMap::new();
        let mut rewrite_map: FxHashMap<(usize, u32), u32> = FxHashMap::default();
        let mut cbv_ext_pos: FxHashMap<(usize, u32), usize> = FxHashMap::default();

        for ((use_b, cb_id), (pos, extracts)) in cbv_plans {
            let cb_inst = self.insts[cb_id as usize].clone();
            let new_cb_id = self.insts.len() as u32;
            self.insts.push(cb_inst);
            let mut batch = vec![new_cb_id];
            for (ext_id, lane) in extracts {
                let ext_ty = self.insts[ext_id as usize].ty;
                let new_ext_id = self.insts.len() as u32;
                self.insts.push(Inst {
                    ty: ext_ty,
                    op: Op::Extract(V::Inst(new_cb_id), lane),
                });
                batch.push(new_ext_id);
                rewrite_map.insert((use_b, ext_id), new_ext_id);
                cbv_ext_pos.insert((use_b, ext_id), pos);
            }
            inserts_by_blk.entry(use_b).or_default().push((pos, batch));
        }

        for ((use_b, bin_id), pos) in bin_plans {
            let mut bin_inst = self.insts[bin_id as usize].clone();
            map_operands(&mut bin_inst.op, |v| {
                if let V::Inst(u) = v
                    && let Some(&rep) = rewrite_map.get(&(use_b, u))
                    && cbv_ext_pos.get(&(use_b, u)).is_some_and(|&ep| ep <= pos)
                {
                    V::Inst(rep)
                } else {
                    v
                }
            });
            let new_bin_id = self.insts.len() as u32;
            self.insts.push(bin_inst);
            rewrite_map.insert((use_b, bin_id), new_bin_id);
            inserts_by_blk
                .entry(use_b)
                .or_default()
                .push((pos, vec![new_bin_id]));
        }

        // Rewrite non-PHI uses in each touched block and splice cloned instructions in place.
        let mut touched_blks: HashSet<usize> = HashSet::default();
        for &(use_b, _) in rewrite_map.keys() {
            touched_blks.insert(use_b);
        }
        for use_b in touched_blks {
            let old_body = std::mem::take(&mut self.blocks[use_b].body);
            for &inst_id in &old_body {
                map_operands(&mut self.insts[inst_id as usize].op, |v| {
                    if let V::Inst(u) = v
                        && let Some(&rep) = rewrite_map.get(&(use_b, u))
                    {
                        V::Inst(rep)
                    } else {
                        v
                    }
                });
            }
            if let Some(Term::CondBr(V::Inst(u), t, f)) = self.blocks[use_b].term
                && let Some(&rep) = rewrite_map.get(&(use_b, u))
            {
                self.blocks[use_b].term = Some(Term::CondBr(V::Inst(rep), t, f));
            }
            let mut by_pos: BTreeMap<usize, Vec<u32>> = BTreeMap::new();
            if let Some(groups) = inserts_by_blk.remove(&use_b) {
                for (pos, ids) in groups {
                    by_pos.entry(pos).or_default().extend(ids);
                }
            }
            let mut new_body = Vec::with_capacity(old_body.len() + 16);
            for (idx, inst_id) in old_body.into_iter().enumerate() {
                if let Some(pre_ids) = by_pos.remove(&idx) {
                    new_body.extend(pre_ids);
                }
                new_body.push(inst_id);
            }
            for (_, tail_ids) in by_pos {
                new_body.extend(tail_ids);
            }
            self.blocks[use_b].body = new_body;
        }

        self.drop_dead_insts();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_cbv_module(space: u32) -> (Module, usize, usize, u32) {
        let mut m = Module::default();
        let i32t = m.int(32);
        let i1t = m.int(1);
        let i8t = m.int(8);
        let bind = m.named_struct("dx.types.ResBind", vec![i32t, i32t, i32t, i8t]);
        let props = m.named_struct("dx.types.ResourceProperties", vec![i32t, i32t]);
        let create_ty = m.func_ty(i32t, vec![i32t, bind, i32t, i1t]);
        let create = m.function("dx.op.createHandleFromBinding", create_ty, Some(Attr::ReadNone), false);
        let ann_ty = m.func_ty(i32t, vec![i32t, i32t, props]);
        let ann = m.function("dx.op.annotateHandle", ann_ty, Some(Attr::ReadNone), false);
        let row_ty = m.named_struct("dx.types.CBufLegacy", vec![i32t; 4]);
        let legacy_ty = m.func_ty(row_ty, vec![i32t, i32t, i32t]);
        let legacy = m.function("dx.op.cbufferLoadLegacy.i32", legacy_ty, Some(Attr::ReadOnly), false);
        let b0 = m.new_block();
        let b1 = m.new_block();
        let c0 = m.i32(0);
        let sp = m.i32(space);
        let cls = m.i8(2);
        let bind_v = m.aggregate(bind, &[c0, c0, sp, cls]);
        let op217 = m.i32(217);
        let false_v = m.bool(false);
        let h = m.call(b0, create, vec![op217, bind_v, c0, false_v]);
        let op216 = m.i32(216);
        let p0 = m.i32(13);
        let props_v = m.aggregate(props, &[p0, c0]);
        let h = m.call(b0, ann, vec![op216, h, props_v]);
        let op59 = m.i32(59);
        let row = m.call(b0, legacy, vec![op59, h, c0]);
        let e = m.extract(b0, row, 0);
        let k1 = m.i32(1);
        let arr = m.array(4, i32t);
        let g = m.global("out", arr, 3);
        let p = m.element(b1, g, c0);
        let used = m.bin(b1, Bin::Add, e, k1);
        m.store(b1, p, used);
        m.terminate(b0, Term::Br(b1));
        m.terminate(b1, Term::Ret);
        let V::Inst(cb_id) = row else { unreachable!() };
        (m, b0, b1, cb_id)
    }

    #[test]
    fn remats_only_immutable_host_cbv_spaces_0_and_3() {
        for (space, expect_remat) in [(0, true), (3, true), (1, false), (2, false)] {
            let (mut m, b0, b1, cb_id) = make_cbv_module(space);
            // Low threshold to exercise the logic on a compact test module.
            let changed = m.pass_w32_cbv_remat_threshold(1);
            assert_eq!(changed, expect_remat, "space={space}");
            let b1_has_cbv = m.blocks[b1].body.iter().any(|&id| {
                matches!(&m.insts[id as usize].op, Op::Call(f, _) if m.funcs[*f as usize].name == "dx.op.cbufferLoadLegacy.i32")
            });
            assert_eq!(b1_has_cbv, expect_remat, "space={space} cloned in b1");
            if expect_remat {
                assert!(!m.blocks[b0].body.contains(&cb_id), "original dead cbv dropped");
            }
            assert!(m.well_formed().is_ok());
        }
    }

    #[test]
    fn respects_120r_cliff_threshold() {
        let (mut m, _, b1, _) = make_cbv_module(0);
        assert!(!m.pass_w32_cbv_remat(), "small module must not trigger >=120r remat");
        let b1_has_cbv = m.blocks[b1].body.iter().any(|&id| {
            matches!(&m.insts[id as usize].op, Op::Call(f, _) if m.funcs[*f as usize].name == "dx.op.cbufferLoadLegacy.i32")
        });
        assert!(!b1_has_cbv);
    }

    #[test]
    fn irreducible_cycle_and_natural_loop_block_remat() {
        // Natural loop: entry -> header -> exit, header -> header.
        let mut m = Module::default();
        let i32t = m.int(32);
        let i1t = m.int(1);
        let i8t = m.int(8);
        let bind = m.named_struct("dx.types.ResBind", vec![i32t, i32t, i32t, i8t]);
        let create_ty = m.func_ty(i32t, vec![i32t, bind, i32t, i1t]);
        let create = m.function("dx.op.createHandleFromBinding", create_ty, Some(Attr::ReadNone), false);
        let row_ty = m.named_struct("dx.types.CBufLegacy", vec![i32t; 4]);
        let legacy_ty = m.func_ty(row_ty, vec![i32t, i32t, i32t]);
        let legacy = m.function("dx.op.cbufferLoadLegacy.i32", legacy_ty, Some(Attr::ReadOnly), false);
        let [b0, b1, b2, b3] = std::array::from_fn(|_| m.new_block());
        let c0 = m.i32(0);
        let cls = m.i8(2);
        let bind_v = m.aggregate(bind, &[c0, c0, c0, cls]);
        let op217 = m.i32(217);
        let false_v = m.bool(false);
        let op59 = m.i32(59);
        let h = m.call(b0, create, vec![op217, bind_v, c0, false_v]);
        let row = m.call(b0, legacy, vec![op59, h, c0]);
        let e = m.extract(b0, row, 0);
        // Irreducible cycle: b0 branches to b1 or b2; b1 <-> b2 form a multi-entry cycle.
        let cond = m.bool(true);
        m.terminate(b0, Term::CondBr(cond, b1, b2));
        let arr = m.array(4, i32t);
        let g = m.global("out", arr, 3);
        let p1 = m.element(b1, g, c0);
        let v1 = m.bin(b1, Bin::Add, e, c0);
        m.store(b1, p1, v1);
        m.terminate(b1, Term::CondBr(cond, b2, b3));
        let p2 = m.element(b2, g, c0);
        let v2 = m.bin(b2, Bin::Add, e, c0);
        m.store(b2, p2, v2);
        m.terminate(b2, Term::CondBr(cond, b1, b3));
        m.terminate(b3, Term::Ret);

        assert!(can_revisit_without(&m, b1, b0));
        assert!(can_revisit_without(&m, b2, b0));
        assert!(!m.pass_w32_cbv_remat_threshold(1));
    }

    #[test]
    fn class2_remats_const_offset_only_when_base_already_live() {
        let mut m = Module::default();
        let i32t = m.int(32);
        let inp_ty = m.func_ty(i32t, vec![i32t]);
        let inp = m.function("dx.op.loadInput.i32", inp_ty, Some(Attr::ReadNone), false);
        let b0 = m.new_block();
        let b1 = m.new_block();
        let c0 = m.i32(0);
        let k7 = m.i32(7);
        let base = m.call(b0, inp, vec![c0]);
        let off = m.bin(b0, Bin::Add, base, k7);
        // Use both `off` and `base` in `b1` so `base` is already live through `off`'s use.
        let arr = m.array(4, i32t);
        let g = m.global("out", arr, 3);
        let p = m.element(b1, g, c0);
        let sum = m.bin(b1, Bin::Xor, off, base);
        m.store(b1, p, sum);
        m.terminate(b0, Term::Br(b1));
        m.terminate(b1, Term::Ret);

        assert!(m.pass_w32_cbv_remat_threshold(1));
        let V::Inst(off_id) = off else { unreachable!() };
        assert!(!m.blocks[b0].body.contains(&off_id));
        assert!(m.blocks[b1].body.iter().any(|&id| matches!(m.insts[id as usize].op, Op::Bin(Bin::Add, a, b) if a == base && b == k7)));
        assert!(m.well_formed().is_ok());
    }
}
