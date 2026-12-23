//! A snapshot of system conditions at launcher poll time. Neither field
//! measures per-frame power, temperature or the cause of a slow frame.
use serde::Serialize;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Power {
    thermal: &'static str,
    low_power: bool,
}

#[cfg(target_os = "macos")]
pub(super) fn read() -> Option<Power> {
    use objc2_foundation::{NSProcessInfo, NSProcessInfoThermalState as State};

    // Both selectors are available before our macOS 13 deployment target.
    let info = NSProcessInfo::processInfo();
    Some(Power {
        thermal: match info.thermalState() {
            State::Nominal => "nominal",
            State::Fair => "fair",
            State::Serious => "serious",
            State::Critical => "critical",
            _ => "unknown",
        },
        low_power: info.isLowPowerModeEnabled(),
    })
}

#[cfg(not(target_os = "macos"))]
pub(super) fn read() -> Option<Power> {
    None
}

#[cfg(test)]
#[test]
fn report_only_system_modes_on_supported_hosts() {
    let sample = read();
    assert_eq!(sample.is_some(), cfg!(target_os = "macos"));
    if let Some(sample) = sample {
        let data = serde_json::to_value(sample).unwrap();
        assert!(data["lowPower"].is_boolean());
        assert!(data["thermal"].is_string());
        assert_eq!(data.as_object().unwrap().len(), 2);
    }
}
