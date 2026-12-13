# Community larp UI port — notes

Source: a local clone of the larp upstream, origin/main = `a8d0dee`
("chore(tools): tools/measure/analyze.py, ...", tag v1.2.3). Target: this copy only;
`gimzzy-larp-src` and the installed game were not touched.

## Taken from upstream (and how they were adapted)

- `crates/larp-gpu/src/overlay.rs` — community overlay root: Painted panels,
  `fn fit`, aspect squeeze, blend pass (`DLSSG` HUD-less unaffected).
  Kept our public behaviour: `show`/`hide`, `pub(crate) shown()`,
  `record(host, list, &back, format, w, h) -> Option<Vec<ID3D12Resource>>`,
  `perf::presented()`, `perf::presented_more(u64)`.
  Adaptations: no `crate::slfg` module in this fork (frame generation lives in
  `dlssfg`); `second()` keeps this fork's `f64` busy-percent signature;
  `host::private_bytes` is diagnostics-only here, so the RAM row uses
  `private_resident`; `presented_more` was re-added for our `dlssfg` call site.
- `crates/larp-gpu/src/overlay/font.rs` — community font: ASCII glyphs plus
  GDI-rasterised Unicode (needs `larp_core::i18n::char_width`).
- `crates/larp-gpu/src/overlay/painted.rs` + `painted/{canvas,paint,small}.rs`
  — GDI-painted F9 small panel, colour/position/scale from `overlay::panels`.
- `crates/larp-gpu/src/overlay/panels.rs` — panel corner/opacity/colour/scale.
- `crates/larp-gpu/src/overlay/perf.rs` — community perf panel (localised,
  small panel painted). Adaptations as above.
- `crates/larp-core/src/i18n.rs`, `crates/larp-core/build.rs`, `locales/*.json`
  — the community's 10-language catalogue. Added `pub mod i18n;` to
  `larp-core/src/lib.rs`. `apps/larp/src/main.rs` now initialises it from
  `LARP_LANGUAGE`, defaulting to English (not the OS language, to avoid a
  half-translated UI).
- `crates/larp-hle/src/settings/look.rs` — the community menu's new look,
  adapted to this tree's data model: three tabs (Display, Controls, Upscaling), our
  22 options in fixed sections, and the menu's own style / transparency / text
  size rows. The Quality/Untested tab appears only when such options exist (none here). Options our SETTINGS does not have (controls editor, console,
  import/export, start options, heap) were removed rather than faked.
- `crates/larp-hle/src/modules/gameinput.rs` — F9 now reports through
  `overlay::perf::key(held)` (the community API; one press is one step; the
  binding itself is unchanged).
- `crates/larp-hle/src/settings/menu.rs` — tab strip, new-look dispatch,
  menu-style row, `Panel::fit`-era layout constants, localised effect text.
  Default is the **new look** (owner preference); `menu_style.ini` with
  `style = classic` or the "Menu style" row switches to the classic panel.
  F10, gamepad/keyboard navigation bits and bindings are unchanged.

## Added to make the port compile

- `host::shown_client_size()` (next to `shown_dpi`).
- `planes::aspect_viewport()` / `aspect_viewport_for()` from upstream; the
  overlay's `squeeze` uses it so panels keep their shape on 16:10/21:9/32:9.
- `larp-gpu`: `larp-core` dependency, `Win32_Graphics_Gdi`,
  `Win32_UI_Input_KeyboardAndMouse` features; `larp-hle`: `larp-core`.
- `settings::menu_path/menu_values`, `menu::{value,set_value,classic,
  switch_style,see,set_see,SEES,SEE_DEFAULT,index,pick,close,change}`,
  `file::when_localized`.

## Skipped, and why

- `crates/larp-gpu/src/hud_layout.rs`: it places/scales the **minimap**, not the
  overlay panels, and this fork has no `hud_placement`/`hud_scale` options or
  HUD-composition hook. Non-16:9 panel placement is handled by the overlay's
  new `squeeze` + `aspect_viewport`.
