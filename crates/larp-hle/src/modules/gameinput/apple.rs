//! Optional Apple Game Controller input. Use the private pipe from the
//! launcher instead of enumerating the same controllers through Wine.
//! A dedicated reader owns stdin. The poll thread never waits for bytes.
mod feedback;
use super::{KeyState, LastInput, PADS, PadState, Rumbler, Source, host, lock, note_input};
use larp_core::apple_pad::{AGE_MS, CHECKS, Frame, Pad, SIZE, SLOTS, Stream, millis};
use larp_core::apple_pressure::{self as pressure, Level, Update};
use larp_gpu::cardmem::apple as memory;
use std::io::{self, Read};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows_sys::Win32::Storage::FileSystem::{FILE_TYPE_PIPE, GetFileType};
use windows_sys::Win32::System::Console::{GetStdHandle, STD_INPUT_HANDLE};
use windows_sys::Win32::UI::Input::XboxController::XINPUT_GAMEPAD;

const _: () = assert!(PADS == SLOTS);

fn pipe() -> bool {
    // SAFETY: borrow the inherited standard handle. An absent handle
    // returns an unknown type. Never read from a terminal or regular file.
    unsafe { GetFileType(GetStdHandle(STD_INPUT_HANDLE)) == FILE_TYPE_PIPE }
}

fn reading(pad: Pad) -> PadState {
    let [lx, ly, rx, ry] = pad.axes;
    host::convert(&XINPUT_GAMEPAD {
        wButtons: pad.buttons,
        bLeftTrigger: pad.triggers[0],
        bRightTrigger: pad.triggers[1],
        sThumbLX: lx,
        sThumbLY: ly,
        sThumbRX: rx,
        sThumbRY: ry,
    })
}

fn receive(input: &mut impl Read, kind: Stream) -> io::Result<Frame> {
    let mut bytes = [0; SIZE];
    input.read_exact(&mut bytes)?;
    Frame::decode(&bytes, kind).ok_or_else(|| io::Error::other("Invalid Mac controller packet"))
}

#[derive(Default)]
struct Latest {
    last: Option<(Frame, Instant)>,
}

impl Latest {
    fn publish(&mut self, next: Frame, now: Instant) -> io::Result<()> {
        if self
            .last
            .is_some_and(|(frame, _)| next.sequence <= frame.sequence)
        {
            self.last = None;
            return Err(io::Error::other("Mac controller packets out of order"));
        }
        self.last = Some((next, now));
        Ok(())
    }

    fn snapshot(&self, now: Instant, wall: u64) -> [Option<PadState>; PADS] {
        // Wall time catches queued packets after a blocked reader. The
        // monotonic limit still releases controls if the OS clock moves.
        if let Some((frame, at)) = self.last
            && now.saturating_duration_since(at) <= Duration::from_millis(AGE_MS)
            && frame.fresh(wall)
        {
            return frame.pads.map(|pad| pad.map(reading));
        }
        [None; PADS]
    }
}

struct Apple {
    latest: Arc<Mutex<Latest>>,
    pads: [Option<PadState>; PADS],
}

impl Source for Apple {
    fn live_pad(&self) -> bool {
        true
    }

    fn pad(&mut self, slot: usize) -> Option<PadState> {
        if slot == 0 {
            self.pads = lock(&self.latest).snapshot(Instant::now(), millis());
        }
        let pad = self.pads[slot]?;
        if pad.pressed() {
            note_input(LastInput::Pad);
        }
        Some(pad)
    }

    fn keys(&mut self) -> Vec<KeyState> {
        host::keys()
    }

    fn rumbler(&self) -> Rumbler {
        // Never send vibrations to a potentially unrelated XInput device.
        feedback::rumbler(self.latest.clone())
    }
}

fn managed() -> bool {
    std::env::var("CAUSEWAY_PRESSURE_PIPE").as_deref() == Ok("1")
}

fn read_update(input: &mut impl Read, stream: Stream) -> io::Result<Update> {
    let mut bytes = [0; SIZE];
    input.read_exact(&mut bytes)?;
    Update::decode(bytes, stream).ok_or_else(|| io::Error::other("Invalid Mac session packet"))
}

