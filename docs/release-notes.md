## Causeway 2.12.0 - Layer v64

**Beer RR raw reflections arrive with DLSS Ray Reconstruction, joined by a built-in Multi Frame Generation unlocker, one-click hardware presets, a faster shader compiler and a large batch of performance, memory and stability ports.** Your play folder, profiles, settings, saves and add-ons stay as they are. The first launch rebuilds the shader cache because the translator changed.

### Beer RR raw reflections

- **Beer RR raw reflections with DLSS Ray Reconstruction.** The raw-reflection chain from larp-more-better v0.8.1 is ported: raw shader lowering, pipeline and draw hooks, sibling compute pipelines, descriptor view checks, raw guide layers and the title hooks. It is off by default; set `LARP_RR_RAW=1` with `LARP_RR_RAW_TITLE=beer` (or use the Beer RR preset) on an NVIDIA RTX card with DLSS Ray Reconstruction. Reflections run at the Ultra level while raw reflections are armed.
- **Hit-distance guides and RT Ultra.** `LARP_RR_HIT_DISTANCE` (on by default) supplies the specular hit-distance guide to DLSS RR, with `LARP_RR_HIT_SOURCE` and `LARP_RR_HIT_FILTER` choosing the source and decode filter. `LARP_RR_DENOISER` picks the reflection denoiser, `LARP_RR_RT_BLEND` controls opaque RT denoising, and `LARP_RT_ULTRA` offers live Auto, Crisp, Max or Raw tuning. `LARP_RT_EXPERIMENTAL`, `LARP_RT_GI_ULTRA`, `LARP_RT_Q3_PROBES` and `LARP_RT_PROBE_ATLAS_32` expose the experimental ray-tracing and probe controls; the 32-cell probe atlas stays off because it breaks interior mirrors.
- **One-click Beer RR preset.** The launcher now has a fourth hardware preset, **Beer RR**, next to PS5 Pro, High End PC and Low End. It sets DLSS Ray Reconstruction, raw reflections in Beer mode, fast ray tracing, RT Ultra Crisp and the PS5 Pro-style switches and game settings, with preview, settings backup and restore.

### Frame generation, upscaling and presentation

- **Built-in Multi Frame Generation unlocker (`LARP_MFG_BUILTIN`, on by default).** On Ada and newer NVIDIA cards the layer patches loaded DLSS-G providers in memory so the game offers up to 5 generated frames (6x); `0`/`off` restores the old 4x cap. The external MFG Unlocker DLL flow is available in the launcher's Add-ons settings with a pinned, checksummed download and install/remove controls.
- **Frame pacing and VSync.** `LARP_FRAME_PACING` (on) adds an adaptive blocking-flip pacer that suspends during frame generation; `LARP_FRAME_WAITABLE_TIMER` (on) uses a reusable high-resolution timer for frame waits; `LARP_VSYNC` (off) enables native VSync with exact refresh divisors.
- **Presentation controls.** `LARP_PANEL_KEY` changes or disables the performance overlay key; `LARP_SWAPCHAIN_BUFFERS` defaults the native swap chain to three buffers; `LARP_PRESENT_MAX_INFLIGHT` bounds native presents in flight; `LARP_SL_PRELOAD` (off) keeps Streamline loading at startup even when DLSS frame generation is not requested.
- **F9 accounting and card buffers.** `LARP_FG_F9_ACCEPTED_PRESENT` (on) counts generated frames only after an accepted base Present; `LARP_CARD_CBV_ZERO_PAD` (on) zero-pads short card constant-buffer copies; `LARP_LOG_HITCH_DETAIL` (off) logs long-frame submission breakdowns.

### Performance, memory and streaming

- **Driver cache and startup.** Auto `LARP_DRIVER_CACHE_WARM` now also warms the indirect-draw clamp pipeline on a bounded worker at the end of loading, avoiding first-scene stalls on multi-file NVIDIA DXCache mappings. `LARP_DRIVER_CACHE_PRESSURE_TRIM` (on) takes mapped driver-cache views out of the working set when RAM pressure starts.
- **DirectStorage and memory guards.** `LARP_LOW_RAM_GUARD` (on) sheds decoded streaming data and trims driver cache on low RAM; `LARP_DSTORAGE_INFLATE_RECLAIM` (on) sheds queued store copies and retries when decode allocation fails; `LARP_STORE_MIN_FREE_GB` (default 50) keeps free space on the store drive; `LARP_DSTORAGE_LOW_IO_PRIO` (off) and `LARP_DSTORAGE_MIP_NORMAL_PRIO` (on) separate bulk and mip reader priorities; `LARP_D3D12_BG_MODE` sets D3D12 background work after pipeline drain.
- **Heap and pipeline work.** `LARP_HEAP_PASS_PARALLEL` (on) uses a persistent work-stealing pool for the per-frame heap view pass; `LARP_COPY_MEMO` (on) memoises shadow-copy lookups; `LARP_HEAP_PASS_TRACE_MS` logs slow passes. `LARP_READBACK_BOX` (on) copies only the requested texture box and rows; `LARP_TEX_SHAPE_CACHE` (on) bounds the shape cache; `LARP_PROMOTED_CBV_BOUNDS` (on) binds table constant views to their real descriptor size; `LARP_COLD_PSO_EVICT` (off, `LARP_COLD_PSO_AFTER_S` default 120 s) lets cold pipelines be rebuilt from blobs; `LARP_CREATED_HINTS_SPLIT`, `LARP_PIPELINE_LOOKUP_FAST` and `LARP_RESIDENCY_FAST_SETTLE` (all on) trim per-draw and residency overhead; F9 reports retained host pipelines and VRAM accounting separates visible descriptor and query heaps.
- **CPU, Reflex and idle targets.** `LARP_REFLEX_CPU_SLEEP` (auto) adapts pre-tick Reflex sleep to CPU load; `LARP_CORES` (auto) keeps AMD multi-CCD hosts split across CCDs and accepts `split`, `fast`, `title` or `free`; `LARP_CS_SPIN_FLOOR` (0) tunes critical-section spinning; `LARP_SHARPEN_IDLE_TRIM`, `LARP_WARP_IDLE_TRIM` and `LARP_RR_IDLE_GUIDES` (all on) release idle targets.
- **Hair and frame-heap snapshots.** `LARP_HAIR_TABLES` and `LARP_FED_CBV_SNAPSHOT` (both on) snapshot hair colour uploads and fed frame-heap constant buffers at recording time.

