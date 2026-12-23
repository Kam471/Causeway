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
        let mut lost = false;
        for (index, queue) in self.queues.iter().enumerate() {
            let last = self.signalled[index].load(Ordering::Acquire);
            if !queue
                .missed(&self.device, last)
                .context("sample GPU progress")?
            {
                continue;
            }
            lost = true;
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
        if crate::d3dmetal::atomics::take_request(lost) {
            // Only these two queues run translated shaders. Take both
            // submission locks in the order used for queue replacement.
            // A frame can be interrupted without stopping the queue, so
            // a fresh drop report also requests this check (WinMac 9f4adbb9).
            let mut submitted = self.submitted.lock().unwrap_or_else(|e| e.into_inner());
            self.settle(&mut submitted, WHY_SYNC);
            let _order = QUEUE_ORDER.lock().unwrap_or_else(|e| e.into_inner());
            let confirmed = crate::d3dmetal::queue::confirm_pair(&self.device, &self.queues)
                .context("verify retirement before image lock recovery")?;
            // SAFETY: no new batch can enter. Confirmation requires
            // both queues to execute a fresh copy after all prior work.
            let released = unsafe { crate::d3dmetal::atomics::after_check(confirmed) };
            if !confirmed {
                tracing::warn!("D3DMetal: queue copy missing, image locks left untouched");
            } else if released != 0 {
                tracing::warn!(
                    released,
                    "D3DMetal: released abandoned image locks after both queues drained"
                );
            }
        }
        Ok(renew)
    }
}
