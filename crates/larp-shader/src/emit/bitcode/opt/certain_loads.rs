//! Intra-block latency-aware load/arithmetic scheduling (`>= 64` insts) and
//! register-narrowing check (`sinking_narrows`).

use super::{Const, Module, Op, V, for_each_operand};
use crate::emit::shader::{ROOT_CBV_SPACE, SLOT_MEMORY};

impl Module {
    /// Returns `true` when sinking `load` into `target` frees strictly more
    /// values than operand lifetimes it would stretch across `target`.
    #[allow(dead_code)]
    pub(super) fn sinking_narrows(
        &self,
        load: u32,
        freed: usize,
        target: usize,
        use_sites: &[Vec<(u32, usize)>],
        idom: &[usize],
    ) -> bool {
        let mut stretched: Vec<u32> = Vec::new();
        for_each_operand(&self.insts[load as usize].op, |v| {
            if let V::Inst(source) = v
                && !stretched.contains(&source)
                && !use_sites[source as usize]
                    .iter()
                    .any(|&(user, at)| user != load && super::pressure::dominates(idom, target, at))
            {
                stretched.push(source);
            }
        });
        freed > stretched.len()
    }

    fn is_handle_call_inst(&self, id: u32) -> bool {
        matches!(
            &self.insts[id as usize].op,
            Op::Call(f, _)
                if matches!(
                    self.funcs[*f as usize].name.as_str(),
                    "dx.op.createHandle"
                        | "dx.op.createHandleFromBinding"
                        | "dx.op.createHandleFromHeap"
                        | "dx.op.annotateHandle"
                )
        )
    }

    fn is_ro_handle(&self, h: V) -> bool {
        let V::Inst(id) = h else { return false };
        let Op::Call(f, args) = &self.insts[id as usize].op else {
            return false;
        };
        match self.funcs[*f as usize].name.as_str() {
            "dx.op.annotateHandle" => {
                let Some(&V::Const(props)) = args.get(2) else {
                    return false;
                };
                let Const::Aggregate(fields) = &self.consts[props as usize].1 else {
                    return false;
                };
                let Some(&kind_c) = fields.first() else {
                    return false;
                };
                if !matches!(
                    self.int_k(V::Const(kind_c)),
                    Some((32, k)) if (k & 0x7000) == 0 && (1..=13).contains(&(k & 0xff))
                ) {
                    return false;
                }
                if let Some(&V::Inst(inner)) = args.get(1)
                    && let Op::Call(inner_f, _) = &self.insts[inner as usize].op
                    && self.funcs[*inner_f as usize].name == "dx.op.createHandleFromBinding"
                {
                    return self.is_ro_handle(V::Inst(inner));
                }
                true
            }
            "dx.op.createHandleFromBinding" => {
                let Some(&V::Const(bind)) = args.get(1) else {
                    return false;
                };
                let Const::Aggregate(fields) = &self.consts[bind as usize].1 else {
                    return false;
                };
                let Some(&class_c) = fields.get(3) else {
                    return false;
                };
                if !matches!(self.int_k(V::Const(class_c)), Some((_, 0 | 2))) {
                    return false;
                }
                let is_slot_memory = matches!(
                    (
                        fields.first().and_then(|&c| self.int_k(V::Const(c))),
                        fields.get(1).and_then(|&c| self.int_k(V::Const(c))),
                        fields.get(2).and_then(|&c| self.int_k(V::Const(c))),
                    ),
                    (Some((_, first)), Some((_, last)), Some((_, space)))
                        if space == u64::from(ROOT_CBV_SPACE)
                            && first <= u64::from(SLOT_MEMORY)
                            && u64::from(SLOT_MEMORY) <= last
                );
                !is_slot_memory
            }
            _ => false,
        }
    }

    pub(super) fn local_loads(&mut self, pad: usize) {
        self.schedule_local(pad, false);
    }

    pub(super) fn local_arithmetic(&mut self, pad: usize) {
        self.schedule_local(pad, true);
    }

