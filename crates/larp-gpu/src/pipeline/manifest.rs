//! The warm manifest: for each title pipeline made in an earlier run of the
//! same build, the name of its blob on disk (`super::blobs::name`), so that a
//! start after the first passes over a pipeline made only for its blob
//! (`super::make`, `Pending::make`) without translating its shaders or
//! describing its host pipeline (`HostPipeline::new`) to learn that name.
//!
//! From LarpCity (`gamingwithhomie/larpcity`, `pipeline/manifest.rs`, ecbd66e by Dr.Jumbled,
//! with the later fixes of its #3059, #3062, #3772 and #3899; GPL-3.0-or-later), by way of
//! vodka's port (skuza-oss/vodka 8c65543). Adapted to this tree: the translation's identity is
//! the shader cache's own key (`crate::shader_cache::translator_key`), a Blackwell flag is not
//! kept (the blobs' folder names the adapter), and the mode word is read here.
//!
//! A blob's name is a hash of the host description, which follows from the
//! title pipeline's key only for one build of everything between them: the
//! executable (translator, root signatures, the host's description of the
//! state), the translation's settings (the shader cache's key), the
//! shader replacements, the driver, the static samplers' places
//! (`super::samplers`), the host's D3D12 runtime and the environment's
//! switches. The file holds a hash of all of them ([`Parts`]); a file of
//! another identity is never used. A few otherwise independent profiles
//! can be kept side by side (see `slots`). A name
//! with this run's own sampler places is never kept ([`note`]). A pipeline
//! passed over by the manifest still has its blob checked on disk
//! (`super::blobs::on_disk`), so a missing or deleted blob is made as before.
//!
//! The file, `warm-manifest-v1.bin` beside the blobs: [`MAGIC`], the
//! identity (32 bytes), then records of 32 bytes: the title pipeline's key
//! and its blob's name, 16 bytes each (both are 32 hex digits). A torn last
//! record is ignored; of two records of one key the later wins. It is written
//! whole, to a temporary name renamed over it, by whoever saves the list of
//! creations (`super::blobs::save_created`), when something changed.
//!
//! `LARP_WARM_MANIFEST`: unset, empty, `1`, `on`, `true` or `yes` on; `0`, `off`, `false` or `no`
//! off; `verify` makes each pipeline the manifest would pass over anyway and
//! warns of an entry whose name differs. Any other value warns and is on. Off
//! with the blobs off (`LARP_PIPELINE_BLOBS=0`) or kept in process.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock, RwLock};

mod slots;

const FILE: &str = "warm-manifest-v1.bin";
const MAGIC: &[u8; 8] = b"VICMAN01";
/// The first of the identity's parts: a change of the format or of what a
/// name follows from changes it.
const VERSION: &[u8] = b"warm-manifest-v1";
const IDENTITY: usize = 32;
const HEADER: usize = MAGIC.len() + IDENTITY;
const RECORD: usize = 32;
/// [`load`]'s word for a manifest of another identity.
const STALE: &str = "another build's, replaced at the next save";

