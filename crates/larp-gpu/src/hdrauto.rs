//! Windows HDR switched on for the game (`LARP_HDR=1`, the launcher's HDR on) on the monitor it shows on
//! (`LARP_MONITOR`, else the primary), when that monitor can show HDR and Windows has it off; switched off
//! again when the game ends ([`restore`]), only if this run turned it on. `LARP_HDR_AUTO=0`/`off`: left as it is.
//! After RHI's HDR Auto-Toggle (RankFTW/RHI, GPL-3.0; its `HdrAutoToggle`); written here against Windows'
//! display-config calls. Ported from `larp-more-better` v0.8.1.

use std::sync::Mutex;

use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW};
use windows::core::BOOL;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Luid {
    low: u32,
    high: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Header {
    kind: u32,
    size: u32,
    adapter: Luid,
    id: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct PathInfo {
    source_adapter: Luid,
    source_id: u32,
    source_mode: u32,
    source_flags: u32,
    target_adapter: Luid,
    target_id: u32,
    target_rest: [u32; 9],
    flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ModeInfo {
    bytes: [u32; 16],
}

#[repr(C)]
struct ColorInfo {
    header: Header,
    value: u32,
    encoding: u32,
    bits: u32,
}

#[repr(C)]
struct ColorState {
    header: Header,
    value: u32,
}

#[repr(C)]
struct SourceName {
    header: Header,
    name: [u16; 32],
}

const QDC_ONLY_ACTIVE_PATHS: u32 = 2;
const GET_SOURCE_NAME: u32 = 1;
const GET_ADVANCED_COLOR_INFO: u32 = 9;
const SET_ADVANCED_COLOR_STATE: u32 = 10;

#[link(name = "user32")]
unsafe extern "system" {
    fn GetDisplayConfigBufferSizes(flags: u32, paths: *mut u32, modes: *mut u32) -> i32;
    fn QueryDisplayConfig(
        flags: u32,
        paths: *mut u32,
        path: *mut PathInfo,
        modes: *mut u32,
        mode: *mut ModeInfo,
        topology: *mut u32,
    ) -> i32;
    fn DisplayConfigGetDeviceInfo(packet: *mut Header) -> i32;
    fn DisplayConfigSetDeviceInfo(packet: *const Header) -> i32;
}

/// The target this run switched HDR on for (to switch it off at the end).
static TURNED_ON: Mutex<Option<(Luid, u32)>> = Mutex::new(None);

/// Whether `LARP_HDR` enables HDR10 output (`1`, `on`, `true`, `yes`, trimmed, any case).
fn parse_hdr_on(value: Option<&str>) -> bool {
    matches!(
        value.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("1" | "on" | "true" | "yes")
    )
}

/// Whether `LARP_HDR_AUTO` is enabled (default ON; `0`/`off`/`false`/`no` disables).
fn parse_hdr_auto_flag(value: Option<&str>) -> bool {
    !matches!(
        value.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("0" | "off" | "false" | "no")
    )
}

/// Whether auto-toggle should run given `LARP_HDR` and `LARP_HDR_AUTO` values.
#[doc(hidden)]
pub fn parse_hdr_auto(hdr: Option<&str>, hdr_auto: Option<&str>) -> bool {
    parse_hdr_on(hdr) && parse_hdr_auto_flag(hdr_auto)
}

/// Selects the GDI device name matching `LARP_MONITOR` (`primary`/`0`/empty, 1-based index, or device name).
fn pick_monitor_device<'a>(asked: &str, monitors: &'a [(String, bool)]) -> Option<&'a str> {
    let asked = asked.trim();
    let primary = || {
        monitors
            .iter()
            .find(|(_, is_primary)| *is_primary)
            .or_else(|| monitors.first())
            .map(|(dev, _)| dev.as_str())
    };
    if asked.is_empty() || asked == "0" || asked.eq_ignore_ascii_case("primary") {
        return primary();
    }
    match asked.parse::<usize>() {
        Ok(n) if (1..=monitors.len()).contains(&n) => Some(monitors[n - 1].0.as_str()),
        Ok(_) => primary(),
        Err(_) => monitors
            .iter()
            .find(|(dev, _)| dev.eq_ignore_ascii_case(asked))
            .map(|(dev, _)| dev.as_str())
            .or_else(primary),
    }
}

/// Resolves the target monitor's GDI device name (`\\.\DISPLAY1`, ...) from `LARP_MONITOR` (else primary).
fn device_for_hdr() -> Option<String> {
    unsafe extern "system" fn each(monitor: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
        // SAFETY: `list` is the Vec passed below, alive for the call.
        let list = unsafe { &mut *(list.0 as *mut Vec<(String, bool)>) };
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        // SAFETY: a structure of the size it names.
        if unsafe { GetMonitorInfoW(monitor, std::ptr::from_mut(&mut info).cast::<MONITORINFO>()) }.as_bool() {
            let len = info.szDevice.iter().position(|&c| c == 0).unwrap_or(info.szDevice.len());
            list.push((
                String::from_utf16_lossy(&info.szDevice[..len]),
                info.monitorInfo.dwFlags & 1 != 0,
            ));
        }
        BOOL(1)
    }
    let mut monitors: Vec<(String, bool)> = Vec::new();
    // SAFETY: the callback writes only into `monitors`, which outlives the call.
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(std::ptr::from_mut(&mut monitors) as isize));
    }
    let asked = std::env::var("LARP_MONITOR").unwrap_or_default();
    pick_monitor_device(&asked, &monitors).map(str::to_owned)
}