    // Walk backwards to schedule each movable definition no later than
    // its first rescheduled use or the next write. External uses (including
    // successor PHI edges) need the value at block end. Stable ties retain
    // SSA order. The padding is scheduling slack for memory latency.
    fn schedule_local(&mut self, pad: usize, arithmetic: bool) {
        let effects = self.effects();
        let mut earliest = vec![usize::MAX; self.insts.len()];
        let mut slot = vec![0; self.insts.len()];
        for b in 0..self.blocks.len() {
            let mut body = std::mem::take(&mut self.blocks[b].body);
            if body.len() >= 64 {
                for &id in &body {
                    earliest[id as usize] = body.len();
                }
                let mut fence = body.len();
                let mut changed = false;
                for (pos, &id) in body.iter().enumerate().rev() {
                    let i = id as usize;
                    let op = &self.insts[i].op;
                    let delay = if self.has_effect(&effects, id) {
                        fence = pos;
                        None
                    } else if arithmetic {
                        // Moving only SSA expressions preserves memory and wave operation order.
                        matches!(
                            op,
                            Op::Bin(..)
                                | Op::Cast(..)
                                | Op::Cmp(..)
                                | Op::Select(..)
                                | Op::Extract(..)
                        )
                        .then_some(pad)
                    } else if matches!(op, Op::Extract(..)) || self.is_handle_call_inst(id) {
                        Some(0)
                    } else if let Op::Call(f, args) = op
                        && (self.funcs[*f as usize]
                            .name
                            .starts_with("dx.op.cbufferLoadLegacy.")
                            || (self.funcs[*f as usize]
                                .name
                                .starts_with("dx.op.rawBufferLoad.")
                                && args.get(1).is_some_and(|&h| self.is_ro_handle(h))))
                    {
                        Some(pad)
                    } else {
                        None
                    };
                    slot[i] = if let Some(delay) = delay {
                        earliest[i].saturating_sub(delay).min(fence).max(pos)
                    } else {
                        pos
                    };
                    changed |= slot[i] != pos;
                    for_each_operand(op, |v| {
                        if let V::Inst(x) = v {
                            earliest[x as usize] = earliest[x as usize].min(slot[i]);
                        }
                    });
                }
                if changed {
                    body.sort_by_key(|&id| slot[id as usize]);
                }
            }
            self.blocks[b].body = body;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Attr, Bin, Term};
    use super::*;
    use crate::emit::shader::{SLOT_TABLES, Shader};

    struct Lab {
        s: Shader,
        zero: V,
        undef: V,
        mask: V,
        align: V,
    }

    fn lab() -> Lab {
        let mut s = Shader::new(false);
        let zero = s.m.i32(0);
        let undef = s.m.undef(s.t.i32);
        let mask = s.m.i8(1);
        let align = s.m.i32(4);
        Lab {
            s,
            zero,
            undef,
            mask,
            align,
        }
    }

    impl Lab {
        fn load(&mut self, block: usize, index: V) -> V {
            let handle = self.s.root_srv_handle(SLOT_TABLES);
            let args = [handle, index, self.undef, self.mask, self.align];
            self.s.op(
                block,
                "rawBufferLoad.f32",
                Attr::ReadOnly,
                self.s.t.res_ret,
                139,
                &args,
            )
        }

        fn fields(&mut self, block: usize, load: V, count: u32) -> Vec<V> {
            (0..count)
                .map(|field| self.s.m.extract(block, load, field))
                .collect()
        }

        fn store(&mut self, block: usize, values: &[V]) {
            let handle = self.s.root_uav_handle(0);
            let mut args = vec![handle, self.zero, self.undef];
            args.extend((0..4).map(|lane| values.get(lane).copied().unwrap_or(self.undef)));
            args.extend([self.mask, self.align]);
            self.s.op(
                block,
                "rawBufferStore.f32",
                Attr::NoUnwind,
                self.s.t.void,
                140,
                &args,
            );
        }

        fn magnitude(&mut self, block: usize, value: V) -> V {
            self.s.op(
                block,
                "unary.f32",
                Attr::ReadNone,
                self.s.t.f32,
                6,
                &[value],
            )
        }

        fn thread(&mut self, block: usize) -> V {
            self.s.op(
                block,
                "flattenedThreadIdInGroup.i32",
                Attr::ReadNone,
                self.s.t.i32,
                96,
                &[],
            )
        }
    }

    fn position(m: &Module, b: usize, v: V) -> usize {
        m.blocks[b]
            .body
            .iter()
            .position(|&id| V::Inst(id) == v)
            .unwrap()
    }

    #[test]
    fn local_arithmetic_respects_effects_and_preserves_order_at_a_shared_use() {
        let mut lab = lab();
        let b = lab.s.entry;
        let load = lab.load(b, lab.zero);
        let field = lab.fields(b, load, 1)[0];
        let neg_zero = lab.s.m.f32(0x8000_0000);
        let nan = lab.s.m.f32(0x7fc0_1234);
        let x = lab.s.m.bin(b, Bin::Add, field, neg_zero);
        let y = lab.s.m.bin(b, Bin::Mul, x, nan);
        let marker = lab.thread(b);
        lab.store(b, &[field]);
        let write = V::Inst(*lab.s.m.blocks[b].body.last().unwrap());
        let next = lab.load(b, lab.zero);
        for _ in 0..80 {
            lab.thread(b);
        }
        let consumer = lab.magnitude(b, y);
        lab.store(b, &[consumer]);
        lab.s.m.terminate(b, Term::Ret);
        let m = &mut lab.s.m;
        m.local_arithmetic(0);
        assert!(m.well_formed().is_ok());
        let order = [load, marker, field, x, y, write, next, consumer];
        assert!(
            order
                .windows(2)
                .all(|p| position(m, b, p[0]) < position(m, b, p[1]))
        );
        assert!(matches!(m.op_of(x), Some(Op::Bin(Bin::Add, a, k)) if *a == field && *k == neg_zero));
        assert!(matches!(m.op_of(y), Some(Op::Bin(Bin::Mul, a, k)) if *a == x && *k == nan));
    }

    #[test]
    fn local_loads_stop_at_the_first_consumer_and_keep_their_address() {
        for pad in [0, 8, 48, usize::MAX] {
            let mut lab = lab();
            let b = lab.s.entry;
            let addr = lab.thread(b);
            let load = lab.load(b, addr);
            let field = lab.fields(b, load, 1)[0];
            for _ in 0..80 {
                lab.thread(b);
            }
            let first = lab.magnitude(b, field);
            let last = lab.magnitude(b, field);
            lab.store(b, &[first, last]);
            lab.s.m.terminate(b, Term::Ret);
            let before = position(&lab.s.m, b, load);
            lab.s.m.local_loads(pad);
            let m = &lab.s.m;
            assert!(m.well_formed().is_ok());
            let after = position(m, b, load);
            assert!(position(m, b, addr) < after);
            assert!(after < position(m, b, field));
            assert!(position(m, b, field) < position(m, b, first));
            if pad == usize::MAX {
                assert_eq!(after, before);
            } else {
                assert!(after > before);
            }
        }
    }

    #[test]
    fn local_loads_cannot_cross_writes_or_escape_a_small_block() {
        for count in [0, 80] {
            let mut lab = lab();
            let b = lab.s.entry;
            let load = lab.load(b, lab.zero);
            let field = lab.fields(b, load, 1)[0];
            let marker = lab.thread(b);
            let fill = lab.s.m.f32(1.0f32.to_bits());
            lab.store(b, &[fill]);
            let write = V::Inst(*lab.s.m.blocks[b].body.last().unwrap());
            for _ in 0..count {
                lab.thread(b);
            }
            lab.store(b, &[field]);
            lab.s.m.terminate(b, Term::Ret);
            let before = lab.s.m.blocks[b].body.clone();
            lab.s.m.local_loads(0);
            let m = &lab.s.m;
            assert!(m.well_formed().is_ok());
            assert!(position(m, b, load) < position(m, b, write));
            if count == 0 {
                assert_eq!(before, m.blocks[b].body);
            } else {
                assert!(position(m, b, marker) < position(m, b, load));
            }
        }
    }

    #[test]
    fn sinking_narrows_requires_net_register_reduction() {
        let mut lab = lab();
        let b = lab.s.entry;
        let idx = lab.thread(b);
        let load = lab.load(b, idx);
        let V::Inst(load_id) = load else { unreachable!() };
        let use_sites = vec![Vec::new(); lab.s.m.insts.len()];
        let idom = vec![0];
        // Two instruction operands (`handle`, `idx`) would be stretched; freeing 2 is not strictly better, freeing 3 is.
        assert!(!lab.s.m.sinking_narrows(load_id, 2, 0, &use_sites, &idom));
        assert!(lab.s.m.sinking_narrows(load_id, 3, 0, &use_sites, &idom));
    }
}
