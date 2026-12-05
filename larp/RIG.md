# larp on this rig

## What larp is

larp is cnf's fork of [VIctory](https://github.com/Marvisak/VIctory), licensed
GPL-3.0-or-later. This folder is larp at commit `1c2a608` as received, plus our
32:9 port. Credits: VIctory by Marvisak and its contributors is the base.
[XCL](https://github.com/ivall/xcl) (GPL-2.0-only) was used only as a reference;
none of its code is copied. See `README.md` and `LICENSE`.

## What we changed

- **32:9 wide output**, ported from the wide part of Causeway's
  `apps/victory/src/native_1440p.rs`. `LARP_NATIVE_SIZE=WxH` (for example
  `5120x1440`) or `LARP_NATIVE_WIDE=1` (the main monitor's shape) patches the
  retail 1.0.2.1 image for a wide SDR output. Each patched field is checked
  against its stock bytes first; any other build is refused and runs unpatched.
  Code: `apps/larp/src/native_wide.rs` (local only, see below), `apps/larp/src/run.rs`,
  `crates/larp-gpu/src/{dlss,dxgi,host}.rs`.
- **`package/launch-wide.ps1`**: the package launcher with
  `LARP_NATIVE_SIZE=5120x1440`, `LARP_LOG` set to debug for `gameinput`, and a
  copy of each run's `logs\play.log` kept as `play-<time>.log`.
- **DualSense**: `SDL3.dll` must sit in the package's `bin\` beside `larp.exe`.

## Fixes taken from Causeway / Darner (GPL-3.0)

Each has a switch that puts larp's old behaviour back. None is measured on this PC.

- `LARP_CBUF_ROW_CLAMP` (on; `0`: off): a `cbufferLoadLegacy` row past 4095
  (past D3D12's 64 KiB) reads 0 instead of indexing past the view, which
  removes the device on NVIDIA (0x887A0005). Darner 0f5138d via Causeway.
  Translator change: it is in `larp_shader::SWITCHES`, and the first start
  after this build translates every shader again. Code: `larp-shader`
  `emit/mod.rs` and `emit/lower.rs` (local only).
- `LARP_NO_SAMPLER_IN_VIEWS` (on; `0`: off): a sampler's record found in a slot
  of a heap of views is made a null view, not passed to `CreateSampler`
  (D3D12 allows that only in sampler heaps; on AMD it crashed the driver's
  descriptor copy). Causeway af455ee6 (from ReVIctory c8e29fa7).
  Code: `larp-gpu` `descriptor/host.rs`, `descriptor/stage.rs`.
- `LARP_CARD_WAIT_WATCH` (off; `1`: on): logging only. In normal builds a wait
  on the card (the relay, a submission waited for at once, a host submission)
  past 10 s is logged once, a removed device found while it waits is logged
  once with its reason, and a late end with its length. Tells a busy card from
  a lost device from a deadlock of ours. Causeway pull request 5
  (`VICTORY_CARD_WAIT_WATCH`). Code: `larp-gpu` `cardwait.rs`, `host.rs`.
- `LARP_RT_SANE_INPUTS` (on; `0`: off): larp's ray-tracing decode passes write
  a triangle with a corner at or past its geometry's vertex count as 0 0 0, and
  a quantised position not finite or past 1e10 as NaN (both inactive, kept in
  place). Inputs built from in place are not touched. Rules of Causeway's
  `hwrt.rs` `SANITIZE_HLSL` (idea from VIctory-NativeRT). Code: `larp-gpu` `rt.rs`.
- `LARP_PIPELINE_PANIC_GUARD` (on; `0`: off): a panic while a host pipeline is
  made is caught and the pipeline counts as not made, so its waiters wake and
  the worker thread lives. Causeway `pipeline/make.rs`. Code: `larp-gpu`
  `pipeline/make.rs`.
- `LARP_LOW_COMMIT_MB` (2048; `0`: off): logging only. Every 5 s the PC's free
  commit is read; under the floor one warning is logged. Causeway
  `host/low_commit.rs` (from Darner), without the on-screen notice. Code:
  `larp-gpu` `lowcommit.rs`.
- `LARP_REMOVAL_WAIT_MS` (3000, at most 10000; `0`: off): threads that find the
  device removed after the first wait for its report before failing, so the
  report reaches the log. Darner 6520fb2 via Causeway. Code: `larp-gpu` `host.rs`.

## Build

```powershell
# dxc from the Vulkan SDK on PATH
cargo build --release -p larp
```

## Local-only files

These hold title shader or pipeline hashes, the title build hash, title
function addresses or image offsets, or byte patterns of the title's code, so
they are kept out of git (`larp/.gitignore`) and stay only on the rig's disk.
**A fresh clone cannot build larp without them**; copy them from the rig's
working copy or from larp `1c2a608`.

- `shaders/replace/` (whole folder)
- `crates/larp-shader/src/emit/by_hash/` (whole folder)
- `crates/larp-game/src/early_pipelines/` (whole folder)
- `apps/larp/src/copyback.rs`
- `apps/larp/src/heap_events.rs`
- `apps/larp/src/hooks.rs`
- `apps/larp/src/mips.rs`
- `apps/larp/src/native_wide.rs`
- `crates/larp-game/src/hooks.rs`
- `crates/larp-game/src/mips.rs`
- `crates/larp-game/src/settings.rs`
- `crates/larp-game/src/subrender.rs`
- `crates/larp-game/src/subrender_table.rs`
- `crates/larp-gpu/src/barriers.rs`
- `crates/larp-gpu/src/bufobj.rs`
- `crates/larp-gpu/src/bufobj/rings.rs`
- `crates/larp-gpu/src/bvh.rs`
- `crates/larp-gpu/src/copyback.rs`
- `crates/larp-gpu/src/copyback/readbacks.rs`
- `crates/larp-gpu/src/device.rs`
- `crates/larp-gpu/src/draw.rs`
- `crates/larp-gpu/src/indirect.rs`
- `crates/larp-gpu/src/list.rs`
- `crates/larp-gpu/src/mips.rs`
- `crates/larp-gpu/src/pickwatch.rs`
- `crates/larp-gpu/src/queue.rs`
- `crates/larp-gpu/src/regions.rs`
- `crates/larp-gpu/src/resource.rs`
- `crates/larp-gpu/src/shadow.rs`
- `crates/larp-gpu/src/streamed.rs`
- `crates/larp-gpu/src/tableslots.rs`
- `crates/larp-gpu/src/texevents.rs`
- `crates/larp-gpu/src/wcheap.rs`
- `crates/larp-hle/src/modules/dstorage.rs`
- `crates/larp-hle/src/modules/files.rs`
- `crates/larp-hle/src/modules/kernel.rs`
- `crates/larp-hle/src/modules/xg.rs`
- `crates/larp-hle/src/modules/xpackage.rs`
- `crates/larp-loader/src/hooks.rs`
- `crates/larp-shader/src/emit/by_hash.rs`
- `crates/larp-shader/src/emit/lower.rs`
- `crates/larp-shader/src/emit/sites/table.rs`

## Measured

2026-12-05, owner session, one run of about 10 minutes each at 5120x1440 with
ray tracing on:

| Build | fps | Upscaler | Frame gen | Card memory |
|---|---|---|---|---|
| larp | 24-27.5 | DLSS, default mode | off | ~11.8 GB |
| Causeway experimental | 21-26 | DLSS Performance | 2x | ~14.3 GB |

One run each, with different settings: not A/B evidence.

## DualSense extras (from Causeway, GPL-3.0)

Ported from Causeway's `gameinput/playstation.rs` (itself from Darner cf3065b,
6da0e23) onto the pads SDL owns: effects go out through `SDL_SendGamepadEffect`,
the light bar through `SDL_SetGamepadLED`. Code: `crates/larp-hle/src/modules/gameinput/dualsense.rs`,
`gameinput/sdl.rs`, `gameinput.rs`. Not measured on this PC yet.

- `LARP_DS_TRIGGERS` (on, `1`; `0`: off, larp as before; `2`: fixed strong test effect; `3`: the title's brake/rifle presets): adaptive triggers on a DualSense open at the start. The pads then claim the two trigger motors, the title's trigger rumble becomes a trigger vibration, the title's own effects are forwarded when the hook numbers are found (next row), and both triggers (and the motors) are released when the game ends. Without a DualSense at the start nothing changes. Causeway's Play-Wide sets `VICTORY_DS_TRIGGERS=1`.
- `LARP_DS_TRIGGER_HOOK=<apply>,<slot>,<image_max>` (three hex numbers): where the hook for the title's own trigger effects goes. Unset: the first line of `ds-trigger-hook.txt` in `LARP_DATA_DIR`, else `%LOCALAPPDATA%\victory\ds-trigger-hook.txt` (Causeway's file). The numbers are never in git; missing or wrong numbers leave the title's code alone, one log line says why.
- `LARP_DS_TRIGGER_RUMBLE=wall`: trigger rumble as a firm wall, not a vibration (unset: vibration).
- `LARP_DS_LIGHTBAR` (`#RRGGBB`, `red`, `amber`, `magenta`, `white`): the DualSense light bar colour (unset: SDL's).
- `LARP_DS_TOUCHPAD` (on; `0`: off): the touchpad click is View, as on Causeway.

## Settings menu controls (from Darner, GPL-3.0)

The F10 menu follows Darner's F1 menu controls (`darner-gpu/src/host/menu.rs`): F1 or F10 toggles, L3+R3 together toggle on a pad, Up/Down pick, Left/Right change the picked value, Enter/A opens the choice list, Tab/Page keys/shoulders turn the page, Esc/B close. `LARP_MENU_DARNER_KEYS=0` restores larp's own controls (Left/Right turn the page, no F1, no L3+R3). Not tried in the game yet.

## Settings menu extras (from Darner, GPL-3.0)

Rows Darner's F1 menu has and larp's F10 menu did not. Each is behind a switch that leaves the row out of the menu and the file, so the layer is as it was, and each row's value is kept in `settings.ini` (section in brackets). Ported from `darner-gpu/src/host/menu.rs` and the module named on the row.

- `LARP_MENU_PRELOAD` (on; `0`: no row): **Preload shaders** (`preload_shaders`, `[picture]`). On: the title is held at its menu until the pipelines listed from earlier runs are made, which is what larp always did. Off: the world starts at once and those pipelines are made while you play. Live either way. Code: `larp-gpu` `pipeline/make.rs` (`ask_preload`), `larp-hle` `settings/layer.rs`.
- `LARP_MENU_DLSS` (on; `0`: neither row): **DLSS model** (`dlss_model`, `[picture]`) and **DLAA** (`dlaa`, `[picture]`). The model row picks the DLSS render preset: `default` is M as before, `auto` takes L at ultra performance, M at performance and K elsewhere (Darner's rule), and K/J/M/L name one. Taken when DLSS makes its feature again, so the menu shows it as next start (a frame reset or exit). DLAA runs DLSS at the output size and beats the upscaler and upscaler mode rows; it is taken at the title's frame reset like they are. `LARP_DLSS_PRESET` still fixes the model when the row is at default. Code: `larp-gpu` `dlss.rs` (`ask_preset`, `ask_dlaa`, `auto_preset`), `larp-hle` `settings/layer.rs`.
- `LARP_MENU_LOD_BIAS` (on; `0`: no row): **Texture LOD bias** (`texture_lod_bias`, `[picture]`). A LOD bias added to each sampler the title makes: a number (`-1.5`, `+0.5`), or `auto` (Darner's reading of NVIDIA's DLSS advice, `log2(render/output) - 1`) or `auto-soft` (`log2(render/output)`), both only while DLSS answers. Samplers already written keep the title's bias, so the full effect comes at the next start; comparison, reduction, point and flat-LOD samplers are kept as the title made them, and static samplers are not touched. `default` is off. Code: `larp-gpu` `miplod.rs`, applied in `descriptor/host.rs` when a sampler is made.
- `LARP_MENU_RESET` (on; `0`: no row): **Reset all to defaults** (`reset_all`, `[picture]`), an action row: Enter asks again, then writes every option of the file back to `default`, applying each as a change made by hand applies. An option the environment fixes is left as it is, and the note says how many. There is no save row and no save-and-restart row: larp writes every change to `settings.ini` as it is made, and `apps/larp` has no launcher hand-off to start a run again (`DARNER_MENU_PLAY`), so a restart stays the player's own.
- `LARP_MENU_FPS` (on; `0`: the title's own row): **Frame-rate cap** (`frame_rate`, `[picture]`), taking the place of the title's own row for the same field (one row, one field): `none`, 30, 40, 60, 120 or 144, where larp's row had 30, 40 and 60. `none` leaves the rate to the display's sync interval. It keeps the key and `LARP_FRAME_RATE`, so an existing `settings.ini` and the launcher's variable work unchanged. Live. `LARP_MENU_FPS=0` restores the title's row exactly.