/// Variables of these names change nothing a blob's name follows from:
/// runtime knobs, logging, stall and crash diagnostics, and this switch
/// itself.
const RUNTIME_ONLY: &[&str] = &[
    "LARP_PAD_MIXER_GUARD",
    "LARP_DS_BT_HAPTICS",
    // Only the CPU bookkeeping for pending releases changes.
    "LARP_RETIRE_GROUPS",
    // Constant-view reads and raw-view lengths only; no pipeline description follows.
    "LARP_PROMOTED_CBV_BOUNDS",
    "LARP_FG_REPORT",
    "LARP_FPS_MONITOR",
    "LARP_F9_GUIDE",
    // Background VRAM counter polling logs only; no pipeline description follows.
    "LARP_GPU_COUNTERS",
    // Which entries to queue. Pipeline descriptions are unchanged.
    "LARP_WARM",
    "LARP_XMA_BLOCK_COPY",
    // Only changes which manifest file holds the unchanged identity.
    "LARP_WARM_PROFILES",
    // Direct presentation scheduling never changes a pipeline or shader.
    "LARP_NGX_PACING",
    // MiniXS 8b03945 (Hunt 1 fixes): runtime only.
    "LARP_RT_SHOWN_SAFE",
    // MiniXS 8b03945: runtime only.
    "LARP_LOOKED",
    // MiniXS 8b03945 (larpcity 2252): runtime only.
    "LARP_PICKS_BUCKETS",
    // Per-frame heap pass scheduling and copy memo (Tequila v0.5.1): host
    // bookkeeping only, no pipeline or shader description follows.
    "LARP_HEAP_PASS_PARALLEL",
    "LARP_HEAP_PASS_TRACE_MS",
    // Inline prelude copy routing (Shiraz c46f6082 + a4654b77): runtime only.
    "LARP_PRELUDE_COPIES",
    "LARP_PRELUDE_BULK",
    "LARP_COPY_MEMO",
    // MiniXS 2b6a2ae: runtime only.
    "LARP_RT_DEFER_UNMAP",
    // MiniXS 5cdc5e8 residency tiers: runtime only.
    "LARP_RESIDENCY_PRIORITY",
    "LARP_RESIDENCY_ALIAS_POOL",
    // Of the vodka 12-12 ports: runtime knobs and diagnostics, none reaches a pipeline's description.
    "LARP_FENCE_NO_INIT",
    // Present buffer count and in-flight limit: runtime scheduling only.
    "LARP_SWAPCHAIN_BUFFERS",
    "LARP_PRESENT_MAX_INFLIGHT",
    // Forcing Streamline startup when DLSS frame generation is not requested:
    // startup selection only.
    "LARP_SL_PRELOAD",
    "LARP_TEX_BLOCK_STREAMING",
    "LARP_TEX_BLOCK_MB",
    "LARP_UPLOAD_ARENA_SHARED",
    "LARP_UPLOAD_ARENA_AHEAD",
    "LARP_ALIAS_FLOAT_SPLIT",
    // Alias-pool own-format isolation and its VRAM headroom gate
    // (LARP_ALIAS_OWN, LARP_ALIAS_HEADROOM): host-copy heap placement only;
    // no pipeline description follows from them.
    "LARP_ALIAS_OWN",
    "LARP_ALIAS_HEADROOM",
    // Synchronization and temporary storage affect no pipeline descriptor.
    "LARP_FENCE_TARGET",
    "LARP_URGENT_READS",
    "LARP_STREAMED_RANGES",
    "LARP_UPLOAD_CURSOR",
    "LARP_SHADOW_EDGES",
    "LARP_WC_CHARGES",
    "LARP_HISTORY_BOM",
    "LARP_F10_SETTLE",
    "LARP_MAP_KEYS",
    "LARP_PANEL_SECONDS",
    "LARP_F10_ORDER",
    "LARP_DS_RELEASE_RETRY",
    "LARP_PANEL_PACING",
    "LARP_PANEL_SENSORS",
    "LARP_MENU_SHORTCUT",
    "LARP_SHORT_SPIN",
    // VODKA v0.9.0-rc.4 frame pacing: wait policy, adaptive flip controller
    // and native VSync divisor hold change timing only; no pipeline
    // description follows.
    "LARP_FRAME_PACING",
    "LARP_FRAME_WAITABLE_TIMER",
    "LARP_VSYNC",
    "LARP_DS_NOTCH",
    "LARP_SAMPLER_FILL",
    "LARP_WHEEL_RELEASE",
    "LARP_PAD_POLL_MS",
    "LARP_WARM_SESSION",
    "LARP_WINDOW_REPORT",
    "LARP_KEY_PROMPTS",
    // Only changes the search for the same shared heap offsets.
    "LARP_ALIAS_SWEEP",
    "LARP_SCALE_NAMES",
    "LARP_PRESENT_GAPS",
    "LARP_CRASH_RECORD",
    "LARP_NGX_HANDOFF",
    "LARP_NGX_OVERLAP",
    // CPU wait policy and its thresholds cannot alter pipeline descriptors.
    "LARP_REFLEX_SLEEP",
    "LARP_REFLEX_SLEEP_DEPTH",
    "LARP_REFLEX_SLEEP_TARGET_MS",
    "LARP_HITCH_MS",
    "LARP_MIPS_READ_POOL",
    "LARP_TEXTURE_ALLOC_INFO_CACHE",
    "LARP_TEXHEAP_FAST_SEARCH",
    "LARP_TEXHEAP_RETRY",
    "LARP_DESCRIPTOR_HEAP_RETRY",
    "LARP_ASYNC_RESIDENT",
    "LARP_GPU_DETILE",
    "LARP_PRELOAD",
    "LARP_KEEP_GRAPHICS_PIPELINES",
    "LARP_KEEP_DRAWN_PIPELINES",
    "LARP_KEEP_WORLD_LOAD",
    "LARP_QUAD_PREWARM",
    "LARP_QUAD_VARIANT_WAIT",
    "LARP_PIPELINE_WAIT_MS",
    "LARP_PIPELINE_HOLD_PRIORITY",
    "LARP_PIPELINE_BLOBS_MEMORY_MB",
    "LARP_WORKER_STACK_MB",
    "LARP_LOG",
    "LARP_CARD_TIMES",
    "LARP_TRACY_FINE",
    "LARP_TRACY_WAIT",
    "LARP_WARM_MANIFEST",
    "LARP_STALL_S",
    "LARP_STACKS",
    "LARP_STACKS_AT_KILL",
    "LARP_TITLE_WATCHDOG",
    // Of this tree: how many workers, when they wait, and what is shown, none of which a blob's
    // name follows from.
    "LARP_PIPELINE_WORKERS",
    "LARP_COMMIT_THROTTLE",
    "LARP_RAM_GUARD",
    "LARP_HIDE_PIPELINE_BANNER",
    "LARP_KEPT_MIPS_MB",
    // Of the larp-rtx ports: barrier scoping, no part of a pipeline's description.
    "LARP_TARGETED_BARRIERS",
    "LARP_WINDOW_CLEAR_OF_TAKEN",
    // Of the k11a ports: when a stuck wait ends, and how the title's file opens are cached; no part of a
    // pipeline's description.
    "LARP_PIPELINE_STUCK_S",
    "LARP_FILES_BUFFERED",
    // Of the k12 ports: thread placement, read-ahead, a copy pass's batching, a queue wait and a freshness
    // window; no part of a pipeline's description.
    "LARP_BG_ECORES",
    "LARP_DSTORAGE_PREFETCH",
    "LARP_RT_BATCH_COPIES",
    "LARP_LIST_WAIT_HIGHEST",
    "LARP_RR_FRESH_FRAMES",
    // The title's limit on the camera's turn between frames (`hooks`
    // `turn_limit`, `LARP_FAST_TURN_MV`): a patch of the title's camera code,
    // read before it runs; no pipeline's description or translation follows
    // from it.
    "LARP_FAST_TURN_MV",
    // Preparing the startup executable in place (LARP_STARTUP_EXEC_IN_PLACE,
    // larpcity PR #6868): same patched bytes either way, no pipeline description
    // follows from it.
    "LARP_STARTUP_EXEC_IN_PLACE",
    // The 8 GB stream-pool headroom and the kept-drop split
    // (LARP_STREAM_8GB_HEADROOM, larpcity PR #6865): the title's pool
    // budget and log counters only; no pipeline's description follows
    // from it.
    "LARP_STREAM_8GB_HEADROOM",
    // Unused staging slots returned when a recording thread exits
    // (LARP_STAGE_SLOT_RECLAIM, larpcity PR #6885): descriptor-slot
    // bookkeeping only; no pipeline's description follows from it.
    "LARP_STAGE_SLOT_RECLAIM",
    // Ray tracing update revalidation (LARP_RT_UPDATE_REVALIDATE, larpcity PR #6887):
    // build-record bookkeeping only; no pipeline description follows from it.
    "LARP_RT_UPDATE_REVALIDATE",
    // Reusing decoded RT input pages (LARP_RT_DECODE_POOL, larpcity #340): transient
    // buffer pooling only; no pipeline description follows from it.
    "LARP_RT_DECODE_POOL",
    // DXGI non-local memory pressure (LARP_CARD_NONLOCAL_PRESSURE, larpcity PR #6911):
    // placement and log bookkeeping only; no pipeline description follows from it.
    "LARP_CARD_NONLOCAL_PRESSURE",
    // Late partial MEM_COMMIT on placeholder ranges
    // (LARP_XMEM_LATE_COMMIT, larpcity PR #6901): host memory commit
    // bookkeeping only; no pipeline's description follows from it.
    "LARP_XMEM_LATE_COMMIT",
    // Stale ray tracing table release between builds
    // (LARP_RT_TABLE_RELEASE, VODKA PR #2892): instance-table cache
    // bookkeeping only; no pipeline's description follows from it.
    "LARP_RT_TABLE_RELEASE",
    // Free-range prefix skipping for ray tracing allocations
    // (LARP_RT_SKIP_SMALL_RUNS, VODKA PR #2954): allocator bookkeeping
    // only; no pipeline's description follows from it.
    "LARP_RT_SKIP_SMALL_RUNS",
    // Descriptor heap range snapshots reused per thread under a
    // generation (LARP_DESC_SNAPSHOT_RELEASE, VODKA PR #2886): heap
    // registry bookkeeping only; no pipeline's description follows
    // from it.
    "LARP_DESC_SNAPSHOT_RELEASE",
    // Empty ended staging sets given back at once instead of queueing
    // behind a live list (LARP_STAGE_EMPTY_SET_FAST, VODKA PR #2855):
    // descriptor-slot bookkeeping only; no pipeline description follows
    // from it.
    "LARP_STAGE_EMPTY_SET_FAST",
    // Creations already on disk skip their record copy in the save queue
    // (LARP_CREATED_RECORD_SKIP, VODKA PR #2874): what is written, its
    // keys and formats are unchanged; no pipeline description follows
    // from it.
    "LARP_CREATED_RECORD_SKIP",
    // follows from it.
    "LARP_DSP_AVX2",
    // AVX2 non-temporal safecopy stores (LARP_SAFECOPY_NT, VODKA PR #2869):
    // copy bookkeeping only; no pipeline description follows from it.
    "LARP_SAFECOPY_NT",
    // Idle key-poll gate (LARP_IDLE_KEY_POLL, VODKA PR #2871): read only by
    // the input module; no pipeline description follows from it.
    "LARP_IDLE_KEY_POLL",
    // Input compatibility (LARP_MNK_TOLERANT, VODKA e9debac0): startup
    // parsing only; no pipeline description follows from it.
    "LARP_MNK_TOLERANT",
    // Full-detail reflections (LARP_FULL_REFLECTIONS, VODKA 951d0324): writes
    // the title's quality table in memory at start; no pipeline description follows.
    "LARP_FULL_REFLECTIONS",
    // The title's second LOD bias (LARP_SAMPLER_UPSCALER_BIAS, VIvidia /
    // VODKA texture sharpness; opt-in off by default): dynamic sampler
    // descriptor bookkeeping only; no pipeline description follows from it.
    "LARP_SAMPLER_UPSCALER_BIAS",
    // RR InColor NaN/Inf/65000 sanitization (LARP_RR_SANITIZE_COLOR, LMB v0.8.1):
    // pre-NGX compute clamp only; no pipeline description follows from it.
    "LARP_RR_SANITIZE_COLOR",
    // RR reactive/transparency/firefly mask combine (LARP_DLSS_RR_MASK, LMB v0.8.1):
    // pre-NGX mask binding only; no pipeline description follows from it.
    "LARP_DLSS_RR_MASK",
    // RR 32-phase jitter floor (LARP_DLSS_JITTER_32, LMB v0.8.1):
    // upscaler jitter phase count only; no pipeline description follows from it.
    "LARP_DLSS_JITTER_32",
    // RR camera handedness A/B (LARP_RR_CAMERA_RH, LMB v0.8.1): NGX parameter
    // math only; no pipeline description follows from it.
    "LARP_RR_CAMERA_RH",
    // RR guide decode output ring (LARP_RR_DECODE_RING, LMB v0.8.1): resource
    // retention only; no pipeline description follows from it.
    "LARP_RR_DECODE_RING",
    // Streaming card-memory pressure state (LARP_VRAM_PRESSURE, LMB v0.8.1):
    // title quality-table detail selection only; no pipeline description follows.
    "LARP_VRAM_PRESSURE",
    // Lock-free watch fast path (LARP_WATCH_LOCKFREE, VODKA PR #2867):
    // spans bookkeeping only; no pipeline description follows from it.
    "LARP_WATCH_LOCKFREE",
    // Completed frame generation inputs released after switching off
    // (LARP_FG_OFF_CLEANUP, VODKA PR #2918): input-copy bookkeeping only;
    // no pipeline description follows from it.
    "LARP_FG_OFF_CLEANUP",
    // Halved bulk-compile throttle thresholds on <=16 GiB hosts
    // (LARP_BULK_16G, VODKA PR #2915): when extra workers pause only;
    // no pipeline description follows from it.
    "LARP_BULK_16G",
    // Oversized zlib output proved past the destination before it is
    // reported (LARP_ZLIB_OVERFLOW_PROVE, VODKA PR #2947): failure
    // diagnosis in DirectStorage only; no pipeline description follows.
    "LARP_ZLIB_OVERFLOW_PROVE",
    // Feeding the title watchdog while no frame has begun for a few
    // seconds (LARP_WATCHDOG_FEED_IDLE, VODKA PR #2983): watchdog
    // heartbeat bookkeeping only; no pipeline description follows from it.
    "LARP_WATCHDOG_FEED_IDLE",
    // Reusing identical live graphics states during pipeline creation
    // (LARP_LIVE_STATE_REUSE, VODKA PR #2946): state bookkeeping only;
    // no pipeline description follows from it.
    "LARP_LIVE_STATE_REUSE",
    // Compact pending pipeline records (LARP_PENDING_PIPELINE_BOX,
    // VODKA PR #2976): made-slot storage only; no pipeline description
    // follows from it.
    "LARP_PENDING_PIPELINE_BOX",
    // Queued decoded blocks of a closed DirectStorage file are shed
    // (LARP_DSTORAGE_CLOSE_RELEASE, VODKA PR #2967): memory bookkeeping
    // in DirectStorage only; no pipeline description follows from it.
    "LARP_DSTORAGE_CLOSE_RELEASE",
    // A zero DXGI budget is treated as no card figures for pressure, room
    // and growth (LARP_CARDMEM_ZERO_BUDGET, VODKA 19c68e65 / funk-larp
    // 72572227): memory bookkeeping only; no pipeline description follows.
    "LARP_CARDMEM_ZERO_BUDGET",
    // Readback uploads take their bytes and hash as one seqlock snapshot
    // (LARP_READBACK_UPLOAD_SNAPSHOT, funk-larp 6db1130d): copyback
    // bookkeeping only; no pipeline description follows from it.
    "LARP_READBACK_UPLOAD_SNAPSHOT",
    // DualSense rumble/haptics flag byte changes only with motors or on
    // release (LARP_DS_HAPTICS_FLAGS, larpcity #3116 / funk-larp 50bc6834):
    // input report bookkeeping only; no pipeline description follows.
    "LARP_DS_HAPTICS_FLAGS",
    // The PS5 feel patches haptics gain, engine haptics settings and shake
    // motor levels (LARP_DS_PS5_FEEL, larp-more-better v0.8.1): input/haptics
    // runtime only; no pipeline description follows.
    "LARP_DS_PS5_FEEL",
    // Faint quad-mask fades are hidden with empty scissors while their mask
    // variant is made (LARP_QUAD_FAINT_HIDE, Tequila 0.4.2): draw scissors
    // only; no pipeline description follows.
    "LARP_QUAD_FAINT_HIDE",
    // Kept mip textures do not credit texheap holes as free VRAM below 16 GiB
    // cards (LARP_KEPT_HOLE_CREDIT, larp-more-better v0.7.0 / Tequila 0.4.0):
    // memory bookkeeping only; no pipeline description follows.
    "LARP_KEPT_HOLE_CREDIT",
    // A mip slot's drop waits after a raise of it (LARP_DROP_HOLD_MS, ryuki-v1
    // v1.3.2): mip streaming request timing only; no pipeline description follows.
    "LARP_DROP_HOLD_MS",
    // The swap chain prefers the title's own window over other windows of the
    // process (LARP_TITLE_WINDOW, VODKA #3996 via J-BOX v1.6.0): window choice
    // only; no pipeline description follows.
    "LARP_TITLE_WINDOW",
    // Released shared pager slots with a pending storage write stay out of
    // reuse until it settles (LARP_PAGER_SLOT_REST, VODKA PR #4232 via J-BOX
    // v1.6.0): allocator bookkeeping only; no pipeline description follows.
    "LARP_PAGER_SLOT_REST",
    // SDR UI plane over an HDR10 PQ back buffer weights its PQ output by the
    // plane's alpha (LARP_HDR_UI_PREMULT, larpcity #240): the layer's own
    // runtime-compiled plane shader changes; no pipeline description follows.
    "LARP_HDR_UI_PREMULT",
    // A complete 2D read may extend a change to the full mip chain
    // (LARP_MIPS_COMPLETE_REPAIR, VODKA PR #4020): streaming bookkeeping
    // only; no pipeline description follows.
    "LARP_MIPS_COMPLETE_REPAIR",
    // Level 0 of a CPU-readable read is detiled once into the CPU image and
    // copied into the upload footprint (LARP_MIPS_CPU_DETILE_ONCE, funk-larp
    // f6b054d): streaming bookkeeping only; no pipeline description follows.
    "LARP_MIPS_CPU_DETILE_ONCE",
    // Watch write notifications move after the write completes
    // (LARP_WATCH_AFTER_WRITE, larpcity #207): ordering of our own memory
    // notifications only; no pipeline description follows.
    "LARP_WATCH_AFTER_WRITE",
    // Piece creation overlap scans follow diagnostics unless overridden
    // (LARP_PIECES_OVERLAP_REPORT, larpcity #320): diagnostics bookkeeping
    // only; no pipeline description follows.
    "LARP_PIECES_OVERLAP_REPORT",
    // Planning budget fit to card headroom, and its cap in MiB
    // (LARP_BUDGET_FIT, LARP_BUDGET_FIT_CAP_MB, VODKA PR #4269): memory
    // planning only; no pipeline description follows.
    "LARP_BUDGET_FIT",
    "LARP_BUDGET_FIT_CAP_MB",
    // Normalized texture layouts cached in bounded shards
    // (LARP_LAYOUT_CACHE, VODKA a389ba2b / PengVIn): layout sizing cache
    // only; no pipeline description follows.
    "LARP_LAYOUT_CACHE",
    // Card-copy slab low-stock classification fixed (LARP_COPY_SLABS_LATE_FIX,
    // Causeway): telemetry only; no pipeline description follows.
    "LARP_COPY_SLABS_LATE_FIX",
    // A transient smaller G-buffer bind falls back to a short history of
    // usable guides, and its log is rate-limited (LARP_RR_KEEP_USABLE_GBUFFER,
    // LARP_RR_GBUFFER_LOG_MS, Causeway): guide selection/logging only.
    "LARP_RR_KEEP_USABLE_GBUFFER",
    "LARP_RR_GBUFFER_LOG_MS",
    // INFO card-memory account every 30 s and on passing the budget
    // (LARP_CARDMEM_REPORT, Causeway): logging only.
    "LARP_CARDMEM_REPORT",
    // A hitch whose every slot is under 5 ms is marked unattributed
    // (LARP_HITCH_UNATTRIBUTED, Causeway): logging only.
    "LARP_HITCH_UNATTRIBUTED",
    // Streamline frame tokens cached by frame index (LARP_SL_TOKEN_CACHE,
    // VODKA PR #3905): Streamline call bookkeeping only.
    "LARP_SL_TOKEN_CACHE",
    // A short Ray Reconstruction guide miss holds the last RR picture
    // (LARP_RR_HOLD_FRAMES, VODKA PR #4202): dispatch skipping only.
    "LARP_RR_HOLD_FRAMES",
    // UI planes larger than the output are area-filtered (LARP_UI_AREA_FILTER,
    // VODKA PR #4290): the layer's own runtime-compiled plane shader changes;
    // no pipeline description follows.
    "LARP_UI_AREA_FILTER",
    // A silent one-frame-a-present DLSS-G stall is retried after 90 presents
    // (LARP_SL_STALL_RESTART, larpcity #124): frame-generation recovery only.
    "LARP_SL_STALL_RESTART",
    "LARP_SL_FRESH_OPTIONS",
    "LARP_PRESSURE_RELIEF",
    "LARP_PAGING_SHED",
    "LARP_PAD_TUNE",
    "LARP_PAD_FACE",
    "LARP_PAD_VIBRATION",
    "LARP_DPAD_KEYS",
    "LARP_TRIGGER_KEYS",
    "LARP_GAS_RISE_MS",
    "LARP_DESCRIPTOR_FAST",
    "LARP_BUFFER_GUARD",
    "LARP_LIVE_MOUSE",
    "LARP_KEYBOARD",
    "LARP_BUILTIN_BINDINGS",
    "LARP_MENU",
    "LARP_MENU_COAST",
    "LARP_OVERLAY_DIRECT",
    "LARP_OVERLAY_FIT",
    "LARP_PROXY_REPORT",
    "LARP_MENU_KEYS",
    "LARP_MENU_PAD",
    "LARP_PERF_PAD",
    "LARP_PAD_LOST_NOTICE",
    "LARP_CARD_COPY_INDEX",
    "LARP_DLSS_RR_PRESET",
    "LARP_GYRO_AIM",
    "LARP_PANEL_ROWS",
    "LARP_NS_XML",
    "LARP_NS_LIVE",
    // A 1450 file read splits above 64 KiB and backs off bounded
    // (LARP_DSTORAGE_SPLIT_RETRY, larpcity #255): HLE read path only.
    "LARP_DSTORAGE_SPLIT_RETRY",
    // A plain file read into a mip buffer reads straight into it
    // (LARP_DSTORAGE_DIRECT_MIP, LMB #219 / VODKA 7971c019 via funk-larp
    // 269de6f): HLE read path only.
    "LARP_DSTORAGE_DIRECT_MIP",
    // The driver's shader cache is warmed at loading end (LARP_DRIVER_CACHE_WARM,
    // clancy-larp 36fe69f; bounded startup hold with the indirect clamp, vodka
    // 0a38d9b1): a probe pipeline of our own and the indirect-draw clamp; no
    // title pipeline description follows.
    "LARP_DRIVER_CACHE_WARM",
    // The driver cache trim on physical RAM pressure onset (Tequila 0.5.0
    // 049a896, adapted): background working-set maintenance only; no
    // pipeline description follows.
    "LARP_DRIVER_CACHE_PRESSURE_TRIM",
    // An already-enlarged NVIDIA shader-heap profile value is preserved
    // (LARP_NVPROFILE_PRESERVE_HEAP, VIctory-MA b3816bd1): driver profile only.
    "LARP_NVPROFILE_PRESERVE_HEAP",
    // Draw memos key on buffer changes alone (LARP_BUFFER_SEQ_ISOLATE,
    // Tequila 0.3.0): CPU cache bookkeeping only; no pipeline description
    // follows from it.
    "LARP_BUFFER_SEQ_ISOLATE",
    // Redundant input assembler buffer sets are skipped (LARP_IA_DEDUP,
    // Tequila 0.3.0): recording bookkeeping only; no pipeline description
    // follows from it.
    "LARP_IA_DEDUP",
    // Where some render targets' memory comes from (crate::placedrt): a
    // texture is made with the same description either way.
    "LARP_PLACED_RT",
    // A freshly made Ray Reconstruction feature resets its history on its
    // first evaluation (LARP_RR_FEATURE_RESET, Vertex 3.1.2 G3): runtime
    // dispatch argument only; no pipeline description follows.
    "LARP_RR_FEATURE_RESET",
    // Invalid RT instance transforms become identity with no BLAS
    // (LARP_RT_INSTANCE_SANITIZE, VIvidia 3.0.0): internal runtime pass text
    // only; no title pipeline description follows.
    "LARP_RT_INSTANCE_SANITIZE",
    // NGX feature teardown runs on a worker and replaced features retire
    // past in-flight lists (LARP_NGX_RELEASE_ASYNC, VIctory-MA b3816bd1):
    // teardown scheduling only; no pipeline description follows.
    "LARP_NGX_RELEASE_ASYNC",
    // Ultrawide/UI-plane switches change layout, tagging and the layer's
    // runtime plane shader, not title pipeline descriptions (larpcity #6610
    // pattern, GPL-3.0-or-later): toggling them keeps the warm manifest.
    "LARP_ULTRAWIDE_HUD",
    "LARP_MENU_SIDES",
    "LARP_SL_PICTURE_EXTENT",
    "LARP_FW_UI_PLANE",
    "LARP_LEGACY_UI",
    // Weather/rain fix patches title memory only; they do not change a
    // pipeline description, so toggling them keeps the warm manifest.
    "LARP_RAIN_FIX",
    "LARP_WEATHER_FIX",
    "LARP_RAIN_ATMOSPHERE_SYNC",
    // Alias-pool activation waits (LARP_ALIAS_SYNC, Shiraz b253bd51):
    // enhanced-barrier sync scopes only; no pipeline description follows.
    "LARP_ALIAS_SYNC",
    // Reset frames show the title's own picture (LARP_FG_RESET_KEPT,
    // clancy-larp 553853386 via Shiraz c1f0512): present-time choice only;
    // no pipeline description follows.
    "LARP_FG_RESET_KEPT",
    // Small stream category budgets are kept when the pool budget is
    // lowered (LARP_PAGER_SMALL_BUDGETS, larpcity 6d2d5b59): pager budget
    // arithmetic only; no pipeline description follows.
    "LARP_PAGER_SMALL_BUDGETS",
    // MVFG history motion is scaled to the current render grid
    // (LARP_MVFG_GRID_SCALE, larpcity 7a1e0643): shader constants only;
    // no pipeline description follows.
    "LARP_MVFG_GRID_SCALE",
    // Upscaler and render-scale changes are kept for the next start
    // (LARP_DEFER_UPSCALER_RESET, VODKA PR #4582): when a setting takes
    // effect only; no pipeline description follows.
    "LARP_DEFER_UPSCALER_RESET",
    // Superseded alias-pool host copies kept only by stale mirrored slots
    // are let go after a reset (LARP_ALIAS_LET_GO): descriptor and heap
    // lifetime only; no pipeline description follows.
    "LARP_ALIAS_LET_GO",
    // Reflex simulation end moves to the first heap flip, with tick return
    // the fallback (LARP_REFLEX_FIRST_FLIP, VODKA 3b363637 / larp-more-better
    // v0.8.0): timing markers only; no pipeline description follows.
    "LARP_REFLEX_FIRST_FLIP",
    // Stale XMem reservation entries are pruned on reuse and successful
    // release (LARP_XMEM_STALE_RESERVATIONS, VODKA 3d4510e6): host memory
    // bookkeeping only; no pipeline description follows.
    "LARP_XMEM_STALE_RESERVATIONS",
    // Contended descriptor record reads give preempted writers brief yields
    // before the 1 ms sleep (LARP_DESC_READ_YIELD, VODKA 7a812223):
    // scheduling only; no pipeline description follows.
    "LARP_DESC_READ_YIELD",
    // Compute-queue write layouts count as written for host queue ordering
    // (LARP_BARRIER_COMPUTE_WRITES, Legend e3ea0d4c): barrier bookkeeping
    // only; no pipeline description follows.
    "LARP_BARRIER_COMPUTE_WRITES",
    // Reflex pre-tick sleeps are given up after five long ones in a row until
    // the mode or frame generation changes (LARP_REFLEX_SLEEP_GUARD, Legend
    // 94d6d58b..37df2b61): sleep scheduling only; no pipeline description.
    "LARP_REFLEX_SLEEP_GUARD",
    // A build with too little title scratch takes the layer's scratch buffer
    // (LARP_RT_SHORT_SCRATCH, Legend 0fe08e19): build scratch selection only;
    // no pipeline description follows.
    "LARP_RT_SHORT_SCRATCH",
    // Shiraz 2.7 (VODKA 0.9.0-rc.4): the driver's background work after pipelines are made.
    "LARP_D3D12_BG_MODE",
    // Shiraz 2.6/2.7: HLE runtime knobs, none reaches a pipeline description.
    "LARP_SAVE_RETRY",
    "LARP_STORE_MIN_FREE_GB",
    "LARP_LOW_RAM_GUARD",
    // Texture read-backs honor destination coordinates and source box/mip
    // extents, landing only copied rows (LARP_READBACK_BOX, Tequila 0.5.2
    // 702ab48 / 4c2fc50): copyback bookkeeping only; no pipeline description
    // follows.
    "LARP_READBACK_BOX",
    // Cached texture shapes are bounded and evicted footprints release
    // outside the lock (LARP_TEX_SHAPE_CACHE, Tequila 0.5.2 0f20cf2): layout
    // cache bookkeeping only; no pipeline description follows.
    "LARP_TEX_SHAPE_CACHE",
    // Decode-buffer allocation reclaim only changes failure-path retry; no
    // pipeline description follows from it.
    "LARP_DSTORAGE_INFLATE_RECLAIM",
    // Hair colour-table uploads are snapshotted at recording
    // (LARP_HAIR_TABLES, VODKA 31c12b6f / 2d2073ba): recording/copy
    // bookkeeping only; no pipeline description follows.
    "LARP_HAIR_TABLES",
    // Unaligned fed frame-heap CBVs copy from the fed card buffer
    // (LARP_FED_CBV_SNAPSHOT, VODKA c29e1426 / 85f93228): copy bookkeeping
    // only; no pipeline description follows.
    "LARP_FED_CBV_SNAPSHOT",
    // Tequila v0.5.x cold PSO eviction (f1b0334, 1ba5369): when a cold host
    // pipeline is let go and made again from its blob; runtime only.
    "LARP_COLD_PSO_EVICT",
    "LARP_COLD_PSO_AFTER_S",
    // Tequila v0.5.x DirectStorage I/O priority (ae01ee1, 1ba5369): which
    // reopened reader handle a request uses; no pipeline description follows.
    "LARP_DSTORAGE_LOW_IO_PRIO",
    "LARP_DSTORAGE_MIP_NORMAL_PRIO",
    // Long-frame submission detail diagnostics (LARP_LOG_HITCH_DETAIL,
    // VODKA f7c3f471): logging only; no pipeline description follows.
    "LARP_LOG_HITCH_DETAIL",
    // DLSS-G F9 accounting only counts generated frames after an accepted
    // Present (LARP_FG_F9_ACCEPTED_PRESENT, VODKA 5808e5b9): panel
    // bookkeeping only; no pipeline description follows.
    "LARP_FG_F9_ACCEPTED_PRESENT",
    // Zero-padding short card constant-buffer copies to their 256-byte
    // aligned slot (LARP_CARD_CBV_ZERO_PAD, VODKA fed3bf99): copy
    // bookkeeping only; no pipeline description follows.
    "LARP_CARD_CBV_ZERO_PAD",
    // Streamed geometry's buffers get their card memory in chunks of 1 or 2
    // MB instead of 4 (LARP_GEOMETRY_CHUNK_MB, clancy-larp v1.11.0 0e62956):
    // where resources lie in card memory, not how a pipeline is described.
    "LARP_GEOMETRY_CHUNK_MB",
    // The F10 display-mode row and its switch (LARP_DISPLAY_MODE_ROW), the
    // window mode variable it reads (LARP_WINDOW_MODE) and the shader cache's
    // optional checksummed fast write (LARP_SHADER_CACHE_FAST_WRITE): host
    // settings and cache durability only; no pipeline description follows.
    "LARP_DISPLAY_MODE_ROW",
    "LARP_WINDOW_MODE",
    "LARP_SHADER_CACHE_FAST_WRITE",
    // Tequila v0.5.x CPU/Reflex/placement, idle targets and first-draw
    // contention ports: timing, placement, lock ordering and resource
    // lifetime only; none changes a pipeline description.
    "LARP_REFLEX_CPU_SLEEP",
    "LARP_CORES",
    "LARP_CS_SPIN_FLOOR",
    "LARP_SHARPEN_IDLE_TRIM",
    "LARP_WARP_IDLE_TRIM",
    "LARP_RR_IDLE_GUIDES",
    "LARP_CREATED_HINTS_SPLIT",
    "LARP_PIPELINE_LOOKUP_FAST",
    "LARP_RESIDENCY_FAST_SETTLE",
    // Layer v70 runtime-only switches (LMB v0.8.1 ports): buffer lookup, ReBAR slab
    // placement, cold shader-cache working-set trim, CAS sharpener default, Windows HDR
    // auto-toggle, and DLSS SR reactive mask / RR preset alias; none alters shader blobs.
    "LARP_BUFFER_RADIX",
    "LARP_FED_DIRECT",
    "LARP_REBAR_UPLOADED",
    "LARP_RAM_TRIM",
    "LARP_CAS_SHARPEN",
    "LARP_HDR_AUTO",
    "LARP_DLSS_REACTIVE",
    "LARP_RR_PRESET",
];
/// Nor do the launchers' input mapping and button prompts, the mouse and driving knobs with
/// them (read only by the input module and the window, none reaches a pipeline's description:
/// switching launcher between keyboard and mouse and a pad used to throw the manifest away),
/// the key press strength, the CPU reverb's bypass and the recording thread count.
/// `LARP_WARM_MANIFEST_INPUTS` (on unless `0` or `off`); off leaves them in the identity as
/// before.
const RUNTIME_ONLY_INPUT: [&str; 10] = [
    "LARP_CONTROLS",
    "LARP_PROMPTS",
    "LARP_MOUSE_CAMERA",
    // Steadier direct mouse camera and its raw-thread name (larpcity PR
    // #6923): read only by the mouse look; no pipeline follows from either.
    "LARP_MOUSE_CAMERA_STEADY",
    "LARP_MOUSE_RAW_THREAD",
    "LARP_KEYBOARD_DRIVING",
    "LARP_KEY_STRENGTH",
    "LARP_VEHICLE_AUTO_CENTER",
    "LARP_DSP_REVERB",
    "LARP_SUBRENDER_WORKERS",
];

