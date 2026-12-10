//! LARP_MESH_EXACT: a mesh program tells the host its own vertex and
//! primitive counts in place of the declared maxima.
//!
//! The console program sends its counts from thread 0 in one allocation
//! request (s_sendmsg 9, m0 = vertices | primitives << 12), inside a branch
//! only thread 0 takes; DXIL wants one setMeshOutputCounts that dominates
//! every output write, with the same values in every thread. The two counts
//! are made in the block before that branch, which every lane runs (plan):
//! the call goes at that block's exit (emit/meshcounts.rs).
//!
//! Ported from GIMZZY 3.0.0's emit/meshexact.rs (GPL-3.0-or-later, as this
//! tree). Only its live mode (1) is carried: report/verify mode's counters
//! and the second lowering are not. A program without a plan keeps the
//! maxima, exactly as this tree translated before the switch existed.
//!
//! Modes (unset, 0, off: today's translation byte for byte; 1 or on: live).

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use crate::gfx10::{Fields, Operand};
use crate::ir::{M0, Program, Reg, Value};

/// The mode of mesh_exact.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeshExact {
    Off,
    Live,
}

impl MeshExact {
    /// The switch's value for this mode.
    pub fn name(self) -> &'static str {
        match self {
            MeshExact::Off => "0",
            MeshExact::Live => "1",
        }
    }
}

