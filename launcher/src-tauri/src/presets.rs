//! One-click hardware presets, adapted from LMB v0.8.1, FUNK v2.1.0 and
//! Tequila v0.5.2 to Causeway's own launcher switches and game settings
//! catalog. A preset owns a fixed set of switches and settings rows: applying
//! one replaces those and clears owned rows another preset set, while leaving
//! display, HDR, ultrawide, intro and unrelated choices alone.
//!
//! Applying saves a timestamped settings.ini backup and remembers the previous
//! launcher choices and exact settings bytes so one click can restore them.

use crate::{
    ini_edit, local_edit,
    model::{self, Daily, State, Value},
    profiles::{self, CapChange},
    rig::{self, Paths},
};
use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

pub struct CatalogSetting {
    pub key: &'static str,
    pub label: &'static str,
    pub page: &'static str,
    pub at_launch: bool,
    pub works: bool,
    pub choices: &'static [&'static str],
}

include!(concat!(env!("OUT_DIR"), "/settings_catalog.rs"));

fn catalog(key: &str) -> Option<&'static CatalogSetting> {
    SETTINGS_CATALOG.iter().find(|s| s.key == key)
}

fn canonical_setting(key: &str, value: &str) -> String {
    let v = value.trim();
    if let Some(s) = catalog(key) {
        if let Some(choice) = s.choices.iter().find(|c| c.eq_ignore_ascii_case(v)) {
            return (*choice).to_owned();
        }
        if let Ok(n) = v.parse::<f64>() {
            if let Some(choice) = s
                .choices
                .iter()
                .find(|c| c.parse::<f64>().is_ok_and(|x| (x - n).abs() < 1e-4))
            {
                return (*choice).to_owned();
            }
        }
    }
    v.to_owned()
}

fn setting_value_ok(key: &str, value: &str) -> bool {
    value == "default" || catalog(key).is_some_and(|s| s.choices.contains(&value))
}

pub struct SwitchTarget {
    pub name: &'static str,
    pub on: bool,
    pub val: Option<&'static str>,
}

const fn sw(name: &'static str, val: &'static str) -> SwitchTarget {
    SwitchTarget { name, on: true, val: Some(val) }
}

const fn line_off(name: &'static str) -> SwitchTarget {
    SwitchTarget { name, on: false, val: None }
}

pub struct Preset {
    pub id: &'static str,
    pub label: &'static str,
    pub tag: &'static str,
    pub summary: &'static str,
    pub switches: &'static [SwitchTarget],
    pub settings: &'static [(&'static str, &'static str)],
    pub series_s: bool,
    /// None keeps the player's current base FPS cap.
    pub frame_rate: Option<u32>,
}

// Every target below is either a real line in package/play/bin/launch.ps1
// (including its commented optional lines) or a settings.ini row from
// crates/larp-game/src/settings.rs. Tests keep this list honest.
static OWNED_SWITCHES: &[&str] = &[
    "LARP_UPSCALER",
    "LARP_UPSCALER_SCALE",
    "LARP_FRAME_GENERATION",
    "LARP_FRAME_GENERATOR",
    "LARP_RAY_TRACING",
    "LARP_RT_PRESET",
    "LARP_RR_SPEC_ALBEDO",
    "LARP_ANISOTROPY",
    "LARP_KEPT_MIPS_MB",
    "LARP_WEATHER_FIX",
    "LARP_RAIN_FIX",
    "LARP_RR_RAW",
    "LARP_RR_RAW_TITLE",
    "LARP_RR_RT_BLEND",
    "LARP_RT_ULTRA",
];