/// Nor does `LARP_ALIAS_SHARE`: alias-pool sharing selects the resources' backing memory, not a
/// pipeline's description (larpcity 47cffcc3, mihalij, GPL-3.0), so trying it on and off kept no
/// manifest before. `LARP_WARM_MANIFEST_ALIAS` (on unless `0` or `off`); off leaves it in the
/// identity as before.
const RUNTIME_ONLY_ALIAS: [&str; 1] = ["LARP_ALIAS_SHARE"];

/// Nor do `LARP_FG_MIDFRAME` (where a generated picture is inserted: present timing only),
/// `LARP_SHADER_SAVE` (shader dump output only) (larpcity 22e84b85 Yahia Kemari and 485281ae
/// mihalij, GPL-3.0), and `LARP_MFG_BUILTIN` (built-in MFG unlocker rollback switch: frame
/// generation's offered maximum only; no pipeline description follows)
/// (larp-more-better v0.8.1). `LARP_WARM_MANIFEST_KNOBS` (on unless `0` or `off`); off leaves
/// them in the identity as before.
const RUNTIME_ONLY_KNOBS: [&str; 3] = ["LARP_FG_MIDFRAME", "LARP_SHADER_SAVE", "LARP_MFG_BUILTIN"];

/// Nor do the launcher/menu start options and host fast paths of the
/// larpcity ports below (tasoby 729379e1, ExzoTikStyle 79b713e0;
/// GPL-3.0-or-later): the performance panel and its look, the advisor,
/// stretch and the display mode (which make their own pipelines or are read
/// only by the presenter), the DualSense and haptics options (read only by
/// the input module), and the perf_flags host fast paths (list scheduling,
/// view mirroring, copy batching, heap table lookup). None reaches a title
/// pipeline's description or a translation's settings, so changing one in
/// the launcher used to throw the warm manifest away at the next start.
/// LARP_WARM_MANIFEST_LCITY (on unless 0 or off); off leaves them in
/// the identity as before. Only variables this tree actually reads are
/// listed; upstream's LARP_SESSION_WATCH, LARP_OWNED_COPY_STATS,
/// LARP_TITLE_MEMORY, LARP_SKIP_INTRO and LARP_SKIP_BINK have no reader
/// here and are not exempted.
const RUNTIME_ONLY_LCITY: [&str; 20] = [
    // The panel and settings overlay variables change presentation only.
    "LARP_PANEL_KEY",
    "LARP_PERF_OVERLAY",
    "LARP_PANEL_SCALE",
    "LARP_PANEL_CORNER",
    "LARP_PANEL_OPACITY",
    "LARP_PANEL_COLOR",
    "LARP_PANEL_SMALL_DETAIL",
    "LARP_NO_ADVISOR",
    "LARP_STRETCH",
    "LARP_DISPLAY_MODE",
    "LARP_DS_TRIGGERS",
    "LARP_DS_TRIGGER_STRENGTH",
    "LARP_DS_LIGHTBAR",
    "LARP_DS_HAPTICS",
    "LARP_HAPTICS_GAIN_DB",
    "LARP_OPT_COPY_BATCH",
    "LARP_OPT_VIEW_MIRROR",
    "LARP_OPT_LIST_REUSE",
    "LARP_OPT_RELEASE_HELD",
    "LARP_FAST_HEAP_TABLES",
];

