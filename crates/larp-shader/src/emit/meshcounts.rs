//! A mesh program's own counts in place of the declared maxima
//! (LARP_MESH_EXACT, super::super::meshexact): the lowering's side.
//!
//! - mesh_counts_at runs at the exit of the plan's block D, which every lane
//!   runs once before any export: it makes the count call and the culls there.
//! - The exports read the counts there (mesh_check_primitive and the guard in
//!   export).
//! - mesh_pre_cull culls the primitives below the count before any lane
//!   exports its own.

use super::super::bitcode::{Attr, Bin, V, pred};
use super::super::meshexact::MeshExact;
use super::{Lower, Why};

impl Lower<'_> {
    /// Whether the count call and the culls wait for the plan's block
    /// (LARP_MESH_EXACT=1 and a plan that holds). First drops a plan whose
    /// block lies behind a branch a stripped form left out, or not every
    /// lane runs.
    pub(super) fn mesh_exact_live(&mut self) -> bool {
        if let Some(plan) = self.mesh_plan {
            let gone = self.inner.get(plan.block).copied().flatten().is_some();
            if gone || !self.all_lanes(plan.block) {
                self.mesh_plan = None;
            }
        }
        self.mesh_mode == MeshExact::Live && self.mesh_plan.is_some()
    }

    /// At the exit of the plan's block (the current block): the program's
    /// own counts, clamped to the declared maxima, and the call.
    pub(super) fn mesh_counts_at(&mut self) -> Result<(), Why> {
        let Some(plan) = self.mesh_plan else { return Ok(()) };
        let mesh = self.s.mesh.ok_or("mesh counts outside a mesh program")?;
        let counts = match (self.i32_of(plan.vertices), self.i32_of(plan.primitives)) {
            (Ok(v), Ok(p)) => Some((v, p)),
            _ => None,
        };
        let Some((vr, pr)) = counts else {
            // No value to take: the maxima, as without the switch (the call
            // here, at the plan's block, which still dominates every export).
            self.mesh_plan = None;
            let void = self.s.t.void;
            let (v, p) = (self.s.m.i32(mesh.max_vertices), self.s.m.i32(mesh.max_primitives));
            let c = self.cur;
            self.s
                .op(c, "setMeshOutputCounts", Attr::NoUnwind, void, 168, &[v, p]);
            self.mesh_pre_cull(mesh, p, false);
            return Ok(());
        };
        let c = self.cur;
        let fold_nv_w32 = super::super::meshexact::mesh_fold_on()
            && super::super::host_uses_wave32()
            && !crate::emit::host_is_amd();
        let single_wave32 = fold_nv_w32 && self.s.threads.is_some_and(|t| t[0] <= 32);
        let (v, p) = if fold_nv_w32 {
            let v = fold_clamped_count(&mut self.s, c, vr, mesh.max_vertices, single_wave32);
            let p = fold_clamped_count(&mut self.s, c, pr, mesh.max_primitives, single_wave32);
            (v, p)
        } else {
            let (mv, mp) = (self.s.m.i32(mesh.max_vertices), self.s.m.i32(mesh.max_primitives));
            let v_in = self.s.m.cmp(c, pred::IULT, vr, mv);
            let v = self.s.m.select(c, v_in, vr, mv);
            let p_in = self.s.m.cmp(c, pred::IULT, pr, mp);
            let p = self.s.m.select(c, p_in, pr, mp);
            (v, p)
        };
        self.mesh_counts = Some((v, p));
        let void = self.s.t.void;
        self.s
            .op(c, "setMeshOutputCounts", Attr::NoUnwind, void, 168, &[v, p]);
        // the culls of the primitives below the count, before any lane exports its own
        self.mesh_pre_cull(mesh, p, true);
        Ok(())
    }

    /// Mesh: the culls of every primitive of the count before any lane
    /// exports its own, in the current block; under index < p where lanes
    /// reach past p (or, with always, everywhere: p the program's own count).
    fn mesh_pre_cull(&mut self, mesh: super::super::shader::Mesh, p: V, always: bool) {
        let threads = self.s.threads.expect("mesh")[0];
        let fold_nv_w32 = super::super::meshexact::mesh_fold_on()
            && super::super::host_uses_wave32()
            && !crate::emit::host_is_amd();
        let const_p = fold_nv_w32
            .then(|| self.s.m.int_k(p).map(|(_, k)| k as u32))
            .flatten();
        if const_p == Some(0) {
            return;
        }
        let void = self.s.t.void;
        let flat = self.mesh_thread();
        let z = self.s.m.i32(0);
        // Every primitive of the count starts culled, also those past the
        // lanes (a count of 256 with 128 lanes): lane n culls primitives n,
        // n + lanes, ... The host draws all it was promised, and one never
        // written has whatever indices its memory held: long triangles over
        // the whole target, each pixel of them shaded.
        let max_p = const_p.unwrap_or(mesh.max_primitives);
        let passes = max_p.div_ceil(threads.max(1));
        for pass in 0..passes {
            let index = if pass == 0 {
                flat
            } else {
                let past = self.s.m.i32(pass * threads);
                self.s.m.bin(self.cur, Bin::Add, flat, past)
            };
            let need_guard = if let Some(cp) = const_p {
                (pass + 1) * threads > cp
            } else {
                always || (pass + 1) * threads > mesh.max_primitives
            };
            let guard = need_guard.then(|| self.s.m.cmp(self.cur, pred::IULT, index, p));
            let at = self.begin_guarded(guard);
            self.s.op(
                self.cur,
                "emitIndices",
                Attr::NoUnwind,
                void,
                169,
                &[index, z, z, z],
            );
            self.end_guarded(at, &[]);
        }
    }

    /// At a lane's primitive export (inside its guard), culled today's cull
    /// and indices the corners: with 1 the cull also of a primitive naming a
    /// vertex at or past the vertex count. The cull to use.
    pub(super) fn mesh_check_primitive(&mut self, flat: V, culled: V, indices: [V; 3]) -> V {
        let Some((v, _p)) = self.mesh_counts else { return culled };
        if self.mesh_mode != MeshExact::Live {
            return culled;
        }
        let c = self.cur;
        let mut past = self.s.m.cmp(c, pred::IUGE, indices[0], v);
        for &i in &indices[1..] {
            let k = self.s.m.cmp(c, pred::IUGE, i, v);
            past = self.s.m.bin(c, Bin::Or, past, k);
        }
        let _ = flat;
        self.s.m.bin(c, Bin::Or, culled, past)
    }
}

