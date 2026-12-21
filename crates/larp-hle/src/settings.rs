//! The layer's settings for the title (`larp_game::settings`): the
//! settings file beside the saves, the values it gives put into the
//! title's settings blocks at the title's own points, and the menu over
//! the game that changes them (F10, [`input`]).
//!
//! How a value reaches the title: at the entry of every
//! `frame_settings_mgr_apply` ([`applying`]), the block the title is about
//! to make current gets every value of ours, so the boot apply has them
//! before anything reads them. What this run puts in is fixed at the start
//! for an option that takes effect at the next start. An option that takes
//! effect while the title runs is changed the way the title's menu pages
//! change a setting: at the entry of the condition of the settings
//! manager's update ([`asking`]), which the title asks every frame, a copy
//! of the current block with the new value goes to the manager's set. The set keeps it as
//! pending, which the update then commits through the apply, or, for a
//! field of the title's restart list, as restart-pending with a frame
//! reset asked for, which the render thread commits at its next frame
//! boundary before it makes the renderer's resources again
//! (`larp_game::settings::When::Reset`).
//!
//! An option the title takes only at its start (the output size) is given
//! at the launch by its environment variable and is in neither the file nor
//! the menu (`larp_game::settings::Setting::at_launch`).

mod file;
mod look;
mod menu;
mod display;
/// `LARP_NS_XML`: native-settings' `NativeSettings.xml` from this build's options.
pub(crate) mod nsxml;
pub(crate) mod extras;
mod share;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, Ordering};

use larp_game::hooks::SettingsManager;
use larp_game::settings::{BLOCK_SIZE, Kind, Page, SETTINGS, Setting, Target, When, size, size_of};

pub(crate) use menu::enabled as menu_enabled;
pub use menu::{BACK, CONFIRM, DOWN, FIRST_PERSON, LEFT, NEXT_PAGE, PREV_PAGE, RESET_ROW, RIGHT, TOGGLE, UP, input, menu_keys, mouse_message};

/// An option's value: one of its choices, or `None`, the title's own (the
/// layer's, for one of the layer's options).
type Pick = Option<usize>;

struct Opt {
    def: &'static Setting,
    /// The file's value.
    wanted: Pick,
    /// What this run puts into the title: the file's value at the start for
    /// an option that takes effect at the next start, the last one given to
    /// the title for one that takes effect at once.
    running: Pick,
    /// A change of an option that takes effect at once, waiting for the
    /// manager's next update.
    queued: Option<Pick>,
    /// The title's own value as its blocks carry it where ours is not in
    /// them (read at its first apply for every option).
    title: Option<f64>,
    /// The environment's value, when a variable fixes the option: its text
    /// and the number.
    env: Option<(String, f64)>,
}

/// When an upscaler or render-scale change takes effect: through the
/// title's frame reset when the upscaler is taken while the title runs,
/// unless `LARP_DEFER_UPSCALER_RESET` keeps it for the next start (the menu
/// saves the value either way). Making the upscaler's targets again while
/// frames are in flight lost the device on some setups.
fn upscaler_when(live: bool, defer: bool) -> When {
    if !live {
        When::Start("neither DLSS nor FSR is there, or no hook of the title's frame reset")
    } else if defer {
        When::Start("upscaler changes are kept for the next start by LARP_DEFER_UPSCALER_RESET")
    } else {
        When::Reset
    }
}

/// `LARP_DEFER_UPSCALER_RESET` (opt-in: `1`/`on`/`true`/`yes`; unset or
/// anything else is off), read once. From VODKA PR #4582 (VGLALALA,
/// GPL-3.0-or-later; original by lalatarkas).
fn defer_upscaler_reset() -> bool {
    static DEFER: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *DEFER.get_or_init(|| {
        let on = std::env::var("LARP_DEFER_UPSCALER_RESET").ok().is_some_and(|v| {
            matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes")
        });
        if on {
            tracing::info!(
                "settings: upscaler and render-scale changes are kept for the next start (LARP_DEFER_UPSCALER_RESET=1)"
            );
        }
        on
    })
}

impl Opt {
    /// The number this run writes, if any.
    fn written(&self) -> Option<f64> {
        self.env
            .as_ref()
            .map(|e| e.1)
            .or_else(|| self.running.map(|i| self.def.choices[i].value))
    }

    /// When a change takes effect in this run. One of the layer's own
    /// options does not go through the title's settings manager.
    fn when(&self, live: bool) -> When {
        match self.def.when {
            When::Now | When::Reset if !live && self.def.target.in_block() => {
                When::Start("no hook of the condition of the settings manager's update")
            }
            When::Reset if matches!(self.def.target, Target::Upscaler | Target::UpscalerScale) => {
                upscaler_when(larp_gpu::dlss::live(), defer_upscaler_reset())
            }
            w => w,
        }
    }

    fn text(&self, pick: Pick) -> String {
        match pick {
            Some(i) => choice_display(self.def, self.def.choices[i].text),
            None if let Some(ours) = self.def.target.layer_default() => format!("default ({})", choice_display(self.def, ours)),
            None if self.def.key == "taa" && larp_gpu::dlss::external_active() && !keep_game_taa() => {
                "default (0)".to_owned()
            }
            None => match self.title {
                Some(v) => format!("title ({})", self.number(v)),
                None => "title".to_owned(),
            },
        }
    }

    /// The value the menu shows: the display-mode row shows what the window
    /// is now (`display::row_mode`), other rows their wanted value.
    fn shown(&self) -> String {
        if self.def.target == Target::DisplayMode {
            display::row_mode(self.wanted).to_owned()
        } else {
            self.text(self.wanted)
        }
    }

    /// A number as its choice's text if one has it.
    fn number(&self, v: f64) -> String {
        if let Some(c) = self.def.choices.iter().find(|c| (c.value - v).abs() < 1e-4) {
            return c.text.to_owned();
        }
        if let Target::OutputSize { .. } = self.def.target {
            let (w, h) = size_of(v);
            return format!("{w}x{h}");
        }
        let t = format!("{v:.3}");
        t.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}

struct State {
    path: PathBuf,
    file: file::File,
    opts: Vec<Opt>,
    menu: menu::Menu,
    /// The title's settings manager as the hooks found it, and whether its
    /// update is hooked (changes at once).
    manager: Option<&'static SettingsManager>,
    live: bool,
    /// The title's first apply was seen.
    applied: bool,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
/// A change waits for the manager's update: the one thing the update's
/// hook reads while none does.
static QUEUED: AtomicBool = AtomicBool::new(false);
/// Whether the title's settings manager apply hook is installed (set in [`hooked`],
/// before title code runs; the raw reflection title checks require it). Ported from
/// LMB v0.8.1.
static APPLIED: AtomicBool = AtomicBool::new(false);

fn state() -> std::sync::MutexGuard<'static, Option<State>> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether the settings apply hook is installed, so the layer's settings floors reach the
/// title (ported from LMB v0.8.1).
pub fn applied() -> bool {
    APPLIED.load(Ordering::Relaxed)
}

/// Whether the settings update's condition hook is live (ported from LMB v0.8.1).
pub fn live() -> bool {
    state().as_ref().is_some_and(|s| s.live)
}

/// The upscaler choice this run writes into the title's settings, if any (ported from LMB
/// v0.8.1; used by the raw reflection boot check).
pub(crate) fn boot_upscaler() -> Option<u32> {
    let state = state();
    let opt = state.as_ref()?.opts.iter().find(|o| o.def.target == Target::Upscaler)?;
    opt.written().map(|v| v as u32)
}

/// Whether `LARP_RT_GI_ULTRA` opts into Ultra RT GI (ported from LMB v0.8.1).
fn gi_ultra_allowed(opt_in: Option<&str>) -> bool {
    opt_in.is_some_and(|v| v.trim() == "1")
}

/// Whether the user enabled Ultra RT GI for this launch (`LARP_RT_GI_ULTRA=1`, ported from LMB
/// v0.8.1).
pub(crate) fn gi_ultra_requested() -> bool {
    static REQUESTED: OnceLock<bool> = OnceLock::new();
    *REQUESTED.get_or_init(|| gi_ultra_allowed(std::env::var("LARP_RT_GI_ULTRA").ok().as_deref()))
}

/// Holds Ultra GI at High until the user opts in and the Q3 guards are ready (ported from LMB
/// v0.8.1).
fn clamp_gi_ultra(
    written: Option<f64>,
    title: Option<f64>,
    gi_ultra_requested: bool,
    q3_ready: bool,
) -> Option<f64> {
    if !(gi_ultra_requested && q3_ready) && written.or(title).is_some_and(|v| v >= 3.0) {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            if gi_ultra_requested {
                println!("settings       Ultra GI held at High because the Q3 safety guards are unavailable");
            } else {
                println!("settings       Ultra GI held at High (enable Ultra Ray-Traced GI and restart to use it)");
            }
        });
        return Some(2.0);
    }
    written
}

/// Whether `reflection_quality` is held at Ultra because the raw-reflection title mode is armed
/// (ported from LMB v0.8.1).
fn raw_reflections_held(key: &str, armed: bool) -> bool {
    armed && key == "reflection_quality"
}

/// The output size this run gives the title (the environment's, else the
/// file's), after [`load`]; `None` when the title keeps its saved one.
pub fn output_size() -> Option<(u32, u32)> {
    let state = state();
    let opt = state.as_ref()?.opts.iter().find(|o| matches!(o.def.target, Target::OutputSize { .. }))?;
    opt.written().map(size_of)
}

