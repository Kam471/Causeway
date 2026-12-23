//! Identify the active x64 translation path from this process. The Wine
//! wrapper and a requested registry setting cannot establish which client
//! loaded. The CrossArch module hint follows vodka-macos ea9df825.
use std::fmt;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Host {
    Native,
    Darwin,
    Linux,
    Other,
    Unreported,
}

impl Host {
    fn wine(system: Option<&[u8]>) -> Self {
        match system {
            Some(b"Darwin") => Self::Darwin,
            Some(b"Linux") => Self::Linux,
            Some(b"") | None => Self::Unreported,
            _ => Self::Other,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Version(u8, u8, Option<u8>);

impl Version {
    // Keep at most Wine's three leading numeric components. Build IDs
    // and custom suffixes can contain local paths and names.
    fn parse(bytes: &[u8]) -> Option<Self> {
        let bytes = bytes.strip_prefix(b"wine-").unwrap_or(bytes);
        let mut it = bytes
            .split(|&b| !b.is_ascii_digit() && b != b'.')
            .next()?
            .split(|&b| b == b'.');
        let part = |v: &[u8]| -> Option<u8> {
            if !(1..=2).contains(&v.len()) {
                return None;
            }
            std::str::from_utf8(v).ok()?.parse().ok()
        };
        let major = part(it.next()?)?;
        let minor = part(it.next()?)?;
        let patch = match it.next() {
            Some(p) => Some(part(p)?),
            None => None,
        };
        (major > 0 && it.next().is_none()).then_some(Self(major, minor, patch))
    }
}

#[derive(Clone, Copy)]
pub struct Process {
    host: Host,
    version: Option<Version>,
    virtual_apple: bool,
    crossarch: bool,
    distinguish: bool,
}

impl Process {
    pub fn apple_wine(self) -> bool {
        if !self.distinguish {
            return self.host != Host::Native && (self.host == Host::Darwin || self.virtual_apple);
        }
        self.host == Host::Darwin
            || (self.host == Host::Unreported && (self.virtual_apple || self.crossarch))
    }

    pub fn rosetta_wine(self) -> bool {
        self.apple_wine() && self.virtual_apple && (!self.distinguish || !self.crossarch)
    }
}

impl fmt::Display for Process {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let host = match self.host {
            Host::Native => return f.write_str("Guest runtime: native Windows."),
            Host::Darwin => "Darwin",
            Host::Linux => "Linux",
            Host::Other => "other",
            Host::Unreported => "unknown",
        };
        f.write_str("Guest runtime: Wine ")?;
        if let Some(Version(major, minor, patch)) = self.version {
            write!(f, "{major}.{minor}")?;
            if let Some(patch) = patch {
                write!(f, ".{patch}")?;
            }
        } else {
            f.write_str("unknown")?;
        }
        let evidence = match (self.crossarch, self.virtual_apple) {
            (true, _) => "CrossArch",
            (_, true) => "VirtualApple",
            _ => "unknown",
        };
        write!(
            f,
            " on {host}, translation hint {evidence}, Rosetta path {}.",
            self.rosetta_wine()
        )
    }
}

#[cfg(windows)]
pub fn process() -> Process {
    static VALUE: std::sync::OnceLock<Process> = std::sync::OnceLock::new();
    *VALUE.get_or_init(detect)
}

#[cfg(windows)]
fn detect() -> Process {
    use std::ffi::{CStr, c_char};
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};

    let mut info = Process {
        host: Host::Native,
        version: None,
        virtual_apple: false,
        crossarch: false,
        distinguish: crate::switch_on("LARP_CROSSARCH_DETECT"),
    };
    // SAFETY: ntdll stays loaded for the process. These two Wine exports
    // have stable C signatures and return pointers to static strings.
    // The translation client is queried by handle only, never loaded here.
    unsafe {
        let ntdll = GetModuleHandleA(c"ntdll.dll".as_ptr().cast());
        if ntdll.is_null() {
            return info;
        }
        let Some(version) = GetProcAddress(ntdll, c"wine_get_version".as_ptr().cast()) else {
            return info;
        };
        let version: unsafe extern "C" fn() -> *const c_char = std::mem::transmute(version);
        let text = version();
        if !text.is_null() {
            info.version = Version::parse(CStr::from_ptr(text).to_bytes());
        }
        let mut system = std::ptr::null();
        let mut release = std::ptr::null();
        if let Some(host) = GetProcAddress(ntdll, c"wine_get_host_version".as_ptr().cast()) {
            type Query = unsafe extern "C" fn(*mut *const c_char, *mut *const c_char);
            let query: Query = std::mem::transmute(host);
            query(&mut system, &mut release);
        }
        info.host = Host::wine((!system.is_null()).then(|| CStr::from_ptr(system).to_bytes()));
        info.virtual_apple = super::virtual_apple();
        info.crossarch = !GetModuleHandleA(c"libcrossarchitecture.dll".as_ptr().cast()).is_null();
    }
    info
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actual_client_wins_over_brand_and_unrelated_hosts() {
        for host in [
            Host::Native,
            Host::Darwin,
            Host::Linux,
            Host::Other,
            Host::Unreported,
        ] {
            for virtual_apple in [false, true] {
                for crossarch in [false, true] {
                    let p = Process {
                        host,
                        version: None,
                        virtual_apple,
                        crossarch,
                        distinguish: true,
                    };
                    let apple = matches!(host, Host::Darwin | Host::Unreported);
                    assert_eq!(p.rosetta_wine(), apple && virtual_apple && !crossarch);
                    assert_eq!(
                        p.apple_wine(),
                        host == Host::Darwin || (apple && (virtual_apple || crossarch))
                    );
                    let old = Process {
                        distinguish: false,
                        ..p
                    };
                    assert_eq!(old.rosetta_wine(), host != Host::Native && virtual_apple);
                    assert_eq!(
                        old.apple_wine(),
                        host != Host::Native && (host == Host::Darwin || virtual_apple)
                    );
                }
            }
        }
    }

    #[test]
    fn numeric_versions_only_and_no_custom_host_strings() {
        for bad in ["-1.0", "0.1", "1", "100.20", "10.0.5.2", "11..2", "11.222"] {
            assert!(Version::parse(bad.as_bytes()).is_none());
        }
        assert_eq!(
            Version::parse(b"10.13 (Staging)"),
            Some(Version(10, 13, None))
        );
        assert_eq!(Host::wine(Some(b"Darwin")), Host::Darwin);
        assert_eq!(Host::wine(Some(b"Linux")), Host::Linux);
        assert_eq!(Host::wine(None), Host::Unreported);
        let p = Process {
            host: Host::wine(Some(b"Private Host")),
            version: Version::parse(b"wine-11.0.1-/private/hidden"),
            virtual_apple: true,
            crossarch: true,
            distinguish: true,
        };
        assert_eq!(
            p.to_string(),
            "Guest runtime: Wine 11.0.1 on other, translation hint CrossArch, Rosetta path false."
        );
        assert_eq!(
            Process {
                host: Host::Native,
                ..p
            }
            .to_string(),
            "Guest runtime: native Windows."
        );
    }
}