### Ray tracing, shaders and translator

- **Shader compiler speed wave from Vertex v3.3.0.** `LARP_WAVEC_BARRIERS`, `LARP_REG_OPT`, `LARP_EXCHANGE_BANKS`, `LARP_TILE_BALANCE_CLAMP` and `LARP_SOUND_LEGACY_MULS` (all on) and `LARP_FINITE_LEGACY_MUL` (on, off on AMD) add barrier elimination, register-pressure relief, exchange banks, a shadow tile-balance clamp and legacy multiply pruning.
- **Translator fixes.** Screen-space derivative intrinsics stay lane-dependent across loops and discards; the quad-mask pixel stage gets a dynamic user-data row with `LARP_NV_USER_ZERO=1`; `LARP_ROAD_NORMAL_GRADIENTS` rewrites road material normal gradients from the local by-hash list. `LARP_FINITE_BLOOM` (off) clamps bloom/composite image reads finite; `LARP_DECAL_FINITE_MATH` (on) guards projected-decal roots and reciprocals.
- **Sampler fallbacks.** Sampler heap initialization preserves linear fallbacks past the title slots with a valid comparison enum; `LARP_SAMPLER_FILL` remains the rollback switch.

### Launcher, display and controls

- **Hardware presets.** PS5 Pro, High End PC, Low End and Beer RR presets preview their `launcher.json` and `settings.ini` changes before applying, keep HDR/resolution/ultrawide/frame cap preferences, back up `settings.ini` and restore the previous choices and exact settings bytes.
- **Window handling.** The launcher clamps and refits a maximized captionless window to the monitor work area, including auto-hide taskbar edges, and follows display and work-area changes.
- **Display mode.** `LARP_DISPLAY_MODE_ROW` (on) replaces the old fullscreen row with one `display_mode` row (Windowed, Borderless, Fullscreen), migrates the old choice once and updates on Alt+Enter; `LARP_WINDOW_MODE` sets the startup window mode.
- **Save retries and PC setup.** `LARP_SAVE_RETRY` (on) retries busy save reads four times over about 0.4 s. PC setup warns about commit-limit pagefiles and offers a fixed 16-32 GB pagefile, with a reboot reminder.
- **Streaming and cache tuning.** `LARP_GEOMETRY_CHUNK_MB` selects 1 or 2 MiB streamed geometry chunks; `LARP_SHADER_CACHE_FAST_WRITE` (off) writes shader-cache entries without a per-entry flush and rebuilds torn entries after checksum verification.

### Stability, input and diagnostics

- **PS5 haptics feel (`LARP_DS_PS5_FEEL`, auto).** Installs PS5 haptic gain mixes, vehicle-class engine haptics and pad-shake motor levels when a PlayStation pad is connected; `1`/`on` forces it, `0`/`off` disables it.
- **More reliable save and streaming paths.** Save reads retry busy files; DirectStorage decode failures recover; low RAM is handled earlier; read-backs no longer overwrite untouched destination bytes.

### Known issues

- Beer RR raw reflections are new and experimental: they need an NVIDIA RTX card with DLSS Ray Reconstruction and the title hooks, and are off by default. The optional upstream pieces not ported are listed in the port notes.
- The single-second reset VRAM transient and the layer's `regions` stale-read diagnostics remain open (recorded in the port notes).
- `LARP_FINITE_BLOOM`, `LARP_COLD_PSO_EVICT`, `LARP_DSTORAGE_LOW_IO_PRIO`, `LARP_SHADER_CACHE_FAST_WRITE` and `LARP_VSYNC` are opt-in and off by default.

Keep your current play folder. The update preserves your profiles, settings and saves. See [all switches](https://github.com/Kam471/Causeway/blob/v2.12.0/docs/switches.md#layer-v64).

[Port notes](https://github.com/Kam471/Causeway/blob/v2.12.0/docs/port-notes.md) - [Switches](https://github.com/Kam471/Causeway/blob/v2.12.0/docs/switches.md) - [Credits](https://github.com/Kam471/Causeway/blob/v2.12.0/CREDITS.md)
