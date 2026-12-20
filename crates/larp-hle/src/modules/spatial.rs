//! Opt-in stereo output for static spatial objects in Wine. Inspired by
//! WinMac 9f4adbb9's shared PCM path. Uses only public COM and WASAPI APIs.
#![allow(non_snake_case)]
mod client;
mod endpoint;
mod mix;
mod output;
mod retry;
mod stream;

use larp_pe::ImportSymbol;
use std::{ffi::c_void, ptr};
use windows::Win32::{
    Foundation::E_FAIL,
    Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator},
    System::Com::CLSCTX_ALL,
};
use windows_core::{GUID, HRESULT, IUnknown, Interface, Result};

pub(crate) fn enabled() -> bool {
    std::env::var("LARP_WINE_PCM").as_deref() == Ok("1") && larp_gpu::on_wine()
}

pub(crate) fn retry() -> bool {
    std::env::var("LARP_WINE_SPATIAL_RETRY").as_deref() == Ok("1")
        && larp_gpu::on_wine()
        && !enabled()
}

pub(crate) use retry::probe_counts;

pub(crate) fn follow() -> bool {
    larp_core::switch_on("LARP_WINE_PCM_FOLLOW")
}

pub(crate) fn buffered() -> bool {
    std::env::var("LARP_WINE_PCM_BUFFER").as_deref() == Ok("1")
}

pub(crate) use stream::{probe_drain, probe_refill, probe_reopen};

fn matches_import(dll: &str, symbol: &ImportSymbol) -> bool {
    if !matches!(symbol, ImportSymbol::Name { name, .. } if name == "CoCreateInstance") {
        return false;
    }
    let dll = dll.to_ascii_lowercase();
    dll == "ole32.dll" || (dll.starts_with("api-ms-win-core-com-l") && dll.ends_with(".dll"))
}

/// Called only after the existing host import policy has found a real
/// implementation. Never install a process hook or modify system libraries.
pub(crate) fn import(dll: &str, symbol: &ImportSymbol) -> Option<usize> {
    (matches_import(dll, symbol) && (enabled() || retry())).then_some(create as *const () as usize)
}

type Create = unsafe extern "system" fn(
    *const GUID,
    *mut c_void,
    u32,
    *const GUID,
    *mut *mut c_void,
) -> HRESULT;

unsafe extern "system" fn create(
    class: *const GUID,
    outer: *mut c_void,
    context: u32,
    iid: *const GUID,
    output: *mut *mut c_void,
) -> HRESULT {
    // SAFETY: same ABI and pointer contract as the original import. The
    // system and projection GUIDs and HRESULTs have identical layouts.
    unsafe {
        let status = HRESULT(windows_sys::Win32::System::Com::CoCreateInstance(
            class.cast(),
            outer,
            context,
            iid.cast(),
            output,
        ));
        if status.is_err()
            || !outer.is_null()
            || class.is_null()
            || iid.is_null()
            || output.is_null()
            || (*output).is_null()
            || class.read_unaligned() != MMDeviceEnumerator
        {
            return status;
        }
        let requested = iid.read_unaligned();
        if requested == IMMDeviceEnumerator::IID {
            let original = IMMDeviceEnumerator::from_raw(*output);
            let wrapper: IMMDeviceEnumerator = endpoint::Enumerator(original).into();
            output.write(wrapper.into_raw());
        } else if requested == IUnknown::IID {
            let original = IUnknown::from_raw(*output);
            if let Ok(devices) = original.cast::<IMMDeviceEnumerator>() {
                let wrapper: IMMDeviceEnumerator = endpoint::Enumerator(devices).into();
                let unknown: IUnknown = wrapper.into();
                output.write(unknown.into_raw());
            } else {
                output.write(original.into_raw());
            }
        }
        status
    }
}

/// Exercise the same resolution and COM boundary as Play, including the
/// unmodified host path when the switch is off.
pub(crate) fn test_enumerator() -> Result<IMMDeviceEnumerator> {
    use larp_loader::{ImportResolver, Resolution};
    let name = ImportSymbol::Name {
        hint: 0,
        name: "CoCreateInstance".into(),
    };
    let Resolution::Found { address, .. } =
        crate::HleResolver::default().resolve("ole32.dll", &name)
    else {
        return Err(E_FAIL.into());
    };
    // SAFETY: this named host import and our replacement share the documented
    // ABI. This function is called inside the guest test's COM apartment.
    unsafe {
        let call: Create = std::mem::transmute(address);
        let mut raw = ptr::null_mut();
        call(
            &MMDeviceEnumerator,
            ptr::null_mut(),
            CLSCTX_ALL.0,
            &IMMDeviceEnumerator::IID,
            &mut raw,
        )
        .ok()?;
        if raw.is_null() {
            return Err(E_FAIL.into());
        }
        Ok(IMMDeviceEnumerator::from_raw(raw))
    }
}

pub(crate) fn written() -> u64 {
    output::written()
}

#[test]
fn only_the_named_com_constructor_on_supported_libraries_is_routed() {
    let name = ImportSymbol::Name {
        hint: 0,
        name: "CoCreateInstance".into(),
    };
    assert!(matches_import("Ole32.DLL", &name));
    assert!(matches_import("api-ms-win-core-com-l1-1-1.dll", &name));
    assert!(!matches_import("other.dll", &name));
    assert!(!matches_import("ole32.dll", &ImportSymbol::Ordinal(1)));
    assert!(!matches_import(
        "ole32.dll",
        &ImportSymbol::Name {
            hint: 0,
            name: "CoCreateInstanceEx".into()
        }
    ));
    let resolver = crate::HleResolver::new(crate::HostPolicy::none());
    assert!(resolver.classify("ole32.dll", &name).is_none());
}
