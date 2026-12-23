// Layer changelog: what changed in each installed game-layer build, in plain words.
// The launcher reads the build name from the play folder marker (v32 <hash>), so the sheet can
// say what the player actually got. Data lives here, not on the network; tests in
// tests/layerchangelog.test.ts. Switches keep their technical names in Advanced only.

export interface LayerGroup {
  /** short heading, e.g. "Frame generation" */
  title: string
  /** one line per user-visible change */
  items: string[]
}

export interface LayerRelease {
  /** build number, as in the installed marker (v32 -> 32) */
  version: number
  /** Fresh installs have no previous snapshot to compare. */
  addedSwitches?: string[]
  /** a short name for the release, not a marketing title */
  name: string
  /** one sentence for the card and the release note */
  summary: string
  groups: LayerGroup[]
}

/** newest first. Keep user-facing wording; no addresses, hashes or title data. */
export const LAYER_RELEASES: LayerRelease[] = [
  {
    version: 74,
    addedSwitches: [
      'LARP_OPT_CFG_CLEAN',
      'LARP_OPT_SELECT_TREE',
      'LARP_OPT_DEDUP_BARRIERS',
      'LARP_OPT_HOIST_HANDLES',
      'LARP_MESH_FOLD',
    ],
    name: 'v74 DXIL shader optimizer pack & Causeway 3.0.0 Clean Slate',
    summary: 'Causeway 3.0.0 introduces the clean-slate modular V3 launcher with a single tonal design system, zero startup flash, accurate crash-streak detection, and registers Layer v74 DXIL shader optimizer passes plus opt-in NVIDIA wave-32 mesh count folding. First launch rebuilds translated shaders once.',
    groups: [
      { title: 'Layer v74 DXIL shader optimizer (rebuilds shader cache once)', items: ['Clean up simple diamond and linear-block control flow graphs (LARP_OPT_CFG_CLEAN).', 'Fold redundant select trees (LARP_OPT_SELECT_TREE) and deduplicate consecutive identical barriers (LARP_OPT_DEDUP_BARRIERS).', 'Hoist loop-invariant heap handles out of shader loops (LARP_OPT_HOIST_HANDLES).', 'Add opt-in NVIDIA wave-32 mesh count fold (LARP_MESH_FOLD, from larpcity 5c02896c).'] },
      { title: 'Causeway 3.0.0 Clean-Slate Launcher V3', items: ['Replace the 6-layer 284 KB stylesheet pile and 9,200-line monolith with a single crisp tonal design system (v3.css) and modular v3/ TypeScript architecture.', 'Eliminate white startup flash by hiding the window until the first V3 frame paints, while preserving the dark Windows 11 borderless frame fix.', 'Fix false crash-streak banners so Alt+F4 and killed processes are never misclassified as crashes.'] },
    ],
  },
  {
    version: 73,
    addedSwitches: [
      'LARP_PRELUDE_COPIES',
      'LARP_GLOBAL_TABLE_STRIPES',
    ],
    name: 'v73 performance switches, copy-slabs default fix, zero warnings and launcher polish',
    summary: 'Causeway 2.19.0 / layer v73 switches the default LARP_COPY_SLABS mode from "verify" to "1" to drop sampled zero-check and double-read CPU overhead, registers opt-in inline prelude buffer copies and 64-stripe global descriptor-table locking, flags broken Intel Arc A750/A770 driver 32.0.101.9261, polishes the Glass Coast launcher, and clears all launcher compiler warnings.',
    groups: [
      { title: 'Layer v73 performance switches', items: ['Switch default LARP_COPY_SLABS from "verify" to "1" to remove sampled zero-check and double-read CPU overhead.', 'Register opt-in LARP_PRELUDE_COPIES for inline plain buffer drains (<2 MiB; <32 MiB on NVIDIA) on the graphics submission.', 'Register opt-in LARP_GLOBAL_TABLE_STRIPES for a 64-stripe per-block global descriptor-table lock.'] },
      { title: 'Glass Coast launcher polish', items: ['Gate the ReBAR + Buffer Radix synergy on VRAM under 16 GiB when LARP_FED_DIRECT is auto/unset, and warn with a 1-click fix when LARP_COPY_SLABS="verify".', 'Account for LARP_COPY_SLABS_CARD_MB (default 1024 MiB) and 64 MiB directslab slabs in VRAM headroom, using the detected primary screen resolution as fallback.', 'Keep PS5 Native highlighted when LARP_DS_BT_BUFFER_MS is unset (default 64 ms), eagerly populate the rail GPU/VRAM badge on boot, and add Hitch Coach tips for copy-slab verify mode and frequent FG continuity resets.'] },
      { title: 'PC Setup and build health', items: ['Flag Intel Arc A750/A770 driver 32.0.101.9261 as a known broken driver warning in PC Setup.', 'Eliminate all 11 compiler warnings in launcher/src-tauri.'] },
    ],
  },
  {
    version: 72,
    addedSwitches: [
      'LARP_GPU_COUNTERS',
      'LARP_DS_BT_BUFFER_MS',
      'LARP_DS_BT_MIN_RATE',
      'LARP_DS_RUMBLE_SYNTH',
      'LARP_DS_LOW_BATTERY_PULSE',
      'LARP_DS_IDLE_MINUTES',
    ],
    name: 'Glass Coast launcher, DualSense Live Deck, GPU counter guard and BT haptics polish',
    summary: 'Causeway 2.18.0 redesigns the launcher with the translucent Glass Coast aesthetic, adds a live Pre-Launch Flight-Check Guard, stacked VRAM Headroom Bar, Post-Session Hitch Coach, DualSense Live Deck with live USB/BT/battery telemetry, and registers Layer v72 switches for Windows GPU VRAM counter polling and low-latency wireless DualSense controls.',
    groups: [
      { title: 'DualSense wireless and haptics', items: ['Lower default Bluetooth haptics buffer from 255 ms to 64 ms (LARP_DS_BT_BUFFER_MS) with a minimum report-rate guard and 10 s recovery (LARP_DS_BT_MIN_RATE).', 'Add opt-in ducked USB/BT rumble synthesis (LARP_DS_RUMBLE_SYNTH), default-on low-battery lightbar pulse at <= 15% (LARP_DS_LOW_BATTERY_PULSE), and opt-in wireless idle auto-power-off ignoring gyro noise (LARP_DS_IDLE_MINUTES).'] },
      { title: 'Performance diagnostics and overlay detection', items: ['Add opt-in 10 s Windows GPU counter polling that warns when other apps consume >=300 MiB VRAM (LARP_GPU_COUNTERS).', 'Expand PC Setup overlay detection to flag Discord, Steam, OBS and NVIDIA overlays alongside RTSS and MSI Afterburner.'] },
      { title: 'Glass Coast launcher innovations', items: ['Refresh the Vodka-derived UI with dark-glass elevated surfaces, tabular numerals, pill rail active indicator and GPU/driver footer badge.', 'Add Pre-Launch Flight-Check Guard with 1-click conflict fixes, live stacked VRAM Headroom Bar, Post-Session Hitch Coach and DualSense Live Deck with 1-click feel presets.'] },
    ],
  },
  {
    version: 71,
    addedSwitches: ['LARP_TITLE_PRIORITY_MAX'],
    name: 'Directslab black-screen fix, Blackwell RT guard, PSO first-bind lock and UI polish',
    summary: 'Fix v70 directslab non-zero slab offset and slice room bugs causing black screens and constant aliasing, silence per-frame raw-stamp log spam, disable RT BLAS compaction by default on RTX 50 Blackwell GPUs with a pinned-reader guard, port a 64-stripe FirstBind PSO lock and expanded 196,608 dynamic descriptor SINGLES, cap title job thread priority on <=12-thread pools, disable the legacy F10 overlay by default, and polish Native Settings XML and Launcher UI toggles.',
    groups: [
      { title: 'Rendering, ray tracing and stability', items: ['Fix v70 directslab non-zero slab offset and slice room bugs across copy and capture paths (eliminating black screen and constant aliasing).', 'Silence per-frame LARP_RR_RAW_STAMP_VERDICT log spam during steady play.', 'Default RT BLAS compaction off on RTX 50 Blackwell GPUs and add a pinned-reader safety guard for compacted BLAS handles.', 'Port 64-stripe FirstBind PSO lock (prevents NVIDIA concurrent first-bind crashes under deferred command lists) and expand dynamic descriptor SINGLES from 131,072 to 196,608 while keeping total heap size unchanged.'] },
      { title: 'CPU scheduling, upscaling and mods', items: ['Cap title job thread priority at Normal on <=12-thread pools while keeping audio threads time-critical (LARP_TITLE_PRIORITY_MAX).', 'Use exact integer DLSS jitter phase counts and wire the mods.rs library loader.'] },
      { title: 'Overlays, Native Settings and Launcher UI', items: ['Disable the legacy F10 overlay by default (VISE and Native Settings stay active; opt back in with LARP_MENU=1).', 'Show true On/Off toggles and resolved default labels in both Native Settings XML and the Launcher UI, with Play-page grid and declutter fixes.'] },
    ],
  },
  {
    version: 70,
    addedSwitches: ['LARP_LOAD_VEC', 'LARP_PHI_FORWARDERS', 'LARP_CBV_REMAT', 'LARP_LOCAL_SCHED', 'LARP_FUSE_CBV_ROWS', 'LARP_BUFFER_RADIX', 'LARP_FED_DIRECT', 'LARP_REBAR_UPLOADED', 'LARP_RAM_TRIM', 'LARP_CAS_SHARPEN', 'LARP_HDR_AUTO', 'LARP_DLSS_REACTIVE'],
    name: 'DXIL shader optimizer, lock-free buffer radix, ReBAR directslab, CAS and auto-HDR',
    summary: 'Port five generic DXIL bitcode optimizer passes for higher GPU throughput, lock-free 64 KiB buffer radix lookup, ReBAR 4 MiB direct-slab uploads, opt-in cold shader-cache RAM trimming, AMD FidelityFX CAS default sharpening, Windows HDR auto-toggle, and decoupled DLSS-SR reactive mask support from larp-more-better v0.8.1. First launch rebuilds translated shaders once.',
    groups: [
      { title: 'DXIL shader optimizer (rebuilds shader cache once)', items: ['Vectorize contiguous scalar raw-buffer loads and propagate proven 8/16-byte alignment (LARP_LOAD_VEC) and fuse adjacent scalar constant-buffer rows (LARP_FUSE_CBV_ROWS).', 'Reduce register spills and GPU latency with 0-ULP PHI-forwarder folding (LARP_PHI_FORWARDERS), high-pressure host-CBV rematerialization (LARP_CBV_REMAT), and latency-aware intra-block load/ALU scheduling (LARP_LOCAL_SCHED).'] },
      { title: 'CPU draw path and memory efficiency', items: ['Replace contended GPU buffer-table map locks with a lock-free 2-level 64 KiB radix page table and thread-local cache (LARP_BUFFER_RADIX).', 'Sub-allocate small fed buffers in 4 MiB ReBAR GPU_UPLOAD slabs on cards under 16 GiB VRAM (LARP_FED_DIRECT) and add opt-in incremental VirtualUnlock trimming for cold mapped shader-cache pages (LARP_RAM_TRIM).'] },
      { title: 'Picture quality and HDR', items: ['Default upscaler sharpening to AMD FidelityFX CAS when LARP_SHARPEN_MODE is unset (LARP_CAS_SHARPEN) while keeping HDR safety and idle trimming.', 'Automatically turn Windows HDR on for the chosen monitor when LARP_HDR=1 and restore it on exit only if this run enabled it (LARP_HDR_AUTO).', 'Decouple opt-in DLSS Super Resolution reactive/transparency mask binding (LARP_DLSS_REACTIVE) from Ray Reconstruction masks and accept LARP_RR_PRESET as an alias for LARP_DLSS_RR_PRESET.'] },
    ],
  },
  {
    version: 69,
    addedSwitches: ['LARP_VRAM_TRIM', 'LARP_MID_TIER_COMPACT', 'LARP_COMMIT_GIVE_BACK', 'LARP_CARD_POOL', 'LARP_UPSCALER_ROOM_MB', 'LARP_DLSS_SR_IDLE_RELEASE', 'LARP_LOW_MEMORY', 'LARP_KEPT_FLOOR_MB', 'LARP_KEPT_RAM_GATE', 'LARP_RT_OWN_COMPACTION', 'LARP_RT_SPARE_SLABS', 'LARP_RT_TRANSIENT_POOL', 'LARP_GATHER_BARRIERS'],
    name: 'Beer RR motion fix, VRAM leak fix and Streamline FG recovery',
    summary: 'Fix Beer RR stale surface-guide correlation during camera motion, fix a monotonic fed-CBV prelude slab VRAM leak, port larp-more-better v0.8.1 VRAM trimming, live texture-heap compaction and RT optimizations, stop Streamline result-39 frame-gen storms, and fix preset conflicts.',
    groups: [
      { title: 'Beer RR and Ray Reconstruction', items: ['Match Beer RR glass and water surface captures by exact BootFrame key instead of a 4-frame lag window so moving cameras and cars never reuse stale glass guides.', 'Keep multi-frame prepass ray bindings across concurrent recording threads, wire opt-in MotionVectorsReflection (LARP_RR_RAW_SPECMV), require exact render size for RR feature reuse, run mask_combine before guide decode, and stop transient secondary G-buffer binds from hijacking the main G-buffer.'] },
      { title: 'VRAM leak fix and LMB v0.8.1 optimizations', items: ['Fix an unbounded VRAM leak in fed-CBV prelude snapshots that orphaned 64 KiB device-local slabs across command-list resets during long sessions.', 'Port live 32 MiB texture-heap compaction (LARP_MID_TIER_COMPACT), full age-tiered background VRAM trimming of cold textures, shadow buffers, kept mips and empty heaps (LARP_VRAM_TRIM), OOM reclaim and retry (LARP_COMMIT_GIVE_BACK), small device-local buffer pooling (LARP_CARD_POOL), idle DLSS-SR release and 512 MiB FG placement headroom (LARP_UPSCALER_ROOM_MB).', 'Port static ray-tracing BLAS compaction (LARP_RT_OWN_COMPACTION), RT optimization and scratch reuse passes, bounded RT spare slabs and transient pool, and fix RT staging slot retention and over-budget mip hole-crediting on 16 GB cards.'] },
      { title: 'Frame generation and launcher presets', items: ['Back off repeated Streamline result-39 refusals, stop same-frame multi-call step-down spam, release FG buffers on sustained VRAM exhaustion, and restore full FG multiplier once VRAM headroom returns.', 'Remove LARP_RT_PRESET=fast and LARP_RT_ULTRA=crisp conflicts from Balanced and Ultra presets and cap kept mip presets to 512 MiB (256 MiB on Low with LARP_ALIAS_SHARE=1).'] },
    ],
  },
  {
    version: 68,
    addedSwitches: ['LARP_RR_SANITIZE_COLOR', 'LARP_DLSS_RR_MASK', 'LARP_DLSS_JITTER_32'],
    name: 'Beer RR 1:1 fix, shader compiler correctness and launcher cleanup',
    summary: 'Fix Beer RR descriptor alignment, Environment BRDF, reactive/firefly mask combine, NGX exposure/Preset F and surface guides; fix shader WAR barrier and uniform promotion bugs; simplify launcher presets and hide developer rollback switches by default.',
    groups: [
      { title: 'Beer RR and Ray Reconstruction', items: ['Fix RR guide decode descriptor slot alignment (VIEWS=11, UAVs at slots 6..10) so albedo, normals/roughness, specular and hit distance land in the right outputs.', 'Port Environment BRDF specular albedo (new default), InColor NaN/Inf sanitization (LARP_RR_SANITIZE_COLOR), reactive/transparency/firefly bias mask (LARP_DLSS_RR_MASK), RR exposure contract, driver-gated Preset F, 32-phase jitter floor (LARP_DLSS_JITTER_32), G-buffer depth pairing and water/glass surface guide recovery from larp-more-better v0.8.1.', 'Guard Full-detail reflections so it skips table patching when Beer RR raw is requested instead of breaking raw arming.'] },
      { title: 'Shader compiler and stability', items: ['Fix WAR TGSM barrier elimination and non-uniform cbuffer/handle promotion in the shader optimizer, guard exchange bank TGSM size, and remove broken LARP_FINITE_BLOOM and LARP_SHARPEN_HDR_HIGHLIGHTS.', 'Default LARP_SAMPLER_UPSCALER_BIAS off to avoid unvalidated aggressive LOD bias shimmer; fix Streamline start-skip, cold PSO TOCTOU race, DXCache probe/retrim locking, FSR early-exit reset, external MFG cap, waits headroom hook and DirectStorage priority parsing.'] },
      { title: 'Launcher presets and switches', items: ['Replace overlapping preset controls with three clean tiers (Low, Balanced, Ultra) with Beer RR built into Balanced and Ultra (preserving Streamline/FG and enforcing LARP_ALIAS_SHARE=0) and fix bright Windows 11 border lines on the launcher frame.', 'Hide ~370 internal developer/rollback switches behind a Developer filter pill while keeping all switches searchable via Search and Ctrl+K.'] },
    ],
  },
  {
    version: 67,
    addedSwitches: ['LARP_FULL_REFLECTIONS', 'LARP_MNK_TOLERANT', 'LARP_SAMPLER_UPSCALER_BIAS', 'LARP_RR_CAMERA_RH', 'LARP_RR_DECODE_RING', 'LARP_VRAM_PRESSURE'],
    name: 'Morning upstream fixes, RR guide ring and streaming pressure',
    summary: 'Port the morning fork fixes from VODKA, Mothercore, larpcity, Shiraz and act-mandy, plus full-detail reflections, tolerant bindings, an RR guide output ring and streaming memory pressure from larp-more-better v0.8.1.',
    groups: [
      { title: 'Picture and Ray Reconstruction', items: ['Full-detail reflections trace on the full grid at every quality level (LARP_FULL_REFLECTIONS, off by default); texture sharpness and 16x anisotropic filtering are exposed.', 'The RR guide decode output ring is sized by VRAM and render size, and transient decode misses fall back without latching RR broken.', 'DLSS jitter phases round up to NVIDIA\'s 18 Quality and 24 Balanced phases; DLSS-G frees its resources when turned off; effective frame generation suspends adaptive pacing and VSync holds.'] },
      { title: 'Loading, memory and stability', items: ['Streaming texture pressure adapts detail under sustained allocation refusals or over-target card use with hysteresis and recovery (LARP_VRAM_PRESSURE, on by default).', 'Driver-cache settle after pipelines, FSR history reset after skipped/failed dispatches, DirectStorage memory-refused read retries, missing MicrosoftGame.config fallback and HDR display selection.', 'Shared xasync monitor snapshots, null XTaskQueueGetPort guard and achievements token out-pointer.'] },
      { title: 'Input and launcher', items: ['Tolerant bindings.ini startup keeps keyboard and mouse on past one bad line (LARP_MNK_TOLERANT, on by default), and MB4/MB5/BKSP aliases work.', 'Raw mouse reclaim after overlays, settings menu inline comments preserved, and unreadable launcher.json bytes backed up before overwrite.'] },
    ],
  },
  {
    version: 66,
    name: 'Steady DualSense triggers at full press',
    summary: 'A DualSense trigger held at its end now stays full until let back below 80% of its travel, so trigger resistance and vibration cannot make the throttle flicker or the automatic gearbox shift by itself.',
    groups: [
      { title: 'Input', items: ['DualSense triggers read full at 95% of their travel, and once a trigger reaches its end it stays full until released past 80%, on both the HID and SDL pad paths.', 'Pulls that never reach the end stay proportional; LARP_DS_FULL_PRESS=0 restores the raw travel.'] },
    ],
  },
  {
    version: 65,
    name: 'Ray Reconstruction completeness and memory-window safety',
    summary: 'Complete the DLSS Ray Reconstruction port from larp-more-better v0.8.1, keep loose memory windows clear of GPU-owned buffers, re-trim the driver cache while RAM pressure lasts, and remove two per-call allocations.',
    groups: [
      { title: 'Ray Reconstruction', items: ['Ray Reconstruction hands back to the title\'s reflection denoisers after a sustained Super Resolution fallback and returns after sixteen reconstructed frames.', 'A Ray Reconstruction failure is remembered for the whole boot even across a frame reset; raw-route failures leave the stock state alone.', 'Ray Reconstruction uses the GPU-synchronous camera, carries the last valid camera over one missed read, and clears it on reset, resize and failure.', 'A frame reset refreshes live upscaler contexts so G-buffer watching follows a live toggle.'] },
      { title: 'Memory and windows', items: ['Loose memory windows never copy bytes inside buffers the GPU owns; a buffer taken over a window retires it, and asks whose memory was taken during lookup are looked up again.', 'The driver cache is trimmed again every 30 seconds while physical RAM pressure lasts.'] },
      { title: 'Loading', items: ['XMem scatter mapping reuses a per-thread snapshot and the device-type registry name check compares without allocating.'] },
    ],
  },
  {
    version: 64,
    addedSwitches: ['LARP_MFG_BUILTIN', 'LARP_D3D12_BG_MODE', 'LARP_SAVE_RETRY', 'LARP_STORE_MIN_FREE_GB', 'LARP_LOW_RAM_GUARD', 'LARP_FRAME_PACING', 'LARP_FRAME_WAITABLE_TIMER', 'LARP_VSYNC', 'LARP_ROAD_NORMAL_GRADIENTS', 'LARP_READBACK_BOX', 'LARP_TEX_SHAPE_CACHE', 'LARP_DS_PS5_FEEL', 'LARP_DSTORAGE_INFLATE_RECLAIM', 'LARP_PANEL_KEY', 'LARP_SWAPCHAIN_BUFFERS', 'LARP_PRESENT_MAX_INFLIGHT', 'LARP_SL_PRELOAD', 'LARP_HAIR_TABLES', 'LARP_FED_CBV_SNAPSHOT', 'LARP_PROMOTED_CBV_BOUNDS', 'LARP_DRIVER_CACHE_PRESSURE_TRIM', 'LARP_FINITE_BLOOM', 'LARP_DECAL_FINITE_MATH', 'LARP_HEAP_PASS_PARALLEL', 'LARP_COPY_MEMO', 'LARP_HEAP_PASS_TRACE_MS', 'LARP_WAVEC_BARRIERS', 'LARP_FINITE_LEGACY_MUL', 'LARP_REG_OPT', 'LARP_EXCHANGE_BANKS', 'LARP_TILE_BALANCE_CLAMP', 'LARP_SOUND_LEGACY_MULS', 'LARP_COLD_PSO_EVICT', 'LARP_COLD_PSO_AFTER_S', 'LARP_DSTORAGE_LOW_IO_PRIO', 'LARP_DSTORAGE_MIP_NORMAL_PRIO', 'LARP_LOG_HITCH_DETAIL', 'LARP_FG_F9_ACCEPTED_PRESENT', 'LARP_CARD_CBV_ZERO_PAD', 'LARP_DISPLAY_MODE_ROW', 'LARP_WINDOW_MODE', 'LARP_GEOMETRY_CHUNK_MB', 'LARP_SHADER_CACHE_FAST_WRITE', 'LARP_REFLEX_CPU_SLEEP', 'LARP_CS_SPIN_FLOOR', 'LARP_SHARPEN_IDLE_TRIM', 'LARP_WARP_IDLE_TRIM', 'LARP_RR_IDLE_GUIDES', 'LARP_CREATED_HINTS_SPLIT', 'LARP_PIPELINE_LOOKUP_FAST', 'LARP_RESIDENCY_FAST_SETTLE', 'LARP_CORES', 'LARP_RR_RAW', 'LARP_RR_RAW_TITLE', 'LARP_RR_RAW_KEEP', 'LARP_RR_RAW_GUIDES', 'LARP_RR_RAW_SPECMV', 'LARP_RR_RAW_PROBE', 'LARP_RR_HIT_DISTANCE', 'LARP_RR_HIT_SOURCE', 'LARP_RR_HIT_FILTER', 'LARP_RR_DENOISER', 'LARP_RR_RT_BLEND', 'LARP_RT_ULTRA', 'LARP_RT_EXPERIMENTAL', 'LARP_RT_GI_ULTRA', 'LARP_RT_Q3_PROBES', 'LARP_RT_PROBE_ATLAS_32'],
    name: 'Beer RR raw reflections, pacing, memory and presets',
    summary: 'Port Beer RR raw reflections with DLSS Ray Reconstruction from larp-more-better v0.8.1, plus a large batch of fixes from the leading community projects: steadier frame pacing, a warm driver cache at startup, a built-in MFG unlocker, PS5 haptics, memory and streaming guards, translator fixes, and one-click hardware presets in the launcher.',
    groups: [
      { title: 'Beer RR raw reflections', items: ['Beer RR raw reflections with DLSS Ray Reconstruction are ported from larp-more-better v0.8.1: raw shader lowering, pipeline and draw hooks, hit-distance guides and title hooks sit behind the new switches.', 'RT Ultra, experimental ray tracing, Ultra GI, the Q3 probe count and the 32-cell probe atlas are exposed in the launcher.', 'The one-click Beer RR preset sets up raw reflections, DLSS Ray Reconstruction, fast ray tracing and RT Ultra crisp together.'] },
      { title: 'Pacing and presentation', items: ['Frame waits use a reusable high-resolution timer and an adaptive blocking-flip pacer that pauses during frame generation.', 'The native swap chain now uses three buffers by default, presents are bounded when frame generation is off, and Streamline no longer loads at startup unless frame generation needs it.', 'Explicit VSync with exact refresh divisors is available as an opt-in switch; the performance overlay key can be changed or turned off.', 'The built-in Multi Frame Generation unlocker offers up to 5 generated frames on newer NVIDIA cards, with the external DLL path unchanged.'] },
      { title: 'Memory and streaming', items: ['Startup holds briefly at the end of loading to warm the NVIDIA driver cache so the first 3D scene no longer stalls on multi-file cache mappings.', 'A low RAM guard gives back decoded streaming data and trims mapped driver cache views when memory pressure starts.', 'Texture read-backs copy only the requested box and rows, the texture shape cache is bounded, and DirectStorage decode failures shed queued copies and retry.', 'The texture cache store keeps 50 GB free on its drive by default, table constant views are bound to their real descriptor size, and D3D12 background work is disabled after pipelines drain.'] },
      { title: 'Rendering and input', items: ['Hair colour uploads and fed frame-heap constant buffers are snapshotted at recording time.', 'PS5 haptic feel applies automatically when a PlayStation pad is connected.', 'Road material normal gradients, screen-space derivative intrinsics and the quad-mask row are corrected in the shader translator, and sampler fallbacks are preserved.', 'Save reads retry briefly when a file is busy.'] },
      { title: 'Launcher', items: ['One-click PS5 Pro, Beer RR, High End PC and Low End hardware presets preview their changes, back up settings and can restore the previous choices.', 'A maximized window without a caption is clamped and refitted to the monitor work area when the display changes.'] },
    ],
  },
  {
    version: 63,
    name: 'Causeway window title, FSR resets and manifest folders',
    summary: 'Show Causeway in the game window title, keep a requested FSR reset for the next recorded frame, match DRED breadcrumbs by list name, and create missing folders when saving the pipeline manifest.',
    groups: [
      { title: 'Layer', items: ['The game window title now reads Americas | Causeway with the frame figures.', 'An FSR reset asked while the runtime is not ready is kept for the next recorded frame, and frame generation sees the same reset.', 'Device-removed reports match command lists by their logged name when the pointer does not match.', 'Log filters default to info even in diagnostics builds; verbose title logs need LARP_LOG=info,larp=debug.'] },
      { title: 'Pipeline cache', items: ['Saving the pipeline warm manifest creates missing parent folders instead of failing.'] },
    ],
  },
  {
    version: 62,
    addedSwitches: ['LARP_BARRIER_COMPUTE_WRITES', 'LARP_REFLEX_SLEEP_GUARD', 'LARP_RT_SHORT_SCRATCH'],
    name: 'Barrier ordering, Reflex sleep guard and RT scratch fallback',
    summary: 'Count the compute queue\'s write layouts when ordering barriers, stop Reflex pre-tick sleeps that keep hanging, use the layer\'s scratch when the title gives a ray-tracing build too little, and cap Object detail distance at 2.',
    groups: [
      { title: 'GPU ordering and memory', items: ['Compute queue unordered-access and copy-destination layouts now count as written for the order between host queues.', 'Five driver sleeps longer than 250 ms in a row stop pre-tick Reflex sleeps until the mode or frame generation changes.', 'A ray-tracing build whose title scratch range is too small runs in the layer\'s shared scratch buffer instead of being dropped; if that buffer fails, only those builds wait.', 'Object detail distance no longer offers 4, which exhausted the title\'s culling-record pool; the maximum is 2.'] },
      { title: 'Loading', items: ['NVAPI is loaded from System32 only, and a mod finds libraries beside its own DLL.'] },
    ],
  },
  {
    version: 61,
    addedSwitches: ['LARP_D16_BIAS'],
    name: 'Shadow bias units and complete streamed textures',
    summary: 'Scale the console\'s 16-bit depth bias for the host\'s 24-bit depth, and keep a complete streamed texture when a growth arrives with a level or slice missing.',
    groups: [
      { title: 'Shadows and textures', items: ['Depth bias on 16-bit shadow passes is multiplied by 256 for the host\'s 24-bit depth, removing concentric headlight shadow ripples.', 'A texture already shown complete stays on screen when a later mip growth arrives incomplete.', 'A volume texture change asks for its whole missing suffix when a gap is possible.'] },
    ],
  },
  {
    version: 60,
    addedSwitches: ['LARP_DESC_READ_YIELD', 'LARP_REFLEX_FIRST_FLIP', 'LARP_XMEM_STALE_RESERVATIONS'],
    name: 'Steadier Reflex timing and memory bookkeeping',
    summary: 'End the Reflex simulation at the first frame heap flip, prune stale XMem reservations on reuse or release, and give contested descriptor readers brief yields before sleeping.',
    groups: [
      { title: 'Timing and memory', items: ['Reflex simulation now ends at the first heap flip, with tick return for a tick that builds no frame.', 'Stale XMem reservation entries are pruned when the game reuses or successfully releases them.', 'Contested descriptor record reads yield every 16 retries from 64 to 128 spins before the 1 ms sleep.'] },
    ],
  },
  {
    version: 59,
    addedSwitches: ['LARP_ALIAS_LET_GO'],
    name: 'Old alias pool memory back after a reset',
    summary: 'After a render-scale reset, old alias pool copies that only the layer\'s mirrored descriptor slots still kept are let go, so the previous layout is freed about a second later instead of lingering beside the new one.',
    groups: [
      { title: 'Rendering and memory', items: ['The live render-scale memory spike drops: superseded alias pool heaps are freed about a second after the next reset instead of 15 to 50 seconds later.', 'In the reset stress test the peak fell from 16.8-17.0 GB to 14.9-15.3 GB against a 15.1 GB budget, and the longest frame from about 2.7-2.9 s to about 1.6-2.8 s.'] },
    ],
  },
  {
    version: 58,
    addedSwitches: ['LARP_ALIAS_SYNC', 'LARP_FG_RESET_KEPT', 'LARP_PAGER_SMALL_BUDGETS', 'LARP_MVFG_GRID_SCALE', 'LARP_DEFER_UPSCALER_RESET'],
    name: 'Steadier resets, shared memory and small cards',
    summary: 'Wait for earlier work when a shared alias texture is taken into use, show the game picture at frame-generation resets and keep small stream budgets on lowered pools.',
    groups: [
      { title: 'Rendering and memory', items: ['Shared alias copies wait for earlier work before a texture is taken into use.', 'At a camera cut or reset, direct NGX, FSR and MVFG show the game\'s own picture instead of an older generated one.', 'Streamed texture levels finish with per-slice bitmasks, cutting bookkeeping while driving.'] },
      { title: 'Settings and small cards', items: ['When the streamed memory pool is lowered, small map and interface budgets are kept and larger categories take the difference.', 'MVFG history motion is matched to the render grid after a render-scale change.', 'An opt-in switch keeps upscaler and render-scale changes for the next start instead of resetting live.'] },
    ],
  },
  {
    version: 57,
    addedSwitches: ['LARP_F10_SETTLE', 'LARP_MAP_KEYS', 'LARP_PANEL_SECONDS'],
    name: 'Steadier F10 and map controls',
    summary: 'Apply the last F10 choice once, keep keyboard map navigation and plot the F9 graph on a time axis.',
    groups: [
      { title: 'Settings and controls', items: ['F10 saves every step and applies a picture reset once you stop adjusting or close the menu.', 'A direction key takes back map navigation after using the mouse cursor.'] },
      { title: 'F9 monitor', items: ['Plot rendered frames over 6, 12 or 30 seconds. Each column keeps its slowest frame visible.'] },
    ],
  },
  {
    version: 56,
    addedSwitches: ['LARP_F10_ORDER', 'LARP_DS_RELEASE_RETRY', 'LARP_PANEL_PACING', 'LARP_MENU_SHORTCUT', 'LARP_SHORT_SPIN', 'LARP_DS_NOTCH', 'LARP_SAMPLER_FILL', 'LARP_WHEEL_RELEASE', 'LARP_PAD_POLL_MS', 'LARP_WARM_SESSION', 'LARP_PANEL_SENSORS', 'LARP_WINDOW_REPORT'],
    name: 'In-game settings',
    summary: 'Edit F10 choices on Play, inspect frame intervals in F9 and retry missed DualSense trigger resets.',
    groups: [
      { title: 'F10 settings', items: ['Review a change before you save it. Undo restores the entire previous file.', 'F10 respects a final default if a setting occurs twice.', 'Move the menu to F6 if another tool needs F10.'] },
      { title: 'F9 monitor', items: ['Add frame intervals from the FPS monitor layout editor. The row names the source and the sample count.','Read temperature and power on a supported NVIDIA card.', 'Choose between yielding and a busy wait in Performance.', 'Compare p99 output gaps and review long intervals against the starting frame cap.'] },
      { title: 'Controller', items: ['Try faster controller sampling for active play.', 'Retry a dropped trigger reset when a DualSense connects or disconnects.', 'Try an R2 throttle notch while driving.'] },
    ],
  },
  {
    version: 55,
    addedSwitches: ['LARP_FENCE_TARGET', 'LARP_URGENT_READS', 'LARP_STREAMED_RANGES', 'LARP_UPLOAD_CURSOR', 'LARP_SHADOW_EDGES', 'LARP_NGX_OVERLAP', 'LARP_PAD_TUNE', 'LARP_PAD_FACE', 'LARP_DPAD_KEYS', 'LARP_PAD_VIBRATION', 'LARP_KEY_PROMPTS', 'LARP_WC_CHARGES', 'LARP_HISTORY_BOM'],
    name: 'Controller tuning and shorter waits',
    summary: 'Preview the controller response, adjust drifting sticks and remap button pairs before you play.',
    groups: [
      { title: 'Controls', items: [
        'Adjust vibration from silent to full power without changing trigger resistance or game audio.',
        'In Controls, choose Test and tune to see the raw and filtered motion. Set a threshold for each stick and one for the triggers. Smooth ramps back up to full travel.',
        'Swap A and B or X and Y on a controller, including in F10. The built-in keyboard layout can use left Alt and WASD for the D-pad.',
        'Use keyboard icons, Xbox buttons or PlayStation symbols all the time. Live follows each device change. At startup chooses a controller once.',
      ] },
      { title: 'Graphics and loading', items: [
        'A blocking graphics wait can finish at its own published signal, even with later work still pending.',
        'Urgent reads win equal service ties. The layer can reuse placement ranges and avoid checking settled texture uploads twice.',
        'On AVX2 processors, GPU writeback can skip a temporary list of changed ranges.',
        'Direct NGX 4× accounts for work done during the first flip when spacing the remaining pictures.',
        'Pipeline history keeps the first entry in a file saved with a UTF-8 marker. Failed heap requests no longer inflate the memory counters.',
      ] },
    ],
  },
  {
    version: 54,
    addedSwitches: ['LARP_ALIAS_SWEEP', 'LARP_NGX_HANDOFF', 'LARP_PRESENT_GAPS', 'LARP_SCALE_NAMES', 'LARP_CRASH_RECORD', 'LARP_REFLEX_SLEEP'],
    name: 'Smoother direct NGX timing',
    summary: 'Space the first picture of each generated group and inspect submission gaps during play or after quitting.',
    groups: [
      { title: 'Frame delivery', items: [
        'On the dedicated NGX queue, the pacer spaces the next group after the real picture. Turn off Space NGX groups to restore immediate submission.',
        'Under Graphics, Adaptive Reflex wait lets the game start a tick while the queue is empty. On is still the default.',
        'Output gaps in FPS monitor and Console measure calls made by the layer with NGX, FSR or MVFG. Streamline handles its intermediate frames internally.',
      ] },
      { title: 'Setup and recovery', items: [
        'Use F10 mode names or numbers for render scale. The launcher shows the corresponding render dimensions.',
        'With Pack alias copies on, a faster memory layout search skips blocked locations during setup and resets.',
        'A crash report and its header are written together when possible, even if several threads fail at once.',
      ] },
    ],
  },
  {
    version: 53,
    addedSwitches: ['LARP_PAGING_SHED', 'LARP_TRIGGER_KEYS', 'LARP_GAS_RISE_MS'],
    name: 'Driving controls and memory pressure',
    summary: 'Tune how W accelerates and how hard Z and X press the triggers. Both options start off.',
    groups: [
      { title: 'Mouse + keys', items: [
        'In Controls, turn on adjustable triggers. Hold Z for LT or X for RT, then use − or +. The bars show each level. Shoulder swap moves to B.',
        'With keyboard driving on, choose how long W takes to reach full gas. Release W or brake with S to cut it instantly.',
        'Bottom notices now follow the shape of the game window, including on remote displays.',
      ] },
      { title: 'Video memory', items: [
        'After a long texture wait near the Windows memory budget, the layer can release idle cached memory sooner.',
      ] },
    ],
  },
  {
    version: 52,
    addedSwitches: ["LARP_SL_FRESH_OPTIONS", "LARP_PRESSURE_RELIEF", "LARP_DESCRIPTOR_FAST", "LARP_VISE", "LARP_F9_GUIDE", "LARP_WARM", "LARP_BUFFER_GUARD", "LARP_MENU", "LARP_LIVE_MOUSE", "LARP_BUILTIN_BINDINGS", "LARP_CONTROLS", "LARP_NS_XML", "LARP_NS_LIVE", "LARP_MENU_COAST", "LARP_OVERLAY_DIRECT", "LARP_OVERLAY_FIT", "LARP_PROXY_REPORT", "LARP_MENU_KEYS", "LARP_MENU_PAD", "LARP_PERF_PAD", "LARP_PAD_LOST_NOTICE", "LARP_CARD_COPY_INDEX", "LARP_DLSS_RR_PRESET", "LARP_GYRO_AIM", "LARP_PANEL_CORNER", "LARP_PANEL_COLOR", "LARP_PANEL_SCALE", "LARP_PANEL_OPACITY", "LARP_PANEL_SMALL_DETAIL", "LARP_PANEL_ROWS"],
    name: "Frame pacing and in-game controls",
    summary: "F9 explains drops to 1×. Press F10 for live mouse and aim speed.",
    groups: [
      { title: "Playing", items: [
        "In FPS monitor, drag the panel into place. Try the shorter graph or rates layout and set the background, size and shade.",
        "Shift + F9 hides or restores the last meter. Ctrl + F9 resets the graph and lows without changing views.",
        "The monitor shows p95 frame time, available video memory and a recent Reflex PC median when enabled.",
        "F10 fits the current display. Larger labels and a dot mark the active choice. Turn off High-contrast F10 to use the plum colors.",
        "In F10, Backspace or X on a pad resets the current setting. Press it again to undo. Enable View + Menu to open it from a pad.",
        "Gyro aim adds fine control to the right stick while you hold L2 or LT on foot. It starts off and needs an SDL3 motion pad.",
        "Mouse + keys has a built-in layout. The launcher shows bindings for driving, flying and puzzle controls.",
      ] },
      { title: "Rendering", items: [
        "Choose 3840×1080 or 2560×1080 in Graphics for a lighter ultrawide output. Set the Ray Reconstruction model separately.",
        "Streamline retries after a pause request fails. It still waits between memory retries.",
        "At the Windows memory limit, idle ray tracing pages can be released and old textures can drop sooner.",
        "Small graphics updates avoid a temporary allocation. Repeated buffer requests count once toward the preparation budget.",
      ] },
      { title: "Starting again", items: [
        "Auto can warm previous requests and draws once enough play history exists. Select All if a new area stutters.",
      ] },
    ],
  },
  {
    version: 51,
    addedSwitches: ["LARP_PLACED_RT", "LARP_ALIAS_OWN", "LARP_ALIAS_HEADROOM", "LARP_RT_DECODE_POOL", "LARP_MIPS_CPU_DETILE_ONCE", "LARP_DSTORAGE_DIRECT_MIP", "LARP_BUFFER_SEQ_ISOLATE", "LARP_IA_DEDUP", "LARP_RR_FEATURE_RESET", "LARP_RT_INSTANCE_SANITIZE", "LARP_NGX_RELEASE_ASYNC", "LARP_RAIN_ATMOSPHERE_SYNC", "LARP_MENU_SIDES", "LARP_SL_PICTURE_EXTENT"],
    name: "Streaming and ray tracing",
    summary: "This build changes how textures and ray tracing data use video memory.",
    groups: [
      { title: "Rendering", items: [
        "On RTX 50 cards, render targets can use dedicated heaps. Some formats get separate storage when there is room.",
        "The layer reuses decoded data, skips repeated draw setup and reads compatible texture data directly.",
        "Rain now follows weather changes more closely. Optional 16× texture filtering stays off unless you select it.",
      ] },
    ],
  },
  {
    version: 50,
    addedSwitches: ["LARP_COPY_SLABS_LATE_FIX", "LARP_RR_KEEP_USABLE_GBUFFER", "LARP_RR_GBUFFER_LOG_MS", "LARP_CARDMEM_REPORT", "LARP_HITCH_UNATTRIBUTED", "LARP_SL_TOKEN_CACHE", "LARP_RR_HOLD_FRAMES", "LARP_UI_AREA_FILTER", "LARP_SL_STALL_RESTART", "LARP_DSTORAGE_SPLIT_RETRY", "LARP_DRIVER_CACHE_WARM", "LARP_NVPROFILE_PRESERVE_HEAP", "LARP_WORKER_STACK_MB"],
    name: "Recovery and diagnostics",
    summary: "This build watches frame generation stalls and records more detail about hitches.",
    groups: [
      { title: "Playback", items: [
        "The layer can restart stalled Streamline generation and keep usable inputs for Ray Reconstruction.",
        "Large interface images get area filtering. Storage reads can retry in smaller parts.",
        "New diagnostics separate unaccounted time from known stalls.",
      ] },
    ],
  },
  {
    version: 49,
    addedSwitches: ["LARP_HDR_UI_PREMULT", "LARP_MIPS_COMPLETE_REPAIR", "LARP_WATCH_AFTER_WRITE", "LARP_PIECES_OVERLAP_REPORT", "LARP_BUDGET_FIT", "LARP_LAYOUT_CACHE"],
    name: "HDR and texture repairs",
    summary: "Extra HDR sharpening is off again to avoid halos around bright edges.",
    groups: [
      { title: "Picture", items: [
        "Translucent HDR menus get a blending correction. The earlier highlight option remains available.",
        "Texture repairs consider missing mip levels. Video memory planning now has a cap on extra headroom.",
      ] },
    ],
  },
  {
    version: 48,
    addedSwitches: ["LARP_SHARPEN_HDR_HIGHLIGHTS", "LARP_PAGER_SLOT_REST"],
    name: "HDR highlights and memory reuse",
    summary: "A test build introduced highlight protection for the HDR sharpener.",
    groups: [
      { title: "Picture", items: [
        "The sharpening change was switched off by default in v49. Reusable memory slots can wait between uses.",
      ] },
    ],
  },
  {
    version: 47,
    addedSwitches: ["LARP_QUAD_FAINT_HIDE", "LARP_KEPT_HOLE_CREDIT", "LARP_DROP_HOLD_MS", "LARP_TITLE_WINDOW"],
    name: "Texture stability",
    summary: "A short hold helps avoid unnecessary texture swaps during movement.",
    groups: [
      { title: "Graphics", items: [
        "The layer can keep a texture briefly when a lower level is requested. It also handles faint quad fades and gaps in retained textures.",
      ] },
    ],
  },
  {
    version: 46,
    addedSwitches: ['LARP_NGX_PACING', 'LARP_FG_REPORT', 'LARP_FPS_MONITOR', 'LARP_PERF_OVERLAY', 'LARP_WARM_PROFILES', 'LARP_RETIRE_GROUPS', 'LARP_PIPELINE_WORKERS', 'LARP_XMA_BLOCK_COPY', 'LARP_COOP_SESSION', 'LARP_DS_BT_HAPTICS', 'LARP_PAD_MIXER_GUARD'],
    name: "Smoother direct NGX frame delivery",
    summary: "Direct DLSS generation can now present on a separate queue. The launcher also gets more detail about Streamline sessions.",
    groups: [
      { title: "FPS monitor", items: [
        "Press F9 twice from Off for rendered and reported output rates, a frame-time plot, lows, CPU, GPU and local video memory.",
        "Choose a starting view in the launcher. Set FPS monitor to Off for the old cycle and no extra frame time log lines.",
      ] },
      { title: "Frame generation", items: [
        "Choose NGX and a multiplier before starting. Supported configurations space frames from GPU completion, with a fallback to the original queue.",
        "Streamline reports how often it returned one frame and whether the game had focus at each report. Session history shows the sample counts.",
      ] },
      { title: "Pipelines and sound", items: [
        "Switching settings or builds can reuse up to four matching warm indexes. Shader cache keys stay the same.",
        "The layer checks groups of GPU objects together when deciding which are safe to release.",
        "Decoded XMA samples copy in blocks at normal volume. Custom gain keeps the previous mixer.",
      ] },
      { title: "Controllers", items: [
        "DualSense haptics can play over Bluetooth when haptics and rumble are enabled. Wired USB audio takes priority. Turn off Bluetooth haptics for standard rumble.",
        "Idle pads no longer need a copy of each audio block. A busy pad can skip one effect block so game audio keeps moving.",
      ] },
      { title: "Co-op", items: [
        "The bundled play scripts restore your previous server and autojoin choices when a co-op session ends.",
      ] },
    ],
  },
  {
    version: 45,
    addedSwitches: ['LARP_ANISOTROPY'],
    name: "Optional texture filtering",
    summary: "Set a minimum anisotropy for angled textures in Play → Game settings → Graphics. Original keeps the existing image.",
    groups: [
      { title: "Texture filtering", items: [
        "Choose 2x, 4x, 8x or 16x for dynamic texture samplers that already use anisotropic filtering. Higher values can cost GPU time.",
        "Point taps, comparison filters, minimum and maximum filters, static samplers and shader cache keys stay unchanged.",
      ] },
    ],
  },
  {
    version: 44,
    name: "Corrections to the memory, readback and haptics guards",
    summary: "Fixes edge cases from the v43 guards: motor stops keep the DualSense stop flag, zero-budget pressure figures clear completely, and readback resend counters report both facts.",
    groups: [
      { title: "Controllers", items: [
        "DualSense reports that change running motors back to zero send the stop flag (0x03) again, while trigger and light-bar reports with motors already still keep audio haptics on. LARP_DS_HAPTICS_FLAGS=0 still restores 0x03 on every report.",
      ] },
      { title: "Memory and readbacks", items: [
        "A zero VRAM budget clears the cached pressure figures (0 MB use and budget) instead of leaving older figures behind, and the account line reports no figures; LARP_CARDMEM_ZERO_BUDGET=0 restores the old arithmetic.",
        "A readback close that resends an unsettled upload counts the resend even when the same close also finds a CPU write, and keeps the no-copy write count for that case.",
      ] },
    ],
  },
  {
    version: 43,
    name: "Cleaner memory pressure, readbacks and DualSense haptics",
    summary: "Readback uploads take their bytes and hash together, a zero VRAM budget no longer reads as always over target, and DualSense audio haptics stay on while its motors are still.",
    groups: [
      { title: "Stability and memory", items: [
        "A driver or Wine reporting 0 MB of VRAM budget no longer counts as always over target: texture heaps can grow and memory pressure is not latched over. LARP_CARDMEM_ZERO_BUDGET=0 restores the old arithmetic.",
        "Readback uploads snapshot title memory and its hash under the seqlock, retrying after a CPU landing and sending once more at the next close if still unsettled. LARP_READBACK_UPLOAD_SNAPSHOT=0 restores the old single read.",
      ] },
      { title: "Controllers", items: [
        "DualSense output reports set the rumble-emulation and audio-haptics-off flags only while a motor runs or in the release report, so trigger and light-bar reports with still motors keep USB audio haptics playing. LARP_DS_HAPTICS_FLAGS=0 restores 0x03 on every report.",
      ] },
    ],
  },
  {
    version: 42,
    name: "Steadier HDR picture",
    summary: "Linear-HDR DLSS output is left unsharpened by default so the light HDR sharpening pass cannot blow bright lamps and windows into bloom bursts; SDR sharpening is unchanged.",
    groups: [
      { title: "Picture", items: [
        "The light default sharpening (0.2) no longer runs on DLSS linear-HDR output: NIS/CAS has no local radiance ceiling and could turn bright lamps and windows into white-blue bloom bursts under HDR10. SDR output stays sharpened lightly by default.",
        "LARP_SHARPEN_HDR_SAFE=0 (or uncommenting its line in launch.ps1) restores the old linear-HDR sharpening pass exactly.",
      ] },
    ],
  },
  {
    version: 41,
    name: "Leaner pipeline setup and DirectStorage memory release",
    summary: "Live pipeline creation reuses identical graphics states, pending pipeline records stay compact until kept, and queued decoded DirectStorage blocks are released when a file closes.",
    groups: [
      { title: "Performance and memory", items: [
        "Live pipeline creation keeps the eight most recent identical graphics states per thread and shares them instead of rebuilding, while recorded streams, keys and shader selection stay unchanged.",
        "Pending pipeline records no longer reserve space for a full built pipeline while they wait; the built result is allocated only when a successful pipeline is kept, so skipped startup work uses far less memory.",
        "Closing a DirectStorage file now frees decoded blocks still waiting in the writer queue, while persisted data, open files and a second open of the same archive are untouched.",
      ] },
    ],
  },
  {
    version: 40,
    name: "Low-RAM worker pacing, watchdog feeding and sharper diagnostics",
    summary: "16 GiB PCs pause bulk pipeline workers sooner when memory gets tight, the title watchdog is fed during long no-frame stalls, and DirectStorage zlib errors distinguish oversized output from truncated streams.",
    groups: [
      { title: "Stability and memory", items: [
        "On PCs with 16 GiB RAM or less, extra pipeline workers pause at lower commit and free-memory thresholds (4/6 GiB to 2/3 GiB commit, 2/3 GiB to 1/1.5 GiB free); larger PCs keep the old thresholds.",
        "The title watchdog is fed during long no-frame stalls as well as while frames advance, preventing watchdog-ending during stalls that are still being worked on; the stall is still logged.",
      ] },
      { title: "Diagnostics", items: [
        "DirectStorage zlib failures now say whether output exceeded the destination or the stream was incomplete, instead of one ambiguous message; written bytes and results are unchanged.",
      ] },
    ],
  },
  {
    version: 39,
    name: "Lighter ray tracing searches and cleaner frame-generation shutdown",
    summary: "Ray tracing free-range searches skip gaps that are known to be too small, frame-generation input copies are released when the feature is switched off, and access violations show the fault offset.",
    groups: [
      { title: "Performance and memory", items: [
        "Ray tracing allocation searches skip free ranges that are already smaller than the request, so large scans do not re-walk every tiny gap; placement order is unchanged and the switch off restores the old scan.",
        "Switching frame generation off now releases completed input copies on later presents, reaps stopped sides, and keeps shared Frame Warp copies until Frame Warp stops, instead of leaving them for the rest of the session.",
      ] },
      { title: "Crash diagnostics", items: [
        "The launcher shows the game image fault offset (larp-image+0x...) for access violations without guessing a cause, so crash reports are easier to compare.",
      ] },
    ],
  },
  {
    version: 38,
    name: "Steadier mouse camera, commit-limit survival and crash dump fixes",
    summary: "The direct mouse camera stays fresh through slow frames, commit-limit exhaustion is survived and explained, crash dumps are written out of process, and opt-in descriptor rebinding is available.",
    groups: [
      { title: "Input", items: [
        "The direct mouse camera ignores stale queued reads during a slow frame and keeps the look lock and delivery timing steadier; an opt-in raw-input thread alias is available for troubleshooting.",
        "Native aim and sensitivity can be set in bindings.ini beside the existing keys.",
      ] },
      { title: "Stability and memory", items: [
        "When Windows runs out of commit memory, refused allocations are retried with backoff and the crash report explains the limit instead of failing silently.",
        "Out-of-process crash dumps use a safer handed-off exception copy, fail cleanly without a helper, and keep partial dumps on metadata errors.",
        "Watch counters for title memory reads are lock-free, and removal diagnostics were split out to keep the GPU host source within the project size limit.",
        "An opt-in submission-time descriptor rebind path is available behind a switch; it stays off by default.",
      ] },
    ],
  },
  {
    version: 37,
    name: "Lower memory churn and lighter background overhead",
    summary: "Descriptor heap snapshots and stale ray tracing tables are released, save and creation bookkeeping skips redundant copies, audio convolution and key polling take lighter paths, and diagnostics are easier to copy.",
    groups: [
      { title: "Memory and stability", items: [
        "Descriptor heap range snapshots are reused per thread under a generation instead of leaking a fresh list on every heap change, and stale ray tracing tables are released between builds.",
        "Cancelled staging sets with no work return immediately instead of queueing behind a live list, and whole-page streamed-geometry releases take each page list in one pass.",
        "Record copies for creations already found on disk are skipped after the first scan.",
      ] },
      { title: "Audio and input", items: [
        "Reverb and FFT convolution use an AVX2+FMA split-FFT path with a scalar fallback, and large safecopy reads can use AVX2 non-temporal stores when AVX2 copies are enabled.",
        "Keyboard polling skips the per-key scan while the PC is idle, such as while playing on a controller.",
        "An opt-in submit-thread fast-path bundle can batch waiting-slot drains, pool small lists in order and skip step-less deferred work; it stays off by default.",
      ] },
    ],
  },
  {
    version: 36,
    name: "Picture polish, HDR captures and input fixes",
    summary: "Upscaled games are lightly sharpened by default, HDR screenshots capture more accurately, map drags release cleanly outside the window, and root and pager handling is safer.",
    groups: [
      { title: "Picture and captures", items: [
        "Upscaled picture sharpening now defaults to a light 0.2 when no sharpening strength is set; explicit settings stay untouched and Off remains a choice.",
        "HDR10 screenshots and photos now decode PQ and scRGB correctly and tone-map to sRGB instead of using a crude 10-bit reading.",
      ] },
      { title: "Input and stability", items: [
        "Releasing a world-map drag outside the window now stops panning immediately instead of waiting for a later input poll.",
        "Root constant-buffer reads now reject invalid addresses, propagate view failures instead of uploading stale data, and drop draws with missing heap metadata.",
        "Pager release signals count once per waiter and missing Frame Warp runtime messages are shorter.",
      ] },
    ],
  },
  {
    version: 35,
    name: "Memory, storage and input polish",
    summary: "Late memory commits and shared-memory pressure are handled more safely, storage cache writes are grouped, the weapon wheel anchors to the active binding, and Reflex reports queue timing.",
    groups: [
      { title: "Memory and stability", items: [
        "Late memory commits inside reserved address ranges now succeed, and a failed partial commit rolls back cleanly instead of leaving broken ranges behind.",
        "On cards with separate shared memory, the memory manager now watches the shared segment too and starts trimming sooner when both local and shared memory get tight.",
        "Reflex latency reports now include OS queue timing whenever a valid queue pair is available.",
        "Descriptor heap bookkeeping for shared span endpoints now stores common values inline, reducing allocations while recording.",
      ] },
      { title: "Storage and input", items: [
        "DirectStorage cache writes are grouped into larger batches with a single index write per group, reducing overhead while shaders compile.",
        "Weapon-wheel mappings are now created only while the real jump binding is active, avoiding mappings anchored to a transient loading-screen state.",
      ] },
    ],
  },
  {
    version: 34,
    name: "Ray tracing, audio and 4K Frame Warp",
    summary: "Ray tracing updates are more reliable, audio memory is reused smoothly, abandoned graphics work releases memory, and 4K Frame Warp keeps the interface crisp.",
    groups: [
      { title: "Graphics and frame generation", items: [
        "Ray tracing updates now re-check their sources and reserve room in the right order before recording, so updated objects no longer show stale geometry or lose updates.",
        "On 4K screens, Frame Warp now draws the interface on its own separate layer, keeping menus and HUD crisp, and skips warping when only one layer is present.",
        "Graphics memory notes from cancelled or abandoned draw recordings are now released promptly instead of staying pinned until a reset.",
        "Reflex reporting now waits its turn instead of colliding with frame generation calls, and a missing optional Reflex call no longer disables Streamline features.",
      ] },
      { title: "Audio and stability", items: [
        "Audio streams and sound decoder buffers are reused when sounds start and stop, reducing allocation churn and stutter during busy scenes.",
        "An optional per-stage Reflex latency line is available in diagnostics for checking frame timing.",
      ] },
    ],
  },
  {
    version: 33,
    name: "Controllers, smoother frame generation and safer saves",
    summary: "Controller vibrations recover after reconnecting, generated frames stay steadier when toggling or turning, and saves, audio and crashes are handled more reliably.",
    groups: [
      { title: "Controllers and frame generation", items: [
        "Reconnecting a controller now brings vibrations and trigger feedback back instead of leaving haptics off until restart.",
        "Frame generation now receives the same smoothed camera motion as the main view during fast turns, so generated frames move more evenly.",
        "Switching DLSS frame generation off and straight back on now waits a few frames before re-enabling, avoiding a stuck half-on state.",
        "DLSS input sizes and exposure values are checked before use, preventing bad upscaling inputs.",
      ] },
      { title: "Stability, saves and audio", items: [
        "Readback copies keep their source texture alive until the graphics card finishes, avoiding rare visual glitches or crashes.",
        "Save reads are rejected safely if the file changes length mid-read, and XMA audio decoding is fixed at the end of a stream.",
        "A crash now writes its dump from a separate helper process, so a frozen game can still produce a complete crash report.",
        "Device-removal logs now give accurate advice: a longer TdrDelay is only suggested for timeouts, and NVIDIA's shader heap is named when needed.",
      ] },
    ],
  },
  {
    version: 32,
    name: "Longer sessions and safer loading",
    summary: "Long play sessions free up graphics memory again, and loading a new area no longer trips over another load.",
    groups: [
      { title: "Stability", items: [
        "Temporary graphics memory is released again once background upload work is finished, so long sessions are less likely to slow down or run out of memory.",
        "Fixed a rare loading problem where two world loads starting close together could get in each other's way and stall or crash the load.",
      ] },
    ],
  },
  {
    version: 31,
    name: "Memory fix for 8 GB graphics cards",
    summary: "Streaming now keeps a safety margin on 8 GB cards, and skipped pieces are logged with a clear reason.",
    groups: [
      { title: "Memory", items: [
        "On 8 GB graphics cards, streaming keeps a safety margin instead of assuming more video memory is free. This reduces stutter and out-of-memory crashes.",
        "When a stream piece has to be skipped, the log now says so clearly instead of mixing it into the main streaming line.",
      ] },
    ],
  },
  {
    version: 30,
    name: "Faster loading and startup",
    summary: "World loads no longer get stuck in a rare stall, and the game prepares its startup files in place.",
    groups: [
      { title: "Startup and loading", items: [
        "Fixed a rare stall during world loading that could leave a loading screen waiting far longer than it should.",
        "The startup program is prepared in place instead of being copied first, so the game starts faster and does less disk work.",
      ] },
    ],
  },
  {
    version: 29,
    name: "Steadier Reflex and storage",
    summary: "Reflex is less likely to stall when switching modes, and storage reads can recover from low-memory errors.",
    groups: [
      { title: "Stability", items: [
        "Changing Reflex settings no longer resets while a frame is still being processed, avoiding a brief stall (on by default).",
        "The final Reflex signal can wait for the last display update; off by default until it has been tested.",
        "A storage read hit by low memory now retries once instead of failing the whole read (on by default).",
        "A damaged or unreadable cache index no longer wipes the shader and pipeline cache files.",
      ] },
    ],
  },
  {
    version: 28,
    name: "Frame generation and fullscreen polish",
    summary: "Smoother fast turns and mode changes, safer fullscreen, and fewer graphics glitches.",
    groups: [
      { title: "Frame generation", items: [
        "Fast mouse turns now report their full motion, so generated frames stop doubling the player and surroundings (on by default).",
        "Frame-generation history is cleaned up properly when its graphics work finishes, and depth is resized to match the motion grid (on by default).",
        "A refused DLSS-G resize now keeps the previous frame-generation state and retries instead of resetting it (on by default).",
      ] },
      { title: "Graphics and stability", items: [
        "Alt+Enter and fullscreen recovery now use the correct display path and leave exclusive fullscreen cleanly (on by default).",
        "Anti-aliasing resolves are checked first; a mismatched size falls back to a safe smaller resolve instead of an invalid one (on by default).",
        "A refused buffer view now clears its slot instead of showing the previous buffer, and refused constants read as zeros (on by default).",
        "Refreshing a buffer's view now stays within its actual size instead of reading past it (on by default).",
        "Small VODKA CPU improvements: faster draw batching, a more accurate reserve size, less texture-format duplication, clearer missing-upscaler messages and safer FSR handling after a graphics device is lost.",
      ] },
    ],
  },
  {
    version: 27,
    name: "Pacing, waits and graphics memory updates",
    summary: "More reliable startup, frame pacing and graphics memory uploads.",
    groups: [
      { title: "Startup and stability", items: [
        "The startup graphics setup now applies every patch before going live; if one fails, startup stops cleanly instead of running half-patched.",
        "A display signal can no longer be missed by a waiting thread, avoiding hangs and timing glitches (on by default).",
        "Frame generation's wait for the frame pacer is now time-limited and logged once if it stalls, and waiting frames are kept instead of silently dropped (on by default).",
        "Drawing batches with no index buffer now count zero indices instead of reading near-null memory; uploads track only queued bytes and wake cancelled waits immediately (on by default).",
      ] },
      { title: "Graphics work", items: [
        "Copying card constants no longer stalls unrelated graphics work (on by default).",
        "Updating graphics lookup tables directly now invalidates cached copies so they refresh correctly (on by default).",
      ] },
    ],
  },
  {
    version: 26,
    name: "Frame Warp predictor v2",
    summary: "Better Frame Warp prediction and lighter replay and graphics lookup handling.",
    groups: [
      { title: "Frame generation", items: [
        "Adaptive Frame Warp predictor v2 is now the default; the older predictor is still available with one switch.",
        "Replay updates take a faster path, and extra step tracking only runs in diagnostic builds.",
        "Graphics lookup reads now pause sooner when idle, so a busy writer is not starved (on by default).",
      ] },
    ],
  },
  {
    version: 25,
    name: "VISE 0.6.0 compatibility",
    summary: "VISE menus attach cleanly without a stuck cursor or an extra diagnostic overlay.",
    groups: [
      { title: "Mods and overlays", items: [
        "The layer waits up to 15 seconds for VISE to attach before starting (on by default).",
        "VISE 0.6.0's diagnostic overlay stays off unless enabled, so there is no stuck centre cursor or extra overlay.",
      ] },
    ],
  },
  {
    version: 24,
    name: "Graphics memory retry",
    summary: "A failed graphics memory block is retried instead of staying unavailable forever.",
    groups: [
      { title: "Stability", items: [
        "A failed graphics descriptor heap can now be retried instead of being remembered as permanently missing (opt-in).",
        "Warnings about running out of descriptor slots are now rate-limited instead of filling the log.",
      ] },
    ],
  },
  {
    version: 23,
    name: "Texture memory retry",
    summary: "Failed texture allocations now retry instead of giving up permanently.",
    groups: [
      { title: "Streaming and stability", items: [
        "If a texture allocator or texture allocation fails, it now retries; simultaneous requests wait for the first attempt and share the result (on by default).",
        "Extra graphics crash diagnostics now narrow down which sync barrier caused a device removal.",
      ] },
    ],
  },
  {
    version: 22,
    name: "Frame generation recovery (optional)",
    summary: "An optional frame-generation restart that does not keep stale state, off by default.",
    groups: [
      { title: "Frame generation", items: [
        "An optional mode restarts frame generation cleanly instead of reusing stale state, and the recovery counters show each step: armed, off, on and pending.",
      ] },
    ],
  },
  {
    version: 21,
    name: "Frame generation after pause or resize",
    summary: "Frame generation recovers cleanly after a pause or resolution change.",
    groups: [
      { title: "Frame generation", items: [
        "A frame presented after a long gap now resets frame-generation continuity (on by default).",
        "Changing resolution now refreshes the sizes passed to Streamline and clears stuck recovery counters (on by default).",
        "The 10-second status log now counts backoffs, setting changes, toggles, skipped retries and reset reasons.",
      ] },
    ],
  },
  {
    version: 20,
    name: "Ray Reconstruction fixes",
    summary: "Ray Reconstruction setup is checked at startup, and the experimental mask option stays safely disabled.",
    groups: [
      { title: "Graphics", items: [
        "Ray Reconstruction's setup path is now compile-checked, so a driver compile error is caught instead of silently falling back to Super Resolution.",
        "Ray Reconstruction experimental options are properly gated and stay off by default.",
      ] },
    ],
  },
  {
    version: 19,
    name: "Analog throttle for keyboard driving",
    summary: "Keyboard drivers get partial throttle and brake for smoother control.",
    groups: [
      { title: "Controls", items: [
        "The LARP_KEY_STRENGTH switch turns key presses into partial throttle and brake for smoother keyboard driving (100 = full press, as before).",
      ] },
    ],
  },
  {
    version: 18,
    name: "Ray Reconstruction diagnostics and host fixes",
    summary: "Ray Reconstruction troubleshooting plus stability fixes from larpcity.",
    groups: [
      { title: "Graphics and stability", items: [
        "Ray Reconstruction diagnostics now explain a smaller-than-scene G-buffer and per-draw fallbacks.",
        "Ray Reconstruction guide experiments are available but off by default.",
        "Menu exemptions from warm-up, larger high-memory world-load tiers and a clean console exit come from larpcity.",
      ] },
    ],
  },
  {
    version: 17,
    name: "Safer Frame Warp defaults",
    summary: "Frame Warp now defaults to the safer turn-only setup with an edge margin and distortion correction.",
    groups: [
      { title: "Frame generation", items: [
        "Turn-only warp by default (no orbit or pitch movement).",
        "A 96 px edge margin and the DLSS-G distortion field are on by default.",
        "Result-39 backoff stops frame generation from retrying a refused start too aggressively.",
      ] },
    ],
  },
]

