//! Wine 10 and 11 implement FILE_APPEND_DATA with fstat followed by
//! pwrite in NtWriteFile. Even a single write per report can overlap a
//! different writer. A shared advisory byte just beyond 4 GiB serializes
//! cooperating writers without locking any part of a normal report.
//!
//! Only used after formatting a whole record. Never depend on the owner
//! surviving a second fault. If locking is unavailable or contended for
//! too long, still attempt the original single write.
use std::fs::File;
use std::io::Write;
use std::os::windows::io::AsRawHandle;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{ERROR_LOCK_VIOLATION, GetLastError};
use windows_sys::Win32::Storage::FileSystem::{LockFile, UnlockFile};

struct Guard<'a>(&'a File);

impl Drop for Guard<'_> {
    fn drop(&mut self) {
        // SAFETY: we acquired this range through this still-open handle.
        unsafe { UnlockFile(self.0.as_raw_handle(), 0, 1, 1, 0) };
    }
}

fn acquire(file: &File, budget: Duration) -> Option<Guard<'_>> {
    let start = Instant::now();
    for attempt in 0..256 {
        // SAFETY: a valid borrowed file handle. LockFile returns immediately
        // if the byte is already locked. Locking past EOF does not extend it.
        if unsafe { LockFile(file.as_raw_handle(), 0, 1, 1, 0) } != 0 {
            return Some(Guard(file));
        }
        // SAFETY: immediately after the failed lock on this thread.
        if unsafe { GetLastError() } != ERROR_LOCK_VIOLATION || start.elapsed() >= budget {
            return None;
        }
        if attempt < 8 {
            std::thread::yield_now();
        } else {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    None
}

pub(super) fn write(mut file: &File, bytes: &[u8]) {
    let _guard = acquire(file, Duration::from_millis(100));
    let _ = file.write_all(bytes);
}

/// Use the production writer even when no real crash log is configured.
/// Nothing here raises an exception or reads an existing file.
#[cfg(any(test, causeway_loader_probe))]
pub(crate) fn verify_records() -> anyhow::Result<()> {
    use anyhow::{Context, Result, ensure};
    use std::fs::{self, OpenOptions};
    use std::time::{SystemTime, UNIX_EPOCH};

    let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let path = std::env::temp_dir().join(format!(
        "causeway-record-{}-{stamp}.log",
        std::process::id()
    ));
    larp_core::ensure_outside_repo(&path)?;
    let mode = super::RecordMode {
        whole: true,
        wine: crate::on_wine(),
    };
    // Reserve the unique path before racing appends from independent handles.
    File::create_new(&path).context("Create a new synthetic report")?;
    let text = (|| -> Result<String> {
        std::thread::scope(|scope| -> Result<()> {
            let mut workers = Vec::new();
            for id in 0..8 {
                let log = OpenOptions::new().append(true).open(&path)?;
                workers.push(std::thread::Builder::new().spawn_scoped(scope, move || {
                    for tick in 0..32 {
                        super::append_file(&log, tick, id, &format!("worker-{id}-{tick}"), mode);
                        std::thread::yield_now();
                    }
                })?);
            }
            for worker in workers {
                worker
                    .join()
                    .map_err(|_| anyhow::anyhow!("Report worker failed"))?;
            }
            Ok(())
        })?;
        Ok(fs::read_to_string(&path)?)
    })();
    let cleanup = fs::remove_file(&path);
    let text = text?;
    cleanup.context("Remove synthetic report")?;
    let mut lines = text.lines();
    let mut found = std::collections::BTreeSet::new();
    while let Some(header) = lines.next() {
        let body = lines.next().context("Truncated concurrent report")?;
        ensure!(
            found.insert((header.to_owned(), body.to_owned())),
            "Repeated concurrent report"
        );
    }
    ensure!(found.len() == 256, "Incorrect concurrent report count");
    for id in 0..8 {
        for tick in 0..32 {
            ensure!(
                found.contains(&(
                    format!("unix time {tick}, process {id}"),
                    format!("worker-{id}-{tick}")
                )),
                "Concurrent report mismatched its header"
            );
        }
    }
    Ok(())
}

#[test]
fn another_writer_never_waits_for_a_faulted_owner_and_unlock_releases_the_byte() {
    use std::fs::{OpenOptions, remove_file};
    use std::time::{SystemTime, UNIX_EPOCH};
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "causeway-append-{}-{stamp}.log",
        std::process::id()
    ));
    {
        File::create_new(&path).unwrap();
        let writer = || {
            OpenOptions::new()
                .read(!crate::on_wine())
                .append(true)
                .open(&path)
                .unwrap()
        };
        let a = writer();
        let b = writer();
        let first = acquire(&a, Duration::ZERO).expect("lock first file handle");
        assert!(acquire(&b, Duration::ZERO).is_none());
        assert_eq!(a.metadata().unwrap().len(), 0);
        drop(first);
        assert!(acquire(&b, Duration::ZERO).is_some());
        write(&a, b"first\n");
        write(&b, b"second\n");
    }
    let text = std::fs::read_to_string(&path).unwrap();
    remove_file(path).unwrap();
    assert_eq!(text, "first\nsecond\n");
}