/// Whether the DualSense's audio haptics are wanted this run (F10 "Pad
/// haptics", `LARP_DS_HAPTICS=1`), after [`load`]: the mixer is hooked before
/// the title runs only when they are.
pub fn haptics_wanted() -> bool {
    let state = state();
    state
        .as_ref()
        .and_then(|s| s.opts.iter().find(|o| matches!(o.def.target, Target::DsHaptics)))
        .and_then(|o| o.written())
        == Some(1.0)
}

/// Whether the keyboard key caps replace the title's button prompts (F10 "Keyboard icons", `LARP_KEY_PROMPTS`),
/// after [`load`]; off by default.
pub fn key_prompts() -> bool {
    let state = state();
    state
        .as_ref()
        .and_then(|s| s.opts.iter().find(|o| matches!(o.def.target, Target::KeyPrompts)))
        .and_then(|o| o.written())
        == Some(1.0)
}

/// Whether the title lays its UI out on 3840x2160 (16:9) and scales it
/// onto the output, as [`ui_layout`] has it: at every output but 4K, unless
/// `LARP_LEGACY_UI=0`.
pub fn legacy_ui() -> bool {
    legacy_ui_at(output_size())
}

/// [`legacy_ui`] for an output of `output` (`None`: the title's own,
/// 3840x2160). Takes no lock: [`applying`] holds the state's.
fn legacy_ui_at(output: Option<(u32, u32)>) -> bool {
    std::env::var("LARP_LEGACY_UI").as_deref().map(str::trim) != Ok("0")
        && output.is_some_and(|(w, h)| w > 0 && h > 0 && ((w, h) != (3840, 2160) || fw_ui_plane()))
}

/// LARP_FW_UI_PLANE read as a value: on unless 0/off/false/no
/// (trimmed, case-insensitive); unset or unrecognised keeps it on. The
/// same parse larp_gpu's Frame Warp guard uses for the same variable.
pub fn fw_ui_plane_enabled(value: Option<&str>) -> bool {
    !matches!(
        value.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("0" | "false" | "off" | "no")
    )
}

/// Whether the run keeps a separate UI overlay plane at a 3840x2160
/// output (VODKA PR #2808), so the scene plane stays HUD-less for Frame
/// Warp and DLSS-G. On by default; LARP_FW_UI_PLANE=0 (or
/// off/false/no) restores the old single plane at 4K, and
/// LARP_LEGACY_UI=0 turns the plane off first (ui_layout's first arm),
/// so the back-buffer budget, which reads this, stays matched to what
/// the title actually makes in both cases. Read once.
pub fn fw_ui_plane() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        fw_ui_plane_enabled(std::env::var("LARP_FW_UI_PLANE").ok().as_deref())
            && std::env::var("LARP_LEGACY_UI").as_deref() != Ok("0")
    })
}

/// Whether a run at `run` gets a separate UI plane of size `plane`:
/// the plane differs from the output (the old rule), or it is a
/// 3840x2160 output with fw_ui_plane on (a plane of the output's
/// own size, kept separate so the scene plane carries no HUD). An
/// output whose plane is its own size at any other size keeps the old
/// no-plane behaviour even with the switch on.
fn separate_ui_plane(run: (u32, u32), plane: (u32, u32), fw_on: bool) -> bool {
    (run.0 > 0 && run.1 > 0 && plane != run) || (fw_on && run == (3840, 2160))
}

/// Whether the title's UI plane takes the output's own shape at 4K height
/// on screens wider than 16:9 (`LARP_ULTRAWIDE_HUD=1`), so the HUD and the
/// menus reach the screen's corners instead of sitting in a centred 16:9
/// box (the idea of VI-Ultrawide's `hud_k` at 1.0). Off by default; the
/// F10 row's value (next start) when the variable is not set.
pub fn ultrawide_hud() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| launch_switch("ultrawide_hud"))
}

/// The size the title lays its interface out at and draws it into for an
/// output of this size, and so the size of its UI plane when that is not
/// the output itself ([`ui_layout`]). 3840x2160 as the console has it, at
/// every output but 4K; with [`ultrawide_hud`] the output's shape at 2160
/// high, as VI-Ultrawide's `hud_k` lays it out (5120x1440 -> 7680x2160,
/// 3440x1440 -> 5160x2160): the title lays the HUD out as it does at 4K and
/// this layer, scaling the plane onto the window (`larp_gpu` `planes`),
/// leaves it in the screen's own corners at 4K proportions.
pub fn ui_plane(output: (u32, u32)) -> (u32, u32) {
    ui_plane_for(output, ultrawide_hud())
}

/// [`ui_plane`] for a switch reading `ultrawide` (takes no environment).
fn ui_plane_for((w, h): (u32, u32), ultrawide: bool) -> (u32, u32) {
    // Not wider than 16:9, or unknown: the 16:9 plane, centred in the window
    // (at 4K, of the output's own size: no plane).
    let wider = u64::from(w) * 2160 > u64::from(h) * 3840;
    if !ultrawide || w == 0 || h == 0 || !wider {
        return (3840, 2160);
    }
    // 4K proportions by height, and the largest 2D texture (16384) as the
    // most either side: a UI target is a texture of the title's.
    let k = (2160.0 / f64::from(h)).max(1.0).min(16384.0 / f64::from(w.max(h)));
    let even = |v: f64| ((v.round() as u32) & !1).max(2);
    (even(f64::from(w) * k), even(f64::from(h) * k))
}

/// The start switches (`Target::Launch`) as [`load`] found them: the key
/// and whether it is on this run (the variable's value, else the file's).
static LAUNCH: Mutex<Vec<(&'static str, bool)>> = Mutex::new(Vec::new());

/// Whether a start switch (`Target::Launch`: `ultrawide_hud`, `exit_game`,
/// `pad_hides_cursor`) is on this run: its variable when set, read as the
/// feature always read it, else the settings file's value (the F10 row, at
/// the next start); off with neither. Takes no lock of the state's.
pub fn launch_switch(key: &str) -> bool {
    if let Some(&(_, on)) = LAUNCH.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(k, _)| *k == key) {
        return on;
    }
    // Before [`load`] (or without it): the variable alone, as before.
    let var = SETTINGS.iter().find(|s| s.key == key).and_then(|s| s.env);
    var.and_then(|v| std::env::var(v).ok()).is_some_and(|text| launch_env_on(key, &text))
}

/// A start switch's variable read as its feature always read it:
/// `LARP_ULTRAWIDE_HUD` on only at `1`; `LARP_EXIT_GAME` at `1`, `on`,
/// `true` or `yes`; `LARP_PAD_HIDES_CURSOR` at `1` or `on` (any case).
fn launch_env_on(key: &str, text: &str) -> bool {
    let t = text.trim().to_ascii_lowercase();
    match key {
        "ultrawide_hud" => t == "1",
        "exit_game" => matches!(t.as_str(), "1" | "on" | "true" | "yes"),
        _ => matches!(t.as_str(), "1" | "on"),
    }
}

/// The menu's label for a choice: the file's word, with the overlay keys
/// spelled out for people (e.g. `pageup` as `Page Up`).
fn choice_display(def: &Setting, text: &str) -> String {
    if def.target != Target::PanelKey {
        return text.to_owned();
    }
    match text {
        "pageup" => "Page Up".to_owned(),
        "pagedown" => "Page Down".to_owned(),
        "scrolllock" => "Scroll Lock".to_owned(),
        "printscreen" => "Print Screen".to_owned(),
        name => {
            let mut label = name.to_owned();
            if let Some(first) = label.get_mut(..1) {
                first.make_ascii_uppercase();
            }
            label
        }
    }
}

/// The choice of `s` whose text is `value` (any case) or whose number it
/// is; `Some(None)` for `default`, `None` if it is neither.
fn parse(s: &Setting, value: &str) -> Option<Pick> {
    if value.eq_ignore_ascii_case("default") {
        return Some(None);
    }
    if s.target == Target::FrameWarp {
        return larp_gpu::framewarp::Mode::parse(value).map(|m| Some(m as usize));
    }
    if s.target == Target::DisplayMode
        && let Some(mode) = display::mode_named(value)
        && let Some(i) = s.choices.iter().position(|c| c.text == mode)
    {
        return Some(Some(i));
    }
    s.choice_index(value).map(Some)
}

/// The launcher's ray-tracing preset switch.
const RT_PRESET_VAR: &str = "LARP_RT_PRESET";

/// `LARP_RT_PRESET=fast` (off unless exactly `fast`): read once.
fn rt_preset_fast() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| rt_preset_on(std::env::var(RT_PRESET_VAR).ok().as_deref()))
}

/// Whether the variable's text turns the preset on: only exactly `fast`.
fn rt_preset_on(text: Option<&str>) -> bool {
    text == Some("fast")
}

/// The value the `fast` ray-tracing preset fixes `key` at, when `fast` is on. Ported from
/// DropItLikeItsHot (RicerBoy, GPL-3.0; its 1.2.4 changelog "New ray-tracing defaults (faster,
/// same picture)", its bench on an RTX 5080: 32.8 fps against 28.8): soft shadows and the
/// ray-tracing structures at Low (the title's own: High). Its other two rows need nothing here:
/// local shadows are the title's own Low, and sun shadows already run at Medium at least
/// ([`floor`]).
fn rt_preset(key: &str, fast: bool) -> Option<f64> {
    const LOW: f64 = 0.0;
    match key {
        "shadow_soft_shadows" | "bvh_quality" if fast => Some(LOW),
        _ => None,
    }
}

/// The variable that fixes `def` when [`env`] gave it a value: its own, else the preset's.
fn env_var(def: &Setting) -> Option<&'static str> {
    if def.target == Target::DisplayMode
        && let Some(var) = display::env_var()
    {
        return Some(var);
    }
    def.env.or_else(|| rt_preset(def.key, true).map(|_| RT_PRESET_VAR))
}

