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

## Rig diagnostics

- **A line for each long frame** (`LARP_LONG_FRAME_MS`, 250; `0`: no line, as
  before; a number sets the threshold, an hour at most). When the gap between
  two presents passes it, one `info` line says the draws in the frame, how
  long the present itself took, the pipelines made (by workers and by the
  title's own threads), those being made now and queued, the host objects
  made, the title's write-combined commits, its streamed memory, the longest
  blocking wait for the card, the card's use against the layer's target and
  the pools that hold it. The review of the 15:56 session had 13 in-world
  frames of 0.5 s or more and no line that named their cause. Code:
  `larp-gpu` `longframe.rs`, with counters read from `made.rs`, `pager.rs`,
  `wcdemand.rs`, `cardwait.rs`, `pipeline/make.rs` and `hostmem.rs`.
  Not measured here yet; the next run's log is the measurement.
- `LARP_MEM_ACCOUNT=1`: the layer's memory account (`hostmem::line`) at
  `info` while the card's use is over the target, and at the first pass of
  it (unset or `0`: `debug`, as before). It names each pool's MB, what the
  budget gives up and the title's write-combined heap.
- `LARP_ALIAS_LOG=0`: the alias pool's laid-out line stays at `debug`, as
  before; otherwise it is `info` and says how many MB sharing saved.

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
- `LARP_LOW_COMMIT_MB` (2048; `0`: off): every 5 s the PC's free commit is
  read; under the floor one warning is logged and a notice is shown over the
  game for 30 s. What is counted is the limit of the moment plus what the page
  files may still grow by (Darner's `residency::commit_growth`). Causeway
  `host/low_commit.rs` (from Darner). Code: `larp-gpu` `lowcommit.rs`.
- `LARP_COMMIT_GROWTH` (on; `0`: off): count only the commit limit of the
  moment, as before, without what a system-managed or fixed page file may
  still grow by. `LARP_LOW_COMMIT_MB`'s figure. Code: `larp-gpu`
  `lowcommit.rs`.
- `LARP_PROMPTS` (`xbox` by default): `playstation` or `keyboard` redraws the
  title's button-picture movie, `auto` picks PlayStation when a Sony pad is
  connected at the start. Causeway's prompts (from Darner, ditugapt and
  The-DarkMatter), on larp's own hook install. The hook's two title offsets
  live only in the local `crates/larp-game/src/hooks.rs`. Code:
  `larp-game` `prompts`, `larp-hle` `gameinput/sony_pad.rs`, the app's
  `run.rs`.
- `LARP_BUG_REPORT` (on; `0`: off): F6 zips the run's play log, the settings
  and the crash logs into the logs folder (`larp zip-logs` does the same from
  the command line). Darner's `log_zip.rs` and `zip.rs`. `LARP_LOGS_DIR` names
  the folder. Code: `larp-gpu` `log_zip.rs`.
- `LARP_REMOVAL_WAIT_MS` (3000, at most 10000; `0`: off): threads that find the
  device removed after the first wait for its report before failing, so the
  report reaches the log. Darner 6520fb2 via Causeway. Code: `larp-gpu` `host.rs`.
- `LARP_DSP_CONVOLVE` (on; `0`: off): the audio DSP computes mono 1024-frame
  convolutions instead of writing zeros. The title's impulse responses are
  already in the coprocessor's layout (2048-float windows of a 2048-point
  FFT), and every stream seen in a session with TVs, a phone call and reverb
  was one of those, so in-world speakers, phone calls and reverb returns are
  heard. Stereo and 512-frame convolutions and the other transforms still
  give zeros. Causeway eca45ac2. Code: `larp-hle` `modules/dsp.rs`,
  `modules/dsp/convolve.rs`. Not measured on this PC.
- `LARP_DSP_GAIN` (2): what computed convolutions are scaled by. The
  hardware's own scaling is not known; Causeway picked 2 by ear. Causeway
  eca45ac2. Code: `larp-hle` `modules/dsp.rs`.
- `LARP_XMA_REFILL` (on; `0`: off): a voice whose input ran out decoded again
  once the title published a valid buffer while the context stayed enabled,
  instead of staying latched as ended for the rest of its life. Long phone
  calls and streamed radio chatter are the voices that cross an input
  boundary. Causeway `audio.rs` (the rule at its 735-745). Code: `larp-hle`
  `modules/audio.rs`. Not measured on this PC.