/// The active display path whose source is the GDI device `device` (`\\.\DISPLAY1`): its target.
fn target_of(device: &str) -> Option<(Luid, u32)> {
    let (mut np, mut nm) = (0u32, 0u32);
    // SAFETY: Windows' own calls with buffers of the sizes it gives.
    unsafe {
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut np, &mut nm) != 0 {
            return None;
        }
        let mut paths = vec![
            PathInfo {
                source_adapter: Luid::default(),
                source_id: 0,
                source_mode: 0,
                source_flags: 0,
                target_adapter: Luid::default(),
                target_id: 0,
                target_rest: [0; 9],
                flags: 0,
            };
            np as usize
        ];
        let mut modes = vec![ModeInfo { bytes: [0; 16] }; nm as usize];
        if QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut np,
            paths.as_mut_ptr(),
            &mut nm,
            modes.as_mut_ptr(),
            std::ptr::null_mut(),
        ) != 0
        {
            return None;
        }
        for p in &paths[..np as usize] {
            let mut n = SourceName {
                header: Header {
                    kind: GET_SOURCE_NAME,
                    size: size_of::<SourceName>() as u32,
                    adapter: p.source_adapter,
                    id: p.source_id,
                },
                name: [0; 32],
            };
            if DisplayConfigGetDeviceInfo(&mut n.header) != 0 {
                continue;
            }
            let end = n.name.iter().position(|&c| c == 0).unwrap_or(32);
            if String::from_utf16_lossy(&n.name[..end]).eq_ignore_ascii_case(device) {
                return Some((p.target_adapter, p.target_id));
            }
        }
    }
    None
}

/// `(supported, on)` of HDR on a target.
fn state(t: (Luid, u32)) -> Option<(bool, bool)> {
    let mut c = ColorInfo {
        header: Header {
            kind: GET_ADVANCED_COLOR_INFO,
            size: size_of::<ColorInfo>() as u32,
            adapter: t.0,
            id: t.1,
        },
        value: 0,
        encoding: 0,
        bits: 0,
    };
    // SAFETY: a packet of the size it says.
    (unsafe { DisplayConfigGetDeviceInfo(&mut c.header) } == 0).then_some((c.value & 1 != 0, c.value & 2 != 0))
}

