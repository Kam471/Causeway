//! Windows' timeout detection and recovery (TDR) for the host GPU, read once
//! when the host device is made (#1054).
//!
//! With `TdrLevel` 0 a GPU that stops answering is never reset: a slow or
//! hung world frame freezes the whole desktop, and the runtime never sees a
//! device removal it could report. With 1 the timeout is a blue screen. Both
//! are set by hand (often to keep slow frames from being reset), so the log
//! names them; raising `TdrDelay` is what gives slow frames room.

use std::sync::OnceLock;

use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RegGetValueW};

/// Where Windows keeps the values.
const KEY: &str = r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers";

/// The TDR values in the registry; `None` where one is not set and Windows
/// uses its default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Tdr {
    /// 0 off, 1 bugcheck, 2 recover to VGA, 3 recover (the default).
    pub(crate) level: Option<u32>,
    /// Seconds the GPU may take before it counts as hung (default 2).
    pub(crate) delay: Option<u32>,
    /// Seconds a driver call may take (default 5).
    pub(crate) ddi_delay: Option<u32>,
}

impl Tdr {
    pub(crate) fn read() -> Self {
        Tdr {
            level: dword("TdrLevel"),
            delay: dword("TdrDelay"),
            ddi_delay: dword("TdrDdiDelay"),
        }
    }

    /// What a hung GPU would do to the PC with these values, when that is
    /// worse than a device removal the runtime reports.
    pub(crate) fn warning(&self) -> Option<&'static str> {
        match self.level {
            Some(0) => Some(
                "TdrLevel is 0: Windows never resets a hung GPU, so a GPU hang freezes \
                 the whole PC instead of ending the run with a device removal; delete \
                 TdrLevel (or set it to 3) and raise TdrDelay to give slow frames room",
            ),
            Some(1) => Some(
                "TdrLevel is 1: a GPU timeout stops Windows with a blue screen instead \
                 of ending the run with a device removal; delete TdrLevel (or set it \
                 to 3) and raise TdrDelay to give slow frames room",
            ),
            _ => None,
        }
    }
}

/// A DWORD value under [`KEY`]; `None` when it is missing or not a DWORD.
fn dword(name: &str) -> Option<u32> {
    let key = wide(KEY);
    let name = wide(name);
    let mut value = 0u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: `key` and `name` are NUL-terminated UTF-16 strings that outlive
    // the call, and `value` has room for the `size` bytes a DWORD takes.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&raw mut value).cast(),
            &mut size,
        )
    };
    (status == ERROR_SUCCESS).then_some(value)
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn shown(value: Option<u32>) -> String {
    value.map_or_else(|| "default".to_owned(), |v| v.to_string())
}

/// Whether a 'LARP_TDR_ADVICE' value leaves the device-removal advice on:
/// unset is on (the layer's default-on switches: '0' / 'off', trimmed and
/// any case, turn it off; anything else leaves it on).
fn advice_value(raw: Option<&str>) -> bool {
    raw.map_or(true, |v| {
        let v = v.trim();
        v != "0" && !v.eq_ignore_ascii_case("off")
    })
}

/// Whether the device-removal report carries the TDR and shader-heap advice
/// below ('LARP_TDR_ADVICE', read once; from larpcity PR #6875, adapted).
/// Off restores the old report exactly: neither line is said.
pub(crate) fn advice_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| advice_value(std::env::var("LARP_TDR_ADVICE").ok().as_deref()))
}

/// A 'TdrDelay' of this many seconds or more gives slow frames room.
pub(crate) const ROOMY_DELAY: u32 = 10;

/// 'DXGI_ERROR_DEVICE_HUNG': the reason Windows gives the device whose work
/// ran past the timeout.
const DEVICE_HUNG: u32 = 0x887A_0006;

/// 'DXGI_ERROR_DEVICE_RESET': the reason it gives the other devices on a card
/// it reset.
const DEVICE_RESET: u32 = 0x887A_0007;

/// Whether a removal with this reason can be a GPU timeout, which a longer
/// 'TdrDelay' gives room: Windows' reset of a card leaves the device hung or
/// reset, and no other reason. An unknown reason ('None') may be one.
fn may_be_timeout(reason: Option<u32>) -> bool {
    reason.is_none_or(|r| matches!(r, DEVICE_HUNG | DEVICE_RESET))
}