/// F10 writes mode names, while many scripts use a numeric render scale.
/// Resolve names from the same table as the menu. Keep custom scales exact.
fn scale_choice(s: &Setting, text: &str, names: bool) -> Option<f64> {
    let text = text.trim();
    if let Ok(scale) = text.parse::<f64>() {
        return (0.33..=1.0).contains(&scale).then_some(scale);
    }
    if !names {
        return None;
    }
    s.choices.iter()
        .find(|c| c.text.eq_ignore_ascii_case(text))
        .map(|c| c.value)
}

fn scale_names(value: Option<&str>) -> bool {
    !value.is_some_and(|v| v.trim() == "0" || v.trim().eq_ignore_ascii_case("off"))
}

/// The environment's value for `s`, if a variable fixes it (its own variable, else the
/// `fast` ray-tracing preset for the rows it covers).
fn env(s: &Setting) -> Option<(String, f64)> {
    if s.target == Target::DisplayMode {
        return display::env_value();
    }
    if s.env.is_none()
        && let Some(v) = rt_preset(s.key, rt_preset_fast())
    {
        let text = s.choices.iter().find(|c| (c.value - v).abs() < 1e-4).map_or_else(|| v.to_string(), |c| c.text.to_owned());
        return Some((text, v));
    }
    let var = s.env?;
    let text = std::env::var(var).ok()?;
    let value = match s.target {
        Target::UpscalerScale => scale_choice(
            s, &text, scale_names(std::env::var("LARP_SCALE_NAMES").ok().as_deref()),
        ),
        Target::Field { .. } => text
            .trim()
            .parse::<u32>()
            .ok()
            .filter(|r| (1..=1000).contains(r))
            .map(f64::from),
        // One of the option's own values, by its text, or its number; off
        // also leaves the title's upscaler unhooked
        // (`larp_gpu::dlss::wanted`).
        Target::Upscaler | Target::FrameGenerator => match text.trim() {
            "0" if s.target == Target::Upscaler => Some(0.0),
            "1" => Some(1.0),
            "2" => Some(2.0),
            "3" if s.target == Target::FrameGenerator => Some(3.0),
            "4" if s.target == Target::FrameGenerator => Some(4.0),
            t => s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(t)).map(|c| c.value),
        },
        // A strength from 0 to 1, or off.
        Target::Sharpening => match text.trim() {
            t if t.eq_ignore_ascii_case("off") => Some(0.0),
            t => t.parse::<f64>().ok().filter(|v| (0.0..=1.0).contains(v)),
        },
        Target::Exposure => match text.trim() {
            t if t.eq_ignore_ascii_case("off") => Some(0.0),
            t => t.parse::<f64>().ok().filter(|v| (-2.0..=2.0).contains(v)),
        },
        // One of the option's own values, by its text.
        Target::Reflex | Target::Fullscreen | Target::DisplayMode | Target::MfgUnlocker | Target::VehicleCamera | Target::KeyPrompts | Target::RayTracing | Target::Graphics => s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(text.trim())).map(|c| c.value),
        // A switch, by 0 or 1 as well as by its choices' text.
        Target::MouseSpeed { .. } => None, // never forced by an environment variable
        Target::FirstPerson | Target::Rumble => match text.trim() {
            "0" => Some(0.0),
            "1" => Some(1.0),
            t => s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(t)).map(|c| c.value),
        },
        // Horizontal degrees at 16:9, 70 to 120, or the game's own.
        Target::FirstPersonFov => match text.trim() {
            t if t.eq_ignore_ascii_case("game")
                || t.eq_ignore_ascii_case("default")
                || t == "0" =>
            {
                Some(0.0)
            }
            t => t.parse::<f64>().ok().filter(|v| (70.0..=120.0).contains(v)),
        },
        // The same, or the variable's numbers: 0 none, 1 or 2 one picture
        // to each frame, 3 two, 4 three.
        Target::FrameGeneration => match text.trim() {
            "0" => Some(0.0),
            "1" | "2" => Some(1.0),
            "3" => Some(2.0),
            "4" => Some(3.0),
            t => s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(t)).map(|c| c.value),
        },
        // One of the title's sizes, by its text (`2560x1440`).
        Target::OutputSize { .. } => s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(text.trim())).map(|c| c.value),
        // The pad rows: a choice's text (the words each variable took), or
        // a number.
        Target::DsLightbar => s
            .choices
            .iter()
            .find(|c| c.text.eq_ignore_ascii_case(text.trim()))
            .map(|c| c.value),
        Target::DsHaptics => match text.trim() {
            "1" => Some(1.0),
            "0" => Some(0.0),
            t => s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(t)).map(|c| c.value),
        },
        Target::DsHapticsGain => text.trim().parse::<f64>().ok().filter(|v| (-24.0..=24.0).contains(v)),
        // `wall` the wall, anything else the vibration (as before).
        Target::DsTriggerRumble => Some(if text.trim().eq_ignore_ascii_case("wall") { 1.0 } else { 0.0 }),
        // A start switch: on or off as its feature reads the variable.
        Target::Launch => Some(if launch_env_on(s.key, &text) { 1.0 } else { 0.0 }),
        Target::FrameWarp => larp_gpu::framewarp::Mode::parse(&text).map(|m| f64::from(m as u8)),
        Target::PanelKey => {
            return panel_key_env(s, var, &text);
        }
        // The levels down, 0 to 2, or one of the option's own values.
        Target::TextureDetail => match text.trim() {
            "0" => Some(0.0),
            "1" => Some(1.0),
            "2" => Some(2.0),
            t => s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(t)).map(|c| c.value),
        },
    };
    match value {
        Some(v) => Some((text.trim().to_owned(), v)),
        None => {
            tracing::warn!("settings: {var}={text} is not a value this option takes, not used");
            None
        }
    }
}

/// `LARP_PANEL_KEY`: a declared key or alias; an invalid value warns and
/// falls back to the default F9 (F10 stays the settings menu key).
fn panel_key_env(s: &Setting, var: &str, text: &str) -> Option<(String, f64)> {
    let pick = parse(s, text.trim()).unwrap_or_else(|| {
        tracing::warn!("settings: {var}={text} is not a supported overlay key (F10 is reserved), using F9");
        None
    });
    let index = pick.or_else(|| s.choice_index(s.target.layer_default()?))?;
    let choice = s.choices[index];
    Some((choice_display(s, choice.text), choice.value))
}

/// Gives the layer the value of one of its own options that takes effect
/// while the title runs (`None`: its default); nothing for the others.
fn ours(def: &Setting, value: Option<f64>) {
    use larp_gpu::reflex::{self, Mode};
    match def.target {
        Target::Fullscreen => larp_gpu::ask_fullscreen(value == Some(1.0)),
        Target::DisplayMode => {
            let mode = display::mode_of(value);
            display::note_chosen(mode);
            let _ = larp_gpu::set_borderless(mode != "windowed");
        }
        Target::MfgUnlocker => larp_gpu::dlss::allow_mfg_unlocker(value != Some(0.0)),
        Target::RayTracing => RT_MODE.store(value.map_or(2, |v| v as u8), std::sync::atomic::Ordering::Relaxed),
        Target::Graphics => GFX_ULTRA.store(value == Some(1.0), std::sync::atomic::Ordering::Relaxed),
        Target::Reflex => reflex::set(match value {
            Some(0.0) => Mode::Off,
            Some(2.0) => Mode::Boost,
            _ => Mode::On,
        }),
        Target::FrameGeneration => {
            larp_gpu::dlssfg::ask(value.unwrap_or(0.0) as u32);
        }
        Target::Upscaler => larp_gpu::dlss::ask_upscaler(value.map(|v| v as u32)),
        Target::UpscalerScale => larp_gpu::dlss::ask_scale(value.unwrap_or(0.5)),
        // Unset: the light default of PR #6916 while `LARP_SHARPEN_UPSCALED`
        // is on, the old 0 where it is 0/off; a strength that is set
        // (settings file or `LARP_SHARPENING`) is kept either way.
        Target::Sharpening => larp_gpu::sharpen::ask(value.unwrap_or_else(larp_gpu::sharpen::default_strength)),
        Target::KeyPrompts => {}
        Target::VehicleCamera => crate::vehicle::set_auto_center_mode(crate::vehicle::AutoCenterMode::from_u8(value.map_or(1, |v| v as u8))),
        Target::Exposure => larp_gpu::planes::ask_exposure(value.unwrap_or(0.0)),
        Target::FrameGenerator => larp_gpu::dlssfg::ask_generator(value.map(|v| v as u32)),
        Target::FrameWarp => larp_gpu::framewarp::set_mode(larp_gpu::framewarp::Mode::from_u8(value.map_or(0, |v| v as u8))),
        Target::TextureDetail => larp_gpu::cardmem::ask_texture_drop(value.unwrap_or(0.0) as u32),
        Target::FirstPerson => crate::firstperson::set(value == Some(1.0)),
        // The colour is the row's word, not a number; `None` (default) leaves
        // it to `LARP_DS_LIGHTBAR` and the title.
        Target::DsLightbar => match value.and_then(|v| def.choices.get(v as usize)) {
            Some(choice) => crate::modules::gameinput::set_dualsense_lightbar(Some(choice.text)),
            None => crate::modules::gameinput::reset_dualsense_lightbar(),
        },
        Target::DsHaptics => {
            crate::modules::gameinput::set_dualsense_haptics(if value == Some(1.0) { "on" } else { "off" });
        }
        Target::DsHapticsGain => match value {
            Some(db) => crate::modules::gameinput::set_dualsense_haptics_gain_db(db as f32),
            None => crate::modules::gameinput::reset_dualsense_haptics_gain_default(),
        },
        Target::DsTriggerRumble => {
            crate::modules::gameinput::set_dualsense_trigger_rumble(value.map(|v| v == 1.0));
        }
        Target::FirstPersonFov => crate::firstperson::set_fov(value.map(|v| v as f32)),
        Target::Rumble => crate::modules::gameinput::set_rumble_enabled(value != Some(0.0)),
        Target::MouseSpeed { aiming } => crate::modules::gameinput::tuning::set(aiming, value),
        Target::PanelKey => {
            let default = def.target.layer_default().unwrap_or("f9");
            let vk = value.map_or_else(
                || def.choices.iter().find(|c| c.text == default).map_or(0x78, |c| c.value as u8),
                |v| v as u8,
            );
            crate::modules::gameinput::set_perf_key(vk);
        }
        // Read once by its feature ([`launch_switch`]); kept for it here.
        Target::Launch => {
            let mut launch = LAUNCH.lock().unwrap_or_else(|e| e.into_inner());
            launch.retain(|(k, _)| *k != def.key);
            launch.push((def.key, value == Some(1.0)));
        }
        Target::Field { .. } | Target::OutputSize { .. } => {}
    }
}

