//! Per-thread scratch vector reuse for `rt::record_jobs` (`LARP_RT_RECORD_SCRATCH`,
//! on by default; `0` disables).
//!
//! Lifetimes: every vector is cleared (in reverse declaration order, matching local
//! drop order) before being returned to TLS so no `ID3D12Resource`, `Arc<Holds>`,
//! `Arc<Range>`, or `Arc<Span>` lives past the call. The TLS slot is only borrowed
//! during `take()` and `give()`, so re-entrant calls on the same thread cleanly
//! allocate fresh lists without panicking.
//!
//! Ported from LMB v0.8.1 (`crates/larp-gpu/src/rt/scratch.rs`).

use std::cell::RefCell;
use std::sync::{Arc, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;

use super::{Holds, Range, Span};

/// Whether `LARP_RT_RECORD_SCRATCH` is enabled (on by default; `0`/`off`/`false`/`no` disables).
pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        !std::env::var("LARP_RT_RECORD_SCRATCH")
            .is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
    })
}

/// An instance table of `record_jobs` (job index, out buffer, holds, ranges).
pub(super) type Table = (usize, ID3D12Resource, Arc<Holds>, Arc<Vec<Arc<Range>>>);
/// A build of `record_jobs` (description, job index, compacted size qword slot).
pub(super) type Desc = (D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC, usize, Option<u32>);
/// Per-build scratch location, scratch byte size, and result byte size.
pub(super) type BuildMem = (Result<u64, u64>, u64, u64);
/// A top level built (dest, buffer, address, span, holds).
pub(super) type Top = (u64, ID3D12Resource, u64, Option<Arc<Span>>, Option<Arc<Holds>>);

/// `record_jobs`' reusable lists.
#[derive(Default)]
pub(super) struct Lists {
    pub(super) written: Vec<ID3D12Resource>,
    pub(super) tables: Vec<Table>,
    pub(super) barriers: Vec<D3D12_RESOURCE_BARRIER>,
    pub(super) descs: Vec<Desc>,
    pub(super) scratch_at: Vec<BuildMem>,
    pub(super) writes: Vec<(usize, Arc<Range>)>,
    pub(super) tops: Vec<Top>,
    pub(super) active_scratch: Vec<(u64, u64)>,
    pub(super) active_dest: Vec<(u64, u64)>,
}

thread_local! {
    static KEPT: RefCell<Lists> = RefCell::new(Lists::default());
}

/// Takes this thread's cached lists from its last call (or fresh ones if off / re-entrant).
pub(super) fn take() -> Lists {
    if !on() {
        return Lists::default();
    }
    KEPT.try_with(|k| k.try_borrow_mut().map(|mut g| std::mem::take(&mut *g)).unwrap_or_default())
        .unwrap_or_default()
}

impl Lists {
    /// Clears all lists in reverse declaration order so no GPU resources or `Arc`s
    /// outlive the call, then returns their heap allocations to TLS.
    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    pub(super) fn give(
        mut self,
        written: Vec<ID3D12Resource>,
        tables: Vec<Table>,
        barriers: Vec<D3D12_RESOURCE_BARRIER>,
        descs: Vec<Desc>,
        scratch_at: Vec<BuildMem>,
        writes: Vec<(usize, Arc<Range>)>,
        tops: Vec<Top>,
        active_scratch: Vec<(u64, u64)>,
        active_dest: Vec<(u64, u64)>,
    ) {
        (self.written, self.tables, self.barriers, self.descs) = (written, tables, barriers, descs);
        (self.scratch_at, self.writes, self.tops) = (scratch_at, writes, tops);
        (self.active_scratch, self.active_dest) = (active_scratch, active_dest);
        self.clear_all();
        if on() {
            let _ = KEPT.try_with(|k| {
                if let Ok(mut g) = k.try_borrow_mut() {
                    *g = self;
                }
            });
        }
    }

    fn clear_all(&mut self) {
        self.active_dest.clear();
        self.active_scratch.clear();
        self.tops.clear();
        self.writes.clear();
        self.scratch_at.clear();
        self.descs.clear();
        self.barriers.clear();
        self.tables.clear();
        self.written.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_clear_all_and_preserve_capacity() {
        let mut lists = Lists::default();
        lists.active_scratch.push((0x1000, 0x2000));
        lists.active_dest.push((0x3000, 0x4000));
        lists.scratch_at.push((Ok(0x5000), 256, 512));
        let cap_s = lists.active_scratch.capacity();
        let cap_d = lists.active_dest.capacity();
        let cap_m = lists.scratch_at.capacity();
        lists.clear_all();
        assert!(lists.active_scratch.is_empty());
        assert!(lists.active_dest.is_empty());
        assert!(lists.scratch_at.is_empty());
        assert!(lists.active_scratch.capacity() >= cap_s);
        assert!(lists.active_dest.capacity() >= cap_d);
        assert!(lists.scratch_at.capacity() >= cap_m);
    }

    #[test]
    fn take_and_give_roundtrip_and_reentrancy_safe() {
        let mut first = take();
        first.active_scratch.reserve(16);
        first.active_scratch.push((1, 2));
        let cap = first.active_scratch.capacity();
        // A nested take while `first` is out cleanly allocates fresh lists.
        let nested = take();
        assert!(nested.active_scratch.is_empty());
        let active_scratch = std::mem::take(&mut first.active_scratch);
        first.give(
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            active_scratch,
            Vec::new(),
        );
        let reused = take();
        assert!(reused.active_scratch.is_empty());
        if on() {
            assert!(reused.active_scratch.capacity() >= cap);
        }
    }
}
