# First session on Apple Silicon

Use the same commit on each Mac. Start with the native app, then test the x64 guest if you
have Wine set up. **No step here starts a game.** A pass means the named check succeeded.
Keep gameplay, audio quality, input latency and save compatibility as separate observations.

## Use one build on two Macs

To compare machines with identical binaries, install Zig 0.15.2 alongside the build tools
below, choose a new directory outside the repository and run this once on Apple Silicon.

```sh
bash tools/macos/make-kit.sh "$HOME/Causeway comparison"
```

The directory contains a ZIP, its SHA-256 checksum and a verified extraction. The script
builds the release app, native tools and x64 guest from the checkout, then checks the
files, executable permissions, architecture and app signature after extraction. Use
`--debug-guest` before the directory for a quicker build or `--test` to include the
automated suites. The kit contains no profile or game files.

Follow the [kit guide](macos-kit.md) on each Mac. Start with **Checks** in the app.
The standalone verifier adds kit checksums, offline shaders and timed transfers.
Run `node Tools/verify.mjs --kit` inside the extracted folder and add `--wine`
after configuring the guest. The individual build steps below are for a checkout.

### Run checks in the app

1. Open **Checks** on each Mac. Leave both switches off and click **Run checks**.
   This checks the app signature, hardware and native Metal results. No developer
   tools, game, Rosetta or Wine are needed on the second Mac.