/// How one of the layer's own options stands, where it can say: a line
/// for the menu, empty with nothing to say.
fn ours_status(target: Target) -> String {
    match target {
        Target::Reflex => larp_gpu::reflex::status(),
        Target::FrameWarp => larp_gpu::framewarp::status(),
        Target::Fullscreen | Target::DisplayMode | Target::VehicleCamera | Target::KeyPrompts | Target::RayTracing | Target::Graphics | Target::FirstPerson | Target::FirstPersonFov | Target::DsLightbar | Target::DsHapticsGain | Target::DsTriggerRumble | Target::Launch | Target::PanelKey => String::new(),
        // Whether the row can change them while the game runs, and whether
        // they play now.
        Target::DsHaptics => {
            if !crate::modules::gameinput::dualsense_haptics_live() {
                "The mixer is not hooked: on takes effect at the next start.".to_owned()
            } else if !crate::modules::gameinput::dualsense_haptics_active() {
                "Not playing now.".to_owned()
            } else if crate::modules::gameinput::dualsense_haptics_wireless() {
                if crate::modules::gameinput::rumble_enabled() {
                    "Bluetooth haptics ready.".to_owned()
                } else {
                    "Bluetooth haptics muted. Turn on rumble to play them.".to_owned()
                }
            } else if crate::modules::gameinput::dualsense_haptics_no_usb() {
                if crate::modules::gameinput::dualsense_bluetooth_enabled() {
                    "Waiting for a DualSense over USB or Bluetooth.".to_owned()
                } else {
                    "Connect a DualSense by USB or enable Bluetooth haptics in the launcher.".to_owned()
                }
            } else {
                "Playing now.".to_owned()
            }
        }
        Target::MouseSpeed { .. } => String::new(),
        Target::Rumble => {
            if crate::modules::gameinput::rumble_enabled() {
                String::new()
            } else {
                "The pads' motors are off.".to_owned()
            }
        }
        Target::MfgUnlocker => larp_gpu::dlss::mfg_unlocker_status(),
        Target::FrameGeneration => larp_gpu::dlssfg::status(),
        Target::Upscaler | Target::UpscalerScale => larp_gpu::dlss::status(),
        Target::Sharpening => larp_gpu::sharpen::status(),
        Target::Exposure => larp_gpu::planes::exposure_status(),
        Target::FrameGenerator => larp_gpu::dlssfg::status(),
        Target::TextureDetail => larp_gpu::cardmem::texture_drop_status(),
        Target::Field { .. } | Target::OutputSize { .. } => String::new(),
    }
}

/// Writes the file's text, through a new file put in its place.
fn save(path: &Path, text: &str) -> std::io::Result<()> {
    let new = path.with_extension("ini.new");
    std::fs::write(&new, text)?;
    std::fs::rename(&new, path)
}

/// The menu's own file (style, see-through, text size) beside the settings.
fn menu_path(settings: &Path) -> PathBuf {
    settings.with_file_name("menu_style.ini")
}

/// The menu's own file as `key = value` lines; empty when there is none.
fn menu_values(settings: &Path) -> BTreeMap<String, String> {
    let text = std::fs::read_to_string(menu_path(settings)).unwrap_or_default();
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() || line.starts_with([';', '#']) {
                return None;
            }
            let (key, value) = line.split_once('=')?;
            Some((key.trim().to_owned(), value.trim().to_owned()))
        })
        .collect()
}

/// Reads the settings file at `path`, writing it with its defaults first
/// if there is none, and says in the log what it changes. Call before the
/// title runs.
pub fn load(path: PathBuf) {
    let mut text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let text = file::default_text();
            match save(&path, &text) {
                Ok(()) => println!(
                    "settings       {} written with its defaults",
                    path.display()
                ),
                Err(e) => tracing::warn!(
                    "settings: {} not written ({e}), the defaults are used",
                    path.display()
                ),
            }
            text
        }
        Err(e) => {
            tracing::warn!(
                "settings: {} not read ({e}), the defaults are used",
                path.display()
            );
            String::new()
        }
    };
    // The display-mode row: decide the start's mode, migrate the old
    // `fullscreen` option out of settings.ini once, then read the file as
    // it stands. With `LARP_DISPLAY_MODE_ROW=0` nothing of this runs.
    let display_start = if larp_game::settings::display_mode_row() {
        let start = display::at_start(Some(&path), true);
        if let Ok(now) = std::fs::read_to_string(&path) {
            text = now;
        }
        Some(start)
    } else {
        None
    };
    let file = file::File::parse(&text);
    let mut opts: Vec<Opt> = SETTINGS
        .iter()
        .map(|def| Opt {
            def,
            wanted: None,
            running: None,
            queued: None,
            title: None,
            env: if larp_game::settings::active(def) { env(def) } else { None },
        })
        .collect();
    for line in file.strays() {
        tracing::warn!(
            "settings: {} line {line}: not a `key = value` line, ignored",
            path.display()
        );
    }
    for e in file.entries() {
        let Some(o) = opts
            .iter_mut()
            .find(|o| file::same(o.def.key, e.key, file::aligned()))
        else {
            if extras::KEYS.contains(&e.key) {
                continue;
            }
            tracing::warn!(
                "settings: {} line {}: unknown key `{}`, ignored",
                path.display(),
                e.line,
                e.key
            );
            continue;
        };
        if !larp_game::settings::active(o.def) {
            // The inactive half of the display-mode pair (the old Fullscreen
            // row or the new row), handled by the migration above.
            continue;
        }
        if o.def.at_launch() {
            // Not read from the file; `default` there asks for nothing.
            if !e.value.eq_ignore_ascii_case("default") {
                tracing::warn!(
                    "settings: {} line {}: {} is given at the launch ({}), not in this file; ignored",
                    path.display(),
                    e.line,
                    e.key,
                    o.def.env.unwrap_or_default()
                );
            }
            continue;
        }
        match parse(o.def, e.value) {
            Some(pick) => o.wanted = pick,
            None => tracing::warn!(
                "settings: {} line {}: `{}` is not a value of {} ({}), ignored",
                path.display(),
                e.line,
                e.value,
                e.key,
                file::values(o.def)
            ),
        }
    }
    // An old `on` that chose the start's mode still starts borderless even
    // where the migration could not write it to the row.
    if let Some(start) = display_start {
        if start.from == display::DisplayFrom::OldOption
            && start.mode != "windowed"
            && let Some(o) = opts.iter_mut().find(|o| o.def.target == Target::DisplayMode)
            && o.env.is_none()
            && o.wanted.is_none()
        {
            o.wanted = Some(display::pick_of(start.mode));
        }
        let _ = display::old_option_left(&file);
    }
    for o in &mut opts {
        o.running = o.wanted;
        if larp_game::settings::active(o.def) {
            ours(o.def, o.written());
        }
    }
    let set: Vec<String> = opts
        .iter()
        .filter(|o| o.wanted.is_some() && larp_game::settings::active(o.def))
        .map(|o| format!("{}={}", o.def.key, o.text(o.wanted)))
        .collect();
    let fixed: Vec<String> = opts
        .iter()
        .filter(|o| larp_game::settings::active(o.def))
        .filter_map(|o| {
            o.env
                .as_ref()
                .map(|(t, _)| format!("{}={t} ({})", o.def.key, env_var(o.def).unwrap_or_default()))
        })
        .collect();
    println!(
        "settings       {}: {}{}",
        path.display(),
        if set.is_empty() {
            "every option at default (the title's own values)".to_owned()
        } else {
            format!(
                "{} of {} options set: {}",
                set.len(),
                opts.iter().filter(|o| !o.def.at_launch() && larp_game::settings::active(o.def)).count(),
                set.join(", ")
            )
        },
        if fixed.is_empty() {
            String::new()
        } else {
            format!("; fixed by the environment: {}", fixed.join(", "))
        }
    );
    for o in opts.iter().filter(|o| matches!(o.def.target, Target::OutputSize { .. })) {
        let given = match &o.env {
            Some((_, v)) => format!("{} from {}", o.number(*v), o.def.env.unwrap_or_default()),
            None => "the title's own, its saved setting".to_owned(),
        };
        println!("resolution     the title's output size this run: {given}");
    }
    let mut menu = menu::Menu::default();
    menu.read_values(&path);
    *state() = Some(State {
        path: path.clone(),
        file,
        opts,
        menu,
        manager: None,
        live: false,
        applied: false,
    });
    larp_gpu::on_alt_enter(alt_enter_switched);
    extras::start(path);
}

