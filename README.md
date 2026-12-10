# Causeway

Causeway runs the Xbox Series build of the title natively on Windows, through Direct3D 12, with a
launcher that lets you turn every fix and speed-up on or off without editing files.

It is a fork of larp (the GIMZZY build), which is a fork of
[VIctory](https://github.com/Marvisak/VIctory), with fixes and features ported from many other
forks. Each one sits behind its own switch. Who made what: [CREDITS.md](CREDITS.md).

> **No game files, code or assets are included.** You need your own legally obtained copy of the
> title. Not affiliated with or endorsed by the title's developer or publisher, Microsoft, NVIDIA,
> AMD or Intel. See [docs/asset-policy.md](docs/asset-policy.md).

## Download

Get the newest zip from [Releases](../../releases), unzip it anywhere, and follow
[docs/install.md](docs/install.md). In short: name your game folder with
`play\configure.cmd`, then start `Causeway.cmd`.

## What it adds

- **A launcher** with easy and advanced modes: quick picks (Series S or X, frame cap, frame
  generation, speed or looks), every switch grouped with a plain description, profiles, save
  backups before each start with a one-click put back, save details, a live log with search,
  crash help, PC setup checks with one-click fixes, themes, and controller navigation.
- **Frame generation through NVIDIA Streamline** (2x, 3x, 4x on RTX 50), with Reflex.
- **Speed**: a faster ray tracing preset, DLSS preset K, mesh pipeline warm-up, CPU-side
  submission and copy work cut down. Where a switch was measured, its line in
  `play\bin\launch.ps1` gives the numbers and the card; the rest are not measured.
- **DualSense**: adaptive triggers, haptics, light bar, touchpad on the map, live button prompts
  that follow the device you used last.
- **Keyboard and mouse**: driving, flight, walk key, melee, map with the wheel.
- **Fixes**: weather and seasons move again, rain that rains, no blue streaks on shore lines,
  ultrawide HUD for 32:9, exit game from the pause menu, photo mode.

## Requirements

- Windows 10 or 11, 64-bit, a CPU with AVX2 (Intel Haswell or AMD Zen and newer).
- A recent NVIDIA card for DLSS and frame generation (RTX 40 or 50 for frame generation through
  DLSS); other cards run with FSR or without upscaling.
- 32 GB of RAM is what it was tested with.
- Your own copy of the title's Xbox Series build, version 1.0.2.1.

## Building

The layer:

```powershell
cargo build --release -p larp
```

Needs Rust (pinned in `rust-toolchain.toml`), the MSVC build tools and `dxc` (from the Windows
SDK). The title data is not in the repository: without `LARP_TITLE_DATA` set, the layer builds
with neutral values and the hooks and shader fixes that need the data stay off
([docs/asset-policy.md](docs/asset-policy.md)).

The launcher: see [launcher/README.md](launcher/README.md).

The release zip is built by `.github/workflows/release.yml` when a `v*` tag is pushed.

## Docs

- [docs/install.md](docs/install.md): installing and first start.
- [docs/switches.md](docs/switches.md): every switch, what it does, its default.
- [docs/asset-policy.md](docs/asset-policy.md): what may never go in the repository, and the title data.
- [docs/port-notes.md](docs/port-notes.md): notes on the bigger ports.
- [CHANGES.txt](CHANGES.txt): the GIMZZY build's changes.

## License

GPL-3.0-or-later, as VIctory, larp and its forks. See [LICENSE](LICENSE). The GIMZZY material
carries an attribution term under section 7(b) ([COPYRIGHT-GIMZZY.txt](COPYRIGHT-GIMZZY.txt)).
Third-party parts keep their own licences ([THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt)).
