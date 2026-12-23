//! Clean-up of a finished module before it is written: the lowering emits
//! one instruction after another as the console code names them, and
//! nothing stands between it and the driver's compiler. Every pass here is
//! exact: the module computes the same values and has the same effects for
//! every input.
//!
//! - [`DEAD`]: instructions without an effect whose result nothing reads
//!   are left out (the lowering computes every dword of every register a
//!   console instruction writes; a guarded write reads the register's old
//!   value whether anything reads the new one or not).
//! - [`FOLD`]: integer arithmetic on constants is done here, and identities
//!   (`x + 0`, `x & -1`, a select between a value and itself, a cast there
//!   and back, a join of one value) give their operand. Float arithmetic is
//!   left alone: `x + 0.0` and `x * 1.0` are not `x` for every `x`.
//! - [`REUSE`]: an instruction without an effect whose operands are those
//!   of an earlier one that every path to it has run gives that one's
//!   result (a descriptor handle made again in each block, an index clamped
//!   again, a register read as a float again).
//! - [`FACTS`]: in the blocks only one side of a branch leads to, the
//!   branch's condition is that side's constant, and so is what the
//!   condition was made of (both terms of an `and` that held, the opposite
//!   comparison). The lowering branches on a lane's condition and then
//!   guards each instruction behind the branch with the same condition.
//! - [`LOADS`]: within a block, a read of the same place as an earlier read
//!   gives that one's result while no store, atomic, barrier or other call
//!   with an effect stands between them (another thread's unsynchronised
//!   store may fall between any two reads or before both: the title's code
//!   cannot tell which).
//! - [`FIXED`]: a read of a buffer the program cannot change gives the
//!   result of the same read in a block above it (one every path to it has
//!   run), as a value without an effect does: in a program that stores to
//!   no buffer, every buffer read; in any program, the reads of the host's
//!   own tables (the lists of view slots, the views' shifts and strides).
//!   The handles and bounds made from a slot so read are then one value
//!   for [`REUSE`]. A read whose first place is inside a branch or a loop
//!   stays there. Not by the view's kind alone: a program can hold a
//!   writable view of memory its read-only views lie in (one of the whole
//!   graphics heap, where its constants are).
//! - [`BARRIERS`]: redundant TGSM-only `dx.op.barrier(9)` calls.
//! - [`FINITE_MUL`]: zero-guards on a legacy multiply proven finite.
//! - [`REG_OPT`]: register-pressure relief (sinking, CBV remat, UR promotion).
//!
//! Which passes run is `emit::shader_opt()` (`LARP_SHADER_OPT`), part of
//! the translation and so of the shader cache's key.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use super::{
    Attr, Bin, Block, Cast, Const, Func, FxHashMap, FxHasher, Inst, MdDef, Module, Op, Term, Ty,
    TypeDef, V, for_each_operand, pred, successors,
};
use crate::emit::shader::{ROOT_CBV_SPACE, SLOT_SHIFTS, SLOT_STRIDES, SLOT_TABLES};

mod certain_loads;
mod cbv_remat;
mod phi_forwarders;
mod pressure;

/// Dead-code elimination.
pub const DEAD: u32 = 1;
/// Constants folded, identities removed.
pub const FOLD: u32 = 2;
/// One instruction for one value.
pub const REUSE: u32 = 4;
/// What a branch taken says about its condition.
pub const FACTS: u32 = 8;
/// One read for one place within a block, while nothing is stored.
pub const LOADS: u32 = 16;
/// One read for one place of a buffer the program cannot change, over the
/// blocks above it.
pub const FIXED: u32 = 64;
/// Not a pass over the module: the lowering of a first-lane read in a
/// wave64 program run as two host waves skips the exchange that asks which
/// half has a lane where every lane is in EXEC (`lower.rs`,
/// `v_readfirstlane_b32`).
pub const FIRST: u32 = 32;
/// Pure, non-trapping instructions whose operands are made outside a natural
/// loop leave it: they move to its preheader, which a conditional entry edge
/// gets a block of its own for. Only instructions that run on every entry
/// with the same lanes may move speculatively; otherwise the move is limited
/// to value-only math (a derivative reads the active quad lanes, so it stays).
pub const LICM: u32 = 128;
/// Redundant / dead TGSM-only `dx.op.barrier(9)` elimination
/// (`LARP_WAVEC_BARRIERS`, default on). Clear the bit for the old output.
pub const BARRIERS: u32 = 1 << 8;
/// Proven-finite `v_mul_legacy_f32` zero-guard elimination
/// (`LARP_FINITE_LEGACY_MUL`, default on except AMD). Clear the bit for the
/// old output.
pub const FINITE_MUL: u32 = 1 << 9;
/// 0-ULP register-pressure relief: input sinking, immutable `cb0`
/// rematerialization, uniform-register promotion (`LARP_REG_OPT`, default
/// on). Clear the bit for the old output.
pub const REG_OPT: u32 = 1 << 10;
/// `LARP_SHADER_OPT` bit 2048 (vodka's `GUARDS`, same number): a per-lane
/// register select whose every use needs only the lanes on one of its sides
/// gives that side's value; the demand is traced back through lane-local
/// arithmetic shared by both arms. Runs only with [`DEAD`]. Clear the bit
/// for the old output.
pub const GUARDS: u32 = 2048;
/// `LARP_SHADER_OPT` bit 8192 (vodka's `DOM_LOADS`, same number): a raw
/// read of a read-only raw buffer view gives the result of the same read
/// (same handle, offset, mask, alignment) in a block above it while every
/// path between them stores nothing, has no atomic, barrier or other call
/// with an effect, and goes round no loop. Clear the bit for the old output.
pub const DOM_LOADS: u32 = 8192;
/// `LARP_SHADER_OPT` bit 4096 (vodka's `WIDE`, same number; its interval
/// scan rewrite is not ported): reads of consecutive dwords (1, 2 or 3
/// each) of one read-only raw buffer view in one block, with no write
/// between them and only their components used, are one read of up to 4
/// dwords at the first of them. Addresses are split only where a sum is
/// proven not to wrap. D3D12 bounds each 32-bit component of a raw read,
/// so the dwords are those the reads gave. Clear the bit for the old output.
pub const WIDE: u32 = 4096;
/// `LARP_SHADER_OPT` bit 16384: vodka's `INT_RANGE` (its bit 128 is
/// [`LICM`] here). Unsigned bounds through masks, ors, sums, products,
/// shifts, selects, joins, bit field extracts and clamps drop clamps,
/// masks and overflow tests that cannot change a value, and integer cast
/// chains collapse, whatever `LARP_FAST_FP` says (with it, an older
/// subset of these rules runs as well). Not vodka's rules that rest on the
/// host's tables (heap view offsets, view shifts). Clear the bit for the
/// old output.
pub const INT_RANGE: u32 = 1 << 14;
/// The passes over the module.
pub const MODULE: u32 = DEAD
    | FOLD
    | REUSE
    | FACTS
    | LOADS
    | FIXED
    | LICM
    | BARRIERS
    | FINITE_MUL
    | REG_OPT
    | GUARDS
    | DOM_LOADS
    | WIDE
    | INT_RANGE;
/// Every pass.
pub const ALL: u32 = MODULE | FIRST;

/// What the instructions a module writes use, of the features a shader
/// declares by flag (the validator's "flags must match usage").
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Usage {
    /// A wave or quad operation.
    pub wave_ops: bool,
    /// A 64-bit integer, as a result or an operand.
    pub int64: bool,
    /// A typed load of several components from a UAV.
    pub typed_uav_loads: bool,
    /// A handle from the view heap.
    pub heap_views: bool,
    /// A handle from the sampler heap.
    pub heap_samplers: bool,
    /// A 64-bit atomic.
    pub atomic64: bool,
}

const EMPTY_SLOT: u32 = u32::MAX;

/// Result of looking up (and inserting on miss) an instruction in [`InstSet`].
#[derive(Debug)]
enum Lookup {
    /// Identical earlier instruction already present in the set.
    Hit(V),
    /// Newly inserted with this hash (pass `(hash, inst_idx)` to [`InstSet::remove`]).
    Inserted(u64),
    /// Instruction kind is not value-numbered (Phi, Store, AtomicRmw, CmpXchg).
    Unkeyable,
}

/// Open-addressed hash set of instruction indices (`u32`) keyed by structural
/// value-numbering equality over `insts` and `types`, with backward-shift
/// deletion (zero tombstones, zero `Key`/`Vec<V>` heap allocations).
#[derive(Default)]
struct InstSet {
    slots: Vec<(u64, u32)>,
    len: usize,
}

#[inline]
fn inst_key_hash(insts: &[Inst], types: &[TypeDef], i: u32) -> Option<u64> {
    let inst = &insts[i as usize];
    let mut h = FxHasher::default();
    match &inst.op {
        Op::Bin(op, a, b) => {
            // Integer sums, products and bit operations whichever way round;
            // float ones as written (which NaN an operation of two NaNs gives
            // is the hardware's choice by operand).
            let commutes = matches!(op, Bin::Add | Bin::Mul | Bin::And | Bin::Or | Bin::Xor)
                && matches!(types[inst.ty.0 as usize], TypeDef::Int(_));
            let (a, b) = if commutes && b < a { (*b, *a) } else { (*a, *b) };
            h.add(0);
            h.add(u64::from(*op as u8));
            a.hash(&mut h);
            b.hash(&mut h);
        }
        Op::Cast(op, v) => {
            h.add(1);
            h.add(u64::from(*op as u8));
            h.add(u64::from(inst.ty.0));
            v.hash(&mut h);
        }
        Op::Cmp(p, a, b) => {
            let (p, a, b) = canonical_cmp(*p, *a, *b);
            h.add(2);
            h.add(u64::from(p));
            a.hash(&mut h);
            b.hash(&mut h);
        }
        Op::Select(c, t, f) => {
            h.add(3);
            c.hash(&mut h);
            t.hash(&mut h);
            f.hash(&mut h);
        }
        Op::Extract(a, n) => {
            h.add(4);
            a.hash(&mut h);
            h.add(u64::from(*n));
        }
        Op::Call(f, args) => {
            h.add(5);
            h.add(u64::from(*f));
            h.add(args.len() as u64);
            for a in args {
                a.hash(&mut h);
            }
        }
        Op::Gep(ty, p, idx) => {
            h.add(6);
            h.add(u64::from(ty.0));
            p.hash(&mut h);
            h.add(idx.len() as u64);
            for x in idx {
                x.hash(&mut h);
            }
        }
        Op::Load(p) => {
            h.add(7);
            p.hash(&mut h);
        }
        _ => return None,
    }
    Some(h.finish())
}

#[inline]
fn inst_key_eq(insts: &[Inst], types: &[TypeDef], a_idx: u32, b_idx: u32) -> bool {
    let ia = &insts[a_idx as usize];
    let ib = &insts[b_idx as usize];
    match (&ia.op, &ib.op) {
        (Op::Bin(op1, x1, y1), Op::Bin(op2, x2, y2)) => {
            if op1 != op2 {
                return false;
            }
            let c1 = matches!(op1, Bin::Add | Bin::Mul | Bin::And | Bin::Or | Bin::Xor)
                && matches!(types[ia.ty.0 as usize], TypeDef::Int(_));
            let c2 = matches!(op2, Bin::Add | Bin::Mul | Bin::And | Bin::Or | Bin::Xor)
                && matches!(types[ib.ty.0 as usize], TypeDef::Int(_));
            let (x1, y1) = if c1 && y1 < x1 { (*y1, *x1) } else { (*x1, *y1) };
            let (x2, y2) = if c2 && y2 < x2 { (*y2, *x2) } else { (*x2, *y2) };
            x1 == x2 && y1 == y2
        }
        (Op::Cast(op1, v1), Op::Cast(op2, v2)) => op1 == op2 && ia.ty == ib.ty && v1 == v2,
        (Op::Cmp(p1, x1, y1), Op::Cmp(p2, x2, y2)) => {
            canonical_cmp(*p1, *x1, *y1) == canonical_cmp(*p2, *x2, *y2)
        }
        (Op::Select(c1, t1, f1), Op::Select(c2, t2, f2)) => c1 == c2 && t1 == t2 && f1 == f2,
        (Op::Extract(x1, n1), Op::Extract(x2, n2)) => x1 == x2 && n1 == n2,
        (Op::Call(f1, args1), Op::Call(f2, args2)) => f1 == f2 && args1 == args2,
        (Op::Gep(ty1, p1, idx1), Op::Gep(ty2, p2, idx2)) => {
            ty1 == ty2 && p1 == p2 && idx1 == idx2
        }
        (Op::Load(p1), Op::Load(p2)) => p1 == p2,
        _ => false,
    }
}

impl InstSet {
    fn grow(&mut self) {
        let new_cap = (self.slots.len() * 2).max(16);
        let mask = new_cap - 1;
        let mut next = vec![(0u64, EMPTY_SLOT); new_cap];
        for &(h, cur) in &self.slots {
            if cur == EMPTY_SLOT {
                continue;
            }
            let mut idx = (h as usize) & mask;
            while next[idx].1 != EMPTY_SLOT {
                idx = (idx + 1) & mask;
            }
            next[idx] = (h, cur);
        }
        self.slots = next;
    }

    fn get_or_insert(&mut self, insts: &[Inst], types: &[TypeDef], i: u32) -> Lookup {
        let Some(hash) = inst_key_hash(insts, types, i) else {
            return Lookup::Unkeyable;
        };
        if !self.slots.is_empty() {
            let mask = self.slots.len() - 1;
            let mut idx = (hash as usize) & mask;
            loop {
                let (h, cur) = self.slots[idx];
                if cur == EMPTY_SLOT {
                    if (self.len + 1) * 10 < self.slots.len() * 7 {
                        self.slots[idx] = (hash, i);
                        self.len += 1;
                        return Lookup::Inserted(hash);
                    }
                    break;
                }
                if h == hash && inst_key_eq(insts, types, cur, i) {
                    return Lookup::Hit(V::Inst(cur));
                }
                idx = (idx + 1) & mask;
            }
        }
        self.grow();
        let mask = self.slots.len() - 1;
        let mut idx = (hash as usize) & mask;
        while self.slots[idx].1 != EMPTY_SLOT {
            idx = (idx + 1) & mask;
        }
        self.slots[idx] = (hash, i);
        self.len += 1;
        Lookup::Inserted(hash)
    }

    fn remove(&mut self, hash: u64, i: u32) {
        if self.slots.is_empty() {
            return;
        }
        let mask = self.slots.len() - 1;
        let mut idx = (hash as usize) & mask;
        loop {
            let cur = self.slots[idx].1;
            debug_assert_ne!(cur, EMPTY_SLOT, "InstSet::remove of absent entry");
            if cur == EMPTY_SLOT {
                return;
            }
            if cur == i {
                break;
            }
            idx = (idx + 1) & mask;
        }
        let mut hole = idx;
        let mut next = (hole + 1) & mask;
        loop {
            let (h, cur) = self.slots[next];
            if cur == EMPTY_SLOT {
                break;
            }
            let ideal = (h as usize) & mask;
            let dist_hole = hole.wrapping_sub(ideal) & mask;
            let dist_next = next.wrapping_sub(ideal) & mask;
            if dist_hole < dist_next {
                self.slots[hole] = (h, cur);
                hole = next;
            }
            next = (next + 1) & mask;
        }
        self.slots[hole] = (0, EMPTY_SLOT);
        self.len -= 1;
    }

    #[inline]
    fn clear(&mut self) {
        if self.len > 0 {
            self.slots.fill((0, EMPTY_SLOT));
            self.len = 0;
        }
    }
}

/// Precomputed per-function flags for [`Module::merge`]'s [`FIXED`] pass so
/// instruction loops compare integer IDs instead of matching `dx.op.` strings.
struct FixedFuncs {
    buf_load: Vec<bool>,
    annotate: Option<u32>,
    binding: Option<u32>,
}

/// Precomputed per-function category for [`Module::usage`].
#[derive(Clone, Copy)]
enum UsageCall {
    Other,
    Wave,
    Heap,
    Atomic64,
    TypedLoad,
}

/// The blocks reached from the entry, each after the blocks that dominate
/// it, and each block's children in the dominator tree.
pub(super) struct Tree {
    pub(super) order: Vec<usize>,
    pub(super) children: Vec<Vec<usize>>,
    /// Per block: the reached blocks that branch to it, once per edge.
    pub(super) preds: Vec<Vec<usize>>,
    /// Immediate dominator per block (`usize::MAX` if unreachable; `0` for
    /// the entry).
    pub(super) idom: Vec<usize>,
}

/// Whether block `a` dominates block `b` in the dominator tree `idom`.
fn dominates(idom: &[usize], a: usize, b: usize) -> bool {
    if a >= idom.len() || b >= idom.len() || idom[a] == usize::MAX || idom[b] == usize::MAX {
        return false;
    }
    let mut cur = b;
    loop {
        if cur == a {
            return true;
        }
        if cur == 0 {
            return false;
        }
        cur = idom[cur];
    }
}

/// The bits of a value `bits` wide.
fn width_mask(bits: u32) -> u64 {
    if bits >= 64 {
        u64::MAX
    } else {
        (1u64 << bits) - 1
    }
}


/// One natural loop: a header, its latches and their blocks.
struct NaturalLoop {
    header: usize,
    in_loop: Vec<bool>,
    size: usize,
}

/// What a call with an effect writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WriteKind {
    /// Outputs only (storeOutput and the mesh output calls).
    OutputOnly,
    /// Buffer, texture and atomic writes to resource memory.
    ResourceMemory,
    /// `dx.op.barrier`: shared/UAV memory by mode bits.
    Barrier,
    /// `dx.op.discard` or any unrecognised side-effecting call.
    All,
}

fn write_kind(f: &Func) -> WriteKind {
    let name = f.name.strip_prefix("dx.op.").unwrap_or(&f.name);
    if name == "barrier" {
        WriteKind::Barrier
    } else if name.starts_with("storeOutput")
        || name.starts_with("storeVertexOutput")
        || name.starts_with("storePrimitiveOutput")
        || matches!(name, "emitIndices" | "setMeshOutputCounts" | "emitStream" | "cutStream")
    {
        WriteKind::OutputOnly
    } else if name.starts_with("bufferStore")
        || name.starts_with("rawBufferStore")
        || name.starts_with("textureStore")
        || name.starts_with("atomicBinOp")
        || name.starts_with("atomicCompareExchange")
    {
        WriteKind::ResourceMemory
    } else {
        WriteKind::All
    }
}

/// Canonical `(pred, a, b)` for comparison equivalence: symmetric predicates order operands
/// `a <= b`, and greater-than predicates flip to less-than by swapping `(a, b)`. Keeps the
/// NaN meaning of every float predicate. `LARP_OPT_CANON_CMP=0` leaves a comparison as
/// written. Source larpcity 5a5ff148, author ExzoTikStyle.
fn canonical_cmp(p: u8, a: V, b: V) -> (u8, V, V) {
    if !crate::emit::port_on!("LARP_OPT_CANON_CMP") {
        return (p, a, b);
    }
    match p {
        pred::EQ | pred::NE | pred::OEQ | pred::UEQ | pred::ONE | pred::UNE | pred::ORD | pred::UNO => {
            if b < a { (p, b, a) } else { (p, a, b) }
        }
        pred::IUGT => (pred::IULT, b, a),
        pred::IUGE => (pred::IULE, b, a),
        pred::SGT => (pred::SLT, b, a),
        pred::SGE => (pred::SLE, b, a),
        pred::OGT => (pred::OLT, b, a),
        pred::OGE => (pred::OLE, b, a),
        pred::UGT => (pred::ULT, b, a),
        pred::UGE => (pred::ULE, b, a),
        _ => (p, a, b),
    }
}

/// The comparison that holds exactly when `p` does not (floats 0-15,
/// integers 32-41).
fn opposite(p: u8) -> u8 {
    match p {
        0..=15 => 15 - p,
        pred::EQ => pred::NE,
        pred::NE => pred::EQ,
        pred::IUGT => pred::IULE,
        pred::IULE => pred::IUGT,
        pred::IUGE => pred::IULT,
        pred::IULT => pred::IUGE,
        pred::SGT => pred::SLE,
        pred::SLE => pred::SGT,
        pred::SGE => pred::SLT,
        _ => pred::SGE,
    }
}

/// What holds in the block being walked: values that are a known bit there
/// (direct-indexed by instruction ID: `0 = unknown, 1 = false, 2 = true`), and
/// comparisons (by their operands) with a known outcome, backed by flat undo
/// stacks to avoid per-block heap allocations during the dominator-tree walk.
struct Facts {
    bits: Vec<u8>,
    bits_undo: Vec<u32>,
    compares: FxHashMap<(u8, V, V), bool>,
    compares_undo: Vec<(u8, V, V)>,
}

impl Facts {
    fn new(num_insts: usize) -> Self {
        Self {
            bits: vec![0; num_insts],
            bits_undo: Vec::new(),
            compares: FxHashMap::default(),
            compares_undo: Vec::new(),
        }
    }
}

/// [`GUARDS`]: which lanes of a value its uses need: none, those where a
/// condition is the given side, or all.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Demand {
    #[default]
    Unused,
    When(V, bool),
    Always,
}

impl Demand {
    fn record(self, demands: &mut [Self], operand: V) {
        if let V::Inst(i) = operand {
            let previous = &mut demands[i as usize];
            if *previous == Self::Unused {
                *previous = self;
            } else if *previous != self && self != Self::Unused {
                *previous = Self::Always;
            }
        }
    }
}

fn mask(bits: u32) -> u64 {
    if bits >= 64 { !0 } else { (1 << bits) - 1 }
}

/// `x` of `bits` bits as a signed number.
fn signed(bits: u32, x: u64) -> i64 {
    if bits < 64 && x >> (bits - 1) & 1 != 0 {
        (x | !mask(bits)) as i64
    } else {
        x as i64
    }
}

/// What `v` stands for after the replacements so far.
pub(super) fn resolve(repl: &[Option<V>], mut v: V) -> V {
    while let V::Inst(i) = v {
        match repl[i as usize] {
            Some(r) => v = r,
            None => break,
        }
    }
    v
}

/// Replaces every value `op` reads by `f` of it.
pub(super) fn map_operands(op: &mut Op, mut f: impl FnMut(V) -> V) {
    match op {
        Op::Bin(_, a, b) | Op::Cmp(_, a, b) | Op::Store(a, b) | Op::AtomicRmw(_, a, b) => {
            *a = f(*a);
            *b = f(*b);
        }
        Op::Cast(_, v) | Op::Extract(v, _) | Op::Load(v) => *v = f(*v),
        Op::Select(a, b, c) | Op::CmpXchg(a, b, c) => {
            *a = f(*a);
            *b = f(*b);
            *c = f(*c);
        }
        Op::Call(_, args) => args.iter_mut().for_each(|a| *a = f(*a)),
        Op::Phi(inc) => inc.iter_mut().for_each(|x| x.0 = f(x.0)),
        Op::Gep(_, p, idx) => {
            *p = f(*p);
            idx.iter_mut().for_each(|i| *i = f(*i));
        }
    }
}

/// What a call does besides returning its result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Effect {
    /// Nothing, and the result depends on the arguments alone for the whole
    /// run of the shader (arithmetic, handles, inputs, constant buffers,
    /// resource sizes).
    Pure,
    /// Nothing, but the result depends on memory a store may change
    /// (buffer and texture reads).
    Reads,
    /// Nothing, but the result depends on which lanes run the instruction
    /// (wave and quad operations).
    Lanes,
    /// Stores, atomics, barriers, outputs, discards: always kept.
    Writes,
}

pub(super) fn effect(f: &Func) -> Effect {
    let name = f.name.strip_prefix("dx.op.").unwrap_or(&f.name);
    match f.attr {
        Some(Attr::ReadNone) => Effect::Pure,
        // A shader cannot write a constant buffer or resize a resource.
        Some(Attr::ReadOnly)
            if name.starts_with("cbufferLoadLegacy") || name.starts_with("getDimensions") =>
        {
            Effect::Pure
        }
        Some(Attr::ReadOnly) if name.starts_with("wave") => Effect::Lanes,
        Some(Attr::ReadOnly) => Effect::Reads,
        // Declared with the attribute of calls that have effects, and have
        // none: they read the other lanes' values.
        _ if name.starts_with("wave") || name.starts_with("quad") => Effect::Lanes,
        _ => Effect::Writes,
    }
}

impl Module {
    /// True for DXIL screen-space derivative intrinsics (`dx.op.unary.*`
    /// opcodes 83..=86: `DerivCoarseX/Y`, `DerivFineX/Y`), which read
    /// neighbouring quad lanes and must not cross control flow.
    fn is_derivative_call(&self, f: u32, args: &[V]) -> bool {
        self.funcs
            .get(f as usize)
            .is_some_and(|func| func.name.starts_with("dx.op.unary."))
            && args
                .first()
                .and_then(|&v| self.int_value(v))
                .is_some_and(|code| matches!(code, 83..=86))
    }