/// Alt+Enter switched the window, on the window's thread
/// (`larp_gpu::on_alt_enter`): the display mode is kept in settings.ini as
/// the menu's row keeps it, so the row shows what is on the screen and the
/// next start opens in it. Nothing is kept while the environment fixes the
/// option, as it goes first at the next start anyway.
fn alt_enter_switched(borderless: bool) {
    if !larp_game::settings::display_mode_row() {
        return;
    }
    let mut guard = state();
    let Some(s) = guard.as_mut() else { return };
    let Some(o) = s.opts.iter().position(|o| o.def.target == Target::DisplayMode) else { return };
    if s.opts[o].env.is_some() {
        return;
    }
    let kept = s.opts[o].wanted.map_or("windowed", |i| s.opts[o].def.choices[i].text);
    let wanted = if borderless {
        display::shown_mode(Some(true), kept, display::over())
    } else {
        "windowed"
    };
    let to = display::pick_of(wanted);
    let old_left = display::old_option_left(&s.file);
    let target = if to == 0 && !old_left { None } else { Some(to) };
    if s.opts[o].wanted == target {
        return;
    }
    s.opts[o].wanted = target;
    s.opts[o].running = target;
    if to != 0 {
        display::note_chosen(wanted);
    }
    if file::reread() {
        s.file.reread(std::fs::read_to_string(&s.path));
    }
    s.file.set(display::ROW, target.map_or("default", |_| wanted), larp_game::settings::Page::Picture);
    match save(&s.path, &s.file.text()) {
        Ok(()) => println!("settings       Alt+Enter: display_mode -> {wanted} (kept for the next start)"),
        Err(e) => tracing::warn!("settings: Alt+Enter's display_mode not written to {} ({e})", s.path.display()),
    }
}

/// The title's settings manager is hooked: its apply always, its update's
/// condition if `live` (else every change waits for the next start).
pub fn hooked(manager: &'static SettingsManager, live: bool) {
    APPLIED.store(true, Ordering::Relaxed);
    if let Some(s) = state().as_mut() {
        s.manager = Some(manager);
        s.live = live;
    }
    #[cfg(feature = "diagnostics")]
    if live {
        let _ = count::TABLE.set(manager);
        larp_gpu::on_report(count::report);
    }
}

/// Diagnostics: what the hooks of the manager's update and of its condition
/// saw since the last report, so a run's log says whether a change made in
/// the menu was given, held by a flag of the manager ([`asking`] gives
/// nothing while either is set), and committed by an update.
#[cfg(feature = "diagnostics")]
mod count {
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

    use larp_game::hooks::SettingsManager;

    /// The manager's offsets, read at every entry without the state's lock.
    pub(super) static TABLE: OnceLock<&'static SettingsManager> = OnceLock::new();
    /// Updates entered, and times the update's condition was asked.
    static CALLS: AtomicU64 = AtomicU64::new(0);
    static ASKED: AtomicU64 = AtomicU64::new(0);
    /// Of them, with the pending flag set and with the restart flag set at
    /// entry, whether or not a change of ours waited.
    static PENDING: AtomicU64 = AtomicU64::new(0);
    static RESTART: AtomicU64 = AtomicU64::new(0);
    /// Of them, with a change of ours waiting, and of those held by a flag.
    static WAITING: AtomicU64 = AtomicU64::new(0);
    static HELD: AtomicU64 = AtomicU64::new(0);
    /// Sets of ours given, and of those the title took as no change.
    static GIVEN: AtomicU64 = AtomicU64::new(0);
    static UNCHANGED: AtomicU64 = AtomicU64::new(0);

    /// At the update's entry.
    ///
    /// # Safety
    /// As [`super::updating`].
    pub(super) unsafe fn entered(manager: usize) {
        CALLS.fetch_add(1, Relaxed);
        let Some(m) = TABLE.get() else { return };
        // SAFETY: the manager's flag bytes (the caller; offsets of the table).
        let (pending, restart) = unsafe {
            (
                ((manager + m.pending_flag_at) as *const u8).read() != 0,
                ((manager + m.restart_flag_at) as *const u8).read() != 0,
            )
        };
        PENDING.fetch_add(u64::from(pending), Relaxed);
        RESTART.fetch_add(u64::from(restart), Relaxed);
    }

    pub(super) fn asked() {
        ASKED.fetch_add(1, Relaxed);
    }

    pub(super) fn waiting() {
        WAITING.fetch_add(1, Relaxed);
    }

    pub(super) fn held() {
        HELD.fetch_add(1, Relaxed);
    }

    pub(super) fn given(changed: bool) {
        GIVEN.fetch_add(1, Relaxed);
        UNCHANGED.fetch_add(u64::from(!changed), Relaxed);
    }

    /// The report's line: when the update ran or a change of ours waits.
    pub(super) fn report() {
        let take = |c: &AtomicU64| c.swap(0, Relaxed);
        let (calls, asked) = (take(&CALLS), take(&ASKED));
        let (pending, restart) = (take(&PENDING), take(&RESTART));
        let (waiting, held) = (take(&WAITING), take(&HELD));
        let (given, unchanged) = (take(&GIVEN), take(&UNCHANGED));
        let queued = super::QUEUED.load(Relaxed);
        if calls == 0 && given == 0 && !queued {
            return;
        }
        tracing::debug!(
            "settings manager's update since the last report: {calls} calls, at entry the pending flag set in \
             {pending} and the restart flag in {restart}; its condition asked {asked} times, {waiting} with a \
             change of ours waiting, {held} of them held by a flag; {given} sets given ({unchanged} taken as no \
             change); a change of ours waiting now: {}",
            if queued { "yes" } else { "no" }
        );
    }
}

/// Reads a field of a settings block.
///
/// # Safety
/// `block` must be a settings block of [`BLOCK_SIZE`] bytes.
unsafe fn read(block: *const u8, at: usize, kind: Kind) -> f64 {
    // SAFETY: inside the block, by the caller and the table.
    unsafe {
        let p = block.add(at);
        match kind {
            Kind::Bool => f64::from(p.read()),
            Kind::U32 => f64::from(p.cast::<u32>().read_unaligned()),
            Kind::I32 => f64::from(p.cast::<i32>().read_unaligned()),
            Kind::F32 => f64::from(p.cast::<f32>().read_unaligned()),
        }
    }
}

/// Writes a field of a settings block.
///
/// # Safety
/// As [`read`], and the block writable.
unsafe fn write(block: *mut u8, at: usize, kind: Kind, v: f64) {
    // SAFETY: inside the block, by the caller and the table.
    unsafe {
        let p = block.add(at);
        match kind {
            Kind::Bool => p.write(u8::from(v != 0.0)),
            Kind::U32 => p.cast::<u32>().write_unaligned(v as u32),
            Kind::I32 => p.cast::<i32>().write_unaligned(v as i32),
            Kind::F32 => p.cast::<f32>().write_unaligned(v as f32),
        }
    }
}

/// The value an option has in a settings block; `None` for one of the
/// layer's own options.
///
/// # Safety
/// As [`read`].
unsafe fn get(block: *const u8, target: Target) -> Option<f64> {
    // SAFETY: the caller's block; the offsets lie inside it (the table).
    unsafe {
        match target {
            Target::Field { at, kind } => Some(read(block, at, kind)),
            Target::OutputSize { width_at, height_at } => Some(size(
                read(block, width_at, Kind::U32) as u32,
                read(block, height_at, Kind::U32) as u32,
            )),
            Target::UpscalerScale
            | Target::Reflex
            | Target::Upscaler
            | Target::Sharpening
           
            | Target::Exposure
            | Target::FrameGeneration
            | Target::FrameGenerator
            | Target::FrameWarp
            | Target::TextureDetail
            | Target::Fullscreen
            | Target::DisplayMode
            | Target::RayTracing
            | Target::Graphics
            | Target::MfgUnlocker
            | Target::VehicleCamera
            | Target::KeyPrompts
            | Target::DsLightbar
            | Target::DsHaptics
            | Target::DsHapticsGain
            | Target::DsTriggerRumble
            | Target::Rumble
            | Target::MouseSpeed { .. }
            | Target::PanelKey
            | Target::FirstPersonFov
            | Target::Launch
            | Target::FirstPerson => None,
        }
    }
}

/// Puts an option's value into a settings block; nothing for one of the
/// layer's own options.
///
/// # Safety
/// As [`write`].
unsafe fn put(block: *mut u8, target: Target, v: f64) {
    // SAFETY: the caller's block; the offsets lie inside it (the table).
    unsafe {
        match target {
            Target::Field { at, kind } => write(block, at, kind, v),
            Target::OutputSize { width_at, height_at } => {
                let (w, h) = size_of(v);
                write(block, width_at, Kind::U32, f64::from(w));
                write(block, height_at, Kind::U32, f64::from(h));
            }
            Target::UpscalerScale
            | Target::Reflex
            | Target::Upscaler
            | Target::Sharpening
           
            | Target::Exposure
            | Target::FrameGeneration
            | Target::FrameGenerator
            | Target::FrameWarp
            | Target::TextureDetail
            | Target::Fullscreen
            | Target::DisplayMode
            | Target::RayTracing
            | Target::Graphics
            | Target::MfgUnlocker
            | Target::VehicleCamera
            | Target::KeyPrompts
            | Target::DsLightbar
            | Target::DsHaptics
            | Target::DsHapticsGain
            | Target::DsTriggerRumble
            | Target::Rumble
            | Target::MouseSpeed { .. }
            | Target::PanelKey
            | Target::FirstPersonFov
            | Target::Launch
            | Target::FirstPerson => {}
        }
    }
}

