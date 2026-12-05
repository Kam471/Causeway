# Handoff: the rig's CNF (larp) build, 2026-12-05

Paste this to the next AI session that works on the owner's GTA VI rig. Paths use `%USERPROFILE%`.

## What the owner plays

- **CNF (larp)** is the main build since 2026-12-05: cnf's GPL-3.0 fork of VIctory, in this repo's `larp/` folder.
  Causeway's own tree (repo root: `crates/`, `apps/victory`) is the fallback and is no longer developed.
- Installed package: `%USERPROFILE%\Downloads\larp` (`bin\larp.exe`, `bin\launch-wide.ps1`, `cache\`, `data\`, `logs\`).
  Started by `%USERPROFILE%\Downloads\GTA6-Xbox\Play-CNF.cmd`. Older exes sit beside it as `bin\larp-before-*.exe`;
  to roll back, copy one over `larp.exe`.
- Settings: `data\7952987A\settings.ini` (DLSS performance, Reflex on, full textures, frame gen 2x set in the menu).
  Output 5120x1440 (32:9) via `LARP_NATIVE_SIZE`. The NVIDIA profile gives `larp.exe` and `game_scarlett_master.exe`
  a 1 GB shader heap (0x001ABC0F = 0x40000000), in the profile "Darner (shader heap)".

## Source and build

- Clone: `%USERPROFILE%\victory-rig\src-up1` (remote `Kam471/Causeway`). Build worktree used for the installed exe:
  `%USERPROFILE%\victory-rig\larp-int` (branch `rig/interim`, pushed to `main`).
- Build: in `larp/`, with the Vulkan SDK's `Bin` on PATH: `cargo build --release -p larp`, then copy
  `target/release/larp.exe` (or your `CARGO_TARGET_DIR`) over the installed one, keeping a backup.
- **Local-only files**: about 54 files holding title shader hashes, title addresses and hook offsets (for example
  `crates/larp-game/src/hooks.rs`, `apps/larp/src/hooks.rs`, `crates/larp-shader/src/emit/by_hash/*`, `lower.rs`),
  plus `shaders/replace/`, the d3d12ma `.cpp/.h`, `NIS_Scaler.h`, `bcpack-tables.bin`, `ds-trigger-hook.txt`.
  They are gitignored and exist only on the PC (`git ls-files --others --ignored` in `larp/`). A fresh worktree
  needs them copied in before it builds. Never commit them.

## What CNF has from the rig (each behind a `LARP_*` switch; `larp/RIG.md` lists them all)

- 32:9 output; DualSense through SDL3: adaptive triggers (title hook), touchpad as View, light bar following the
  title, player LED, battery, weapon trigger payload, triggers and motors released on exit or crash.
- PlayStation button prompts (`LARP_PROMPTS=auto`, ported from Causeway's icon-movie redraw).
- Audio: the DSP's mono convolutions (phone calls, radio, TVs, reverb), XMA refill and ring-wrap fixes.
- Crash fixes and logging: cbuffer row clamp, no sampler in view heaps, RT input rules, pipeline panic guard,
  low-commit / page-file notice, card wait watch, input vtable padding, F6 bug-report zip.
- Menu (F1 or F10; L3+R3 only with `LARP_MENU_STICKS=1`): Darner-style keys, preload shaders, DLSS model, DLAA,
  texture LOD bias, frame cap options, reset to defaults.
- Memory: `LARP_ALIAS_SHARE=1` and `--card-budget 13824` are on in the launcher; `LARP_CARD_RESERVE_MB` is 0
  (a 4 GB reserve made the freezes worse).

The owner confirmed the afternoon ports work in play (calls, radio, prompts, triggers, menu).

## Log review of the 15:56 session (all ports confirmed working by the owner)

20 min, no crash, 29-30 rendered fps (~60 with frame gen), card memory peak 14.0 GB total, 13 in-world frames
of 0.5 s or more (2 over 3 s) with no cause in the log. Full report: `victory-rig\ds\log-review-report.md`.
`texture_lod_bias = auto-soft` was set in the owner's settings.ini afterwards. Next work, best first:

1. Log each frame over 250 ms with its state (draws, pipelines being made, card use vs target, streaming), and
   put the card account (`hostmem::line`) and the alias pool's saving at info level. Low risk; do it first.
2. The swap chain is 7680x2160 for a 5120x1440 display (`crates/larp-gpu/src/host.rs` present): size it to the
   display. Medium risk, needs a screenshot check.
3. Frame time tracks draw count (r 0.61, 23 ms at <4k draws vs 41 ms at 16-20k): one run with
   `LARP_CARD_TIMES=1`, then look at per-draw cost in `list.rs`/`draw.rs`.
4. `LARP_RT_POSITIONS_MB` below 512 may free ~400 MB (visual check).
5. Two buffer views left null (`descriptor/host.rs`), view heap cut at 606,782 of 1,245,184 slots.
Not worth it: lower resolution, more memory reserve, more pipeline preloading.

## Open items

1. **Move CNF to the repo root.** Owner asked for Causeway to be larp-based: tag the current tree
   `victory-archive`, merge or close PRs 4 and 5 (Causeway-tree ports, off by default), move `larp/*` to the root,
   drop the victory tree from `main`, update README/AGENTS and the local-only file locations. Not done yet.
2. **Freezes**: with frame gen on, card memory reaches ~14 of 16 GB and 0.5 to 0.8 s freezes appear. Next: one
   diagnostics run (`--profile diag --features diagnostics`, `LARP_LOG=larp_gpu=debug`, F9 panel) to see which pool
   grows; check whether alias share and the lower card budget helped (compare `logs\play-*.log`).
3. **Keyboard/mouse rebinding** from Darner's menu was not ported (needs a new input layer).
4. **Storage**: C: is low (~35 GB free). A DeepSeek job writes `victory-rig\ds\storage-report.md` (SAFE vs ASK).
   Delete ASK items only with the owner's OK.
5. Reports from today's analyses are in `%USERPROFILE%\victory-rig\ds\*-report.md` (vram plan, dialogue,
   dualsense audit, ps glyphs, ports).

## House rules

- Push only to `Kam471/Causeway` `main`, fast-forward, never force. Nothing posted anywhere else unless the owner asks.
- No game data, keys, decryption; shader/pipeline hashes and title addresses never leave the PC.
- Every port behind a switch whose off value restores the old behaviour, a unit test where the logic is pure,
  and a line in `larp/RIG.md` (or `docs/rig-launcher.md`). Credit Darner, jaxe, cnf (GPL-3.0).
- Never build or run heavy jobs while the owner is in the game (`larp.exe` running). Keep C: above 40 GB.
- Never restore saves by hand; never delete or mirror in the saves folder without a fresh copy.
- Helper models: DeepSeek 4.1 Flash (or free Hy4/MiMo flash) only, never v4-pro.
- Say what is measured and what is not; one run is not evidence.
- Talk to the owner in lowercase, short, answer first.
