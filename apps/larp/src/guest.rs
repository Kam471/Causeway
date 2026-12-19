//! A small guest-side test in the actual layer executable. No loader, game
//! files, save paths, driver settings, title imports or hooks are involved.
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result, ensure};
use windows_sys::Win32::System::Diagnostics::Debug::{
    AddVectoredExceptionHandler, EXCEPTION_CONTINUE_EXECUTION, EXCEPTION_CONTINUE_SEARCH,
    EXCEPTION_POINTERS, RaiseException, RemoveVectoredExceptionHandler,
};

use super::cpu_guard::{RequiredIsa, detect_host_features, missing_features};

thread_local! {
    static SLOT: Cell<u32> = const { Cell::new(0) };
}

fn threads() -> Result<()> {
    SLOT.set(17);
    let child = std::thread::Builder::new().spawn(|| {
        let initial = SLOT.replace(42);
        std::thread::yield_now();
        (initial, SLOT.get())
    })?;
    let values = child
        .join()
        .map_err(|_| anyhow::anyhow!("worker panicked"))?;
    ensure!(
        values == (0, 42) && SLOT.get() == 17,
        "TLS values leaked between threads"
    );
    Ok(())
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

pub(super) fn run(graphics: bool, present: bool) -> Result<()> {
    let missing = missing_features(RequiredIsa::X86_64V3, detect_host_features());
    ensure!(
        missing.is_empty(),
        "x86-64-v3 features missing: {}",
        missing.join(", ")
    );
    println!("CPU: the guest reports the layer's x86-64-v3 features.");
    threads().context("Thread and TLS check")?;
    println!("Threads: independent thread-local values matched.");
    exceptions().context("Windows exception check")?;
    println!("Exceptions: a Windows handler received and resumed a test exception.");
    if graphics {
        larp_gpu::guest::check(present)?;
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
            Command::GuestCheck {
                graphics: false,
                present: false
            }
        ));
        assert!(Cli::try_parse_from(["larp", "guest-check", "--present"]).is_ok());
        assert!(Cli::try_parse_from(["larp", "guest-check", "example.exe"]).is_err());
        assert!(Cli::try_parse_from(["larp", "guest-check", "--execute"]).is_err());
    }

    #[test]
    fn worker_has_private_storage() {
        threads().unwrap();
    }
}
