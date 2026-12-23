//! Vertex v3.3.0 Tier 2 bit-exact (`0`-ULP) DXIL SSA optimization passes
//! (GPL-3.0-or-later, as this tree), adapted to Causeway's `Module`:
//!
//! - `BARRIERS` (`LARP_WAVEC_BARRIERS`): consecutive, dead-leading and
//!   dead-trailing TGSM-only `dx.op.barrier(9)` elimination.
//! - `FINITE_MUL` (`LARP_FINITE_LEGACY_MUL`): taint-proven elimination of
//!   `v_mul_legacy_f32` zero-guards (skipping programs in
//!   `by_hash::SOUND_LEGACY_MULS`).
//! - `REG_OPT` (`LARP_REG_OPT`): 0-ULP register-pressure relief
//!   (`sink_stage_inputs`, immutable `cb0` rematerialization, and Blackwell/Ada
//!   `waveReadLaneFirst` uniform-register promotion).
//!
//! Each behavior-changing pass has its own `LARP_*` rollback switch (default
//! on) and its own `LARP_SHADER_OPT` bit.

use std::collections::HashSet;
use std::sync::OnceLock;

use super::opt::{Tree, map_operands, resolve};
use super::{
    Attr, Bin, Cast, Const, FxHashMap as HashMap, Inst, Module, Op, Term, TypeDef, V,
    for_each_operand, pred, successors,
};
use crate::emit::shader::USER_DATA_SPACE;

fn parse_switch_default_on(value: Option<&str>) -> bool {
    !matches!(
        value.map(str::trim).map(str::to_ascii_lowercase).as_deref(),
        Some("0" | "off" | "false" | "no")
    )
}

pub(super) fn switch_default_on(name: &str) -> bool {
    parse_switch_default_on(std::env::var(name).ok().as_deref())
}

pub(crate) fn barrier_opt_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| switch_default_on("LARP_WAVEC_BARRIERS"))
}

pub(crate) fn finite_legacy_mul_on() -> bool {
    static ASKED: OnceLock<Option<bool>> = OnceLock::new();
    let asked = *ASKED.get_or_init(|| {
        match std::env::var("LARP_FINITE_LEGACY_MUL").ok().as_deref().map(str::trim).map(str::to_ascii_lowercase).as_deref() {
            Some("1" | "on" | "true" | "yes") => Some(true),
            Some("0" | "off" | "false" | "no") => Some(false),
            _ => None,
        }
    });
    // Keep legacy-mul zero-guards intact on AMD by default (VCRR v0.4.3
    // amd_strict_fp); explicit `=1` enables the exact finite form there.
    asked.unwrap_or_else(|| !crate::emit::host_is_amd())
}

pub(crate) fn reg_opt_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| switch_default_on("LARP_REG_OPT"))
}

pub(super) fn load_vec_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| switch_default_on("LARP_LOAD_VEC"))
}

pub(super) fn phi_forwarders_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| switch_default_on("LARP_PHI_FORWARDERS"))
}

pub(super) fn cbv_remat_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| switch_default_on("LARP_CBV_REMAT"))
}

pub(super) fn local_sched_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| switch_default_on("LARP_LOCAL_SCHED"))
}

pub(super) fn fuse_cbv_rows_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| switch_default_on("LARP_FUSE_CBV_ROWS"))
}

/// Whether `a` dominates `b` given immediate dominator table `idom`.
fn dominates(idom: &[usize], a: usize, mut b: usize) -> bool {
    if a == b {
        return true;
    }
    if idom.get(b).copied().unwrap_or(usize::MAX) == usize::MAX {
        return false;
    }
    while b != 0 && b != a {
        let next = idom[b];
        if next == b || next == usize::MAX {
            return false;
        }
        b = next;
    }
    b == a
}

/// Lowest common ancestor of `a` and `b` in the dominator tree.
fn dom_lca(idom: &[usize], depth: &[u32], mut a: usize, mut b: usize) -> usize {
    if a == usize::MAX {
        return b;
    }
    if b == usize::MAX {
        return a;
    }
    while depth[a] > depth[b] {
        a = idom[a];
    }
    while depth[b] > depth[a] {
        b = idom[b];
    }
    while a != b {
        a = idom[a];
        b = idom[b];
    }
    a
}

fn dom_depths(tree: &Tree, n: usize) -> Vec<u32> {
    let mut depth = vec![0u32; n];
    for &b in &tree.order {
        if b != 0 && tree.idom[b] != usize::MAX {
            depth[b] = depth[tree.idom[b]] + 1;
        }
    }
    depth
}

/// Natural loops keyed by header block: `(header, loop_blocks_set)`.
fn find_natural_loops(tree: &Tree, n: usize) -> Vec<(usize, HashSet<usize>)> {
    let mut loops: HashMap<usize, HashSet<usize>> = HashMap::default();
    for &b in &tree.order {
        for &p in &tree.preds[b] {
            if dominates(&tree.idom, b, p) {
                let entry = loops.entry(b).or_default();
                entry.insert(b);
                if entry.insert(p) {
                    let mut work = vec![p];
                    while let Some(curr) = work.pop() {
                        for &pred in &tree.preds[curr] {
                            if entry.insert(pred) {
                                work.push(pred);
                            }
                        }
                    }
                }
            }
        }
    }
    // Innermost (smallest) loops first so hoisting bubbles outward cleanly.
    let mut list: Vec<(usize, HashSet<usize>)> = loops.into_iter().collect();
    list.sort_by_key(|(h, set)| (set.len(), *h));
    let _ = n;
    list
}

fn loop_depths(loops: &[(usize, HashSet<usize>)], n: usize) -> Vec<u32> {
    let mut d = vec![0u32; n];
    for (_, set) in loops {
        for &b in set {
            d[b] += 1;
        }
    }
    d
}

/// Returns `(first_reg, last_reg, space, class)` for `createHandleFromBinding`
/// (unwrapping optional `annotateHandle`).
fn binding_info(m: &Module, mut v: V) -> Option<(u32, u32, u32, u32)> {
    for _ in 0..4 {
        let V::Inst(i) = v else { return None };
        let Op::Call(f, args) = &m.insts[i as usize].op else { return None };
        match m.funcs[*f as usize].name.as_str() {
            "dx.op.annotateHandle" => v = *args.get(1)?,
            "dx.op.createHandleFromBinding" => {
                let V::Const(bind) = *args.get(1)? else { return None };
                let Const::Aggregate(fields) = &m.consts[bind as usize].1 else { return None };
                let field = |idx: usize| match m.consts[*fields.get(idx)? as usize].1 {
                    Const::Int(x) => Some(x as u32),
                    _ => None,
                };
                return Some((field(0)?, field(1)?, field(2)?, field(3)?));
            }
            _ => return None,
        }
    }
    None
}

/// Whether `v` is an LDS (addrspace 3) pointer derived from a TGSM global.
/// Conservatively treats `Phi`/`Select` pointers (and chains deeper than the
/// trace limit) as potentially LDS so barriers protecting merged pointers are
/// never dropped.
fn is_lds_ptr(m: &Module, mut v: V) -> bool {
    for _ in 0..6 {
        match v {
            V::Global(g) => return m.globals[g as usize].space == 3,
            V::Inst(i) => match &m.insts[i as usize].op {
                Op::Gep(_, base, _) | Op::Cast(Cast::Bitcast, base) => v = *base,
                Op::Phi(_) | Op::Select(..) => return true,
                _ => return false,
            },
            _ => return false,
        }
    }
    true
}

/// Applies replacements everywhere across reached blocks.
pub(super) fn apply_replacements(m: &mut Module, repl: &[Option<V>]) {
    for blk in &mut m.blocks {
        blk.phis.retain(|&p| repl[p as usize].is_none());
        blk.body.retain(|&i| repl[i as usize].is_none());
        if let Some(Term::CondBr(c, t, f)) = blk.term {
            blk.term = Some(Term::CondBr(resolve(repl, c), t, f));
        }
    }
    let (blocks, insts) = (&m.blocks, &mut m.insts);
    for blk in blocks {
        for &i in blk.phis.iter().chain(&blk.body) {
            map_operands(&mut insts[i as usize].op, |v| resolve(repl, v));
        }
    }
}

