//! The launcher holds the read end of one private FIFO under the selected
//! cache mapping. Wine opens only its write end. The FIFO has no file
//! contents and carries motor commands, never controller readings.
use super::config::{Action, Options};
use anyhow::{Context, Result, ensure};
use larp_core::apple_feedback::{self as protocol, Pulse, SIZE};
use larp_core::apple_pad::{CHECKS, SLOTS, Stream};
use rustix::fs::{AtFlags, Mode, OFlags, open, openat, statat, unlinkat};
use std::collections::VecDeque;
use std::ffi::CString;
use std::fs::File;
use std::io::{self, Read};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};
use tempfile::Builder;

pub(super) struct Pipe {
    dir: File,
    path: PathBuf,
    reader: File,
    pending: [u8; SIZE],
    used: usize,
}

impl Pipe {
    pub fn for_play(
        command: &mut Command,
        base: &Path,
        action: Action,
        options: &Options,
    ) -> Result<Option<Self>> {
        if action != Action::Play || !options.apple_pads || !options.apple_rumble {
            return Ok(None);
        }
        let pipe = Self::open(command, base)?;
        command.env("LARP_APPLE_RUMBLE", "1");
        Ok(Some(pipe))
    }

    pub fn open(command: &mut Command, base: &Path) -> Result<Self> {
        larp_core::ensure_outside_repo(base)?;
        let scope = Builder::new()
            .prefix(protocol::PREFIX)
            .rand_bytes(16)
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in(base)?;
        let name = scope
            .path()
            .file_name()
            .and_then(|v| v.to_str())
            .filter(|s| protocol::valid_scope(s))
            .context("Invalid controller feedback folder")?;
        let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
        let dir = File::from(open(
            scope.path(),
            flags | OFlags::DIRECTORY,
            Mode::empty(),
        )?);
        let path = CString::new(scope.path().join(protocol::PIPE).as_os_str().as_bytes())?;
        // SAFETY: a NUL-terminated path in a newly created private directory.
        // Darwin does not provide mkfifoat. Reopen via the directory handle.
        if unsafe { libc::mkfifo(path.as_ptr(), 0o600) } != 0 {
            return Err(io::Error::last_os_error()).context("Create Apple feedback pipe");
        }
        let reader = File::from(openat(&dir, protocol::PIPE, flags, Mode::empty())?);
        let meta = reader.metadata()?;
        ensure!(
            meta.file_type().is_fifo() && meta.mode() & 0o077 == 0,
            "Invalid controller feedback pipe"
        );
        command.env(protocol::SCOPE, name);
        Ok(Self {
            dir,
            path: scope.keep(),
            reader,
            pending: [0; SIZE],
            used: 0,
        })
    }

    /// Verify every synthetic message after the child exits. There is no
    /// path from these replies to a Core Haptics engine.
    pub fn verify(&self) -> Result<()> {
        let mut reader = &self.reader;
        for n in 0..CHECKS {
            let mut bytes = [0; SIZE];
            reader
                .read_exact(&mut bytes)
                .context("Missing Apple controller reply")?;
            ensure!(
                Pulse::decode(&bytes, Stream::Check) == Some(Pulse::check(n)),
                "Incorrect Apple controller reply"
            );
        }
        ensure!(
            reader.read(&mut [0])? == 0,
            "Unexpected Apple controller reply"
        );
        Ok(())
    }