    /// Runs the clean-up passes named in `passes` ([`ALL`]: every one).
    pub(crate) fn optimise(&mut self, passes: u32) {
        if passes & LICM != 0 {
            self.licm();
        }
        if passes & FOLD != 0 && super::passes::phi_forwarders_on() {
            self.fold_phi_forwarders();
        }
        if passes & (FOLD | REUSE | FACTS | LOADS | FIXED | DOM_LOADS | INT_RANGE) != 0 {
            // Values merged in one round can make two joins the same in
            // the next (a loop's registers that only go round), and a
            // branch that goes one way leaves blocks with one way in.
            for _ in 0..4 {
                let mut changed = self.merge(passes);
                if passes & FOLD != 0 {
                    changed |= self.prune();
                }
                if passes & (REUSE | FIXED) != 0 && super::passes::fuse_cbv_rows_on() {
                    changed |= self.fuse_cbuffer_rows(passes & FIXED != 0);
                }
                if passes & WIDE != 0 {
                    changed |= self.coalesce_raw_loads();
                }
                if !changed {
                    break;
                }
            }
        } else if passes & WIDE != 0 {
            self.coalesce_raw_loads();
        }
        let mut tier2_changed = false;
        if passes & FINITE_MUL != 0 {
            tier2_changed |= self.simplify_finite_legacy_muls();
        }
        if passes & BARRIERS != 0 {
            tier2_changed |= self.optimize_tgsm_barriers();
        }
        if tier2_changed && passes & (FOLD | REUSE | FACTS | LOADS | FIXED | DOM_LOADS | INT_RANGE | WIDE) != 0 {
            // Re-run the clean-up after removing redundant guards or barriers:
            // values that met only at a guard, or loads separated only by a dead
            // TGSM barrier, can now be one.
            for _ in 0..2 {
                let mut changed = self.merge(passes);
                if passes & FOLD != 0 {
                    changed |= self.prune();
                }
                if passes & (REUSE | FIXED) != 0 && super::passes::fuse_cbv_rows_on() {
                    changed |= self.fuse_cbuffer_rows(passes & FIXED != 0);
                }
                if passes & WIDE != 0 {
                    changed |= self.coalesce_raw_loads();
                }
                if !changed {
                    break;
                }
            }
        }
        if passes & LOADS != 0 && super::passes::load_vec_on() {
            self.optimize_raw_loads_and_alignment(passes);
        }
        if passes & (GUARDS | DEAD) == (GUARDS | DEAD) && !self.blocks.is_empty() {
            self.drop_dead();
            if self.remove_guarded_selects() {
                self.merge(passes);
            }
        }
        if passes & FOLD != 0 && super::passes::phi_forwarders_on() {
            self.fold_phi_forwarders();
        }
        if passes & DEAD != 0 {
            self.drop_dead();
        }
        if passes & REG_OPT != 0 {
            let mut reg_changed = self.relieve_register_pressure();
            if super::passes::cbv_remat_on() {
                reg_changed |= self.pass_w32_cbv_remat();
            }
            if reg_changed && passes & DEAD != 0 {
                self.drop_dead();
            }
        }
        if passes & LOADS != 0 && super::passes::local_sched_on() {
            self.local_loads(8);
            self.local_arithmetic(0);
        }
        if passes & INT_RANGE != 0 && passes & DEAD == 0 && !self.fast_fp {
            // As below: a fold can remove the last call to an intrinsic.
            self.drop_unused_functions();
        }
        // larp-fast-key-begin
        if self.fast_fp && passes & DEAD == 0 {
            // Folding can remove the last call to an intrinsic. Its unused
            // declaration is invalid even when instruction DCE is disabled.
            self.drop_unused_functions();
        }
        // larp-fast-key-end
        // After every pass that moves or merges a value, so that the
        // gradients stay at the join they are made in.
        if crate::emit::by_hash::road_normals_current() {
            self.road_normal_gradients();
        }
    }

    /// Emits a call to `dx.op.<suffix>` with its opcode first, declaring or reusing the
    /// intrinsic with the argument types it has here.
    fn emit_dx_op(
        &mut self,
        block: usize,
        suffix: &str,
        attr: Attr,
        ret: Ty,
        opcode: u32,
        args: &[V],
    ) -> V {
        let i32t = self.int(32);
        let mut params = Vec::with_capacity(args.len() + 1);
        params.push(i32t);
        for &a in args {
            params.push(self.type_of(a));
        }
        let fty = self.func_ty(ret, params);
        self.ptr(fty);
        let fn_v = self.function(&format!("dx.op.{suffix}"), fty, Some(attr), false);
        let mut call_args = Vec::with_capacity(args.len() + 1);
        call_args.push(self.i32(opcode));
        call_args.extend_from_slice(args);
        self.call(block, fn_v, call_args)
    }

    /// The road material reads the normals of its four layers each in a branch of its own, all at
    /// one of the same two parallax-corrected coordinate pairs. Neighbouring pixels can leave out
    /// different layers, so the implicit gradient of such a read can take a pixel that never made
    /// the coordinates: a steep normal on a single pixel, which flashes dark under headlights.
    ///
    /// The gradients of both pairs are made where the pairs join, above every branch, and each
    /// read takes those of the pair it selects. The reads stay in their branches: no more of
    /// them, the same views, and the same level clamp and sampler bias.
    ///
    /// Nothing changes unless all four reads have this shape. Only the program named by the
    /// local road-normal list is rewritten (`by_hash::road_normals_current`). Adapted from
    /// VODKA #1566 by @rison1337.
    fn road_normal_gradients(&mut self) -> bool {
        let Some(&sample) = self.func_ids.get("dx.op.sample.f32") else {
            return false;
        };
        let reached = self.reached();
        let blocks = || self.blocks.iter().enumerate().filter(|(b, _)| reached[*b]);
        let mut joins = HashMap::new();
        let mut channels = HashMap::<u32, u32>::new();
        for (block, b) in blocks() {
            joins.extend(b.phis.iter().map(|&id| (V::Inst(id), block)));
            for &id in &b.body {
                if let Op::Extract(V::Inst(read), channel) = self.insts[id as usize].op {
                    *channels.entry(read).or_default() |= 1 << channel;
                }
            }
        }

        // The normals are the only reads of two channels (dmask 3) at a
        // selected pair. Register and block numbers differ between hosts.
        let mut sites = Vec::new();
        for (block, b) in blocks() {
            for (at, &id) in b.body.iter().enumerate() {
                let Op::Call(f, args) = &self.insts[id as usize].op else {
                    continue;
                };
                if *f != sample || args.len() != 11 || channels.get(&id) != Some(&3) {
                    continue;
                }
                let (Some(&Op::Select(cond, u, s)), Some(&Op::Select(other, v, t))) =
                    (self.def_op(args[3]), self.def_op(args[4]))
                else {
                    continue;
                };
                let uv = [u, v, s, t];
                let Some(&join) = joins.get(&u) else {
                    continue;
                };
                if cond == other && uv.iter().all(|x| joins.get(x) == Some(&join)) {
                    sites.push((block, at, id, cond, join, uv));
                }
            }
        }
        let &[(.., join, uv), _, _, _] = sites.as_slice() else {
            return false;
        };
        let tree = self.dominator_tree();
        if !sites.iter().all(|&(block, .., j, pairs)| {
            j == join && pairs == uv && block != join && dominates(&tree.idom, join, block)
        }) {
            return false;
        }

        // At the end of the join's body: below its phis, above its branch.
        let float = self.float();
        let gradients = [85, 86].map(|fine| {
            uv.map(|x| self.emit_dx_op(join, "unary.f32", Attr::ReadNone, float, fine, &[x]))
        });
        let undef = self.undef(float);
        // From the last read of a block to its first: `at` stays right.
        for &(block, at, id, cond, ..) in sites.iter().rev() {
            let rest = self.blocks[block].body.split_off(at);
            let axes = gradients.map(|[u, v, s, t]| {
                let x = self.select(block, cond, u, s);
                [x, self.select(block, cond, v, t), undef]
            });
            let Op::Call(_, args) = &self.insts[id as usize].op else {
                unreachable!()
            };
            // The same arguments, with the gradients before the level clamp.
            let mut args = args[1..].to_vec();
            args.splice(9..9, axes.into_iter().flatten());
            let ret = self.insts[id as usize].ty;
            let V::Inst(read) =
                self.emit_dx_op(block, "sampleGrad.f32", Attr::ReadOnly, ret, 63, &args)
            else {
                unreachable!()
            };
            // The read keeps its number: what extracts from it stands.
            self.blocks[block].body.pop();
            self.insts[id as usize].op = self.insts[read as usize].op.clone();
            self.blocks[block].body.extend(rest);
        }
        // The validator refuses a declaration nothing calls, should these
        // have been the program's only implicit reads.
        self.drop_unused_functions();
        true
    }

    /// Per function: what a call of it does.
    pub(super) fn effects(&self) -> Vec<Effect> {
        self.funcs.iter().map(effect).collect()
    }

    /// The blocks reached from the entry.
    pub(super) fn reached(&self) -> Vec<bool> {
        let mut seen = vec![false; self.blocks.len()];
        if self.blocks.is_empty() {
            return seen;
        }
        let mut stack = vec![0usize];
        seen[0] = true;
        while let Some(b) = stack.pop() {
            for &s in successors(self.blocks[b].term).iter() {
                if !seen[s] {
                    seen[s] = true;
                    stack.push(s);
                }
            }
        }
        seen
    }

    pub(super) fn dominator_tree(&self) -> Tree {
        let n = self.blocks.len();
        let succs = |b: usize| successors(self.blocks[b].term);
        // Reverse postorder, as `write` lays the blocks out.
        let mut seen = vec![false; n];
        let mut post = Vec::new();
        let mut stack = vec![(0usize, 0usize)];
        seen[0] = true;
        while let Some(top) = stack.last_mut() {
            let (b, k) = *top;
            top.1 += 1;
            match succs(b).get(k) {
                Some(&s) if !seen[s] => {
                    seen[s] = true;
                    stack.push((s, 0));
                }
                Some(_) => {}
                None => {
                    post.push(b);
                    stack.pop();
                }
            }
        }
        post.reverse();
        let order = post;
        let mut number = vec![usize::MAX; n];
        for (k, &b) in order.iter().enumerate() {
            number[b] = k;
        }
        let mut preds = vec![Vec::new(); n];
        for &b in &order {
            for &s in succs(b).iter() {
                preds[s].push(b);
            }
        }
        // Immediate dominators (Cooper, Harvey and Kennedy's iteration).
        let mut idom = vec![usize::MAX; n];
        idom[0] = 0;
        let mut changed = true;
        while changed {
            changed = false;
            for &b in &order[1..] {
                let mut new = usize::MAX;
                for &p in &preds[b] {
                    if idom[p] == usize::MAX {
                        continue;
                    }
                    if new == usize::MAX {
                        new = p;
                        continue;
                    }
                    let (mut x, mut y) = (p, new);
                    while x != y {
                        while number[x] > number[y] {
                            x = idom[x];
                        }
                        while number[y] > number[x] {
                            y = idom[y];
                        }
                    }
                    new = x;
                }
                if idom[b] != new {
                    idom[b] = new;
                    changed = true;
                }
            }
        }
        let mut children = vec![Vec::new(); n];
        for &b in &order[1..] {
            children[idom[b]].push(b);
        }
        Tree {
            order,
            children,
            preds,
            idom,
        }
    }

    /// Whether a `dx.op.*` call is a pure value-only math intrinsic safe to
    /// execute speculatively: never accesses descriptors, resources, inputs or
    /// memory, never traps, and never reads the active lanes.
    fn is_speculatable_pure_call(&self, name: &str, args: &[V]) -> bool {
        let base = name.split('.').next().unwrap_or(name);
        // `dx.op.unary` carries the derivatives too (83-86): those read the
        // active quad lanes, so they only move where every lane is the same.
        if base == "unary" {
            return match args.first().and_then(|&v| self.int_k(v)) {
                Some((_, op)) => !matches!(op, 83 | 84 | 85 | 86),
                None => false,
            };
        }
        matches!(
            base,
            "unaryBits"
                | "binary"
                | "tertiary"
                | "quaternary"
                | "isSpecialFloat"
                | "legacyF16ToF32"
                | "legacyF32ToF16"
                | "makeDouble"
                | "splitDouble"
                | "dot2"
                | "dot3"
                | "dot4"
        )
    }

