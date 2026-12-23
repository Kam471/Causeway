//! The only writer for one launcher-owned child. An inherited pipe has
//! no address, file or registry key, and closes at the end of the session.
use std::io::{self, PipeWriter, Write};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use larp_core::apple_pad::{CHECKS, Frame, Pad, Pads, SIZE, SLOTS, Stream};
use larp_core::apple_pressure::{self as pressure, Update};
use rustix::fs::{OFlags, fcntl_getfl, fcntl_setfl};

use super::config::Action;

#[cfg(target_os = "macos")]
mod native;

pub(super) struct Feed {
    stopped: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl Drop for Feed {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            worker.thread().unpark();
            let _ = worker.join();
        }
    }
}

pub(super) mod viewer;

/// Keep each device in its original slot, even if the framework returns
/// a different order. Identities are local to the sampler and never sent.
#[derive(Default)]
struct Slots([Option<usize>; SLOTS]);

impl Slots {
    fn assign(&mut self, controllers: &[(usize, Pad)]) -> Pads {
        let mut out = [None; SLOTS];
        for &(id, pad) in controllers {
            if let Some(slot) = self.0.iter().position(|item| *item == Some(id)) {
                out[slot] = Some(pad);
            }
        }
        for (slot, value) in out.iter().enumerate() {
            if value.is_none() {
                self.0[slot] = None;
            }
        }
        for &(id, pad) in controllers {
            if !self.0.contains(&Some(id))
                && let Some(slot) = self.0.iter().position(Option::is_none)
            {
                self.0[slot] = Some(id);
                out[slot] = Some(pad);
            }
        }
        out
    }
}

fn writer(command: &mut Command) -> Result<PipeWriter> {
    let (reader, writer) = io::pipe()?;
    fcntl_setfl(&writer, fcntl_getfl(&writer)? | OFlags::NONBLOCK)?;
    command.stdin(reader);
    Ok(writer)
}

