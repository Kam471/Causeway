//! Proven raw-buffer alignment propagation (`align=8` / `align=16`) and
//! basic-block contiguous `+4` scalar `rawBufferLoad.f32` coalescing
//! (`v2` / `v3` / `v4`).
//!
//! Soundness invariants:
//! 1. **Hardware base alignment (`handle_tz`):**
//!    - `dx.op.createHandleFromHeap` (view heap): raw buffer views start on a
//!      16-byte boundary (with the remainder carried in `SLOT_SHIFTS` `t253`)
//!      => `base_tz = 4` (16-byte aligned).
//!    - Root UAVs (`createHandleFromBinding` class `1`): 16-byte-aligned base
//!      => `base_tz = 4`.
//!    - System Root SRVs (`createHandleFromBinding` class `0`, `ROOT_CBV_SPACE`,
//!      register `>= SLOT_TABLES` = `252`): whole D3D12 host buffers => `base_tz = 4`.
//!    - Title Root SRVs (`register < SLOT_TABLES`): bound directly at the title's
//!      4-byte-aligned GPU VA => `base_tz = 2` (`align = 4` max; never upgraded above 4).
//! 2. **Byte-offset alignment (`tz32`):**
//!    - Monotone greatest-fixed-point lattice over 32-bit SSA values (`0..=32`
//!      known trailing zero bits). Unaligned or runtime-shifted offsets (such as
//!      `t253` `SLOT_SHIFTS` loads) evaluate to `tz = 0`, keeping `align = 4`.
//! 3. **Contiguous `+4` scalar load coalescing (`vectorize_raw_loads`):**
//!    - Partitioned strictly into write-free epochs inside each reachable basic
//!      block (every store, atomic, barrier, or other `Effect::Writes` call closes
//!      all open groups — zero reordering across side effects or synchronization).
//!    - Merges `W` (`2..=4`) scalar `mask=1` `rawBufferLoad.f32` calls sharing
//!      `(handle, base, shift, umin_clamp)` at offsets `d0 + 4*k` only when:
//!      (a) every use of each member load is `Extract(_, 0)`,
//!      (b) `shift` (if present) is provably `<= SHIFT_SAFE_MAX` (`0x7fff_0000`)
//!          so `off_k < 0x7fff_ffc0` implies `off_k + shift < 0xffff_ffc0 < 2^32`,
//!      (c) `off_0 + 4*(W - 1)` is provably wrap-free and cannot straddle the
//!          `0x7fff_ffc0` clamp boundary.

use super::opt::{FOLD, LOADS, REUSE};
use super::{
    Bin, Cast, Const, FxHashMap as HashMap, Inst, Module, Op, Term, Ty, TypeDef, V,
    for_each_operand, pred,
};
use crate::emit::shader::{ROOT_CBV_SPACE, SLOT_SHIFTS, SLOT_TABLES};

const RAW_CLAMP_MAX: u32 = 0x7fff_ffc0;
const SHIFT_SAFE_MAX: u32 = 0x7fff_0000;
/// Maximum intra-block instruction span (`pos_max - pos_min`) for coalescing
/// scalar loads, preventing long-range register pressure stretches across large blocks.
const MAX_COALESCE_INST_SPAN: usize = 64;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct GroupKey {
    load_func: u32,
    handle: V,
    base: Option<V>,
    shift: Option<V>,
    umin_func: Option<u32>,
}

#[derive(Clone, Copy)]
struct LoadCand {
    pos: usize,
    inst: u32,
    func: u32,
    delta: u32,
}

struct CoalescePlan {
    anchor_pos: usize,
    load_func: u32,
    umin_func: Option<u32>,
    handle: V,
    base: Option<V>,
    d0: u32,
    shift: Option<V>,
    members: Vec<u32>,
}

impl Module {
    pub(super) fn optimize_raw_loads_and_alignment(&mut self, passes: u32) {
        if passes & LOADS != 0 {
            let vectorized = self.vectorize_raw_loads();
            if vectorized && passes & (FOLD | REUSE) != 0 {
                self.merge(passes & (FOLD | REUSE));
            }
        }
        self.propagate_raw_alignment();
    }

    fn is_i32(&self, ty: Ty) -> bool {
        self.types[ty.0 as usize] == TypeDef::Int(32)
    }

    fn lv_u32_const(&self, v: V) -> Option<u32> {
        let V::Const(c) = v else { return None };
        let (ty, Const::Int(x)) = &self.consts[c as usize] else {
            return None;
        };
        self.is_i32(*ty).then_some(*x as u32)
    }

    fn lv_i8_const(&self, v: V) -> Option<u8> {
        let V::Const(c) = v else { return None };
        let (ty, Const::Int(x)) = &self.consts[c as usize] else {
            return None;
        };
        (self.types[ty.0 as usize] == TypeDef::Int(8)).then_some(*x as u8)
    }

    fn push_into(&mut self, out: &mut Vec<u32>, ty: Ty, op: Op) -> V {
        let id = self.insts.len() as u32;
        self.insts.push(Inst { ty, op });
        out.push(id);
        V::Inst(id)
    }

    /// Root binding descriptor `(first, space, class)` when `h` is an annotated
    /// `dx.op.createHandleFromBinding` handle (`class`: `0` SRV, `1` UAV, `2` CBV).
    fn root_binding_info(&self, h: V) -> Option<(u32, u32, u8)> {
        let V::Inst(ann_id) = h else { return None };
        let Op::Call(af, aargs) = &self.insts[ann_id as usize].op else {
            return None;
        };
        if self.funcs[*af as usize].name != "dx.op.annotateHandle" {
            return None;
        }
        let V::Inst(mk_id) = *aargs.get(1)? else {
            return None;
        };
        let Op::Call(mf, margs) = &self.insts[mk_id as usize].op else {
            return None;
        };
        if self.funcs[*mf as usize].name != "dx.op.createHandleFromBinding" {
            return None;
        }
        let V::Const(bind_c) = *margs.get(1)? else {
            return None;
        };
        let Const::Aggregate(fields) = &self.consts[bind_c as usize].1 else {
            return None;
        };
        let field_u32 = |idx: usize| match self.consts.get(*fields.get(idx)? as usize)?.1 {
            Const::Int(x) => Some(x as u32),
            _ => None,
        };
        Some((field_u32(0)?, field_u32(2)?, field_u32(3)? as u8))
    }

