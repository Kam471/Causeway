//! The title's graphics settings the layer offers the player (the
//! settings file and the menu over the game, `larp_hle::settings`):
//! where each lies in the title's settings block, its type, the values
//! offered, and when a change reaches the picture.
//!
//! The block (0x6F8 bytes) is the one `frame_settings_mgr_apply` takes
//! and makes current: a profile part at +0x10 and the system part at
//! +0x450, whose graphics part is at +0x460, its advanced graphics part
//! at +0x4E0 and its video part at +0x628. Offsets here are of the
//! block, as read in the title's code.

/// The size of a settings block.
pub const BLOCK_SIZE: usize = 0x6F8;

/// How a field is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// One byte, 0 or 1.
    Bool,
    U32,
    I32,
    F32,
}

/// What an option sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// A field of the title's settings block, at this offset.
    Field { at: usize, kind: Kind },
    /// The render size while an upscaler of ours answers the title's, as
    /// a part of the output size (`apps/larp` `fsr_render_size`).
    UpscalerScale,
    /// The driver's low latency mode (`larp_gpu::reflex`): 0 off, 1 on,
    /// 2 on with boost.
    Reflex,
    /// What answers the title's upscaler (`larp_gpu::dlss`): 0 the
    /// title's own, 1 DLSS, 2 FSR.
    Upscaler,
    /// The upscaled picture's sharpening (`larp_gpu::sharpen`): 0 off
    /// to 1.
    Sharpening,
    /// Live exposure brightness offset in EV (`larp_gpu::planes`): -2.0 to +2.0.
    Exposure,
    /// The pictures frame generation makes to each of the title's frames
    /// (`larp_gpu::dlssfg`): 0 none, 1 to 3.
    FrameGeneration,
    /// What generates them (`larp_gpu::dlssfg`): 1 DLSS, 2 FSR.
    FrameGenerator,
    /// Experimental NVIDIA Reflex 2 Frame Warp (`larp_gpu::framewarp`): 0 off, 1 on.
    FrameWarp,
    /// GIMZZY: whether MFG Unlocker (someone else's mod) is loaded: 0 off, 1 on.
    MfgUnlocker,
    /// GIMZZY: the vehicle camera's auto-centre (`larp_hle::vehicle`): 0 on (the title's own), 1 auto, 2 off.
    VehicleCamera,
    /// GIMZZY: the button prompts drawn as keyboard key caps (`larp_game::prompts`): 0 off, 1 on; read at start.
    KeyPrompts,
    /// A DualSense's light bar at a colour of ours instead of the title's
    /// own (`larp_hle::modules::gameinput`): a choice's index, 0 dynamic.
    DsLightbar,
    /// The PS5 build's haptic sounds on a DualSense's actuators: 0 off, 1 on
    /// (`larp_hle::modules::gameinput::haptics`).
    DsHaptics,
    /// The gain of those haptics over the mixer's level, in dB.
    DsHapticsGain,
    /// The title's trigger rumble on a DualSense: 0 the vibration with a
    /// frequency, 1 the rigid wall.
    DsTriggerRumble,
    /// GIMZZY: the title's ray-traced shadows and lighting: 0 off, 1 reduced (shadows off), 2 full.
    RayTracing,
    /// GIMZZY: every quality setting of the title at its highest: 0 default, 1 ultra.
    Graphics,
    /// GIMZZY: the picture's window, borderless over its monitor (`larp_gpu::ask_fullscreen`): 0 off, 1 on.
    /// The old row, kept for `LARP_DISPLAY_MODE_ROW=0`.
    Fullscreen,
    /// One row for the window's display mode (`larp_gpu::set_borderless`):
    /// 0 windowed, 1 borderless, 2 full screen (both a borderless window over
    /// the monitor). Stored as `display_mode` in settings.ini.
    DisplayMode,
    /// The levels below the title's choice every streamed texture is asked
    /// for (`larp_gpu::cardmem` `ask_texture_drop`): 0 to 2.
    TextureDetail,
    /// The title's first-person view (`larp_hle::firstperson`): 0 off,
    /// 1 on.
    FirstPerson,
    /// The pads' vibration motors (`larp_hle::modules::gameinput`): 0 off
    /// (every pad still), 1 on.
    Rumble,
    /// Layer-only scale on top of the player's mouse bindings.
    MouseSpeed { aiming: bool },
    /// Host virtual key for cycling the performance overlay. Zero disables it.
    PanelKey,
    /// The first-person camera's horizontal field of view at 16:9
    /// (`larp_hle::firstperson::set_fov`): 70 to 120 degrees, 0 the title's
    /// own.
    FirstPersonFov,
    /// A switch of the layer's read once at the start, by the option's key
    /// (`ultrawide_hud`, `exit_game`, `pad_hides_cursor`): 0 off, 1 on.
    Launch,
    /// A size, two u32 fields of the title's settings block: the width at
    /// `width_at`, the height at `height_at`. Its choices' values are
    /// [`size`]'s.
    OutputSize { width_at: usize, height_at: usize },
}

/// The menu text of the sharpening default for a given
/// `LARP_SHARPEN_UPSCALED` text: `0.2` while the switch is on (its
/// default), `off` where it is `0` or `off` (trimmed, any case), the
/// pre-port behaviour. Pure, so both positions are tested without the
/// environment; [`Target::layer_default`] reads the variable itself.
pub fn sharpening_default_text(value: Option<&str>) -> &'static str {
    match value {
        Some(v) if { let v = v.trim(); v == "0" || v.eq_ignore_ascii_case("off") } => "off",
        _ => "0.2",
    }
}

impl Target {
    /// The text of what the layer does with one of its own options left
    /// at default; `None` for a field of the title's, whose default is the
    /// title's value.
    pub fn layer_default(self) -> Option<&'static str> {
        match self {
            Target::Field { .. } | Target::OutputSize { .. } => None,
            Target::Upscaler => Some("DLSS where the card has it, else FSR, else MVFG"),
            Target::UpscalerScale => Some("performance"),
            // The one layer default a switch can move (`LARP_SHARPEN_UPSCALED`,
            // larpcity PR #6916): light sharpening by default, off where the
            // switch is 0/off, so the menu names what an unset option does.
            Target::Sharpening => Some(sharpening_default_text(
                std::env::var("LARP_SHARPEN_UPSCALED").ok().as_deref(),
            )),
            Target::Exposure => Some("0.0 EV"),
            Target::Reflex => Some("on"),
            Target::Fullscreen => Some("off"),
            Target::DisplayMode => Some("windowed"),
            Target::MfgUnlocker => Some("on"),
            Target::VehicleCamera => Some("auto"),
            Target::KeyPrompts => Some("off"),
            Target::DsLightbar => Some("dynamic (the title's own)"),
            Target::DsHaptics => Some("off"),
            Target::DsHapticsGain => Some("+8 dB"),
            Target::DsTriggerRumble => Some("vibration"),
            Target::RayTracing => Some("full"),
            Target::Graphics => Some("default"),
            Target::FrameGeneration => Some("off"),
            Target::FrameGenerator => Some("DLSS where the card has it, else FSR, else MVFG"),
            Target::FrameWarp => Some("off"),
            Target::TextureDetail => Some("full"),
            Target::FirstPerson => Some("off"),
            Target::Rumble => Some("on"),
            Target::MouseSpeed { .. } => Some("100%"),
            Target::PanelKey => Some("f9"),
            Target::FirstPersonFov => Some("the game's own"),
            Target::Launch => Some("off"),
        }
    }

    /// Whether it sets fields of the title's settings block (else it is one
    /// of the layer's own options).
    pub const fn in_block(self) -> bool {
        match self {
            Target::Field { .. } | Target::OutputSize { .. } => true,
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
            | Target::VehicleCamera
            | Target::KeyPrompts
            | Target::DsLightbar
            | Target::DsHaptics
            | Target::DsHapticsGain
            | Target::DsTriggerRumble
            | Target::MfgUnlocker
            | Target::FirstPerson
            | Target::FirstPersonFov
            | Target::Launch
            | Target::MouseSpeed { .. }
            | Target::PanelKey
            | Target::Rumble => false,
        }
    }
}

