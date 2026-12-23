//! Fed frame-heap CBV prelude snapshots and hair colour-table upload snapshots (VODKA 0.9.0-rc.4).
use super::*;

const SLAB: u64 = 1 << 16;
const MAX_KEPT_SLABS: usize = 2;

/// Fed frame-heap CBV snapshots for a list's prelude: private device-local
/// slabs, slots deduplicated per list, and the copies pending for the first
/// submission.
pub(super) struct PreludeSnapshots<R = ID3D12Resource> {
    slabs: Vec<(R, u64)>,
    active: usize,
    used: u64,
    /// Key: (shadow pointer, title address, copy bytes, zero-pad bytes).
    slots: FastMap<(usize, u64, u32, u32), (u32, u32)>,
    pending: FedSnapshots,
}

impl<R> Default for PreludeSnapshots<R> {
    fn default() -> Self {
        Self {
            slabs: Vec::new(),
            active: 0,
            used: 0,
            slots: FastMap::default(),
            pending: FedSnapshots::default(),
        }
    }
}

impl<R> PreludeSnapshots<R> {
    /// Reset per-list bookkeeping after every submission of the list has
    /// completed while keeping up to [`MAX_KEPT_SLABS`] private 64 KiB slabs
    /// for reuse starting back at slab 0.
    pub(super) fn reset(&mut self) {
        self.active = 0;
        self.used = 0;
        self.slots.clear();
        self.pending.sources.clear();
        self.pending.copies.clear();
        self.pending.destinations.clear();
        self.pending.zeros = None;
        if self.slabs.len() > MAX_KEPT_SLABS {
            self.slabs.truncate(MAX_KEPT_SLABS);
        }
    }

    /// Release all retained snapshot slabs when a list is parked/released.
    pub(super) fn release(&mut self) {
        self.reset();
        self.slabs.clear();
    }

    /// Pick an existing slab that fits `room` bytes: first the active slab,
    /// then the immediately following retained slab (resetting `used` to 0).
    /// Returns `None` when a fresh slab must be allocated.
    fn select_slab(&mut self, room: u64) -> Option<(usize, u64)> {
        if self.slabs.is_empty() {
            return None;
        }
        let idx = self.active.min(self.slabs.len() - 1);
        self.active = idx;
        if self.used.saturating_add(room) <= self.slabs[idx].1 {
            return Some((idx, self.used));
        }
        let next = idx + 1;
        if next < self.slabs.len() && room <= self.slabs[next].1 {
            self.active = next;
            self.used = 0;
            return Some((next, 0));
        }
        None
    }

    fn push_slab(&mut self, buffer: R, size: u64) {
        self.slabs.push((buffer, size));
        self.active = self.slabs.len() - 1;
        self.used = 0;
    }

    fn active_destinations(&self) -> Vec<R>
    where
        R: Clone,
    {
        if self.slabs.is_empty() {
            return Vec::new();
        }
        let end = self.active.min(self.slabs.len() - 1);
        self.slabs[..=end].iter().map(|(buffer, _)| buffer.clone()).collect()
    }
}

/// The copies one prelude records: from fed-heap card buffers into the
/// list's private snapshot slabs, zero-padding each slot's tail.
#[derive(Default)]
pub(super) struct FedSnapshots {
    pub(super) sources: Vec<std::sync::Arc<crate::shadow::Shadow>>,
    pub(super) copies: Vec<FedSnapshot>,
    pub(super) zeros: Option<&'static ID3D12Resource>,
    pub(super) destinations: Vec<ID3D12Resource>,
}

#[derive(Clone, Copy)]
pub(super) struct FedSnapshot {
    pub(super) src_offset: u64,
    pub(super) slab_idx: u32,
    pub(super) dst_offset: u32,
    pub(super) src_idx: u32,
    pub(super) copy_len: u32,
    pub(super) pad_len: u32,
}

impl HostList {
    /// Drain once. Repeated submissions keep the captured bytes in the
    /// same private slabs and no longer read these sources in the prelude.
    pub(super) fn take_fed_snapshots(&self, noted: &mut PreludeNotes) -> Option<FedSnapshots> {
        let (batch, slots) = {
            let mut c = self.prelude_snapshots.lock().unwrap_or_else(|e| e.into_inner());
            if c.pending.copies.is_empty() {
                return None;
            }
            let mut batch = std::mem::take(&mut c.pending);
            batch.destinations = c.active_destinations();
            let slots = std::mem::take(&mut c.slots);
            (batch, slots)
        };
        // Hold even non-static sources past the recording of the prelude.
        // Do this outside the session because hold_copy can take its lock.
        for source in &batch.sources {
            self.hold_copy(source);
        }
        for (&(shadow, address, len, _), _) in slots.iter() {
            if len != 0 {
                let from = address as usize;
                noted.snapshots.push((shadow, from, from.saturating_add(len as usize)));
            }
        }
        Some(batch)
    }

