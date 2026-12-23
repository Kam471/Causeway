//! Wireless DualSense idle auto-power-off (`LARP_DS_IDLE_MINUTES`).
//!
//! Tracks deliberate user activity on a Bluetooth DualSense (sticks outside a
//! rest deadzone of `32`, triggers above `32`, any button/D-pad/mute press, or
//! touchpad touch). Gyroscope and accelerometer noise is explicitly ignored so
//! a pad resting on a vibrating desk still powers off cleanly.
//!
//! When the idle timeout expires on a Bluetooth pad with a known 6-byte
//! address, Windows disconnects the device via `bluetoothapis.dll`
//! (`BluetoothFindFirstRadio` + `IOCTL_BTH_DISCONNECT_DEVICE` `0x0041_000C`),
//! cleanly powering it off. USB pads are never touched.

use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// Stick deviation from center (128) or trigger value ignored as rest noise.
pub(super) const REST_DEADZONE: u8 = 32;
/// Maximum configurable idle timeout (12 hours).
pub(super) const MAX_MINUTES: u32 = 720;

/// Parses `LARP_DS_IDLE_MINUTES` (`0` = off default, clamped `0..=720`).
pub(super) fn parse_minutes(raw: Option<&str>) -> u32 {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        None => 0,
        Some(s) => s.parse::<u32>().map_or(0, |m| m.min(MAX_MINUTES)),
    }
}

/// Configured idle timeout in minutes (`0` = disabled), read once.
pub(super) fn configured_minutes() -> u32 {
    static MINUTES: OnceLock<u32> = OnceLock::new();
    *MINUTES.get_or_init(|| {
        parse_minutes(std::env::var("LARP_DS_IDLE_MINUTES").ok().as_deref())
    })
}

/// Non-motion activity fields extracted from a DualSense input report.
/// Gyroscope and accelerometer values are intentionally omitted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ActivitySnapshot {
    /// Raw left/right stick bytes `[lx, ly, rx, ry]` (center ~128).
    pub sticks: [u8; 4],
    /// Raw trigger bytes `[l2, r2]` (rest 0).
    pub triggers: [u8; 2],
    /// Raw Sony button bytes `[b0, b1, b2]`.
    pub buttons: [u8; 3],
    /// Whether any touchpad finger is currently down.
    pub touch_active: bool,
}

impl ActivitySnapshot {
    /// Whether any control is currently pressed or deflected past [`REST_DEADZONE`].
    pub(super) fn is_active(&self) -> bool {
        if self.sticks.iter().any(|&v| v.abs_diff(128) > REST_DEADZONE) {
            return true;
        }
        if self.triggers.iter().any(|&v| v > REST_DEADZONE) {
            return true;
        }
        // In buttons[0], low nibble is D-pad hat where >= 8 means centred.
        let dpad_pressed = (self.buttons[0] & 0x0F) < 8;
        let face_pressed = (self.buttons[0] & 0xF0) != 0;
        if dpad_pressed || face_pressed || self.buttons[1] != 0 || self.buttons[2] != 0 {
            return true;
        }
        self.touch_active
    }
}

/// Extracts non-motion activity fields from a DualSense HID input report.
pub(super) fn snapshot_from_dualsense_report(
    report: &[u8],
    bluetooth: bool,
) -> Option<ActivitySnapshot> {
    let (sticks, triggers, buttons, touch_offset) = match (*report.first()?, bluetooth) {
        (0x01, false) => (1, 5, 8, Some(33)),
        (0x31, true) => (2, 6, 9, Some(34)),
        (0x01, true) => (1, 8, 5, None),
        _ => return None,
    };
    if report.len() < sticks + 4 || report.len() < triggers + 2 || report.len() < buttons + 3 {
        return None;
    }
    let touch_active = touch_offset.is_some_and(|off| {
        // Each DualSense touch point is 4 bytes; bit 7 of byte 0 is 0 when touching.
        let p0 = report.get(off).is_some_and(|&b| b & 0x80 == 0);
        let p1 = report.get(off + 4).is_some_and(|&b| b & 0x80 == 0);
        p0 || p1
    });
    Some(ActivitySnapshot {
        sticks: [
            report[sticks],
            report[sticks + 1],
            report[sticks + 2],
            report[sticks + 3],
        ],
        triggers: [report[triggers], report[triggers + 1]],
        buttons: [report[buttons], report[buttons + 1], report[buttons + 2]],
        touch_active,
    })
}

