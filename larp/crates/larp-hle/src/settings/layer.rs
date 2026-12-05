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
    /// A LOD bias added to every sampler the title makes
    /// (`larp_gpu::miplod`).
    MipBias,
    /// The frame-rate cap, written to the title row keyed `frame_rate` (its
    /// field is taken over at load, so no offset is kept here): this row
    /// offers `none` and rates above 60, which the title's own row does not.
    FrameRate,
    /// Sets every option of the file back to its default: an action, not a
    /// value.
    ResetAll,
}

impl Target {
    /// The text of what the layer does with this option left at default;
    /// `None` for an action, which has no value.
    pub(super) fn layer_default(self) -> Option<&'static str> {
        match self {
            Target::PreloadShaders => Some("on"),
            Target::DlssPreset => Some("M"),
            Target::Dlaa => Some("off"),
            Target::MipBias => Some("off"),
            // The title's own saved cap.
            Target::FrameRate => None,
            Target::ResetAll => None,
        }
    }

    /// Whether the row runs something on Confirm instead of holding a value.
    pub(super) fn is_action(self) -> bool {
        self == Target::ResetAll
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
    /// An environment variable that sets the same thing and wins over the
    /// file, for a row that takes over a title field (else `None`).
    pub(super) env: Option<&'static str>,
    /// The key of the row this one is shown after, so that a layer row sits
    /// beside its kin (`None`: after the title's rows).
    pub(super) after: Option<&'static str>,
    /// `LARP_*`: `0` leaves the row out, so that the layer is as it was.
    pub(super) switch: &'static str,
}

impl Setting {
    /// The row runs something on Confirm, in place of holding a value.
    pub(super) fn is_action(&self) -> bool {
        self.target.is_action()
    }

    /// The title row whose field this row takes the place of, if any: one
    /// field, one row in the menu and the file.
    pub(super) fn takes_over(&self) -> Option<&'static str> {
        matches!(self.target, Target::FrameRate).then_some("frame_rate")
    }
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

/// The values of the LOD bias row that are not offsets: `f64` choices
/// cannot be an enum, so two numbers above any offset's range name the two
/// automatic modes.
const MIP_AUTO: f64 = 1000.0;
const MIP_AUTO_SOFT: f64 = 1001.0;

const MIP_BIAS: &[Choice] = &[
    c("auto", MIP_AUTO),
    c("auto-soft", MIP_AUTO_SOFT),
    c("-3", -3.0),
    c("-2.75", -2.75),
    c("-2.5", -2.5),
    c("-2.25", -2.25),
    c("-2", -2.0),
    c("-1.75", -1.75),
    c("-1.5", -1.5),
    c("-1.25", -1.25),
    c("-1", -1.0),
    c("-0.75", -0.75),
    c("-0.5", -0.5),
    c("-0.25", -0.25),
    c("0", 0.0),
    c("0.25", 0.25),
    c("0.5", 0.5),
    c("0.75", 0.75),
    c("1", 1.0),
];

/// The frame-rate cap: the title's three, `none` (its own sync interval
/// then sets the rate), and the two rates a fast monitor wants.
const FRAME_RATES: &[Choice] = &[
    c("none", 0.0),
    c("30", 30.0),
    c("40", 40.0),
    c("60", 60.0),
    c("120", 120.0),
    c("144", 144.0),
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
        env: None,
        after: None,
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
        env: None,
        after: Some("upscaler_mode"),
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
        env: None,
        after: Some("dlss_model"),
        switch: "LARP_MENU_DLSS",
    },
    Setting {
        key: "texture_lod_bias",
        page: Page::Picture,
        label: "Texture LOD bias",
        about: "A texture level bias added to every sampler the title makes (below 0 sharper, above 0 blurrier). auto is NVIDIA's DLSS advice, log2(render/output) - 1; auto-soft is log2(render/output). Samplers made from now on.",
        target: Target::MipBias,
        choices: MIP_BIAS,
        when: When::Now,
        env: None,
        after: Some("texture_detail"),
        switch: "LARP_MENU_LOD_BIAS",
    },
    Setting {
        key: "frame_rate",
        page: Page::Picture,
        label: "Frame-rate cap",
        about: "Frames a second the title aims for: the frame interval it asks for and the least step of its game clock. `none` leaves it to the display's sync interval.",
        target: Target::FrameRate,
        choices: FRAME_RATES,
        when: When::Now,
        env: Some("LARP_FRAME_RATE"),
        after: Some("resolution"),
        switch: "LARP_MENU_FPS",
    },
    Setting {
        key: "reset_all",
        page: Page::Picture,
        label: "Reset all to defaults",
        about: "Sets every option in the file back to default, which leaves the title's own values (the layer's, for its own options). Enter asks again, then does it.",
        target: Target::ResetAll,
        choices: &[],
        when: When::Now,
        env: None,
        after: None,
        switch: "LARP_MENU_RESET",
    },
];