pub const PRESETS: &[Preset] = &[
    Preset {
        id: "ps5_pro",
        label: "PS5 Pro",
        tag: "12-16 GB · Ray Reconstruction",
        summary: "DLSS Ray Reconstruction at DLSS Quality, 2x DLSS frame generation, Reflex boost, fast RT preset, high ray-traced detail and 16x filtering. Your resolution, HDR and ultrawide layout stay as you set them.",
        switches: &[
            sw("LARP_UPSCALER", "\"dlss-rr\""),
            sw("LARP_UPSCALER_SCALE", "\"0.66666667\""),
            sw("LARP_FRAME_GENERATION", "\"2\""),
            sw("LARP_FRAME_GENERATOR", "\"dlss\""),
            line_off("LARP_RAY_TRACING"),
            sw("LARP_RT_PRESET", "\"fast\""),
            sw("LARP_RR_SPEC_ALBEDO", "\"envbrdf\""),
            sw("LARP_ANISOTROPY", "\"16\""),
            sw("LARP_KEPT_MIPS_MB", "\"2048\""),
            sw("LARP_WEATHER_FIX", "\"1\""),
            sw("LARP_RAIN_FIX", "\"1\""),
        ],
        settings: &[
            ("upscaler", "dlss-rr"),
            ("upscaler_mode", "quality"),
            ("upscaler_sharpening", "off"),
            ("frame_generation", "2x"),
            ("frame_generator", "dlss"),
            ("reflex", "boost"),
            ("ray_tracing", "full"),
            ("graphics", "default"),
            ("first_person", "off"),
            ("motion_blur", "off"),
            ("bvh_quality", "ultra"),
            ("rt_directional_shadows", "medium"),
            ("rt_lod_light_shadows", "on"),
            ("rt_dynamic_shadows", "on"),
            ("global_illumination_quality", "high"),
            ("reflection_quality", "high"),
            ("mirror_quality", "high"),
            ("directional_shadow_quality", "high"),
            ("local_shadow_quality", "high"),
            ("shadow_soft_shadows", "high"),
            ("directional_screen_space_shadow_quality", "0"),
            ("lighting_quality", "high"),
            ("particle_quality", "high"),
            ("subsurface_scatter_quality", "high"),
            ("tessellation", "high"),
            ("volumetrics_quality", "medium"),
            ("water_quality", "high"),
            ("async_compute_enabled", "off"),
            ("damage_models_enabled", "on"),
            ("decal_quality", "high"),
            ("decoration_resolution_shift", "0"),
            ("deepsurface_quality", "high"),
            ("fur_display_quality", "high"),
            ("hair_gpu_memory_budget", "high"),
            ("hair_simulation_quality", "high"),
            ("texture_streaming_quality", "high"),
            ("ped_max_texture_quality", "high"),
            ("ped_prop_max_texture_quality", "high"),
            ("pom_quality", "high"),
            ("shadow_alpha_shadow_quality", "high"),
            ("shadow_alpha_tinted_shadows", "on"),
            ("shadow_grass_shadows", "high"),
            ("shadow_long_shadows", "on"),
            ("shadow_particle_shadows", "on"),
            ("tree_tessellation_enabled", "off"),
            ("vehicle_max_texture_quality", "ultra"),
            ("vehicle_hd_count", "2"),
            ("volumetrics_lighting_quality", "medium"),
            ("volumetrics_raymarch_resolution_unclamped", "off"),
            ("water_lighting_quality", "high"),
            ("water_simulation_quality", "high"),
            ("water_surface_wave_sim_quality", "high"),
            ("weapon_max_texture_quality", "medium"),
            ("map_msaa", "on"),
            ("vrs_enabled", "off"),
            ("timecycle_quality", "medium"),
        ],
        series_s: false,
        frame_rate: None,
    },
    Preset {
        id: "high_end",
        label: "High End PC",
        tag: "16-32 GB RTX 4080 class and up",
        summary: "DLSS Ray Reconstruction at DLSS Quality with 2x DLSS frame generation and Reflex boost, ultra quality tiers, 8 high-detail vehicles and 16x filtering. Your resolution, HDR and ultrawide layout stay as you set them.",
        switches: &[
            sw("LARP_UPSCALER", "\"dlss-rr\""),
            sw("LARP_UPSCALER_SCALE", "\"0.66666667\""),
            sw("LARP_FRAME_GENERATION", "\"2\""),
            sw("LARP_FRAME_GENERATOR", "\"dlss\""),
            line_off("LARP_RAY_TRACING"),
            sw("LARP_RT_PRESET", "\"fast\""),
            sw("LARP_RR_SPEC_ALBEDO", "\"envbrdf\""),
            sw("LARP_ANISOTROPY", "\"16\""),
            sw("LARP_KEPT_MIPS_MB", "\"2048\""),
            sw("LARP_WEATHER_FIX", "\"1\""),
            sw("LARP_RAIN_FIX", "\"1\""),
        ],
        settings: &[
            ("upscaler", "dlss-rr"),
            ("upscaler_mode", "quality"),
            ("upscaler_sharpening", "0.2"),
            ("frame_generation", "2x"),
            ("frame_generator", "dlss"),
            ("reflex", "boost"),
            ("ray_tracing", "full"),
            ("graphics", "default"),
            ("first_person", "off"),
            ("motion_blur", "on"),
            ("bvh_quality", "ultra"),
            ("rt_directional_shadows", "high"),
            ("rt_lod_light_shadows", "on"),
            ("rt_dynamic_shadows", "on"),
            ("global_illumination_quality", "high"),
            ("reflection_quality", "high"),
            ("mirror_quality", "high"),
            ("directional_shadow_quality", "ultra"),
            ("local_shadow_quality", "ultra"),
            ("shadow_soft_shadows", "ultra"),
            ("directional_screen_space_shadow_quality", "2"),
            ("lighting_quality", "high"),
            ("particle_quality", "ultra"),
            ("subsurface_scatter_quality", "ultra"),
            ("tessellation", "ultra"),
            ("volumetrics_quality", "ultra"),
            ("water_quality", "high"),
            ("async_compute_enabled", "off"),
            ("alpha_transmission", "ultra"),
            ("damage_models_enabled", "on"),
            ("decal_quality", "ultra"),
            ("decoration_resolution_shift", "0"),
            ("deepsurface_quality", "high"),
            ("fur_display_quality", "ultra"),
            ("hair_gpu_memory_budget", "ultra"),
            ("hair_simulation_quality", "ultra"),
            ("texture_streaming_quality", "ultra"),
            ("ped_max_texture_quality", "ultra"),
            ("ped_prop_max_texture_quality", "ultra"),
            ("pom_quality", "ultra"),
            ("shadow_alpha_shadow_quality", "high"),
            ("shadow_alpha_tinted_shadows", "on"),
            ("shadow_grass_shadows", "ultra"),
            ("shadow_long_shadows", "on"),
            ("shadow_particle_shadows", "on"),
            ("tree_tessellation_enabled", "off"),
            ("vehicle_lod_bias", "-0.5"),
            ("vehicle_max_texture_quality", "ultra"),
            ("vehicle_hd_count", "8"),
            ("volumetrics_lighting_quality", "ultra"),
            ("volumetrics_raymarch_resolution_unclamped", "on"),
            ("water_lighting_quality", "ultra"),
            ("water_simulation_quality", "ultra"),
            ("water_surface_wave_sim_quality", "ultra"),
            ("water_tessellation_quality", "ultra"),
            ("weapon_max_texture_quality", "ultra"),
            ("max_tex_upgrades_per_frame", "40"),
            ("ssro_sample_count", "8"),
            ("map_msaa", "on"),
            ("vrs_enabled", "off"),
            ("timecycle_quality", "ultra"),
        ],
        series_s: false,
        frame_rate: None,
    },
    Preset {
        id: "low_end",
        label: "Low End",
        tag: "6 GB · 1080p Series S · 30 FPS",
        summary: "Series S at a 30 FPS base cap with DLSS Performance and 16x filtering, frame generation off, lighter ray tracing and the other quality rows back to the game's own defaults. Your resolution, HDR and ultrawide layout stay as you set them.",
        switches: &[
            sw("LARP_UPSCALER", "\"dlss\""),
            sw("LARP_UPSCALER_SCALE", "\"0.5\""),
            sw("LARP_FRAME_GENERATION", "\"0\""),
            sw("LARP_FRAME_GENERATOR", "\"dlss\""),
            sw("LARP_RAY_TRACING", "\"reduced\""),
            line_off("LARP_RT_PRESET"),
            line_off("LARP_RR_SPEC_ALBEDO"),
            sw("LARP_ANISOTROPY", "\"16\""),
            line_off("LARP_KEPT_MIPS_MB"),
            sw("LARP_WEATHER_FIX", "\"1\""),
            sw("LARP_RAIN_FIX", "\"1\""),
        ],
        settings: &[
            ("upscaler", "dlss"),
            ("upscaler_mode", "performance"),
            ("upscaler_sharpening", "0.2"),
            ("frame_generation", "off"),
            ("frame_generator", "dlss"),
            ("reflex", "on"),
            ("ray_tracing", "reduced"),
            ("graphics", "default"),
            ("first_person", "off"),
            ("motion_blur", "on"),
        ],
        series_s: true,
        frame_rate: Some(30),
    },
    Preset {
        id: "beer-rr",
        label: "Beer RR",
        tag: "RTX · Raw reflections",
        summary: "Beer RR raw reflections with DLSS Ray Reconstruction",
        switches: &[
            sw("LARP_UPSCALER", "\"dlss-rr\""),
            sw("LARP_UPSCALER_SCALE", "\"0.66666667\""),
            sw("LARP_FRAME_GENERATION", "\"2\""),
            sw("LARP_FRAME_GENERATOR", "\"dlss\""),
            line_off("LARP_RAY_TRACING"),
            sw("LARP_RT_PRESET", "\"fast\""),
            sw("LARP_RR_SPEC_ALBEDO", "\"envbrdf\""),
            sw("LARP_ANISOTROPY", "\"16\""),
            sw("LARP_KEPT_MIPS_MB", "\"2048\""),
            sw("LARP_WEATHER_FIX", "\"1\""),
            sw("LARP_RAIN_FIX", "\"1\""),
            sw("LARP_RR_RAW", "\"1\""),
            sw("LARP_RR_RAW_TITLE", "\"beer\""),
            sw("LARP_RR_RT_BLEND", "\"off\""),
            sw("LARP_RT_ULTRA", "\"crisp\""),
            // Raw reflections refuse to arm while the alias pool is shared.
            sw("LARP_ALIAS_SHARE", "\"0\""),
        ],
        settings: &[
            ("upscaler", "dlss-rr"),
            ("upscaler_mode", "quality"),
            ("upscaler_sharpening", "off"),
            ("frame_generation", "2x"),
            ("frame_generator", "dlss"),
            ("reflex", "boost"),
            ("ray_tracing", "full"),
            ("graphics", "default"),
            ("first_person", "off"),
            ("motion_blur", "off"),
            ("bvh_quality", "ultra"),
            ("rt_directional_shadows", "medium"),
            ("rt_lod_light_shadows", "on"),
            ("rt_dynamic_shadows", "on"),
            ("global_illumination_quality", "high"),
            ("reflection_quality", "high"),
            ("mirror_quality", "high"),
            ("directional_shadow_quality", "high"),
            ("local_shadow_quality", "high"),
            ("shadow_soft_shadows", "high"),
            ("directional_screen_space_shadow_quality", "0"),
            ("lighting_quality", "high"),
            ("particle_quality", "high"),
            ("subsurface_scatter_quality", "high"),
            ("tessellation", "high"),
            ("volumetrics_quality", "medium"),
            ("water_quality", "high"),
            ("async_compute_enabled", "off"),
            ("damage_models_enabled", "on"),
            ("decal_quality", "high"),
            ("decoration_resolution_shift", "0"),
            ("deepsurface_quality", "high"),
            ("fur_display_quality", "high"),
            ("hair_gpu_memory_budget", "high"),
            ("hair_simulation_quality", "high"),
            ("texture_streaming_quality", "high"),
            ("ped_max_texture_quality", "high"),
            ("ped_prop_max_texture_quality", "high"),
            ("pom_quality", "high"),
            ("shadow_alpha_shadow_quality", "high"),
            ("shadow_alpha_tinted_shadows", "on"),
            ("shadow_grass_shadows", "high"),
            ("shadow_long_shadows", "on"),
            ("shadow_particle_shadows", "on"),
            ("tree_tessellation_enabled", "off"),
            ("vehicle_max_texture_quality", "ultra"),
            ("vehicle_hd_count", "2"),
            ("volumetrics_lighting_quality", "medium"),
            ("volumetrics_raymarch_resolution_unclamped", "off"),
            ("water_lighting_quality", "high"),
            ("water_simulation_quality", "high"),
            ("water_surface_wave_sim_quality", "high"),
            ("weapon_max_texture_quality", "medium"),
            ("map_msaa", "on"),
            ("vrs_enabled", "off"),
            ("timecycle_quality", "medium"),
        ],
        series_s: false,
        frame_rate: None,
    },
];