/// A packet fits inside the POSIX minimum PIPE_BUF. The kernel writes
/// all of it or none. Drop the sample if the guest hasn't caught up.
fn send(writer: &mut PipeWriter, packet: &[u8; SIZE]) -> io::Result<bool> {
    const _: () = assert!(SIZE <= 512);
    loop {
        match writer.write(packet) {
            Ok(SIZE) => return Ok(true),
            Ok(_) => return Err(io::Error::other("Incomplete controller packet")),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(false),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
}

/// Only the physical Play sampler follows the optional guest poll rate.
/// Keep the normal interval for idle pads. No faster timer for memory alone.
struct Cadence {
    pads: bool,
    burst: Option<Duration>,
    last: [Option<Instant>; SLOTS],
}

impl Cadence {
    fn new(pads: bool, command: &Command) -> Self {
        // Read only what the validated profile explicitly sends to this
        // guest, never a variable inherited from a shell.
        let burst = command.get_envs().find_map(|(key, value)| {
            if key != "LARP_PAD_POLL_MS" {
                return None;
            }
            match value?.to_str()? {
                "4" => Some(Duration::from_millis(4)),
                "2" => Some(Duration::from_millis(2)),
                _ => None,
            }
        });
        Self {
            pads,
            burst,
            last: [None; SLOTS],
        }
    }

    fn interval(&mut self, now: Instant, readings: Pads) -> Duration {
        const NORMAL: Duration = Duration::from_millis(8);
        if !self.pads {
            return Duration::from_millis(200);
        }
        let Some(step) = self.burst else {
            return NORMAL;
        };
        for (last, pad) in self.last.iter_mut().zip(readings) {
            match pad {
                Some(pad) if pad.active() => *last = Some(now),
                Some(_) => {}
                None => *last = None,
            }
        }
        if self
            .last
            .iter()
            .flatten()
            .any(|&at| now.saturating_duration_since(at) < Duration::from_secs(1))
        {
            step
        } else {
            NORMAL
        }
    }
}

fn stream(
    mut pipe: PipeWriter,
    stopped: &AtomicBool,
    mut cadence: Cadence,
    pressure: bool,
    mut sample: impl FnMut(u64) -> Pads,
) {
    for sequence in 0.. {
        if stopped.load(Ordering::Acquire) {
            break;
        }
        let start = Instant::now();
        let frame = Frame::live(
            sequence,
            if cadence.pads {
                sample(sequence)
            } else {
                [None; SLOTS]
            },
        );
        let interval = cadence.interval(start, frame.pads);
        let packet = if pressure {
            Update {
                frame,
                level: super::pressure::level(),
            }
            .encode(Stream::Live)
        } else {
            frame.encode(Stream::Live)
        };
        if send(&mut pipe, &packet).is_err() {
            break;
        }
        std::thread::park_timeout(interval.saturating_sub(start.elapsed()));
    }
}

impl Feed {
    pub fn prepare(
        command: &mut Command,
        action: Action,
        pads: bool,
        pressure: bool,
        feedback: Option<super::feedback::Pipe>,
        log: &mut impl Write,
    ) -> Result<Option<Self>> {
        command
            .stdin(Stdio::null())
            .env_remove("CAUSEWAY_PAD_PIPE")
            .env_remove("CAUSEWAY_PRESSURE_PIPE")
            .env_remove("CAUSEWAY_PRESSURE_TEST");
        if action == Action::Memory {
            // Register the native event source, then use fixed levels for
            // an isolated test. Never force memory pressure on the Mac.
            let _ = super::pressure::level();
            let mut pipe = writer(command)?;
            command.env("CAUSEWAY_PRESSURE_TEST", "1");
            for (i, level) in pressure::CHECKS.into_iter().enumerate() {
                let update = Update {
                    frame: Frame::check(i as u64),
                    level,
                };
                ensure!(
                    send(&mut pipe, &update.encode(Stream::Check))?,
                    "Could not queue memory pressure test messages."
                );
            }
            return Ok(None);
        }
        if action == Action::Gamepads {
            // Only synthetic packets on a check. No background event
            // monitoring, physical button reads or rumble requests.
            let mut pipe = writer(command)?;
            for sequence in 0..CHECKS {
                ensure!(
                    send(&mut pipe, &Frame::check(sequence).encode(Stream::Check))?,
                    "Could not queue all controller test packets."
                );
            }
            #[cfg(target_os = "macos")]
            {
                native::check()?;
                writeln!(log, "Apple controllers: framework snapshot matched.")?;
                let (count, capable) = native::counts();
                writeln!(
                    log,
                    "Apple controllers: {count} extended profiles available."
                )?;
                writeln!(
                    log,
                    "Apple controllers: haptic pattern validated, {capable} capable profiles."
                )?;
            }
            #[cfg(not(target_os = "macos"))]
            let _ = log;
            return Ok(None);
        }
        if action != Action::Play || !(pads || pressure) {
            return Ok(None);
        }
        let pipe = writer(command)?;
        if pressure {
            // Arm before launching so an alert during startup is retained.
            let _ = super::pressure::level();
            command.env("CAUSEWAY_PRESSURE_PIPE", "1");
        }
        if pads {
            command
                .env("LARP_APPLE_PADS", "1")
                .env("CAUSEWAY_PAD_PIPE", if pressure { "2" } else { "1" });
        }
        let stopped = Arc::new(AtomicBool::new(false));
        let stop = stopped.clone();
        #[cfg(not(target_os = "macos"))]
        let _ = feedback;
        let cadence = Cadence::new(pads, command);
        let worker = std::thread::Builder::new()
            .name("Mac session input".into())
            .spawn(move || {
                #[cfg(target_os = "macos")]
                {
                    let mut monitor = pads.then(|| native::Monitor::new(feedback));
                    stream(pipe, &stop, cadence, pressure, |sequence| {
                        monitor
                            .as_mut()
                            .map_or([None; SLOTS], |m| m.sample(sequence))
                    });
                }
                #[cfg(not(target_os = "macos"))]
                stream(pipe, &stop, cadence, pressure, |_| [None; SLOTS]);
            })
            .context("Cannot start the Mac session sampler")?;
        Ok(Some(Self {
            stopped,
            worker: Some(worker),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn fast_polling_requires_an_active_pad_and_stops_on_disconnect_or_idle() {
        let now = Instant::now();
        let ms = Duration::from_millis;
        let quiet = Some(Pad {
            triggers: [63, 0],
            axes: [8191, -8191, 0, 0],
            ..Pad::default()
        });
        let idle = [quiet; SLOTS];
        let mut held = idle;
        held[3] = Some(Pad {
            axes: [0, 0, 0, i16::MIN],
            ..Pad::default()
        });
        let mut disconnected = idle;
        disconnected[3] = None;
        let mut command = Command::new("cat");
        assert_eq!(Cadence::new(true, &command).interval(now, held), ms(8));
        for rate in [1, 2, 3, 4, 8] {
            command.env("LARP_PAD_POLL_MS", rate.to_string());
            let mut clock = Cadence::new(true, &command);
            let step = if matches!(rate, 2 | 4) {
                ms(rate)
            } else {
                ms(8)
            };
            assert_eq!(clock.interval(now, idle), ms(8));
            assert_eq!(clock.interval(now, held), step);
            assert_eq!(clock.interval(now + ms(999), idle), step);
            assert_eq!(clock.interval(now + ms(1000), idle), ms(8));
            assert_eq!(clock.interval(now + ms(1001), held), step);
            assert_eq!(clock.interval(now + ms(1002), disconnected), ms(8));
            assert_eq!(clock.interval(now + ms(1003), idle), ms(8));
            assert_eq!(Cadence::new(false, &command).interval(now, held), ms(200));
        }
    }

    #[test]
    fn slots_survive_reordering_and_skip_extra_controllers() {
        let mut slots = Slots::default();
        let pad = |id: usize| {
            (
                id,
                Pad {
                    buttons: id as u16,
                    ..Default::default()
                },
            )
        };
        let start = slots.assign(&[pad(1), pad(2), pad(3), pad(4), pad(5)]);
        assert_eq!(slots.0, [Some(1), Some(2), Some(3), Some(4)]);
        assert_eq!(
            slots.assign(&[pad(5), pad(4), pad(2), pad(3), pad(1)]),
            start
        );
        let next = slots.assign(&[pad(5), pad(4), pad(1)]);
        assert_eq!(next, [start[0], Some(pad(5).1), None, start[3]]);
        assert_eq!(slots.assign(&[]), [None; SLOTS]);
    }

    #[test]
    fn pipe_full_never_blocks_or_splits_a_reading() {
        let (mut reader, mut writer) = io::pipe().unwrap();
        fcntl_setfl(&writer, fcntl_getfl(&writer).unwrap() | OFlags::NONBLOCK).unwrap();
        let packet = Frame::check(1).encode(Stream::Check);
        let mut sent = 0;
        while send(&mut writer, &packet).unwrap() {
            sent += 1;
            assert!(sent < 1_000_000);
        }
        assert!(sent > 0);
        drop(writer);
        let mut received = Vec::new();
        reader.read_to_end(&mut received).unwrap();
        assert_eq!(received, packet.repeat(sent));
    }

    #[test]
    fn a_running_sampler_writes_whole_frames_then_closes_the_child_pipe() {
        let (mut input, output) = io::pipe().unwrap();
        let stopped = Arc::new(AtomicBool::new(false));
        let stop = stopped.clone();
        let worker = std::thread::spawn(move || {
            stream(
                output,
                &stop,
                Cadence::new(true, Command::new("cat").env("LARP_PAD_POLL_MS", "2")),
                false,
                |_| Frame::check(7).pads,
            )
        });
        let feed = Feed {
            stopped,
            worker: Some(worker),
        };
        let mut packet = [0; SIZE];
        for seq in 0..4 {
            input.read_exact(&mut packet).unwrap();
            let sample = Frame::decode(&packet, Stream::Live).unwrap();
            assert_eq!(sample.sequence, seq);
            assert_eq!(sample.pads, Frame::check(7).pads);
            assert!(sample.millis > 0);
        }
        drop(feed);
        let mut rest = Vec::new();
        input.read_to_end(&mut rest).unwrap();
        assert!(rest.len().is_multiple_of(SIZE));
    }

    #[test]
    fn pressure_stream_can_share_all_pads_or_avoid_sampling_them() {
        for pads in [false, true] {
            let (mut input, output) = io::pipe().unwrap();
            let stopped = Arc::new(AtomicBool::new(false));
            let stop = stopped.clone();
            let worker = std::thread::spawn(move || {
                stream(
                    output,
                    &stop,
                    Cadence::new(pads, &Command::new("cat")),
                    true,
                    |_| {
                        assert!(pads, "a pressure-only sender must not read a controller");
                        Frame::check(2).pads
                    },
                )
            });
            let feed = Feed {
                stopped,
                worker: Some(worker),
            };
            let mut packet = [0; SIZE];
            input.read_exact(&mut packet).unwrap();
            drop(feed);
            let update = Update::decode(packet, Stream::Live).unwrap();
            assert_eq!(update.frame.sequence, 0);
            assert_eq!(
                update.frame.pads,
                if pads {
                    Frame::check(2).pads
                } else {
                    [None; SLOTS]
                }
            );
            assert_eq!(Frame::decode(&packet, Stream::Live), None);
            assert_eq!(Update::decode(packet, Stream::Check), None);
        }
    }

    #[test]
    fn memory_check_delivers_only_synthetic_pressure_even_with_both_options_off() {
        let mut command = Command::new("cat");
        let mut log = Vec::new();
        assert!(
            Feed::prepare(&mut command, Action::Memory, false, false, None, &mut log)
                .unwrap()
                .is_none()
        );
        let bytes = command.output().unwrap().stdout;
        assert_eq!(bytes.len(), pressure::CHECKS.len() * SIZE);
        for (i, packet) in bytes.as_chunks::<SIZE>().0.iter().enumerate() {
            let update = Update::decode(*packet, Stream::Check).unwrap();
            assert_eq!(update.level, pressure::CHECKS[i]);
            assert_eq!(update.frame, Frame::check(i as u64));
            assert!(Update::decode(*packet, Stream::Live).is_none());
        }
    }

    #[test]
    fn a_check_never_starts_the_monitor_even_with_the_setting_on() {
        let mut command = Command::new("cat");
        let mut log = Vec::new();
        assert!(
            Feed::prepare(&mut command, Action::Gamepads, true, true, None, &mut log)
                .unwrap()
                .is_none()
        );
        let bytes = command.output().unwrap().stdout;
        assert_eq!(bytes.len(), CHECKS as usize * SIZE);
        for (i, packet) in bytes.as_chunks::<SIZE>().0.iter().enumerate() {
            assert_eq!(
                Frame::decode(packet, Stream::Check),
                Some(Frame::check(i as u64))
            );
            assert_eq!(Frame::decode(packet, Stream::Live), None);
        }
        for action in [
            Action::Play,
            Action::Runtime,
            Action::Devices,
            Action::Preflight,
            Action::Check,
        ] {
            let mut command = Command::new("cat");
            assert!(
                Feed::prepare(
                    &mut command,
                    action,
                    action != Action::Play,
                    false,
                    None,
                    &mut log
                )
                .unwrap()
                .is_none()
            );
            assert!(command.output().unwrap().stdout.is_empty());
        }
    }
}