/// Whether a switch's value leaves its row in: on unless it is exactly `0`
/// or `off` (either case); unread is on. Pure.
pub(super) fn on(value: Option<&str>) -> bool {
    match value.map(str::trim) {
        None => true,
        Some(v) => v != "0" && !v.eq_ignore_ascii_case("off"),
    }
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
        Target::MipBias => larp_gpu::miplod::ask(mode_of(value.unwrap_or(0.0))),
        // Written to the title's field; its target was resolved at load.
        Target::FrameRate => {}
        Target::ResetAll => {}
    }
}

/// A LOD bias row's value as its mode.
fn mode_of(value: f64) -> larp_gpu::miplod::Mode {
    if (value - MIP_AUTO).abs() < 1e-9 {
        larp_gpu::miplod::Mode::Auto
    } else if (value - MIP_AUTO_SOFT).abs() < 1e-9 {
        larp_gpu::miplod::Mode::AutoSoft
    } else {
        larp_gpu::miplod::Mode::Offset(value as f32)
    }
}

/// How one of the layer's own options stands, where it can say: a line for
/// the menu, empty with nothing to say.
pub(super) fn status(target: Target) -> String {
    match target {
        Target::PreloadShaders => larp_gpu::pipeline::preload_status(),
        Target::DlssPreset => larp_gpu::dlss::preset_status(),
        Target::Dlaa => larp_gpu::dlss::dlaa_status(),
        Target::MipBias => larp_gpu::miplod::status(),
        Target::FrameRate => String::new(),
        Target::ResetAll => String::new(),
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
    fn every_row_holds_a_value_unless_it_runs_something() {
        for row in ROWS {
            assert_eq!(row.choices.is_empty(), row.is_action());
            assert!(row.switch.starts_with("LARP_"));
        }
    }

    #[test]
    fn the_lod_bias_values_name_their_modes() {
        assert_eq!(mode_of(MIP_AUTO), larp_gpu::miplod::Mode::Auto);
        assert_eq!(mode_of(MIP_AUTO_SOFT), larp_gpu::miplod::Mode::AutoSoft);
        assert_eq!(mode_of(-1.5), larp_gpu::miplod::Mode::Offset(-1.5));
        assert_eq!(mode_of(0.0), larp_gpu::miplod::Mode::Offset(0.0));
    }

    #[test]
    fn the_frame_rate_row_takes_over_the_title_row_of_its_key() {
        let fps = ROWS.iter().find(|row| row.key == "frame_rate").expect("the cap row");
        assert_eq!(fps.takes_over(), Some("frame_rate"));
        assert_eq!(fps.env, Some("LARP_FRAME_RATE"));
        assert_eq!(fps.choices.first().expect("a first choice").text, "none");
        assert_eq!(fps.choices.first().expect("a first choice").value, 0.0);
    }

    /// The menu inserts a row after the one it names, so that row must be
    /// offered before it: a title row the layer does not take over, or a
    /// layer row earlier in this table.
    #[test]
    fn each_row_follows_a_row_the_menu_offers_before_it() {
        let taken: Vec<&str> = ROWS.iter().filter_map(|row| row.takes_over()).collect();
        let mut seen: Vec<&str> = larp_game::settings::SETTINGS
            .iter()
            .map(|s| s.key)
            .filter(|key| !taken.contains(key))
            .collect();
        for row in ROWS {
            if let Some(after) = row.after {
                assert!(seen.contains(&after), "{} follows {after}, which is not offered first", row.key);
            }
            seen.push(row.key);
        }
    }
}