- `crates/larp-gpu/src/hudless.rs`: this fork's `dlssfg.rs` already captures
  its own HUD-less colour and sets `DLSSG.HUDLess`; there is no `crate::hudless`
  module or `HostList::hudless/keep/hold` hook to plug the community module into.
- `crates/larp-game/src/prompts*`: this fork's prompts code is newer/larger
  (40088 vs 38930 chars) and has different cfg gates; not a drop-in, so left
  untouched (also no controller-behaviour changes).
- Community controls editor, import/export, console switch, start options:
  require the community `mouse.rs` / `extra.rs` / `share.rs` layers that this
  fork does not have; porting them would change input code, which the brief
  forbids.
- Upstream option keys absent here: `language`, `hud_placement`, `hud_scale`,
  `exposure`, `nvapi_cvv`, `first_person`. Our extra layer options
  (`fullscreen`, `mfg_unlocker`, `keyboard_prompts`, `vehicle_camera`,
  `ray_tracing`, `graphics`) have no upstream `setting.*` translations and
  fall back to their built-in English labels/about text.

## Option/API mismatches

- `overlay::Tone`/`Band`/`Panel` gained the community members
  (`Painted`, `fit`, `Painter`); existing call sites compile unchanged.
- `perf::second` kept `f64` (upstream changed to `Option<f64>`).
- `perf::presented_more` is not in upstream anymore but is kept here because
  `dlssfg.rs` still calls it.
- 13 of our 22 option keys have upstream labels/about; the other 9 use the
  built-in strings.

## Verified

- `cargo check -p larp-gpu -p larp-hle -p larp` — ok.
- `cargo test -p larp-hle -p larp-gpu` — ok (overlay fit tests, GDI new-look
  paint test included).
- No RT, upscaler, audio, input-binding or gameplay code changed.

## Ported: engine fixes from larp-xmem (`DekompileDisDih/larp-xmem`)

Read: a local clone of larp-xmem, 1113 commits, a Linux + AMD
fork of larpcity/larp v1.2.5 and linux-v1.2.3. The bulk is Ubuntu/RADV,
Proton/launcher, small-card and frame-generation-runtime work that this rig
does not use; four Windows-relevant fixes were taken, each a port of a GitHub
larp commit the fork carries, none touching input, prompts or menus:

