<div align="center">

# Causeway

**A Windows launcher and Direct3D 12 compatibility layer for the Xbox Series build.**

[![Latest version](https://img.shields.io/github/v/release/Kam471/Causeway?style=flat-square&label=Download&color=168579)](https://github.com/Kam471/Causeway/releases/latest)
![Windows 10 and 11 x64](https://img.shields.io/badge/Windows_10_%2F_11-x64-374561?style=flat-square)
[![GPL 3.0 or later](https://img.shields.io/badge/License-GPL--3.0--or--later-8c5265?style=flat-square)](LICENSE)

[Get Causeway](https://github.com/Kam471/Causeway/releases/latest) · [Installation](docs/install.md) · [What's new](docs/release-notes.md) · [Every switch](docs/switches.md) · [Get help](https://github.com/Kam471/Causeway/issues/new/choose)

</div>

![Causeway 3.0.0 V3 launcher on Play showing the hero card, single-line flight check and VRAM readout, graphics presets and frame cap. Example data.](docs/images/launcher-home.png)

> [!IMPORTANT]
> Bring your own legally obtained **Xbox Series build 1.0.2.1**. Causeway runs it on your PC. Neither the installer nor the portable download contains the game or its assets.

## Play for the first time

1. Get the **x64 setup** from [the latest release](https://github.com/Kam471/Causeway/releases/latest). It includes the launcher, layer and play scripts in one download.
2. [Check the download](docs/install.md#verify-your-download), then run setup. It installs for your Windows user. The installer is unsigned, so Windows may show an unknown publisher warning.
3. Open **Causeway** from Start. Pick a writable **play folder** for saves, settings, logs and caches, then point **game folder** at your build directory. Leave the original game files where they are.
4. Pick a graphics preset (**Low**, **Balanced**, or **Ultra**) and frame cap on **Play**, then click **Play**. Preparing shaders takes a few minutes on the first launch; later starts reuse compiled shaders and pipelines.

Prefer a self-contained folder? [Use the portable ZIP](docs/install.md#the-zip-no-installer).

## What's inside Causeway 3.0.0 (Layer v74)

Causeway 3.0.0 replaces the legacy multi-skin frontend with a clean-slate dark desktop launcher (**V3**) built on one cohesive tonal palette (`#0c1220`), frameless native Windows 11 chrome with zero white outer border or startup flash, and five focused destinations plus **Settings** and **Ctrl+K**:

- **Play**: Hero launch card, a single quiet flight-check & VRAM status line (expanding automatically only if a real switch conflict or warning is detected, with 1-click **Fix**), Quick Setup for Profile, Graphics preset (**Low / Balanced / Ultra** with Beer RR reflections), and Frame cap (**30 / 40 / 60**).
- **Graphics**: Three clean sub-tabs — **Display & Quality** (with a live stacked **VRAM Headroom Bar**, Series X/S toggle, resolution, DLSS / DLSS-RR / FSR, 2×–4× Streamline & NGX frame generation, HDR10, Ultrawide HUD, 16× AF, Beer RR), **In-game Settings** (`settings.ini` editor with real On/Off states), and **Pro Switches** (all layer switches with instant search, group chips, Changed-only filter, and Developer toggle).
- **Controller**: **DualSense Live Deck** showing live USB/Bluetooth transport, battery %, and wireless polling rate, 4 one-click feel presets (**PS5 Native**, **Wireless Crisp**, **Punchy**, **Quiet**), inline low-latency BT haptics buffer (`64 ms` default), gain, ducked rumble synthesis, adaptive trigger rumble, lightbar colour, idle power-off, stick/trigger calibration tester, and button prompt layout.
- **Mods & Saves**: Bundled add-on installer, VISE plugin/script toggles, external MFG Unlocker manager, co-op session invite controls, launcher profile switcher, and one-click save backups & restores.
- **Diagnostics**: Post-session FPS summary & **Hitch Coach** (ranks likely culprits like VRAM exhaustion, FG step-downs, BT pad stalls, or cold shaders with 1-click actions), **Live Console** (`play.log` viewer with level filters), and **PC Setup & Shaders** (Windows/GPU/overlay checks, shader precompile, and cache cleanup).
- **Settings**: UI scale (`90%–120%`), game folder picker, quick folders, desktop shortcut, GitHub updates, build rollbacks, and reset-to-defaults.

### Layer v74 performance & quality highlights

- **Pure-IR 0-ULP DXIL Shader Optimizer Pack (`v74`)**: Four default-on bit-exact passes (`LARP_OPT_CFG_CLEAN`, `LARP_OPT_SELECT_TREE`, `LARP_OPT_DEDUP_BARRIERS`, `LARP_OPT_HOIST_HANDLES`) plus opt-in NVIDIA wave-32 mesh count fold (`LARP_MESH_FOLD=1`), alongside earlier Tier 2 passes (barrier cleanup, finite legacy mul, register-pressure relief, load vectorization, CBV row fusion).
- **Lower VRAM & steadier frame pacing (`v71–v73`)**: `directslab` slice reuse across persistent descriptor slots (saving ~790 MB VRAM on 16 GB cards), Beer RR zero-dropout raw reflections, RTX 50 Blackwell RT compaction safety guards, 64-stripe PSO lookup locks, DirectStorage batched writes & pressure retry, and split Reflex markers.
- **Ultimate DualSense wireless QoL (`v72–v73`)**: `64 ms` low-latency Bluetooth haptics buffer, BT link-rate stall watch with automatic recovery, opt-in ducked USB/BT rumble synthesis, live telemetry (`pad-status.json`), low-battery lightbar pulse, USB-first HID takeover, and wireless idle power-off.

## Quick reference

| I want to… | Where to go |
| --- | --- |
| Jump to any view, action, or switch | Press **Ctrl+K** anywhere and type a keyword (e.g. `DualSense`, `HDR`, `VRAM`, `NGX`). |
| Check VRAM headroom before launching | Open **Graphics → Display & Quality** to see the live stacked **VRAM headroom** bar. |
| Resolve a conflicting switch | Watch the flight-check line on **Play** — conflicts expand with a 1-click **Fix** button. |
| Edit in-game `settings.ini` before launch | Open **Graphics → In-game Settings** (or the `⋮` menu beside **Play**). |
| Tune a DualSense controller | Open **Controller** for live battery/Hz, 4 feel presets, BT buffer/gain sliders, and **Test sticks & buttons**. |
| Diagnose stutters after a session | Open **Diagnostics → Sessions & Hitch Coach** for median/1% low FPS and ranked hitch causes. |
| Inspect live logs or export a support ZIP | Open **Diagnostics → Live Console** or click **Export support ZIP** under **Sessions**. |
| Check overlays, GPU apps, or trim caches | Open **Diagnostics → PC Setup & Shaders**. |
| Manage add-ons, VISE mods, or save backups | Open **Mods & Saves**. |
| Roll back a build or scale the UI | Open **Settings** in the rail footer. |

![Pro Switches view in Causeway 3.0.0 with search, filters and On/Off toggles. Example values.](docs/images/launcher-switches.png)

## Make motion smoother

Start in **Graphics → Display & Quality**. On supported RTX hardware, **Streamline** supports Frame Warp with frame generation, while **NGX** runs generation directly on a dedicated presentation queue. You can switch providers without losing your multiplier; restart the game to apply it.

**Rendered FPS** measures frames the game produced; **reported output** includes generated frames. On RTX 50 cards, **30 × 4** and **40 × 3** both target 120 FPS — watch frame times and 1% lows in **Diagnostics → Sessions** rather than average FPS alone. See [performance notes](docs/performance.md) for testing methodology and limits.

<details>
<summary><strong>Graphics, displays and add-ons</strong></summary>

| Hardware or goal | Starting point |
| --- | --- |
| Lower VRAM (6–8 GB) | Try the **Low** preset, a lower render scale, or **Series S** mode in **Graphics → Display & Quality**. |
| NVIDIA RTX | DLSS Super Resolution or **DLSS-RR** (paired with **Beer RR raw reflections**). Try 2× generation on RTX 40/50, or 3×/4× on RTX 50. |
| AMD or Intel | Start with the Direct3D 12 path and **FSR**. Results on non-NVIDIA cards are less tested. |
| 16∶9 or 16∶10 | Pick native resolution and enable **HDR10 output** if Windows HDR is on. |
| 21∶9 or 32∶9 | Enable **Ultrawide HUD** or install [VI-Ultrawide](https://github.com/outcome/VI-Ultrawide/releases/tag/v0.1.11) from **Mods & Saves**. |
| Sharper textures | Toggle **16× Anisotropic filtering** in **Graphics → Display & Quality**. |

[Optional files](docs/install.md#optional-files) include Streamline, Reflex 2 Frame Warp, SDL3, VISE, NativeSettings, Variable Weather Everywhere, and sixm.

</details>

<details>
<summary><strong>Keyboard, controllers and in-game shortcuts</strong></summary>

| Control | Action |
| --- | --- |
| **F10** or optional **F6** | Open in-game settings. Use arrows + Enter, or d-pad + A. Escape or B goes back. |
| **Backspace** / **X** (Xbox) / **Square** (PS) | Reset an editable in-game row; press again to undo. |
| **F9** | Cycle the in-game performance monitor (compact, monitor, detailed, off). |
| **Shift+F9** / **Ctrl+F9** | Hide/restore F9 panel, or reset live graph and lows after loading. |
| **F8** / **F2** | Toggle first person (`F8`), or release/recapture mouse cursor (`F2`). |
| On foot / Driving / Flying | Standard PC bindings (`WASD`, `Shift` sprint, `Space` jump/handbrake, `R` reload, `C`/`Ctrl` crouch, `G` horn/gear, `I J K L` pitch/roll). |

Xbox controllers and DualSense (USB & Bluetooth) are supported with adaptive triggers, haptics, light bar, touchpad map, and optional gyro aim. Open **Controller** in the launcher to tune DualSense wireless haptics, test sticks/dead zones, or change on-screen button prompts.

</details>

## Play with a friend

Co-op is experimental and managed under **Mods & Saves → Multiplayer**. Both players should run the same game build, layer version, and [FasterMP](https://github.com/traidy2222/FasterMP/releases/tag/p11.201) release. Generate a co-op invite link to share privately with friends; mission progress stays local and your single-player saves stay backed up. See [multiplayer docs](docs/multiplayer.md).

## Before you report a problem

| Symptom | First check |
| --- | --- |
| Black screen on first start | Open **Diagnostics → Live Console** to watch shader progress. First launch after a layer upgrade compiles new shaders once. |
| Settings seem to revert | Check **Graphics → In-game Settings** — explicit `settings.ini` overrides take priority over launcher switches. |
| Stutters or FG stepping down to 1× | Check **Diagnostics → Sessions & Hitch Coach** and **PC Setup → Apps Using GPU Memory** to see if VRAM hit the Windows budget. |
| Crashes at startup | Check **Diagnostics → PC Setup** and the last log in **Live Console**. Windows error `1455` points to a small page file / commit limit. |
| Missing or corrupted files | Use **Settings → Updates & Builds** or re-run the installer (your saves and profiles are preserved). |

[Open an issue](https://github.com/Kam471/Causeway/issues/new/choose) with your Causeway release, layer version, GPU, driver, Windows version, and steps to reproduce. Use **Export support ZIP** in **Diagnostics** and never attach game assets or saves.

## Requirements

| Component | What you need |
| --- | --- |
| Windows | 10 or 11, 64-bit |
| CPU | AVX2 and FMA support (`x86-64-v3`) |
| GPU | Direct3D 12 GPU (NVIDIA RTX is the most tested path) |
| Memory | 32 GB RAM recommended |
| Storage | Your copy of the game plus several GB for caches, logs, and save backups |

Primary test rig: Windows 11, Core i7-14700KF, 32 GB RAM, 16 GB RTX 5070 Ti (`5120×1440` HDR10). See [test notes](docs/performance.md) before comparing numbers across hardware.

## Build and contribute

The [launcher](launcher/README.md) stores your choices in `launcher.json` and writes a temporary `_launcher-run.ps1` from `play\bin\launch.ps1` to launch `play\bin\larp.exe`. Public source excludes title-specific data; read the [asset policy](docs/asset-policy.md) before contributing.

<details>
<summary><strong>Build commands and checks</strong></summary>

Requires the pinned Rust toolchain, Visual Studio MSVC build tools, Windows SDK with `dxc`, Node 22.18+, and Tauri 2 / WebView2 prerequisites.

```powershell
cargo build --release --locked -p larp
cargo xtask policy
cargo clippy --workspace --all-targets --locked
cargo test --workspace --locked

Set-Location launcher
npm ci
npm run test:release
npm run tauri build
```

Builders with private title data can set `LARP_TITLE_DATA` before compiling `larp`. See [launcher/README.md](launcher/README.md#build) and [release.yml](.github/workflows/release.yml).

</details>

[Contributing](CONTRIBUTING.md) · [Port notes](docs/port-notes.md) · [Switch reference](docs/switches.md) · [Release notes](docs/release-notes.md)

## Credits and license

Causeway builds on [VIctory](https://github.com/Marvisak/VIctory) by Marvisak, larp by cnf and [larpcity](https://github.com/larpcity/larp), GIMZZY, [Darner](https://git.gtahub.st/TrustNo1/Darner), [jaxe](https://git.gtahub.st/MrEikka/jaxe), [VODKA](https://github.com/skuza-oss/vodka), [DILIH](https://github.com/RicerBoy/DropItLikeItsHot), [clancy-larp](https://github.com/ka1qux/clancy-larp), [LarpRTX](https://github.com/cixxwastaken/larp-rtx), [sixm](https://github.com/traidy2222/FasterMP) and [native-settings](https://git.gtahub.st/rdtg/native-settings). Thanks also to Delusion, OceanDrive, thanos-larp, SomeRandomGame, bandaid, LarpCeption, funk-larp, larp-duelsense, mothercore, tequila, and everyone listed in [CREDITS.md](CREDITS.md).

[GPL-3.0-or-later](LICENSE). GIMZZY material carries [an attribution term under section 7(b)](COPYRIGHT-GIMZZY.txt). [Third-party components](THIRD-PARTY-NOTICES.txt) retain their own licenses.

This community project is independent of the game's developer and publisher, Microsoft, NVIDIA, AMD and Intel.