/// A size as one number, a [`Choice`]'s value for [`Target::OutputSize`]:
/// width x 65536 + height. Both sides are below 65536, so the number is
/// below 2^32 and an f64 holds it exactly; [`size_of`] gives the two back.
pub const fn size(width: u32, height: u32) -> f64 {
    (width as u64 * 65536 + height as u64) as f64
}

/// The width and the height of a number made by [`size`].
pub fn size_of(v: f64) -> (u32, u32) {
    let n = v as u64;
    ((n >> 16) as u32, (n & 0xFFFF) as u32)
}

/// When a changed value reaches the game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum When {
    /// While it runs: the title does not list the field among those
    /// whose change needs a restart (`frame_settings_needs_restart_cmp`),
    /// and the change goes the way the title's own changes go (its
    /// settings manager's set, then its commit at the manager's update).
    Now,
    /// While it runs, by the title's frame reset: the title lists the
    /// field among those whose change it keeps apart
    /// (`frame_settings_needs_restart_cmp`). Its settings manager's set
    /// puts such a change into its restart-pending block and asks for a
    /// frame reset; at the next frame boundary the render thread commits
    /// the block, gives the alias pool back, runs the 48 callbacks that
    /// make the targets, pools and passes again from the current
    /// settings, and builds the pool anew (the frame reset).
    /// The change goes to the same set as one that takes
    /// effect at once.
    Reset,
    /// At the next start, for the reason given: the field's only reader
    /// runs once. An option declared so is given at the launch alone
    /// ([`Setting::at_launch`]).
    Start(&'static str),
}

/// The page of the menu and the section of the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    /// Fields whose effect was read in the title's code, and the layer's
    /// own option.
    Picture,
    /// Fields the title reads whose effect on this host is not known.
    Untested,
}

/// One value offered: its text in the file and the menu, and the number
/// stored (as the field's kind; for one of the layer's own options, as its
/// [`Target`] says).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Choice {
    pub text: &'static str,
    pub value: f64,
}

/// One option: of the file and the menu, or given at the launch alone
/// ([`Setting::at_launch`]).
#[derive(Debug, Clone, Copy)]
pub struct Setting {
    /// The file's key (ours, not the title's); the option's name in the log.
    pub key: &'static str,
    pub page: Page,
    pub label: &'static str,
    /// What it does, in one line.
    pub about: &'static str,
    pub target: Target,
    pub choices: &'static [Choice],
    pub when: When,
    /// An environment variable that sets the same thing and wins over
    /// the file.
    pub env: Option<&'static str>,
}

impl Setting {
    /// Shared by settings.ini readers in the menu and runtime. Aliases
    /// resolve only to declared choices, never an arbitrary virtual key.
    pub fn choice_index(&self, value: &str) -> Option<usize> {
        let value = if self.target == Target::PanelKey {
            match value.to_ascii_lowercase().as_str() {
                "none" | "disabled" => "off",
                "ins" => "insert",
                "pgup" | "page up" => "pageup",
                "pgdn" | "page down" => "pagedown",
                "scrlk" | "scroll lock" => "scrolllock",
                "prtsc" | "print screen" => "printscreen",
                _ => value,
            }
        } else {
            value
        };
        self.choices.iter().position(|c| c.text.eq_ignore_ascii_case(value)).or_else(|| {
            let number = value.parse::<f64>().ok()?;
            self.choices.iter().position(|c| (c.value - number).abs() < 1e-4)
        })
    }

    /// Whether the option is given at the launch alone, by its environment
    /// variable: one the title takes only at its start ([`When::Start`]).
    /// It is in neither the file nor the menu, where a choice would do
    /// nothing until the game is started again; what starts the game names
    /// it.
    pub const fn at_launch(&self) -> bool {
        // This fork keeps such options (the resolution) in the file and in
        // F10 as well, marked "next start" there: the choice is kept for the
        // next launch, and the environment's variable still wins over it.
        let _ = self;
        false
    }

    /// Whether anything in the title was found to read the option: false
    /// for those of [`NOT_WORKING`], which stay in the file and the menu
    /// (a settings file that has them keeps loading) marked as not working
    /// yet.
    pub fn works(&self) -> bool {
        !NOT_WORKING.contains(&self.key)
    }
}

/// Whether the one display-mode row replaces the old Fullscreen option
/// (`LARP_DISPLAY_MODE_ROW`, on unless `0`/`off`; read once). Off restores the
/// old row, its setting and its window switching.
pub fn display_mode_row() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| display_mode_row_of(std::env::var("LARP_DISPLAY_MODE_ROW").ok().as_deref()))
}

/// [`display_mode_row`] for a value of `LARP_DISPLAY_MODE_ROW`: off only for
/// `0` or `off` (trimmed, any case), as `larp_core::switch_on`.
pub fn display_mode_row_of(value: Option<&str>) -> bool {
    !value.is_some_and(|v| {
        let v = v.trim();
        v == "0" || v.eq_ignore_ascii_case("off")
    })
}

/// Whether `def` is an option this build shows: `display_mode` with the new
/// row, `fullscreen` with the old behaviour. Other options always are.
pub fn active(def: &Setting) -> bool {
    match def.key {
        "display_mode" => display_mode_row(),
        "fullscreen" => !display_mode_row(),
        _ => true,
    }
}

/// Options no reader of was found in the title's code (each one's `about`
/// says so): changing them does nothing that is known.
pub const NOT_WORKING: &[&str] = &["desired_fps", "graphics_quality_preset", "texture_quality", "sharpen_intensity"];

/// An option given at the launch alone has a variable to be given by.
const _: () = {
    let mut i = 0;
    while i < SETTINGS.len() {
        assert!(!SETTINGS[i].at_launch() || SETTINGS[i].env.is_some());
        i += 1;
    }
};

const fn c(text: &'static str, value: f64) -> Choice {
    Choice { text, value }
}

const RESOLUTIONS: [Choice; larp_core::display::OUTPUTS.len()] = {
    use larp_core::display::OUTPUTS;
    let mut choices = [c("", 0.0); OUTPUTS.len()];
    let mut i = 0;
    while i < OUTPUTS.len() {
        let output = OUTPUTS[i];
        choices[i] = c(output.name, size(output.width, output.height));
        i += 1;
    }
    choices
};

const SWITCH: &[Choice] = &[c("off", 0.0), c("on", 1.0)];

// Virtual keys in menu order. F10 belongs to the settings menu.
const PANEL_KEYS: &[Choice] = &[
    c("f1", 0x70 as f64),
    c("f2", 0x71 as f64),
    c("f3", 0x72 as f64),
    c("f4", 0x73 as f64),
    c("f5", 0x74 as f64),
    c("f6", 0x75 as f64),
    c("f7", 0x76 as f64),
    c("f8", 0x77 as f64),
    c("f9", 0x78 as f64),
    c("f11", 0x7A as f64),
    c("f12", 0x7B as f64),
    c("insert", 0x2D as f64),
    c("home", 0x24 as f64),
    c("end", 0x23 as f64),
    c("pageup", 0x21 as f64),
    c("pagedown", 0x22 as f64),
    c("pause", 0x13 as f64),
    c("scrolllock", 0x91 as f64),
    c("printscreen", 0x2C as f64),
    c("off", 0x00 as f64),
];