/** the build number in an installed marker/build name (v32 ..., v28, 29 ...), or null */
export function layerBuildNumber(build: string | null | undefined): number | null {
  if (!build) return null
  const m = /^\s*v?(\d+)\b/i.exec(build)
  return m ? Number(m[1]) : null
}

/** the release record for a build number */
export function layerRelease(version: number | null | undefined): LayerRelease | undefined {
  if (version == null) return undefined
  return LAYER_RELEASES.find(r => r.version === version)
}

/** releases to show for a build: the installed one and a few previous ones, newest first */
export function layerNewsFor(build: string | null | undefined, older = 2): { current: LayerRelease | null; previous: LayerRelease[] } {
  const n = layerBuildNumber(build)
  const current = layerRelease(n) ?? null
  if (!current) return { current: null, previous: [] }
  const previous = LAYER_RELEASES.filter(r => r.version < current.version).slice(0, Math.max(0, older))
  return { current, previous }
}

/** one-line label for cards: Layer v29: Reflex and storage robustness */
export function layerLabel(r: LayerRelease): string {
  return `Layer v${r.version}: ${r.name}`
}

/** short bullets for a compact card: the summary first, then the top items across groups */
export function layerSummaryLines(release: LayerRelease | null | undefined, maxBullets = 4): string[] {
  if (!release) return []
  const items = release.groups.flatMap(g => g.items)
  return [release.summary, ...items].slice(0, Math.max(1, maxBullets))
}
