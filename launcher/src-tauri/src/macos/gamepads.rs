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

/// Only the focused, open test dialog requests these values. Never
/// enable background monitoring or send an identity to the WebView.
#[cfg(target_os = "macos")]
#[derive(serde::Serialize)]
pub(super) struct Sample {
    buttons: u16,
    triggers: [u8; 2],
    axes: [i16; 4],
}

#[cfg(target_os = "macos")]
pub(super) fn preview() -> [Option<Sample>; SLOTS] {
    static VIEW: std::sync::LazyLock<std::sync::Mutex<Slots>> =
        std::sync::LazyLock::new(Default::default);
    let mut slots = VIEW
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    native::sample(&mut slots).map(|slot| {
        slot.map(
            |Pad {
                 buttons,
                 axes,
                 triggers,
             }| Sample {
                buttons,
                axes,
                triggers,
            },
        )
    })
}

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

fn stream(mut pipe: PipeWriter, stopped: &AtomicBool, mut sample: impl FnMut() -> Pads) {
    let interval = Duration::from_millis(8);
    for sequence in 0.. {
        if stopped.load(Ordering::Acquire) {
            break;
        }
        let start = Instant::now();
        let frame = Frame::live(sequence, sample());
        if send(&mut pipe, &frame.encode(Stream::Live)).is_err() {
            break;
        }
        std::thread::park_timeout(interval.saturating_sub(start.elapsed()));
    }
}

impl Feed {
    pub fn prepare(
        command: &mut Command,
        action: Action,
        enabled: bool,
        log: &mut impl Write,
    ) -> Result<Option<Self>> {
        command.stdin(Stdio::null()).env_remove("CAUSEWAY_PAD_PIPE");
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
                writeln!(
                    log,
                    "Apple controllers: {} extended profiles available.",
                    native::count()
                )?;
            }
            #[cfg(not(target_os = "macos"))]
            let _ = log;
            return Ok(None);
        }
        if action != Action::Play || !enabled {
            return Ok(None);
        }
        let pipe = writer(command)?;
        command
            .env("LARP_APPLE_PADS", "1")
            .env("CAUSEWAY_PAD_PIPE", "1");
        let stopped = Arc::new(AtomicBool::new(false));
        let stop = stopped.clone();
        let worker = std::thread::Builder::new()
            .name("Apple gamepads".into())
            .spawn(move || {
                #[cfg(target_os = "macos")]
                {
                    let mut monitor = native::Monitor::new();
                    stream(pipe, &stop, || monitor.sample());
                }
                #[cfg(not(target_os = "macos"))]
                stream(pipe, &stop, || [None; SLOTS]);
            })
            .context("Cannot start the Mac controller sampler")?;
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
        let worker = std::thread::spawn(move || stream(output, &stop, || Frame::check(7).pads));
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
    fn a_check_never_starts_the_monitor_even_with_the_setting_on() {
        let mut command = Command::new("cat");
        let mut log = Vec::new();
        assert!(
            Feed::prepare(&mut command, Action::Gamepads, true, &mut log)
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
            Action::Check,
        ] {
            let mut command = Command::new("cat");
            assert!(
                Feed::prepare(&mut command, action, action != Action::Play, &mut log)
                    .unwrap()
                    .is_none()
            );
            assert!(command.output().unwrap().stdout.is_empty());
        }
    }
}