/// Folds a clamped mesh output count (`min(raw, max_val)`) when `raw` is a
/// constant, and broadcasts the clamped count via `waveReadLaneFirst.i32`
/// (opcode 118) when `broadcast_wave32` is true (provably single wave of `<= 32`
/// threads on NVIDIA).
fn fold_clamped_count(
    s: &mut super::super::shader::Shader,
    block: usize,
    raw: V,
    max_val: u32,
    broadcast_wave32: bool,
) -> V {
    if let Some((_, k)) = s.m.int_k(raw) {
        return s.m.i32((k as u32).min(max_val));
    }
    let clamped_in = if broadcast_wave32 {
        s.op(
            block,
            "waveReadLaneFirst.i32",
            Attr::ReadNone,
            s.t.i32,
            118,
            &[raw],
        )
    } else {
        raw
    };
    let max_c = s.m.i32(max_val);
    let in_bounds = s.m.cmp(block, pred::IULT, clamped_in, max_c);
    s.m.select(block, in_bounds, clamped_in, max_c)
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::super::bitcode::Term;
    use super::super::super::shader::Shader;

    #[test]
    fn fold_clamped_count_folds_constants_without_wave_ops() {
        let mut s = Shader::new(false);
        let b = s.entry;
        let k10 = s.m.i32(10);
        let k200 = s.m.i32(200);
        let v0 = fold_clamped_count(&mut s, b, k10, 64, true);
        let v1 = fold_clamped_count(&mut s, b, k200, 64, true);
        assert_eq!(s.m.int_k(v0), Some((32, 10)));
        assert_eq!(s.m.int_k(v1), Some((32, 64)));
        assert_eq!(s.m.block_body_len(b), 0);
    }

    #[test]
    fn fold_clamped_count_broadcasts_only_for_single_wave32() {
        // Single wave32: emits `waveReadLaneFirst.i32` before clamp.
        let mut s = Shader::new(false);
        let b = s.entry;
        let z0 = s.m.i32(0);
        let raw = s.op(b, "threadId.i32", Attr::ReadNone, s.t.i32, 93, &[z0]);
        let _ = fold_clamped_count(&mut s, b, raw, 64, true);
        s.m.terminate(b, Term::Ret);
        assert!(s.m.well_formed().is_ok());
        assert!(s.m.block_has_call(b, "dx.op.waveReadLaneFirst.i32"));

        // Multi-wave (>32 threads): skips waveReadLaneFirst so wave 1 never broadcasts lane 32.
        let mut s2 = Shader::new(false);
        let b2 = s2.entry;
        let z1 = s2.m.i32(0);
        let raw2 = s2.op(b2, "threadId.i32", Attr::ReadNone, s2.t.i32, 93, &[z1]);
        let _ = fold_clamped_count(&mut s2, b2, raw2, 64, false);
        s2.m.terminate(b2, Term::Ret);
        assert!(s2.m.well_formed().is_ok());
        assert!(!s2.m.block_has_call(b2, "dx.op.waveReadLaneFirst.i32"));
    }
}
