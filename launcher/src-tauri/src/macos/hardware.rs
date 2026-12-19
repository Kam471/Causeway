//! A conservative, opt-in experiment for a machine where the guest, GPU,
//! CPU translator and desktop all draw from the same physical memory.
use serde::Serialize;
use std::sync::OnceLock;

#[derive(Serialize)]
pub(super) struct Hardware {
    pub report: String,
    pub limits: Option<Limits>,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(super) struct Limits {
    pub card_mib: u64,
    pub stream_mib: u64,
    pub workers: u32,
}

impl Limits {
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
                limits,
            }
        }
        #[cfg(not(target_os = "macos"))]
        Hardware {
            report: "Metal unavailable".into(),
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