pub fn find(id: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|p| p.id == id)
}

fn owned_settings() -> Vec<&'static str> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for p in PRESETS {
        for &(key, _) in p.settings {
            if seen.insert(key) {
                out.push(key);
            }
        }
    }
    out
}

/// The complete settings rows a preset owns, including rows it clears to
/// "default" so switching from another hardware preset leaves no stale tier.
fn target_rows(preset: &Preset) -> Vec<(&'static str, &'static str)> {
    let mut out: Vec<(&'static str, &'static str)> = preset.settings.to_vec();
    for key in owned_settings() {
        if !out.iter().any(|(k, _)| *k == key) {
            out.push((key, "default"));
        }
    }
    out
}

fn target_switch<'a>(preset: &'a Preset, name: &str) -> Option<&'a SwitchTarget> {
    preset.switches.iter().find(|s| s.name == name)
}

fn reset_switch(state: &mut State, daily: &Daily, name: &str) {
    if let Some(d) = daily.default_of(name).or_else(|| model::optional_default(name)) {
        let _ = state.set(daily, name, d.on, Some(d.val));
    } else {
        state.overrides.remove(name);
    }
}

fn same_switch(a: &Value, b: &Value) -> bool {
    a.on == b.on && (!a.on || a.val.eq_ignore_ascii_case(&b.val))
}

fn switch_target_value(daily: &Daily, preset: &Preset, name: &str) -> Option<Value> {
    if let Some(t) = target_switch(preset, name) {
        if t.on {
            Some(Value { on: true, val: t.val.unwrap_or_default().to_owned() })
        } else {
            Some(Value {
                on: false,
                val: daily.default_of(name).map(|d| d.val).unwrap_or_default(),
            })
        }
    } else {
        daily.default_of(name).or_else(|| model::optional_default(name))
    }
}

fn next_state(daily: &Daily, state: &State, preset: &Preset, skipped: &mut usize) -> Result<State> {
    let mut next = state.clone();
    for &name in OWNED_SWITCHES {
        if !daily.contains(name) && !model::is_optional_switch(name) {
            *skipped += 1;
            continue;
        }
        match target_switch(preset, name) {
            Some(t) => {
                ensure!(
                    next.set(daily, name, t.on, t.val.map(str::to_owned)),
                    "That value can't go in the script: {name}"
                );
            }
            None => reset_switch(&mut next, daily, name),
        }
    }
    next.series_s = preset.series_s;
    Ok(next)
}

fn read_settings(text: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for line in model::split_lines(text) {
        let Some(a) = crate::ini_line::parse_row_assignment(&line) else { continue };
        let key = a.key.to_ascii_lowercase();
        if catalog(&key).is_none() {
            continue;
        }
        let val = crate::ini_line::unquote_trim(a.raw_value);
        if val.is_empty() || val.eq_ignore_ascii_case("default") {
            out.remove(&key);
        } else {
            let canonical = canonical_setting(&key, &val);
            out.insert(key, canonical);
        }
    }
    out
}

fn line_spans(text: &str) -> Vec<(usize, usize, usize)> {
    let mut out = Vec::new();
    let mut start = 0usize;
    while start < text.len() {
        let rest = &text[start..];
        let end = rest.find(['\r', '\n']).map_or(text.len(), |n| start + n);
        let mut eol_end = end;
        if eol_end < text.len() {
            if text[eol_end..].starts_with("\r\n") {
                eol_end += 2;
            } else {
                eol_end += 1;
            }
        }
        out.push((start, end, eol_end));
        start = eol_end;
    }
    out
}

fn insert_section(text: &str, section: &str, additions: &[String]) -> String {
    if additions.is_empty() {
        return text.to_owned();
    }
    let eol = if text.contains("\r\n") {
        "\r\n"
    } else if text.contains('\n') {
        "\n"
    } else if text.contains('\r') {
        "\r"
    } else {
        "\r\n"
    };
    let header = format!("[{section}]");
    let spans = line_spans(text);
    let header_index = spans.iter().rposition(|&(s, e, _)| {
        text[s..e].trim_start_matches('\u{feff}').trim().eq_ignore_ascii_case(&header)
    });
    if let Some(h) = header_index {
        let section_end = spans[h + 1..]
            .iter()
            .position(|&(s, e, _)| text[s..e].trim_start().starts_with('['))
            .map_or(spans.len(), |n| h + 1 + n);
        let last_entry = (h + 1..section_end)
            .rev()
            .find(|&i| {
                let (s, e, _) = spans[i];
                crate::ini_line::parse_row_assignment(&text[s..e]).is_some()
            })
            .unwrap_or(h);
        let (at, insertion) = if spans[last_entry].2 > spans[last_entry].1 {
            // Insert right after the last entry or header line.
            (spans[last_entry].2, format!("{}{}", additions.join(eol), eol))
        } else {
            // The line ends at the end of the file without a line break.
            (
                spans[last_entry].1,
                format!("{}{}{}", eol, additions.join(eol), eol),
            )
        };
        let mut out = String::with_capacity(text.len() + insertion.len());
        out.push_str(&text[..at]);
        out.push_str(&insertion);
        out.push_str(&text[at..]);
        return out;
    }
    let mut out = text.to_owned();
    if !out.is_empty() {
        if !out.ends_with(['\n', '\r']) {
            out.push_str(eol);
        }
        out.push_str(eol);
    }
    out.push_str(&header);
    out.push_str(eol);
    out.push_str(&additions.join(eol));
    out.push_str(eol);
    out
}