    /// Reserve a private slot now, then copy from the fed heap after its
    /// uploads and before this list's first execution. Only CPU-written
    /// ranges qualify: a same-list GPU producer needs the inline path.
    pub(crate) fn prelude_card_snapshot(
        &self,
        shadow: &std::sync::Arc<crate::shadow::Shadow>,
        address: u64,
        copy_len: u64,
        need: u64,
    ) -> Option<(ID3D12Resource, u64)> {
        if need == 0 || need > 65536 || copy_len > need || need - copy_len > 0x1_0000 {
            return None;
        }
        shadow.offset_in(address)?;
        let src_offset = shadow.buffer_offset(address);
        if shadow.left(address) < copy_len {
            return None;
        }
        let pad_len = need - copy_len;
        let zeros = if pad_len != 0 { Some(crate::shadow::zeros_buffer()?) } else { None };
        let room = need.next_multiple_of(256);
        let key = (std::sync::Arc::as_ptr(shadow) as usize, address, copy_len as u32, pad_len as u32);
        let mut fresh: Option<(ID3D12Resource, u64)> = None;
        loop {
            let mut c = self.prelude_snapshots.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(&(slab_idx, off)) = c.slots.get(&key) {
                let buffer = c.slabs.get(slab_idx as usize)?.0.clone();
                return Some((buffer, u64::from(off)));
            }
            let picked = match c.select_slab(room) {
                Some(slot) => slot,
                None => {
                    if let Some((buffer, size)) = fresh.take() {
                        c.push_slab(buffer, size);
                        c.select_slab(room)?
                    } else {
                        // Leave the lock before taking the host's or device's.
                        drop(c);
                        let host = host()?;
                        let buffer = crate::card_pool::buffer(&host.device, SLAB)
                            .or_else(|| host.uav_buffer(Pool::Bind, SLAB))?;
                        name(&buffer, || "fed CBV snapshots in a prelude".into());
                        fresh = Some((buffer, SLAB));
                        continue;
                    }
                }
            };
            let slab_idx = picked.0 as u32;
            let dst_offset = picked.1;
            let src_idx = if copy_len == 0 {
                0
            } else if let Some(i) = c.pending.sources.iter().position(|s| std::sync::Arc::ptr_eq(s, shadow)) {
                i
            } else {
                c.pending.sources.push(shadow.clone());
                c.pending.sources.len() - 1
            };
            if zeros.is_some() {
                c.pending.zeros = zeros;
            }
            c.pending.copies.push(FedSnapshot {
                src_offset,
                slab_idx,
                dst_offset: dst_offset as u32,
                src_idx: src_idx as u32,
                copy_len: copy_len as u32,
                pad_len: pad_len as u32,
            });
            let buffer = c.slabs[slab_idx as usize].0.clone();
            c.used += room;
            c.slots.insert(key, (slab_idx, dst_offset as u32));
            return Some((buffer, dst_offset));
        }
    }

    /// Snapshot an upload whose source the title may reuse before submission.
    pub(crate) fn fill_now(&self, dst: *mut u8, src: *const u8, len: usize) {
        fill_at_recording(dst, src, len);
    }

    /// Record a GPU producer in the fed heap without scheduling a mirror
    /// snapshot or copy-back (the fed heap keeps shader writes on the card).
    pub(crate) fn note_gpu_write(&self, address: usize, len: usize) {
        if len == 0 {
            return;
        }
        let end = address.saturating_add(len);
        let mut deferred = self.deferred();
        let ranges = &mut deferred.gpu_writes;
        let start = ranges.partition_point(|&(_, b)| b < address);
        let mut stop = start;
        let (mut from, mut to) = (address, end);
        while stop < ranges.len() && ranges[stop].0 <= to {
            from = from.min(ranges[stop].0);
            to = to.max(ranges[stop].1);
            stop += 1;
        }
        if start == stop {
            ranges.insert(start, (from, to));
        } else {
            ranges[start] = (from, to);
            ranges.drain(start + 1..stop);
        }
    }

    /// Whether a submission-time fill precedes a GPU write of this list to
    /// `[address, address + len)`.
    pub(crate) fn defers_gpu_write(&self, address: usize, len: usize) -> bool {
        if len == 0 {
            return false;
        }
        let end = address.saturating_add(len);
        let deferred = self.deferred();
        let ranges = &deferred.gpu_writes;
        let i = ranges.partition_point(|&(_, b)| b <= address);
        ranges.get(i).is_some_and(|&(a, b)| a < end && address < b)
    }
}

