//! All Core Haptics objects stay on the motor worker. Starting an engine
//! can take longer than a controller poll. Keep that off the input path.
//! Never schedule an infinite effect, even if the launcher goes away.
use super::super::super::feedback::{Demand, History, Ids, Pipe, channels};
use larp_core::apple_pad::SLOTS;
use objc2::{
    AnyThread, msg_send,
    rc::{Retained, autoreleasepool},
    runtime::ProtocolObject,
};
use objc2_core_haptics::*;
use objc2_foundation::NSArray;
use objc2_game_controller::{
    GCController, GCDeviceHaptics, GCHapticsLocality, GCHapticsLocalityDefault,
    GCHapticsLocalityLeftHandle, GCHapticsLocalityRightHandle,
};
use std::io;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::{self, RecvTimeoutError, SyncSender},
};
use std::time::{Duration, Instant};

pub(super) struct Output {
    pipe: Pipe,
    history: History,
    send: SyncSender<Demand>,
    stopped: Arc<AtomicBool>,
    last: Ids,
}

impl Output {
    pub fn new(pipe: Pipe) -> Option<Self> {
        let (send, receive) = mpsc::sync_channel(8);
        let stopped = Arc::new(AtomicBool::new(false));
        let cancel = stopped.clone();
        std::thread::Builder::new()
            .name("Mac controller motors".into())
            .spawn(move || {
                let mut devices = Vec::new();
                loop {
                    let request = match receive.recv_timeout(Duration::from_millis(20)) {
                        Ok(first) => Some(receive.try_iter().take(8).last().unwrap_or(first)),
                        Err(RecvTimeoutError::Timeout) => None,
                        Err(RecvTimeoutError::Disconnected) => break,
                    };
                    if cancel.load(Ordering::Acquire) {
                        break;
                    }
                    autoreleasepool(|_| apply(&mut devices, request, &cancel));
                }
                autoreleasepool(|_| drop(devices));
            })
            .ok()?;
        Some(Self {
            pipe,
            history: History::default(),
            send,
            stopped,
            last: [None; SLOTS],
        })
    }

    pub fn update(&mut self, sequence: u64, ids: Ids) -> io::Result<()> {
        let now = Instant::now();
        self.history.sample(sequence, now, ids);
        if self.last != ids {
            self.last = ids;
            let _ = self.send.try_send(Demand {
                ids,
                levels: [0; 2],
                expires: now,
            });
        }
        if let Some(reply) = self.pipe.latest()?
            && reply.sequence < sequence
            && let Some(demand) = self.history.resolve(now, reply)
        {
            let _ = self.send.try_send(demand);
        }
        Ok(())
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
    }
}

/// Construct a pattern without starting an engine or accessing a gamepad.
pub(super) fn check_pattern() -> anyhow::Result<()> {
    autoreleasepool(|_| {
        anyhow::ensure!(
            pattern(1, 0.5).is_some(),
            "Cannot construct a Core Haptics pattern."
        );
        Ok(())
    })
}

const DURATION: f64 = 0.075;

fn pattern(level: u16, sharpness: f32) -> Option<Retained<CHHapticPattern>> {
    // SAFETY: Core Haptics is available at our macOS minimum. Values lie
    // in the supported [0,1] range. The pattern contains no audio events.
    unsafe {
        let parameters = NSArray::from_retained_slice(&[
            CHHapticEventParameter::initWithParameterID_value(
                CHHapticEventParameter::alloc(),
                CHHapticEventParameterIDHapticIntensity,
                f32::from(level) / f32::from(u16::MAX),
            ),
            CHHapticEventParameter::initWithParameterID_value(
                CHHapticEventParameter::alloc(),
                CHHapticEventParameterIDHapticSharpness,
                sharpness,
            ),
        ]);
        let event = CHHapticEvent::initWithEventType_parameters_relativeTime_duration(
            CHHapticEvent::alloc(),
            CHHapticEventTypeHapticContinuous,
            &parameters,
            0.0,
            DURATION,
        );
        let events = NSArray::from_retained_slice(&[event]);
        CHHapticPattern::initWithEvents_parameters_error(
            CHHapticPattern::alloc(),
            &events,
            &NSArray::from_slice(&[]),
        )
        .ok()
    }
}

struct Motor {
    engine: Retained<CHHapticEngine>,
    player: Option<Retained<ProtocolObject<dyn CHHapticPatternPlayer>>>,
    last: Option<(Instant, u16)>,
}

impl Motor {
    fn new(owner: &GCDeviceHaptics, locality: &GCHapticsLocality) -> Option<Self> {
        // SAFETY: GCDeviceHaptics exposes this method on macOS 11+ but the
        // generated 0.3.2 bridge only declares it on iOS, tvOS and visionOS.
        // Its result is a nullable, autoreleased CHHapticEngine.
        unsafe {
            let engine: Option<Retained<CHHapticEngine>> =
                msg_send![owner, createEngineWithLocality: locality];
            let engine = engine?;
            engine.setPlaysHapticsOnly(true);
            engine.startAndReturnError().ok()?;
            Some(Self {
                engine,
                player: None,
                last: None,
            })
        }
    }

    fn stop(&mut self) {
        if let Some(player) = self.player.take() {
            // SAFETY: owned player, same worker and engine that started it.
            let _ = unsafe { player.stopAtTime_error(CHHapticTimeImmediate) };
        }
        self.last = None;
    }