- `crates/larp-gpu/src/texevents.rs` (xmem 634b0af, GitHub larp #3732): a
  texture read whose memory is released mid-read gives its share of the
  upload bound back; the leak shrank the bound until the next drain and pushed
  reads onto the drain meanwhile.
- `crates/larp-gpu/src/descriptor/host.rs` (xmem 030399b, #3640): `free_run`
  finds a free dynamic descriptor run that lies across the search start, so a
  draw or dispatch is not left out while the run it needed was free.
- `crates/larp-gpu/src/pipeline/make.rs` (xmem 0888b8d, #4283), opt-in
  with `LARP_PIPELINE_BUDGET_NEWEST=1`: the frame's pipeline wait budget
  belongs to the newest frame; a thread still recording an older frame takes
  none of it (each such thread used to wait a whole half second in turn).
  Opted in because it changes pacing: a draw or dispatch can be dropped
  instead of waited for, where the old path waited again. Unset is the
  behaviour before the port.
- `crates/larp-gpu/src/draw.rs` (xmem f243a15, #2251): rectangle draws whose
  scratch product overflows u64, or does not fit the vertex view's u32
  `SizeInBytes`, are refused; the sibling of the vertex-range guard taken as
  #3546.

Three are on by default because each is a correctness guard that changes
nothing on valid input (they only take a path no valid draw or read reaches
unless a release raced a read, a free run straddled the search start, or a
product overflowed); the pipeline-budget one changes pacing and is opted in.
Each carries the upstream unit tests. Verified: read only (no cargo, no
launch).

## Ported: an ultrawide HUD (VI-Ultrawide, `outcome/VI-Ultrawide`)

Source read: a local clone of VI-Ultrawide at v0.1.9 (37
commits). Its `hud_k` (`src/patches.rs`: UI size = output size x K, K =
`max(2160/h, 3840/w, 1)` capped at 16384) is the part this fork can take
without touching title code: the title already makes a second UI plane at a
size of the settings' asking (`uiResolution`), so the plane is simply given
the output's shape at 2160 high instead of 3840x2160, and `larp-gpu`
`planes` (which centres a 16:9 plane in a wider window) then covers the
window with it.

- `crates/larp-hle/src/settings.rs`: `ui_plane()` / `ui_plane_for()` (the
  size, and no plane when it is the output's own), `ultrawide_hud()`
  (`LARP_ULTRAWIDE_HUD=1`, off by default), `ui_layout` writes the plane's
  size.
- `apps/larp/src/hooks.rs`: `backbuffer_budget_for` charges the UI plane at
  that size (two 7680x2160 planes at 5120x1440 instead of two 4K ones).
- `crates/larp-gpu/src/planes.rs` `ultrawide_ui()` and `host::present`: the
  picture stays the output's size, so the larger plane is drawn down into it
  (one sample, as VI-Ultrawide draws its interface back), not the picture
  grown to the plane's size with the scene scaled up and the window down.

Not ported from VI-Ultrawide: its title-code bytes (aspect table and camera
aspect getter, 66 UI-size load sites, pause-map window/overlay/cursor, menu
submenu viewports, loading-screen ShowAll, lighting tiles past 4096 px,
output/preset/pool patches) and its options (`fov_scale`, `hud_scale`,
`disable_upscaling`, `borderless_fullscreen`, `loading_art`). This fork
already lists the output as a display mode, scales the UI itself through the
plane and fits the window; the code bytes are for a title it patches in
memory as a `dxgi.dll` and would collide with this layer's own hooks (see
`qol-study/UW-XMEM-REPORT.md`).

Verified: read only (no cargo, no launch). The switch is untested in play;
`LARP_ULTRAWIDE_HUD` unset keeps every number as before.

## Ports 12-11

- `LARP_FG_RESUME` (default on, `0` off): DLSS-G through Streamline no longer stays stuck after the map, pause menu or a skipped cutscene: the state is read where Streamline warns of memory, the first present after one made without DLSS-G is not read, the off-and-on retry starts again after each map or pause and then repeats every ten times the wait (this rig's 600 presents), and pauses and resumes are logged. Source: RicerBoy/DropItLikeItsHot c39a535 (larp-dilih 1.3, ParkerMcI). GPL-3.0.

- `LARP_AUDIO_MMCSS` (default on, `0` or `off` off): the title's audio threads (the ones that run Opus, DSP and XMA read commands) join Windows' Pro Audio scheduling class on their first call, unless they are sorted frame threads. Source: RicerBoy/DropItLikeItsHot c39a535 (larp-dilih 1.3, ParkerMcI). Gap counting and the minute line are not ported. GPL-3.0.

- `LARP_SHORT_SPIN` (default on, `0` off): the wait that `LARP_FRAME_SPIN` adds (off unless set) sleeps to 0.25 ms short and yields, instead of spinning its last part. Inert unless `LARP_FRAME_SPIN` is set; the frame cap's own wait and `LARP_PRECISE_WAIT` of the source do not exist in this tree. Source: RicerBoy/DropItLikeItsHot c39a535 (larp-dilih 1.3, ParkerMcI). GPL-3.0.
- `LARP_HEAPS_GIVE_BACK` (default on, `0` off): near the card's budget (90% of it, or past the target) the card
  heaps of placed buffers keep no empty heap (one for 10 s after one was made), none is made ahead, and the empty
  ones are released off the frame; pieces are cut from the fullest heap's shortest free piece that fits. Source:
  larp-dilih 1.3, c39a535, ParkerMcI, RicerBoy/DropItLikeItsHot, GPL-3.0. Not ported: the memory watch's trim hook
  (this tree has no memory watch) and the residency tiers.
- `LARP_VIEWS_TABLE_TRIM` (default on, `0` off): the table of the game's resource views is kept in pages of 4,096
  entries, a page with no live view is given back, a view released with its resource is forgotten by its counter
  resource too, and views without a resource are aged out past the cap unless used since their last look (a
  view asked for again is made again, never read stale). Source: larp-dilih 1.3, c39a535, ParkerMcI,
  RicerBoy/DropItLikeItsHot, GPL-3.0. Adapted to this tree's hash-indexed table.
- `LARP_RT_BUILD_BARRIERS` (default on, `0`/`off` restores): a UAV barrier between two builds of one call that change level (top after bottom, bottom after top), on top of the rig's scratch/destination overlap barriers. Source: jaxe a11cc8d, MrEikka (git.gtahub.st/MrEikka/jaxe), GPL-3.0. Only the Top/Bottom hazard kinds; jaxe's counters, summary line and its `JAXE_RT_BUILD_BARRIERS` serial test mode are not ported.
- `LARP_BARRIER_MERGE` (default on, `0`/`off` restores): within one `Barrier` call, global barriers with the same syncs are merged into one of the union of their accesses (when D3D12 still takes the pair), and entries another's syncs and accesses cover are dropped, with DRAW and ALL_SHADING expanded in the sync cover. Runs after the rig's exact-duplicate dedup (and after `LARP_BARRIER_SUBSUME` when that is on). Source: OceanDrive 58d4718, SpaYco (codeberg OceanDrive), GPL-3.0. Only the barrier merge is ported, not the triple-buffer swapchain, early copy kickoff or twin_in guard of that commit. Adapted: the access cover is the rig's stricter one (a specific access never covers COMMON).
- `LARP_WHEEL_RADIAL_PANELS` (default on, `0`/`off` restores; also `wheel_radial_panels` in controls.ini, which wins over the variable): with the radial wheel open, the mouse wheel steps its panels (LB / RB) in the keyboard-and-mouse pad path (`gameinput/mouse.rs`) instead of D-pad Left / Right. Source: larpcity e27c3b6, PeppaWutz (github LouisBunt/larpcity), GPL-3.0. Upstream has it opt-in; here default on. Adapted: the rig's existing `mouselook::radial_wheel_active()` is the "wheel open" test, looked up only when the wheel moved.
- `LARP_COPYBACK_CHECKS` (default on, `0`/`off` restores): readback items reject an out-of-range mip level or array slice (which could alias another subresource or overflow) and `GetCopyableFootprints` failure sentinels, and saturate the copied-bytes count. Crash hardening. Source: larpcity 5b7bb08, yaro (github kdima8398-ctrl), GPL-3.0. Upstream's patch applied unchanged with the old code kept behind the switch.
From vodka (`skuza-oss/vodka`, GPL-3.0), commits by skuza-oss. Each is a switch, default on; `0` or `off` restores the old behaviour.

- `LARP_SL_DISABLE_DEBUG_TEXT`: sets Streamline's disable-debug-text preference flag at `slInit` (vodka 9ce1d88, v0.5.2). Bit 1; the SDK header is not in this tree, so the bit is taken from the other forks' bindings and the SDK enum order, not proven here.
- `LARP_SL_STEPDOWN`: when `slDLSSGSetOptions` refuses N generated frames, tries N-1 down to 1 and remembers the accepted count so it is not re-asked each present; the menu's offered count is held to it (vodka 9ce1d88, v0.5.2).
- `LARP_COMMIT_THROTTLE`: during a menu-hold bulk compile, workers past the first two pause while Windows commit headroom is under 4 GiB and resume above 6 GiB (vodka 5120b1b, #129). Uses this tree's existing commit sampler.
- `LARP_PIPELINE_WORKERS=<n>`: sets the pipeline worker count (1 to 24) when `LARP_PRELOAD_THREADS` / `LARP_PRELOAD_CPU` are not set (vodka 5120b1b). Unset is the old count.
- `LARP_STALL_STACKS_EARLY`: dumps every thread's stack at the first stall report (20 s) instead of the second (vodka 968eb93, #122).

Not ported: COPY_SLOTS 6 to 12 (this tree keeps one shared input copy, not a slot pool); is_vsync_support_available and Present(1, 0) (needs vodka's separate VSync toggle, not present here); PR #142 narrow_raw_loads fix (this tree's shader optimizer has no such leading-lane narrowing); 20 fps cap and tearing toggle (taste); f57e5a4 audio and pacing fixes (they revert vodka-only v0.5.0 scheduler changes this tree never had).
