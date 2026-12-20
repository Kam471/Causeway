//! WinMac 9f4adbb9 observed lost descriptor writes on D3DMetal when a
//! bulk view heap fill overlaps ExecuteCommandLists on another thread.
//! Keep those API calls apart without draining a GPU queue. Use a gate
//! independent of the submission, paging and descriptor tracking locks.
//! Never acquire those locks or wait for a fence inside this gate.

use super::Backend;
use std::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};

#[cfg(windows)]
pub(crate) fn view_batches() -> &'static ViewBatches {
    static BATCHES: std::sync::OnceLock<ViewBatches> = std::sync::OnceLock::new();
    BATCHES.get_or_init(|| {
        let backend = super::backend();
        let enabled =
            backend == Backend::D3DMetal && crate::portswitch::env_on("LARP_METAL_VIEW_FILLS");
        ViewBatches::new(backend, enabled)
    })
}

pub(crate) struct ViewBatches(Option<RwLock<()>>);

impl ViewBatches {
    fn new(backend: Backend, enabled: bool) -> Self {
        Self((enabled && backend == Backend::D3DMetal).then(RwLock::default))
    }

    pub(crate) fn active(&self) -> bool {
        self.0.is_some()
    }

    /// Several host queues may submit simultaneously.
    pub(crate) fn submit(&self) -> Option<RwLockReadGuard<'_, ()>> {
        Some(self.0.as_ref()?.read().unwrap_or_else(|e| e.into_inner()))
    }

    /// Only the large shader-visible view heaps need protection. Ordinary
    /// descriptor writes and samplers stay on their existing paths.
    pub(crate) fn fill(&self, sampler: bool) -> Option<RwLockWriteGuard<'_, ()>> {
        if sampler {
            return None;
        }
        Some(self.0.as_ref()?.write().unwrap_or_else(|e| e.into_inner()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_selected_metal_view_heaps_are_exclusive() {
        for (backend, enabled) in [
            (Backend::Default, false),
            (Backend::Default, true),
            (Backend::D3DMetal, false),
        ] {
            let gate = ViewBatches::new(backend, enabled);
            assert!(!gate.active());
            assert!(gate.fill(false).is_none());
            assert!(gate.submit().is_none());
        }
        let gate = ViewBatches::new(Backend::D3DMetal, true);
        assert!(gate.active());
        assert!(gate.fill(true).is_none());
        let lock = gate.0.as_ref().unwrap();
        let read = gate.submit().unwrap();
        assert!(lock.try_read().is_ok());
        assert!(lock.try_write().is_err());
        drop(read);
        let write = gate.fill(false).unwrap();
        assert!(lock.try_read().is_err());
        drop(write);
        assert!(lock.try_read().is_ok());
    }

    #[test]
    fn queue_submissions_and_bulk_copies_cannot_overlap() {
        use std::sync::atomic::{AtomicI32, Ordering::SeqCst};
        let gate = ViewBatches::new(Backend::D3DMetal, true);
        let active = AtomicI32::new(0);
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    for _ in 0..128 {
                        let _guard = gate.submit().unwrap();
                        assert!(active.fetch_add(1, SeqCst) >= 0);
                        std::thread::yield_now();
                        assert!(active.fetch_sub(1, SeqCst) > 0);
                    }
                });
            }
            for _ in 0..2 {
                scope.spawn(|| {
                    for _ in 0..64 {
                        let _guard = gate.fill(false).unwrap();
                        assert_eq!(active.swap(-1, SeqCst), 0);
                        std::thread::yield_now();
                        assert_eq!(active.swap(0, SeqCst), -1);
                    }
                });
            }
        });
        assert_eq!(active.load(SeqCst), 0);
    }
}
