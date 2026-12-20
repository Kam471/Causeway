//! A viewer selection is a slot and a revision, never a controller ID.
//! Revalidate after starting the engine, which can take several polls.
use super::{Pad, Pads, SLOTS, Slots};
#[cfg(target_os = "macos")]
use std::sync::Mutex;
use std::time::{Duration, Instant};

const FRESH: Duration = Duration::from_millis(500);
const COOLDOWN: Duration = Duration::from_secs(1);

#[derive(Debug, serde::Serialize)]
pub(crate) struct Sample {
    buttons: u16,
    triggers: [u8; 2],
    axes: [i16; 4],
    haptics: bool,
    revision: u32,
}

#[derive(Default)]
struct Viewer {
    slots: Slots,
    revisions: [u32; SLOTS],
    capable: [bool; SLOTS],
    observed: Option<Instant>,
    requested: Option<Instant>,
}

#[derive(Clone, Copy)]
struct Request {
    slot: usize,
    revision: u32,
    id: usize,
    when: Instant,
}

impl Viewer {
    fn update(
        &mut self,
        now: Instant,
        inputs: &[(usize, Pad)],
        haptics: &[usize],
    ) -> [Option<Sample>; SLOTS] {
        let previous = self.slots.0;
        let readings: Pads = self.slots.assign(inputs);
        self.observed = Some(now);
        std::array::from_fn(|slot| {
            let current = self.slots.0[slot];
            if previous[slot] != current {
                self.revisions[slot] = self.revisions[slot].wrapping_add(1);
            }
            self.capable[slot] = current.is_some_and(|id| haptics.contains(&id));
            readings[slot].map(|pad| Sample {
                buttons: pad.buttons,
                triggers: pad.triggers,
                axes: pad.axes,
                haptics: self.capable[slot],
                revision: self.revisions[slot],
            })
        })
    }

    fn close(&mut self) {
        self.slots = Slots::default();
        self.observed = None;
    }

    fn selection(&self, slot: usize, revision: u32, now: Instant) -> Option<usize> {
        if slot >= SLOTS
            || self.revisions[slot] != revision
            || !self.capable[slot]
            || now.saturating_duration_since(self.observed?) >= FRESH
        {
            return None;
        }
        self.slots.0[slot]
    }

    fn reserve(&mut self, slot: usize, revision: u32, now: Instant) -> Option<Request> {
        let id = self.selection(slot, revision, now)?;
        if self
            .requested
            .is_some_and(|last| now.saturating_duration_since(last) < COOLDOWN)
        {
            return None;
        }
        self.requested = Some(now);
        Some(Request {
            slot,
            revision,
            id,
            when: now,
        })
    }

    fn current(&self, request: Request, now: Instant) -> bool {
        self.requested == Some(request.when)
            && now.saturating_duration_since(request.when) < COOLDOWN
            && self.selection(request.slot, request.revision, now) == Some(request.id)
    }
}

#[cfg(target_os = "macos")]
fn view() -> std::sync::MutexGuard<'static, Viewer> {
    static VIEW: std::sync::LazyLock<Mutex<Viewer>> = std::sync::LazyLock::new(Default::default);
    VIEW.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(target_os = "macos")]
pub(crate) fn preview() -> [Option<Sample>; SLOTS] {
    let mut capable = Vec::new();
    let inputs = super::native::read_all(Some(&mut capable));
    view().update(Instant::now(), &inputs, &capable)
}

#[cfg(target_os = "macos")]
pub(crate) fn close() {
    view().close()
}

#[cfg(target_os = "macos")]
pub(crate) fn pulse(slot: usize, revision: u32, focused: impl Fn() -> bool) -> bool {
    if !focused() {
        return false;
    }
    let Some(request) = view().reserve(slot, revision, Instant::now()) else {
        return false;
    };
    super::native::pulse(request.id, || {
        focused() && view().current(request, Instant::now())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pulse_needs_a_current_capable_selection_and_expires_while_starting() {
        let mut viewer = Viewer::default();
        let now = Instant::now();
        let inputs = [(20, Pad::default()), (22, Pad::default())];
        let pads = viewer.update(now, &inputs, &[22]);
        let first = pads[0].as_ref().unwrap();
        let next = pads[1].as_ref().unwrap();
        assert!(!first.haptics && next.haptics);
        assert!(viewer.reserve(0, first.revision, now).is_none());
        assert!(viewer.reserve(SLOTS, next.revision, now).is_none());
        assert!(viewer.reserve(1, next.revision, now + FRESH).is_none());
        let request = viewer.reserve(1, next.revision, now).unwrap();
        assert_eq!(request.id, 22);
        assert!(viewer.current(request, now));
        assert!(!viewer.current(request, now + FRESH));
        let later = now + COOLDOWN;
        viewer.update(later, &inputs, &[22]);
        assert!(!viewer.current(request, later));
        assert!(viewer.reserve(1, next.revision, later).is_some());
    }

    #[test]
    fn disconnect_replacement_and_closing_revoke_outstanding_pulses() {
        let mut viewer = Viewer::default();
        let now = Instant::now();
        let pad = Pad::default();
        let before = viewer.update(now, &[(40, pad), (90, pad)], &[40, 90]);
        let rev = before[0].as_ref().unwrap().revision;
        let request = viewer.reserve(0, rev, now).unwrap();
        viewer.update(now, &[(90, pad), (40, pad)], &[40, 90]);
        assert!(viewer.current(request, now));
        viewer.update(now, &[(90, pad)], &[90]);
        let after = viewer.update(now, &[(60, pad), (90, pad)], &[60, 90]);
        let new_rev = after[0].as_ref().unwrap().revision;
        assert_ne!(new_rev, rev);
        assert!(!viewer.current(request, now));
        assert!(viewer.reserve(0, new_rev, now).is_none());
        let later = now + COOLDOWN;
        viewer.update(later, &[(60, pad)], &[60]);
        assert!(viewer.reserve(0, rev, later).is_none());
        let second = viewer.reserve(0, new_rev, later).unwrap();
        viewer.close();
        assert!(!viewer.current(second, later));
        viewer.update(later, &[(60, pad)], &[60]);
        assert!(!viewer.current(second, later));
    }
}
