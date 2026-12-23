//! Test the real loader with the freestanding executable built from
//! probe/threads.cpp. Never take an executable, path or import from the user.
//! The check runs in its own guest-check process. No title is loaded there.
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::thread;

use anyhow::{Context, Result, ensure};
use larp_pe::ImportSymbol;
use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;

use crate::{
    DLL_PROCESS_ATTACH, ImportResolver, LoadedImage, Provenance, Resolution, UnimplementedPolicy,
    load, prepare, threads,
};

const PROGRAM: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/threads.exe"));
const WORKERS: u32 = 4;

extern "system" fn probe_sum(a: u32, b: u32) -> u32 {
    a.wrapping_add(b)
}

struct ProbeHost;

impl ImportResolver for ProbeHost {
    fn resolve(&self, dll: &str, symbol: &ImportSymbol) -> Resolution {
        if dll.eq_ignore_ascii_case("causeway-probe.dll")
            && matches!(symbol, ImportSymbol::Name { name, .. } if name == "probe_sum")
        {
            Resolution::Found {
                address: probe_sum as *const () as usize,
                provenance: Provenance::Hle,
            }
        } else {
            Resolution::Missing
        }
    }
}

pub fn check_loader() -> Result<()> {
    let prepared = prepare(PROGRAM)?;
    let info = &prepared.info;
    ensure!(
        !info.is_dll()
            && info.entry_rva != 0
            && info.has_relocations
            && info.import_count() == 1
            && info
                .tls
                .as_ref()
                .is_some_and(|tls| tls.callback_rvas.len() == 1),
        "Unexpected loader fixture"
    );
    // Fresh, ordinary directory under this guest's temporary folder. Never
    // reuse an older run, overwrite a file or recursively remove a directory.
    let dir = std::env::temp_dir().join(format!(
        "Causeway loader {}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    larp_core::ensure_outside_repo(&dir)?;
    fs::create_dir(&dir).context("Create temporary loader folder")?;
    let path = dir.join(prepared.file_name());
    let mut writer = match fs::File::create_new(&path) {
        Ok(file) => file,
        Err(err) => {
            let _ = fs::remove_dir(&dir);
            return Err(err.into());
        }
    };
    let result = (|| -> Result<()> {
        // Hold an unchanged, verified read-only copy through LoadLibrary.
        writer.write_all(&prepared.bytes)?;
        drop(writer);
        let mut copy = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&path)?;
        let mut actual = vec![0; prepared.bytes.len()];
        copy.read_exact(&mut actual)?;
        ensure!(
            actual == prepared.bytes && copy.metadata()?.len() == actual.len() as u64,
            "The temporary test program changed"
        );
        let image = load(&prepared, &dir)?;
        let result = exercise(&image);
        // SAFETY: exercise joins all its workers before returning, disables
        // thread notices and retains no references to the mapped program.
        unsafe { image.unload() };
        result
    })();
    let removed = fs::remove_file(&path);
    let cleaned = fs::remove_dir(&dir);
    result?;
    removed.context("Remove temporary test program")?;
    cleaned.context("Remove temporary loader folder")?;
    println!("Loader: mapped image, import, entry and static TLS matched on {WORKERS} workers.");
    // A wrong slot at unload can remove the host TLS template. Keep this
    // check after file cleanup. Affected Wine builds can fault before a
    // worker even reaches its start routine.
    thread_local! {
        static HOST_COUNTER: std::cell::Cell<u32> = const { std::cell::Cell::new(7) };
    }
    let previous = HOST_COUNTER.replace(11);
    let worker = thread::Builder::new().spawn(|| HOST_COUNTER.replace(23));
    let initial = worker?
        .join()
        .map_err(|_| anyhow::anyhow!("Host TLS worker failed"))?;
    ensure!(
        initial == 7 && HOST_COUNTER.replace(previous) == 11,
        "Host TLS missing after unload"
    );
    println!("Loader: host worker kept independent storage after unload.");
    crate::crash::wine_append::verify_records()?;
    println!("Loader: 256 synthetic report headers matched their text.");
    Ok(())
}

fn exercise(image: &LoadedImage) -> Result<()> {
    let report = image.bind_imports(&ProbeHost, UnimplementedPolicy::Trap)?;
    ensure!(
        report.hle == 1 && report.missing.is_empty(),
        "Test import binding failed"
    );
    let entry = image.code_address(image.info().entry_rva)?;
    let advance = image
        .export("probe_advance")
        .context("Missing test export")?;
    ensure!(
        advance
            .checked_sub(image.base())
            .and_then(|offset| u32::try_from(offset).ok())
            .is_some_and(|rva| image.code_address(rva).ok() == Some(advance)),
        "Test export outside the mapped code"
    );
    type Entry = unsafe extern "system" fn(*mut std::ffi::c_void) -> u32;
    type Advance = unsafe extern "system" fn(u32) -> u32;
    // SAFETY: the two functions and the TLS callback are from the verified
    // built-in C++ source. The only import is already bound to its matching ABI.
    let (entry, advance) = unsafe {
        image.run_tls_callbacks(DLL_PROCESS_ATTACH);
        (
            std::mem::transmute::<usize, Entry>(entry),
            std::mem::transmute::<usize, Advance>(advance),
        )
    };
    // Use the normal loader's thread callbacks, but no game exit handler.
    // This process can detach explicitly after joining its four workers.
    threads::forward_thread_notices(image.base());
    let result = (|| -> Result<()> {
        // SAFETY: the entry takes a null argument and returns synchronously.
        ensure!(
            unsafe { entry(std::ptr::null_mut()) } == 0,
            "Test entry or process TLS failed"
        );
        thread::scope(|scope| -> Result<()> {
            let mut workers = Vec::new();
            for step in 1..=WORKERS {
                workers.push(thread::Builder::new().spawn_scoped(scope, move || {
                    // SAFETY: the program remains mapped for the entire scope.
                    // Only this worker accesses its copy of the static counter.
                    for i in 0..32 {
                        if unsafe { advance(step) } != 37 + i * step {
                            return false;
                        }
                        thread::yield_now();
                    }
                    true
                })?);
            }
            for worker in workers {
                ensure!(
                    worker.join().unwrap_or(false),
                    "Worker TLS or thread callback failed"
                );
            }
            Ok(())
        })?;
        // SAFETY: workers are joined, the initial thread still owns its copy.
        ensure!(
            unsafe { advance(0) } == 77,
            "Worker changed the initial thread's TLS"
        );
        Ok(())
    })();
    // SAFETY: no worker remains, and process attach ran before the entry.
    unsafe { image.detach() };
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_program_only_imports_the_test_function() {
        let prepared = prepare(PROGRAM).unwrap();
        assert!(prepared.info.has_relocations);
        assert_eq!(prepared.info.import_count(), 1);
        let import = &prepared.info.imports[0];
        let symbol = &import.entries[0].symbol;
        assert!(matches!(
            ProbeHost.resolve(&import.dll, symbol),
            Resolution::Found { .. }
        ));
        assert_eq!(ProbeHost.resolve("other.dll", symbol), Resolution::Missing);
        assert_eq!(
            ProbeHost.resolve(&import.dll, &ImportSymbol::Ordinal(1)),
            Resolution::Missing
        );
        assert_eq!(probe_sum(u32::MAX, 1), 0);
        let mapped = larp_pe::ImageInfo::parse(&prepared.bytes).unwrap();
        assert!(mapped.is_dll());
        assert_eq!(mapped.entry_rva, 0);
        assert_eq!(mapped.import_count(), 0);
        assert_eq!(mapped.tls.unwrap().callbacks_va, 0);
    }
}
