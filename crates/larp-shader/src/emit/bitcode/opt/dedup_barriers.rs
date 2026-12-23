//! Redundant back-to-back identical `dx.op.barrier` elimination
//! (`LARP_OPT_DEDUP_BARRIERS`, default ON; `0` disables).
//!
//! Removes a `dx.op.barrier(mode)` when an identical constant-`mode`
//! `dx.op.barrier(mode)` immediately preceded it in the same basic block with
//! zero memory, group-shared, lane-dependent, derivative, or side-effecting
//! instructions between them. Preserves the exact barrier flags of the
//! surviving barrier.

use super::{Attr, Module, Op};
use crate::emit::bitcode::passes::switch_default_on;

pub(super) fn dedup_barriers_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| switch_default_on("LARP_OPT_DEDUP_BARRIERS"))
}

impl Module {
    /// Removes back-to-back identical constant-mode `dx.op.barrier` calls in
    /// the same basic block when no memory, group-shared, lane-dependent, or
    /// side-effecting instruction stands between them.
    pub(super) fn dedup_barriers(&mut self) -> bool {
        if self.blocks.is_empty() {
            return false;
        }
        let reached = self.reached();
        let mut changed = false;
        for (b, &is_reached) in reached.iter().enumerate() {
            if !is_reached || self.blocks[b].body.len() < 2 {
                continue;
            }
            let mut last_barrier: Option<u32> = None;
            let body = std::mem::take(&mut self.blocks[b].body);
            let mut kept = Vec::with_capacity(body.len());
            for i in body {
                match &self.insts[i as usize].op {
                    Op::Call(f, args) if self.funcs[*f as usize].name == "dx.op.barrier" => {
                        let mode = args
                            .get(1)
                            .and_then(|&v| self.int_k(v))
                            .map(|(_, k)| k as u32);
                        if let Some(m) = mode {
                            if last_barrier == Some(m) {
                                changed = true;
                                continue;
                            }
                            last_barrier = Some(m);
                        } else {
                            last_barrier = None;
                        }
                    }
                    Op::Load(_) | Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) => {
                        last_barrier = None;
                    }
                    Op::Call(f, args) => {
                        let pure_attr = self.funcs[*f as usize].attr == Some(Attr::ReadNone);
                        if !pure_attr || self.is_derivative_call(*f, args) {
                            last_barrier = None;
                        }
                    }
                    Op::Bin(..)
                    | Op::Cast(..)
                    | Op::Cmp(..)
                    | Op::Select(..)
                    | Op::Extract(..)
                    | Op::Gep(..)
                    | Op::Phi(_) => {}
                }
                kept.push(i);
            }
            self.blocks[b].body = kept;
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Attr, Bin, Term};
    use super::*;
    use crate::emit::shader::Shader;

    fn count_barriers(m: &Module, b: usize) -> Vec<u32> {
        m.blocks[b]
            .body
            .iter()
            .filter_map(|&i| {
                let Op::Call(f, args) = &m.insts[i as usize].op else { return None };
                if m.funcs[*f as usize].name != "dx.op.barrier" {
                    return None;
                }
                args.get(1).and_then(|&v| m.int_k(v)).map(|(_, k)| k as u32)
            })
            .collect()
    }

    #[test]
    fn dedups_identical_back_to_back_barriers_preserving_flags() {
        for mode in [1u32, 8, 9, 11] {
            let mut s = Shader::new(false);
            let b = s.entry;
            let k = s.m.i32(mode);
            let k1 = s.m.i32(1);
            s.op(b, "barrier", Attr::NoUnwind, s.t.void, 80, &[k]);
            let _ = s.m.bin(b, Bin::Add, k, k1);
            s.op(b, "barrier", Attr::NoUnwind, s.t.void, 80, &[k]);
            s.m.terminate(b, Term::Ret);

            assert!(s.m.dedup_barriers());
            assert!(s.m.well_formed().is_ok());
            assert_eq!(count_barriers(&s.m, b), vec![mode]);
        }
    }

    #[test]
    fn preserves_barriers_with_different_flags_or_intervening_memory_or_derivatives() {
        // Different mode bits.
        let mut s = Shader::new(false);
        let b = s.entry;
        let k9 = s.m.i32(9);
        let k11 = s.m.i32(11);
        s.op(b, "barrier", Attr::NoUnwind, s.t.void, 80, &[k9]);
        s.op(b, "barrier", Attr::NoUnwind, s.t.void, 80, &[k11]);
        s.m.terminate(b, Term::Ret);
        assert!(!s.m.dedup_barriers());
        assert_eq!(count_barriers(&s.m, b), vec![9, 11]);

        // Intervening LDS store / load.
        for is_store in [true, false] {
            let mut s = Shader::new(false);
            let b = s.entry;
            let ptr = s.m.global("lds", s.t.i32, 3);
            let k9 = s.m.i32(9);
            s.op(b, "barrier", Attr::NoUnwind, s.t.void, 80, &[k9]);
            if is_store {
                s.m.store(b, ptr, k9);
            } else {
                let _ = s.m.load(b, ptr);
            }
            s.op(b, "barrier", Attr::NoUnwind, s.t.void, 80, &[k9]);
            s.m.terminate(b, Term::Ret);
            assert!(!s.m.dedup_barriers());
            assert_eq!(count_barriers(&s.m, b), vec![9, 9]);
        }

        // Intervening derivative (ReadNone attr, but lane-dependent).
        let mut s = Shader::new(false);
        let b = s.entry;
        let k9 = s.m.i32(9);
        let f0 = s.m.f32(1.0f32.to_bits());
        s.op(b, "barrier", Attr::NoUnwind, s.t.void, 80, &[k9]);
        let _ = s.op(b, "unary.f32", Attr::ReadNone, s.t.f32, 83, &[f0]);
        s.op(b, "barrier", Attr::NoUnwind, s.t.void, 80, &[k9]);
        s.m.terminate(b, Term::Ret);
        assert!(!s.m.dedup_barriers());
        assert_eq!(count_barriers(&s.m, b), vec![9, 9]);
    }
}
