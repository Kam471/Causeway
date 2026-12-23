//! Test the guest without game files or save paths. The optional loader
//! check only accepts a built-in program compiled from our test source.
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result, ensure};
use windows_sys::Win32::System::Diagnostics::Debug::{
    AddVectoredExceptionHandler, EXCEPTION_CONTINUE_EXECUTION, EXCEPTION_CONTINUE_SEARCH,
    EXCEPTION_POINTERS, RaiseException, RemoveVectoredExceptionHandler,
};
use windows_sys::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

mod files;
mod isa;

#[derive(clap::Args, Debug, Default, PartialEq, Eq)]
pub(super) struct Checks {
    /// Map the embedded test program, bind its import and check static TLS.
    #[arg(long)]
    loader: bool,
    /// Check Unicode paths, file sharing, overlapped reads, mappings and replacement.
    #[arg(long)]
    files: bool,
    /// Test write-watch, physical page aliases, remapping and partial commits.
    #[arg(long)]
    memory: bool,
    /// Report playback format and input device counts without polling controls.
    #[arg(long)]
    devices: bool,
    /// Verify synthetic controller packets sent by the Mac launcher.
    #[arg(long)]
    gamepads: bool,
    /// Stream silence to the default output and check clock progress after restart.
    #[arg(long)]
    audio: bool,
    /// Exercise two static spatial audio objects with silence across two starts.
    #[arg(long)]
    spatial: bool,
    /// Draw and read back a synthetic D3D12 frame and check device support.
    #[arg(long)]
    graphics: bool,
    /// Present four frames and resize twice in a temporary window. Implies --graphics.
    #[arg(long)]
    present: bool,
}

thread_local! {
    static SLOT: Cell<u32> = const { Cell::new(0) };
}

fn counter() -> Result<i64> {
    let mut value = 0;
    // SAFETY: a writable output for the OS counter.
    ensure!(
        unsafe { QueryPerformanceCounter(&mut value) } != 0,
        "performance counter unavailable"
    );
    Ok(value)
}

fn threads() -> Result<i64> {
    let mut frequency = 0;
    // SAFETY: a writable output for the OS frequency.
    ensure!(
        unsafe { QueryPerformanceFrequency(&mut frequency) } != 0 && frequency > 0,
        "performance counter frequency unavailable"
    );
    SLOT.set(17);
    let before = counter()?;
    let child = std::thread::Builder::new().spawn(|| -> Result<_> {
        let initial = SLOT.replace(42);
        let start = counter()?;
        std::thread::sleep(std::time::Duration::from_millis(2));
        Ok((initial, SLOT.get(), start, counter()?))
    })?;
    let (initial, final_value, start, end) = child
        .join()
        .map_err(|_| anyhow::anyhow!("worker panicked"))??;
    ensure!(
        (initial, final_value) == (0, 42) && SLOT.get() == 17,
        "TLS values leaked between threads"
    );
    ensure!(
        before <= start && start < end && end <= counter()?,
        "performance counter stalled or went backwards between threads"
    );
    Ok(frequency)
}

// Application-defined, continuable exception with one private cookie. Never
// handle a hardware exception or a signal from an unrelated component.
const TEST_CODE: u32 = 0xe042_4357;
static SEEN: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn observe(info: *mut EXCEPTION_POINTERS) -> i32 {
    // SAFETY: the OS supplies live exception pointers for the callback.
    let record = unsafe { &*(*info).ExceptionRecord };
    if record.ExceptionCode as u32 == TEST_CODE
        && record.NumberParameters == 1
        && record.ExceptionInformation[0] == std::ptr::addr_of!(SEEN) as usize
    {
        SEEN.store(true, Ordering::Relaxed);
        EXCEPTION_CONTINUE_EXECUTION
    } else {
        EXCEPTION_CONTINUE_SEARCH
    }
}

fn exceptions() -> Result<()> {
    let cookie = std::ptr::addr_of!(SEEN) as usize;
    // SAFETY: observe lives for the process. RaiseException is synchronous,
    // reads one live word and can resume at the following instruction.
    unsafe {
        let registration = AddVectoredExceptionHandler(1, Some(observe));
        ensure!(
            !registration.is_null(),
            "cannot register a vectored exception handler"
        );
        RaiseException(TEST_CODE, 0, 1, &cookie);
        ensure!(
            RemoveVectoredExceptionHandler(registration) != 0,
            "cannot remove test handler"
        );
    }
    ensure!(
        SEEN.swap(false, Ordering::Relaxed),
        "test exception was not delivered"
    );
    Ok(())
}