/// Host and live F10 choices can request different work with the
/// same pipeline descriptions. Exact names only. Audited here
/// after VODKA #304 and #2051 (Kal0s-design).
const RUNTIME_SESSION: &[&str] = &[
    // Host input, bindings and haptics
    "LARP_ADS_SENS",
    "LARP_DS_PLAYER_INDEX",
    "LARP_DS_TOUCHPAD",
    "LARP_DS_TRIGGER_RUMBLE",
    "LARP_DUALSENSE",
    "LARP_FIRST_PERSON_KEY",
    "LARP_FLIGHT_KEYS",
    "LARP_FLIGHT_MOUSE",
    "LARP_HAPTICS_LOG",
    "LARP_IGNORE_PADS",
    "LARP_KBM_RETURN",
    "LARP_LMB_MELEE",
    "LARP_MAP_DRAG_RELEASE",
    "LARP_MAP_MOUSE",
    "LARP_MNK_BINDINGS",
    "LARP_MOUSE_SENS_VEHICLE",
    "LARP_MOUSE_SWIPE",
    "LARP_NATIVE_ACTIONS",
    "LARP_PAD_DEADZONE",
    "LARP_PAD_EFFECTS_LOG",
    "LARP_PAD_HAPTICS_REARM",
    "LARP_PAD_HIDES_CURSOR",
    "LARP_PAD_WAKE",
    "LARP_RUMBLE",
    "LARP_STICK_DRAG",
    "LARP_WALK_KEY",
    "LARP_WHEEL_ANCHOR_ACTIVE",
    // Audio playback and buffering
    "LARP_AUDIO_BUFFER_MS",
    "LARP_AUDIO_GAIN",
    "LARP_AUDIO_LOCK",
    "LARP_AUDIO_PRIORITY",
    "LARP_AUDIO_REVERB",
    "LARP_XMA_DECODE_FIX",
    "LARP_XMA_HOLD_MS",
    "LARP_XMA_REFILL",
    // Timing, frame generation, presentation and diagnostics
    "LARP_BORDERLESS_EXACT",
    "LARP_FRAME_GENERATION",
    "LARP_FRAME_GENERATOR",
    "LARP_FRAME_RATE",
    "LARP_FRAME_SPIN",
    "LARP_FULLSCREEN",
    "LARP_KEEP_AWAKE",
    "LARP_LATENCY_REPORT",
    "LARP_MONITOR",
    "LARP_NO_TEARING",
    "LARP_REFLEX",
    "LARP_REFLEX_RESET_DEFER",
    "LARP_REFLEX_STATE_GATE",
    "LARP_REFLEX_SUBMIT_FINAL",
    "LARP_SHARPENING",
    "LARP_TDR_ADVICE",
    "LARP_TIMER_RES",
    // VODKA #4759 (notgoodatstocks, 6ffa66e). Command-list batching,
    // DLSS evaluation inputs and swap-chain size in buffers only.
    "LARP_COALESCE_SENDS",
    "LARP_DLSS_JITTER",
    "LARP_SL_BUFFERS",
    // Read cache size
    "LARP_DSTORAGE_CACHE_GB",
];

fn session_left_out() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_WARM_SESSION"))
}

/// Whether RUNTIME_ONLY_LCITY is left out of the identity.
fn lcity_left_out() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_WARM_MANIFEST_LCITY"))
}

/// Whether [`RUNTIME_ONLY_KNOBS`] is left out of the identity.
fn knobs_left_out() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_WARM_MANIFEST_KNOBS"))
}

/// Whether [`RUNTIME_ONLY_ALIAS`] is left out of the identity.
fn alias_left_out() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_WARM_MANIFEST_ALIAS"))
}

/// Whether [`RUNTIME_ONLY_INPUT`] is left out of the identity.
fn inputs_left_out() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_WARM_MANIFEST_INPUTS"))
}

/// Nor do those with these prefixes.
const RUNTIME_ONLY_PREFIXES: [&str; 2] = ["LARP_PRELOAD_", "LARP_LOG_"];
/// Nor do these folders and files, which say where larp keeps or finds
/// things outside the title's pipelines: its data, the blobs' folder (which
/// is in the identity as the folder itself), captures, the input script,
/// controls, and the upscaler, frame generation and pad libraries. Moving
/// one, or only quoting it differently, changed the hash and kept no
/// manifest before (the paths themselves are still read by their own code,
/// with its own rules). Not
/// `LARP_SHADER_REPLACE`, whose replacements a description is made from, nor
/// `LARP_GAME_DIR`, the title itself.
const PLACES: [&str; 11] = [
    "LARP_DATA_DIR",
    "LARP_CACHE_DIR",
    "LARP_CAPTURE",
    "LARP_INPUT_SCRIPT",
    "LARP_CONTROLS_INI",
    "LARP_DLSS_PATH",
    "LARP_FSR_PATH",
    "LARP_DITTOSR_PATH",
    "LARP_STREAMLINE_DIR",
    "LARP_SDL_PATH",
    "LARP_MFG_UNLOCKER_DLL",
];

/// `LARP_WARM_MANIFEST`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Off,
    On,
    Verify,
}

/// The words `LARP_WARM_MANIFEST` takes.
const WORDS: [&str; 9] = ["0", "off", "false", "no", "1", "on", "true", "yes", "verify"];

/// `LARP_WARM_MANIFEST`'s mode: on unless an off word or `verify`; a value
/// that is none of [`WORDS`] warns and is on.
fn parse_mode(value: Option<&OsStr>) -> Mode {
    let Some(raw) = value else { return Mode::On };
    let lossy = raw.to_string_lossy();
    let said = lossy.trim();
    if said.is_empty() {
        return Mode::On;
    }
    match WORDS.iter().copied().find(|w| w.eq_ignore_ascii_case(said)) {
        Some("0" | "off" | "false" | "no") => Mode::Off,
        Some("verify") => Mode::Verify,
        Some(_) => Mode::On,
        None => {
            tracing::warn!("LARP_WARM_MANIFEST: {raw:?} is none of {}; ignored", WORDS.join(", "));
            Mode::On
        }
    }
}

/// What `Pending::make` does with a pipeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Warm {
    /// Describes and makes it as without a manifest (`blobs::unless_on_disk`).
    Normal,
    /// Passes it over: its blob is on disk under the name the manifest has.
    Skip,
    /// Describes it as without a manifest and checks the name against it.
    Verify,
}

/// What `Pending::make` does with a pipeline made only for its blob
/// (`warming`), given whether the manifest has a name for it (`listed`) and
/// whether a blob of that name is on disk.
pub(crate) fn warm_decision(mode: Mode, warming: bool, listed: bool, on_disk: bool) -> Warm {
    if !warming || !listed || !on_disk {
        return Warm::Normal;
    }
    match mode {
        Mode::Off => Warm::Normal,
        Mode::On => Warm::Skip,
        Mode::Verify => Warm::Verify,
    }
}

/// Pipelines passed over by the manifest, and entries `verify` found wrong.
pub(crate) static SKIPPED: AtomicU64 = AtomicU64::new(0);
pub(crate) static MISMATCHED: AtomicU64 = AtomicU64::new(0);

type Entries = HashMap<[u8; 16], [u8; 16]>;

struct Loaded {
    mode: Mode,
    path: PathBuf,
    identity: [u8; IDENTITY],
    state: RwLock<State>,
}