const MOUSE_SPEED: &[Choice] = &[
    c("25%", 0.25), c("40%", 0.4), c("50%", 0.5), c("60%", 0.6), c("70%", 0.7),
    c("75%", 0.75), c("80%", 0.8), c("85%", 0.85), c("90%", 0.9), c("95%", 0.95),
    c("100%", 1.0), c("105%", 1.05), c("110%", 1.1), c("115%", 1.15), c("120%", 1.2),
    c("125%", 1.25), c("130%", 1.3), c("140%", 1.4), c("150%", 1.5), c("175%", 1.75),
    c("200%", 2.0),
];
/// Medium and up only: ray-traced sun shadows at Low left 16 x 16 tile staircases on people
/// and surfaces that grew over a run (players' report; LA2..SB2 2026-12-05); Medium (SB4) and
/// High (SB3) did not.
const QUALITY_MEDIUM_UP: &[Choice] = &[c("medium", 1.0), c("high", 2.0), c("ultra", 3.0)];

/// The title's quality levels (its enum table also has
/// Custom 4 and Special 5, which are not offered).
const QUALITY: &[Choice] = &[c("low", 0.0), c("medium", 1.0), c("high", 2.0), c("ultra", 3.0)];
const fn field(at: usize, kind: Kind) -> Target {
    Target::Field { at, kind }
}

const fn untested(
    key: &'static str,
    label: &'static str,
    about: &'static str,
    at: usize,
    kind: Kind,
    choices: &'static [Choice],
    when: When,
) -> Setting {
    Setting { key, page: Page::Untested, label, about, target: field(at, kind), choices, when, env: None }
}

