//! Follow the role the client opened, never a different role or an explicit
//! device. A Wine driver can report a new default, invalidate a client, or
//! stop consuming its buffer without returning an error (WinMac 9f4adbb9).
use super::{Event, Player, Queue, Target};
use std::time::{Duration, Instant};
use windows::Win32::Media::Audio::{AUDCLNT_E_DEVICE_INVALIDATED, AUDCLNT_E_RESOURCES_INVALIDATED};
use windows_core::{Error, HRESULT, Result};

const POLL: Duration = Duration::from_millis(750);
const STALL: Duration = Duration::from_millis(1500);

struct Watch {
    poll: Instant,
    progress: Instant,
    padding: usize,
    failures: u8,
}

impl Watch {
    fn new(now: Instant) -> Self {
        Self {
            poll: now,
            progress: now,
            padding: 0,
            failures: 0,
        }
    }

    fn due(&mut self, now: Instant) -> bool {
        if now.duration_since(self.poll) < POLL {
            return false;
        }
        self.poll = now;
        true
    }

    fn reset(&mut self, now: Instant) {
        self.progress = now;
        self.padding = 0;
    }

    /// Compare the padding *after* our previous writes with the padding
    /// *before* this batch. Refilling to the same level is progress.
    fn stalled(&mut self, now: Instant, before: usize, after: usize, started: bool) -> bool {
        if before < self.padding {
            self.progress = now;
            self.failures = 0;
        }
        if !started || before == 0 || self.padding == 0 {
            self.progress = now;
        }
        self.padding = after;
        now.duration_since(self.progress) >= STALL
    }

    fn recovery(&mut self, error: HRESULT) -> bool {
        if !matches!(
            error,
            AUDCLNT_E_DEVICE_INVALIDATED | AUDCLNT_E_RESOURCES_INVALIDATED
        ) || self.failures >= 2
        {
            return false;
        }
        self.failures += 1;
        true
    }
}

pub(super) struct Route {
    target: Target,
    player: Player,
    watch: Option<Watch>,
}

impl Route {
    pub fn open(target: Target) -> Result<Self> {
        let follow = target.follows_default(super::super::follow());
        let player = Player::open(&target.endpoint()?, follow)?;
        Ok(Self {
            target,
            player,
            watch: follow.then(|| Watch::new(Instant::now())),
        })
    }

    fn replace(&mut self, next: Player) {
        self.player = next;
        if let Some(watch) = &mut self.watch {
            watch.reset(Instant::now());
        }
    }

    fn poll(&mut self) {
        if !self.watch.as_mut().is_some_and(|w| w.due(Instant::now())) {
            return;
        }
        // A transient lookup or activation failure must not tear down a
        // working stream. Endpoint IDs are compared in memory only.
        if let Ok(device) = self.target.endpoint()
            && let Ok(id) = super::super::endpoint::identifier(&device)
            && let Some(current) = &self.player.id
            && id != *current
            && let Ok(next) = Player::open(&device, true)
        {
            self.replace(next);
            tracing::info!("Wine stereo default output changed");
        }
    }

    fn recover(&mut self, error: Error) -> Result<()> {
        if !self
            .watch
            .as_mut()
            .is_some_and(|w| w.recovery(error.code()))
        {
            return Err(error);
        }
        // Give Wine a short interval to publish the new endpoint. Keep
        // unsubmitted packets queued. Never spin on a broken driver.
        for delay in [0, 40, 120, 300] {
            if delay != 0 {
                std::thread::sleep(Duration::from_millis(delay));
            }
            if let Ok(next) = self.target.endpoint().and_then(|d| Player::open(&d, true)) {
                self.replace(next);
                tracing::info!("Wine stereo default output reopened");
                return Ok(());
            }
        }
        Err(error)
    }

    pub fn probe(&mut self) -> Result<()> {
        // Only the silent guest check requests this controlled failure.
        self.recover(AUDCLNT_E_DEVICE_INVALIDATED.into())
    }

    /// Only a synthetic stream waits here. It holds one requested event,
    /// so the real pump can empty and pause without receiving more blocks.
    pub fn probe_drain(
        &mut self,
        queue: &Queue,
        event: &Event,
        requested: &mut bool,
    ) -> Result<()> {
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(1200) {
            self.pump(queue, event, requested)?;
            if queue.lock().unwrap_or_else(|p| p.into_inner()).is_empty()
                && self.player.buffer.observe_gap()
            {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        Err(super::UNAVAILABLE.into())
    }

    pub fn refilled(&self) -> bool {
        self.player.buffer.restarted()
    }

    pub fn stop(&mut self) -> Result<()> {
        if let Some(watch) = &mut self.watch {
            watch.reset(Instant::now());
        }
        self.player.stop().or_else(|e| self.recover(e))
    }

    pub fn reset(&mut self) -> Result<()> {
        // SAFETY: the worker calls this only on a stopped client. A
        // replacement already has an empty buffer and is stopped.
        unsafe { self.player.client.Reset() }.or_else(|e| self.recover(e))
    }

    pub fn pump(&mut self, queue: &Queue, event: &Event, requested: &mut bool) -> Result<()> {
        self.poll();
        let (before, after) = match self.player.pump(queue, event, requested) {
            Ok(levels) => levels,
            Err(error) => {
                self.recover(error)?;
                self.player.pump(queue, event, requested)?
            }
        };
        if self
            .watch
            .as_mut()
            .is_some_and(|watch| watch.stalled(Instant::now(), before, after, self.player.started))
        {
            self.recover(AUDCLNT_E_DEVICE_INVALIDATED.into())?;
            self.player.pump(queue, event, requested)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_held_padding_but_not_steady_refills_or_idle_clients() {
        let mut now = Instant::now();
        let mut w = Watch::new(now);
        assert!(!w.due(now));
        assert!(w.due(now + POLL));
        assert!(!w.due(now + POLL));
        for _ in 0..8 {
            now += STALL;
            assert!(!w.stalled(now, 0, 512, false));
            assert!(!w.stalled(now, 512, 512, false));
            assert!(!w.stalled(now, 256, 1024, true));
            assert!(!w.stalled(now, 1024, 1024, true));
        }
        assert!(w.stalled(now + STALL, 1024, 1024, true));
        w.reset(now + STALL);
        assert!(!w.stalled(now + STALL * 3, 1024, 1024, true));
    }

    #[test]
    fn repeated_failures_are_bounded_until_the_device_consumes_frames() {
        let now = Instant::now();
        let mut w = Watch::new(now);
        assert!(!w.recovery(super::super::UNAVAILABLE));
        assert!(w.recovery(AUDCLNT_E_DEVICE_INVALIDATED));
        w.reset(now);
        assert!(w.recovery(AUDCLNT_E_RESOURCES_INVALIDATED));
        w.reset(now);
        assert!(!w.recovery(AUDCLNT_E_DEVICE_INVALIDATED));
        assert!(!w.stalled(now, 0, 1024, true));
        assert!(!w.recovery(AUDCLNT_E_DEVICE_INVALIDATED));
        assert!(!w.stalled(now, 512, 1024, true));
        assert!(w.recovery(AUDCLNT_E_DEVICE_INVALIDATED));
    }
}