/// Use the same mapped read and diagnostics as a deferred footprint fill.
/// The list owns the upload memory, so this stays in the recording phase
/// and needs no title-memory write notification.
pub(crate) fn fill_at_recording(dst: *mut u8, src: *const u8, len: usize) {
    let src = crate::pieces::readable(src as u64, len as u64, crate::pieces::Reader::Fill) as *const u8;
    // Read as the step at submission reads it (`crate::safecopy::read`).
    let read = crate::safecopy::step();
    copy_mapped(dst, src, len, false);
    #[cfg(feature = "diagnostics")]
    crate::safecopy::count_step(StepFrom::FillFootprint, read.how(), len);
    drop(read);
}

#[test]
fn fill_at_recording_preserves_recorded_rows_after_source_reuse() {
    for len in [1, 31, 256, 4096, 8193] {
        let mut source = vec![0x35u8; len];
        let mut staging = vec![0xa5u8; len + 2];
        fill_at_recording(staging[1..].as_mut_ptr(), source.as_ptr(), len);
        source.fill(0x88);
        assert_eq!(staging[0], 0xa5);
        assert_eq!(staging[len + 1], 0xa5);
        assert!(staging[1..=len].iter().all(|&v| v == 0x35));
    }
}

#[test]
fn prelude_snapshots_reuses_multiple_slabs_without_growth_and_truncates_bursts() {
    let mut snap: PreludeSnapshots<u32> = PreludeSnapshots::default();
    let next_id = std::cell::Cell::new(1u32);
    let alloc = |s: &mut PreludeSnapshots<u32>, room: u64| -> (usize, u64) {
        if let Some(slot) = s.select_slab(room) {
            s.used += room;
            return slot;
        }
        let id = next_id.get();
        next_id.set(id + 1);
        s.push_slab(id, SLAB);
        let slot = s.select_slab(room).expect("fresh slab fits room");
        s.used += room;
        slot
    };

    // Frame 1: fill slab 0 and spill into slab 1.
    assert_eq!(alloc(&mut snap, 40_960), (0, 0));
    assert_eq!(alloc(&mut snap, 40_960), (1, 0));
    assert_eq!(snap.slabs.len(), 2);
    assert_eq!(snap.active, 1);
    assert_eq!(snap.active_destinations(), vec![1, 2]);

    // Reset keeps 2 slabs and resets active/used back to slab 0.
    snap.reset();
    assert_eq!(snap.slabs.len(), 2);
    assert_eq!(snap.active, 0);
    assert_eq!(snap.used, 0);

    // Frame 2: only uses slab 0 -> destinations only includes slab 0.
    assert_eq!(alloc(&mut snap, 256), (0, 0));
    assert_eq!(snap.active, 0);
    assert_eq!(snap.active_destinations(), vec![1]);
    assert_eq!(next_id.get(), 3, "no new allocation when slab 0 fits");

    // Frame 2 spills into slab 1 -> reuses existing slab 1 with zero allocs.
    assert_eq!(alloc(&mut snap, SLAB), (1, 0));
    assert_eq!(snap.active, 1);
    assert_eq!(snap.active_destinations(), vec![1, 2]);
    assert_eq!(next_id.get(), 3, "no new allocation when slab 1 is reused");

    // Repeated 2-slab cycles never leak/grow slabs.
    for _ in 0..10 {
        snap.reset();
        assert_eq!(alloc(&mut snap, SLAB), (0, 0));
        assert_eq!(alloc(&mut snap, SLAB), (1, 0));
        assert_eq!(snap.slabs.len(), 2);
        assert_eq!(next_id.get(), 3);
    }

    // Burst past MAX_KEPT_SLABS allocates extra slabs, then reset truncates back.
    snap.reset();
    for expected_idx in 0..5 {
        assert_eq!(alloc(&mut snap, SLAB), (expected_idx, 0));
    }
    assert_eq!(snap.slabs.len(), 5);
    assert_eq!(snap.active_destinations(), vec![1, 2, 3, 4, 5]);
    snap.reset();
    assert_eq!(snap.slabs.len(), MAX_KEPT_SLABS);
    assert_eq!(snap.active, 0);
    assert_eq!(snap.used, 0);
    assert_eq!(snap.active_destinations(), vec![1]);

    // Release drops every retained slab for idle/parked lists.
    snap.release();
    assert!(snap.slabs.is_empty());
    assert_eq!(snap.active, 0);
    assert_eq!(snap.used, 0);
    assert!(snap.active_destinations().is_empty());
}