impl Module {
    /// Eliminates provably redundant TGSM-only `dx.op.barrier(9)` calls
    /// (consecutive, dead-leading, dead-trailing). Never removes barriers with
    /// UAV/device fence bits (`mode != 9`).
    pub(super) fn optimize_tgsm_barriers(&mut self) -> bool {
        if !barrier_opt_on() || self.blocks.is_empty() {
            return false;
        }
        let tree = self.dominator_tree();
        let n = self.blocks.len();

        let barrier_mode = |m: &Module, i: u32| -> Option<u32> {
            let Op::Call(f, args) = &m.insts[i as usize].op else { return None };
            if m.funcs[*f as usize].name != "dx.op.barrier" {
                return None;
            }
            args.get(1).and_then(|&v| m.int_k(v)).map(|(_, k)| k as u32)
        };
        let is_lds_write = |m: &Module, i: u32| -> bool {
            match &m.insts[i as usize].op {
                Op::Store(p, _) | Op::AtomicRmw(_, p, _) | Op::CmpXchg(p, _, _) => is_lds_ptr(m, *p),
                _ => false,
            }
        };
        let is_lds_read = |m: &Module, i: u32| -> bool {
            match &m.insts[i as usize].op {
                Op::Load(p) | Op::AtomicRmw(_, p, _) | Op::CmpXchg(p, _, _) => is_lds_ptr(m, *p),
                _ => false,
            }
        };

        let mut changed = false;

        // 4A: Intra-block consecutive redundant barrier(9) elimination.
        // Clear `synced` on BOTH LDS writes and LDS reads so a WAR barrier
        // (`store -> barrier(9) -> load -> barrier(9) -> store`) is never
        // deleted, and require both GroupSync (1) and TGSMFence (8) bits
        // before considering the group synchronized.
        for &b in &tree.order {
            let mut synced = false;
            let mut kept = Vec::with_capacity(self.blocks[b].body.len());
            for &i in &self.blocks[b].body {
                if let Some(mode) = barrier_mode(self, i) {
                    if mode == 9 && synced {
                        changed = true;
                        continue;
                    }
                    if mode & 9 == 9 {
                        synced = true;
                    }
                } else if is_lds_write(self, i) || is_lds_read(self, i) {
                    synced = false;
                }
                kept.push(i);
            }
            self.blocks[b].body = kept;
        }

        // 4B: Global forward (any LDS write reachable before?) & backward (any LDS
        // read reachable after?).
        let mut block_has_lds_write = vec![false; n];
        let mut block_has_lds_read = vec![false; n];
        for &b in &tree.order {
            for &i in &self.blocks[b].body {
                if is_lds_write(self, i) {
                    block_has_lds_write[b] = true;
                }
                if is_lds_read(self, i) {
                    block_has_lds_read[b] = true;
                }
            }
        }

        // Forward dataflow: lds_written_in[b] = OR over preds p of
        // (lds_written_in[p] || block_has_lds_write[p]).
        let mut write_in = vec![false; n];
        let mut write_out = vec![false; n];
        loop {
            let mut upd = false;
            for &b in &tree.order {
                let win = tree.preds[b].iter().any(|&p| write_out[p]);
                let wout = win || block_has_lds_write[b];
                if win != write_in[b] || wout != write_out[b] {
                    write_in[b] = win;
                    write_out[b] = wout;
                    upd = true;
                }
            }
            if !upd {
                break;
            }
        }

        // Backward dataflow: lds_read_out[b] = OR over succs s of lds_read_in[s].
        let mut read_in = vec![false; n];
        let mut read_out = vec![false; n];
        loop {
            let mut upd = false;
            for &b in tree.order.iter().rev() {
                let rout = successors(self.blocks[b].term).iter().any(|&s| read_in[s]);
                let rin = rout || block_has_lds_read[b];
                if rin != read_in[b] || rout != read_out[b] {
                    read_in[b] = rin;
                    read_out[b] = rout;
                    upd = true;
                }
            }
            if !upd {
                break;
            }
        }

        for &b in &tree.order {
            let body = &self.blocks[b].body;
            let len = body.len();
            if len == 0 {
                continue;
            }
            // Suffix scan: does any instruction AFTER position k read LDS (or
            // exit to read_out[b])?
            let mut has_read_after = vec![false; len];
            let mut seen_read = read_out[b];
            for k in (0..len).rev() {
                has_read_after[k] = seen_read;
                if is_lds_read(self, body[k]) {
                    seen_read = true;
                }
            }
            let mut seen_write = write_in[b];
            let mut kept = Vec::with_capacity(len);
            for (k, &i) in body.iter().enumerate() {
                if barrier_mode(self, i) == Some(9) && (!seen_write || !has_read_after[k]) {
                    changed = true;
                    continue;
                }
                if is_lds_write(self, i) {
                    seen_write = true;
                }
                kept.push(i);
            }
            self.blocks[b].body = kept;
        }
        changed
    }

    /// Eliminates `v_mul_legacy_f32` zero-guards
    /// (`select(a == 0 || b == 0, +0.0, a * b)`) whenever provably finite &
    /// exact (skipping programs in `by_hash::SOUND_LEGACY_MULS`).
    pub(super) fn simplify_finite_legacy_muls(&mut self) -> bool {
        if !finite_legacy_mul_on() || self.blocks.is_empty() {
            return false;
        }
        if crate::emit::by_hash::current_sound_legacy_mul() {
            return false;
        }
        let tree = self.dominator_tree();
        // Track values whose zero sign bit (-0.0 vs +0.0) may be observed
        // (bitcasts, float division, or merged through Phi/Select where a
        // downstream observer may read the sign).
        let mut sign_observed = vec![false; self.insts.len()];
        for &b in &tree.order {
            for &i in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                match &self.insts[i as usize].op {
                    Op::Cast(Cast::Bitcast, V::Inst(src)) => sign_observed[*src as usize] = true,
                    // Float division shares opcode 3 (`Bin::UDiv`) with integer unsigned div.
                    Op::Bin(Bin::UDiv, a, b_op) if self.int_bits(self.insts[i as usize].ty).is_none() => {
                        if let V::Inst(src) = *a {
                            sign_observed[src as usize] = true;
                        }
                        if let V::Inst(src) = *b_op {
                            sign_observed[src as usize] = true;
                        }
                    }
                    Op::Phi(inc) => {
                        for &(v, _) in inc {
                            if let V::Inst(src) = v {
                                sign_observed[src as usize] = true;
                            }
                        }
                    }
                    Op::Select(_, t, f) => {
                        if let V::Inst(src) = *t {
                            sign_observed[src as usize] = true;
                        }
                        if let V::Inst(src) = *f {
                            sign_observed[src as usize] = true;
                        }
                    }
                    _ => {}
                }
            }
        }

        let is_pos_zero = |m: &Module, v: V| -> bool {
            matches!(v, V::Const(c) if matches!(m.consts[c as usize].1, Const::Float(0)))
        };
        let is_zero_cmp = |m: &Module, v: V| -> Option<V> {
            let V::Inst(ci) = v else { return None };
            let Op::Cmp(pred::OEQ, x, y) = m.insts[ci as usize].op else { return None };
            if is_pos_zero(m, y) {
                Some(x)
            } else if is_pos_zero(m, x) {
                Some(y)
            } else {
                None
            }
        };

        let mut repl: Vec<Option<V>> = vec![None; self.insts.len()];
        let mut changed = false;