fn read_live(input: &mut impl Read, combined: bool) -> io::Result<Update> {
    if combined {
        read_update(input, Stream::Live)
    } else {
        Ok(Update {
            frame: receive(input, Stream::Live)?,
            level: Level::Normal,
        })
    }
}

fn reader() -> Option<Arc<Mutex<Latest>>> {
    // Memory tracking starts before input initialization. GameInput may
    // initialize more than once. Exactly one worker owns the inherited pipe.
    static READER: OnceLock<Option<Arc<Mutex<Latest>>>> = OnceLock::new();
    READER
        .get_or_init(|| {
            if !larp_gpu::on_wine() || !pipe() {
                return None;
            }
            let combined = managed();
            let alerts = combined && larp_core::switch_on("LARP_APPLE_PRESSURE");
            let latest = Arc::new(Mutex::new(Latest::default()));
            let reader = Arc::clone(&latest);
            let started = std::thread::Builder::new()
                .name("Mac session input".into())
                .spawn(move || {
                    let mut input = io::stdin().lock();
                    let mut level = Level::Normal;
                    while let Ok(update) = read_live(&mut input, combined) {
                        if lock(&reader).publish(update.frame, Instant::now()).is_err() {
                            break;
                        }
                        if alerts {
                            let next = update.current(millis());
                            memory::update(next);
                            if level != next {
                                level = next;
                                tracing::info!(?level, "Mac memory pressure changed");
                            }
                        }
                    }
                    if alerts {
                        memory::update(Level::Normal);
                    }
                    lock(&reader).last = None;
                    tracing::warn!("Mac input pipe closed. Cleared host pressure and native pads.");
                });
            if started.is_err() {
                tracing::warn!(
                    "Could not start the Mac session reader. Using Wine input and budgets."
                );
                return None;
            }
            if alerts {
                tracing::info!("Listening for Mac memory pressure");
            }
            Some(latest)
        })
        .clone()
}

/// Called at game startup even when Wine provides the controller input.
pub fn monitor_apple_memory() {
    if managed() && larp_core::switch_on("LARP_APPLE_PRESSURE") {
        let _ = reader();
    }
}

pub(super) fn start() -> Option<Box<dyn Source>> {
    if std::env::var("LARP_APPLE_PADS").as_deref() != Ok("1")
        || std::env::var("CAUSEWAY_PAD_PIPE").as_deref() != Ok(if managed() { "2" } else { "1" })
    {
        return None;
    }
    let latest = reader()?;
    tracing::info!("Using Apple Game Controller input.");
    Some(Box::new(Apple {
        latest,
        pads: [None; PADS],
    }))
}

fn check(input: &mut impl Read) -> io::Result<()> {
    for sequence in 0..CHECKS {
        let frame = receive(input, Stream::Check)?;
        if frame != Frame::check(sequence) {
            return Err(io::Error::other("Mismatch in Mac controller stream"));
        }
        for pad in frame.pads.into_iter().flatten() {
            let value = reading(pad);
            if value.left_x != -1.0
                || value.left_y != 1.0
                || host::xinput_buttons(value.buttons) != pad.buttons
            {
                return Err(io::Error::other("Mac controller layout mismatch"));
            }
        }
    }
    Ok(())
}

fn run_check(test: fn(&mut dyn Read) -> io::Result<()>) -> io::Result<()> {
    if !pipe() {
        return Err(io::Error::other("Run this check from the Mac launcher."));
    }
    let (done, result) = std::sync::mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("Mac input check".into())
        .spawn(move || {
            let _ = done.send(test(&mut io::stdin().lock()));
        })?;
    result
        .recv_timeout(Duration::from_secs(15))
        .map_err(|_| io::Error::other("Timed out reading the Mac input test"))?
}

/// Only the test protocol is accepted here. Never request real controls.
pub(crate) fn check_gamepads() -> io::Result<()> {
    run_check(|mut input| {
        check(&mut input)?;
        feedback::check()
    })?;
    println!("Apple controllers: {CHECKS} synthetic packets matched across {SLOTS} slots.");
    Ok(())
}