struct State {
    entries: Entries,
    /// Changed since the file was read or written.
    dirty: bool,
}

static MANIFEST: OnceLock<Loaded> = OnceLock::new();
/// One save at a time, in the order their contents were taken.
static FLUSHING: Mutex<()> = Mutex::new(());

fn write_state(loaded: &Loaded) -> std::sync::RwLockWriteGuard<'_, State> {
    loaded.state.write().unwrap_or_else(|e| e.into_inner())
}

/// Reads the manifest of this build, if it is on (`make::listed`, before
/// the listed pipelines are queued; until then every pipeline is made as
/// without one). Hashes the executable, on the calling thread.
pub(crate) fn load() {
    if MANIFEST.get().is_some() {
        return;
    }
    let mode = parse_mode(std::env::var_os("LARP_WARM_MANIFEST").as_deref());
    if mode == Mode::Off {
        tracing::info!("pipeline warm manifest: off (LARP_WARM_MANIFEST)");
        return;
    }
    let Some(dir) = super::blobs::entries_dir() else {
        tracing::debug!("pipeline warm manifest: off, the pipelines' blobs are not kept on disk");
        return;
    };
    let began = std::time::Instant::now();
    let Some(identity) = identity_now(dir) else { return };
    let path = slots::select(dir, &identity, slots::enabled(std::env::var("LARP_WARM_PROFILES").ok().as_deref()));
    let profile = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let (entries, found) = match std::fs::read(&path) {
        Ok(bytes) => match decode(&bytes, &identity) {
            Some(entries) => (entries, "this build's"),
            None => (Entries::new(), STALE),
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => (Entries::new(), "none"),
        Err(e) => {
            tracing::warn!(error = %e, path = %path.display(), "pipeline warm manifest: not read, written anew");
            (Entries::new(), "unreadable")
        }
    };
    let count = entries.len();
    let loaded = Loaded { mode, path, identity, state: RwLock::new(State { entries, dirty: false }) };
    if MANIFEST.set(loaded).is_err() {
        return;
    }
    let ms = began.elapsed().as_millis() as u64;
    if count > 0 {
        tracing::info!(entries = count, ?mode, ms, %profile, "pipeline warm manifest: loaded, pipelines with a blob on disk are passed over undescribed");
    } else if found == STALE {
        // Every pipeline is then described again (a minute or more): say
        // so where a release build's log shows it.
        tracing::info!(
            ?mode,
            ms,
            "pipeline warm manifest: made under another build, driver or another setting a pipeline depends on; not used, written anew"
        );
    } else {
        tracing::info!(file = found, ?mode, ms, %profile, "pipeline warm manifest: no entries");
    }
}

/// The mode of a loaded manifest; [`Mode::Off`] without one.
pub(crate) fn mode() -> Mode {
    MANIFEST.get().map_or(Mode::Off, |loaded| loaded.mode)
}

/// The blob's name the manifest has for the title pipeline with `key`.
pub(super) fn expected(key: &str) -> Option<BlobName> {
    let loaded = MANIFEST.get()?;
    let key = hex16(key)?;
    // Copy only the ID while sharing the lock. Conversion and the independent
    // writer queue / disk existence check both run outside it (VODKA #3405).
    let name = *loaded.state.read().unwrap_or_else(|e| e.into_inner()).entries.get(&key)?;
    Some(to_hex(&name))
}

/// The title pipeline with `key` was made, loaded or passed over under the
/// blob's name `name` (`blobs::take_last_name`). A key or name that is not
/// 32 lower-case hex digits is not kept. A name that holds this run's own
/// static sampler places (`run_own`, `super::samplers::take_run_own`) is not
/// kept either, and drops the key's entry: a later run never reads that blob,
/// and would pass the pipeline over for an older one of another name.
pub(crate) fn note(key: &str, name: Option<String>, run_own: bool) {
    let Some(loaded) = MANIFEST.get() else { return };
    let mut state = write_state(loaded);
    if described_into(&mut state.entries, key, name.as_deref(), run_own) {
        state.dirty = true;
    }
}

/// [`note`] in `entries`; whether that changed them.
fn described_into(entries: &mut Entries, key: &str, name: Option<&str>, run_own: bool) -> bool {
    if run_own {
        return hex16(key).is_some_and(|key| entries.remove(&key).is_some());
    }
    name.is_some_and(|name| note_into(entries, key, name))
}

/// Puts `key`'s `name` in `entries`; whether that changed them.
fn note_into(entries: &mut Entries, key: &str, name: &str) -> bool {
    let (Some(key), Some(name)) = (hex16(key), hex16(name)) else { return false };
    entries.insert(key, name) != Some(name)
}

/// Drops the entry of the title pipeline with `key`.
pub(crate) fn forget(key: &str) {
    let (Some(loaded), Some(key)) = (MANIFEST.get(), hex16(key)) else { return };
    let mut state = write_state(loaded);
    if state.entries.remove(&key).is_some() {
        state.dirty = true;
    }
}

/// `verify`: whether the name the pipeline with `key` was described under
/// (`actual`) is the one the manifest has; a mismatch is counted and said.
pub(crate) fn verified(key: &str, expected: &str, actual: Option<&str>) -> bool {
    if actual == Some(expected) {
        return true;
    }
    let n = MISMATCHED.fetch_add(1, Ordering::Relaxed);
    if n < 16 {
        tracing::warn!(
            pipeline = key,
            expected,
            actual = actual.unwrap_or("none"),
            "pipeline warm manifest: an entry names another blob than the pipeline's (LARP_WARM_MANIFEST=verify), it is replaced"
        );
    }
    false
}

/// Writes the manifest if it changed (`blobs::save_created`): the number of
/// entries written, `None` without a manifest or a change. A failed write
/// is tried again at the next save.
pub(crate) fn flush() -> Option<io::Result<usize>> {
    let loaded = MANIFEST.get()?;
    let _one = FLUSHING.lock().unwrap_or_else(|e| e.into_inner());
    let entries: Vec<([u8; 16], [u8; 16])> = {
        let mut state = write_state(loaded);
        if !state.dirty {
            return None;
        }
        state.dirty = false;
        state.entries.iter().map(|(k, v)| (*k, *v)).collect()
    };
    let count = entries.len();
    let bytes = encode(&loaded.identity, entries);
    match write_whole(&loaded.path, &bytes) {
        Ok(()) => {
            tracing::debug!(
                entries = count,
                skipped = SKIPPED.load(Ordering::Relaxed),
                mismatched = MISMATCHED.load(Ordering::Relaxed),
                "pipeline warm manifest: written"
            );
            Some(Ok(count))
        }
        Err(e) => {
            write_state(loaded).dirty = true;
            Some(Err(e))
        }
    }
}

/// The file's entries, if it is a manifest of `identity`.
fn decode(bytes: &[u8], identity: &[u8; IDENTITY]) -> Option<Entries> {
    if bytes.len() < HEADER || &bytes[..MAGIC.len()] != MAGIC || bytes[MAGIC.len()..HEADER] != identity[..] {
        return None;
    }
    let mut entries = Entries::new();
    // `chunks_exact` leaves a torn last record out.
    for record in bytes[HEADER..].chunks_exact(RECORD) {
        let (key, name) = record.split_at(16);
        if let (Ok(key), Ok(name)) = (key.try_into(), name.try_into()) {
            entries.insert(key, name);
        }
    }
    Some(entries)
}

/// The file of `entries` (in sorted order, so that one content is one file).
fn encode(identity: &[u8; IDENTITY], mut entries: Vec<([u8; 16], [u8; 16])>) -> Vec<u8> {
    entries.sort_unstable();
    let mut bytes = Vec::with_capacity(HEADER + entries.len() * RECORD);
    bytes.extend_from_slice(MAGIC);
    bytes.extend_from_slice(identity);
    for (key, name) in entries {
        bytes.extend_from_slice(&key);
        bytes.extend_from_slice(&name);
    }
    bytes
}

/// Writes `bytes` to a temporary name beside `path`, renamed over it when
/// whole: the file under `path` is always a whole one.
fn write_whole(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty())
        && let Err(e) = std::fs::create_dir_all(parent)
        && e.kind() != io::ErrorKind::AlreadyExists
    {
        return Err(e);
    }
    let tmp = path.with_file_name(format!("warm-manifest-v1.{}.tmp", std::process::id()));
    let written = File::create(&tmp)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_data()
        })
        .and_then(|()| std::fs::rename(&tmp, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

/// 32 lower-case hex digits as 16 bytes; `None` for anything else.
fn hex16(text: &str) -> Option<[u8; 16]> {
    let digits = text.as_bytes();
    if digits.len() != 32 {
        return None;
    }
    let nibble = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    };
    let mut bytes = [0u8; 16];
    for (byte, pair) in bytes.iter_mut().zip(digits.chunks_exact(2)) {
        *byte = (nibble(pair[0])? << 4) | nibble(pair[1])?;
    }
    Some(bytes)
}

/// A manifest hit still checks the same path. Its fixed-width name needs
/// no heap allocation or formatting machinery, even in verification mode.
pub(super) struct BlobName([u8; 32]);

impl std::ops::Deref for BlobName {
    type Target = str;

    fn deref(&self) -> &str {
        std::str::from_utf8(&self.0).expect("hex digits are ASCII")
    }
}

fn to_hex(bytes: &[u8; 16]) -> BlobName {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut text = [0; 32];
    for (pair, &byte) in text.chunks_exact_mut(2).zip(bytes) {
        pair[0] = HEX[(byte >> 4) as usize];
        pair[1] = HEX[(byte & 15) as usize];
    }
    BlobName(text)
}

/// What a blob's name follows from, beyond the title pipeline's key.
#[derive(Clone)]
struct Parts {
    /// The blobs' folder (adapter, driver and PIX mode, or vkd3d-proton's host).
    dir: Vec<u8>,
    /// The executable's hash: the translator, the host's description of a
    /// pipeline and every other compiled part.
    exe: [u8; 32],
    /// The shader cache's own key (`crate::shader_cache::translator_key`): the translator's
    /// sources, its settings and every switch a translation reads.
    translation: [u8; 32],
    diagnostics: bool,
    /// The shader replacements (`crate::shader_replace::identity`).
    replacements: [u8; 32],
    /// The NVIDIA driver's version (`None` for another card, or under Wine).
    driver: Option<u32>,
    /// What the static samplers' places in a name are this run
    /// (`super::samplers::identity`): the list's, none, or this run's own.
    samplers: &'static [u8],
    /// The run's anisotropy (`super::samplers::anisotropy`): a raised sampler
    /// is another root signature, so another name. 0 is the title's own.
    anisotropy: u32,
    /// The loaded D3D12 runtime's modules: path, size and time.
    modules: [Vec<u8>; 2],
    /// The `LARP_` and `VKD3D_` variables that may change a description.
    env: Vec<(Vec<u8>, Vec<u8>)>,
}

impl Parts {
    fn identity(&self) -> [u8; IDENTITY] {
        let mut hash = blake3::Hasher::new();
        let mut part = |bytes: &[u8]| {
            hash.update(&(bytes.len() as u64).to_le_bytes());
            hash.update(bytes);
        };
        part(VERSION);
        part(&self.dir);
        part(&self.exe);
        part(&self.translation);
        part(&[u8::from(self.diagnostics)]);
        part(&self.replacements);
        let mut driver = vec![u8::from(self.driver.is_some())];
        driver.extend_from_slice(&self.driver.unwrap_or(0).to_le_bytes());
        part(&driver);
        part(self.samplers);
        // Only a raised level is part of it, so the title's own keeps the
        // identity of runs before the option.
        if self.anisotropy != 0 {
            part(&self.anisotropy.to_le_bytes());
        }
        for module in &self.modules {
            part(module);
        }
        part(&(self.env.len() as u64).to_le_bytes());
        for (key, value) in &self.env {
            part(key);
            part(value);
        }
        *hash.finalize().as_bytes()
    }
}

/// This run's identity, `None` (no manifest) if the executable cannot be read.
fn identity_now(dir: &Path) -> Option<[u8; IDENTITY]> {
    let exe = match exe_hash() {
        Ok(exe) => exe,
        Err(e) => {
            tracing::warn!(error = %e, "pipeline warm manifest: off, the executable cannot be read");
            return None;
        }
    };
    let host = crate::host::host();
    // The view heap's limits follow from the host's regions, known once probed (as the shader
    // cache's own key probes them first).
    crate::descriptor::host::probe_view_limit();
    let parts = Parts {
        dir: dir.as_os_str().as_encoded_bytes().to_vec(),
        exe,
        translation: crate::shader_cache::translator_key(),
        diagnostics: cfg!(feature = "diagnostics"),
        replacements: crate::shader_replace::identity(),
        driver: host.and_then(|h| h.nvidia_driver_version()),
        // After the host is made: its device primes the samplers.
        samplers: super::samplers::identity(),
        anisotropy: super::samplers::anisotropy(),
        modules: [module("d3d12.dll"), module("D3D12Core.dll")],
        env: blob_env(std::env::vars_os()),
    };
    Some(parts.identity())
}

fn exe_hash() -> io::Result<[u8; 32]> {
    let file = File::open(std::env::current_exe()?)?;
    let mut hash = blake3::Hasher::new();
    hash.update_reader(file)?;
    Ok(*hash.finalize().as_bytes())
}

/// The loaded module `name`: its path and the bytes of its file, or that it
/// is not loaded.
fn module(name: &str) -> Vec<u8> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleW};
    const ROOM: usize = 32_768;
    let mut out = name.as_bytes().to_vec();
    let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    // SAFETY: a terminated name; no reference is taken.
    let handle = unsafe { GetModuleHandleW(wide.as_ptr()) };
    if handle.is_null() {
        out.extend_from_slice(b": not loaded");
        return out;
    }
    let mut path = vec![0u16; ROOM];
    // SAFETY: a module's handle and a buffer of the length given.
    let length = unsafe { GetModuleFileNameW(handle, path.as_mut_ptr(), ROOM as u32) } as usize;
    // The whole buffer: a path cut short.
    let Some(path) = path.get(..length).filter(|p| !p.is_empty() && p.len() < ROOM) else {
        out.extend_from_slice(b": no path");
        return out;
    };
    let path = PathBuf::from(OsString::from_wide(path));
    out.extend_from_slice(b": ");
    out.extend_from_slice(path.as_os_str().as_encoded_bytes());
    match module_bytes(&path) {
        Ok(identity) => {
            out.push(1);
            out.extend_from_slice(&identity);
        }
        Err(e) => {
            out.push(0);
            out.extend_from_slice(format!(" unreadable {:?}", e.kind()).as_bytes());
        }
    }
    out
}