    /// Whether instruction `i` inside a loop is pure, non-trapping and safe to
    /// hoist to the loop's preheader (`guaranteed`: it runs on every entry to
    /// the loop with the same lanes as the preheader, before any discard or
    /// unknown side-effecting call).
    fn can_hoist(&self, effects: &[Effect], i: u32, guaranteed: bool) -> bool {
        match &self.insts[i as usize].op {
            Op::Bin(Bin::UDiv | Bin::URem, _, rhs) => {
                self.int_k(*rhs).is_some_and(|(_, k)| k != 0)
            }
            Op::Bin(Bin::SDiv, _, rhs) => self
                .int_k(*rhs)
                .is_some_and(|(bits, k)| k != 0 && k != width_mask(bits)),
            Op::Bin(..)
            | Op::Cast(..)
            | Op::Cmp(..)
            | Op::Select(..)
            | Op::Extract(..)
            | Op::Gep(..) => true,
            Op::Load(_) => guaranteed && self.class(effects, i) == Effect::Pure,
            Op::Call(f, args) => {
                if self.class(effects, i) != Effect::Pure {
                    return false;
                }
                if guaranteed {
                    return true;
                }
                // Speculation is only for value-only math: a constant buffer row
                // can fault at a root CBV's edge, a descriptor handle can be
                // non-uniform, and a derivative reads the active quad lanes.
                let name = self.funcs[*f as usize].name.as_str();
                let name = name.strip_prefix("dx.op.").unwrap_or(name);
                self.is_speculatable_pure_call(name, args)
            }
            Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) | Op::Phi(_) => false,
        }
    }

    /// Whether every operand of instruction `i` is defined outside the loop
    /// `in_loop` and dominates `dom_target`.
    fn operands_invariant(
        &self,
        i: u32,
        in_loop: &[bool],
        def_block: &[usize],
        idom: &[usize],
        dom_target: usize,
    ) -> bool {
        let mut ok = true;
        for_each_operand(&self.insts[i as usize].op, |v| {
            if let V::Inst(op) = v {
                let b = def_block[op as usize];
                if b == usize::MAX || in_loop[b] || !dominates(idom, b, dom_target) {
                    ok = false;
                }
            }
        });
        ok
    }

    /// Splits a conditional entry edge `entry_pred -> header` into
    /// `entry_pred -> ph -> header`, updating the header's phis and the tree.
    fn split_preheader(
        &mut self,
        entry_pred: usize,
        header: usize,
        tree: &mut Tree,
        loops: &mut [NaturalLoop],
        cur_idx: usize,
    ) -> usize {
        let ph = self.blocks.len();
        self.blocks.push(Block::default());
        self.blocks[ph].term = Some(Term::Br(header));
        if let Some(Term::CondBr(c, t, f)) = self.blocks[entry_pred].term {
            let t = if t == header { ph } else { t };
            let f = if f == header { ph } else { f };
            self.blocks[entry_pred].term = Some(Term::CondBr(c, t, f));
        }
        for n in 0..self.blocks[header].phis.len() {
            let p = self.blocks[header].phis[n];
            if let Op::Phi(incoming) = &mut self.insts[p as usize].op {
                for (_, from) in incoming {
                    if *from == entry_pred {
                        *from = ph;
                    }
                }
            }
        }
        tree.idom.push(entry_pred);
        tree.idom[header] = ph;
        tree.preds.push(vec![entry_pred]);
        for p in &mut tree.preds[header] {
            if *p == entry_pred {
                *p = ph;
            }
        }
        tree.children.push(vec![header]);
        for c in &mut tree.children[entry_pred] {
            if *c == header {
                *c = ph;
            }
        }
        if let Some(pos) = tree.order.iter().position(|&b| b == header) {
            tree.order.insert(pos, ph);
        }
        for (k, lp) in loops.iter_mut().enumerate() {
            let in_outer = k != cur_idx && lp.in_loop[entry_pred] && lp.in_loop[header];
            lp.in_loop.push(in_outer);
            if in_outer {
                lp.size += 1;
            }
        }
        ph
    }

    /// [LICM]: hoists pure, non-trapping loop-invariant instructions out of
    /// natural loops (innermost first) to their dominating preheader.
    fn licm(&mut self) -> bool {
        if self.blocks.is_empty() {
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

            // Blocks reached unconditionally from the header along a
            // single-pred / single-succ `Br` chain without an intervening
            // whole-memory write (e.g. `dx.op.discard`): instructions there
            // run on every loop entry with the same active lanes as the
            // preheader.
            let mut guaranteed_blocks = vec![false; self.blocks.len()];
            let mut cur = header;
            loop {
                if guaranteed_blocks[cur] {
                    break;
                }
                guaranteed_blocks[cur] = true;
                let has_barrier_exit = self.blocks[cur].body.iter().any(|&inst_id| {
                    matches!(self.insts[inst_id as usize].op, Op::Call(f, _)
                        if effects[f as usize] == Effect::Writes
                            && write_kind(&self.funcs[f as usize]) == WriteKind::All)
                });
                if has_barrier_exit {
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
                .filter(|&b| loops[idx].in_loop[b])
                .collect();

            loop {
                let mut round_changed = false;
                for &b in &loop_blocks {
                    let mut guaranteed = guaranteed_blocks[b];
                    let body = std::mem::take(&mut self.blocks[b].body);
                    let mut kept = Vec::with_capacity(body.len());
                    for i in body {
                        if let Op::Call(f, _) = self.insts[i as usize].op
                            && effects[f as usize] == Effect::Writes
                            && write_kind(&self.funcs[f as usize]) == WriteKind::All
                        {
                            guaranteed = false;
                        }
                        let dom_target = preheader.unwrap_or(entry_pred);
                        if self.can_hoist(&effects, i, guaranteed)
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

    /// Notes that `v` (an i1) is `holds` in the block being walked, and what
    /// follows from it for the values `v` was made of.
    fn learn(&self, v: V, holds: bool, facts: &mut Facts, depth: u32) {
        let V::Inst(i) = v else { return };
        if facts.bits[i as usize] != 0 {
            return;
        }
        facts.bits[i as usize] = if holds { 2 } else { 1 };
        facts.bits_undo.push(i);
        if depth == 0 {
            return;
        }
        match self.insts[i as usize].op {
            // Both terms of an `and` that holds hold; neither of an `or`
            // that does not.
            Op::Bin(Bin::And, a, b) if holds => {
                self.learn(a, true, facts, depth - 1);
                self.learn(b, true, facts, depth - 1);
            }
            Op::Bin(Bin::Or, a, b) if !holds => {
                self.learn(a, false, facts, depth - 1);
                self.learn(b, false, facts, depth - 1);
            }
            Op::Bin(Bin::Xor, a, b) => {
                let (x, k) = match (self.int_k(a), self.int_k(b)) {
                    (None, Some((1, k))) => (a, k),
                    (Some((1, k)), None) => (b, k),
                    _ => return,
                };
                self.learn(x, holds != (k != 0), facts, depth - 1);
            }
            // The opposite comparison of the same operands.
            Op::Cmp(p, a, b) => {
                let (np, na, nb) = canonical_cmp(opposite(p), a, b);
                let key = (np, na, nb);
                if let std::collections::hash_map::Entry::Vacant(e) = facts.compares.entry(key) {
                    e.insert(!holds);
                    facts.compares_undo.push(key);
                }
            }
            _ => {}
        }
    }

    pub(super) fn int_bits(&self, ty: Ty) -> Option<u32> {
        match self.types[ty.0 as usize] {
            TypeDef::Int(bits) => Some(bits),
            _ => None,
        }
    }

    /// An integer constant's width and value (the bits of that width).
    pub(crate) fn int_k(&self, v: V) -> Option<(u32, u64)> {
        let V::Const(i) = v else { return None };
        let (ty, Const::Int(x)) = &self.consts[i as usize] else {
            return None;
        };
        let bits = self.int_bits(*ty)?;
        Some((bits, *x as u64 & mask(bits)))
    }

    /// The value of a 32-bit float that is a constant, given as one or as a
    /// cast of an integer constant.
    pub(crate) fn float_k(&self, v: V) -> Option<f32> {
        let (v, cast) = match v {
            V::Inst(i) => match self.insts[i as usize].op {
                Op::Cast(Cast::Bitcast, x) => (x, true),
                _ => return None,
            },
            _ => (v, false),
        };
        let V::Const(i) = v else { return None };
        match &self.consts[i as usize].1 {
            Const::Float(bits) if !cast => Some(f32::from_bits(*bits)),
            Const::Int(_) if cast => {
                let (bits, x) = self.int_k(v)?;
                (bits == 32).then_some(f32::from_bits(x as u32))
            }
            _ => None,
        }
    }

    /// Whether `v` is taken as a number and no infinity (`LARP_LEGACY_FINITE`, from Darner's
    /// `assumed_finite`): a finite constant, a constant buffer, texture or buffer read, a sum,
    /// product or select of such values (an overflow to infinity taken not to happen), or
    /// another lane's copy of one; `depth` instructions deep at most. An assumption, not a
    /// proof: a float texture or buffer can hold an infinity or NaN.
    pub(crate) fn assumed_finite(&self, v: V, depth: u32) -> bool {
        if self.float_k(v).is_some_and(f32::is_finite) {
            return true;
        }
        let (Some(depth), V::Inst(i)) = (depth.checked_sub(1), v) else { return false };
        let of = |x: V| self.assumed_finite(x, depth);
        let opcode = |args: &[V]| args.first().and_then(|a| self.int_k(*a)).map(|k| k.1);
        let inst = &self.insts[i as usize];
        // (integer arithmetic on a float's bits makes any bits)
        let float = self.int_bits(inst.ty).is_none();
        match &inst.op {
            Op::Cast(Cast::Bitcast, x) => of(*x),
            Op::Extract(V::Inst(j), _) => match &self.insts[*j as usize].op {
                // cbufferLoadLegacy; sample, load and gather; bufferLoad, rawBufferLoad
                Op::Call(_, args) => matches!(opcode(args), Some(59..=66 | 73 | 68 | 139)),
                _ => false,
            },
            Op::Bin(Bin::Mul | Bin::Add | Bin::Sub, a, b) if float => of(*a) && of(*b),
            Op::Select(_, a, b) => of(*a) && of(*b),
            // WaveReadLaneAt/First, QuadReadLaneAt, QuadOp: a lane read moves a value, it makes none.
            Op::Call(_, args) if args.len() >= 2 && matches!(opcode(args), Some(117 | 118 | 122 | 123)) => {
                of(args[1])
            }
            _ => false,
        }
    }

    /// The constant `x` of the integer type `ty`, kept sign-extended as
    /// [`Module::i32`] and [`Module::bool`] keep theirs.
    fn k(&mut self, ty: Ty, bits: u32, x: u64) -> V {
        self.int_const(ty, signed(bits, x & mask(bits)))
    }
    // larp-fast-key-begin
    /// The unsigned input and limit of a DXIL UMin with at least one constant operand.
    fn umin_limit(&self, op: &Op) -> Option<(V, u64)> {
        let Op::Call(f, args) = op else { return None };
        let [opcode, a, b] = args[..] else {
            return None;
        };
        if self.int_value(opcode) != Some(40) || self.funcs[*f as usize].name != "dx.op.binary.i32" {
            return None;
        }
        self.int_k(b)
            .map(|(_, limit)| (a, limit))
            .or_else(|| self.int_k(a).map(|(_, limit)| (b, limit)))
    }

    /// A conservative bound for integer address expressions. Stop at unknown
    /// producers and at arithmetic that could wrap at the operand's width.
    fn unsigned_max(&self, v: V, bits: u32, depth: u32) -> u64 {
        if let Some((_, k)) = self.int_k(v) {
            return k;
        }
        let full = mask(bits);
        let V::Inst(i) = v else { return full };
        if depth == 0 {
            return full;
        }
        let bound = |x| self.unsigned_max(x, bits, depth - 1);
        let constant = |x| self.int_k(x).map(|(_, k)| k);
        let op = &self.insts[i as usize].op;
        match *op {
            Op::Bin(Bin::And, a, b) => match (constant(a), constant(b)) {
                (Some(k), _) => k.min(bound(b)),
                (_, Some(k)) => k.min(bound(a)),
                _ => full,
            },
            Op::Bin(Bin::Add | Bin::Mul, a, b) => {
                let (k, x) = if let Some(k) = constant(a) {
                    (k, b)
                } else if let Some(k) = constant(b) {
                    (k, a)
                } else {
                    return full;
                };
                let max = if matches!(op, Op::Bin(Bin::Add, ..)) {
                    bound(x).checked_add(k)
                } else {
                    bound(x).checked_mul(k)
                };
                max.filter(|&max| max <= full).unwrap_or(full)
            }
            Op::Bin(Bin::LShr | Bin::Shl, a, b) => {
                let Some(n) = constant(b).filter(|&n| n < u64::from(bits)) else {
                    return full;
                };
                let max = bound(a);
                if matches!(op, Op::Bin(Bin::LShr, ..)) {
                    max >> n
                } else if max <= full >> n {
                    max << n
                } else {
                    full
                }
            }
            Op::Cast(Cast::ZExt, x) => {
                let from = self.int_bits(self.type_of(x)).expect("integer extension");
                self.unsigned_max(x, from, depth - 1)
            }
            Op::Call(..) => self.umin_limit(op).map_or(full, |(_, k)| k),
            _ => full,
        }
    }

    /// Folds integer address operations and composes casts without changing width or signedness.
    fn simplify_integer(&mut self, i: u32, changed: &mut bool) -> Option<V> {
        let inst = &self.insts[i as usize];
        match inst.op {
            Op::Call(..) => {
                let (x, limit) = self.umin_limit(&inst.op)?;
                if self.unsigned_max(x, 32, 6) <= limit {
                    return Some(x);
                }
                if self.int_k(x).is_some() {
                    return Some(self.k(inst.ty, 32, limit));
                }
                // If the outer clamp is tighter, apply it directly to the input.
                if let V::Inst(inner) = x
                    && let Some((input, _)) = self.umin_limit(&self.insts[inner as usize].op)
                    && let Op::Call(_, args) = &mut self.insts[i as usize].op
                {
                    for arg in &mut args[1..] {
                        if *arg == x {
                            *arg = input;
                        }
                    }
                    *changed = true;
                }
                None
            }
            Op::Bin(Bin::And, a, b) => {
                let (x, bits, k) = self
                    .int_k(b)
                    .map(|(w, k)| (a, w, k))
                    .or_else(|| self.int_k(a).map(|(w, k)| (b, w, k)))?;
                let max = self.unsigned_max(x, bits, 6);
                let possible = u64::MAX.checked_shr(max.leading_zeros()).unwrap_or(0);
                (possible & !k == 0).then_some(x)
            }
            Op::Cast(outer @ (Cast::Trunc | Cast::ZExt | Cast::SExt), V::Inst(inner)) => {
                let Op::Cast(extension @ (Cast::ZExt | Cast::SExt), x) =
                    self.insts[inner as usize].op
                else {
                    return None;
                };
                let cast = match outer {
                    Cast::Trunc => {
                        let to = self.int_bits(inst.ty)?;
                        let from = self.int_bits(self.type_of(x))?;
                        match to.cmp(&from) {
                            std::cmp::Ordering::Less => Cast::Trunc,
                            std::cmp::Ordering::Equal => return Some(x),
                            std::cmp::Ordering::Greater => extension,
                        }
                    }
                    Cast::SExt => extension,
                    Cast::ZExt if extension == Cast::ZExt => Cast::ZExt,
                    _ => return None,
                };
                self.insts[i as usize].op = Op::Cast(cast, x);
                *changed = true;
                None
            }
            _ => None,
        }
    }
    // larp-fast-key-end

    /// The value instruction `i` is known to have without it, if any: a
    /// constant or an earlier value. May instead give `i` simpler operands
    /// (`changed` says so).
    fn simplify(&mut self, i: u32, changed: &mut bool) -> Option<V> {
        let ty = self.insts[i as usize].ty;
        match self.insts[i as usize].op {
            Op::Bin(op, a, b) => {
                // Floats: `x + 0.0`, `x * 1.0` and the like are not `x` for
                // every `x` (a negative zero, a signalling NaN).
                let bits = self.int_bits(ty)?;
                let (ka, kb) = (self.int_k(a).map(|k| k.1), self.int_k(b).map(|k| k.1));
                let all = mask(bits);
                if let (Some(x), Some(y)) = (ka, kb) {
                    // A shift by the width or more and a division by zero
                    // have no defined result: left as they are.
                    let amount = u32::try_from(y).ok().filter(|&y| y < bits);
                    let r = match op {
                        Bin::Add => x.wrapping_add(y),
                        Bin::Sub => x.wrapping_sub(y),
                        Bin::Mul => x.wrapping_mul(y),
                        Bin::And => x & y,
                        Bin::Or => x | y,
                        Bin::Xor => x ^ y,
                        Bin::Shl => x << amount?,
                        Bin::LShr => x >> amount?,
                        Bin::AShr => (signed(bits, x) >> amount?) as u64,
                        Bin::UDiv if y != 0 => x / y,
                        Bin::URem if y != 0 => x % y,
                        _ => return None,
                    };
                    return Some(self.k(ty, bits, r));
                }
                match (op, ka, kb) {
                    (
                        Bin::Add | Bin::Sub | Bin::Or | Bin::Xor | Bin::Shl | Bin::LShr | Bin::AShr,
                        _,
                        Some(0),
                    ) => Some(a),
                    (Bin::Add | Bin::Or | Bin::Xor, Some(0), _) => Some(b),
                    (Bin::Mul | Bin::UDiv, _, Some(1)) => Some(a),
                    (Bin::Mul, Some(1), _) => Some(b),
                    (Bin::Mul | Bin::And, _, Some(0)) => Some(b),
                    (Bin::Mul | Bin::And, Some(0), _) => Some(a),
                    (Bin::And, _, Some(m)) if m == all => Some(a),
                    (Bin::And, Some(m), _) if m == all => Some(b),
                    (Bin::Or, _, Some(m)) if m == all => Some(b),
                    (Bin::Or, Some(m), _) if m == all => Some(a),
                    (Bin::And | Bin::Or, _, _) if a == b => Some(a),
                    _ => None,
                }
            }
            Op::Cmp(p, a, b) if p <= pred::TRUE => {
                // Two float constants compare one way (`v_mul_legacy` asks
                // whether its constant factor is zero).
                let (V::Const(x), V::Const(y)) = (a, b) else {
                    return None;
                };
                let (Const::Float(x), Const::Float(y)) =
                    (&self.consts[x as usize].1, &self.consts[y as usize].1)
                else {
                    return None;
                };
                let (x, y) = (f32::from_bits(*x), f32::from_bits(*y));
                let unordered = x.is_nan() || y.is_nan();
                // Bits 0-2 of a predicate: equal, greater, less; bit 3:
                // or unordered.
                let holds = if unordered {
                    p & 8 != 0
                } else {
                    (p & 1 != 0 && x == y) || (p & 2 != 0 && x > y) || (p & 4 != 0 && x < y)
                };
                Some(self.bool(holds))
            }
            Op::Cmp(p, a, b) => {
                if !(pred::EQ..=pred::SLE).contains(&p) {
                    return None;
                }
                let holds = |x: u64, y: u64, bits: u32| {
                    let (sx, sy) = (signed(bits, x), signed(bits, y));
                    match p {
                        pred::EQ => x == y,
                        pred::NE => x != y,
                        pred::IUGT => x > y,
                        pred::IUGE => x >= y,
                        pred::IULT => x < y,
                        pred::IULE => x <= y,
                        pred::SGT => sx > sy,
                        pred::SGE => sx >= sy,
                        pred::SLT => sx < sy,
                        _ => sx <= sy,
                    }
                };
                if let (Some((bits, x)), Some((_, y))) = (self.int_k(a), self.int_k(b)) {
                    return Some(self.bool(holds(x, y, bits)));
                }
                if a == b {
                    return Some(self.bool(holds(0, 0, 32)));
                }
                // A bit widened and tested again is the bit.
                if p == pred::NE
                    && self.int_k(b).is_some_and(|k| k.1 == 0)
                    && let V::Inst(z) = a
                    && let Op::Cast(Cast::ZExt, x) = self.insts[z as usize].op
                    && self.type_of(x) == ty
                {
                    return Some(x);
                }
                None
            }
            Op::Select(c, mut t, mut f) => {
                if let Some((_, c)) = self.int_k(c) {
                    return Some(if c != 0 { t } else { f });
                }
                // Under the same condition an inner select is one of its
                // operands (two guarded writes of one register in a row).
                let mut inner = false;
                while let V::Inst(x) = t
                    && let Op::Select(c2, t2, _) = self.insts[x as usize].op
                    && c2 == c
                {
                    (t, inner) = (t2, true);
                }
                while let V::Inst(x) = f
                    && let Op::Select(c2, _, f2) = self.insts[x as usize].op
                    && c2 == c
                {
                    (f, inner) = (f2, true);
                }
                if t == f {
                    return Some(t);
                }
                if self.int_bits(ty) == Some(1)
                    && self.int_k(t).is_some_and(|k| k.1 == 1)
                    && self.int_k(f).is_some_and(|k| k.1 == 0)
                {
                    return Some(c);
                }
                if inner {
                    self.insts[i as usize].op = Op::Select(c, t, f);
                    *changed = true;
                }
                None
            }
            Op::Cast(op, x) => {
                let from = self.type_of(x);
                let through = match x {
                    V::Inst(y) => match self.insts[y as usize].op {
                        Op::Cast(op2, z) => Some((op2, z)),
                        _ => None,
                    },
                    _ => None,
                };
                match op {
                    Cast::Bitcast => {
                        if from == ty {
                            return Some(x);
                        }
                        // There and back: the bits are the same.
                        if let Some((Cast::Bitcast, z)) = through
                            && self.type_of(z) == ty
                        {
                            return Some(z);
                        }
                        let V::Const(c) = x else { return None };
                        let to_float = matches!(self.types[ty.0 as usize], TypeDef::Float);
                        match self.consts[c as usize].1 {
                            Const::Int(bits) if to_float && self.int_bits(from) == Some(32) => {
                                Some(self.f32(bits as u32))
                            }
                            Const::Float(bits) if self.int_bits(ty) == Some(32) => {
                                Some(self.int_const(ty, i64::from(bits as i32)))
                            }
                            _ => None,
                        }
                    }
                    Cast::ZExt | Cast::SExt | Cast::Trunc => {
                        let to = self.int_bits(ty)?;
                        if let Some((bits, k)) = self.int_k(x) {
                            let k = if op == Cast::SExt {
                                signed(bits, k) as u64
                            } else {
                                k
                            };
                            return Some(self.k(ty, to, k));
                        }
                        // Widened and narrowed again.
                        if op == Cast::Trunc
                            && let Some((Cast::ZExt | Cast::SExt, z)) = through
                            && self.type_of(z) == ty
                        {
                            return Some(z);
                        }
                        None
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// What kind of instruction `i` is for merging.
    fn class(&self, effects: &[Effect], i: u32) -> Effect {
        match &self.insts[i as usize].op {
            Op::Bin(..)
            | Op::Cast(..)
            | Op::Cmp(..)
            | Op::Select(..)
            | Op::Extract(..)
            | Op::Gep(..) => Effect::Pure,
            Op::Load(p) => {
                // A constant table reads the same whatever is stored.
                let base = match *p {
                    V::Inst(g) => match &self.insts[g as usize].op {
                        Op::Gep(_, base, _) => *base,
                        _ => *p,
                    },
                    _ => *p,
                };
                match base {
                    V::Global(g) if self.globals[g as usize].init.is_some() => Effect::Pure,
                    _ => Effect::Reads,
                }
            }
            Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) => Effect::Writes,
            Op::Phi(_) => Effect::Lanes,
            Op::Call(f, args) => {
                if self.is_derivative_call(*f, args) {
                    Effect::Lanes
                } else {
                    effects[*f as usize]
                }
            }
        }
    }

    /// Whether the program holds a store to a buffer or an atomic (texture
    /// stores change no buffer).
    fn stores_to_buffers(&self) -> bool {
        let is_store: Vec<bool> = self
            .funcs
            .iter()
            .map(|f| {
                let name = f.name.strip_prefix("dx.op.").unwrap_or(&f.name);
                name.starts_with("bufferStore")
                    || name.starts_with("rawBufferStore")
                    || name.starts_with("atomic")
            })
            .collect();
        if !is_store.iter().any(|&s| s) {
            return false;
        }
        self.blocks.iter().flat_map(|blk| &blk.body).any(|&i| {
            matches!(self.insts[i as usize].op, Op::Call(f, _) if is_store[f as usize])
        })
    }

    fn fixed_funcs(&self) -> FixedFuncs {
        let mut buf_load = Vec::with_capacity(self.funcs.len());
        let mut annotate = None;
        let mut binding = None;
        for (idx, f) in self.funcs.iter().enumerate() {
            let name = f.name.as_str();
            let short = name.strip_prefix("dx.op.").unwrap_or(name);
            buf_load.push(short.starts_with("rawBufferLoad") || short.starts_with("bufferLoad"));
            if name == "dx.op.annotateHandle" {
                annotate = Some(idx as u32);
            } else if name == "dx.op.createHandleFromBinding" {
                binding = Some(idx as u32);
            }
        }
        FixedFuncs { buf_load, annotate, binding }
    }

    /// [`FIXED`]: whether `i` reads a buffer the program cannot change:
    /// any buffer read where the program stores to none (`every`), else a
    /// read of one of the host's own tables, which no view of the title's
    /// lies in.
    fn fixed_read(&self, i: u32, every: bool, ff: &FixedFuncs) -> bool {
        let call = |v: V, expected_fn: Option<u32>| -> Option<&[V]> {
            let target = expected_fn?;
            let V::Inst(a) = v else { return None };
            let Op::Call(f, args) = &self.insts[a as usize].op else {
                return None;
            };
            (*f == target).then_some(&args[..])
        };
        let Op::Call(f, args) = &self.insts[i as usize].op else {
            return false;
        };
        if !ff.buf_load[*f as usize] {
            return false;
        }
        if every {
            return true;
        }
        // The handle's binding: (first, last, space, class), class 0 an SRV.
        let binding = || -> Option<bool> {
            let annotated = call(*args.get(1)?, ff.annotate)?;
            let made = call(*annotated.get(1)?, ff.binding)?;
            let V::Const(bind) = *made.get(1)? else {
                return None;
            };
            let Const::Aggregate(fields) = &self.consts[bind as usize].1 else {
                return None;
            };
            let field = |n: usize| match self.consts[*fields.get(n)? as usize].1 {
                Const::Int(x) => Some(x as u64 & 0xffff_ffff),
                _ => None,
            };
            let tables = [SLOT_TABLES, SLOT_SHIFTS, SLOT_STRIDES].map(u64::from);
            Some(tables.contains(&field(0)?) && field(2)? == u64::from(ROOT_CBV_SPACE) && field(3)? == 0)
        };
        binding().unwrap_or(false)
    }

    /// [`FOLD`], [`REUSE`], [`FACTS`], [`LOADS`] and [`FIXED`]: one walk over the
    /// dominator tree. Returns whether anything changed.
    pub(super) fn merge(&mut self, passes: u32) -> bool {
        if self.blocks.is_empty() {
            return false;
        }
        let effects = self.effects();
        let tree = self.dominator_tree();
        let fixed = (passes & FIXED != 0).then(|| (!self.stores_to_buffers(), self.fixed_funcs()));
        let regions = (passes & DOM_LOADS != 0).then(|| self.memory_regions(&tree, &effects));
        let mut repl: Vec<Option<V>> = vec![None; self.insts.len()];
        let mut changed = false;
        // Joins of one value: until none is left (one gone can leave
        // another with one value).
        if passes & FOLD != 0 {
            let mut again = true;
            while again {
                again = false;
                for &b in &tree.order {
                    for &p in &self.blocks[b].phis {
                        if repl[p as usize].is_some() {
                            continue;
                        }
                        let Op::Phi(incoming) = &self.insts[p as usize].op else {
                            continue;
                        };
                        let mut one = None;
                        let mut same = true;
                        for &(v, _) in incoming {
                            let v = resolve(&repl, v);
                            if v == V::Inst(p) {
                                continue;
                            }
                            match one {
                                None => one = Some(v),
                                Some(o) if o == v => {}
                                Some(_) => same = false,
                            }
                        }
                        if let (true, Some(v)) = (same, one) {
                            repl[p as usize] = Some(v);
                            again = true;
                            changed = true;
                        }
                    }
                }
            }
        }
        // The values every path to the block being walked has computed
        // (those of the blocks above it in the tree, and its own so far).
        let mut known = InstSet::default();
        let mut known_undo: Vec<(u64, u32)> = Vec::new();
        // [`DOM_LOADS`]: raw view reads by (memory region, function,
        // arguments), for the blocks above the one being walked.
        let mut known_dom_loads: FxHashMap<(usize, u32, Vec<V>), V> = FxHashMap::default();
        let mut dom_loads_undo: Vec<(usize, u32, Vec<V>)> = Vec::new();
        // The reads of the block being walked since its last store.
        let mut read = InstSet::default();
        let mut facts = Facts::new(self.insts.len());
        let mut joins: FxHashMap<Vec<(usize, V)>, V> = FxHashMap::default();
        let (yes, no) = (self.bool(true), self.bool(false));
        enum Step {
            Enter(usize),
            Leave(usize, usize, usize, usize),
        }
        let mut steps = vec![Step::Enter(0)];
        while let Some(step) = steps.pop() {
            let b = match step {
                Step::Enter(b) => b,
                Step::Leave(known_mark, dom_mark, bits_mark, cmp_mark) => {
                    for (hash, idx) in known_undo.drain(known_mark..) {
                        known.remove(hash, idx);
                    }
                    for k in dom_loads_undo.drain(dom_mark..) {
                        known_dom_loads.remove(&k);
                    }
                    for idx in facts.bits_undo.drain(bits_mark..) {
                        facts.bits[idx as usize] = 0;
                    }
                    for k in facts.compares_undo.drain(cmp_mark..) {
                        facts.compares.remove(&k);
                    }
                    continue;
                }
            };
            let known_mark = known_undo.len();
            let dom_mark = dom_loads_undo.len();
            let bits_mark = facts.bits_undo.len();
            let cmp_mark = facts.compares_undo.len();
            // Reached from one block alone, by one side of its branch: the
            // condition is that side's, here and in every block below.
            if passes & FACTS != 0
                && let [p] = tree.preds[b][..]
                && let Some(Term::CondBr(c, t, f)) = self.blocks[p].term
                && t != f
            {
                self.learn(resolve(&repl, c), b == t, &mut facts, 8);
            }
            let has_bits = !facts.bits_undo.is_empty();
            let known_bit = |facts_bits: &[u8], v: V| match v {
                V::Inst(idx) => match facts_bits[idx as usize] {
                    2 => yes,
                    1 => no,
                    _ => v,
                },
                _ => v,
            };
            let mut region = regions.as_ref().map_or(0, |r| r[b]);
            read.clear();
            // Two joins of the same values from the same blocks are one.
            if passes & REUSE != 0 && self.blocks[b].phis.len() > 1 {
                joins.clear();
                for &p in &self.blocks[b].phis {
                    if repl[p as usize].is_some() {
                        continue;
                    }
                    let ty = self.insts[p as usize].ty;
                    let Op::Phi(incoming) = &self.insts[p as usize].op else {
                        continue;
                    };
                    let mut key: Vec<(usize, V)> = Vec::with_capacity(incoming.len() + 1);
                    for &(v, from) in incoming {
                        key.push((from, resolve(&repl, v)));
                    }
                    key.sort_unstable();
                    // The type too: an undefined value of one type is not
                    // that of another.
                    key.push((ty.0 as usize, V::Global(u32::MAX)));
                    match joins.get(&key) {
                        Some(&first) => {
                            repl[p as usize] = Some(first);
                            changed = true;
                        }
                        None => {
                            joins.insert(key, V::Inst(p));
                        }
                    }
                }
            }
            let body = std::mem::take(&mut self.blocks[b].body);
            let mut kept = Vec::with_capacity(body.len());
            for i in body {
                map_operands(&mut self.insts[i as usize].op, |v| {
                    let v = resolve(&repl, v);
                    if !has_bits {
                        return v;
                    }
                    let bit = known_bit(&facts.bits, v);
                    changed |= bit != v;
                    bit
                });
                if !facts.compares.is_empty()
                    && let Op::Cmp(p, x, y) = self.insts[i as usize].op
                    && let Some(&holds) = facts.compares.get(&canonical_cmp(p, x, y))
                {
                    repl[i as usize] = Some(if holds { yes } else { no });
                    changed = true;
                    continue;
                }
                if passes & FOLD != 0
                    && let Some(v) = self.simplify(i, &mut changed)
                {
                    repl[i as usize] = Some(v);
                    changed = true;
                    continue;
                }
                // larp-fast-key-begin
                if self.fast_fp
                    && let Some(v) = self.simplify_integer(i, &mut changed)
                {
                    repl[i as usize] = Some(v);
                    changed = true;
                    continue;
                }
                // larp-fast-key-end
                if passes & INT_RANGE != 0
                    && let Some(v) = self.simplify_int_range(i, &mut changed)
                {
                    repl[i as usize] = Some(v);
                    changed = true;
                    continue;
                }
                let class = self.class(&effects, i);
                let unchanging = match class {
                    Effect::Pure => passes & REUSE != 0,
                    Effect::Reads => fixed
                        .as_ref()
                        .is_some_and(|(every, ff)| self.fixed_read(i, *every, ff)),
                    _ => false,
                };
                if unchanging {
                    match known.get_or_insert(&self.insts, &self.types, i) {
                        Lookup::Hit(first) => {
                            repl[i as usize] = Some(first);
                            changed = true;
                            continue;
                        }
                        Lookup::Inserted(hash) => known_undo.push((hash, i)),
                        Lookup::Unkeyable => {}
                    }
                } else if regions.is_some()
                    && class == Effect::Reads
                    && let Some(key) = self.raw_srv_key(i, region)
                {
                    if let Some(&first) = known_dom_loads.get(&key) {
                        repl[i as usize] = Some(first);
                        changed = true;
                        continue;
                    }
                    known_dom_loads.insert(key.clone(), V::Inst(i));
                    dom_loads_undo.push(key);
                }
                // Reads of memory, and wave operations (the same lanes run
                // the whole block): the block's own earlier one.
                if passes & LOADS != 0
                    && matches!(class, Effect::Reads | Effect::Lanes)
                    && let Lookup::Hit(first) = read.get_or_insert(&self.insts, &self.types, i)
                {
                    repl[i as usize] = Some(first);
                    changed = true;
                    continue;
                }
                if class == Effect::Writes {
                    region = self.blocks.len() + i as usize;
                    read.clear();
                }
                kept.push(i);
            }
            self.blocks[b].body = kept;
            if let Some(Term::CondBr(c, t, f)) = self.blocks[b].term {
                let c = resolve(&repl, c);
                let c = if has_bits { known_bit(&facts.bits, c) } else { c };
                self.blocks[b].term = Some(Term::CondBr(c, t, f));
            }
            steps.push(Step::Leave(known_mark, dom_mark, bits_mark, cmp_mark));
            for &c in tree.children[b].iter().rev() {
                steps.push(Step::Enter(c));
            }
        }
        if !changed {
            return false;
        }
        self.rewrite_values(&repl);
        true
    }


    fn def_op(&self, v: V) -> Option<&Op> {
        let V::Inst(i) = v else { return None };
        Some(&self.insts[i as usize].op)
    }

    fn undef_value(&self, v: V) -> bool {
        matches!(v, V::Const(c) if matches!(self.consts[c as usize].1, Const::Undef))
    }

    /// The operands of a `dx.op.binary.i32` of `opcode`.
    fn binary_i32_operands(&self, op: &Op, opcode: i64) -> Option<(V, V)> {
        let Op::Call(f, args) = op else { return None };
        let [code, a, b] = args[..] else {
            return None;
        };
        (self.int_value(code) == Some(opcode) && self.funcs[*f as usize].name == "dx.op.binary.i32")
            .then_some((a, b))
    }

    /// [`INT_RANGE`]: an upper bound of `v` as an unsigned number of `bits`
    /// bits, `depth` steps deep (vodka's `unsigned_max`, without its rules
    /// on the host's tables). A loop's join reaches the depth limit and so
    /// the full range, unless a mask or clamp on its back edge bounds it.
    fn range_max(&self, v: V, bits: u32, depth: u32) -> u64 {
        if let Some((_, k)) = self.int_k(v) {
            return k;
        }
        let full = mask(bits);
        let V::Inst(i) = v else { return full };
        if depth == 0 {
            return full;
        }
        let bound = |x| self.range_max(x, bits, depth - 1);
        let constant = |x| self.int_k(x).map(|(_, k)| k);
        let op = &self.insts[i as usize].op;
        match *op {
            Op::Bin(Bin::And, a, b) => {
                let a = bound(a);
                if a == 0 { 0 } else { a.min(bound(b)) }
            }
            Op::Bin(Bin::Or | Bin::Xor, a, b) => {
                // The numeric maximum is not itself a mask of possible bits.
                let possible = |x| {
                    constant(x).unwrap_or_else(|| u64::MAX.checked_shr(bound(x).leading_zeros()).unwrap_or(0))
                };
                let a = possible(a);
                if a == full { full } else { (a | possible(b)).min(full) }
            }
            Op::Bin(Bin::Add, a, b) => bound(a).saturating_add(bound(b)).min(full),
            Op::Bin(Bin::Mul, a, b) => bound(a).saturating_mul(bound(b)).min(full),
            Op::Bin(Bin::LShr | Bin::Shl, a, b) => {
                let Some(n) = constant(b).filter(|&n| n < u64::from(bits)) else {
                    return full;
                };
                let max = bound(a);
                if matches!(op, Op::Bin(Bin::LShr, ..)) {
                    max >> n
                } else if max <= full >> n {
                    max << n
                } else {
                    full & (full << n)
                }
            }
            Op::Cast(Cast::ZExt, x) => match self.int_bits(self.type_of(x)) {
                Some(from) => self.range_max(x, from, depth - 1).min(full),
                None => full,
            },
            Op::Select(_, a, b) => {
                let a = bound(a);
                if a == full { full } else { a.max(bound(b)) }
            }
            Op::Phi(ref incoming) if !incoming.is_empty() => {
                let mut max = 0;
                for &(x, _) in incoming {
                    max = max.max(bound(x));
                    if max == full {
                        break;
                    }
                }
                max
            }
            Op::Call(f, ref args) => {
                let name = self.funcs[f as usize].name.as_str();
                let code = args.first().and_then(|&c| self.int_value(c));
                if name == "dx.op.legacyF32ToF16" && code == Some(130) {
                    0xFFFF.min(full)
                } else if name == "dx.op.tertiary.i32"
                    && args.len() == 4
                    && code == Some(52)
                    && let Some((_, w)) = self.int_k(args[1])
                {
                    // Ubfe: a field of at most `w & 31` bits (0 for a width of 0, and
                    // fewer where it runs past bit 31).
                    ((1u64 << ((w as u32) & 31)) - 1).min(full)
                } else if name == "dx.op.tertiary.i32"
                    && let &[_, a, b, c] = args.as_slice()
                    && code == Some(49)
                {
                    bound(a).saturating_mul(bound(b)).saturating_add(bound(c)).min(full)
                } else if let Some((a, b)) = self.binary_i32_operands(op, 40) {
                    bound(a).min(bound(b))
                } else if let Some((a, b)) = self.binary_i32_operands(op, 39) {
                    bound(a).max(bound(b))
                } else {
                    full
                }
            }
            _ => full,
        }
    }

    /// [`INT_RANGE`]: whether `a + b` of `bits` bits cannot wrap, by
    /// [`Self::range_max`].
    fn range_add_cannot_wrap(&self, a: V, b: V, bits: u32) -> bool {
        self.range_max(a, bits, 8)
            .checked_add(self.range_max(b, bits, 8))
            .is_some_and(|max| max <= mask(bits))
    }

    /// [`INT_RANGE`]: a clamp, mask or overflow test that cannot change a
    /// value gives that value; an integer cast of a cast is one cast. May
    /// instead give `i` simpler operands (`changed` says so). From vodka
    /// (`simplify_integer`), on [`Self::range_max`].
    fn simplify_int_range(&mut self, i: u32, changed: &mut bool) -> Option<V> {
        let inst = &self.insts[i as usize];
        match inst.op {
            Op::Cmp(pred::IULT, sum, base) => {
                // `a + b < a` is the test for a wrapped sum.
                let &Op::Bin(Bin::Add, a, b) = self.def_op(sum)? else {
                    return None;
                };
                let bits = self.int_bits(self.type_of(sum))?;
                if (base == a || base == b) && self.range_add_cannot_wrap(a, b, bits) {
                    return Some(self.bool(false));
                }
                None
            }
            Op::Call(..) => {
                // UMax(a + b, a) is the sum where it cannot wrap.
                if let Some((p, q)) = self.binary_i32_operands(&inst.op, 39) {
                    for (sum, term) in [(p, q), (q, p)] {
                        if let Some(&Op::Bin(Bin::Add, x, y)) = self.def_op(sum)
                            && (term == x || term == y)
                            && self.range_add_cannot_wrap(x, y, 32)
                        {
                            return Some(sum);
                        }
                    }
                }
                let (x, limit) = self.umin_limit(&inst.op)?;
                if self.range_max(x, 32, 6) <= limit {
                    return Some(x);
                }
                if self.int_k(x).is_some() {
                    return Some(self.k(inst.ty, 32, limit));
                }
                // The outer clamp is the tighter one (else the rule above
                // held): it applies to the inner clamp's input directly.
                if let V::Inst(inner) = x
                    && let Some((input, _)) = self.umin_limit(&self.insts[inner as usize].op)
                    && let Op::Call(_, args) = &mut self.insts[i as usize].op
                {
                    for arg in &mut args[1..] {
                        if *arg == x {
                            *arg = input;
                        }
                    }
                    *changed = true;
                }
                None
            }
            Op::Bin(Bin::And, a, b) => {
                let (x, bits, k) = self
                    .int_k(b)
                    .map(|(w, k)| (a, w, k))
                    .or_else(|| self.int_k(a).map(|(w, k)| (b, w, k)))?;
                let max = self.range_max(x, bits, 6);
                let possible = u64::MAX.checked_shr(max.leading_zeros()).unwrap_or(0);
                // The bits the mask clears are all below `count`, and those
                // of `x` are 0.
                let cleared = possible & !k;
                let count = u64::BITS - cleared.leading_zeros();
                self.low_bits_zero(x, count, 4).then_some(x)
            }
            Op::Cast(outer @ (Cast::Trunc | Cast::ZExt | Cast::SExt), V::Inst(inner)) => {
                let Op::Cast(extension @ (Cast::ZExt | Cast::SExt), x) = self.insts[inner as usize].op else {
                    return None;
                };
                let cast = match outer {
                    Cast::Trunc => {
                        let to = self.int_bits(inst.ty)?;
                        let from = self.int_bits(self.type_of(x))?;
                        match to.cmp(&from) {
                            std::cmp::Ordering::Less => Cast::Trunc,
                            std::cmp::Ordering::Equal => return Some(x),
                            std::cmp::Ordering::Greater => extension,
                        }
                    }
                    Cast::SExt => extension,
                    Cast::ZExt if extension == Cast::ZExt => Cast::ZExt,
                    _ => return None,
                };
                self.insts[i as usize].op = Op::Cast(cast, x);
                *changed = true;
                None
            }
            _ => None,
        }
    }

    /// [`WIDE`]: whether `a + b` (32 bits) cannot wrap, by
    /// [`Self::unsigned_max`].
    fn add_cannot_wrap(&self, a: V, b: V) -> bool {
        self.unsigned_max(a, 32, 8)
            .checked_add(self.unsigned_max(b, 32, 8))
            .is_some_and(|max| max <= mask(32))
    }

    /// [`WIDE`]: whether the low `count` bits of `v` are 0.
    fn low_bits_zero(&self, v: V, count: u32, depth: u32) -> bool {
        if count == 0 {
            return true;
        }
        if let Some((_, k)) = self.int_k(v) {
            return k.trailing_zeros() >= count;
        }
        if depth == 0 {
            return false;
        }
        let aligned = |x| self.low_bits_zero(x, count, depth - 1);
        match self.def_op(v) {
            Some(&Op::Bin(Bin::Shl, x, s)) => self.int_k(s).is_some_and(|(bits, s)| {
                s < u64::from(bits) && self.low_bits_zero(x, count.saturating_sub(s as u32), depth - 1)
            }),
            Some(&Op::Bin(Bin::Add | Bin::Sub | Bin::Or | Bin::Xor, a, b)) | Some(&Op::Select(_, a, b)) => {
                aligned(a) && aligned(b)
            }
            Some(&Op::Bin(Bin::And, a, b)) => aligned(a) || aligned(b),
            _ => false,
        }
    }

    /// [`WIDE`]: the trailing zero bits `v` surely has (a constant's, or a
    /// shift's, product's or mask's by a constant).
    fn low_zero_bits(&self, v: V) -> u32 {
        if let Some((32, k)) = self.int_k(v) {
            return (k as u32).trailing_zeros();
        }
        let V::Inst(id) = v else {
            return 0;
        };
        match &self.insts[id as usize].op {
            Op::Bin(Bin::Shl, _, s) => self.int_k(*s).map_or(0, |(_, k)| k.min(32) as u32),
            Op::Bin(Bin::Mul | Bin::And, a, b) => {
                let za = self.int_k(*a).map_or(0, |(_, k)| (k as u32).trailing_zeros());
                let zb = self.int_k(*b).map_or(0, |(_, k)| (k as u32).trailing_zeros());
                za.max(zb)
            }
            _ => 0,
        }
    }

    /// [`WIDE`]: the sum in `UMax(sum, term)` when it is at least `term`
    /// already (it cannot wrap).
    fn nonwrapping_max_sum(&self, op: &Op) -> Option<V> {
        let (a, b) = self.binary_i32_operands(op, 39)?;
        for (sum, term) in [(a, b), (b, a)] {
            if let Some(&Op::Bin(Bin::Add, x, y)) = self.def_op(sum)
                && (term == x || term == y)
                && self.add_cannot_wrap(x, y)
            {
                return Some(sum);
            }
        }
        None
    }

    /// [`WIDE`]: a byte address as terms and a constant: sums that cannot
    /// wrap, ors of a constant into zero bits, clamps that change nothing.
    fn split_byte_address(&self, at: V, depth: u32, terms: &mut Vec<V>, offset: &mut u32) {
        if let Some((32, k)) = self.int_k(at) {
            *offset = offset.wrapping_add(k as u32);
            return;
        }
        if depth != 0
            && let Some(op) = self.def_op(at)
        {
            let next = depth - 1;
            if let Some((x, limit)) = self.umin_limit(op)
                && self.unsigned_max(x, 32, 8) <= limit
            {
                return self.split_byte_address(x, next, terms, offset);
            }
            if let Some(sum) = self.nonwrapping_max_sum(op) {
                return self.split_byte_address(sum, next, terms, offset);
            }
            if let Op::Select(c, _, sum) = *op
                && let Some(&Op::Cmp(pred::IULT, checked_sum, base)) = self.def_op(c)
                && sum == checked_sum
                && let Some(&Op::Bin(Bin::Add, a, b)) = self.def_op(sum)
                && (base == a || base == b)
                && self.add_cannot_wrap(a, b)
            {
                return self.split_byte_address(sum, next, terms, offset);
            }
            if let Op::Bin(Bin::Add, a, b) = *op
                && self.add_cannot_wrap(a, b)
            {
                self.split_byte_address(a, next, terms, offset);
                return self.split_byte_address(b, next, terms, offset);
            }
            if let Op::Bin(Bin::Or, a, b) = *op {
                for (base, literal) in [(a, b), (b, a)] {
                    if let Some((32, k)) = self.int_k(literal)
                        && self.low_bits_zero(base, u64::BITS - k.leading_zeros(), 6)
                    {
                        *offset = offset.wrapping_add(k as u32);
                        return self.split_byte_address(base, next, terms, offset);
                    }
                }
            }
        }
        terms.push(at);
    }

    /// [`WIDE`]: a raw read's address as sorted terms, a constant, and
    /// whether it was under the host's 2 GiB clamp (`UMin(x, 0x7fff_ffc0)`,
    /// `Shader::op`; taken off here, the wide read is clamped again).
    fn raw_load_terms_offset(&self, v: V) -> Option<(Vec<V>, u32, bool)> {
        if let Some(op) = self.def_op(v)
            && let Some((inner, 0x7fff_ffc0)) = self.umin_limit(op)
        {
            let mut terms = Vec::new();
            let mut offset = 0u32;
            self.split_byte_address(inner, 6, &mut terms, &mut offset);
            terms.sort_unstable();
            return Some((terms, offset, true));
        }
        let mut terms = Vec::new();
        let mut offset = 0u32;
        self.split_byte_address(v, 6, &mut terms, &mut offset);
        if terms.len() == 1 && terms[0] == v && offset == 0 {
            let (base, off) = self.raw_addr_base_offset(v)?;
            let t = base.into_iter().collect();
            return Some((t, off, false));
        }
        terms.sort_unstable();
        Some((terms, offset, false))
    }

    fn raw_addr_base_offset(&self, v: V) -> Option<(Option<V>, u32)> {
        if let Some((32, k)) = self.int_k(v) {
            return Some((None, k as u32));
        }
        if let V::Inst(id) = v
            && let Op::Bin(Bin::Or, a, b) = &self.insts[id as usize].op
        {
            let (base, k) = if let Some((32, k)) = self.int_k(*b) {
                (*a, k as u32)
            } else if let Some((32, k)) = self.int_k(*a) {
                (*b, k as u32)
            } else {
                return Some((Some(v), 0));
            };
            if k == 0 || self.low_zero_bits(base) >= (32 - k.leading_zeros()) {
                return Some((Some(base), k));
            }
        }
        // (vodka also splits a sum with a constant here; one that may wrap
        // is not two places 4 bytes apart, so, as DILIH 1.4.1 does, that is
        // left to `split_byte_address`'s proof.)
        Some((Some(v), 0))
    }

    /// [`WIDE`]: reads of consecutive dwords (1, 2 or 3 each) of one read-only raw buffer view
    /// in one block, with no write between them and only their values used, are one read of
    /// up to 4 dwords, placed at the first of them. D3D12 checks each 32-bit component of a
    /// raw read against the view's bounds, so the dwords are those the reads gave. From
    /// vodka (`coalesce_raw_loads`), as DILIH 1.4.1 ported it (`bitcode/opt/vodka.rs`).
    fn coalesce_raw_loads(&mut self) -> bool {
        let mut repl_extract: FxHashMap<(u32, u32), (V, u32)> = FxHashMap::default();
        let mut only_extract_uses = vec![true; self.insts.len()];
        // (ours: the highest component taken of each read, which must be
        // one it reads, or that extract would be left reading a read gone)
        let mut last_lane = vec![0u32; self.insts.len()];
        for blk in &self.blocks {
            for &p in &blk.phis {
                for_each_operand(&self.insts[p as usize].op, |v| {
                    if let V::Inst(id) = v {
                        only_extract_uses[id as usize] = false;
                    }
                });
            }
            for &id in &blk.body {
                if let Op::Extract(V::Inst(src), k @ 0..=3) = self.insts[id as usize].op {
                    last_lane[src as usize] = last_lane[src as usize].max(k);
                    continue;
                }
                for_each_operand(&self.insts[id as usize].op, |v| {
                    if let V::Inst(src) = v {
                        only_extract_uses[src as usize] = false;
                    }
                });
            }
            if let Some(Term::CondBr(V::Inst(id), _, _)) = blk.term {
                only_extract_uses[id as usize] = false;
            }
        }
        let effects = self.effects();
        let i32_ty = self.int(32);
        let mut def_block = vec![usize::MAX; self.insts.len()];
        let mut def_pos = vec![usize::MAX; self.insts.len()];
        for (b, blk) in self.blocks.iter().enumerate() {
            for &p in &blk.phis {
                def_block[p as usize] = b;
            }
            for (pos, &id) in blk.body.iter().enumerate() {
                def_block[id as usize] = b;
                def_pos[id as usize] = pos;
            }
        }
        let is_before = |v: V, b: usize, pos: usize| -> bool {
            let V::Inst(id) = v else {
                return true;
            };
            (id as usize) < def_block.len() && (def_block[id as usize] != b || def_pos[id as usize] < pos)
        };

        #[derive(Clone)]
        struct Candidate {
            pos: usize,
            inst: u32,
            handle: V,
            terms: Vec<V>,
            clamped_2gb: bool,
            off: u32,
            width: u32,
            addr: V,
        }

        let mut any_changed = false;
        for b in 0..self.blocks.len() {
            let body_len = self.blocks[b].body.len();
            let mut region_id = 0usize;
            let mut by_key: std::collections::BTreeMap<(usize, V, Vec<V>, bool, u32), Vec<Candidate>> =
                std::collections::BTreeMap::new();
            for pos in 0..body_len {
                let id = self.blocks[b].body[pos];
                if self.class(&effects, id) == Effect::Writes {
                    region_id += 1;
                    continue;
                }
                let Some((f, args, _)) = self.raw_srv_load(id) else {
                    continue;
                };
                if !only_extract_uses[id as usize] {
                    continue;
                }
                let [_, handle, index, elem_off, mask_v, align_v] = args else {
                    continue;
                };
                if !self.undef_value(*elem_off) || self.int_k(*align_v) != Some((32, 4)) {
                    continue;
                }
                let width = match self.int_k(*mask_v) {
                    Some((8, 1)) => 1,
                    Some((8, 3)) => 2,
                    Some((8, 7)) => 3,
                    _ => continue,
                };
                if last_lane[id as usize] >= width {
                    continue;
                }
                let Some((terms, off, clamped_2gb)) = self.raw_load_terms_offset(*index) else {
                    continue;
                };
                if !terms.is_empty() && off >= 0x1000_0000 {
                    continue;
                }
                by_key.entry((region_id, *handle, terms.clone(), clamped_2gb, f)).or_default().push(Candidate {
                    pos,
                    inst: id,
                    handle: *handle,
                    terms,
                    clamped_2gb,
                    off,
                    width,
                    addr: *index,
                });
            }
            if by_key.is_empty() {
                continue;
            }
            let mut removed = vec![false; body_len];
            let mut insertions: Vec<(usize, u32)> = Vec::new();
            for (_, mut cands) in by_key {
                if cands.len() < 2 {
                    continue;
                }
                cands.sort_by_key(|c| (c.off, c.pos));
                let mut i = 0;
                while i < cands.len() {
                    let run_start = cands[i].off;
                    let mut run = vec![cands[i].clone()];
                    let mut cur_end = run_start.saturating_add(4 * cands[i].width);
                    let mut j = i + 1;
                    // (a gap of one dword between two reads is read too, and not used; a read
                    // overlapping the run stays as it is)
                    while j < cands.len() && cur_end - run_start < 16 {
                        if let Some(new_end) = cands[j].off.checked_add(4 * cands[j].width)
                            && cands[j].off >= cur_end
                            && cands[j].off <= cur_end + 4
                            && new_end - run_start <= 16
                        {
                            cur_end = new_end;
                            run.push(cands[j].clone());
                            j += 1;
                        } else if cands[j].off < cur_end {
                            j += 1;
                        } else {
                            break;
                        }
                    }
                    let total_dwords = (cur_end - run_start) / 4;
                    i = if run.len() >= 2 { j } else { i + 1 };
                    if run.len() < 2 {
                        continue;
                    }
                    let first_pos = run.iter().map(|c| c.pos).min().unwrap();
                    let min_cand = &run[0];
                    if !is_before(min_cand.handle, b, first_pos) || !min_cand.terms.iter().all(|&t| is_before(t, b, first_pos)) {
                        continue;
                    }
                    let wide_mask = self.i8(((1u32 << total_dwords) - 1) as u8);
                    let wide_addr = if is_before(min_cand.addr, b, first_pos) {
                        min_cand.addr
                    } else if !min_cand.terms.is_empty() {
                        let mut acc = min_cand.terms[0];
                        for &t in &min_cand.terms[1..] {
                            let add_id = self.insts.len() as u32;
                            self.insts.push(Inst { ty: i32_ty, op: Op::Bin(Bin::Add, acc, t) });
                            insertions.push((first_pos, add_id));
                            acc = V::Inst(add_id);
                        }
                        if min_cand.off != 0 {
                            let off_c = self.i32(min_cand.off);
                            let add_id = self.insts.len() as u32;
                            self.insts.push(Inst { ty: i32_ty, op: Op::Bin(Bin::Add, acc, off_c) });
                            insertions.push((first_pos, add_id));
                            acc = V::Inst(add_id);
                        }
                        if min_cand.clamped_2gb {
                            let sig = self.func_ty(i32_ty, vec![i32_ty; 3]);
                            self.ptr(sig);
                            let V::Func(bin_f) = self.function("dx.op.binary.i32", sig, Some(Attr::ReadNone), false) else {
                                unreachable!("a function")
                            };
                            let k40 = self.i32(40);
                            let k_limit = self.i32(0x7fff_ffc0);
                            let umin_id = self.insts.len() as u32;
                            self.insts.push(Inst { ty: i32_ty, op: Op::Call(bin_f, vec![k40, acc, k_limit]) });
                            insertions.push((first_pos, umin_id));
                            acc = V::Inst(umin_id);
                        }
                        acc
                    } else {
                        continue;
                    };
                    if let Op::Call(_, ref mut args) = self.insts[min_cand.inst as usize].op {
                        args[2] = wide_addr;
                        args[4] = wide_mask;
                    }
                    if min_cand.pos != first_pos {
                        removed[min_cand.pos] = true;
                        insertions.push((first_pos, min_cand.inst));
                    }
                    let wide_v = V::Inst(min_cand.inst);
                    for c in &run {
                        let lane_base = (c.off - run_start) / 4;
                        if c.inst != min_cand.inst {
                            removed[c.pos] = true;
                        }
                        for k in 0..c.width {
                            let dst_lane = lane_base + k;
                            if !(c.inst == min_cand.inst && dst_lane == k) {
                                repl_extract.insert((c.inst, k), (wide_v, dst_lane));
                            }
                        }
                    }
                    any_changed = true;
                }
            }
            if !removed.iter().any(|&r| r) && insertions.is_empty() {
                continue;
            }
            insertions.sort_by_key(|&(pos, _)| pos);
            let old_body = std::mem::take(&mut self.blocks[b].body);
            let mut new_body = Vec::with_capacity(old_body.len() + insertions.len());
            let mut ins_it = insertions.into_iter().peekable();
            for (pos, id) in old_body.into_iter().enumerate() {
                while let Some(&(ins_pos, ins_id)) = ins_it.peek()
                    && ins_pos == pos
                {
                    new_body.push(ins_id);
                    ins_it.next();
                }
                if !removed[pos] {
                    new_body.push(id);
                }
            }
            new_body.extend(ins_it.map(|(_, id)| id));
            self.blocks[b].body = new_body;
        }
        if !repl_extract.is_empty() {
            for inst in &mut self.insts {
                if let Op::Extract(V::Inst(src), k) = inst.op
                    && let Some(&(new_v, new_k)) = repl_extract.get(&(src, k))
                {
                    inst.op = Op::Extract(new_v, new_k);
                }
            }
        }
        any_changed
    }


    /// [`DOM_LOADS`]: a raw buffer read (`dx.op.rawBufferLoad.*`) through
    /// an annotated handle whose properties are a read-only raw buffer
    /// view (kind 11, no writable, coherent or ordered flag): its function,
    /// arguments and source handle. From vodka (`raw_srv_load`).
    fn raw_srv_load(&self, i: u32) -> Option<(u32, &[V], V)> {
        let Op::Call(f, args) = &self.insts[i as usize].op else {
            return None;
        };
        if !self.funcs[*f as usize].name.starts_with("dx.op.rawBufferLoad.") {
            return None;
        }
        let V::Inst(handle) = *args.get(1)? else {
            return None;
        };
        let Op::Call(annotate, a) = &self.insts[handle as usize].op else {
            return None;
        };
        if self.funcs[*annotate as usize].name != "dx.op.annotateHandle" {
            return None;
        }
        let V::Const(props) = *a.get(2)? else {
            return None;
        };
        let Const::Aggregate(words) = &self.consts[props as usize].1 else {
            return None;
        };
        let src = *a.get(1)?;
        (self.int_k(V::Const(*words.first()?)) == Some((32, 11))).then_some((*f, args.as_slice(), src))
    }

    /// [`DOM_LOADS`]: per block, the memory region it starts in. A block
    /// takes its predecessors' last region only when they all agree; one
    /// not walked yet (a loop's back edge) gives the block a region of its
    /// own, and so does any instruction with an effect. Block and
    /// instruction regions use disjoint numbers. From vodka
    /// (`memory_regions`).
    fn memory_regions(&self, tree: &Tree, effects: &[Effect]) -> Vec<usize> {
        let n = self.blocks.len();
        let mut entry: Vec<_> = (0..n).collect();
        let mut exit = vec![None; n];
        for &b in &tree.order {
            if let Some((&p, rest)) = tree.preds[b].split_first()
                && let Some(region) = exit[p]
                && rest.iter().all(|&p| exit[p] == Some(region))
            {
                entry[b] = region;
            }
            exit[b] = Some(
                self.blocks[b]
                    .body
                    .iter()
                    .rev()
                    .find(|&&i| self.class(effects, i) == Effect::Writes)
                    .map_or(entry[b], |&i| n + i as usize),
            );
        }
        entry
    }

    /// [`DOM_LOADS`]: the key of a raw read-only view read in `region`.
    fn raw_srv_key(&self, i: u32, region: usize) -> Option<(usize, u32, Vec<V>)> {
        let (f, args, _) = self.raw_srv_load(i)?;
        Some((region, f, args.to_vec()))
    }

    fn rewrite_values(&mut self, repl: &[Option<V>]) {
        // Everything that read a replaced value reads its replacement
        // (joins read values from blocks walked after them).
        for blk in &mut self.blocks {
            blk.phis.retain(|&p| repl[p as usize].is_none());
            if let Some(Term::CondBr(c, t, f)) = blk.term {
                blk.term = Some(Term::CondBr(resolve(repl, c), t, f));
            }
        }
        let (blocks, insts) = (&self.blocks, &mut self.insts);
        for blk in blocks {
            for &i in blk.phis.iter().chain(&blk.body) {
                map_operands(&mut insts[i as usize].op, |v| resolve(repl, v));
            }
        }
    }

    /// [`GUARDS`]: operations whose result in a lane depends only on that
    /// lane's operands. Memory, handles and operations that read other
    /// lanes (wave, quad, derivatives) end the walk. From vodka
    /// (`propagates_demand`).
    fn propagates_demand(&self, op: &Op) -> bool {
        match op {
            Op::Bin(..) | Op::Cast(..) | Op::Cmp(..) => true,
            Op::Call(f, args) => {
                let Some(name) = self.funcs[*f as usize].name.strip_prefix("dx.op.") else {
                    return false;
                };
                match name.split('.').next().unwrap_or("") {
                    "unary" => args
                        .first()
                        .and_then(|&v| self.int_value(v))
                        .is_some_and(|code| matches!(code, 6..=29)),
                    "binary"
                    | "tertiary"
                    | "unaryBits"
                    | "isSpecialFloat"
                    | "legacyF16ToF32"
                    | "legacyF32ToF16" => true,
                    _ => false,
                }
            }
            _ => false,
        }
    }

    /// [`GUARDS`]: traces the conditions uses need back from register
    /// selects, through lane-local arithmetic shared by every use, and
    /// replaces a select whose every use needs only one of its sides by
    /// that side. Joins and branch conditions need every lane. Walks the
    /// blocks dominated ones first (reverse of the dominator-respecting
    /// order), so every use is seen before its value. From vodka
    /// (`remove_guarded_selects`). Returns whether a select went.
    fn remove_guarded_selects(&mut self) -> bool {
        let tree = self.dominator_tree();
        let effects = self.effects();
        let mut demands = vec![Demand::Unused; self.insts.len()];
        let mut repl = vec![None; self.insts.len()];
        // A phi is an edge use and can refer to an instruction on a back
        // edge. Seed it before the walk and keep it outside select domains.
        for &b in &tree.order {
            if let Some(Term::CondBr(c, ..)) = self.blocks[b].term {
                Demand::Always.record(&mut demands, c);
            }
            for &p in &self.blocks[b].phis {
                for_each_operand(&self.insts[p as usize].op, |v| {
                    Demand::Always.record(&mut demands, v);
                });
            }
        }
        let mut changed = false;
        for &b in tree.order.iter().rev() {
            for &i in self.blocks[b].body.iter().rev() {
                let op = &self.insts[i as usize].op;
                let demand = demands[i as usize];
                if demand == Demand::Unused && !self.has_effect(&effects, i) {
                    continue;
                }
                if let Op::Select(c, t, f) = *op {
                    if let Demand::When(guard, holds) = demand
                        && guard == c
                    {
                        let chosen = if holds { t } else { f };
                        demand.record(&mut demands, chosen);
                        repl[i as usize] = Some(chosen);
                        changed = true;
                    } else {
                        Demand::Always.record(&mut demands, c);
                        Demand::When(c, true).record(&mut demands, t);
                        Demand::When(c, false).record(&mut demands, f);
                    }
                } else {
                    let operands = if self.propagates_demand(op) {
                        demand
                    } else {
                        Demand::Always
                    };
                    for_each_operand(op, |v| operands.record(&mut demands, v));
                }
            }
        }
        if changed {
            for blk in &mut self.blocks {
                blk.body.retain(|&i| repl[i as usize].is_none());
            }
            self.rewrite_values(&repl);
        }
        changed
    }

    /// [`FOLD`]: a branch on a constant goes one way. The side not taken
    /// loses the branching block's values at its joins, and so do the joins
    /// of blocks that nothing reaches any more. Returns whether a branch
    /// changed.
    fn prune(&mut self) -> bool {
        let mut changed = false;
        for b in 0..self.blocks.len() {
            let Some(Term::CondBr(c, t, f)) = self.blocks[b].term else {
                continue;
            };
            // Both sides one block: two edges into it, left as they are.
            if t == f {
                continue;
            }
            let Some((_, k)) = self.int_k(c) else {
                continue;
            };
            let (taken, not) = if k != 0 { (t, f) } else { (f, t) };
            self.blocks[b].term = Some(Term::Br(taken));
            changed = true;
            for n in 0..self.blocks[not].phis.len() {
                let p = self.blocks[not].phis[n];
                if let Op::Phi(incoming) = &mut self.insts[p as usize].op {
                    incoming.retain(|&(_, from)| from != b);
                }
            }
        }
        if !changed {
            return false;
        }
        let reached = self.reached();
        let (blocks, insts) = (&self.blocks, &mut self.insts);
        for (_, blk) in blocks.iter().enumerate().filter(|(b, _)| reached[*b]) {
            for &p in &blk.phis {
                if let Op::Phi(incoming) = &mut insts[p as usize].op {
                    incoming.retain(|&(_, from)| reached[from]);
                }
            }
        }
        true
    }

    /// Whether instruction `i` must stay whatever reads it.
    pub(super) fn has_effect(&self, effects: &[Effect], i: u32) -> bool {
        match &self.insts[i as usize].op {
            Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) => true,
            Op::Call(f, _) => effects[*f as usize] == Effect::Writes,
            _ => false,
        }
    }

    /// Operand reference counts across all blocks (body, PHIs, and branch conditions).
    pub(super) fn operand_use_counts(&self) -> Vec<u32> {
        let mut uses = vec![0u32; self.insts.len()];
        for blk in &self.blocks {
            for &i in blk.phis.iter().chain(&blk.body) {
                for_each_operand(&self.insts[i as usize].op, |v| {
                    if let V::Inst(id) = v {
                        uses[id as usize] += 1;
                    }
                });
            }
            if let Some(Term::CondBr(V::Inst(id), ..)) = blk.term {
                uses[id as usize] += 1;
            }
        }
        uses
    }

    /// Drops unreachable and dead instructions without removing function/table declarations.
    pub(super) fn drop_dead_insts(&mut self) {
        let effects = self.effects();
        let reached = self.reached();
        let mut live = vec![false; self.insts.len()];
        let mut work: Vec<u32> = Vec::new();
        let mark = |live: &mut [bool], work: &mut Vec<u32>, v: V| {
            if let V::Inst(i) = v
                && !live[i as usize]
            {
                live[i as usize] = true;
                work.push(i);
            }
        };
        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &i in &blk.body {
                if self.has_effect(&effects, i) {
                    mark(&mut live, &mut work, V::Inst(i));
                }
            }
            if let Some(Term::CondBr(c, ..)) = blk.term {
                mark(&mut live, &mut work, c);
            }
        }
        while let Some(i) = work.pop() {
            for_each_operand(&self.insts[i as usize].op, |v| {
                mark(&mut live, &mut work, v)
            });
        }
        for (b, blk) in self.blocks.iter_mut().enumerate() {
            if reached[b] {
                blk.body.retain(|&i| live[i as usize]);
                blk.phis.retain(|&i| live[i as usize]);
            } else {
                blk.body.clear();
                blk.phis.clear();
            }
        }
    }

    /// [`DEAD`]: keeps the instructions with an effect, the branch
    /// conditions, and what they read, transitively; the rest leave their
    /// blocks. Blocks no branch reaches are emptied (they are not written).
    fn drop_dead(&mut self) {
        let effects = self.effects();
        let reached = self.reached();
        let mut live = vec![false; self.insts.len()];
        let mut work: Vec<u32> = Vec::new();
        let mark = |live: &mut [bool], work: &mut Vec<u32>, v: V| {
            if let V::Inst(i) = v
                && !live[i as usize]
            {
                live[i as usize] = true;
                work.push(i);
            }
        };
        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &i in &blk.body {
                if self.has_effect(&effects, i) {
                    mark(&mut live, &mut work, V::Inst(i));
                }
            }
            if let Some(Term::CondBr(c, ..)) = blk.term {
                mark(&mut live, &mut work, c);
            }
        }
        while let Some(i) = work.pop() {
            for_each_operand(&self.insts[i as usize].op, |v| {
                mark(&mut live, &mut work, v)
            });
        }
        for (b, blk) in self.blocks.iter_mut().enumerate() {
            if reached[b] {
                blk.body.retain(|&i| live[i as usize]);
                blk.phis.retain(|&i| live[i as usize]);
            } else {
                blk.body.clear();
                blk.phis.clear();
            }
        }
        self.drop_unused_functions();
        self.drop_unused_tables();
    }

    /// See [`Usage`]: over the blocks reached from the entry.
    pub(crate) fn usage(&self) -> Usage {
        let mut u = Usage::default();
        let reached = self.reached();
        let wide = |ty: Ty| self.types[ty.0 as usize] == TypeDef::Int(64);
        let mut call_kind = Vec::with_capacity(self.funcs.len());
        let mut annotate_id = None;
        for (idx, f) in self.funcs.iter().enumerate() {
            let full = f.name.as_str();
            if full == "dx.op.annotateHandle" {
                annotate_id = Some(idx as u32);
            }
            let name = full.strip_prefix("dx.op.").unwrap_or(full);
            let kind = if name.starts_with("wave") || name.starts_with("quad") {
                UsageCall::Wave
            } else if name == "createHandleFromHeap" {
                UsageCall::Heap
            } else if name.starts_with("atomic") && name.ends_with(".i64") {
                UsageCall::Atomic64
            } else if name.starts_with("textureLoad") || name.starts_with("bufferLoad") {
                UsageCall::TypedLoad
            } else {
                UsageCall::Other
            };
            call_kind.push(kind);
        }
        // The first field of a handle's annotation: its kind, with the UAV
        // bit; the second: the component type and count.
        let annotation = |h: V| -> Option<(i64, i64)> {
            let target = annotate_id?;
            let V::Inst(a) = h else { return None };
            let Op::Call(f, args) = &self.insts[a as usize].op else {
                return None;
            };
            if *f != target {
                return None;
            }
            let V::Const(props) = *args.get(2)? else {
                return None;
            };
            let Const::Aggregate(fields) = &self.consts[props as usize].1 else {
                return None;
            };
            match (
                &self.consts[fields[0] as usize].1,
                &self.consts[fields[1] as usize].1,
            ) {
                (Const::Int(kind), Const::Int(components)) => Some((*kind, *components)),
                _ => None,
            }
        };
        for (_, blk) in self.blocks.iter().enumerate().filter(|(b, _)| reached[*b]) {
            for &i in blk.phis.iter().chain(&blk.body) {
                let inst = &self.insts[i as usize];
                u.int64 |= wide(inst.ty);
                for_each_operand(&inst.op, |v| u.int64 |= wide(self.type_of(v)));
                let Op::Call(f, args) = &inst.op else {
                    continue;
                };
                match call_kind[*f as usize] {
                    UsageCall::Wave => u.wave_ops = true,
                    UsageCall::Heap => match args.get(2).and_then(|&s| self.int_k(s)) {
                        Some((_, 0)) => u.heap_views = true,
                        _ => u.heap_samplers = true,
                    },
                    UsageCall::Atomic64 => u.atomic64 = true,
                    UsageCall::TypedLoad => {
                        u.typed_uav_loads |= args.get(1).and_then(|&h| annotation(h)).is_none_or(
                            |(kind, components)| kind & 0x1000 != 0 && components >> 8 & 0xff > 1,
                        );
                    }
                    UsageCall::Other => {}
                }
            }
        }
        u
    }

    /// A constant table no remaining load reads leaves the module (the
    /// validator refuses an internal declaration nothing uses). Shared
    /// memory stays declared whether it is read or not.
    fn drop_unused_tables(&mut self) {
        let mut used: Vec<bool> = self.globals.iter().map(|g| g.init.is_none()).collect();
        if used.iter().all(|&u| u) {
            return;
        }
        for blk in &self.blocks {
            for &i in blk.phis.iter().chain(&blk.body) {
                for_each_operand(&self.insts[i as usize].op, |v| {
                    if let V::Global(g) = v {
                        used[g as usize] = true;
                    }
                });
            }
        }
        for md in &self.mds {
            if let MdDef::Value(_, V::Global(g)) = md {
                used[*g as usize] = true;
            }
        }
        if used.iter().all(|&u| u) {
            return;
        }
        let mut new = vec![u32::MAX; used.len()];
        for (next, (old, _)) in used.iter().enumerate().filter(|u| *u.1).enumerate() {
            new[old] = next as u32;
        }
        let mut old = 0;
        self.globals.retain(|_| {
            old += 1;
            used[old - 1]
        });
        let renumber = |v: V| match v {
            V::Global(g) if used[g as usize] => V::Global(new[g as usize]),
            v => v,
        };
        for inst in &mut self.insts {
            map_operands(&mut inst.op, renumber);
        }
        for md in &mut self.mds {
            if let MdDef::Value(_, v) = md {
                *v = renumber(*v);
            }
        }
    }

    /// Declarations no remaining call names leave the module (the validator
    /// refuses an external function nothing uses); the others keep their
    /// order, so `main` stays function 0.
    fn drop_unused_functions(&mut self) {
        let mut used: Vec<bool> = self.funcs.iter().map(|f| f.body).collect();
        for blk in &self.blocks {
            for &i in blk.phis.iter().chain(&blk.body) {
                if let Op::Call(f, _) = self.insts[i as usize].op {
                    used[f as usize] = true;
                }
            }
        }
        for md in &self.mds {
            if let MdDef::Value(_, V::Func(f)) = md {
                used[*f as usize] = true;
            }
        }
        if used.iter().all(|&u| u) {
            return;
        }
        let mut new = vec![u32::MAX; used.len()];
        for (next, (old, _)) in used.iter().enumerate().filter(|u| *u.1).enumerate() {
            new[old] = next as u32;
        }
        let mut old = 0;
        self.funcs.retain(|_| {
            old += 1;
            used[old - 1]
        });
        self.func_ids = self
            .funcs
            .iter()
            .enumerate()
            .map(|(i, f)| (f.name.clone(), i as u32))
            .collect();
        // Instructions that left their block keep a stale number: nothing
        // reads them again.
        for inst in &mut self.insts {
            if let Op::Call(f, _) = &mut inst.op
                && used[*f as usize]
            {
                *f = new[*f as usize];
            }
        }
        for md in &mut self.mds {
            if let MdDef::Value(_, V::Func(f)) = md {
                *f = new[*f as usize];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    #[test]
    fn flipped_and_swapped_comparisons_have_one_canonical_form() {
        let (a, b) = (V::Inst(1), V::Inst(2));
        assert_eq!(canonical_cmp(pred::IUGT, a, b), canonical_cmp(pred::IULT, b, a));
        assert_eq!(canonical_cmp(pred::OGE, a, b), canonical_cmp(pred::OLE, b, a));
        assert_eq!(canonical_cmp(pred::UGT, a, b), canonical_cmp(pred::ULT, b, a));
        assert_eq!(canonical_cmp(pred::EQ, b, a), canonical_cmp(pred::EQ, a, b));
        assert_eq!(canonical_cmp(pred::UNO, b, a), canonical_cmp(pred::UNO, a, b));
        // ordered and unordered stay apart; so do the strict and the loose
        assert_ne!(canonical_cmp(pred::OGT, a, b), canonical_cmp(pred::UGT, a, b));
        assert_ne!(canonical_cmp(pred::IUGT, a, b), canonical_cmp(pred::IUGE, a, b));
        // a predicate that does not commute keeps its order
        assert_ne!(canonical_cmp(pred::IULT, a, b), canonical_cmp(pred::IULT, b, a));
    }

    #[derive(Debug, Clone, PartialEq, Eq, Hash)]
    enum RefKey {
        Bin(u8, V, V),
        Cast(u8, Ty, V),
        Cmp(u8, V, V),
        Select(V, V, V),
        Extract(V, u32),
        Call(u32, Vec<V>),
        Gep(Ty, V, Vec<V>),
        Load(V),
    }

    fn ref_key(insts: &[Inst], types: &[TypeDef], i: u32) -> Option<RefKey> {
        let inst = &insts[i as usize];
        Some(match &inst.op {
            Op::Bin(op, a, b) => {
                let commutes = matches!(op, Bin::Add | Bin::Mul | Bin::And | Bin::Or | Bin::Xor)
                    && matches!(types[inst.ty.0 as usize], TypeDef::Int(_));
                let (a, b) = if commutes && b < a { (*b, *a) } else { (*a, *b) };
                RefKey::Bin(*op as u8, a, b)
            }
            Op::Cast(op, v) => RefKey::Cast(*op as u8, inst.ty, *v),
            Op::Cmp(p, a, b) => RefKey::Cmp(*p, *a, *b),
            Op::Select(c, t, f) => RefKey::Select(*c, *t, *f),
            Op::Extract(a, n) => RefKey::Extract(*a, *n),
            Op::Call(f, args) => RefKey::Call(*f, args.clone()),
            Op::Gep(ty, p, idx) => RefKey::Gep(*ty, *p, idx.clone()),
            Op::Load(p) => RefKey::Load(*p),
            _ => return None,
        })
    }

    #[test]
    fn inst_set_backward_shift_matches_hashmap_across_stress_ops() {
        let types = vec![TypeDef::Int(32), TypeDef::Float, TypeDef::Int(1)];
        let (i32t, f32t, i1t) = (Ty(0), Ty(1), Ty(2));

        // Build a diverse pool of instructions covering all 8 keyable Op variants
        // (including commutative int vs non-commutative float Bin, duplicate Calls/Geps)
        // plus unkeyable Phi/Store.
        let mut insts = Vec::new();
        let vals = [V::Const(0), V::Const(1), V::Const(2), V::Const(3), V::Const(4), V::Const(5)];
        for round in 0..3 {
            for &a in &vals {
                for &b in &vals {
                    // Commutative int Add (reversed on round 1 -> must collide!)
                    let (x, y) = if round == 1 { (b, a) } else { (a, b) };
                    insts.push(Inst { ty: i32t, op: Op::Bin(Bin::Add, x, y) });
                    // Non-commutative float Add (reversed -> must NOT collide when a != b!)
                    insts.push(Inst { ty: f32t, op: Op::Bin(Bin::Add, x, y) });
                    // Non-commutative int Sub
                    insts.push(Inst { ty: i32t, op: Op::Bin(Bin::Sub, x, y) });
                }
            }
            for k in 0..16u32 {
                insts.push(Inst { ty: f32t, op: Op::Cast(Cast::Bitcast, vals[(k % 6) as usize]) });
                insts.push(Inst { ty: i1t, op: Op::Cmp(pred::EQ, vals[(k % 6) as usize], vals[((k + 1) % 6) as usize]) });
                insts.push(Inst { ty: i32t, op: Op::Select(vals[0], vals[(k % 6) as usize], vals[((k + 2) % 6) as usize]) });
                insts.push(Inst { ty: i32t, op: Op::Extract(vals[(k % 6) as usize], k % 4) });
                insts.push(Inst { ty: i32t, op: Op::Call(k % 3, vec![vals[0], vals[(k % 6) as usize], vals[((k + 3) % 6) as usize]]) });
                insts.push(Inst { ty: i32t, op: Op::Gep(i32t, V::Global(0), vec![vals[0], vals[(k % 6) as usize]]) });
                insts.push(Inst { ty: i32t, op: Op::Load(vals[(k % 6) as usize]) });
            }
            insts.push(Inst { ty: i32t, op: Op::Phi(vec![(vals[0], 0)]) });
            insts.push(Inst { ty: i32t, op: Op::Store(vals[0], vals[1]) });
        }

        let mut set = InstSet::default();
        let mut ref_map: HashMap<RefKey, V> = HashMap::new();
        let mut active: Vec<(u64, u32, RefKey)> = Vec::new();
        let mut rng = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = || {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng
        };

        for step in 0..2_000 {
            let action = next() % 10;
            if action == 0 && !active.is_empty() && step % 37 == 0 {
                set.clear();
                ref_map.clear();
                active.clear();
                assert_eq!(set.len, 0);
            } else if action < 4 && !active.is_empty() {
                // Remove from arbitrary position to exercise backward-shift across wrap boundaries.
                let pos = (next() as usize) % active.len();
                let (hash, idx, key) = active.swap_remove(pos);
                set.remove(hash, idx);
                let removed = ref_map.remove(&key);
                assert_eq!(removed, Some(V::Inst(idx)));
                assert_eq!(set.len, ref_map.len());
            } else {
                let idx = (next() as usize % insts.len()) as u32;
                let rk = ref_key(&insts, &types, idx);
                match (set.get_or_insert(&insts, &types, idx), rk) {
                    (Lookup::Unkeyable, None) => {}
                    (Lookup::Hit(got), Some(key)) => {
                        assert_eq!(ref_map.get(&key).copied(), Some(got));
                    }
                    (Lookup::Inserted(hash), Some(key)) => {
                        assert!(ref_map.insert(key.clone(), V::Inst(idx)).is_none());
                        active.push((hash, idx, key));
                    }
                    other => panic!("InstSet/HashMap divergence at step {step}: {other:?}"),
                }
                assert_eq!(set.len, ref_map.len());
            }
        }
        // Drain everything in reverse (LIFO dominator-tree pattern).
        while let Some((hash, idx, key)) = active.pop() {
            set.remove(hash, idx);
            assert_eq!(ref_map.remove(&key), Some(V::Inst(idx)));
        }
        assert_eq!(set.len, 0);
        assert!(ref_map.is_empty());
    }

    fn build_random_module(seed: u64) -> Module {
        let mut rng = seed ^ 0x517c_c1b7_2722_0a95;
        let mut next = || {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng
        };

        let mut m = Module::default();
        let void = m.void();
        let i1t = m.int(1);
        let i8t = m.int(8);
        let i32t = m.int(32);
        let f32t = m.float();
        let bind_ty = m.named_struct("dx.types.ResBind", vec![i32t, i32t, i32t, i8t]);
        let props_ty = m.named_struct("dx.types.ResourceProperties", vec![i32t, i32t]);
        let ptr_i8 = m.ptr(i8t);
        let handle_ty = m.named_struct("dx.types.Handle", vec![ptr_i8]);
        let res_ret = m.named_struct("dx.types.ResRet.i32", vec![i32t, i32t, i32t, i32t, i32t]);

        let main_ty = m.func_ty(void, vec![]);
        m.ptr(main_ty);
        let _main = m.function("main", main_ty, None, true);

        let f_bind_ty = m.func_ty(handle_ty, vec![i32t, bind_ty, i32t, i1t]);
        m.ptr(f_bind_ty);
        let f_bind = m.function("dx.op.createHandleFromBinding", f_bind_ty, Some(Attr::ReadNone), false);

        let f_ann_ty = m.func_ty(handle_ty, vec![i32t, handle_ty, props_ty]);
        m.ptr(f_ann_ty);
        let f_ann = m.function("dx.op.annotateHandle", f_ann_ty, Some(Attr::ReadNone), false);

        let f_load_ty = m.func_ty(res_ret, vec![i32t, handle_ty, i32t, i32t, i8t, i32t]);
        m.ptr(f_load_ty);
        let f_load = m.function("dx.op.rawBufferLoad.i32", f_load_ty, Some(Attr::ReadOnly), false);

        let f_store_ty = m.func_ty(void, vec![i32t, handle_ty, i32t, i32t, i32t, i32t, i32t, i32t, i8t, i32t]);
        m.ptr(f_store_ty);
        let f_store = m.function("dx.op.rawBufferStore.i32", f_store_ty, Some(Attr::NoUnwind), false);

        let f_bin_ty = m.func_ty(i32t, vec![i32t, i32t, i32t]);
        m.ptr(f_bin_ty);
        let f_bin = m.function("dx.op.binary.i32", f_bin_ty, Some(Attr::ReadNone), false);

        let f_wave_ty = m.func_ty(i32t, vec![i32t, i32t]);
        m.ptr(f_wave_ty);
        let f_wave = m.function("dx.op.waveReadLaneFirst.i32", f_wave_ty, Some(Attr::ReadOnly), false);

        // Unused function + unused constant table to exercise DEAD cleanup.
        let f_dead_ty = m.func_ty(i32t, vec![i32t]);
        m.ptr(f_dead_ty);
        let _f_dead = m.function("dx.op.unusedHelper", f_dead_ty, Some(Attr::ReadNone), false);
        let arr_ty = m.array(4, i32t);
        let c0 = m.i32(0);
        let c1 = m.i32(1);
        let c2 = m.i32(2);
        let c3 = m.i32(3);
        let tbl_init = m.aggregate(arr_ty, &[c0, c1, c2, c3]);
        let live_tbl = m.constant_global("live_tbl", tbl_init);
        let _dead_tbl = m.constant_global("dead_tbl", tbl_init);
        let lds = m.global("lds", arr_ty, 3);

        let b_entry = m.new_block();
        let b_then = m.new_block();
        let b_else = m.new_block();
        let b_join = m.new_block();
        let b_loop = m.new_block();
        let b_exit = m.new_block();

        let slot = m.i32(u32::from(SLOT_TABLES));
        let space = m.i32(ROOT_CBV_SPACE);
        let srv_cls = m.i8(0);
        let uav_cls = m.i8(1);
        let bind_srv = m.aggregate(bind_ty, &[slot, slot, space, srv_cls]);
        let bind_uav = m.aggregate(bind_ty, &[c1, c1, space, uav_cls]);
        let c11 = m.i32(11);
        let c16 = m.i32(16);
        let op_bind = m.i32(217);
        let op_ann = m.i32(216);
        let op_load = m.i32(139);
        let op_store = m.i32(140);
        let op_bin = m.i32(40);
        let op_wave = m.i32(118);
        let b_false = m.bool(false);
        let props = m.aggregate(props_ty, &[c11, c0]);
        let h_raw = m.call(b_entry, f_bind, vec![op_bind, bind_srv, slot, b_false]);
        let h_srv = m.call(b_entry, f_ann, vec![op_ann, h_raw, props]);
        let h_uav_raw = m.call(b_entry, f_bind, vec![op_bind, bind_uav, c1, b_false]);
        let h_uav = m.call(b_entry, f_ann, vec![op_ann, h_uav_raw, props]);

        let undef = m.undef(i32t);
        let mask15 = m.i8(15);
        let four = m.i32(4);
        let mut pool: Vec<V> = vec![c0, c1, c2, c3];

        // Entry: fixed loads, ALU, branch facts (And / Cmp).
        for k in 0..8 {
            let off = m.i32(((next() % 4) as u32) * 4);
            let r = m.call(b_entry, f_load, vec![op_load, h_srv, off, undef, mask15, four]);
            let v = m.extract(b_entry, r, (k % 4) as u32);
            pool.push(v);
        }
        let cmp_a = m.cmp(b_entry, pred::IULT, pool[4], pool[5]);
        let cmp_b = m.cmp(b_entry, pred::NE, pool[6], c0);
        let cond = m.bin(b_entry, Bin::And, cmp_a, cmp_b);
        m.terminate(b_entry, Term::CondBr(cond, b_then, b_else));

        // Both branches emit redundant ALU, opposite compares, selects, casts, GEPs, loads, waves.
        let mut branch_out = [c0; 2];
        for (bi, &blk) in [b_then, b_else].iter().enumerate() {
            let mut local = pool.clone();
            for _ in 0..24 {
                let a = local[next() as usize % local.len()];
                let b = local[next() as usize % local.len()];
                let v = match next() % 8 {
                    0 => m.bin(blk, Bin::Add, a, b),
                    1 => m.bin(blk, Bin::Xor, a, b),
                    2 => m.bin(blk, Bin::And, a, b),
                    3 => {
                        let f = m.cast(blk, Cast::Bitcast, a, f32t);
                        m.cast(blk, Cast::Bitcast, f, i32t)
                    }
                    4 => {
                        let c = m.cmp(blk, pred::IUGE, pool[4], pool[5]);
                        m.select(blk, c, a, b)
                    }
                    5 => {
                        let off = m.i32(((next() % 4) as u32) * 4);
                        let r = m.call(blk, f_load, vec![op_load, h_srv, off, undef, mask15, four]);
                        m.extract(blk, r, 0)
                    }
                    6 => m.call(blk, f_bin, vec![op_bin, a, b]),
                    _ => {
                        let p = m.element(blk, live_tbl, c1);
                        m.load(blk, p)
                    }
                };
                local.push(v);
            }
            let last_v = *local.last().unwrap();
            let w1 = m.call(blk, f_wave, vec![op_wave, last_v]);
            let w2 = m.call(blk, f_wave, vec![op_wave, last_v]);
            let sum = m.bin(blk, Bin::Add, w1, w2);
            if bi == 0 && seed.is_multiple_of(2) {
                let p = m.element(blk, lds, c0);
                m.store(blk, p, sum);
            }
            branch_out[bi] = sum;
            m.terminate(blk, Term::Br(b_join));
        }

        // Duplicate phis in join block -> REUSE deduplicates them.
        let p1 = m.phi(b_join, i32t);
        let p2 = m.phi(b_join, i32t);
        m.set_phi(p1, vec![(branch_out[0], b_then), (branch_out[1], b_else)]);
        m.set_phi(p2, vec![(branch_out[1], b_else), (branch_out[0], b_then)]);
        let joined = m.bin(b_join, Bin::Add, p1, p2);
        // Constant branch on some seeds to exercise prune().
        if seed.is_multiple_of(3) {
            let always = m.bool(true);
            m.terminate(b_join, Term::CondBr(always, b_loop, b_exit));
        } else {
            m.terminate(b_join, Term::Br(b_loop));
        }

        // Loop with induction phi + invariant table read.
        let l_phi = m.phi(b_loop, i32t);
        let inv_r = m.call(b_loop, f_load, vec![op_load, h_srv, c0, undef, mask15, four]);
        let inv_v = m.extract(b_loop, inv_r, 0);
        let l_next = m.bin(b_loop, Bin::Add, l_phi, inv_v);
        let l_cmp = m.cmp(b_loop, pred::IULT, l_next, c16);
        m.set_phi(l_phi, vec![(joined, b_join), (l_next, b_loop)]);
        m.terminate(b_loop, Term::CondBr(l_cmp, b_loop, b_exit));

        let exit_phi = m.phi(b_exit, i32t);
        if seed.is_multiple_of(3) {
            m.set_phi(exit_phi, vec![(joined, b_join), (l_next, b_loop)]);
        } else {
            m.set_phi(exit_phi, vec![(l_next, b_loop)]);
        }
        m.call(
            b_exit,
            f_store,
            vec![op_store, h_uav, c0, undef, exit_phi, exit_phi, exit_phi, exit_phi, mask15, four],
        );
        m.terminate(b_exit, Term::Ret);
        m
    }

    #[test]
    fn optimise_usage_and_write_are_deterministic_across_random_modules() {
        for seed in 0..50u64 {
            let mut m1 = build_random_module(seed);
            let mut m2 = build_random_module(seed);
            m1.optimise(ALL);
            m2.optimise(ALL);
            assert_eq!(m1.usage(), m2.usage());
            m1.single_latches();
            m2.single_latches();
            let b1 = m1.write();
            let b2 = m2.write();
            assert_eq!(b1, b2, "non-deterministic output on seed {seed}");
            assert!(b1.starts_with(b"BC\xC0\xDE"));
            // Unused helper function & unused constant table must be dropped.
            assert!(!m1.funcs.iter().any(|f| f.name == "dx.op.unusedHelper"));
            assert!(!m1.globals.iter().any(|g| g.name == "dead_tbl"));
        }
    }

    #[test]
    #[ignore = "release microbenchmark"]
    fn benchmark_bitcode_opt_and_write() {
        use std::hint::black_box;
        use std::time::Instant;

        // 1) Print combined digest of 50 seeded modules (for cross-branch bit-exact checks).
        let mut digest = blake3::Hasher::new();
        for seed in 0..50u64 {
            let mut m = build_random_module(seed);
            m.optimise(ALL);
            let u = m.usage();
            m.single_latches();
            let bytes = m.write();
            digest.update(&[
                u8::from(u.wave_ops),
                u8::from(u.int64),
                u8::from(u.typed_uav_loads),
                u8::from(u.heap_views),
                u8::from(u.heap_samplers),
                u8::from(u.atomic64),
            ]);
            digest.update(&(bytes.len() as u64).to_le_bytes());
            digest.update(&bytes);
        }
        println!("50-module blake3={}", digest.finalize().to_hex());

        // 2) Benchmark building + optimising + writing 2,000 complex modules.
        let t0 = Instant::now();
        let mut total_bytes = 0usize;
        for seed in 0..2_000u64 {
            let mut m = build_random_module(seed);
            m.optimise(ALL);
            let _ = black_box(m.usage());
            m.single_latches();
            total_bytes += black_box(m.write()).len();
        }
        let elapsed_mod = t0.elapsed();

        // 3) Benchmark large single-shader lowering + opt + write (200 shaders × 400 loop steps).
        let mut big_digest = blake3::Hasher::new();
        let t1 = Instant::now();
        let mut big_bytes = 0usize;
        for k in 0..200u32 {
            let mut s = crate::emit::shader::Shader::new(false);
            s.threads = Some([64, 1, 1]);
            let b = s.entry;
            let h_srv = s.root_srv_handle(0);
            let h_uav = s.root_uav_handle(1);
            let undef = s.m.undef(s.t.i32);
            let mask = s.m.i8(15);
            let four = s.m.i32(4);
            let mut acc = s.m.i32(k);
            for step in 0..400u32 {
                let off = s.m.i32((step % 32) * 4);
                let r = s.op(b, "rawBufferLoad.i32", Attr::ReadOnly, s.t.res_ret, 139, &[h_srv, off, undef, mask, four]);
                let v0 = s.m.extract(b, r, 0);
                let v1 = s.m.extract(b, r, 1);
                let m0 = s.op(b, "binary.i32", Attr::ReadNone, s.t.i32, 40, &[v0, v1]);
                let m1 = s.op(b, "binary.i32", Attr::ReadNone, s.t.i32, 40, &[v0, v1]);
                let sum = s.m.bin(b, Bin::Add, m0, m1);
                acc = s.m.bin(b, Bin::Xor, acc, sum);
            }
            let out_off = s.m.i32(0);
            s.op(b, "rawBufferStore.i32", Attr::NoUnwind, s.t.void, 140, &[h_uav, out_off, undef, acc, acc, acc, acc, mask, four]);
            s.m.terminate(b, Term::Ret);
            let dxil = black_box(s.finish());
            if k < 4 {
                big_digest.update(&dxil);
            }
            big_bytes += dxil.len();
        }
        let elapsed_big = t1.elapsed();
        println!("large-shader blake3={}", big_digest.finalize().to_hex());

        println!(
            "2000 complex modules (build+opt+usage+write): {:.2}ms ({total_bytes} bytes)",
            elapsed_mod.as_secs_f64() * 1e3
        );
        println!(
            "200 large shaders (Shader::op+opt+write+md5): {:.2}ms ({big_bytes} bytes)",
            elapsed_big.as_secs_f64() * 1e3
        );
    }

    #[test]
    fn licm_hoists_an_invariant_pure_call_out_of_a_conditional_entry_loop() {
        let mut m = Module::default();
        let void = m.void();
        let i32t = m.int(32);
        let bin_ty = m.func_ty(i32t, vec![i32t, i32t, i32t]);
        m.ptr(bin_ty);
        let f_bin = m.function("dx.op.binary.i32", bin_ty, Some(Attr::ReadNone), false);
        let load_ty = m.func_ty(i32t, vec![i32t, i32t]);
        m.ptr(load_ty);
        let f_load = m.function("dx.op.bufferLoad.i32", load_ty, Some(Attr::ReadOnly), false);
        let main_ty = m.func_ty(void, vec![]);
        m.ptr(main_ty);
        let _main = m.function("main", main_ty, None, true);

        let b0 = m.new_block();
        let b1 = m.new_block();
        let b2 = m.new_block();
        let (c0, c1, c10) = (m.i32(0), m.i32(1), m.i32(10));
        let (op_bin, op_load) = (m.i32(40), m.i32(139));
        let always = m.bool(true);
        // A conditional entry edge: the preheader is a block of its own.
        m.terminate(b0, Term::CondBr(always, b1, b2));

        let phi = m.phi(b1, i32t);
        let inv = m.call(b1, f_bin, vec![op_bin, c0, c1]);
        let read = m.call(b1, f_load, vec![op_load, c0]);
        let next = m.bin(b1, Bin::Add, phi, inv);
        let keep = m.bin(b1, Bin::Xor, next, read);
        let go = m.cmp(b1, pred::IULT, keep, c10);
        m.set_phi(phi, vec![(c0, b0), (keep, b1)]);
        m.terminate(b1, Term::CondBr(go, b1, b2));
        m.terminate(b2, Term::Ret);

        let (V::Inst(inv_id), V::Inst(read_id), V::Inst(phi_id)) = (inv, read, phi) else {
            panic!("these are instructions");
        };
        assert!(m.blocks[b1].body.contains(&inv_id));
        assert!(m.blocks[b1].body.contains(&read_id));

        assert!(m.licm());

        let at: Vec<usize> = (0..m.blocks.len())
            .filter(|&b| m.blocks[b].body.contains(&inv_id))
            .collect();
        assert_eq!(at.len(), 1, "the invariant call is in exactly one block");
        assert_ne!(at[0], b1, "the call left the loop");
        let tree = m.dominator_tree();
        assert!(dominates(&tree.idom, at[0], b1), "the preheader dominates the header");
        assert!(m.blocks[b1].body.contains(&read_id), "a buffer read stays in the loop");
        assert!(m.blocks[b1].phis.contains(&phi_id), "the loop keeps its phi");
    }
}
// larp-fast-key-begin
#[cfg(test)]
mod fast_int_range_tests {
    use super::*;

    fn inst_id(v: V) -> u32 {
        let V::Inst(i) = v else {
            panic!("expected an instruction")
        };
        i
    }

    fn stores(m: &Module, b: usize) -> Vec<V> {
        m.blocks[b]
            .body
            .iter()
            .filter_map(|&i| match m.insts[i as usize].op {
                Op::Store(_, v) => Some(v),
                _ => None,
            })
            .collect()
    }

    /// `min(x & 255, 255)` stored: the clamp cannot change the value.
    fn clamp_module() -> (Module, usize, V, V) {
        let mut m = Module::default();
        let b = m.new_block();
        let t = m.int(32);
        let f_ty = m.func_ty(t, vec![t; 3]);
        let umin = m.function("dx.op.binary.i32", f_ty, Some(Attr::ReadNone), false);
        let ptr = m.global("address", t, 3);
        let x = m.load(b, ptr);
        let opcode = m.i32(40);
        let limit = m.i32(255);
        let bounded = m.bin(b, Bin::And, x, limit);
        let clamp = m.call(b, umin, vec![opcode, bounded, limit]);
        m.store(b, ptr, clamp);
        m.terminate(b, Term::Ret);
        (m, b, bounded, clamp)
    }

    #[test]
    fn int_range_runs_only_with_fast_fp() {
        let (mut m, b, bounded, _clamp) = clamp_module();
        m.set_fast_fp(true);
        m.optimise(ALL);
        assert_eq!(stores(&m, b), [bounded]);

        // Without `fast_fp` and without `INT_RANGE` (its own bit since the
        // vodka port): as before.
        let (mut m, b, _bounded, clamp) = clamp_module();
        m.optimise(ALL & !INT_RANGE);
        assert_eq!(stores(&m, b), [clamp]);
        // `INT_RANGE` alone does it too.
        let (mut m, b, bounded, _clamp) = clamp_module();
        m.optimise(ALL);
        assert_eq!(stores(&m, b), [bounded]);
    }

    #[test]
    fn simplify_integer_keeps_bounds_that_can_change_a_value() {
        let mut m = Module::default();
        let b = m.new_block();
        let t = m.int(32);
        let f_ty = m.func_ty(t, vec![t; 3]);
        let binary = m.function("dx.op.binary.i32", f_ty, Some(Attr::ReadNone), false);
        let ptr = m.global("address", t, 3);
        let x = m.load(b, ptr);
        let umin = m.i32(40);
        let umax = m.i32(39);
        let limit = m.i32(255);
        let mask_with_hole = m.i32(253);
        let upper = m.i32(1 << 31);
        let two = m.i32(2);
        let addend = m.i32(u32::MAX - 127);
        let clipped = m.bin(b, Bin::And, x, limit);
        let wrapping = m.bin(b, Bin::Add, clipped, addend);
        let clamp = m.call(b, binary, vec![umin, wrapping, limit]);
        let product = m.bin(b, Bin::Mul, clipped, upper);
        let product_clamp = m.call(b, binary, vec![umin, product, limit]);
        let unbounded = m.call(b, binary, vec![umax, clipped, upper]);
        let max_clamp = m.call(b, binary, vec![umin, unbounded, limit]);
        let mask = m.bin(b, Bin::And, clipped, mask_with_hole);
        let nonwrapping = m.bin(b, Bin::Mul, clipped, two);
        let exact_limit = m.i32(510);
        let redundant = m.call(b, binary, vec![umin, nonwrapping, exact_limit]);
        let constant_min = m.call(b, binary, vec![umin, exact_limit, limit]);

        for v in [clamp, product_clamp, max_clamp, mask] {
            let mut changed = false;
            assert_eq!(m.simplify_integer(inst_id(v), &mut changed), None);
            assert!(!changed);
        }
        for (v, expected) in [(redundant, nonwrapping), (constant_min, limit)] {
            let mut changed = false;
            assert_eq!(m.simplify_integer(inst_id(v), &mut changed), Some(expected));
            assert!(!changed);
        }
    }

    #[test]
    fn simplify_integer_composes_casts_without_changing_sign_bits() {
        let mut m = Module::default();
        let b = m.new_block();
        let t16 = m.int(16);
        let t32 = m.int(32);
        let t64 = m.int(64);
        let ptr = m.global("word", t16, 3);
        let x = m.load(b, ptr);
        let zext = m.cast(b, Cast::ZExt, x, t32);
        let sext = m.cast(b, Cast::SExt, x, t32);
        let tests = [
            (m.cast(b, Cast::SExt, zext, t64), Cast::ZExt, x),
            (m.cast(b, Cast::ZExt, zext, t64), Cast::ZExt, x),
            (m.cast(b, Cast::SExt, sext, t64), Cast::SExt, x),
            (m.cast(b, Cast::ZExt, sext, t64), Cast::ZExt, sext),
        ];
        let wide = m.cast(b, Cast::SExt, x, t64);
        let narrower = m.cast(b, Cast::Trunc, wide, t32);
        tests.into_iter().chain([(narrower, Cast::SExt, x)]).for_each(
            |(result, cast, operand)| {
                let mut changed = false;
                assert_eq!(m.simplify_integer(inst_id(result), &mut changed), None);
                let V::Inst(i) = result else { unreachable!() };
                assert!(
                    matches!(m.insts[i as usize].op, Op::Cast(c, v) if c == cast && v == operand),
                    "{cast:?} {operand:?}"
                );
            },
        );
        // Widened and narrowed back to the source width: the value itself.
        let original = m.cast(b, Cast::Trunc, wide, t16);
        let mut changed = false;
        assert_eq!(
            m.simplify_integer(inst_id(original), &mut changed),
            Some(x)
        );
    }
}
// larp-fast-key-end

/// Tests of the passes ported from vodka (skuza-oss, ad61e45,
/// `crates/larp-shader/src/emit/bitcode/opt.rs` `mod tests`), adapted to
/// this tree's module builder.
#[cfg(test)]
pub(super) mod vodka_tests {
    use super::*;
    use crate::emit::shader::Shader;

    fn instruction(m: &Module, v: V) -> &Op {
        let V::Inst(i) = v else {
            panic!("expected an instruction")
        };
        &m.insts[i as usize].op
    }

    #[test]
    fn guarded_selects_fold_through_shared_arithmetic_in_either_arm() {
        for holds in [true, false] {
            let mut m = Module::default();
            let (entry, left, right) = (m.new_block(), m.new_block(), m.new_block());
            let i32t = m.int(32);
            let ptr = m.global("varying", i32t, 3);
            let x = m.load(entry, ptr);
            let zero = m.i32(0);
            let one = m.i32(1);
            let two = m.i32(2);
            let guard = m.cmp(entry, pred::NE, x, zero);
            let choose_path = m.cmp(entry, pred::IUGT, x, two);
            let inner = m.select(entry, guard, x, one);
            let sum = m.bin(entry, Bin::Add, inner, two);
            m.terminate(entry, Term::CondBr(choose_path, left, right));
            let mut results = Vec::new();
            for (b, op) in [(left, Bin::Mul), (right, Bin::Sub)] {
                let v = m.bin(b, op, sum, x);
                let (yes, no) = if holds { (v, x) } else { (x, v) };
                let result = m.select(b, guard, yes, no);
                m.store(b, ptr, result);
                m.terminate(b, Term::Ret);
                results.push(result);
            }
            let values = [0, 1, 2, 3, 0x8000_0000, u32::MAX];
            let evaluate = |m: &Module| {
                values.map(|x| {
                    results
                        .iter()
                        .map(|&v| eval_integer(m, v, x))
                        .collect::<Vec<_>>()
                })
            };
            let expected = evaluate(&m);
            m.optimise(GUARDS | DEAD);

            let chosen = if holds { x } else { one };
            assert!(matches!(instruction(&m, sum), Op::Bin(Bin::Add, v, _) if *v == chosen));
            assert!(matches!(inner, V::Inst(i) if !m.blocks[entry].body.contains(&i)));
            assert_eq!(evaluate(&m), expected);
        }
    }

    #[test]
    fn guarded_selects_preserve_different_demands_effects_and_loop_edges() {
        for consumer in 0..6 {
            let mut s = Shader::new(false);
            let entry = s.entry;
            let ptr = s.m.global("varying", s.t.i32, 3);
            let x = s.m.load(entry, ptr);
            let zero = s.m.i32(0);
            let one = s.m.i32(1);
            let guard = s.m.cmp(entry, pred::NE, x, zero);
            let other_guard = s.m.cmp(entry, pred::SGT, x, one);
            let inner = s.m.select(entry, guard, x, one);
            let sum = s.m.bin(entry, Bin::Add, inner, one);
            let result = s.m.select(entry, guard, sum, x);
            s.m.store(entry, ptr, result);
            let end = match consumer {
                0 => {
                    let result = s.m.select(entry, guard, x, sum);
                    s.m.store(entry, ptr, result);
                    entry
                }
                1 => {
                    let result = s.m.select(entry, other_guard, sum, x);
                    s.m.store(entry, ptr, result);
                    entry
                }
                2 => {
                    s.m.store(entry, ptr, sum);
                    entry
                }
                3 => {
                    let lane = s.op(
                        entry,
                        "waveReadLaneAt.i32",
                        Attr::NoUnwind,
                        s.t.i32,
                        117,
                        &[sum, zero],
                    );
                    let result = s.m.select(entry, guard, lane, x);
                    s.m.store(entry, ptr, result);
                    entry
                }
                4 => {
                    let float = s.m.cast(entry, Cast::Bitcast, sum, s.t.f32);
                    let deriv = s.op(entry, "unary.f32", Attr::ReadNone, s.t.f32, 83, &[float]);
                    let bits = s.m.cast(entry, Cast::Bitcast, deriv, s.t.i32);
                    let result = s.m.select(entry, guard, bits, x);
                    s.m.store(entry, ptr, result);
                    entry
                }
                _ => {
                    let (header, exit) = (s.m.new_block(), s.m.new_block());
                    s.m.terminate(entry, Term::Br(header));
                    let p = s.m.phi(header, s.t.i32);
                    let next = s.m.select(header, guard, sum, p);
                    s.m.set_phi(p, vec![(sum, entry), (next, header)]);
                    s.m.terminate(header, Term::CondBr(other_guard, header, exit));
                    s.m.store(exit, ptr, p);
                    exit
                }
            };
            s.m.terminate(end, Term::Ret);
            s.m.optimise(GUARDS | DEAD);
            assert!(matches!(instruction(&s.m, sum), Op::Bin(Bin::Add, v, _) if *v == inner));
            assert!(matches!(inner, V::Inst(i) if s.m.blocks[entry].body.contains(&i)));
        }
    }

    // Evaluate the small integer graphs emitted by the classification and
    // lane-count tests. A load represents the varying input value.
    fn eval_integer(m: &Module, v: V, input: u32) -> u32 {
        if let Some((_, k)) = m.int_k(v) {
            return k as u32;
        }
        let eval = |v| eval_integer(m, v, input);
        match instruction(m, v) {
            Op::Load(_) => input,
            &Op::Cast(Cast::Bitcast, x) => eval(x),
            &Op::Bin(op, a, b) => {
                let (a, b) = (eval(a), eval(b));
                match op {
                    Bin::Add => a.wrapping_add(b),
                    Bin::Sub => a.wrapping_sub(b),
                    Bin::Mul => a.wrapping_mul(b),
                    Bin::And => a & b,
                    Bin::Or => a | b,
                    Bin::Xor => a ^ b,
                    Bin::LShr => a >> b,
                    Bin::AShr => ((a as i32) >> b) as u32,
                    Bin::Shl => a << b,
                    _ => panic!("unexpected binary operation {op:?}"),
                }
            }
            &Op::Cmp(p, a, b) => {
                let (a, b) = (eval(a), eval(b));
                u32::from(match p {
                    pred::EQ => a == b,
                    pred::NE => a != b,
                    pred::IUGE => a >= b,
                    pred::IULT => a < b,
                    _ => panic!("unexpected comparison {p}"),
                })
            }
            &Op::Select(c, a, b) => eval(if eval(c) != 0 { a } else { b }),
            Op::Call(_, args) => match eval(args[0]) {
                code @ 8..=11 => {
                    let f = f32::from_bits(eval(args[1]));
                    u32::from(match code {
                        8 => f.is_nan(),
                        9 => f.is_infinite(),
                        10 => f.is_finite(),
                        11 => f.is_normal(),
                        _ => unreachable!(),
                    })
                }
                31 => eval(args[1]).count_ones(),
                40 => eval(args[1]).min(eval(args[2])),
                op @ (51 | 52) => {
                    let offset = eval(args[2]) & 31;
                    let width = (eval(args[1]) & 31).min(32 - offset);
                    if width == 0 {
                        0
                    } else {
                        let mask = (1u32 << width) - 1;
                        let field = (eval(args[3]) >> offset) & mask;
                        if op == 51 && field >> (width - 1) != 0 {
                            field | !mask
                        } else {
                            field
                        }
                    }
                }
                code => panic!("unexpected DXIL opcode {code}"),
            },
            op => panic!("unexpected instruction {op:?}"),
        }
    }


    /// `main` with one block and a function of each kind of effect.
    struct Kit {
        m: Module,
        b: usize,
        pure: V,
        reads: V,
        writes: V,
    }

    fn kit() -> Kit {
        let mut m = Module::default();
        let i32t = m.int(32);
        let void = m.void();
        let fty = m.func_ty(i32t, vec![i32t, i32t]);
        m.ptr(fty);
        let pure = m.function("dx.op.binary.i32", fty, Some(Attr::ReadNone), false);
        let reads = m.function("dx.op.bufferLoad.i32", fty, Some(Attr::ReadOnly), false);
        let writes = m.function("dx.op.bufferStore.i32", fty, Some(Attr::NoUnwind), false);
        let main_ty = m.func_ty(void, vec![]);
        m.ptr(main_ty);
        m.function("main", main_ty, None, true);
        let b = m.new_block();
        Kit {
            m,
            b,
            pure,
            reads,
            writes,
        }
    }


    fn stores(m: &Module, b: usize) -> Vec<Vec<V>> {
        m.blocks[b]
            .body
            .iter()
            .filter_map(|&i| match &m.insts[i as usize].op {
                Op::Call(g, args) if m.funcs[*g as usize].name.contains("Store") => {
                    Some(args.clone())
                }
                _ => None,
            })
            .collect()
    }


    /// entry: `c = x < y`, branch to `then` or `other`, which join.
    struct Diamond {
        k: Kit,
        x: V,
        y: V,
        c: V,
        then: usize,
        other: usize,
        join: usize,
    }

    fn diamond() -> Diamond {
        let mut k = kit();
        let (one, two) = (k.m.i32(1), k.m.i32(2));
        let x = k.m.call(k.b, k.reads, vec![one, one]);
        let y = k.m.call(k.b, k.reads, vec![two, two]);
        let c = k.m.cmp(k.b, pred::IULT, x, y);
        let (then, other, join) = (k.m.new_block(), k.m.new_block(), k.m.new_block());
        k.m.terminate(k.b, Term::CondBr(c, then, other));
        k.m.terminate(then, Term::Br(join));
        k.m.terminate(other, Term::Br(join));
        k.m.terminate(join, Term::Ret);
        Diamond {
            k,
            x,
            y,
            c,
            then,
            other,
            join,
        }
    }

    #[test]
    fn raw_srv_reuse_requires_dominance_and_an_unbroken_memory_region() {
        for (uav, write, back_edge, different_offset, same) in [
            (false, false, false, false, true),
            (false, true, false, false, false),
            (false, false, true, false, false),
            (true, false, false, false, false),
            (false, false, false, true, false),
        ] {
            let Diamond {
                k: Kit {
                    mut m, b, writes, ..
                },
                then,
                other,
                join,
                x,
                y,
                c,
            } = diamond();
            let i32t = m.int(32);
            let props = m.named_struct("dx.types.ResourceProperties", vec![i32t, i32t]);
            let ty = m.func_ty(i32t, vec![i32t, i32t, props]);
            let annotate = m.function("dx.op.annotateHandle", ty, Some(Attr::ReadNone), false);
            let ty = m.func_ty(i32t, vec![i32t, i32t, i32t]);
            let load = m.function("dx.op.rawBufferLoad.i32", ty, Some(Attr::ReadOnly), false);
            let (op, zero) = (m.i32(216), m.i32(0));
            let kind = m.i32(if uav { 0x100b } else { 11 });
            let desc = m.aggregate(props, &[kind, zero]);
            let h = m.call(b, annotate, vec![op, x, desc]);
            let op = m.i32(139);
            let first = m.call(b, load, vec![op, h, x]);
            if write {
                m.call(other, writes, vec![x, y]);
            }
            if back_edge {
                let tail = m.new_block();
                m.terminate(join, Term::CondBr(c, then, tail));
                m.terminate(tail, Term::Ret);
                // The next iteration observes this store before reaching join.
                m.call(then, writes, vec![y, x]);
            }
            let second = m.call(
                join,
                load,
                vec![op, h, if different_offset { y } else { x }],
            );
            m.call(join, writes, vec![first, second]);
            m.optimise(DOM_LOADS);
            assert_eq!(
                stores(&m, join),
                [vec![first, if same { first } else { second }]]
            );
        }
    }


    /// Runs `m` on `inputs`: the stores it makes, in order (and how it ended). Reads a value
    /// before its definition ran: a panic.
    pub(super) fn run(m: &Module, inputs: &[u32]) -> Vec<(String, Vec<u64>)> {
        let mut vals: Vec<Option<u64>> = vec![None; m.insts.len()];
        let mut memory = [0u64; 16];
        let mut trace = Vec::new();
        let eval = |vals: &[Option<u64>], v: V| -> u64 {
            match v {
                V::Inst(i) => vals[i as usize].expect("a value defined before its use"),
                V::Const(c) => match (&m.consts[c as usize].1, m.int_bits(m.consts[c as usize].0)) {
                    (Const::Int(x), Some(bits)) => *x as u64 & mask(bits),
                    (Const::Float(bits), _) => u64::from(*bits),
                    _ => 0,
                },
                _ => panic!("a global or function as a value"),
            }
        };
        let (mut b, mut from) = (0usize, usize::MAX);
        for _ in 0..4000 {
            let blk = &m.blocks[b];
            // Joins take their values together, before any is assigned.
            let joined: Vec<(u32, u64)> = blk
                .phis
                .iter()
                .map(|&p| {
                    let Op::Phi(incoming) = &m.insts[p as usize].op else { panic!("a join") };
                    let v = incoming.iter().find(|x| x.1 == from).expect("a value for the edge taken");
                    (p, eval(&vals, v.0))
                })
                .collect();
            for (p, x) in joined {
                vals[p as usize] = Some(x);
            }
            for &i in &blk.body {
                let inst = &m.insts[i as usize];
                let bits = m.int_bits(inst.ty);
                let float = |x: u64| f32::from_bits(x as u32);
                let r = match &inst.op {
                    Op::Bin(op, x, y) => {
                        let (x, y) = (eval(&vals, *x), eval(&vals, *y));
                        match bits {
                            Some(bits) => {
                                let r = match op {
                                    Bin::Add => x.wrapping_add(y),
                                    Bin::Sub => x.wrapping_sub(y),
                                    Bin::Mul => x.wrapping_mul(y),
                                    Bin::And => x & y,
                                    Bin::Or => x | y,
                                    Bin::Xor => x ^ y,
                                    Bin::Shl => x << y,
                                    Bin::LShr => x >> y,
                                    Bin::AShr => (signed(bits, x) >> y) as u64,
                                    _ => panic!("no divisions here"),
                                };
                                r & mask(bits)
                            }
                            None => {
                                let (x, y) = (float(x), float(y));
                                let r = match op {
                                    Bin::Add => x + y,
                                    Bin::Sub => x - y,
                                    _ => x * y,
                                };
                                u64::from(r.to_bits())
                            }
                        }
                    }
                    Op::Cmp(p, x, y) => {
                        let wide = m.int_bits(m.type_of(*x));
                        let (x, y) = (eval(&vals, *x), eval(&vals, *y));
                        let holds = match wide {
                            Some(bits) => {
                                let (sx, sy) = (signed(bits, x), signed(bits, y));
                                match *p {
                                    pred::EQ => x == y,
                                    pred::NE => x != y,
                                    pred::IUGT => x > y,
                                    pred::IUGE => x >= y,
                                    pred::IULT => x < y,
                                    pred::IULE => x <= y,
                                    pred::SGT => sx > sy,
                                    pred::SGE => sx >= sy,
                                    pred::SLT => sx < sy,
                                    _ => sx <= sy,
                                }
                            }
                            None => {
                                let (x, y) = (float(x), float(y));
                                if x.is_nan() || y.is_nan() {
                                    p & 8 != 0
                                } else {
                                    (p & 1 != 0 && x == y) || (p & 2 != 0 && x > y) || (p & 4 != 0 && x < y)
                                }
                            }
                        };
                        u64::from(holds)
                    }
                    Op::Select(c, t, f) => {
                        if eval(&vals, *c) != 0 {
                            eval(&vals, *t)
                        } else {
                            eval(&vals, *f)
                        }
                    }
                    Op::Cast(op, x) => {
                        let from_bits = m.int_bits(m.type_of(*x));
                        let x = eval(&vals, *x);
                        match (op, from_bits, bits) {
                            (Cast::Bitcast, _, _) | (Cast::ZExt, _, _) => x,
                            (Cast::SExt, Some(f), Some(t)) => signed(f, x) as u64 & mask(t),
                            (Cast::Trunc, _, Some(t)) => x & mask(t),
                            _ => panic!("a cast the generator does not make"),
                        }
                    }
                    Op::Call(f, args) => {
                        let a: Vec<u64> = args.iter().map(|&v| eval(&vals, v)).collect();
                        let name = m.funcs[*f as usize].name.as_str();
                        match name {
                            "dx.op.loadInput.i32" => u64::from(inputs[(a[0] ^ a[1]) as usize % inputs.len()]),
                            "dx.op.binary.i32" => a[0].min(a[1]),
                            "dx.op.cbufferLoadLegacy.i32" => {
                                u64::from(inputs[a[0] as usize % inputs.len()].rotate_left(a[1] as u32 & 31))
                            }
                            "dx.op.bufferLoad.i32" => memory[(a[0] ^ a[1]) as usize % 16],
                            "dx.op.waveReadLaneFirst.i32" => a[0] ^ a[1],
                            _ => {
                                memory[a[0] as usize % 16] = a[1];
                                trace.push((name.to_owned(), a));
                                0
                            }
                        }
                    }
                    _ => panic!("an instruction the generator does not make"),
                };
                vals[i as usize] = Some(r);
            }
            from = b;
            b = match blk.term.expect("a terminator") {
                Term::Ret => {
                    trace.push(("ret".into(), Vec::new()));
                    return trace;
                }
                Term::Br(t) => t,
                Term::CondBr(c, t, f) => {
                    if eval(&vals, c) != 0 {
                        t
                    } else {
                        f
                    }
                }
            };
        }
        trace.push(("still running".into(), Vec::new()));
        trace
    }

    /// A random structured program over a few registers, as the lowering makes them: every
    /// register joined at every join, conditions tested again behind their branch, values
    /// computed again.
    struct Gen {
        k: Kit,
        rng: u64,
        regs: Vec<V>,
        conds: Vec<V>,
        cur: usize,
        input: V,
        table: V,
        wave: V,
        /// The operands of the block's last read (to read the place again, and to store to it).
        last: Option<(V, V)>,
    }

    impl Gen {
        fn next(&mut self, n: u64) -> u64 {
            self.rng ^= self.rng << 13;
            self.rng ^= self.rng >> 7;
            self.rng ^= self.rng << 17;
            (self.rng >> 11) % n
        }

        fn reg(&mut self) -> V {
            let n = self.next(self.regs.len() as u64) as usize;
            self.regs[n]
        }

        /// A register or a small constant.
        fn value(&mut self) -> V {
            match self.next(4) {
                0 => {
                    let k = [0u32, 1, 2, 31, u32::MAX, 0x8000_0000, 7][self.next(7) as usize];
                    self.k.m.i32(k)
                }
                _ => self.reg(),
            }
        }

        fn cond(&mut self) -> V {
            let c = self.cur;
            let made = match self.next(6) {
                0 if !self.conds.is_empty() => {
                    let n = self.next(self.conds.len() as u64) as usize;
                    return self.conds[n];
                }
                1 if self.conds.len() > 1 => {
                    let (a, b) = (self.next(self.conds.len() as u64), self.next(self.conds.len() as u64));
                    let op = [Bin::And, Bin::Or, Bin::Xor][self.next(3) as usize];
                    self.k.m.bin(c, op, self.conds[a as usize], self.conds[b as usize])
                }
                2 if !self.conds.is_empty() => {
                    let n = self.next(self.conds.len() as u64) as usize;
                    let t = self.k.m.bool(true);
                    self.k.m.bin(c, Bin::Xor, self.conds[n], t)
                }
                _ => {
                    let p = pred::EQ + self.next(10) as u8;
                    let (x, y) = (self.reg(), self.value());
                    self.k.m.cmp(c, p, x, y)
                }
            };
            self.conds.push(made);
            made
        }

        fn statement(&mut self) {
            let c = self.cur;
            let d = self.next(self.regs.len() as u64) as usize;
            let i32t = self.k.m.int(32);
            let f32t = self.k.m.float();
            let r = match self.next(14) {
                0..=3 => {
                    let op = [Bin::Add, Bin::Sub, Bin::Mul, Bin::And, Bin::Or, Bin::Xor][self.next(6) as usize];
                    let (x, y) = (self.value(), self.value());
                    self.k.m.bin(c, op, x, y)
                }
                4 => {
                    let op = [Bin::Shl, Bin::LShr, Bin::AShr][self.next(3) as usize];
                    let x = self.value();
                    let by = self.next(32) as u32;
                    let by = self.k.m.i32(by);
                    self.k.m.bin(c, op, x, by)
                }
                5 | 6 => {
                    // A guarded write: the old value where the guard fails.
                    let g = self.cond();
                    let x = self.value();
                    self.k.m.select(self.cur, g, x, self.regs[d])
                }
                7 => {
                    let (x, y) = (self.value(), self.value());
                    let f = [self.k.pure, self.input, self.table, self.wave][self.next(4) as usize];
                    self.k.m.call(c, f, vec![x, y])
                }
                8 | 9 => {
                    let again = self.next(2) == 0;
                    let (x, y) = match self.last {
                        Some(last) if again => last,
                        _ => (self.value(), self.value()),
                    };
                    self.last = Some((x, y));
                    self.k.m.call(c, self.k.reads, vec![x, y])
                }
                10 => {
                    // A store, half the time to the place read last.
                    let (mut x, y) = (self.value(), self.value());
                    let there = self.next(2) == 0;
                    if let Some((a, b)) = self.last
                        && there
                    {
                        x = self.k.m.bin(c, Bin::Xor, a, b);
                    }
                    self.k.m.call(c, self.k.writes, vec![x, y]);
                    return;
                }
                11 => {
                    // Float arithmetic, read back as bits.
                    let (x, y) = (self.value(), self.value());
                    let (x, y) = (self.k.m.cast(c, Cast::Bitcast, x, f32t), self.k.m.cast(c, Cast::Bitcast, y, f32t));
                    let op = [Bin::Add, Bin::Sub, Bin::Mul][self.next(3) as usize];
                    let f = self.k.m.bin(c, op, x, y);
                    if self.next(2) == 0 {
                        let p = self.next(16) as u8;
                        let t = self.k.m.cmp(c, p, f, y);
                        self.conds.push(t);
                    }
                    self.k.m.cast(c, Cast::Bitcast, f, i32t)
                }
                12 => {
                    let g = self.cond();
                    self.k.m.cast(self.cur, Cast::ZExt, g, i32t)
                }
                _ => {
                    let x = self.value();
                    let f = self.k.m.cast(c, Cast::Bitcast, x, f32t);
                    self.k.m.cast(c, Cast::Bitcast, f, i32t)
                }
            };
            self.regs[d] = r;
        }

        fn code(&mut self, depth: u32) {
            for _ in 0..1 + self.next(6) {
                match self.next(8) {
                    0 | 1 if depth > 0 => self.branch(depth - 1),
                    2 if depth > 0 => self.repeat(depth - 1),
                    _ => self.statement(),
                }
            }
        }

        /// if / else, every register joined.
        fn branch(&mut self, depth: u32) {
            let c = self.cond();
            let i32t = self.k.m.int(32);
            let (then, other, join) = (self.k.m.new_block(), self.k.m.new_block(), self.k.m.new_block());
            self.k.m.terminate(self.cur, Term::CondBr(c, then, other));
            let (before, known) = (self.regs.clone(), self.conds.len());
            self.cur = then;
            self.last = None;
            self.code(depth);
            let (then_regs, then_end) = (std::mem::replace(&mut self.regs, before), self.cur);
            self.k.m.terminate(then_end, Term::Br(join));
            self.conds.truncate(known);
            self.cur = other;
            self.last = None;
            if self.next(3) != 0 {
                self.code(depth);
            }
            let other_end = self.cur;
            self.k.m.terminate(other_end, Term::Br(join));
            self.conds.truncate(known);
            for (r, &t) in then_regs.iter().enumerate() {
                let p = self.k.m.phi(join, i32t);
                self.k.m.set_phi(p, vec![(t, then_end), (self.regs[r], other_end)]);
                self.regs[r] = p;
            }
            self.cur = join;
            self.last = None;
        }

        /// A loop that runs at most a few times, every register joined at its head.
        fn repeat(&mut self, depth: u32) {
            let i32t = self.k.m.int(32);
            let (head, exit) = (self.k.m.new_block(), self.k.m.new_block());
            let before = self.cur;
            self.k.m.terminate(before, Term::Br(head));
            let entering = self.regs.clone();
            let joins: Vec<V> = (0..self.regs.len()).map(|_| self.k.m.phi(head, i32t)).collect();
            let count = self.k.m.phi(head, i32t);
            self.regs = joins.clone();
            let known = self.conds.len();
            self.cur = head;
            self.last = None;
            self.code(depth);
            let one = self.k.m.i32(1);
            let next = self.k.m.bin(self.cur, Bin::Add, count, one);
            let limit = 1 + self.next(3) as u32;
            let limit = self.k.m.i32(limit);
            let mut more = self.k.m.cmp(self.cur, pred::IULT, next, limit);
            if self.next(2) == 0 {
                let c = self.cond();
                more = self.k.m.bin(self.cur, Bin::And, more, c);
            }
            let latch = self.cur;
            self.k.m.terminate(latch, Term::CondBr(more, head, exit));
            for (r, &p) in joins.iter().enumerate() {
                self.k.m.set_phi(p, vec![(entering[r], before), (self.regs[r], latch)]);
            }
            let zero = self.k.m.i32(0);
            self.k.m.set_phi(count, vec![(zero, before), (next, latch)]);
            self.conds.truncate(known);
            self.cur = exit;
            self.last = None;
        }
    }

    fn random_program(seed: u64) -> Module {
        let mut k = kit();
        let i32t = k.m.int(32);
        let fty = k.m.func_ty(i32t, vec![i32t, i32t]);
        let input = k.m.function("dx.op.loadInput.i32", fty, Some(Attr::ReadNone), false);
        let table = k.m.function("dx.op.cbufferLoadLegacy.i32", fty, Some(Attr::ReadOnly), false);
        let wave = k.m.function("dx.op.waveReadLaneFirst.i32", fty, Some(Attr::NoUnwind), false);
        let b = k.b;
        let mut g = Gen {
            k,
            rng: seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1,
            regs: Vec::new(),
            conds: Vec::new(),
            cur: b,
            input,
            table,
            wave,
            last: None,
        };
        for r in 0..5 {
            let (x, y) = (g.k.m.i32(r), g.k.m.i32(r * 3));
            let v = g.k.m.call(b, input, vec![x, y]);
            g.regs.push(v);
        }
        g.code(3);
        g.code(2);
        // Every register is read at the end.
        for r in 0..g.regs.len() {
            let at = g.k.m.i32(r as u32);
            g.k.m.call(g.cur, g.k.writes, vec![at, g.regs[r]]);
        }
        g.k.m.terminate(g.cur, Term::Ret);
        g.k.m
    }

    /// DILIH 1.4.1's interpreter test (after vodka's), over the passes
    /// ported here: each alone, each with this tree's default (every
    /// pass), every pass without them; also written after.
    #[test]
    fn every_ported_pass_leaves_what_random_programs_store() {
        let mut sets: Vec<u32> = vec![GUARDS | DEAD, DOM_LOADS, WIDE, WIDE | DEAD | FOLD | REUSE, INT_RANGE];
        sets.extend([INT_RANGE | DEAD | FOLD, ALL, ALL & !(GUARDS | DOM_LOADS | WIDE | INT_RANGE), MODULE]);
        let mut changed = 0;
        for seed in 1..=300u64 {
            let plain = random_program(seed);
            let inputs: Vec<Vec<u32>> = (0..6u32)
                .map(|n| {
                    (0..7u32)
                        .map(|i| match n {
                            0 => 0,
                            1 => i,
                            2 => u32::MAX - i,
                            _ => (seed as u32 ^ n).wrapping_mul(0x9E37_79B9).rotate_left(i * 5) ^ (i << 28),
                        })
                        .collect()
                })
                .collect();
            let expected: Vec<_> = inputs.iter().map(|i| run(&plain, i)).collect();
            for &passes in &sets {
                let mut m = random_program(seed);
                m.optimise(passes);
                for (i, want) in inputs.iter().zip(&expected) {
                    assert_eq!(&run(&m, i), want, "seed {seed}, passes {passes:#x}");
                }
                let bytes = m.write();
                assert!(bytes.starts_with(b"BC\xC0\xDE"));
                if passes == GUARDS | DEAD {
                    let mut d = random_program(seed);
                    d.optimise(DEAD);
                    changed += usize::from(d.write() != bytes);
                }
            }
        }
        // The guard pass finds work in some of these programs (this tree's
        // FOLD already folds a select under a select of the same condition).
        assert!(changed > 0, "{changed} programs changed by the guard pass");
    }

    /// Raw reads of a read-only view at `base + offset`, each one dword, stored.
    fn raw_reads(bounded: bool) -> (Module, usize, V) {
        let Kit { mut m, b, writes, reads, .. } = kit();
        let i1t = m.int(1);
        let i8t = m.int(8);
        let i32t = m.int(32);
        let f32t = m.float();
        let bind_ty = m.named_struct("dx.types.ResBind", vec![i32t, i32t, i32t, i8t]);
        let props_ty = m.named_struct("dx.types.ResourceProperties", vec![i32t, i32t]);
        let ret_ty = m.named_struct("dx.types.ResRet.f32", vec![f32t, f32t, f32t, f32t, i32t]);
        let create_ty = m.func_ty(i32t, vec![i32t, bind_ty, i32t, i1t]);
        let create = m.function("dx.op.createHandleFromBinding", create_ty, Some(Attr::ReadNone), false);
        let ann_ty = m.func_ty(i32t, vec![i32t, i32t, props_ty]);
        let annotate = m.function("dx.op.annotateHandle", ann_ty, Some(Attr::ReadNone), false);
        let load_ty = m.func_ty(ret_ty, vec![i32t, i32t, i32t, i32t, i8t, i32t]);
        let load = m.function("dx.op.rawBufferLoad.f32", load_ty, Some(Attr::ReadOnly), false);
        let zero = m.i32(0);
        let srv_kind = m.i8(0);
        let bind = m.aggregate(bind_ty, &[zero, zero, zero, srv_kind]);
        let eleven = m.i32(11);
        let props = m.aggregate(props_ty, &[eleven, zero]);
        let (op_create, op_ann, op_load) = (m.i32(217), m.i32(216), m.i32(139));
        let undef = m.undef(i32t);
        let (mask1, align4) = (m.i8(1), m.i32(4));
        let non_unif = m.bool(false);
        let raw_h = m.call(b, create, vec![op_create, bind, zero, non_unif]);
        let h = m.call(b, annotate, vec![op_ann, raw_h, props]);
        let one = m.i32(1);
        let x = m.call(b, reads, vec![one, one]);
        // `x & 0xFFFF` cannot wrap with 12 more; `x` itself can.
        let base = if bounded {
            let k = m.i32(0xFFFF);
            m.bin(b, Bin::And, x, k)
        } else {
            x
        };
        // Out of order: base + 12, base + 0, base + 8, base + 4.
        let mut vals = Vec::new();
        for off in [12u32, 0, 8, 4] {
            let at = if off == 0 {
                base
            } else {
                let o = m.i32(off);
                m.bin(b, Bin::Add, base, o)
            };
            let l = m.call(b, load, vec![op_load, h, at, undef, mask1, align4]);
            let e = m.extract(b, l, 0);
            vals.push(m.cast(b, Cast::Bitcast, e, i32t));
        }
        m.call(b, writes, vec![vals[1], vals[3]]);
        m.call(b, writes, vec![vals[2], vals[0]]);
        // Constant places with a write between them: two reads still.
        let (c0, c4) = (m.i32(64), m.i32(68));
        let lc0 = m.call(b, load, vec![op_load, h, c0, undef, mask1, align4]);
        m.call(b, writes, vec![x, x]);
        let lc4 = m.call(b, load, vec![op_load, h, c4, undef, mask1, align4]);
        let (ec0, ec4) = (m.extract(b, lc0, 0), m.extract(b, lc4, 0));
        let (vc0, vc4) = (m.cast(b, Cast::Bitcast, ec0, i32t), m.cast(b, Cast::Bitcast, ec4, i32t));
        m.call(b, writes, vec![vc0, vc4]);
        m.terminate(b, Term::Ret);
        (m, b, base)
    }

    /// The block's raw reads: (address, mask).
    fn raw_masks(m: &Module, b: usize) -> Vec<(V, u64)> {
        m.blocks[b]
            .body
            .iter()
            .filter_map(|&id| match &m.insts[id as usize].op {
                Op::Call(f, args) if m.funcs[*f as usize].name == "dx.op.rawBufferLoad.f32" => Some((args[2], m.int_k(args[4]).unwrap().1)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn contiguous_raw_reads_coalesce_unless_a_write_or_a_wrap_stands_between() {
        let (mut m, b, base) = raw_reads(true);
        m.optimise(WIDE | DEAD | FOLD | REUSE);
        let reads = raw_masks(&m, b);
        assert_eq!(reads.len(), 3, "{reads:?}");
        assert_eq!(reads[0], (base, 15));
        assert_eq!(&reads[1..], &[(m.i32(64), 1), (m.i32(68), 1)]);
        // Each value from its own dword of the wide read.
        let lanes: Vec<u32> = m.blocks[b]
            .body
            .iter()
            .filter_map(|&id| match m.insts[id as usize].op {
                Op::Extract(V::Inst(_), lane) => Some(lane),
                _ => None,
            })
            .collect();
        assert_eq!(lanes, vec![3, 0, 2, 1, 0, 0]);
        m.write();

        // vodka's form took `x + 12` as 12 past `x` for any `x`; where `x + 12` wraps it is not.
        let (mut m, b, _) = raw_reads(false);
        m.optimise(WIDE | DEAD | FOLD | REUSE);
        assert_eq!(raw_masks(&m, b).len(), 6);
        // Without the bit, nothing joins.
        let (mut m, b, _) = raw_reads(true);
        m.optimise(DEAD | FOLD | REUSE);
        assert_eq!(raw_masks(&m, b).len(), 6);
    }

    /// Ours: a read whose components past its mask are taken stays as it
    /// is (a component it does not read has no dword in the wide read).
    #[test]
    fn a_read_with_a_component_past_its_mask_taken_is_not_joined() {
        let (mut m, b, _) = raw_reads(true);
        // The first read (base + 12) also gives its third component.
        let first = m.blocks[b]
            .body
            .iter()
            .copied()
            .find(|&i| matches!(&m.insts[i as usize].op, Op::Call(f, _) if m.funcs[*f as usize].name == "dx.op.rawBufferLoad.f32"))
            .expect("a raw read");
        let e = m.extract(b, V::Inst(first), 2);
        let i32t = m.int(32);
        let v = m.cast(b, Cast::Bitcast, e, i32t);
        let ret = m.blocks[b].body.len();
        let _ = ret;
        let x = m.i32(0);
        // A store of it, after the block's other stores (the block ends in `Ret` already;
        // the body is what is walked).
        let writes = m.funcs.iter().position(|f| f.name == "dx.op.bufferStore.i32").expect("store");
        m.call(b, V::Func(writes as u32), vec![x, v]);
        m.optimise(WIDE | DEAD | FOLD | REUSE);
        let reads = raw_masks(&m, b);
        assert!(reads.iter().any(|&(_, mask)| mask == 1), "{reads:?}");
        assert!(reads.iter().all(|&(_, mask)| mask != 15), "{reads:?}");
        assert!(m.blocks[b].body.contains(&first));
    }

    // vodka's INT_RANGE tests (on `simplify_int_range`).
    #[test]
    fn proves_overflow_guards_with_bounded_phi_and_variable_arithmetic() {
        let mut m = Module::default();
        let entry = m.new_block();
        let left = m.new_block();
        let right = m.new_block();
        let join = m.new_block();
        let ty = m.int(32);
        let ptr = m.global("offsets", ty, 3);
        let x = m.load(entry, ptr);
        let y = m.load(entry, ptr);
        let limit = m.i32(15);
        let zero = m.i32(0);
        let flag = m.i32(32);
        let cond = m.cmp(entry, pred::NE, x, zero);
        m.terminate(entry, Term::CondBr(cond, left, right));
        let small = m.bin(left, Bin::And, x, limit);
        let bounded_or = m.bin(left, Bin::Or, small, flag);
        let other = m.bin(right, Bin::And, y, limit);
        m.terminate(left, Term::Br(join));
        m.terminate(right, Term::Br(join));
        let phi = m.phi(join, ty);
        m.set_phi(phi, vec![(bounded_or, left), (other, right)]);
        let ambiguous = m.phi(join, ty);
        m.set_phi(ambiguous, vec![(bounded_or, left), (y, right)]);
        let bound = m.bin(join, Bin::And, y, limit);
        let product = m.bin(join, Bin::Mul, phi, bound);
        let safe = m.bin(join, Bin::Add, product, phi);
        let unsafe_sum = m.bin(join, Bin::Add, ambiguous, bound);
        let high = m.i32(u32::MAX - 15);
        let at_limit = m.bin(join, Bin::Add, high, bound);
        let false_value = m.bool(false);
        for (sum, base, expected) in [
            (safe, phi, Some(false_value)),
            (safe, product, Some(false_value)),
            (safe, bound, None),
            (unsafe_sum, bound, None),
            (at_limit, bound, Some(false_value)),
        ] {
            let V::Inst(compare) = m.cmp(join, pred::IULT, sum, base) else {
                unreachable!()
            };
            assert_eq!(m.simplify_int_range(compare, &mut false), expected);
        }
    }

    #[test]
    fn preserves_overflow_fallback_only_when_it_can_change_the_address() {
        let mut s = Shader::new(false);
        let b = s.entry;
        let ptr = s.m.global("offset", s.t.i32, 3);
        let x = s.m.load(b, ptr);
        let mask = s.m.i32(255);
        let clipped = s.m.bin(b, Bin::And, x, mask);
        let bias = s.m.i32(12);
        let checked = s.m.bin(b, Bin::Add, clipped, bias);
        let unchecked = s.m.bin(b, Bin::Add, x, bias);
        let safe = s.op(
            b,
            "binary.i32",
            Attr::ReadNone,
            s.t.i32,
            39,
            &[clipped, checked],
        );
        let unsafe_addr = s.op(
            b,
            "binary.i32",
            Attr::ReadNone,
            s.t.i32,
            39,
            &[x, unchecked],
        );
        s.m.store(b, ptr, safe);
        s.m.store(b, ptr, unsafe_addr);
        s.m.terminate(b, Term::Ret);

        s.m.optimise(INT_RANGE | DEAD);

        let stores: Vec<_> = s.m.blocks[b]
            .body
            .iter()
            .filter_map(|&i| match s.m.insts[i as usize].op {
                Op::Store(_, v) => Some(v),
                _ => None,
            })
            .collect();
        assert_eq!(stores, [checked, unsafe_addr]);
    }

    #[test]
    fn removes_alignment_masks_only_from_aligned_offsets() {
        let mut m = Module::default();
        let b = m.new_block();
        let ty = m.int(32);
        let ptr = m.global("address", ty, 3);
        let x = m.load(b, ptr);
        let four = m.i32(4);
        let twelve = m.i32(12);
        let mask = m.i32(!3);
        let base = m.bin(b, Bin::Shl, x, four);
        let aligned = m.bin(b, Bin::Add, base, twelve);
        let unknown = m.bin(b, Bin::Add, x, twelve);
        let a = m.bin(b, Bin::And, aligned, mask);
        let u = m.bin(b, Bin::And, unknown, mask);
        m.store(b, ptr, a);
        m.store(b, ptr, u);
        m.terminate(b, Term::Ret);

        m.optimise(INT_RANGE | DEAD);

        assert_eq!(m.blocks[b].body.len(), 7);
        assert!(
            m.blocks[b]
                .body
                .iter()
                .any(|&i| { matches!(m.insts[i as usize].op, Op::Store(_, v) if v == aligned) })
        );
        assert!(matches!(instruction(&m, u), Op::Bin(Bin::And, v, _) if *v == unknown));
    }

    #[test]
    fn removes_descriptor_clamps_and_masks_that_cannot_change_the_address() {
        let mut m = Module::default();
        let b = m.new_block();
        let t = m.int(32);
        let f_ty = m.func_ty(t, vec![t; 3]);
        let umin = m.function("dx.op.binary.i32", f_ty, Some(Attr::ReadNone), false);
        let ptr = m.global("address", t, 3);
        let x = m.load(b, ptr);
        let opcode = m.i32(40);
        let tight = m.i32(606_782);
        let loose = m.i32(999_999);
        let five = m.i32(5);
        let two = m.i32(2);
        let max_byte = m.i32(2_147_483_584);
        let index = m.bin(b, Bin::LShr, x, five);
        let byte = m.bin(b, Bin::Shl, index, two);
        let redundant_byte_clamp = m.call(b, umin, vec![opcode, byte, max_byte]);
        let loose_clamp = m.call(b, umin, vec![opcode, index, loose]);
        let tight_clamp = m.call(b, umin, vec![opcode, tight, loose_clamp]);
        let redundant_slot_clamp = m.call(b, umin, vec![opcode, tight_clamp, loose]);
        let bounded = m.bin(b, Bin::Shl, redundant_slot_clamp, two);
        let all_possible_bits = m.i32(0x3f_ffff);
        let redundant_mask = m.bin(b, Bin::And, bounded, all_possible_bits);
        m.store(b, ptr, redundant_byte_clamp);
        m.store(b, ptr, redundant_mask);
        m.terminate(b, Term::Ret);

        m.optimise(INT_RANGE | DEAD);

        assert!(
            matches!(instruction(&m, tight_clamp), Op::Call(_, args) if args == &[opcode, tight, index])
        );
        assert!(matches!(instruction(&m, bounded), Op::Bin(Bin::Shl, v, _) if *v == tight_clamp));
        let stores: Vec<_> = m.blocks[b]
            .body
            .iter()
            .filter_map(|&i| match m.insts[i as usize].op {
                Op::Store(_, v) => Some(v),
                _ => None,
            })
            .collect();
        assert_eq!(stores, [byte, bounded]);
        assert_eq!(m.blocks[b].body.len(), 7);
    }

    #[test]
    fn keeps_bounds_that_can_change_a_value_and_handles_wrapping_arithmetic() {
        let mut m = Module::default();
        let b = m.new_block();
        let t = m.int(32);
        let f_ty = m.func_ty(t, vec![t; 3]);
        let binary = m.function("dx.op.binary.i32", f_ty, Some(Attr::ReadNone), false);
        let ptr = m.global("address", t, 3);
        let x = m.load(b, ptr);
        let umin = m.i32(40);
        let umax = m.i32(39);
        let limit = m.i32(255);
        let mask_with_hole = m.i32(253);
        let upper = m.i32(1 << 31);
        let two = m.i32(2);
        let addend = m.i32(u32::MAX - 127);
        let clipped = m.bin(b, Bin::And, x, limit);
        let wrapping = m.bin(b, Bin::Add, clipped, addend);
        let clamp = m.call(b, binary, vec![umin, wrapping, limit]);
        let product = m.bin(b, Bin::Mul, clipped, upper);
        let product_clamp = m.call(b, binary, vec![umin, product, limit]);
        let unbounded = m.call(b, binary, vec![umax, clipped, upper]);
        let max_clamp = m.call(b, binary, vec![umin, unbounded, limit]);
        let mask = m.bin(b, Bin::And, clipped, mask_with_hole);
        let nonwrapping = m.bin(b, Bin::Mul, clipped, two);
        let exact_limit = m.i32(510);
        let redundant = m.call(b, binary, vec![umin, nonwrapping, exact_limit]);
        let constant_min = m.call(b, binary, vec![umin, exact_limit, limit]);

        for v in [clamp, product_clamp, max_clamp, mask] {
            let V::Inst(i) = v else { unreachable!() };
            let mut changed = false;
            assert_eq!(m.simplify_int_range(i, &mut changed), None);
            assert!(!changed);
        }
        for (v, expected) in [(redundant, nonwrapping), (constant_min, limit)] {
            let V::Inst(i) = v else { unreachable!() };
            let mut changed = false;
            assert_eq!(m.simplify_int_range(i, &mut changed), Some(expected));
            assert!(!changed);
        }
    }

    #[test]
    fn drops_unused_intrinsic_declaration_with_integer_folding_alone() {
        let mut m = Module::default();
        let b = m.new_block();
        let t = m.int(32);
        let ty = m.func_ty(t, vec![t; 3]);
        let umin = m.function("dx.op.binary.i32", ty, Some(Attr::ReadNone), false);
        let opcode = m.i32(40);
        let zero = m.i32(0);
        let one = m.i32(1);
        m.call(b, umin, vec![opcode, one, zero]);
        m.terminate(b, Term::Ret);

        m.optimise(INT_RANGE);

        assert!(m.blocks[b].body.is_empty());
        assert!(m.funcs.is_empty());
    }

    #[test]
    fn composes_integer_casts_without_changing_sign_bits() {
        let mut m = Module::default();
        let b = m.new_block();
        let t8 = m.int(8);
        let t16 = m.int(16);
        let t32 = m.int(32);
        let t64 = m.int(64);
        let ptr = m.global("word", t16, 3);
        let x = m.load(b, ptr);
        let zext = m.cast(b, Cast::ZExt, x, t32);
        let sext = m.cast(b, Cast::SExt, x, t32);
        let tests = [
            (m.cast(b, Cast::SExt, zext, t64), Cast::ZExt, x),
            (m.cast(b, Cast::ZExt, zext, t64), Cast::ZExt, x),
            (m.cast(b, Cast::SExt, sext, t64), Cast::SExt, x),
            (m.cast(b, Cast::ZExt, sext, t64), Cast::ZExt, sext),
            (m.cast(b, Cast::Trunc, sext, t8), Cast::Trunc, x),
        ];
        let wide = m.cast(b, Cast::SExt, x, t64);
        let narrower = m.cast(b, Cast::Trunc, wide, t32);
        let original = m.cast(b, Cast::Trunc, wide, t16);
        m.store(b, ptr, original);
        m.terminate(b, Term::Ret);

        m.optimise(INT_RANGE);

        for (result, cast, operand) in tests.into_iter().chain([(narrower, Cast::SExt, x)]) {
            assert!(
                matches!(instruction(&m, result), Op::Cast(c, v) if *c == cast && *v == operand)
            );
        }
        let last = *m.blocks[b].body.last().unwrap();
        assert!(matches!(m.insts[last as usize].op, Op::Store(_, v) if v == x));
    }

}

/// DXIL screen-space derivatives read the neighbouring quad lanes, so they are lane-dependent
/// and stay where their control flow is (VODKA #4695, @Nik1313132).
#[cfg(test)]
mod derivative_tests {
    use super::*;
    use crate::emit::shader::Shader;

    #[test]
    fn hoist_loop_invariant_keeps_dxil_derivatives_inside_the_loop() {
        for opcode in 83..=86 {
            let mut s = Shader::new(false);
            let pre = s.entry;
            let hdr = s.m.new_block();
            let exit = s.m.new_block();
            let k0 = s.m.i32(0);
            let k1 = s.m.i32(1);
            let k4 = s.m.i32(4);
            let h = s.root_cbv_handle(0);
            let cb = s.op(pre, "cbufferLoadLegacy.i32", Attr::ReadOnly, s.t.cbuf_ret, 59, &[h, k0]);
            let inv_i = s.m.extract(pre, cb, 0);
            let inv_x = s.m.cast(pre, Cast::Bitcast, inv_i, s.t.f32);
            s.m.terminate(pre, Term::Br(hdr));

            let i = s.m.phi(hdr, s.t.i32);
            let deriv = s.op(hdr, "unary.f32", Attr::ReadNone, s.t.f32, opcode, &[inv_x]);
            let abs_v = s.op(hdr, "unary.f32", Attr::ReadNone, s.t.f32, 6, &[inv_x]);
            // Boundary non-derivative opcodes directly adjacent to 83..=86.
            let adj_lo = s.op(hdr, "unary.f32", Attr::ReadNone, s.t.f32, 82, &[inv_x]);
            let adj_hi = s.op(hdr, "unary.f32", Attr::ReadNone, s.t.f32, 87, &[inv_x]);
            let sum0 = s.m.bin(hdr, Bin::Add, deriv, abs_v);
            let sum1 = s.m.bin(hdr, Bin::Add, adj_lo, adj_hi);
            let sum = s.m.bin(hdr, Bin::Add, sum0, sum1);
            let next_i = s.m.bin(hdr, Bin::Add, i, k1);
            s.m.set_phi(i, vec![(k0, pre), (next_i, hdr)]);
            let done = s.m.cmp(hdr, pred::EQ, next_i, k4);
            s.m.terminate(hdr, Term::CondBr(done, exit, hdr));

            let ptr = s.m.global("out", s.t.f32, 3);
            s.m.store(exit, ptr, sum);
            s.m.terminate(exit, Term::Ret);

            let V::Inst(deriv_id) = deriv else { unreachable!() };
            let V::Inst(abs_id) = abs_v else { unreachable!() };
            let V::Inst(adj_lo_id) = adj_lo else { unreachable!() };
            let V::Inst(adj_hi_id) = adj_hi else { unreachable!() };
            s.m.licm();

            assert!(
                s.m.blocks[hdr].body.contains(&deriv_id),
                "DXIL derivative opcode {opcode} must stay in the loop"
            );
            assert!(
                !s.m.blocks[pre].body.contains(&deriv_id),
                "DXIL derivative opcode {opcode} must not hoist to the preheader"
            );
            assert!(s.m.blocks[pre].body.contains(&abs_id), "FAbs (6) should still hoist");
            assert!(s.m.blocks[pre].body.contains(&adj_lo_id), "opcode 82 should still hoist");
            assert!(s.m.blocks[pre].body.contains(&adj_hi_id), "opcode 87 should still hoist");
        }
    }

    #[test]
    fn dxil_derivatives_are_lane_dependent_in_cse() {
        // CSE (`merge`) must not deduplicate derivatives across `dx.op.discard`,
        // while non-derivative unary `FAbs` (opcode 6) still merges.
        let mut s = Shader::new(false);
        let b = s.entry;
        let k0 = s.m.i32(0);
        let h = s.root_cbv_handle(0);
        let cb = s.op(b, "cbufferLoadLegacy.i32", Attr::ReadOnly, s.t.cbuf_ret, 59, &[h, k0]);
        let xi = s.m.extract(b, cb, 0);
        let x = s.m.cast(b, Cast::Bitcast, xi, s.t.f32);
        let d1 = s.op(b, "unary.f32", Attr::ReadNone, s.t.f32, 83, &[x]);
        let a1 = s.op(b, "unary.f32", Attr::ReadNone, s.t.f32, 6, &[x]);
        let f0 = s.m.f32(0.0f32.to_bits());
        let cond = s.m.cmp(b, pred::OGT, x, f0);
        s.op(b, "discard", Attr::NoUnwind, s.t.void, 82, &[cond]);
        let d2 = s.op(b, "unary.f32", Attr::ReadNone, s.t.f32, 83, &[x]);
        let a2 = s.op(b, "unary.f32", Attr::ReadNone, s.t.f32, 6, &[x]);
        let s1 = s.m.bin(b, Bin::Add, d1, d2);
        let s2 = s.m.bin(b, Bin::Add, a1, a2);
        let total = s.m.bin(b, Bin::Add, s1, s2);
        let ptr = s.m.global("out", s.t.f32, 3);
        s.m.store(b, ptr, total);
        s.m.terminate(b, Term::Ret);

        s.m.optimise(DEAD | REUSE | LOADS);
        let count_op = |code: i64| {
            s.m.blocks[b]
                .body
                .iter()
                .filter(|&&id| {
                    matches!(
                        &s.m.insts[id as usize].op,
                        Op::Call(f, args)
                            if s.m.funcs[*f as usize].name == "dx.op.unary.f32"
                                && args.first().and_then(|&v| s.m.int_value(v)) == Some(code)
                    )
                })
                .count()
        };
        assert_eq!(count_op(83), 2, "DerivCoarseX must not CSE across discard");
        assert_eq!(count_op(6), 1, "FAbs should still CSE across discard");
    }
}

#[cfg(test)]
mod road_tests {
    use super::*;
    use crate::emit::{self, by_hash, container::SigElement, shader::Shader, validator::Validator};

    const SAMPLE: &str = "dx.op.sample.f32";
    const GRAD: &str = "dx.op.sampleGrad.f32";
    /// A synthetic program hash for the tests; the title's own hash stays out of git.
    const TEST_ROAD_HASH: u64 = 0x0123_4567_89ab_cdef;

    /// How a program differs from the road material.
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Shape {
        Road,
        /// One layer reads three channels, so it is no normal.
        ThreeChannels,
        /// One layer selects its two coordinates by different conditions.
        MixedSelect,
        /// One layer swaps the two coordinates.
        SwappedPair,
        /// One layer reads at a pair that does not join with the others.
        OtherJoin,
        /// One layer is read in the join itself, not below it.
        InJoin,
        Layers(usize),
    }

    struct Road {
        s: Shader,
        join: usize,
        uv: [V; 4],
        /// Block, read and the condition of its coordinates.
        sites: Vec<(usize, V, V)>,
    }

    fn element(name: &str, kind: u8, interp: u8) -> SigElement {
        SigElement {
            name: name.into(),
            index: 0,
            kind,
            comp: 9,
            interp,
            row: Some(0),
            col: 0,
            cols: 4,
            usage: 15,
            half: false,
        }
    }

    /// Two coordinate pairs that join below a branch, then layers that are
    /// each read in a branch of their own, as the road material does.
    fn road(shape: Shape) -> Road {
        let mut s = Shader::new(true);
        let f32t = s.t.f32;
        s.inputs.push(element("TEXCOORD", 0, 2));
        s.outputs.push(element("SV_Target", 16, 0));
        s.samplers = 1;
        let entry = s.entry;
        let (zero, undef_i, undef) = (s.m.i32(0), s.m.undef(s.t.i32), s.m.undef(f32t));
        let input = [0, 1, 2, 3].map(|c| {
            let col = s.m.i8(c);
            let id = s.m.i32(0);
            s.op(entry, "loadInput.f32", Attr::ReadNone, f32t, 4, &[id, zero, col, undef_i])
        });
        let zero_idx = s.m.i32(0);
        let image = s.heap_handle(entry, zero_idx, false, false, (2, 0x409));
        let sampler = s.sampler_handle(entry, 0);
        let level = s.m.f32(0);
        let k = |s: &mut Shader, x: f32| s.m.f32(x.to_bits());

        // The parallax: a read in each arm keeps it a branch.
        let (left, right, join) = (s.m.new_block(), s.m.new_block(), s.m.new_block());
        let half = k(&mut s, 0.5);
        let steep = s.m.cmp(entry, pred::OGT, input[2], half);
        s.m.terminate(entry, Term::CondBr(steep, left, right));
        let arms = [left, right].map(|b| {
            let r = s.op(b, "sampleLevel.f32", Attr::ReadOnly, s.t.res_ret, 62,
                &[image, sampler, input[0], input[1], undef, undef, zero, zero, undef_i, level]);
            let height = s.m.extract(b, r, u32::from(b == right));
            let uv = [0, 1, 2, 3].map(|n| {
                let by = k(&mut s, 0.25 * (n + 1) as f32);
                let by = s.m.bin(b, Bin::Mul, height, by);
                s.m.bin(b, Bin::Add, input[n % 2], by)
            });
            s.m.terminate(b, Term::Br(join));
            uv
        });
        let uv = [0, 1, 2, 3].map(|n| {
            let phi = s.m.phi(join, f32t);
            s.m.set_phi(phi, vec![(arms[0][n], left), (arms[1][n], right)]);
            phi
        });
        // A value after the phis, so that the gradients are seen to follow.
        let mut sum = [s.m.bin(join, Bin::Mul, uv[0], uv[3]); 2];

        let layers = if let Shape::Layers(n) = shape { n } else { 4 };
        let (mut at, mut pair, mut sites) = (join, uv, Vec::new());
        for n in 0..layers {
            let odd = n + 1 == layers;
            if odd && shape == Shape::OtherJoin {
                let (arm, next) = (s.m.new_block(), s.m.new_block());
                let one = k(&mut s, 0.125);
                let c = s.m.cmp(at, pred::OGT, sum[0], one);
                s.m.terminate(at, Term::CondBr(c, arm, next));
                let r = s.op(arm, "sampleLevel.f32", Attr::ReadOnly, s.t.res_ret, 62,
                    &[image, sampler, uv[0], uv[1], undef, undef, zero, zero, undef_i, level]);
                let moved = s.m.extract(arm, r, 2);
                s.m.terminate(arm, Term::Br(next));
                pair = uv.map(|x| {
                    let phi = s.m.phi(next, f32t);
                    s.m.set_phi(phi, vec![(x, at), (moved, arm)]);
                    phi
                });
                at = next;
            }
            let in_join = n == 0 && shape == Shape::InJoin;
            let (layer, next) = if in_join { (at, at) } else { (s.m.new_block(), s.m.new_block()) };
            let edge = k(&mut s, 0.1 * (n + 1) as f32);
            if !in_join {
                let weight = s.m.cmp(at, pred::OGT, input[3], edge);
                s.m.terminate(at, Term::CondBr(weight, layer, next));
            }
            let cond = s.m.cmp(layer, pred::OLT, input[2], edge);
            let other = if odd && shape == Shape::MixedSelect {
                s.m.cmp(layer, pred::OLT, input[3], edge)
            } else {
                cond
            };
            let [u, v, s1, t] = pair;
            let mut xy = [s.m.select(layer, cond, u, s1), s.m.select(layer, other, v, t)];
            if odd && shape == Shape::SwappedPair {
                xy.swap(0, 1);
            }
            let clamp = k(&mut s, n as f32);
            let shift = s.m.i32(n as u32);
            let read = s.op(layer, "sample.f32", Attr::ReadOnly, s.t.res_ret, 60,
                &[image, sampler, xy[0], xy[1], undef, undef, shift, zero, undef_i, clamp]);
            let mut xy = [0, 1].map(|c| s.m.extract(layer, read, c));
            if odd && shape == Shape::ThreeChannels {
                let z = s.m.extract(layer, read, 2);
                xy[1] = s.m.bin(layer, Bin::Mul, xy[1], z);
            }
            sites.push((layer, read, cond));
            let added = [0, 1].map(|c| s.m.bin(layer, Bin::Add, sum[c], xy[c]));
            if in_join {
                sum = added;
                continue;
            }
            s.m.terminate(layer, Term::Br(next));
            sum = [0, 1].map(|c| {
                let phi = s.m.phi(next, f32t);
                s.m.set_phi(phi, vec![(sum[c], at), (added[c], layer)]);
                phi
            });
            at = next;
        }
        for c in 0..4u8 {
            let (id, col) = (s.m.i32(0), s.m.i8(c));
            let x = sum[usize::from(c % 2)];
            s.op(at, "storeOutput.f32", Attr::NoUnwind, s.t.void, 5, &[id, zero, col, x]);
        }
        s.m.terminate(at, Term::Ret);
        Road { s, join, uv, sites }
    }

    fn call_args<'a>(m: &'a Module, v: V, name: &str) -> Option<&'a [V]> {
        let V::Inst(i) = v else { return None };
        let Op::Call(f, args) = &m.insts[i as usize].op else { return None };
        (m.funcs[*f as usize].name == name).then_some(args.as_slice())
    }

    fn count(m: &Module, name: &str) -> usize {
        let calls = |b: &Block| b.body.iter().filter(|&&i| call_args(m, V::Inst(i), name).is_some()).count();
        m.blocks.iter().map(calls).sum()
    }

    fn validate(mut dxil: Vec<u8>, what: &str) {
        if let Some(path) = Validator::default_path() {
            let mut v = Validator::load(Some(&path)).unwrap();
            v.validate(&mut dxil).unwrap_or_else(|e| panic!("{what}: {e}"));
        }
    }

    /// The gradient values of `x`: x and y, made at the end of `join`.
    fn gradients_of(m: &Module, join: usize, x: V) -> [V; 2] {
        [85, 86].map(|fine| {
            let of_x = |&v: &V| {
                call_args(m, v, "dx.op.unary.f32")
                    .is_some_and(|a| a.len() == 2 && m.int_value(a[0]) == Some(fine) && a[1] == x)
            };
            let made: Vec<V> = m.blocks[join].body.iter().map(|&i| V::Inst(i)).filter(of_x).collect();
            assert_eq!(made.len(), 1, "opcode {fine}");
            made[0]
        })
    }

    #[test]
    fn road_reads_take_the_gradients_of_the_pair_they_select() {
        let Road { mut s, join, uv, sites } = road(Shape::Road);
        let before: Vec<Vec<V>> = sites
            .iter()
            .map(|&(_, read, _)| call_args(&s.m, read, SAMPLE).unwrap().to_vec())
            .collect();
        let phis = s.m.blocks[join].phis.clone();
        let body = s.m.blocks[join].body.clone();
        let reads_below = count(&s.m, "dx.op.sampleLevel.f32");
        assert!(s.m.road_normal_gradients());

        let m = &s.m;
        // Eight derivatives at the end of the join, and nothing else moved.
        assert_eq!(m.blocks[join].phis, phis);
        assert_eq!(m.blocks[join].body[..body.len()], body);
        assert_eq!(m.blocks[join].body.len(), body.len() + 8);
        assert!(matches!(m.term(join), Some(Term::CondBr(..))));
        assert_eq!(count(m, "dx.op.unary.f32"), 8);
        let [du, dv, ds, dt] = uv.map(|x| gradients_of(m, join, x));

        assert_eq!((count(m, SAMPLE), count(m, GRAD)), (0, 4));
        assert_eq!(count(m, "dx.op.sampleLevel.f32"), reads_below);
        for (&(block, read, cond), old) in sites.iter().zip(&before) {
            let V::Inst(id) = read else { unreachable!() };
            let at = m.blocks[block].body.iter().position(|&i| i == id).expect("read in its branch");
            let args = call_args(m, read, GRAD).unwrap();
            assert_eq!((old.len(), args.len()), (11, 17));
            assert_eq!(m.int_value(args[0]), Some(63));
            // Views, coordinates, offsets and the level clamp are as they were.
            assert_eq!(args[1..10], old[1..10]);
            assert_eq!(args[16], old[10]);
            for axis in 0..2 {
                let g = &args[10 + 3 * axis..13 + 3 * axis];
                for (x, yes, no) in [(g[0], du, ds), (g[1], dv, dt)] {
                    let V::Inst(i) = x else { panic!("a select") };
                    assert!(m.blocks[block].body[..at].contains(&i));
                    let Op::Select(c, a, b) = m.insts[i as usize].op else { panic!("a select") };
                    assert_eq!((c, a, b), (cond, yes[axis], no[axis]));
                }
                assert!(m.undef_value(g[2]));
            }
        }
        for (name, attr, params) in [("dx.op.unary.f32", Attr::ReadNone, 2), (GRAD, Attr::ReadOnly, 17)] {
            let f = &m.funcs[m.func_ids[name] as usize];
            assert_eq!(f.attr, Some(attr));
            let TypeDef::Func(_, p) = &m.types[f.ty.0 as usize] else { panic!() };
            assert_eq!(p.len(), params);
        }
        // Nothing calls it any more, and the validator refuses that.
        assert!(!m.func_ids.contains_key(SAMPLE));
        // A second look finds nothing left to do.
        assert!(!s.m.road_normal_gradients());
        validate(s.finish(), "rewritten");
    }

    #[test]
    fn other_shapes_keep_every_read_and_byte() {
        for shape in [
            Shape::ThreeChannels,
            Shape::MixedSelect,
            Shape::SwappedPair,
            Shape::OtherJoin,
            Shape::InJoin,
            Shape::Layers(3),
            Shape::Layers(5),
        ] {
            let Road { mut s, sites, .. } = road(shape);
            let before = s.m.write();
            assert!(!s.m.road_normal_gradients(), "{shape:?}");
            assert_eq!(s.m.write(), before, "{shape:?}");
            assert_eq!((count(&s.m, SAMPLE), count(&s.m, GRAD)), (sites.len(), 0));
            // The fixture itself is a valid program.
            validate(s.finish(), &format!("{shape:?}"));
        }
    }

    #[test]
    fn a_read_the_join_does_not_dominate_is_refused() {
        let Road { mut s, join, sites, .. } = road(Shape::Road);
        let Some(Term::CondBr(weight, ..)) = s.m.term(join) else { panic!() };
        // A way into the first layer around the join.
        let (entry, bypass) = (s.entry, s.m.new_block());
        let Some(Term::CondBr(steep, left, right)) = s.m.term(entry) else { panic!() };
        let around = s.m.new_block();
        s.m.terminate(entry, Term::CondBr(steep, left, bypass));
        s.m.terminate(bypass, Term::CondBr(steep, right, around));
        s.m.terminate(around, Term::Br(sites[0].0));
        assert!(matches!(s.m.term(join), Some(Term::CondBr(c, to, _)) if c == weight && to == sites[0].0));
        let insts = s.m.insts.len();
        assert!(!s.m.road_normal_gradients());
        assert_eq!(s.m.insts.len(), insts);
        assert_eq!((count(&s.m, SAMPLE), count(&s.m, GRAD)), (4, 0));
    }

    #[test]
    fn only_the_road_program_is_rewritten() {
        let _listed = by_hash::enter_road_normals(Some(vec![TEST_ROAD_HASH]));
        let finish = |hash| {
            let _hash = by_hash::enter_hash(hash);
            road(Shape::Road).s.finish()
        };
        let plain = finish(0);
        validate(plain.clone(), "plain");
        let rewritten = finish(TEST_ROAD_HASH);
        assert_ne!(rewritten, plain);
        assert_eq!(rewritten, finish(TEST_ROAD_HASH));
        validate(rewritten, "road");
        let near = (0..64).map(|bit| TEST_ROAD_HASH ^ 1 << bit);
        for hash in near.chain([TEST_ROAD_HASH.swap_bytes(), u64::MAX, 0x922e_1d0e_e1e1_9a85]) {
            assert_eq!(finish(hash), plain, "{hash:016x}");
        }
        // Without the list, even the listed hash keeps the plain translation.
        {
            let _none = by_hash::enter_road_normals(Some(vec![]));
            let _hash = by_hash::enter_hash(TEST_ROAD_HASH);
            assert_eq!(road(Shape::Road).s.finish(), plain);
        }

        // The gate stands after the passes, whichever of them run.
        for passes in [DEAD, DEAD | FOLD | REUSE, MODULE] {
            for (hash, reads) in [(TEST_ROAD_HASH, (0, 4)), (TEST_ROAD_HASH ^ 1, (4, 0))] {
                let _hash = by_hash::enter_hash(hash);
                let mut s = road(Shape::Road).s;
                s.m.optimise(passes);
                assert_eq!((count(&s.m, SAMPLE), count(&s.m, GRAD)), reads, "{passes} {hash:016x}");
            }
        }
    }

    #[test]
    fn the_rules_digest_marks_a_listed_road_program() {
        let container = {
            let mut part: Vec<u8> = [1u32, 8, 0, 40, 0, 1, 3, 0, 0xf, 0].iter().flat_map(|v| v.to_le_bytes()).collect();
            part.extend(b"SV_Position\0");
            let mut first = b"DXBC".to_vec();
            first.extend([0; 16]);
            for v in [1, 44 + part.len() as u32, 1, 36] {
                first.extend(v.to_le_bytes());
            }
            first.extend(b"OSG1");
            first.extend((part.len() as u32).to_le_bytes());
            first.extend(part);
            first
        };
        let c = crate::dxbc::Container::parse(&container).unwrap();
        let h = by_hash::hash(&c);
        let _none = by_hash::enter_road_normals(Some(vec![]));
        let plain = emit::rules_for(&container);
        let _listed = by_hash::enter_road_normals(Some(vec![h]));
        let listed = emit::rules_for(&container);
        assert_ne!(listed, plain);
        let other = h ^ 1;
        let _other = by_hash::enter_road_normals(Some(vec![other]));
        assert_eq!(emit::rules_for(&container), plain);
    }
}
