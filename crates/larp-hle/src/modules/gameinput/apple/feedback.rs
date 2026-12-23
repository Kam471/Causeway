//! Commands for the launcher-owned Apple controller motors. The poll
//! thread never does file I/O. The Mac will only act on recent replies.
use super::{Latest, Rumbler, lock};
use larp_core::apple_feedback::{self as protocol, Pulse};
use larp_core::apple_pad::{AGE_MS, CHECKS, Stream, millis};
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_TYPE_PIPE, GetFileType,
};

fn open() -> io::Result<File> {
    let scope = std::env::var(protocol::SCOPE)
        .ok()
        .filter(|s| protocol::valid_scope(s))
        .ok_or_else(|| io::Error::other("Missing Apple feedback session"))?;
    let cache = std::env::var_os("LARP_CACHE_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or_else(|| io::Error::other("Missing Apple feedback cache"))?;
    let file = OpenOptions::new()
        .write(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(cache.join(scope).join(protocol::PIPE))?;
    // SAFETY: the borrowed handle belongs to file. No bytes are written
    // until Wine confirms that the named object is a pipe.
    if unsafe { GetFileType(file.as_raw_handle()) } != FILE_TYPE_PIPE {
        return Err(io::Error::other("Apple feedback requires a pipe"));
    }
    Ok(file)
}

pub(super) fn check() -> io::Result<()> {
    let mut pipe = open()?;
    for sequence in 0..CHECKS {
        pipe.write_all(&Pulse::check(sequence).encode(Stream::Check))?;
    }
    println!("Apple controllers: {CHECKS} synthetic motor replies sent.");
    Ok(())
}

fn sender(mut pipe: File) -> io::Result<mpsc::SyncSender<Pulse>> {
    let (tx, rx) = mpsc::sync_channel::<Pulse>(4);
    std::thread::Builder::new()
        .name("Apple feedback".into())
        .spawn(move || {
            while let Ok(pulse) = rx.recv() {
                let current = rx.try_iter().last().unwrap_or(pulse);
                if pipe.write_all(&current.encode(Stream::Live)).is_err() {
                    tracing::warn!("Apple feedback pipe closed. Controller input stays active.");
                    break;
                }
            }
        })?;
    Ok(tx)
}

pub(super) fn rumbler(latest: Arc<Mutex<Latest>>) -> Rumbler {
    if std::env::var("LARP_APPLE_RUMBLE").as_deref() != Ok("1") {
        return Box::new(|_, _, _| {});
    }
    let tx = match open().and_then(sender) {
        Ok(tx) => tx,
        Err(_) => {
            tracing::warn!("No Apple feedback pipe. Controller input stays active.");
            return Box::new(|_, _, _| {});
        }
    };
    tracing::info!("Apple controller feedback enabled.");
    Box::new(move |slot, left, right| {
        // Hub::rumble sends the same levels to all four slots. A single
        // broadcast prevents four overlapping pulses on the host.
        if slot != 0 {
            return;
        }
        let Some((frame, at)) = lock(&latest).last else {
            return;
        };
        if at.elapsed() <= Duration::from_millis(AGE_MS) && frame.fresh(millis()) {
            // A bounded send. No queue backlog can extend a pulse on the Mac.
            let _ = tx.try_send(Pulse {
                sequence: frame.sequence,
                levels: [left, right],
            });
        }
    })
}