fn set(t: (Luid, u32), on: bool) -> bool {
    let s = ColorState {
        header: Header {
            kind: SET_ADVANCED_COLOR_STATE,
            size: size_of::<ColorState>() as u32,
            adapter: t.0,
            id: t.1,
        },
        value: u32::from(on),
    };
    // SAFETY: a packet of the size it says.
    unsafe { DisplayConfigSetDeviceInfo(&s.header) == 0 }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StartOutcome {
    Enabled,
    Refused,
    AlreadyOn,
    Unsupported,
    Unread,
}

fn apply_start<T: Copy>(
    turned_on: &mut Option<T>,
    target: T,
    color_state: Option<(bool, bool)>,
    set_on: impl FnOnce(T, bool) -> bool,
) -> StartOutcome {
    match color_state {
        Some((true, false)) => {
            if set_on(target, true) {
                *turned_on = Some(target);
                StartOutcome::Enabled
            } else {
                StartOutcome::Refused
            }
        }
        Some((false, _)) => StartOutcome::Unsupported,
        Some((true, true)) => StartOutcome::AlreadyOn,
        None => StartOutcome::Unread,
    }
}

fn apply_restore<T>(turned_on: &mut Option<T>, set_on: impl FnOnce(T, bool) -> bool) -> bool {
    if let Some(target) = turned_on.take() {
        set_on(target, false)
    } else {
        false
    }
}

/// At the start, before the swap chain is made: Windows HDR on for the game's monitor if the game is to
/// show HDR, the monitor can, and it is off. Safe to call more than once (runs at most once per process).
pub fn start() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(start_once);
}

fn start_once() {
    let hdr = std::env::var("LARP_HDR").ok();
    let hdr_auto = std::env::var("LARP_HDR_AUTO").ok();
    if !parse_hdr_auto(hdr.as_deref(), hdr_auto.as_deref()) {
        return;
    }
    let Some(device) = device_for_hdr() else {
        tracing::info!("HDR auto-toggle: no monitor found; Windows HDR left as it is");
        return;
    };
    let Some(t) = target_of(&device) else {
        tracing::info!(device, "HDR auto-toggle: the monitor's display path not found; Windows HDR left as it is");
        return;
    };
    let outcome = {
        let mut slot = TURNED_ON.lock().unwrap_or_else(|e| e.into_inner());
        apply_start(&mut slot, t, state(t), set)
    };
    match outcome {
        StartOutcome::Enabled => {
            tracing::info!(
                device,
                "HDR auto-toggle: Windows HDR switched on for the game (off again when it ends; LARP_HDR_AUTO=0 leaves it)"
            );
            // The display takes a moment to change mode.
            std::thread::sleep(std::time::Duration::from_millis(1500));
        }
        StartOutcome::Refused => tracing::warn!(device, "HDR auto-toggle: Windows refused to switch HDR on"),
        StartOutcome::Unsupported => {
            tracing::info!(device, "HDR auto-toggle: this monitor cannot show HDR; the game runs in SDR")
        }
        StartOutcome::AlreadyOn => tracing::info!(device, "HDR auto-toggle: Windows HDR already on"),
        StartOutcome::Unread => tracing::info!(device, "HDR auto-toggle: the monitor's HDR state not read"),
    }
}