    fn update(
        &mut self,
        (level, sharpness): (u16, f32),
        expires: Instant,
        stopped: &AtomicBool,
    ) -> Option<()> {
        if level == 0 {
            self.stop();
            return Some(());
        }
        // Avoid restarting a nearly identical effect on each input poll.
        if let Some((last, strength)) = self.last
            && last.elapsed()
                < Duration::from_millis(if strength.abs_diff(level) < 4096 {
                    55
                } else {
                    16
                })
        {
            return Some(());
        }
        let pattern = pattern(level, sharpness)?;
        // SAFETY: the validated pattern and engine are owned by this thread.
        let player = unsafe { self.engine.createPlayerWithPattern_error(&pattern) }.ok()?;
        self.stop();
        if stopped.load(Ordering::Acquire) || Instant::now() >= expires {
            return Some(());
        }
        // SAFETY: one finite continuous event, starting immediately.
        unsafe { player.startAtTime_error(CHHapticTimeImmediate) }.ok()?;
        self.player = Some(player);
        self.last = Some((Instant::now(), level));
        Some(())
    }
}

impl Drop for Motor {
    fn drop(&mut self) {
        self.stop();
        // SAFETY: null requests no completion callback.
        unsafe { self.engine.stopWithCompletionHandler(std::ptr::null_mut()) };
    }
}

struct Device {
    // Keep the original controller alive as long as its engine.
    pad: Retained<GCController>,
    handles: Vec<Motor>,
    expires: Instant,
}

impl Device {
    fn new(pad: Retained<GCController>) -> Option<Self> {
        // SAFETY: query this controller's capabilities rather than assuming
        // its manufacturer, model or transport. Default is always advertised
        // by a haptics-capable device. Never request the trigger actuators.
        unsafe {
            let haptics = pad.haptics()?;
            let localities = haptics.supportedLocalities();
            let mut handles = Vec::new();
            if localities.containsObject(GCHapticsLocalityLeftHandle)
                && localities.containsObject(GCHapticsLocalityRightHandle)
                && let Some(left) = Motor::new(&haptics, GCHapticsLocalityLeftHandle)
                && let Some(right) = Motor::new(&haptics, GCHapticsLocalityRightHandle)
            {
                handles.extend([left, right]);
            } else {
                handles.push(Motor::new(&haptics, GCHapticsLocalityDefault)?);
            }
            Some(Self {
                pad,
                handles,
                expires: Instant::now(),
            })
        }
    }

    fn id(&self) -> usize {
        super::identity(&self.pad)
    }
}

/// One foreground-only test, independent from the Play setting. The
/// blocking worker owns all engines and waits for the finite pulse before
/// dropping them. No test command is ever broadcast.
pub(super) fn pulse(id: usize, allowed: impl Fn() -> bool) -> bool {
    autoreleasepool(|_| {
        let connected = || {
            // SAFETY: use only the current, retained controller list.
            unsafe {
                let controllers = GCController::controllers();
                (0..controllers.count())
                    .map(|i| controllers.objectAtIndex(i))
                    .find(|pad| super::identity(pad) == id)
            }
        };
        let Some(mut device) = connected().and_then(Device::new) else {
            return false;
        };
        if connected().is_none() || !allowed() {
            return false;
        }
        let levels = channels([u16::MAX / 4; 2], device.handles.len() == 2);
        let expires = Instant::now() + Duration::from_millis(100);
        let stop = AtomicBool::new(false);
        let sent = device.handles.iter_mut().zip(levels).all(|(motor, level)| {
            motor.update(level, expires, &stop).is_some() && motor.player.is_some()
        });
        if sent {
            std::thread::sleep(Duration::from_millis(95));
        }
        sent
    })
}

fn apply(devices: &mut Vec<Device>, request: Option<Demand>, stopped: &AtomicBool) {
    let now = Instant::now();
    devices.retain_mut(|device| {
        if now >= device.expires {
            for motor in &mut device.handles {
                motor.stop();
            }
        }
        // Reuse an idle engine briefly. A later request reacquires a
        // disconnected device through the live controller list.
        now.saturating_duration_since(device.expires) < Duration::from_secs(2)
    });
    let Some(request) = request else { return };
    let targeted = |id| request.ids.contains(&Some(id));
    devices.retain(|device| targeted(device.id()));
    if request.levels != [0; 2] && request.expires > now {
        // SAFETY: retain the array and each selected controller for this
        // iteration. The GameController sampler owns the slot assignment.
        unsafe {
            let controllers = GCController::controllers();
            for index in 0..controllers.count() {
                let pad = controllers.objectAtIndex(index);
                let id = super::identity(&pad);
                if targeted(id)
                    && !devices.iter().any(|device| device.id() == id)
                    && !stopped.load(Ordering::Acquire)
                    && Instant::now() < request.expires
                    && let Some(device) = Device::new(pad)
                {
                    devices.push(device);
                }
            }
        }
    }
    devices.retain_mut(|device| {
        device.expires = request.expires;
        let levels = channels(request.levels, device.handles.len() == 2);
        device
            .handles
            .iter_mut()
            .zip(levels)
            .all(|(motor, level)| motor.update(level, request.expires, stopped).is_some())
    });
}