/// Every option: those of the file and the menu in their order there, and
/// the one given at the launch alone. Left out of the
/// title's graphics, advanced graphics and video parts: what the layer's
/// presentation decides on this host (adapter and output, the other
/// resolutions, refresh rate, the window, triple buffering) and the HDR
/// fields (the layer's swap chain is not an HDR one).
pub const SETTINGS: &[Setting] = &[
    Setting {
        key: "resolution",
        page: Page::Picture,
        label: "Resolution",
        about: "Output size the title renders at: its window, its back buffers and the targets sized from the output (the render size is a part of it).",
        // video.resolutionFullscreen: frame_settings_fill_device_cfg copies
        // it into the device config and takes the mode of that size from
        // the title's own fixed list (these five sizes; one not in it
        // becomes a listed one there, while the frame resets take the
        // setting as it is). rdev_init makes the window and the back
        // buffers at the config's size, once; nothing makes the back
        // buffers again for a changed size. The 32:9, 21:9 and 16:10 sizes are not in
        // the title's list: `apps/larp` `display_mode`
        // lists the one asked for in place of the list's last mode for that
        // run (ported from Darner's `native_1440p::display_mode`).
        target: Target::OutputSize { width_at: 0x654, height_at: 0x658 },
        choices: &RESOLUTIONS,
        when: When::Start("the title makes its window and back buffers at this size once, at start"),
        env: Some("LARP_RESOLUTION"),
    },
    Setting {
        key: "frame_rate",
        page: Page::Picture,
        label: "Frame-rate cap",
        about: "Frames a second the title aims for: the frame interval it asks for and the least step of its game clock.",
        // video.frameRateLimit: frame_settings_apply_display_q makes the
        // target interval and the game timer's least step from it at
        // every apply.
        target: field(0x660, Kind::U32),
        choices: &[c("30", 30.0), c("40", 40.0), c("60", 60.0)],
        when: When::Now,
        env: Some("LARP_FRAME_RATE"),
    },
    Setting {
        key: "upscaler",
        page: Page::Picture,
        label: "Upscaler",
        about: "What upscales the picture: NVIDIA DLSS, or AMD FSR (FSR 4 on the AMD cards that have it, else FSR 3.1), in place of the title's own, which renders at two thirds of the output size (off). dlss-rr: DLSS Ray Reconstruction (denoises and upscales from the G-buffer's guides; Super Resolution stands in where they or the camera are missing). DLSS and dlss-rr on a card without them (AMD, Intel) give FSR.",
        target: Target::Upscaler,
        choices: &[c("off", 0.0), c("dlss", 1.0), c("fsr", 2.0), c("dlss-rr", 3.0)],
        when: When::Reset,
        env: Some("LARP_UPSCALER"),
    },
    Setting {
        key: "upscaler_mode",
        page: Page::Picture,
        label: "Upscaler mode",
        about: "Render size while DLSS or FSR upscales, each side as a part of the output's: native 1.0 (DLAA under DLSS, Native AA under FSR; Series X only, needs the most VRAM), ultra quality 0.77, quality 0.667, balanced 0.58, performance 0.5, ultra performance 0.333, to the nearest multiple of 16 pixels.",
        target: Target::UpscalerScale,
        choices: &[
            c("native", 1.0),
            c("ultra quality", 0.77),
            c("quality", 2.0 / 3.0),
            c("balanced", 0.58),
            c("performance", 0.5),
            c("ultra performance", 1.0 / 3.0),
        ],
        when: When::Reset,
        env: Some("LARP_UPSCALER_SCALE"),
    },
    Setting {
        key: "upscaler_sharpening",
        page: Page::Picture,
        label: "Upscaler sharpening",
        about: "Sharpening of the upscaled picture: FSR's own under FSR, NVIDIA Image Scaling's under DLSS, none with the title's own upscaler. The title's own sharpening never runs with an upscaler.",
        target: Target::Sharpening,
        choices: &[
            c("off", 0.0),
            c("0.1", 0.1),
            c("0.2", 0.2),
            c("0.3", 0.3),
            c("0.4", 0.4),
            c("0.5", 0.5),
            c("0.6", 0.6),
            c("0.7", 0.7),
            c("0.8", 0.8),
            c("0.9", 0.9),
            c("1", 1.0),
        ],
        when: When::Now,
        env: Some("LARP_SHARPENING"),
    },
    Setting {
        key: "frame_generation",
        page: Page::Picture,
        label: "Frame generation",
        about: "Pictures generated between the title's frames: one, two or three to each (2x to 4x; FSR makes one). Needs DLSS or FSR upscaling.",
        target: Target::FrameGeneration,
        choices: &[c("off", 0.0), c("2x", 1.0), c("3x", 2.0), c("4x", 3.0)],
        when: When::Now,
        env: Some("LARP_FRAME_GENERATION"),
    },
    Setting {
        key: "frame_generator",
        page: Page::Picture,
        label: "Frame generator",
        about: "What generates the pictures between the title's frames: NVIDIA DLSS frame generation (dlss: NGX, shown and paced by the layer; streamline: through NVIDIA Streamline, which shows and paces them and needs its files in LARP_STREAMLINE_DIR at the start; RTX 40 and 50 cards), AMD FSR's (any card; shown by the layer), or MVFG, the layer's own generator from the title's motion vectors (any card, no vendor runtime; from gamingwithhomie/larp). Any works with either upscaler; DLSS on an AMD or Intel card gives FSR's.",
        target: Target::FrameGenerator,
        // 4: `larp_gpu::dlssfg::Generator::Streamline` (`ask_generator`).
        choices: &[c("dlss", 1.0), c("fsr", 2.0), c("mvfg", 3.0), c("streamline", 4.0)],
        when: When::Now,
        env: Some("LARP_FRAME_GENERATOR"),
    },
    Setting {
        key: "frame_warp",
        page: Page::Picture,
        label: "Reflex 2 Frame Warp (experimental)",
        about: "Experimental NVIDIA Reflex 2 Frame Warp: reprojects each presented 3D picture to your latest camera aim just before display, keeping overlaid UI planes unwarped, at the cost of some edge/hole artifacts. Needs an RTX 20-series or newer card and a user-supplied nvngx_latewarp.dll in bin\\dlss or bin\\streamline (or LARP_FRAME_WARP_DLL); nothing is bundled. Runs only with frame generation off. Off by default; LARP_FRAME_WARP accepts on/reflex2/latewarp/auto.",
        target: Target::FrameWarp,
        choices: SWITCH,
        when: When::Now,
        env: Some("LARP_FRAME_WARP"),
    },
    Setting {
        key: "fullscreen",
        page: Page::Picture,
        label: "Fullscreen",
        about: "A borderless window over the whole monitor. Alt+Enter also switches the window, without changing this setting.",
        target: Target::Fullscreen,
        choices: &[c("off", 0.0), c("on", 1.0)],
        when: When::Now,
        env: Some("LARP_FULLSCREEN"),
    },
    Setting {
        key: "display_mode",
        page: Page::Picture,
        label: "Display mode",
        about: "Windowed, borderless or full screen (both a borderless window over the whole monitor). Switches the window at once and is kept for the next start; Alt+Enter also switches the window and keeps the mode. At the start, LARP_WINDOW_MODE goes first; an explicit choice here wins over the older LARP_FULLSCREEN.",
        target: Target::DisplayMode,
        choices: &[c("windowed", 0.0), c("borderless", 1.0), c("fullscreen", 2.0)],
        when: When::Now,
        env: Some("LARP_WINDOW_MODE"),
    },
    Setting {
        key: "mfg_unlocker",
        page: Page::Picture,
        label: "MFG Unlocker (RTX 20/30/40)",
        about: "A third-party mod, not included: more generated frames than the driver offers. Put MFGUnlocker.dll in bin\\mfg, then restart. Not supported by NVIDIA.",
        target: Target::MfgUnlocker,
        choices: &[c("off", 0.0), c("on", 1.0)],
        when: When::Now,
        env: Some("LARP_MFG_UNLOCKER_SETTING"),
    },
    Setting {
        key: "keyboard_prompts",
        page: Page::Picture,
        label: "Keyboard icons",
        about: "The game's button prompts drawn as keyboard key caps, the keys your bindings use. Off by default (the game's own Xbox prompts). Takes effect at the next start. With LARP_PROMPTS=live (the launcher's) the prompts follow the device used last instead, whatever this says: key caps after a key or the mouse, PlayStation symbols after a DualSense, Xbox after another pad; this row then picks only the look shown before any input.",
        target: Target::KeyPrompts,
        choices: &[c("off", 0.0), c("on", 1.0)],
        when: When::Start("the prompt icons are drawn into the title's icon movie once, as it loads"),
        env: Some("LARP_KEY_PROMPTS"),
    },
    Setting {
        key: "ds_lightbar",
        page: Page::Picture,
        label: "Light bar colour",
        about: "A DualSense's light bar at one colour (off, the PlayStation blue, red, amber, magenta or white) instead of the title's own lights; dynamic gives it back. Changed at once. Default follows LARP_DS_LIGHTBAR.",
        target: Target::DsLightbar,
        choices: &[
            c("dynamic", 0.0),
            c("off", 1.0),
            c("blue", 2.0),
            c("red", 3.0),
            c("amber", 4.0),
            c("magenta", 5.0),
            c("white", 6.0),
        ],
        when: When::Now,
        env: None,
    },
    Setting {
        key: "ds_haptics",
        page: Page::Picture,
        label: "Pad haptics",
        about: "Play haptic sounds on a DualSense. USB takes priority. Bluetooth needs rumble and Bluetooth haptics enabled in the launcher. Enable pad haptics before starting to control them here.",
        target: Target::DsHaptics,
        choices: &[c("off", 0.0), c("on", 1.0)],
        when: When::Now,
        env: Some("LARP_DS_HAPTICS"),
    },
    Setting {
        key: "ds_bt_buffer",
        page: Page::Picture,
        label: "BT haptics buffer",
        about: "DualSense Bluetooth haptics target buffer (8-255, default 64). Lower values cut wireless haptic latency; raise if crackling on a congested radio. Takes effect at the next start.",
        target: Target::Launch,
        choices: &[
            c("64", 64.0),
            c("32", 32.0),
            c("16", 16.0),
            c("96", 96.0),
            c("128", 128.0),
            c("192", 192.0),
            c("255", 255.0),
        ],
        when: When::Start("read once when the Bluetooth haptics stream starts"),
        env: Some("LARP_DS_BT_BUFFER_MS"),
    },
    Setting {
        key: "haptics_gain",
        page: Page::Picture,
        label: "Haptics gain",
        about: "How loud the haptics play over the mixer's level, in dB: 8 by default (the title's own +14 clips the loudest events). Changed at once.",
        target: Target::DsHapticsGain,
        choices: &[
            c("8", 8.0),
            c("0", 0.0),
            c("4", 4.0),
            c("6", 6.0),
            c("10", 10.0),
            c("12", 12.0),
            c("14", 14.0),
        ],
        when: When::Now,
        env: Some("LARP_HAPTICS_GAIN_DB"),
    },
    Setting {
        key: "ds_trigger_rumble",
        page: Page::Picture,
        label: "Trigger rumble style",
        about: "How the title's trigger rumble feels in a DualSense's triggers: a vibration with a frequency, or a firm wall. Changed at once.",
        target: Target::DsTriggerRumble,
        choices: &[c("vibration", 0.0), c("wall", 1.0)],
        when: When::Now,
        env: Some("LARP_DS_TRIGGER_RUMBLE"),
    },
    Setting {
        key: "pad_rumble",
        page: Page::Picture,
        label: "Rumble",
        about: "The controller's vibration motors (a DualSense's or a DualShock 4's too). Off keeps every pad still, and the motors stop as the row takes; on, the game's effects run them again. The adaptive triggers are not affected.",
        target: Target::Rumble,
        choices: SWITCH,
        when: When::Now,
        env: Some("LARP_RUMBLE"),
    },
    Setting {
        key: "mouse_speed",
        page: Page::Picture,
        label: "Mouse speed",
        about: "Adjust mouse look while playing. 100% uses your existing controls. Controller sticks stay unchanged.",
        target: Target::MouseSpeed { aiming: false },
        choices: MOUSE_SPEED,
        when: When::Now,
        env: None,
    },
    Setting {
        key: "mouse_aim_speed",
        page: Page::Picture,
        label: "Mouse aim speed",
        about: "Extra mouse speed while aiming on foot. 100% uses your aim setting. The combined aim multiplier stays between 0.1 and 2.",
        target: Target::MouseSpeed { aiming: true },
        choices: MOUSE_SPEED,
        when: When::Now,
        env: None,
    },
    Setting {
        key: "vehicle_camera",
        page: Page::Picture,
        label: "Driving camera",
        about: "The camera in a vehicle: auto stays where you put it for 1.5 s after you move the mouse, then centres smoothly; off never re-centres; on is the title's own. Build 1.0.2.1 only.",
        target: Target::VehicleCamera,
        choices: &[c("on", 0.0), c("auto", 1.0), c("off", 2.0)],
        when: When::Now,
        env: Some("LARP_VEHICLE_AUTO_CENTER"),
    },
    Setting {
        key: "ray_tracing",
        page: Page::Picture,
        label: "Ray tracing",
        about: "The title's ray-traced shadows and lighting: full as the console preset has it; reduced turns its ray-traced shadows off; off turns every ray-traced switch off (faster, flatter lighting).",
        target: Target::RayTracing,
        choices: &[c("off", 0.0), c("reduced", 1.0), c("full", 2.0)],
        when: When::Reset,
        env: Some("LARP_RAY_TRACING"),
    },
    Setting {
        key: "graphics",
        page: Page::Picture,
        label: "Graphics",
        about: "Ultra holds every quality setting of the title that has an ultra level at ultra, and its ray-traced switches on, whatever the Untested page says. Costs frame rate.",
        target: Target::Graphics,
        choices: &[c("default", 0.0), c("ultra", 1.0)],
        when: When::Reset,
        env: Some("LARP_GRAPHICS"),
    },
    Setting {
        key: "reflex",
        page: Page::Picture,
        label: "NVIDIA Reflex",
        about: "The driver starts each frame's game tick as late as the card can take the frame, so what the pad does shows sooner. Boost also holds the card at its highest clock. NVIDIA cards.",
        target: Target::Reflex,
        choices: &[c("off", 0.0), c("on", 1.0), c("boost", 2.0)],
        when: When::Now,
        env: Some("LARP_REFLEX"),
    },
    Setting {
        key: "texture_detail",
        page: Page::Picture,
        label: "Texture detail",
        about: "Streamed textures one or two levels coarser than the title asks for, at every distance: each level down takes about three quarters off the nearest textures' memory on the card. For a card whose memory fills (the VRAM row of the panel, F9).",
        target: Target::TextureDetail,
        choices: &[c("full", 0.0), c("1 level down", 1.0), c("2 levels down", 2.0)],
        when: When::Now,
        env: Some("LARP_TEXTURE_DETAIL"),
    },
    Setting {
        key: "first_person",
        page: Page::Picture,
        label: "First-person view",
        about: "The view from the character's eyes, on foot and driving (the title has it, no control of its reaches it); switched from this row, LARP_FIRST_PERSON, or F8 in play (LARP_FIRST_PERSON_KEY names another key, or off). Game build 1.0.2.1 only.",
        target: Target::FirstPerson,
        choices: SWITCH,
        when: When::Now,
        env: Some("LARP_FIRST_PERSON"),
    },
    Setting {
        key: "first_person_fov",
        page: Page::Picture,
        label: "First-person field of view",
        about: "The horizontal field of view of the first-person view, in degrees at 16:9 (a wider screen sees more at the sides); aiming and sprinting keep their share of it. One value on foot and at the wheel. Game build 1.0.2.1 only (larpcity/larp #1871 by reqlay).",
        target: Target::FirstPersonFov,
        choices: &[
            c("game", 0.0),
            c("70", 70.0),
            c("75", 75.0),
            c("80", 80.0),
            c("85", 85.0),
            c("90", 90.0),
            c("95", 95.0),
            c("100", 100.0),
            c("105", 105.0),
            c("110", 110.0),
            c("115", 115.0),
            c("120", 120.0),
        ],
        when: When::Now,
        env: Some("LARP_FIRST_PERSON_FOV"),
    },
    Setting {
        key: "exposure",
        page: Page::Picture,
        label: "Exposure (EV)",
        about: "Live brightness offset in EV for the finished picture (-2.0 to +2.0 EV). Works immediately without restarting.",
        target: Target::Exposure,
        choices: &[
            c("-2", -2.0),
            c("-1.5", -1.5),
            c("-1", -1.0),
            c("-0.5", -0.5),
            c("0", 0.0),
            c("+0.5", 0.5),
            c("+1", 1.0),
            c("+1.5", 1.5),
            c("+2", 2.0),
        ],
        when: When::Now,
        // `LARP_EXPOSURE` never reached the picture: left out, so that a
        // stale variable does not start to change it now.
        env: None,
    },
    Setting {
        key: "panel_key",
        page: Page::Picture,
        label: "Performance overlay key",
        about: "Cycle the performance overlay between Off, Simple and Full. Choose Off to disable the shortcut. F10 stays the settings menu key.",
        target: Target::PanelKey,
        choices: PANEL_KEYS,
        when: When::Now,
        env: Some("LARP_PANEL_KEY"),
    },
    Setting {
        key: "ultrawide_hud",
        page: Page::Picture,
        label: "Ultrawide HUD",
        about: "On a screen wider than 16:9, the HUD and the menus reach the screen's corners instead of a centred 16:9 box. Takes effect at the next start; LARP_ULTRAWIDE_HUD=1 in the environment wins.",
        target: Target::Launch,
        choices: SWITCH,
        when: When::Start("the title lays its interface out at its start"),
        env: Some("LARP_ULTRAWIDE_HUD"),
    },
    Setting {
        key: "exit_game",
        page: Page::Picture,
        label: "Exit Game in the pause menu",
        about: "Shows the pause menu's Exit Game item, which ends the game as the window's close button does. Game build 1.0.2.1 only. Takes effect at the next start; LARP_EXIT_GAME in the environment wins.",
        target: Target::Launch,
        choices: SWITCH,
        when: When::Start("the pause menu is patched once, before the title runs"),
        env: Some("LARP_EXIT_GAME"),
    },
    Setting {
        key: "pad_hides_cursor",
        page: Page::Picture,
        label: "Pad hides the cursor",
        about: "In fullscreen, the mouse cursor hides while a pad plays; moving the mouse, a click or a key shows it again. Takes effect at the next start; LARP_PAD_HIDES_CURSOR in the environment wins.",
        target: Target::Launch,
        choices: SWITCH,
        when: When::Start("read once as the input starts"),
        env: Some("LARP_PAD_HIDES_CURSOR"),
    },
    Setting {
        key: "scaling_mode",
        page: Page::Picture,
        label: "Render scale (title's)",
        about: "The title's own render size as a part of the output size; while DLSS or FSR upscales its size is used instead.",
        // advancedGraphics.scalingMode: frame_render_ratio_by_mode_q.
        target: field(0x594, Kind::I32),
        choices: &[
            c("1/1", 0.0),
            c("1/2", 1.0),
            c("2/3", 2.0),
            c("3/4", 3.0),
            c("4/5", 4.0),
            c("5/6", 5.0),
            c("7/8", 6.0),
            c("9/10", 7.0),
            c("11/12", 8.0),
            c("14/15", 9.0),
            c("29/30", 10.0),
        ],
        when: When::Reset,
        env: None,
    },
    Setting {
        key: "taa",
        page: Page::Picture,
        label: "Temporal anti-aliasing",
        about: "The title's temporal anti-aliasing: 0 turns it off, above 0 on (1 is the title's default; automatically 0 while DLSS, FSR or DLSS ray reconstruction answers, unless set here or LARP_KEEP_GAME_TAA=1).",
        // graphics.taa: frame_settings_apply_sharpen_taa_fsr (> 0, == 1).
        target: field(0x4CC, Kind::I32),
        choices: &[c("0", 0.0), c("1", 1.0), c("2", 2.0)],
        when: When::Reset,
        env: None,
    },
    Setting {
        key: "motion_blur",
        page: Page::Picture,
        label: "Motion blur",
        about: "The title's motion blur.",
        // advancedGraphics.motionBlur: frame_settings_apply_motion_blur.
        target: field(0x56C, Kind::Bool),
        choices: SWITCH,
        when: When::Reset,
        env: None,
    },
    Setting {
        key: "motion_blur_limit",
        page: Page::Picture,
        label: "Motion blur limit",
        about: "Longest blur, the limit of the motion blur's length (the title's default is 16).",
        // advancedGraphics.motionBlurLimit: read every frame by
        // frame_settings_apply_motion_blur.
        target: field(0x570, Kind::F32),
        choices: &[c("4", 4.0), c("8", 8.0), c("12", 12.0), c("16", 16.0), c("24", 24.0), c("32", 32.0)],
        when: When::Now,
        env: None,
    },
    Setting {
        key: "motion_blur_scale",
        page: Page::Picture,
        label: "Motion blur scale",
        about: "Strength of the motion blur, a factor on its length (the title's default is 1).",
        target: field(0x574, Kind::F32),
        choices: &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0)],
        when: When::Now,
        env: None,
    },
    Setting {
        key: "gamma",
        page: Page::Picture,
        label: "Gamma",
        about: "The picture's gamma, 2.4 at the title's default of 15 (gamma x 0.0533 + 1.6).",
        // graphics.gamma: frame_render_settings_init_q at the renderer's
        // start, and frame_settings_listener_gamma_q, a listener of the
        // settings manager's, at every apply that changes it.
        target: field(0x490, Kind::U32),
        choices: &[
            c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0), c("4", 4.0), c("5", 5.0), c("6", 6.0), c("7", 7.0),
            c("8", 8.0), c("9", 9.0), c("10", 10.0), c("11", 11.0), c("12", 12.0), c("13", 13.0), c("14", 14.0),
            c("15", 15.0), c("16", 16.0), c("17", 17.0), c("18", 18.0), c("19", 19.0), c("20", 20.0), c("21", 21.0),
            c("22", 22.0), c("23", 23.0), c("24", 24.0), c("25", 25.0), c("26", 26.0), c("27", 27.0), c("28", 28.0),
            c("29", 29.0), c("30", 30.0),
        ],
        when: When::Now,
        env: None,
    },
    Setting {
        key: "sync_interval",
        page: Page::Picture,
        label: "Sync interval",
        about: "Display refreshes a frame; it sets the frame rate only while the frame-rate cap is 0.",
        // video.vSync: frame_settings_target_fps.
        target: field(0x664, Kind::U32),
        choices: &[c("1", 1.0), c("2", 2.0), c("3", 3.0), c("4", 4.0)],
        when: When::Reset,
        env: None,
    },
    untested("desired_fps", "Desired frame rate", "A frame rate the title keeps beside the cap; no reader of it was found.", 0x49c, Kind::U32, &[c("30", 30.0), c("40", 40.0), c("60", 60.0)], When::Now),
    untested("directional_shadow_quality", "Sun shadow quality", "Quality of the sun's shadows.", 0x4a0, Kind::I32, QUALITY, When::Reset),
    untested("global_illumination_quality", "Global illumination quality", "Quality of the global illumination.", 0x4a8, Kind::I32, QUALITY, When::Reset),
    untested("graphics_quality_preset", "Graphics quality preset", "The title's graphics preset number; no reader of it was found.", 0x4ac, Kind::F32, &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0)], When::Now),
    untested("lighting_quality", "Lighting quality", "Quality of the lighting.", 0x4b4, Kind::I32, QUALITY, When::Now),
    untested("local_shadow_quality", "Local shadow quality", "Quality of the shadows of local lights.", 0x4b8, Kind::I32, QUALITY, When::Reset),
    untested("mirror_quality", "Mirror quality", "Quality of mirror reflections.", 0x4bc, Kind::I32, QUALITY, When::Reset),
    untested("particle_quality", "Particle quality", "Quality of particles.", 0x4c0, Kind::I32, QUALITY, When::Now),
    untested("reflection_quality", "Reflection quality", "Quality of reflections.", 0x4c4, Kind::I32, QUALITY, When::Reset),
    untested("subsurface_scatter_quality", "Subsurface scattering", "Quality of subsurface scattering (skin and the like).", 0x4c8, Kind::I32, QUALITY, When::Reset),
    untested("tessellation", "Tessellation", "Tessellation level.", 0x4d0, Kind::I32, QUALITY, When::Now),
    untested("texture_quality", "Texture quality", "Texture quality; no reader of it was found.", 0x4d4, Kind::I32, QUALITY, When::Now),
    untested("volumetrics_quality", "Volumetrics quality", "Quality of volumetric effects (fog, light shafts).", 0x4d8, Kind::I32, QUALITY, When::Now),
    untested("water_quality", "Water quality", "Quality of water.", 0x4dc, Kind::I32, QUALITY, When::Now),
    untested("async_compute_enabled", "Asynchronous compute", "Lets the title run work on its asynchronous compute queue.", 0x4f0, Kind::Bool, SWITCH, When::Now),
    untested("alpha_transmission", "Light through thin surfaces", "Quality of light through thin surfaces (leaves, cloth).", 0x4f4, Kind::I32, QUALITY, When::Now),
    untested("bvh_quality", "Ray-tracing structure quality", "Quality of the ray-tracing structures.", 0x4f8, Kind::I32, QUALITY, When::Now),
    untested("damage_models_enabled", "Damage models", "Damage models of vehicles and objects.", 0x4fc, Kind::Bool, SWITCH, When::Now),
    untested("decal_quality", "Decal quality", "Quality of decals.", 0x500, Kind::I32, QUALITY, When::Now),
    untested("decoration_resolution_shift", "Decoration texture shift", "Resolution of decoration textures, as a power-of-two shift down.", 0x504, Kind::I32, &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0)], When::Reset),
    untested("deepsurface_quality", "Deep surface quality", "Quality of deep surfaces (snow, mud, sand that deforms).", 0x508, Kind::I32, QUALITY, When::Reset),
    untested("directional_screen_space_shadow_quality", "Sun screen-space shadows", "Quality of the sun's screen-space shadows.", 0x50c, Kind::F32, &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0)], When::Now),
    untested("fur_display_quality", "Fur display quality", "Quality of fur.", 0x514, Kind::I32, QUALITY, When::Now),
    untested("grass_lod", "Grass detail distance", "Distance scale of grass detail.", 0x518, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now),
    untested("hair_gpu_memory_budget", "Hair memory budget", "Memory budget of hair on the card.", 0x51c, Kind::I32, QUALITY, When::Now),
    untested("hair_simulation_quality", "Hair simulation quality", "Quality of the hair simulation.", 0x520, Kind::I32, QUALITY, When::Now),
    untested("lod_scale", "Object detail distance", "Distance scale of object detail (capped at 2; 4 exhausted the title's fixed culling-record pool).", 0x524, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0)], When::Now),
    untested("tex_lod_scale_global", "Texture distance, all", "Texture detail distance scale, all textures.", 0x528, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now),
    untested("tex_lod_scale_mat_high", "Texture distance, high mat.", "Texture detail distance scale, high-detail materials.", 0x52c, Kind::F32, &[c("0.0625", 0.0625), c("0.125", 0.125), c("0.1875", 0.1875), c("0.25", 0.25), c("0.375", 0.375), c("0.5", 0.5), c("1", 1.0)], When::Now),
    untested("tex_lod_scale_mat_med", "Texture distance, medium mat.", "Texture detail distance scale, medium-detail materials.", 0x530, Kind::F32, &[c("0.125", 0.125), c("0.25", 0.25), c("0.375", 0.375), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("2", 2.0)], When::Now),
    untested("tex_lod_scale_mat_low", "Texture distance, low mat.", "Texture detail distance scale, low-detail materials.", 0x534, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now),
    untested("tex_lod_scale_buildings", "Texture distance, buildings", "Texture detail distance scale, buildings.", 0x538, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now),
    untested("tex_lod_scale_objects", "Texture distance, objects", "Texture detail distance scale, objects.", 0x53c, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now),
    untested("tex_lod_scale_hd", "Texture distance, HD models", "Texture detail distance scale, high-detail models.", 0x540, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now),
    untested("tex_lod_scale_orphan_hd", "Texture distance, lone HD", "Texture detail distance scale, high-detail models without a parent.", 0x544, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now),
    untested("tex_lod_scale_lod", "Texture distance, distant", "Texture detail distance scale, distant models.", 0x548, Kind::F32, &[c("0.5", 0.5), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("3", 3.0), c("4", 4.0), c("8", 8.0)], When::Now),
    untested("tex_lod_scale_slod1", "Texture distance, far 1", "Texture detail distance scale, far models, level 1.", 0x54c, Kind::F32, &[c("1", 1.0), c("2", 2.0), c("3", 3.0), c("4", 4.0), c("6", 6.0), c("8", 8.0), c("16", 16.0)], When::Now),
    untested("tex_lod_scale_slod2", "Texture distance, far 2", "Texture detail distance scale, far models, level 2.", 0x550, Kind::F32, &[c("2", 2.0), c("4", 4.0), c("6", 6.0), c("8", 8.0), c("12", 12.0), c("16", 16.0), c("32", 32.0)], When::Now),
    untested("tex_lod_scale_slod3", "Texture distance, far 3", "Texture detail distance scale, far models, level 3.", 0x554, Kind::F32, &[c("4", 4.0), c("8", 8.0), c("12", 12.0), c("16", 16.0), c("24", 24.0), c("32", 32.0), c("64", 64.0)], When::Now),
    untested("tex_lod_scale_slod4", "Texture distance, far 4", "Texture detail distance scale, far models, level 4.", 0x558, Kind::F32, &[c("8", 8.0), c("16", 16.0), c("24", 24.0), c("32", 32.0), c("48", 48.0), c("64", 64.0), c("128", 128.0)], When::Now),
    untested("small_cull_threshold", "Small object cull size", "Size under which small objects are not drawn.", 0x55c, Kind::F32, &[c("0", 0.0), c("0.5", 0.5), c("1", 1.0), c("2", 2.0), c("4", 4.0)], When::Now),
    untested("max_tex_upgrades_per_frame", "Texture upgrades a frame", "Texture detail upgrades the streamer makes a frame at most.", 0x560, Kind::I32, &[c("1", 1.0), c("2", 2.0), c("5", 5.0), c("10", 10.0), c("20", 20.0), c("40", 40.0)], When::Now),
    untested("texture_streaming_quality", "Texture streaming quality", "Quality of texture streaming.", 0x564, Kind::I32, QUALITY, When::Now),
    untested("lens_flares_screen_res_div_exponent", "Lens flare resolution shift", "Resolution of lens flares, as a power-of-two division of the screen.", 0x568, Kind::I32, &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0), c("4", 4.0)], When::Now),
    untested("ped_max_texture_quality", "People texture limit", "Highest texture quality of people.", 0x57c, Kind::I32, QUALITY, When::Now),
    untested("ped_prop_max_texture_quality", "People props texture limit", "Highest texture quality of people's props.", 0x580, Kind::I32, QUALITY, When::Now),
    untested("pom_quality", "Parallax occlusion quality", "Quality of parallax occlusion mapping.", 0x584, Kind::I32, QUALITY, When::Now),
    untested("rt_directional_shadows", "Ray-traced sun shadows", "Ray-traced shadows of the sun: Medium at least (Low left blocky shadows).", 0x588, Kind::I32, QUALITY_MEDIUM_UP, When::Now),
    // Not When::Now: the title's set takes the field (it is not on the
    // title's restart list, so no frame reset is asked for), but the
    // picture keeps the old level until the renderer's resources are
    // made again. Seen on an RTX 5080: ultra set in the menu left the
    // shadows as they were, ultra from the start drew them blocky.
    untested("rt_local_shadows", "Ray-traced local shadows", "Ray-traced shadows of local lights.", 0x58c, Kind::I32, QUALITY, When::Start("the title takes the value while it runs, but draws with it only once its renderer's resources are made again")),
    untested("rt_lod_light_shadows", "Ray-traced distant lights", "Ray-traced shadows of distant lights.", 0x590, Kind::Bool, SWITCH, When::Now),
    untested("rt_dynamic_shadows", "Ray-traced moving shadows", "Ray-traced shadows of moving objects.", 0x591, Kind::Bool, SWITCH, When::Now),
    untested("shadow_alpha_shadow_quality", "See-through shadow quality", "Quality of shadows of see-through surfaces.", 0x59c, Kind::I32, QUALITY, When::Now),
    untested("shadow_alpha_tinted_shadows", "Tinted see-through shadows", "Tinted shadows of see-through surfaces.", 0x5a0, Kind::Bool, SWITCH, When::Now),
    untested("shadow_grass_shadows", "Grass shadows", "Quality of grass shadows.", 0x5a4, Kind::I32, QUALITY, When::Now),
    untested("shadow_long_shadows", "Long shadows", "Long shadows.", 0x5a8, Kind::Bool, SWITCH, When::Now),
    untested("shadow_particle_shadows", "Particle shadows", "Shadows of particles.", 0x5a9, Kind::Bool, SWITCH, When::Now),
    untested("shadow_soft_shadows", "Soft shadows", "Soft shadows.", 0x5ac, Kind::I32, QUALITY, When::Reset),
    untested("sharpen_intensity", "Sharpening strength (adv.)", "A second sharpening strength, of the advanced part; no reader of it was found.", 0x5b4, Kind::F32, &[c("0", 0.0), c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.25", 1.25), c("1.5", 1.5), c("2", 2.0)], When::Now),
    untested("ssro_sample_count", "Screen-space samples", "Samples of the screen-space reflection and occlusion.", 0x5b8, Kind::I32, &[c("1", 1.0), c("2", 2.0), c("4", 4.0), c("8", 8.0)], When::Now),
    untested("transfer_queues_enabled", "Transfer queues", "Lets the title use its transfer queues.", 0x5c4, Kind::Bool, SWITCH, When::Now),
    untested("tree_quality", "Tree quality", "Quality of trees.", 0x5c8, Kind::I32, QUALITY, When::Now),
    untested("tree_tessellation_enabled", "Tree tessellation", "Tessellation of trees.", 0x5cc, Kind::Bool, SWITCH, When::Now),
    untested("imposter_quality", "Imposter quality", "Quality of imposters (flat stand-ins for distant objects).", 0x5d0, Kind::I32, QUALITY, When::Now),
    untested("vehicle_lod_bias", "Vehicle detail bias", "Detail bias of vehicles.", 0x5d4, Kind::F32, &[c("-1", -1.0), c("-0.5", -0.5), c("0", 0.0), c("0.5", 0.5), c("1", 1.0)], When::Now),
    untested("vehicle_max_texture_quality", "Vehicle texture limit", "Highest texture quality of vehicles.", 0x5d8, Kind::I32, QUALITY, When::Now),
    untested("vehicle_hd_count", "High-detail vehicles", "Vehicles in high detail at once.", 0x5dc, Kind::I32, &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0), c("4", 4.0), c("6", 6.0), c("8", 8.0)], When::Now),
    untested("volumetrics_lighting_quality", "Volumetric lighting quality", "Quality of the lighting of volumetric effects.", 0x5e0, Kind::I32, QUALITY, When::Reset),
    untested("volumetrics_raymarch_resolution_unclamped", "Volumetric full resolution", "Ray marching of volumetric effects at an unclamped resolution.", 0x5e8, Kind::Bool, SWITCH, When::Reset),
    untested("water_lighting_quality", "Water lighting quality", "Quality of the lighting of water.", 0x5ec, Kind::I32, QUALITY, When::Reset),
    untested("water_reflection_res_x", "Water reflection width", "Width of the water reflection.", 0x5f0, Kind::I32, &[c("256", 256.0), c("512", 512.0), c("1024", 1024.0), c("2048", 2048.0)], When::Now),
    untested("water_reflection_res_y", "Water reflection height", "Height of the water reflection.", 0x5f4, Kind::I32, &[c("128", 128.0), c("256", 256.0), c("512", 512.0), c("1024", 1024.0)], When::Now),
    untested("water_reflection_ssr", "Water screen-space reflection", "Screen-space reflections on water.", 0x5f8, Kind::Bool, SWITCH, When::Now),
    untested("water_simulation_quality", "Water simulation quality", "Quality of the water simulation.", 0x604, Kind::I32, QUALITY, When::Reset),
    untested("water_surface_wave_sim_quality", "Water wave simulation", "Quality of the water surface wave simulation.", 0x608, Kind::I32, QUALITY, When::Now),
    untested("water_tessellation_quality", "Water tessellation", "Tessellation of water.", 0x60c, Kind::I32, QUALITY, When::Now),
    untested("weapon_max_texture_quality", "Weapon texture limit", "Highest texture quality of weapons.", 0x610, Kind::I32, QUALITY, When::Now),
    untested("world_height_shadow_quality", "Height-map shadow quality", "Quality of the world height-map shadows.", 0x614, Kind::F32, &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0)], When::Now),
    untested("map_msaa", "Map multisampling", "Multisampling of the map.", 0x618, Kind::Bool, SWITCH, When::Now),
    untested("vrs_enabled", "Variable-rate shading", "Variable-rate shading.", 0x619, Kind::Bool, SWITCH, When::Now),
    untested("timecycle_quality", "Time-of-day quality", "Quality of the time-of-day effects.", 0x61c, Kind::I32, QUALITY, When::Now),
    untested("manual_mip_bias", "Texture level bias", "Texture level bias added by hand (below 0 sharper, above 0 blurrier).", 0x620, Kind::F32, &[c("-2", -2.0), c("-1", -1.0), c("-0.5", -0.5), c("0", 0.0), c("0.5", 0.5), c("1", 1.0)], When::Now),
];

