//! The presenter owns the swap chain throughout this check. Never change
//! queues in a landing worker or from inside a partially submitted batch.
use super::{Host, QUEUE_ORDER, WHY_SYNC, settle_now};
use anyhow::{Context, Result, ensure};
use std::sync::atomic::Ordering;

impl Host {
    /// True if the swap chain was created on the stopped queue and must
    /// be recreated. A healthy frame never waits for the test copy.
    pub(super) fn check_queues(&self) -> Result<bool> {
        let mut renew = false;
        for (index, queue) in self.queues.iter().enumerate() {
            let last = self.signalled[index].load(Ordering::Acquire);
            if !queue
                .missed(&self.device, last)
                .context("sample GPU progress")?
            {
                continue;
            }
            tracing::warn!(
                index,
                "D3DMetal: fence passed without the queue copy, checking again in isolation"
            );

            // As for ResizeBuffers, retire submitted frames and release
            // references that the presentation helpers may still own.
            settle_now(WHY_SYNC);
            ensure!(
                crate::dlssfg::before_resize() && self.display().is_none_or(|d| d.drain()),
                "presentation work did not drain before checking the queue"
            );
            crate::framewarp::before_resize();

            // A submission, including tile updates and its fence signal,
            // must stay on one queue. Settle before locking QUEUE_ORDER
            // since a landing thread may need it to finish its fetch.
            let mut submitted = self.submitted.lock().unwrap_or_else(|e| e.into_inner());
            self.settle(&mut submitted, WHY_SYNC);
            let _order = QUEUE_ORDER.lock().unwrap_or_else(|e| e.into_inner());
            if queue
                .recover(&self.device)
                .context("verify GPU command queue")?
            {
                tracing::warn!(
                    index,
                    "D3DMetal: replaced a stopped queue, previously lost work cannot be recovered"
                );
                renew |= index == crate::queues::GRAPHICS && !self.separate_display();
            } else {
                tracing::warn!(
                    index,
                    "D3DMetal: isolated copy succeeded, keeping the queue"
                );
            }
        }
        Ok(renew)
    }
}
