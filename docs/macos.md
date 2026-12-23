# Causeway on macOS

> **v73 Rebase & CrossArch / macOS 26+ Update (`work/macos-v73-crossarch`)**:
> This branch rebases PR #19 onto **Causeway `2.19.1` / Layer `v73`** (bringing full `directslab` persistent slice reuse, Beer RR zero-dropout reflections, `mothercore` readback/stall/Reflex fixes, `tequila` staged-view pressure fixes, and low-latency DualSense wireless haptics) while preserving every macOS PR #19 fix (`LARP_VIEW_JOIN`, TLS unload restore, `mesh_replay_forced`, native Apple Silicon launcher). It also adds clean-room `apple_runtime` policy helpers for:
> - **macOS 26/27 (Tahoe+) guards**: Non-`.app` D3DMetal 4.0b4 overlay guidance (preserving CrossOver notarization) and compute mesh replay default (`LARP_METAL_MESH_NATIVE=0`).
> - **Unified-memory auto-presets (`8 / 16 / 24–32 / 48+ GB`)**: `MacMemoryTier` & `LARP_MAC_MEMORY_TIER` scaling card/stream budgets, pipeline workers, present caps, and Bluetooth haptics minimum buffer floors (`>= 96 ms` on 16–32 GB Wine/CoreAudio to prevent HID stalls).
> - **D3DMetal queue fault diagnostics**: Clear `play.log` recovery hints on `DXGI_ERROR_DEVICE_REMOVED` / `MTLCompilerService` XPC interruptions.
> - **ARM64EC / CrossArch runtime detection (`LARP_MAC_CROSSARCH`)**: Prepares the native ARM64 host-thunking path (the ~+23% FPS path demonstrated in GPL-3.0 `vodka-macos`/`WinMac`/`macbox-gdk` research once CrossOver/Wine ARM64EC matures).

**Developer preview.** The Rust launcher, offline tools and Metal graphics checks run on Apple Silicon.
Playing still requires the Windows layer. The real x64 guest can check its CPU, runtime and
graphics path without a game. Setup/UI has been exercised on a physical M2 Air and a 16 GB
M2 Pro on LAN (Play #3 advanced through setup to Legal Terms; fully warm Play #4 and LAN
Play #5 on the Air, plus a cold-cache LAN run on the Pro, reproduced the deterministic
title-module `0xc0000005` worker-thread crash in post-Legal-Notices init; Play #5 idled and
toggled on the Legal Terms screen without a fault and crashed 1-2 s after pressing Confirm.
M2 Pro Play #2A reproduced the same fault while idling on CONTROLLER DISCONNECTED before
setup input, proving it is background init. A later M2 Pro run with the draft
`LARP_VIEW_JOIN` default off on Apple Wine had 0 crashes for 30m06s, but a D3DMetal 4.0b4
AGX mesh-pipeline compile deadlock left the Compiling pipelines overlay frozen. Main menu
and in-world gameplay were not reached), but there is no verified in-world gameplay or Mac
gameplay FPS figure.

