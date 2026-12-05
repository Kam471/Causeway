//! The layer's own options in the file and the menu: what changes what the
//! layer does, rather than a field of the title's settings block.
//!
//! The title's rows are its block's offsets and so live in
//! `larp_game::settings`, which is kept out of git; these rows hold no
//! title data, so they are here, and [`super`] reads both through one
//! [`super::Desc`].
//!
//! Each row is behind a switch that leaves it out of the menu and the file
//! when it is `0`, so that the layer is as it was before the row: the
//! switch is the row's own `switch` field, and [`rows`] is the only reader.
//!
//! Ported from Darner's F1 menu (GPL-3.0), `darner-gpu/src/host/menu.rs`
//! and the modules each row drives.

use larp_game::settings::{Choice, Page, When};

/// What one of the layer's options sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Target {
    /// Hold the title at its menu until the pipelines the list of earlier
    /// runs names are made (`larp_gpu::pipeline::ask_preload`). On is the
    /// layer as it was; off starts the world at once and makes them beside
    /// it.
    PreloadShaders,
    /// The DLSS render preset (model) the feature is made with
    /// (`larp_gpu::dlss::ask_preset`).
    DlssPreset,
    /// DLSS at the output size, in place of the upscaler's render size
    /// (`larp_gpu::dlss::ask_dlaa`).
    Dlaa,
}

impl Target {
    /// The text of what the layer does with this option left at default.
    pub(super) fn layer_default(self) -> Option<&'static str> {
        match self {
            Target::PreloadShaders => Some("on"),
            Target::DlssPreset => Some("M"),
            Target::Dlaa => Some("off"),
        }
    }
}

/// One of the layer's options.
pub(super) struct Setting {
    /// The file's key (ours).
    pub(super) key: &'static str,
    pub(super) page: Page,
    pub(super) label: &'static str,
    /// What it does, in one line.
    pub(super) about: &'static str,
    pub(super) target: Target,
    pub(super) choices: &'static [Choice],
    pub(super) when: When,
    /// `LARP_*`: `0` leaves the row out, so that the layer is as it was.
    pub(super) switch: &'static str,
}

const fn c(text: &'static str, value: f64) -> Choice {
    Choice { text, value }
}

const SWITCH: &[Choice] = &[c("on", 1.0), c("off", 0.0)];

/// The values the DLSS model row stores: 0 asks for the model the mode
/// calls for, a letter's number is that preset (`A` = 1, so `K` = 11).
const DLSS_MODELS: &[Choice] = &[
    c("auto", 0.0),
    c("k", 11.0),
    c("j", 10.0),
    c("m", 13.0),
    c("l", 12.0),
];

/// Every row, in the order of the menu after the title's own rows.
pub(super) const ROWS: &[Setting] = &[
    Setting {
        key: "preload_shaders",
        page: Page::Picture,
        label: "Preload shaders",
        about: "Hold the title at its menu until the pipelines the earlier runs' list names are made, so the world starts without waiting for them. Off starts at once and makes them while you play.",
        target: Target::PreloadShaders,
        choices: SWITCH,
        when: When::Now,
        switch: "LARP_MENU_PRELOAD",
    },
    Setting {
        key: "dlss_model",
        page: Page::Picture,
        label: "DLSS model",
        about: "The DLSS render preset (the model the feature is made with): M is the layer's default; auto takes L at ultra performance, M at performance and K elsewhere (balanced, quality, DLAA), as NVIDIA's own override does.",
        target: Target::DlssPreset,
        choices: DLSS_MODELS,
        when: When::Start("the model is fixed when DLSS makes its feature; the title makes it again at its next frame reset or start"),
        switch: "LARP_MENU_DLSS",
    },
    Setting {
        key: "dlaa",
        page: Page::Picture,
        label: "DLAA",
        about: "DLSS at the output size, with no upscaling: the finest DLSS picture, and the slowest. Beats the upscaler and upscaler mode rows while it is on.",
        target: Target::Dlaa,
        choices: SWITCH,
        when: When::Reset,
        switch: "LARP_MENU_DLSS",
    },
];

/// Whether a switch's value leaves its row in: on unless it is exactly `0`
/// (or `off`, either case); unread is on. Pure.
pub(super) fn on(value: Option<&str>) -> bool {
    !matches!(
        value.map(str::trim),
        Some("0") | Some("off") | Some("OFF") | Some("Off")
    )
}

/// The rows this run offers.
pub(super) fn rows() -> Vec<&'static Setting> {
    ROWS.iter()
        .filter(|row| on(std::env::var(row.switch).ok().as_deref()))
        .collect()
}

/// Gives the layer the value of one of its own options that takes effect
/// while the title runs (`None`: its default).
pub(super) fn ours(target: Target, value: Option<f64>) {
    match target {
        Target::PreloadShaders => larp_gpu::pipeline::ask_preload(value.unwrap_or(1.0) != 0.0),
        Target::DlssPreset => larp_gpu::dlss::ask_preset(value.map(|v| v as u32)),
        Target::Dlaa => larp_gpu::dlss::ask_dlaa(value.unwrap_or(0.0) != 0.0),
    }
}

/// How one of the layer's own options stands, where it can say: a line for
/// the menu, empty with nothing to say.
pub(super) fn status(target: Target) -> String {
    match target {
        Target::PreloadShaders => larp_gpu::pipeline::preload_status(),
        Target::DlssPreset => larp_gpu::dlss::preset_status(),
        Target::Dlaa => larp_gpu::dlss::dlaa_status(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_switch_is_on_unless_it_says_zero() {
        assert!(on(None));
        assert!(on(Some("")));
        assert!(on(Some("1")));
        assert!(!on(Some("0")));
        assert!(!on(Some(" 0 ")));
        assert!(!on(Some("off")));
    }

    #[test]
    fn every_row_holds_a_value_and_names_its_switch() {
        for row in ROWS {
            assert!(!row.choices.is_empty());
            assert!(row.switch.starts_with("LARP_"));
        }
    }
}