/// The bytes of the file at `path`, hashed: a replaced module changes this
/// even when its size and modification time are put back.
fn module_bytes(path: &Path) -> std::io::Result<[u8; 32]> {
    let mut file = File::open(path)?;
    let mut hash = blake3::Hasher::new();
    hash.update_reader(&mut file)?;
    Ok(*hash.finalize().as_bytes())
}

/// Whether the variable `key` may change what a pipeline is described as.
fn affects_blobs(key: &OsStr) -> bool {
    affects_session_blob(key, session_left_out())
}

fn affects_session_blob(key: &OsStr, reuse_session: bool) -> bool {
    let key = key.to_string_lossy().to_ascii_uppercase();
    (key.starts_with("LARP_") || key.starts_with("VKD3D_"))
        && !RUNTIME_ONLY.contains(&key.as_str())
        && !(inputs_left_out() && RUNTIME_ONLY_INPUT.contains(&key.as_str()))
        && !(alias_left_out() && RUNTIME_ONLY_ALIAS.contains(&key.as_str()))
        && !(knobs_left_out() && RUNTIME_ONLY_KNOBS.contains(&key.as_str()))
        && !(lcity_left_out() && RUNTIME_ONLY_LCITY.contains(&key.as_str()))
        && !(reuse_session && RUNTIME_SESSION.contains(&key.as_str()))
        && !PLACES.contains(&key.as_str())
        && !RUNTIME_ONLY_PREFIXES.iter().any(|prefix| key.starts_with(prefix))
}

