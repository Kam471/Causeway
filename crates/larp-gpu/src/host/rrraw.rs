//! Host helpers for the Beer RR raw-reflection chain, ported from LMB v0.8.1
//! and split out of `host.rs` to keep that file under the policy size limit.

use super::{Host, HostList};

/// The active adapter's vendor id and dedicated video memory in bytes (ported from LMB v0.8.1
/// for RT Ultra's adapter log).
pub fn adapter_info() -> Option<(u32, u64)> {
    let host = super::host()?;
    let adapter = host.adapter.as_ref()?;
    // SAFETY: a plain DXGI descriptor query on a live adapter.
    let desc = unsafe { adapter.GetDesc1() }.ok()?;
    Some((desc.VendorId, desc.DedicatedVideoMemory as u64))
}

/// A successful signal behind a set of host lists on their actual execution queue (ported from
/// LMB v0.8.1).
#[derive(Clone, Copy)]
pub(crate) struct QueueFence {
    pub(crate) queue: usize,
    pub(crate) value: u64,
}

impl QueueFence {
    pub(crate) fn reached(self, completed: impl FnOnce(usize) -> u64) -> bool {
        let done = completed(self.queue);
        // D3D12 reports UINT64_MAX on device removal.
        done != u64::MAX && done >= self.value
    }

    pub(crate) fn is_complete(self) -> bool {
        super::host().is_some_and(|host| {
            // SAFETY: a plain query of the queue's live fence.
            self.reached(|queue| unsafe { host.fences[queue].GetCompletedValue() })
        })
    }
}

/// The completed value of host queue `queue`'s fence (0 without a host).
pub(crate) fn capture_completed(queue: usize) -> u64 {
    super::host().map_or(0, |h| unsafe { h.fences[queue].GetCompletedValue() })
}

pub(crate) type AfterSignal = Box<dyn FnOnce(QueueFence) + Send>;

impl Host {
    /// Submits `runs` ahead and waits for their queue fence; the T4 test helper from LMB v0.8.1
    /// without this fork's absent T4 queue.
    #[cfg(test)]
    pub(crate) fn wait_for_t4_test(&self, runs: &[&HostList]) {
        use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
        use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
        let (submitted, sent) = self
            .submit(runs, true, false, crate::queues::GRAPHICS, [0; 2])
            .expect("T4 test submission");
        drop(submitted);
        // SAFETY: the test keeps its lists and all resources until this fence.
        unsafe {
            let event = CreateEventW(None, false, false, None).expect("T4 test event");
            self.fences[sent.queue]
                .SetEventOnCompletion(sent.fence, event)
                .expect("finish T4 test submission");
            let status = WaitForSingleObject(event, 10_000);
            let _ = CloseHandle(event);
            assert_eq!(status, WAIT_OBJECT_0);
            self.device.GetDeviceRemovedReason().expect("T4 test device stayed live");
        }
    }

}

impl HostList {
    /// Records a title barrier call's texture entries as LMB v0.8.1 does (`stated_all`), keeping
    /// this fork's three-field entry table (host copy, subresource range, layout).
    #[allow(dead_code)]
    pub(crate) fn stated_all(
        &self,
        copies: &[std::sync::Arc<crate::resource::HostTexture>],
        textures: &[crate::barriers::Texture],
        says: &[(usize, bool)],
        _refine: bool,
    ) -> usize {
        let count = textures.len().min(says.len());
        if count == 0 {
            return 0;
        }
        {
            let mut named = self.named.lock().unwrap_or_else(|e| e.into_inner());
            for &(at, written) in says.iter().take(count) {
                let copy = &copies[at];
                let n = named
                    .entry(std::sync::Arc::as_ptr(copy) as usize)
                    .or_insert_with(|| super::Named::of(copy));
                n.write |= written;
            }
        }
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let base_idx = entries.len();
        entries.reserve(count);
        for (texture, &(at, _)) in textures.iter().zip(says).take(count) {
            let stated = crate::barriers::stated_layout(texture.layout);
            if stated != crate::barriers::LAYOUT_KEEP
                && crate::barriers::subresource_in_range(copies[at].shape(), texture.sub, 0)
            {
                copies[at].note_recorded_layout0(stated);
            }
            entries.push((copies[at].clone(), texture.sub, stated));
        }
        base_idx
    }