/// Per-pad idle timer that ignores gyro/accel noise.
#[derive(Clone, Copy, Debug)]
pub(super) struct IdleTimer {
    timeout: Option<Duration>,
    last_active: Instant,
    fired: bool,
    last_snapshot: Option<ActivitySnapshot>,
}

impl IdleTimer {
    pub(super) fn new(minutes: u32, now: Instant) -> Self {
        let clamped = minutes.min(MAX_MINUTES);
        Self {
            timeout: (clamped > 0).then(|| Duration::from_secs(u64::from(clamped) * 60)),
            last_active: now,
            fired: false,
            last_snapshot: None,
        }
    }

    pub(super) fn reset(&mut self, now: Instant) {
        self.last_active = now;
        self.fired = false;
    }

    /// Feeds one non-motion snapshot. Deliberate activity resets the timer.
    pub(super) fn note_report(&mut self, snap: ActivitySnapshot, now: Instant) {
        let changed_digital = self.last_snapshot.is_some_and(|prev| {
            prev.buttons != snap.buttons || prev.touch_active != snap.touch_active
        });
        if snap.is_active() || changed_digital {
            self.last_active = now;
            self.fired = false;
        }
        self.last_snapshot = Some(snap);
    }

    /// Returns `true` once when the idle timeout has expired.
    pub(super) fn expired(&mut self, now: Instant) -> bool {
        let Some(timeout) = self.timeout else {
            return false;
        };
        if self.fired {
            return false;
        }
        if now.saturating_duration_since(self.last_active) >= timeout {
            self.fired = true;
            return true;
        }
        false
    }
}

/// Disconnects a Bluetooth device by its 6-byte address (stored LSB-first as
/// returned by Sony's pairing feature report `0x09`), powering off a wireless
/// DualSense cleanly. Dynamically loads `bluetoothapis.dll` only when called.
#[cfg(windows)]
pub(super) fn disconnect_bluetooth_device(mac: [u8; 6]) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, FreeLibrary, HANDLE};
    use windows_sys::Win32::System::IO::DeviceIoControl;
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

    const IOCTL_BTH_DISCONNECT_DEVICE: u32 = 0x0041_000C;

    #[repr(C)]
    struct BluetoothFindRadioParams {
        dw_size: u32,
    }

    type FindFirstRadioFn = unsafe extern "system" fn(
        params: *const BluetoothFindRadioParams,
        ph_radio: *mut HANDLE,
    ) -> HANDLE;
    type FindRadioCloseFn = unsafe extern "system" fn(h_find: HANDLE) -> i32;

    if mac == [0; 6] {
        return false;
    }
    let addr = u64::from_le_bytes([mac[0], mac[1], mac[2], mac[3], mac[4], mac[5], 0, 0]);
    let dll: Vec<u16> = "bluetoothapis.dll\0".encode_utf16().collect();
    // SAFETY: dynamically loading a standard Windows system DLL and resolving
    // documented functions; handles and module are released before returning.
    unsafe {
        let module = LoadLibraryW(dll.as_ptr());
        if module.is_null() {
            tracing::warn!("DualSense idle off: bluetoothapis.dll unavailable");
            return false;
        }
        let find_first = GetProcAddress(module, c"BluetoothFindFirstRadio".as_ptr().cast());
        let find_close = GetProcAddress(module, c"BluetoothFindRadioClose".as_ptr().cast());
        let (Some(find_first), Some(find_close)) = (find_first, find_close) else {
            FreeLibrary(module);
            tracing::warn!("DualSense idle off: Bluetooth radio functions missing");
            return false;
        };
        let find_first: FindFirstRadioFn = std::mem::transmute(find_first);
        let find_close: FindRadioCloseFn = std::mem::transmute(find_close);
        let params = BluetoothFindRadioParams {
            dw_size: std::mem::size_of::<BluetoothFindRadioParams>() as u32,
        };
        let mut radio: HANDLE = std::ptr::null_mut();
        let find = find_first(&params, &mut radio);
        if find.is_null() {
            FreeLibrary(module);
            tracing::debug!("DualSense idle off: no Bluetooth radio found");
            return false;
        }
        let mut returned: u32 = 0;
        let ok = DeviceIoControl(
            radio,
            IOCTL_BTH_DISCONNECT_DEVICE,
            std::ptr::addr_of!(addr).cast(),
            std::mem::size_of::<u64>() as u32,
            std::ptr::null_mut(),
            0,
            &mut returned,
            std::ptr::null_mut(),
        ) != 0;
        CloseHandle(radio);
        find_close(find);
        FreeLibrary(module);
        ok
    }
}

