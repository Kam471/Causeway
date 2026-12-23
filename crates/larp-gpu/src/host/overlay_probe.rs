//! Runtime injected-overlay heartbeat diagnostic (inspired by Darner `9e753c94`).
//!
//! Uses `GetModuleHandleW` only — never loads any DLL — to detect known
//! third-party overlays (RTSS, MSI Afterburner, Discord, Steam, OBS, NVIDIA
//! overlay) and logs once on initial detection and whenever the active set changes.

use std::sync::Mutex;

const KNOWN_OVERLAYS: &[(&str, &str)] = &[
    ("RTSS", "RTSSHooks64.dll"),
    ("RTSS32", "RTSSHooks.dll"),
    ("Afterburner", "MSIAfterburner.dll"),
    ("Discord", "DiscordHook64.dll"),
    ("Steam", "GameOverlayRenderer64.dll"),
    ("OBS", "graphics-hook64.dll"),
    ("NVIDIA Overlay", "nvspcap64.dll"),
];

static LAST_MASK: Mutex<Option<u32>> = Mutex::new(None);

fn format_mask(mask: u32) -> String {
    let names: Vec<&str> = KNOWN_OVERLAYS
        .iter()
        .enumerate()
        .filter(|(i, _)| mask & (1u32 << i) != 0)
        .map(|(_, (label, _))| *label)
        .collect();
    if names.is_empty() {
        "none".to_owned()
    } else {
        names.join(", ")
    }
}

#[cfg(windows)]
fn current_mask() -> u32 {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    let mut mask = 0u32;
    for (i, (_, dll)) in KNOWN_OVERLAYS.iter().enumerate() {
        let wide: Vec<u16> = dll.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: `wide` is NUL-terminated; `GetModuleHandleW` never loads a module.
        if !unsafe { GetModuleHandleW(wide.as_ptr()) }.is_null() {
            mask |= 1u32 << i;
        }
    }
    mask
}

#[cfg(not(windows))]
fn current_mask() -> u32 {
    0
}

/// Logs the currently injected overlay DLLs once on first check and whenever
/// the detected set changes.
pub(crate) fn heartbeat() {
    let mask = current_mask();
    let mut last = LAST_MASK.lock().unwrap_or_else(|e| e.into_inner());
    if should_log(&mut last, mask) {
        if mask == 0 {
            tracing::debug!("overlays: none detected");
        } else {
            tracing::info!(overlays = %format_mask(mask), "overlays: injected modules detected");
        }
    }
}

fn should_log(last: &mut Option<u32>, now: u32) -> bool {
    if *last == Some(now) {
        false
    } else {
        *last = Some(now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{format_mask, should_log};

    #[test]
    fn logs_once_and_on_change() {
        let mut last = None;
        assert!(should_log(&mut last, 0));
        assert!(!should_log(&mut last, 0));
        assert!(should_log(&mut last, 0b0001_0001));
        assert!(!should_log(&mut last, 0b0001_0001));
        assert!(should_log(&mut last, 0b0000_0001));
        assert_eq!(format_mask(0), "none");
        assert_eq!(format_mask(0b0000_0101), "RTSS, Afterburner");
    }
}