/// At the entry of `frame_settings_mgr_apply(manager, block, flag)`: our
/// values into `block`, which the title is about to make current; the
/// title's own values read from it first where ours are not in it.
///
/// # Safety
/// `block` must be the title's settings block, [`BLOCK_SIZE`] bytes,
/// writable, and not read by another thread meanwhile.
pub unsafe fn applying(block: *mut u8) {
    let mut guard = state();
    let Some(s) = guard.as_mut() else { return };
    let first = !s.applied;
    s.applied = true;
    let external_upscaler = larp_gpu::dlss::external_active();
    let keep_taa = keep_game_taa();
    let mut ours = Vec::new();
    let (mut reflection, mut gi) = (None, None);
    for o in &mut s.opts {
        // SAFETY: the caller's block.
        let Some(was) = (unsafe { get(block, o.def.target) }) else {
            continue;
        };
        let written = effective_block_value(
            o.def.key,
            ultra(o.def).or_else(|| o.written()),
            external_upscaler,
            keep_taa,
        );
        let held = floor(o.def.key, written, was);
        match o.def.key {
            "reflection_quality" => reflection = Some(held.unwrap_or(was)),
            "global_illumination_quality" => gi = Some(held.unwrap_or(was)),
            _ => {}
        }
        if o.def.env == Some("LARP_FRAME_RATE") {
            // The cap the title runs at, for the opt-in Reflex frame limiter
            // (LARP_REFLEX_LIMIT; from Delusion, CNF's port).
            larp_gpu::reflex::set_frame_cap(held.unwrap_or(was));
            // The frame clock follows a cap changed in F10 at once (larpcity 8a3e171).
            {
                let cap = held.unwrap_or(was);
                larp_gpu::frame::set_cap(if cap.is_finite() && cap > 0.0 { cap.min(1000.0) as u32 } else { 0 });
            }
        }
        match held {
            None => o.title = Some(was),
            Some(v) => {
                if first {
                    o.title = Some(was);
                }
                // SAFETY: as above, and writable (the caller).
                unsafe { put(block, o.def.target, v) };
                if first {
                    ours.push(format!(
                        "{} {} (the title's {})",
                        o.def.key,
                        o.number(v),
                        o.number(was)
                    ));
                }
                if o.def.env == Some("LARP_FRAME_RATE") && o.env.is_some() && was != v {
                    println!(
                        "frame rate     the title's settings held a cap of {was} frames a second: made {v} (LARP_FRAME_RATE)"
                    );
                }
            }
        }
    }
    // SAFETY: the caller's block, writable.
    unsafe { ui_layout(block, first) };
    if first {
        println!(
            "settings       the title's first settings apply: {}",
            if ours.is_empty() {
                "nothing of ours in it".to_owned()
            } else {
                format!("ours put in: {}", ours.join(", "))
            }
        );
    }
    crate::rrtitle::settings_applied(reflection, gi);
}

/// Ray tracing mode (0 off, 1 reduced, 2 full) and whether graphics are held at ultra: the F10 options.
static RT_MODE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(2);
static GFX_ULTRA: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// GIMZZY `graphics = ultra` (options.ini, `LARP_GRAPHICS=ultra`): every one of the title's quality
/// settings that has an ultra level, and its ray-traced switches, is held at its highest, whatever the
/// file or the menu says. Costs frame rate; upscaler, frame rate and resolution are left alone.
fn ultra(def: &Setting) -> Option<f64> {
    if !GFX_ULTRA.load(std::sync::atomic::Ordering::Relaxed) || def.page != Page::Untested {
        return None;
    }
    let top = def.choices.last()?;
    (top.text == "ultra" || (def.key.starts_with("rt_") && top.text == "on")).then_some(top.value)
}

/// Opt-in (`LARP_KEEP_GAME_TAA=1`) to keep the title's own temporal
/// anti-aliasing pass enabled while an external upscaler answers: by
/// default the pass is redundant and its write is 0.
fn keep_game_taa() -> bool {
    static KEEP: OnceLock<bool> = OnceLock::new();
    *KEEP.get_or_init(|| {
        std::env::var("LARP_KEEP_GAME_TAA").is_ok_and(|v| {
            let v = v.trim();
            v == "1"
                || v.eq_ignore_ascii_case("true")
                || v.eq_ignore_ascii_case("on")
                || v.eq_ignore_ascii_case("yes")
        })
    })
}

/// What a settings field is given: the explicit value when there is one;
/// otherwise 0 for temporal anti-aliasing while an external upscaler
/// answers (unless kept); otherwise the title's own value.
fn effective_block_value(
    key: &str,
    explicit: Option<f64>,
    external_upscaler_active: bool,
    keep_taa: bool,
) -> Option<f64> {
    if explicit.is_some() {
        return explicit;
    }
    if key == "taa" && external_upscaler_active && !keep_taa {
        return Some(0.0);
    }
    None
}

/// What `key` is written as: `written` (ours, or `None` to leave the title's `title`), raised
/// to a floor for the settings that have one. Ray-traced sun shadows run at Medium (1) at
/// least: at Low they left 16 x 16 tile staircases on people and surfaces that grew over a
/// run (players' report; LA2..SB2, 2026-12-05); Medium (SB4) and High (SB3) did not.
fn floor(key: &str, written: Option<f64>, title: f64) -> Option<f64> {
    const RT_SUN_SHADOWS_MIN: f64 = 1.0;
    if raw_reflections_held(key, crate::rrtitle::armed()) {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| println!("settings       reflection_quality held at Ultra: raw reflections run only at that level"));
        return Some(3.0);
    }
    // GIMZZY ray tracing (F10, `ray_tracing`, LARP_RAY_TRACING): reduced turns the title's ray-traced
    // shadows off, off turns every one of its ray-traced switches off.
    match RT_MODE.load(std::sync::atomic::Ordering::Relaxed) {
        0 if key.starts_with("rt_") => return Some(0.0),
        1 if key.starts_with("rt_") && key.ends_with("_shadows") => return Some(0.0),
        _ => {}
    }
    if key == "rt_directional_shadows" && written.unwrap_or(title) < RT_SUN_SHADOWS_MIN {
        return Some(RT_SUN_SHADOWS_MIN);
    }
    if key == "global_illumination_quality" {
        let gi_ultra_free = gi_ultra_requested() || crate::rtultra::experimental();
        return clamp_gi_ultra(written, Some(title), gi_ultra_free, crate::rtultra::q3_ready());
    }
    written
}

#[cfg(test)]
mod rt_preset_tests {
    use super::{RT_PRESET_VAR, SETTINGS, env_var, rt_preset, rt_preset_on};

    #[test]
    fn on_only_at_exactly_fast() {
        assert!(rt_preset_on(Some("fast")));
        for other in [None, Some(""), Some("Fast"), Some("FAST"), Some(" fast"), Some("fast "), Some("1"), Some("on")] {
            assert!(!rt_preset_on(other), "{other:?}");
        }
    }

    #[test]
    fn fast_fixes_soft_shadows_and_structures_at_low_and_nothing_else() {
        for key in ["shadow_soft_shadows", "bvh_quality"] {
            let def = SETTINGS.iter().find(|s| s.key == key).expect(key);
            let v = rt_preset(key, true).expect(key);
            let low = def.choices.iter().find(|c| c.text == "low").expect("a low choice");
            assert_eq!(v, low.value, "{key}");
            assert_eq!(rt_preset(key, false), None, "{key}: off without the switch");
            assert_eq!(def.env, None, "{key}: no variable of its own to win over the preset");
            assert_eq!(env_var(def), Some(RT_PRESET_VAR), "{key}");
        }
        for def in SETTINGS.iter().filter(|s| !matches!(s.key, "shadow_soft_shadows" | "bvh_quality")) {
            assert_eq!(rt_preset(def.key, true), None, "{}", def.key);
            assert_eq!(env_var(def), def.env, "{}", def.key);
        }
    }
}

#[cfg(test)]
mod sharpening_default_tests {
    use super::SETTINGS;
    use larp_game::settings::sharpening_default_text;

    /// PR #6916, adapted: the strength used where none is set is one the
    /// menu offers and (switch on) the one it names as the default; with
    /// the switch 0/off both the strength and the named default are the
    /// old `off`, and `off` stays a choice either way.
    #[test]
    fn the_sharpening_left_unset_is_the_choice_the_menu_names() {
        let s = SETTINGS.iter().find(|s| s.key == "upscaler_sharpening").expect("sharpening setting exists");
        assert_eq!(sharpening_default_text(None), "0.2");
        let choice = s.choices.iter().find(|c| c.text == "0.2").expect("the named default is one of the choices");
        assert_eq!(choice.value, larp_gpu::sharpen::DEFAULT);
        assert_eq!(larp_gpu::sharpen::unset_strength(None), larp_gpu::sharpen::DEFAULT);
        assert_eq!(sharpening_default_text(Some("0")), "off");
        assert_eq!(larp_gpu::sharpen::unset_strength(Some("0")), 0.0);
        assert_eq!(larp_gpu::sharpen::unset_strength(Some("off")), 0.0);
        assert!(s.choices.iter().any(|c| c.text == "off" && c.value == 0.0), "off stays a choice");
    }
}

#[cfg(test)]
mod floor_tests {
    use super::{effective_block_value, floor};

    #[test]
    fn rt_sun_shadows_never_below_medium() {
        assert_eq!(floor("rt_directional_shadows", None, 0.0), Some(1.0));
        assert_eq!(floor("rt_directional_shadows", None, 1.0), None);
        assert_eq!(floor("rt_directional_shadows", None, 2.0), None);
        assert_eq!(floor("rt_directional_shadows", Some(0.0), 3.0), Some(1.0));
        assert_eq!(floor("rt_directional_shadows", Some(3.0), 0.0), Some(3.0));
        assert_eq!(floor("rt_local_shadows", None, 0.0), None);
    }