#[cfg(not(windows))]
pub(super) fn disconnect_bluetooth_device(_mac: [u8; 6]) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn idle_bt_report() -> [u8; 78] {
        let mut r = [0u8; 78];
        r[0] = 0x31;
        r[2..6].copy_from_slice(&[128, 128, 128, 128]);
        r[9] = 0x08; // D-pad centered
        // Touch points inactive (bit 7 set).
        r[34] = 0x80;
        r[38] = 0x80;
        r
    }

    #[test]
    fn parse_minutes_defaults_off_and_clamps_to_720() {
        assert_eq!(parse_minutes(None), 0);
        assert_eq!(parse_minutes(Some("")), 0);
        assert_eq!(parse_minutes(Some("0")), 0);
        assert_eq!(parse_minutes(Some("invalid")), 0);
        assert_eq!(parse_minutes(Some("15")), 15);
        assert_eq!(parse_minutes(Some(" 720 ")), 720);
        assert_eq!(parse_minutes(Some("9999")), 720);
    }

    #[test]
    fn rest_deadzone_is_32_and_gyro_noise_is_ignored() {
        let mut r = idle_bt_report();
        // Fill gyro & accel bytes with arbitrary changing noise.
        r[17..29].copy_from_slice(&[0xAA; 12]);
        let snap = snapshot_from_dualsense_report(&r, true).unwrap();
        assert!(!snap.is_active());

        // Sticks at 128 +/- 32 remain idle; +/- 33 become active.
        r[2] = 128 + REST_DEADZONE;
        assert!(!snapshot_from_dualsense_report(&r, true).unwrap().is_active());
        r[2] = 128 + REST_DEADZONE + 1;
        assert!(snapshot_from_dualsense_report(&r, true).unwrap().is_active());
        r[2] = 128 - REST_DEADZONE;
        assert!(!snapshot_from_dualsense_report(&r, true).unwrap().is_active());
        r[2] = 128 - REST_DEADZONE - 1;
        assert!(snapshot_from_dualsense_report(&r, true).unwrap().is_active());

        // Triggers at 32 remain idle; 33 become active.
        r[2] = 128;
        r[6] = REST_DEADZONE;
        assert!(!snapshot_from_dualsense_report(&r, true).unwrap().is_active());
        r[6] = REST_DEADZONE + 1;
        assert!(snapshot_from_dualsense_report(&r, true).unwrap().is_active());

        // D-pad press, mute button, and touch point reset activity.
        r[6] = 0;
        r[9] = 0x00; // D-pad up
        assert!(snapshot_from_dualsense_report(&r, true).unwrap().is_active());
        r[9] = 0x08;
        r[11] = 0x04; // Mute
        assert!(snapshot_from_dualsense_report(&r, true).unwrap().is_active());
        r[11] = 0;
        r[34] = 0x01; // Finger down (bit 7 clear)
        assert!(snapshot_from_dualsense_report(&r, true).unwrap().is_active());
    }

    #[test]
    fn timer_ignores_gyro_noise_and_fires_once() {
        let start = Instant::now();
        let mut timer = IdleTimer::new(10, start);
        let mut r = idle_bt_report();
        for i in 0..10 {
            // Change gyro/accel bytes wildly every minute.
            r[17..29].fill(i as u8 * 25);
            let snap = snapshot_from_dualsense_report(&r, true).unwrap();
            timer.note_report(snap, start + Duration::from_secs(i * 60));
            if i < 10 {
                assert!(!timer.expired(start + Duration::from_secs(i * 60)));
            }
        }
        assert!(timer.expired(start + Duration::from_secs(600)));
        assert!(!timer.expired(start + Duration::from_secs(601)));
    }

    #[test]
    fn timer_disabled_at_zero_and_resets_on_activity() {
        let start = Instant::now();
        let mut off = IdleTimer::new(0, start);
        assert!(!off.expired(start + Duration::from_secs(86_400)));

        let mut timer = IdleTimer::new(5, start);
        let mut r = idle_bt_report();
        r[9] = 0x20 | 0x08; // Cross pressed
        timer.note_report(
            snapshot_from_dualsense_report(&r, true).unwrap(),
            start + Duration::from_secs(240),
        );
        assert!(!timer.expired(start + Duration::from_secs(300)));
        assert!(timer.expired(start + Duration::from_secs(540)));
    }
}
