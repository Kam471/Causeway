//! Submit command-list groups and their fence signals under the host
//! submission lock. The active queue cannot change between either call.
use super::{Host, ID3D12CommandList, Ordering};

impl Host {
    /// Signals host queue `queue`'s fence behind what was sent to it: the
    /// value (`submitted` is the submission lock's).
    pub(super) fn signal(
        &self,
        submitted: &mut [u64; 2],
        queue: usize,
    ) -> windows::core::Result<u64> {
        submitted[queue] += 1;
        let value = submitted[queue];
        // SAFETY: our queue and its fence.
        unsafe {
            self.queues[queue]
                .current()
                .Signal(&self.fences[queue], value)
        }?;
        self.signalled[queue].store(value, Ordering::Release);
        Ok(value)
    }

    /// Sends a submission's `lists` to host queue `queue` and signals its
    /// fence behind them: the value. Counted as sent beside the other
    /// queue's work where that queue has work the card may still run that
    /// this one was not told to wait for (diagnostics).
    pub(super) fn send_lists(
        &self,
        submitted: &mut [u64; 2],
        queue: usize,
        lists: &[Option<ID3D12CommandList>],
        present: bool,
        cuts: &crate::d3dmetal::volume::Cuts,
        first: usize,
    ) -> windows::core::Result<u64> {
        // (None where every list of the submission was left out: then only
        // the signal is sent.)
        if !lists.is_empty() {
            crate::cardzones::sending(self, queue);
            if present && let Some(d) = self.display() {
                debug_assert_eq!(queue, crate::queues::GRAPHICS);
                d.plain(self.queues[queue].current(), lists)?;
            } else {
                // SAFETY: closed lists and our queue. One signal still
                // covers the entire group, including any earlier cuts.
                unsafe { cuts.execute(self.queues[queue].current(), first, lists) };
            }
        }
        #[cfg(feature = "diagnostics")]
        {
            let other = crate::queues::other(queue);
            let waited = self.waited.lock().unwrap_or_else(|e| e.into_inner())[queue];
            // SAFETY: a plain query.
            let done = unsafe { self.fences[other].GetCompletedValue() };
            crate::queues::sent(
                queue,
                self.signalled[other].load(Ordering::Acquire) > waited.max(done),
            );
        }
        #[cfg(not(feature = "diagnostics"))]
        crate::queues::sent(queue, false);
        self.signal(submitted, queue)
    }

    /// [`Host::send_lists`] in groups: `lists` up to each of `ends` (places
    /// in `lists`, rising, each below its length) go to the queue with the
    /// fence signalled behind them, then the rest as `send_lists` sends
    /// them. The fence values behind the groups that `ends` closes, in
    /// order, and the value behind the last. A group's signal is reached
    /// once the card has run everything sent to the queue up to it: the
    /// mark from which a bottom-of-pipe write at the end of its last list
    /// counts ([`late_met`]).
    pub(super) fn send_groups(
        &self,
        submitted: &mut [u64; 2],
        queue: usize,
        lists: &[Option<ID3D12CommandList>],
        ends: &[usize],
        present: bool,
        cuts: &crate::d3dmetal::volume::Cuts,
    ) -> windows::core::Result<(Vec<u64>, u64)> {
        let mut marks = Vec::with_capacity(ends.len());
        let mut start = 0;
        for &end in ends {
            crate::cardzones::sending(self, queue);
            // SAFETY: closed lists and our queue.
            unsafe { cuts.execute(self.queues[queue].current(), start, &lists[start..end]) };
            marks.push(self.signal(submitted, queue)?);
            crate::queues::marked(queue);
            start = end;
        }
        // The single presentation list is always last (after helper
        // lists), with no trailing copyback.
        let last = self.send_lists(submitted, queue, &lists[start..], present, cuts, start)?;
        Ok((marks, last))
    }
}