pub(super) fn run(checks: Checks) -> Result<()> {
    println!("{}", larp_core::virtual_cpu::process());
    isa::check().map_err(anyhow::Error::msg)?;
    println!("CPU: x86-64-v3 arithmetic matched.");
    let frequency = threads().context("Thread, clock and TLS check")?;
    println!(
        "Threads: independent thread-local values matched. Clock advanced across threads (reported frequency {frequency} Hz)."
    );
    exceptions().context("Windows exception check")?;
    println!("Exceptions: a Windows handler received and resumed a test exception.");
    if checks.loader {
        larp_loader::check_loader().context("Synthetic image loader test")?;
    }
    if checks.files {
        files::run().context("Guest file I/O check")?;
    }
    if checks.gamepads {
        larp_hle::guest::gamepads().context("Apple controller test")?;
    }
    if checks.devices {
        larp_hle::guest::devices().context("Synthetic input check")?;
    }
    if checks.audio {
        larp_hle::guest::check_audio()
            .map_err(anyhow::Error::from_boxed)
            .context(
                "Silent playback check failed. Confirm the guest has a default audio output",
            )?;
    }
    if checks.spatial {
        larp_hle::guest::check_spatial()
            .map_err(anyhow::Error::from_boxed)
            .context("Silent spatial audio check failed")?;
    }
    if checks.memory {
        larp_hle::modules::xmem::check_memory()
            .map_err(anyhow::Error::msg)
            .context("Guest memory check")?;
        larp_loader::check_vector_stores().context("Translated vector stores")?;
        larp_hle::modules::gameinput::check_apple_memory().context("Mac memory pressure")?;
    }
    if checks.graphics || checks.present {
        larp_gpu::guest::check(checks.present)?;
    }
    println!("Guest checks passed.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[test]
    fn no_game_path_or_title_arguments() {
        use crate::{Cli, Command};
        assert!(matches!(
            Cli::try_parse_from(["larp", "guest-check"])
                .unwrap()
                .command,
            Command::GuestCheck(checks) if checks == Checks::default()
        ));
        assert!(matches!(
            Cli::try_parse_from(["larp", "guest-check", "--memory", "--devices"])
                .unwrap()
                .command,
            Command::GuestCheck(Checks {
                loader: false,
                files: false,
                memory: true,
                devices: true,
                gamepads: false,
                audio: false,
                spatial: false,
                graphics: false,
                present: false
            })
        ));
        assert!(matches!(
            Cli::try_parse_from(["larp", "guest-check", "--audio"])
                .unwrap()
                .command,
            Command::GuestCheck(Checks {
                audio: true,
                devices: false,
                ..
            })
        ));
        assert!(Cli::try_parse_from(["larp", "guest-check", "--spatial"]).is_ok());
        assert!(Cli::try_parse_from(["larp", "guest-check", "--present"]).is_ok());
        assert!(Cli::try_parse_from(["larp", "guest-check", "--loader"]).is_ok());
        assert!(matches!(
            Cli::try_parse_from(["larp", "guest-check", "--files"])
                .unwrap()
                .command,
            Command::GuestCheck(Checks { files: true, .. })
        ));
        assert!(Cli::try_parse_from(["larp", "guest-check", "--gamepads"]).is_ok());
        assert!(Cli::try_parse_from(["larp", "guest-check", "--gamepads", "existing"]).is_err());
        assert!(Cli::try_parse_from(["larp", "guest-check", "--files", "existing"]).is_err());
        assert!(Cli::try_parse_from(["larp", "guest-check", "--loader", "example.exe"]).is_err());
        assert!(Cli::try_parse_from(["larp", "guest-check", "example.exe"]).is_err());
        assert!(Cli::try_parse_from(["larp", "guest-check", "--execute"]).is_err());
    }

    #[test]
    fn worker_has_private_storage() {
        threads().unwrap();
    }
}