- `LARP_XMA_RING_WRAP` (on; `0`: off): the XMA ring's write and read block
  pointers are taken modulo the ring size, like `advance_read` already did.
  A pointer at or past the end otherwise makes the write land outside the
  ring (no output) or the full-ring test never match, so a looping voice
  keeps its lock and fills forever. Causeway `audio.rs:704-731` (upstream
  adb608af, 2247f3dd, ported there in 3bcc96f9). Code: `larp-hle`
  `modules/audio.rs`. Not measured on this PC.
- `LARP_INPUT_VTABLE_PAD` (on; `0`: off): the input, device and reading
  objects' vtables carry logging `E_NOTIMPL` stubs past the methods larp knows
  (22, 21 and 25 entries; padded to Darner's 30, 29 and 33), so a method a
  newer title calls lands in a warning instead of whatever function address
  happens to follow the table in memory. Stubs only: no known method changes.
  Darner `gameinput.rs` `beyond_input`/`beyond_device`/`beyond_reading`
  (GPL-3.0). Code: `larp-hle` `gameinput.rs`. Not measured here.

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
- `LARP_DS_EFFECTS_LOG` (off; `1`: on): logging only, nothing sent changes. The
  first effect of each kind the title builds for each target is logged once with
  the 16 bytes it carries, to settle whether the object's `+8` is a trigger
  selector (larp's reading) or a target 0/1 motors, 2 L2, 3 R2, 4 light bar
  (Darner's). Darner `note_target`, `playstation.rs` (GPL-3.0).
- `LARP_DS_LIFECYCLE` (on; `0`: larp as it was): the edges of an effect's life,
  so a pad is not left stiff. An empty effect list, and a list that names one
  trigger, keep the effect the other trigger holds instead of releasing it
  (Darner `playstation.rs` 463-472, GPL-3.0); a DualSense that opens, and the
  end of the game, release whatever a trigger still holds even with
  `LARP_DS_TRIGGERS=0` (Causeway's release is not gated on its switch); a
  packet SDL refused counts as not sent and is tried again after 250 ms; the
  motors stop at the end even with the trigger feature off (before, SDL's own
  2 s hold ended them); and an outside `SDL_JOYSTICK_ENHANCED_REPORTS=0` is
  logged once instead of the feature dying silently. Not measured here.
- `LARP_DS_WEAPON_ZONE` (on; `0`: the ten-zone payload): a weapon or
  trigger-stop effect (the title's types 6 and 59) goes out as mode `0x25`
  carries it — the two zone bits as a mask and one force byte — instead of the
  ten-zone `0x21`-shaped payload, which masked five zones for a two-zone
  effect and applied a force unrelated to the one asked for. Layout from
  Darner `ps5_trigger.rs` (GPL-3.0), tested on a pad; the zones are sent as the
  title gives them (Darner also clamps them to 2-8). Not measured here.
- `LARP_DS_LIGHTBAR_TITLE` (on; `0`: the colour set once at connect): the light
  bar follows the title's own colour and changes with it (police lights, wanted
  levels), re-sent when it changes; `LARP_DS_LIGHTBAR`'s colour still wins. The
  title's colour is target 4 of its effect objects as Darner reads them, so the
  same reading of `+8` the effects log (`LARP_DS_EFFECTS_LOG`) is meant to
  settle; if larp's 0/1 reading were right, no object ever has a 4 and the
  light bar simply stays as it is. Darner `playstation.rs` 340-352, 1201-1217
  (GPL-3.0). Not measured here.
- `LARP_DS_PLAYER_INDEX` (on; `0`: no index is set): each pad that opens is
  given its slot as SDL's player index, from which SDL derives a DualSense's
  five player LEDs and its default light bar colour (none set = all dark).
  Makes a second pad distinguishable; `LARP_DS_LIGHTBAR` and the title's colour
  still win the light bar. Whether SDL already assigns an index by itself is
  not known: one look at the pad decides. Not measured here.
- `LARP_INPUT_BATTERY` (on; `0`: the old `E_NOTIMPL` warning and no write): the
  device's battery state answers SDL's power info for the pad — the percentage
  as the remaining capacity out of a full 100, and SDL's on-battery / no-battery
  / charging / charged as GameInput's discharging / not present / charging /
  idle. Unknown where no pad is there or SDL does not say; no rate is filled
  in. Darner's `battery_state` shape (`gameinput.rs`, GPL-3.0), with SDL's
  numbers instead of "unknown". Code: `larp-hle` `gameinput.rs`,
  `gameinput/sdl.rs`. Not measured here.

## Settings menu controls (from Darner, GPL-3.0)

The F10 menu follows Darner's F1 menu controls (`darner-gpu/src/host/menu.rs`): F1 or F10 toggles, L3+R3 together toggle on a pad, Up/Down pick, Left/Right change the picked value, Enter/A opens the choice list, Tab/Page keys/shoulders turn the page, Esc/B close. `LARP_MENU_DARNER_KEYS=0` restores larp's own controls (Left/Right turn the page, no F1, no L3+R3). Not tried in the game yet.

## Settings menu extras (from Darner, GPL-3.0)

Rows Darner's F1 menu has and larp's F10 menu did not. Each is behind a switch that leaves the row out of the menu and the file, so the layer is as it was, and each row's value is kept in `settings.ini` (section in brackets). Ported from `darner-gpu/src/host/menu.rs` and the module named on the row.

- `LARP_MENU_PRELOAD` (on; `0`: no row): **Preload shaders** (`preload_shaders`, `[picture]`). On: the title is held at its menu until the pipelines listed from earlier runs are made, which is what larp always did. Off: the world starts at once and those pipelines are made while you play. Live either way. Code: `larp-gpu` `pipeline/make.rs` (`ask_preload`), `larp-hle` `settings/layer.rs`.
- `LARP_MENU_DLSS` (on; `0`: neither row): **DLSS model** (`dlss_model`, `[picture]`) and **DLAA** (`dlaa`, `[picture]`). The model row picks the DLSS render preset: `default` is M as before, `auto` takes L at ultra performance, M at performance and K elsewhere (Darner's rule), and K/J/M/L name one. Taken when DLSS makes its feature again, so the menu shows it as next start (a frame reset or exit). DLAA runs DLSS at the output size and beats the upscaler and upscaler mode rows; it is taken at the title's frame reset like they are. `LARP_DLSS_PRESET` still fixes the model when the row is at default. Code: `larp-gpu` `dlss.rs` (`ask_preset`, `ask_dlaa`, `auto_preset`), `larp-hle` `settings/layer.rs`.
- `LARP_MENU_LOD_BIAS` (on; `0`: no row): **Texture LOD bias** (`texture_lod_bias`, `[picture]`). A LOD bias added to each sampler the title makes: a number (`-1.5`, `+0.5`), or `auto` (Darner's reading of NVIDIA's DLSS advice, `log2(render/output) - 1`) or `auto-soft` (`log2(render/output)`), both only while DLSS answers. Samplers already written keep the title's bias, so the full effect comes at the next start; comparison, reduction, point and flat-LOD samplers are kept as the title made them, and static samplers are not touched. `default` is off. Code: `larp-gpu` `miplod.rs`, applied in `descriptor/host.rs` when a sampler is made.
- `LARP_MENU_RESET` (on; `0`: no row): **Reset all to defaults** (`reset_all`, `[picture]`), an action row: Enter asks again, then writes every option of the file back to `default`, applying each as a change made by hand applies. An option the environment fixes is left as it is, and the note says how many. There is no save row and no save-and-restart row: larp writes every change to `settings.ini` as it is made, and `apps/larp` has no launcher hand-off to start a run again (`DARNER_MENU_PLAY`), so a restart stays the player's own.
- `LARP_MENU_FPS` (on; `0`: the title's own row): **Frame-rate cap** (`frame_rate`, `[picture]`), taking the place of the title's own row for the same field (one row, one field): `none`, 30, 40, 60, 120 or 144, where larp's row had 30, 40 and 60. `none` leaves the rate to the display's sync interval. It keeps the key and `LARP_FRAME_RATE`, so an existing `settings.ini` and the launcher's variable work unchanged. Live. `LARP_MENU_FPS=0` restores the title's row exactly.