    #[test]
    fn taa_bypass_follows_external_upscaler_and_explicit_overrides() {
        assert_eq!(effective_block_value("taa", None, true, false), Some(0.0));
        assert_eq!(effective_block_value("taa", None, false, false), None);
        assert_eq!(effective_block_value("taa", Some(1.0), true, false), Some(1.0));
        assert_eq!(effective_block_value("taa", Some(2.0), true, false), Some(2.0));
        assert_eq!(effective_block_value("taa", None, true, true), None);
        assert_eq!(effective_block_value("sharpen", None, true, false), None);
    }

    #[test]
    fn reflection_quality_is_held_only_on_a_raw_armed_boot() {
        use super::raw_reflections_held;
        assert!(raw_reflections_held("reflection_quality", true));
        assert!(!raw_reflections_held("reflection_quality", false));
        assert!(!raw_reflections_held("mirror_quality", true));
        assert!(!raw_reflections_held("global_illumination_quality", true));
    }

    #[test]
    fn gi_ultra_stays_clamped_at_high_even_when_q3_ready_unless_opted_in() {
        use super::{clamp_gi_ultra, gi_ultra_allowed};
        assert!(!gi_ultra_allowed(None));
        assert!(!gi_ultra_allowed(Some("0")));
        assert!(!gi_ultra_allowed(Some("false")));
        assert!(gi_ultra_allowed(Some("1")));
        assert!(gi_ultra_allowed(Some(" 1 ")));
        // Default holds Ultra GI at High (2.0) even when rtultra::q3_ready() is true.
        assert_eq!(clamp_gi_ultra(Some(3.0), Some(2.0), false, true), Some(2.0));
        assert_eq!(clamp_gi_ultra(None, Some(3.0), false, true), Some(2.0));
        assert_eq!(clamp_gi_ultra(Some(2.0), Some(2.0), false, true), Some(2.0));
        // Opting in permits Ultra GI only after the guards have been installed.
        assert_eq!(clamp_gi_ultra(Some(3.0), Some(2.0), true, true), Some(3.0));
        assert_eq!(clamp_gi_ultra(Some(3.0), Some(2.0), true, false), Some(2.0));
        assert_eq!(clamp_gi_ultra(None, Some(3.0), true, false), Some(2.0));
    }
}

/// The output size this run's first settings apply made current: the size
/// the title makes its targets at, once (`(0, 0)` before it).
static RUN_OUTPUT: std::sync::Mutex<(u32, u32)> = std::sync::Mutex::new((0, 0));

/// Called once with the run's output size at the first settings apply,
/// before the title makes its back buffers ([`on_output`]).
static ON_OUTPUT: std::sync::OnceLock<Box<dyn Fn(u32, u32) + Send + Sync>> = std::sync::OnceLock::new();

/// `f` is called once with the run's output size, at the title's first
/// settings apply: the size whichever way it was chosen (the environment,
/// or the title's own saved one), for what must be sized from it
/// before the title makes its back buffers (`apps/larp` hooks'
/// `backbuffer_budget`).
pub fn on_output(f: impl Fn(u32, u32) + Send + Sync + 'static) {
    let _ = ON_OUTPUT.set(Box::new(f));
}

/// The 1.0.2.1 retail build: the UI plane (the video settings' `uiOverlay` +0x638 and
/// `uiResolution` +0x63C, +0x640). With it on, the title makes a second set
/// of back buffers at that size, draws its interface into it and hands both
/// planes over (`larp_gpu` planes stretches each over the window). With an
/// output other than 4K it is on at 4K, as the back-buffer budget sized for
/// that output expects (`apps/larp` hooks' `backbuffer_budget`); at 4K it
/// is on too while fw_ui_plane is on (the default; VODKA PR #2808),
/// matched by that budget, so the scene plane stays HUD-less for Frame
/// Warp and DLSS-G. With the switch off it is off at 4K, as the stock
/// budget expects (a flag the title saved from a run at another size
/// would otherwise stay on). The size is the run's, from its
/// first apply: the title makes its back buffers once.
///
/// # Safety
/// `block` must be the title's settings block, writable.
unsafe fn ui_layout(block: *mut u8, first: bool) {
    let Some((width_at, height_at)) = SETTINGS.iter().find_map(|d| match d.target {
        Target::OutputSize { width_at, height_at } => Some((width_at, height_at)),
        _ => None,
    }) else {
        return;
    };
    let mut run = RUN_OUTPUT.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: inside the block (the table), by the caller.
    unsafe {
        if first {
            *run = (read(block, width_at, Kind::U32) as u32, read(block, height_at, Kind::U32) as u32);
            println!(
                "ui layout      output {}x{}; the title's UI plane as it came: on {}, {}x{}",
                run.0,
                run.1,
                read(block, 0x638, Kind::Bool),
                read(block, 0x63C, Kind::U32),
                read(block, 0x640, Kind::U32)
            );
            if let Some(f) = ON_OUTPUT.get() {
                f(run.0, run.1);
            }
        }
        match *run {
            (0, _) | (_, 0) => {}
            // `LARP_LEGACY_UI=0`: the UI laid out at the output's own shape
            // (stretched where it is not 16:9), the title's way.
            _ if std::env::var("LARP_LEGACY_UI").as_deref() == Ok("0") => write(block, 0x638, Kind::Bool, 0.0),
            // A plane of the output's own size is no plane -- except at
            // 4K with LARP_FW_UI_PLANE on (separate_ui_plane): there
            // the title draws its interface into the separate plane and
            // the output's back buffers stay HUD-less.
            _ if !separate_ui_plane(*run, ui_plane(*run), fw_ui_plane()) => {
                write(block, 0x638, Kind::Bool, 0.0)
            }
            _ => {
                let (uw, uh) = ui_plane(*run);
                if first && (uw, uh) != (3840, 2160) {
                    println!(
                        "ui layout      the UI plane at {uw}x{uh} for a {}x{} output (LARP_ULTRAWIDE_HUD=1)",
                        run.0, run.1
                    );
                }
                write(block, 0x638, Kind::Bool, 1.0);
                write(block, 0x63C, Kind::U32, uw as f64);
                write(block, 0x640, Kind::U32, uh as f64);
            }
        }
    }
}

/// At the entry of `frame_settings_mgr_update(manager)`, in a diagnostics
/// build: counted.
///
/// # Safety
/// `manager` must be the title's settings manager.
#[cfg(feature = "diagnostics")]
pub unsafe fn updating(manager: usize) {
    // SAFETY: the caller's.
    unsafe { count::entered(manager) };
}

/// At the entry of `frame_settings_mgr_needs_update(manager)`: a change
/// waiting to take effect in this run goes to the manager's set in a copy
/// of its current block, unless the manager holds a pending or a
/// restart-pending block of its own (then at a later frame).
///
/// The place is the title's: the manager's update is a node of a job
/// graph the title begins every frame, and this function is the node's
/// condition. With the settings file idle and nothing pending it answers
/// no and the update is not entered, which is every frame of the world;
/// the update itself is no place to hand a change over. The condition is
/// asked every frame, after the frame before's run of the graph was waited
/// for and before this one's update can be queued, so the set races with
/// no update, and its answer then has the pending flag the set raised:
/// the update commits the change in the same frame. A change of the
/// restart list needs no update (`larp_game::settings::When::Reset`).
///
/// # Safety
/// `manager` must be the title's settings manager, at the entry of its
/// update's condition.
pub unsafe fn asking(manager: usize) {
    crate::rtultra::frame();
    crate::rrtitle::probe();
    #[cfg(feature = "diagnostics")]
    count::asked();
    if !QUEUED.load(Ordering::Acquire) {
        return;
    }
    #[cfg(feature = "diagnostics")]
    count::waiting();
    let mut guard = state();
    let Some(s) = guard.as_mut() else { return };
    let Some(m) = s.manager else { return };
    // SAFETY: the manager's flag bytes (the caller; offsets of the table).
    let busy = unsafe {
        ((manager + m.pending_flag_at) as *const u8).read() != 0
            || ((manager + m.restart_flag_at) as *const u8).read() != 0
    };
    if busy {
        #[cfg(feature = "diagnostics")]
        count::held();
        return;
    }
    // Aligned as the title's own blocks; a copy the title only reads.
    let mut copy = vec![0u128; BLOCK_SIZE.div_ceil(16)];
    let block = copy.as_mut_ptr().cast::<u8>();
    // SAFETY: the manager's current block, BLOCK_SIZE bytes; written only
    // on this thread (by the apply).
    unsafe {
        std::ptr::copy_nonoverlapping((manager + m.current_at) as *const u8, block, BLOCK_SIZE)
    };
    let external_upscaler = larp_gpu::dlss::external_active();
    let keep_taa = keep_game_taa();
    let mut given = Vec::new();
    for o in &mut s.opts {
        let Some(pick) = o.queued.take() else {
            continue;
        };
        o.running = pick;
        if o.def.target.in_block()
            && let Some(v) = effective_block_value(
                o.def.key,
                pick.map(|i| o.def.choices[i].value),
                external_upscaler,
                keep_taa,
            )
            .or(o.title)
        {
            // SAFETY: our copy, BLOCK_SIZE bytes.
            unsafe { put(block, o.def.target, v) };
            given.push(format!("{}={}", o.def.key, o.number(v)));
        }
    }
    QUEUED.store(false, Ordering::Release);
    drop(guard);
    if given.is_empty() {
        return;
    }
    // SAFETY: the manager's vtable and its set slot (the table); the set
    // reads the copy (frame_settings_copy into its pending block) and does
    // not keep it.
    let changed = unsafe {
        let vtable = *(manager as *const usize);
        let set: extern "system" fn(usize, usize) -> u8 =
            std::mem::transmute(*((vtable + m.set_slot) as *const usize));
        set(manager, block as usize)
    };
    #[cfg(feature = "diagnostics")]
    count::given(changed & 1 != 0);
    println!(
        "settings       given at once to the title's settings manager ({}): {}{}",
        thread(),
        given.join(", "),
        if changed & 1 != 0 {
            ""
        } else {
            "; it took no change"
        }
    );
    drop(copy);
}