    /// Computes `(handle_tz, tz32, max_u32)` across reachable instructions:
    /// - `handle_tz[i]`: known trailing-zero bits (`2..=4`, i.e., `4B..=16B`)
    ///   of each handle's hardware base address on D3D12.
    /// - `tz32[i]`: known trailing-zero bits (`0..=32`; `v % 2^tz32 == 0`).
    /// - `max_u32[i]`: sound unsigned upper bound (`v <= max_u32[i]`).
    ///
    /// Fails closed to `(handle_tz = 2, tz32 = 0, max_u32 = u32::MAX)` if any
    /// 34-sweep fixed-point loop exits with `changed == true`.
    fn compute_lattices(&self, reached: &[bool]) -> (Vec<u8>, Vec<u8>, Vec<u32>) {
        let n = self.insts.len();
        let mut handle_tz = vec![2u8; n];
        let mut tz = vec![0u8; n];
        let mut hi = vec![u32::MAX; n];

        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &i in blk.phis.iter().chain(&blk.body) {
                handle_tz[i as usize] = 4;
                if self.is_i32(self.insts[i as usize].ty) {
                    tz[i as usize] = 32;
                    hi[i as usize] = 0;
                }
            }
        }

        let val_htz = |htz: &[u8], v: V| -> u8 {
            match v {
                V::Inst(i) => htz[i as usize],
                _ => 2,
            }
        };
        let tz_of = |tz: &[u8], v: V| -> u8 {
            match v {
                V::Const(c) => match &self.consts[c as usize] {
                    (ty, Const::Int(x)) if self.is_i32(*ty) => (*x as u32).trailing_zeros() as u8,
                    _ => 0,
                },
                V::Inst(i) => tz[i as usize],
                _ => 0,
            }
        };
        let hi_of = |hi: &[u32], v: V| -> u32 {
            match v {
                V::Const(c) => match &self.consts[c as usize] {
                    (ty, Const::Int(x)) if self.is_i32(*ty) => *x as u32,
                    _ => u32::MAX,
                },
                V::Inst(i) => hi[i as usize],
                _ => u32::MAX,
            }
        };

        // 1. Greatest fixed point for `handle_tz` (`2..=4`), 34-sweep cap.
        let mut h_changed = false;
        for _ in 0..34 {
            h_changed = false;
            for (b, blk) in self.blocks.iter().enumerate() {
                if !reached[b] {
                    continue;
                }
                for &p in &blk.phis {
                    let Op::Phi(inc) = &self.insts[p as usize].op else {
                        continue;
                    };
                    let next = inc
                        .iter()
                        .filter(|(_, from)| reached[*from])
                        .map(|&(v, _)| val_htz(&handle_tz, v))
                        .min()
                        .unwrap_or(2)
                        .clamp(2, 4);
                    if next != handle_tz[p as usize] {
                        handle_tz[p as usize] = next;
                        h_changed = true;
                    }
                }
                for &i in &blk.body {
                    let next = match &self.insts[i as usize].op {
                        Op::Call(f, args) => match self.funcs[*f as usize].name.as_str() {
                            "dx.op.createHandleFromHeap" => {
                                // `samplerHeap` == false => view heap (16B-aligned base).
                                if args.get(2).and_then(|&s| self.int_value(s)) == Some(0) {
                                    4
                                } else {
                                    2
                                }
                            }
                            "dx.op.createHandleFromBinding" => {
                                let bind = args.get(1).and_then(|&b| {
                                    let V::Const(c) = b else { return None };
                                    let Const::Aggregate(fields) = &self.consts[c as usize].1
                                    else {
                                        return None;
                                    };
                                    let f = |n: usize| match self.consts[*fields.get(n)? as usize].1
                                    {
                                        Const::Int(x) => Some(x as u32),
                                        _ => None,
                                    };
                                    Some((f(0)?, f(2)?, f(3)? as u8))
                                });
                                match bind {
                                    // Root UAVs: 16B-aligned on host.
                                    Some((_, _, 1)) => 4,
                                    // System Root SRVs (252..=255 in space 1): whole host buffers.
                                    Some((slot, space, 0))
                                        if space == ROOT_CBV_SPACE
                                            && slot >= u32::from(SLOT_TABLES) =>
                                    {
                                        4
                                    }
                                    // Title Root SRVs (< 252) & unknown spaces: 4B-aligned GPU VA.
                                    _ => 2,
                                }
                            }
                            "dx.op.annotateHandle" => {
                                args.get(1).map_or(2, |&h| val_htz(&handle_tz, h))
                            }
                            _ => 2,
                        },
                        Op::Select(_, t, f) => val_htz(&handle_tz, *t).min(val_htz(&handle_tz, *f)),
                        _ => 2,
                    };
                    if next != handle_tz[i as usize] {
                        handle_tz[i as usize] = next;
                        h_changed = true;
                    }
                }
            }
            if !h_changed {
                break;
            }
        }

        // 2. Greatest fixed point for `tz` (`0..=32`), 34-sweep cap.
        let mut tz_changed = false;
        for _ in 0..34 {
            tz_changed = false;
            for (b, blk) in self.blocks.iter().enumerate() {
                if !reached[b] {
                    continue;
                }
                for &p in &blk.phis {
                    if !self.is_i32(self.insts[p as usize].ty) {
                        continue;
                    }
                    let Op::Phi(inc) = &self.insts[p as usize].op else {
                        continue;
                    };
                    let next = inc
                        .iter()
                        .filter(|(_, from)| reached[*from])
                        .map(|&(v, _)| tz_of(&tz, v))
                        .min()
                        .unwrap_or(0);
                    if next != tz[p as usize] {
                        tz[p as usize] = next;
                        tz_changed = true;
                    }
                }
                for &i in &blk.body {
                    let inst = &self.insts[i as usize];
                    if !self.is_i32(inst.ty) {
                        continue;
                    }
                    let next = match &inst.op {
                        Op::Bin(op, a, b) => match op {
                            Bin::Add | Bin::Sub | Bin::Or | Bin::Xor => {
                                tz_of(&tz, *a).min(tz_of(&tz, *b))
                            }
                            Bin::And => tz_of(&tz, *a).max(tz_of(&tz, *b)),
                            Bin::Mul => tz_of(&tz, *a).saturating_add(tz_of(&tz, *b)).min(32),
                            Bin::Shl => match self.lv_u32_const(*b) {
                                Some(s) if s < 32 => tz_of(&tz, *a).saturating_add(s as u8).min(32),
                                _ => 0,
                            },
                            _ => 0,
                        },
                        Op::Select(_, t, f) => tz_of(&tz, *t).min(tz_of(&tz, *f)),
                        Op::Call(f, args) => {
                            if self.funcs[*f as usize].name == "dx.op.binary.i32"
                                && args.len() == 3
                                && matches!(self.lv_u32_const(args[0]), Some(39 | 40))
                            {
                                tz_of(&tz, args[1]).min(tz_of(&tz, args[2]))
                            } else {
                                0
                            }
                        }
                        _ => 0,
                    };
                    if next != tz[i as usize] {
                        tz[i as usize] = next;
                        tz_changed = true;
                    }
                }
            }
            if !tz_changed {
                break;
            }
        }

