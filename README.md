# Causeway

**Play the Xbox Series build of the title natively on Windows, and tune it from one window.**

Causeway is a Direct3D 12 compatibility layer plus a launcher. The layer runs the game; the
launcher lets you switch every fix, speed-up and comfort on or off, keeps your saves backed up,
and tells you what went wrong when something does. No config files to edit.

![The Causeway launcher's home page: quick settings for console, frame cap, frame generation, frames shown, picture, input and controller](docs/images/launcher-home.png)

> [!IMPORTANT]
> **No game files, code or assets are included.** You need your own legally obtained copy of the
> title's Xbox Series build, version 1.0.2.1. Causeway is not affiliated with or endorsed by the
> title's developer or publisher, Microsoft, NVIDIA, AMD or Intel.

## Quick start

1. **Download** the newest `Causeway-v*.zip` from [Releases](../../releases) and unzip it anywhere
   with a few GB free.
2. **Point it at your game**: run `play\configure.cmd` and paste the folder that holds
   `game_scarlett_master.exe`.
3. **Play**: start `Causeway.cmd` and press play. The first start builds every shader before the
   first frame, so give it a while. That happens once per version.

Optional extras (DLSS, Streamline frame generation, DualSense support) are a file each; the
[install guide](docs/install.md) says which and where.

## What you get

| | |
|---|---|
| **Launcher** | Easy and advanced modes, quick picks, every switch grouped with a plain description, profiles, a diff against the tested setup with one-click "back to daily" |
| **Safety net** | Saves copied before every start with a one-click put back, save details (mission, progress), crash help that names the exit code and the fix |
| **PC setup** | Checks for the NVIDIA shader heap, GPU scheduling, pagefile, overlays and disk space, each with a one-click fix |
| **Frame generation** | NVIDIA Streamline DLSS-G at 2x, 3x or 4x (RTX 50 for 3x and 4x) with Reflex, or the layer's own NGX path |
| **Speed** | A lighter ray tracing preset, DLSS preset K, pipelines warmed off the frame, less CPU work per submission |
| **DualSense** | Adaptive triggers, haptics, light bar, touchpad on the map, button prompts that follow the device you touched last |
| **Keyboard and mouse** | Driving, flying, a walk key, melee on click, the map on the wheel |
| **Fixes** | Weather and seasons move again, rain that rains, no blue streaks along shores, an ultrawide HUD for 32:9, exit game from the pause menu, photo mode |

Every one of these is a switch that puts the old behaviour back when turned off. The full list,
with defaults: [docs/switches.md](docs/switches.md). Where a switch was measured, its line in
`play\bin\launch.ps1` gives the numbers and the card; the rest are marked as not measured.

![The launcher's all switches page: a search box, groups, and each switch with its description and its LARP_ name](docs/images/launcher-switches.png)

## How it fits together

```mermaid
flowchart LR
    A["Causeway.cmd"] --> B["launcher<br/>causeway.exe"]
    B -- "your picks, applied to a copy of" --> C["play\bin\launch.ps1"]
    C -- "LARP_* switches" --> D["play\bin\larp.exe<br/>the layer"]
    D -- "runs" --> E["your game folder"]
    D -- "Direct3D 12" --> F["your graphics card"]
    D -. "writes" .-> G["play\logs\play.log"]
    G -. "last-run summary" .-> B
```

The launcher never changes `launch.ps1` itself: it writes your choices into a fresh copy at each
start, so "back to daily" is always one click away. Saves, settings, logs and the shader cache all
stay inside the Causeway folder.

## Requirements

| | Needs | Tested on |
|---|---|---|
| Windows | 10 or 11, 64-bit | 11 |
| CPU | AVX2 (Intel Haswell, AMD Zen or newer) | Core i7-14700KF |
| Graphics | A Direct3D 12 card; NVIDIA RTX for DLSS, RTX 40 or 50 for DLSS frame generation | RTX 5070 Ti 16 GB |
| RAM | 32 GB recommended (less is untested) | 32 GB |
| Game | Your own Xbox Series build 1.0.2.1 | |

## The download and your own build

The game-specific values the layer needs to hook the title and fix some of its shaders (addresses,
code signatures, shader hashes) are never stored in this repository. Each release says how it was
built:

| | Built with the title data | Built without it |
|---|---|---|
| Hooks and per-shader fixes that need it | on | off, with one log line each |
| Everything else | on | on |

Building it yourself: see below and [docs/asset-policy.md](docs/asset-policy.md).

## Building

**The layer** needs Rust (the version pinned in `rust-toolchain.toml`), the MSVC build tools and
`dxc` from the Windows SDK:

```powershell
cargo build --release -p larp
# with the title data: set LARP_TITLE_DATA to its folder first
```

**The launcher** needs Node 22 and the Tauri 2 prerequisites:

```powershell
cd launcher
npm ci
npm run tauri build -- --no-bundle
```

**The release zip** is built by GitHub Actions (`.github/workflows/release.yml`) when the
version in `launcher/package.json` changes on `main`, or when a `v*` tag is pushed. Checks: `cargo xtask policy`, `cargo clippy --workspace --all-targets`,
`cargo test --workspace`, and `npm test` in `launcher/`.

## Docs

| | |
|---|---|
| [Install guide](docs/install.md) | Folder layout, first start, optional files, getting help |
| [Switches](docs/switches.md) | Every switch, what it does, its default |
| [Asset policy](docs/asset-policy.md) | What may never go in the repository, and how the title data works |
| [Launcher](launcher/README.md) | How the launcher finds its folder, building it |
| [Port notes](docs/port-notes.md) | Notes on the bigger ports |
| [Contributing](CONTRIBUTING.md) | Reporting problems and sending changes |

## Credits

Causeway stands on a lot of other people's work: [VIctory](https://github.com/Marvisak/VIctory)
by Marvisak, larp by cnf and larpcity, the GIMZZY build, Darner by TrustNo1, VODKA by skuza, and
fixes from DILIH, Delusion, OceanDrive, thanos-larp, SomeRandomGame, bandaid, LarpCeption and
others. [CREDITS.md](CREDITS.md) lists every project, what came from it, and its licence.

## License

GPL-3.0-or-later, like VIctory, larp and its forks ([LICENSE](LICENSE)). The GIMZZY material
carries an attribution term under section 7(b) ([COPYRIGHT-GIMZZY.txt](COPYRIGHT-GIMZZY.txt)).
Third-party parts keep their own licences ([THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt)).
