## Causeway 3.0.0 - Layer v74 ("Clean Slate")

**Causeway 3.0.0 / layer v74 replaces the legacy 6-layer launcher skin stack and monolithic frontend with a clean-slate V3 desktop launcher, fixes false crash-streak detection, eliminates the white startup flash, and registers the Layer v74 DXIL shader optimizer pack.** Your play folder, profiles, settings and saves stay as they are. First launch with Layer v74 rebuilds translated shaders once.

### Clean-Slate Launcher V3

- **One modern design system (`v3.css`).** Replaces the 21 legacy CSS files (284 KB) with a single tonal dark canvas (`#0c1220` -> `#11192a` -> `#172238`), sunset coral accent (`#ff8e72`), bundled `Archivo` variable font with `tabular-nums`, and zero boxed card clutter.
- **5 clean destinations + Settings.** Streamlined collapsible 196px left rail (`Play`, `Graphics`, `Controller`, `Mods & Saves`, `Diagnostics`) plus compact footer with GPU/VRAM status, `Settings`, version, and collapse toggle. Full `Ctrl+K` command palette works globally.
- **Zero startup flash & seamless dark frame.** Starts hidden (`visible: false`) and reveals right after the first rendered frame while keeping the Windows 11 dark non-client frame fix (`WM_NCPAINT`/`WM_NCACTIVATE`/`WM_ERASEBKGND`).
- **Accurate crash-streak detection.** Only treats runs with a recorded crash/failure cause (GPU device removed, panic, access violation, OOM, commit limit, unhandled exception) as crashes — normal Alt+F4 or killed processes never trigger the Safe start banner.
- **Modular TypeScript architecture (`launcher/src/v3/`).** Splits the 9,229-line `main.ts` monolith into focused modules (`state`, `ipc`, `shell`, `play`, `graphics`, `controller`, `mods`, `diagnostics`, `settings`, `palette`) while preserving every Rust IPC command and reusing all battle-tested domain modules.

### Layer v74 DXIL Shader Optimizer Pack

- **`LARP_OPT_CFG_CLEAN` (on by default).** DXIL simple diamond and linear-block CFG cleanup.
- **`LARP_OPT_SELECT_TREE` (on by default).** DXIL redundant select-tree folding.
- **`LARP_OPT_DEDUP_BARRIERS` (on by default).** DXIL consecutive identical barrier deduplication.
- **`LARP_OPT_HOIST_HANDLES` (on by default).** DXIL loop-invariant heap handle hoisting.
- **`LARP_MESH_FOLD` (opt-in).** NVIDIA wave-32 mesh count fold (from larpcity `5c02896c`).

---

## Causeway 2.19.1 - Layer v73

**Causeway 2.19.1 is a launcher-only visual polish release that eliminates the 1px white outer window border on Windows 11, fixes the crushed rail footer, and declutters the Play page.** Layer stays at v73. Your play folder, profiles, settings and saves stay as they are.

### Launcher Frame & Play Polish

- **Seamless dark window frame on Windows 11.** Intercepts `WM_NCPAINT` and `WM_NCACTIVATE` in `window_state.rs` to paint the 1px non-client ring with the dark frame color instead of `DefWindowProcW`'s bright white/gray 3D `WS_EX_WINDOWEDGE` edge, sets the WebView2 background color to `#0c1220`, and removes `.app-frame`'s inner inset hairline.
- **Clean rail footer.** Moves the GPU/driver line above the footer row so `v2.19.1 · About` stays on one uncrushed line and hides the GPU line when collapsed or narrow.
- **Decluttered Play page.** Replaces the multi-row box of bright synergy pills with a borderless single-line status readout (`Flight check clear · VRAM X/Y GB`) when no conflicts are active (synergies remain in the hover tooltip). Actionable conflicts and warnings still expand cleanly with 1-click **Fix** buttons.
- **Sleeker banners & softer hairlines.** Softens border contrast across Glass Coast, de-boxes Play status chips and quick controls, tightens vertical rhythm so Profile, Graphics preset, and Frame cap fit comfortably above the fold, and adds a **Dismiss** button to the Safe start crash banner.

---

## Causeway 2.19.0 - Layer v73

**Causeway 2.19.0 / layer v73 switches the default `LARP_COPY_SLABS` mode from `"verify"` to `"1"`, registers opt-in Layer v73 performance switches, eliminates all 11 launcher compiler warnings, adds the Intel Arc A750/A770 driver `32.0.101.9261` PC Setup warning, and delivers Glass Coast launcher polish.** Your play folder, profiles, settings and saves stay as they are.