#[cfg(test)]
mod when_tests {
    use super::{SETTINGS, When};

    #[test]
    fn every_launcher_size_is_a_real_guest_choice() {
        let res = SETTINGS.iter().find(|s| s.env == Some("LARP_RESOLUTION")).unwrap();
        let modes = larp_core::display::OUTPUTS;
        assert_eq!(res.choices.len(), modes.len());
        for (c, mode) in res.choices.iter().zip(modes) {
            assert_eq!(c.text, mode.name);
            assert_eq!(super::size_of(c.value), (mode.width, mode.height));
        }
    }

    #[test]
    fn wide_1080_modes_round_trip_and_still_require_restart() {
        let res = SETTINGS.iter().find(|s| s.env == Some("LARP_RESOLUTION")).unwrap();
        assert!(matches!(res.when, When::Start(_)));
        for (width, height) in [(3840, 1080), (2560, 1080)] {
            let name = format!("{width}x{height}");
            let choice = res.choices.iter().find(|c| c.text == name).unwrap();
            assert_eq!(super::size_of(choice.value), (width, height));
        }
    }

    #[test]
    fn ray_traced_local_shadows_do_not_claim_to_take_effect_at_once() {
        // A change made in the menu did not reach the picture until a
        // restart (or another row's frame reset), so the menu must not
        // say "at once" for it.
        let s = SETTINGS.iter().find(|s| s.key == "rt_local_shadows").expect("the option is there");
        assert!(matches!(s.when, When::Start(_)), "{:?}", s.when);
    }