    /// Only a bounded number of messages per sample, even if a writer
    /// floods the FIFO. Keep partial reads until a whole packet is present.
    pub fn latest(&mut self) -> io::Result<Option<Pulse>> {
        let mut pulse = None;
        for _ in 0..32 {
            match self.reader.read(&mut self.pending[self.used..]) {
                Ok(0) => break,
                Ok(n) => self.used += n,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
            if self.used == SIZE {
                self.used = 0;
                pulse = Some(
                    Pulse::decode(&self.pending, Stream::Live)
                        .ok_or_else(|| io::Error::other("Invalid controller feedback"))?,
                );
            }
        }
        Ok(pulse)
    }
}

impl Drop for Pipe {
    fn drop(&mut self) {
        // Clean up only what we opened. Leave any replacement, symlink or
        // unrelated contents alone, including after a folder was renamed.
        if let Ok(meta) = rustix::fs::fstat(&self.reader)
            && let Ok(current) = statat(&self.dir, protocol::PIPE, AtFlags::SYMLINK_NOFOLLOW)
            && current.st_ino == meta.st_ino
            && current.st_dev == meta.st_dev
        {
            let _ = unlinkat(&self.dir, protocol::PIPE, AtFlags::empty());
        }
        if let Ok(meta) = self.dir.metadata()
            && let Ok(current) = self.path.symlink_metadata()
            && current.is_dir()
            && current.ino() == meta.ino()
            && current.dev() == meta.dev()
        {
            let _ = std::fs::remove_dir(&self.path);
        }
    }
}

pub(super) type Ids = [Option<usize>; SLOTS];
const MAX_AGE: Duration = Duration::from_millis(160);

/// Identities never leave the Mac. Retain only enough samples to associate
/// a reply with the same continuously connected devices that were sampled.
#[derive(Default)]
pub(super) struct History {
    sent: VecDeque<(u64, Instant, Ids)>,
    last: Option<u64>,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Demand {
    pub ids: Ids,
    pub levels: [u16; 2],
    pub expires: Instant,
}

impl History {
    pub fn sample(&mut self, sequence: u64, now: Instant, ids: Ids) {
        self.sent.push_back((sequence, now, ids));
        // At 2 ms, the 160 ms validity window includes 81 samples.
        // Keep a hard cap even if the scheduler wakes us early.
        while self.sent.len() > 96
            || self
                .sent
                .front()
                .is_some_and(|(_, t, _)| now.saturating_duration_since(*t) > MAX_AGE)
        {
            self.sent.pop_front();
        }
    }

