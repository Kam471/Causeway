//! Decide once, on the actual device before the first translation. Software
//! intersection reads the original node format. Sending its builder calls
//! to the host DXR path would leave those nodes absent or in the wrong format.
use crate::d3dmetal::{self, Backend};
use windows::Win32::Graphics::Direct3D12::D3D12_RAYTRACING_TIER_1_1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Path {
    Hardware,
    Software,
    Reduced,
    Missing,
}

impl Path {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Hardware => "hardware",
            Self::Software => "software",
            Self::Reduced => "reduced",
            Self::Missing => "unavailable",
        }
    }
}

fn select(dxr: bool, metal: bool, enabled: bool, soft: Option<&str>, reduced: bool) -> Path {
    let forced = super::soft_rt_flag(soft);
    let default = soft.is_none_or(|s| s.trim().is_empty());
    if metal && enabled && (forced || (!dxr && default && !reduced)) {
        Path::Software
    } else if dxr {
        Path::Hardware
    } else if reduced || forced {
        // The legacy override avoids exit 78, but the original builder is
        // still suppressed. Don't count that as the full software path.
        Path::Reduced
    } else {
        Path::Missing
    }
}

pub(crate) fn resolve(caps: &crate::hostcaps::Caps) -> Path {
    select(
        caps.rt_tier >= D3D12_RAYTRACING_TIER_1_1.0,
        d3dmetal::backend() == Backend::D3DMetal,
        crate::switch_on("LARP_METAL_AUTO_RT"),
        std::env::var("LARP_SOFT_RT").ok().as_deref(),
        super::allow_no_rt_flag(std::env::var("LARP_ALLOW_NO_RT").ok().as_deref()),
    )
}

pub(crate) fn configure(caps: &crate::hostcaps::Caps) -> Path {
    let path = resolve(caps);
    if path == Path::Software {
        larp_shader::emit::enable_metal_software_bvh();
        tracing::info!(
            "D3DMetal: using the original structure builder and translated software ray walks"
        );
    }
    path
}

#[test]
fn only_the_selected_metal_profile_switches_builder_and_walks_together() {
    use Path::*;
    for dxr in [false, true] {
        for (metal, enabled) in [(false, false), (false, true), (true, false)] {
            assert_eq!(
                select(dxr, metal, enabled, None, false),
                if dxr { Hardware } else { Missing }
            );
            assert_ne!(select(dxr, metal, enabled, Some("1"), false), Software);
        }
        assert_eq!(select(dxr, true, true, Some("1"), false), Software);
        assert_eq!(
            select(dxr, true, true, Some("0"), false),
            if dxr { Hardware } else { Missing }
        );
        assert_eq!(
            select(dxr, true, true, None, true),
            if dxr { Hardware } else { Reduced }
        );
        for unset in [None, Some(" "), Some("")] {
            assert_eq!(
                select(dxr, true, true, unset, false),
                if dxr { Hardware } else { Software }
            );
        }
    }
}