fn check_levels(input: &mut impl Read) -> io::Result<()> {
    for (i, expected) in pressure::CHECKS.into_iter().enumerate() {
        let update = read_update(input, Stream::Check)?;
        if update.frame != Frame::check(i as u64)
            || update.level != expected
            || !memory::probe(update.level)
        {
            return Err(io::Error::other(
                "Unexpected Mac memory pressure transition",
            ));
        }
    }
    Ok(())
}

pub fn check_apple_memory() -> io::Result<()> {
    if std::env::var("CAUSEWAY_PRESSURE_TEST").as_deref() == Ok("1") {
        let check = run_check(|mut input| check_levels(&mut input));
        memory::update(Level::Normal);
        check?;
        println!(
            "Memory: {} simulated Mac pressure levels matched.",
            pressure::CHECKS.len()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_bursts_match_the_guest_activity_thresholds() {
        let apple = Apple {
            latest: Arc::default(),
            pads: [None; PADS],
        };
        assert!(apple.live_pad());
        let compare = |pad: Pad| assert_eq!(pad.active(), reading(pad).pressed(), "{pad:?}");
        for v in u8::MIN..=u8::MAX {
            compare(Pad {
                triggers: [0, v],
                ..Pad::default()
            });
        }
        for v in [i16::MIN, -8193, -8192, -8191, 0, 8191, 8192, 8193, i16::MAX] {
            compare(Pad {
                axes: [0, 0, v, 0],
                ..Pad::default()
            });
        }
        compare(Pad {
            buttons: 1,
            ..Pad::default()
        });
    }

    #[test]
    fn the_combined_reader_keeps_pad_values_and_rejects_mixed_protocols() {
        let frame = Frame::check(3);
        let native = frame.encode(Stream::Live);
        let check = Update {
            frame,
            level: Level::Critical,
        };
        let combined = check.encode(Stream::Live);
        assert_eq!(read_live(&mut &combined[..], true).unwrap(), check);
        let old = read_live(&mut &native[..], false).unwrap();
        assert_eq!(old.frame, frame);
        assert_eq!(old.level, Level::Normal);
        assert!(read_live(&mut &combined[..], false).is_err());
        assert!(read_live(&mut &native[..], true).is_err());
        assert!(read_live(&mut &combined[..SIZE - 1], true).is_err());
        assert!(read_live(&mut &check.encode(Stream::Check)[..], true).is_err());
    }

    #[test]
    fn pipe_rejects_missing_reordered_and_live_packets() {
        let mut packet = (0..CHECKS)
            .flat_map(|i| Frame::check(i).encode(Stream::Check))
            .collect::<Vec<_>>();
        check(&mut &packet[..]).unwrap();
        assert!(check(&mut &packet[1..]).is_err());
        assert!(check(&mut &packet[..packet.len() - 1]).is_err());
        packet[..SIZE].copy_from_slice(&Frame::check(1).encode(Stream::Check));
        assert!(check(&mut &packet[..]).is_err());
        packet[..SIZE].copy_from_slice(&Frame::check(0).encode(Stream::Live));
        assert!(check(&mut &packet[..]).is_err());
    }

    #[test]
    fn stalled_out_of_order_and_backlogged_input_is_released() {
        let mut latest = Latest::default();
        let now = Instant::now();
        let mut frame = Frame::check(3);
        frame.millis = 1000;
        assert_eq!(latest.snapshot(now, 1000), [None; PADS]);
        latest.publish(frame, now).unwrap();
        let sample = latest.snapshot(now, 1000);
        assert!(sample[0].is_some() && sample[1].is_none() && sample[2].is_some());
        assert_eq!(latest.snapshot(now, 1001 + AGE_MS), [None; PADS]);
        assert_eq!(
            latest.snapshot(now + Duration::from_millis(AGE_MS + 1), 1000),
            [None; PADS]
        );
        frame.sequence += 2; // A full pipe can drop packets.
        latest.publish(frame, now).unwrap();
        assert_eq!(latest.snapshot(now, 1000), sample);
        assert!(latest.publish(frame, now).is_err());
        assert_eq!(latest.snapshot(now, 1000), [None; PADS]);
    }
}