    pub fn resolve(&mut self, now: Instant, pulse: Pulse) -> Option<Demand> {
        if self.last.is_some_and(|n| pulse.sequence < n) {
            return None;
        }
        let mut frames = self.sent.iter().skip_while(|(n, _, _)| *n < pulse.sequence);
        let &(sequence, when, mut ids) = frames.next()?;
        if sequence != pulse.sequence || now.saturating_duration_since(when) > MAX_AGE {
            return None;
        }
        for (_, _, current) in frames {
            for (previous, id) in ids.iter_mut().zip(current) {
                if previous != id {
                    *previous = None;
                }
            }
        }
        self.last = Some(sequence);
        Some(Demand {
            ids,
            levels: pulse.levels,
            expires: when + MAX_AGE,
        })
    }
}

/// Match the low and high frequency requests to separate handle motors.
/// A controller with just one locality uses the louder request and mixes
/// the two sharpness values in proportion to their levels.
pub(super) fn channels([low, high]: [u16; 2], separate: bool) -> [(u16, f32); 2] {
    if separate {
        [(low, 0.15), (high, 0.85)]
    } else {
        let fraction = f32::from(high) / (f32::from(low) + f32::from(high)).max(1.0);
        [(low.max(high), 0.15 + fraction * 0.70), (0, 0.0)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{self, OpenOptions};
    use std::io::Write;

    #[test]
    fn two_handle_and_single_locality_motors_preserve_strength_and_silence() {
        assert_eq!(channels([123, 456], true), [(123, 0.15), (456, 0.85)]);
        let [(peak, sharpness), other] = channels([u16::MAX; 2], false);
        assert_eq!(peak, u16::MAX);
        assert_eq!(sharpness, 0.5);
        assert_eq!(other, (0, 0.0));
        for separate in [true, false] {
            for (amp, sharpness) in channels([0, 0], separate) {
                assert_eq!(amp, 0);
                assert!((0.0..=1.0).contains(&sharpness));
            }
        }
    }

    #[test]
    fn only_play_with_both_switches_can_start_live_feedback() {
        let home = tempfile::tempdir().unwrap();
        for action in [Action::Gamepads, Action::Runtime, Action::Play] {
            for apple_pads in [false, true] {
                for apple_rumble in [false, true] {
                    let options = Options {
                        apple_pads,
                        apple_rumble,
                        ..Default::default()
                    };
                    let mut command = Command::new("unused");
                    let result =
                        Pipe::for_play(&mut command, home.path(), action, &options).unwrap();
                    let requested = action == Action::Play && apple_pads && apple_rumble;
                    assert_eq!(result.is_some(), requested);
                    for key in [protocol::SCOPE, "LARP_APPLE_RUMBLE"] {
                        assert_eq!(
                            command
                                .get_envs()
                                .any(|(name, value)| name == key && value.is_some()),
                            requested
                        );
                    }
                }
            }
        }
        assert_eq!(home.path().read_dir().unwrap().count(), 0);
    }

    fn open_pair() -> (tempfile::TempDir, Pipe, File) {
        let home = tempfile::tempdir().unwrap();
        let mut command = Command::new("unused");
        let pipe = Pipe::open(&mut command, home.path()).unwrap();
        let name = command
            .get_envs()
            .find(|(k, _)| *k == protocol::SCOPE)
            .unwrap()
            .1
            .unwrap();
        assert_eq!(home.path().join(name), pipe.path);
        let file = OpenOptions::new()
            .write(true)
            .open(pipe.path.join(protocol::PIPE))
            .unwrap();
        (home, pipe, file)
    }

    #[test]
    fn partial_reads_preserve_framing_and_synthetic_commands_never_go_live() {
        let (home, mut pipe, mut writer) = open_pair();
        assert!(pipe.latest().unwrap().is_none());
        let a = Pulse::check(2).encode(Stream::Live);
        writer.write_all(&a[..5]).unwrap();
        assert!(pipe.latest().unwrap().is_none());
        writer.write_all(&a[5..]).unwrap();
        writer
            .write_all(&Pulse::check(4).encode(Stream::Live))
            .unwrap();
        assert_eq!(pipe.latest().unwrap(), Some(Pulse::check(4)));
        writer
            .write_all(&Pulse::check(5).encode(Stream::Check))
            .unwrap();
        assert!(pipe.latest().is_err());
        drop(pipe);
        assert_eq!(home.path().read_dir().unwrap().count(), 0);
    }

    #[test]
    fn session_verification_needs_all_replies_in_order_and_no_other_messages() {
        for n in [CHECKS - 1, CHECKS, CHECKS + 1] {
            let (_home, pipe, mut writer) = open_pair();
            for seq in 0..n {
                writer
                    .write_all(&Pulse::check(seq).encode(Stream::Check))
                    .unwrap();
            }
            drop(writer);
            assert_eq!(pipe.verify().is_ok(), n == CHECKS);
        }
    }

    #[test]
    fn closing_preserves_replacement_and_unrelated_files() {
        let (_home, pipe, _writer) = open_pair();
        let path = pipe.path.join(protocol::PIPE);
        fs::remove_file(&path).unwrap();
        fs::write(&path, b"replacement").unwrap();
        drop(pipe);
        assert_eq!(fs::read(&path).unwrap(), b"replacement");
    }

    #[test]
    fn fast_polling_keeps_the_full_reply_window_and_a_hard_cap() {
        let mut history = History::default();
        let now = Instant::now();
        let ids = [Some(1), None, None, None];
        for seq in 0..=80 {
            history.sample(seq, now + Duration::from_millis(seq * 2), ids);
        }
        let end = now + MAX_AGE;
        assert_eq!(history.resolve(end, Pulse::check(0)).unwrap().ids, ids);
        let later = end + Duration::from_millis(1);
        history.sample(81, later, ids);
        assert!(history.resolve(later, Pulse::check(0)).is_none());
        for seq in 82..=500 {
            history.sample(seq, later, ids);
        }
        assert!(history.sent.len() <= 96);
        assert!(history.resolve(later, Pulse::check(500)).is_some());
    }

    #[test]
    fn remapping_disconnect_and_stale_replies_cannot_vibrate_a_new_device() {
        let mut history = History::default();
        let now = Instant::now();
        history.sample(7, now, [Some(1), Some(2), Some(3), None]);
        history.sample(8, now, [Some(1), Some(5), None, Some(4)]);
        history.sample(9, now, [Some(1), Some(5), Some(3), Some(4)]);
        let demand = history.resolve(now, Pulse::check(7)).unwrap();
        assert_eq!(demand.ids, [Some(1), None, None, None]);
        assert_eq!(demand.expires, now + MAX_AGE);
        assert!(history.resolve(now, Pulse::check(10)).is_none());
        let stop = history
            .resolve(
                now,
                Pulse {
                    sequence: 9,
                    levels: [0; 2],
                },
            )
            .unwrap();
        assert_eq!(stop.levels, [0, 0]);
        assert!(history.resolve(now, Pulse::check(8)).is_none());
        assert!(
            history
                .resolve(now + MAX_AGE + Duration::from_millis(1), Pulse::check(9))
                .is_none()
        );
    }
}
