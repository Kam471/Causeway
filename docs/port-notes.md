# Community larp UI port ╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├╗├┤╬ô├╢┬╝╬ô├▓┬ÑΓò¼├┤Γö£ΓòóΓö¼├║Γò¼├┤Γö£ΓòóΓö£ΓûÆ╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├▓├│╬ô├╢┬╝Γö£ΓòæΓò¼├┤Γö£ΓòóΓö¼├║╬ô├╢┬╝╬ô├▓├ª╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├▓├│╬ô├╢┬╝Γö£Γòæ╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├╗├┤╬ô├╢┬ú╬ô├╢├⌐ notes

Source: a local clone of the larp upstream, origin/main = `a8d0dee`
("chore(tools): tools/measure/analyze.py, ...", tag v1.2.3). Target: this copy only;
`gimzzy-larp-src` and the installed game were not touched.

## Taken from upstream (and how they were adapted)

- `crates/larp-gpu/src/overlay.rs` ╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├╗├┤╬ô├╢┬╝╬ô├▓┬ÑΓò¼├┤Γö£ΓòóΓö¼├║Γò¼├┤Γö£ΓòóΓö£ΓûÆ╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├▓├│╬ô├╢┬╝Γö£ΓòæΓò¼├┤Γö£ΓòóΓö¼├║╬ô├╢┬╝╬ô├▓├ª╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├▓├│╬ô├╢┬╝Γö£Γòæ╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├╗├┤╬ô├╢┬ú╬ô├╢├⌐ community overlay root: Painted panels,
  `fn fit`, aspect squeeze, blend pass (`DLSSG` HUD-less unaffected).
  Kept our public behaviour: `show`/`hide`, `pub(crate) shown()`,
  `record(host, list, &back, format, w, h) -> Option<Vec<ID3D12Resource>>`,
  `perf::presented()`, `perf::presented_more(u64)`.
  Adaptations: no `crate::slfg` module in this fork (frame generation lives in
  `dlssfg`); `second()` keeps this fork's `f64` busy-percent signature;
  `host::private_bytes` is diagnostics-only here, so the RAM row uses
  `private_resident`; `presented_more` was re-added for our `dlssfg` call site.
- `crates/larp-gpu/src/overlay/font.rs` ╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├╗├┤╬ô├╢┬╝╬ô├▓┬ÑΓò¼├┤Γö£ΓòóΓö¼├║Γò¼├┤Γö£ΓòóΓö£ΓûÆ╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├▓├│╬ô├╢┬╝Γö£ΓòæΓò¼├┤Γö£ΓòóΓö¼├║╬ô├╢┬╝╬ô├▓├ª╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├▓├│╬ô├╢┬╝Γö£Γòæ╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├╗├┤╬ô├╢┬ú╬ô├╢├⌐ community font: ASCII glyphs plus
  GDI-rasterised Unicode (needs `larp_core::i18n::char_width`).
- `crates/larp-gpu/src/overlay/painted.rs` + `painted/{canvas,paint,small}.rs`
  ╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├╗├┤╬ô├╢┬╝╬ô├▓┬ÑΓò¼├┤Γö£ΓòóΓö¼├║Γò¼├┤Γö£ΓòóΓö£ΓûÆ╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├▓├│╬ô├╢┬╝Γö£ΓòæΓò¼├┤Γö£ΓòóΓö¼├║╬ô├╢┬╝╬ô├▓├ª╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├▓├│╬ô├╢┬╝Γö£Γòæ╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├╗├┤╬ô├╢┬ú╬ô├╢├⌐ GDI-painted F9 small panel, colour/position/scale from `overlay::panels`.
- `crates/larp-gpu/src/overlay/panels.rs` ╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├╗├┤╬ô├╢┬╝╬ô├▓┬ÑΓò¼├┤Γö£ΓòóΓö¼├║Γò¼├┤Γö£ΓòóΓö£ΓûÆ╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├▓├│╬ô├╢┬╝Γö£ΓòæΓò¼├┤Γö£ΓòóΓö¼├║╬ô├╢┬╝╬ô├▓├ª╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├▓├│╬ô├╢┬╝Γö£Γòæ╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├╗├┤╬ô├╢┬ú╬ô├╢├⌐ panel corner/opacity/colour/scale.
- `crates/larp-gpu/src/overlay/perf.rs` ╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├╗├┤╬ô├╢┬╝╬ô├▓┬ÑΓò¼├┤Γö£ΓòóΓö¼├║Γò¼├┤Γö£ΓòóΓö£ΓûÆ╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├▓├│╬ô├╢┬╝Γö£ΓòæΓò¼├┤Γö£ΓòóΓö¼├║╬ô├╢┬╝╬ô├▓├ª╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├▓├│╬ô├╢┬╝Γö£Γòæ╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├╗├┤╬ô├╢┬ú╬ô├╢├⌐ community perf panel (localised,
  small panel painted). Adaptations as above.
- `crates/larp-core/src/i18n.rs`, `crates/larp-core/build.rs`, `locales/*.json`
  ╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├╗├┤╬ô├╢┬╝╬ô├▓┬ÑΓò¼├┤Γö£ΓòóΓö¼├║Γò¼├┤Γö£ΓòóΓö£ΓûÆ╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├▓├│╬ô├╢┬╝Γö£ΓòæΓò¼├┤Γö£ΓòóΓö¼├║╬ô├╢┬╝╬ô├▓├ª╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├▓├│╬ô├╢┬╝Γö£Γòæ╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├╗├┤╬ô├╢┬ú╬ô├╢├⌐ the community's 10-language catalogue. Added `pub mod i18n;` to
  `larp-core/src/lib.rs`. `apps/larp/src/main.rs` now initialises it from
  `LARP_LANGUAGE`, defaulting to English (not the OS language, to avoid a
  half-translated UI).
- `crates/larp-hle/src/settings/look.rs` ╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├╗├┤╬ô├╢┬╝╬ô├▓┬ÑΓò¼├┤Γö£ΓòóΓö¼├║Γò¼├┤Γö£ΓòóΓö£ΓûÆ╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├▓├│╬ô├╢┬╝Γö£ΓòæΓò¼├┤Γö£ΓòóΓö¼├║╬ô├╢┬╝╬ô├▓├ª╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├▓├│╬ô├╢┬╝Γö£Γòæ╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├╗├┤╬ô├╢┬ú╬ô├╢├⌐ the community menu's new look,
  adapted to this tree's data model: three tabs (Display, Controls, Upscaling), our
  22 options in fixed sections, and the menu's own style / transparency / text
  size rows. The Quality/Untested tab appears only when such options exist (none here). Options our SETTINGS does not have (controls editor, console,
  import/export, start options, heap) were removed rather than faked.
- `crates/larp-hle/src/modules/gameinput.rs` ╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├╗├┤╬ô├╢┬╝╬ô├▓┬ÑΓò¼├┤Γö£ΓòóΓö¼├║Γò¼├┤Γö£ΓòóΓö£ΓûÆ╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├▓├│╬ô├╢┬╝Γö£ΓòæΓò¼├┤Γö£ΓòóΓö¼├║╬ô├╢┬╝╬ô├▓├ª╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├▓├│╬ô├╢┬╝Γö£Γòæ╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├╗├┤╬ô├╢┬ú╬ô├╢├⌐ F9 now reports through
  `overlay::perf::key(held)` (the community API; one press is one step; the
  binding itself is unchanged).
- `crates/larp-hle/src/settings/menu.rs` ╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├╗├┤╬ô├╢┬╝╬ô├▓┬ÑΓò¼├┤Γö£ΓòóΓö¼├║Γò¼├┤Γö£ΓòóΓö£ΓûÆ╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├▓├│╬ô├╢┬╝Γö£ΓòæΓò¼├┤Γö£ΓòóΓö¼├║╬ô├╢┬╝╬ô├▓├ª╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├▓├│╬ô├╢┬╝Γö£Γòæ╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├╗├┤╬ô├╢┬ú╬ô├╢├⌐ tab strip, new-look dispatch,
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

