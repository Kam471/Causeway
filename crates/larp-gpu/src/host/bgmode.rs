//! D3D12 background processing mode (`LARP_D3D12_BG_MODE`), from Shiraz 2.7 / VODKA 0.9.0-rc.4.
use super::*;

/// The D3D12 background processing mode asked for (`LARP_D3D12_BG_MODE`):
/// VODKA's values, `default` leaving the driver's own. Shiraz 2.7: unset is
/// `no-work`, where VODKA leaves the driver's (in a 2.6 session on a GTX
/// 1650 the runtime's six "D3D Background Thread"s used 70 to 85% of a core
/// each for minutes in the world, after every pipeline was made).
fn parse_bg_mode(value: Option<&str>) -> Option<D3D12_BACKGROUND_PROCESSING_MODE> {
    match value.map(str::trim) {
        None | Some("") | Some("no-work") => Some(D3D12_BACKGROUND_PROCESSING_MODE_DISABLE_BACKGROUND_WORK),
        Some("default") => None,
        Some("allowed") => Some(D3D12_BACKGROUND_PROCESSING_MODE_ALLOWED),
        Some("no-profiling") => Some(D3D12_BACKGROUND_PROCESSING_MODE_DISABLE_PROFILING_BY_SYSTEM),
        Some(value) => {
            tracing::warn!(value, "Invalid LARP_D3D12_BG_MODE, keeping the D3D12 default");
            None
        }
    }
}

/// Apply the background processing mode only after the title's pipeline
/// jobs drain (`crate::pipeline::make::wait_until_all_made`), so preparation
/// and warmup keep the driver's defaults. Ported from VODKA 0.9.0-rc.4
/// (skuza-oss/vodka, GPL-3.0; first in its v0.7.8, 15449c1f3); the same
/// switch is in Bandaid, funk-larp and larp-more-better. Windows takes
/// `no-work` and `no-profiling` only with Developer Mode on; otherwise the
/// call is refused and nothing changes, which the log says.
pub(crate) fn apply_background_mode(host: &Host) {
    static APPLY: std::sync::Once = std::sync::Once::new();
    APPLY.call_once(|| {
        let asked = std::env::var("LARP_D3D12_BG_MODE").ok();
        let Some(mode) = parse_bg_mode(asked.as_deref()) else { return };
        let value = asked.unwrap_or_else(|| "no-work".to_owned());
        let result = host.device.cast::<ID3D12Device6>().and_then(|device| {
            // SAFETY: a live device, no completion event or output pointer.
            unsafe { device.SetBackgroundProcessingMode(mode, D3D12_MEASUREMENTS_ACTION_KEEP_ALL, None, None) }
        });
        match result {
            Ok(()) => tracing::info!(mode = %value, "D3D12 background processing mode applied"),
            Err(error) => tracing::info!(
                mode = %value,
                hresult = ?error.code(),
                %error,
                "D3D12 background processing mode unchanged. no-work and no-profiling require Developer Mode"
            ),
        }
    });
}

#[test]
fn bg_mode_only_overrides_the_driver_for_explicit_modes() {
    // Shiraz 2.7: unset is no-work; `default` and an invalid value leave the driver's.
    for value in ["default", "invalid"] {
        assert_eq!(parse_bg_mode(Some(value)), None);
    }
    for value in [None, Some(""), Some("no-work")] {
        assert_eq!(parse_bg_mode(value), Some(D3D12_BACKGROUND_PROCESSING_MODE_DISABLE_BACKGROUND_WORK));
    }
    assert_eq!(parse_bg_mode(Some("allowed")), Some(D3D12_BACKGROUND_PROCESSING_MODE_ALLOWED));
    assert_eq!(parse_bg_mode(Some("no-profiling")), Some(D3D12_BACKGROUND_PROCESSING_MODE_DISABLE_PROFILING_BY_SYSTEM));
}