[Build](#build-on-a-mac) · [First session](macos-testing.md) · [Launcher](#use-the-launcher) · [Metal checks](#native-metal-checks) · [Port plan](#what-still-needs-porting) · [References](#reference-projects)

## Build on a Mac

Use the Xcode Command Line Tools, rustup with the [pinned toolchain](../rust-toolchain.toml),
and Node 22.18 or newer for the launcher. From a native arm64 terminal, at the repository root:

```sh
bash tools/macos/build.sh --test --hardware
open launcher/src-tauri/target/release/bundle/macos/Causeway.app
```

For a shorter build, omit both flags. The script builds the CLI and app, verifies the arm64
slice and the ad hoc signature, then checks the launcher with an empty profile. `--test`
adds Clippy, Rust, Node and Chromium tests (install Chrome or set `PW_CHROME`).
`--hardware` runs the opt-in Metal tests and [writes a local report](macos-testing.md) with
the packaged app checks and four synthetic transfer captures. Use a native arm64 build of Node.
Leave the flag off on headless builders. A successful build alone says nothing about Metal or Wine support.

### Individual commands

Start at the repository root. Leave the private title
data and replacement shader variables unset. These checks need no game files, Wine, Rosetta,
Windows SDK, shader converter or downloaded test assets. On a Mac, even an all-features
build omits the D3D12 host validator, which requires Windows.

```sh
cargo xtask policy
cargo clippy --workspace --all-targets --locked
cargo test --workspace --locked
cargo test --workspace --all-features --locked
cargo build --release --locked -p larp
target/release/larp --help
target/release/larp config
target/release/larp shader-check
target/release/larp metal-info
target/release/larp metal-check
target/release/larp metal-draw
target/release/larp metal-render
target/release/larp metal-render --gpu
target/release/larp metal-render --planes
target/release/larp metal-textures
target/release/larp metal-textures --lighting
```

The hardware checks need a Metal device. Their Rust tests are opt-in so headless builders
can run the rest of the suite. Run these tests on macOS.

```sh
cargo test -p larp-metal --locked gpu_matches_reference -- --ignored --nocapture
cargo test -p larp-metal --locked gpu_mip_arrays_and_volumes -- --ignored --nocapture
cargo test -p larp-gpu --locked gpu_draw_checks_both_triangles -- --ignored --nocapture
cargo test -p larp-metal --locked gpu_indexed_rendering -- --ignored --nocapture
```

For the desktop app, build the Mac page **before** running the backend tests. The launcher
has its own Cargo workspace and lockfile.

```sh
cd launcher
npm ci
npm run build:macos
npm test
npm run test:ui:macos
(cd src-tauri && cargo test --locked)
npm run tauri build -- --bundles app
app=src-tauri/target/release/bundle/macos/Causeway.app
codesign --verify --deep --strict "$app"
"$app/Contents/MacOS/causeway" --dry-run
open "$app"
```

The UI test needs Chrome or a Chromium executable named by `PW_CHROME`. It uses a local test
page with simulated responses. The app is signed ad hoc for local development. The deployment
target is macOS 13. Build for Apple Silicon. A deployment target alone does not verify support
for a given OS, Wine build or GPU.

### Verification on Apple Silicon

The [CI workflow](../.github/workflows/ci.yml) builds and checks the same kit on
arm64 macOS 15 and 26. Metal readbacks need a device. Wine checks need Rosetta
and the required x64 instructions. Each job reports when a prerequisite is
missing. These hosted environments cannot establish performance on a physical
Mac or verify an installed D3DMetal bridge.

| Environment | What was exercised |
|---|---|
| [Launcher CI](https://github.com/Kam471/Causeway/actions/runs/50688635756), hosted macOS 15 and 26 plus Windows | All four jobs passed on `f4ac3116` (Causeway 2.6.1 / layer v58): Windows `layer` and `launcher`, plus both Apple Silicon launcher and offline-layer jobs with native Mac launcher Rust tests, frontend and preview tests, and the Wine/Rosetta synthetic checks. |
| Physical MacBook Air M2 (2022, 8 GB, macOS 27.4), launcher `f4ac3116` | Policy (1,045 files), `npm ci`, Mac page build, 364 Node tests (360 passed, 4 skipped), Chromium Mac preview, and native `cargo test --locked` in `launcher/src-tauri` (190 passed, 5 ignored Wine/guest tests) passed. The ad hoc arm64 app (7.78 MiB) passed strict signature verification, dry-run, `--metal-info` and a temporary-HOME GUI smoke test: Getting started checklist, About dialog, accessibility controls and Restore defaults, cache panel refresh, Console toolbar, Profiles button states, support report clipboard (973 bytes, no user paths), and a synthetic cache clear that removed the Wine test file while keeping the sibling `d3dmetal` file and cache root. `cargo clippy --locked --all-targets` passed with five pre-existing warnings outside `src/macos/`. No game, Wine, D3DMetal or guest was run. |
| [Two macOS generations](https://github.com/Kam471/Causeway/actions/runs/50628067659), virtual M1 on macOS 15.8.3 and 26.7.3 | Both extracted kits passed native checks including Metal composition, packed lighting, textures and four transfer captures. The Rosetta and Wine 11 checks passed with simulated controllers, audio, spatial sound and two packaged reports. |
| [Apple Silicon CI](https://github.com/Kam471/Causeway/actions/runs/50608645735), virtual M1 on macOS 15 | Native arm64 CLI and app, ad hoc signature, empty profile, renderer and launcher tests, and the x64 guest cross-build. On the Apple Paravirtual device both render passes, 12 indexed cases with CPU arguments, 12 with GPU-generated arguments (1×, 2× and 4×) and 176 texture subresources matched, including BC1 and BC7. The Wine guest also checked 256 report pairs and 32 synthetic motor replies. No physical controller was connected. |
| [UI composition](https://github.com/Kam471/Causeway/actions/runs/50626731743), virtual M1 on macOS 15 | The packaged native app and command line each matched 20,992 pixels over seven Metal passes. The same run passed four Wine memory checks and compared two packaged launcher summaries. |
| [Wine 11 under Rosetta](https://github.com/Kam471/Causeway/actions/runs/50579981337), virtual M1 on macOS 15.8.3 | The extracted app and Windows guest passed paths, x86-64-v3 arithmetic, clock, exceptions, four loader workers and a fresh thread after unload, 34 store, 12 clear and 20 cache write-back checks, device enumeration and restarting silent playback at 48 kHz. The runner did not test audible playback, a physical controller or D3DMetal. |
| Wine 10 on Linux | On software rendering, built-in vkd3d ran the serial fallback and vkd3d-proton 3.2 ran the DXC build. Both matched the 1,280-word check for two and four parts. Both presented four frames across two resizes and matched 233,576 pixels in the runtime shader build. Neither driver reported all required features. This exercises the guest independently of Rosetta and D3DMetal. |
| Windows software adapter | The runtime parallel, serial and precompiled shaders each matched all 1,280 words for both two and four parts on WARP. A translated, linked mesh dispatch and a separate compute and vertex pass each matched all 33,153 pixels. All 12 shader and copy checks for D24 and D32 passed. WARP also matched 512 exact gather-position values across four translated programs. |
| Physical MacBook Pro (M2 Pro, 16 GB, macOS 27.2), branch `8c542eb7` | `make-kit.sh --test` passed in 8m44s (policy 1,049 files, 34 verifier tests, Clippy, Rust/launcher tests, Chromium UI, arm64 app, Rosetta helper, x64 guest, ZIP verification); 4/4 opt-in Metal hardware tests and `verify.mjs --kit --rosetta` (21/21) passed. Wine 11.0_1 + Rosetta passed 9/9 non-graphics guest stages; built-in vkd3d/MoltenVK failed graphics as expected. CrossOver 26.3 + D3DMetal 3.0 passed 9/9 non-graphics and almost every D3D12 check (feature level 12.0, SM 6.6, tier 3, linked/replayed/indirect mesh and weights, barycentrics, four frames, UI composition, queue recovery, four-part indirect clamp, 64-bit atomics and lock recovery, packed lighting, offsets, gradients, gather, RGB32, software RT), but D3DMetal 3.0 lacks enhanced barriers and fails most D24 depth copy/upload/clone checks (see [D3DMetal compatibility](#d3dmetal-compatibility)). `Check imports` passed on both packages against a read-only game mount (5 modules, 924 resolved, 0 missing); the guest translated 1,161 Rosetta-incompatible instructions (1,147 vector stores, 6 CLZERO loops, 8 CLWB loops, 0 skipped). Shader preparation and Play were blocked by the missing enhanced barriers on D3DMetal 3.0 and by the stub guest lacking local title data; D3DMetal 4.0 beta 3+ and a title-data guest remain to be tested. No verified Mac gameplay or FPS. |
| Physical MacBook Air M2 (Mac14,2, 8-core M2, 8 GB unified, macOS 27.4 26D5036g, ~11-13 GiB free disk, remote Tailscale/cellular link), branch `b636a2c7` | Kit build passed in 6m04s (`--test` omitted for disk; JS/UI/Metal run separately): `verify.mjs --kit --rosetta` 21/21, `verify.test.mjs` 34/34, launcher `npm test` 362 passed/4 skipped, `test:ui:macos` passed, 4/4 opt-in Metal hardware tests, kit integrity OK. Wine 11.0_1 + `ROSETTA_ADVERTISE_AVX=1`: 20/20 checks (audio/spatial 0 deferrals); built-in vkd3d/MoltenVK failed graphics as expected. `Check imports` with the private title-data guest against read-only `/Volumes/GTA6`: passed in 28 s (5 modules, 924 resolved, 0 missing; no title-data error; 1,161 Rosetta-incompatible instructions translated, 0 skipped). CrossOver 26.3.0.39832 trial copy + grafted Apple GPTK 4.0 beta 4 evaluation (separate unsupported copy, dedicated bottle): 20/20 non-graphics checks, `EnhancedBarriersSupported=true`, feature level 12.0, SM 6.8, tier 3, native mesh, all shader/texture/volume/ray-traversal probes passed, D32 6/6, opt-in `LARP_METAL_TILES`/`ATOMIC_UMAX`/`LIGHT_COPY`/`PIPELINE_LIBRARY` passed. Initial run saw D24 readback copies 4/6 (shader reads all true, copy clear true, upload/clone false) and Present/resize fence timeout or Present MTL4 page fault at frame 2 (389x215) depending on `D3DM_MTL4`/queue recovery; the continuation row below root-caused both. Gcenx wine-7.7 + GPTK4 graft failed with D3D12CreateDevice null; D3DMetal 3.0 failed enhanced barriers and D24. See [D3DMetal compatibility](#d3dmetal-compatibility). No verified gameplay or FPS. |
| Physical MacBook Air M2 continuation (`b636a2c7` kit + private `~/Causeway-Real-Guest`, 16:41-17:09 UTC) | Prepare shaders (**Shaders only**, `--jobs 2`) **PASS**: 25,753/25,985 containers (99.1%) in 608 s, 1.0 GiB cache, 9.1 GiB free disk. Bounded Play attempt #1 (startup/loading, **NOT gameplay FPS**): booted window and sustained 29.8-30.3 FPS at 1 draws/frame for 304.5 s (client 1272x686, output 3840x2160), 51,402 pipelines compiled on demand with 0 host blobs, VRAM 820->1,225/5,461 MiB, 0 crashes/GPU faults/timeouts; one non-fatal FSR4 `maxUpscaleSize` 1920x1080 vs 1280x720 warning from `LARP_RESOLUTION=1280x720`; swap chain stayed 3840x2160 unless `LARP_METAL_PRESENT_MAX=720` (~56 MiB saved); warm-manifest path errors from missing `pipelines/blobs/` parent (fixed in the same commit). Metered transfer: 1.78 GB RX / 1.85 GB RX+TX (37% of 5 GB budget). SIGTERM `winewrapper` teardown left `larp.exe`/`wineserver` until direct kill. Root causes: D24 copy +1 LSB rounding from Apple Silicon f32-backed D24; Present/resize fault from missing post-Present fence wait in `guest.rs` (fixed; four `D3DM_MTL4`/queue-recovery configurations pass 4 frames across 2 resizes, waits 2.1-16.1 ms). Next owner test: unlimited Wi-Fi/LAN, `LARP_METAL_PIPELINE_LIBRARY=1`, `LARP_RESOLUTION=1920x1080`, `LARP_METAL_PRESENT_MAX=720`, `LARP_PIPELINE_WORKERS=2`, no `shader-replace-200`. |
| Physical MacBook Air M2 fixed-head validation (`927e16f2`, `~/Causeway-kit-fixed` 6m16s + `~/Causeway-Real-Guest-fixed`, CrossOver 26.3 trial + GPTK 4.0b4, read-only `/Volumes/GTA6`) | `make-kit.sh` fixed kit 6m16s exit 0 (123 MiB); `verify.mjs --kit --rosetta` 21/21; guest SHA-256 matched staged zip; `Causeway.app --dry-run` paths valid. **Synthetic `D3D12 frame`: 5/5 PASS** (launcher `--test-layer graphics`; direct `guest-check --graphics --present` with `CAUSEWAY_DEPTH_DIAG=1`; all 4 `D3DM_MTL4=1/0` x `LARP_METAL_QUEUE_RECOVERY=1/0` configs): D32 6/6, D24 6/6 (`matched=946/1152`, `rounded=206` +1 LSB only, `other=0`, `denseRows=false`), Present 4 frames across 2 resizes pass, 0 page faults/fence timeouts; FL 12.0, SM 6.8, enhanced barriers true, tier 3, wave 32-32, int64, mesh, barycentrics; DXR 1.1 false (software 64 rays/768 results). Metered transfer: 1.101 GB RX / 41.97 MB TX (22% of 5 GB). **Bounded real Play #2:** 18m53s, reached the real game UI screen (`ACCOUNT PICKER (Y)`, `SCREEN NARRATION (OFF) (X)`, `PLAYER (A)` and `Compiling pipelines 52686 / 60674`; draws/frame 1 -> 19 at ~13.7 min), stopped cleanly by the disk-reserve watchdog at 2.90 GiB free (not a crash; all Wine stopped; free 2.90 -> 4.45 GiB after swap unwound; swap peak 9,216 MiB). Targeted checks 4/4 PASS: `LARP_METAL_PRESENT_MAX=720` gave a 1280x720 swap chain in a 1702x927 client; FSR4 1920x1080 error 0; warm manifest saved 1,686,504 B with 0 not-saved warnings; `LARP_METAL_PIPELINE_LIBRARY=1` had `no_blob_from_host=0` (down from 51,402), 52,607 entries / 12.9 MB raw but 207 MiB across 52,630 tiny files, `loaded_with_blob=92`, graphics compile 8.6 s vs 101.1 s, compute 2,147 in 1,966.9 s cumulative. 0 page faults/fence/D24/D32/device-removed errors; warnings: 1 AGX variant-limit, 5 compute translation failures, 2 host DLL refusals, 1 null-slot, 1 commit headroom, 1 worker throttle. Menu/in-world gameplay, audio and `PLAYER (A)` advancement (Xbox A = `Enter`/`Return`, not letter A) remain unverified; disk/unified-memory pressure is the primary blocker on the 8 GB Air. Next Play #3: free 5-10 GiB and reuse `warm-manifest-v1.bin` + `blobs-metal-library-v1-*` + the 870 MiB d3dm cache. |
| Physical MacBook Air M2 warm Play #3 (`927e16f2` code, `~/Causeway-kit-fixed` + `~/Causeway-Real-Guest-fixed`, CrossOver 26.3 trial + GPTK 4.0b4, read-only `/Volumes/GTA6`, 18:21:22-18:45:12Z) | Disk cleanup deleting only rebuildable items (targets, caches, Wine, old kit/guest) freed ~4.6 GiB: 7.4 -> 11.28 GiB exact / 12 GiB `df`. Meter delta: 1.309 GB RX (26.2% of 5 GB) / 54.38 MB TX. **Warm Play #3: 23m51s**, all caches reused: warm manifest loaded 52,702 entries in 4.0 s, grew to 1,941,032 B, 0 not-saved; all 60,671 pipelines finished by ~7.5 min; `loaded_with_blob=2,309` (compute 2,278 in 9.5 s vs 1,966.9 s uncached), `made_without=5,756`, `no_blob_from_host=0`, 58,316 files / 353 MiB in `pipelines/`, Apple d3dm cache 1.2 GiB. Prompt driving with `Return`/`Enter` (Xbox A) succeeded: `ACCOUNT PICKER` -> `UI TEXT SIZE` -> `FINISH SETUP?` -> `LEGAL NOTICES` (photosensitivity countdown) -> `ROCKSTAR GAMES LEGAL TERMS & POLICIES`; clean rendering, 50-52 draws/frame, 30.0-30.3 fps, VRAM 1,907 MiB (UI FPS only, not gameplay). Then title-module unhandled exception `0xc0000005` (null-pointer read at offset `0x38`, `rax=0`, inside the game module) at 18:44:59-18:45:04Z on Legal Terms; not a GPU page fault, fence timeout, D3DMetal or disk error. Teardown clean, min free disk 8.44 GiB, post 11.52 GiB. 0 page faults/fence/D24/D32/FSR4 errors; warnings: 5 GFX10 compute translation failures, 2 host DLL refusals, 25 non-fatal `MTLCompilerService` helper crashes, 2 metal-shaderconverter. Breakpad attempted an outbound crash-dump upload (~0.97 MB): block outbound crash telemetry in test runs. Main menu/in-world not reached. Next: inspect the local minidump offline (stubbed online/legal/HLE null vs transition), block Breakpad upload, and run Play #4 with fully warm caches to test whether the crash reproduces deterministically. |
| Physical MacBook Air M2 Play #4 + offline crash analysis (`927e16f2` code, fixed kit/guest, CrossOver 26.3 trial + GPTK 4.0b4, read-only `/Volumes/GTA6`, 18:52:49-19:25:27Z) | **Breakpad telemetry block:** loopback-only networking in `larp-hle` (non-loopback Winsock/DNS/`WinHttpConnect` denied; proxy/WPAD/PAC ignored; `wininet`/`urlmon` refused) plus Play #4 proxy env vars to `http://127.0.0.1:1` and `NO_PROXY=localhost,127.0.0.1`; caveat: release `larp.exe` emitted 0 debug lines with `RUST_LOG=...=debug`, Breakpad still logged local upload setup (38 lines, no HTTP response), and TX delta matched normal SMB traffic, so direct `WinHttpConnect` denial logging needs an opt-in diagnostic/debug build. **Offline Play #3 minidump:** faulting module was the translated game image module (not `larp.exe`/D3DMetal/DXGI/Wine); faulting thread was worker `tid=324` (4 game-image frames -> HLE thread entry -> `kernel32` -> `ntdll`), not the main render/submit thread (kept presenting 30.0-30.3 fps ~11 s after fault); fault at 18:44:53Z offset `0x38` `rax=0`, no input since 18:42:55Z, player at origin; earlier `rpcrt4`/null-slot/FidelityFX warnings ruled out as immediate triggers; hypothesis is worker-thread state/lookup null during post-`LEGAL NOTICES` init/streaming. **Fully warm Play #4: 32m38s** (1,957.4 s), all caches reused: RX 1.375 GB (27.5% of 5 GB), TX 60.95 MB; manifest loaded 60,656 entries in 3.978 s, 0 not-saved; all 60,673 pipelines ready at t=145 s (2m25s, `skipped_with_blob=57,896`, `manifest_skipped=57,896`); `loaded_with_blob=2,777` (compute 2,729 in 12.2 s), `made_without=0`, `no_blob_from_host=0`, `written=0`, errors 0 across 48 snapshots; cache +132 B, d3dm 1.2 GiB, 0 `MTLCompilerService` helper crashes (vs 25 uncached). Warm progression: first 1280x720 swap chain 4m38s, `ACCOUNT PICKER` 24m09s -> 20 draws/frame `UI TEXT SIZE` -> 23 draws/frame `FINISH SETUP?` -> 44 draws/frame `LEGAL NOTICES` -> 3 draws/frame loading spinner; main menu/world not reached. **Deterministic `0xc0000005` reproduced (`rc=5`):** two first-chance -> unhandled faults on the same 7-frame call chain/worker routine inside the game image module (19:25:07Z read offset `0x18`, unmapped non-null invalid `rax`; 19:25:08-12Z read offset `0x38`, `rax=0`, same as Play #3), at 3 draws/frame (~1.375 GB RX) vs Play #3 50 draws/frame (~1.309 GB RX) -> deterministic post-`LEGAL NOTICES` boot/init crash, not focus loss/compile/GPU fault/idle wait. Clean teardown, min free disk 8.93 GiB, post 10.99 GiB exact/11 GiB df. UI FPS 16.5-30.3 median 30.0 (setup/UI only), VRAM 1,679 MiB max; 0 page faults/fence/D24/D32/FSR4/AGX/manifest-not-saved; warnings 5 GFX10 compute translation failures, 2 host DLL refusals, 2 null-slot, 2 commit-headroom, 0 bulk-compile throttles. Graphics stack, warm manifest and pipeline library are stable on the M2 Air; the title-side worker-thread crash is the only blocker to main menu/world. Next: inspect the faulting function privately on the PC vs a known-good Windows run and optionally add an opt-in net diagnostic/debug build. |
| Physical MacBook Pro M2 Pro 16 GB LAN validation (`Mac14,9`, 10-core M2 Pro, macOS 27.2 26B123, PR #19 head `72b90bc1`, D3DMetal 4.0b4 non-`.app` overlay, read-only LAN `/Volumes/GTA6`, 20:33:57-21:08:36Z) | Preflight: 16 GB unified, free disk 135 -> 129 GiB, `ALL_WINE_STOPPED` before/after, `/Volumes/GTA6` unmounted cleanly. Fresh kit `make-kit.sh --test` 9m51s exit 0 (asset policy, 67 synthetic shaders, Node 362/366 pass 4 skipped, src-tauri 191/196 pass 5 ignored, Chromium UI pass); `verify.mjs --kit --rosetta` 21/21 (transfer p50 172-199 us, p95 230-563 us, max 2.95-3.24 ms); private guest zip and `play/bin/larp.exe` hash matched staged fixed-head artifacts, layer v62; 2.11.0 app `--dry-run` valid (no layer 62/63 error). Clean GPTK 4.0b4 overlay: non-`.app` directory symlinked into untouched notarized `/Applications/CrossOver.app` 26.3.0.39832, overriding only `lib64/apple_gptk/` plus `D3DMETAL_FRAMEWORK_PATH`; editing a copied `.app` invalidated notarization/`CodeResources` and left quarantined symlinks, causing macOS 27 "is damaged"/`SIGKILL`; overlay had zero popups and left the installed app/old bottle untouched. LAN direct ~10 ms; sequential 16 MiB reads 2.00 then 2.81 MiB/s. **Synthetic gate PASS** (14 s): FL 12.0, SM 6.8, enhanced barriers/tier 3, wave 32-32, int64, mesh, DXR 1.1 false (software 64 rays/768), local budget 12,124 MiB; D32 6/6, D24 6/6, 4 frames/2 resizes, queue recovery + swap-chain recreation true, 0 page faults/fence timeouts; composition, indirect clamp, mesh replay/weights, 64-bit atomics, packed lighting, offsets, gradients, gather, RGB32 and volume probes pass. **Prepare shaders PASS:** 495 s wall (416 s translation), 25,753/25,985 containers, 1.1 GiB cache, 0 pipelines. **Cold-cache Play 10m49s** (649.0 s) exited `rc=5`: 51,849 created without blob (50,469 graphics 73.96 s; 1,380 compute 1,036.5 s cumulative, max 42.2 s), 67 with blob, 51,839 blob entries written (12.7 MiB; 0 failures/refused/damaged), final cache 1.4 GiB (pipelines 328 MiB; manifest 1,660,968 B), 0 `MTLCompilerService` crashes, log 0 errors/135 warnings, peak VRAM 1,610/12,124 MiB, swap 3,147.56 -> 3,078.44M, free disk dipped 1.3 GiB. UI `ACCOUNT PICKER` (30.0 fps/19 draws) -> `NAVIGATION EXPERIENCE` -> `LEGAL NOTICES` -> loading spinner -> deterministic title worker-thread `0xc0000005` read at offset `0x38` `rax=0`, same 7-frame chain as Air Play #4 (4 title image, 1 larp, kernel32, ntdll), 4 consecutive unhandled entries; not RAM/swap/GPU/shader-cache (16 GB, ample headroom). Main menu/world not reached; PC-side private faulting-function investigation remains next. Direct LAN RX 1.907 GB (38.13% of 5 GB decimal) / TX 68.81 MB. |
| Physical MacBook Air M2 warm LAN Play #5 (fixed kit `927e16f2` + private guest, existing CrossOver-GPTK4.app + `CausewayGPTK4`, read-only LAN `/Volumes/GTA6`, 21:05:44-21:15:37Z) | Setup: 8 GB M2 Air, macOS 27.4 26D5036g, AC power, caffeinate; PR #19 head at test time `72b90bc1` (kit rebuild skipped because it has identical macOS code to `927e16f2`); direct LAN Tailscale route 6-17 ms; sequential 16 MiB reads 1.66 and 1.69 MiB/s (~3.9x faster than old relay/hotspot 0.42-0.45 MiB/s); `/Volumes/GTA6` read-only and unmounted cleanly; free disk 15.35 -> 12.40 min -> 14.45 GiB exact / 14 GiB `df` post, swap 1.59/3.07 -> 2.21/3.07 GiB, VRAM 569 -> 1,719 peak / 5,461 MiB. Sanity gate: dry-run PASS; direct `guest-check --graphics --present` rc=0 PASS (FL 12.0, SM 6.8, enhanced barriers true, D32 6/6, D24 6/6, Present 4 frames/2 resizes, pipeline libraries reloaded 64 words + 33,153 px, 0 page faults/fence timeouts). Quirk: `Causeway.app --test-layer graphics` logged "Guest checks passed." with facts true yet returned exit 1 (`session.rs:120` requires wrapper exit 0 + log verification); direct `guest-check` returned 0. Breakpad loopback policy/proxies produced 38 local payload lines, no outbound. **Warm Play #5: 9m54s** (593.3 s), identical settings to Play #4: manifest loaded 60,656 entries in 3,958 ms at t=54 s; all 60,673 pipelines ready at t=102 s (1m42s; `skipped_with_blob=57,896`, `manifest_skipped=57,896`) vs t=145 s Play #4; first 1280x720 swap chain t=120 s (2m00s) vs t=278 s Play #4 (~2.3x faster); `loaded_with_blob=2,773` (compute 2,729 in 15.5 s; graphics 16 in 481.7 ms; mesh 28 in 47.2 ms), `made_without=0`, `no_blob_from_host=0`, `written=0`, `write_failed`/`damaged`/`refused`=0; cache byte delta 0 (1,296,344,794 B); Apple d3dm cache steady 1.2 GiB; 0 `MTLCompilerService` crashes in 21:*. Progression/trigger isolation: setup screens skipped from saved data; 21:11:42Z ACCOUNT PICKER (Y)/PLAYER (A) 11 draws/frame, 30.0 fps, VRAM 1,638 MiB, no overlay; 21:13:38Z Return 280 ms did not advance; 21:13:58Z Return 350 ms advanced (9->23->48 draws) to ROCKSTAR GAMES LEGAL TERMS & POLICIES at 21:14:02Z (30.0 fps, VRAM 1,718 MiB); idled untouched ~45 s (21:14:02-21:14:46Z) with 0 exceptions, steady 30.0 fps/48 draws, RxDelta 1.205 GB; 21:14:58-21:15:03Z toggled Privacy Policy + Terms of Service checkboxes, Down to highlighted Confirm > (51 draws, 28-30 fps, VRAM 1,719 MiB, 0 exceptions); 21:15:20Z Return 250 ms on Confirm ("Confirm setup and start the game.") -> crashed 1-2 s later (21:15:21-22Z) rc=5 at RxDelta 1.301 GB. Main menu/world not reached. **Crash 3-for-3 deterministic across Play #3/#4/#5:** two first-chance -> unhandled `0xc0000005`, read offset `0x38`, `rax=0`, same worker instruction offset and 7-frame chain in game module; title state Game Running, Frame 6662, Game Running Time 0h:8m:55s, Streaming Requests 1, TileHeap 184/2400 MiB, 0 script threads, player at origin. Metrics: UI >=11 draws/frame 42 samples 28-30 fps median 30.0 (UI only); draws/frame histogram 1:44, 2:1, 9:1, 11:27, 34:4, 47:1, 48:10; 0 page faults/fence/device removed/DXGI/D24/D32/FSR4/AGX/metal-shaderconverter/manifest-not-saved; 5 GFX10 compute translate failures, 2 host DLL refused, commit headroom 3, bulk-compile throttle 1; teardown `leftover_wine_procs []`, `ALL_WINE_STOPPED`, unmount successful. **Metered/LAN:** Play #5 start Rx 75,204,764 / Tx 3,406,420 B; end Rx 1,376,661,380 / Tx 66,430,932; delta RX 1,301,456,616 B (1.301 GB / 1.212 GiB), TX 63,024,512 B (63.02 MB / 60.10 MiB); DERP/metered RX during Play #5 = 0.00 MB (direct LAN; brief idle relay at t=450 s while RX flat, restored via ping); final after unmount Rx 1,376,680,760 / Tx 66,457,592; prior metered runs ~2.684 GB of 5 GB. Fast LAN (~4x), zero DERP, clean log scan and flawless warm cache/Legal Terms idle+toggle prove the crash is not SMB/relay timing, GPU, cache or the Legal Terms screen itself: it fires 1-2 s after Confirm during post-confirm start/transition. Root cause remains the PC-side title worker path. |
| Physical MacBook Pro M2 Pro 16 GB warm Play #2A and `LARP_VIEW_JOIN` fix run (PR #19 head `60116dfe` private guest, D3DMetal 4.0b4 non-`.app` overlay, read-only LAN `/Volumes/GTA6`, 21:14-22:10Z) | **Play #2A (pre-fix warm repeat):** reproduced the deterministic title worker-thread `0xc0000005` read at offset `0x38` with `rax=0` and the same 7-frame chain while sitting on `CONTROLLER DISCONNECTED` (9 draws/frame) *before* Account Picker/Navigation/Legal input, proving the fault is background init rather than gated on pressing past Legal Notices. Warm stats: manifest loaded 51,904 undescribed entries in 3,660 ms (listed/queued 60,673); all ready; `loaded_with_blob=1,497` (compute 1,474 in 3,074 ms; graphics 14 in 234 ms; mesh 9 in 2 ms), `made_without=6,706` (compute 1,255; graphics 4,358; mesh 1,093), `written=6,474` (1.6 MiB payload, 0 failures), cache grew to 1.4 GiB (pipelines 353 MiB; warm manifest 1,660,968 -> 1,941,032 B); 28 new `MTLCompilerService` helper crashes, 82 AGX `GetRenderPipelineState` errors; peak VRAM 1,701/12,124 MiB, free disk 129.43 -> min 127.55 -> post 128 GiB, swap 3,038 -> max 4,590M; LAN RX +1.267 GB / TX +44.88 MB; total Play #2A RX/TX +1.304 GB / +46.33 MB. **Fix run (new private guest from `60116dfe`, `LARP_VIEW_JOIN` unset, 21:39-22:10Z, 30m06s):** logged `joining live views (LARP_VIEW_JOIN) macos=true enabled=false`; **0 crashes, 0 page faults, 0 unhandled exceptions across 30m06s and 2.594 GiB RX** - the earlier background init crash was eliminated in this run. Blob/cache totals: `warm-manifest-v1-cw-1.bin` lookup missed (3,637 ms) while reusing the scoped blob cache; new manifest saved 2,317,032 B alongside the older 1,941,032 B manifest; `loaded_with_blob=5,047` (compute 2,729 in 6,869.7 ms; graphics 476 in 635.8 ms; mesh 1,842 in 262.0 ms), `made_without=7,315` (compute 0; graphics 507 in 74.5 s; mesh 6,808 in 923.9 s, longest 3,704.5 ms), `no_entry=7,317`, `written=7,278` (1.8 MB payload, 0 failures/refused/damaged), cache pipelines 353 -> 507 MiB, shaders 1.0 GiB, images 117 MiB, dstorage 24 MiB. **New hard blocker:** D3DMetal 4.0b4 AGX mesh-pipeline compile deadlock. The `Compiling pipelines 12169 / 22866` overlay froze over a dark 3-draw spinner; both pipeline workers were permanently blocked in mesh compilation (`CreateRenderPipelineStateWithMeshDescriptor -> createMeshProgramVariant -> _dispatch_group_wait_slow -> _dlock_wait`), `MTLCompilerService` idle at 0.0% CPU, with 47 new `MTLCompilerService` `.ips` crashes and 1,546 AGXMetal XPC interruption errors (1,514 `GetRenderPipelineState` + 32 `CompilePipeline`). The stuck watchdog released the render-phase wait at 22:00:25Z (`left=10697`) but the overlay stayed frozen through the 22:09:55Z hard cap; main menu/world, Account Picker and Legal Terms were never reached. Cache 507 MiB, peak VRAM 2,507/12,124 MiB, free disk 128 -> min 124.58 -> post 127 GiB, swap 4,310 -> max 6,856M -> post 3,955M; tracing WARN 248, errors 0; teardown clean. Next: warm rerun on the Pro with this cache/manifest and the draft's new default compute-mesh replay on D3DMetal (`LARP_METAL_MESH_NATIVE=1` restores native mesh for rollback/A-B); main menu/world still unverified. |

On a hosted Apple Silicon runner with working Rosetta, CI also downloads the
[Wine Stable 11.0_1 x64 archive](https://github.com/Gcenx/macOS_Wine_builds/releases/tag/11.0_1),
checks its SHA-256 and runs the packaged launcher's path, runtime, loader, file, memory and device
checks with an empty home and private prefix. A reported playback endpoint also enables
the silent playback check. The runner discards this installation.
No Wine binaries, prefix, game files or personal logs enter the kit. The standard Wine
build cannot verify D3DMetal or actual gameplay.

Earlier checks on arm64 macOS 27.2 covered the following.

- Both the default and all-features Rust workspace tests passed. The release CLI and the
  signed app each passed both hardware checks. Run `"$app/Contents/MacOS/causeway" --metal-check`
  to check the app binary without opening a window.
- The packaged app opened the native picker, Settings and Console. For isolated UI tests,
  set `HOME` to a temporary directory and leave `CFFIXED_USER_HOME` unset. Overriding both
  made AppKit return a null file panel and the dialog library panicked.
- The Windows and Mac UI previews passed. Windows layer and launcher checks on this Mac
  used the MSVC target with placeholder build tools. They check Rust types only. Use
  Windows CI for linking and runtime tests. The two shader cache key routines produced
  identical source bytes before and after the D3D12 gate with both LF and CRLF files.
- Co-op flow, retry and rollback tests used local fixtures. Those tests did not run a live
  session, Wine or a game on that Mac.

## Use the launcher

**Play** uses the same sunset mark, Coast palette and Lagoon artwork as the Windows
launcher. The headline reflects your local paths. **Ready to launch** means the
selected files passed the launcher checks. Run **Checks** to exercise Rosetta, Wine
and graphics separately. Having paths in place does not establish playability.

Once all four paths are valid, **Play** shows the current console, resolution
and intro choices. Set a frame cap of **30**, **40** or **60** FPS, or select
**Game** to return control to the game menu. The millisecond target is the
budget per rendered frame. For measurements open **Console → Frames**.
The **Graphics**, **Controls** and **In-game settings** buttons lead straight
to their editors. **Paths and tests** brings back every path, the import
check and the individual tests. When any path fails validation the launcher
shows setup again.

In **Settings → Appearance**, pick one of the seven desktop palettes or **Follow
macOS** for automatic light and dark colors. Choose **Classic** for the vector
waterfront or **Compact** to hide the picture. These choices stay in the webview
on this Mac. They never edit the Windows launch script, game settings or Wine
prefix. Set `LARP_APPLE_HOME=0` before starting the app executable to go back to
the original Mac layout without clearing your preferences.

On the first run, **Play** shows a short **Getting started** checklist for the game
folder, Causeway folder, Wine or CrossOver executable and prefix. Each unfinished
step opens **Mac setup**. **Dismiss** hides the checklist until **About Causeway**
uses **Show getting started** to bring it back. **About Causeway** in the sidebar
also shows the launcher version, architecture, hardware report, memory budget and
setup readiness. **Copy report** and **Save report** create a plain-text support
report with those facts, capability flags, readiness, chosen launch settings and
the newest log tail: at most 64 KiB and the last 80 lines. The header leaves
configured paths out. In the log tail your home folder is replaced by `~` and
other `/Users/<name>` folders by `/Users/<user>`. Review the text before sharing it.

In the same Appearance section, **Accessibility** offers **Interface size**
(Standard, Large, Extra large), **Spacing** (Comfortable, Compact) and **Motion**
(Follow macOS, Reduce motion). They scale launcher text, tighten rows and turn off
interface transitions and smooth scrolling with CSS only. Choices stay in this
webview's local storage. They never reach Wine, the game or Windows settings.
**Restore defaults** returns colors, play screen, size, spacing and motion to the
standard look. With `LARP_APPLE_HOME=0` the appearance and accessibility overrides
are removed until that layout is enabled again.

Click **Search** on **Play** or press **⌘K** from any page. Type a setting,
a page, or a switch name such as `LARP_METAL_GRADIENTS`. Move with the arrow
keys and press Return to reveal the control. A greyed-out result takes you
to its row so you can read the prerequisites. Search never starts a test,
edits a setting or opens a file. Press Escape to return to the previous page.

### Save different launch settings

Choose **Profiles → Save current** to keep a named configuration on this Mac.
Profiles work before you choose game files. Save a baseline, adjust a single
setting and save a second profile. The page shows the current and saved values
side by side. **Apply profile** writes the reviewed settings for subsequent
launches. **Undo profile change** is available until you change the active
setup again or close the launcher. Changing the profile name or deleting a
saved copy leaves your active settings alone.

Up to 24 names fit in `macos-profiles.json` beside the active `macos.json`.
The list covers the console model, frame cap, resolution, graphics, input,
audio and compatibility controls. Paths, automatic backups and the upscaler
stay with the current installation. A preset cannot approve loading an
external FSR library. Select that in Settings after checking your package.
Profiles do not contain saves or the in-game F10 file. If another window
changes the setup before you apply a profile, reload and review it again.
Set `LARP_APPLE_PROFILES=0` to hide Profiles without removing any copies.

**Export** writes a versioned JSON file with profile names and their snapshot
settings. Paths, the upscaler, automatic backup choices, saves and the F10 file
are never included. **Import** reads only a Causeway profile export up to 128 KiB
and keeps at most 24 profiles. A profile with the same name and identical settings
is skipped; a name already in use with different settings stops the whole import
without changing the catalog. The import is idle-only and checks the reviewed
catalog revision under the same lock as other profile edits, so a stale window
must reload before importing. Your active settings, paths and saves stay in place.

**Try once** starts Play with the selected profile after confirmation.
The launcher keeps the overrides in memory for that run only. The next
normal launch uses your previous settings. The game can still change saves
and its own settings. Automatic save protection follows the current setup.
A profile or path change after review stops the launch before Wine starts.

For regular launches, layer tests, import checks and shader preparation,
Causeway verifies the displayed setup while holding the same lock used for
the Wine session. If another window changed the choices, press **⌘R** and
review the refreshed setup. `LARP_APPLE_REVIEW=0` restores the earlier
behavior of using the latest saved choices. One-time trials still require
a current review and the file checks still require the confirmed paths.
With review enabled, **Checks** also rechecks the setup before each Wine
step. If another window saves new choices mid-run, the report keeps the
completed results, marks the batch as stopped and skips the remaining steps.
Refresh the setup before comparing a complete run.

### Set up the Mac

**Mac setup** reports the OS, CPU, memory, the highest Apple GPU family recognized by
this build, and Metal capabilities. No serial number or hostname is collected. The same
report is available from `larp metal-info` or the app's `--metal-info` flag. A missing
default GPU leaves the offline tools available. The native Metal ray tracing API can be
present without hardware acceleration. Check DirectX ray tracing and mesh shaders inside
Wine separately. There is no chip-name allowlist.

**Checks → Run checks** verifies the signed app, reads the hardware report and runs
the native GPU tests. [Add Wine or Rosetta](macos-testing.md#run-checks-in-the-app)
to the same report without Node, a game selection or a terminal. Results stay local.

**Check Metal** runs the transfer, draw and texture tests on the Mac itself. Open **Results**
to see each result, including failures. **Settings** (⌘,) controls the next launch.
Choose **Settings → Folders** to open saves, caches, logs or settings in Finder.
**Console** (⌘L) switches between Metal results and the latest Wine session. The Wine view
follows up to 64 KiB of combined output. Older log files stay on disk.

In **Console**, the level buttons count and filter **All**, **Info**, **Warn**
and **Error** lines. Levels come only from log tokens: Wine-style `err:` and
`warn:` prefixes or whole words such as `ERROR` and `WARN`, so ordinary text does
not match. Search highlights matches in the shown lines; previous and next jump
between matching error rows first, then warning rows. **Copy shown lines** copies
only the filtered view. Shortcuts are `Cmd+F` for search, `Escape` to clear it,
and `F8` / `Shift+F8` to jump. Follow is turned off for a filtered or searched
view so the position cannot move under you.

**Settings › Folders** shows the selected profile's shader cache folder size,
file count and backend (Wine or D3DMetal). **Clear…** asks for confirmation, then
removes only that backend's compiled shader cache while leaving the other
backend's cache, game saves and settings alone. The next run compiles shaders
again. Clearing is refused while Wine or a layer test is running. Links and
special files are counted but never followed or removed; if they are present,
use Finder instead. **Check again** refreshes the size after another run.

| Contents | Mac location |
| --- | --- |
| Selected folders and launch choices | `~/Library/Application Support/Causeway/macos.json` |
| Game data and settings | `~/Library/Application Support/Causeway/data/` |
| Rebuildable shader and pipeline cache | `~/Library/Caches/Causeway/cache/` |
| Layer checks and play logs | `~/Library/Logs/Causeway/` |

The offline CLI respects `LARP_GAME_DIR`, `LARP_DATA_DIR` and `LARP_CACHE_DIR`. The launcher
uses its own Mac folders and removes inherited `LARP_*` values from the Wine command.
It leaves Windows `launcher.json`, `game-dir.txt`, `options.ini` and PowerShell scripts alone.
Keep game files, prefixes and outputs outside the checkout. See the [asset policy](asset-policy.md).

### Check shader translation offline

On macOS and Linux, `target/release/larp shader-check` creates 67 synthetic
programs in memory. It checks the DXIL containers, stage identifiers and
pipeline metadata. The set covers linked mesh and depth programs, pixel
output, direct and batched compute replay, triangle weights, indirect arguments, ray preparation
and traversal, packed light writes and reads, depth loads, 3D textures, writable mip dimensions,
signed texture offsets, [independent texture gradient precision](#texture-gradient-precision),
[exact gather positions](#gather-positions), pixel comparison samples, three-channel buffers
and native, emulated and grouped 64-bit image updates. It needs no files from a game, Wine,
graphics driver or external compiler. The [portable kit](macos-kit.md)
runs this check with `Tools/larp`.

For a second check, point `CAUSEWAY_DXV` at a trusted native Microsoft DXIL
validator executable. Use absolute paths. This is optional. No executable is
searched for or downloaded.

```sh
export CAUSEWAY_DXV="/absolute/path/to/dxv"
target/release/larp shader-check --validate
```

If your toolkit supplies a DXC library with `IDxcValidator`, build the
local adapter instead. Leave both variables set for the command.

```sh
export CAUSEWAY_DXC_LIBRARY="/absolute/path/to/libdxcompiler.dylib"
bash tools/macos/build-dxc-tool.sh
export CAUSEWAY_DXV="$PWD/target/guest/bin/dxc-library"
target/release/larp shader-check --validate
```

The adapter prefers Apple Silicon and uses Rosetta for an Intel-only library.
The same script on Linux supports `libdxcompiler.so` and `libdxil.so` for
validation. A compiler-only library may lack the validation interface.
A validation request checks a good and a bad input first. The validator
receives the emitted bytes on standard input through a temporary file unlinked
before use. Only select tools you trust with those bytes. No signed output is kept.

With the same environment, run `cargo test --locked -p larp-shader` for
the wider synthetic suite, or `target/release/larp translate --validate PATH`
for a local batch. On macOS and Linux validation defaults to at most four workers.
Use `--jobs 1` to limit memory use. A validation run fails if it emits no
programs or if any emitted program fails validation. Review translation failures
separately. Pipeline creation and checking actual GPU results still require
the Windows runtime. Unset `CAUSEWAY_DXV` and `CAUSEWAY_DXC_LIBRARY` when done.

### Build a test guest

On Apple Silicon or Linux, install rustup and [Zig 0.15.2](https://ziglang.org/download/).
Put `zig` on PATH or set `ZIG` to its absolute path. Pick a **new** folder outside the
checkout. The script adds Rust's `x86_64-pc-windows-gnullvm` target. No Windows SDK is needed.

```sh
bash tools/macos/build-guest.sh "$HOME/Causeway guest"
```

For a quicker build while developing use `--debug` before the folder. Both builds use
the layer's x86-64-v3 target. They include the public stubs and notices. They omit private
data, shader replacements, Windows runtimes, Wine and commercial translation software.
Keep this test folder separate from a working Windows install.

The default build needs no external shader compiler. To embed the 64-thread argument
clamp and seven ray preparation passes, choose **one** trusted local DXC that can compile Shader Model
6.0. This step is optional. Use an absolute path and keep the compiler and its validator
together. For example, if your graphics toolkit supplies a DXC library, run

```sh
CAUSEWAY_DXC_LIBRARY="/absolute/path/to/libdxcompiler.dylib" \
  bash tools/macos/build-guest.sh "$HOME/Causeway guest with DXC"
```

For a native command-line compiler use `CAUSEWAY_HELPER_DXC="/absolute/path/to/dxc"`
instead. The library option builds a small host tool for the library's architecture.
An Intel-only library requires Rosetta. No compiler, toolkit or DLL is redistributed.
The two- and four-part clamps and ray helpers are built from the layer's own HLSL. The build
rejects incomplete compiler output. On Wine the guest tries the embedded shader first
and retries runtime compilation if the driver refuses it. **D3D12 frame** reports
`precompiled`, `parallel` or `serial` after the GPU result matches. See
[Wine shader helpers](#wine-shader-helpers) for the runtime fallback and opt-out.

#### Build a guest with real local title data

`build-guest.sh` and `make-kit.sh` deliberately unset `LARP_TITLE_DATA` and build with
the public stubs (`crates/larp-title`), so a shipped or shared kit never carries
title-derived bytes. Without real title data the guest stops in Play with errors such as
`no table of the pieces functions for this build (pieces): streamed buffers cannot be bound`;
that guest only checks CPU, runtime and synthetic graphics paths.

For a local combined test, build the x64 guest from the same branch commit with your
own local title-data folder set through `LARP_TITLE_DATA`. Keep that folder and the
resulting executable private and local; never commit, upload or share either. The
launcher and kit tools do not need title data themselves.

- On Windows with the pinned Rust toolchain and title data outside the repository:

  ```powershell
  $env:LARP_TITLE_DATA = 'C:\local\title-data'
  cargo build --release --locked -p larp --target x86_64-pc-windows-msvc
  ```

  Use the repository `.cargo/config.toml` (x86-64-v3) rather than the owner rig's
  `.cargo/rig.toml`, so the executable matches the release workflow and runs under
  Rosetta. The artifact is `target\x86_64-pc-windows-msvc\release\larp.exe` (or under
  `CARGO_TARGET_DIR` when set). `CAUSEWAY_LOADER_PROBE=1` is only needed for the
  dedicated `guest-check --loader` probe, not for Play or shader preparation.
- On the Mac, leave the extracted kit's `Guest` folder and `Kit.json` unchanged so
  `Tools/verify.mjs --kit` still validates. Stage the PC-built `larp.exe` (or a prepared
  guest folder containing it) in a separate local folder outside the kit, for example
  `~/Causeway-Real-Guest`:

  ```sh
  mkdir -p "$HOME/Causeway-Real-Guest/play/bin"
  cp /path/to/larp.exe "$HOME/Causeway-Real-Guest/play/bin/larp.exe"
  cp "/path/to/Causeway Mac/Guest/layer-version.txt" "$HOME/Causeway-Real-Guest/"
  ```

  Copy `CREDITS.md`, `THIRD-PARTY-NOTICES.txt` and the other notices beside it if you
  want the folder layout to match `Guest`. Start with `larp.exe` only and **no**
  `shader-replace-200`: absent replacements select the translator fallback. Add a
  trusted local Windows package's `play/bin/shader-replace-200` only as a separate A/B
  after that baseline boots, because precompiled replacement DXIL bypasses some D3DMetal
  translator rewrites. In `Causeway.app` select `~/Causeway-Real-Guest` under
  **Causeway folder**, select the D3DMetal 4.0 beta 3+ runtime and its dedicated bottle,
  turn **D3DMetal + Rosetta** on, select your own game folder, then click **Recheck**,
  run **Startup & paths** and **D3D12 frame**, **Check imports…**, **Prepare shaders**
  (**Shaders only**) and finally **Play** (try Series S / 720p / 30 FPS / RT off first).
  This keeps the stock kit verifiable while letting shader preparation and Play load
  the title-data guest.
- If you instead replace `Guest/play/bin/larp.exe` inside an extracted kit, `Kit.json`
  no longer matches and `Tools/verify.mjs --kit` refuses the kit. Build a fresh kit
  copy or run launcher checks without `--kit` verification. Keep the original title-data
  files, `larp.exe` and the guest folder out of git, reports and public releases; review
  `docs/asset-policy.md` before sharing logs or binaries.

### Test Rosetta before Wine

The test kit includes **Mac setup → Check Rosetta**. For the same button in an app built
from source, add `--rosetta` to `bash tools/macos/build.sh`. This adds Rust’s Intel Mac
target, signs the helper and seals it inside the app. Only **Run check** or passing
`--test-rosetta` to the packaged launcher starts the helper. macOS may offer to install
Rosetta. No Wine prefix or game is required.

The optional x86_64 helper uses the baseline instruction set to check the processor
before running any advanced instructions. Building it adds the x86_64 Apple Rust
standard library to the pinned toolchain. It does not install or start Rosetta.

```sh
bash tools/macos/build-rosetta.sh
ROSETTA_ADVERTISE_AVX=1 target/macos/rosetta
```

Run the second command on Apple Silicon with Rosetta installed. It checks that
macOS is translating the process, reads CPUID and uses XGETBV only when OSXSAVE
is available. Then it compares variable shifts, fused rounding, half conversions,
integer bit operations and byte order against exact values. Exit 2 means the required
features could not be verified. Exit 1 indicates another failure such as an arithmetic
mismatch. The guest repeats these checks inside Wine.

The **Runtime** check records Wine’s numeric version and host, a translator
hint and whether Causeway chose the Rosetta path. A loaded CrossArch module
takes precedence over a VirtualApple CPU brand. In that case Causeway uses
ordinary x86 feature checks and skips Rosetta-only write-back, split-store and
sparse tile paths. Darwin still gets the shared Wine memory fixes. Turn off
**Settings → Rosetta → Identify the translator** to compare the earlier CPU
brand behavior. The hint does not certify that a particular Wine build works.
The separate Intel helper only checks Rosetta itself.

Our virtual M1 runner on macOS 15.8.3 advertised AVX2, FMA and F16C without OSXSAVE.
A separate x64 process ran these instructions correctly across eight threads. Causeway
now uses this extra check on Rosetta when all required instructions are advertised
but OSXSAVE is absent. The Windows guest also requires Wine and the virtual Apple CPU.
It launches the same executable with `--vector-probe`, without game arguments. A crash,
timeout, missing result or incorrect calculation keeps the CPU check closed. A missing
instruction or an explicitly disabled XCR0 state cannot take this path.

Turn off **Settings → Rosetta → Verify Rosetta AVX** for the guest, or set
`LARP_ROSETTA_AVX=0` for a direct command, to compare ordinary x86 state detection.
The standalone helper uses its own process settings. Starting the arm64 app alone
never runs the helper.

### Exercise the guest

With a configured Wine environment and a dedicated prefix, run each step separately.
The executable must come from this branch. Older Windows releases can still run `config`.

```sh
cd "$HOME/Causeway guest/play"
"$WINE" bin/larp.exe guest-check
"$WINE" bin/larp.exe guest-check --loader
"$WINE" bin/larp.exe guest-check --files
"$WINE" bin/larp.exe guest-check --memory
"$WINE" bin/larp.exe guest-check --devices
"$WINE" bin/larp.exe guest-check --audio
"$WINE" bin/larp.exe guest-check --spatial
"$WINE" bin/larp.exe guest-check --graphics
"$WINE" bin/larp.exe guest-check --present
```

Set `WINE` to the executable and export `WINEPREFIX` before running those commands.
For manual Wine or CrossOver guest checks, also export `ROSETTA_ADVERTISE_AVX=1`
(and `LARP_D3DMETAL=1` for the D3DMetal compatibility profile). The launcher sets both
automatically when **D3DMetal + Rosetta** is selected; without `ROSETTA_ADVERTISE_AVX=1`
the translated CPU can miss AVX/x86-64-v3 and the non-graphics checks do not reach the
20/20 result seen on the M2 Air. Use
`bin\larp.exe guest-check` directly on Windows. Every check exercises the CPU features
and arithmetic in the translated process, thread-local storage, the Windows performance counter
across threads and a handled Windows exception. Run the optional checks separately to keep
one failure from hiding another.

| Flag | What to look for |
|---|---|
| `--files` | Check temporary files with mixed-case Unicode names, Windows sharing rules, overlapped reads, mapped writes and replacement. |
| `--loader` | Map a built-in x64 executable, bind its single test import, run its entry and check independent static TLS with callbacks on four workers. Available with the [guest build](#build-a-test-guest). |
| `--memory` | Dirty pages and reset, writes shared across two aliases, isolation after remapping and a partial commit that preserves adjacent protections. Also checks 34 [translated write cases](#rosetta-memory-writes), 99 split stores, 12 cache-line clears and 20 cache write-back cases on synthetic inputs. The launcher adds eight [pressure checks](#when-the-mac-runs-low-on-memory). |
| `--devices` | Default WASAPI playback format, Raw Input device counts, XInput slots and [simulated controls](#switching-apps-and-reconnecting-a-controller). No recording, playback, physical button readings or hardware IDs. A missing endpoint or pad is informational. |
| `--gamepads` | Receive synthetic packets over the private [Apple gamepad](#apple-gamepads) pipe. Start this from the Mac launcher. |
| `--audio` | Streams silence through the default shared WASAPI output. Checks that the clock advances and the queue consumes frames before and after a restart. Requires a working playback endpoint. No microphone or device IDs. |
| `--spatial` | Activates the default output’s `ISpatialAudioClient` and two static audio objects at 48 kHz. Sends silence in 48 event-driven updates over two starts. No microphone or test tones. |
| `--graphics` | Compiles synthetic shaders, clears and draws a scissored triangle, waits for a fence and compares all 33,153 pixels with a CPU reference. Read the driver capability lines even if the pixels match. |
| `--present` | Draws and verifies four frames in a temporary window. The swap chain grows to 389 × 215 and returns to 257 × 129. The scissor changes on every frame. On D3DMetal it also checks recovery from simulated queue loss when enabled. An accepted Present does not prove the compositor displayed it. |

**File access** in the launcher creates one private temporary folder under data and one
under the selected graphics cache. It writes different inputs to catch a swapped drive
mapping. Wine reads each file in reverse chunk order, maps the last 65,573 bytes from a
64 KiB boundary, changes them and replaces a placeholder. The Mac checks both inputs
and both replies before cleaning up. A standalone `guest-check --files` uses the Windows
temporary directory and reports `host false`. To check the actual paths from Terminal,
use the app's `--test-layer files` command or add `--files` to the Wine verification run.
This checks small files and does not measure storage performance.

The loader check uses the regular preparation, mapping, import binding, static TLS
redirection and thread notifications with a [small C++ program](../crates/larp-loader/probe/threads.cpp).
Only that program can run. The guest creates a fresh directory under the Wine or Windows
temporary folder, verifies the prepared file, unloads it and removes the file and directory.
A forced stop may leave this temporary copy behind. A fifth worker verifies the host's own thread-local storage after unload. The probe
does not use the game exit handler.

Eight threads then append 256 synthetic reports to a new temporary file.
The check verifies every header against its own text and removes the file.
It never reads the real crash log or triggers a crash. Wine 10 and 11 can
read the same end-of-file position on two threads. For grouped crash reports,
Causeway tries to lock a shared byte outside the normal log for up to 100 ms
before falling back to a single unlocked write. Turn off **Settings → Wine → Runtime →
Keep crash reports together** to compare. With a direct guest command,
`LARP_CRASH_RECORD=0` restores separate writes during play. The loader
check always exercises the grouped path.
On Windows CI, `CAUSEWAY_LOADER_PROBE=1` asks Clang and LLD to build the fixture.
The Mac guest script sets this variable and uses Zig. Normal Windows builds omit it.

**Settings → Wine → Runtime → Restore Wine thread storage** restores each executable's original
static TLS index after the last callback. Wine 10 and 11 use that index when releasing
the slot. Leaving it at zero can discard the guest executable's own TLS template.
On Wine 10 on Linux, four alternating pairs of `guest-check --loader --memory --devices`
passed with restoration enabled and failed during device discovery with
`LARP_WINE_TLS_UNLOAD=0`. This finding concerns image unload. It gives no gameplay
or frame-time measurement.

Both graphics modes translate and link a synthetic mesh. The original declares 64
components per vertex and 128 vertices. Its estimated Metal output size falls from
38 KiB to 4 KiB after linking. Only the smaller version can run as a native mesh shader. If the adapter
reports mesh support with Shader Model 6.6, a separate offscreen dispatch must draw the
correct green triangle against a blue clear and match all 33,153 pixels. The test
selects one green output among red ones to catch an incorrect link.

With **Compute mesh fallback** enabled in the D3DMetal profile, a second
synthetic mesh tests a direct draw and a GPU-generated indirect draw. Each
has to match 33,153 pixels. The buffer holds two groups. Only the third
group can produce the expected green triangle, so the test catches a group
number that restarts at zero. Three passes compare all 288 indirect argument
words with no count buffer, a count of zero and a shortened count. Invalid
dimensions and inactive records must produce no work.

On a driver reporting no native mesh tier, passing both fallback draws can
satisfy the mesh part of the test. If a driver reports a native tier, its
native dispatch must still pass. Check the two results separately on each
Mac. Shader Model 6.6 and binding tier 3 are required for the fallback.

With **Recover stopped queues** enabled, the guest omits a test copy while still
signalling the fence. It checks that one missing copy leaves a healthy queue in
place, a failed candidate is rejected and two missing copies allow a verified
replacement. It repeats this on a compute and a direct queue. Between the second
and third frames it builds a fresh swap chain for the same window. This simulates
a lost submission without provoking a GPU timeout. The check does not establish
how a particular Mac driver will respond after a real GPU fault.

With **Recover abandoned image locks** and **64-bit image updates** also enabled,
the graphics test seeds three busy words in a private copy of the shared lock buffer.
It omits a copy from each queue in turn, checks that all three locks survive, then
clears them after both copies complete. The shader must then update 24 texels and
return all 512 prior values using that same buffer. Look for `lockRecovery` in the
graphics summary. This simulates the effect of an interruption without hanging a GPU.

On Shader Model 6.6 with binding tier 3, the [depth test](../crates/larp-gpu/src/guest/depth.rs)
reads 1,152 texels per pass. A shader and a raw copy each check a depth clear,
a patterned upload and a copy to another texture. Compare **D32** and **D24**.
A pass needs all twelve results. D24 copies ignore the unused high byte.
The check uses 0.75 for the clear because truncation and rounding agree there.

If D32 succeeds and D24 only succeeds for the shader after a clear, check
your D3DMetal version. [WinMac](https://github.com/sahib453/WinMac/blob/9f4adbb9ad80cb4bf98e7a32c2f9fc3ea7dedf98/docs/macos.md)
reports that pattern on 3.0 and working copies on 4.0 beta 3. That observation
comes from WinMac. Repeat the same check after changing runtimes.

The [packed lighting test](#packed-lighting) also needs Shader Model 6.6 and
binding tier 3. It compares a direct view of a texture with a copy through a
buffer where both paths are available.

A compute shader also queries four writable
views into one 515 × 259 texture. The GPU must report 515 × 259, 257 × 129,
128 × 64 and 64 × 32. The check runs with the selected profile. A failure
identifies the first incorrect level. The report includes the explicit level
setting and the number of matches on success.

On drivers with enhanced barriers the guest also writes and reads a 32 × 16 × 8
volume four times, comparing 16,384 texels after one fence. Success requires
all four different patterns to survive. Check the reported split setting when
comparing **Separate 3D texture reads** on and off.

With **Three-channel buffers** enabled, the D3DMetal check translates a synthetic
GFX10 program and compares 4,992 words in 13 cases. These cover 32-bit float,
unsigned and signed triples, read-only and writable inputs, 16-bit register
packing, four alignments, sizes, out-of-range indices and a regular four-channel
view. Changed guard words on either side of the output also fail this check.

A separate 64-bit image test checks both the advertised capabilities and the actual
texels. In each of eight columns, 32 threads add with a carry, take an unsigned
maximum across the sign bit and compete to replace zero. A copy back to the CPU must
match all 24 texels and 512 returned values, allowing any correct thread order.
Both paths require 64-bit shader integers. Native instructions also need atomic
support on typed and descriptor heap resources. A driver can report one without
the other. With **64-bit image updates** enabled in the D3DMetal profile, the test
uses wave operations and typed reads and writes on two-channel integer images
(`R32G32_UINT`). It also checks that the GPU released every lock and skipped no
writes. The report records the selected path separately from advertised support.
With **Combine image maxima** selected, the same check includes both uniform
and mixed pixel addresses within a workgroup. The expected results stay the same.

The frame test reports missing layer requirements together. These include feature level 12.0,
Shader Model 6.6, enhanced barriers, resource binding tier 3, wave operations, 64-bit integers
and additional typed UAV loads. It also requires a working mesh path. A diagnostic
fallback can still draw on an 11.0 device, then exits with an error. DXR support is reported
separately. The launcher requires a working ray path. None of these checks measures FPS.

**Settings → Wine → Runtime → Wine memory checks** is on by default. Wine 10 can report just one part
of an allocation when pages have different protections. The layer checks the allocation's
boundaries and write tracking before committing a range that crosses those pages. This also
preserves neighbouring placeholders after a replacement. Turn it off (`LARP_WINE_XMEM=0`)
to compare using the original checks. Native Windows always uses the original path.

### Optional Wine handoff

Use only a Windows package and a Wine installation you trust. The launcher does not install
or patch either one. A file header check cannot establish authenticity or game compatibility.

1. Under **Causeway folder**, select the extracted Windows package containing `play/bin/larp.exe`.
2. Under **Wine executable**, select a trusted Wine app, a CrossOver app or the `wine` or `wine64` executable.
   The picker recognizes standard Wine bundles. Use ⌘⇧G to enter a directory inside
   an application bundle if the picker cannot find the executable.
3. Under **Wine prefix**, choose a dedicated existing prefix or create one with
   [**New…**](#create-a-wine-prefix). For CrossOver, [choose an existing test bottle](#use-a-crossover-bottle). A prefix needs `drive_c`, `system.reg` and `dosdevices`.
   Its drive mappings must cover the package, data, cache and any game folder.
   The launcher uses the most specific existing mapping. It works with a standard Z drive
   or separate drives for just those folders. It never creates drive mappings. **Recheck**
   (⌘R) validates them again.
4. Choose **Startup & paths**, then **Test layer**. This runs `config`. Run **CPU & threads**,
   **Image loader**, **File access**, **Memory**, **Audio & input**, **Apple controllers** and **D3D12 frame** using the [test guest](#build-a-test-guest).
   Optionally select **Silent playback** for shared audio and **Spatial audio** for object streams.
   These checks need no game. They create the Mac data, cache and log directories and Wine
   can update the prefix. **Stop test** in Console stops only the test child launched by
   Causeway. For a read-only path check use `--dry-run` on the Mac launcher. Startup also
   verifies that the guest printed both exact mapped paths. A successful exit without the
   requested test output is reported as inconclusive.
5. **Play** also requires your own **Game folder** (⌘O) with `MicrosoftGame.Config` and the
   x64 executable named in the [Windows install guide](install.md). It requests execution
   through Wine. This path still needs CPU, graphics, input, audio and save verification.

The Mac launcher passes the console model, intro choice, optional frame cap and in-game
menu language directly. It uses the package's `shader-replace-200` directory if present.
Absent replacements select the translator fallback. Windows script presets, automatic
precompilation, co-op, native mods, add-ons and updates are unavailable in this preview.
Play disables the layer’s VISE and native mod loaders even if the selected Windows folder
contains those add-ons. Keep the test guest in a separate folder to avoid loading external
graphics proxies.
Keep an independent copy of any saves before testing. The **×** beside a choice forgets its
path only.

### Check game imports

This optional check uses your own trusted installation. After the game-free checks,
choose **Game folder** and **Check imports…** on Play. Check the path and confirm.
The guest maps the selected executable and its libraries, binds their imports and
stops before starting the game. The launcher checks for both the main executable’s
binding counts and the guest’s explicit stop message. **Stop test** cancels the check.

The summary counts modules, resolved imports and unresolved imports. A missing import
can cause a failure if the game uses it. Resolving every listed import still leaves
CPU execution, graphics, audio and gameplay to test.

The launcher uses temporary data and cache folders inside its cache, removes them
when the check finishes and leaves your usual saves alone. Wine can update its prefix.
The private `preflight-*.log` in the launcher’s log folder can contain paths and
details of your installation. Keep it local. The command-line test suite never
requests this check and the comparison reports exclude its output.

### Prepare shaders

On **Play → Windows layer**, choose **Prepare shaders…**. Select all four paths first,
including a trusted game installation. Run **File access** and **D3D12 frame** in
the same bottle or prefix. Even the translation pass needs a working D3D12 device.
Check the folder in the dialog and select a mode.

| Mode | When to use it |
| --- | --- |
| **Shaders only** | Before first play. Translate the shader containers found in the installation. This leaves the pipeline list and its completion record alone. |
| **Used pipelines and compute** | After playing. Prepare the recorded compute pipelines and the graphics pipelines used by draws. |
| **All recorded pipelines** | When you also want pipelines the game created but never drew with. Allow more time and disk space. |

This manual step never starts the game. It uses the same guest, shader replacements,
translation options and cache as Play. D3DMetal has its own cache. With shared memory
limits enabled, preparation caps workers at the lower of the profile limit and one
per 1.5 GiB of the card budget, with at least one worker. Otherwise the guest chooses.
On a small or metered link, note that preparation can read hundreds of MiB before writing
cache: the M2 Air run began reading about 510 MiB of `PRECOMPILE_FILES` (`shaders.rpf`
393 MiB, the main executable 115 MiB, plus two DLLs) and was stopped when the connection
reverted to metered cellular (~17 MiB received, 0 B cache written). On an 8 GB Mac with
~11-13 GiB free disk, build the kit without `--test` if space is tight and run the JS,
UI and Metal suites separately; do not treat slow remote SMB relay throughput (for
example 0.4 MiB/s) as a performance result.

**Console** shows the current phase, counts and a time estimate when available.
**Stop preparation** stops the current child. Start again to reuse completed cache
entries. Both pipeline modes skip unchanged work. An empty list is expected before
the first play. Counts describe cache work, not successful rendering. Review a partial
translation locally. The private `prepare-*.log` can include installation details,
paths and shader identifiers. Keep it out of reports. Neither **Checks** nor the
command-line verifier runs this step.

#### Read saved shaders on demand

With the D3DMetal profile, **Settings → D3DMetal → Cache →
Read shaders on demand** applies to startup and the two pipeline modes.
The guest scans the existing catalog through a 64 KiB buffer and keeps
each complete entry's location and digest. On first request it reads the
entry into a reusable buffer, verifies the contents and shares the resulting
shader across pipelines. Later requests reuse that object. A torn final
entry is ignored. A changed record is skipped for that pass.

This saves a second copy of the catalog while recipes are queued. The
index and the shaders the layer actually uses still take memory. Slow
storage can increase preparation time because the guest reads requested
entries a second time. Turn off this switch (`LARP_METAL_SHADER_INDEX=0`)
to load the complete catalog into memory as before. The two modes use the
same cache and translation keys. No extra files are created.

In a warm, synthetic catalog test under Wine 10 on Linux, 128 entries of
256 KiB each resolved to the same shader objects in both modes. Two
alternating pairs measured 33,554,952 bytes of catalog payload buffers
with the full reader and 327,680 bytes with the index. Those sizes exclude
the index, live shaders and filesystem cache. Startup time, total memory
and frame rates still need measurements on a Mac.

#### Pipeline libraries

Leave **Settings → D3DMetal → Cache → Pipeline libraries** off for your
first run. Try it if the driver returns empty pipeline blobs and the same
pipelines compile on every launch. Turning it on (`LARP_METAL_PIPELINE_LIBRARY=1`)
asks D3DMetal to serialize a separate D3D12 library for each compiled
pipeline. The first run starts with a new pipeline folder. This can cost
disk space and startup time. Translated shaders stay in their existing cache.

1. Run **D3D12 frame** with the switch on. The test releases the original
   pipelines and their libraries, loads both from serialized bytes, dispatches
   and draws. Expect **64 words and 33,153 pixels**. A refusal fails this
   check even if an ordinary compile would work.
2. If the check passes, compare **Prepare shaders** using the same pipeline
   mode, then compare repeated launches. Check the guest log for loaded,
   refused and newly compiled entries. A successful reload alone says
   nothing about speed.
3. Turn the switch off to use the previous pipeline folder. Do this after a
   failure, a hang or slower repeat launches.

Libraries are scoped to the adapter, available driver version and runtime.
The launcher adds a digest of the macOS build and selected runtime file
metadata. A command-line guest without that stamp uses a separate scope.
The guest checks each entry's length, checksum, format, scope and pipeline
name before giving bytes to the driver. It skips entries over 64 MiB and
rebuilds a damaged or refused entry on demand. These checks detect mistakes
and corruption. Use only your own local caches. If the device cannot open
an empty library, Play and Prepare use the regular cache. PIX captures and
native Windows always use their usual pipeline paths.

See [WinMac's findings](https://github.com/sahib453/WinMac/blob/9f4adbb9ad80cb4bf98e7a32c2f9fc3ea7dedf98/crates/winmac-gpu/src/pipeline/library.rs)
on empty libraries and Microsoft's [input lifetime rules](https://learn.microsoft.com/en-us/windows/win32/api/d3d12/nf-d3d12-id3d12device1-createpipelinelibrary).
Actual D3DMetal load times and disk use still need measurement on a Mac.

### Use a CrossOver bottle

1. In CrossOver, create a dedicated 64-bit test bottle, configure the graphics
   runtime there, and let CrossOver finish its setup.
2. Select **CrossOver.app** under **Wine executable**. With the standard
   `Contents/SharedSupport/CrossOver/bin/wine` wrapper, the next row changes
   to **CrossOver bottle**. Select the bottle folder itself. Press ⌘⇧G in
   the picker and enter `~/Library/Application Support/CrossOver/Bottles`
   if needed. Do not select the `drive_c` subfolder.
3. Run **Startup & paths**, then **File access** before using **Play**.
   Check the drive mappings in that bottle if either fails. With an existing
   D3DMetal installation, select **D3DMetal + Rosetta** and run **D3D12 frame**.

Causeway checks the selected folder and `cxbottle.conf` again at launch.
It passes the folder name as one [`--bottle` argument](https://www.codeweavers.com/support/docs/crossover-mac/index#using-wine-cx-app)
and sets `CX_BOTTLE`. It leaves prefix selection to CrossOver and clears
inherited Wine prefix, loader and server overrides. The wrapper can update
its own bottle. Causeway never creates, imports or edits a bottle.

This route supports an existing private bottle in the standard directory.
A relocated **Bottles** directory linked from that location is fine.
Published bottles and alternate search paths need separate testing. For a
custom wrapper that takes only `WINEPREFIX`, start the Mac launcher with
`LARP_CROSSOVER_BOTTLE=0` and select its executable directly. Leave the
default on with the standard CrossOver app. Command construction is tested
with a local stand-in. Check the actual bottle and graphics runtime on a Mac.

In the native picker, selecting **CrossOver.app** stores the resolved wrapper path
(`.../Contents/SharedSupport/CrossOver/bin/wine`) in `macos.json`. If you write
`macos.json` by hand, enter that resolved wrapper path, not the `.app` bundle: only the
native picker resolves bundles, and `--dry-run` or location validation rejects a bundle
directory with a message naming the CrossOver wrapper path. A different wrapper layout
still needs the executable selected directly (or `LARP_CROSSOVER_BOTTLE=0` for a custom
wrapper).

### Create a Wine prefix

With a trusted standard Wine installation selected and no prefix selected, choose
**New…**. Review the displayed executable and press **Create prefix**. macOS may
offer Rosetta. Wine starts its own services and creates a 64-bit Windows environment
under `~/Library/Application Support/Causeway/Prefixes/`. Allow disk space for another
Windows installation. A separate prefix keeps its own registry and drive C. Wine can
still expose files on your Mac through its default drives. Only run trusted software.

The launcher checks the x64 executable, registry, drive C and mappings for data and
cache before saving the selection. It never reuses an existing folder, installs Wine
or installs D3DMetal. If setup fails, inspect the setup log in **Settings → Folders**
and the folder shown in the error. Partial folders stay in place so a Wine service
cannot lose its files. Quit Wine before removing any abandoned test folder yourself.
The app's `--create-prefix` command uses the same saved Wine selection, creates a
new prefix and takes no path arguments. Use `--dry-run` afterward to check the package.

### Edit in-game settings

After the first Play creates `settings.ini`, close the game and open
**Settings → Game → In-game settings…**. If you have several data folders,
choose the one you want to edit. The list only includes folders with an
existing settings file. The editor uses the same 35 picture and input
settings, filters and values as the Windows launcher.

1. Search by name or press **⌘F**. **Overrides** shows non-default entries.
2. Choose a value. Select the default to clear a saved override. A note
   shows when the Mac launcher sets that value at startup. For example,
   **Game → Frame rate → 60 FPS** takes priority over a saved 40 FPS.
   Select **In-game setting** in the launcher to use the file instead.
3. Select **Review**. Check the proposed values, then **Save changes**.
   To leave the file untouched, cancel and confirm **Discard**.

Only the selected `settings.ini` is edited. An entry that appears several
times uses the last assignment. The editor retains unrelated entries,
comments, encoding markers and line endings. It leaves unrecognized values
alone until you select a replacement. A menu choice cannot install a
graphics runtime or give an Apple GPU NVIDIA features. Choose a trusted
[FSR package](#choose-an-upscaler) separately.

**Undo** stays available for the most recent edit in this launcher session.
Saving and undoing both leave dated `settings.ini.causeway-*.bak` copies
next to the file. Save backups are separate. If you edit the same file
elsewhere, close the editor and review it again. Stop any independently
started instances of the game first. Causeway locks its own sessions.
A volume that cannot exchange files atomically will refuse the edit.
If a save is interrupted, check for a hidden `.settings-*.pending` file
before changing anything. It can contain the original file.

### Back up and restore saves

Quit the game, including any copies launched outside Causeway. Open **Saves**, select the
local folder, then choose **Back up**. The launcher copies that folder’s XGameSave files
and checks the file names, lengths and contents against the source. **Verify** checks
an existing backup against its original SHA-256 record. You can do this without Wine.
The launcher locks its profile during each operation. A separate Wine session started
outside Causeway cannot see that lock.

**Back up before Play** is off by default. Enable it to check every nonempty save folder
before starting Wine. For each folder the launcher verifies and reuses the most recent
matching copy, or makes a new **Before Play** backup. Console shows the counts of new
and reused copies. If a folder cannot be protected, Play stops. Fix the problem and
try again. Each changed folder takes space for one full copy. Backups stay on this Mac
until you delete them in Saves or remove them in Finder.

**Delete…** on a listed backup asks for confirmation and removes only that verified
copy. Live saves, other backups and incomplete hidden `.pending-` folders are left in
place. Unknown or stale backup ids, links and special files are refused before anything
is removed; an unsupported entry keeps that backup intact for Finder. Incomplete copies
stay in Finder for recovery. Layer tests and **Check imports…** skip this step.

For a one-time override, start the app executable with `LARP_APPLE_BACKUP=1` or
`LARP_APPLE_BACKUP=0`. The switch shows the override until you quit. Your saved
preference stays unchanged.

**Restore** asks for confirmation and verifies a fresh copy before replacing anything.
On a volume that supports atomic directory exchange, the current saves become a
**Before restore** backup in the same operation. Restore that backup to undo the change.
If the original folder is missing, Restore recreates it. Files linked outside the folder
and symbolic links are refused. The launcher leaves settings, temporary storage, other
save folders and shader caches alone.

Use **Show Backups in Finder** to see `~/Library/Application Support/Causeway/save-backups`.
Keep the entire backup folder together, including `backup.json` and `saves`. Nothing
is uploaded or pruned. If power is interrupted during a restore, preserve any hidden
`.pending-` folders as well. Use **⌘⇧.** in Finder to see them. They may contain your
previous saves. Keep an independent copy on another disk.

To check the launcher backend with real Wine on macOS or Linux, set
`CAUSEWAY_TEST_PACKAGE`, `CAUSEWAY_TEST_WINE` and `CAUSEWAY_TEST_PREFIX` to the three
absolute paths. The prefix must also map the system temporary folder. From
`launcher/src-tauri`, run `cargo test --locked wine_guest_receives_the_mapped_mac_profile -- --ignored`.
This uses a disposable Mac profile, verifies that `config` prints the exact mapped cache
and data paths, then runs the CPU, memory and device checks. It leaves the selected prefix in place.

### Stereo for spatial audio

Run **Silent playback** and **Spatial audio** separately on the chosen output.
The first tests shared WASAPI and playback timing. The second tests two static
objects, one left and one right. Both send silence. Wine 11 under Rosetta
on a [virtual M1](https://github.com/Kam471/Causeway/actions/runs/50597450657)
accepted 48 updates and 23,040 frames across two starts. This says nothing
about speaker volume, distortion or latency.

**Wait for spatial audio** applies only to the silent Wine spatial check.
Wine can signal before Core Audio has freed a full packet. The check waits
for another event for up to 250 ms after the buffer fills. It stops after
96 deferrals in total or if the output stalls. Compare `fullBufferEvents`
and `longestDeferralRun` in each summary. Both can be zero. A long run
of deferrals warrants a listening test even if all 48 updates completed.
Turn this option off to reproduce the previous eight-event limit.
It has no effect on Play or stereo mixing.

If you hear gaps and see deferrals, try **Settings → Wine → Input and audio
→ Retry a full spatial buffer** with stereo mixing off. This affects both
Play and the spatial check. Wine 11 can report a full buffer before it
starts an update. With `LARP_WINE_SPATIAL_RETRY=1`, Causeway waits up
to 20 ms for the stream's event and makes at most one more attempt at
that update. It leaves successful updates, other errors and the actual
mixing to Wine. Turn the option off if sound feels delayed.

Compare two checks using the same output. `retryAttempts` counts additional
calls, and `retrySuccesses` counts those that opened an update. A timeout
makes no additional call. Only full buffers that reach the outer check
count toward `fullBufferEvents`. Zero retries can mean there was no need.
On virtual M1 runners, [one run](https://github.com/Kam471/Causeway/actions/runs/50650081718)
recorded 23 consecutive deferrals on macOS 15 and [another](https://github.com/Kam471/Causeway/actions/runs/50653596660)
saw only isolated ones. Run several passes before drawing conclusions.
Neither the silent check nor the virtual machines measure audible latency.

If the first check works and the second fails, or you hear dropouts during
Play, try **Settings → Wine → Input and audio → Stereo for spatial audio** and repeat the
second check. Leave it off if Wine's spatial stream works.
To undo, turn the option off and start a new
session. The guest reads `LARP_WINE_PCM=1` only on Wine. The launcher passes
it to Play and the spatial test. No system audio drivers are changed.

This option routes the guest's normal COM device lookup through a static
audio client. It mixes 48 kHz mono float objects into stereo and sends
256-frame packets to a shared WASAPI stream. It supports volume and end
trimming. Front left and right stay separate. Center and low-frequency
channels feed both sides and surround channels feed their respective side.
The worker starts with up to four packets buffered and targets at most ten
in the device queue. Extra buffering can add latency. The mix can clip
when multiple loud channels coincide. There is no positional tracking,
headphone spatialization or support for dynamic objects.

**Extra audio buffer** (`LARP_WINE_PCM_BUFFER=1`) is an optional
second step if stereo still crackles. It holds up to four additional packets
(about 21 ms) and pauses playback if the running device queue empties.
It starts again with up to eight packets, then keeps up to fourteen queued.
On a smaller device the available space limits both counts. A partial
refill can start after 45 ms from the first packet. The extra latency
can make controls and sound feel out of sync. Turn the switch off to compare.

With this option on, the silent test holds one update during the second
start until the worker observes an empty queue. It checks the actual
WASAPI restart before reporting `bufferRestart` as true. A pass verifies
recovery from that pause. It cannot detect audible gaps at the speakers.

**Follow default output** applies only to the stereo worker. It checks the
default output for the requested Wine role every 750 ms and opens a
replacement before closing the previous device. A device invalidation or
a started stream holding undrained audio for 1.5 seconds triggers a bounded
retry. A switch may interrupt playback and discard frames already handed
to the old device. The worker keeps packets it has yet to submit. It never
moves a stream opened by explicit device ID. Disable this setting or set
`LARP_WINE_PCM_FOLLOW=0` to stay on the initial endpoint. If macOS and Wine
disagree on the default, select the output before starting.

With both options on, the silent test simulates an invalidated output
during the first playback, reopens the same default, and checks the next
request and the second start. `outputRecovery` confirms this exercise only.
The check reports `stereoMix` separately and requires all 12,288 stereo
frames to reach WASAPI. On Wine 10 with a silent Linux test output, two
alternating runs of each mode passed. Audible output, endpoint changes and
in-game behavior need a physical test. If shared playback itself fails,
check the default device in macOS and in Wine first.

### Apple gamepads

Pair a controller in macOS and open **Mac setup → Test controllers…**. Pick
a controller and press each button. Check that the highlighted controls follow
the **position** of the buttons, even if the printed labels differ. Move each
stick in a circle and squeeze each trigger. Expect a smooth change from 0% to
100% and back. Try disconnecting and reconnecting the controller. This check
uses the native macOS input path. It pauses when you switch apps, stops on
**Done** or Escape, and never records input or starts Wine.

Select **Test vibration** to request one light 75 ms pulse on the selected
controller. It works without changing the Play settings. The button is disabled
for a controller without haptics. **Pulse sent** means Core Haptics accepted
the request. Check by touch. Wait a second between tests. Switching apps,
closing the dialog or a disconnect can cancel a pending request.

Run **Audio & input** for the XInput count, then
**Apple controllers** for the number of macOS extended profiles. The second test
uses an Apple Game Controller snapshot with known values, then sends 32 generated
packets to the Windows guest. Check for 32 motor replies and host verification. The
launcher constructs a Core Haptics pattern without playing it. `hapticPads` counts
controllers reporting haptics support. Zero is valid. Check physical devices
separately. Some Wine wrappers consume or replace standard input, breaking the pipe.

If the Mac sees a gamepad and Wine misses it, try **Settings → Wine → Input and audio → Apple gamepads**.
This option is off by default because it replaces Wine controller input for the
session. During **Play**, the launcher asks Game Controller for background events
so it can read up to four extended profiles while Wine is in front. It maps the
face buttons by position, Menu, Options, stick clicks, shoulders, D-pad, triggers
and both sticks. The system button stays with macOS. Keyboard and mouse use the
usual guest path. Gyro, adaptive trigger effects and touchpad gestures are
unavailable through this input pipe.

**Settings → Wine → Controller → Controller polling** defaults to 8 ms.
For either Wine or Apple gamepads, try 4 ms and then 2 ms if you want
more readings during active play. These are scheduling targets. The
controller, Bluetooth and Wine can limit how often the state changes.
Compare the same scene and watch CPU use and battery drain. The first
press after idle can still take a normal interval. The guest pauses extra
reads in menus, outside the game or during keyboard and mouse use.
The Apple sampler follows raw pad activity independently of guest focus.
It returns to 8 ms after one second at rest or on disconnect. Selecting
**Standard** restores the original interval throughout.

The launcher sends only button bits, axis values, slot presence, sequence
and time through the child's private pipe. It keeps no input
file. An individual disconnect removes its slot. A closed or stalled pipe releases
the readings, with a 350 ms freshness limit. The next Play starts a new pipe.
Keep [release on app switch](#switching-apps-and-reconnecting-a-controller) enabled.
With **Apple gamepads** on, **Controller vibration** is an optional second switch.
During Play, the guest returns the two motor strengths through a private named
pipe under Cache. The Mac matches each reply to the connected controllers in
the input sample. It discards stale replies after 160 ms. GameInput sends the
same request to all active pads. Core Haptics plays short pulses of up to 75 ms
using the two handles separately where possible, otherwise a single effect.
A sustained effect needs repeated updates. Input still works without haptics
support. Leave vibration off if the prefix cannot open a named pipe.

To return to the Wine path, turn off Apple gamepads before restarting.

### Keyboard and mouse

Use **Settings → Wine → Keyboard** before Play. **Automatic** keeps the default
controller and keyboard fallback. **Controller first** disables mouse capture.
**Mouse + keys** uses the standard mouse layout. Click inside the picture for
mouse look. **PC layout** uses the built-in bindings with driving and flight
controls. It needs no separate file. Only this layout applies the time to full
throttle, adjustable trigger keys and mouse flight preferences. Those choices
are kept when you change layouts.

If Wine maps left Option to left Alt, the top number row gives you three
shortcuts while the game has focus. Hold Option first, then tap the number.

| Mac shortcut | Function key | Action |
| --- | --- | --- |
| **Left ⌥2** | **F2** | Free the pointer. Repeat to return it to the window. Click inside again if mouse look needs capture. |
| **Left ⌥9** | **F9** | Cycle the performance panel. |
| **Left ⌥0** | **F10** or **F6** | Open or close in-game settings. |

**Quick settings key** defaults to **F10**. Choose **F6** to leave F10
free for another app in Wine. A first-person or photo binding takes
priority if it uses that key. **Left ⌥0** stays the Mac shortcut.

Try **fn** with a function key if macOS handles it as a media key. **⌥Return**
toggles fullscreen when Wine delivers Alt+Enter to the picture window.
Right Option and modified text combinations stay available for keyboard
layouts. Turn **Mac keyboard shortcuts** off if the number row conflicts with
your layout. This restores the original pointer handling too. These alternatives
use the guest's existing foreground polling under Rosetta. They install no
system shortcut or event monitor.

**Settings → Wine → Mouse** remembers these choices when you change
layouts. Set the layout under **Keyboard** before selecting mouse options.

- **Trackpad scrolling** in Automatic and Mouse + keys turns 120 accumulated
  Windows wheel units into one 70 ms button press. **Separate scroll steps**
  waits 40 ms from the actual release, including after a frame stall. This
  also applies to the PC layout. Turn it off for the previous timing, which
  measures from the planned release.
  A fast swipe can queue four more notches. Reversing direction, releasing
  capture or 500 ms without wheel movement clears pending motion. Turn it off
  (`LARP_ROSETTA_SCROLL=0`) if a small movement should press a button
  immediately. The PC layout and mouse-driven menus already count notches.
- **Aim speed** multiplies the speed while aiming on foot. It applies to
  Automatic, Mouse + keys and PC layout. Try 75% for finer control. The
  in-game settings can also change the resulting speed.
- In PC layout, **Vehicle look** adjusts camera turns in cars. **Keep pointer
  captured on map** lets the wheel zoom while keys move the map. Leave it
  off to drag the map. **Keep fast swipes** retains motion over a short
  stall. Try **Separate mouse input thread** if Wine misses motion, then
  recheck focus and release with **Left ⌥2**. These use the existing Windows
  switches. Driver and physical trackpad behavior still need testing.

**Settings → Wine → Controller** offers idle controller suppression, XInput
dead zones, fullscreen cursor hiding and a **Menu + View** shortcut on one
controller. These preferences work with Wine or the Apple gamepad bridge.
The **Audio & input** test checks 30 generated shortcut cases, including key
repeat and reversed release order. `rosettaKeys` reports whether the shortcuts
are active. The same check tries 240 ways to split a wheel notch over two
messages. Look for `wheelCases` of 240 and `rosettaScroll` for the Rosetta
switch state. Run a physical test to check what Wine sends from your devices.

### Tune a controller

Open **Mac setup → Test controllers… → Tune…** or
**Settings → Wine → Controller → Tune and test…**. You can edit settings
without a connected controller. The live preview uses the selected macOS
controller. Wine may apply its own adjustments before the game reads input.

1. With the controller resting on a table, choose **Measure drift**. Release
   all buttons and leave the sticks and triggers alone. After a short settling
   period the app samples two seconds of raw input. It suggests the largest
   movement on each stick and either trigger, rounded up with 2% extra.
2. Check the suggested values against **Show raw input**. The sticks should
   rest at zero with filtering on. Enable **Smooth response** to spread the
   remaining travel over the full range. You can also adjust all three dead
   zones by hand, swap A/B or X/Y, and set vibration strength for Play.
3. Choose **Save** to apply the settings to all controllers on the next Play.
   **Cancel** and Escape discard the draft. Clearing **Custom dead zones**
   restores the previous standard filter choice. **Use defaults** also restores
   the original buttons and full vibration. Save to confirm the reset.

A button press, large movement, disconnect, controller change, long gap
between samples or switch to another app cancels measurement. The preview
keeps no input history or device identifiers on disk. Vibration strength
affects Play. The separate **Test vibration** button always requests a short
light pulse. Apple gamepads still require **Controller vibration** for Play.

### Switching apps and reconnecting a controller

Under Rosetta, **Settings → Rosetta → Release input on app switch** keeps the
GameInput controller present while another process is in front. It sends neutral
readings, drops queued mouse motion and wheel pulses, and stops GameInput rumble.
After switching back, release any held keys, buttons, triggers and sticks once.
Each control becomes available independently. A real unplug still counts as
a disconnect. Turn the setting off or use `LARP_ROSETTA_FOCUS=0` to compare
the previous controller behavior.

**Audio & input** uses synthetic events to check all 16,384 standard XInput button
combinations and test the focus, reconnect and motor sequence. It does not
vibrate the controller or listen to the keyboard. `rosettaFocus` shows whether
the runtime detected Rosetta with this setting enabled. Test macOS focus delivery,
Bluetooth reconnects and actual rumble separately.

### Rosetta memory writes

Under Wine, the layer uses write tracking to find pages changed by the guest. Rosetta
can stall when a masked vector store crosses into a tracked page or a half conversion
writes to one. A symptom reported by the [vodka-macos project](https://github.com/mathiash98/vodka-macos)
is an `EmulateForward` error during loading.

**Settings → Rosetta → Rosetta memory writes** is enabled for Wine on macOS. Before running a
mapped module, the loader follows declared functions and direct branches, and replaces
supported stores in memory. Only selected lanes are written. A half conversion keeps its
rounding mode and copies the result with ordinary stores. Unknown indirect targets,
ambiguous instruction boundaries, changed code and unsupported addressing forms stay
untouched. Files on disk are unchanged. The log reports how many replacements succeeded.
Turn the switch off or set `LARP_ROSETTA_STORES=0` for comparison.

**Test layer → Memory** always checks the translated path on synthetic inputs. It checks
the bytes, untouched lanes, dirty pages, scratch registers and flags for all ten instruction
forms. Wine 10 on Linux passed all 34 cases. A passing test there does not confirm that a
particular Rosetta build resumes writes or that a full game loads.

If loading stalls with a Rosetta memory error despite those checks,
try **Settings → Rosetta → Split wide Rosetta writes** and restart.
Under Rosetta on Wine, `LARP_ROSETTA_WIDE=1` splits supported unaligned
256-bit `vmovdqu`, `vmovups` and `vmovupd` stores into two 128-bit writes
so the second page can be tracked separately. The translator saves CPU
flags in one stack word and restores them after both writes. This guards
against a change in flags observed on a watched page under Wine 11 and
Rosetta. This option is off by default.
Concurrent readers may see only the first half of a write, and translating
many stores can lengthen startup. Stack spills, unknown entry points and
four-byte instructions without a safe following register operation or
padding stay unchanged. Turn the switch off again if it has no benefit.
The memory test always checks the split path on three synthetic stores at
all 33 alignments around a tracked page boundary. Expect `wideStores`
to be 99. No game or special permissions are needed.

**Settings → Rosetta → Rosetta memory clearing** translates complete AMD `CLZERO` loops
before startup. It follows the same 64-byte alignment and unsigned comparison as the
existing exception handler. A loop with another known entry point, a different stride,
or an unknown limit stays with that handler. Single clears are unchanged. Set
`LARP_ROSETTA_ZERO=0` to compare the previous path. The existing `LARP_PATCH_CLZERO=0`
also disables this translation. The memory test checks 12 variants with aligned and
unaligned pointers, verifying surrounding bytes, dirty pages and final comparison flags.

**Settings → Rosetta → Rosetta cache write-back** handles complete `CLWB` loops
at load time on the Rosetta virtual CPU in Wine. As in the guest's exception
handler, this write-back hint needs no memory operation on coherent RAM.
Causeway computes the final pointer directly and preserves the comparison
flags. Only an unambiguous loop with a 64-byte step and inclusive upper bound
qualifies. Single instructions and other loops retain the old behavior. Set
`LARP_ROSETTA_CLWB=0` to compare. The memory check compares the final address,
bound, status flags and watched pages for 20 cases.

### Ray traversal

For **D3DMetal + Rosetta**, choose **Settings → D3DMetal → Meshes and rays → Ray traversal**.
Leave the game’s ray tracing quality off for your first run. That quality setting
is separate from the layer’s need to process rays.

| Setting | What happens |
|---|---|
| Auto | The D3D12 device selected for Play reports its DXR tier. Tier 1.1 or higher uses inline ray queries. A lower or unreported tier selects software traversal. |
| Software | Try the original geometry builder and translated node tests even if the driver advertises DXR 1.1. Useful if the hardware path reports errors or misses geometry. |
| Require DXR 1.1 | Restore the original builder hooks and DXR requirement. Without it, the graphics check fails and Play can exit with code 78. |

Software traversal runs compute work on the GPU. It preserves the original structure
builder and allocator, translates the builder’s compute stages and uses the resulting
nodes for ray tests. Writes are ordered before publishing nodes to other groups by
default. This can cost substantial frame time. Switching paths can trigger a shader
rebuild. The layer keeps their keys separate, including when precompiling.

Run **D3D12 frame** after changing modes. In software mode, check for 64 rays and
768 results. The test compares half- and full-precision boxes in storage and distance
order, and four triangle layouts across three axes, both directions, hits and misses.
It exercises translated node tests on synthetic nodes. Building a full scene and
lighting it correctly still need a game test. In hardware mode, check the seven
[preparation passes](#wine-shader-helpers). A driver claiming support can still fail
to execute a shader. Record the selected mode with any failing layer check.

The command-line equivalents are `LARP_SOFT_RT=1` for Software and
`LARP_METAL_AUTO_RT=0` for Require DXR 1.1, with `LARP_D3DMETAL=1` on Wine.
The launcher never sets `LARP_ALLOW_NO_RT`, which allows missing ray programs.

### Wine shader helpers

Keep **Settings → Wine → Runtime → Wine shader helpers** on for the built-in Wine compiler. The guest
supplies finite-value checks for screen composition and sharpening and creates the
overlay and guide resource layouts separately. If the compiler rejects shared-memory
sharpening, the guest retries with individual texture samples. That path may cost more.
This does not supply an upscaler or enable NVIDIA features on a Mac. Turn the setting
off (`LARP_WINE_HLSL=0`) to compare the Windows compilation path in the same prefix.
Wine also skips the NVIDIA working-set scan by default. See [switches](switches.md).

When using DXR tier 1.1 with Shader Model 6.6, **D3D12 frame** compares
all 4,781 words across seven geometry preparation passes. It decodes packed indices and
quantized vertices, writes single and paired triangles, copies a strided buffer, and checks
instance lookups with and without invalid-transform cleanup. This exercises the same
pipelines as Play, including the miss counter and guard regions. It does not test ray
intersections. On Wine, the runtime path uses Shader Model 5.0 for four passes and the
layer's DXIL writer for three operations the built-in Wine 10 compiler rejects. If a
build with DXC cannot create an embedded pass, it retries just that pass at runtime.

When the compiler rejects the normal 64-thread argument clamp, the guest tries a serial
shader. It uses a separate read-only snapshot of the current work budget for each group
of up to 256 records. It keeps the count limit, per-record bounds and saturating list
budget. The extra copies and synchronization may be slower. A compiler warning about
structured buffers can precede a successful fallback. If neither pipeline works the
layer continues to drop the affected indirect execution for safety.

Wine 11.0_1 built with its own vkd3d/MoltenVK on Apple Silicon does not provide the
D3D12 device features the layer requires and is not a D3DMetal substitute. In physical
M2 Pro testing its graphics stage failed as expected, and the serial fallback stopped at
word 5 of the indirect-clamp comparison (4 changed records reported, 5 expected). Use
Wine for the CPU, runtime, loader and device stages, or a supported D3DMetal runtime for
graphics, preparation and Play.

**D3D12 frame** draws the scene and a separate user interface through the same
composition code as Play. The guest compares all four channels of 11,776 pixels with
a CPU reference. It checks the scene and translucent interface together at
3× reduction,
a 32∶9 interface scaled from 192 × 54 to 128 × 36, a centred 16∶9 interface
over a 16∶10 scene and premultiplied UI colors over an
HDR10 scene at 200 nits paper white. The tolerance is one step per 8-bit color
channel or three per 10-bit channel, with exact alpha. These offscreen checks
leave display HDR mode, brightness and actual menu placement to test on the Mac.

The guest then processes synthetic indirect arguments and checks the result of
every word, including inactive records, padding,
diagnostics and budget exhaustion. With [Split wide tile passes](#wide-tile-passes),
it also executes the verified compute arguments after the comparison. The
other test records remain data. The log names the
selected clamp. Wine 10 with Linux software rendering matched the expected readback
for both two and four parts. D3DMetal verification still needs a Mac. On Windows,
run the same checks against both pipelines on the software adapter with

```powershell
cargo test --locked -p larp-gpu --lib warp_checks_both_indirect_pipelines -- --ignored --nocapture
```

### D3DMetal compatibility

**Hard requirement: D3DMetal 4.0 beta 3 or newer.** The layer requires D3D12 enhanced
barriers (`D3D12_OPTIONS12.EnhancedBarriersSupported`), `ID3D12Device10`,
`ID3D12GraphicsCommandList7` and working 24-bit depth copies. CrossOver 26.3 ships
D3DMetal 3.0, which reports enhanced barriers false and fails most D24 depth copy, upload
and clone checks. On that runtime **Prepare shaders** stops with `the host device has no
D3D12 enhanced barriers (D3D12_OPTIONS12.EnhancedBarriersSupported), which the layer
requires`, and **Play** exits with `DXGI_ERROR_UNSUPPORTED` before a device exists.
There is no legacy non-enhanced barrier path in this preview: `host.rs` gates device
creation on `D3D12_OPTIONS12.EnhancedBarriersSupported`, `ID3D12Device10` and
`ID3D12GraphicsCommandList7`; `barriers.rs`, `resource.rs`, `placedrt.rs`, `passes.rs`
and the layer's queue waits all rely on enhanced barrier groups, host texture layouts and
initial-layout resource creation. A legacy fallback would need a per-subresource layout
tracker across parallel lists plus replacement of aliasing, depth-twin and global-barrier
paths (24 files, about 173 barrier-specific lines, before revalidation), and D3DMetal 3.0
still fails the D24 depth copies. Treat D3DMetal 4.0 beta 3+ as a hard prerequisite rather
than adding that fallback.

Use a D3DMetal 4.0 beta 3 or newer runtime. Apple's [Game Porting Toolkit 4](https://developer.apple.com/games/game-porting-toolkit/)
evaluation environment for Windows games (beta 3 or beta 4; signed-in Apple Developer
download, license acceptance, never redistributed) supplies it. Public reports list
CrossOver Preview 27 builds carrying D3DMetal 4.0 beta 3. Prefer the non-`.app` overlay
below over editing a copy of CrossOver: modifying a copied `.app` changes
`Contents/CodeResources` and invalidates CodeWeavers' stapled notarization ticket, and
`xattr -dr` without `-s` skips quarantined symlinks, so macOS 27 can report the copy as
damaged and `SIGKILL` `cxgettext`, `wine` or `wineloader`. Verify the selected runtime
with **D3D12 frame** first: it must report enhanced barriers and six D24 results before
**Prepare shaders** or **Play**.

**Clean GPTK 4.0 beta 4 overlay (M2 Pro, `72b90bc1`):** for this third-party local test
setup, use Apple's official GPTK 4.0 beta 4 evaluation DMG (`D3DMetal.framework` 4.0b4) and
leave `/Applications/CrossOver.app` 26.3.0.39832 and its bottles untouched. Create a
non-`.app` overlay directory (for example `~/Causeway-cx/cx-gptk4-root`) with symlinks into
the untouched notarized CrossOver app for `wineloader`, `wineserver` and `cxgettext`;
override only `lib64/apple_gptk/` with GPTK 4.0b4 and set `D3DMETAL_FRAMEWORK_PATH` to the
GPTK 4.0b4 framework. Use a dedicated bottle (`CausewayGPTK4`, `win10_64`,
`CX_GRAPHICS_BACKEND=d3dmetal`, `Z:` -> `/`, `Y:` -> home). This produced zero popups and
kept the old `Causeway-D3DMetal` bottle untouched. Modules loaded in-process were `d3d12`,
`d3d12core`, `d3dmetal`, `libd3dshared.dylib`, `libmetalirconverter.dylib`,
`libmetalmetricsinterpose.dylib` and `agxmetalg14x`.

**D3DMetal 4.0 beta 4 status (M2 Air, branch `b636a2c7`):** a separate CrossOver 26.3
trial copy with the matched Apple GPTK 4.0 beta 4 evaluation environment (D3D12/D3DMetal
4.0b4) in a dedicated bottle reports `EnhancedBarriersSupported=true`, feature level 12.0,
SM 6.8, tier 3, native mesh, six D32 checks, and passes the shader, texture, volume,
ray-traversal and opt-in tile/atomic/light-copy/pipeline-library probes. Two initial
blockers were root-caused on the Air: (1) D24 copies mismatched by exactly +1 LSB in the
upper range (206/1,152 texels in both upload and clone passes; no zero, stale, shifted or
pitch patterns) because Apple Silicon Metal backs D24 with f32; upload, clone, shader reads
and readback all work, so the guest now accepts only exact or +/-1 LSB D24 copy words on
the D3DMetal backend while keeping D32 exact and rejecting structural failures; (2) the
Present/resize fault came from the guest calling `Present` and immediately returning before
PresentMTL4 completed, so the next `ResizeBuffers`/swap-chain drop raced it. A fresh queue
fence wait after Present fixes it; all four `D3DM_MTL4`/queue-recovery configurations pass
four frames across two resizes (233,576 px, post-Present waits 2.1-16.1 ms). Neither is a
D3DMetal 4.0b4 runtime bug and no Apple Feedback is needed for them. Grafting only the
framework over 3.0 DLLs, or using wine-7.7 with GPTK 4.0b4, fails with an ABI mismatch;
the grafted DLLs carry no VERSIONINFO resource, so loaded-library hints report `unknown`
(expected; not vendor evidence). CrossOver Preview 27 was not tested. The earlier Air runs
used a separate trial copy; the later M2 Pro run used the clean non-`.app` overlay above.
Prepare shaders passed on this runtime (see [verification on Apple Silicon](#verification-on-apple-silicon)).

#### D24 readback diagnostic

Set `CAUSEWAY_DEPTH_DIAG=1` in the environment before running the launcher, `verify.mjs`,
or a direct guest command. On a copy mismatch (or a D24 +/-1 LSB rounding near-match) the
guest prints one read-only line per affected copy pass without changing any result or gate:

`D3D12: depth diag CAUSEWAY_DEPTH_DIAG=1 D24 copy pass 1 (upload): rowPitch=... strideWords=... matched=.../1152 rounded=... zero=... unwritten=... staleClear=... byteShift=... other=... denseRows=... first=(texel ... row ... col ... expected=0x... got=0x... low24=0x... high8=0x... shader=0x... kind=...).`

`matched` counts exact words and `rounded` counts +/-1 LSB near-matches (accepted only for
D24 copies on the D3DMetal backend). `kind` distinguishes `rounding +1 LSB`,
`rounding -1 LSB`, `zero depth`, `unwritten 0xff`, `stale clear`, `byte shift`,
`dense rows (row-pitch)` and `other`; D32 copy checks stay exact. The diagnostic is off by
default.

#### Synthetic D3DMetal 4.0 beta 4 notes

The two items below were initially suspected to be D3DMetal 4.0b4 runtime faults; the Air
continuation root-caused them as a Causeway Present fence omission and expected f32 D24
rounding. They are recorded as synthetic regression cases, not Apple Feedback bug reports.
Environment: MacBook Air M2 (8 GB), macOS 27.4 (26D5036g); CrossOver 26.3.0.39832 separate
copy with Apple Game Porting Toolkit 4.0 beta 4 evaluation environment (matched
D3D12/D3DMetal 4.0b4 framework and Wine DLL set), `CX_GRAPHICS_BACKEND=d3dmetal`,
`ROSETTA_ADVERTISE_AVX=1`, `LARP_D3DMETAL=1`; record `D3DM_MTL4` and
`LARP_METAL_QUEUE_RECOVERY` per run. Run **D3D12 frame** (`guest-check --present`) and
add `CAUSEWAY_DEPTH_DIAG=1` for the word/state line above.

1. **D24 `CopyTextureRegion` readback:** 72x16 `R24G8_TYPELESS`/`D24_UNORM_S8_UINT`
   texture; pass 0 clear 0.75, pass 1 patterned 24-bit upload via a 512-byte row pitch,
   pass 2 clone via `CopyResource`. Each pass is sampled by a compute shader and copied
   from the texture to a readback buffer with `CopyTextureRegion` (1,152 texels per pass).
   Initial exact criteria reported 4/6 copy passes: upload and clone each had 206/1,152
   mismatches, all exactly +1 LSB with no zero/stale/shift/pitch pattern; D24 upload,
   clone, shader reads and readback all work, and Apple Silicon f32-backed D24 explains
   the rounding. The guest now permits +/-1 LSB only for D24 copies on D3DMetal (six D24
   checks pass, D32 stays exact, structural failures still fail).
2. **Present / swap-chain resize:** frame 1 at 257x129, `ResizeBuffers` to 389x215 for
   frame 2 (then same-size scissor-split change at frame 3, with queue replacement and a
   fresh swap chain when queue recovery is enabled), then `ResizeBuffers` back to 257x129
   for frame 4. Each frame draws, waits on its own D3D12 fence, verifies 233,576 pixels
   across the sequence and calls `Present(1, 0)`. Initial missing post-Present wait caused
   frame 2 fence timeouts or a PresentMTL4 page fault depending on `D3DM_MTL4`/recovery;
   after the post-Present queue fence wait, all four configurations pass with waits
   2.1-16.1 ms, zero timeouts and zero page faults. The D3D12 frame gate stays strict.

**As configured** preserves the existing Wine setup. Select **D3DMetal + Rosetta** only
if your Wine installation already uses D3DMetal. This requests AVX exposure with
`ROSETTA_ADVERTISE_AVX=1`, sets `LARP_D3DMETAL=1` and places this profile's caches in
`cache/d3dmetal/`. Data and saves stay in their existing location. The launcher leaves
Wine's library selection and `WINEDLLOVERRIDES` alone. It cannot add missing CPU features,
install Rosetta or enable D3DMetal in a bottle. Switch back to **As configured** to undo
the overrides. For a direct Windows guest command under Wine, set the two variables in
the environment of that process.

The opt-in path implements workarounds based on
[WinMac's D3DMetal findings](https://github.com/sahib453/WinMac/blob/9f4adbb9ad80cb4bf98e7a32c2f9fc3ea7dedf98/docs/macos.md).

- Filter XR bias and two packed YUV formats from cast lists, keeping other aliases. Skip
  host textures and views in XR bias format to avoid Metal validation failure. This
  can leave content missing if that format is needed.
- **Three-channel buffers** in **Settings → D3DMetal → Buffers and queues** preserves packed
  12-byte FLOAT, UINT and SINT triples. Some versions of D3DMetal read these with
  an eight-byte step or abort when creating a writable view. Causeway binds the
  same memory as a raw buffer. Translated typed instructions use the original
  stride, descriptor length and alignment. The fourth channel reads as one inside
  the view and zero outside. This covers the layer's supported table and heap
  instructions. Custom shader replacements must understand the raw view too.
  Changing this setting rebuilds D3DMetal shaders. Turning it off
  (`LARP_METAL_RGB32=0`) restores driver reads and drops unsupported writes.
- Give translated DXIL programs distinct identifiers using the same bitcode convention
  as DXC. This addresses reports of D3DMetal reusing another program with the same
  length. Causeway applies the identifier in memory after loading or translating,
  including for generated rectangle, mask and conservative stages. The translator
  cache and user-supplied replacements stay unchanged.
- Check the final mesh shader against the 32 KiB output limit before creating the
  pipeline. The [WinMac measurements](https://github.com/sahib453/WinMac/blob/9f4adbb9ad80cb4bf98e7a32c2f9fc3ea7dedf98/crates/winmac-shader/src/emit/mesh_size.rs)
  on one M4 Pro show that alignment and clip distances can take a mesh above this limit
  even when it passes Direct3D validation. The layout is an estimate on other drivers.
  **Settings → D3DMetal → Meshes and rays → D3DMetal mesh limit** controls this check. Turning it off
  (`LARP_METAL_MESH_GUARD=0`) risks a hang. Leave it on for the first run.
  On D3DMetal 4.0b4 a native mesh-descriptor compile also crashed AGX compiler helpers
  and deadlocked pipeline workers (M2 Pro Play #2A fix run). This draft therefore defaults
  native D3DMetal mesh pipelines off (setting `LARP_METAL_MESH_NATIVE=1`, `on`, `true` or
  `yes` restores them) and routes supported mesh pipelines through compute mesh replay
  when replay is enabled; `LARP_METAL_MESH_REPLAY=0` turns that fallback off. The replay
  path has synthetic checks only and still needs physical Mac validation.
- **Link mesh outputs** retries an oversized mesh with the actual pixel shader inputs.
  This removes unused ordinary exports while retaining system values, packed data,
  register numbers and bindings. Each retry costs another translation when making
  the pipeline. The single-program cache and local replacements stay untouched.
  Turn off linking (`LARP_METAL_MESH_LINK=0`) to go straight to the fallback for
  oversized draws. Leave the mesh limit on.
- **Compute mesh fallback** handles supported triangle meshes if the guest driver
  lacks native mesh shaders or an oversized draw still fails the size check. Each
  group writes a private record in a compute pass. A vertex shader fetches its
  corners for the original pixel program. The buffer grows with the work, up to
  16 MiB per recording list. Indirect counts stay on the GPU. The resulting
  dispatch and draw commands can add substantial overhead. This path retains
  guest group numbers and leaves the shared shader cache unchanged.
  Shaders with incompatible layouts, replacements, generated primitive numbers
  or too many root parameters can still lose geometry. Indirect calls requiring
  more than 4,096 command pairs are refused. Disable the fallback with
  `LARP_METAL_MESH_REPLAY=0` to drop those mesh draws and skip the fallback checks.
  This path has no gameplay or frame-time measurements on physical Macs yet.
- **Mesh triangle weights** helps when the driver reports no pixel barycentrics.
  Barycentric weights tell the pixel shader how much of each triangle corner
  contributes to a pixel. For supported mesh draws, the replay vertex stage
  sends one basis vector per corner. For screen-linear weights it scales
  those vectors by clip-space W, then normalizes the result at the pixel.
  Both methods retain center, centroid or sample placement. Replay also
  supplies flat copies of specific corner data
  for `attributeAtVertex`. This can force compute replay on a driver that
  supports native mesh shaders. Guest bindings must match and the new inputs
  must fit the 32 output registers. Unmatched semantics, incompatible packing,
  and reads of generated primitive numbers still prevent replay.
  The check uses a triangle with different clip-space W values at the corners.
  It compares perspective and linear weights, an interpolated attribute and
  the difference between two corner values. Turn this off with
  `LARP_METAL_MESH_WEIGHTS=0` to skip this check and restore the original
  refusal when the driver lacks barycentrics.
- **Vertex triangle weights** covers ordinary triangle draws when the driver
  lacks barycentrics. The geometry shader receives each triangle after
  indexing and forwards its vertices with the additional pixel inputs.
  The original vertex shader, vertex buffers and index buffer stay in place.
  The check reuses two vertices across a diagonal, changes clip-space W at
  each corner and compares all 33,024 pixels. Points, lines, rectangles,
  replacement programs and signatures that cannot link retain their old
  paths. If the driver rejects this geometry stage, turn off the switch
  with `LARP_METAL_TRIANGLE_WEIGHTS=0`. This is independent of mesh replay.
- **Recover stopped queues** in **Buffers and queues** checks graphics and compute
  work between frames. On some versions of D3DMetal the fence can pass while
  subsequent work is silently ignored. Causeway sends a 16-byte copy on each
  active queue and checks it at a later presentation. It leaves pending copies
  alone. If a completed copy is missing, the presenter drains earlier work and
  retries with fresh buffers. A second miss triggers a test on a new queue. Only
  a successful test permits the switch. A swap chain tied to the old graphics
  queue is recreated. Missing work is lost, so restart if the picture stays wrong.
  A second failure of the replacement, device removal or a failed confirmation
  fence is a host GPU error. This check cannot recover a blocked CPU or a frame
  that never reaches presentation. Set `LARP_METAL_QUEUE_RECOVERY=0` to disable it.
- **Recover abandoned image locks** in **Image atomics** also needs **Recover
  stopped queues** and **64-bit image updates**. A stopped shader can leave a lock
  held indefinitely, blocking later image writes. After a missed queue copy or a
  new report of dropped updates, the presenter drains earlier work, blocks new
  submissions and requires a fresh successful copy on **both** queues. Only then
  can it release abandoned locks. It keeps the count of dropped writes. This check
  can pause a frame. Disable it with `LARP_METAL_LOCK_RECOVERY=0` to compare.
  No shader cache rebuild is required.
- **Protect view heap fills** in **Buffers and queues** keeps command submissions apart from shader-visible
  view heap creation and the bulk descriptor copies that initialize a new view heap.
  WinMac reported lost texture reads and writes when these operations overlapped.
  Causeway protects the D3D12 calls without waiting for GPU completion or holding the
  gate while resolving individual descriptors. Multiple queues can still submit
  concurrently. This can briefly delay submission during initialization. Compare
  `LARP_METAL_VIEW_FILLS=0` only on the same hardware and driver. This race has not
  been reproduced on a physical Mac here.
- **Separate 3D texture reads** in **Settings → D3DMetal → Textures** starts a new
  queue submission before a command list that switches a volume from unordered
  writes to shader reads. WinMac reported missing texels with both lists in
  the same submission on D3DMetal. The layer keeps the same order, queue
  and fence waits. This may add CPU overhead. `LARP_METAL_VOLUME_READS=0`
  restores combined submissions. The per-list GPU timing diagnostic already
  separates lists.
- **Writable texture sizes** passes an explicit level of zero when querying a
  writable texture. The view already selects its mip. Some D3DMetal versions
  return a zero size when that operand is omitted. Read-only queries keep their
  requested level. This changes the translation key for D3DMetal, so shaders
  rebuild once. Turn it off (`LARP_METAL_UAV_SIZE=0`) to use the earlier key
  and queries. Windows and ordinary Wine keep their existing shader caches.
- [**Texture sample offsets**](#texture-sample-offsets) in **Textures** adds
  support for signed offsets on samples with a level, bias, gradients, a
  minimum mip or a comparison. It has a separate D3DMetal shader cache key.
- [**Exact gather positions**](#gather-positions) in **Textures** makes gathers
  at a level choose the same texel footprint as the console, avoiding an early
  f32 rounding that can read the neighbouring depth texel. It has a separate
  D3DMetal shader cache key; Windows and ordinary Wine keep their lowering and
  cache.
- [**Copy packed lighting**](#packed-lighting) in **Textures** is a fallback
  for incorrect lighting colors when a driver accepts a direct view.
- **64-bit image updates** in **Image atomics** works around drivers that accept a native 64-bit
  atomic instruction but leave the texel unchanged. Contending shader threads
  take turns updating both 32-bit halves under a shared lock. The table needs
  about 1 MiB. Busy pixels and unrelated texels that share a lock can run more
  slowly. A thread that reaches the retry limit skips its write and returns
  zero. The limit is 65,536 rounds for pixels and 4,194,304 for compute and
  mesh. The smaller compute limit of 1,048,576 still dropped four writes in
  a Windows WARP run. No finite bound guarantees progress. Check the log for `64-bit image updates dropped` if pixels are missing.
  Turning this off (`LARP_METAL_ATOMIC_LOCKS=0`) restores native instructions.
  **Check all waiting lanes** uses all four words of the GPU wave ballot
  before the next retry. WinMac reported a hang with the shorter vote on
  an M1 Max. To compare, disable the setting or use
  `LARP_METAL_LOCK_BALLOT=0`. The switch only affects emulated updates.
  The graphics report includes `lockBallot` and checks it against the
  selected D3DMetal settings.
  **Combine image maxima** (off by default, `LARP_METAL_ATOMIC_UMAX=1`) needs
  both settings above. Inspired by WinMac, it groups unsigned maxima within
  32 lanes before taking the lock. Pairs must address the same descriptor
  and texel, including the array slice. Operations that read the previous
  value and rasterizer-ordered operations still run individually. This can
  reduce lock contention on busy pixels, but separate pixels do extra work.
  Check `combinedMaxima` in the report. Compare the same scene with and
  without grouping before deciding which to use.
  Changing these options rebuilds D3DMetal shaders on demand. Windows and other
  Wine profiles keep their caches.
- Use the existing unsupported-depth-bounds path. The draw passes at all depths for
  this test. Ordinary depth and stencil testing still apply.
- Keep indirect counters in the existing mapped buffer so CPU zeroing works even when
  `WriteBufferImmediate` has no effect.

These changes require a guest built with the switch. During **D3D12 frame**,
look in **Console** for the selected profile and three separate hints about
the loaded D3D12, D3D12 Core and DXGI libraries. They also appear in the
two-Mac report comparison. The profile controls Causeway’s workarounds.
The library hints come from the current process’s version resources.
**Absent** means the guest could not find a loaded library by that name.
**Unknown** means it could not establish a single known label. An **Apple**
label alone cannot confirm D3DMetal.

If you selected D3DMetal and a D3D12 library reports vkd3d, check your
Wine prefix or CrossOver bottle and repeat **D3D12 frame**. A mismatch
produces a note in **Checks**. It does not override your settings or the
result of a rendering test. Verify visuals on a real Mac.

### Sparse geometry

Leave **Settings → D3DMetal → Buffers and queues → Sparse geometry**
off for your first run. If large streamed geometry buffers put your Mac
under memory pressure, try this separately after a passing **D3D12 frame**.
The experiment maps 64 KiB tiles on demand. Some drivers can hang on tile
mapping. Close other work first, repeat the frame test with the switch on
and turn it off if the test hangs, fails or geometry disappears.

With `LARP_METAL_TILES=1` in the D3DMetal profile, the guest checks for
Rosetta, a non-NVIDIA adapter and tiled resources tier 2 or higher. It
maps four GPU-only tiles, copies through a second queue, reorders the
tiles and sends a late copy to an unmapped slot. The GPU must still
read zero there. The fourth pass checks that the other writes followed
physical memory through another remap. Expect `tileTier` of 2, 3 or 4 and
`tileWords` of 262144 in the comparison. Each Play process checks its own
device once on the first large geometry request. A failed check keeps
the existing Wine buffer policy.

The switch leaves ray tracing, CPU-visible memory and all other graphics
profiles alone. Do not disable Wine's general guard for this experiment.
An explicit `LARP_WINE_NO_SPARSE` value or `LARP_RT_WHOLE` in a command-line
guest takes precedence. The launcher builds its own guest environment.
The check tests correctness in a small allocation. Memory savings and
performance in play are unmeasured.

### Wide tile passes

A compute pass covering the screen can exceed Direct3D's limit of 65,535
groups on one axis. A dispatch of 259,200 groups covers a 3840 × 2160
picture with 32 pixels per group. Cutting it off at the limit can leave
part of the previous frame visible.

**Settings → D3DMetal → Buffers and queues → Split wide tile passes**
also handles programs without a known bound. It applies to a single
indirect compute command with no counter and a shader that accepts the
first group number. The host runs consecutive chunks of at most 65,535
groups and resets the group offset after the last one. Known small
dispatches take the original path. The command list's work budget still
applies. The default four chunks cover up to 262,140 groups. A larger
request or a dispatch in several dimensions keeps the existing clamp.

**D3D12 frame** checks the arguments against a CPU reference before
letting the GPU run the synthetic dispatch. It verifies every returned
group, all unused slots and the next dispatch's origin. Expect 259,200
groups in four parts, or 100,000 in two parts with
`LARP_INDIRECT_SPLIT4=0`. The comparison report includes
`indirectGroups` and `groupParts`. More commands may cost time.
To compare, turn off the Mac switch (`LARP_METAL_SPLIT_UNKNOWN=0`).
This keeps the previous list of programs to split and skips the extra
execution check. Other graphics profiles keep their existing behavior.

### Texture sample offsets

A shader can ask for a neighboring texel relative to a sample at a chosen
level of detail. The offset is a whole word even when coordinates are packed
in pairs. The translator now accepts the extra offset forms when their signed
components are constant and in the Shader Model 6.6 range of −8 through 7.
It rejects dynamic and oversized offsets for those forms. Cube offsets,
half-precision comparisons and implicit comparisons outside pixel shaders
remain unsupported.

With **Settings → D3DMetal → Textures → Texture sample offsets** enabled,
**D3D12 frame** translates 13 small compute programs, reads a texture through
a sampler and compares all 416 results to expected values. The check includes
a level-zero comparison, both coordinate widths, and a bias of one that should
move the read from mip one to mip two. The bias case follows
[WinMac’s D3DMetal observation](https://github.com/sahib453/WinMac/blob/9f4adbb9ad80cb4bf98e7a32c2f9fc3ea7dedf98/docs/macos.md#other-differences-found-by-the-tests).
Causeway takes compute derivatives from four neighboring lanes
and scales them before sampling. Straight-line groups of four to 32
threads in one row with only these new quad reads and no shared memory
can use Shader Model 6.6 compute quads without pinning a 32-lane wave.

The native **Sample offsets** stage (`metal-textures --sampling`) reads
the same four mips and a copy of level zero in a depth texture. It runs an
independent Metal kernel. Both paths compare all 416 values against the
[same reference](../crates/larp-formats/src/sampling.rs). In a summary
compare `sampleValues` on Metal with `guest.graphics.sampleValues` and
`guest.graphics.samplePrograms` on D3DMetal. If only the guest fails,
record the case and lane locally and check the translation profile and
runtime version. A native pass alone cannot confirm guest translation.

[Windows WARP](https://github.com/Kam471/Causeway/actions/runs/50632085231/job/156232960598)
matched all 416 values with this setting enabled. D3DMetal still needs
a comparison on physical hardware.

Turn off this option (`LARP_METAL_SAMPLE_OFFSETS=0`) to restore the old
translation coverage and skip this extra check. Each setting uses a separate
D3DMetal translation key. Windows and ordinary Wine keep their existing keys.

### Texture gradient precision

Leave **Settings → D3DMetal → Textures → Texture gradient precision** on
for the first test. It separates two ways that a texture sample can pack
its inputs. A16 stores coordinates and a minimum mip level in half precision.
G16 does that for the slopes used to select a mip level. A sample can use
either, both or neither. The decoder already counted these words separately.
The old translator used coordinate precision for both and could read the
wrong coordinates or reject the shader entirely.

**D3D12 frame** checks 384 values from 12 compute programs, including a
steep vertical slope that selects mip three despite a minimum of two.
With **Texture sample offsets** off, it checks 256 values from eight
programs. Look for `gradientValues` and `gradientPrograms` in the guest
graphics report. Native **Sample offsets** always checks all 384 gradient
values as well as its 416 offset values. Compare the native `gradientValues`
with the guest result when both settings are on.

Two alternating pairs per offset setting under Wine 10 and vkd3d-proton
on Linux matched every enabled gradient value with the test shader model
set to 6.6. The adapter still failed the feature level 12.0 requirement.
These runs measure correctness on synthetic data. Physical Apple GPUs
and D3DMetal still need verification.

Turning this option off (`LARP_METAL_GRADIENTS=0`) restores the old gradient
layout and D3DMetal cache key. Leave the decoder at its default as well.
The switch changes only the D3DMetal translation cache. The first run with
the new layout rebuilds its shaders. Comparison samples with explicit
gradients are still unsupported.

### Gather positions

A gather at a named level (used by the depth pyramid's occlusion tests) is
translated into four texel reads. The console rounds each axis to a 1/512
texel grid using the exact product of coordinate and mip size. The previous
lowering took `u * size` in f32 and subtracted 0.5 before flooring, so at
some texel boundaries it selected the neighbouring texel. The D3DMetal path
now computes the same footprint with 32-bit integer operations, including
the offset form, without requiring 64-bit shader integers. Windows and
ordinary Wine keep the previous lowering.

On 1,769,472 deliberately difficult synthetic boundary cases (every
half-precision bit pattern across 27 sizes), the previous calculation chose
a different texel footprint from the reference 463,394 times; the 32-bit
calculation matched every case. These are boundary tests, not an estimate
of in-play frequency. The translated GFX10 programs are checked offline by
`shader-check` and exercised on WARP (`warp_checks_translated_gather` and
the translated-mesh WARP check): four gather programs must match 512 values
from the [shared oracle](../crates/larp-formats/src/sampling.rs). **D3D12
frame** also runs them when the D3DMetal profile is selected and reports
`gatherValues` and `gatherPrograms`. D3DMetal on physical hardware still
needs verification.

Turn off **Settings → D3DMetal → Textures → Exact gather positions**
(`LARP_METAL_GATHER=0`) to restore the previous lowering and D3DMetal cache
key. The switch changes only the D3DMetal translation cache; Windows and
ordinary Wine keep their existing keys.

### Packed lighting

The guest writes packed colors to an unsigned 32-bit texture, then reads them
as RGB9E5, which shares one exponent across the color channels. Three writes to
each of three mip levels change every pixel. Each path must return 24,192 exact
four-channel matches, including the default alpha. The copy test uses the same
buffer layouts, transitions and texture copies as the layer.

| `lightPath` | What happened |
| --- | --- |
| `cast` | The driver accepted the direct view. Check both `lightCopyTexels` and `lightCastTexels`. |
| `copy` | The driver lacks the relaxed casting feature or device interface. The layer uses a separate texture. |
| `refused` | The driver reported support but declined this resource. The layer falls back to the copy. |
| `forced` | The D3DMetal profile requests a copy without trying the direct view. |

If the copy succeeds and the direct view fails, enable **Settings → D3DMetal →
Textures → Copy packed lighting** (`LARP_METAL_LIGHT_COPY=1`) and run the frame
test again. Leave it off when both tests pass. It costs another texture, a
buffer and extra copies. Other formats and explicit cast lists keep their usual
handling. This switch needs no shader rebuild.

### Match the display

In **Mac setup → Display resolution**, choose **In-game setting** to leave the
output size alone or pick one of the layer's 14 sizes. These include 1664 × 936,
three 16∶10 sizes and ultrawide options. Earlier Mac builds offered 1600 × 900.
The layer ignored that size. Old profiles now show **In-game setting** until
you choose a supported value.

**Fit** marks the largest listed size that fits inside the current desktop in
backing pixels, preferring a shape within 5% of the desktop's aspect ratio.
On a 3024 × 1964 desktop, for example, it suggests 2880 × 1800. Moving the
launcher between screens updates the hint and keeps your selection. macOS
scaling and Wine's virtual desktop can change the space available to the game.
Fit gives no indication of frame rate or the modes offered by Wine.

Use **Game window → Windowed** to keep other windows in view or **Borderless**
to fill the Wine display. Choose **In-game setting** to leave window mode alone.
These options take effect on the next Play. They leave the fixed test sizes in
**D3D12 frame** alone.

### Choose an upscaler

**Settings → Game → Upscaler** applies on the next Play. **Layer default**
leaves the choice to the guest. **Game upscaler** keeps the game's own path.
Both work without extra libraries. Output resolution and the final image
limit remain separate settings.

FSR is an optional experiment with the Windows guest. The Mac test kit
does not supply AMD libraries. A trusted Causeway package can provide both
`amd_fidelityfx_loader_dx12.dll` and `amd_fidelityfx_upscaler_dx12.dll` in
`play/bin/fsr`. Refresh the launcher after installing the runtime. It
checks for regular x64 DLLs inside the selected package. The header check
cannot verify their source, version, dependencies or driver support.
Only choose FSR if you trust that package.

| FSR mode | Render size per side |
| --- | ---: |
| Ultra Performance | One third |
| Performance | 50% |
| Balanced | 58% |
| Quality | Two thirds |
| Ultra Quality | 77% |
| Native AA | 100% on Series X, Quality on Series S |

The percentages apply before upscaling. The guest rounds dimensions to
multiples of 16. A smaller size can soften fine detail. **Native AA**
uses the most memory. Check the in-game settings for the active upscaler.
The guest can fall back when FSR is unavailable on the selected device.
Frame generation stays independent.

Only an explicit FSR choice on **Play** passes this folder through Wine.
Changing the package resets the FSR selection. If either DLL goes missing,
choose **Layer default** before playing. The import, preparation and hardware
checks never request this runtime. FSR still needs verification on a Mac.

### Limit the final image

**Settings → D3DMetal → Textures → Presentation limit** bounds the final
composition and DXGI swap chain after rendering and upscaling. Leave it **Off**
for the original output. A smaller image can save buffer space on a Mac with
limited memory. It also reduces detail, changes the size of the layer's frame
captures and can add a draw to scale the scene. The game keeps its selected
resolution. Set a lower **Display resolution** instead if you also need to
reduce the game's own workload.

| Limit | 3840 × 2160 source | 3840 × 2400 source | 5120 × 1440 source |
| --- | --- | --- | --- |
| 1280 × 720 | 1280 × 720 | 1152 × 720 | 1280 × 360 |
| 1920 × 1080 | 1920 × 1080 | 1728 × 1080 | 1920 × 540 |
| 2560 × 1440 | 2560 × 1440 | 2304 × 1440 | 2560 × 720 |

The aspect ratio is preserved to the nearest even pixel. Smaller images stay
at their original size. At four bytes per pixel a single 3840 × 2160 buffer
holds 31.64 MiB before alignment. A 1280 × 720 buffer holds 3.52 MiB. These
figures exclude the scene, textures, intermediate buffers and driver overhead.
Actual memory savings and frame times need a comparison on each Mac.

The cap applies to **Play** with the D3DMetal profile. Frame generation requests,
active frame generation and active Frame Warp bypass the limit so their history
and copies retain their original sizes. The standalone graphics check keeps its
fixed dimensions. This setting follows [WinMac's presentation limit](https://github.com/sahib453/WinMac/blob/9f4adbb9ad80cb4bf98e7a32c2f9fc3ea7dedf98/docs/macos.md#presented-planes)
and leaves the shader cache unchanged.

### Read frame times during Play

Open **Console → Frames** while a game is running or after it exits.
The launcher reads the last 64 KiB of the local log on its usual session
poll. It keeps a rolling minute of samples in memory until the next
session. Busy logs and gaps in polling can leave missing samples. **Last
sample** indicates a gap of more than four seconds. A dash means unavailable.

- **Rendered FPS** counts frames produced by the game in the latest sample.
  **Accepted / s** counts successful presents including extra frames reported
  by the provider. A generation target of 2× can produce fewer than two
  presents per rendered frame. Only a display trace can confirm scanout.
- **GPU busy** and **DXGI used / budget** come from the Windows device.
  A Wine driver may omit either value. The budget can differ from the
  memory available to the Mac.
- With layer v56, **Output** and **Window** show the last foreground swap chain
  and client dimensions reported by Wine. **Smaller window** means at least one
  client dimension is smaller. Check resolution and the presentation limit.
  These sizes do not describe the internal render scale or macOS display points.
- **Output intervals** show time between successful presentation calls for
  supported frame generation paths. P95 needs 20 intervals. The app uses only
  the latest continuous foreground sequence with a matching provider and target.
  Returning to the launcher keeps the last foreground readings in view for up
  to one minute of log time. Missing size or timing records hide that line.
- The launcher reads **thermal state** and **Low Power Mode** from macOS
  during the session. These describe the system at the latest poll. Neither
  diagnoses the cause of a slow frame.
- The chart uses recorded frame durations. Only intervals with confirmed
  foreground focus count toward the average, slowest 1%, 99th percentile
  and frames over 50 ms. The slowest 1% and P99 need at least 100 intervals.
  The upper readout still shows the latest sample when Wine reports
  background or unknown focus.

For comparisons, use the same scene and display settings, warm the cache
and alternate A, B, A, B without building. Keep the game in focus during
each run. Check the number of included frames. Record just the figures
you need and keep the Wine log private. To turn off the extra per-second
records, F9 monitor and power readings for the next Play, clear
**Settings → Wine → Runtime → Frame monitor** (`LARP_FPS_MONITOR=0`).

### Stall stack dumps on Apple Wine

When `LARP_STALL_S` reports a stalled frame during **Play**, the stall observer asks
`larp_loader` to unwind every thread once per run. Under CrossOver/Apple Wine,
`winecoreaudio.so` can leak many `audio_client_timer` threads in a long session; unwinding
each one can freeze the picture for minutes. The stall-triggered dump now skips threads named
`audio_client_timer` and walks at most 128 other threads by default
(`LARP_STALL_STACKS_MAX`, `0` = no limit), reporting how many were skipped. Crash-path stack
dumps and scheduled `LARP_STACKS` dumps are unchanged. Set `LARP_STALL_S=0` to turn the stall
observer off entirely, for example while measuring a loading hang; record the switch choice
with any logs you keep.

### Compare Play sessions

After Play, choose **Session history** on the Play page or in Console.
Choose runs A and B. The launcher highlights differences and flags short
samples, unverified builds, changes in graphics settings and differences in
power or thermal state. Read **Time in sampled frames** alongside rendered
FPS. The measurement covers the foreground intervals present in the final
minute of monitor data. The last reported accepted presents per second and
last output dimensions come from the latest foreground reading.

**Wine session length** starts when the launcher starts Wine and ends
when it observes the process exit. This includes startup and time outside
the game. Exit code zero only means Wine exited cleanly. A run without
frame measurements can still tell you which setup was requested and
whether the process reported a failure. The graphics choices come from the
actual launch, including a one-time profile. Confirm the graphics libraries
and Wine version separately in **Checks**.

To compare two Macs, choose **Share A…**, review the summary and copy it.
On the second Mac choose **Paste B…**, paste the summary and select **Compare**.
The summary includes the chip family, macOS version, memory, launcher build,
local launch timestamp, settings and measurements. It excludes logs, paths
and profile names. The pasted column disappears on close. It cannot change
a setting or start Wine. The operating system may sync the clipboard.

The launcher keeps up to 20 summaries in local web storage. **Forget A**
and **Clear all** affect only this list. Session logs remain on disk.
Set `LARP_APPLE_HISTORY=0` before opening the launcher to skip recording
and hide history and the sidebar **FPS monitor** shortcut. The separate
frame monitor setting still controls log sampling and **Console → Frames**.

### Start with a smaller workload

**Apply test settings** chooses Series S, a 1280 × 720 display, 30 FPS and ray tracing off.
It preserves your Wine profile, window mode, intro, language and memory choice.
Restore **In-game setting** for display resolution and ray tracing in Mac setup,
then set the console and frame rate in
Settings. Turning ray tracing off can change lighting. Mesh handling is separate. These settings are test inputs, with no measured speedup.

**Limit memory and shader workers** is a separate experiment for unified memory.
Before launch the app shows the GPU budget, streaming budget and worker count. It uses
the lower of 40% of RAM and Metal's recommended working set, rounded down to 256 MiB,
for `--card-budget`. The worker count is half the logical CPUs, rounded down and clamped
to 1–8. The streaming suggestion starts at half the GPU limit, rounded down to 256 MiB.

**Settings → Game → Count shared GPU memory** is on with that preset. Wine can report a
zero budget, expose only one memory segment or report no change for a new allocation.
The guest uses the smaller of the requested limit and a positive DXGI local budget.
When the local budget is unavailable, the requested limit still applies. The usage
estimate takes the higher of DXGI local usage and the graphics heaps Causeway tracks
on both sides of the CPU/GPU boundary. Adding those figures could count the same
memory twice. This only guides optional copies, heap growth and texture caching.
The OS pressure signal below still works independently.

The app clamps the streaming suggestion to 2,400–4,096 MiB. If the GPU budget cannot
fit the minimum plus 256 MiB, **Streaming auto** leaves that decision to the guest.

| Unified RAM | GPU limit | Streaming suggestion |
| --- | ---: | ---: |
| 8 GiB | 3,072 MiB | 2,400 MiB |
| 16 GiB | 6,400 MiB | 3,072 MiB |
| 24 GiB | 9,728 MiB | 4,096 MiB |
| 32 GiB | 13,056 MiB | 4,096 MiB |

These examples assume Metal recommends at least the listed GPU limit. Turning off
**Count shared GPU memory** (`LARP_APPLE_BUDGET=0`) restores the previous streaming
suggestion with only the upper cap and uses DXGI figures alone. The setting has no
effect with **Limit memory and shader workers** off. These controls do not bound
the entire process. Watch memory pressure in Activity Monitor. Switch them off to use
the existing layer defaults. Macs with very little memory may run the probes and still
be unable to fit the game.

### When the Mac runs low on memory

**Settings → Game → Respond to memory pressure** listens for macOS memory
pressure notifications. It works with both Wine profiles, even without
the static memory limits above. The Mac launcher sends the level to the
guest over a private pipe. It does not send system statistics or sample
controllers unless you enable Apple gamepads.

- **Warning** reduces spare graphics allocations and idle ray tracing
  decode pages, even if Wine reports room in its graphics budget.
- **Critical** also stops retaining idle decode pages and allows pending
  texture reductions through the layer's hold period. The guest still
  decides which textures to reduce. Disabling `LARP_PRESSURE_RELIEF`
  disables these extra measures.
- **Normal** returns the guest to its existing graphics memory rules.
  A disconnected pipe clears the alert. A stalled feed expires at the
  next budget check after two seconds without an update.

In-flight resources remain in use. Recreating caches can cause a hitch,
and memory released to a driver may stay in the process for reuse.
Turn off the option (`LARP_APPLE_PRESSURE=0`) to compare. The switch affects
Play. **Test layer → Memory** always exercises eight simulated transitions
without creating pressure on your Mac. Look for `pressureChecks` set to 8.
Use the guest and launcher from the same build, especially with the
combined controller and memory stream. After a passing D3DMetal baseline,
[sparse geometry](#sparse-geometry) is a separate, experimental memory option.

## Native Metal checks

Use **Checks → Run checks** for a local summary or **Play → Check Metal** for
details from each stage. Run the commands below individually to isolate a
failure.

- `metal-draw` checks rendering. Causeway's [rectangle expansion](../crates/larp-gpu/src/primitive.rs)
  converts three corners into two triangles. The [Metal draw](../crates/larp-metal/src/draw.rs)
  shades the left 65 columns of an offscreen texture, stores them, then loads the texture and
  draws the remaining 66 columns with a different color pattern. Readback checks both halves.
  The hardware test also verifies that removing the second triangle produces an error.
  This check has no timing output, swap chain or game shaders.
- `metal-render` checks [indirect indexed draws](../crates/larp-metal/src/indexed.rs).
  It reads padded CPU-visible records with a count limit, drops unused padding and checks
  signed base vertices, starting indices and instance ranges before uploading. It draws
  overlapping rectangles using 16-bit and 32-bit indices, forward and reversed depth,
  stencil writes and tests, scissor rectangles and alpha blending. It repeats the scene for
  each supported sample count from 1× through 8×. Every resolved pixel must match the CPU
  reference to within one RGB level with exact alpha. This covers a fixed scene with known
  buffer sizes.
- `metal-render --gpu` generates the count and padded records in private GPU memory.
  A second [compute pass](../crates/larp-metal/src/indexed/apple/compute.rs) validates
  each index, zeros empty, invalid and inactive records and writes the compact
  arguments. Rendering follows in the same command buffer. The final white rectangle
  must be suppressed by the count in one direction and the host maximum in the other.
  Malformed records are checked separately and never drawn. The test compares
  argument bytes, status words and pixels after the single submission completes.
  This is an offscreen Metal test. It does not switch Wine to a native renderer.
- `metal-render --planes` checks [Metal UI composition](../crates/larp-metal/src/planes.rs).
  Two draws put the scene and its translucent interface into a private RGBA8
  or RGB10A2 texture. Metal blends the layers. The [CPU reference](../crates/larp-formats/src/planes.rs)
  also checks the separate D3D12 path. Expect 20,992 pixels across seven passes.
  Both 3× and 1.5× reductions run with area filtering and centre sampling.
  A 16∶9 overlay must preserve the top and bottom rows of a 16∶10 scene.
  HDR10 runs both with and without correcting for premultiplied coverage
  before converting to Rec.2020 and PQ. These are offscreen numbers.
  Check panel brightness, color profiles and HDR switching on the display.
- `metal-check` measures a complete transfer and verifies its result. Only this command
  writes timing CSVs. The launcher runs the draw after the last timed transfer.
- `metal-textures` tests [typed texture transfers](../crates/larp-metal/src/texture.rs)
  with odd sizes, arrays, full and partial mip chains and a 3D volume. It samples two
  layers at different mip levels in one render pass, then repeats with different dimensions.
  Each fixture uses two patterns. Staging memory is overwritten before readback to detect a
  missed copy. All active rows must match the reference before and after writing back to
  tiled memory. BC1 and BC7 blocks are copied byte for byte where the device supports BC.
  Those block transfers test storage, independently of decompression quality.
- `metal-textures --sampling` checks [signed sample offsets](#texture-sample-offsets)
  with full and half coordinates, explicit levels, gradients, minimum levels,
  a one-level bias and a depth comparison. The Metal kernel takes differences
  within each 2×2 quad to reproduce compute gradients. It scales them by two
  for the biased reads.
- `metal-textures --lighting` writes R32Uint in a compute encoder and reads
  RGB9E5Float in another. The [bridge](../crates/larp-metal/src/texture/apple/lighting.rs)
  copies all levels through a private buffer on the same Metal queue. A single
  command buffer covers three rounds before comparing all 24,192 results
  with the [guest test's reference](#packed-lighting). A pass here and a
  failure in the guest narrow the investigation to the D3D12 path.

## Measure a synthetic transfer

The [Rust test](../crates/larp-metal/src/device.rs) builds a compute pipeline from a small,
original Metal shader. Causeway's [texture layout](../crates/larp-formats/src/texture.rs)
tiles a 131 × 73 RGBA8 image and supplies checked texel indices. Two patterns alternate to
expose stale reads. Each dispatch covers partial groups at the edges, writes a private texture
and copies it into a shared buffer with padded rows. Rust checks every channel of all 9,563
pixels after completion. A failed command or a wrong pixel stops the run, reports the transfer
and elapsed time, and returns an error.

`--csv` sends one ordered trace to stdout and a summary to stderr. Run the release binary
after the build finishes. Keep each run in a separate file outside the checkout.

```sh
out=$(mktemp -d)
for n in 1 2 3 4; do
  target/release/larp metal-check --warmup 32 --samples 100000 --csv \
    >"$out/$n.csv" 2>"$out/$n.txt" || break
done
cat "$out/1.txt"
cargo xtask metal-csv "$out/2.csv" --samples 100000 --baseline "$out/1.csv"
```

- **Setup** includes device selection, runtime compilation, pipeline creation, fixtures and
  allocations. The first transfer is reported separately. Neither implies a cold driver cache.
- **Warm samples** reuse the pipeline, queue and allocations. Wall time includes encoding,
  submission, waiting for the blit and CPU validation. The summary uses nearest rank for
  p50, p95 and p99 and retains the maximum. These intervals do not measure game frames,
  GPU-only time or display cadence.
- **Comparison** requires the same hardware, OS, power mode, build profile, inputs and
  counts. Save these details and machine load beside the CSV. For a change, alternate A,
  B, A, B after warmup, with no builds during a measurement. Investigate failures, outliers
  and drift over time before attributing a difference to the GPU.

### Validate a capture

The CSV header is `phase,transfer,pattern,wall_ns`. The first transfer precedes the requested
warmups. `cargo xtask metal-csv` checks both files for positive nanoseconds, sequential IDs,
alternating patterns, phase order and matching counts. Supply the expected `--samples` for
a non-default capture. File contents alone cannot confirm identical test conditions.

Validation is local and uses Rust only. Invalid input exits with code 2 and diagnostics on
stderr. Keep any separate analysis tools outside the build and check their units, excluded
rows and percentile definitions before comparing results.

### Local reference run

Four consecutive release runs on an Apple M2 Pro with 16 GiB, macOS 27.2, on battery power.
Each used the command above with 32 warmups and 100,000 timed transfers. All pixels
matched, including during warmup. Values are milliseconds, rounded to three decimals.

| Run | Setup | First | p50 | p95 | p99 | Max |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 38.540 | 0.956 | 0.164 | 0.214 | 0.490 | 3.038 |
| 2 | 49.550 | 1.753 | 0.166 | 0.329 | 1.101 | 5.497 |
| 3 | 41.343 | 1.045 | 0.155 | 0.236 | 0.577 | 28.091 |
| 4 | 42.545 | 1.204 | 0.154 | 0.196 | 0.297 | 38.303 |

The four runs took about 71 seconds altogether. The one-minute load average ranged from
3.03 to 4.89 at run boundaries. In run 4 the first and last 10,000 samples had medians
of 0.154 ms and 0.157 ms. The 38.303 ms outlier has no associated GPU trace. These are
repeats of one configuration. They establish neither the cause of the outlier nor a
performance gain, and do not characterize long-term thermal behavior.

## What still needs porting

The first useful compatibility target is the existing x64 Windows layer under a configured
Wine environment. Keep the Windows backend as a reference. Native Metal and native execution
of x86-64 game code on Arm are separate projects.

| Boundary | Current code and blocker | Next acceptance test |
| --- | --- | --- |
| Build and CLI | Native arm64 CLI, launcher and portable kit build and pass policy, Clippy, Rust, Node and Chromium suites on macOS 15 and 26 CI. [Cargo flags](../.cargo/config.toml) and [the build script](../apps/larp/build.rs) still add MSVC/Windows symbols only for Windows hosts. Native `inspect`, `lib-exports`, `shader-info`, `translate` and 67 `shader-check` programs work offline; a synthetic PE parser fixture covers headers, sections, flags, TLS and truncation. | Compare the synthetic PE and shader corpus output on both hosts and with [native validation](#check-shader-translation-offline) where a trusted validator is supplied. Pipeline creation, replacements and view-heap overrides still need Windows or D3D12. |
| Loader and CPU | [Image preparation](../crates/larp-loader/src/prepare.rs) is portable and the x64 guest builds with Zig or LLVM. The [Windows loader](../crates/larp-loader/src/windows.rs) still relies on Windows mapping, relocations, TLS, exception handling, executable memory and the x64 ABI. `guest-check --loader` maps a synthetic x64 program, binds its import, restores and releases static TLS on four workers, starts a host thread after unload and appends 256 verified reports. Hosted CI has run that guest under Rosetta and Wine 11 on virtual M1s, and Wine 10 on Linux has run the same loader probe. | Repeat `guest-check --loader`, a purpose-built x64 program and `larp.exe config` through a real Wine/CPU translator on a physical Mac. Probe CPU features, TLS and exceptions before any title test; larger modules and the title's own import graph remain unverified. |
| Runtime | [HLE](../crates/larp-hle/src/win32.rs) routes imports to Win32 and uses Windows file, memory, controller, HID and WASAPI APIs. Synthetic checks cover paths, runtime detection, Unicode file names and shared writes, memory aliases/partial commits/write-watch, silent playback, spatial audio retries, XInput masks, controller reconnects, Apple gamepad packets, focus release and Rosetta memory writes. The launcher has reviewed settings, launch profiles, save backup/restore, import checks, the F10 editor, console level filters, a shader cache panel, profile export/import, accessibility preferences and redacted support reports. | Test physical keyboards, Fn/Option shortcuts, hotkeys, controllers, vibration and audible output on a physical Mac. Exercise live co-op, save compatibility, recovery with a real installation and longer sessions. Raw mouse accounting and co-op log parsing already have portable tests. |
| Graphics | [GPU host](../crates/larp-gpu/src/win32.rs) uses DXGI, D3D12, D3D12 Memory Allocator and Windows-specific queues, fences and presentation. Synthetic checks cover draw/fence/readback/Present and swap-chain resizes, interface scaling, indirect arguments, mesh replay and weights, depth copies and reads, packed lighting, RGB32 buffers, mip/volume reads, image atomics, sample offsets, gradients and exact gather positions. Wine 10 on Linux (vkd3d/vkd3d-proton) and Windows WARP run the software checks, including the translated gather shader (512 values across 4 programs); those adapters lack the required 12.0 device, SM 6.6 or enhanced barriers. Native Metal checks cover separate transfer, draw, indexed, composition and texture paths. | The M2 Pro (`8c542eb7`, D3DMetal 3.0) and M2 Air (`b636a2c7` kit, CrossOver 26.3 trial + GPTK 4.0b4 graft) runs passed most guest checks; 4.0b4 enables enhanced barriers and passes D32 6/6, and after the guest's D24 +1 LSB rounding allowance and post-Present fence wait the D3D12 frame gate passes. Fixed-head `927e16f2` validation passed 5/5 synthetic gate runs; bounded Play #2 reached the real game UI screen and pipeline overlay, and warm Play #3 advanced via Enter/Return through setup and legal notices to `ROCKSTAR GAMES LEGAL TERMS & POLICIES` with clean rendering and UI-only 30.0-30.3 fps. Fully warm Play #4 had 100% cache hit (all 60,673 pipelines ready in 2m25s, 0 uncached compiles, 0 MTLCompilerService crashes) and reproduced the title-module worker-thread `0xc0000005` null-pointer crash in post-Legal-Notices init (not a GPU page fault/fence/D3DMetal/disk error); a 16 GB M2 Pro LAN run at head `72b90bc1` with the clean GPTK 4.0b4 non-`.app` overlay passed synthetic, Prepare shaders and cold pipeline-cache building (51,839 blobs written, 0 MTLCompilerService crashes, 0 write failures) and reproduced the same title-module worker-thread `0xc0000005` read at offset `0x38`/`rax=0` on a 7-frame chain with ample RAM/disk/VRAM, confirming it is not an 8 GB/swap/GPU/shader-cache issue. Warm LAN Play #5 on the Air used zero DERP/metered data and isolated the trigger: the Legal Terms screen idled and toggled for ~45 s with 0 faults and steady 30.0 fps, then the same crash fired 1-2 s after pressing Confirm (`Confirm setup and start the game.`), proving it is not the screen, SMB/relay timing, cache or GPU. Main menu and in-world gameplay were not reached. Next inspect the faulting function privately on the PC against a known-good Windows run and optionally add an opt-in net diagnostic/debug build; keep gameplay/FPS claims separate from startup/UI and synthetic checks. |
| Shaders | [Translator](../crates/larp-shader/src/emit/mod.rs) emits DXIL and keeps Windows/ordinary-Wine translation keys and lowering unchanged. D3DMetal options have separate cache tags; exact gather positions uses a 32-bit exact-product/1/512-rounding footprint, and signed sample offsets and independent A16/G16 gradients are covered. `shader-check` covers 67 programs; WARP executes the translated offset, gradient and gather programs. A native Metal pipeline still needs resource layouts, root arguments, wave operations, format mapping and a cache separate from D3D12. | Test original synthetic DXIL with Apple's [Metal shader converter](https://developer.apple.com/metal/shader-converter/), compare outputs against CPU references, and key any future archives by backend, device, compiler and binding layout while preserving the Windows key. |
| Distribution | [Windows release](../.github/workflows/release.yml) packages NSIS, PowerShell scripts, PE files and Windows runtimes. The [Mac overlay](../launcher/src-tauri/tauri.macos.conf.json) and kit tooling make and verify a local ad hoc signed app; the held-back portable ZIP guide packaging patch remains on `backup/macos-port-wip-with-workflow` and `.git/release-workflow-holdback.patch`. | Validate fresh-profile launch, save backup and recovery, path migration and signed updates on a physical Mac. Review redistribution terms, sign and notarize before offering a Mac download; public Mac distribution and update channels are not set up. |

After these probes, check a private, authorized test save on a fixed route. Keep cold shader
preparation separate from steady play. Record rendered frame times, displayed frames after
generation, time to failure, load, power and thermal state. Check flicker separately per chip
family and reproduce any Kerosene shortcut failures with the window focused. Channel reports
are test ideas. No chip-specific fix is enabled on their strength. Profile render-pass boundaries
and bandwidth before trying Metal 4 batching on a tile-based GPU.

## Reference projects

These are design references. No code or binaries were imported from them. Forks of the same
project are grouped because they share history.

- [WinMac](https://github.com/sahib453/WinMac) keeps a Windows guest under CrossOver Wine
  and Rosetta. Its [architecture](https://github.com/sahib453/WinMac/blob/main/docs/metal/ARCHITECTURE.md)
  separates guest commands from the native Metal host. Its [Mac reference](https://github.com/sahib453/WinMac/blob/main/docs/macos.md)
  and [tuning notes](https://github.com/sahib453/WinMac/blob/main/docs/tuning.md) suggest
  checks for bindings, warmup, input and memory pressure. The [workspace](https://github.com/sahib453/WinMac/blob/main/Cargo.toml)
  declares GPL-3.0-or-later and includes the [GPL text](https://github.com/sahib453/WinMac/blob/main/LICENSE).
  Check each file's provenance, notices and third-party terms before any future reuse.
- [VODKA for macOS](https://github.com/mathiash98/vodka-macos) and
  [larp-macos](https://github.com/zzoko/larp-macos) describe Wine and D3DMetal paths.
  Use [Apple's porting tools](https://developer.apple.com/games/game-porting-toolkit/) as
  an evaluation route. Neither a Wine executable nor a successful Metal check establishes
  D3D12 compatibility.
- [macbox-gdk](https://github.com/0xjohnnydev/macbox-gdk) and the
  [srt54558](https://github.com/srt54558/macbox-gdk),
  [pncsi-dev](https://github.com/pncsi-dev/macbox-gdk) and
  [Mel-Jecker](https://github.com/Mel-Jecker/macbox-gdk) forks illustrate a native graphics
  bridge alongside a Windows guest. Start with versioned requests and explicit resource
  ownership before sharing memory.
- [Candice](https://codeberg.org/nnmrts/candice) separates durable data from caches. Its
  [suite](https://codeberg.org/nnmrts/candice/src/branch/main/docs/suite.md) needs a title
  executable. Fixed inputs, correctness checks and load recording transfer to the synthetic
  test. Related forks include [0xhugo](https://codeberg.org/0xhugo/candice),
  [maaalrey](https://codeberg.org/maaalrey/candice), [blazen](https://codeberg.org/blazen/candice)
  and [fuho](https://codeberg.org/fuho/candice).
- [Palmera](https://github.com/maxritter/palmera) illustrates native graphics with a translated
  CPU path. [Capri](https://codeberg.org/mathiash98/Capri) explores a separate
  [CPU boundary](https://codeberg.org/mathiash98/Capri/src/branch/main/wt/native/docs/adr/0004-cpu-boundary.md)
  for an Arm host. Compare the maintenance cost of each route before choosing a native loader.
