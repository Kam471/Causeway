//! A conservative, opt-in experiment for a machine where the guest, GPU,
//! CPU translator and desktop all draw from the same physical memory.
use regex::Regex;
use serde::Serialize;
use std::sync::OnceLock;

#[derive(Serialize)]
pub(super) struct Hardware {
    pub report: String,
    pub limits: Option<Limits>,
    #[serde(skip)]
    pub system: System,
}

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct System {
    chip: Option<String>,
    os: Option<String>,
    memory_mib: Option<u64>,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(super) struct Limits {
    pub card_mib: u64,
    pub stream_mib: u64,
    pub workers: u32,
}

impl Hardware {
    /// Show exactly the budgets that Play will send for this profile.
    pub fn for_profile(&self, legacy: bool) -> Self {
        Self {
            report: self.report.clone(),
            system: self.system.clone(),
            limits: self.limits.map(|limits| limits.for_profile(legacy)),
        }
    }
}

impl Limits {
    /// The automatic guest pager has a minimum below which loads can be
    /// retried forever. If that and the GPU margin won't fit, leave the
    /// choice to the pager by omitting the override (zero here).
    pub(super) fn for_profile(mut self, legacy: bool) -> Self {
        use larp_core::config::STREAM_FLOOR_MIB;
        if !legacy {
            self.stream_mib = if self.card_mib < STREAM_FLOOR_MIB + 256 {
                0
            } else {
                self.stream_mib.max(STREAM_FLOOR_MIB)
            };
        }
        self
    }

    /// Lower-only inputs to existing layer controls. Round down in 256 MiB
    /// chunks. Never substitute a guess when the OS cannot supply a value.
    fn from_mac(ram_mib: u64, working_set_mib: u64, logical: u32) -> Option<Self> {
        let card_mib = (ram_mib.checked_mul(2)? / 5).min(working_set_mib) / 256 * 256;
        if card_mib < 1024 || logical == 0 {
            return None;
        }
        Some(Self {
            card_mib,
            stream_mib: (card_mib / 512 * 256).min(4096),
            workers: (logical / 2).clamp(1, 8),
        })
    }
}

pub(super) fn hardware() -> &'static Hardware {
    static INFO: OnceLock<Hardware> = OnceLock::new();
    INFO.get_or_init(|| {
        #[cfg(target_os = "macos")]
        {
            let info = larp_gpu::metal::system_info();
            let limits = info.device.as_ref().filter(|d| d.unified).and_then(|gpu| {
                Limits::from_mac(info.memory_mib?, gpu.working_set_mib, info.logical_cpus?)
            });
            Hardware {
                report: info.to_string(),
                system: System {
                    chip: safe_chip(info.cpu.as_deref()).map(str::to_owned),
                    os: safe_os(info.os.as_deref()).map(str::to_owned),
                    memory_mib: info.memory_mib,
                },
                limits,
            }
        }
        #[cfg(not(target_os = "macos"))]
        Hardware {
            report: "Metal unavailable".into(),
            system: System::default(),
            limits: None,
        }
    })
}

#[test]
fn budget_tracks_memory_and_working_set_without_a_model_allowlist() {
    for (ram, cpu, card, stream, workers) in [
        (8, 8, 3072, 1536, 4),
        (16, 10, 6400, 3072, 5),
        (24, 18, 9728, 4096, 8),
        (64, 32, 26112, 4096, 8),
    ] {
        assert_eq!(
            Limits::from_mac(ram * 1024, ram * 768, cpu),
            Some(Limits {
                card_mib: card,
                stream_mib: stream,
                workers
            })
        );
    }
    assert_eq!(
        Limits::from_mac(32 * 1024, 4120, 1),
        Some(Limits {
            card_mib: 4096,
            stream_mib: 2048,
            workers: 1
        })
    );
    for (ram, working_set, threads) in [
        (0, 4096, 8),
        (8192, 0, 8),
        (8192, 4096, 0),
        (u64::MAX, 4096, 1),
    ] {
        assert_eq!(Limits::from_mac(ram, working_set, threads), None);
    }
}

#[test]
fn small_macs_never_force_a_stream_pool_below_the_pager_minimum() {
    use larp_core::config::STREAM_FLOOR_MIB;
    for ram in [8, 12, 16, 24, 32, 36, 48, 64, 128] {
        for cap in (1024..=(ram * 1024)).step_by(256) {
            let raw = Limits::from_mac(ram * 1024, cap, 10).unwrap();
            assert_eq!(raw.for_profile(true), raw);
            let active = raw.for_profile(false);
            assert_eq!(active.card_mib, raw.card_mib);
            assert_eq!(active.workers, raw.workers);
            assert!(active.stream_mib == 0 || active.stream_mib >= STREAM_FLOOR_MIB);
            assert!(active.stream_mib <= 4096 && active.stream_mib + 256 <= active.card_mib);
            assert_eq!(active.for_profile(false), active);
        }
    }
    let small = Limits::from_mac(8192, 6144, 8).unwrap();
    assert_eq!(small.for_profile(false).stream_mib, 2400);
    assert_eq!(small.for_profile(true).stream_mib, 1536);
    assert_eq!(
        Limits::from_mac(8192, 2048, 8)
            .unwrap()
            .for_profile(false)
            .stream_mib,
        0
    );
}

pub(super) fn source() -> (Option<&'static str>, Option<bool>) {
    let revision = option_env!("CAUSEWAY_MAC_REVISION")
        .filter(|value| value.len() == 40 && value.bytes().all(|b| b.is_ascii_hexdigit()));
    let modified = revision.and(match option_env!("CAUSEWAY_MAC_MODIFIED") {
        Some("0") => Some(false),
        Some("1") => Some(true),
        _ => None,
    });
    (revision, modified)
}

pub(super) fn safe_os(os: Option<&str>) -> Option<&str> {
    let re = Regex::new(r"^[0-9]{1,3}(?:\.[0-9]{1,3}){0,2}$").unwrap();
    os.filter(|s| re.is_match(s))
}

pub(super) fn safe_chip(cpu: Option<&str>) -> Option<&str> {
    let re = Regex::new(r"^M[0-9]{1,3}(?: Pro| Max| Ultra)?(?: \(Virtual\))?$").unwrap();
    cpu?.strip_prefix("Apple ").filter(|s| re.is_match(s))
}

#[test]
fn unrecognized_hardware_names_stay_private() {
    for label in [
        "Apple M2 Pro",
        "Apple M5 Pro",
        "Apple M1 (Virtual)",
        "Apple M10 Ultra",
    ] {
        assert_eq!(safe_chip(Some(label)), label.strip_prefix("Apple "));
    }
    for label in [
        "private",
        "Apple M3 personal",
        "Apple M2 Max\n",
        "15.2\n",
        "15.2 (build)",
    ] {
        assert_eq!(safe_chip(Some(label)), None);
        assert_eq!(safe_os(Some(label)), None);
    }
    assert_eq!(safe_os(Some("15.8.3")), Some("15.8.3"));
}