/// At the end: Windows HDR off again if [`start`] switched it on.
pub fn restore() {
    let mut slot = TURNED_ON.lock().unwrap_or_else(|e| e.into_inner());
    let _ = apply_restore(&mut slot, set);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts() {
        assert_eq!(size_of::<Header>(), 20);
        assert_eq!(size_of::<PathInfo>(), 72);
        assert_eq!(size_of::<ModeInfo>(), 64);
        assert_eq!(size_of::<ColorInfo>(), 32);
        assert_eq!(size_of::<ColorState>(), 24);
        assert_eq!(size_of::<SourceName>(), 84);
    }

    #[test]
    fn hdr_auto_switch_parsing() {
        // Off whenever LARP_HDR is not enabled.
        for off in [None, Some(""), Some("0"), Some("off"), Some("false")] {
            assert!(!parse_hdr_auto(off, None), "hdr={off:?}");
            assert!(!parse_hdr_auto(off, Some("1")), "hdr={off:?}");
        }
        // Default ON when LARP_HDR is on.
        for on in ["1", " 1 ", "on", "ON", "true", "yes"] {
            assert!(parse_hdr_auto(Some(on), None), "hdr={on:?}");
            assert!(parse_hdr_auto(Some(on), Some("")), "hdr={on:?}");
            assert!(parse_hdr_auto(Some(on), Some("1")), "hdr={on:?}");
            assert!(parse_hdr_auto(Some(on), Some("on")), "hdr={on:?}");
            for disable in ["0", " 0 ", "off", "OFF", "false", "no"] {
                assert!(!parse_hdr_auto(Some(on), Some(disable)), "hdr={on:?} auto={disable:?}");
            }
        }
    }

    #[test]
    fn pick_monitor_device_matches_index_name_and_primary() {
        let monitors = [
            (r"\\.\DISPLAY1".to_owned(), false),
            (r"\\.\DISPLAY2".to_owned(), true),
        ];
        assert_eq!(pick_monitor_device("", &monitors), Some(r"\\.\DISPLAY2"));
        assert_eq!(pick_monitor_device("primary", &monitors), Some(r"\\.\DISPLAY2"));
        assert_eq!(pick_monitor_device("0", &monitors), Some(r"\\.\DISPLAY2"));
        assert_eq!(pick_monitor_device("1", &monitors), Some(r"\\.\DISPLAY1"));
        assert_eq!(pick_monitor_device(r" \\.\display1 ", &monitors), Some(r"\\.\DISPLAY1"));
        assert_eq!(pick_monitor_device("9", &monitors), Some(r"\\.\DISPLAY2"));
        assert_eq!(pick_monitor_device(r"\\.\DISPLAY9", &monitors), Some(r"\\.\DISPLAY2"));
        assert_eq!(pick_monitor_device("", &[]), None);
    }

    #[test]
    fn hdr_auto_state_machine_restores_only_if_this_run_enabled_it() {
        let target = (Luid { low: 1, high: 0 }, 42u32);

        // Supported and currently off -> enables and restores once.
        let mut slot = None;
        let mut calls = Vec::new();
        assert_eq!(
            apply_start(&mut slot, target, Some((true, false)), |t, on| {
                calls.push((t, on));
                true
            }),
            StartOutcome::Enabled
        );
        assert_eq!(slot, Some(target));
        assert!(apply_restore(&mut slot, |t, on| {
            calls.push((t, on));
            true
        }));
        assert_eq!(slot, None);
        assert!(!apply_restore(&mut slot, |t, on| {
            calls.push((t, on));
            true
        }));
        assert_eq!(calls, vec![(target, true), (target, false)]);

        // Already on -> never toggles and restore is a no-op.
        let mut slot = None;
        let mut calls = Vec::new();
        assert_eq!(
            apply_start(&mut slot, target, Some((true, true)), |t, on| {
                calls.push((t, on));
                true
            }),
            StartOutcome::AlreadyOn
        );
        assert_eq!(slot, None);
        assert!(!apply_restore(&mut slot, |t, on| {
            calls.push((t, on));
            true
        }));
        assert!(calls.is_empty());

        // Unsupported or unread or refused -> never records target, restore is a no-op.
        for (st, refused, expected) in [
            (Some((false, false)), false, StartOutcome::Unsupported),
            (None, false, StartOutcome::Unread),
            (Some((true, false)), true, StartOutcome::Refused),
        ] {
            let mut slot = None;
            assert_eq!(apply_start(&mut slot, target, st, |_, _| !refused), expected);
            assert_eq!(slot, None);
            assert!(!apply_restore(&mut slot, |_, _| true));
        }
    }
}
