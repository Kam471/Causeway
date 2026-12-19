#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

/// The Windows script, settings and log model. The Mac launcher shares
/// log handling and runs the model tests without loading any Win32 code.
#[cfg_attr(target_os = "macos", allow(dead_code))]
mod model;

// Keep the Windows commands at the crate root, including their Tauri macros.
#[cfg(windows)]
include!("windows.rs");

#[cfg(target_os = "macos")]
mod macos;

#[cfg(target_os = "macos")]
fn main() -> anyhow::Result<()> {
    macos::run()
}
