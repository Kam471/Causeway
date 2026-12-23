//! Controls present since v47 that older play scripts can lack.
//! Each entry mirrors a commented literal in the package. A missing line
//! stays absent until selected. A rollback keeps the choice but suspends
//! its generated assignment. Existing lines belong to the script author.
use super::OptionalSwitch;

pub(super) struct Control {
    pub(super) option: OptionalSwitch,
    pub(super) since: u32,
}

const fn row(since: u32, name: &'static str, value: &'static str) -> Control {
    Control {
        since,
        option: OptionalSwitch {
            name,
            note: "Stored by Causeway. Only added to the run copy when changed.",
            section: "Additional layer controls",
            line_val: value,
            line_off: true,
            def_val: value,
        },
    }
}

pub(super) const CONTROLS: &[Control] = &[
    row(74, "LARP_OPT_CFG_CLEAN", r#""0""#),
    row(74, "LARP_OPT_SELECT_TREE", r#""0""#),
    row(74, "LARP_OPT_DEDUP_BARRIERS", r#""0""#),
    row(74, "LARP_OPT_HOIST_HANDLES", r#""0""#),
    row(74, "LARP_MESH_FOLD", r#""1""#),
    row(73, "LARP_PRELUDE_COPIES", r#""1""#),
    row(73, "LARP_GLOBAL_TABLE_STRIPES", r#""1""#),
    row(72, "LARP_GPU_COUNTERS", r#""1""#),
    row(72, "LARP_DS_BT_BUFFER_MS", r#""64""#),
    row(72, "LARP_DS_BT_MIN_RATE", r#""100""#),
    row(72, "LARP_DS_RUMBLE_SYNTH", r#""1""#),
    row(72, "LARP_DS_LOW_BATTERY_PULSE", r#""0""#),
    row(72, "LARP_DS_IDLE_MINUTES", r#""15""#),
    row(71, "LARP_TITLE_PRIORITY_MAX", r#""0""#),
    row(70, "LARP_LOAD_VEC", r#""0""#),
    row(70, "LARP_PHI_FORWARDERS", r#""0""#),
    row(70, "LARP_CBV_REMAT", r#""0""#),
    row(70, "LARP_LOCAL_SCHED", r#""0""#),
    row(70, "LARP_FUSE_CBV_ROWS", r#""0""#),
    row(70, "LARP_BUFFER_RADIX", r#""0""#),
    row(70, "LARP_FED_DIRECT", r#""auto""#),
    row(70, "LARP_REBAR_UPLOADED", r#""1""#),
    row(70, "LARP_RAM_TRIM", r#""1""#),
    row(70, "LARP_CAS_SHARPEN", r#""0""#),
    row(70, "LARP_HDR_AUTO", r#""0""#),
    row(70, "LARP_DLSS_REACTIVE", r#""off""#),
    row(69, "LARP_VRAM_TRIM", r#""0""#),
    row(69, "LARP_MID_TIER_COMPACT", r#""0""#),
    row(69, "LARP_COMMIT_GIVE_BACK", r#""0""#),
    row(69, "LARP_CARD_POOL", r#""0""#),
    row(69, "LARP_UPSCALER_ROOM_MB", r#""512""#),
    row(69, "LARP_DLSS_SR_IDLE_RELEASE", r#""0""#),
    row(69, "LARP_LOW_MEMORY", r#""1""#),
    row(69, "LARP_KEPT_FLOOR_MB", r#""0""#),
    row(69, "LARP_KEPT_RAM_GATE", r#""0""#),
    row(69, "LARP_RT_OWN_COMPACTION", r#""0""#),
    row(69, "LARP_RT_SPARE_SLABS", r#""4""#),
    row(69, "LARP_RT_TRANSIENT_POOL", r#""0""#),
    row(69, "LARP_GATHER_BARRIERS", r#""auto""#),
    row(67, "LARP_MNK_TOLERANT", r#""0""#),
    row(67, "LARP_FULL_REFLECTIONS", r#""1""#),
    row(67, "LARP_SAMPLER_UPSCALER_BIAS", r#""1""#),
    row(67, "LARP_RR_CAMERA_RH", r#""1""#),
    row(67, "LARP_RR_DECODE_RING", r#""0""#),
    row(67, "LARP_VRAM_PRESSURE", r#""0""#),
    row(64, "LARP_MFG_BUILTIN", r#""0""#),
    row(64, "LARP_D3D12_BG_MODE", r#""default""#),
    row(64, "LARP_SAVE_RETRY", r#""0""#),
    row(64, "LARP_STORE_MIN_FREE_GB", r#""50""#),
    row(64, "LARP_LOW_RAM_GUARD", r#""0""#),
    row(64, "LARP_FRAME_PACING", r#""0""#),
    row(64, "LARP_FRAME_WAITABLE_TIMER", r#""0""#),
    row(64, "LARP_VSYNC", r#""1""#),
    row(64, "LARP_READBACK_BOX", r#""0""#),
    row(64, "LARP_TEX_SHAPE_CACHE", r#""0""#),
    row(64, "LARP_DS_PS5_FEEL", r#""1""#),
    row(64, "LARP_DSTORAGE_INFLATE_RECLAIM", r#""0""#),
    row(64, "LARP_PANEL_KEY", r#""f9""#),
    row(64, "LARP_SWAPCHAIN_BUFFERS", r#""3""#),
    row(64, "LARP_PRESENT_MAX_INFLIGHT", r#""1""#),
    row(64, "LARP_SL_PRELOAD", r#""1""#),
    row(64, "LARP_HAIR_TABLES", r#""0""#),
    row(64, "LARP_FED_CBV_SNAPSHOT", r#""0""#),
    row(64, "LARP_PROMOTED_CBV_BOUNDS", r#""0""#),
    row(64, "LARP_DRIVER_CACHE_PRESSURE_TRIM", r#""0""#),
    row(64, "LARP_DECAL_FINITE_MATH", r#""0""#),
    row(64, "LARP_ROAD_NORMAL_GRADIENTS", r#""0""#),
    row(64, "LARP_HEAP_PASS_PARALLEL", r#""0""#),
    row(64, "LARP_COPY_MEMO", r#""0""#),
    row(64, "LARP_HEAP_PASS_TRACE_MS", r#""0""#),
    row(64, "LARP_WAVEC_BARRIERS", r#""0""#),
    row(64, "LARP_FINITE_LEGACY_MUL", r#""0""#),
    row(64, "LARP_REG_OPT", r#""0""#),
    row(64, "LARP_EXCHANGE_BANKS", r#""0""#),
    row(64, "LARP_TILE_BALANCE_CLAMP", r#""0""#),
    row(64, "LARP_SOUND_LEGACY_MULS", r#""0""#),
    row(64, "LARP_COLD_PSO_EVICT", r#""1""#),
    row(64, "LARP_COLD_PSO_AFTER_S", r#""120""#),
    row(64, "LARP_DSTORAGE_LOW_IO_PRIO", r#""1""#),
    row(64, "LARP_DSTORAGE_MIP_NORMAL_PRIO", r#""0""#),
    row(64, "LARP_LOG_HITCH_DETAIL", r#""1""#),
    row(64, "LARP_FG_F9_ACCEPTED_PRESENT", r#""0""#),
    row(64, "LARP_CARD_CBV_ZERO_PAD", r#""0""#),
    row(64, "LARP_DISPLAY_MODE_ROW", r#""0""#),
    row(64, "LARP_WINDOW_MODE", r#""borderless""#),
    row(64, "LARP_GEOMETRY_CHUNK_MB", r#""1""#),
    row(64, "LARP_SHADER_CACHE_FAST_WRITE", r#""1""#),
    row(64, "LARP_REFLEX_CPU_SLEEP", r#""always""#),
    row(64, "LARP_CS_SPIN_FLOOR", r#""0""#),
    row(64, "LARP_SHARPEN_IDLE_TRIM", r#""0""#),
    row(64, "LARP_WARP_IDLE_TRIM", r#""0""#),
    row(64, "LARP_RR_IDLE_GUIDES", r#""0""#),
    row(64, "LARP_CREATED_HINTS_SPLIT", r#""0""#),
    row(64, "LARP_PIPELINE_LOOKUP_FAST", r#""0""#),
    row(64, "LARP_RESIDENCY_FAST_SETTLE", r#""0""#),
    row(64, "LARP_CORES", r#""split""#),
    row(64, "LARP_RR_RAW", r#""1""#),
    row(64, "LARP_RR_RAW_TITLE", r#""beer""#),
    row(64, "LARP_RR_RAW_KEEP", r#""0x444""#),
    row(64, "LARP_RR_RAW_GUIDES", r#""off""#),
    row(64, "LARP_RR_RAW_SPECMV", r#""1""#),
    row(64, "LARP_RR_RAW_PROBE", r#""1""#),
    row(64, "LARP_RR_HIT_DISTANCE", r#""0""#),
    row(64, "LARP_RR_HIT_SOURCE", r#""prespatial""#),
    row(64, "LARP_RR_HIT_FILTER", r#""nearest""#),
    row(64, "LARP_RR_DENOISER", r#""light""#),
    row(64, "LARP_RR_RT_BLEND", r#""on""#),
    row(64, "LARP_RT_ULTRA", r#""crisp""#),
    row(64, "LARP_RT_EXPERIMENTAL", r#""1""#),
    row(64, "LARP_RT_GI_ULTRA", r#""1""#),
    row(64, "LARP_RT_Q3_PROBES", r#""16""#),
    row(64, "LARP_RT_PROBE_ATLAS_32", r#""1""#),
    row(62, "LARP_BARRIER_COMPUTE_WRITES", r#""0""#),
    row(62, "LARP_REFLEX_SLEEP_GUARD", r#""0""#),
    row(62, "LARP_RT_SHORT_SCRATCH", r#""0""#),
    row(61, "LARP_D16_BIAS", r#""0""#),
    row(60, "LARP_DESC_READ_YIELD", r#""0""#),
    row(60, "LARP_REFLEX_FIRST_FLIP", r#""0""#),
    row(60, "LARP_XMEM_STALE_RESERVATIONS", r#""0""#),
    row(59, "LARP_ALIAS_LET_GO", r#""0""#),
    row(58, "LARP_ALIAS_SYNC", r#""0""#),
    row(58, "LARP_FG_RESET_KEPT", r#""0""#),
    row(58, "LARP_PAGER_SMALL_BUDGETS", r#""0""#),
    row(58, "LARP_MVFG_GRID_SCALE", r#""0""#),
    row(58, "LARP_DEFER_UPSCALER_RESET", r#""1""#),
    row(57, "LARP_F10_SETTLE", r#""0""#),
    row(57, "LARP_MAP_KEYS", r#""0""#),
    row(57, "LARP_PANEL_SECONDS", r#""12""#),
    row(56, "LARP_F10_ORDER", r#""0""#),
    row(56, "LARP_DS_RELEASE_RETRY", r#""0""#),
    row(56, "LARP_PANEL_SENSORS", r#""1""#),
    row(56, "LARP_PANEL_PACING", r#""1""#),
    row(56, "LARP_MENU_SHORTCUT", r#""f6""#),
    row(56, "LARP_SHORT_SPIN", r#""0""#),
    row(56, "LARP_DS_NOTCH", r#""1""#),
    row(56, "LARP_SAMPLER_FILL", r#""0""#),
    row(56, "LARP_WHEEL_RELEASE", r#""0""#),
    row(56, "LARP_PAD_POLL_MS", r#""4""#),
    row(56, "LARP_WARM_SESSION", r#""0""#),
    row(56, "LARP_WINDOW_REPORT", r#""0""#),
    row(55, "LARP_FENCE_TARGET", r#""0""#),
    row(55, "LARP_URGENT_READS", r#""0""#),
    row(55, "LARP_STREAMED_RANGES", r#""0""#),
    row(55, "LARP_UPLOAD_CURSOR", r#""0""#),
    row(55, "LARP_SHADOW_EDGES", r#""0""#),
    row(55, "LARP_NGX_OVERLAP", r#""0""#),
    row(55, "LARP_PAD_TUNE", r#""8x8x4""#),
    row(55, "LARP_PAD_VIBRATION", r#""65""#),
    row(55, "LARP_PAD_FACE", r#""both""#),
    row(55, "LARP_DPAD_KEYS", r#""1""#),
    row(55, "LARP_KEY_PROMPTS", r#""1""#),
    row(55, "LARP_WC_CHARGES", r#""0""#),
    row(55, "LARP_HISTORY_BOM", r#""0""#),
    row(54, "LARP_SCALE_NAMES", r#""0""#),
    row(54, "LARP_PRESENT_GAPS", r#""0""#),
    row(54, "LARP_NGX_HANDOFF", r#""0""#),
    row(54, "LARP_CRASH_RECORD", r#""0""#),
    row(54, "LARP_REFLEX_SLEEP", r#""depth""#),
    row(54, "LARP_ALIAS_SWEEP", r#""0""#),
    row(53, "LARP_PAGING_SHED", r#""0""#),
    row(53, "LARP_TRIGGER_KEYS", r#""1""#),
    row(53, "LARP_GAS_RISE_MS", r#""500""#),
    row(52, "LARP_SL_FRESH_OPTIONS", r#""0""#),
    row(52, "LARP_PRESSURE_RELIEF", r#""0""#),
    row(52, "LARP_DESCRIPTOR_FAST", r#""0""#),
    row(52, "LARP_VISE", r#""0""#),
    row(52, "LARP_F9_GUIDE", r#""0""#),
    row(52, "LARP_WARM", r#""all""#),
    row(52, "LARP_BUFFER_GUARD", r#""0""#),
    row(52, "LARP_MENU", r#""1""#),
    row(52, "LARP_LIVE_MOUSE", r#""0""#),
    row(52, "LARP_BUILTIN_BINDINGS", r#""0""#),
    row(52, "LARP_CONTROLS", r#""pad""#),
    row(52, "LARP_NS_XML", r#""0""#),
    row(52, "LARP_NS_LIVE", r#""0""#),
    row(52, "LARP_MENU_COAST", r#""0""#),
    row(52, "LARP_OVERLAY_DIRECT", r#""0""#),
    row(52, "LARP_OVERLAY_FIT", r#""0""#),
    row(52, "LARP_PROXY_REPORT", r#""0""#),
    row(52, "LARP_MENU_KEYS", r#""0""#),
    row(52, "LARP_MENU_PAD", r#""1""#),
    row(52, "LARP_PERF_PAD", r#""0""#),
    row(52, "LARP_PAD_LOST_NOTICE", r#""0""#),
    row(52, "LARP_CARD_COPY_INDEX", r#""0""#),
    row(52, "LARP_DLSS_RR_PRESET", r#""F""#),
    row(52, "LARP_GYRO_AIM", r#""normal""#),
    row(52, "LARP_PANEL_CORNER", r#""top-right""#),
    row(52, "LARP_PANEL_COLOR", r#""navy""#),
    row(52, "LARP_PANEL_SCALE", r#""120""#),
    row(52, "LARP_PANEL_OPACITY", r#""35""#),
    row(52, "LARP_PANEL_SMALL_DETAIL", r#""0""#),
    row(52, "LARP_PANEL_ROWS", r#""graph""#),
    row(51, "LARP_PLACED_RT", r#""0""#),
    row(51, "LARP_ALIAS_OWN", r#""off""#),
    row(51, "LARP_ALIAS_HEADROOM", r#""0""#),
    row(51, "LARP_RT_DECODE_POOL", r#""0""#),
    row(51, "LARP_MIPS_CPU_DETILE_ONCE", r#""0""#),
    row(51, "LARP_DSTORAGE_DIRECT_MIP", r#""0""#),
    row(51, "LARP_BUFFER_SEQ_ISOLATE", r#""0""#),
    row(51, "LARP_IA_DEDUP", r#""0""#),
    row(51, "LARP_RR_FEATURE_RESET", r#""0""#),
    row(51, "LARP_RT_INSTANCE_SANITIZE", r#""0""#),
    row(51, "LARP_NGX_RELEASE_ASYNC", r#""0""#),
    row(51, "LARP_RAIN_ATMOSPHERE_SYNC", r#""0""#),
    row(51, "LARP_MENU_SIDES", r#""0""#),
    row(51, "LARP_SL_PICTURE_EXTENT", r#""0""#),
    row(50, "LARP_COPY_SLABS_LATE_FIX", r#""0""#),
    row(50, "LARP_RR_KEEP_USABLE_GBUFFER", r#""0""#),
    row(50, "LARP_RR_GBUFFER_LOG_MS", r#""0""#),
    row(50, "LARP_CARDMEM_REPORT", r#""0""#),
    row(50, "LARP_HITCH_UNATTRIBUTED", r#""0""#),
    row(50, "LARP_SL_TOKEN_CACHE", r#""0""#),
    row(50, "LARP_RR_HOLD_FRAMES", r#""0""#),
    row(50, "LARP_UI_AREA_FILTER", r#""0""#),
    row(50, "LARP_SL_STALL_RESTART", r#""0""#),
    row(50, "LARP_DSTORAGE_SPLIT_RETRY", r#""0""#),
    row(50, "LARP_DRIVER_CACHE_WARM", r#""0""#),
    row(50, "LARP_NVPROFILE_PRESERVE_HEAP", r#""0""#),
    row(50, "LARP_WORKER_STACK_MB", r#""0""#),
    row(49, "LARP_HDR_UI_PREMULT", r#""0""#),
    row(49, "LARP_MIPS_COMPLETE_REPAIR", r#""0""#),
    row(49, "LARP_WATCH_AFTER_WRITE", r#""0""#),
    row(49, "LARP_PIECES_OVERLAP_REPORT", r#""1""#),
    row(49, "LARP_BUDGET_FIT", r#""0""#),
    row(49, "LARP_LAYOUT_CACHE", r#""0""#),
    row(48, "LARP_PAGER_SLOT_REST", r#""0""#),
    row(47, "LARP_QUAD_FAINT_HIDE", r#""0""#),
    row(47, "LARP_KEPT_HOLE_CREDIT", r#""0""#),
    row(47, "LARP_DROP_HOLD_MS", r#""0""#),
    row(47, "LARP_TITLE_WINDOW", r#""0""#),
];

pub(super) fn get(name: &str) -> Option<&'static Control> {
    CONTROLS.iter().find(|c| c.option.name == name)
}

// Run copies can only receive these literal choices. No command, variable
// expansion, path expression or script context comes from the catalog.
pub(super) fn allowed(name: &str, value: &str) -> bool {
    let number = |low, high| {
        value.bytes().all(|b| b.is_ascii_digit())
            && value
                .parse::<u32>()
                .is_ok_and(|n| (low..=high).contains(&n))
    };
    match name {
        "LARP_D3D12_BG_MODE" => matches!(value, "default" | "allowed" | "no-work" | "no-profiling"),
        "LARP_STORE_MIN_FREE_GB" => number(0, 1_000_000),
        "LARP_DS_PS5_FEEL" => matches!(value, "auto" | "0" | "1"),
        "LARP_PANEL_KEY" => matches!(
            value,
            "f1" | "f2" | "f3" | "f4" | "f5" | "f6" | "f7" | "f8" | "f9" | "f11" | "f12"
                | "insert" | "home" | "end" | "pageup" | "pagedown" | "pause"
                | "scrolllock" | "printscreen" | "off"
        ),
        "LARP_SWAPCHAIN_BUFFERS" => number(2, 4),
        "LARP_PRESENT_MAX_INFLIGHT" => number(0, 8),
        "LARP_HEAP_PASS_TRACE_MS" => number(0, u32::MAX),
        "LARP_COLD_PSO_AFTER_S" => number(0, u32::MAX),
        "LARP_WINDOW_MODE" => matches!(value, "windowed" | "window" | "borderless" | "borderless-fullscreen" | "borderless_fullscreen" | "fullscreen" | "full-screen" | "exclusive"),
        "LARP_GEOMETRY_CHUNK_MB" => matches!(value, "1" | "2"),
        "LARP_REFLEX_CPU_SLEEP" => matches!(value, "auto" | "always" | "never"),
        "LARP_CS_SPIN_FLOOR" => number(0, 16384),
        "LARP_WARM" => matches!(value, "auto" | "all" | "used" | "0"),
        "LARP_CONTROLS" => matches!(value, "auto" | "mnk" | "pad"),
        "LARP_REFLEX_SLEEP" => matches!(value, "depth" | "0" | "1"),
        "LARP_PAD_VIBRATION" => value.len() <= 3 && number(0, 100),
        "LARP_PAD_POLL_MS" => matches!(value, "2" | "4" | "8"),
        "LARP_PANEL_SENSORS" => matches!(value, "1" | "temp" | "power"),
        "LARP_MENU_SHORTCUT" => matches!(value, "f6" | "f10" | "legacy"),
        "LARP_PAD_FACE" => matches!(value, "ab" | "xy" | "both"),
        "LARP_PAD_TUNE" => {
            let mut parts = value.strip_suffix('s').unwrap_or(value).split('x');
            (0..3).all(|_| {
                parts.next().is_some_and(|s| {
                    s.len() <= 2
                        && s.bytes().all(|b| b.is_ascii_digit())
                        && s.parse::<u8>().is_ok_and(|x| x <= 90)
                })
            }) && parts.next().is_none()
        }
        "LARP_DLSS_RR_PRESET" => matches!(value, "D" | "E" | "F" | "d" | "e" | "f"),
        "LARP_GYRO_AIM" => matches!(value, "gentle" | "normal" | "quick" | "0"),
        "LARP_GAS_RISE_MS" => number(100, 2000),
        "LARP_PANEL_CORNER" => {
            matches!(
                value,
                "top-left" | "top-right" | "right" | "bottom-left" | "bottom-right"
            ) || value.split_once('x').is_some_and(|(x, y)| {
                [x, y].iter().all(|s| {
                    s.bytes().all(|b| b.is_ascii_digit()) && s.parse::<u8>().is_ok_and(|n| n <= 100)
                })
            })
        }
        "LARP_PANEL_COLOR" => matches!(
            value,
            "black"
                | "plum"
                | "graphite"
                | "navy"
                | "petrol"
                | "forest"
                | "wine"
                | "violet"
                | "brown"
                | "midnight"
        ),
        "LARP_PANEL_SCALE" => number(50, 200),
        "LARP_PANEL_OPACITY" => number(0, 100),
        "LARP_PANEL_SECONDS" => matches!(value, "6" | "12" | "30"),
        "LARP_PANEL_ROWS" => matches!(value, "full" | "graph" | "rates"),
        "LARP_ALIAS_OWN" => matches!(value, "auto" | "off" | "26"),
        "LARP_WORKER_STACK_MB" => number(0, 128),
        "LARP_RR_HOLD_FRAMES" => number(0, 60),
        "LARP_DROP_HOLD_MS" | "LARP_RR_GBUFFER_LOG_MS" => number(0, u32::MAX),
        "LARP_CORES" => matches!(value, "split" | "auto" | "fast" | "title" | "free"),
        "LARP_RR_RAW" => matches!(value, "0" | "1" | "arm"),
        "LARP_RR_RAW_TITLE" => matches!(value, "beer" | "hooks" | "full" | "0" | "off"),
        "LARP_RR_RAW_KEEP" => {
            let digits = value
                .strip_prefix("0x")
                .or_else(|| value.strip_prefix("0X"))
                .unwrap_or(value);
            !digits.is_empty()
                && digits.len() <= 3
                && digits.bytes().all(|b| b.is_ascii_hexdigit())
                && !digits.bytes().all(|b| b == b'0')
        }
        "LARP_RR_RAW_GUIDES" => matches!(value, "surfaces" | "off" | "none" | "0" | "false"),
        "LARP_RR_RAW_PROBE" => matches!(value, "off" | "0" | "false" | "sparse" | "1"),
        "LARP_RR_HIT_DISTANCE" => matches!(value, "0" | "1" | "off" | "on" | "false" | "true"),
        "LARP_RR_HIT_SOURCE" => {
            matches!(value, "postspatial" | "prespatial" | "post" | "pre" | "spatial")
        }
        "LARP_RR_HIT_FILTER" => matches!(value, "bilateral3" | "bilateral" | "nearest" | "legacy"),
        "LARP_RR_DENOISER" => matches!(value, "stock" | "light" | "raw"),
        "LARP_RR_RT_BLEND" => {
            matches!(
                value,
                "off" | "default" | "auto" | "stock" | "on" | "strip" | "raw" | "bypass"
            ) || value
                .parse::<f32>()
                .is_ok_and(|n| n.is_finite() && (0.0..=1.0).contains(&n))
        }
        "LARP_RT_ULTRA" => matches!(
            value,
            "off" | "0" | "false" | "stock" | "keep" | "auto" | "crisp" | "max" | "raw" | "rr"
        ),
        "LARP_RT_Q3_PROBES" => matches!(value, "32" | "16" | "8"),
        "LARP_UPSCALER_ROOM_MB" | "LARP_KEPT_FLOOR_MB" => number(0, 8192),
        "LARP_RT_SPARE_SLABS" => number(0, 32),
        "LARP_GATHER_BARRIERS" => matches!(value, "auto" | "on" | "off"),
        "LARP_FED_DIRECT" => matches!(value, "auto" | "under16g" | "all" | "1" | "0" | "off"),
        "LARP_DLSS_REACTIVE" => matches!(value, "off" | "0" | "1" | "on" | "force" | "all"),
        "LARP_TITLE_PRIORITY_MAX" => matches!(value, "0" | "1" | "off" | "none"),
        "LARP_DS_BT_BUFFER_MS" => number(8, 255),
        "LARP_DS_BT_MIN_RATE" => number(0, 1000),
        "LARP_DS_IDLE_MINUTES" => number(0, 240),
        _ => matches!(value, "0" | "1") && get(name).is_some(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Daily, State, Value, diff, optional_run_line, rewrite};
    use super::*;
    use std::collections::BTreeSet;

    const OLD: &str = "# custom\n$env:LARP_HDR = \"1\"\n$logs = Join-Path $here 'logs'\n$p = Start-Process -FilePath $exe\n";
    const SHIPPED: &str = include_str!("../../../../package/play/bin/launch.ps1");

    #[test]
    fn sensor_choices_are_limited_to_supported_readings() {
        for good in ["temp", "power", "1"] {
            assert!(allowed("LARP_PANEL_SENSORS", good));
        }
        for bad in ["", "0", "2", "other", "temperature", "on"] {
            assert!(!allowed("LARP_PANEL_SENSORS", bad));
        }
    }

    #[test]
    fn controller_choices_are_validated_before_writing_a_run_copy() {
        for good in ["2", "4", "8"] {
            assert!(allowed("LARP_PAD_POLL_MS", good));
        }
        for bad in ["", "1", "3", "04", "2.0"] {
            assert!(!allowed("LARP_PAD_POLL_MS", bad));
        }
        for good in ["0", "1", "100", "99"] {
            assert!(allowed("LARP_PAD_VIBRATION", good));
        }
        for bad in ["", "-1", "+3", "101", "0000", "64.2", "75%"] {
            assert!(!allowed("LARP_PAD_VIBRATION", bad));
        }
        for good in ["0x0x0", "90x90x90s", "8x8x4", "01x9x11s"] {
            assert!(allowed("LARP_PAD_TUNE", good));
        }
        for bad in [
            "", "0", "8x8", "1xx1", "1x8x8sx", "8x8x4 ", "8x008x4", "12x91x0", "1x+9x8",
            "8x8x4S", "1x2x3x4", "1x2x3s;", "$env:PATH",
        ] {
            assert!(!allowed("LARP_PAD_TUNE", bad));
        }
        for good in ["ab", "xy", "both"] {
            assert!(allowed("LARP_PAD_FACE", good));
        }
        for bad in ["", "0", "1", "AB", "full", "both ", "ab;"] {
            assert!(!allowed("LARP_PAD_FACE", bad));
        }
    }

    #[test]
    fn adaptive_reflex_wait_survives_a_reload_and_a_layer_rollback() {
        let mut script = Daily::parse(OLD);
        script.layer = 54;
        let name = "LARP_REFLEX_SLEEP";
        assert!(allowed(name, "depth") && allowed(name, "0") && allowed(name, "1"));
        for bad in ["2", "target", "DEPTH", "depth ", "$env:PATH"] {
            assert!(!allowed(name, bad));
        }
        let mut state = State::default();
        assert!(state.set(&script, name, true, Some(r#""depth""#.to_string())));
        let mut reload = State::from_json(&state.to_json());
        let (active, _) = rewrite(&script, &reload);
        assert_eq!(active[2], optional_run_line(name, r#""depth""#));
        script.layer = 53;
        reload.prune(&script);
        assert_eq!(rewrite(&script, &reload).0, script.lines);
        script.layer = 54;
        assert_eq!(rewrite(&script, &reload).0, active);
    }

    #[test]
    fn newer_controls_match_real_packaged_lines_and_versions() {
        let package = Daily::parse(SHIPPED);
        let mut script = Daily::parse(OLD);
        let state = State::default();
        let mut names = BTreeSet::new();
        for control in CONTROLS {
            let s = &control.option;
            assert!(names.insert(s.name));
            let row = package.get(s.name).unwrap();
            assert_eq!(row.lines.len(), 1);
            assert_eq!(row.lines[0].val, s.line_val, "{}", s.name);
            assert!(row.lines[0].off);
            assert!(!s.visible(control.since - 1, false));
            assert!(s.visible(control.since, false));
            assert!(s.visible(0, true));
            script.layer = control.since;
            let mut edit = state.clone();
            assert!(edit.set(&script, s.name, true, None), "{}", s.name);
            let line = optional_run_line(s.name, s.line_val);
            let (out, edits) = rewrite(&script, &edit);
            assert_eq!(edits, [line.clone()]);
            assert_eq!(out[2], line);
            let delta = diff(&script, &edit);
            assert_eq!(delta.len(), 1);
            assert_eq!(delta[0].line, 3);
            assert_eq!(delta[0].after, line);
            let (normal, _) = rewrite(&package, &edit);
            assert_eq!(normal.len(), package.lines.len());
            assert_eq!(
                normal
                    .iter()
                    .filter(|l| l.starts_with(&format!("$env:{} =", s.name)))
                    .count(),
                1
            );
            assert!(edit.set(&script, s.name, false, None));
            assert_eq!(rewrite(&script, &edit).0, script.lines);
        }
        assert_eq!(names.len(), 230);
        assert_eq!(rewrite(&script, &state).0, script.lines);
    }

    #[test]
    fn rollback_suspends_only_missing_newer_settings_and_invalidates_stale_edits() {
        let mut script = Daily::parse(OLD);
        script.layer = 52;
        let mut state = State::default();
        for (key, value) in [
            ("LARP_PANEL_CORNER", "74x31"),
            ("LARP_PANEL_COLOR", "navy"),
            ("LARP_PANEL_ROWS", "graph"),
            ("LARP_GYRO_AIM", "gentle"),
            ("LARP_ALIAS_OWN", "26"),
        ] {
            assert!(state.set(&script, key, true, Some(format!("\"{value}\""))));
        }
        let review = state.review_key(&script);
        let round_trip = rewrite(&script, &state);
        assert_eq!(round_trip.1.len(), 5);
        script.layer = 51;
        state.prune(&script);
        assert!(state.check_review(&script, &review).is_err());
        assert_eq!(
            diff(&script, &state)
                .iter()
                .map(|r| r.name.as_str())
                .collect::<Vec<_>>(),
            ["LARP_ALIAS_OWN"]
        );
        script.layer = 0;
        assert_eq!(rewrite(&script, &state).0, script.lines);
        script.layer = 52;
        assert_eq!(rewrite(&script, &state), round_trip);
        assert_eq!(state.review_key(&script), review);
    }

    #[test]
    fn malformed_custom_controls_cannot_reach_the_run_copy() {
        let mut script = Daily::parse(OLD);
        script.layer = 53;
        let mut state = State::default();
        for (key, value) in [
            ("LARP_GAS_RISE_MS", "99"),
            ("LARP_GAS_RISE_MS", "2001"),
            ("LARP_PANEL_CORNER", "101x0"),
            ("LARP_PANEL_CORNER", "9x-2"),
            ("LARP_PANEL_CORNER", "9x2x2"),
            ("LARP_PANEL_SCALE", "201"),
            ("LARP_PANEL_OPACITY", "-1"),
            ("LARP_GYRO_AIM", "bad"),
            ("LARP_CONTROLS", "$value"),
            ("LARP_ALIAS_OWN", "32"),
            ("LARP_WARM", "1.2"),
            ("LARP_MENU_SHORTCUT", "other"),
            ("LARP_MENU_KEYS", "quick"),
            ("LARP_WORKER_STACK_MB", "129"),
            ("LARP_PANEL_ROWS", "rates\"\n# comment"),
            ("LARP_PANEL_COLOR", "red"),
        ] {
            let val = format!("\"{value}\"");
            assert!(
                !state.set(&script, key, true, Some(val.clone())),
                "{key} {val}"
            );
            state.overrides.insert(key.into(), Value { on: true, val });
        }
        assert_eq!(rewrite(&script, &state).0, script.lines);
        assert!(diff(&script, &state).is_empty());
    }
}