### Performance & Layer v73 Switches

- **Default `LARP_COPY_SLABS` switched from `"verify"` to `"1"`.** Removes sampled zero-check and double-read CPU verification overhead from normal launches.
- **`LARP_PRELUDE_COPIES` (opt-in).** Record plain buffer drains (`<2 MiB`, `<32 MiB` on NVIDIA) inline on the graphics submission.
- **`LARP_GLOBAL_TABLE_STRIPES` (opt-in).** 64-stripe per-block global descriptor-table lock to reduce contention across concurrent recording threads.

### Glass Coast Launcher Polish & Diagnostics

- **Switch Guard.** Gates the `ReBAR + Buffer Radix` synergy on VRAM `< 16 GiB` when `LARP_FED_DIRECT` is unset/auto (matching `Under16Gib` policy), and warns with a 1-click **Fix** when `LARP_COPY_SLABS="verify"`.
- **VRAM Headroom Bar.** Includes `LARP_COPY_SLABS_CARD_MB` (default `1024` MiB) and estimated `directslab` slabs (`64` MiB when active under 16 GiB), and uses the detected primary screen resolution instead of a hardcoded `2560x1440` fallback.
- **DualSense Live Deck.** Keeps `PS5 Native` highlighted when `LARP_DS_BT_BUFFER_MS` is unset (matching the `64` ms layer default).
- **Rail GPU badge.** Eagerly populates `#rail-gpu-badge` on boot when hardware detection resolves without waiting for a tab switch.
- **Hitch Coach.** Adds tips for `LARP_COPY_SLABS="verify"` overhead and frequent Streamline `resume_resets`/`gap_resets`.
- **PC Setup.** Warns on Intel Arc A750/A770 GPUs running the broken `32.0.101.9261` driver.
- **Zero launcher warnings.** Cleared all 11 compiler warnings in `launcher/src-tauri` without changing behavior or breaking tests.

