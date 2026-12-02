# Handoff: keep iterating on the rig build

This is the brief for an AI agent taking over on the player's own Windows PC. Read all of it before doing
anything. Written 2026-12-02 at the end of a cloud session that could build but never run the game.

## The goal

The best VIctory build for one PC: Intel Core i7-14700KF, GeForce RTX 5070 Ti 16 GB, 32 GB of RAM, on a wide
monitor (the player asked for 32:9 full screen; the launcher's `-Check` prints the real size on its Display line).
"Best" means: higher and steadier fps, no crashes in long sessions, a correct picture. VIctory runs the Xbox Series
build of the game (v1.0.2.1) on Windows; this fork is VIctory-SandBar 0.3.0 plus the changes below.

You can do what the cloud session could not: run the game, read real logs, and measure. Every change so far is
taken from another fork's measurement on other hardware. Measuring them here is the first job.

## Where things are

- Repo: `https://github.com/Kam471/VIctory-SandBar-rig` (private, the player's), branch `main`. Push here only.
- Upstream: `https://github.com/SandBar-developer/VIctory-SandBar`, base commit `e8d65e5a` (0.3.0). Never push,
  comment, open issues or pull requests there or on any other fork without the player asking in their own words.
- Every change is in `docs/rig-launcher.md` with its source, the source's numbers and its off switch. Keep that
  file current: a change without a line there is not done.
- The player's runs: `%LOCALAPPDATA%\victory\logs\victory-sandbar-play-*.log` (newest last) and
  `%LOCALAPPDATA%\victory\rig-runs.csv` (one line per run, written by the launcher).
- The launcher: `Play-MyRig.cmd` / `scripts\play-rig.ps1`. Read its header; `-Check` shows what it would do.

## Build on Windows

The toolchain is pinned (`rust-toolchain.toml`, 1.98.1); it needs Visual Studio Build Tools (MSVC, Windows SDK).
Follow upstream's README for anything else it asks for.

```bash
cargo build --release --locked -p victory
```

`.cargo/config.toml` sets `-C target-cpu=raptorlake` for `x86_64-pc-windows-msvc`: the exe only runs on Intel 12th
gen or newer. Tests: `cargo test --locked -p victory-gpu -p victory-hle` (the cloud session could only type-check
them for Windows, not run them, so run them once and report any failure before trusting the build).
The cloud build cross-compiled with cargo-xwin and needed `CL=/D_ALLOW_COMPILER_AND_STL_VERSION_MISMATCH`; a native
MSVC build should not.

## What is in the build (all on by default, each with an off switch)

| Change | Source | Off with | A/B |
|---|---|---|---|
| Submit thread gets P-core 7 to itself (the title's threads use P-cores 0 to 6) | this fork, `cores.rs` | `-SubmitCore off` | `-Try submit` |
| raptorlake codegen, fat LTO | foxhound's measurement on a 12700KF (22.65 to 23.70 fps) | build without `.cargo/config.toml`'s section | none |
| DLSS FG 3x on an RTX 50 at 120 Hz or more | launcher choice | `-FrameGen 2` | none |
| Title told at most 85 % of its memory limit (it stopped itself 10 to 80 min in) | Darner 55722bd9 | `VICTORY_TITLE_MEMORY=process` | none, stability |
| Landed lists reset on the helper thread | Darner `DARNER_ASYNC_LAND` | `VICTORY_ASYNC_LAND=0` | `-Try land` |
| AES-NI texture digest | mandy #2802 | `VICTORY_DIGEST_AES=0` | none |
| DirectStorage writes skip the guards' lock when nothing is guarded | foxhound `VICTORY_LOCK_TRIM` | `VICTORY_LOCK_TRIM=0` | none |
| Strides table in write-combined memory (GPU time down, maybe some CPU up) | Darner `DARNER_STRIDES_WB` (RTX 5090: 6.9 to 1.0 ms GPU a frame) | `VICTORY_STRIDES_WB=1` | `-Try strides` |
| Grouped resource sizes padded like the native driver | SandBar PR #13 (open upstream) | `VICTORY_GROUP_PAD=0` | none, stability |
| Launcher: `VICTORY_WINDOWS_BAR_MB=4096`, `VICTORY_DUE_INDEX=1` | SandBar's own switches | `-Set NAME=0` | none |
| Full screen keeps a shape: F6 / F1 PICTURE SHAPE / `-Aspect`; Alt+Enter respects it; launcher asks the layer by message | this fork, `lifecycle.rs` | `-Aspect fill` stretches as before | none |
| `-Wide`: the title draws the monitor's shape (5120x1440), EXPERIMENTAL, seam at 74 % seen upstream | SandBar `VICTORY_NATIVE_WIDE` | leave it off | look at it once |

Optional test, off by default: `-Try fills` (`VICTORY_PLACED_FILLS`; watch for flicker or wrong skin).

## How to measure (do this before changing code)

1. `Play-MyRig.cmd -Check` and fix anything it flags (page file, ReBar, GPU scheduling).
2. One A/B at a time: `Play-MyRig.cmd -Try submit` six or more times, a few minutes each, the same stretch of the
   game each time (it alternates the variant itself), then `Play-MyRig.cmd -Compare`. A difference under 3 % median
   fps is noise. Then `-Try land`, then `-Try strides`. Keep the winner of each with `-Set` or `-SubmitCore`.
3. After each run read the summary the launcher prints and the log's `frame times:` lines, and look for
   `0x887A0006`, `0x887a0005`, `0x8007000E`, `Failed to allocate upload buffer`, `device removed`.
4. Baseline to beat: the only public number from this same CPU and GPU (Darner issue #70, Wantedslv's comment,
   Darner v2026.12.01.02, driver 617.42) was 24 to 30 fps rendered, median 25.6, Series X at 1440p, DLSS Balanced,
   FG 2x, with a 30 fps cap; about 0.8 GB of RAM left free at the worst point. The layer is CPU-bound on its `victory-submit`
   thread near 20 to 30 fps; the GPU is mostly idle except at 1440p Series X with heavy scenes.
5. Write what you measured into `docs/rig-launcher.md` next to the change, with the date and the numbers.

## Known problems on this hardware

- "Device hung" `0x887A0006` 15 to 40 minutes in, reported on 14700KF + 5070 Ti in Darner and SandBar issues. Not
  fixed by anything here. Try one NVIDIA driver version up or down; keep the log.
- 32 GB of RAM: the game commits about 48 GB. Shared GPU memory (about half of RAM) runs out first, then
  `0x8007000E`. Page file system-managed or 48 to 64 GB; close browsers and launchers.
- `-Wide` (5120x1440): upstream saw a seam at 74 % of the width and a ghosted half-head past 2560 columns
  ("the title's upscaler and window stay 2560 wide", `apps/victory/src/native_1440p.rs`).

## Backlog, best first (not ported; read the source diff before touching anything)

1. Measure everything above. Revert (switch off in the launcher) anything that loses.
2. Darner page buffers, mode 3: about 3,200 lines, saved 2.7 to 2.9 GB of commit in Darner's runs. On 32 GB that
   matters most. Big and invasive; check it does not fight SandBar's card pools (`VICTORY_CARD_POOLS`).
3. mandy PR #2670: `let_go_apart` plus `VICTORY_SWEEP_AHEAD` (the trim done asynchronously, the sweep ahead of the
   submit thread). Judged plausible, medium risk; unmeasured on SandBar.
4. ReVIctory 59143e23: merges the title's cache-flush submission (a title patch). Measured on AMD only, 27.8 to 29.0
   fps. Try it behind a switch and A/B it here.
5. Title physical pages in sections (ReVIctory PR #3, mandy `LEONIDA_SECTION_MB`). Conflict to check: SandBar's
   in-place landing needs ranges inside one section, and `VICTORY_SOFT_VIEWS=copies` changes the picture.
6. Real 32:9 rendering: with `-Wide`, find why columns past 2560 break. Start from mandy's `docs/ultrawide.md`
   (RVAs of the render-size function 0x1de4030, the Settings viewport 0x58048d4, the 16/9 constant loads) and
   foxhound's 3440x1440 output (`apps/victory/src/run/display.rs`, scene at 0.7 without an upscaler).
7. Left out on purpose, with reasons in `docs/rig-launcher.md`: Darner's graphics-heap twin (fights the card
   pools), mandy's 4 KiB refresh blocks, Darner's present on the sender with FG, foxhound's card steps recorded
   aside. Only revisit with a measurement that says otherwise.

Upstream moves fast. Before porting, check what changed: `git fetch upstream` (SandBar), and Darner
(`https://codeberg.org/TrustNo1-Coder/Darner`), mandy (`ProjectLeonida/mandy`), foxhound
(`readmet3xt-lab/foxhound`), ReVIctory (`ReTerryDavis/ReVIctory`), VIctory-xmem (`lobomfz/VIctory-xmem`).

## Settings only the player can change (checklist, medium confidence)

- NVIDIA Control Panel > System Information: Resizable BAR Yes. If the log says there are no GPU upload heaps, try
  Windows Developer Mode once as a test.
- BIOS: microcode 0x12F (0x12B at least), Intel Default Settings profile, XMP on, Above 4G and Re-Size BAR on.
- Windows 11 24H2 build 26100.2314 or newer; Balanced or High performance power plan; GPU scheduling on.
- NVIDIA: shader cache size Unlimited; Low Latency On, not Ultra; try Threaded Optimization off once and compare.

## Rules

- Subagents only on Sonnet or Haiku. Do not use Opus for subagents; the player pays for it.
- Every port goes behind a switch that restores the old behaviour, with a unit test where the logic is pure.
- Commit to `main` of the player's repo with a message that says what changed and why; push only there.
- Never put the player's name, username or email in a web search, an issue, a request header or any outside
  service.
- Say what is measured and what is not. A number from another fork on other hardware is not a measurement here.
- Talking to the player: lowercase, short, answer first, no em dashes or en dashes anywhere (use a comma, a colon
  or a full stop; arrows as ->), no headings or bold-label lists in chat. Blunt about the work, gentle about them.
  Say when something is the expensive route.