        // 3. Least fixed point for `max_u32` (widening from pass 8), 34-sweep cap.
        let mut hi_changed = false;
        for iter in 0..34 {
            hi_changed = false;
            let widen = iter >= 8;
            for (b, blk) in self.blocks.iter().enumerate() {
                if !reached[b] {
                    continue;
                }
                for &p in &blk.phis {
                    if !self.is_i32(self.insts[p as usize].ty) {
                        continue;
                    }
                    let Op::Phi(inc) = &self.insts[p as usize].op else {
                        continue;
                    };
                    let next = inc
                        .iter()
                        .filter(|(_, from)| reached[*from])
                        .map(|&(v, _)| hi_of(&hi, v))
                        .max()
                        .unwrap_or(u32::MAX);
                    if next > hi[p as usize] {
                        hi[p as usize] = if widen { u32::MAX } else { next };
                        hi_changed = true;
                    }
                }
                for &i in &blk.body {
                    let inst = &self.insts[i as usize];
                    if !self.is_i32(inst.ty) {
                        continue;
                    }
                    let next = match &inst.op {
                        Op::Bin(op, a, b) => {
                            let (ha, hb) = (hi_of(&hi, *a), hi_of(&hi, *b));
                            match op {
                                Bin::And => ha.min(hb),
                                Bin::LShr => match self.lv_u32_const(*b) {
                                    Some(s) if s < 32 => ha >> s,
                                    _ => u32::MAX,
                                },
                                Bin::URem => match self.lv_u32_const(*b) {
                                    Some(m) if m > 0 => ha.min(m - 1),
                                    _ => ha,
                                },
                                Bin::UDiv => match self.lv_u32_const(*b) {
                                    Some(d) if d > 0 => ha / d,
                                    _ => ha,
                                },
                                Bin::Shl => match self.lv_u32_const(*b) {
                                    Some(s) if s < 32 => {
                                        let p = u64::from(ha) << s;
                                        if p <= u64::from(u32::MAX) {
                                            p as u32
                                        } else {
                                            u32::MAX
                                        }
                                    }
                                    _ => u32::MAX,
                                },
                                Bin::Mul => {
                                    let p = u64::from(ha) * u64::from(hb);
                                    if p <= u64::from(u32::MAX) {
                                        p as u32
                                    } else {
                                        u32::MAX
                                    }
                                }
                                Bin::Add => {
                                    let s = u64::from(ha) + u64::from(hb);
                                    if s <= u64::from(u32::MAX) {
                                        s as u32
                                    } else {
                                        u32::MAX
                                    }
                                }
                                Bin::Or | Bin::Xor => {
                                    let top = ha | hb;
                                    if top == 0 {
                                        0
                                    } else {
                                        u32::MAX >> top.leading_zeros()
                                    }
                                }
                                _ => u32::MAX,
                            }
                        }
                        Op::Cast(Cast::ZExt, x) => match self.types[self.type_of(*x).0 as usize] {
                            TypeDef::Int(bits) if bits < 32 => ((1u64 << bits) - 1) as u32,
                            _ => u32::MAX,
                        },
                        Op::Select(_, t, f) => hi_of(&hi, *t).max(hi_of(&hi, *f)),
                        Op::Call(f, args) => match self.funcs[*f as usize].name.as_str() {
                            "dx.op.binary.i32"
                                if args.len() == 3 && self.lv_u32_const(args[0]) == Some(40) =>
                            {
                                hi_of(&hi, args[1]).min(hi_of(&hi, args[2]))
                            }
                            "dx.op.threadIdInGroup.i32" | "dx.op.flattenedThreadIdInGroup.i32" => {
                                1023
                            }
                            "dx.op.waveGetLaneIndex" => 127,
                            _ => u32::MAX,
                        },
                        _ => u32::MAX,
                    };
                    if next > hi[i as usize] {
                        hi[i as usize] = if widen { u32::MAX } else { next };
                        hi_changed = true;
                    }
                }
            }
            if !hi_changed {
                break;
            }
        }

        // Fail closed across all three lattices if any 34-sweep cap failed to converge.
        if h_changed || tz_changed || hi_changed {
            handle_tz.fill(2);
            tz.fill(0);
            hi.fill(u32::MAX);
        }

