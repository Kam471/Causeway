#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

/// The Windows script, settings and log model. The Mac launcher shares
/// log handling and runs the model tests without loading any Win32 code.
#[cfg_attr(unix, allow(dead_code))]
mod model;

// The Windows entry point already declares f10. Reuse its typed catalog,
// parser and layout-preserving edits on the Mac and in portable tests.
mod ini_line;
#[cfg(any(target_os = "macos", all(test, target_os = "linux")))]
mod f10;

// Keep the Windows commands at the crate root, including their Tauri macros.
#[cfg(windows)]
include!("windows.rs");

#[cfg(any(target_os = "macos", all(test, target_os = "linux")))]
#[cfg_attr(target_os = "linux", allow(dead_code))]
mod macos;

#[cfg(target_os = "macos")]
fn main() -> anyhow::Result<()> {
    macos::run()
}