/// Those of `vars` that [`affects_blobs`], sorted by name and value.
fn blob_env(vars: impl Iterator<Item = (OsString, OsString)>) -> Vec<(Vec<u8>, Vec<u8>)> {
    let mut env: Vec<_> = vars
        .filter(|(key, _)| affects_blobs(key))
        .map(|(key, value)| (key.as_encoded_bytes().to_vec(), value.as_encoded_bytes().to_vec()))
        .collect();
    env.sort();
    env
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts() -> Parts {
        Parts {
            dir: b"C:/cache/pipelines/blobs-windows-v1-x".to_vec(),
            exe: [1; 32],
            translation: [2; 32],
            diagnostics: false,
            replacements: [3; 32],
            driver: Some(61664),
            samplers: b"title places",
            anisotropy: 0,
            modules: [b"d3d12.dll: C:/w/d3d12.dll".to_vec(), b"D3D12Core.dll: not loaded".to_vec()],
            env: vec![(b"LARP_X".to_vec(), b"1".to_vec())],
        }
    }

    #[test]
    fn a_module_is_identified_by_its_bytes() {
        // A replaced module with the same size and time must change this.
        let dir = std::env::temp_dir().join(format!("larp-module-bytes-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("module.dll");
        std::fs::write(&path, b"abcd").unwrap();
        let first = module_bytes(&path).unwrap();
        let before = std::fs::metadata(&path).unwrap();
        std::fs::write(&path, b"abce").unwrap();
        // The point of the test: the bytes change, the size and the time do
        // not, so the old path/size/mtime identity would not see it.
        std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(before.modified().unwrap())
            .unwrap();
        let after = std::fs::metadata(&path).unwrap();
        assert_eq!(after.len(), before.len());
        assert_eq!(after.modified().unwrap(), before.modified().unwrap());
        let second = module_bytes(&path).unwrap();
        assert_ne!(first, second);
        std::fs::write(&path, b"abcd").unwrap();
        assert_eq!(first, module_bytes(&path).unwrap());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn every_part_changes_the_identity() {
        type Flip = fn(&mut Parts);
        let flips: [(&str, Flip); 15] = [
            ("dir", |p| p.dir.push(b'2')),
            ("exe", |p| p.exe[31] ^= 1),
            ("translation settings", |p| p.translation[0] ^= 1),
            ("diagnostics", |p| p.diagnostics = true),
            ("replacements", |p| p.replacements[5] ^= 1),
            ("driver version", |p| p.driver = Some(61665)),
            ("driver unknown", |p| p.driver = None),
            // The static samplers' places: a refused list, or no order kept.
            ("samplers refused", |p| p.samplers = b"this run's places"),
            ("samplers unordered", |p| p.samplers = b"unordered"),
            ("anisotropy raised", |p| p.anisotropy = 16),
            ("d3d12", |p| p.modules[0].push(b'!')),
            ("d3d12core", |p| p.modules[1] = b"D3D12Core.dll: C:/w/D3D12Core.dll".to_vec()),
            ("env value", |p| p.env[0].1 = b"2".to_vec()),
            ("env added", |p| p.env.push((b"VKD3D_CONFIG".to_vec(), b"fault".to_vec()))),
            // Length prefixes: moving a byte between parts is a change.
            ("env split", |p| p.env[0] = (b"LARP_X1".to_vec(), Vec::new())),
        ];
        let base = parts().identity();
        assert_eq!(base, parts().identity(), "deterministic");
        let mut seen = std::collections::HashSet::from([base]);
        for (name, flip) in flips {
            let mut p = parts();
            flip(&mut p);
            assert!(seen.insert(p.identity()), "{name} did not change the identity");
        }
    }

    #[test]
    fn the_environment_leaves_out_runtime_knobs() {
        let vars = [
            "LARP_PRELOAD", "LARP_PRELOAD_FLUSH_S", "LARP_KEEP_GRAPHICS_PIPELINES", "LARP_KEEP_DRAWN_PIPELINES",
            "LARP_KEEP_WORLD_LOAD", "LARP_QUAD_PREWARM", "LARP_QUAD_VARIANT_WAIT", "LARP_PIPELINE_BLOBS_MEMORY_MB",
            "LARP_PIPELINE_WAIT_MS", "LARP_PIPELINE_HOLD_PRIORITY", "LARP_WORKER_STACK_MB", "LARP_LOG",
            "LARP_LOG_FILE", "LARP_CARD_TIMES", "LARP_WARM_MANIFEST", "larp_log", "PATH", "LARPX",
            "LARP_SHADER_REPLACE", "VKD3D_CONFIG", "LARP_PRELOADX", "Larp_Pipeline_Blobs",
            "LARP_FENCE_NO_INIT", "LARP_TEX_BLOCK_STREAMING", "LARP_TEX_BLOCK_MB", "LARP_UPLOAD_ARENA_SHARED",
            "LARP_UPLOAD_ARENA_AHEAD", "LARP_ALIAS_FLOAT_SPLIT", "LARP_ALIAS_OWN", "LARP_ALIAS_HEADROOM", "LARP_HITCH_MS", "LARP_MIPS_READ_POOL",
            "LARP_NGX_PACING", "LARP_FG_REPORT", "LARP_WARM_PROFILES", "LARP_XMA_BLOCK_COPY",
            "LARP_RETIRE_GROUPS", "LARP_FPS_MONITOR", "LARP_F9_GUIDE", "LARP_WARM", "LARP_DS_BT_HAPTICS", "LARP_PAD_MIXER_GUARD",
            "LARP_SCALE_NAMES", "LARP_PRESENT_GAPS", "LARP_NGX_HANDOFF", "LARP_CRASH_RECORD", "LARP_REFLEX_SLEEP", "LARP_ALIAS_SWEEP",
            "LARP_TRIGGER_KEYS", "LARP_GAS_RISE_MS", "LARP_PAGING_SHED",
            "LARP_FENCE_TARGET", "LARP_URGENT_READS", "LARP_STREAMED_RANGES", "LARP_UPLOAD_CURSOR",
            "LARP_SHADOW_EDGES", "LARP_NGX_OVERLAP",
            "LARP_WC_CHARGES", "LARP_HISTORY_BOM", "LARP_KEY_PROMPTS",
            "LARP_F10_SETTLE",
            "LARP_MAP_KEYS",
            "LARP_PANEL_SECONDS",
            "LARP_PANEL_KEY",
            "LARP_SWAPCHAIN_BUFFERS",
            "LARP_PRESENT_MAX_INFLIGHT",
            "LARP_SL_PRELOAD",
            "LARP_F10_ORDER", "LARP_DS_RELEASE_RETRY", "LARP_PANEL_PACING", "LARP_PANEL_SENSORS", "LARP_MENU_SHORTCUT", "LARP_SHORT_SPIN", "LARP_DS_NOTCH", "LARP_SAMPLER_FILL", "LARP_WHEEL_RELEASE", "LARP_PAD_POLL_MS", "LARP_WARM_SESSION", "LARP_WINDOW_REPORT",
            "LARP_PAD_TUNE", "LARP_PAD_FACE", "LARP_DPAD_KEYS", "LARP_PAD_VIBRATION",
            "LARP_DS_PS5_FEEL",
            "LARP_BUFFER_GUARD", "LARP_LIVE_MOUSE", "LARP_KEYBOARD", "LARP_BUILTIN_BINDINGS",
            "LARP_MENU", "LARP_MENU_COAST", "LARP_OVERLAY_DIRECT", "LARP_OVERLAY_FIT", "LARP_PROXY_REPORT", "LARP_NS_XML", "LARP_NS_LIVE",
            "LARP_MENU_KEYS", "LARP_MENU_PAD", "LARP_PERF_PAD", "LARP_PAD_LOST_NOTICE",
            "LARP_CARD_COPY_INDEX", "LARP_DLSS_RR_PRESET", "LARP_GYRO_AIM", "LARP_PANEL_ROWS",
            "LARP_TEXTURE_ALLOC_INFO_CACHE", "LARP_TEXHEAP_FAST_SEARCH", "LARP_TEXHEAP_RETRY", "LARP_DESCRIPTOR_HEAP_RETRY", "LARP_ASYNC_RESIDENT", "LARP_GPU_DETILE", "LARP_PRELOAD_NO_DEPTH",
            "LARP_MIPS_CPU_DETILE_ONCE", "LARP_DSTORAGE_DIRECT_MIP",
            "LARP_RR_FEATURE_RESET", "LARP_RT_INSTANCE_SANITIZE", "LARP_NGX_RELEASE_ASYNC",
            "LARP_ULTRAWIDE_HUD", "LARP_MENU_SIDES", "LARP_SL_PICTURE_EXTENT", "LARP_FW_UI_PLANE", "LARP_LEGACY_UI",
            "LARP_RAIN_FIX", "LARP_WEATHER_FIX", "LARP_RAIN_ATMOSPHERE_SYNC",
            "LARP_ALIAS_SYNC", "LARP_FG_RESET_KEPT", "LARP_PAGER_SMALL_BUDGETS", "LARP_MVFG_GRID_SCALE", "LARP_DEFER_UPSCALER_RESET",
            "LARP_ALIAS_LET_GO",
            "LARP_REFLEX_FIRST_FLIP", "LARP_XMEM_STALE_RESERVATIONS", "LARP_DESC_READ_YIELD",
            "LARP_BARRIER_COMPUTE_WRITES", "LARP_REFLEX_SLEEP_GUARD", "LARP_RT_SHORT_SCRATCH",
            "LARP_FRAME_PACING", "LARP_FRAME_WAITABLE_TIMER", "LARP_VSYNC", "LARP_DS_PS5_FEEL", "LARP_DSTORAGE_INFLATE_RECLAIM",
            "LARP_COLD_PSO_EVICT", "LARP_COLD_PSO_AFTER_S",
            "LARP_DSTORAGE_LOW_IO_PRIO", "LARP_DSTORAGE_MIP_NORMAL_PRIO",
            "LARP_LOG_HITCH_DETAIL", "LARP_FG_F9_ACCEPTED_PRESENT", "LARP_CARD_CBV_ZERO_PAD",
        ];
        let env = blob_env(vars.iter().rev().map(|k| (OsString::from(k), OsString::from("v"))));
        let names: Vec<&[u8]> = env.iter().map(|(k, _)| k.as_slice()).collect();
        assert_eq!(names, [&b"LARP_PRELOADX"[..], b"LARP_SHADER_REPLACE", b"Larp_Pipeline_Blobs", b"VKD3D_CONFIG"]);
    }

    #[test]
    fn changing_tracy_settings_reuses_the_warm_manifest() {
        let base = parts();
        let bytes = encode(&base.identity(), vec![(name(1), name(2))]);
        for (key, value) in [("LARP_TRACY_FINE", "1"), ("LARP_TRACY_WAIT", "10")] {
            let mut recording = base.clone();
            recording.env.extend(blob_env([(OsString::from(key), OsString::from(value))].into_iter()));
            let entries = decode(&bytes, &recording.identity())
                .unwrap_or_else(|| panic!("{key} invalidated the manifest"));
            assert_eq!(entries.get(&name(1)), Some(&name(2)));
        }
    }

    /// The stall, stack-dump and watchdog switches only change what a run
    /// reports or whether the title's watchdog may end it, so turning one on
    /// for a diagnostic run keeps the normal run's manifest, and the other
    /// way round. A description input still changes the identity.
    #[test]
    fn diagnostic_switches_keep_the_warm_manifest() {
        let with = |extra: Option<(&str, &str)>| {
            let mut p = parts();
            let vars = [("LARP_SHADER_REPLACE", "1")].into_iter().chain(extra);
            p.env = blob_env(vars.map(|(k, v)| (OsString::from(k), OsString::from(v))));
            p.identity()
        };
        let base = with(None);
        for (key, value) in [
            ("LARP_STALL_S", "20"),
            ("LARP_STALL_S", "0"),
            ("LARP_STACKS", "10,60"),
            ("LARP_STACKS_AT_KILL", "1"),
            ("LARP_TITLE_WATCHDOG", "0"),
        ] {
            assert_eq!(with(Some((key, value))), base, "{key}={value} changed the identity");
        }
        assert_ne!(with(Some(("LARP_RESOLUTION", "3840x2160"))), base);
    }

    /// No runtime knob, by name or prefix, leaves out of the identity a
    /// variable a blob's name follows from: the translator's switches, the
    /// shader replacements, or the blobs' own switch.
    #[test]
    fn runtime_knobs_never_name_a_description_input() {
        let inputs = larp_shader::SWITCHES.iter().copied().chain(["LARP_SHADER_REPLACE", "LARP_PIPELINE_BLOBS"]);
        for input in inputs {
            assert!(affects_blobs(OsStr::new(input)), "{input} is left out of the identity");
            assert!(!RUNTIME_ONLY.contains(&input), "{input} is listed as runtime-only");
        }
        for &knob in RUNTIME_ONLY {
            assert!(!affects_blobs(OsStr::new(knob)), "{knob}");
        }
        for knob in RUNTIME_ONLY_INPUT {
            assert!(!affects_blobs(OsStr::new(knob)) || !inputs_left_out(), "{knob}");
            assert!(!RUNTIME_ONLY.contains(&knob), "{knob} is listed twice");
        }
        for knob in RUNTIME_ONLY_ALIAS {
            assert!(!affects_blobs(OsStr::new(knob)) || !alias_left_out(), "{knob}");
            assert!(!RUNTIME_ONLY.contains(&knob), "{knob} is listed twice");
        }
        for knob in RUNTIME_ONLY_KNOBS {
            assert!(!affects_blobs(OsStr::new(knob)) || !knobs_left_out(), "{knob}");
            assert!(!RUNTIME_ONLY.contains(&knob), "{knob} is listed twice");
        }
        for knob in RUNTIME_ONLY_LCITY {
            assert!(!affects_blobs(OsStr::new(knob)) || !lcity_left_out(), "{knob}");
            assert!(!RUNTIME_ONLY.contains(&knob), "{knob} is listed twice");
            assert!(!RUNTIME_ONLY_INPUT.contains(&knob), "{knob} is listed twice");
            assert!(!RUNTIME_ONLY_ALIAS.contains(&knob), "{knob} is listed twice");
            assert!(!RUNTIME_ONLY_KNOBS.contains(&knob), "{knob} is listed twice");
        }
        for place in PLACES {
            assert!(!affects_blobs(OsStr::new(place)), "{place}");
        }
        // Whole names only: a longer name that starts with one still counts.
        assert!(affects_blobs(OsStr::new("LARP_INPUT_SCRIPT_2")));
        // A patch of the title's camera code: an A/B of it keeps the manifest.
        assert!(!affects_blobs(OsStr::new("LARP_FAST_TURN_MV")));
        assert!(affects_blobs(OsStr::new("LARP_CAPTURE_WORLD")));
        // Raising the title's static samplers changes the root signatures and blobs.
        assert!(affects_blobs(OsStr::new("LARP_ANISOTROPY")));
        assert!(!RUNTIME_ONLY.contains(&"LARP_ANISOTROPY"));
    }

    /// The display-mode row, geometry chunk size and shader-cache durability
    /// are runtime-only: changing them keeps the warm manifest.
    #[test]
    fn display_geometry_and_cache_switches_keep_the_warm_manifest() {
        for key in [
            "LARP_DISPLAY_MODE_ROW",
            "LARP_WINDOW_MODE",
            "LARP_GEOMETRY_CHUNK_MB",
            "LARP_SHADER_CACHE_FAST_WRITE",
        ] {
            assert!(RUNTIME_ONLY.contains(&key), "{key} is not runtime-only");
            assert!(!affects_blobs(OsStr::new(key)), "{key} changed the identity");
        }
    }

    #[test]
    fn raised_anisotropy_changes_the_warm_manifest() {
        let base = parts();
        let bytes = encode(&base.identity(), vec![(name(1), name(2))]);
        let mut raised = base.clone();
        raised.anisotropy = 16;
        assert!(decode(&bytes, &raised.identity()).is_none());
        let mut env = base.clone();
        env.env.extend(blob_env([(OsString::from("LARP_ANISOTROPY"), OsString::from("16"))].into_iter()));
        assert_ne!(env.identity(), base.identity());
        assert_eq!(base.identity(), parts().identity());
    }

    /// D16 depth-bias scaling changes the host rasterizer a blob's name
    /// follows from, so the switch stays in the warm manifest identity.
    #[test]
    fn d16_bias_changes_the_warm_manifest() {
        assert!(affects_blobs(OsStr::new("LARP_D16_BIAS")));
        assert!(!RUNTIME_ONLY.contains(&"LARP_D16_BIAS"));
        let base = parts();
        let mut changed = base.clone();
        changed.env.extend(blob_env([(OsString::from("LARP_D16_BIAS"), OsString::from("0"))].into_iter()));
        assert_ne!(changed.identity(), base.identity());
    }

    /// The launcher/menu start options and host fast paths (larpcity
    /// 729379e1 tasoby, 79b713e0 ExzoTikStyle; GPL-3.0-or-later) change only
    /// the overlay, the presenter's window, input or host scheduling, so
    /// changing one keeps the warm manifest. A description input, and a
    /// longer name sharing a prefix, still change the identity.
    #[test]
    fn session_choices_reuse_the_same_manifest_with_an_exact_opt_out() {
        for key in ["LARP_SL_BUFFERS", "LARP_DLSS_JITTER", "LARP_COALESCE_SENDS"] {
            assert!(RUNTIME_SESSION.contains(&key), "{key}");
        }
        let first = parts();
        let bytes = encode(&first.identity(), vec![(name(3), name(5))]);
        let mut seen = std::collections::HashSet::new();
        for &key in RUNTIME_SESSION {
            let k = OsStr::new(key);
            assert!(seen.insert(key) && !RUNTIME_ONLY.contains(&key), "{key}");
            assert!(affects_session_blob(k, false), "{key}");
            assert!(!affects_session_blob(k, true), "{key}");
            let lower = key.to_ascii_lowercase();
            assert!(!affects_session_blob(OsStr::new(&lower), true));
            let other = format!("{key}_UNKNOWN");
            assert!(affects_session_blob(OsStr::new(&other), true));
            let mut switched = first.clone();
            switched.env.extend(blob_env(
                [(k.to_os_string(), OsString::from("2"))].into_iter(),
            ));
            assert_eq!(
                decode(&bytes, &switched.identity()).is_some(),
                session_left_out(),
                "{key}"
            );
        }
        for key in [
            "LARP_RESOLUTION",
            "LARP_SHADER_REPLACE",
            "LARP_ANISOTROPY",
            "LARP_PIPELINE_BLOBS",
        ] {
            assert!(affects_session_blob(OsStr::new(key), true));
        }
    }

    #[test]
    fn launcher_and_host_runtime_switches_keep_the_warm_manifest() {
        let base = parts();
        let bytes = encode(&base.identity(), vec![(name(1), name(2))]);
        for (key, value) in [
            ("LARP_PERF_OVERLAY", "mini"),
            ("LARP_PANEL_KEY", "f12"),
            ("LARP_PANEL_SCALE", "150"),
            ("LARP_PANEL_CORNER", "bottom-right"),
            ("LARP_PANEL_OPACITY", "0"),
            ("LARP_PANEL_COLOR", "navy"),
            ("LARP_PANEL_SMALL_DETAIL", "0"),
            ("LARP_NO_ADVISOR", "1"),
            ("LARP_STRETCH", "1"),
            ("LARP_DISPLAY_MODE", "borderless"),
            ("LARP_DS_TRIGGERS", "0"),
            ("LARP_DS_TRIGGER_STRENGTH", "weak"),
            ("LARP_DS_LIGHTBAR", "red"),
            ("LARP_DS_HAPTICS", "0"),
            ("LARP_HAPTICS_GAIN_DB", "10"),
            ("LARP_OPT_COPY_BATCH", "0"),
            ("LARP_OPT_VIEW_MIRROR", "1"),
            ("LARP_OPT_LIST_REUSE", "0"),
            ("LARP_OPT_RELEASE_HELD", "1"),
            ("LARP_FAST_HEAP_TABLES", "0"),
            ("LARP_HAIR_TABLES", "0"),
            ("LARP_FED_CBV_SNAPSHOT", "0"),
        ] {
            let mut recording = base.clone();
            recording.env.extend(blob_env([(OsString::from(key), OsString::from(value))].into_iter()));
            assert_eq!(recording.identity(), base.identity(), "{key}={value} changed the identity");
            let entries = decode(&bytes, &recording.identity())
                .unwrap_or_else(|| panic!("{key}={value} invalidated the manifest"));
            assert_eq!(entries.get(&name(1)), Some(&name(2)));
        }
        for longer in ["LARP_PANEL_COLOR_2", "LARP_OPT_COPY_BATCH_2", "LARP_SHADER_REPLACE"] {
            let mut changed = base.clone();
            changed.env.extend(blob_env([(OsString::from(longer), OsString::from("1"))].into_iter()));
            assert!(decode(&bytes, &changed.identity()).is_none(), "{longer} should change the identity");
        }
    }

    /// The per-frame heap pass and copy memo runtime switches (Tequila v0.5.1)
    /// change only host scheduling and caching, so toggling them keeps the
    /// warm manifest.
    #[test]
    fn heap_pass_runtime_switches_keep_the_warm_manifest() {
        let base = parts();
        let bytes = encode(&base.identity(), vec![(name(1), name(2))]);
        for (key, value) in [
            ("LARP_HEAP_PASS_PARALLEL", "0"),
            ("LARP_HEAP_PASS_TRACE_MS", "5"),
            ("LARP_COPY_MEMO", "0"),
        ] {
            assert!(RUNTIME_ONLY.contains(&key), "{key}");
            assert!(!affects_blobs(OsStr::new(key)), "{key}");
            let mut recording = base.clone();
            recording.env.extend(blob_env([(OsString::from(key), OsString::from(value))].into_iter()));
            assert_eq!(recording.identity(), base.identity(), "{key}={value} changed the identity");
            let entries = decode(&bytes, &recording.identity())
                .unwrap_or_else(|| panic!("{key}={value} invalidated the manifest"));
            assert_eq!(entries.get(&name(1)), Some(&name(2)));
        }
        for longer in ["LARP_HEAP_PASS_PARALLEL_2", "LARP_HEAP_PASS_TRACE_MS_2", "LARP_COPY_MEMO_2"] {
            let mut changed = base.clone();
            changed.env.extend(blob_env([(OsString::from(longer), OsString::from("1"))].into_iter()));
            assert!(decode(&bytes, &changed.identity()).is_none(), "{longer} should change the identity");
        }
    }

    /// A run with its data, captures and input script somewhere else (as a
    /// test harness or a second install does) keeps the manifest.
    #[test]
    fn moving_larps_own_folders_reuses_the_warm_manifest() {
        let base = parts();
        let bytes = encode(&base.identity(), vec![(name(1), name(2))]);
        let mut moved = base.clone();
        moved.env.extend(blob_env(
            [
                ("LARP_DATA_DIR", "D:\\runs\\a\\data"),
                ("LARP_CAPTURE", "\"D:\\runs\\a\\cap\""),
                ("LARP_INPUT_SCRIPT", "0:A;3:A"),
                ("LARP_DLSS_PATH", "D:\\dlss"),
            ]
            .into_iter()
            .map(|(k, v)| (OsString::from(k), OsString::from(v))),
        ));
        let entries = decode(&bytes, &moved.identity()).expect("a folder invalidated the manifest");
        assert_eq!(entries.get(&name(1)), Some(&name(2)));
        // A shader replacement folder still does.
        let mut replaced = base.clone();
        replaced.env.extend(blob_env([(OsString::from("LARP_SHADER_REPLACE"), OsString::from("D:\\r"))].into_iter()));
        assert!(decode(&bytes, &replaced.identity()).is_none());
    }

    fn name(n: u8) -> [u8; 16] {
        [n; 16]
    }

    #[test]
    fn the_file_round_trips_and_reads_safely() {
        let identity = [7u8; IDENTITY];
        let entries = vec![(name(1), name(2)), (name(3), name(4)), (name(5), name(6))];
        let bytes = encode(&identity, entries.clone());
        assert_eq!(bytes.len(), HEADER + 3 * RECORD);
        let expected: Entries = entries.iter().copied().collect();
        assert_eq!(decode(&bytes, &identity), Some(expected.clone()));
        // Sorted: one content is one file.
        assert_eq!(bytes, encode(&identity, entries.iter().rev().copied().collect()));

        // A torn last record is left out.
        let mut torn = bytes.clone();
        torn.extend_from_slice(&[9; RECORD - 1]);
        assert_eq!(decode(&torn, &identity), Some(expected.clone()));

        // Another build's, another format's, or no manifest at all.
        assert_eq!(decode(&bytes, &[8u8; IDENTITY]), None);
        let mut magic = bytes.clone();
        magic[0] ^= 1;
        assert_eq!(decode(&magic, &identity), None);
        assert_eq!(decode(&bytes[..HEADER - 1], &identity), None);
        assert_eq!(decode(&bytes[..HEADER], &identity), Some(Entries::new()));

        // Of two records of one key, the later wins.
        let mut twice = bytes.clone();
        twice.extend_from_slice(&name(3));
        twice.extend_from_slice(&name(9));
        assert_eq!(decode(&twice, &identity).unwrap().get(&name(3)), Some(&name(9)));

        // Written whole and read back.
        let nonce = std::time::UNIX_EPOCH.elapsed().unwrap_or_default().as_nanos();
        let dir = std::env::temp_dir().join(format!("larp-manifest-test-{}-{nonce}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(FILE);
        write_whole(&path, &bytes).unwrap();
        write_whole(&path, &twice).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), twice);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "no temporary file left");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn write_whole_creates_missing_parent_directories() {
        let nonce = std::time::UNIX_EPOCH.elapsed().unwrap_or_default().as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "larp-manifest-parent-test-{}-{nonce}",
            std::process::id()
        ));
        let path = dir.join("cache").join("pipelines").join("blobs").join(FILE);
        let first = b"first warm manifest".to_vec();
        let second = b"second warm manifest".to_vec();
        write_whole(&path, &first).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), first);
        write_whole(&path, &second).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), second);
        assert_eq!(
            std::fs::read_dir(path.parent().unwrap()).unwrap().count(),
            1,
            "no temporary file left"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn manifest_names_match_the_disk_format_for_every_byte() {
        for b in u8::MIN..=u8::MAX {
            let bytes = [b; 16];
            let name = to_hex(&bytes);
            assert_eq!(&*name, format!("{b:02x}").repeat(16));
            assert_eq!(hex16(&name), Some(bytes));
        }
    }

    #[test]
    fn only_32_hex_digit_keys_and_names_are_kept() {
        let key = "0123456789abcdef0123456789abcdef";
        let name = "fedcba9876543210fedcba9876543210";
        assert_eq!(hex16(key).map(|b| to_hex(&b)).as_deref(), Some(key));
        let mut entries = Entries::new();
        assert!(note_into(&mut entries, key, name));
        assert!(!note_into(&mut entries, key, name), "the same entry is no change");
        for bad in [
            "",
            "abc",
            "0123456789abcdef0123456789abcde",
            "0123456789abcdef0123456789abcdef0",
            "0123456789ABCDEF0123456789abcdef",
            "0123456789abcdef0123456789abcdeg",
            "0123456789abcdef0123456789abcd├⌐",
        ] {
            assert_eq!(hex16(bad), None, "{bad:?}");
            assert!(!note_into(&mut entries, bad, name));
            assert!(!note_into(&mut entries, key, bad));
        }
        assert_eq!(entries.len(), 1);
        assert_eq!(entries.get(&hex16(key).unwrap()).map(to_hex).as_deref(), Some(name));
    }

    /// A name with this run's own static sampler places (`super::samplers`)
    /// is never kept: the next run would find this run's blob on disk under
    /// it and pass over a pipeline whose name by then is another.
    #[test]
    fn a_name_of_this_runs_own_is_never_kept_and_drops_the_entry() {
        let key = "0123456789abcdef0123456789abcdef";
        let name = "fedcba9876543210fedcba9876543210";
        let later = "00112233445566778899aabbccddeeff";
        let mut entries = Entries::new();
        assert!(!described_into(&mut entries, key, Some(name), true), "nothing to drop");
        assert!(entries.is_empty());
        assert!(described_into(&mut entries, key, Some(name), false));
        assert!(!described_into(&mut entries, key, None, false), "no name leaves the entry");
        assert_eq!(entries.get(&hex16(key).unwrap()).map(to_hex).as_deref(), Some(name));
        // Described again under this run's own name: the older entry goes.
        assert!(described_into(&mut entries, key, Some(later), true));
        assert!(entries.is_empty());
        assert!(!described_into(&mut entries, key, None, true));
        assert!(!described_into(&mut entries, "not a key", Some(name), true));
    }

    #[test]
    fn the_decision_passes_over_only_a_listed_blob_only_pipeline_on_disk() {
        for mode in [Mode::Off, Mode::On, Mode::Verify] {
            for warming in [false, true] {
                for listed in [false, true] {
                    for on_disk in [false, true] {
                        let expected = match (mode, warming && listed && on_disk) {
                            (Mode::On, true) => Warm::Skip,
                            (Mode::Verify, true) => Warm::Verify,
                            _ => Warm::Normal,
                        };
                        assert_eq!(
                            warm_decision(mode, warming, listed, on_disk),
                            expected,
                            "{mode:?} warming={warming} listed={listed} on_disk={on_disk}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn the_switch_reads_off_verify_and_on() {
        let mode = |value: Option<&str>| parse_mode(value.map(OsStr::new));
        for off in ["0", "off", "OFF", " false ", "no", "No", "0\r"] {
            assert_eq!(mode(Some(off)), Mode::Off, "{off:?}");
        }
        assert_eq!(mode(Some("verify")), Mode::Verify);
        assert_eq!(mode(Some(" Verify")), Mode::Verify);
        for on in [None, Some("1"), Some(""), Some(" "), Some("on"), Some("TRUE"), Some("yes")] {
            assert_eq!(mode(on), Mode::On, "{on:?}");
        }
        // Not one of the words: warned of, and on.
        for bogus in ["2", "disabled", "verify-all", "\"0\""] {
            assert_eq!(mode(Some(bogus)), Mode::On, "{bogus:?}");
        }
    }

    /// The launchers' input mapping and prompts keep the warm manifest (with the switch on, the
    /// default); a description input still changes the identity.
    #[test]
    fn input_mapping_and_prompts_keep_the_warm_manifest() {
        if !inputs_left_out() {
            return;
        }
        let base = parts();
        let bytes = encode(&base.identity(), vec![(name(1), name(2))]);
        for (key, value) in [
            ("LARP_CONTROLS", "pad"),
            ("LARP_PROMPTS", "xbox"),
            ("LARP_MOUSE_CAMERA", "direct"),
            ("LARP_KEYBOARD_DRIVING", "1"),
            ("LARP_KEY_STRENGTH", "60"),
            ("LARP_VEHICLE_AUTO_CENTER", "0"),
            ("LARP_DSP_REVERB", "0"),
            ("LARP_SUBRENDER_WORKERS", "6"),
        ] {
            let mut recording = base.clone();
            recording.env.extend(blob_env([(OsString::from(key), OsString::from(value))].into_iter()));
            let entries = decode(&bytes, &recording.identity())
                .unwrap_or_else(|| panic!("{key}={value} invalidated the manifest"));
            assert_eq!(entries.get(&name(1)), Some(&name(2)));
        }
        let mut changed = base.clone();
        changed.env.extend(blob_env(
            [("LARP_SHADER_REPLACE", "1")].into_iter().map(|(k, v)| (OsString::from(k), OsString::from(v))),
        ));
        assert!(decode(&bytes, &changed.identity()).is_none());
    }

    #[test]
    fn v74_shader_opt_switches_key_the_warm_manifest() {
        let base = parts();
        let bytes = encode(&base.identity(), vec![(name(1), name(2))]);
        for key in [
            "LARP_OPT_CFG_CLEAN",
            "LARP_OPT_SELECT_TREE",
            "LARP_OPT_DEDUP_BARRIERS",
            "LARP_OPT_HOIST_HANDLES",
            "LARP_MESH_FOLD",
        ] {
            assert!(
                !RUNTIME_ONLY.contains(&key),
                "{key} must NOT be RUNTIME_ONLY (must participate in translation cache key)"
            );
            let mut toggled = base.clone();
            toggled.env.extend(blob_env(
                [(OsString::from(key), OsString::from("0"))].into_iter(),
            ));
            assert!(
                decode(&bytes, &toggled.identity()).is_none(),
                "toggling {key} must invalidate the warm manifest identity"
            );
        }
    }
}