/// The calling thread, for the log.
fn thread() -> String {
    // SAFETY: a plain query.
    let id = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
    format!("thread {id}")
}

#[cfg(test)]
mod launch_switch_tests {
    use super::{SETTINGS, Target, launch_env_on};

    #[test]
    fn scale_words_are_the_menu_choices_and_custom_numbers_keep_their_precision() {
        let mode = SETTINGS.iter().find(|s| s.key == "upscaler_mode").unwrap();
        for choice in mode.choices {
            let value = format!(" {} ", choice.text.to_uppercase());
            assert_eq!(super::scale_choice(mode, &value, true), Some(choice.value), "{value}");
            assert_eq!(super::scale_choice(mode, &value, false), None);
        }
        for names in [false, true] {
            for raw in ["0.33", "0.333", "0.4", "0.45", "0.667", "1.0"] {
                assert_eq!(super::scale_choice(mode, raw, names), raw.parse::<f64>().ok());
            }
            for raw in ["", "auto", "0.3299", "inf", "NaN", "1.001", "1%", "0.4x", "40%"] {
                assert_eq!(super::scale_choice(mode, raw, names), None, "{raw}");
            }
        }
        assert!(super::scale_names(None));
        assert!(!super::scale_names(Some("0")));
        assert!(!super::scale_names(Some(" OFF ")));
    }

    /// Each start switch's variable reads as its feature always read it.
    #[test]
    fn the_variables_read_as_before() {
        assert!(launch_env_on("ultrawide_hud", " 1 "));
        assert!(!launch_env_on("ultrawide_hud", "on"), "LARP_ULTRAWIDE_HUD took 1 only");
        for on in ["1", "On", "true", "YES"] {
            assert!(launch_env_on("exit_game", on), "{on}");
        }
        assert!(!launch_env_on("exit_game", "0"));
        assert!(launch_env_on("pad_hides_cursor", "on"));
        assert!(!launch_env_on("pad_hides_cursor", "yes"));
    }

    /// The three rows are start switches, off by default, fixed by their variables.
    #[test]
    fn the_rows_are_start_switches() {
        for (key, var) in [
            ("ultrawide_hud", "LARP_ULTRAWIDE_HUD"),
            ("exit_game", "LARP_EXIT_GAME"),
            ("pad_hides_cursor", "LARP_PAD_HIDES_CURSOR"),
        ] {
            let s = SETTINGS.iter().find(|s| s.key == key).expect(key);
            assert_eq!(s.target, Target::Launch, "{key}");
            assert_eq!(s.env, Some(var), "{key}");
            assert!(matches!(s.when, larp_game::settings::When::Start(_)), "{key}");
        }
    }
}

#[cfg(test)]
mod ui_plane_tests {
    use super::{fw_ui_plane_enabled, separate_ui_plane, ui_plane_for};

    #[test]
    fn off_keeps_the_16_9_plane() {
        for output in [(3840, 2160), (2560, 1440), (1920, 1080), (5120, 1440), (3440, 1440)] {
            assert_eq!(ui_plane_for(output, false), (3840, 2160), "{output:?}");
        }
    }

    #[test]
    fn on_takes_the_outputs_shape_at_4k_height() {
        // VI-Ultrawide's hud_k at 1: 5120x1440 -> 7680x2160, 3440x1440 -> 5160x2160.
        assert_eq!(ui_plane_for((5120, 1440), true), (7680, 2160));
        assert_eq!(ui_plane_for((3440, 1440), true), (5160, 2160));
        assert_eq!(ui_plane_for((1920, 810), true), (5120, 2160));
        assert_eq!(ui_plane_for((2560, 1080), true), (5120, 2160));
    }

    #[test]
    fn a_shape_the_output_has_already_is_no_plane() {
        // 4K and the 21:9 and 32:9 outputs
        // 2160 high: the UI is laid out at the output's own size, as at 4K,
        // and needs no plane of its own.
        for output in [(3840, 2160), (5120, 2160), (7680, 2160)] {
            assert_eq!(ui_plane_for(output, true), output, "{output:?}");
        }
        assert_eq!(ui_plane_for((5120, 2880), true), (3840, 2160));
    }

    #[test]
    fn fw_ui_plane_is_on_unless_rolled_back() {
        for value in [None, Some(""), Some("1"), Some("on"), Some("true"), Some("yes"), Some("anything")] {
            assert!(fw_ui_plane_enabled(value), "{value:?}");
        }
        for value in [Some("0"), Some(" 0 "), Some("off"), Some("OFF"), Some("false"), Some("no")] {
            assert!(!fw_ui_plane_enabled(value), "{value:?}");
        }
    }

    #[test]
    fn a_separate_plane_at_4k_only_when_fw_ui_plane_is_on() {
        // 4K with the switch on: a separate plane at the output's own size.
        assert!(separate_ui_plane((3840, 2160), (3840, 2160), true));
        assert!(!separate_ui_plane((3840, 2160), (3840, 2160), false));
        // Any other output whose plane is its own size stays single-plane
        // either way (the ultrawide shapes at 2160 high).
        for output in [(5120, 2160), (7680, 2160)] {
            assert!(!separate_ui_plane(output, output, true), "{output:?}");
            assert!(!separate_ui_plane(output, output, false), "{output:?}");
        }
        // Below 4K the differing plane is separate either way; no output, no plane.
        assert!(separate_ui_plane((1920, 1080), (3840, 2160), false));
        assert!(separate_ui_plane((1920, 1080), (3840, 2160), true));
        assert!(!separate_ui_plane((0, 0), (3840, 2160), true));
    }

    #[test]
    fn narrower_than_16_9_and_the_texture_limit() {
        // 16:10 and 4:3 keep today's 16:9 plane centred in the window.
        assert_eq!(ui_plane_for((2560, 1600), true), (3840, 2160));
        assert_eq!(ui_plane_for((1440, 1080), true), (3840, 2160));
        // No UI target wider or taller than the largest 2D texture.
        let (w, h) = ui_plane_for((7680, 1080), true);
        assert_eq!((w, h), (15360, 2160));
        assert!(w <= 16384 && h <= 16384);
        assert_eq!(ui_plane_for((0, 1440), true), (3840, 2160));
    }
}

#[cfg(test)]
mod upscaler_when_tests {
    use super::*;

    #[test]
    fn upscaler_changes_can_wait_for_the_next_start_without_holding_frame_generation() {
        assert_eq!(upscaler_when(true, false), When::Reset);
        assert!(matches!(upscaler_when(true, true), When::Start(_)));
        assert!(matches!(upscaler_when(false, false), When::Start(_)));
        assert!(matches!(upscaler_when(false, true), When::Start(_)));
        let def = SETTINGS.iter().find(|s| s.target == Target::FrameGeneration).unwrap();
        let opt = Opt { def, wanted: None, running: None, queued: None, title: None, env: None };
        assert_eq!(opt.when(true), When::Now);
        let upscaler = SETTINGS.iter().find(|s| s.target == Target::Upscaler).unwrap();
        let opt = Opt { def: upscaler, wanted: None, running: None, queued: None, title: None, env: None };
        assert_eq!(opt.when(true), upscaler_when(larp_gpu::dlss::live(), defer_upscaler_reset()));
    }
}

#[cfg(test)]
mod panel_key_tests {
    use super::{SETTINGS, choice_display, panel_key_env, parse};

    fn def() -> &'static larp_game::settings::Setting {
        SETTINGS.iter().find(|s| s.key == "panel_key").expect("panel_key setting")
    }

    #[test]
    fn panel_key_file_choices_accept_aliases_and_exclude_f10() {
        let def = def();
        assert_eq!(parse(def, "DEFAULT"), Some(None));
        for (name, vk) in [
            ("F9", 0x78),
            ("f12", 0x7b),
            ("Ins", 0x2d),
            ("PGUP", 0x21),
            ("PgDn", 0x22),
            ("ScrLk", 0x91),
            ("PrtSc", 0x2c),
            ("Off", 0),
            ("none", 0),
            ("DISABLED", 0),
        ] {
            let pick = parse(def, name).unwrap().unwrap();
            assert_eq!(def.choices[pick].value, vk as f64, "{name}");
        }
        for invalid in ["f10", "F10", "121", "0x79", "F13", "Space"] {
            assert_eq!(parse(def, invalid), None, "{invalid}");
        }
    }

    #[test]
    fn panel_key_environment_is_strict_and_falls_back_to_f9() {
        let def = def();
        for (text, value, label) in [
            ("F12", 0x7b, "F12"),
            ("disabled", 0, "Off"),
            ("PgUp", 0x21, "Page Up"),
            ("PgDn", 0x22, "Page Down"),
            ("ScrLk", 0x91, "Scroll Lock"),
            ("PrtSc", 0x2c, "Print Screen"),
            ("default", 0x78, "F9"),
            ("space", 0x78, "F9"),
            ("F10", 0x78, "F9"),
        ] {
            let (shown, vk) = panel_key_env(def, "LARP_PANEL_KEY", text).unwrap();
            assert_eq!(vk, value as f64, "{text}");
            assert_eq!(shown, label, "{text}");
        }
        assert_eq!(choice_display(def, "ins"), "Ins");
        assert_eq!(choice_display(def, "off"), "Off");
        assert_eq!(choice_display(def, "insert"), "Insert");
    }
}