/// Rewrite only the given settings.ini rows. Comments, spacing, BOM, line
/// endings and unrelated keys stay as they are; "default" clears a row.
pub fn apply_settings_text(text: &str, changes: &[(&'static str, &'static str)]) -> Result<String> {
    let mut targets: BTreeMap<&'static str, &'static str> = BTreeMap::new();
    for &(key, val) in changes {
        let def = catalog(key).with_context(|| format!("Unknown setting {key}"))?;
        ensure!(!def.at_launch, "{key} is a launch setting");
        ensure!(setting_value_ok(key, val), "Invalid value for {}", def.label);
        targets.insert(key, val);
    }
    let spans = line_spans(text);
    let mut out = String::with_capacity(text.len());
    let mut written: BTreeSet<&'static str> = BTreeSet::new();
    let mut cursor = 0usize;
    for &(start, end, eol_end) in &spans {
        let line = &text[start..end];
        match crate::ini_line::parse_row_assignment(line) {
            Some(a) => {
                let lower = a.key.to_ascii_lowercase();
                if let Some((key, want)) = targets.iter().find(|(k, _)| **k == lower) {
                    let (key, want) = (*key, *want);
                    let raw = if want == "default" {
                        "default".to_owned()
                    } else {
                        match a.raw_value.as_bytes().first() {
                            Some(q @ (b'"' | b'\'')) => {
                                format!("{}{}{}", *q as char, want, *q as char)
                            }
                            _ => want.to_owned(),
                        }
                    };
                    out.push_str(&line[..a.value_start]);
                    out.push_str(&raw);
                    out.push_str(&line[a.value_end..]);
                    out.push_str(&text[end..eol_end]);
                    written.insert(key);
                    cursor = eol_end;
                    continue;
                }
            }
            None => {}
        }
        out.push_str(&text[cursor..eol_end]);
        cursor = eol_end;
    }
    out.push_str(&text[cursor..]);

    for section in ["picture", "untested"] {
        let additions: Vec<String> = targets
            .iter()
            .filter_map(|(key, want)| {
                let (key, want) = (*key, *want);
                let def = catalog(key)?;
                (def.page == section && want != "default" && !written.contains(key))
                    .then(|| format!("{key} = {want}"))
            })
            .collect();
        out = insert_section(&out, section, &additions);
    }

    // The rewritten text must resolve to the requested values.
    let resolved = read_settings(&out);
    for &(key, want) in changes {
        let got = resolved.get(key).map(String::as_str);
        let expected = (want != "default").then_some(want);
        ensure!(
            match (got, expected) {
                (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
                (None, None) => true,
                _ => false,
            },
            "Could not set {key} in settings.ini. No changes were applied."
        );
    }
    Ok(out)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SwitchChange {
    pub name: String,
    pub before: Option<Value>,
    pub after: Option<Value>,
    pub pinned: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingChange {
    pub key: String,
    pub label: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub id: &'static str,
    pub label: &'static str,
    pub tag: &'static str,
    pub summary: &'static str,
    pub switches: Vec<SwitchChange>,
    pub settings: Vec<SettingChange>,
    pub skipped: usize,
    pub series_s_before: bool,
    pub series_s_after: bool,
    pub cap_before: String,
    pub cap_after: String,
    pub settings_available: bool,
    pub settings_note: Option<String>,
    pub ini_stamp: String,
    pub blocked: Option<&'static str>,
    pub active: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PresetView {
    pub id: &'static str,
    pub label: &'static str,
    pub tag: &'static str,
    pub summary: &'static str,
    pub active: bool,
}

fn current_settings_doc(paths: &Paths) -> Result<Option<ini_edit::Document>> {
    if rig::game_settings_ini(paths).is_none() {
        return Ok(None);
    }
    Ok(Some(
        ini_edit::current(paths)
            .context("Could not read settings.ini to review the preset.")?,
    ))
}

fn settings_mismatch_error() -> anyhow::Error {
    anyhow::anyhow!("settings.ini changed since this was shown. Refresh and review the preset again.")
}

pub fn preview(
    paths: &Paths,
    id: &str,
    expected: &str,
    expected_frame_rate: &str,
    expected_ini_stamp: &str,
) -> Result<Preview> {
    let preset = find(id).context("Choose a hardware preset.")?;
    let daily = paths.read_daily()?;
    let state = paths.load_state_for_edit(&daily)?;
    state.check_review(&daily, expected).map_err(anyhow::Error::msg)?;
    let cap_now = paths.frame_rate();
    if cap_now != expected_frame_rate {
        bail!("The frame cap changed. Refresh and review the presets again.");
    }
    let doc = current_settings_doc(paths)?;
    if let Some(doc) = &doc && doc.stamp != expected_ini_stamp {
        return Err(settings_mismatch_error());
    }
    let mut skipped = 0usize;
    let next = next_state(&daily, &state, preset, &mut skipped)?;

    let mut switches = Vec::new();
    for &name in OWNED_SWITCHES {
        if !daily.contains(name) && !model::is_optional_switch(name) {
            continue;
        }
        let before = state.effective(&daily, name);
        let after = next.effective(&daily, name);
        let differs = match (&before, &after) {
            (Some(a), Some(b)) => !same_switch(a, b),
            (None, None) => false,
            _ => true,
        };
        if differs {
            switches.push(SwitchChange {
                name: name.to_owned(),
                before: profiles::display(name, before),
                after: profiles::display(name, after),
                pinned: next.overrides.contains_key(name),
            });
        }
    }

    let (settings, settings_available, settings_note, ini_stamp) = match &doc {
        Some(doc) => {
            let current = read_settings(&doc.text);
            let rows = target_rows(preset);
            let mut out = Vec::new();
            for (key, want) in rows {
                let before = current.get(key).cloned();
                let after = (want != "default").then(|| want.to_owned());
                let same = match (&before, &after) {
                    (None, None) => true,
                    (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
                    _ => false,
                };
                if !same {
                    out.push(SettingChange {
                        key: key.to_owned(),
                        label: catalog(key).map_or(key, |s| s.label).to_owned(),
                        before,
                        after,
                    });
                }
            }
            (out, true, None, doc.stamp.clone())
        }
        None => (
            Vec::new(),
            false,
            Some(
                "The game has not created settings.ini yet. Launcher switches apply now; in-game rows apply once the game has created it."
                    .to_owned(),
            ),
            String::new(),
        ),
    };

    let cap_after = preset.frame_rate.map(|f| f.to_string()).unwrap_or_default();
    let mut blocked = None;
    if rig::game_running() || crate::precompile::active() {
        blocked = Some("Close the game or finish shader preparation first.");
    } else if let Some(fps) = preset.frame_rate
        && fps.to_string() != cap_now
        && !matches!(cap_now.as_str(), "30" | "40" | "60")
    {
        blocked = Some("Choose a 30, 40 or 60 FPS base cap before applying this preset.");
    }
    let active = is_active(&daily, &state, doc.as_ref().map(|d| d.text.as_str()), &cap_now, preset);
    Ok(Preview {
        id: preset.id,
        label: preset.label,
        tag: preset.tag,
        summary: preset.summary,
        switches,
        settings,
        skipped,
        series_s_before: state.series_s,
        series_s_after: next.series_s,
        cap_before: cap_now,
        cap_after,
        settings_available,
        settings_note,
        ini_stamp,
        blocked,
        active,
    })
}

fn is_active(
    daily: &Daily,
    state: &State,
    settings_text: Option<&str>,
    frame_rate: &str,
    preset: &Preset,
) -> bool {
    if state.series_s != preset.series_s {
        return false;
    }
    if let Some(fps) = preset.frame_rate && frame_rate != fps.to_string() {
        return false;
    }
    for &name in OWNED_SWITCHES {
        if !daily.contains(name) && !model::is_optional_switch(name) {
            continue;
        }
        let Some(want) = switch_target_value(daily, preset, name) else { return false };
        let Some(now) = state.effective(daily, name) else { return false };
        if !same_switch(&now, &want) {
            return false;
        }
    }
    let Some(text) = settings_text else { return false };
    let current = read_settings(text);
    for (key, want) in target_rows(preset) {
        let now = current.get(key).map(String::as_str);
        let ok = if want == "default" {
            now.is_none()
        } else {
            now.is_some_and(|v| v.eq_ignore_ascii_case(want))
        };
        if !ok {
            return false;
        }
    }
    true
}

pub fn views(paths: &Paths, daily: &Daily, state: &State) -> Vec<PresetView> {
    let doc = ini_edit::current(paths).ok();
    let settings_text = doc.as_ref().map(|d| d.text.as_str());
    let cap = paths.frame_rate();
    PRESETS
        .iter()
        .map(|p| PresetView {
            id: p.id,
            label: p.label,
            tag: p.tag,
            summary: p.summary,
            active: is_active(daily, state, settings_text, &cap, p),
        })
        .collect()
}

pub struct SettingsUndo {
    pub path: PathBuf,
    pub before: String,
    pub after: String,
    pub after_stamp: String,
}

pub struct Undo {
    pub label: &'static str,
    pub before_overrides: BTreeMap<String, Value>,
    pub before_series_s: bool,
    pub before_intro: bool,
    pub before_cap: String,
    pub after_key: String,
    pub after_cap: String,
    pub after_ini_stamp: String,
    pub settings: Option<SettingsUndo>,
}

struct SettingsPlan {
    doc: ini_edit::Document,
    after: String,
    changed: bool,
}

fn restore_settings_bytes(path: &Path, text: &str, expected_after: &str) -> Result<()> {
    local_edit::publish(path, text, || {
        let latest = fs::read_to_string(path).context("Reading settings.ini")?;
        ensure!(latest == expected_after, "settings.ini changed while restoring it.");
        Ok(())
    })
}

pub fn apply(
    paths: &Paths,
    id: &str,
    expected: &str,
    expected_frame_rate: &str,
    expected_ini_stamp: &str,
) -> Result<Option<Undo>> {
    if rig::game_running() || crate::precompile::active() {
        bail!("Close the game or finish shader preparation before applying a preset.");
    }
    let preset = find(id).context("Choose a hardware preset.")?;
    let daily = paths.read_daily()?;
    let state = paths.load_state_for_edit(&daily)?;
    state.check_review(&daily, expected).map_err(anyhow::Error::msg)?;
    let cap_now = paths.frame_rate();
    if cap_now != expected_frame_rate {
        bail!("The frame cap changed. Refresh and review the presets again.");
    }
    let doc = current_settings_doc(paths)?;
    if let Some(doc) = &doc && doc.stamp != expected_ini_stamp {
        return Err(settings_mismatch_error());
    }

    let mut skipped = 0usize;
    let next = next_state(&daily, &state, preset, &mut skipped)?;
    if next.overrides == state.overrides && next.series_s == state.series_s {
        if doc.is_none() {
            return Ok(None);
        }
    }

    let settings_plan = match &doc {
        Some(doc) => {
            let rows = target_rows(preset);
            let after = apply_settings_text(&doc.text, &rows)?;
            Some(SettingsPlan {
                doc: ini_edit::Document {
                    path: doc.path.clone(),
                    stamp: doc.stamp.clone(),
                    text: doc.text.clone(),
                },
                changed: after != doc.text,
                after,
            })
        }
        None => None,
    };

    let cap_change = match preset.frame_rate {
        Some(fps) if fps.to_string() != cap_now => {
            ensure!(
                matches!(cap_now.as_str(), "30" | "40" | "60"),
                "Choose a 30, 40 or 60 FPS base cap before applying this preset."
            );
            Some(CapChange { expected: expected_frame_rate.to_owned(), fps })
        }
        _ => None,
    };

    let settings_changed = settings_plan.as_ref().is_some_and(|p| p.changed);
    let state_changed = next.overrides != state.overrides
        || next.series_s != state.series_s
        || next.intro != state.intro;
    if !settings_changed && !state_changed && cap_change.is_none() {
        return Ok(None);
    }

    let mut settings_undo = None;
    if let Some(plan) = &settings_plan && plan.changed {
        ini_edit::save_backup(&plan.doc).context("Saving a copy of settings.ini")?;
        let before = plan.doc.text.clone();
        let after = plan.after.clone();
        let doc_stamp = plan.doc.stamp.clone();
        let doc_path = plan.doc.path.clone();
        local_edit::publish(&doc_path, &after, || {
            if rig::game_running() || crate::precompile::active() {
                bail!("The game or shader preparation started. Try again when it finishes.");
            }
            let latest = ini_edit::current(paths)?;
            if latest.path != doc_path || latest.stamp != doc_stamp {
                bail!("settings.ini changed since this was shown. Refresh and review the preset again.");
            }
            Ok(())
        })
        .context("Writing settings.ini")?;
        let after_stamp = ini_edit::current(paths).map(|d| d.stamp).unwrap_or_default();
        settings_undo = Some(SettingsUndo {
            path: doc_path,
            before,
            after,
            after_stamp,
        });
    }

    if let Err(e) = profiles::save_pair(paths, &next, cap_change) {
        if let Some(su) = &settings_undo {
            if let Err(rb) = restore_settings_bytes(&su.path, &su.before, &su.after) {
                bail!("{e:#} The preset could not be rolled back in settings.ini: {rb:#}");
            }
            bail!("{e:#} settings.ini was restored to its previous contents.");
        }
        return Err(e);
    }

    let after_ini_stamp = match (&doc, &settings_undo) {
        (_, Some(su)) => su.after_stamp.clone(),
        (Some(doc), None) => doc.stamp.clone(),
        (None, None) => String::new(),
    };
    Ok(Some(Undo {
        label: preset.label,
        before_overrides: state.overrides,
        before_series_s: state.series_s,
        before_intro: state.intro,
        before_cap: cap_now,
        after_key: next.review_key(&daily),
        after_cap: paths.frame_rate(),
        after_ini_stamp,
        settings: settings_undo,
    }))
}

pub fn can_restore(
    undo: Option<&Undo>,
    state: &State,
    daily: &Daily,
    frame_rate: &str,
    ini_stamp: &str,
) -> bool {
    let Some(u) = undo else { return false };
    !rig::game_running()
        && !crate::precompile::active()
        && state.review_key(daily) == u.after_key
        && frame_rate == u.after_cap
        && ini_stamp == u.after_ini_stamp
}

pub fn restore(
    paths: &Paths,
    undo: &Undo,
    expected: &str,
    expected_frame_rate: &str,
    expected_ini_stamp: &str,
) -> Result<()> {
    if rig::game_running() || crate::precompile::active() {
        bail!("Close the game or finish shader preparation before restoring a preset.");
    }
    let daily = paths.read_daily()?;
    let state = paths.load_state_for_edit(&daily)?;
    state.check_review(&daily, expected).map_err(anyhow::Error::msg)?;
    if state.review_key(&daily) != undo.after_key
        || expected != undo.after_key
        || paths.frame_rate() != undo.after_cap
        || expected_frame_rate != undo.after_cap
        || expected_ini_stamp != undo.after_ini_stamp
    {
        bail!("Settings changed since the preset was applied. Refresh before restoring.");
    }
    if let Some(su) = &undo.settings {
        let doc = ini_edit::current(paths).context("Reading settings.ini to restore it.")?;
        if doc.path != su.path || doc.stamp != su.after_stamp {
            bail!("settings.ini changed since the preset was applied. Refresh before restoring.");
        }
        ini_edit::save_backup(&doc).context("Saving a copy of settings.ini")?;
        local_edit::publish(&su.path, &su.before, || {
            if rig::game_running() || crate::precompile::active() {
                bail!("The game or shader preparation started. Try again when it finishes.");
            }
            let latest = ini_edit::current(paths)?;
            if latest.path != su.path || latest.stamp != su.after_stamp {
                bail!("settings.ini changed since the preset was applied. Refresh before restoring.");
            }
            Ok(())
        })
        .context("Restoring settings.ini")?;
    }

    let mut restored = state;
    restored.overrides = undo.before_overrides.clone();
    restored.series_s = undo.before_series_s;
    restored.intro = undo.before_intro;
    let cap_change = if undo.before_cap != undo.after_cap {
        Some(CapChange {
            expected: undo.after_cap.clone(),
            fps: undo.before_cap
                .parse::<u32>()
                .context("The previous frame cap could not be restored.")?,
        })
    } else {
        None
    };
    if let Err(e) = profiles::save_pair(paths, &restored, cap_change) {
        if let Some(su) = &undo.settings
            && let Err(rb) = restore_settings_bytes(&su.path, &su.after, &su.before)
        {
            bail!("{e:#} settings.ini could not be rolled back: {rb:#}");
        }
        return Err(e);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    const SHIPPED_SCRIPT: &str = include_str!("../../../package/play/bin/launch.ps1");
    const FEATURES_TS: &str = include_str!("../../src/features.ts");

    #[test]
    fn every_preset_target_is_a_real_causeway_control_or_catalog_setting() {
        let daily = Daily::parse(SHIPPED_SCRIPT);
        let mut names = BTreeSet::new();
        for p in PRESETS {
            let mut seen = BTreeSet::new();
            for target in p.switches {
                names.insert(target.name);
                assert!(seen.insert(target.name), "{} listed twice in {}", target.name, p.id);
                assert!(
                    daily.contains(target.name) || model::is_optional_switch(target.name),
                    "{} is not a launcher switch in {}",
                    target.name,
                    p.id
                );
                assert!(
                    FEATURES_TS.contains(&format!("{name}:", name = target.name)),
                    "{} has no row in features.ts",
                    target.name
                );
                if let Some(val) = target.val {
                    assert!(
                        model::safe_value(&daily, target.name, val),
                        "{} = {val} is not safe in {}",
                        target.name,
                        p.id
                    );
                }
            }
            for &(key, value) in p.settings {
                let def = catalog(key).unwrap_or_else(|| panic!("{} is not a settings catalog key", key));
                assert!(def.works, "{key} is marked not working");
                assert!(!def.at_launch, "{key} is launch-only");
                assert!(
                    setting_value_ok(key, value),
                    "{} = {value} is not an accepted value in {}",
                    key,
                    p.id
                );
            }
        }
        // Display, HDR, ultrawide layout and unrelated preferences stay alone.
        for forbidden in [
            "LARP_HDR", "LARP_HDR_PAPER_WHITE", "LARP_HDR_METADATA", "LARP_RESOLUTION",
            "LARP_ULTRAWIDE_HUD", "LARP_FULLSCREEN", "LARP_DLSS_PRESET", "LARP_DLSS_RR_PRESET",
        ] {
            assert!(!names.contains(forbidden), "{forbidden} must stay untouched");
        }
        for forbidden in [
            "resolution", "frame_rate", "gamma", "scaling_mode", "sync_interval", "taa",
            "hdr", "desired_fps", "graphics_quality_preset", "texture_quality", "sharpen_intensity",
        ] {
            assert!(
                PRESETS.iter().all(|p| !p.settings.iter().any(|(k, _)| *k == forbidden)),
                "{forbidden} must stay untouched"
            );
        }
    }

    #[test]
    fn ps5_pro_maps_lmb_funk_and_tequila_values_to_causeway_controls() {
        let p = find("ps5_pro").unwrap();
        let switch = |name: &str| {
            let t = target_switch(p, name).unwrap_or_else(|| panic!("{name} missing"));
            (t.on, t.val.map(|v| v.trim_matches('"')))
        };
        assert_eq!(switch("LARP_UPSCALER"), (true, Some("dlss-rr")));
        assert_eq!(switch("LARP_UPSCALER_SCALE"), (true, Some("0.66666667")));
        assert_eq!(switch("LARP_FRAME_GENERATION"), (true, Some("2")));
        assert_eq!(switch("LARP_FRAME_GENERATOR"), (true, Some("dlss")));
        assert_eq!(switch("LARP_RAY_TRACING"), (false, None));
        assert_eq!(switch("LARP_RT_PRESET"), (true, Some("fast")));
        assert_eq!(switch("LARP_RR_SPEC_ALBEDO"), (true, Some("envbrdf")));
        assert_eq!(switch("LARP_ANISOTROPY"), (true, Some("16")));
        assert_eq!(switch("LARP_WEATHER_FIX"), (true, Some("1")));
        assert_eq!(switch("LARP_RAIN_FIX"), (true, Some("1")));
        let setting = |key: &str| p.settings.iter().find(|(k, _)| *k == key).map(|(_, v)| *v);
        assert_eq!(setting("upscaler"), Some("dlss-rr"));
        assert_eq!(setting("upscaler_mode"), Some("quality"));
        assert_eq!(setting("upscaler_sharpening"), Some("off"));
        assert_eq!(setting("frame_generation"), Some("2x"));
        assert_eq!(setting("frame_generator"), Some("dlss"));
        assert_eq!(setting("reflex"), Some("boost"));
        assert_eq!(setting("ray_tracing"), Some("full"));
        assert_eq!(setting("bvh_quality"), Some("ultra"));
        assert_eq!(setting("global_illumination_quality"), Some("high"));
        assert_eq!(setting("reflection_quality"), Some("high"));
        assert_eq!(setting("mirror_quality"), Some("high"));
        assert_eq!(setting("rt_directional_shadows"), Some("medium"));
        assert_eq!(setting("volumetrics_raymarch_resolution_unclamped"), Some("off"));
        assert_eq!(setting("directional_screen_space_shadow_quality"), Some("0"));
        assert_eq!(p.series_s, false);
        assert_eq!(p.frame_rate, None);

        let low = find("low_end").unwrap();
        assert_eq!(low.series_s, true);
        assert_eq!(low.frame_rate, Some(30));
        assert!(low.settings.contains(&("frame_generation", "off")));
        assert!(low.settings.contains(&("ray_tracing", "reduced")));
        assert_eq!(high_end_uses_dlss_rr(), true);
    }

    fn high_end_uses_dlss_rr() -> bool {
        let p = find("high_end").unwrap();
        p.settings.contains(&("upscaler", "dlss-rr")) && p.settings.contains(&("reflex", "boost"))
    }

    #[test]
    fn beer_rr_preset_extends_ps5_pro_with_raw_reflection_switches() {
        let beer = find("beer-rr").unwrap();
        let ps5 = find("ps5_pro").unwrap();
        assert_eq!(beer.label, "Beer RR");
        assert_eq!(beer.summary, "Beer RR raw reflections with DLSS Ray Reconstruction");
        assert_eq!(beer.settings, ps5.settings);
        assert_eq!(beer.series_s, ps5.series_s);
        assert_eq!(beer.frame_rate, ps5.frame_rate);
        let switch = |name: &str| {
            let t = target_switch(beer, name).unwrap_or_else(|| panic!("{name} missing"));
            (t.on, t.val.map(|v| v.trim_matches('"')))
        };
        assert_eq!(switch("LARP_RR_RAW"), (true, Some("1")));
        assert_eq!(switch("LARP_RR_RAW_TITLE"), (true, Some("beer")));
        assert_eq!(switch("LARP_RR_RT_BLEND"), (true, Some("off")));
        assert_eq!(switch("LARP_RT_ULTRA"), (true, Some("crisp")));
        assert_eq!(switch("LARP_ALIAS_SHARE"), (true, Some("0")));
        for target in ps5.switches {
            assert_eq!(
                switch(target.name),
                (target.on, target.val.map(|v| v.trim_matches('"')))
            );
        }
        assert_eq!(beer.switches.len(), ps5.switches.len() + 5);
    }

    #[test]
    fn rewriting_settings_preserves_comments_formatting_and_unrelated_rows() {
        let original = concat!(
            "\u{feff}; player notes\r\n[picture]\r\n",
            "hdr = on ; kept\r\n",
            "resolution = 2560x1440\r\n",
            "upscaler = fsr ; old\r\n",
            "reflex = off\r\n",
            "[untested]\r\n",
            "water_quality = low\r\n",
            "custom_unknown = 7\r\n",
            "\r\n[other]\r\nkeep = 1\r\n"
        );
        let target = &[
            ("upscaler", "dlss-rr"),
            ("upscaler_mode", "quality"),
            ("reflex", "boost"),
            ("water_quality", "high"),
        ];
        let next = apply_settings_text(original, target).unwrap();
        assert!(next.starts_with("\u{feff}; player notes\r\n[picture]\r\n"));
        assert!(next.contains("hdr = on ; kept\r\n"));
        assert!(next.contains("resolution = 2560x1440\r\n"));
        assert!(next.contains("upscaler = dlss-rr ; old\r\n"));
        assert!(next.contains("reflex = boost\r\n"));
        assert!(next.contains("upscaler_mode = quality\r\n"));
        assert!(next.contains("water_quality = high\r\n"));
        assert!(next.contains("custom_unknown = 7\r\n"));
        assert!(next.contains("[other]\r\nkeep = 1\r\n"));
        let resolved = read_settings(&next);
        for &(k, v) in target {
            assert_eq!(resolved.get(k).map(String::as_str), Some(v));
        }
        // Clearing a row returns it to default without touching other lines.
        let cleared = apply_settings_text(&next, &[("upscaler_mode", "default")]).unwrap();
        assert!(!read_settings(&cleared).contains_key("upscaler_mode"));
        assert!(cleared.contains("upscaler_mode = default"));
        assert!(cleared.contains("upscaler = dlss-rr ; old"));
    }

    fn fixture() -> Paths {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "causeway-presets-{}-{stamp}",
            std::process::id()
        ));
        fs::create_dir(&dir).unwrap();
        let p = Paths::at(dir);
        fs::create_dir_all(&p.bin).unwrap();
        fs::create_dir_all(p.play.join("data").join("Title")).unwrap();
        fs::write(&p.src, SHIPPED_SCRIPT).unwrap();
        fs::write(&p.options, "frame_rate = 60\r\nother = 6\r\n").unwrap();
        let settings = concat!(
            "\u{feff}; keep\r\n[picture]\r\n",
            "hdr = on\r\n",
            "upscaler = fsr\r\n",
            "resolution = 3840x2160\r\n",
            "[other]\r\nmystery = 1\r\n"
        );
        fs::write(p.play.join("data").join("Title").join("settings.ini"), settings).unwrap();
        // A layer build so optional/versioned controls are visible.
        fs::write(&p.exe, b"layer").unwrap();
        p.save_state(&State::default()).unwrap();
        p
    }

    fn key(p: &Paths) -> String {
        let d = p.read_daily().unwrap();
        p.load_state(&d).review_key(&d)
    }

    fn ini_path(p: &Paths) -> PathBuf {
        p.play.join("data").join("Title").join("settings.ini")
    }

    fn ini_doc(p: &Paths) -> ini_edit::Document {
        ini_edit::current(p).unwrap()
    }

    #[test]
    fn preview_matches_apply_and_restore_returns_previous_choices_and_exact_settings() {
        let p = fixture();
        let daily = p.read_daily().unwrap();
        let mut user = p.load_state(&daily);
        assert!(user.set(&daily, "LARP_HDR", true, Some("\"1\"".into())));
        assert!(user.set(&daily, "LARP_ULTRAWIDE_HUD", true, Some("\"1\"".into())));
        p.save_state(&user).unwrap();
        let dir_key = key(&p);
        let stamp = ini_doc(&p).stamp;
        let before_ini = fs::read(ini_path(&p)).unwrap();
        let before_state = fs::read(&p.state).unwrap();
        let before_options = fs::read(&p.options).unwrap();

        let view = preview(&p, "ps5_pro", &dir_key, "60", &stamp).unwrap();
        assert_eq!(view.label, "PS5 Pro");
        assert!(view.settings_available);
        assert!(view.blocked.is_none());
        assert_eq!(view.skipped, 0);
        assert!(!view.active);
        assert_eq!(view.cap_after, "");
        assert_eq!(view.series_s_after, false);
        assert!(view.switches.iter().any(|c| c.name == "LARP_UPSCALER"));
        assert!(view.settings.iter().any(|c| c.key == "upscaler" && c.after.as_deref() == Some("dlss-rr")));
        assert!(view.settings.iter().any(|c| c.key == "reflex" && c.after.as_deref() == Some("boost")));
        assert_eq!(fs::read(ini_path(&p)).unwrap(), before_ini);
        assert_eq!(fs::read(&p.state).unwrap(), before_state);
        assert_eq!(fs::read(&p.options).unwrap(), before_options);

        // Stale keys and stamps cannot be applied.
        assert!(preview(&p, "ps5_pro", "stale", "60", &stamp).is_err());
        assert!(preview(&p, "ps5_pro", &dir_key, "30", &stamp).is_err());
        assert!(preview(&p, "ps5_pro", &dir_key, "60", "stale").is_err());
        assert!(apply(&p, "ps5_pro", &dir_key, "60", &stamp).unwrap().is_some());

        let applied = p.load_state(&daily);
        assert!(applied.overrides.contains_key("LARP_UPSCALER"));
        assert!(applied.overrides.contains_key("LARP_HDR"), "display/HDR choices stay");
        assert!(applied.overrides.contains_key("LARP_ULTRAWIDE_HUD"));
        let settings = fs::read_to_string(ini_path(&p)).unwrap();
        assert!(settings.contains("hdr = on"));
        assert!(settings.contains("resolution = 3840x2160"));
        assert!(settings.contains("mystery = 1"));
        assert!(settings.contains("upscaler = dlss-rr"));
        assert!(settings.contains("upscaler_mode = quality"));
        assert!(settings.contains("reflex = boost"));
        assert!(settings.contains("water_quality = high"));
        assert!(settings.contains("volumetrics_raymarch_resolution_unclamped = off"));
        let after_ini = fs::read(ini_path(&p)).unwrap();
        let after_key = key(&p);
        let after_cap = p.frame_rate();
        let after_stamp = ini_doc(&p).stamp;
        let after_state = fs::read(&p.state).unwrap();
        let views = views(&p, &daily, &applied);
        assert!(views.iter().find(|v| v.id == "ps5_pro").unwrap().active);
        let again = preview(&p, "ps5_pro", &after_key, &after_cap, &after_stamp).unwrap();
        assert!(again.switches.is_empty() && again.settings.is_empty() && again.active);
        assert!(apply(&p, "ps5_pro", &after_key, &after_cap, &after_stamp).unwrap().is_none());

        let undo = apply(&p, "high_end", &after_key, &after_cap, &after_stamp)
            .unwrap()
            .expect("high end changes rows");
        // Applying high_end stored the previous (ps5_pro) state as undo; check
        // restore returns exactly the ps5_pro files and rejects stale calls.
        let high_key = key(&p);
        let high_stamp = ini_doc(&p).stamp;
        assert!(preview(&p, "ps5_pro", &high_key, &after_cap, &high_stamp).is_ok());
        assert!(preview(&p, "high_end", &high_key, &after_cap, &high_stamp).unwrap().active);
        assert!(can_restore(Some(&undo), &p.load_state(&daily), &daily, &after_cap, &high_stamp));
        // A direct PS5 Pro undo snapshot is exercised below with a fresh apply.
        restore(&p, &undo, &high_key, &after_cap, &high_stamp).unwrap();
        assert!(ini_doc(&p).stamp == after_stamp);
        assert!(fs::read(ini_path(&p)).unwrap() == after_ini);
        assert_eq!(key(&p), after_key);
        assert_eq!(fs::read(&p.state).unwrap(), after_state);
        assert!(!can_restore(Some(&undo), &p.load_state(&daily), &daily, &after_cap, &after_stamp));

        fs::remove_dir_all(&p.root).unwrap();
    }

    #[test]
    fn one_step_restore_returns_to_the_days_before_the_first_preset_including_cap() {
        let p = fixture();
        fs::write(&p.options, "frame_rate = 60\r\nother = 6\r\n").unwrap();
        let dir_key = key(&p);
        let stamp = ini_doc(&p).stamp;
        let before_state = fs::read(&p.state).unwrap();
        let before_ini = fs::read(ini_path(&p)).unwrap();
        let before_options = fs::read(&p.options).unwrap();
        let undo = apply(&p, "low_end", &dir_key, "60", &stamp).unwrap().unwrap();
        assert_eq!(p.frame_rate(), "30");
        let applied = p.load_state(&p.read_daily().unwrap());
        assert!(applied.series_s);
        assert!(applied.overrides.contains_key("LARP_UPSCALER"));
        let settings = fs::read_to_string(ini_path(&p)).unwrap();
        assert!(settings.contains("upscaler = dlss"));
        assert!(settings.contains("upscaler_mode = performance"));
        assert!(settings.contains("frame_generation = off"));
        assert!(settings.contains("ray_tracing = reduced"));
        // Rows owned by the preset union but not set by Low End are cleared to default,
        // so nothing from a previous PS5 Pro/High End tier survives.
        assert!(!settings.contains("bvh_quality = ultra"));
        assert!(!settings.contains("water_quality = high"));
        let daily = p.read_daily().unwrap();
        let now = p.load_state(&daily);
        let views = views(&p, &daily, &now);
        assert!(views.iter().find(|v| v.id == "low_end").unwrap().active);
        let cap = p.frame_rate();
        let after_stamp = ini_doc(&p).stamp;
        let after_key = key(&p);
        assert!(can_restore(Some(&undo), &now, &daily, &cap, &after_stamp));
        // Stale key/stamp refused.
        assert!(restore(&p, &undo, "stale", &cap, &after_stamp).is_err());
        assert!(restore(&p, &undo, &after_key, "60", &after_stamp).is_err());
        assert!(restore(&p, &undo, &after_key, &cap, "stale").is_err());
        restore(&p, &undo, &after_key, &cap, &after_stamp).unwrap();
        assert_eq!(p.frame_rate(), "60");
        assert_eq!(fs::read(&p.options).unwrap(), before_options);
        assert_eq!(fs::read(ini_path(&p)).unwrap(), before_ini);
        assert_eq!(key(&p), dir_key);
        assert_eq!(fs::read(&p.state).unwrap(), before_state);
        fs::remove_dir_all(&p.root).unwrap();
    }

    #[test]
    fn switching_between_presets_clears_the_previous_preset_tier() {
        let p = fixture();
        let dir_key = key(&p);
        let stamp = ini_doc(&p).stamp;
        apply(&p, "ps5_pro", &dir_key, "60", &stamp).unwrap().unwrap();
        let state = p.load_state(&p.read_daily().unwrap());
        let daily = p.read_daily().unwrap();
        let key1 = state.review_key(&daily);
        let stamp1 = ini_doc(&p).stamp;
        apply(&p, "low_end", &key1, "60", &stamp1).unwrap().unwrap();
        let settings = fs::read_to_string(ini_path(&p)).unwrap();
        assert!(settings.contains("upscaler = dlss"));
        assert!(settings.contains("ray_tracing = reduced"));
        // PS5 Pro's lower-quality rows are cleared to default, not left behind.
        assert!(!settings.contains("bvh_quality = ultra"));
        assert!(!settings.contains("global_illumination_quality = high"));
        // Display rows stay.
        assert!(settings.contains("hdr = on"));
        assert!(settings.contains("resolution = 3840x2160"));
        let state = p.load_state(&daily);
        assert!(state.series_s);
        let cap = p.frame_rate();
        let key2 = state.review_key(&daily);
        let stamp2 = ini_doc(&p).stamp;
        apply(&p, "high_end", &key2, &cap, &stamp2).unwrap().unwrap();
        let settings = fs::read_to_string(ini_path(&p)).unwrap();
        assert!(settings.contains("upscaler = dlss-rr"));
        assert!(settings.contains("upscaler_sharpening = 0.2"));
        assert!(settings.contains("bvh_quality = ultra"));
        assert!(settings.contains("vehicle_hd_count = 8"));
        assert!(!settings.contains("upscaler_mode = performance"));
        let state = p.load_state(&daily);
        assert!(!state.series_s);
        assert_eq!(p.frame_rate(), "30", "High End leaves the saved cap alone");
        fs::remove_dir_all(&p.root).unwrap();
    }

    #[test]
    fn beer_rr_preset_previews_applies_and_restores() {
        let p = fixture();
        let daily = p.read_daily().unwrap();
        let dir_key = key(&p);
        let stamp = ini_doc(&p).stamp;
        let before_ini = fs::read(ini_path(&p)).unwrap();
        let before_state = fs::read(&p.state).unwrap();

        let view = preview(&p, "beer-rr", &dir_key, "60", &stamp).unwrap();
        assert_eq!(view.label, "Beer RR");
        assert!(view.blocked.is_none());
        for name in [
            "LARP_RR_RAW",
            "LARP_RR_RAW_TITLE",
            "LARP_RR_RT_BLEND",
            "LARP_RT_ULTRA",
        ] {
            assert!(view.switches.iter().any(|c| c.name == name), "{name}");
        }
        assert!(view.settings.iter().any(|c| {
            c.key == "reflection_quality" && c.after.as_deref() == Some("high")
        }));
        assert!(view.settings.iter().any(|c| {
            c.key == "upscaler" && c.after.as_deref() == Some("dlss-rr")
        }));
        assert_eq!(fs::read(&p.state).unwrap(), before_state);

        let undo = apply(&p, "beer-rr", &dir_key, "60", &stamp).unwrap().unwrap();
        let state = p.load_state(&daily);
        assert_eq!(
            state.overrides.get("LARP_RR_RAW").map(|v| v.val.as_str()),
            Some("\"1\"")
        );
        assert_eq!(
            state
                .overrides
                .get("LARP_RR_RAW_TITLE")
                .map(|v| v.val.as_str()),
            Some("\"beer\"")
        );
        assert_eq!(
            state
                .overrides
                .get("LARP_RR_RT_BLEND")
                .map(|v| v.val.as_str()),
            Some("\"off\"")
        );
        assert_eq!(
            state.overrides.get("LARP_RT_ULTRA").map(|v| v.val.as_str()),
            Some("\"crisp\"")
        );
        let settings = fs::read_to_string(ini_path(&p)).unwrap();
        assert!(settings.contains("upscaler = dlss-rr"));
        assert!(settings.contains("reflection_quality = high"));
        assert!(settings.contains("bvh_quality = ultra"));
        let run = model::rewrite(&daily, &state).0.join("\n");
        assert!(run.contains("$env:LARP_RR_RAW = \"1\""));
        assert!(run.contains("$env:LARP_RR_RAW_TITLE = \"beer\""));
        assert!(run.contains("$env:LARP_RR_RT_BLEND = \"off\""));
        assert!(run.contains("$env:LARP_RT_ULTRA = \"crisp\""));
        let views = views(&p, &daily, &state);
        assert!(views.iter().find(|v| v.id == "beer-rr").unwrap().active);
        let after_key = key(&p);
        let after_cap = p.frame_rate();
        let after_stamp = ini_doc(&p).stamp;
        assert!(can_restore(
            Some(&undo),
            &state,
            &daily,
            &after_cap,
            &after_stamp
        ));
        restore(&p, &undo, &after_key, &after_cap, &after_stamp).unwrap();
        assert_eq!(fs::read(ini_path(&p)).unwrap(), before_ini);
        assert_eq!(fs::read(&p.state).unwrap(), before_state);
        assert_eq!(key(&p), dir_key);
        fs::remove_dir_all(&p.root).unwrap();
    }

    #[test]
    fn preset_without_settings_file_still_applies_launcher_switches() {
        let p = fixture();
        fs::remove_file(ini_path(&p)).unwrap();
        let dir_key = key(&p);
        let view = preview(&p, "ps5_pro", &dir_key, "60", "").unwrap();
        assert!(!view.settings_available);
        assert!(view.settings.is_empty());
        assert!(view.settings_note.is_some());
        let undo = apply(&p, "ps5_pro", &dir_key, "60", "").unwrap().unwrap();
        assert!(undo.settings.is_none());
        assert!(!ini_path(&p).exists(), "the game has not created settings.ini yet");
        let daily = p.read_daily().unwrap();
        let state = p.load_state(&daily);
        assert!(state.overrides.contains_key("LARP_UPSCALER"));
        let after_key = state.review_key(&daily);
        let after_cap = p.frame_rate();
        restore(&p, &undo, &after_key, &after_cap, "").unwrap();
        assert!(!p.load_state(&daily).overrides.contains_key("LARP_UPSCALER"));
        fs::remove_dir_all(&p.root).unwrap();
    }
}
