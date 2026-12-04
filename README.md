# Causeway

Causeway runs the Xbox Series build of the title natively on Windows, with its
graphics translated to Direct3D 12, tuned for one kind of PC: a recent NVIDIA
card, a 32:9 monitor, ray tracing on, DLSS frame generation, and a DualSense.

It is a merge fork. It takes [SandBar](https://github.com/SandBar-developer/VIctory-SandBar)'s
memory model, [Darner](https://git.gtahub.st/trustno1/Darner)'s fixes and
PlayStation pad support, and jaxe's shader-translation fixes, and keeps each
one behind a switch, so any of them can be turned off on its own.

> **No game files, code or assets are included.** You need your own legally
> obtained copy of the title. Not affiliated with or endorsed by the title's
> developer or publisher, nor by NVIDIA. See
> [docs/asset-policy.md](docs/asset-policy.md).

## What it adds

- **32:9 at full width.** `Play-Wide.cmd` starts the Series X profile at
  5120x1440 with DLSS and frame generation 2x, and turns Windows HDR off for the
  session (it is put back when the game closes).
- **Ray tracing on by default**, with SandBar's ray tracing fixes pinned on and
  the big ray tracing shaders set aside while they build, so there are no 2-5 s
  freezes the first time they appear. `-Extra VICTORY_HW_RT=0` turns it off.
- **DualSense**: adaptive triggers, light bar, PlayStation button prompts and
  cursor, from Darner. Xbox pads and keyboard and mouse play as before.
- **No crash while loading on 32 GB PCs.** SandBar's automatic RAM keeping is
  off in the launcher: with it on, 3 of 4 starts lost the graphics card about a
  minute in; with it off, 3 of 3 loaded.
- **Darner's and jaxe's fixes**: freeze reports, log flushing at exit, a
  low-memory warning, crash reports, and many translator and library fixes.
  Each is listed with its switch and default in
  [docs/rig-launcher.md](docs/rig-launcher.md).

## Requirements

- Windows 11 24H2 or newer, a GeForce RTX 30 series or newer card, and
  **resizable BAR on** (BIOS: UEFI boot with CSM off, Above 4G Decoding and
  Re-Size BAR Support on; the NVIDIA Control Panel's System Information must
  say Resizable BAR: Yes). Without it the game still runs, a little slower, and
  says so at start. Details: [docs/memory.md](docs/memory.md).
- A CPU with AVX2, 32 GB of RAM, an SSD, a recent NVIDIA driver.
- Ray tracing at 5120x1440 wants a 16 GB card. The Series X profile without
  ray tracing fills a 10 GB card; on 8 GB, use Series S.
- Frame generation: DLSS on RTX 40 and 50, FSR 3 (2x) on RTX 20 and 30
  ([docs/dlss.md](docs/dlss.md#frame-generation-what-your-card-supports)).

## Quick start

1. Build it (below) or copy `victory.exe` next to `game_scarlett_master.exe` in
   **your own dump** of the title's Xbox Series build v1.0.2.1, with the
   `Play-*.cmd` files and the `scripts` folder.
2. Double-click **`Play-Wide.cmd`** (32:9), or `Play-MyRig.cmd`, which checks
   the PC and picks settings for any monitor
   ([docs/rig-launcher.md](docs/rig-launcher.md)). `Play-Wide-Safe.cmd` starts
   with the newest speed switches off, for when something breaks.
3. The first start downloads NVIDIA's DLSS files (about 70 MB) and builds every
   shader before the first frame. This takes a while, once per version.
4. In the game: **F1** for settings, **F3** for the stats panel
   ([docs/settings.md](docs/settings.md)).
5. To turn one part off, add a line such as `VICTORY_HW_RT=0` to
   `%LOCALAPPDATA%\victory\victory-settings.txt`, or pass it to the launcher
   with `-Extra`.

## Results

Measured on one PC: RTX 5070 Ti 16 GB, Core i7-14700KF, 32 GB RAM, 5120x1440,
Series X profile, ray tracing on, DLSS Performance, a drive through the city.

| Build | Rendered fps (before frame generation) | Loads without a crash |
|---|---|---|
| Causeway, 2026-12-04 | 23.5-23.8 | 3 of 3 |

The card is the limit here: about 35 ms a frame, most of it spent on the
number of draws in the scene. The 30 fps cap with frame generation is on
purpose, to leave the card headroom. Numbers from other forks or other PCs are
not measurements of this one.

## Known issues

- Rendered frame rate is just under 25 fps in busy streets with ray tracing on,
  so frame generation can make stutters show. Work on the card's cost per draw
  is ongoing.
- Reflections on glass are better with ray tracing on, but still soft.
- `victory.exe` is not signed, so Windows and some antivirus programs warn. An
  emulation layer loads and patches another program's code, which looks
  suspicious to them. Build it yourself if in doubt.
- More in [docs/troubleshooting.md](docs/troubleshooting.md#known-problems).

## Building from source

Needs [Rust](https://rustup.rs) and the Visual Studio Build Tools with
"Desktop development with C++".

```powershell
cargo build --release --locked -p victory
.\target\release\victory.exe play 'D:\Games\MyDump\game_scarlett_master.exe'
```

The program and its switches keep the `victory` / `VICTORY_` names, so
settings and docs from VIctory, SandBar and Darner still apply.

## Docs

- [docs/rig-launcher.md](docs/rig-launcher.md): `Play-Wide.cmd`, `Play-MyRig.cmd`, and every switch this fork sets, with where it came from and what was measured.
- [docs/settings.md](docs/settings.md): the F1 menu, controls, pads.
- [docs/memory.md](docs/memory.md): SandBar's memory model.
- [docs/dlss.md](docs/dlss.md): DLSS and frame generation.
- [docs/troubleshooting.md](docs/troubleshooting.md): common errors.
- [docs/launcher.md](docs/launcher.md): building, the first start, data folders, Steam.
- [docs/architecture.md](docs/architecture.md): how the layer is put together.
- [docs/bug-journal.md](docs/bug-journal.md) and [docs/findings.md](docs/findings.md): dated notes from earlier runs (findings.md is another PC).

## Credits

Causeway is other people's work put together, with the history kept.

- **[SandBar](https://github.com/SandBar-developer/VIctory-SandBar)** by
  SandBar-developer: the base of this tree, the resizable BAR memory model and
  ray tracing fixes.
- **[Darner](https://git.gtahub.st/trustno1/Darner)** by trustno1 and its
  contributors: crash and freeze fixes, DualSense and PlayStation support, and
  pull requests ported here. Each commit names the Darner commit or pull request
  it came from.
- **jaxe** by eikkapine: shader-translation fixes and the motion blur finding.
- **[VIctory](https://github.com/Marvisak/VIctory)** by Marvisak and its
  contributors: the loader, the runtime services, the Direct3D 12 back end and
  the shader recompiler.
- The NVIDIA fork, foxhound and the other forks SandBar's history names.
- NVIDIA Streamline, DLSS and Reflex are NVIDIA's; they are loaded at run time
  from a folder you supply.
- Much of this fork's merging, porting and testing was done with
  [Claude Code](https://claude.com/claude-code).

## License

GPL-3.0-or-later, as VIctory, SandBar and Darner. See [LICENSE](LICENSE); the
one file that is not covered is named in [docs/asset-policy.md](docs/asset-policy.md).
NVIDIA's, AMD's and Microsoft's files are downloaded at run time from their own
sources, under their own licences, and are not part of this repository.