    /// The host layout of flattened subresource `subresource` of `copy` at this point of the
    /// list's recording: the submitted layout with this list's own barrier entries covering
    /// `subresource` applied in order (ported from LMB v0.8.1).
    pub(crate) fn layout_of_now(
        &self,
        copy: &std::sync::Arc<crate::resource::HostTexture>,
        subresource: u32,
    ) -> Option<u32> {
        self.layout_from(copy, subresource, None)
    }

    pub(crate) fn layout_now(&self, copy: &std::sync::Arc<crate::resource::HostTexture>) -> Option<u32> {
        if copy.shape() != [1, 1, 1] {
            return None;
        }
        self.layout_of_now(copy, 0)
    }

    pub(crate) fn layout_from(
        &self,
        copy: &std::sync::Arc<crate::resource::HostTexture>,
        subresource: u32,
        prefix: Option<u32>,
    ) -> Option<u32> {
        let initial = prefix.or_else(|| copy.layout_of(subresource))?;
        let shape = copy.shape();
        let entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let relevant = entries.iter().filter_map(|(held, sub, stated)| {
            std::sync::Arc::ptr_eq(held, copy).then_some((*sub, *stated))
        });
        crate::barriers::resolve_subresource_layout(shape, initial, relevant, subresource)
    }

    /// A concrete subresource-0 layout from this recording or its ordered submission prefix.
    /// A pooled copy needs a local transition (ported from LMB v0.8.1).
    pub(crate) fn ordered_layout0(
        &self,
        copy: &std::sync::Arc<crate::resource::HostTexture>,
        prefix: Option<u32>,
    ) -> Option<u32> {
        use crate::barriers::LAYOUT_KEEP;
        let initial = if copy.pooled() { LAYOUT_KEEP } else { prefix.unwrap_or(LAYOUT_KEEP) };
        self.layout_from(copy, 0, Some(initial)).filter(|&layout| layout != LAYOUT_KEEP)
    }

    /// Overlay the layouts left by this closed predecessor in the same submission (ported from
    /// LMB v0.8.1).
    #[allow(dead_code)]
    pub(crate) fn raw_surface_prefix_layouts(&self, views: &mut crate::rrraw::guides::surfaces::PrefixLayouts) {
        let entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        for (copy, sub, layout) in entries.iter() {
            if *layout == crate::barriers::LAYOUT_KEEP
                || !crate::barriers::subresource_in_range(copy.shape(), *sub, 0)
            {
                continue;
            }
            for (view, prior) in views.iter_mut() {
                if std::sync::Arc::ptr_eq(view, copy) {
                    *prior = Some(*layout);
                }
            }
        }
    }

    /// Like [`HostList::layout_of_now`], but for unpooled DLSS-RR guide targets: if this list
    /// has no barrier entry for `copy` yet and its submitted layout is still
    /// `LAYOUT_UNDEFINED`, observes the latest non-undefined subresource-0 layout recorded across
    /// open lists (ported from LMB v0.8.1).
    pub(crate) fn guide_layout_of_now(
        &self,
        copy: &std::sync::Arc<crate::resource::HostTexture>,
        subresource: u32,
    ) -> Option<u32> {
        let initial = copy.layout_of(subresource)?;
        let shape = copy.shape();
        let entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let mut has_own = false;
        let relevant = entries.iter().filter_map(|(held, sub, stated)| {
            if std::sync::Arc::ptr_eq(held, copy) {
                has_own = true;
                Some((*sub, *stated))
            } else {
                None
            }
        });
        let resolved = crate::barriers::resolve_subresource_layout(shape, initial, relevant, subresource)?;
        if subresource == 0
            && !has_own
            && !copy.pooled()
            && resolved == crate::barriers::LAYOUT_UNDEFINED
        {
            let recorded = copy.recorded_layout0();
            if recorded != crate::barriers::LAYOUT_UNDEFINED {
                return Some(recorded);
            }
        }
        Some(resolved)
    }

    /// Marks that a command on the list does work, so the list is not skipped as untouched
    /// (ported from LMB v0.8.1).
    #[inline]
    pub(crate) fn mark_work(&self) {
        self.has_gpu_work.store(true, std::sync::atomic::Ordering::Relaxed);
    }

    /// Registers work to run once the list's submission's queue fence signals (ported from LMB
    /// v0.8.1).
    pub(crate) fn after_signal(&self, work: impl FnOnce(QueueFence) + Send + 'static) {
        self.deferred().after_signal.push(Box::new(work));
    }

    pub(super) fn take_after_signal(&self, work: &mut Vec<AfterSignal>) {
        work.append(&mut self.deferred().after_signal);
    }

}