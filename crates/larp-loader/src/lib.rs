//! Runs a title's original x86-64 code natively, inside our process on Windows.
//! Other hosts can prepare images in memory and inspect the resolver contract.
//!
//! Xbox Series X|S executables are x86-64 PE32+ images built for a Zen 2
//! CPU, so the machine code needs no translation. What differs is the
//! platform underneath, so the loader's job is to:
//!
//! 1. [`prepare()`] a lightly patched copy of the image (pure): mark
//!    it as a DLL, remove its entry point and import directory, and detach
//!    its TLS callbacks, so the Windows loader maps it, relocates it,
//!    allocates its static TLS and registers its unwind tables, but runs
//!    none of its code and resolves none of its imports;
//! 2. load that copy as a real module (debuggers, profilers, crash dumps
//!    and stack walks all see it);
//! 3. map the DLLs the title ships beside it the same way
//!    (`load_title_dlls`);
//! 4. bind every import ourselves through an [`ImportResolver`], our
//!    runtime (`larp-hle`), the host or the title's DLLs, and route
//!    anything unresolved to a generated stub that reports exactly what
//!    was called;
//! 5. initialise the title's DLLs, then run TLS callbacks and the entry
//!    point on a thread with the stack size the image asks for; from then
//!    on, pass every thread start and end on to the attached images.

/// `println!`, `eprintln!` and `eprint!` for this crate, over `larp_core::out`: the
/// standard ones panic when the write fails (a closed pipe, a full disk),
/// which from a hook the title calls ends the game. Defined before the
/// modules, so every one of them says its lines through these. `LARP_CONSOLE_SAFE=0`
/// gives back the standard panic. (Tests keep the standard ones.)
#[cfg(all(windows, not(test)))]
#[allow(unused_macros)]
macro_rules! println {
    () => {
        ::larp_core::out::stdout(format_args!(""))
    };
    ($($line:tt)*) => {
        ::larp_core::out::stdout(format_args!($($line)*))
    };
}
#[cfg(all(windows, not(test)))]
macro_rules! eprintln {
    () => {
        ::larp_core::out::stderr(format_args!(""))
    };
    ($($line:tt)*) => {
        ::larp_core::out::stderr(format_args!($($line)*))
    };
}
#[cfg(all(windows, not(test)))]
macro_rules! eprint {
    ($($text:tt)*) => {
        ::larp_core::out::stderr_text(format_args!($($text)*))
    };
}

#[cfg(any(windows, test))]
mod apple;
#[cfg(all(windows, target_arch = "x86_64"))]
pub use apple::check_vector_stores;
#[cfg(windows)]
pub use apple::rosetta_wine;
#[cfg(windows)]
pub mod callhook;
#[cfg(windows)]
mod console_insn;
#[cfg(windows)]
mod crash;
#[cfg(windows)]
mod crash_dump;
#[cfg(windows)]
mod detour;
#[cfg(windows)]
mod hooks;
pub mod prepare;
#[cfg(causeway_loader_probe)]
mod probe;
#[cfg(causeway_loader_probe)]
pub use probe::check_loader;
#[cfg(all(windows, not(causeway_loader_probe)))]
pub fn check_loader() -> anyhow::Result<()> {
    anyhow::bail!("No embedded loader test. Use a guest built by tools/macos/build-guest.sh.")
}
#[cfg(windows)]
pub mod ps5_rumble;
#[cfg(windows)]
mod after;
#[cfg(windows)]
mod relocate;
#[cfg(windows)]
mod replay;
pub mod resolve;
#[cfg(windows)]
mod stacks;
#[cfg(windows)]
mod threads;
#[cfg(windows)]
mod thunks;
#[cfg(windows)]
mod tls;
#[cfg(all(windows, feature = "diagnostics"))]
mod tls_watch;
#[cfg(windows)]
pub mod vehicle_notch;
#[cfg(windows)]
mod windows;

#[cfg(windows)]
pub use crash::{
    locate, log_crash, log_crashes_to, note_title_output, report_crashes, report_unhandled,
};
#[cfg(windows)]
pub use crash_dump::crash_dump_helper;
#[cfg(windows)]
pub use after::call_after;
#[cfg(windows)]
pub use detour::{DetourError, call_site, call_stub, detour, near_data, patch, replace};
pub use prepare::{PrepareError, PreparedImage, prepare, prepare_owned};
#[cfg(windows)]
pub use relocate::{MoveError, Moved, function_ends, move_data};
#[cfg(windows)]
pub use replay::{MAX_ADDED, detour_found, replay_bytes, replay_dirty, replay_for, replay_install, replayed};
#[cfg(windows)]
pub use hooks::{watchdog_heartbeat, watchdog_quit_flag};
pub use resolve::{ImportResolver, Provenance, Resolution};
#[cfg(windows)]
pub use stacks::{dump_stacks, dump_stacks_for_stall, dump_stacks_on_schedule};
#[cfg(windows)]
pub use threads::disable_thread_calls;
#[cfg(windows)]
pub use thunks::UnimplementedPolicy;
#[cfg(windows)]
pub use tls::{Rewrite, before_rewrites, redirect_loads, rewrites_between, title_code_before_tls, title_tls_index};
#[cfg(all(windows, feature = "diagnostics"))]
pub use tls_watch::{TlsWatchCounts, tls_watch_counts};
#[cfg(windows)]
pub use windows::{
    BindReport, LoadedImage, MissingImport, SlotError, WithTitleDlls, load, load_title_dll,
    load_title_dlls,
};

/// Wine exposes its version through ntdll. Used for the in-process dump
/// fallback and when returning an executable's static TLS slot on unload.
#[cfg(windows)]
fn on_wine() -> bool {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    static WINE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *WINE.get_or_init(|| {
        // SAFETY: a NUL-terminated module name; a null handle means no ntdll loaded.
        let ntdll = unsafe { GetModuleHandleW(windows_sys::w!("ntdll.dll")) };
        // SAFETY: `ntdll` is a live module handle here; the name is NUL-terminated.
        !ntdll.is_null()
            && unsafe { GetProcAddress(ntdll, c"wine_get_version".as_ptr().cast()) }.is_some()
    })
}

/// `DLL_PROCESS_ATTACH`, for TLS callbacks.
pub const DLL_PROCESS_ATTACH: u32 = 1;
/// `DLL_PROCESS_DETACH`.
pub const DLL_PROCESS_DETACH: u32 = 0;