- `cargo check -p larp-gpu -p larp-hle -p larp` ╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├╗├┤╬ô├╢┬╝╬ô├▓┬ÑΓò¼├┤Γö£ΓòóΓö¼├║Γò¼├┤Γö£ΓòóΓö£ΓûÆ╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├▓├│╬ô├╢┬╝Γö£ΓòæΓò¼├┤Γö£ΓòóΓö¼├║╬ô├╢┬╝╬ô├▓├ª╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├▓├│╬ô├╢┬╝Γö£Γòæ╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├╗├┤╬ô├╢┬ú╬ô├╢├⌐ ok.
- `cargo test -p larp-hle -p larp-gpu` ╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├╗├┤╬ô├╢┬╝╬ô├▓┬ÑΓò¼├┤Γö£ΓòóΓö¼├║Γò¼├┤Γö£ΓòóΓö£ΓûÆ╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├▓├│╬ô├╢┬╝Γö£ΓòæΓò¼├┤Γö£ΓòóΓö¼├║╬ô├╢┬╝╬ô├▓├ª╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├▓├│╬ô├╢┬╝Γö£Γòæ╬ô├▓┬╝Γö£Γöñ╬ô├╢┬ú╬ô├╗├┤╬ô├╢┬ú╬ô├╢├⌐ ok (overlay fit tests, GDI new-look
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

## Ports 12-12

- `LARP_CARD_WAIT_BOUNDED` (default on; `0` or `off` = old waits, release builds wait with no end): waits for the card (`wait_card`, the synchronous submission wait) run in 1 s slices and look for a removed device, so a lost card ends the run with a message instead of hanging a release build. A wait over 10 s is said once, again every 60 s while the device is present, and when it ends. Source: larpcity c7b642a, 96a02bf, ce38c9c, 2544e5b, author larping-clanker. GPL-3.0.
- `LARP_BARRIER_HOLD` (default on; `0` or `off` = old barrier, keeps nothing): a legacy aliasing or UAV barrier that names a layer-owned texture or a depth texture's colour twin keeps that host texture alive on the host list until the list resets, so a title release before the list runs cannot leave the barrier on a freed resource. Source: larpcity f93a07e, author mynzjerko. GPL-3.0.
- `LARP_FINALS_FAST` (default on; `0` or `off` = old scan): `finals::refresh` evicts stale held entries only inside the range asked (binary search against the sorted final ranges) instead of scanning the whole held map per call, takes a single overlapping final without allocating, and marks a refresh's uploads under one lock. Not ported from the same commit: the allocation-free `for_each_missing`. Source: larpcity d6310f9, author SteamEngineAmur. GPL-3.0.
- `LARP_RT_COUNTS_VRAM` (default on; `0` or `off` = old system-memory buffer): in non-diagnostics builds the ray tracing counts buffer (only a root UAV for the shaders' atomic adds) is made in the card's own memory instead of system memory, so the adds do not cross the bus. Diagnostics builds keep it mapped. Source: larpcity 1da3c20, author SteamEngineAmur. GPL-3.0.
- `LARP_COMMIT_LOAD_FAST` (default on; `0` or `off` restores both old readings): a full world load stops refreshing the drawn-pipeline commit guard on every pipeline creation (it is read only while a world-load place is left, at every 64th), and the system commit sampler reads `GlobalMemoryStatusEx` instead of `K32GetPerformanceInfo`, which counts every process, thread and handle. Thresholds and caps unchanged. Source: larpcity/larp PR #6845 (SergeAx), GPL-3.0-or-later. Adapted: the sampler lives in `pipeline/make.rs` here, so the switch covers both the sampler and the world-load reading together.
- `LARP_WORLD_PIPE_SERIAL` (default on; `0` or `off` = the old reserve/release): world-load pipeline place reservation and worker completion release are serialized under QUEUE, re-checking `made`, the world flag, the commit guard and the cap atomically, so concurrent creations of one pipeline claim at most one place, a late world-load mark cannot be dropped from a stale sample, and a failed/refused make or a low-commit release returns the place; pipelines the queue cannot build (none/skipped shaders) take no place, and completion retention re-reads the world flag under the release. Source: larpcity/larp PR #6886 (ExzoTikStyle), GPL-3.0-or-later. Adapted: this tree's older `make.rs` keeps its used-list queue gate (after the reservation), has no bad-key/`lost` publish site (the left-out site publishes instead), and keeps the #6845 fast reading as the sampling stride inside the new admission, with both old readings restored when `LARP_COMMIT_LOAD_FAST` is also off. No shader-cache impact.
- `LARP_COMMIT_GUARD_RESUME` (default on; `0` or `off` = a pause lasts the rest of the run): the drawn-pipeline and quad-mask retention that pauses when Windows commit headroom falls below 4 GiB resumes once it is back to 6 GiB, judged on every 30 s sample (and while paused whatever the settings); samples are serialized. Not ported from the same series: the page file's growth room (`SystemPageFileInformationEx`) in the headroom and the cached page file query. Source: larpcity c55691c (BeegSchmooze), 9935c25, 7d809b7 (partly). GPL-3.0.
- `LARP_SL_PICTURE_EXTENT` (default on; `0` or `off` = whole window extent as before): the back buffer tag Streamline gets carries the picture's rectangle when the window's aspect differs from the swap chain's (bars), so DLSS-G does not lay depth and vectors over the bars. No change with no bars. Source: larpcity 8f2fc93, e3bf530, author RiceDee. GPL-3.0.
- `LARP_INDIRECT_SPLIT4` (default on; `0` or `off` = two parts): an oversized indirect dispatch (the final gather of indirect light) is split into four parts of at most 65,535 groups instead of two, so render sizes above 2560x1440 do not leave tiles showing an older picture. The clamp shader's source changes with it (its cached blob is made again once). Source: larpcity 2c85522, author java1202 (tests f0b1a8a, a9c73ae, 22e0bbd not ported). GPL-3.0.
## Ports 12-12 (lc-shader; source: larpcity/larp, GPL-3.0; on unless set to `0` or `off`)
- `LARP_COMPACT_EXPORTS`: a pixel program whose colour exports are numbered densely across the enabled render targets is routed to the right signature rows (mirror makeup no longer turns the face dark and glossy). Source larp dc07002 and 5c82d45, author iPixzl (vodka cde79c7 is the same fix). Shader cache rebuilds.
- `LARP_BOUNDED_SCALAR_READS`: for programs named in the local file `$LARP_BY_HASH_DIR/bounded_scalar_reads.txt`, scalar table reads at a computed offset keep the title's view bounds (zero past its end). Source larp 94e80c2, author iPixzl. No file, no effect.
- `LARP_ROUNDED_POINT_SAMPLES`: for programs named in `$LARP_BY_HASH_DIR/rounded_point_samples.txt`, point samples through a rounding console sampler move up by half a 1/256 texel (dark 16x16 squares in soft sun shadows on NVIDIA). Source larp 332aebd, a905289, 8adb43f, ac74f01, author aptenstudio. No file, no effect.
- `LARP_IDLE_LDS_LOCAL`: programs named in `$LARP_BY_HASH_DIR/idle_lds_reads.txt` get the idle LDS read guard (water culling, plane shot). Source larp 5abfcb0 and 0474854, author vanya890. No file, no effect.
- `LARP_BY_HASH_DIR` is not a switch: the folder of the three local lists above (one 16-digit hex hash per line, `#` comments).
lc-qol (source: larpcity = larpcity/larp, GPL-3.0, range 712074e..origin/HEAD). All default on; `0` or `off` restores the old behaviour.
- `LARP_STACKS_SAFE`: the loader's stack dumper reads a suspended thread's TEB bounds through `ReadProcessMemory`, so an exiting thread's unmapped TEB cannot fault it. Source d05cbb7 (Assaf112). Adds `larp_core::switch_on`.
- `LARP_DS_FULL_PRESS`: a DualSense trigger reads 1.0 at 95% travel, proportional below (HID reader and, adapted, the SDL pad state). Source 088add1 (hlriffel).
- `LARP_MENU_TAB_SOLID`: F10 new look paints the selected tab solid on a see-through menu. Source 8065ceb (Magn-coder).
- `LARP_F10_STICK_RELEASE`: a stick held toward a direction as F10 closes no longer extends the input swallow after the closing button is let go. Source 9b63489 (Altroo).
- `LARP_MENU_KEEP_SCROLL`: F10 new look keeps the list's offset when moving back up (the highlight moves, not the list; a heading stays with its first row). Source b485fb5 (Altroo), adapted (per-tab static).
- `LARP_CAP_LIVE`: the frame clock follows a frame-rate cap changed in F10 at once (and the title's last asked interval returns when the cap goes). Source 8a3e171 + f93e8f7 (Magn-coder), adapted (hook in the rig's apply next to the Reflex cap).
- `LARP_FOLDER_UNQUOTE`: folder variables drop the quotes and spaces cmd keeps (`set X="D:\my dir"`): data, cache, game, controls ini, SDL, Streamline, DLSS, capture folders and the F6 zip. Source c2ee263 + dde8d86 (BeegSchmooze), adapted (the rig's Config did not unquote).
- `LARP_ZIPLOGS_CONTROLS`: the F6 log zip adds the controls file named by `LARP_CONTROLS_INI`, or a `data\<title>\controls.ini`, when none sits beside the exe. Source fe9cba6 (BeegSchmooze), adapted.
- `LARP_AGILITY_SCAN`: the Agility SDK version is read from the first signature hit that holds a real file version, not the first hit. Source 0c18380 (turnip).
- `LARP_LOG_WARN`: a `LARP_LOG`/`RUST_LOG` value that does not parse is said on stderr before the default is used. Source 67c88ea (turnip).
- `LARP_DSTORAGE_WORKERS_CHECK`: no DirectStorage scheduler is handed out when no worker thread started. Source f13fbbd (s3lverd).
- `LARP_MAP_DRAG_WIDE`: the map/menu drag distance is squared in 64 bits (65,535-pixel client deltas overflowed 32). Source ce0419e (Altroo), adapted to `menumouse.rs`.
- `LARP_RAM_GUARD`: pipeline builds also wait while free RAM is under 2 GiB (resume over 3 GiB), next to the commit throttle. Source: vodka 901ec6c (v0.5.4, #239), author skuza-oss. License GPL-3.0.
- `LARP_HIDE_PIPELINE_BANNER` (opt-in, default off): hides the pipeline compile banner. Source: vodka 8c65543 (#223). License GPL-3.0.
- `LARP_DSTORAGE_NORMAL`: DirectStorage decompression workers at normal instead of below normal priority. Source: vodka 79a6612 (#185), author skuza-oss. License GPL-3.0.
- `LARP_SYSTEM_SHADER_CACHE`: turns off the D3D implicit shader caches (needs Windows developer mode); `=1` keeps them. Source: SomeRandomGame 4f515f8, author Nikz. License GPL-3.0.
- `LARP_ALIAS_OVERLAP_LIMIT`: alias pool members overlap the host only over the console bytes both share, which fixes coloured outlines at water edges. Source: vodka 79a6612 (#215), author skuza-oss. License GPL-3.0.
- `LARP_WARM_MANIFEST`: a manifest of which pipelines are already built lets a warm start skip the others; `=verify` checks it. Source: vodka 8c65543 (manifest by Dr.Jumbled, fixes by RedactedMule, Pablo, BeegSchmooze), via larpcity d050867. License GPL-3.0.
- `LARP_RESOURCE_DESC1`: resource allocation info reads each description as 64 bytes, not 72. Source: SomeRandomGame 4f515f8, author Nikz. License GPL-3.0.

## Ports 12-11 pm (lc2-gpu; source: larpcity = larpcity/larp, GPL-3.0; on unless set to `0` or `off`)
- `LARP_BVH_GUARD`: the ray tracing prebuild hook answers zero sizes instead of calling a null address when no console prebuild was bound, and an empty packed index buffer is sized with nothing placed furthest. Source larpcity de4ae5b4, author Saurabh Bhoir (the unbound-path test not ported).
- `LARP_RT_DECODE_BOUNDS`: the packed index decode pass keeps its reads inside the buffer copy (block id, triangle dwords, index stream) and the quantised position pass gets its own 4-constant root shape. Builds on the rig's existing `LARP_RT_SANE_INPUTS` (vertex limit and NaN/Inf positions are already there). Source larpcity c5f9a1d1, author egemego (live GPU tests not ported).
- `LARP_ALIAS_REVALIDATE`: a cached alias copy plan (a view placed in another format over a texture the host writes) is checked against the two textures' current descriptions and rebuilt when they changed, instead of being kept for the view's life. Source larpcity 5345a1c9, author egemego (the opt-in direct copy part is already in the rig as `LARP_ALIAS_DIRECT`).
- `LARP_HEAP_RETRY`: a heap of placed buffers that fails out of memory pauses new heaps of that kind for a second and tries again, instead of disabling heaps of the kind for the rest of the run (every buffer of it then committed). Other failures still disable. Source larpcity f6c29944, author cjt42554-crypto; adapted: a plain deadline per kind instead of its epoch state machine (two threads may both retry after the pause), and the rig's own heap worker paths left alone.
- `LARP_CRASH_PAGE_SAFE`: the crash handler's emulation of AMD-only instructions (clzero, monitorx, clwb, SSE4a extrq/insertq) reads the faulting instruction only inside its own page, refuses a clwb or SSE4a length that ends past the bytes read, and leaves a clwb loop whose last add would carry past `u64::MAX` to the processor. The switch is read when the handler is installed. Source larpcity 58f9c9c6, author liam-mcelhaney122 (page-end tests that map memory not ported).
- `LARP_MIPS_UNLOCKED_READ`: a loaded level still in upload memory is copied out for a CPU reader after the global mip lock is let go, through a clone of the buffer, so other handles' lookups are not held up by a large copy. Upstream measured the worst unrelated lookup at 327 ms before and 0.007 ms after for a 16 MiB level on native D3D12 (their number, not ours). Source larpcity 13d9b4f1, author o w s.
- `LARP_SUBRENDER_TLS_CACHE`: the recording threads' state-record and shadow-view lookups (`track_cell`, `shadow_view`) go through a per-thread cache with no lock, in front of 64-way sharded maps instead of one lock. Off skips the per-thread cache but keeps the sharded maps (same results, different locking). Upstream gave no numbers. Source larpcity c726e095, author Bryan Valverde.
- `LARP_FILL_BATCH` (release builds only): the fills of table constant views at a list's close check their sources' region once over their bounding span (not five global locks a fill) and copy in place; a span that touches taken memory, or is not whole in a committed heap or shown view, goes the per-fill way as before. Upstream gave no numbers. Source larpcity ce8bda10, author SnakeD (G. Correa).
- `LARP_WARM_MANIFEST_INPUTS`: the launchers' `LARP_CONTROLS`, `LARP_PROMPTS`, `LARP_MOUSE_CAMERA`, `LARP_KEYBOARD_DRIVING`, `LARP_VEHICLE_AUTO_CENTER`, and `LARP_DSP_REVERB` and `LARP_SUBRENDER_WORKERS`, are left out of the warm manifest's identity, so switching launcher (keyboard and mouse to pad) or A/B of the reverb or recording threads keeps the manifest. Off leaves them in as before. The input script path is already left out in the rig. Source larpcity ec83def5 (Yahia Kemari), f882d559 and 443a1fa7 (Saurabh Bhoir).
- `LARP_THICK_SLABS`: a thick 3D texture (volume) stores every depth slab's whole mip chain together, slab s at `s * sliceSize * blockSlices + macroBlockOffset` as addrlib does, and a mip enters the tail by width, height and mip count only. The older packing read every slab past the first from the wrong place (upstream: broken clouds). Off is the older packing (the new layout tests then fail by design). Source larpcity 98afe781, author volkra (found by garlique). Adapted: read in the formats crate directly from the environment (no larp-core dependency).

## Ports 12-11 pm (lc2-shader; source: larpcity/larp range d050867..origin/HEAD, GPL-3.0; on unless set to `0` or `off`; each changes translation output, so the shader cache rebuilds)
- `LARP_INT16_INLINE_F32`: an inline float constant used by a 16-bit integer instruction reads as the f32 bits, not the f16 value. Source larpcity 1b239079, s3lverd.
- `LARP_READFIRSTLANE_ONE_SELECT`: `v_readfirstlane_b32` with no lane in EXEC reads lane 0, not the upper half's (one select instead of nested ones). Source larpcity ca056094, vanya890.
- `LARP_LANE_UNIFORM_IMPLICIT`: the lane-uniform analysis counts implicit destination reads (fmac, mac, swap, dot), `v_div_fmas`, every dword of a scalar pair and the special sources. `LARP_DPP_ROW_MASK_CONSOLE`: DPP row masks use the console lane. Source larpcity ddeceb8c, egemego.
- `LARP_DECODE_FIXES`: operandless VOP1 (nop, pipeflush, clrexcp) takes no extension dword; a VOP3 `v_cmpx` names EXEC. Source larpcity be8a6e74, YoshiNb.
- `LARP_INLINE_F64_BITS`: an inline float of a 64-bit operand is a double. Source larpcity 2d9f0628, Yahia Kemari.
- `LARP_PAIRS_FIXES`: lane pairs rewrite ballot extracts inside conditional regions and wrap `WAVE_READ_AT` lanes mod 64. Source larpcity ee93df2d, jstBRA.
- `LARP_LANE_PAIRS_NVIDIA`: programs named in `$LARP_BY_HASH_DIR/lane_pairs_nvidia.txt` take lane pairs on NVIDIA hosts (the tiled shadow program that picks its filter for the whole wave). Upstream keys it in code by hash; here a local list. No file, no effect. Source larpcity 28560643, Christopher Pearce.
- `LARP_WIDEN_BARRIER_REFUSE`: wave-wide widening is refused around `s_barrier` in groups of several waves (the translator tries its other forms). Source larpcity 5abd782a, ExzoTikStyle.
- `LARP_OPT_CANON_CMP`: the optimizer treats flipped and swapped comparisons as one. Source larpcity 5a5ff148, ExzoTikStyle.
- No switch: `LARP_LOOP_REPORT` ignores trailing spaces (f8e92431, RedactedMule); larp-shader's tests link on non-Windows hosts (7aca5240, dtoasted), so `cargo test -p larp-shader` runs on Linux.

## Ports 12-11 pm (lc2-qol; source: larpcity, GPL-3.0; on unless set to `0` or `off`)
- `LARP_SAVE_COPY_SPACE`: a game save that has to copy unchanged blobs (hard link not possible) checks free space for all copies first and fails with "storage full" before writing, instead of part way. Source larpcity 64c7f0d3, author Youness El Alami (Altroo).
- `LARP_SAVE_BLOB_SIZE`: a save blob past 4 GiB is skipped or refused (no wrapped size reported to the title). Source larpcity 3a8ea84f, author turnip.
- `LARP_STORAGE_USAGE_ERR`: the title's storage space query fails (and the space prompt is not granted) when the used size cannot be read, instead of counting unreadable files as zero. Source larpcity 944f5b59, author liam-mcelhaney122.
- `LARP_STORAGE_PROMPT_WRITABLE`: the unprompted space request is granted only for bytes writable now (host disk included), not for the quota alone. Source larpcity b86ec277, author cjt42554-crypto.
- `LARP_MANIFEST_SIZE_SAT`: a manifest `SizeMB` too large for 64 bits saturates instead of wrapping to a tiny quota. Source larpcity 1c272a7d, author turnip.
- `LARP_XMEM_MAP_OVERFLOW`: a physical page map whose size or end overflows returns null instead of wrapping. Source larpcity 6d3cdb61, author Assaf112.
- `LARP_DSTORAGE_READ_RANGE`: a DirectStorage file read past the file's end fails at once instead of first allocating the requested size (up to 4 GiB). Source larpcity 9344c6e9, author Yahiake.
- `LARP_DSTORAGE_STAGING_CLAMP`: `LARP_DSTORAGE_STAGING_MB` values past 64 bits clamp to 512 instead of falling back to the title's size. Source larpcity 2e1e2055, author RedactedMule.
- `LARP_BUFFER_EXTENT`: a title buffer whose count times stride overflows, or whose initial data is larger than the buffer, is refused. Source larpcity 8adda889, author Assaf112.
- `LARP_IMAGE_TMP_UNIQUE`: the loader stages its cached title image through a per-process temp name and accepts an identical image another launch already published. Source larpcity 4e2e51ad, author turnip.
- `LARP_MOUSE_PACKET_ATOMIC`: raw mouse movement (both axes) is added and taken as one word, so a poll cannot split a diagonal packet over two stick samples. Source larpcity dc23d758, author mihalij.
- `LARP_PS_SLOT_KEEP`: a native DualSense or DualShock keeps its slot (and its rumble) when a pad in a lower slot disconnects; XInput takeovers release their HID owner first. Source larpcity ab5927c5, author YoshiNb.
- `LARP_XG_TILING_NULL`: GetResourceTiling with a null output array reports the count only. Source larpcity 095bf0e5, author Assaf112.

## Ports 12-12 am (lc3-gpu; source: larpcity/larp, GPL-3.0; on unless set to `0` or `off`)
- `LARP_ALIAS_PAGES_MAX`: the title's alias pool gets 0xFFFF pages (the most its 32-bit count holds) instead of 0x8000; reserved address space only, never committed. Fixes a start-up stop with every quality option at ultra at 4K. Source larpcity 8e21962f (#4585), author gamingwithhomie.
- `LARP_CONSOLE_SAFE`: a console line that cannot be written (closed pipe, full disk) is dropped instead of panicking inside a title hook and ending the run. larp-core `out`, macros in larp, larp-gpu, larp-hle, larp-loader; larp-shader and larp-tracy over `writeln!`. Source larpcity e59310e2 (#2755), author Thiago Diogo (co-author ExzoTikStyle).
- `LARP_SCRATCH_MIDDLE`: a list's scratch buffer grows 256 KiB, then 1 MiB, then 4 MiB chunks (was 256 KiB then 4 MiB); less memory held by lists that need a little more than the first chunk. Source larpcity 7605b386 (#6050), author vanya890.
- `LARP_RESIDENT_ASK`: the emulation of the console's zeroing loops (Intel hosts) asks `QueryWorkingSetEx` about the next 64 pages before it walks the region with `VirtualQuery`; resident read-write runs are answered without the walk and kept per thread. Source larpcity 20517945 (#4991), author startRED. Upstream's numbers (1-18 ms a `VirtualQuery` on an i7-10700K) are theirs.
- `LARP_DSTORAGE_PANIC_GUARD`: a DirectStorage request (or its mip landing) that panics on a worker fails with `E_FAIL` and the worker lives on, instead of dying with its staging held and its lane never closing. Source larpcity 4c51d532 (#4371), author s3lverd.
## Ports 12-12 am (lc3-shader; source: larpcity/larp range 6c5788a7..origin/HEAD, GPL-3.0; on unless set to `0` or `off`; each changes translation output, so the shader cache rebuilds)
- `LARP_CUBE_LEAST_LEVEL`: a cube sample with explicit gradients applies the instruction's least level (`_cl`) to the computed level. Source larpcity 4249fbfa, RomanFama592.
- `LARP_ISA_BITWISE_MODS`: `v_mov_b32` and `v_cndmask_b32` apply abs/neg as sign-bit moves on the bits (denormals and NaN payloads survive). `LARP_CVT_RPI_EXACT`: `v_cvt_rpi_i32_f32` floors the exact x + 0.5 (no f32 rounding of the sum). `LARP_GET_LOD_COORDS`: a level query reads only the spatial coordinates, not an array slice register. Source larpcity d09d7bbb, egemego.
- `LARP_SCALAR_ADD_SCC`: `s_add_i32`, `s_sub_i32`, `s_addk_i32` set SCC to their signed overflow; programs that read it after them were refused before. Source larpcity ebee99cf, DanteP.
- `LARP_RAY_TMIN_CLAMP`: an inline ray query's t min is clamped to non-negative before the order check and TraceRayInline (skipped for a non-negative constant). Source larpcity 9d77f0d4, ExzoTikStyle. `LARP_RAY_EXTENT_BITS`: the ray's extents are ordered on their bits, so subnormal endpoints stay ordered. Source larpcity 3c5225dc, cjt42554-crypto.
- `LARP_IMAGE_G16_ADDR`: GFX10 decode counts `_g16` image derivatives two to a dword and A16 packs only coordinates and lod/clamp/mip. `LARP_DS_WRAP_DATA`: `ds_wrap_rtn_b32` has two data operands. Source larpcity 51043419, byburak3525. Both change instruction lengths when decoding.
- `LARP_TYPED_HEAP_ATOMICS`: a buffer atomic through a heap-picked view the host made a typed 32-bit integer view is emitted typed (uint or sint), others stay raw by branch. Source larpcity 1f9a1a64, Kal0s-design.
- `LARP_F16_RNE_FAST`: f32 to f16 to nearest even by one exact float add and an affine bit move (17 DXIL ops against 42; upstream's count). The rig's `LARP_F16_NATIVE` form wins when live. Source larpcity 4ae1b272, KelboLive.
- `LARP_INT_MEDIAN_BOUNDS`: `v_med3_i32/u32` with a known bound or extreme operand becomes min, max or clamp. Source larpcity 729e24ee, hol0slic3r.
## Ports 12-12 am (vodka3; source: skuza-oss/vodka v0.6.0 to v0.6.2, author skuza-oss unless named, GPL-3.0; on unless set to `0` or `off`)
- `LARP_FENCE_NO_INIT`: a CPU fence wait with nothing in flight no longer starts the host device (the settle looks at the device only if it is already made). Source: vodka 88d765f.
- `LARP_TEX_BLOCK_STREAMING`: streamed-texture heaps are 128 MiB (not 64) when the card budget is 6 GiB or more and 4 GiB is free below the target, 32 MiB when the budget is small; `LARP_TEX_BLOCK_MB=8..256` sets it outright. Fewer heap creations during streaming bursts. Source: vodka 88d765f.
- `LARP_UPLOAD_ARENA_SHARED` and `LARP_UPLOAD_ARENA_AHEAD`: texture upload arenas (32 MiB) are made by one thread while the others wait (up to 2 s) or take a spare, and the next arena is made in the background once a quarter of the current one is cut. Fewer driver allocations on the streaming threads. Not the same as the old per-thread arenas (`=0`). Source: vodka a3afc7a (adapted from iPixzl's fork per its message), author skuza-oss.
- `LARP_PRELOAD_NO_DEPTH` (`0`, `off` or `drawn` = old behaviour): depth-only graphics pipelines (shadow casters) and the culling and decoration-bake pipelines stay resident after warmup, not only the ones earlier runs drew, so their first draw does not wait for a build. Kept only while Windows commit headroom and free RAM are over 4 GiB (2 GiB for the culling and bake ones). Upstream measured about 18k pipelines, about 15 s more startup and about 600 MB RAM (its numbers). Only the auto and off modes of upstream's switch are ported. Source: vodka 7240810, author skuza-oss.
- `LARP_ALIAS_FLOAT_SPLIT`: in the alias pool, a full-precision float storage texture and a packed-float target that share only part of their console bytes are kept apart on the host (fixes the blue fringe along shorelines, #443 / #322). Only the placed packer is ported: the rig has no tiled alias layout. Source: vodka f66e98a, PR #443 by rison1337, committed by skuza-oss.
- `LARP_HITCH_MS` (default 65; `0` = off): when a frame interval is this long or longer, the log says how long the present, frame generation, submission preparation, GPU waits, frame waits and pipeline waits took in it (the times overlap across threads and are not a sum). Diagnostics only. Reduced to six of upstream's ten slots: the rig has no deferred list translation, no direct heap feed wait and no Reflex slot. Source: vodka 360e65a (its notes credit recompdev/tequila), author skuza-oss.
- `LARP_MIPS_READ_POOL`: the transient buffers a streamed texture read lands in come from size classes kept after use (up to 128 MiB), not a new zeroed allocation each time, and the storage queue writes each such destination whole (what a request does not bring is zeros). Takes the zeroing and page faults off the reading thread. Source: vodka a3afc7a (dstorage part there too), author skuza-oss.
- `LARP_TEXTURE_ALLOC_INFO_CACHE`: the device's answer to "how big is a texture of this description" is kept (keyed on every field of the description, 16384 kept), and a placed texture's size comes from the allocator's own placing instead of a second device query. `LARP_TEXHEAP_FAST_SEARCH`: the texture heap allocator's worst-case search looks only in the free lists that can hold the texture (same answer, less walking). Source: vodka a3afc7a, author skuza-oss (its message credits iPixzl's fork).
- `LARP_ASYNC_RESIDENT`: a new read-only title texture (no target, depth or unordered flag) that is committed is created not resident and made resident by the paging queue; every host queue submission waits for pending textures on the GPU (all 18 submit sites go through `residency::execute`), and a view written in place waits on the CPU for its texture. The creating thread no longer waits for paging. Falls back to the old resident creation if the device refuses. Risk: a submit site that bypasses `residency::execute` would read a texture still paging in; A/B this one first. Source: vodka a3afc7a (adapted there from iPixzl a0267cf), author skuza-oss.
- `LARP_GPU_DETILE`: large block-compressed 2D mips that the CPU would detile are detiled by a small compute pass on the GPU instead, into a pooled scratch buffer (bounded), then copied into the texture; other mips keep the CPU path. `0` or `off` keeps every mip on the CPU. Runtime only; the helper shader is an internal one, not a title pipeline. Source: vodka 682ed12 (vodka port of larpcity PR 5479), author skuza-oss; the lc3-gpu agent owns larpcity's own version, so check for a clash if that lands.
## Ports 12-12 am (lc3-qol; source: larpcity/larp range 6c5788a7..origin/HEAD, GPL-3.0; on unless set to `0` or `off`)
- `LARP_ICACHE_FLUSH`: the instruction cache is flushed after a generated thunk is made executable (replay, call-after, hook and TLS thunks). Source larpcity 0734aa20 and b5a0d360, vanya890.
- `LARP_CRASH_STDERR_SAFE`: a panic or crash report goes to the crash log first and to stderr best effort, so a full or closed stderr cannot lose it. Source larpcity 08ecc819, vanya890.
- `LARP_CRASH_REGS`: an unhandled access violation also logs the faulting instruction bytes and the memory around each register that points at data. Logging only. Source larpcity 158d0e03, gamingwithhomie.
- `LARP_SETTINGS_BOM`: a byte order mark no longer hides the first key of settings.ini. Source larpcity ae0c39c2, Kal0s-design.
- `LARP_DSTORAGE_PANIC_GUARD`: a DirectStorage request (or its mip landing) that panics fails with E_FAIL instead of killing its worker and leaving its lane stuck. Source larpcity 4c51d532, s3lverd.
- `LARP_WHEEL_KEYS_LB`: at the wheel, the horn, radio and headlights keys keep their on-foot action while the item wheel key (LB, Tab) is held, so Tab + Q switches the wheel's panel. Source larpcity 9ec54bdb, gamingwithhomie.
- `LARP_LEAN_GAMEPLAY_CAM`: Shift and Ctrl lean only with the gameplay camera; in the cinematic camera they keep their bindings (Classic PC Ctrl is B) and the move keys keep the left stick. Source larpcity e497c54e, gamingwithhomie.
- `LARP_PROMPTS_PAD`: `LARP_PROMPTS=pad` means the stock Xbox prompts. Source larpcity 482e8b0c, BeegSchmooze.
- `LARP_ACHIEVEMENTS`: the title's achievement progress updates are read from its token request and kept (highest per id) in achievements.txt beside settings.ini; no network, the token request still fails as before. Source larpcity 2566fff2, zorde23.
- `LARP_ZIPLOGS_DECODE`: the F6 / zip-logs zip takes UTF-16 and code-page logs, decoded, instead of leaving them out. Source larpcity e374938e and e159c3a7, Kal0s-design.
- `LARP_ZIPLOGS_EXTRA`: the zip also takes BUILD.txt, `*.txt` beside the logs and the pipeline note lists. Source larpcity 024ad179, gamingwithhomie.
- `LARP_VEHICLE_LOG_INFO`: the change-only seat and cinematic-camera lines are info, so a release play.log has them. Source larpcity f4947489, mihalij.
## Ports 12-12 pm (lc4-b; source: larpcity/larp range 044035b9..origin/HEAD, translator and shader cache, GPL-3.0; on unless set to `0` or `off`)
- `LARP_DIRECT_BITCODE`: the DXIL bitstream writer keeps its words straight as bytes, not as u32s copied to bytes at the end. Same bytes out (NOT_IN_KEY). Source larpcity f2cb0c1d, ilovetoscam (co-author ExzoTikStyle).
- `LARP_DOT4_I8`: `v_dot4_i32_i8` and `v_dot4c_i32_i8` are lowered (byte extracts, float multiply-adds, one convert, wrapping add); programs using them were refused before. Source larpcity 9e562c07, Weslley Couto (Ueslii), from the VIctory rdna1 fork.
- `LARP_PANIC_RECOVER`: a panic in a shader translation is cached as that shader failing, and a panic while making a pipeline marks it unavailable and wakes its waiters, so neither takes a worker (or the title thread asking) down; the translator's thread-local mode flags are restored when a panic unwinds. Source larpcity cf0996a2, mihalij.
- `LARP_WARM_MANIFEST_ALIAS`: `LARP_ALIAS_SHARE` is left out of the warm manifest's identity (it picks backing memory, not a pipeline description), so trying it on and off keeps the manifest. Off leaves it in as before. Source larpcity 47cffcc3, mihalij.
## Ports 12-12 pm (lc4-a; source: larpcity range 044035b9..origin/HEAD, GPL-3.0; on unless set to `0` or `off`)
- `LARP_LIT_TILES`: with an output wider than 4096 pixels (5120x1440 at native or DLAA) the render size is held to 4096 pixels a side, because the title's tiled lighting lists 256 tiles at most and the right side was dark. Output at or under 4096 is unchanged. Source: larpcity b6326a02, jfm1894 (committed by Jeff Mitchell).
- `LARP_DSTORAGE_LEN_ONCE`: a DirectStorage file's length is asked of the host once and kept, not before every read (the range check). Source: larpcity 3771517c, LloydNicholson (committed by yahiake).
- `LARP_UPLOAD_EPOCH`: the texture upload queue's byte count stays right when a texture's memory is released while it is being read: a released read reserves nothing, and its undo cannot take bytes reserved after a drain. Source: larpcity aad14254, as committed upstream (settle_reading was already in the rig).
- `LARP_BLAS_BUFFERS_ONCE`: a buffer shared by many BLASes is held once while the live arrays are built (no AddRef and Release for each BLAS). Source: larpcity 559c45bc.
- `LARP_CRASH_DUMP` (`small` default, `full`, `0` = none): an unhandled exception writes a minidump beside the crash log (about 250 MB small, upstream's figure; the newest 3 complete dumps are kept). The dump is written by a parked thread from a copy of the exception data. `full` can be over 10 GB. Source: larpcity 83dd1af6, vanya890 (based on #1832 by smacket-dev).
- No switch: off-words (`OFF`, `Off`) are read case-insensitively by the gpu crate's switch reader, `LARP_BYTE_VIEWS` and the DualSense switches (`LARP_DS_TOUCHPAD`, `LARP_DS_PLAYER_INDEX`, `LARP_DS_LIFECYCLE`). Only widens what turns a switch off. Source: larpcity d2713d0a.

## Ports 12-13

- `LARP_PERMLANE_LANES` (default on, `0`/`off` restores; in `SWITCHES`, so the shader cache keys on it): `v_permlane16` / `v_permlanex16` count as code that reads other lanes, so a console wave64 program using them gets the console's wave size and lane order. Source: larpcity 45ed524c, Yahia Kemari (github yahiake), GPL-3.0. Upstream's tests are not ported (their fixture file is not in the rig).
- `LARP_MENU_FAST_PAINT` (default on, `0`/`off` restores the per-pixel painting): the new-look F10 menu paints the same pixels with row copies, span fills and a word-at-a-time BGRA to RGBA. Source: larpcity 35b5a06d, Antoan Peychev, GPL-3.0. Upstream's "skip the menu under the reset question" part is not ported (the rig's menu has no reset question). Upstream numbers (theirs, not ours): 3.5x faster at 4K.
- `LARP_COMPARE_COALESCE` (default on, `0`/`off` restores one compare dispatch per declared range): pieces of one buffer declared by several ranges share one GPU compare (and in-flight fetch) run. Source: larpcity 336c1906, Xyzstk, GPL-3.0. Upstream's GPU hardware test file is not ported.
## Ports 12-13 (v5)
- `LARP_FMA_SPLIT` (on; `0` restores `FMad`): the console's fused f32 multiply-adds (`v_fma_f32`, `v_fmaak_f32`, `v_fmamk_f32`, `v_fmac_f32`) are a multiply then an add instead of DXIL `FMad`. Part of the shader cache key, so every shader translates again once. Source dilih-stable 1.4 fc49d61 (Claude_9800x3d_5080_32gb, from the bandaid larp fork), GPL-3.0.
- `LARP_D3D_BG_IDLE` (on; `0` or `off` restores; `driver` also lowers unnamed driver compiler threads): the driver's "D3D Background" compile threads run at idle priority. Adapted: on unless `LARP_NO_BG_SHADER_WORK=1`. Source dilih-stable 1.4 fc49d61 (found by cRxw21), GPL-3.0.

## Ports 12-13b (d6)
- `LARP_LOOP_EXIT` and `LARP_JOIN_EDGES` (default on for every card, `0`/`off` restores; before, on only for AMD cards on Windows; in `SWITCHES`, and the cache key holds their value as the host takes them, so shaders translate again once): a loop whose back edge is its own block leaves through the loop's exit at its limit, and empty edge blocks are left out of the module. Source: RicerBoy/DropItLikeItsHot b01eee1 (dilih-stable 1.4.1, Claude_9800x3d_5080_32gb); the switches are cool_fox 6becc5fc2 and 1e316adbe. GPL-3.0.
- `LARP_MESH_EXACT` (default on, `0`/`off` restores the declared maxima; already in `SWITCHES`): mesh programs tell the host their own vertex and primitive counts. Source: DILIH b01eee1 (Claude_9800x3d_5080_32gb) turned on vodka's (skuza-oss) switch; the rig's live mode is the GIMZZY 3.0.0 port. GPL-3.0.
- `LARP_VODKA_SHADERS` (default on, `0`/`off` leaves such files unread): `<hash>.<stage>.vodka.dxil` files in the shader-replace folder are read after the plain file of their program and take its place (or are the program's replacement). The `.fast` twins of `LARP_FAST_REPLACE` are not ported. Source: DILIH b01eee1 (Claude_9800x3d_5080_32gb), replacements from skuza-oss/vodka. GPL-3.0.
- `LARP_NARROW_INDIRECT` (default on, `0`/`off` restores): the title's barriers that order execute-indirect keep their own scopes (not widened to the clamp's compute read); the clamp records its own wait (`Wait::ClampBefore`) before its dispatch. Adapted to the rig's barrier module (no Loom); `LARP_CLAMP_WAIT_NARROW` and `LARP_SYNC_AFTER_COPY` not ported. Source: DILIH b01eee1 (Claude_9800x3d_5080_32gb), from the Atlas package's Loom C24 / C15 G1 (ciips/ATLAS, WhoTookCiips). GPL-3.0.
## Ports 12-13b

## Port Dec 15 (deep-dive-13: device-removal advice, larpcity/larp PR #6875)

Source: larpcity/larp pull request 6875 (gamingwithhomie, GPL-3.0-or-later), adapted behind `LARP_TDR_ADVICE` (on unless `0`/`off`). Log text only on the device-removal path; no shader-cache impact. This tree had no removal-time TDR advice and its shader heap is a driver-profile bit set at startup by `nvprofile::apply` rather than an upstream MiB size, so `crate::nvheap` records the startup outcome (set, written, refused) and the host removal path calls `crate::tdr::note_host_removal()`. A longer TdrDelay is advised only for hung/reset/unknown reasons; other reasons say it is not expected to help. Pure tests: reason classification, registry value parsing, switch parsing, shader-heap note text. Not tested live.

## Port Dec 15 (deep-dive-13: copyback source retention, larpcity/larp PR #6889)

Source: larpcity/larp pull request 6889 ("fix(gpu): retain copyback sources until submission completion", ExzoTikStyle, GPL-3.0-or-later), adapted to Causeway's older `copyback` shape behind `LARP_COPYBACK_RETAIN` (on unless `0`/`off`). No shader-cache impact (`crates/larp-shader` untouched).

- `LARP_COPYBACK_RETAIN` (default on; `0`/`off` restores the old behaviour exactly): `copyback::Back` becomes `(Arc<Kept>, Option<Arc<HostTexture>>, frame)`; `buffers::written` builds backs with the source and `UNSENT`, `buffers::record`/`not_recorded` read the source from the back (`not_recorded` requeues it whole, as before), `buffers::sent` stamps the frame into the back, and `behind` defers via `deferred(kept, retain_sources())` -- on keeps the source in the deferred back until `copyback::ran` drops it after counting, off strips it there so it drops at recording as before. `Resource::drop` forgets the copyback buffers before taking `host.made` and retiring the host copy when on (the late forget is then skipped); when off the early forget is skipped and the late forget after retirement runs exactly as before. Adapted: Causeway's `behind` has no upstream `Behind`/`scope` submission struct (it returns the list and defers onto the last run directly), so upstream's `textures_recorded` helper folds into the local `deferred` step; and there is no `host::pix_test_support::mock_host_list` here, so upstream's recorded-copy test drives `written`/`sent`/`ran` directly (child-process isolated for the process-wide first-copy queue) instead of landing a mock list. Tests: switch parse, deferred keep/strip, `recorded_copy_owns_source_until_it_has_run`, and `retirement_excludes_only_the_released_first_copy` (real `Resource::drop` into a test probe at the retire boundary). Not measured live yet (no game run here): live check is a session with read-Mapped textures being released, on versus off, watching for faults on the readback path and the copies-back account line.

## Ports Dec 15 (deep-dive-13: larpcity PR #6894 DLSS input guards; PR #6893 evaluated, skipped)

Source: larpcity/larp pull requests 6894 and 6893 (gamingwithhomie, GPL-3.0-or-later). No shader-cache impact (`crates/larp-shader` untouched).

- `LARP_DLSS_INPUT_GUARDS` (default on, `0`/`off`/`false` restores): adapted, not cherry-picked. `crates/larp-gpu/src/dlss.rs` gains the pure `feature_render(max_render, render, output, guards_on)`: with the guards on it is the context's largest render size held to the output and never below the dispatch's render size (upstream's `feature_render`); off it is the old per-axis largest of context and dispatch, byte-for-byte the previous `wanted_render`. The dispatch asks through `dlss_input_guards()` (read once, logged via `said_switch`), so both Super Resolution and Ray Reconstruction feature requests take the clamped size, as upstream's single `wanted_render` site does. Upstream's pre-exposure guard (`usable_pre_exposure`: finite and above 0, else 1) is already in this tree and predates this port: `sanitize_scalars` sends exactly that (plus its frame-delta half), so it is left unconditional in both switch states rather than re-gating an older fix behind this port's switch; upstream's pre-exposure test cases are added against `sanitize_scalars`. Tests: upstream's four `feature_render` cases, the guards-off old sizes, the pre-exposure cases, and the switch parse. Not measured live yet; upstream's own runs found neither guard fires on their title/PC, so this shows no regression there, not the fix in action.
- Skipped, with evidence: PR #6893 only changes the default of upstream's existing midframe pacer (`midframe_decide`/`midframe_on` in upstream `dlssfg.rs`, on for native Windows too) behind `LARP_FG_MIDFRAME`. This tree has no such pacer to default: there is no `midframe_on`, `midframe_decide`, `Midframe` or `graphics_queues` anywhere in `crates/` or `apps/`, and `LARP_FG_MIDFRAME` is read by no code (it appears only in the warm-manifest runtime-knob list in `pipeline/manifest.rs`). `LARP_SL_MIDFRAME_WAIT_BOUND` does not cover it either: that switch only bounds this tree's pace-from-made anchor wait (docs/switches.md), a different mechanism from upstream's GPU-work-midpoint insertion. Porting #6893 would mean porting the whole upstream midframe pacer first, which is a different change; the manifest knob stays as a harmless no-op name until then.

## Ports Dec 15 (deep-dive-13: HLE/format fixes, larpcity PRs #6905 and #6906)

Source: larpcity/larp pull requests 6905 ("fix(hle): reject XGameSave blobs that change length during a read") and 6906 ("fix(formats/xma): fix quantization step 5-bit boundary and premature-EOF handling"), both ExzoTikStyle (GPL-3.0-or-later), adapted to Causeway's older shapes behind `LARP_XGAMESAVE_READ_LENGTH` and `LARP_XMA_DECODE_FIX` (both on unless `0`/`off`). No shader-cache impact (`crates/larp-shader` untouched).

- `LARP_XGAMESAVE_READ_LENGTH`: Causeway's `xgamesave.rs` had the same `read_blob` upstream fixes (metadata length checked for `u32::MAX`, then an unbounded `read_to_end` into capacity `len`), so the extraction maps directly: `read_blob_from(reader, expected_len, dir, name)` with the fallible reserve, one-probe-byte `take`, length-equality refusal and once-logged warnings. Adapted: the old body is kept verbatim as `read_blob_legacy` for the off path (including its per-call too-large warning, where the on path logs once), and the deterministic resize hook (`resize_after_metadata`, cfg-test thread-local) learned from upstream's tests drives sync and async resize tests through Causeway's `Provider`/`container`/`commit` helpers with its own scratch folders instead of upstream's `crash_tests::scratch`. Scope note: `read` is only reached through `read_blob` when `LARP_SAVE_BLOB_SIZE` is on (the caller's gate, unchanged), so with that off both new-switch positions take the old `fs::read` path. Tests: `read_tests` (exact/empty, truncated, grown, bounded consumption of 4 for expected 3, `u32::MAX+1` refused before reading, legacy whole-file read, sync/async second-handle resize leaving count and output untouched). Not measured live yet (needs a save blob resized mid-read in a live run; healthy reads are byte-identical).
- `LARP_XMA_DECODE_FIX`: Causeway's `xma.rs` had the same inline loop in `Decoder::subframe` (strict `b.pos + 5 < b.end`, reused `step` variable), so `decode_quant_step` extracts cleanly; the old loop is kept verbatim as `decode_quant_step_legacy` for the off path, and the stereo-modifier `checked_add` and dequantisation saturating/checked exponent are branched on the same switch so off restores the old arithmetic exactly. Adapted: `larp-formats` is a pure crate with no `larp-core` dependency (adding one would pull its allocator/logging stack into the decoder), so the switch reads the environment once into a `OnceLock` through a local `switch_value_on` with `larp_core::switch_on`'s exact semantics. The switch is read per subframe through that cached `OnceLock`. Upstream's packet/decoder-level tests are not ported: they build packets against upstream's `channel_transform` bit layout, which differs in this tree, so instead the extracted helper is tested directly (exact boundaries with decoys, multi-chunk, premature EOF, long streams) plus the legacy boundary values (`-32` -> 90, `31` -> 152 at the exact boundary) that pin the off path. Tests: `quant_step_*` and `xma_decode_fix_switch_parse` in `xma.rs`. Not measured live yet (no real-time console playback or external .xma files here; healthy streams with trailing bits decode identically -- pinned by the legacy-agrees-with-fix cases).

## Port Dec 15 (deep-dive-13 impl-2746: VODKA PR #2746 DLSS-G warped inputs)

Source: skuza-oss/vodka pull request #2746 ("give DLSS-G the warped camera's depth, vectors and constants in Frame Warp", GPL-3.0-or-later; ported upstream from tomk134/vodka-fw Build 30), adapted to Causeway's older framewarp/dlssfg shapes behind `LARP_FRAME_WARP_FG_ALIGN` (on unless `0`/`off`/`false`/`no`). No shader-cache impact (`crates/larp-shader` untouched).

- `LARP_FRAME_WARP_FG_ALIGN` (default ON; `0` restores the exact old choice): `framewarp::generation_path(refused, inputs_refused)` picks the new `WarpPath::WarpedInputs` when align is on, inputs were not refused and NGX has not failed; otherwise `LARP_FRAME_WARP_FG_FIELD` decides as before (pure `for_generation_aligned` + tests, same parse as FG_FIELD). `record_warp` splits into `plan_warp` (prediction + engine readiness, unchanged body) and `record_planned` (the commands), so the direct and both old DLSS-G paths record identically through `record_warp`. In `streamline_frame` the presenter/HUD-less picture and the whole-present gate move before the constants (Causeway's `whole` gate, which upstream has inline elsewhere, suppresses planning on menus/centred/exposure/stretched presents exactly as before), everything fallible for the new pass (formats, pass PSO, textures, a free descriptor slot) is readied before the constants via `reproject::Reproject::ready`, and a refusal logs once and falls back to the field path until a resize (`Presenting::inputs_refused`, reset with the field state in `before_resize`). On the aligned path the constants name `fg_view` (the planned target): axes/position, near/far/fov/aspect, and clip-to-previous matrices against the camera told for the preceding present (Causeway's explicit `clip_to_clip_of` pair stands in for upstream's `set_history`, and Causeway's resume-reset `reset` -- a superset of upstream's `inputs.reset || earlier.is_none()` -- still drives both the constants and the predictor, so switch-off keeps Causeway's exact reset behaviour). The accepted earlier frame stored is `fg_view`, so a following aligned frame chains warped-to-warped. The new `framewarp/reproject.rs` compute pass (upstream file, following Causeway's `margin.rs` fence-leased-slot pattern) re-projects depth to the target camera and vectors from the warped picture to the preceding warped picture (identity when a frame is shown as rendered after one shown as rendered, which then tags the title's own inputs); its outputs are tagged in place of the title copies in the same rest state and extents, retired to the present's fence, and no distortion field is tagged on this path. The warp keeps its translation here (`WarpPath::radius` is 0 only for `RotationField`), so `LARP_FRAME_WARP_ORBIT` applies under FG on this path. Predictor v2 is untouched: `plan_warp` is the same prediction call `record_warp` made. Tests: align parse + path-choice matrix + radius in `framewarp.rs`, warped-picture consumption in `dlssfg.rs`. Not measured live yet (no GPU run here): live check is DLSS-G 2x+ with Frame Warp on, steady mouse/stick pan -- generated frames should step evenly through the turn versus `LARP_FRAME_WARP_FG_ALIGN=0`; watch the `DLSS-G input re-projection targets created` line (once per input size) and `fg_align=true` in the camera-tuning line.

## Port Dec 15 (deep-dive-13: out-of-process crash dump, larpcity/larp PR #6904)

Source: larpcity/larp pull request 6904 ("fix(loader): write the crash dump from outside the crashing process", gamingwithhomie, GPL-3.0-or-later), adapted to Causeway's older `crates/larp-loader/src/crash_dump.rs` and `apps/larp/src/main.rs` shapes behind `LARP_CRASH_DUMP_OUT_OF_PROCESS` (on unless `0`/`off`/`false`/`no`). No shader-cache impact (`crates/larp-shader` untouched; the switch is runtime-only and normal runs are unchanged, only the crash path differs).

- `LARP_CRASH_DUMP_OUT_OF_PROCESS` (default ON; `0`/`off` restores the old behaviour exactly): the parked `larp-crash-dump` thread keeps its snapshot copy and now also the faulting thread's `EXCEPTION_POINTERS` address; it starts this same program as `larp crash-dump kind=... pid=... thread=... pointers=... out=...` (`CreateProcessW`, no window, no inherited handles) and waits a bounded time. The helper is dispatched in `main` before the CPU guard, the log, the D3D12 choice and the profiler (this tree parses the command line first thing in `main` for it, where upstream parses after them), opens the crashed process with query/read/dup-handle access, reads the exception there (`ClientPointers`), and writes with the same `Kind::flags()` as before. The `.part` is named `.dmp` only when the helper exits 0 with a non-empty file (`settle`: rename, remove, or leave a still-writing helper alone). Past its limit (2 min `small`, 20 min `full`) the helper ends the crashed process with the exception's code. The helper serves only another instance of this same program: it refuses its own pid and any process whose full image path differs from its own (case-insensitive), before writing anything or opening a terminate handle. Upstream's opt-out name `LARP_CRASH_DUMP_INSIDE=1` is inverted to this tree's default-on name, so `0`/`off` here is the old in-process path; Wine (no `larp_core::wine` in this tree, so a local ntdll `wine_get_version` check in `crash_dump.rs`) and a helper that does not start also keep the in-process dump, with its old hang risk. `apps/larp` has no upstream `nv-profile`/`tdr` commands, so the hidden-subcommand test checks this tree's `nvprofile` instead. Tests: command-line round trip and quoting, refused/incomplete requests, whole-only naming, a dump of a child process from outside (exception thread and code checked), the whole path through the helper with the test binary as helper, refusal of another program and of its own pid, the switch parse, and the hidden subcommand in `apps/larp`. Not measured on this PC yet: no crash of the game was run here (and none may be); live check is a crash with the switch on (dump written, process ends) versus `0` (old in-process dump), plus a security-product machine where the second process start might be blocked (which falls back inside).

## Port Dec 15 (deep-dive-13: VODKA DLSS-G off-hold, pull request 2725)

Source: skuza-oss/vodka pull request 2725 ("fix(dlssfg): hold DLSS-G off a few presents before re-enabling (quick off/on stall)", open, GPL-3.0-or-later; upstream's own evidence is code-inferred from reports, not a measured run), adapted to Causeway's `dlssfg.rs` behind `LARP_FG_OFF_HOLD` (on unless `0`/`off`/`false`/`no`). No shader-cache impact (`crates/larp-shader` untouched).

- `LARP_FG_OFF_HOLD`: `streamline_off` (the wanted count going to off) and the stuck detector's plain retained toggle arm `SL_OFF_LEFT` (3, upstream's length); at the switch-on in `streamline_frame`, while the count remains the present is shown without generation (continuity cleared, `SL_GIVEN_LAST` cleared) and no `dlssg(true)` call is made. Adapted: upstream sets the hold on `SL_WAS_ON` going false and on a successful immediate `dlssg_rearm`; Causeway has no `SL_WAS_ON`, and its rearm (`LARP_SL_REARM_RELEASE`, off by default) is a pending cycle spanning presents that owns the next switch-on, so neither arming nor holding applies to it (guarded by `rearm_pending()`). Presents turned off by the per-present off paths (no world/camera/inputs, plain read-back) neither arm nor count down the hold, as upstream's paused-for-frame branch is the count-off site. Tests: `the_fg_off_hold_counts_down_present_by_present` (pure arm/step/parse). Not measured live yet; live check is the bed lie-down / alt-tab reports: generation should return within a few presents instead of sticking at output == base fps. The other deep-dive-13 VODKA items of this batch (3ab56a90f, 17b0a519, 2ee84de3, 7e1129419, PR 2726) needed no code: see the impl report for the per-item evidence.


## Ports added after v1.4.25 (15 December 2026)

These ports are in layer v35 unless noted. None of them touches `crates/larp-shader`, so no shader-cache rebuild is needed; every switch restores the old behaviour when set to `0` / `off`.

- **larpcity #6897 (ExzoTikStyle, GPL-3.0-or-later) — Reflex state gate and latency telemetry, `LARP_REFLEX_STATE_GATE` (default on) + opt-in `LARP_LATENCY_REPORT`.** `slReflexGetState` is now optional, so its absence no longer disables Streamline setup. Streamline Reflex calls are serialized with a `try_write` gate around state reads (a busy gate skips the sample), a gate read plus `REFLEX_DIRECT` around sleep and option changes, and a gate read around PCL markers. The existing opt-in 5-second latency report adds per-stage count/average/max lines (sim, submit, driver_present, gpu, total) and, from the 7232ca9 follow-up, a queue stage from the OS queue timestamps when a valid pair exists; invalid pairs are skipped per stage. Adapted to Causeway's single `Report` path. Tests cover queue-only frames, mixed frames, invalid pairs and watermark dedup; not measured live.

- **larpcity #6887 (ExzoTikStyle, GPL-3.0-or-later) — ray tracing update revalidation and fallback span reacquisition, `LARP_RT_UPDATE_REVALIDATE` (default on).** Update jobs re-check their source reservation when recorded (same-address and update-compatible layout), reserve only the bytes the source needs, record ordered refusal markers so a refused later job cannot remove an earlier valid one, size the index decode buffer for empty packed indices (`Job::index_len`), and reacquire fallback block spans bounded by the title range. Adapted from upstream head a1acea10; Causeway has no `Kept` cached-index tie-in and keeps its refit-lease routing. Switch is runtime-only in the warm manifest. Tests cover batch-order refusals, mixed BL/TL runs, reservation-after-marker and empty bindings; not measured live.

- **larpcity #1955 (HolyRoses, GPL-3.0-or-later) — APU stream and XMA buffer retention, `LARP_APU_RETAIN` (default on).** Deactivated APU streams return to bounded per-channel buckets and are reset on reuse; XMA sample buffers use a lazy pool bounded by the context count and are cleared on context release. Float-mode behaviour is unchanged (the later merged upstream diff touches only `apu.rs` and `audio.rs`). Tests cover bucket reuse, bounds, reset and pool reuse/release; not measured live.

- **larpcity #6901 (ExzoTikStyle, GPL-3.0-or-later) — late partial MEM_COMMIT on 64 KiB placeholder ranges, `LARP_XMEM_LATE_COMMIT` (default on).** A later partial `MEM_COMMIT` inside a reserved placeholder range replaces the placeholder gaps it spans (commit-only requests use the implicit path; fixed reserve+commit and explicit `MEM_REPLACE_PLACEHOLDER` keep host collision and exact-placeholder semantics). A failed partial commit re-decommits newly committed spans, restores protections, returns gaps to placeholders in reverse order and restores the failing Win32 error for clean retry. Switch is runtime-only in the warm manifest. Tests cover reserve collisions, injected span/protection rollback and view-failure rollback; not measured live.

- **larpcity #6911 (ExzoTikStyle, GPL-3.0-or-later) — DXGI non-local memory pressure, `LARP_CARD_NONLOCAL_PRESSURE` (default on).** Each memory look keeps both local and non-local DXGI segments; on a known discrete adapter at 95% or more shared use, placement is capped at 75% local once use-before-request reaches 75%. UMA/unknown adapters never tighten; the 8 GB headroom and split kept-drop rules from #6865 are preserved. Adapted to Causeway's `pressed`/`may_place` cap. Tests cover thresholds, crossing within a look and guard cases; not measured live.

- **VODKA #2817 (skuza-oss/vodka, GPL-3.0-or-later) — idle command-list card-note release, `LARP_THIN_LIST_RELEASE` (default on).** Causeway has no `list/thin.rs` pool; its missing piece was `HostList::clear`, which dropped most pins but not `card_fills`/`card_declared`/`card_closed`, so an abandoned recording could pin host copies past a reset. `list::drop_card_notes` now clears those notes from `clear()`; submitted path unchanged. Pure tests cover the pin release and legacy behaviour; not measured live.

- **VODKA #2808 (skuza-oss/vodka, GPL-3.0-or-later) — separate 4K UI plane and single-plane warp guard, `LARP_FW_UI_PLANE` (default on).** On 3840x2160 outputs, Frame Warp gives the UI its own plane (with a 128 MiB budget when legacy UI is off) and refuses to warp single-plane frames on both the direct and DLSS-G paths, with the status line saying why. Adapted to Causeway's `settings.rs`, `hooks.rs`, `host.rs`, `dlssfg.rs` and `framewarp.rs` shapes; only exact 3840x2160 gets the same-size plane. Tests cover the plane choice, budget and guard; not measured live.

- **VODKA #2834 (skuza-oss/vodka, GPL-3.0-or-later) — inline heap-span endpoints under the heap lock, `LARP_HEAP_LOCK_ALLOC` (default on).** `SpanEnds` keeps the outer bound and count inline and allocates tree nodes only for interior endpoints, avoiding per-span map allocations while recording. `0` restores the two `BTreeMap` bookkeeping unchanged. Model and promotion tests included; not measured live.

- **VODKA #2826 and #2840 (skuza-oss/vodka, GPL-3.0-or-later) — grouped DirectStorage cache writes and active wheel anchor.** `LARP_DSTORAGE_GROUP_WRITES` (default on) drains up to 32 queued cache entries per group, groups small records toward 256 KiB, direct-writes larger payloads, writes one index per group and publishes only after both land; `0` restores the old `write_one` loop. `LARP_WHEEL_ANCHOR_ACTIVE` (default on) creates PC weapon-wheel mappings only from an active `INPUT_JUMP` binding; `0` restores the old first-inactive scan. Upstream #2830 (ultrawide below-image allocation) was skipped: this tree has no `larp-ultrawide` patcher crate. Tests cover byte equality, group caps, failed-group handling and anchor choices; not measured live.


## Ports 15 December 2026 (second batch after v1.4.25)

None touches `crates/larp-shader` (no shader-cache rebuild); every switch restores the old behaviour at `0` / `off` unless noted. All are not measured live here.

- **larpcity #6916 (gamingwithhomie, GPL-3.0-or-later) — light sharpen by default, `LARP_SHARPEN_UPSCALED` (default on).** `sharpen::DEFAULT` becomes 0.2 when no explicit sharpening strength is configured (`sharpening_default_text` in the F10 menu follows the switch). Explicit settings-file / `LARP_SHARPENING` values stay in both positions; `off` remains a choice. Upstream's env-vars doc has no counterpart here; documented in `docs/switches.md`. Tests cover unset/explicit strength parsing and menu text; not measured live.

- **larpcity #6918 (Logan1h, GPL-3.0-or-later) — HDR10 PQ and scRGB f16 capture readback, `LARP_CAPTURE_HDR10_PQ` (default on).** Adds `Texel::Rgb10Pq` and `Texel::Rgba16F` for captures and photos: PQ EOTF to BT.2020 to BT.709 with ACES-to-sRGB tonemapping, binary16 decode, per-texel byte stride, and format gating via `Texel::for_capture` (X8 stays refused for captures as before). 8-bit captures keep the old save path byte-for-byte; `0` restores the old crude 10-bit photo reading. Adapted from upstream's newer `save_as_with`/`png_rows_encoded` plumbing to Causeway's half-size `save_as` and `Texel` shape. Tests cover gating, PQ, half-float decode and photo rows; not measured live.

- **larpcity #6921 (tasoby, GPL-3.0-or-later) — map drag release outside the window, `LARP_MAP_DRAG_RELEASE` (default on).** Causeway has no `mapmouse.rs`; `Ui::drop_released(wparam)` in `menumouse.rs` clears held LMB/MMB bool state and RMB on the map-only `WM_MOUSEMOVE` arm, closing the between-polls gap when the button is released outside the window. X buttons untouched; `LARP_MAP_ACTIVITY_ATOMIC` does not exist in this tree (Causeway uses `MAP_CURSOR_ACTIVE` and poll-time pad clearing, unchanged). Pure outside-release tests and launcher checks pass; not measured live.

- **VODKA #2843 (faisalkindi, GPL-3.0-or-later) — stale root CBVs and heap metadata, `LARP_ROOT_BIND_VALID` (default on).** Root CBV reads validate the address (zero and misaligned addresses rejected) in both bind helpers and the direct CBV bind; `root_view` returns a `Result` so GPU-owned or no-scratch failures stop the draw instead of uploading stale CPU contents; missing stride/shift heap metadata drops the draw. Promoted CBV/SRV paths and hardware tests had no counterpart here and the existing `LARP_ROOT_CBV_ZEROS` unset-CBV behaviour stays. Tests cover read/address validation and metadata drops; not measured live.

- **VODKA #2858 (Ki4o112, GPL-3.0-or-later) - pager release epochs and diagnostics, `LARP_PAGER_EPOCH` (default on).** Pure `epoch_of`/`notify_range` helpers count a full pager release once per waiter (budget signal unchanged) and the Frame Warp missing-DLL status line is shortened; upstream's texevents `texture_threads` interface is absent here and not ported. Pager backoff tests (including four new release-epoch cases) pass; not measured live.

- **VODKA #2892 (skuza-oss/vodka, GPL-3.0-or-later) - release stale ray tracing tables between builds, `LARP_RT_TABLE_RELEASE` (default on).** The once-per-second host sweep now also calls `rt::trim_live_tables`: a `Live` table already obsolete at the previous sweep (its `BOTTOMS` generation is older than both the previous and the current sweep generations) is taken out of the cache with a non-blocking `try_lock` and handed to `host::retire` after unlocking, so its ranges, slab leases and sparse spans can be freed during a gap with no top-level builds; recordings and standing top levels keep their references, and the upload slab cursor is unchanged. Adapted to this tree's older cache shape: upstream's `RwLock<LiveCache<T>>` (one shared table plus `LIVE_SCOPED` list-scoped tables, replaced by an empty cache stamped at the current generation) has no counterpart here, where `LIVE` is a single `Mutex<Option<(u64, Arc<Live>)>>` built by `live()`; `take_stale_table` therefore takes that one entry (a busy or poisoned cache returns `None`) and leaves the cache empty, which `live()` rebuilds at the current generation exactly as a miss on upstream's emptied cache does. `0`/`off` restores the old behaviour exactly: no sweep release, the table is let go only when `live()` replaces it. The deferred final drop follows this tree's `host::retire` stamp (dropped once the submissions in flight have finished), not upstream's 64-submission lag, and if a build arrives during a sweep gap both tables can coexist briefly where replacement would have dropped the old cache reference at once. Tests: `stale_table_tests` in `rt.rs` (current/stale entries, busy cache, rebuild between sweeps, held recording owner, switch parse). Not measured live yet; upstream verified with synthetic CPU-resource counts on macOS and type-checks only, and its suggested gameplay comparison (generation advance followed by two sweeps with no build, memory compared after the retirement tag completes) was not run here. No shader-cache impact (`crates/larp-shader` untouched).

- **VODKA #2858 (Ki4o112, GPL-3.0-or-later) - pager release epochs and diagnostics, `LARP_PAGER_EPOCH` (default on).** Pure `epoch_of`/`notify_range` helpers count a full pager release once per waiter (budget signal unchanged) and the Frame Warp missing-DLL status line is shortened; upstream's texevents `texture_threads` interface is absent here and not ported. Pager backoff tests (including four new release-epoch cases) pass; not measured live.

- **VODKA PR #2886 (fantastic-candy, GPL-3.0-or-later) - descriptor heap snapshot release, `LARP_DESC_SNAPSHOT_RELEASE` (default on).** `descriptor.rs`: the `SHADER_HEAPS` registry becomes a small `ShaderHeaps` struct (ranges plus a saturating generation published under the write lock); each recording thread reuses a `HeapSnapshot` buffer and refreshes it under the read lock only when the generation changes, instead of `shader_slot` reading a boxed copy of the range list leaked on every heap make and drop. Only shader-visible view/sampler heaps update the registry (`HeapDesc::shader_visible`, folded into Causeway's existing `host_eligible`), so dropping a render target or depth heap publishes nothing. Adapted: Causeway keeps the `SHADER_HEAPS_READ` leaked list for the off path and the switch is read through `perf_flags::desc_snapshot_release`, so `0`/`off` restores the old publishing (including the unconditional drop publish) exactly; a saturated generation (`u64::MAX`) forces a refresh on every find so a stale address is never validated. First-match order and `release_dynamic`'s lock are unchanged. Tests: `shader_heap_tests` (visibility, first-match/bounds, cross-thread removal, storage reuse, drop gating on/off, saturation). Upstream's allocation-count measurement (100,000 temporary heaps: 26.4 MB / 12 MB leaked before, 0 after, synthetic, their rig) is not reproduced here; not measured live. No shader-cache impact (`crates/larp-shader` untouched; the switch is runtime-only in the warm manifest).
- **VODKA #2855 (skuza-oss/vodka, GPL-3.0-or-later) - empty ended staging sets fast, `LARP_STAGE_EMPTY_SET_FAST` (default on).** Causeway's existing #6885 staging-slot reclaim (`LARP_STAGE_SLOT_RECLAIM`) already returns unused slots at thread exit and published slots through `FrameSet`, so upstream's two reclaim scenarios are covered; the remaining delta is that an ended staging set with no slots no longer queues a record behind live lists. `0` restores the old queueing. Tests cover empty-set handling and the stage suite; not measured live.

- **VODKA #2874 (skuza-oss/vodka, GPL-3.0-or-later) - skip record copies for creations already on disk, `LARP_CREATED_RECORD_SKIP` (default on).** `save_to` shares its first successful disk scan as an immutable Arc index with `Noted`; known keys skip copying the body again but still supply shaders and formats, and pre-scan records stay writer-filtered. `Disk` counts appends instead of extending a second key set. `0`/`off` copies every body as before. Pure tests cover scan sharing, skipped copies and writer filtering; not measured live.

- **VODKA #2882 (skuza-oss/vodka, GPL-3.0-or-later) - submit-thread fast paths, `LARP_SUBMIT_FAST` (default off; only `1` on).** One opt-in switch gates six submit-thread improvements: `make_waiting` drains waiting slots in batches of 32 per lock and reuses its drain vectors; small/compute/copy list pools release finished lists in FIFO order; `small_send_fast` reuses scratch storage and plans prefix tails; step-less lists skip deferred work; layouts-submitted entries are deduplicated; and texture-drain/mip-send scratch buffers are reused. Unset or any value other than `1` restores the old behaviour exactly. Adapted: cross-send copy batching and retire-weight `GetDesc` drops had no counterpart here (the former is covered by existing `LARP_OPT_COPY_BATCH`). Not measured live.
