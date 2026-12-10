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
        let (mv, mp) = (self.s.m.i32(mesh.max_vertices), self.s.m.i32(mesh.max_primitives));
        let v_in = self.s.m.cmp(c, pred::IULT, vr, mv);
        let v = self.s.m.select(c, v_in, vr, mv);
        let p_in = self.s.m.cmp(c, pred::IULT, pr, mp);
        let p = self.s.m.select(c, p_in, pr, mp);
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
        let void = self.s.t.void;
        let flat = self.mesh_thread();
        let z = self.s.m.i32(0);
        // Every primitive of the count starts culled, also those past the
        // lanes (a count of 256 with 128 lanes): lane n culls primitives n,
        // n + lanes, ... The host draws all it was promised, and one never
        // written has whatever indices its memory held: long triangles over
        // the whole target, each pixel of them shaded.
        let passes = mesh.max_primitives.div_ceil(threads.max(1));
        for pass in 0..passes {
            let index = if pass == 0 {
                flat
            } else {
                let past = self.s.m.i32(pass * threads);
                self.s.m.bin(self.cur, Bin::Add, flat, past)
            };
            let guard = (always || (pass + 1) * threads > mesh.max_primitives)
                .then(|| self.s.m.cmp(self.cur, pred::IULT, index, p));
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
