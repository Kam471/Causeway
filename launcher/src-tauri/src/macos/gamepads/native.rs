//! GameController is linked only by the Mac launcher. Keep all ObjC
//! objects on the sampling thread and bound temporary object lifetimes
//! to one iteration of the poll loop.
mod motors;
use super::super::feedback::Pipe;
use super::Slots;
use larp_core::apple_pad::{Pad, Pads};
use objc2::rc::{Retained, autoreleasepool};
use objc2_game_controller::{GCController, GCExtendedGamepad};

pub(super) fn counts() -> (usize, usize) {
    autoreleasepool(|_| {
        // SAFETY: selectors are available on our minimum macOS version.
        // The immutable array retains its contents for this iteration.
        unsafe {
            let all = GCController::controllers();
            let mut pads = 0;
            let mut capable = 0;
            for index in 0..all.count() {
                let live = all.objectAtIndex(index);
                if live.extendedGamepad().is_some() {
                    pads += 1;
                    capable += usize::from(live.haptics().is_some());
                }
            }
            (pads, capable)
        }
    })
}

pub(super) struct Monitor {
    previous: bool,
    slots: Slots,
    motors: Option<motors::Output>,
}

impl Monitor {
    pub fn new(feedback: Option<Pipe>) -> Self {
        // SAFETY: the launcher owns this process-wide setting for one
        // explicit Play session. The frontmost app is normally Wine.
        let previous = unsafe {
            let previous = GCController::shouldMonitorBackgroundEvents();
            GCController::setShouldMonitorBackgroundEvents(true);
            previous
        };
        Self {
            previous,
            slots: Slots::default(),
            motors: feedback.and_then(motors::Output::new),
        }
    }

    pub fn sample(&mut self, sequence: u64) -> Pads {
        let pads = sample(&mut self.slots);
        if let Some(motors) = &mut self.motors
            && motors.update(sequence, self.slots.0).is_err()
        {
            self.motors = None;
        }
        pads
    }
}

pub(super) fn sample(slots: &mut Slots) -> Pads {
    let inputs = autoreleasepool(|_| {
        // SAFETY: retain controllers for this iteration. Read axes and
        // buttons from a single captured snapshot. A connecting or
        // non-extended device can have no usable profile.
        unsafe {
            let all = GCController::controllers();
            let mut inputs = Vec::with_capacity(all.count());
            for index in 0..all.count() {
                let live = all.objectAtIndex(index);
                let id = Retained::as_ptr(&live) as usize;
                if let Some(pad) = live.capture().extendedGamepad() {
                    inputs.push((id, read(&pad)));
                }
            }
            inputs
        }
    });
    slots.assign(&inputs)
}

impl Drop for Monitor {
    fn drop(&mut self) {
        // SAFETY: restore the previous value before the next session.
        unsafe { GCController::setShouldMonitorBackgroundEvents(self.previous) }
    }
}

fn read(pad: &GCExtendedGamepad) -> Pad {
    // SAFETY: all required controls belong to a GCExtendedGamepad.
    // Options and stick clicks are optional on earlier controllers.
    unsafe {
        let dpad = pad.dpad();
        let left = pad.leftThumbstick();
        let right = pad.rightThumbstick();
        Pad::extended(
            [
                dpad.up().isPressed(),
                dpad.down().isPressed(),
                dpad.left().isPressed(),
                dpad.right().isPressed(),
                pad.buttonMenu().isPressed(),
                pad.buttonOptions().is_some_and(|b| b.isPressed()),
                pad.leftThumbstickButton().is_some_and(|b| b.isPressed()),
                pad.rightThumbstickButton().is_some_and(|b| b.isPressed()),
                pad.leftShoulder().isPressed(),
                pad.rightShoulder().isPressed(),
                pad.buttonA().isPressed(),
                pad.buttonB().isPressed(),
                pad.buttonX().isPressed(),
                pad.buttonY().isPressed(),
            ],
            [pad.leftTrigger().value(), pad.rightTrigger().value()],
            [
                left.xAxis().value(),
                left.yAxis().value(),
                right.xAxis().value(),
                right.yAxis().value(),
            ],
        )
    }
}

/// A writable framework snapshot does not inject system input. Exercise
/// the Apple selectors and position map even when no controller is paired.
pub(super) fn check() -> anyhow::Result<()> {
    motors::check_pattern()?;
    autoreleasepool(|_| {
        // SAFETY: this controller is a new, private extended snapshot.
        // Mutable element properties are available on snapshots only.
        let (observed, click) = unsafe {
            let controller = GCController::controllerWithExtendedGamepad();
            anyhow::ensure!(controller.isSnapshot(), "Expected a controller snapshot.");
            let profile = controller
                .extendedGamepad()
                .ok_or_else(|| anyhow::anyhow!("No extended controller profile."))?;
            profile.dpad().setValueForXAxis_yAxis(1.0, 0.0);
            profile.buttonA().setValue(1.0);
            profile.buttonY().setValue(1.0);
            profile.rightShoulder().setValue(1.0);
            profile.leftTrigger().setValue(1.0);
            profile.leftThumbstick().setValueForXAxis_yAxis(-1.0, 0.0);
            profile.rightThumbstick().setValueForXAxis_yAxis(0.0, 1.0);
            let click = profile.leftThumbstickButton();
            if let Some(button) = &click {
                button.setValue(1.0);
            }
            (read(&profile), click.is_some())
        };
        anyhow::ensure!(
            observed.buttons == (0x9208 | if click { 0x40 } else { 0 })
                && observed.axes == [i16::MIN, 0, 0, i16::MAX]
                && observed.triggers == [255, 0],
            "Unexpected extended gamepad snapshot."
        );
        Ok(())
    })
}
