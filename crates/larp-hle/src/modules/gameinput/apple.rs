//! Optional Apple Game Controller input. Use the private pipe from the
//! launcher instead of enumerating the same controllers through Wine.
//! A dedicated reader owns stdin. The poll thread never waits for bytes.
use super::{KeyState, LastInput, PADS, PadState, Rumbler, Source, host, lock, note_input};
use larp_core::apple_pad::{AGE_MS, CHECKS, Frame, Pad, SIZE, SLOTS, Stream, millis};
use std::io::{self, Read};
use std::sync::{Arc, Mutex};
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
        // Native mode is input only. Never send vibrations to a potentially
        // unrelated XInput device which happens to share a slot number.
        Box::new(|_, _, _| {})
    }
}

pub(super) fn start() -> Option<Box<dyn Source>> {
    if std::env::var("LARP_APPLE_PADS").as_deref() != Ok("1")
        || std::env::var("CAUSEWAY_PAD_PIPE").as_deref() != Ok("1")
        || !larp_gpu::on_wine()
        || !pipe()
    {
        return None;
    }
    let latest = Arc::new(Mutex::new(Latest::default()));
    let reader = Arc::clone(&latest);
    let started = std::thread::Builder::new()
        .name("Apple gamepads".into())
        .spawn(move || {
            let mut input = io::stdin().lock();
            while let Ok(frame) = receive(&mut input, Stream::Live) {
                if lock(&reader).publish(frame, Instant::now()).is_err() {
                    break;
                }
            }
            lock(&reader).last = None;
            tracing::warn!("Mac controller pipe closed. Released native pads.");
        });
    if started.is_err() {
        tracing::warn!("Could not start the Mac controller reader. Using Wine input.");
        return None;
    }
    tracing::info!("Using Apple Game Controller input. Rumble is unavailable on this path.");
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

/// Only the test protocol is accepted here. Never request real controls.
pub(crate) fn check_gamepads() -> io::Result<()> {
    if !pipe() {
        return Err(io::Error::other(
            "Run Apple controllers from the Mac launcher.",
        ));
    }
    let (done, result) = std::sync::mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("Apple controller check".into())
        .spawn(move || {
            let _ = done.send(check(&mut io::stdin().lock()));
        })?;
    result
        .recv_timeout(Duration::from_secs(15))
        .map_err(|_| io::Error::other("Timed out reading the Mac controller test"))??;
    println!("Apple controllers: {CHECKS} synthetic packets matched across {SLOTS} slots.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