Keep your current play folder. The update preserves your profiles, settings and saves. See [all switches](https://github.com/Kam471/Causeway/blob/v2.19.0/docs/switches.md).

[Port notes](https://github.com/Kam471/Causeway/blob/v2.19.0/docs/port-notes.md) - [Switches](https://github.com/Kam471/Causeway/blob/v2.19.0/docs/switches.md) - [Credits](https://github.com/Kam471/Causeway/blob/v2.19.0/CREDITS.md)

---

## Causeway 2.18.0 - Layer v72

**Causeway 2.18.0 / layer v72 introduces the Glass Coast launcher redesign, Pre-Launch Flight-Check Guard, live stacked VRAM Headroom Bar, Post-Session "Why Did It Hitch?" Coach, DualSense Live Deck, expanded overlay detection, and registers Layer v72 switches for Windows GPU VRAM counter polling and low-latency wireless DualSense controls.** Your play folder, profiles, settings and saves stay as they are.

### Glass Coast Launcher & Diagnostics

- **Glass Coast aesthetic.** Elevates the Vodka-derived UI with dark-glass surfaces (`backdrop-filter: blur(14px)`), crisp 1px hairline borders, tabular numerals on metrics, a pill rail active indicator, refined scrollbars, and a subtle GPU/driver badge in the rail footer.
- **Pre-Launch Flight-Check & Switch Guard.** Live rule engine on Play catches silent conflicts (e.g., `LARP_RT_ULTRA` with DLSS-RR, `LARP_TWIN_SKIP` with RR, `LARP_ALIAS_SHARE=1` with Beer RR, `LARP_VODKA_AVX2_COPY=0` disabling `LARP_SAFECOPY_NT`, `LARP_DLSS_REACTIVE` with Transformer presets, `4×` FG on non-RTX-50 GPUs) with 1-click **Fix** actions, and highlights active positive synergies.
- **Live Stacked VRAM Headroom Bar.** Estimates Base & Targets, RT & RR, Frame Gen, Kept Mips, and free headroom against your detected GPU budget, updating live as you adjust settings.
- **Smart Post-Session "Why Did It Hitch?" Coach.** Ranks the top 1–2 likely culprits (`Confirmed` / `Likely` / `Watch`) from session logs, memory trails, frame health, and pad diagnostics with 1-click actions.
- **DualSense Live Deck.** Displays live USB/Bluetooth status, battery percentage, and BT link Hz (via the read-only `pad_status` command), plus 1-click feel presets (`PS5 Native`, `Wireless Crisp`, `Punchy`, `Quiet`) and inline wireless controls.
- **Expanded overlay detection.** PC Setup now also checks for Discord, Steam, OBS, and NVIDIA overlay processes alongside RivaTuner and MSI Afterburner.

### Layer v72 Switches

- **`LARP_GPU_COUNTERS` (opt-in).** Polls Windows GPU counters every 10 s and warns when other apps use >= 300 MiB VRAM.
- **`LARP_DS_BT_BUFFER_MS` (default `64`).** Lower-latency wireless DualSense Bluetooth haptics buffer (`8..=255`, down from `255`).
- **`LARP_DS_BT_MIN_RATE` (default `100`).** Minimum Bluetooth report rate in Hz before pausing BT haptics with 10 s recovery (`0` = off).
- **`LARP_DS_RUMBLE_SYNTH` (opt-in).** Ducked USB/BT rumble synthesis so motor rumble does not mute game audio haptics.
- **`LARP_DS_LOW_BATTERY_PULSE` (on by default).** Gentle low-battery lightbar pulse when wireless DualSense battery is `<= 15%`.
- **`LARP_DS_IDLE_MINUTES` (opt-in).** Auto-power-off idle Bluetooth DualSense after N minutes, ignoring gyro drift (`0` = off).

Keep your current play folder. The update preserves your profiles, settings and saves. See [all switches](https://github.com/Kam471/Causeway/blob/v2.18.0/docs/switches.md).

[Port notes](https://github.com/Kam471/Causeway/blob/v2.18.0/docs/port-notes.md) - [Switches](https://github.com/Kam471/Causeway/blob/v2.18.0/docs/switches.md) - [Credits](https://github.com/Kam471/Causeway/blob/v2.18.0/CREDITS.md)

---

## Causeway 2.17.0 - Layer v71

**Causeway 2.17.0 / layer v71 fixes the v70 `directslab` black-screen and constant-aliasing bugs, hardens RTX 50 Blackwell ray tracing, ports a 64-stripe `FirstBind` PSO lock and expanded dynamic descriptor slots from VIctory-MA, registers title thread priority capping, disables the legacy F10 overlay by default, and polishes Native Settings XML and Launcher UI toggles.** Your play folder, profiles, settings and saves stay as they are.

### Correctness, Ray Tracing & Stability

- **Fixed v70 `directslab` slab offsets and slice room.** Ensures every `CopyBufferRegion` and buffer view path uses `buffer_offset` (including pass-recording constant captures in `passrec.rs`) and proper slice bounds, fixing black screens and constant aliasing.
- **Silenced per-frame `LARP_RR_RAW_STAMP_VERDICT` log spam.** Drops noisy repeated per-frame verdict messages during normal gameplay.
- **RTX 50 Blackwell RT BLAS compaction safety.** Defaults static RT BLAS compaction off on Blackwell GPUs and adds a pinned-reader safety guard around compacted BLAS handles.
- **64-stripe `FirstBind` PSO lock & expanded dynamic descriptors (from VIctory-MA `d6e5ab1f`).** Serializes each host PSO's first `SetPipelineState` across deferred command-list threads to avoid concurrent NVIDIA driver first-bind crashes (cold-path only, `LARP_PSO_FIRST_BIND_LOCK=0` disables), and expands dynamic descriptor `SINGLES` from `131,072` to `196,608` (with `STAGED` adjusted from `262,144` to `196,608` to keep total heap size unchanged).

### CPU Scheduling, Upscaling & Mods

- **Title job thread priority cap (`LARP_TITLE_PRIORITY_MAX`).** Caps non-realtime title job threads at Normal (`0`) on 6-core/12-thread and smaller pools while always preserving time-critical audio threads.
- **Exact integer DLSS jitter phase count & wired `mods.rs` library loader.** Avoids rounding drift in DLSS jitter phase counts and hooks up the `mods.rs` library loader.

### Overlays, Native Settings & Launcher UI

- **Legacy F10 overlay off by default (`LARP_MENU`).** Leaves F10 free while VISE and Native Settings remain active; set `LARP_MENU=1` to re-enable the legacy overlay.
- **Clearer toggles & Play-page layout.** Displays true On/Off toggles and resolved default labels in both Native Settings XML and the Launcher UI, with Play-page grid and declutter fixes.

Keep your current play folder. The update preserves your profiles, settings and saves. See [all switches](https://github.com/Kam471/Causeway/blob/v2.17.0/docs/switches.md).

[Port notes](https://github.com/Kam471/Causeway/blob/v2.17.0/docs/port-notes.md) - [Switches](https://github.com/Kam471/Causeway/blob/v2.17.0/docs/switches.md) - [Credits](https://github.com/Kam471/Causeway/blob/v2.17.0/CREDITS.md)

---

## Causeway 2.16.0 - Layer v70

**Causeway 2.16.0 / layer v70 ports five generic DXIL shader optimizer passes for higher GPU throughput, lock-free 64 KiB buffer radix lookup, ReBAR 4 MiB direct-slab uploads, opt-in cold shader-cache RAM trimming, AMD FidelityFX CAS default sharpening, Windows HDR auto-toggle, and decoupled DLSS Super Resolution reactive mask support from larp-more-better v0.8.1.** Your play folder, profiles, settings and saves stay as they are. **Note:** Because five new DXIL shader optimizer passes are active by default, the first launch after upgrading from v69 will rebuild translated shaders once.

### DXIL Shader Optimizer (GPU Throughput & Lower Register Pressure)

- **Raw-buffer alignment and vectorization (`LARP_LOAD_VEC`).** Propagates proven 8/16-byte alignment on `rawBufferLoad`/`rawBufferStore` and coalesces contiguous `+4` scalar `rawBufferLoad.f32` instructions into `v2`/`v3`/`v4` vector loads.
- **Zero-ULP PHI-forwarder folding and cbuffer-row fusion (`LARP_PHI_FORWARDERS`, `LARP_FUSE_CBV_ROWS`).** Collapses trivial empty pass-through PHI blocks and fuses matching scalar constant-buffer row loads across all shaders.
- **High-pressure CBV rematerialization and local latency scheduling (`LARP_CBV_REMAT`, `LARP_LOCAL_SCHED`).** Rematerializes host constant-buffer and constant-offset integer loads near their uses in heavy shaders (`>= 120` live registers, loop-guarded) to cut register spills, and runs intra-block latency-aware load/ALU scheduling (`>= 64` instructions) with narrowing sinks.

### CPU Draw Path & Memory Efficiency

- **Lock-free 2-level 64 KiB buffer radix table (`LARP_BUFFER_RADIX`).** Replaces contended buffer-table map locks on the draw/compute hot path with a lock-free `256 × 65,536` atomic page table, monotonic epoch check, and thread-local `Weak` cache.
- **ReBAR 4 MiB `GPU_UPLOAD` direct-slab sub-allocator (`LARP_FED_DIRECT`, `LARP_REBAR_UPLOADED`).** Sub-allocates small fed buffers (up to 48 KiB) in shared 4 MiB D3D12 `GPU_UPLOAD` slabs automatically on GPUs under 16 GiB VRAM (including 16 GB cards), with clean copy-slab/committed fallback and automatic per-sweep reclamation.
- **Opt-in incremental shader-cache working-set trimmer (`LARP_RAM_TRIM`).** Periodically runs `VirtualUnlock` over cold mapped NVIDIA shader-cache pages in `4 MiB` slices (`<= 2 ms` budget per sweep) once pipelines finish compiling to reduce system RAM usage when enabled.

### Picture Quality & HDR

- **AMD FidelityFX CAS default sharpening (`LARP_CAS_SHARPEN`).** Defaults upscaler sharpening to AMD CAS when `LARP_SHARPEN_MODE` is unset (`0`/`off` restores NIS; explicit `LARP_SHARPEN_MODE` still takes precedence), preserving HDR safety and idle trimming.
- **Automatic Windows HDR toggle (`LARP_HDR_AUTO`).** When `LARP_HDR=1`, automatically switches Windows HDR on for the chosen monitor (`LARP_MONITOR`, else primary) before swap-chain creation if supported and currently off, and restores SDR on exit only if this run turned it on.
- **Decoupled DLSS Super Resolution reactive mask (`LARP_DLSS_REACTIVE`) & `LARP_RR_PRESET` alias.** Opt-in §3.15 binary reactive/transparency mask binding for DLSS-SR (`1` for Preset F, `force` for any preset) independent of Ray Reconstruction's `LARP_DLSS_RR_MASK`, plus `LARP_RR_PRESET` compatibility fallback for `LARP_DLSS_RR_PRESET`.

Keep your current play folder. The update preserves your profiles, settings and saves. See [all switches](https://github.com/Kam471/Causeway/blob/v2.16.0/docs/switches.md).

[Port notes](https://github.com/Kam471/Causeway/blob/v2.16.0/docs/port-notes.md) - [Switches](https://github.com/Kam471/Causeway/blob/v2.16.0/docs/switches.md) - [Credits](https://github.com/Kam471/Causeway/blob/v2.16.0/CREDITS.md)