/// The switch as set (read once), and the value it was set to when that is
/// none of the known ones (then off).
pub fn mesh_exact_setting() -> (MeshExact, Option<&'static str>) {
    static SET: OnceLock<(MeshExact, Option<&'static str>)> = OnceLock::new();
    *SET.get_or_init(|| {
        let Some(v) = std::env::var_os("LARP_MESH_EXACT") else {
            return (MeshExact::Off, None);
        };
        let v = v.to_string_lossy().trim().to_ascii_lowercase();
        match v.as_str() {
            "" | "0" | "off" => (MeshExact::Off, None),
            "1" | "on" => (MeshExact::Live, None),
            // Report/verify change no output without the counters they feed;
            // this port carries live only, so they translate as before.
            "report" | "verify" => (MeshExact::Off, None),
            _ => (MeshExact::Off, Some(Box::leak(v.into_boxed_str()))),
        }
    })
}

/// The mode translations run in (LARP_MESH_EXACT).
pub fn mesh_exact() -> MeshExact {
    mesh_exact_setting().0
}

/// Where the counts are and where the call goes.
#[derive(Debug, Clone, Copy)]
pub(super) struct Plan {
    /// IR block D: the request block's immediate dominator; the call goes at its exit.
    pub block: usize,
    pub vertices: Value,
    pub primitives: Value,
}

const SHAPE: &str = "m0 shape";

/// The count plan of mesh program p whose exports lie in export_blocks, or
/// why there is none.
pub(super) fn plan(p: &Program, export_blocks: &HashSet<usize>, alloc_req: u16) -> Result<Plan, &'static str> {
    let requests: Vec<(usize, usize)> = p
        .blocks
        .iter()
        .enumerate()
        .flat_map(|(b, blk)| blk.insts.iter().enumerate().map(move |(i, inst)| (b, i, inst)))
        .filter(|(_, _, inst)| {
            inst.name() == "s_sendmsg" && matches!(inst.fields, Fields::Sopp { imm } if imm & 0xF == alloc_req)
        })
        .map(|(b, i, _)| (b, i))
        .collect();
    let &[(a, ri)] = &requests[..] else {
        return Err("requests");
    };
    let mut def: HashMap<Value, (usize, usize)> = HashMap::new();
    for (b, blk) in p.blocks.iter().enumerate() {
        for (i, inst) in blk.insts.iter().enumerate() {
            for &(_, w) in &inst.writes {
                def.insert(w, (b, i));
            }
        }
    }
    let inst_at = |(b, i): (usize, usize)| &p.blocks[b].insts[i];
    let scalar_src = |inst: &crate::ir::Inst, k: usize| -> Option<Value> {
        let Fields::Sop { src, .. } = &inst.fields else { return None };
        match src.get(k)? {
            &Operand::Scalar { code, dwords: 1 } => inst.read(Reg::S(code)),
            _ => None,
        }
    };
    // a value through its plain copies
    let moves = |mut v: Value| -> Value {
        for _ in 0..64 {
            match def.get(&v).map(|&s| inst_at(s)) {
                Some(inst) if inst.name() == "s_mov_b32" => match scalar_src(inst, 0) {
                    Some(w) => v = w,
                    None => break,
                },
                _ => break,
            }
        }
        v
    };
    let m0 = inst_at((a, ri)).read(Reg::S(M0)).ok_or(SHAPE)?;
    let or = def.get(&moves(m0)).map(|&s| inst_at(s)).ok_or(SHAPE)?;
    if or.name() != "s_or_b32" {
        return Err(SHAPE);
    }
    let sides = [scalar_src(or, 0).ok_or(SHAPE)?, scalar_src(or, 1).ok_or(SHAPE)?].map(|w| moves(w));
    let shifted = |v: Value| -> Option<Value> {
        let inst = def.get(&v).map(|&s| inst_at(s))?;
        let Fields::Sop { src, .. } = &inst.fields else { return None };
        let by_12 = matches!(src.get(1), Some(Operand::Const(140)) | Some(Operand::Literal(12)));
        (inst.name() == "s_lshl_b32" && by_12).then(|| scalar_src(inst, 0)).flatten().map(|w| moves(w))
    };
    let (vertices, primitives) = match (shifted(sides[0]), shifted(sides[1])) {
        (None, Some(pr)) => (sides[0], pr),
        (Some(pr), None) => (sides[1], pr),
        _ => return Err(SHAPE),
    };
    // V and P: made outside the request block (not by its instructions, not by its joins)
    let phis_a: HashSet<Value> = p.blocks[a].phis.iter().map(|phi| phi.value).collect();
    for v in [vertices, primitives] {
        if def.get(&v).is_some_and(|d| d.0 == a) || phis_a.contains(&v) {
            return Err(SHAPE);
        }
    }
    let order = crate::ir::reverse_postorder(&p.blocks);
    let mut index = vec![usize::MAX; p.blocks.len()];
    for (n, &b) in order.iter().enumerate() {
        index[b] = n;
    }
    let idom = crate::ir::idoms(&p.blocks, &order, &index);
    let d = idom[a];
    if d == usize::MAX || d == a {
        return Err("request in the entry");
    }
    // every block reached from the entry without passing D
    let without_d = reached(p, 0, d);
    if export_blocks.contains(&d) || export_blocks.iter().any(|&e| without_d[e]) {
        return Err("export not behind");
    }
    let ends = |b: usize| matches!(p.blocks[b].exit, crate::ir::Exit::End | crate::ir::Exit::Indirect);
    if d != 0 && (0..p.blocks.len()).any(|b| without_d[b] && ends(b)) {
        return Err("not every lane");
    }
    // D again from its own successors: a loop
    let mut again = vec![false; p.blocks.len()];
    let mut stack: Vec<usize> = p.blocks[d].exit.successors();
    while let Some(b) = stack.pop() {
        if b == d {
            return Err("in a loop");
        }
        if !std::mem::replace(&mut again[b], true) {
            stack.extend(p.blocks[b].exit.successors());
        }
    }
    static FIRST: std::sync::Once = std::sync::Once::new();
    FIRST.call_once(|| {
        tracing::info!(
            block = d,
            "mesh exact (LARP_MESH_EXACT=1): the first mesh program's own counts are used (plan at its block)"
        );
    });
    Ok(Plan { block: d, vertices, primitives })
}

/// The blocks reached from from without entering avoid (from itself counts
/// unless it is avoid).
fn reached(p: &Program, from: usize, avoid: usize) -> Vec<bool> {
    let mut seen = vec![false; p.blocks.len()];
    if from == avoid {
        return seen;
    }
    let mut stack = vec![from];
    seen[from] = true;
    while let Some(b) = stack.pop() {
        for s in p.blocks[b].exit.successors() {
            if s != avoid && !seen[s] {
                seen[s] = true;
                stack.push(s);
            }
        }
    }
    seen
}