    #[test]
    fn sharpening_default_text_follows_the_upscaled_switch() {
        for on in [None, Some(""), Some("1"), Some("on"), Some("anything")] {
            assert_eq!(super::sharpening_default_text(on), "0.2", "{on:?}");
        }
        for off in [Some("0"), Some(" 0 "), Some("off"), Some("OFF")] {
            assert_eq!(super::sharpening_default_text(off), "off", "{off:?}");
        }
    }

    #[test]
    fn options_not_working_are_there_and_say_so() {
        for key in super::NOT_WORKING {
            let s = SETTINGS.iter().find(|s| s.key == *key).expect("the option is there");
            assert!(!s.works());
            assert!(s.about.contains("no reader"), "{}", s.about);
        }
        assert_eq!(SETTINGS.iter().filter(|s| !s.works()).count(), super::NOT_WORKING.len());
        assert!(SETTINGS.iter().find(|s| s.key == "frame_rate").is_some_and(|s| s.works()));
    }

    #[test]
    fn object_detail_distance_stops_at_two() {
        let s = SETTINGS.iter().find(|s| s.key == "lod_scale").expect("lod_scale is modelled");
        let last = s.choices.last().expect("choices");
        assert_eq!(last.text, "2");
        assert_eq!(last.value, 2.0);
        assert!(s.choices.iter().all(|c| c.value <= 2.0), "4.0 exhausted the culling-record pool");
        assert!(s.about.contains("capped at 2"), "{}", s.about);
    }