/// Called once when the host device is found removed, with what
/// 'GetDeviceRemovedReason' gave ('None': not known), from larpcity PR
/// #6875 (gamingwithhomie, GPL-3.0-or-later), adapted: this tree had no
/// removal-time TDR advice before (only the start-up 'TdrLevel' warning in
/// 'log'), and it has no 'larp tdr' command, so the line names the value
/// rather than a command. With a short 'TdrDelay' (Windows' default is 2 s)
/// and a reason a timeout leaves, it says how to give slow frames room;
/// with any other reason it says that a longer 'TdrDelay' is not expected
/// to help, so nobody raises it for nothing. Reads only; never changes
/// anything. The caller checks 'advice_on'.
pub(crate) fn note_removal(reason: Option<u32>) {
    let tdr = Tdr::read();
    if !may_be_timeout(reason) {
        tracing::error!(
            reason = %format_args!("{:#010X}", reason.unwrap_or_default()),
            delay = %shown(tdr.delay),
            "device removal with a reason a GPU timeout does not leave (that is \
             {DEVICE_HUNG:#010X} or {DEVICE_RESET:#010X}, with a display driver event 4101 in \
             Windows' System log): a longer TdrDelay is not expected to help this one"
        );
        return;
    }
    if tdr.delay.unwrap_or(2) >= ROOMY_DELAY {
        return;
    }
    tracing::error!(
        delay = %shown(tdr.delay),
        "device removal with a short GPU timeout (TdrDelay): a longer TdrDelay gives slow frames room"
    );
}

/// Logs the values, and warns when a GPU hang would freeze the PC or stop
/// it with a blue screen.
pub(crate) fn log() {
    let tdr = Tdr::read();
    tracing::info!(
        level = %shown(tdr.level),
        delay = %shown(tdr.delay),
        ddi_delay = %shown(tdr.ddi_delay),
        "GPU timeout detection (TdrLevel, TdrDelay, TdrDdiDelay)"
    );
    if let Some(warning) = tdr.warning() {
        tracing::warn!("{warning}");
    }
}

/// Called once from the host's removal path: when LARP_TDR_ADVICE is on,
/// reads the removed device's reason and logs the shader-heap note and the
/// TDR advice. A query with no arguments on the static host's device only
/// reads its state.
pub(crate) fn note_host_removal() {
    if !advice_on() {
        return;
    }
    // SAFETY: the static host outlives the call and the query only reads.
    let reason = crate::host::host()
        .and_then(|host| unsafe { host.device.GetDeviceRemovedReason() }.err())
        .map(|e| e.code().0 as u32);
    crate::nvheap::note_removal();
    note_removal(reason);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level(level: Option<u32>) -> Tdr {
        Tdr {
            level,
            ..Tdr::default()
        }
    }

    #[test]
    fn off_and_bugcheck_warn() {
        assert!(level(Some(0)).warning().unwrap().contains("freezes"));
        assert!(level(Some(1)).warning().unwrap().contains("blue screen"));
    }

    #[test]
    fn recovery_and_the_default_do_not_warn() {
        for l in [None, Some(2), Some(3)] {
            assert_eq!(level(l).warning(), None, "TdrLevel {l:?}");
        }
    }

    #[test]
    fn delay_alone_does_not_warn() {
        let tdr = Tdr {
            level: Some(3),
            delay: Some(60),
            ddi_delay: Some(60),
        };
        assert_eq!(tdr.warning(), None);
    }

    #[test]
    fn a_missing_value_reads_as_the_default() {
        assert_eq!(dword("LarpTestNoSuchValue"), None);
    }

    #[test]
    fn only_a_hung_or_reset_device_may_be_a_timeout() {
        assert!(may_be_timeout(Some(DEVICE_HUNG)));
        assert!(may_be_timeout(Some(DEVICE_RESET)));
        // Removed, driver internal error, invalid call, out of memory.
        for other in [0x887A_0005, 0x887A_0020, 0x887A_0001, 0x8007_000E] {
            assert!(!may_be_timeout(Some(other)), "{other:#010X}");
        }
    }

    #[test]
    fn an_unknown_reason_may_be_a_timeout() {
        assert!(may_be_timeout(None));
    }

    #[test]
    fn the_advice_is_on_unless_turned_off() {
        assert!(advice_value(None));
        assert!(advice_value(Some("1")));
        assert!(advice_value(Some("anything else")));
        assert!(!advice_value(Some("0")));
        assert!(!advice_value(Some("off")));
        assert!(!advice_value(Some(" OFF ")));
    }

    #[test]
    fn shown_names_the_default() {
        assert_eq!(shown(None), "default");
        assert_eq!(shown(Some(60)), "60");
    }
}
