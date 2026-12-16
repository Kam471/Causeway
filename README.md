<div align="center">

# Causeway

**Run the Xbox Series build of the title natively on Windows, with one installer, one launcher, and no config files to edit.**

[![Latest release](https://img.shields.io/github/v/release/Kam471/Causeway?style=flat-square&label=release)](../../releases/latest)
[![License](https://img.shields.io/github/license/Kam471/Causeway?style=flat-square&label=license)](LICENSE)
![Platform](https://img.shields.io/badge/platform-Windows%2010%20%7C%2011%20x64-475569?style=flat-square)

[Download](../../releases/latest) · [Install guide](docs/install.md) · [Switches](docs/switches.md) · [Report a problem](../../issues/new/choose)

</div>

> [!IMPORTANT]
> **No game files, code, or assets are included.** You need your own legally obtained copy of the title's Xbox Series build, version 1.0.2.1. Causeway is not affiliated with or endorsed by the title's developer or publisher, Microsoft, NVIDIA, AMD, or Intel.

![The Coast Play page with profile, frame cap and runtime downloads (example data)](docs/images/launcher-home.png)

## What’s new in Causeway 2

Press **Ctrl+K** to find a setting, action or page. Star any switch to put it in **Play → Game settings → Favorites**. Open **Session history** to compare two recorded runs, including graphics settings, base FPS and hitches per minute. Your saved profiles and palette carry over. [Read the release notes](docs/release-notes.md).

## What is Causeway?

Causeway is a Direct3D 12 compatibility layer for Windows, paired with a launcher that takes care of the rest.

The **layer** runs the game natively on your PC. The **launcher** installs it, keeps it updated, chooses starting settings that match your hardware, backs up saves, checks your PC setup, and explains failures in plain language. There are no config files to edit and no DLLs to hunt down.

## Quick start

1. Download `Causeway_<version>_x64-setup.exe` from the [latest release](../../releases/latest). SHA-256 checksums are listed in `SHA256SUMS` and in the [install guide](docs/install.md).
2. Run the installer. It installs Causeway for your Windows user under `%LOCALAPPDATA%\Causeway` with no administrator prompt and creates a Start menu shortcut. The setup includes the play scripts, compiled shader replacements and layer, so no separate zip is needed. The installer is unsigned, so Windows SmartScreen may warn about an unknown publisher: choose **More info**, then **Run anyway**.
3. Open Causeway and follow the short introduction. Choose an empty folder for the play files (saves, logs, and shader cache live there), then select the folder containing `game_scarlett_master.exe`.
4. Press **Play**. The first launch builds every shader before the first frame, which can take a few minutes. A compatible shader cache can be reused across layer versions.

Launcher and game layer updates are automatic on every launch. Every download is verified against `SHA256SUMS` and installs without an administrator prompt; the layer and play scripts refresh without touching saves, settings, cache, or `launcher.json`. When a new layer would need its prepared pipelines rebuilt, Causeway does not update it silently: it asks with a Yes / No pop-up and rebuilds only after you choose Yes. Both automatic updates can be switched off in **Updates** to return to manual Download and Restart. If the game is running, updates wait until you close it.

Prefer a portable install? Each release also includes the layer as a zip: unzip it, run `play\configure.cmd` once to point it at your game folder, then start `Causeway.cmd`. Full steps are in the [install guide](docs/install.md).

## Features

- **Coast.** Choose a profile and frame cap on Play. Open Game settings for graphics, controller and co-op controls, or Session history for recent runs. Choose Settings → Appearance to change the palette.
- **Support.** Export a diagnostic zip or review settings before applying them. A full CAUSEWAY1 code replaces shareable choices. Pasted JSON and individual switch lines affect only the listed choices. Use Undo last change to go back.
- **Texture filtering.** Layer v45 adds optional 2x, 4x, 8x and 16x minimum anisotropy under **Play → Game settings → Graphics**. Original keeps the game’s filtering.
- **Plug and play.** The setup carries the play scripts and layer, provisions a new play folder on first use, and refreshes them in place on later updates.
- **Settings that fit your PC.** The launcher reads your graphics card, video memory, CPU, RAM, and monitor, then picks a sensible starting point. Easy and advanced modes are both available.
- **Frame generation and upscaling.** NVIDIA Streamline DLSS-G at 2x, 3x, or 4x (RTX 50 for 3x and 4x) with Reflex, or the layer's own NGX path. Frame Warp smoothing is included.
- **Display support.** 16:9, 16:10, 21:9, and 32:9, including an optional corner HUD layout for 32:9. Ray tracing, DLSS Super Resolution, Ray Reconstruction, FSR fallback, and HDR.
- **Controls.** Xbox controllers and DualSense work out of the box, including adaptive triggers, haptics, light bar, and touchpad map. Keyboard and mouse use a GTA V–style layout and can be remapped.
- **Save safety and recovery.** Saves are copied before every launch with a one-click restore. The launcher shows save details, explains crash exit codes, and keeps previous layer builds and switches one click away.
- **PC setup check.** Checks the NVIDIA shader heap, hardware GPU scheduling, pagefile, overlays, disk space, RAM speed (XMP/EXPO), and driver age, offering a one-click fix where Windows allows one.
- **One-click add-ons.** Optional runtimes and tools install from inside the launcher, pinned to official builds and verified by SHA-256.
- **Updates and news.** A dedicated page with release history, a plain-language layer changelog, and game-file repair.
- **Redacted system logs.** Every launch writes `play\logs\system-<time>.log` with OS, GPU, driver, CPU, RAM, and active launch options. No user names, machine names, paths, or invite codes.

Every change sits behind a `LARP_*` switch that restores the previous behaviour when disabled. The full list with defaults is in [docs/switches.md](docs/switches.md).

![The launcher's switches page, grouped with plain descriptions and switch names](docs/images/launcher-switches.png)

## Compatibility

| Your PC | Starting point |
|---|---|
| Lower-end hardware | Fast ray tracing preset, DLSS Performance, and a frame cap that fits |
| RTX 40 or 50 | DLSS frame generation at 2x or 4x |
| Limited video memory or CPU | Switch the console profile to Series S in the launcher |

| Your screen | Support |
|---|---|
| 16:9 — 1920x1080, 2560x1440, 3840x2160 | Default |
| 16:10 — 2560x1600 and up | Yes |
| 21:9 — 3440x1440, 5120x2160 | Yes |
| 32:9 — 5120x1440, 7680x2160 | Yes, with optional HUD spread to the corners |

NVIDIA RTX cards are the tested path. AMD and Intel cards should run through the Direct3D 12 path with FSR in place of DLSS; reports for either are welcome.

## Optional add-ons

The launcher detects missing runtimes and offers a one-click install. Every download is pinned to an official build and checked against its SHA-256 hash.

| Add-on | Purpose |
|---|---|
| NVIDIA Streamline 2.14.16 | DLSS Super Resolution, Frame Generation, and Reflex |
| NVIDIA Reflex 2 Frame Warp runtime 310.7 | Frame Warp support |
| SDL3 3.4.22 | DualSense controller support |
| Microsoft VC++ 2015–2022 x64 | Required runtime libraries |
| VISE 0.6.2 and NativeSettings 0.2.1 | In-game overlay menus and settings screens |
| VarIable Weather Everywhere 0.1.1 | Optional varied weather and storms (solo play when co-op is off) |
| sixm p11.199 | Experimental multiplayer and co-op |

No proprietary files are bundled: the launcher fetches the official runtimes when you choose to install them.

## Controls

A controller works out of the box. Keyboard and mouse follow the GTA V PC layout: **WASD** to move, mouse to look, **Shift** to sprint, **Space** to jump, **R** to reload, **C** or **Ctrl** to crouch.

| Key | Action |
|---|---|
| **F10** | Open or close the in-game settings menu (arrows, Enter, Escape; or d-pad, A, B on a controller) |
| **F9** | Show or hide the performance panel |
| **F8** | Toggle first person (or **F12** when co-op is on) |
| **F2** | Free the mouse pointer; press again to return it to the game |

Driving: **WASD** to drive, **Space** for the handbrake, **G** for the horn, **Q** for the radio, **H** for the lights.  
Flying: **W** and **S** for throttle, **A** and **D** to yaw, **I J K L** for pitch and roll, **G** for the landing gear.

## Playing with a friend

Co-op is experimental and off by default. Enable **Experimental multiplayer** in the launcher: one player hosts and receives an invite code, and the other pastes it in. There is no server list and there are no accounts.

You share the open world with synchronized players, cars, traffic, radio, time of day, and weather. Missions are not shared yet. Co-op uses the pinned FasterMP p11.199 release (sixm build 194). Hosts and guests must use the same build. Update together before your next session. Disabling the switch restores everything as it was. See [docs/multiplayer.md](docs/multiplayer.md) for setup details.

## Troubleshooting

- Open the launcher's **Console** page, or read `play\logs\play.log` in your play folder.
- Run **PC setup** and **Updates → Repair game files** in the launcher.
- If the problem remains, [open an issue](../../issues/new/choose) with your GPU, driver version, Windows version, Causeway release, and the log.

More help is available in the [install guide](docs/install.md).

## How it works

```mermaid
flowchart LR
    A["Start menu: Causeway"] --> B["launcher<br/>causeway.exe"]
    B -- "your picks, applied to a copy of" --> C["play\bin\launch.ps1"]
    C -- "LARP_* switches" --> D["play\bin\larp.exe<br/>the layer"]
    D -- "runs" --> E["your game folder"]
    D -- "Direct3D 12" --> F["your graphics card"]
    D -. "writes" .-> G["play\logs\play.log"]
    G -. "last-run summary" .-> B
    H["GitHub releases"] -. "updates" .-> B
```

The launcher never edits your daily `launch.ps1`. It writes your choices into a fresh copy on each start, so **back to daily** is always one click away. Layer updates preserve saves, settings, cache, options, and `launcher.json`.

## Requirements

| | Minimum | Tested on |
|---|---|---|
| Windows | Windows 10 or 11, 64-bit | Windows 11 |
| CPU | AVX2 (Intel Haswell, AMD Zen or newer) | Core i7-14700KF |
| Graphics | Direct3D 12 GPU; NVIDIA RTX for DLSS, RTX 40 or 50 for DLSS frame generation | RTX 5070 Ti 16 GB |
| RAM | 32 GB recommended | 32 GB |
| Disk | The game, plus a few GB for the shader cache | |
| Game | Your own Xbox Series build 1.0.2.1 | |

Systems with less than 32 GB of RAM and cards other than NVIDIA RTX have not been tested yet.

## Title data and public builds

The game-specific values the layer needs to hook the title and fix some shaders (addresses, code signatures, shader hashes) are never stored in this repository. Every release states which kind of build it is:

| | Built with title data | Built without it |
|---|---|---|
| Hooks and per-shader fixes that need it | On | Off, with one log line each |
| Everything else | On | On |

### Building

**The layer** requires Rust (the version pinned in `rust-toolchain.toml`), the MSVC build tools, and `dxc` from the Windows SDK:

```powershell
cargo build --release -p larp
# with title data: set $env:LARP_TITLE_DATA to its folder first
```

**The launcher** requires Node 22 and the Tauri 2 prerequisites:

```powershell
cd launcher
npm ci
npm run tauri build
```

Checks: `cargo xtask policy`, `cargo clippy --workspace --all-targets`, `cargo test --workspace`, and `npm test` in `launcher/`. Releases are built by `.github/workflows/release.yml`.

## Documentation

| | |
|---|---|
| [Install guide](docs/install.md) | Installer and zip, folder layout, optional files, getting help |
| [Switches](docs/switches.md) | Every switch, what it does, its default |
| [Multiplayer](docs/multiplayer.md) | Co-op setup, invite codes, sixm details |
| [Asset policy](docs/asset-policy.md) | What may never go in the repository, and how title data works |
| [Launcher](launcher/README.md) | How the launcher finds its folder, building it |
| [Port notes](docs/port-notes.md) | Notes on the bigger ports |
| [Contributing](CONTRIBUTING.md) | Reporting problems and sending changes |

## Credits

Causeway stands on a lot of other people's work: [VIctory](https://github.com/Marvisak/VIctory) by Marvisak, larp by cnf and [larpcity](https://github.com/larpcity/larp), the GIMZZY build, [Darner](https://git.gtahub.st/TrustNo1/Darner) by TrustNo1, [jaxe](https://git.gtahub.st/MrEikka/jaxe) by MrEikka, [VODKA](https://github.com/skuza-oss/vodka) by skuza, [DILIH](https://github.com/RicerBoy/DropItLikeItsHot), [clancy-larp](https://github.com/ka1qux/clancy-larp), [LarpRTX](https://github.com/cixxwastaken/larp-rtx), [sixm](https://github.com/traidy2222/FasterMP), [native-settings](https://git.gtahub.st/rdtg/native-settings), and fixes from Delusion, OceanDrive, thanos-larp, SomeRandomGame, bandaid, LarpCeption, funk-larp, larp-duelsense, and others.

[CREDITS.md](CREDITS.md) lists every project, what came from it, and its licence. If your work is here and the credit is wrong, please open an issue.

## License

GPL-3.0-or-later, like VIctory, larp, and its forks ([LICENSE](LICENSE)). The GIMZZY material carries an attribution term under section 7(b) ([COPYRIGHT-GIMZZY.txt](COPYRIGHT-GIMZZY.txt)). Third-party parts keep their own licences ([THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt)).
