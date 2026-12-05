//! Whether a PlayStation pad is connected, for the runner's prompt choice
//! (`LARP_PROMPTS=auto`): Windows' list of HID devices is read, and a device
//! path naming Sony's vendor id and a pad's product id is a pad (nothing is
//! opened). Sony headphones share the vendor id and are not taken for a pad.
//!
//! The paths are `vid_054c&pid_0ce6` on USB and
//! `vid&0002054c_pid&0ce6` on Bluetooth. A DualSense, a DualSense Edge and a
//! DualShock 4 count; a DualShock 3 does not (its product id is not one of
//! the pads this layer reads).
//!
//! Ported from Causeway (`crates/victory-hle/src/modules/gameinput/playstation.rs`,
//! GPL-3.0), which took it from Darner. Only the presence check is here;
//! larp's pads themselves come from SDL (`super::sdl`).

use std::mem::size_of;

/// Sony's vendor id.
const SONY: u16 = 0x054C;

/// The product ids of the PlayStation pads the layer reads.
fn is_playstation_pad(vendor: u16, product: u16) -> bool {
    vendor == SONY && matches!(product, 0x0CE6 | 0x0DF2 | 0x05C4 | 0x09CC | 0x0BA0)
}

/// The PlayStation pad a HID device path names by its vendor and product id:
/// `vid_054c&pid_0ce6` on USB, `vid&0002054c_pid&0ce6` on Bluetooth.
/// Pure.
fn in_path(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    let hex = |key: &str| -> Option<u16> {
        let at = path.find(key)? + key.len();
        u16::from_str_radix(path.get(at..at + 4)?, 16).ok()
    };
    let vendor = hex("vid_").or_else(|| hex("vid&0002"));
    let product = hex("pid_").or_else(|| hex("pid&"));
    vendor.zip(product).is_some_and(|(v, p)| is_playstation_pad(v, p))
}

/// Whether a PlayStation pad is connected now.
pub(super) fn present() -> bool {
    hid_paths()
        .iter()
        .any(|path| in_path(&String::from_utf16_lossy(path)))
}

/// The device paths of the HID devices present, without terminators.
fn hid_paths() -> Vec<Vec<u16>> {
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
        DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, SP_DEVICE_INTERFACE_DATA,
        SP_DEVICE_INTERFACE_DETAIL_DATA_W, SetupDiDestroyDeviceInfoList,
        SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW,
    };
    use windows_sys::Win32::Devices::HumanInterfaceDevice::HidD_GetHidGuid;
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;

    let mut paths = Vec::new();
    // SAFETY: plain queries into buffers we own; the list is destroyed
    // before returning.
    unsafe {
        let mut guid = std::mem::zeroed();
        HidD_GetHidGuid(&mut guid);
        let set = SetupDiGetClassDevsW(
            &guid,
            std::ptr::null(),
            std::ptr::null_mut(),
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        );
        if set == INVALID_HANDLE_VALUE as isize {
            return paths;
        }
        for index in 0.. {
            let mut interface = SP_DEVICE_INTERFACE_DATA {
                cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
                ..std::mem::zeroed()
            };
            if SetupDiEnumDeviceInterfaces(set, std::ptr::null(), &guid, index, &mut interface) == 0
            {
                break;
            }
            let mut size = 0;
            SetupDiGetDeviceInterfaceDetailW(
                set,
                &interface,
                std::ptr::null_mut(),
                0,
                &mut size,
                std::ptr::null_mut(),
            );
            if size == 0 {
                continue;
            }
            // u64s keep the detail's alignment.
            let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
            let detail = buffer.as_mut_ptr().cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
            (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            if SetupDiGetDeviceInterfaceDetailW(
                set,
                &interface,
                detail,
                size,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            ) == 0
            {
                continue;
            }
            let start = std::ptr::addr_of!((*detail).DevicePath).cast::<u16>();
            let room = (size as usize
                - std::mem::offset_of!(SP_DEVICE_INTERFACE_DETAIL_DATA_W, DevicePath))
                / 2;
            let wide = std::slice::from_raw_parts(start, room);
            let end = wide.iter().position(|&c| c == 0).unwrap_or(room);
            paths.push(wide[..end].to_vec());
        }
        SetupDiDestroyDeviceInfoList(set);
    }
    paths
}

#[cfg(test)]
mod tests {
    use super::{in_path, is_playstation_pad};

    #[test]
    fn sony_pads_are_known_by_vendor_and_product() {
        assert!(is_playstation_pad(0x054C, 0x0CE6));
        assert!(is_playstation_pad(0x054C, 0x0DF2));
        assert!(is_playstation_pad(0x054C, 0x05C4));
        assert!(is_playstation_pad(0x054C, 0x09CC));
        assert!(is_playstation_pad(0x054C, 0x0BA0));
        assert!(!is_playstation_pad(0x054C, 0x0268)); // DualShock 3
        assert!(!is_playstation_pad(0x054C, 0x0CEE)); // Sony headphones
        assert!(!is_playstation_pad(0x045E, 0x0B13)); // an Xbox pad
    }

    #[test]
    fn a_hid_path_names_its_pad_on_usb_and_on_bluetooth() {
        assert!(in_path(r"\\?\hid#vid_054c&pid_0ce6&mi_03#8&1&0000#{4d1e55b2}"));
        assert!(in_path(r"\\?\hid#{00001124-0000-1000-8000-00805f9b34fb}_vid&0002054c_pid&0ce6#9&2&0000"));
        assert!(!in_path(r"\\?\hid#vid_054c&pid_0cee&mi_00#8&1&0000")); // headphones
        assert!(!in_path(r"\\?\hid#vid_045e&pid_0b13&mi_00#8&1&0000")); // Xbox
        assert!(!in_path(""));
    }

    /// Only the first four hex digits after `vid_`/`pid_` are the id.
    #[test]
    fn a_longer_path_is_not_read_past_its_id() {
        assert!(in_path("x_VId_054C_pId_0CE6"));
        assert!(!in_path("vid_054c0"));
        assert!(!in_path("vid_054"));
    }
}
