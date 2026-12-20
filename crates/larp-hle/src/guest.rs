//! Device probes for the x64 guest. The regular report is read-only.
//! A separate opt-in test queues silence to the default output. Neither
//! captures audio, reads controls or reports hardware identifiers.
use windows::Win32::Media::Audio::{
    IAudioClient, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize,
};
use windows_sys::Win32::UI::Input::{
    GetRawInputDeviceList, RAWINPUTDEVICELIST, RIM_TYPEHID, RIM_TYPEKEYBOARD, RIM_TYPEMOUSE,
};

mod playback;
mod spatial;

pub use spatial::check as check_spatial;

pub use playback::check as check_audio;

fn with_output<T, E: From<windows::core::Error>>(
    run: impl FnOnce(&IAudioClient) -> Result<T, E>,
) -> Result<T, E> {
    with_endpoint(false, |endpoint| {
        // SAFETY: activate the default output interface inside its COM apartment.
        let client: IAudioClient = unsafe { endpoint.Activate(CLSCTX_ALL, None)? };
        run(&client)
    })
}

fn with_endpoint<T, E: From<windows::core::Error>>(
    spatial_test: bool,
    run: impl FnOnce(&IMMDevice) -> Result<T, E>,
) -> Result<T, E> {
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            // SAFETY: paired with a successful CoInitializeEx on this thread.
            unsafe { CoUninitialize() };
        }
    }
    // SAFETY: query only the default playback endpoint. The COM
    // interfaces used by both checks drop before the apartment.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let _apartment = Apartment;
        let devices: IMMDeviceEnumerator = if spatial_test {
            crate::modules::spatial::test_enumerator()?
        } else {
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?
        };
        let endpoint = devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
        run(&endpoint)
    }
}

fn audio() -> windows::core::Result<String> {
    with_output(|client| {
        // SAFETY: GetMixFormat returns a COM allocation. Copy the packed
        // fields by value and free it before any further fallible calls.
        unsafe {
            let format = client.GetMixFormat()?;
            if format.is_null() {
                return Err(windows::core::Error::empty());
            }
            let (rate, channels, bits) = (
                (*format).nSamplesPerSec,
                (*format).nChannels,
                (*format).wBitsPerSample,
            );
            CoTaskMemFree(Some(format.cast()));
            let mut period = 0;
            let period = match client.GetDevicePeriod(Some(&mut period), None) {
                Ok(()) if period > 0 => {
                    format!(", {:.2} ms default period", period as f64 / 10000.0)
                }
                _ => String::new(),
            };
            Ok(format!(
                "{channels} channels at {rate} Hz, {bits} bits{period}"
            ))
        }
    })
}

fn raw_inputs() -> Option<[usize; 3]> {
    let size = size_of::<RAWINPUTDEVICELIST>() as u32;
    // Devices can change between the size and data calls. Retry once.
    for _ in 0..2 {
        let mut count = 0;
        // SAFETY: null array requests just the count.
        if unsafe { GetRawInputDeviceList(std::ptr::null_mut(), &mut count, size) } != 0
            || count > 4096
        {
            return None;
        }
        if count == 0 {
            return Some([0; 3]);
        }
        let mut devices = vec![RAWINPUTDEVICELIST::default(); count as usize];
        // SAFETY: capacity in count elements matches our allocation.
        let read =
            unsafe { GetRawInputDeviceList(devices.as_mut_ptr(), &mut count, size) } as usize;
        if let Some(list) = devices.get(..read) {
            return Some(
                [RIM_TYPEMOUSE, RIM_TYPEKEYBOARD, RIM_TYPEHID]
                    .map(|kind| list.iter().filter(|d| d.dwType == kind).count()),
            );
        }
    }
    None
}

fn pads() -> Option<u32> {
    use windows_sys::Win32::Foundation::{ERROR_DEVICE_NOT_CONNECTED, FreeLibrary};
    use windows_sys::Win32::System::LibraryLoader::{
        GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
    };
    use windows_sys::Win32::UI::Input::XboxController::XINPUT_CAPABILITIES;
    type Query = unsafe extern "system" fn(u32, u32, *mut XINPUT_CAPABILITIES) -> u32;
    // SAFETY: request the system library only. XInputGetCapabilities
    // has the Query ABI. No function pointer escapes the module's lifetime.
    unsafe {
        let module = LoadLibraryExW(
            windows_sys::w!("xinput1_4.dll"),
            std::ptr::null_mut(),
            LOAD_LIBRARY_SEARCH_SYSTEM32,
        );
        if module.is_null() {
            return None;
        }
        let result =
            GetProcAddress(module, c"XInputGetCapabilities".as_ptr().cast()).and_then(|entry| {
                let query: Query = std::mem::transmute(entry);
                let mut count = 0;
                for slot in 0..4 {
                    let mut caps = XINPUT_CAPABILITIES::default();
                    match query(slot, 0, &mut caps) {
                        0 => count += 1,
                        ERROR_DEVICE_NOT_CONNECTED => {}
                        _ => return None,
                    }
                }
                Some(count)
            });
        FreeLibrary(module);
        result
    }
}

/// A private pipe of synthetic packets from the Mac launcher.
pub fn gamepads() -> std::io::Result<()> {
    crate::modules::gameinput::check_gamepads()
}

/// Missing output and controllers are informational on headless hosts.
pub fn devices() -> std::io::Result<()> {
    match raw_inputs() {
        Some([mouse, keyboard, hid]) => {
            println!("Raw Input: mice {mouse}, keyboards {keyboard}, other HID devices {hid}.")
        }
        None => println!("Raw Input: enumeration unavailable."),
    }
    match pads() {
        Some(n) => println!("XInput: {n} connected slots."),
        None => println!("XInput: capability query unavailable."),
    }
    match audio() {
        Ok(format) => println!("WASAPI: default output, {format}."),
        Err(error) => println!("WASAPI: default output unavailable ({:?}).", error.code()),
    }
    crate::modules::gameinput::verify_input()?;
    println!("Device report and simulated input only. Test playback and controls separately.");
    Ok(())
}
