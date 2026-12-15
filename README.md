# Causeway

**Play the Xbox Series build of the title natively on Windows, with one installer and one window
for every setting.**

Causeway is a Direct3D 12 compatibility layer plus a launcher. The layer runs the game; the
launcher installs it, keeps it up to date, picks settings for your PC, backs up your saves and
tells you what went wrong when something does. No config files to edit.

![The Causeway launcher's home page: quick settings for console, frame cap, frame generation, frames shown, picture, input and controller](docs/images/launcher-home.png)

> [!IMPORTANT]
> **No game files, code or assets are included.** You need your own legally obtained copy of the
> title's Xbox Series build, version 1.0.2.1. Causeway is not affiliated with or endorsed by the
> title's developer or publisher, Microsoft, NVIDIA, AMD or Intel.

## Install

1. **Download** `Causeway_<version>_x64-setup.exe` from the newest [release](../../releases/latest).
2. **Run it.** It installs to `C:\Program Files\Causeway` and adds a Start menu shortcut. The installer includes the play scripts and the layer, so no separate zip is needed: on first use the launcher copies them into your play folder (pick any new empty folder) without touching saves or settings.
   Windows may warn that the publisher is unknown (the installer is not code-signed): choose
   *More info*, then *Run anyway*.
3. **Open Causeway** and follow the intro: pick a folder for the play files (saves, logs and the
   shader cache live there) and point it at the folder that holds `game_scarlett_master.exe`.
4. **Press Play.** The first start builds every shader before the first frame, so give it a few
   minutes. That happens once per version.

The launcher updates itself from this page's releases and checks every download against the
release's `SHA256SUMS`. Prefer no installer? Each release also has the game build as a zip; see
the [install guide](docs/install.md).

Optional extras (DLSS, Streamline frame generation, DualSense support) are a file each; the
[install guide](docs/install.md) says which and where.

## Any PC, any screen

You don't need a big rig or an ultrawide. The launcher reads your card, video memory, CPU, RAM
and monitor, and starts you on settings that fit. You can change any of them afterwards.

| Your PC | Where it starts you |
|---|---|
| **Lower end** | The fast ray tracing preset and DLSS on performance, with a frame cap that fits |
| **RTX 40 or 50** | DLSS frame generation at 2x or 4x on top |
| **Short on video memory or CPU** | Switch the console profile to Series S in the launcher for a lighter load |

| Your screen | Supported |
|---|---|
| 16:9 (1920x1080, 2560x1440, 3840x2160) | Yes, the default |
| 16:10 (2560x1600 and up) | Yes |
| 21:9 (3440x1440, 5120x2160) | Yes |
| 32:9 (5120x1440, 7680x2160) | Yes, with an optional HUD spread to the corners |

Only NVIDIA RTX cards have been tested so far. AMD and Intel cards should run through the
Direct3D 12 path with FSR in place of DLSS; reports either way are welcome.

## What you get

| | |
|---|---|
| **Launcher** | One installer, auto updates, settings picked for your PC, easy and advanced modes, profiles, a one-click "back to daily" |
| **Safety net** | Saves copied before every start with a one-click put back, save details (mission, progress), crash help that names the exit code and the fix |
| **PC setup** | Checks for the NVIDIA shader heap, GPU scheduling, pagefile, overlays, disk space, memory speed (XMP/EXPO) and old AMD/Intel drivers, each with a one-click fix where Windows allows one |
| **System log** | Every launch writes a redacted `play\logs\system-<time>.log`: OS build, GPU and driver, CPU, RAM and the effective launch options. No user name, machine name, paths or codes |
| **Frame generation** | NVIDIA Streamline DLSS-G at 2x, 3x or 4x (RTX 50 for 3x and 4x) with Reflex, or the layer's own NGX path |
| **Speed** | A lighter ray tracing preset, DLSS preset K, pipelines warmed off the frame, less CPU work per submission |
| **DualSense** | Adaptive triggers, haptics, light bar, touchpad on the map, button prompts that follow the device you touched last |
| **Keyboard and mouse** | A GTA V PC style layout, driving and flying keys, a walk key, melee on click, the map on the wheel |
| **Fixes** | Weather and seasons move again, rain that rains, no blue streaks along shores, an ultrawide HUD for 32:9, exit game from the pause menu, photo mode |
| **Co-op (experimental)** | Play the open world with a friend, off unless you turn it on ([below](#playing-with-a-friend)) |

Every one of these is a switch that puts the old behaviour back when turned off. The full list,
with defaults: [docs/switches.md](docs/switches.md).

![The launcher's all switches page: a search box, groups, and each switch with its description and its LARP_ name](docs/images/launcher-switches.png)

## Controls

A controller works out of the box (Xbox pads and DualSense). Keyboard and mouse follow the GTA V
PC layout: WASD to move, mouse to look, Shift to sprint, Space to jump, R to reload, C or Ctrl
to crouch.

| Key | What it does |
|---|---|
| **F10** | The settings menu over the game (arrows, Enter and Escape, or the pad's d-pad, A and B) |
| **F9** | Show or hide the performance panel |
| **F8** | First person on or off (**F12** when co-op is on) |
| **F2** | Free the mouse pointer, press again to give it back to the game |

At the wheel: WASD drives, Space is the handbrake, G the horn, Q the radio, H the lights. In the
pilot's seat: W and S throttle, A and D yaw, I J K L pitch and roll, G the landing gear.

## Playing with a friend

Co-op is **experimental and off by default**. Turn on *Experimental multiplayer* in the launcher:
one of you hosts and gets an invite code, the other pastes it in. No server list, no accounts.
You share the open world with synced cars, traffic, radio, time of day and weather; missions are
not shared yet. It is built on [sixm](https://github.com/traidy2222/sixm). Turning the switch off
puts everything back as it was.

## Problems?

Open the launcher's console page, or `play\logs\play.log` in your play folder. Before asking for
help, check the [install guide](docs/install.md), then [open an issue](../../issues/new/choose)
with your GPU, driver, Windows version, the release and the log.

## How it fits together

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

The launcher never changes `launch.ps1` itself: it writes your choices into a fresh copy at each
start, so "back to daily" is always one click away.

## Requirements

| | Minimum | Tested on |
|---|---|---|
| Windows | 10 or 11, 64-bit | 11 |
| CPU | AVX2 (Intel Haswell, AMD Zen or newer) | Core i7-14700KF |
| Graphics | A Direct3D 12 card; NVIDIA RTX for DLSS, RTX 40 or 50 for DLSS frame generation | RTX 5070 Ti 16 GB |
| RAM | 32 GB recommended | 32 GB |
| Disk | The game, plus a few GB for the shader cache | |
| Game | Your own Xbox Series build 1.0.2.1 | |

Below 32 GB of RAM and on cards other than NVIDIA RTX has not been tested yet.

## The download and your own build

The game-specific values the layer needs to hook the title and fix some of its shaders (addresses,
code signatures, shader hashes) are never stored in this repository. Each release says how it was
built:

| | Built with the title data | Built without it |
|---|---|---|
| Hooks and per-shader fixes that need it | on | off, with one log line each |
| Everything else | on | on |

### Building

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
npm run tauri build
```

Checks: `cargo xtask policy`, `cargo clippy --workspace --all-targets`, `cargo test --workspace`,
and `npm test` in `launcher/`. Releases are built by `.github/workflows/release.yml`.

## Docs

| | |
|---|---|
| [Install guide](docs/install.md) | Installer and zip, folder layout, optional files, getting help |
| [Switches](docs/switches.md) | Every switch, what it does, its default |
| [Asset policy](docs/asset-policy.md) | What may never go in the repository, and how the title data works |
| [Launcher](launcher/README.md) | How the launcher finds its folder, building it |
| [Port notes](docs/port-notes.md) | Notes on the bigger ports |
| [Contributing](CONTRIBUTING.md) | Reporting problems and sending changes |

## Credits

Causeway stands on a lot of other people's work: [VIctory](https://github.com/Marvisak/VIctory)
by Marvisak, larp by cnf and [larpcity](https://github.com/larpcity/larp), the GIMZZY build,
[Darner](https://git.gtahub.st/TrustNo1/Darner) by TrustNo1, [jaxe](https://git.gtahub.st/MrEikka/jaxe)
by MrEikka, [VODKA](https://github.com/skuza-oss/vodka) by skuza,
[DILIH](https://github.com/RicerBoy/DropItLikeItsHot), [clancy-larp](https://github.com/ka1qux/clancy-larp),
[LarpRTX](https://github.com/cixxwastaken/larp-rtx), [sixm](https://github.com/traidy2222/sixm),
[native-settings](https://git.gtahub.st/rdtg/native-settings), and fixes from Delusion, OceanDrive,
thanos-larp, SomeRandomGame, bandaid, LarpCeption, funk-larp, larp-duelsense and others.
[CREDITS.md](CREDITS.md) lists every project, what came from it, and its licence. If your work is
here and the credit is wrong, open an issue.

## License

GPL-3.0-or-later, like VIctory, larp and its forks ([LICENSE](LICENSE)). The GIMZZY material
carries an attribution term under section 7(b) ([COPYRIGHT-GIMZZY.txt](COPYRIGHT-GIMZZY.txt)).
Third-party parts keep their own licences ([THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt)).