        for &b in &tree.order {
            for &i in &self.blocks[b].body {
                if sign_observed[i as usize] {
                    continue;
                }
                let Op::Select(cond, t, f) = self.insts[i as usize].op else { continue };
                if !is_pos_zero(self, t) {
                    continue;
                }
                let V::Inst(mi) = f else { continue };
                let Op::Bin(Bin::Mul, a, b_op) = self.insts[mi as usize].op else { continue };
                if self.int_bits(self.insts[mi as usize].ty).is_some() {
                    continue;
                }
                // Match `Or(a == 0, b == 0)` or single-side `a == 0` / `b == 0`.
                let matches_guard = match cond {
                    V::Inst(ci) => match self.insts[ci as usize].op {
                        Op::Bin(Bin::Or, x, y) => {
                            let (cx, cy) = (is_zero_cmp(self, x), is_zero_cmp(self, y));
                            (cx == Some(a) && cy == Some(b_op)) || (cx == Some(b_op) && cy == Some(a))
                        }
                        Op::Cmp(pred::OEQ, _, _) => {
                            let c = is_zero_cmp(self, cond);
                            c == Some(a) || c == Some(b_op)
                        }
                        _ => false,
                    },
                    _ => false,
                };
                if !matches_guard {
                    continue;
                }
                // Case 1: One factor is a positive finite non-zero float
                // constant -> exact for finite values without flipping +0.0 to
                // -0.0 via a negative constant.
                let pos_nonzero_finite_const = |v: V| self.float_k(v).is_some_and(|k| k.is_finite() && k > 0.0);
                // Case 2: Both factors are conservatively proven finite and bounded
                // (< 1e18 so product cannot overflow).
                let ok = pos_nonzero_finite_const(a)
                    || pos_nonzero_finite_const(b_op)
                    || (self.provably_finite_bounded(a, 8) && self.provably_finite_bounded(b_op, 8));
                if ok {
                    repl[i as usize] = Some(f);
                    changed = true;
                }
            }
        }
        if changed {
            apply_replacements(self, &repl);
        }
        changed
    }

    /// Strict conservative finiteness & boundedness check (`|v| <= 1e18`, never Inf/NaN).
    fn provably_finite_bounded(&self, v: V, depth: u32) -> bool {
        if let Some(k) = self.float_k(v) {
            return k.is_finite() && k.abs() <= 1e18;
        }
        let (Some(depth), V::Inst(i)) = (depth.checked_sub(1), v) else { return false };
        let inst = &self.insts[i as usize];
        match &inst.op {
            Op::Cast(Cast::UiToFp | Cast::SiToFp, _) => true, // 32-bit int <= 4.3e9
            Op::Select(_, t, f) => {
                self.provably_finite_bounded(*t, depth) && self.provably_finite_bounded(*f, depth)
            }
            Op::Call(f, args) => {
                let name = self.funcs[*f as usize].name.as_str();
                let name = name.strip_prefix("dx.op.").unwrap_or(name);
                let op = args.first().and_then(|&a| self.int_k(a)).map(|(_, k)| k);
                // FMax(35) / FMin(36) of two bounded finite values stays bounded finite.
                if name.starts_with("binary.f32") && matches!(op, Some(35 | 36)) && args.len() >= 3 {
                    return self.provably_finite_bounded(args[1], depth)
                        && self.provably_finite_bounded(args[2], depth);
                }
                // FAbs(6) / Round(26..=29) / Cos(12) / Sin(13) of finite value stays bounded finite.
                if name.starts_with("unary.f32") && matches!(op, Some(6 | 12 | 13 | 26..=29)) && args.len() >= 2 {
                    return self.provably_finite_bounded(args[1], depth);
                }
                false
            }
            // Add/Sub of saturated or int-converted values (keep depth shallow to prevent runaway growth).
            Op::Bin(Bin::Add | Bin::Sub, a, b) if self.int_bits(inst.ty).is_none() && depth >= 4 => {
                self.provably_finite_bounded(*a, depth - 2) && self.provably_finite_bounded(*b, depth - 2)
            }
            _ => false,
        }
    }

    /// 0-ULP register-pressure relief:
    /// 1. `sink_stage_inputs`: sinks `dx.op.loadInput.*` from entry block to
    ///    dominator LCA (loop depth 0).
    /// 2. `cbv_remat`: clones immutable `cb0` (`USER_DATA_SPACE`)
    ///    `cbufferLoadLegacy` into distant non-loop blocks on high-pressure
    ///    shaders (`>= 300` instructions).
    /// 3. `promote_uniform_registers`: inserts up to 16 canonical
    ///    `waveReadLaneFirst.{i32,f32}` markers at wave-uniform boundaries
    ///    feeding divergent uses on high-pressure shaders (`>= 320`
    ///    instructions) that already use wave ops (so Blackwell/Ada NVVM
    ///    promotes chains into `UR0..UR63`).
    pub(super) fn relieve_register_pressure(&mut self) -> bool {
        if !reg_opt_on() || self.blocks.len() < 2 {
            return false;
        }
        let mut changed = false;
        changed |= self.sink_stage_inputs();
        changed |= self.remat_user_cbv_and_promote_ur();
        changed
    }

    fn sink_stage_inputs(&mut self) -> bool {
        let tree = self.dominator_tree();
        let n = self.blocks.len();
        let depths = dom_depths(&tree, n);
        let loops = find_natural_loops(&tree, n);
        let ldepth = loop_depths(&loops, n);

        // Compute use blocks for every instruction defined in block 0.
        let mut use_blocks: HashMap<u32, Vec<usize>> = HashMap::default();
        for &b in &tree.order {
            for &i in &self.blocks[b].phis {
                if let Op::Phi(inc) = &self.insts[i as usize].op {
                    for &(v, from) in inc {
                        if let V::Inst(src) = v {
                            use_blocks.entry(src).or_default().push(from);
                        }
                    }
                }
            }
            for &i in &self.blocks[b].body {
                for_each_operand(&self.insts[i as usize].op, |v| {
                    if let V::Inst(src) = v {
                        use_blocks.entry(src).or_default().push(b);
                    }
                });
            }
            if let Some(Term::CondBr(V::Inst(c), ..)) = self.blocks[b].term {
                use_blocks.entry(c).or_default().push(b);
            }
        }

        let mut moved: Vec<(u32, usize)> = Vec::new();
        let mut moved_set: HashSet<u32> = HashSet::new();
        for &i in &self.blocks[0].body {
            let Op::Call(f, _) = &self.insts[i as usize].op else { continue };
            if !self.funcs[*f as usize].name.starts_with("dx.op.loadInput.") {
                continue;
            }
            let Some(uses) = use_blocks.get(&i) else { continue };
            let mut lca = usize::MAX;
            for &ub in uses {
                lca = dom_lca(&tree.idom, &depths, lca, ub);
            }
            if lca != 0 && lca != usize::MAX && ldepth[lca] == 0 {
                moved.push((i, lca));
                moved_set.insert(i);
            }
        }
        if moved.is_empty() {
            return false;
        }
        self.blocks[0].body.retain(|i| !moved_set.contains(i));
        for (i, target) in moved {
            // Insert before the first instruction in `target` that uses `i` (or at front of body).
            let pos = self.blocks[target]
                .body
                .iter()
                .position(|&u| {
                    let mut uses_i = false;
                    for_each_operand(&self.insts[u as usize].op, |v| {
                        if v == V::Inst(i) {
                            uses_i = true;
                        }
                    });
                    uses_i
                })
                .unwrap_or(self.blocks[target].body.len());
            self.blocks[target].body.insert(pos, i);
        }
        true
    }

    fn remat_user_cbv_and_promote_ur(&mut self) -> bool {
        let tree = self.dominator_tree();
        let n = self.blocks.len();
        let loops = find_natural_loops(&tree, n);
        let ldepth = loop_depths(&loops, n);

        // Quick live-value pressure estimate: max instructions live across block boundaries.
        let total_live_insts: usize = tree.order.iter().map(|&b| self.blocks[b].body.len()).sum();
        if total_live_insts < 160 {
            return false;
        }
        let mut changed = false;

        // 6B: Rematerialize immutable `b0, space 0` (USER_DATA_SPACE) cbufferLoadLegacy
        // defined in block 0 into non-loop distant blocks when the shader is large (>= 300 insts).
        if total_live_insts >= 300 {
            let mut cb0_loads: HashMap<u32, (u32, V, V)> = HashMap::default();
            for &i in &self.blocks[0].body {
                if let Op::Call(f, ref args) = self.insts[i as usize].op
                    && self.funcs[f as usize].name.starts_with("dx.op.cbufferLoadLegacy.")
                    && args.len() == 3
                    && let Some((0, 0, space, 2)) = binding_info(self, args[1])
                    && space == USER_DATA_SPACE
                    && matches!(args[2], V::Const(_))
                {
                    cb0_loads.insert(i, (f, args[1], args[2]));
                }
            }
            if !cb0_loads.is_empty() {
                // Find Extract(cb0_load, lane) defined in block 0 that is used in distant non-loop blocks.
                let mut cb0_extracts: HashMap<u32, (u32, u32)> = HashMap::default();
                for &i in &self.blocks[0].body {
                    if let Op::Extract(V::Inst(src), lane) = self.insts[i as usize].op
                        && cb0_loads.contains_key(&src)
                    {
                        cb0_extracts.insert(i, (src, lane));
                    }
                }
                if !cb0_extracts.is_empty() {
                    let mut rematted = 0usize;
                    for &b in &tree.order {
                        if b == 0 || ldepth[b] > 0 || self.blocks[b].body.len() < 12 {
                            continue;
                        }
                        // Collect distinct cb0 extracts used in block `b` (body only, not phis).
                        let mut needed: Vec<u32> = Vec::new();
                        for &u in &self.blocks[b].body {
                            for_each_operand(&self.insts[u as usize].op, |v| {
                                if let V::Inst(e) = v
                                    && cb0_extracts.contains_key(&e)
                                    && !needed.contains(&e)
                                {
                                    needed.push(e);
                                }
                            });
                        }
                        if needed.is_empty() {
                            continue;
                        }
                        let mut local_load: HashMap<u32, u32> = HashMap::default();
                        let mut local_ext: HashMap<u32, V> = HashMap::default();
                        let mut prefix = Vec::new();
                        for e in needed {
                            if rematted >= 32 {
                                break;
                            }
                            let (src_load, lane) = cb0_extracts[&e];
                            let (f, h, row) = cb0_loads[&src_load];
                            let load_id = *local_load.entry(src_load).or_insert_with(|| {
                                let id = self.insts.len() as u32;
                                let ty = self.insts[src_load as usize].ty;
                                let op0 = self.i32(59);
                                self.insts.push(Inst { ty, op: Op::Call(f, vec![op0, h, row]) });
                                prefix.push(id);
                                id
                            });
                            let ext_id = self.insts.len() as u32;
                            let ety = self.insts[e as usize].ty;
                            self.insts.push(Inst { ty: ety, op: Op::Extract(V::Inst(load_id), lane) });
                            prefix.push(ext_id);
                            local_ext.insert(e, V::Inst(ext_id));
                            rematted += 1;
                        }
                        if !prefix.is_empty() {
                            for &u in &self.blocks[b].body {
                                map_operands(&mut self.insts[u as usize].op, |v| {
                                    if let V::Inst(e) = v {
                                        local_ext.get(&e).copied().unwrap_or(v)
                                    } else {
                                        v
                                    }
                                });
                            }
                            if let Some(Term::CondBr(V::Inst(c), t, f)) = self.blocks[b].term
                                && let Some(&nv) = local_ext.get(&c)
                            {
                                self.blocks[b].term = Some(Term::CondBr(nv, t, f));
                            }
                            let old_body = std::mem::take(&mut self.blocks[b].body);
                            prefix.extend(old_body);
                            self.blocks[b].body = prefix;
                            changed = true;
                        }
                    }
                }
            }
        }

        // 6C: Blackwell/Ada Uniform Register promotion (`waveReadLaneFirst.{i32,f32}`).
        // Only run when shader already uses wave ops (so flags::WAVE_OPS is already valid
        // for this stage), on non-AMD hosts (VCRR v0.4.2 preserves AMD SGPR wave reads untouched),
        // and when large enough to benefit from UR0..UR63 pressure relief.
        if total_live_insts >= 320 && self.usage().wave_ops && !crate::emit::host_is_amd() {
            changed |= self.promote_uniform_registers(&tree);
        }
        changed
    }

    fn promote_uniform_registers(&mut self, tree: &Tree) -> bool {
        // Compute wave-uniform SSA values conservatively:
        // constants, cbufferLoadLegacy, groupId, waveReadLaneFirst, and pure ops on uniform inputs.
        let mut uniform = vec![false; self.insts.len()];
        let mut is_wave_read_first = vec![false; self.insts.len()];
        for &b in &tree.order {
            for &i in &self.blocks[b].body {
                let u = match &self.insts[i as usize].op {
                    Op::Bin(_, a, b) | Op::Cmp(_, a, b) => {
                        self.val_uniform(&uniform, *a) && self.val_uniform(&uniform, *b)
                    }
                    Op::Cast(_, x) | Op::Extract(x, _) => self.val_uniform(&uniform, *x),
                    Op::Select(c, t, f) => {
                        self.val_uniform(&uniform, *c)
                            && self.val_uniform(&uniform, *t)
                            && self.val_uniform(&uniform, *f)
                    }
                    Op::Call(f, args) => {
                        let name = self.funcs[*f as usize].name.as_str();
                        let name = name.strip_prefix("dx.op.").unwrap_or(name);
                        if name.starts_with("waveReadLaneFirst.") {
                            is_wave_read_first[i as usize] = true;
                            true
                        } else if name.starts_with("cbufferLoadLegacy.") {
                            // Uniform only when handle (args[1]) and row/index (args[2]) are both uniform.
                            args.get(1).is_some_and(|&h| self.val_uniform(&uniform, h))
                                && args.get(2).is_some_and(|&r| self.val_uniform(&uniform, r))
                        } else if name.starts_with("createHandleFromBinding") {
                            // Uniform only when the descriptor array index (args[2]) is uniform.
                            args.get(2).is_some_and(|&idx| self.val_uniform(&uniform, idx))
                        } else if name == "groupId.i32" {
                            true
                        } else if name == "annotateHandle" {
                            args.get(1).is_some_and(|&v| self.val_uniform(&uniform, v))
                        } else if name.starts_with("rawBufferLoad.") || name.starts_with("bufferLoad.") {
                            // Uniform only if handle + offset are uniform!
                            args.iter().skip(1).all(|&a| self.val_uniform(&uniform, a))
                        } else {
                            false
                        }
                    }
                    _ => false,
                };
                uniform[i as usize] = u;
            }
        }

        // Count divergent uses of each non-trivial uniform i32/f32 value (from block 0
        // or uniform loads, NOT already a waveReadLaneFirst or bare Extract of cb0).
        let mut div_uses = vec![0u32; self.insts.len()];
        for &b in &tree.order {
            for &i in &self.blocks[b].body {
                if uniform[i as usize] {
                    continue;
                }
                for_each_operand(&self.insts[i as usize].op, |v| {
                    if let V::Inst(src) = v
                        && uniform[src as usize]
                        && !is_wave_read_first[src as usize]
                    {
                        div_uses[src as usize] += 1;
                    }
                });
            }
        }

        // Pick top candidates (uniform values computed from rawBufferLoad/Bin/Extract with >= 3 divergent uses).
        let mut cands: Vec<(u32, u32)> = Vec::new();
        for &b in &tree.order {
            // Only promote values defined in block 0 (entry: guaranteed full-wave active, zero divergence!).
            if b != 0 {
                continue;
            }
            for &i in &self.blocks[b].body {
                if div_uses[i as usize] < 3 {
                    continue;
                }
                let ty = self.insts[i as usize].ty;
                let is_i32 = self.int_bits(ty) == Some(32);
                let is_f32 = matches!(self.types[ty.0 as usize], TypeDef::Float);
                if !(is_i32 || is_f32) {
                    continue;
                }
                // Only promote computed or memory-loaded uniform values (not raw cbuffer extracts which NVVM already places in constant bank).
                let worth = match &self.insts[i as usize].op {
                    Op::Bin(..) | Op::Select(..) => true,
                    Op::Extract(V::Inst(src), _) => matches!(&self.insts[*src as usize].op, Op::Call(f, _) if self.funcs[*f as usize].name.contains("BufferLoad")),
                    _ => false,
                };
                if worth {
                    cands.push((div_uses[i as usize], i));
                }
            }
        }
        if cands.is_empty() {
            return false;
        }
        cands.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        cands.truncate(16);

        let mut promoted: HashMap<u32, V> = HashMap::default();
        let i32t = self.int(32);
        let f32t = self.float();
        let op_code = self.i32(118); // dx.op.waveReadLaneFirst

        for (_, src) in cands {
            let ty = self.insts[src as usize].ty;
            let is_f32 = matches!(self.types[ty.0 as usize], TypeDef::Float);
            let (fname, fty) = if is_f32 {
                let ft = self.func_ty(f32t, vec![i32t, f32t]);
                ("dx.op.waveReadLaneFirst.f32", ft)
            } else {
                let ft = self.func_ty(i32t, vec![i32t, i32t]);
                ("dx.op.waveReadLaneFirst.i32", ft)
            };
            let V::Func(fid) = self.function(fname, fty, Some(Attr::NoUnwind), false) else {
                unreachable!()
            };
            let new_id = self.insts.len() as u32;
            self.insts.push(Inst {
                ty,
                op: Op::Call(fid, vec![op_code, V::Inst(src)]),
            });
            // Insert right after `src` in block 0.
            if let Some(pos) = self.blocks[0].body.iter().position(|&x| x == src) {
                self.blocks[0].body.insert(pos + 1, new_id);
                promoted.insert(src, V::Inst(new_id));
            }
        }
        if promoted.is_empty() {
            return false;
        }
        // Rewrite divergent consumers to read the promoted waveReadLaneFirst result.
        let (blocks, insts) = (&self.blocks, &mut self.insts);
        for &b in &tree.order {
            for &i in &blocks[b].body {
                if (i as usize) < uniform.len() && uniform[i as usize] {
                    continue;
                }
                // Don't rewrite the newly inserted waveReadLaneFirst itself!
                if promoted.values().any(|&v| v == V::Inst(i)) {
                    continue;
                }
                map_operands(&mut insts[i as usize].op, |v| {
                    if let V::Inst(src) = v {
                        promoted.get(&src).copied().unwrap_or(v)
                    } else {
                        v
                    }
                });
            }
        }
        true
    }

    fn val_uniform(&self, uniform: &[bool], v: V) -> bool {
        match v {
            V::Const(_) | V::Global(_) | V::Func(_) => true,
            V::Inst(i) => uniform.get(i as usize).copied().unwrap_or(false),
        }
    }

    /// Returns true if the 32-bit integer value is provably a multiple of `2^bits`.
    fn bw_low_bits_zero(&self, v: V, bits: u32, depth: u32) -> bool {
        if bits == 0 {
            return true;
        }
        if let Some((_, k)) = self.int_k(v) {
            return (k & ((1u64 << bits) - 1)) == 0;
        }
        if depth == 0 {
            return false;
        }
        let V::Inst(id) = v else {
            return false;
        };
        match self.insts[id as usize].op {
            Op::Bin(Bin::Shl, _, by) => self
                .int_k(by)
                .is_some_and(|(_, s)| s >= u64::from(bits) && s < 32),
            Op::Bin(Bin::And, a, b) => {
                self.bw_low_bits_zero(a, bits, depth - 1)
                    || self.bw_low_bits_zero(b, bits, depth - 1)
            }
            Op::Bin(Bin::Add | Bin::Sub | Bin::Or | Bin::Xor, a, b) => {
                self.bw_low_bits_zero(a, bits, depth - 1)
                    && self.bw_low_bits_zero(b, bits, depth - 1)
            }
            Op::Bin(Bin::Mul, a, b) => {
                self.bw_low_bits_zero(a, bits, depth - 1)
                    || self.bw_low_bits_zero(b, bits, depth - 1)
            }
            Op::Select(_, t, f) => {
                self.bw_low_bits_zero(t, bits, depth - 1)
                    && self.bw_low_bits_zero(f, bits, depth - 1)
            }
            _ => false,
        }
    }

    fn bw_split_wrapping_sum(&self, v: V, depth: u32, terms: &mut Vec<V>, offset: &mut u32) {
        if let Some((32, k)) = self.int_k(v) {
            *offset = offset.wrapping_add(k as u32);
            return;
        }
        if depth > 0
            && let V::Inst(id) = v
        {
            match self.insts[id as usize].op {
                Op::Bin(Bin::Add, a, b) => {
                    self.bw_split_wrapping_sum(a, depth - 1, terms, offset);
                    self.bw_split_wrapping_sum(b, depth - 1, terms, offset);
                    return;
                }
                Op::Bin(Bin::Or, a, b) => {
                    if let Some((32, k)) = self.int_k(b)
                        && k != 0
                        && k < 16
                        && self.bw_low_bits_zero(a, 4, depth - 1)
                    {
                        *offset = offset.wrapping_add(k as u32);
                        self.bw_split_wrapping_sum(a, depth - 1, terms, offset);
                        return;
                    }
                    if let Some((32, k)) = self.int_k(a)
                        && k != 0
                        && k < 16
                        && self.bw_low_bits_zero(b, 4, depth - 1)
                    {
                        *offset = offset.wrapping_add(k as u32);
                        self.bw_split_wrapping_sum(b, depth - 1, terms, offset);
                        return;
                    }
                }
                _ => {}
            }
        }
        terms.push(v);
    }

    fn bw_row_aligned_address(&self, at: V) -> Option<(Vec<V>, u32)> {
        if self.int_bits(self.type_of(at)) != Some(32) {
            return None;
        }
        let mut terms = Vec::new();
        let mut offset = 0u32;
        self.bw_split_wrapping_sum(at, 6, &mut terms, &mut offset);
        if terms.is_empty() || !terms.iter().all(|&t| self.bw_low_bits_zero(t, 4, 6)) {
            return None;
        }
        terms.sort_unstable();
        Some((terms, offset))
    }

    /// Hash-free generic pass: decomposes row-aligned `cbufferLoadLegacy.*` byte
    /// addresses into 16-byte-aligned base terms + constant offset, folds dynamic
    /// dword-lane extracts (`ubfe(2,2,at)` / `(at >> 2) & 3`) to constants, and
    /// CSEs dominated `dx.op.cbufferLoadLegacy.*` row loads (`0` ULP).
    pub(super) fn fuse_cbuffer_rows(&mut self, cross_block: bool) -> bool {
        if self.blocks.is_empty() {
            return false;
        }
        let is_row_read: Vec<bool> = self
            .funcs
            .iter()
            .map(|f| f.name.starts_with("dx.op.cbufferLoadLegacy."))
            .collect();
        if !is_row_read.iter().any(|&r| r) {
            return false;
        }
        let tree = self.dominator_tree();
        let mut repl: Vec<Option<V>> = vec![None; self.insts.len()];
        let mut seen: HashMap<(u32, V, Vec<V>, u32), Vec<(u32, usize)>> = HashMap::default();
        let mut dwords: Vec<(u32, u32)> = Vec::new();
        for &b in &tree.order {
            for &i in &self.blocks[b].body {
                match &self.insts[i as usize].op {
                    Op::Call(f, args) if self.funcs[*f as usize].name == "dx.op.tertiary.i32" => {
                        if let &[opcode, width, by, at] = args.as_slice()
                            && self.int_k(opcode) == Some((32, 52))
                            && self.int_k(width) == Some((32, 2))
                            && self.int_k(by) == Some((32, 2))
                            && let Some((_, offset)) = self.bw_row_aligned_address(at)
                        {
                            dwords.push((i, (offset >> 2) & 3));
                        }
                    }
                    Op::Call(f, args) if is_row_read[*f as usize] => {
                        let &[_, handle, row] = args.as_slice() else {
                            continue;
                        };
                        let at = match row {
                            V::Inst(rid) => match &self.insts[rid as usize].op {
                                &Op::Bin(Bin::LShr, at, by)
                                    if self.int_k(by) == Some((32, 4)) =>
                                {
                                    at
                                }
                                Op::Call(g, a)
                                    if self.funcs[*g as usize].name == "dx.op.tertiary.i32"
                                        && a.len() == 4
                                        && self.int_k(a[0]) == Some((32, 52))
                                        && self.int_k(a[1]) == Some((32, 28))
                                        && self.int_k(a[2]) == Some((32, 4)) =>
                                {
                                    a[3]
                                }
                                _ => continue,
                            },
                            _ => continue,
                        };
                        let Some((terms, offset)) = self.bw_row_aligned_address(at) else {
                            continue;
                        };
                        let reads = seen.entry((*f, handle, terms, offset >> 4)).or_default();
                        let earlier = reads.iter().find(|&&(_, at_b)| {
                            at_b == b || (cross_block && dominates(&tree.idom, at_b, b))
                        });
                        match earlier {
                            Some(&(first, _)) => repl[i as usize] = Some(V::Inst(first)),
                            None => reads.push((i, b)),
                        }
                    }
                    &Op::Bin(Bin::And, x, y) => {
                        let (shifted, mask) =
                            if self.int_k(y).is_some() { (x, y) } else { (y, x) };
                        if self.int_k(mask) != Some((32, 3)) {
                            continue;
                        }
                        let V::Inst(sid) = shifted else { continue };
                        let Op::Bin(Bin::LShr, at, by) = self.insts[sid as usize].op else {
                            continue;
                        };
                        if self.int_k(by) != Some((32, 2)) {
                            continue;
                        }
                        if let Some((_, offset)) = self.bw_row_aligned_address(at) {
                            dwords.push((i, (offset >> 2) & 3));
                        }
                    }
                    _ => {}
                }
            }
        }
        for (i, dword) in dwords {
            repl[i as usize] = Some(self.i32(dword));
        }
        if repl.iter().all(Option::is_none) {
            return false;
        }
        apply_replacements(self, &repl);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn barrier_opt_drops_dead_leading_trailing_and_consecutive_barriers() {
        let mut m = Module::default();
        let void = m.void();
        let i32t = m.int(32);
        let arr = m.array(16, i32t);
        let lds = m.global("lds", arr, 3);
        let bft = m.func_ty(void, vec![i32t, i32t]);
        let barrier = m.function("dx.op.barrier", bft, Some(Attr::NoDuplicate), false);
        let V::Func(barrier_id) = barrier else { unreachable!() };

        let b0 = m.new_block();
        let op80 = m.i32(80);
        let mode9 = m.i32(9);
        let z = m.i32(0);
        let k1 = m.i32(1);
        // Dead leading barrier (no LDS write before it)
        m.call(b0, barrier, vec![op80, mode9]);
        // LDS write -> barrier -> duplicate barrier -> LDS read -> dead trailing barrier
        let p0 = m.element(b0, lds, z);
        m.store(b0, p0, k1);
        m.call(b0, barrier, vec![op80, mode9]);
        m.call(b0, barrier, vec![op80, mode9]);
        let _r = m.load(b0, p0);
        m.call(b0, barrier, vec![op80, mode9]);
        m.terminate(b0, Term::Ret);

        assert!(m.optimize_tgsm_barriers());
        let remaining_barriers = m.blocks[b0]
            .body
            .iter()
            .filter(|&&i| matches!(m.insts[i as usize].op, Op::Call(f, _) if f == barrier_id))
            .count();
        assert_eq!(remaining_barriers, 1, "only the single live sync between LDS write and read must remain");
    }

    #[test]
    fn finite_legacy_mul_eliminates_const_nonzero_guard() {
        let mut m = Module::default();
        let f32t = m.float();
        let i32t = m.int(32);
        let b0 = m.new_block();
        let cft = m.func_ty(f32t, vec![i32t]);
        let inp = m.function("dx.op.loadInput.f32", cft, Some(Attr::ReadNone), false);
        let op4 = m.i32(4);
        let x = m.call(b0, inp, vec![op4]);
        let k2 = m.f32(2.0f32.to_bits());
        let zero = m.f32(0);
        let prod = m.bin(b0, Bin::Mul, x, k2);
        let az = m.cmp(b0, pred::OEQ, x, zero);
        let bz = m.cmp(b0, pred::OEQ, k2, zero);
        let z = m.bin(b0, Bin::Or, az, bz);
        let sel = m.select(b0, z, zero, prod);
        // Keep `sel` live via a dummy store
        let arr = m.array(4, f32t);
        let g = m.global("out", arr, 3);
        let z0 = m.i32(0);
        let p = m.element(b0, g, z0);
        m.store(b0, p, sel);
        m.terminate(b0, Term::Ret);

        assert!(m.simplify_finite_legacy_muls());
        // Store must now directly store `prod` instead of `sel`
        let stored = m.blocks[b0].body.iter().find_map(|&i| match m.insts[i as usize].op {
            Op::Store(_, v) => Some(v),
            _ => None,
        });
        assert_eq!(stored, Some(prod));
    }

    #[test]
    fn finite_legacy_mul_skips_bitcast_observed_sign() {
        let mut m = Module::default();
        let f32t = m.float();
        let i32t = m.int(32);
        let inp_ty = m.func_ty(f32t, vec![i32t]);
        let inp = m.function("dx.op.loadInput.f32", inp_ty, Some(Attr::ReadNone), false);
        let b0 = m.new_block();
        let op4 = m.i32(4);
        let x = m.call(b0, inp, vec![op4]);
        let k2 = m.f32(2.0f32.to_bits());
        let zero = m.f32(0);
        let prod = m.bin(b0, Bin::Mul, x, k2);
        let az = m.cmp(b0, pred::OEQ, x, zero);
        let bz = m.cmp(b0, pred::OEQ, k2, zero);
        let z = m.bin(b0, Bin::Or, az, bz);
        let sel = m.select(b0, z, zero, prod);
        let bits = m.cast(b0, Cast::Bitcast, sel, i32t);
        let arr = m.array(4, i32t);
        let g = m.global("out", arr, 3);
        let z0 = m.i32(0);
        let p = m.element(b0, g, z0);
        m.store(b0, p, bits);
        m.terminate(b0, Term::Ret);

        assert!(!m.simplify_finite_legacy_muls());
    }

    #[test]
    fn reg_opt_sinks_entry_load_input_toward_uses() {
        let mut m = Module::default();
        let f32t = m.float();
        let i32t = m.int(32);
        let inp_ty = m.func_ty(f32t, vec![i32t]);
        let inp = m.function("dx.op.loadInput.f32", inp_ty, Some(Attr::ReadNone), false);
        let b0 = m.new_block();
        let b1 = m.new_block();
        let op4 = m.i32(4);
        let x = m.call(b0, inp, vec![op4]);
        let zero = m.f32(0);
        let keep = m.bin(b1, Bin::Add, x, zero);
        let arr = m.array(4, f32t);
        let g = m.global("out", arr, 3);
        let z0 = m.i32(0);
        let p = m.element(b1, g, z0);
        m.store(b1, p, keep);
        m.terminate(b0, Term::Br(b1));
        m.terminate(b1, Term::Ret);

        assert!(m.relieve_register_pressure());
        let V::Inst(x_id) = x else { unreachable!() };
        assert!(!m.blocks[b0].body.contains(&x_id), "input load sank out of entry");
        assert!(m.blocks[b1].body.contains(&x_id), "input load sits in the use block");
    }

    #[test]
    fn reg_opt_rematerializes_cb0_in_distant_block() {
        let mut m = Module::default();
        let i32t = m.int(32);
        let i1t = m.int(1);
        let i8t = m.int(8);
        let props = m.named_struct("dx.types.ResourceProperties", vec![i32t, i32t]);
        let bind = m.named_struct("dx.types.ResBind", vec![i32t, i32t, i32t, i8t]);
        let create_ty = m.func_ty(i32t, vec![i32t, bind, i32t, i1t]);
        let create = m.function("dx.op.createHandleFromBinding", create_ty, Some(Attr::ReadNone), false);
        let ann_ty = m.func_ty(i32t, vec![i32t, i32t, props]);
        let annotate = m.function("dx.op.annotateHandle", ann_ty, Some(Attr::ReadNone), false);
        let row_ty = m.named_struct("dx.types.CBufLegacy", vec![i32t; 4]);
        let legacy_ty = m.func_ty(row_ty, vec![i32t, i32t, i32t]);
        let legacy = m.function("dx.op.cbufferLoadLegacy.i32", legacy_ty, Some(Attr::ReadOnly), false);
        let b0 = m.new_block();
        let b1 = m.new_block();
        let b2 = m.new_block();
        // bind: b0, row 0, space 0, class 2
        let c0 = m.i32(0);
        let c1 = m.i32(0);
        let c2 = m.i32(0);
        let c3 = m.i8(2);
        let bind_v = m.aggregate(bind, &[c0, c1, c2, c3]);
        let op217 = m.i32(217);
        let zero = m.i32(0);
        let false_v = m.bool(false);
        let h = m.call(b0, create, vec![op217, bind_v, zero, false_v]);
        let op216 = m.i32(216);
        let p0 = m.i32(13);
        let p1 = m.i32(0);
        let props_v = m.aggregate(props, &[p0, p1]);
        let h = m.call(b0, annotate, vec![op216, h, props_v]);
        let op59 = m.i32(59);
        let row0 = m.i32(0);
        let row = m.call(b0, legacy, vec![op59, h, row0]);
        let e = m.extract(b0, row, 0);
        let arr = m.array(4, i32t);
        let g = m.global("out", arr, 3);
        // Distant block with 12 instructions using the extract.
        let mut acc = e;
        for k in 0..12u32 {
            let c = m.i32(k + 1);
            acc = m.bin(b1, Bin::Xor, acc, c);
        }
        let z0 = m.i32(0);
        let p = m.element(b1, g, z0);
        m.store(b1, p, acc);
        // Pad the module past the remat threshold.
        for k in 0..300u32 {
            let a = m.i32(k);
            let b = m.i32(1);
            m.bin(b0, Bin::Add, a, b);
        }
        m.terminate(b0, Term::Br(b1));
        m.terminate(b1, Term::Br(b2));
        m.terminate(b2, Term::Ret);

        assert!(m.relieve_register_pressure());
        let reloaded = m.blocks[b1].body.iter().any(|&i| {
            matches!(&m.insts[i as usize].op, Op::Call(f, args)
                if m.funcs[*f as usize].name == "dx.op.cbufferLoadLegacy.i32"
                    && args.len() == 3)
        });
        assert!(reloaded, "distant block gets its own cb0 row load");
    }

    #[test]
    fn reg_opt_promotes_uniform_value_through_wave_read_lane_first() {
        let mut m = Module::default();
        let i32t = m.int(32);
        let wave_ty = m.func_ty(i32t, vec![i32t]);
        let wave = m.function("dx.op.waveGetLaneIndex", wave_ty, Some(Attr::ReadOnly), false);
        let b0 = m.new_block();
        let op111 = m.i32(111);
        let lane = m.call(b0, wave, vec![op111]);
        let c5 = m.i32(5);
        let c7 = m.i32(7);
        let u = m.bin(b0, Bin::Add, c5, c7);
        let V::Inst(u_id) = u else { unreachable!() };
        for _ in 0..3 {
            m.bin(b0, Bin::Add, lane, u);
        }
        // Push the entry block past the pressure thresholds.
        for _ in 0..320 {
            let a = m.i32(1);
            let b = m.i32(2);
            m.bin(b0, Bin::Add, a, b);
        }
        let b1 = m.new_block();
        m.terminate(b0, Term::Br(b1));
        m.terminate(b1, Term::Ret);

        assert!(m.relieve_register_pressure());
        let promoted = m.insts.iter().enumerate().find_map(|(id, inst)| {
            let Op::Call(f, args) = &inst.op else { return None };
            (m.funcs[*f as usize].name == "dx.op.waveReadLaneFirst.i32"
                && args.get(1) == Some(&V::Inst(u_id)))
            .then_some(V::Inst(id as u32))
        });
        let promoted = promoted.expect("a waveReadLaneFirst call after the uniform value");
        let rewrote = m.blocks[b0].body.iter().any(|&id| {
            matches!(&m.insts[id as usize].op, Op::Bin(Bin::Add, a, b) if *a == promoted || *b == promoted)
        });
        assert!(rewrote, "divergent consumers read the promoted value");
        assert!(m.usage().wave_ops);
    }

    #[test]
    fn barrier_opt_preserves_war_barrier_and_requires_tgsm_fence() {
        let mut m = Module::default();
        let void = m.void();
        let i32t = m.int(32);
        let arr = m.array(16, i32t);
        let lds = m.global("lds", arr, 3);
        let bft = m.func_ty(void, vec![i32t, i32t]);
        let barrier = m.function("dx.op.barrier", bft, Some(Attr::NoDuplicate), false);
        let V::Func(barrier_id) = barrier else { unreachable!() };

        let b0 = m.new_block();
        let op80 = m.i32(80);
        let mode9 = m.i32(9);
        let mode1 = m.i32(1); // GroupSync without TGSMFence (bit 8)
        let z = m.i32(0);
        let k1 = m.i32(1);
        let k2 = m.i32(2);
        let p0 = m.element(b0, lds, z);
        // store -> barrier(9) -> load -> barrier(9) -> store -> barrier(1) -> barrier(9) -> load
        m.store(b0, p0, k1);
        m.call(b0, barrier, vec![op80, mode9]);
        let _r1 = m.load(b0, p0);
        m.call(b0, barrier, vec![op80, mode9]);
        m.store(b0, p0, k2);
        m.call(b0, barrier, vec![op80, mode1]);
        m.call(b0, barrier, vec![op80, mode9]);
        let _r2 = m.load(b0, p0);
        m.terminate(b0, Term::Ret);

        let _ = m.optimize_tgsm_barriers();
        let mode9_count = m.blocks[b0]
            .body
            .iter()
            .filter(|&&i| matches!(&m.insts[i as usize].op, Op::Call(f, args) if *f == barrier_id && args.get(1) == Some(&mode9)))
            .count();
        assert_eq!(mode9_count, 3, "RAW, WAR, and post-mode(1) barrier(9) calls must all be preserved");
    }

    #[test]
    fn barrier_opt_preserves_barrier_for_select_and_phi_pointers() {
        let mut m = Module::default();
        let void = m.void();
        let i32t = m.int(32);
        let arr = m.array(16, i32t);
        let lds_a = m.global("lds_a", arr, 3);
        let lds_b = m.global("lds_b", arr, 3);
        let bft = m.func_ty(void, vec![i32t, i32t]);
        let barrier = m.function("dx.op.barrier", bft, Some(Attr::NoDuplicate), false);
        let V::Func(barrier_id) = barrier else { unreachable!() };

        let b0 = m.new_block();
        let op80 = m.i32(80);
        let mode9 = m.i32(9);
        let z = m.i32(0);
        let k1 = m.i32(1);
        let cond = m.bool(true);
        let pa = m.element(b0, lds_a, z);
        let pb = m.element(b0, lds_b, z);
        let psel = m.select(b0, cond, pa, pb);
        m.store(b0, psel, k1);
        m.call(b0, barrier, vec![op80, mode9]);
        let _r = m.load(b0, psel);
        m.terminate(b0, Term::Ret);

        assert!(!m.optimize_tgsm_barriers());
        let barriers = m.blocks[b0]
            .body
            .iter()
            .filter(|&&i| matches!(m.insts[i as usize].op, Op::Call(f, _) if f == barrier_id))
            .count();
        assert_eq!(barriers, 1);

        // Also check Phi pointer directly.
        let mut m2 = Module::default();
        let void = m2.void();
        let i32t = m2.int(32);
        let arr = m2.array(16, i32t);
        let g = m2.global("lds", arr, 3);
        let bft = m2.func_ty(void, vec![i32t, i32t]);
        let barrier = m2.function("dx.op.barrier", bft, Some(Attr::NoDuplicate), false);
        let V::Func(barrier_id) = barrier else { unreachable!() };
        let b0 = m2.new_block();
        let b1 = m2.new_block();
        let z = m2.i32(0);
        let op80 = m2.i32(80);
        let mode9 = m2.i32(9);
        let p0 = m2.element(b0, g, z);
        m2.terminate(b0, Term::Br(b1));
        let ptr_ty = m2.insts[match p0 { V::Inst(id) => id as usize, _ => unreachable!() }].ty;
        let phi_id = m2.insts.len() as u32;
        m2.insts.push(Inst { ty: ptr_ty, op: Op::Phi(vec![(p0, b0)]) });
        m2.blocks[b1].phis.push(phi_id);
        let k1 = m2.i32(1);
        m2.store(b1, V::Inst(phi_id), k1);
        m2.call(b1, barrier, vec![op80, mode9]);
        let _r = m2.load(b1, V::Inst(phi_id));
        m2.terminate(b1, Term::Ret);
        assert!(!m2.optimize_tgsm_barriers());
        let barriers = m2.blocks[b1]
            .body
            .iter()
            .filter(|&&i| matches!(m2.insts[i as usize].op, Op::Call(f, _) if f == barrier_id))
            .count();
        assert_eq!(barriers, 1);
    }

    #[test]
    fn reg_opt_does_not_promote_cbuffer_load_with_divergent_row_index() {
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
        let wave_ty = m.func_ty(i32t, vec![i32t]);
        let wave = m.function("dx.op.waveGetLaneIndex", wave_ty, Some(Attr::ReadOnly), false);

        let b0 = m.new_block();
        let b1 = m.new_block();
        let c0 = m.i32(0);
        let c2 = m.i8(2);
        let bind_v = m.aggregate(bind, &[c0, c0, c0, c2]);
        let op217 = m.i32(217);
        let op59 = m.i32(59);
        let op111 = m.i32(111);
        let false_v = m.bool(false);
        let h = m.call(b0, create, vec![op217, bind_v, c0, false_v]);
        let lane = m.call(b0, wave, vec![op111]);
        // Divergent row index (`lane`)!
        let row = m.call(b0, legacy, vec![op59, h, lane]);
        let e = m.extract(b0, row, 0);
        let k5 = m.i32(5);
        let derived = m.bin(b0, Bin::Add, e, k5);
        let V::Inst(derived_id) = derived else { unreachable!() };
        for _ in 0..4 {
            m.bin(b0, Bin::Add, lane, derived);
        }
        // Push past the 320-instruction UR promotion threshold.
        for _ in 0..320 {
            let a = m.i32(1);
            let b = m.i32(2);
            m.bin(b0, Bin::Add, a, b);
        }
        m.terminate(b0, Term::Br(b1));
        m.terminate(b1, Term::Ret);

        let _ = m.relieve_register_pressure();
        let promoted_divergent = m.insts.iter().any(|inst| {
            let Op::Call(f, args) = &inst.op else { return false };
            m.funcs[*f as usize].name == "dx.op.waveReadLaneFirst.i32"
                && args.get(1) == Some(&V::Inst(derived_id))
        });
        assert!(!promoted_divergent, "cbufferLoadLegacy with divergent row index must not be promoted as uniform");
    }

    #[test]
    fn finite_legacy_mul_keeps_guard_for_negative_const() {
        let mut m = Module::default();
        let f32t = m.float();
        let i32t = m.int(32);
        let b0 = m.new_block();
        let cft = m.func_ty(f32t, vec![i32t]);
        let inp = m.function("dx.op.loadInput.f32", cft, Some(Attr::ReadNone), false);
        let op4 = m.i32(4);
        let x = m.call(b0, inp, vec![op4]);
        let neg2 = m.f32((-2.0f32).to_bits());
        let zero = m.f32(0);
        let prod = m.bin(b0, Bin::Mul, x, neg2);
        let az = m.cmp(b0, pred::OEQ, x, zero);
        let bz = m.cmp(b0, pred::OEQ, neg2, zero);
        let z = m.bin(b0, Bin::Or, az, bz);
        let sel = m.select(b0, z, zero, prod);
        let arr = m.array(4, f32t);
        let g = m.global("out", arr, 3);
        let z0 = m.i32(0);
        let p = m.element(b0, g, z0);
        m.store(b0, p, sel);
        m.terminate(b0, Term::Ret);

        assert!(!m.simplify_finite_legacy_muls());
    }

    #[test]
    fn v70_switches_default_on_and_disable_cleanly() {
        assert!(parse_switch_default_on(None));
        for v in ["", "1", "on", "ON", "true", "yes"] {
            assert!(parse_switch_default_on(Some(v)), "{v:?}");
        }
        for v in ["0", " 0 ", "off", "OFF", "false", "no"] {
            assert!(!parse_switch_default_on(Some(v)), "{v:?}");
        }
        for name in [
            "LARP_LOAD_VEC",
            "LARP_PHI_FORWARDERS",
            "LARP_CBV_REMAT",
            "LARP_LOCAL_SCHED",
            "LARP_FUSE_CBV_ROWS",
        ] {
            assert!(crate::SWITCHES.contains(&name), "{name} missing from SWITCHES");
        }
    }

    #[test]
    fn fuse_cbuffer_rows_merges_dominated_rows_and_folds_dword_lanes() {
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
        let tert_ty = m.func_ty(i32t, vec![i32t, i32t, i32t, i32t]);
        let tert = m.function("dx.op.tertiary.i32", tert_ty, Some(Attr::ReadNone), false);
        let inp_ty = m.func_ty(i32t, vec![i32t]);
        let inp = m.function("dx.op.loadInput.i32", inp_ty, Some(Attr::ReadNone), false);

        let [b0, b1, b2] = std::array::from_fn(|_| m.new_block());
        let c0 = m.i32(0);
        let c2 = m.i32(2);
        let c3 = m.i32(3);
        let c4 = m.i32(4);
        let c8 = m.i32(8);
        let c12 = m.i32(12);
        let c16 = m.i32(16);
        let c28 = m.i32(28);
        let c52 = m.i32(52);
        let c59 = m.i32(59);
        let cls = m.i8(2);
        let bind_v = m.aggregate(bind, &[c0, c0, c0, cls]);
        let op217 = m.i32(217);
        let false_v = m.bool(false);
        let h = m.call(b0, create, vec![op217, bind_v, c0, false_v]);
        let idx = m.call(b0, inp, vec![c0]);
        let base16 = m.bin(b0, Bin::Shl, idx, c4);
        // Same row (offset >> 4 == 0) accessed at +0 and +8 in b0 and +12 in dominated b1.
        let at_a = m.bin(b0, Bin::Add, base16, c0);
        let row_a = m.bin(b0, Bin::LShr, at_a, c4);
        let ld_a = m.call(b0, legacy, vec![c59, h, row_a]);
        let at_b = m.bin(b0, Bin::Or, base16, c8);
        let row_b = m.call(b0, tert, vec![c52, c28, c4, at_b]);
        let ld_b = m.call(b0, legacy, vec![c59, h, row_b]);
        let lane_ubfe = m.call(b0, tert, vec![c52, c2, c2, at_b]); // (8 >> 2) & 3 == 2
        let e_a = m.extract(b0, ld_a, 0);
        let e_b = m.extract(b0, ld_b, 0);
        let cond = m.bool(true);
        m.terminate(b0, Term::CondBr(cond, b1, b2));

        let at_c = m.bin(b1, Bin::Add, base16, c12);
        let row_c = m.bin(b1, Bin::LShr, at_c, c4);
        let ld_c = m.call(b1, legacy, vec![c59, h, row_c]);
        let sh2 = m.bin(b1, Bin::LShr, at_c, c2);
        let lane_mask = m.bin(b1, Bin::And, sh2, c3); // (12 >> 2) & 3 == 3
        let e_c = m.extract(b1, ld_c, 0);
        let arr = m.array(4, i32t);
        let g = m.global("out", arr, 3);
        let p1 = m.element(b1, g, c0);
        let s1 = m.bin(b1, Bin::Add, e_a, e_b);
        let s2 = m.bin(b1, Bin::Add, s1, e_c);
        let s3 = m.bin(b1, Bin::Add, s2, lane_ubfe);
        let s4 = m.bin(b1, Bin::Add, s3, lane_mask);
        m.store(b1, p1, s4);
        m.terminate(b1, Term::Ret);

        // Sibling b2 loads row offset +16 (different row) — must stay separate.
        let at_d = m.bin(b2, Bin::Add, base16, c16);
        let row_d = m.bin(b2, Bin::LShr, at_d, c4);
        let ld_d = m.call(b2, legacy, vec![c59, h, row_d]);
        let e_d = m.extract(b2, ld_d, 0);
        let p2 = m.element(b2, g, c0);
        m.store(b2, p2, e_d);
        m.terminate(b2, Term::Ret);

        assert!(m.fuse_cbuffer_rows(true));
        let loads_b0 = m.blocks[b0]
            .body
            .iter()
            .filter(|&&i| matches!(&m.insts[i as usize].op, Op::Call(f, _) if m.funcs[*f as usize].name == "dx.op.cbufferLoadLegacy.i32"))
            .count();
        let loads_b1 = m.blocks[b1]
            .body
            .iter()
            .filter(|&&i| matches!(&m.insts[i as usize].op, Op::Call(f, _) if m.funcs[*f as usize].name == "dx.op.cbufferLoadLegacy.i32"))
            .count();
        let loads_b2 = m.blocks[b2]
            .body
            .iter()
            .filter(|&&i| matches!(&m.insts[i as usize].op, Op::Call(f, _) if m.funcs[*f as usize].name == "dx.op.cbufferLoadLegacy.i32"))
            .count();
        assert_eq!((loads_b0, loads_b1, loads_b2), (1, 0, 1));
        assert!(m.well_formed().is_ok());

        // Verify constant dword lane folding: ubfe(2,2,base+8) -> 2, ((base+12)>>2)&3 -> 3.
        let V::Inst(s3_id) = s3 else { unreachable!() };
        let V::Inst(s4_id) = s4 else { unreachable!() };
        assert!(matches!(m.insts[s3_id as usize].op, Op::Bin(Bin::Add, _, k) if m.int_k(k) == Some((32, 2))));
        assert!(matches!(m.insts[s4_id as usize].op, Op::Bin(Bin::Add, _, k) if m.int_k(k) == Some((32, 3))));
    }

    #[test]
    fn fuse_cbuffer_rows_ignores_non_dominating_siblings_and_unaligned_addrs() {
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
        let inp_ty = m.func_ty(i32t, vec![i32t]);
        let inp = m.function("dx.op.loadInput.i32", inp_ty, Some(Attr::ReadNone), false);

        let [b0, b1, b2] = std::array::from_fn(|_| m.new_block());
        let c0 = m.i32(0);
        let c4 = m.i32(4);
        let c59 = m.i32(59);
        let cls = m.i8(2);
        let bind_v = m.aggregate(bind, &[c0, c0, c0, cls]);
        let op217 = m.i32(217);
        let false_v = m.bool(false);
        let h = m.call(b0, create, vec![op217, bind_v, c0, false_v]);
        let idx = m.call(b0, inp, vec![c0]); // unaligned runtime index
        let true_v = m.bool(true);
        m.terminate(b0, Term::CondBr(true_v, b1, b2));
        let row1 = m.bin(b1, Bin::LShr, idx, c4);
        let _ld1 = m.call(b1, legacy, vec![c59, h, row1]);
        m.terminate(b1, Term::Ret);
        let base16 = m.bin(b2, Bin::Shl, idx, c4);
        let row2 = m.bin(b2, Bin::LShr, base16, c4);
        let _ld2 = m.call(b2, legacy, vec![c59, h, row2]);
        m.terminate(b2, Term::Ret);

        assert!(!m.fuse_cbuffer_rows(true));
    }
}
