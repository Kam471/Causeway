//! Optional F9 board sensors, inspired by VODKA #4739 (ikurta92-png).
//! All driver access belongs to the existing painting thread. No GPU work,
//! timers, subprocesses or counters are added to the presentation path.
use std::ffi::{CString, c_char, c_void};
use std::ptr::null_mut;
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, DXGI_ERROR_NOT_FOUND, IDXGIFactory1};
use windows_sys::Win32::Foundation::{FreeLibrary, HMODULE};
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Readings {
    pub degrees: Option<i32>,
    pub watts: Option<u32>,
}

impl Readings {
    pub(super) fn text(self) -> Option<String> {
        match (self.degrees, self.watts) {
            (Some(t), Some(w)) => Some(format!("{t} °C    {w} W")),
            (Some(t), None) => Some(format!("{t} °C")),
            (None, Some(w)) => Some(format!("{w} W")),
            (None, None) => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Show {
    Off,
    Temperature,
    Power,
    Both,
}

impl Show {
    fn parse(raw: Option<&str>) -> Self {
        match raw.map(str::trim) {
            Some("1" | "both") => Self::Both,
            Some("temp") => Self::Temperature,
            Some("power") => Self::Power,
            _ => Self::Off,
        }
    }
}

// A remote display can give a single NVIDIA board several DXGI LUIDs.
// Check the active LUID, then use its PCI address with NVML. Enumeration
// indices are unrelated. Keep linked nodes and multiple boards out.
fn candidate(active: u64, nodes: u32, adapters: &[u64]) -> bool {
    active != 0 && nodes == 1 && adapters.contains(&active)
}

fn pci_id(bus: u32, slot: u32, function: u32) -> Option<CString> {
    if bus > 255 || slot > 31 || function > 7 || (bus, slot, function) == (0, 0, 0) {
        return None;
    }
    CString::new(format!("{bus:02x}:{slot:02x}.{function:x}")).ok()
}

fn address(active: u64) -> Option<CString> {
    use windows_sys::Wdk::Graphics::Direct3D::{
        D3DKMT_ADAPTERADDRESS, D3DKMT_CLOSEADAPTER, D3DKMT_OPENADAPTERFROMLUID,
        D3DKMT_QUERYADAPTERINFO, D3DKMTCloseAdapter, D3DKMTOpenAdapterFromLuid,
        D3DKMTQueryAdapterInfo, KMTQAITYPE_ADAPTERADDRESS,
    };
    use windows_sys::Win32::Foundation::LUID;

    let mut request = D3DKMT_OPENADAPTERFROMLUID {
        AdapterLuid: LUID {
            LowPart: active as u32,
            HighPart: (active >> 32) as i32,
        },
        hAdapter: 0,
    };
    // SAFETY: local output, Windows LUID from a live DXGI adapter.
    if unsafe { D3DKMTOpenAdapterFromLuid(&mut request) } != 0 {
        return None;
    }
    let mut address = D3DKMT_ADAPTERADDRESS::default();
    let mut query = D3DKMT_QUERYADAPTERINFO {
        hAdapter: request.hAdapter,
        Type: KMTQAITYPE_ADAPTERADDRESS,
        pPrivateDriverData: (&raw mut address).cast(),
        PrivateDriverDataSize: size_of::<D3DKMT_ADAPTERADDRESS>() as u32,
    };
    // SAFETY: the typed output lives through the synchronous query.
    // Close this temporary handle regardless of the result.
    let result = unsafe {
        let status = D3DKMTQueryAdapterInfo(&mut query);
        D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER {
            hAdapter: request.hAdapter,
        });
        status
    };
    if result != 0 {
        return None;
    }
    pci_id(
        address.BusNumber,
        address.DeviceNumber,
        address.FunctionNumber,
    )
}

fn boards() -> Option<Vec<u64>> {
    // SAFETY: the factory and its adapters stay live for each query.
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.ok()?;
    let mut found = Vec::new();
    for i in 0..64 {
        let adapter = match unsafe { factory.EnumAdapters1(i) } {
            Ok(adapter) => adapter,
            Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => return Some(found),
            Err(_) => return None,
        };
        let desc = unsafe { adapter.GetDesc1() }.ok()?;
        if desc.VendorId == 0x10de {
            found.push(luid(desc.AdapterLuid.LowPart, desc.AdapterLuid.HighPart));
        }
    }
    None
}

fn luid(low: u32, high: i32) -> u64 {
    u64::from(low) | (u64::from(high as u32) << 32)
}

fn degrees(n: i32) -> Option<i32> {
    (-60..=150).contains(&n).then_some(n)
}

fn watts(mw: u32) -> Option<u32> {
    (1..=3_000_000).contains(&mw).then(|| (mw + 500) / 1000)
}

type Card = *mut c_void;
type Global = unsafe extern "C" fn() -> i32;
type Count = unsafe extern "C" fn(*mut u32) -> i32;
type Lookup = unsafe extern "C" fn(*const c_char, *mut Card) -> i32;
type Power = unsafe extern "C" fn(Card, *mut u32) -> i32;
type Degrees = unsafe extern "C" fn(Card, *mut Temperature) -> i32;
type LegacyDegrees = unsafe extern "C" fn(Card, u32, *mut u32) -> i32;

// NVML nvmlTemperature_v1_t. Version occupies the high byte and the
// low 24 bits give the size of this C structure. GPU sensor = 0.
#[repr(C)]
struct Temperature {
    version: u32,
    sensor: i32,
    value: i32,
}

struct Library {
    module: HMODULE,
    shutdown: Option<Global>,
}

impl Drop for Library {
    fn drop(&mut self) {
        // SAFETY: only a matching successful init sets shutdown. No
        // other code retains pointers into the module after drop.
        unsafe {
            if let Some(stop) = self.shutdown {
                stop();
            }
            FreeLibrary(self.module);
        }
    }
}

impl Library {
    fn open() -> Option<Self> {
        let mut path = [0u16; 1024];
        // SAFETY: the length is the number of available UTF-16 units.
        let end = unsafe { GetSystemDirectoryW(path.as_mut_ptr(), path.len() as u32) } as usize;
        if end == 0 || end >= path.len() {
            return None;
        }
        let suffix: Vec<u16> = "\\nvml.dll".encode_utf16().chain([0]).collect();
        path.get_mut(end..end + suffix.len())?
            .copy_from_slice(&suffix);
        // SAFETY: absolute, NUL-terminated system path. Dependencies
        // can only be searched for in the Windows system directory.
        let module =
            unsafe { LoadLibraryExW(path.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
        if module.is_null() {
            return None;
        }
        Some(Self {
            module,
            shutdown: None,
        })
    }
}

struct Device {
    _library: Library,
    card: Card,
    power: Option<Power>,
    modern: Option<Degrees>,
    legacy: Option<LegacyDegrees>,
}

impl Device {
    fn active() -> Option<Self> {
        let device = &crate::host::host()?.device;
        // SAFETY: the host owns this live D3D12 device.
        let (id, nodes) = unsafe { (device.GetAdapterLuid(), device.GetNodeCount()) };
        Self::open(luid(id.LowPart, id.HighPart), nodes)
    }

    fn open(target: u64, nodes: u32) -> Option<Self> {
        if !candidate(target, nodes, &boards()?) {
            return None;
        }
        let pci = address(target)?;
        let mut library = Library::open()?;
        macro_rules! entry {
            ($name:literal,$ty:ty) => {{
                // SAFETY: each literal below is paired with its documented
                // C prototype. The owning Library outlives all calls.
                let raw = unsafe { GetProcAddress(library.module, concat!($name, "\0").as_ptr()) };
                raw.map(|ptr| unsafe {
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(ptr)
                })
            }};
        }
        let init = entry!("nvmlInit_v2", Global)?;
        let stop = entry!("nvmlShutdown", Global)?;
        let count = entry!("nvmlDeviceGetCount_v2", Count)?;
        let lookup = entry!("nvmlDeviceGetHandleByPciBusId_v2", Lookup)?;
        let power = entry!("nvmlDeviceGetPowerUsage", Power);
        let modern = entry!("nvmlDeviceGetTemperatureV", Degrees);
        let legacy = entry!("nvmlDeviceGetTemperature", LegacyDegrees);
        if power.is_none() && modern.is_none() && legacy.is_none() {
            return None;
        }
        let mut n = 0;
        let mut card = null_mut();
        // SAFETY: one shutdown per successful init, including on an
        // ambiguous count or a failed lookup. Out pointers are valid.
        unsafe {
            if init() != 0 {
                return None;
            }
            library.shutdown = Some(stop);
            if count(&mut n) != 0
                || n != 1
                || lookup(pci.as_ptr(), &mut card) != 0
                || card.is_null()
            {
                return None;
            }
        }
        Some(Self {
            _library: library,
            card,
            power,
            modern,
            legacy,
        })
    }

    fn celsius(&self) -> Option<i32> {
        if let Some(temp) = self.modern {
            let mut t = Temperature {
                version: (1 << 24) | size_of::<Temperature>() as u32,
                sensor: 0,
                value: i32::MIN,
            };
            // SAFETY: the matching v1 struct and NVML handle are live.
            if unsafe { temp(self.card, &mut t) } == 0 {
                return degrees(t.value);
            }
        }
        let mut n = 0;
        let old = self.legacy?;
        // SAFETY: the old API accepts sensor 0 and an unsigned output.
        if unsafe { old(self.card, 0, &mut n) } != 0 {
            return None;
        }
        degrees(n.try_into().ok()?)
    }

    fn draw(&self) -> Option<u32> {
        let mut mw = 0;
        let query = self.power?;
        // SAFETY: live NVML handle and writable milliwatt output.
        if unsafe { query(self.card, &mut mw) } != 0 {
            return None;
        }
        watts(mw)
    }

    fn sample(&self, show: Show) -> Readings {
        Readings {
            degrees: if matches!(show, Show::Both | Show::Temperature) {
                self.celsius()
            } else {
                None
            },
            watts: if matches!(show, Show::Both | Show::Power) {
                self.draw()
            } else {
                None
            },
        }
    }
}

#[derive(Default)]
pub(super) struct Sensors {
    current: Option<Device>,
    attempted: bool,
    last: Option<(Instant, Readings)>,
}

impl Sensors {
    pub(super) fn read(&mut self) -> Readings {
        static SHOW: std::sync::LazyLock<Show> = std::sync::LazyLock::new(|| {
            Show::parse(std::env::var("LARP_PANEL_SENSORS").ok().as_deref())
        });
        self.poll(*SHOW, Instant::now(), Device::active)
    }

    fn poll(
        &mut self,
        show: Show,
        now: Instant,
        open: impl FnOnce() -> Option<Device>,
    ) -> Readings {
        if show == Show::Off {
            return Readings::default();
        }
        if !self.attempted {
            self.attempted = true;
            self.current = open();
        }
        if let Some((at, r)) = self.last
            && now.saturating_duration_since(at) < Duration::from_secs(1)
        {
            return r;
        }
        let result = self
            .current
            .as_ref()
            .map_or_else(Readings::default, |d| d.sample(show));
        self.last = Some((now, result));
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn require_an_active_nvidia_adapter_and_a_valid_address() {
        assert_eq!(luid(0, -1), 0xffff_ffff_0000_0000);
        assert!(candidate(9, 1, &[9]));
        assert!(candidate(9, 1, &[3, 9, 5]));
        assert!(!candidate(0, 1, &[0]));
        assert!(!candidate(9, 0, &[9]));
        assert!(!candidate(9, 2, &[9]));
        assert!(!candidate(9, 1, &[1]));
        assert!(!candidate(9, 1, &[]));
        assert_eq!(pci_id(175, 22, 3).unwrap().as_bytes(), b"af:16.3");
        assert_eq!(pci_id(1, 0, 0).unwrap().as_bytes(), b"01:00.0");
        assert_eq!(pci_id(0, 0, 0), None);
        assert_eq!(pci_id(256, 0, 0), None);
        assert_eq!(pci_id(2, 32, 0), None);
        assert_eq!(pci_id(2, 0, 8), None);
    }

    #[test]
    fn the_worker_skips_disabled_probes_and_caches_unavailable_drivers() {
        let t = Instant::now();
        let none = Readings::default();
        let mut sensors = Sensors::default();
        for word in [None, Some("0"), Some("unknown")] {
            assert_eq!(
                sensors.poll(Show::parse(word), t, || panic!("queried when disabled")),
                none
            );
        }
        assert!(!sensors.attempted);
        assert_eq!(Show::parse(Some(" 1 ")), Show::Both);
        assert_eq!(Show::parse(Some("temp")), Show::Temperature);
        assert_eq!(Show::parse(Some("power")), Show::Power);
        assert_eq!(sensors.poll(Show::Both, t, || None), none);
        sensors.last = Some((
            t,
            Readings {
                degrees: Some(57),
                watts: Some(204),
            },
        ));
        assert_eq!(
            sensors
                .poll(Show::Both, t + Duration::from_millis(999), || panic!())
                .watts,
            Some(204)
        );
        assert_eq!(
            sensors.poll(Show::Both, t + Duration::from_secs(1), || panic!(
                "second probe"
            )),
            none
        );
    }

    #[test]
    fn omit_missing_readings_and_reject_invalid_numbers() {
        assert_eq!(size_of::<Temperature>(), 12);
        assert_eq!(watts(u32::MAX), None);
        assert_eq!(watts(0), None);
        assert_eq!(watts(254_499), Some(254));
        assert_eq!(degrees(i32::MIN), None);
        assert_eq!(degrees(250), None);
        let mut r = Readings::default();
        assert_eq!(r.text(), None);
        r.watts = watts(254_500);
        assert_eq!(r.text().as_deref(), Some("255 W"));
        r.degrees = degrees(53);
        assert_eq!(r.text().as_deref(), Some("53 °C    255 W"));
        r.watts = None;
        assert_eq!(r.text().as_deref(), Some("53 °C"));
    }

    #[test]
    #[ignore = "requires one Windows NVIDIA adapter exposing both sensors"]
    fn read_only_driver_cycle() {
        for _ in 0..2 {
            let ids = boards().expect("DXGI enumeration");
            let mut device = ids
                .into_iter()
                .find_map(|id| Device::open(id, 1))
                .expect("NVML for the active PCI device");
            let metrics = device.sample(Show::Both);
            assert!(metrics.watts.is_some() && metrics.degrees.is_some());
            eprintln!(
                "Board sensors {} (new API available: {})",
                metrics.text().unwrap(),
                device.modern.is_some()
            );
            assert_eq!(device.sample(Show::Temperature).watts, None);
            assert_eq!(device.sample(Show::Power).degrees, None);
            assert_eq!(device.sample(Show::Off), Readings::default());
            if device.legacy.is_some() {
                device.modern = None;
                assert!(device.sample(Show::Temperature).degrees.is_some());
            }
        }
    }
}