2. Select **Rosetta arithmetic** to run the kit’s signed Intel helper. macOS may
   offer to install Rosetta. To test the Windows guest, configure its three paths
   on **Play** as described in [step 2](#2-check-the-guest), then enable **Wine**.
3. **Wine** includes paths, CPU and threads, file access, memory, devices and
   synthetic controller messages. Add **Image loader** with the kit guest.
   **Silent and spatial audio** checks the selected output. **D3D12 frame**
   opens a temporary window and needs a graphics bridge. Use the same options
   and runtime versions on both machines for the closest comparison.
4. Choose **Run checks** again. Steps run one at a time. Each Wine test gets up
   to 150 seconds. **Stop** finishes the current native check or stops the
   current test process and skips pending tests. Earlier results stay available.
5. Use **Show summary in Finder** to select `Checks-…/summary.json`. Each run
   gets a separate folder. **Show log** selects the private output from a
   single guest test. Keep those logs on that Mac. Repeat a failure with
   **Check Metal** or **Test layer** on **Play** for detail.

The signed app also accepts the same selection from Terminal. From the extracted
kit, remove optional flags for any tests you want to omit. The last three flags
require `--wine`. No combination runs the game or checks its imports.

```sh
Causeway.app/Contents/MacOS/causeway --checks --rosetta --wine --loader --audio --graphics
```

The app records its build revision when available. It cannot identify an arbitrary
guest selected on Play. For verified guest identity and full timing runs, use the
kit verifier on both machines.

When running a guest under Wine or CrossOver outside the launcher's **D3DMetal + Rosetta**
profile, set `ROSETTA_ADVERTISE_AVX=1` (and `LARP_D3DMETAL=1` for the D3DMetal compatibility
profile) yourself. The launcher sets both automatically for that profile; without
`ROSETTA_ADVERTISE_AVX=1`, manual Wine checks can miss AVX/x86-64-v3 and never reach the
20/20 non-graphics result seen on the M2 Air.

## 1. Build and check the native app

Use an arm64 terminal, the Xcode Command Line Tools, rustup and arm64 Node 22.18 or newer.
From the [macOS branch checkout](../README.md#build-and-check-this-mac) run

```sh
git rev-parse HEAD
bash tools/macos/build.sh --hardware
open launcher/src-tauri/target/release/bundle/macos/Causeway.app
```

If the build fails, record the first failed command. If it succeeds, keep the results
folder printed by the script. To repeat the checks on the same binaries without rebuilding,
run `node tools/macos/verify.mjs`. Close other builds and keep the same power mode when
comparing runs.

- Check that **Mac setup** matches the OS, chip and memory you expected. A new Apple chip
  may report an older GPU family if the bindings only know that family.
- Run **Check Metal** and open **Results**. Look for matching transfers, render passes,
  indexed render cases and texture subresources. BC checks depend on device support.
  **Sample offsets** should match 416 offset values in 13 cases and
  384 gradient values in 12 cases. Run
  `metal-textures --sampling` separately to check the case and lane on a mismatch.
  Packed lighting should match all 24,192 texels. The number of GPU-generated
  cases must match the CPU-prepared run on that Mac. **UI composition** must
  match all 20,992 pixels across seven passes. Run `metal-textures --lighting`,
  `metal-render --gpu` or `metal-render --planes` separately to isolate a failure.
- Try **Settings** (⌘,), **Console** (⌘L), dark and light appearance, resizing and **Recheck**
  (⌘R). Change the frame cap, quit with ⌘Q and reopen to confirm the setting persists.
  Restore the previous value.
- Move the launcher between built-in and external displays if available. Confirm
  that **Fit** updates and your selected resolution stays put. For D3DMetal
  Play, compare **Presentation limit → Off** and **1280 × 720** at the same
  higher game resolution with frame generation and Frame Warp off. Check
  menu text, overlay alignment, window resizing and borderless mode. Repeat
  both settings with a warm cache before comparing memory or timing.

### Check Rosetta independently

In the kit, choose **Mac setup → Check Rosetta → Run check**. A local app build can
include this button with `bash tools/macos/build.sh --rosetta`. A missing feature here
is a reason to check the runtime inside Wine before Play. Keep the native Metal result.

With Rosetta already installed, run `node Tools/verify.mjs --kit --rosetta` from a kit.
From a checkout, run `bash tools/macos/build-rosetta.sh` and then
`node tools/macos/verify.mjs --rosetta`. This adds the signed x64 tool's architecture
and [arithmetic checks](macos.md#test-rosetta-before-wine) to the report. Omit the
flag for native-only tests. A missing Rosetta installation or AVX capability affects
the x64 path independently of the arm64 app.

## 2. Check the guest

This step needs Zig 0.15.2, a trusted Wine installation, a dedicated test prefix and x64
translation capable of x86-64-v3. The [guest build](macos.md#build-a-test-guest) uses
public stubs. Keep it separate from Windows and existing play folders. Real D3DMetal
shader preparation and Play additionally require D3DMetal 4.0 beta 3 or newer (enhanced
barriers and D24 depth copies; see [D3DMetal compatibility](macos.md#d3dmetal-compatibility)).
D3DMetal 4.0 beta 4 supplies enhanced barriers; the guest now accepts its expected +/-1 LSB
D24 copy rounding on the D3DMetal backend and waits on a queue fence after Present before
resize, so **D3D12 frame** passes the synthetic four-frame/two-resize gate. On the M2 Air,
Prepare shaders passed 99.1% of containers and a bounded startup/loading Play run booted
and sustained 29.8-30.3 FPS at 1 draws/frame (not gameplay FPS); see
[verification on Apple Silicon](macos.md#verification-on-apple-silicon). A stub guest still
stops in Play with a missing pieces table. For a combined test with your own
local title data, keep the kit's stock `Guest` folder for verification and select a
separate title-data guest folder as described in
[Build a guest with real local title data](macos.md#build-a-guest-with-real-local-title-data).

**Fixed-head Air validation (`927e16f2`, D3DMetal 4.0b4 + Rosetta, read-only
`/Volumes/GTA6`):** the fixed kit built in 6m16s with `verify.mjs --kit --rosetta` 21/21,
the fixed private guest hash matched the staged zip, and `Causeway.app --dry-run` reported
valid layer and play paths. Synthetic **D3D12 frame** passed 5/5 (launcher, diagnostic mode
and all four
`D3DM_MTL4` x queue-recovery configurations): D32 6/6, D24 6/6 (`matched=946/1152`,
`rounded=206` +1 LSB, `other=0`, `denseRows=false`), Present 4 frames across 2 resizes with
0 page faults or fence timeouts. Meter transfer for this run was 1.101 GB RX / 41.97 MB TX
(22% of the 5 GB budget). A bounded Play #2 on the 8 GB Air reached the real game UI screen
(`ACCOUNT PICKER`, `SCREEN NARRATION` and `PLAYER (A)` prompts; `Compiling pipelines
52686 / 60674`; draws/frame 1 -> 19 at ~13.7 min) and was stopped cleanly by the
disk-reserve watchdog at 2.90 GiB free, not a crash; all Wine stopped, and free disk rose
to 4.45 GiB after swap unwound (swap peak 9,216 MiB). Targeted Play checks passed 4/4:
`LARP_METAL_PRESENT_MAX=720` produced a 1280x720 swap chain in a 1702x927 client; FSR4 at
1920x1080 logged 0 `maxUpscaleSize` errors; the warm manifest saved 1,686,504 B with 0
`not saved` warnings; and `LARP_METAL_PIPELINE_LIBRARY=1` had `no_blob_from_host=0` (down
from 51,402), `written=52,607` (12.9 MB raw; 207 MiB on disk across 52,630 tiny files),
`loaded_with_blob=92`, graphics 50,467 uncached compiles in 8.6 s vs 101.1 s and compute
2,147 in 1,966.9 s cumulative. There were 0 page faults/fence/D24/D32/device-removed errors;
warnings included one AGX variant-limit, five compute translation failures, two host DLL
refusals, one null-slot, one commit-headroom pause and one worker throttle. Menu/in-world
gameplay, audio and advancing past `PLAYER (A)` remain unverified (Xbox A maps to
`Enter`/`Return`, not the letter A). Disk/unified-memory pressure is the primary blocker on
the 8 GB Air: free 5-10 GiB before Play #3 and reuse the warm manifest,
`blobs-metal-library-v1-*` and the 870 MiB d3dm cache.

**Warm Play #3 (same fixed head, all caches reused, 18:21:22-18:45:12Z):** before the run,
deleting only rebuildable items (build targets, caches, Wine, old kit and guest) freed about
4.6 GiB: 7.4 -> 11.28 GiB exact (12 GiB `df`). Meter transfer was 1.309 GB RX (26.2% of the
5 GB budget) / 54.38 MB TX. The 23m51s run reused the warm caches throughout: the warm
manifest loaded 52,702 entries in 4.0 s, grew to 1,941,032 B and logged 0 `not saved`
warnings; all 60,671 pipelines finished by about 7.5 min; `loaded_with_blob=2,309` (compute
2,278 in 9.5 s vs 1,966.9 s uncached), `made_without=5,756`, `no_blob_from_host=0`;
`pipelines/` held 58,316 files / 353 MiB and the Apple d3dm cache was 1.2 GiB.

Prompt driving with `Return`/`Enter` (Xbox A) succeeded: `ACCOUNT PICKER` -> `UI TEXT SIZE`
-> `FINISH SETUP?` -> `LEGAL NOTICES` (photosensitivity countdown) -> `ROCKSTAR GAMES LEGAL
TERMS & POLICIES`. Text, gradients, icons and silhouettes rendered cleanly at 50-52
draws/frame, 30.0-30.3 fps and 1,907 MiB VRAM on Legal Terms (UI FPS only, not gameplay).

The run then exited with a title-module unhandled exception `0xc0000005` (null-pointer read
at offset `0x38`, `rax=0`, inside the game module) at 18:44:59-18:45:04Z on Legal Terms. It
was not a GPU page fault, fence timeout, D3DMetal error or disk-reserve stop; teardown was
clean, with minimum free disk 8.44 GiB and 11.52 GiB after exit. There were 0 page
faults/fence/D24/D32/FSR4 errors. Warnings were 5 GFX10 compute translation failures, 2 host
DLL refusals, 25 non-fatal `MTLCompilerService` helper crashes and 2 metal-shaderconverter
warnings. Main menu and in-world gameplay were not reached.

**Privacy note:** on the crash the title's Breakpad handler attempted an outbound crash-dump
upload (~0.97 MB). Play #4 used the fixed head's loopback-only network policy plus proxy
environment variables as described below; block outbound crash telemetry in test runs (stub
the upload endpoint or block it at the firewall).

**Play #3 next steps (addressed by Play #4 below):** inspect the local minidump offline to see
whether a stubbed online, legal or HLE call returned null or whether this is a
screen-transition issue; block the Breakpad upload; then run Play #4 with fully warm caches
(all 60,671 pipelines, 1.94 MB manifest, 58,316 blob files and 1.2 GiB d3dm cache; 12 GiB
free) to test whether the `0xc0000005` crash reproduces deterministically.

**Warm Play #4 and offline crash analysis (same fixed head, 18:52:49-19:25:27Z):**

**Outbound crash telemetry:** the fixed head's `larp-hle` networking policy is loopback-only:
non-loopback Winsock `connect`/`ConnectEx`/datagram sends return `WSAENETUNREACH`, forward DNS
(except `localhost`/IP literals) returns `WSAHOST_NOT_FOUND`, `WinHttpConnect` to non-loopback
hosts returns `ERROR_WINHTTP_CANNOT_CONNECT` (12029), `WinHttpOpen` selects
`WINHTTP_ACCESS_TYPE_NO_PROXY`, and `WINHTTP_OPTION_PROXY`/WPAD/PAC auto-detection are
ignored; `kernel.rs` also refuses `wininet`/`urlmon`. Play #4 additionally set
`HTTP_PROXY`/`HTTPS_PROXY`/`ALL_PROXY` (upper- and lowercase) to `http://127.0.0.1:1` and
`NO_PROXY=localhost,127.0.0.1` (SMB on `/Volumes/GTA6` was unaffected). Caveat: release
`larp.exe` emitted 0 debug lines with
`RUST_LOG=info,larp_hle::modules::net=debug,larp_hle::modules::xnetworking=debug,larp_hle::modules::xuser=debug`;
`BacktraceBreakpad` still logged its local upload payload setup (38 lines, no HTTP response),
and TX delta matched normal SMB read traffic (60.95 MB for 1.375 GB RX vs 54.38 MB for
1.309 GB RX in Play #3). Direct `WinHttpConnect` denial logging is not yet
runtime-confirmed; it needs an opt-in diagnostic or debug build.

**Offline Play #3 minidump analysis:** a local minidump (`crash-*.dmp`, 958,510 B, `MDMP`,
8 streams, 269 threads, 65 loaded modules), `crashes.log` and the Play #3 log were examined
offline. The faulting module was the translated game image module, not `larp.exe`,
D3DMetal/DXGI or Wine. The faulting thread was a worker thread (`tid=324`: 4 frames in the
game image -> HLE thread entry in `larp.exe` -> `kernel32.dll` -> `ntdll.dll`), not the main
render/submit thread, which kept presenting at 30.0-30.3 fps for ~11 s after the fault while
the dump ran. Timing: 18:44:48Z 3.5 fps / 4 draws/frame (Legal Terms init); 18:44:53.484Z
30.0 fps / 50 draws/frame (Legal Terms drawn); 18:44:53Z `0xc0000005` null read at offset
`0x38`, `rax=0`. No input arrived since 18:42:55Z; `focus=0` at 18:44:54Z (~1 s after). Title
state: `Game Running`, `Frame: 6344`, `Streaming Requests: 1`, `TileHeap: 273 / 2400 MiB`,
0 running script threads, player at origin (UI/init). Earlier warnings were ruled out as the
immediate trigger: `rpcrt4.dll` host-policy refusal at 18:22:30Z (Wine still loaded its own
system `rpcrt4.dll`), host view heap null slot at 18:25:38Z, and
`amd_fidelityfx_upscaler_xbox.dll` refusal at 18:34:03Z. Hypothesis: a worker-thread
state/lookup pointer is null or invalid during post-`LEGAL NOTICES` init/streaming (offline
or stubbed service/handle lookup, or uninitialized/unmapped title structure).

**Fully warm Play #4 (32m38s = 1,957.4 s):** settings were identical to Play #3 and all
caches were reused. Meter delta: 1.375 GB RX (1.280 GiB; 27.5% of the 5 GB budget) / 60.95 MB
TX (58.13 MiB). The warm manifest loaded 60,656 entries in 3.978 s with 0 `not saved`
warnings; all 60,673 pipelines were ready at t=145 s (2m25s, 18:55:14Z;
`skipped_with_blob=57,896`, `manifest_skipped=57,896`, vs ~7m28s in Play #3 and >18m53s in
Play #2). `loaded_with_blob=2,777` (compute 2,729 in 12.2 s, graphics 20 in 2.22 s, mesh 28
in 195 ms), `made_without=0`, `no_blob_from_host=0`, `written=0`, and
`write_failed`/`damaged`/`refused` 0 across all 48 periodic snapshots. The cache grew only 132
bytes (1,296,344,662 -> 1,296,344,794 B) and the Apple d3dm cache stayed 1.2 GiB.
`MTLCompilerService` helper crashes were 0 (vs 25 during Play #3's uncached compile,
confirming they were compile-time-only).

**Play #4 progression:** 18:57:27Z (t=278 s / 4m38s) first 1280x720 swap chain; 19:16:58Z
(t=24m09s) 19 draws/frame `ACCOUNT PICKER` / `PLAYER (A)` with 0 being made; 19:20:34Z 20 draws/frame
`UI TEXT SIZE`; 19:20:40Z 23 draws/frame `FINISH SETUP?`; 19:20:45Z 44 draws/frame
`LEGAL NOTICES` (the user accepted the terms/notices); 19:20:50-19:25:10Z 3 draws/frame
loading spinner (`50 draws/frame` was never logged in Play #4). Main menu/world was not
reached.

**Deterministic crash:** Play #4 reproduced `0xc0000005` (`rc=5`). Two first-chance ->
unhandled faults hit the exact same 7-frame call chain and worker routine inside the game
image module: at 19:25:07Z a read at offset `0x18` with nothing mapped (`rax` held a non-null
invalid value, 62 bytes earlier in the same function); at 19:25:08-12Z a read at offset
`0x38` with nothing mapped (`rax=0`), identical instruction offset and call chain to Play #3.
Title state at crash: `Game Running`, `Frame: 12675`, `Game Running Time: 0h:30m:58s`,
`Streaming Requests: 221`, `TileHeap: 250 / 2400 MiB`, 0 running script threads, player at
origin. The owner had already accepted legal terms and the same routine hit at 3 draws/frame
(~1.375 GB RX) vs Play #3 at 50 draws/frame (~1.309 GB RX), so it is deterministic in the
post-`LEGAL NOTICES` boot/init phase, not focus loss, pipeline compile, GPU faults or idle UI
wait. Teardown was clean (`leftover_wine_procs: []`, all Wine stopped).

**Metrics and conclusion:** UI FPS at >=19 draws/frame (45 samples) was 16.5-30.3 fps, median
30.0 (setup/UI only, not gameplay); VRAM 569 -> 1,679 max / 5,461 MiB; free disk 11.32 GiB
start -> 8.93 GiB min -> 10.99 GiB exact / 11 GiB `df` post-exit; swap 3.90/5.12 GiB start ->
7.23/8.19 peak -> 4.52/6.14 post-exit. There were zero page faults, fence timeouts, device
removed/DXGI errors, D24/D32 errors, FSR4/`maxUpscaleSize` errors, AGX warnings and manifest
not-saved warnings. Warnings were 5 GFX10 compute translation failures, 2 host DLL refusals
(`rpcrt4.dll`, `amd_fidelityfx_upscaler_xbox.dll`), 2 host view heap null-slot warnings, 2
commit-headroom warnings and 0 bulk-compile throttles. On the M2 Air the graphics stack
(D3DMetal 4.0b4, enhanced barriers, D24/D32, Present/resize, swap-chain cap and FSR4
alignment), warm manifest and Metal pipeline library are stable: 100% warm hit, 0 uncached
compiles and 0 `MTLCompilerService` crashes. The title-side worker-thread null-pointer crash
in post-`LEGAL NOTICES` init is the only blocker to the main menu/world. Next: inspect the
faulting function privately on the PC against a known-good Windows Causeway run (HLE return
value, struct field or worker-thread state; offline `XUser`/`XNetworking`, streaming handle,
title-data patch) and optionally add an opt-in net diagnostic/debug build to confirm
`WinHttpConnect` denial. Keep PR #19 draft.

**MacBook Pro M2 Pro (16 GB) LAN validation (PR #19 head `72b90bc1`, D3DMetal 4.0b4 overlay):**

**Machine and setup:** MacBook Pro `Mac14,9`, Apple M2 Pro 10-core, 16 GB unified,
macOS 27.2 (26B123) arm64; battery began at 8% discharging and ended on AC at 19%; free disk
135 -> 129 GiB; swap 7168M total / 5429.88M used -> 4096M total / 3078.44M used;
`ALL_WINE_STOPPED` before and after; `/Volumes/GTA6` mounted read-only then unmounted cleanly.
The test ran against a read-only detached checkout of `72b90bc1` from 20:33:57Z preflight to
21:08:36Z Play crash. A fresh kit built with `make-kit.sh --test` in 9m51s (exit 0; asset
policy pass; 67 offline synthetic shaders; launcher Node 362/366 passed with 4 skipped;
src-tauri 191/196 passed with 5 ignored; Chromium UI passed); `verify.mjs --kit --rosetta`
passed 21/21 (transfer p50 172-199 us, p95 230-563 us, max 2.95-3.24 ms). The private guest
zip and `play/bin/larp.exe` SHA-256 matched the staged fixed-head artifacts, its
`layer-version.txt` is 62, and the 2.11.0 `Causeway.app --dry-run` printed valid layer/play
paths without a layer 62 vs 63 error.

**D3DMetal 4.0b4 overlay and LAN:** the runtime came from Apple's official GPTK 4.0 beta 4
evaluation DMG (`D3DMetal.framework` 4.0b4). Editing a copy of `/Applications/CrossOver.app`
invalidated CodeWeavers' stapled notarization ticket (`Contents/CodeResources`) and left
quarantined symlinks (`xattr -dr` without `-s` skips symlinks), which caused macOS 27 to
report the copy as damaged and `SIGKILL` `cxgettext`/`wine`/`wineloader`. The clean method
used a non-`.app` overlay directory (`~/Causeway-cx/cx-gptk4-root`) symlinked into the
untouched notarized `/Applications/CrossOver.app` 26.3.0.39832 for `wineloader`,
`wineserver` and `cxgettext`, overriding only `lib64/apple_gptk/` with GPTK 4.0b4 and
pointing `D3DMETAL_FRAMEWORK_PATH` at GPTK 4.0b4. It produced zero popups; the installed app
and old bottle were untouched. The dedicated `CausewayGPTK4` bottle used `win10_64`,
`CX_GRAPHICS_BACKEND=d3dmetal`, `Z:` -> `/` and `Y:` -> home. Loaded in-process modules
were `d3d12`, `d3d12core`, `d3dmetal`, `libd3dshared.dylib`, `libmetalirconverter.dylib`,
`libmetalmetricsinterpose.dylib` and `agxmetalg14x`. `/Volumes/GTA6` came from a read-only SMB
share over Tailscale direct LAN (~10 ms); sequential 16 MiB reads (1 MiB reads, while kit
build/download ran) measured 2.00 MiB/s (16.8 Mbps) then 2.81 MiB/s (23.6 Mbps), with an
earlier 32 MiB sample at 4.45 MiB/s.

**Synthetic gate PASS (14 s, exit 0):** `guest-check --graphics --present` reported feature
level 12.0, SM 6.8, enhanced barriers true, binding tier 3, typed UAV, wave ops 32-32, int64,
mesh, DXR 1.1 false (software ray mode), barycentrics, stencil ref, GPU upload true, local
budget 12,124 MiB and four shared budget cases. Draws/Present were 33,153 / 83,635 / 83,635 /
33,153 px across four frames and two resizes; simulated direct/compute queue recovery and
swap-chain recreation were true with 0 PageFaults and 0 fence timeouts. D32 6/6 and D24 6/6
passed. UI composition passed downsampled, fractional, centred and HDR10 cases; four-part
indirect clamp matched 1,280 words / 259,200 groups (serial fallback); mesh linked/replay/
indirect matched 288 words/weights; 64-bit atomics returned 24 texels / 512 returns with
`lockRecovery` true; packed lighting 24,192/24,192; sample offsets 416 in 13 programs;
gradients 384 in 12; gather 512 in 4; RGB32 4,992 in 13; 3D volume 16,384 in 4 split cases;
software ray 64 rays / 768 results.

**Prepare shaders PASS:** `--translate-only --jobs 2` finished in 495 s wall (491 s reported,
416 s translation) with 25,753 of 25,985 containers ready (exact expected), no pipelines,
1.1 GiB cache after prep (1.0 GiB shaders, 0 B pipelines) and 130 GiB free.

**Bounded real Play (cold pipeline cache, Air Play #4 parity settings, 20:57:47-21:08:36Z):**
the run lasted 649.0 s (10m49s) and exited `rc=5` on the crash. Settings included
`LARP_RESOLUTION=1920x1080`, `LARP_METAL_PRESENT_MAX=720` (output 1280x720 in a 1504x816
client), windowed 30 FPS, RT off, `--card-budget 3072 --stream-budget 2400`,
`LARP_APPLE_BUDGET=1`, `LARP_PIPELINE_WORKERS=2`, `LARP_METAL_PIPELINE_LIBRARY=1`,
`LARP_SHADER_REPLACE=0`, mods/vise off, `ROSETTA_ADVERTISE_AVX=1`, `-- -skipToIIS`, and
upper/lowercase loopback Breakpad proxy variables `http://127.0.0.1:1` with
`NO_PROXY=localhost,127.0.0.1`. Five modules and 924 imports resolved with 0 missing; Rosetta
translated 1,161 incompatible instructions (1,147 vector stores, 6 clear loops, 8 write-back
loops, 0 skipped). Cold pipeline cache: 0 prior entries (58 warm-listed); runtime queued about
50,247 graphics/compute pipelines then about 10,123 compute pipelines on screen. At exit,
51,849 pipelines were created without a blob (50,469 graphics in 73.96 s, max 214.3 ms;
1,380 compute in 1,036.5 s cumulative worker time, max 42.2 s; 0 mesh), 67 reloaded with a
blob (55 compute in 4.8 ms; 12 graphics in 25.4 ms), and 51,839 blob entries were written
(12.7 MiB compressed payload; 0 write failures/refused/damaged). Final cache was 1.4 GiB:
1.0 GiB shaders and 328 MiB pipelines (including `created-pipelines.bin` 36M,
`created-shaders.bin` 87M, `warm-manifest-v1.bin` 1,660,968 B, `drawn-pipelines.txt` 15
entries, `used-pipelines.txt` 18 entries, dstorage 8 KiB). There were 0
`MTLCompilerService` crashes and 1 `cpu_resource.diag`. The 1,827-line log had 0 errors and
135 warnings (123 `larp_gpu::hitch`, 5 `larp_gpu::pipeline`, 2 host-DLL refused, 1 each
hostcaps/gameinput/descriptor::host/pipeline::make/sparse); D3DMetal Unsupported was 2
(`ShaderCacheControl`, `ID3D12Device3::EnqueueMakeResident`). UI locked at 30.0 fps on steady
screens and hitched to 5.5-28.4 fps during heavy compute compiles/transitions (not gameplay
FPS). Peak VRAM was 1,610/12,124 MiB (card target 2,816/3,072 MiB), RSS 802-1,523 MiB, swap
3,147.56M -> 3,078.44M, and free disk dipped 1.3 GiB (130.26 -> 128.77-129.42 GiB). The Wine
crash thread list showed 100+ `audio_client_timer` threads; this is noted separately and was
not established as a crash cause.

**Progression and crash:** window up at 20:59:00 at 30 fps / 1 draw while compiling; at
21:03:25 `ACCOUNT PICKER` (`PLAYER (A)`) at 30.0 fps / 19 draws (overlay 993/10112 at
21:06:10); a 0 ms `osascript` key-code-36 tap at 21:04:34 did not advance, while a 350 ms
CGEvent Return at 21:06:20 advanced to `NAVIGATION EXPERIENCE` (Minimap (Dynamic), CONTINUE
(A)) at 28-30 fps / 20 draws; another 350 ms Return at 21:06:44 advanced to `LEGAL NOTICES`
(photosensitivity countdown 2) at 19->30 fps / 25 draws; 21:07:03-21:07:33 loading spinner
at 25-31.8 fps / 2-3 draws (overlay 1084/10123, LAN RX 1.70 -> 1.84 GB, VRAM 1,497 -> 1,610
MiB); first `0xc0000005` logged at 21:07:49; fatal dialog and process exit `rc=5` at
21:08:34-36 (last 28.4 fps). Main menu/world was not reached. Sanitized crash summary: an
unhandled `0xc0000005` page fault on read at offset `0x38` with `rax=0` on a title worker
thread; `crashes.log` had 4 consecutive unhandled read-0x38 entries (later entries noted a
dump attempt already in progress); the 7-frame call chain (4 inside the title image, 1 in
larp, kernel32, ntdll) matches the Air Play #4 second crash signature. At crash free disk was
129.42 GiB, swap 3,078.44M and VRAM 1,610/12,124 MiB, showing the crash is independent of
8 GB RAM/swap/memory pressure and shader/pipeline cache.

**Accounting and conclusion:** Tailscale counters ran from baseline 20:33:57Z (Rx 0 / Tx 0)
through before Prepare 20:48:49Z (Rx 46,739,372 / Tx 1,416,628), after Prepare 20:57:11Z
(Rx 648,072,440 / Tx 20,444,464; ~601 MB RX during prep), Play start 20:57:47Z (Rx 648,072,796
/ Tx 20,444,756), Play end 21:08:36Z (Rx 1,906,553,356 / Tx 68,781,940; ~1.258 GB RX during
Play) to final teardown (Rx 1,906,571,680 / Tx 68,805,584). Total RX delta was 1,906,571,680 B
= 1.907 GB (1.776 GiB), 38.13% of the 5 GB decimal cap (35.51% of 5 GiB); TX delta was
68,805,584 B = 68.81 MB (65.62 MiB). This was direct LAN, not metered cellular, but counters
were recorded. On the 16 GB M2 Pro with LAN, D3DMetal 4.0b4 and a cold cache, all synthetic,
graphics and Prepare shaders gates pass, cold cache building works (51,839 blobs written,
0 failures, 0 `MTLCompilerService` crashes, warm manifest saved 1,660,968 B), and UI reaches
`ACCOUNT PICKER` -> `NAVIGATION EXPERIENCE` -> `LEGAL NOTICES` -> loading spinner before the
same deterministic title-module worker-thread `0xc0000005` reproduces. This is not a
RAM/swap/GPU/shader-cache issue; private PC-side inspection of the faulting function remains
the next step. Keep PR #19 draft.

**Warm LAN Play #5 on the M2 Air (PR #19 head `72b90bc1`, existing `927e16f2` kit, 21:03-21:15Z):**

**Setup and gate:** the existing fixed kit and private guest ran under the existing
`CrossOver-GPTK4.app` copy and `CausewayGPTK4` bottle (D3DMetal 4.0b4 + Rosetta) on macOS 27.4
(26D5036g), 8 GB M2 Air, AC power and `caffeinate -dimsu`; PR #19 head at test time was
`72b90bc1`, and the kit rebuild was skipped because it has identical macOS code to
`927e16f2`. `/Volumes/GTA6` was mounted read-only (`smbfs, nodev, nosuid`) over a direct LAN
Tailscale route (6-17 ms) and unmounted cleanly; sequential 16 MiB reads measured 1.66 and
1.69 MiB/s (~3.9x faster than the old relay/hotspot 0.42-0.45 MiB/s). Free disk went 15.35 ->
12.40 GiB minimum -> 14.45 GiB exact / 14 GiB `df` post-exit; swap 1.59/3.07 -> 2.21/3.07 GiB;
VRAM 569 -> 1,719 max / 5,461 MiB. `Causeway.app --dry-run` passed. Direct
`guest-check --graphics --present` returned 0 and passed FL 12.0, SM 6.8, enhanced barriers
true, D32 6/6, D24 6/6, Present 4 frames across 2 resizes, pipeline libraries reloaded
(64 words + 33,153 px), and 0 page faults/fence timeouts. Quirk for a separate fix:
`Causeway.app --test-layer graphics` logged `Guest checks passed.` with all facts true yet
returned exit 1 (`session.rs:120` requires wrapper exit 0 + log verification); direct
`guest-check` returned 0. Breakpad used the loopback-only `net.rs` policy plus upper/lowercase
loopback proxy environment for Wine/game; 38 local payload lines were logged and no outbound
request was observed.

**Warm Play #5:** 21:05:44-21:15:37Z (593.3 s = 9m54s), identical settings to Play #4 and all
caches reused. The warm manifest loaded 60,656 entries in 3,958 ms at t=54 s; all 60,673
pipelines were ready at t=102 s (1m42s; `skipped_with_blob=57,896`,
`manifest_skipped=57,896`) vs t=145 s in Play #4; the first 1280x720 swap chain appeared at
t=120 s (2m00s) vs t=278 s in Play #4 (~2.3x faster). `loaded_with_blob=2,773` (compute 2,729
in 15.5 s; graphics 16 in 481.7 ms; mesh 28 in 47.2 ms), `made_without=0`,
`no_blob_from_host=0`, `written=0`, `write_failed`/`damaged`/`refused` 0; cache byte delta was
0 (1,296,344,794 B); Apple d3dm cache stayed at 1.2 GiB; 0 `MTLCompilerService` crashes in
21:*.

**Progression and trigger isolation:** setup screens were skipped from saved data; 21:11:42Z
`ACCOUNT PICKER (Y)` / `PLAYER (A)` rendered at 11 draws/frame, 30.0 fps, VRAM 1,638 MiB with
no compile overlay. A 280 ms Return at 21:13:38Z did not advance; a 350 ms Return at 21:13:58Z
advanced (9 -> 23 -> 48 draws/frame) to `ROCKSTAR GAMES LEGAL TERMS & POLICIES` at 21:14:02Z
(30.0 fps, VRAM 1,718 MiB). Idling untouched from 21:14:02-21:14:46Z (~45 s) produced **0
exceptions**, steady 30.0 fps / 48 draws/frame, with RxDelta reaching 1.205 GB. At
21:14:58-21:15:03Z the Privacy Policy and Terms of Service checkboxes were toggled and Down
highlighted `Confirm >` (51 draws/frame, 28-30 fps, VRAM 1,719 MiB, **0 exceptions**). A
250 ms Return on `Confirm >` (`Confirm setup and start the game.`) at 21:15:20Z produced the
crash 1-2 s later (21:15:21-22Z), `rc=5`, as RxDelta reached 1.301 GB. Main menu/world was not
reached.

**Crash and metrics:** this is 3-for-3 deterministic across Play #3/#4/#5: two first-chance ->
unhandled `0xc0000005` faults, both read at offset `0x38` with `rax=0`, on the same
worker-thread instruction offset and 7-frame call chain in the game module. Title state at
crash: `Game Running`, `Frame 6662`, `Game Running Time 0h:8m:55s`, `Streaming Requests 1`,
`TileHeap 184 / 2400 MiB`, 0 running script threads, player at origin. UI FPS at >=11
draws/frame (42 samples) was 28-30 fps, median 30.0 (UI only); draws/frame histogram was 1:44,
2:1, 9:1, 11:27, 34:4, 47:1, 48:10. There were 0 page faults, fence timeouts, device
removed/DXGI errors, D24/D32 errors, FSR4/`maxUpscaleSize` errors, AGX warnings,
metal-shaderconverter warnings or manifest-not-saved warnings. Warnings were 5 GFX10 compute
translate failures, 2 host DLL refusals (`rpcrt4.dll`, `amd_fidelityfx_upscaler_xbox.dll`),
commit headroom 3 and bulk-compile throttle 1; teardown had `leftover_wine_procs []`,
`ALL_WINE_STOPPED` and a successful unmount.

**LAN accounting and conclusion:** Play #5 started at Rx 75,204,764 / Tx 3,406,420 B; the
summary ended at Rx 1,376,661,380 / Tx 66,430,932; deltas were RX 1,301,456,616 B (1.301 GB /
1.212 GiB) and TX 63,024,512 B (63.02 MB / 60.10 MiB). DERP/metered RX during Play #5 was
**0.00 MB** (direct LAN; it briefly showed idle relay at t=450 s while RX stayed flat and was
restored direct via ping); after unmount the final counters were Rx 1,376,680,760 / Tx
66,457,592. Prior metered runs remain ~2.684 GB of 5 GB. Fast LAN (~4x), zero DERP, a clean log
scan, and flawless warm-cache and Legal Terms screen idle/toggle prove the crash is not
SMB/relay streaming timing, GPU, cache or the Legal Terms screen itself: it fires 1-2 s after
`Confirm` during the post-confirm start/transition. Root cause remains the PC-side title
worker path.

**Fork research and `LARP_VIEW_JOIN`:**
[vodka-macos `d36398fe`](https://github.com/mathiash98/vodka-macos/commit/d36398fecd218a35019087a3c0940977e6740768)
and
[baghdady92usa/larp-macos `422c8f03`](https://git.gtahub.st/baghdady92usa/larp-macos/commit/422c8f0356024d430a713785ac8b0f7c8b845ef1)
leave live physical-page views unjoined on macOS/Apple Wine by default, with `LARP_VIEW_JOIN=1`
restoring joins for A/B; both follow `zzoko/larp-macos` patch
`0010-view-join-off-loading-crash.patch` at ref `b7a7bef`. Joining lifts a live neighbour view
briefly while mapping a longer view, so another title worker can read an unmapped page.
`vodka-macos` reports one load that hit a read at address `0x38` with joins and passed without
them; the larp-macos patch notes record 4/4 loads reaching the world with joins off (M4 Max
measurements: 19.0 vs 19.4 fps and world entry 28 vs 32 s with joins on/off). In this branch,
`crates/larp-hle/src/modules/xmem.rs` adds `join_policy`/`join_live_views`: joins default off
on Apple Wine and on for other hosts (`LARP_VIEW_JOIN=0` disables joins, `=1` restores them
for A/B), and the log prints `joining live views (LARP_VIEW_JOIN) macos=... enabled=...`.
`map_joined` returns `map(...)` when joins are off, keeping contiguous pages of one request
in one view. The M2 Pro fix run below eliminated the background init crash in its
30-minute run.

**M2 Pro Play #2A and `LARP_VIEW_JOIN` fix run (PR #19 head `60116dfe`, 21:14-22:10Z):**
A warm repeat on the 16 GB M2 Pro reproduced the same title worker-thread `0xc0000005`
(`read 0x38`, `rax=0`, 7-frame chain) while idling on `CONTROLLER DISCONNECTED` at 9
draws/frame before Account Picker or Legal input, confirming the fault is background init
rather than gated on pressing past Legal Notices. The repeat loaded 51,904 manifest entries
in 3,660 ms, queued 60,673, used `loaded_with_blob=1,497` and `made_without=6,706`, wrote
6,474 blobs (0 failures), grew the pipeline cache to 353 MiB and hit 28 `MTLCompilerService`
helper crashes before the crash.

A new private guest from `60116dfe` (run 30m06s, `LARP_VIEW_JOIN` unset) logged
`joining live views (LARP_VIEW_JOIN) macos=true enabled=false`, finished with **0 crashes,
0 page faults and 0 unhandled exceptions**, and streamed 2.594 GiB RX: the background init
crash was eliminated in this run. It looked up the new `warm-manifest-v1-cw-1.bin` (miss,
3,637 ms) while reusing the scoped blob cache; later saved that manifest at 2,317,032 B.
It loaded 5,047 blobs (`compute` 2,729; `graphics` 476; `mesh` 1,842), made 7,315 without
blobs (`compute` 0; `graphics` 507; `mesh` 6,808, longest 3,704.5 ms), wrote 7,278 blobs
(1.8 MB payload, 0 failures/refused/damaged), and grew pipelines from 353 to 507 MiB.

**New blocker - D3DMetal 4.0b4 AGX mesh-pipeline compile deadlock:** the fix run froze at
`Compiling pipelines 12169 / 22866` over a dark 3-draw spinner. Both pipeline workers were
blocked in D3DMetal/AGXMetal mesh creation
(`CreateRenderPipelineStateWithMeshDescriptor -> createMeshProgramVariant ->
_dispatch_group_wait_slow -> _dlock_wait`), while `MTLCompilerService` was idle; there were
47 new helper `.ips` crashes and 1,546 AGXMetal XPC interruption errors. The stuck watchdog
released the render-phase wait at 22:00:25Z (`left=10697`), but the progress overlay stayed
frozen through the 22:09:55Z hard cap; Account Picker, Legal Notices and main menu/world
were never reached. One proposed bounded fix is now in the draft: on D3DMetal, mesh
pipelines default to the existing compute/vertex replay path instead of native mesh
descriptors, with `LARP_METAL_MESH_NATIVE=1` restoring native mesh for rollback/A-B, and
the stuck progress banner now hides when the watchdog releases the title. This fix still
needs a physical warm run. Next warm run: reuse the 507 MiB cache and the new manifest,
leave `LARP_VIEW_JOIN` unset, use default mesh replay (no `LARP_METAL_MESH_NATIVE`), and
check whether setup UI returns without helper crashes or deadlock; use
`LARP_METAL_MESH_NATIVE=1` only as a separate native-mesh A/B diagnostic run.

```sh
bash tools/macos/build-guest.sh "$HOME/Causeway guest"
```

In **Play**, set **Causeway folder** and **Wine executable**. Under **Wine prefix**,
use **New…** for a fresh standard Wine setup or **Choose…** to select a prefix you
already initialized. For CrossOver, [select the app and a dedicated existing bottle](macos.md#use-a-crossover-bottle). See the
[drive mapping instructions](macos.md#optional-wine-handoff). Leave the game folder empty.
Use **As configured** or, for an existing D3DMetal setup, select **D3DMetal + Rosetta**.
Do not start a second launcher session during these tests.

```sh
node tools/macos/verify.mjs --wine --loader --files --gamepads
```

This repeats the native checks, then uses the saved launcher profile for eight guest tests.
The Mac guest build includes a tiny program for the loader check. Omit `--loader` when
checking another build that lacks this program. A kit includes `--loader`, `--files`
and `--gamepads` with `--wine`. File access writes and removes two private scratch folders.
Look for `hostVerified` in the summary to confirm both native readbacks.
Add `--audio --spatial` to exercise both playback interfaces with silence if a default output is available.
Wine can initialize services and update its own prefix. One temporary graphics window is
expected. Each test times out after 150 seconds. The command exits nonzero if any required
check fails. Review the first failure and repeat that test from **Play → Test layer** for
live output.

| Stage | What to check if it fails |
| --- | --- |
| Signature or architecture | Rebuild from a native terminal. The local app must be signed and contain an arm64 slice. |
| Offline shaders | Expect 67 synthetic programs. Run `Tools/larp shader-check` in the kit to isolate this step. [External DXIL validation](macos.md#check-shader-translation-offline) is optional. |
| Native drawing, textures or transfer | Record the stage and first mismatch or Metal error. Repeat with other GPU workloads closed. |
| Paths | Confirm that the package, Application Support and Caches are visible through the selected prefix. A drive can map a single parent folder. |
| Runtime | Check the x64 CPU features inside Wine. Compare `wineVersion`, `wineHost`, `translationHint` and `rosettaPath`. The Intel helper tests Rosetta separately. Wine can load CrossArch instead. |
| File access | Check that the selected Wine prefix maps **both** folders and can write to them. Try a local writable volume. Check the console for the first failed file operation. |
| Image loader | Use a guest built by `build-guest.sh`. Make sure Wine can create and remove a test file under its temporary directory. Look for four matching workers, a new host thread after unload and 256 complete synthetic reports (`reportPairs`). |
| Memory | Keep **Wine memory checks** enabled. Record whether the failure involves dirty pages, aliases, partial commits or [translated vector writes](macos.md#rosetta-memory-writes). Expect 34 masked and half-precision stores, 99 split stores, 12 cache-line clears, 20 write-back loop cases and 8 [simulated pressure changes](macos.md#when-the-mac-runs-low-on-memory). |
| Devices | Check the endpoint and controller count. Zero controllers is a valid result. Confirm `shortcutCases` is 30, `rosettaKeys` matches [Mac keyboard shortcuts](macos.md#keyboard-and-mouse), `inputMasks` is 16384 and `rosettaFocus` matches the [app switch setting](macos.md#switching-apps-and-reconnecting-a-controller) under Rosetta. No physical controls or playback are needed. |
| Mouse and trackpad | Expect `wheelCases` of 240. With **Trackpad scrolling** on under Rosetta, check `rosettaScroll` is true. Try small movements, fast swipes, an immediate reversal, then release the pointer and return. Check for stale button presses. |
| Apple controllers | Check the native snapshot, 32 packets and 32 verified `motorReplies`. Zero `hapticPads` is valid. Compare `nativePads` with `controllers` from the devices test. The bridge works without a paired controller for this check. For physical input, open [**Mac setup → Test controllers…**](macos.md#apple-gamepads) and check both sticks, triggers, buttons and reconnection. Try **Test vibration** once and note whether you felt the pulse on the selected controller only. In [**Tune…**](macos.md#tune-a-controller), compare raw and filtered input at rest. Switch apps during a second measurement and check that it stops. Cancel to keep the original settings. |
| Silent playback | Confirm the default output is available to Wine. The clock and queue must advance again after Stop, Reset and Start. Success checks the stream, leaving sound quality and latency for manual testing. |
| Spatial retry | If the native Wine stream reports deferrals, leave **Stereo for spatial audio** off, enable **Retry a full spatial buffer** and repeat the check on the same output. Compare `retrySuccesses` with `retryAttempts` and look for remaining `fullBufferEvents`. Zero attempts is valid. Listen for dropouts and delay with the option off and on during Play. |
| Stereo buffer | If stereo mixing crackles, try **Extra audio buffer**. Repeat **Spatial audio** and look for `bufferRestart` true and 12,288 frames written. Compare the sound and delay separately during Play. |
| Spatial audio | Expect two static objects and 48 silent updates at 48 kHz. A native Wine stream can wait up to 250 ms for space after a full buffer. Check `fullBufferEvents` and `longestDeferralRun`. Deferrals never count as updates. If it stops, check `stopStage` and `completedBeforeStop`. A stop at `room` means space did not return in time. If this fails, try [stereo mixing](macos.md#stereo-for-spatial-audio) and compare both reports. With stereo enabled, check for 256 frames per packet and 12,288 frames written. With **Follow default output** enabled, require `outputRecovery` on the simulated disconnect. |
| Mesh triangles | With **Compute mesh fallback** and **Mesh triangle weights** enabled, expect 33,153 matched pixels for each of direct replay, indirect replay and triangle weights. Expect 288 indirect argument words. A guest that reports native mesh support must also pass that path. |
| Indexed triangles | With **Vertex triangle weights** enabled, expect 33,024 pixels. Check the [geometry stage](macos.md#d3dmetal-compatibility) independently of mesh replay. |
| Graphics memory | Expect four shared budget checks. Compare **DXGI local budget** and **Tracked all three graphics heaps**. Wine can report a zero budget or no immediate usage increase. The driver can delay releases. See [memory limits](macos.md#start-with-a-smaller-workload). |
| Interface | Expect 2,304 scaled, 4,608 fractional (32∶9), 2,560 centred and 2,304 HDR10 pixels. These [offscreen comparisons](macos.md#wine-shader-helpers) work on an SDR display. Check actual text, window scaling and brightness separately. |
| [Texture gradients](macos.md#texture-gradient-precision) | With both settings on, compare 384 results in 12 programs. Turn **Texture sample offsets** off for 256 results in eight programs. Turning off **Texture gradient precision** skips the gradient test and restores the previous D3DMetal translation cache. |
| [Sample offsets](macos.md#texture-sample-offsets) | With the D3DMetal switch on, compare the guest's 416 results from 13 translated programs with the native Metal check. Both check the same texture against a common reference. |
| [Gather positions](macos.md#gather-positions) | With the D3DMetal profile and **Exact gather positions** on, expect `gatherValues` 512 and `gatherPrograms` 4. The same translated programs run on WARP in Windows CI. |
| Packed lighting | Expect 24,192 `lightCopyTexels` and, when `lightPath` is `cast`, 24,192 `lightCastTexels`. A [forced copy](macos.md#packed-lighting) can isolate a broken direct view. |
| [Pipeline libraries](macos.md#pipeline-libraries) | Optional after a successful baseline. Turn on **D3DMetal → Cache → Pipeline libraries**, rerun **D3D12 frame** and look for `libraryWords` 64 and `libraryPixels` 33153. Turn off after any refusal. |
| [Sparse geometry](macos.md#sparse-geometry) | Optional after a successful baseline. Expect `tileTier` 2 or higher and `tileWords` 262144. Turn it off after any fault or missing geometry. Keep the Wine sparse guard at its default. |
| [Wide tile passes](macos.md#wide-tile-passes) | With the D3DMetal switch on, expect 259,200 groups across four parts and a reset to group zero. Check `indirectGroups` and `groupParts` in the report. |
| Depth | Look for six true results each on D32 and D24. D3DMetal 3.0 fails D24 copy/upload/clone; D3DMetal 4.0 beta 4 initially showed 4/6 exact because Apple Silicon f32-backed D24 rounds copies by +1 LSB in the upper range (206/1,152 texels on the Air). The guest now accepts only exact or +/-1 LSB D24 copies on the D3DMetal backend; D32 stays exact and zero/unwritten/stale/byte-shift/dense-row/other failures still fail. Set `CAUSEWAY_DEPTH_DIAG=1` to print `matched` (exact), `rounded`, structural counts and the first mismatched word/state. |
| Graphics runtime | Compare `profile` with `d3d12Provider`, `d3d12CoreProvider` and `dxgiProvider`. Check [library hints](macos.md#d3dmetal-compatibility) before comparing graphics results. D3DMetal 3.0 can pass most synthetic checks but reports enhanced barriers false and cannot create a host device for shader preparation or Play. D3DMetal 4.0 beta 4 sets enhanced barriers true; GPTK 4.0 forwarder DLLs report hints as `unknown` because they carry no VERSIONINFO resource. |
| Graphics | Record the guest's capability lines and whether drawing, readback, resizing, Present, simulated queue recovery (D3DMetal), interface drawing, the indirect argument comparison, native mesh dispatch, compute mesh replay (D3DMetal), four writable mip size queries, RGB32 buffer reads and writes (D3DMetal), [416 offset sample values in 13 programs](macos.md#texture-sample-offsets) on D3DMetal, four successive volume updates and 64-bit image updates succeeded. For emulated updates, record any skipped writes or locks still held and check `lockRecovery` with both recovery settings enabled. If the driver reports no mesh tier, check both fallback draws and the 288 argument words. In hardware mode check seven ray preparation passes and 4,781 words. In software mode look for 64 rays and 768 results. Missing enhanced barriers or shader features still block this stage; D3DMetal 3.0 lacks enhanced barriers and D24 copies. D3DMetal 4.0 beta 4 enables enhanced barriers and passes after the guest's D24 +/-1 LSB rounding allowance and post-Present queue fence wait; all four `D3DM_MTL4`/queue-recovery combinations passed four frames across two resizes on the M2 Air. |

If you also have a trusted game installation, the separate [**Check imports…**](macos.md#check-game-imports)
button lets you test mapping it without playing. After the D3D12 check, try
[**Prepare shaders…**](macos.md#prepare-shaders) with **Shaders only** in the same profile.
Once Play has recorded pipelines, run **Used pipelines and compute** twice. The second run
should report an up-to-date cache if the inputs and settings stayed the same. On a long run,
try **Stop preparation** and restart it. Keep all game-specific logs out of the test reports.

## 3. Compare the results

Both the app and verifier write summaries under `~/Library/Logs/Causeway/`.
The app writes only the summary in its `Checks-…` folder. Each verifier run
creates a `check-…` folder with the files below. Nothing is uploaded.

| File | Contents |
| --- | --- |
| `summary.json` | Source revision, local changes flag, hardware, stage results, transfer percentiles in nanoseconds and selected guest results, including partial results after a failure. Review before sharing. |
| `transfer-1.csv` through `transfer-4.csv` | One first transfer, 32 warmups and 1,000 timed transfers per successful capture. Only traces accepted by the Rust validator enter the summary. |
| `diagnostics.log` | Private command output and errors. Wine logs are separate files one level up. These can contain personal paths. |

Rebuild after changing branches. The checkout revision describes the source at test time,
so stale binaries could give a misleading comparison. The script never runs a build while
measuring. Times include command submission, waiting and CPU verification. They do not
measure game FPS or predict the speed of a different Mac.

Copy just the two reviewed summaries to one Mac, keeping each in a separate folder.
Open **Checks → Compare summaries**. If you ran checks in this session, the app
opens the last saved summary in column A. Use **Choose** to replace either column.
The arrows swap A and B. This works with both the app and kit summaries and needs
no developer tools or Node on the receiving Mac.

Use **Differences** to find changed or missing values and **Failed** to find
a stage that failed on either Mac. Search for a term such as `Wine`, `mesh` or
`gradient`. Read **Comparison notes** before attributing a difference to
hardware. Closing the comparison clears its selections. The original files stay
in place. Each file must be a regular JSON file up to 128 KiB.

For a Markdown table from the checkout, put the M2 Pro first and the M5 Pro second,
substituting the actual paths.

```sh
node tools/macos/compare.mjs A/summary.json B/summary.json
```

From a kit use `node Tools/compare.mjs A/summary.json B/summary.json`. This reads only
the two summaries and prints Markdown. It flags different builds, profiles and requested
checks. A dash means the value was unavailable. For example, zero controllers means
XInput answered, while a missing count could mean the query failed. A failed graphics
stage can still show the exact number of successful frame readbacks, the reported
shader model and whether the translated mesh reached the GPU. A successful drawing
test alone cannot confirm full graphics support.

Use this table for notes alongside the report. The same sequence applies to
any Apple Silicon model. Keep the Wine version and graphics runtime together with the
results, since the native Metal and guest D3D12 feature sets can differ.

| Observation | M2 Pro | M5 Pro |
| --- | --- | --- |
| Commit, OS, RAM, power mode | | |
| Native signature, draw, CPU and GPU indexed draws, UI composition, packed light, textures, transfers | | |
| Rosetta arithmetic, Wine or CrossOver version, translator hint and path | | |
| Graphics profile and loaded D3D12, D3D12 Core and DXGI hints | | |
| Paths, runtime, image loader, file access and memory | | |
| Playback endpoint and controller count | | |
| Static object test, stock stream and optional stereo | | |
| Input masks and release on app switch | | |
| Left ⌥2 / ⌥9 / ⌥0 vs F2 / F9 / F10 in Play, pointer capture and app switching | | |
| Apple gamepads, controller pipe and motor replies | | |
| Physical controls, reconnect and manual pulse | | |
| Physical controls, disconnect and reconnect (if available) | | |
| D3D12 requirements, draw and Present | | |
| Wide dispatch groups, part count and group reset | | |
| Packed light path, copy and direct view results | | |
| D32 and D24 shader reads and copies | | |
| Mesh linkage and 33,153-pixel native mesh dispatch | | |
| Direct compute mesh replay, 33,153 pixels (D3DMetal) | | |
| Indirect compute mesh replay, 288 words and 33,153 pixels (D3DMetal) | | |
| [Texture gradients](macos.md#texture-gradient-precision), 384 values with offsets enabled and 256 with offsets disabled | | |
| [Texture sample offsets](macos.md#texture-sample-offsets) on D3DMetal, 416 values across 13 compute programs | | |
| [Gather positions](macos.md#gather-positions) on D3DMetal, 512 values across 4 programs | | |
| Writable texture sizes (4 mip views) and explicit level setting | | |
| [Pipeline libraries](macos.md#pipeline-libraries), 64 words and 33,153 pixels after reload (optional) | | |
| Simulated direct and compute queue recovery and swap chain recreation (D3DMetal) | | |
| Three-channel buffers (D3DMetal, 4,992 words in 13 cases) | | |
| 3D texture reads (16,384 texels across 4 writes) and split setting | | |
| 64-bit image updates (native or emulated, `lockBallot`, `combinedMaxima`, 24 texels and 512 return values) | | |
| DXR tier 1.1 and selected ray traversal mode | | |
| Hardware preparation (7 passes, 4,781 words) or software traversal (64 rays, 768 results) | | |
| Play only, same settings and scene, warmed cache, no builds | | |
| [Foreground frame times](macos.md#read-frame-times-during-play), frame count, mean and 1% low FPS, P99 ms | | |
| Accepted presents per second, generation mode, thermal state and Low Power Mode | | |
| First failure and whether it repeats | | |

## 4. Compare Play on the two Macs

With the checks complete and your own game files selected, start with
[the smaller workload](macos.md#start-with-a-smaller-workload). Keep the
game in focus for a minute on the same route with a warm cache. Quit normally.

1. On the M5 Pro, open [**Play → Session history**](macos.md#compare-play-sessions).
   Choose the run in A, select **Share A…**, review the summary and copy it.
2. On the M2 Pro, choose its local run in A. Select **Paste B…**, paste the
   M5 Pro summary and choose **Compare**. Confirm both chip names and builds.
3. Check the requested resolution, frame cap, output dimensions and power
   states before comparing the frame times. A missing value means unavailable.
   Compare the same amount of sampled time. Rendered FPS and the last
   accepted presents per second describe different measurements.

You can also compare two runs on one Mac. Selecting a past run leaves the
current profile alone. The separate **Checks → Compare summaries** view
reads files from synthetic checks.

For a change on one machine, compare A, B, A, B with a warm cache. The four default captures
repeat a single configuration. See the [measurement guide](macos.md#measure-a-synthetic-transfer).
Share only the minimum relevant information. Never attach game data, saves or unreviewed logs.