        (handle_tz, tz, hi)
    }

    fn is_system_table_load(&self, v: V, expected_slot: u8, depth: u8) -> bool {
        if depth > 6 {
            return false;
        }
        let V::Inst(id) = v else { return false };
        match &self.insts[id as usize].op {
            Op::Cast(Cast::Bitcast, inner) => {
                let V::Inst(ext_id) = *inner else {
                    return false;
                };
                let Op::Extract(V::Inst(load_id), 0) = self.insts[ext_id as usize].op else {
                    return false;
                };
                let Op::Call(f, args) = &self.insts[load_id as usize].op else {
                    return false;
                };
                if !self.funcs[*f as usize]
                    .name
                    .starts_with("dx.op.rawBufferLoad")
                {
                    return false;
                }
                args.get(1)
                    .and_then(|&h| self.root_binding_info(h))
                    .is_some_and(|(slot, space, class)| {
                        slot == u32::from(expected_slot) && space == ROOT_CBV_SPACE && class == 0
                    })
            }
            Op::Select(_, t, f) => {
                self.is_system_table_load(*t, expected_slot, depth + 1)
                    && self.is_system_table_load(*f, expected_slot, depth + 1)
            }
            Op::Phi(inc) => {
                !inc.is_empty()
                    && inc
                        .iter()
                        .all(|&(x, _)| self.is_system_table_load(x, expected_slot, depth + 1))
            }
            _ => false,
        }
    }

    /// True when `s` is provably `<= SHIFT_SAFE_MAX` (`0x7fff_0000`), either by
    /// `max_u32` or because it is a host view-shift (`SLOT_SHIFTS` `t253` or
    /// `select(in_heap, t252_word << 4, t253_shift)`).
    fn is_bounded_view_shift(&self, s: V, hi: &[u32], depth: u8) -> bool {
        if depth > 6 {
            return false;
        }
        let max_v = match s {
            V::Const(c) => match &self.consts[c as usize] {
                (ty, Const::Int(x)) if self.is_i32(*ty) => *x as u32,
                _ => u32::MAX,
            },
            V::Inst(i) => hi[i as usize],
            _ => u32::MAX,
        };
        if max_v <= SHIFT_SAFE_MAX {
            return true;
        }
        if self.is_system_table_load(s, SLOT_SHIFTS, 0) {
            return true;
        }
        let V::Inst(id) = s else { return false };
        match &self.insts[id as usize].op {
            Op::Bin(Bin::Shl, w, sh) if self.lv_u32_const(*sh) == Some(4) => {
                self.is_system_table_load(*w, SLOT_TABLES, 0)
            }
            Op::Select(_, t, f) => {
                self.is_bounded_view_shift(*t, hi, depth + 1)
                    && self.is_bounded_view_shift(*f, hi, depth + 1)
            }
            Op::Phi(inc) => {
                !inc.is_empty()
                    && inc
                        .iter()
                        .all(|&(x, _)| self.is_bounded_view_shift(x, hi, depth + 1))
            }
            _ => false,
        }
    }

    fn unpeel_raw_clamp(&self, v: V) -> (V, Option<u32>) {
        let V::Inst(id) = v else { return (v, None) };
        let Op::Call(f, args) = &self.insts[id as usize].op else {
            return (v, None);
        };
        if self.funcs[*f as usize].name == "dx.op.binary.i32"
            && args.len() == 3
            && self.lv_u32_const(args[0]) == Some(40)
        {
            if self.lv_u32_const(args[2]) == Some(RAW_CLAMP_MAX) {
                return (args[1], Some(*f));
            }
            if self.lv_u32_const(args[1]) == Some(RAW_CLAMP_MAX) {
                return (args[2], Some(*f));
            }
        }
        (v, None)
    }

    fn match_shifted(&self, v: V) -> Option<(V, V)> {
        let V::Inst(sel_id) = v else { return None };
        let Op::Select(cond, off_arm, biased_arm) = self.insts[sel_id as usize].op else {
            return None;
        };
        let V::Inst(cmp_id) = cond else { return None };
        let Op::Cmp(pred::IULT, cmp_lhs, shift_cand) = self.insts[cmp_id as usize].op else {
            return None;
        };
        if cmp_lhs != biased_arm {
            return None;
        }
        let V::Inst(add_id) = biased_arm else {
            return None;
        };
        let Op::Bin(Bin::Add, a, b) = self.insts[add_id as usize].op else {
            return None;
        };
        if (a == off_arm && b == shift_cand) || (b == off_arm && a == shift_cand) {
            Some((off_arm, shift_cand))
        } else {
            None
        }
    }

    fn peel_noop_umin(&self, v: V, hi: &[u32]) -> V {
        let V::Inst(id) = v else { return v };
        let Op::Call(f, args) = &self.insts[id as usize].op else {
            return v;
        };
        if self.funcs[*f as usize].name == "dx.op.binary.i32"
            && args.len() == 3
            && self.lv_u32_const(args[0]) == Some(40)
        {
            let hi_val = |x: V| match x {
                V::Const(_) => self.lv_u32_const(x).unwrap_or(u32::MAX),
                V::Inst(i) => hi[i as usize],
                _ => u32::MAX,
            };
            if let Some(k) = self.lv_u32_const(args[2])
                && hi_val(args[1]) <= k
            {
                return args[1];
            }
            if let Some(k) = self.lv_u32_const(args[1])
                && hi_val(args[2]) <= k
            {
                return args[2];
            }
        }
        v
    }

    fn decompose_offset(&self, v: V, tz: &[u8], hi: &[u32], depth: u8) -> (Option<V>, u32) {
        if depth > 8 {
            return (Some(v), 0);
        }
        let v = self.peel_noop_umin(v, hi);
        if let Some(k) = self.lv_u32_const(v) {
            return (None, k);
        }
        let V::Inst(id) = v else {
            return (Some(v), 0);
        };
        let tz_val = |x: V| -> u8 {
            match x {
                V::Const(_) => self.lv_u32_const(x).map_or(0, |u| u.trailing_zeros() as u8),
                V::Inst(i) => tz[i as usize],
                _ => 0,
            }
        };
        match self.insts[id as usize].op {
            Op::Bin(Bin::Add, a, b) => {
                if let Some(k) = self.lv_u32_const(b) {
                    let (base, d) = self.decompose_offset(a, tz, hi, depth + 1);
                    return (base, d.wrapping_add(k));
                }
                if let Some(k) = self.lv_u32_const(a) {
                    let (base, d) = self.decompose_offset(b, tz, hi, depth + 1);
                    return (base, d.wrapping_add(k));
                }
                (Some(v), 0)
            }
            Op::Bin(Bin::Or, a, b) => {
                if let Some(k) = self.lv_u32_const(b) {
                    let ta = tz_val(a);
                    if ta > 0 && (ta >= 32 || k < (1u32 << ta)) {
                        let (base, d) = self.decompose_offset(a, tz, hi, depth + 1);
                        return (base, d.wrapping_add(k));
                    }
                }
                if let Some(k) = self.lv_u32_const(a) {
                    let tb = tz_val(b);
                    if tb > 0 && (tb >= 32 || k < (1u32 << tb)) {
                        let (base, d) = self.decompose_offset(b, tz, hi, depth + 1);
                        return (base, d.wrapping_add(k));
                    }
                }
                (Some(v), 0)
            }
            _ => (Some(v), 0),
        }
    }

    fn view_shift_max(&self, s: V, hi: &[u32], depth: u8) -> Option<u64> {
        if depth > 6 {
            return None;
        }
        if self.is_system_table_load(s, SLOT_SHIFTS, 0) {
            return Some(12);
        }
        match s {
            V::Const(_) => self.lv_u32_const(s).map(u64::from),
            V::Inst(i) => match &self.insts[i as usize].op {
                Op::Select(_, t, f) => {
                    let (t, f) = (*t, *f);
                    Some(
                        self.view_shift_max(t, hi, depth + 1)?
                            .max(self.view_shift_max(f, hi, depth + 1)?),
                    )
                }
                _ => Some(u64::from(hi[i as usize])),
            },
            _ => None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn can_coalesce_span(
        &self,
        base: Option<V>,
        d0: u32,
        span_bytes: u32,
        shift: Option<V>,
        clamped: bool,
        tz: &[u8],
        hi: &[u32],
    ) -> bool {
        if let Some(s) = shift
            && !self.is_bounded_view_shift(s, hi, 0)
        {
            return false;
        }
        let (base_tz, base_hi) = match base {
            None => (32u8, 0u32),
            Some(bv @ V::Const(_)) => match self.lv_u32_const(bv) {
                Some(k) => (k.trailing_zeros() as u8, k),
                None => (0, u32::MAX),
            },
            Some(V::Inst(i)) => (tz[i as usize], hi[i as usize]),
            Some(_) => (0, u32::MAX),
        };
        let in_range = |extra: u64| {
            u64::from(base_hi) + u64::from(d0) + u64::from(span_bytes) + extra
                <= u64::from(RAW_CLAMP_MAX)
        };
        if clamped {
            let extra = match shift {
                None => Some(0),
                Some(s) => self.view_shift_max(s, hi, 0),
            };
            return extra.is_some_and(in_range);
        }
        if in_range(0) {
            return true;
        }
        if base_tz >= 4 && (d0 & 15) + span_bytes < 16 {
            return true;
        }
        if span_bytes == 4 && base_tz >= 3 && (d0 & 7) == 0 {
            return true;
        }
        false
    }

    /// Coalesces same-block contiguous `+4` scalar `mask=1` `rawBufferLoad.f32`
    /// instructions within write-free epochs into `mask=3/7/15` vector loads.
    pub(super) fn vectorize_raw_loads(&mut self) -> bool {
        if self.blocks.is_empty() {
            return false;
        }
        let reached = self.reached();
        let effects = self.effects();
        let (_, tz, hi) = self.compute_lattices(&reached);

        // Verify every use of a candidate scalar `rawBufferLoad.f32` is `Op::Extract(_, 0)`.
        let mut has_ch0_use = vec![false; self.insts.len()];
        let mut bad_use = vec![false; self.insts.len()];
        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &p in &blk.phis {
                for_each_operand(&self.insts[p as usize].op, |v| {
                    if let V::Inst(src) = v {
                        bad_use[src as usize] = true;
                    }
                });
            }
            for &i in &blk.body {
                match &self.insts[i as usize].op {
                    Op::Extract(V::Inst(src), 0) => has_ch0_use[*src as usize] = true,
                    Op::Extract(V::Inst(src), _) => bad_use[*src as usize] = true,
                    op => for_each_operand(op, |v| {
                        if let V::Inst(src) = v {
                            bad_use[src as usize] = true;
                        }
                    }),
                }
            }
            if let Some(Term::CondBr(V::Inst(src), ..)) = blk.term {
                bad_use[src as usize] = true;
            }
        }

        let i32t = self.int(32);
        let i1t = self.int(1);
        let mut consumed = vec![false; self.insts.len()];
        let mut merged_into: Vec<Option<(V, u32)>> = vec![None; self.insts.len()];
        let mut any_merged = false;

        for b in 0..self.blocks.len() {
            if !reached[b] || self.blocks[b].body.len() < 2 {
                continue;
            }
            let old_body = std::mem::take(&mut self.blocks[b].body);

            // Partition `old_body` into write-free epochs `[start..end]`.
            let mut epochs = Vec::new();
            let mut start = 0usize;
            for (pos, &inst_id) in old_body.iter().enumerate() {
                if self.has_effect(&effects, inst_id) {
                    if start < pos {
                        epochs.push((start, pos));
                    }
                    start = pos + 1;
                }
            }
            if start < old_body.len() {
                epochs.push((start, old_body.len()));
            }

            let mut plans_by_pos: HashMap<usize, Vec<CoalescePlan>> = HashMap::default();

            for (ep_start, ep_end) in epochs {
                let mut groups: HashMap<GroupKey, Vec<LoadCand>> = HashMap::default();
                let mut group_order: Vec<GroupKey> = Vec::new();

                for pos in ep_start..ep_end {
                    let inst_id = old_body[pos];
                    if bad_use[inst_id as usize] || !has_ch0_use[inst_id as usize] {
                        continue;
                    }
                    let Op::Call(f, args) = &self.insts[inst_id as usize].op else {
                        continue;
                    };
                    if self.funcs[*f as usize].name != "dx.op.rawBufferLoad.f32"
                        || args.len() != 6
                        || self.lv_u32_const(args[0]) != Some(139)
                        || self.lv_i8_const(args[4]) != Some(1)
                    {
                        continue;
                    }
                    let handle = args[1];
                    let (inner, mut umin_func) = self.unpeel_raw_clamp(args[2]);
                    if umin_func.is_some() && self.peel_noop_umin(args[2], &hi) == inner {
                        umin_func = None;
                    }
                    let load_func = *f;

                    let mut push_cand = |key: GroupKey, delta: u32| {
                        let list = groups.entry(key).or_insert_with(|| {
                            group_order.push(key);
                            Vec::new()
                        });
                        if !list.iter().any(|c| c.delta == delta) {
                            list.push(LoadCand {
                                pos,
                                inst: inst_id,
                                func: load_func,
                                delta,
                            });
                        }
                    };

                    if let Some((off_arm, shift_v)) = self.match_shifted(inner) {
                        let (base, delta) = self.decompose_offset(off_arm, &tz, &hi, 0);
                        push_cand(
                            GroupKey {
                                load_func,
                                handle,
                                base,
                                shift: Some(shift_v),
                                umin_func,
                            },
                            delta,
                        );
                    } else {
                        let (base, delta) = self.decompose_offset(inner, &tz, &hi, 0);
                        push_cand(
                            GroupKey {
                                load_func,
                                handle,
                                base,
                                shift: None,
                                umin_func,
                            },
                            delta,
                        );
                        // `FOLD` simplifies `shifted(0, S)` to `S`; register it
                        // under `(base = None, shift = Some(S), delta = 0)` too.
                        if base == Some(inner)
                            && delta == 0
                            && self.is_bounded_view_shift(inner, &hi, 0)
                        {
                            push_cand(
                                GroupKey {
                                    load_func,
                                    handle,
                                    base: None,
                                    shift: Some(inner),
                                    umin_func,
                                },
                                0,
                            );
                        }
                    }
                }

                for key in &group_order {
                    if let Some(list) = groups.get_mut(key) {
                        list.sort_by_key(|c| c.delta);
                    }
                }

                // Prefer wider vectorization first (4 -> 3 -> 2).
                for target_w in [4usize, 3, 2] {
                    for key in &group_order {
                        let Some(list) = groups.get(key) else {
                            continue;
                        };
                        if list.len() < target_w {
                            continue;
                        }
                        let mut idx = 0usize;
                        while idx + target_w <= list.len() {
                            if consumed[list[idx].inst as usize] {
                                idx += 1;
                                continue;
                            }
                            let d0 = list[idx].delta;
                            let span = 4 * (target_w as u32 - 1);
                            let mut contiguous = true;
                            for lane in 1..target_w {
                                let cand = &list[idx + lane];
                                if consumed[cand.inst as usize]
                                    || u64::from(cand.delta)
                                        != u64::from(d0) + 4 * (lane as u64)
                                {
                                    contiguous = false;
                                    break;
                                }
                            }
                            if !contiguous
                                || !self.can_coalesce_span(
                                    key.base,
                                    d0,
                                    span,
                                    key.shift,
                                    key.umin_func.is_some(),
                                    &tz,
                                    &hi,
                                )
                            {
                                idx += 1;
                                continue;
                            }
                            let slice = &list[idx..idx + target_w];
                            let anchor_pos = slice.iter().map(|c| c.pos).min().unwrap();
                            let last_pos = slice.iter().map(|c| c.pos).max().unwrap();
                            if last_pos - anchor_pos > MAX_COALESCE_INST_SPAN {
                                idx += 1;
                                continue;
                            }
                            let members: Vec<u32> = slice.iter().map(|c| c.inst).collect();
                            for &m in &members {
                                consumed[m as usize] = true;
                            }
                            plans_by_pos.entry(anchor_pos).or_default().push(CoalescePlan {
                                anchor_pos,
                                load_func: slice[0].func,
                                umin_func: key.umin_func,
                                handle: key.handle,
                                base: key.base,
                                d0,
                                shift: key.shift,
                                members,
                            });
                            idx += target_w;
                        }
                    }
                }
            }

            if plans_by_pos.is_empty() {
                self.blocks[b].body = old_body;
                continue;
            }

            any_merged = true;
            let op_139 = self.i32(139);
            let op_40 = self.i32(40);
            let clamp_v = self.i32(RAW_CLAMP_MAX);
            let iu = self.undef(i32t);
            let align4 = self.i32(4);

            let mut new_body = Vec::with_capacity(old_body.len());
            for (pos, &inst_id) in old_body.iter().enumerate() {
                if let Some(plans) = plans_by_pos.remove(&pos) {
                    for plan in plans {
                        debug_assert_eq!(plan.anchor_pos, pos);
                        let ret_ty = self.insts[plan.members[0] as usize].ty;
                        let off0 = match (plan.base, plan.d0) {
                            (None, d) => self.i32(d),
                            (Some(base), 0) => base,
                            (Some(base), d) => {
                                let kd = self.i32(d);
                                self.push_into(&mut new_body, i32t, Op::Bin(Bin::Add, base, kd))
                            }
                        };
                        let shifted = match plan.shift {
                            None => off0,
                            Some(s) if plan.base.is_none() && plan.d0 == 0 => s,
                            Some(s) => {
                                let biased =
                                    self.push_into(&mut new_body, i32t, Op::Bin(Bin::Add, off0, s));
                                let wrapped = self.push_into(
                                    &mut new_body,
                                    i1t,
                                    Op::Cmp(pred::IULT, biased, s),
                                );
                                self.push_into(
                                    &mut new_body,
                                    i32t,
                                    Op::Select(wrapped, off0, biased),
                                )
                            }
                        };
                        let final_off = match plan.umin_func {
                            Some(uf) => self.push_into(
                                &mut new_body,
                                i32t,
                                Op::Call(uf, vec![op_40, shifted, clamp_v]),
                            ),
                            None => shifted,
                        };
                        let mask = self.i8((1u8 << plan.members.len()) - 1);
                        let wide = self.push_into(
                            &mut new_body,
                            ret_ty,
                            Op::Call(
                                plan.load_func,
                                vec![op_139, plan.handle, final_off, iu, mask, align4],
                            ),
                        );
                        merged_into.resize(self.insts.len(), None);
                        for (lane, &old_inst) in plan.members.iter().enumerate() {
                            merged_into[old_inst as usize] = Some((wide, lane as u32));
                        }
                    }
                }
                if inst_id as usize >= consumed.len() || !consumed[inst_id as usize] {
                    new_body.push(inst_id);
                }
            }
            self.blocks[b].body = new_body;
        }

        if any_merged {
            for inst in &mut self.insts {
                if let Op::Extract(V::Inst(src), ch) = &mut inst.op
                    && *ch == 0
                    && let Some(Some((wide, lane))) = merged_into.get(*src as usize).copied()
                {
                    inst.op = Op::Extract(wide, lane);
                }
            }
        }

        any_merged
    }

    /// Upgrades `alignment` on wide `dx.op.rawBufferLoad.*` (`139`) and
    /// `dx.op.rawBufferStore.*` (`140`) calls to `8` or `16` when both the
    /// handle's hardware base and the byte offset are provably aligned.
    pub(super) fn propagate_raw_alignment(&mut self) -> usize {
        if self.blocks.is_empty() {
            return 0;
        }
        let reached = self.reached();
        let (handle_tz, tz, _) = self.compute_lattices(&reached);

        let htz_of = |v: V| -> u8 {
            match v {
                V::Inst(i) => handle_tz.get(i as usize).copied().unwrap_or(2),
                _ => 2,
            }
        };
        let otz_of = |v: V| -> u8 {
            match v {
                V::Const(_) => self.lv_u32_const(v).map_or(0, |u| u.trailing_zeros() as u8),
                V::Inst(i) => tz.get(i as usize).copied().unwrap_or(0),
                _ => 0,
            }
        };

        let mut upgrades: Vec<(u32, usize, u32)> = Vec::new();
        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &i in &blk.body {
                let Op::Call(f, args) = &self.insts[i as usize].op else {
                    continue;
                };
                let fname = self.funcs[*f as usize].name.as_str();
                let (mask_idx, align_idx) = if fname.starts_with("dx.op.rawBufferLoad")
                    && args.len() == 6
                    && self.lv_u32_const(args[0]) == Some(139)
                {
                    (4usize, 5usize)
                } else if fname.starts_with("dx.op.rawBufferStore")
                    && args.len() == 10
                    && self.lv_u32_const(args[0]) == Some(140)
                {
                    (8usize, 9usize)
                } else {
                    continue;
                };
                let Some(mask) = self.lv_i8_const(args[mask_idx]).map(|m| m & 0xf) else {
                    continue;
                };
                let Some(cur_align) = self.lv_u32_const(args[align_idx]) else {
                    continue;
                };
                let eff_tz = htz_of(args[1]).min(otz_of(args[2])).min(4);
                let target_align = match mask {
                    3 => {
                        if eff_tz >= 3 {
                            8
                        } else {
                            4
                        }
                    }
                    7 | 15 => {
                        if eff_tz >= 4 {
                            16
                        } else if eff_tz >= 3 {
                            8
                        } else {
                            4
                        }
                    }
                    _ => 4,
                };
                if target_align > cur_align {
                    upgrades.push((i, align_idx, target_align));
                }
            }
        }

        let count = upgrades.len();
        for (inst_id, align_idx, target_align) in upgrades {
            let align_v = self.i32(target_align);
            if let Op::Call(_, args) = &mut self.insts[inst_id as usize].op {
                args[align_idx] = align_v;
            }
        }
        count
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emit::bitcode::Attr;
    use crate::emit::shader::{SLOT_MEMORY, Shader};

    fn raw_loads(m: &Module) -> Vec<(u8, u32)> {
        let reached = m.reached();
        let mut out = Vec::new();
        for (b, blk) in m.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &i in &blk.body {
                if let Op::Call(f, args) = &m.insts[i as usize].op
                    && m.funcs[*f as usize].name == "dx.op.rawBufferLoad.f32"
                {
                    let mask = m.lv_i8_const(args[4]).unwrap();
                    let align = m.lv_u32_const(args[5]).unwrap();
                    out.push((mask, align));
                }
            }
        }
        out
    }

    fn clamped_pair_masks(base_mask: Option<u32>, offsets: [u32; 2]) -> Vec<u8> {
        let mut s = Shader::new(false);
        s.threads = Some([64, 1, 1]);
        let b = s.entry;
        let zero = s.m.i32(0);
        let tid = s.op(b, "threadId.i32", Attr::ReadNone, s.t.i32, 93, &[zero]);
        let srv = s.root_srv_handle(1);
        let u = s.m.undef(s.t.i32);
        let m1 = s.m.i8(1);
        let al4 = s.m.i32(4);
        let four = s.m.i32(4);
        let limit = s.m.i32(RAW_CLAMP_MAX);
        let ret_i32 = s.m.named_struct("dx.types.ResRet.i32", vec![s.t.i32; 5]);
        let raw = s.op(b, "rawBufferLoad.i32", Attr::ReadOnly, ret_i32, 139, &[srv, tid, u, m1, al4]);
        let mut word = s.m.extract(b, raw, 0);
        if let Some(mask) = base_mask {
            let mask_v = s.m.i32(mask);
            word = s.m.bin(b, Bin::And, word, mask_v);
        }
        let base = s.m.bin(b, Bin::Shl, word, four);
        for k in offsets {
            let kv = s.m.i32(k);
            let addr = s.m.bin(b, Bin::Add, base, kv);
            let clamped = s.op(b, "binary.i32", Attr::ReadNone, s.t.i32, 40, &[addr, limit]);
            let ld = s.op(b, "rawBufferLoad.f32", Attr::ReadOnly, s.t.res_ret, 139, &[srv, clamped, u, m1, al4]);
            s.m.extract(b, ld, 0);
        }
        s.m.terminate(b, Term::Ret);
        s.m.vectorize_raw_loads();
        raw_loads(&s.m).into_iter().map(|(mask, _)| mask).collect()
    }

    #[test]
    fn vectorizer_keeps_clamped_loads_apart_unless_the_clamp_is_proven_inactive() {
        for offsets in [[0, 4], [8, 12], [80, 84], [92, 96]] {
            assert_eq!(clamped_pair_masks(None, offsets), vec![1, 1], "{offsets:?}");
            assert_eq!(clamped_pair_masks(Some(0xFFFF), offsets), vec![3], "{offsets:?}");
        }
    }

    #[test]
    fn alignment_proof_distinguishes_aligned_heap_uav_and_unaligned_title_srv_or_shifted() {
        let mut s = Shader::new(false);
        s.threads = Some([64, 1, 1]);
        let b = s.entry;
        let zero = s.m.i32(0);
        let undef = s.m.undef(s.t.i32);
        let four = s.m.i32(4);
        let mask15 = s.m.i8(15);
        let mask3 = s.m.i8(3);

        // 1. Heap handle at 16B-aligned offset => upgrades to align=16.
        let slot = s.m.i32(12);
        let h_heap = s.heap_handle(b, slot, false, false, (11, 0));
        let off_16 = s.m.i32(64);
        let l_heap = s.op(
            b,
            "rawBufferLoad.f32",
            Attr::ReadOnly,
            s.t.res_ret,
            139,
            &[h_heap, off_16, undef, mask15, four],
        );
        let v0a = s.m.extract(b, l_heap, 0);
        let v0b = s.m.extract(b, l_heap, 1);
        let v0c = s.m.extract(b, l_heap, 2);
        let v0d = s.m.extract(b, l_heap, 3);
        let v0ab = s.m.bin(b, Bin::Add, v0a, v0b);
        let v0cd = s.m.bin(b, Bin::Add, v0c, v0d);
        let v0 = s.m.bin(b, Bin::Add, v0ab, v0cd);

        // 2. System Root SRV (SLOT_MEMORY = 254) at 8B-aligned offset => align=8.
        let h_sys = s.root_srv_handle(SLOT_MEMORY);
        let tid = s.op(b, "flattenedThreadIdInGroup.i32", Attr::ReadNone, s.t.i32, 96, &[]);
        let k3 = s.m.i32(3);
        let off_8 = s.m.bin(b, Bin::Shl, tid, k3);
        let l_sys = s.op(
            b,
            "rawBufferLoad.f32",
            Attr::ReadOnly,
            s.t.res_ret,
            139,
            &[h_sys, off_8, undef, mask3, four],
        );
        let v1a = s.m.extract(b, l_sys, 0);
        let v1b = s.m.extract(b, l_sys, 1);
        let v1 = s.m.bin(b, Bin::Add, v1a, v1b);

        // 3. Title Root SRV (slot 3 < 252) at byte 0 => MUST stay align=4.
        let h_title = s.root_srv_handle(3);
        let l_title = s.op(
            b,
            "rawBufferLoad.f32",
            Attr::ReadOnly,
            s.t.res_ret,
            139,
            &[h_title, zero, undef, mask15, four],
        );
        let v2a = s.m.extract(b, l_title, 0);
        let v2b = s.m.extract(b, l_title, 1);
        let v2c = s.m.extract(b, l_title, 2);
        let v2d = s.m.extract(b, l_title, 3);
        let v2ab = s.m.bin(b, Bin::Add, v2a, v2b);
        let v2cd = s.m.bin(b, Bin::Add, v2c, v2d);
        let v2 = s.m.bin(b, Bin::Add, v2ab, v2cd);

        // 4. Heap handle with runtime t253 shift => MUST stay align=4.
        let h_shifts = s.root_srv_handle(SLOT_SHIFTS);
        let mask1 = s.m.i8(1);
        let shift_load = s.op(
            b,
            "rawBufferLoad.f32",
            Attr::ReadOnly,
            s.t.res_ret,
            139,
            &[h_shifts, zero, undef, mask1, four],
        );
        let shift_f = s.m.extract(b, shift_load, 0);
        let shift_i = s.m.cast(b, Cast::Bitcast, shift_f, s.t.i32);
        let off_unaligned = s.m.bin(b, Bin::Add, off_16, shift_i);
        let l_shifted = s.op(
            b,
            "rawBufferLoad.f32",
            Attr::ReadOnly,
            s.t.res_ret,
            139,
            &[h_heap, off_unaligned, undef, mask15, four],
        );
        let v3a = s.m.extract(b, l_shifted, 0);
        let v3b = s.m.extract(b, l_shifted, 1);
        let v3c = s.m.extract(b, l_shifted, 2);
        let v3d = s.m.extract(b, l_shifted, 3);
        let v3ab = s.m.bin(b, Bin::Add, v3a, v3b);
        let v3cd = s.m.bin(b, Bin::Add, v3c, v3d);
        let v3 = s.m.bin(b, Bin::Add, v3ab, v3cd);

        // 5. Root UAV store at 16B-aligned offset => upgrades rawBufferStore align=16.
        let h_uav = s.root_uav_handle(0);
        let sum01 = s.m.bin(b, Bin::Add, v0, v1);
        let sum23 = s.m.bin(b, Bin::Add, v2, v3);
        let vi0 = s.m.cast(b, Cast::Bitcast, sum01, s.t.i32);
        let vi1 = s.m.cast(b, Cast::Bitcast, sum23, s.t.i32);
        s.op(
            b,
            "rawBufferStore.i32",
            Attr::NoUnwind,
            s.t.void,
            140,
            &[h_uav, off_16, undef, vi0, vi1, vi0, vi1, mask15, four],
        );
        s.m.terminate(b, Term::Ret);

        s.m.propagate_raw_alignment();

        assert_eq!(
            raw_loads(&s.m),
            vec![(15, 16), (3, 8), (15, 4), (1, 4), (15, 4)]
        );
        let store_aligns: Vec<u32> = s
            .m
            .blocks[b]
            .body
            .iter()
            .filter_map(|&i| match &s.m.insts[i as usize].op {
                Op::Call(f, args) if s.m.funcs[*f as usize].name == "dx.op.rawBufferStore.i32" => {
                    s.m.lv_u32_const(args[9])
                }
                _ => None,
            })
            .collect();
        assert_eq!(store_aligns, vec![16]);
    }

    #[test]
    fn coalesces_contiguous_scalar_runs_and_preserves_store_and_barrier_ordering() {
        let mut s = Shader::new(false);
        s.threads = Some([64, 1, 1]);
        let b = s.entry;
        let undef = s.m.undef(s.t.i32);
        let four = s.m.i32(4);
        let mask1 = s.m.i8(1);

        let slot = s.m.i32(5);
        let h_heap = s.heap_handle(b, slot, false, false, (11, 0));
        let h_uav = s.root_uav_handle(0);

        // Four contiguous scalar loads at 32, 36, 40, 44 => coalesces into 1x (mask=15, align=16).
        let mut vals = Vec::new();
        for off in [32u32, 36, 40, 44] {
            let at = s.m.i32(off);
            let r = s.op(
                b,
                "rawBufferLoad.f32",
                Attr::ReadOnly,
                s.t.res_ret,
                139,
                &[h_heap, at, undef, mask1, four],
            );
            vals.push(s.m.extract(b, r, 0));
        }

        // Two scalar loads split by a barrier => must NOT coalesce across the barrier.
        let at64 = s.m.i32(64);
        let r_pre = s.op(
            b,
            "rawBufferLoad.f32",
            Attr::ReadOnly,
            s.t.res_ret,
            139,
            &[h_heap, at64, undef, mask1, four],
        );
        vals.push(s.m.extract(b, r_pre, 0));

        let mode = s.m.i32(9);
        s.op(b, "barrier", Attr::NoDuplicate, s.t.void, 80, &[mode]);

        let at68 = s.m.i32(68);
        let r_post = s.op(
            b,
            "rawBufferLoad.f32",
            Attr::ReadOnly,
            s.t.res_ret,
            139,
            &[h_heap, at68, undef, mask1, four],
        );
        vals.push(s.m.extract(b, r_post, 0));

        // Store the values to keep them live.
        let off0 = s.m.i32(0);
        let mask15 = s.m.i8(15);
        let s0 = s.m.cast(b, Cast::Bitcast, vals[0], s.t.i32);
        let s1 = s.m.cast(b, Cast::Bitcast, vals[1], s.t.i32);
        let s2 = s.m.cast(b, Cast::Bitcast, vals[2], s.t.i32);
        let s3 = s.m.cast(b, Cast::Bitcast, vals[3], s.t.i32);
        s.op(
            b,
            "rawBufferStore.i32",
            Attr::NoUnwind,
            s.t.void,
            140,
            &[h_uav, off0, undef, s0, s1, s2, s3, mask15, four],
        );
        s.m.terminate(b, Term::Ret);

        assert!(s.m.vectorize_raw_loads());
        s.m.propagate_raw_alignment();
        assert_eq!(raw_loads(&s.m), vec![(15, 16), (1, 4), (1, 4)]);
        assert!(s.m.well_formed().is_ok());
    }

    #[test]
    fn non_ch0_extract_blocks_coalescing() {
        let mut s = Shader::new(false);
        let b = s.entry;
        let undef = s.m.undef(s.t.i32);
        let four = s.m.i32(4);
        let mask1 = s.m.i8(1);
        let slot = s.m.i32(5);
        let h_heap = s.heap_handle(b, slot, false, false, (11, 0));
        let off0 = s.m.i32(0);
        let off4 = s.m.i32(4);
        let r0 = s.op(b, "rawBufferLoad.f32", Attr::ReadOnly, s.t.res_ret, 139, &[h_heap, off0, undef, mask1, four]);
        let r1 = s.op(b, "rawBufferLoad.f32", Attr::ReadOnly, s.t.res_ret, 139, &[h_heap, off4, undef, mask1, four]);
        s.m.extract(b, r0, 0);
        s.m.extract(b, r1, 0);
        // Channel 4 (status word) use forbids coalescing r1.
        s.m.extract(b, r1, 4);
        s.m.terminate(b, Term::Ret);

        assert!(!s.m.vectorize_raw_loads());
        assert_eq!(raw_loads(&s.m), vec![(1, 4), (1, 4)]);
    }
}