    /// The display-mode row replaces the old Fullscreen row, unless
    /// `LARP_DISPLAY_MODE_ROW` is `0`/`off`, which restores it.
    #[test]
    fn the_display_mode_row_has_a_rollback_switch() {
        for on in [None, Some(""), Some("1"), Some("on"), Some("yes")] {
            assert!(super::display_mode_row_of(on), "{on:?}");
        }
        for off in [Some("0"), Some(" 0 "), Some("off"), Some("OFF")] {
            assert!(!super::display_mode_row_of(off), "{off:?}");
        }
        let display = SETTINGS.iter().find(|s| s.key == "display_mode").expect("display_mode row");
        let fullscreen = SETTINGS.iter().find(|s| s.key == "fullscreen").expect("old fullscreen row");
        assert_eq!(super::active(display), super::display_mode_row());
        assert_eq!(super::active(fullscreen), !super::display_mode_row());
    }
}

#[cfg(test)]
mod panel_key_tests {
    use super::{SETTINGS, Target};

    fn def() -> &'static super::Setting {
        SETTINGS.iter().find(|s| s.key == "panel_key").expect("panel_key setting")
    }

    #[test]
    fn panel_key_choices_exclude_f10_and_default_to_f9() {
        let s = def();
        assert_eq!(s.target, Target::PanelKey);
        assert_eq!(s.target.layer_default(), Some("f9"));
        assert_eq!(s.env, Some("LARP_PANEL_KEY"));
        assert!(!s.target.in_block());
        assert_eq!(s.choice_index("default"), None);
        assert_eq!(s.choice_index("f9"), Some(8));
        assert_eq!(s.choices[8].value, 0x78 as f64);
        assert!(s.choices.iter().all(|c| c.text != "f10" && c.value != 0x79 as f64));
    }

    #[test]
    fn panel_key_aliases_resolve_only_to_declared_choices() {
        let s = def();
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
            ("page up", 0x21),
            ("Page Down", 0x22),
            ("scroll lock", 0x91),
            ("print screen", 0x2c),
            ("120", 0x78),
        ] {
            let pick = s.choice_index(name).unwrap_or_else(|| panic!("{name} missing"));
            assert_eq!(s.choices[pick].value, vk as f64, "{name}");
        }
        for invalid in ["f10", "F10", "121", "0x79", "F13", "Space", ""] {
            assert_eq!(s.choice_index(invalid), None, "{invalid}");
        }
    }
}
