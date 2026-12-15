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
- `LARP_CARDED_FIRST` (default on, `0`/`off` restores): a copy with a card side is put in the list the sends bring up to date before it is published, not after, so a write between the two is not carried to the card a send late. Source: clancy-larp 04766f2, ka1qux, GPL-3.0.
- `LARP_SPARSE_UNMAP_ORDER` (default on, `0`/`off` restores): an idle chunk of streamed geometry unmapped from a live buffer makes the copy queue's later writes to that buffer wait for the unmapping, as a mapping does. Source: clancy-larp 0149d09, ka1qux, GPL-3.0.
- `LARP_BARRIER_RANGE` (default on, `0`/`off` restores): a barrier's subresource range names only subresources of its texture (a "all that remain" count after a first mip or slice past 0 no longer wraps; an index past the texture is not copied). Source: clancy-larp f903b8d, ka1qux, GPL-3.0.
- `LARP_RECT_PIECE_LIVE` (default on, `0`/`off` restores): a rectangle draw's vertices, read at submission from a streamed buffer's system copy, are read only while that piece is still the one recorded, and the streaming allocator releases a block's pieces before it gives the block back. Source: clancy-larp 50eb1f7, ka1qux, GPL-3.0.
- `LARP_ROOT_CBV_ZEROS` (default on, `0`/`off` restores): a root constant buffer view the title did not set, or that no host copy backs, reads the 64 KiB buffer of zeros instead of what the slot last held. Source: clancy-larp 05231d0 (part), ka1qux, GPL-3.0. The unset-view-heap zero table of that commit is not ported.
- `LARP_VIEW_CUT` (default on, `0`/`off` restores): vertex and index buffer views are cut to the bytes their host copy has; an index view with no bytes behind it drops the draw. Source: clancy-larp 05231d0 (part), ka1qux, GPL-3.0.
- `LARP_RECORD_PRIORITY` (default on, `0`/`off` restores): a thread that resets a command list is raised to the highest priority (never lowered), the level of the title's job threads. Source: clancy-larp 9be9ccf, ka1qux, GPL-3.0. Upstream's number (theirs, not ours): +11% fps in a 4-core-bound mode. The XMA decoder priority default of that commit is not ported (the rig has no such switch).
- `LARP_TARGETED_BARRIERS` (default on, `0`/`off` restores the global barriers): the layer's own copy waits (`copy_owned`, the footprint source, the read-back) become buffer barriers naming the buffers they order, the UAV barriers before its copies (sends, fills, read-backs, the list's copy-late) name their buffers instead of every unordered write, and a depth twin's non-UAV transitions take no global barrier. Where it is on, the scoped-copy global wait (`LARP_SCOPED_COPY_BARRIER`) is replaced at the copy waits by the narrower buffer barrier. Source: larp-rtx b9778d9 (port of larpcity PR 3569), author whysoparasocial (cixxwastaken/larp-rtx), GPL-3.0. Adapted: its `LARP_TARGETED_BARRIERS` was off by default; reads the rig's switch helpers; the PR's global-barrier dedup and the list7 resolve are left out (the rig has `LARP_BARRIER_MERGE` and the fast resolve already).
- `LARP_WINDOW_CLEAR_OF_TAKEN` (default on, `0`/`off` restores): the 4 MiB windows over title memory outside buffers are clamped clear of the buffers the GPU has taken, and their copies leave taken sub-ranges out. Source: larp-rtx f76a5ad, fd2c054, 739e16b (cherry-picks of larpcity PR 392, author Lakanya) and 31b8694 (review fixes, whysoparasocial), GPL-3.0. Adapted: upstream has no switch; the rig's region map has no fast snapshot, so the lock-free test uses its `ANY_TAKEN` flag.

## Ports 12-13c
- `LARP_SHADER_OPT` bit 2048 `GUARDS` (default on: `LARP_SHADER_OPT` unset is every bit; set it without 2048 for the old output): a per-lane register select whose every use needs only the lanes on one side gives that side; the need is traced back through lane-local arithmetic. Phis, branch conditions, memory, wave, quad and derivative ops need every lane. Runs with bit 1 (DEAD). Source: vodka ad61e45 (skuza-oss/vodka, skuza-oss), `remove_guarded_selects`, GPL-3.0.
- `LARP_SHADER_OPT` bit 8192 `DOM_LOADS` (default on, same rule): a raw read of a read-only raw buffer view gives the result of the identical read in a dominating block while every path between them is one memory region (no store, atomic, barrier or other call with an effect, no disagreeing join, no loop back edge). Source: vodka ad61e45 (skuza-oss), `memory_regions`/`raw_srv_key`, GPL-3.0.
- `LARP_SHADER_OPT` bit 4096 `WIDE` (default on, same rule): reads of consecutive dwords of one read-only raw view in one block, with no write between them, become one read of up to 4 dwords. Addresses are split only where the sum is proven not to wrap (DILIH's fix of vodka); a read whose components past its mask are taken is left alone (ours). vodka's interval scan rewrite under the same bit is not ported. Source: vodka ad61e45 (skuza-oss) `coalesce_raw_loads`, as ported by RicerBoy/DropItLikeItsHot b01eee1 (dilih-stable 1.4.1, Claude_9800x3d_5080_32gb), GPL-3.0.
- `LARP_SHADER_OPT` bit 16384 `INT_RANGE` (default on, same rule; vodka's bit is 128, which is LICM in the rig): unsigned bounds drop clamps, masks and overflow tests that cannot change a value, and collapse integer cast chains, with or without fast math. vodka's bound rules that rest on the host's tables are not ported. Source: vodka ad61e45 (skuza-oss) `unsigned_max`/`simplify_integer`, GPL-3.0.
- `LARP_FAST_FP` (default on, `0`/`off` restores: then only `LARP_SHADER_FAST=1` turns it on, as before; in `SWITCHES`, so shaders translate again once): LLVM fast-math flags on f32 add, sub, mul and div outside the strict cones (position, depth, clip/cull, render-target/viewport index outputs, NaN and infinity tests, quotients and arithmetic on possible infinities, `0 - x`), plus the older integer range clean-up. Can change pixels where a NaN, an infinity, a zero's sign or a last bit matters. With it on, `LARP_FMA_SPLIT`'s multiply and add keep no flags, so the driver cannot fuse them again. Source: RicerBoy/DropItLikeItsHot b01eee1 (dilih-stable 1.4.1, Claude_9800x3d_5080_32gb: on by default, `keep_strict`), after vodka (skuza-oss) `FAST_FP`, GPL-3.0.
- `LARP_FEED_OUTSIDE_FAST` (default on, `0`/`off` restores): a fed-heap announcement that touches none of the card's own ranges is one piece, found by binary search, with no `Vec` made under the feed's lock. Source funk-larp bc71d75, finn (funkyraptorzz/funk-larp). GPL-3.0.
- `LARP_WC_KEEP` (default on, `0`/`off` restores) and `LARP_WC_KEEP_MB` (64): freed pages of the title's write-combined heap stay committed up to the budget, the oldest decommitted past it, and an allocation whose pages are all committed makes no host call. Source larp-dilih 6b9db2a (Claude_9800x3d_5080_32gb), from GIMZZY larp v3.0.0; also set by SHADDER (shadder6) and funk-larp 7b444f3. GPL-3.0.
- `LARP_HEAP` (default mimalloc, `LARP_HEAP=system` restores the OS heap): the Rust global allocator is mimalloc in non-diagnostics builds; the title's own Win32 allocations are untouched. Source funk-larp e22591a, finn (funkyraptorzz/funk-larp), first version only. mimalloc crate MIT, rest GPL-3.0.

## Ports 12-13d

- `LARP_MENU` (default on = the F10 overlay menu as before; `0`/`off` = F10 never opens it and goes to the title as any key; a menu already open still closes; the settings file, the first-person key and every option keep working): for a player who uses native-settings in the game's own Settings screen instead. Rig's own switch, prompted by native-settings v0.2.1 (4458554, Julian, git.gtahub.st/rdtg/native-settings). GPL-3.0.
- `LARP_SETTINGS_REREAD` (default on, `0`/`off` restores): before the menu, the first-person key or an import saves `settings.ini`, the layer takes the file as it is on disk now and changes its one line, so another program's edits made while the title runs (native-settings) are kept. Glue for native-settings v0.2.1 (4458554, Julian), whose LIVE_SETTINGS_BRIDGE.md names the lost-write risk; no code from it. GPL-3.0.
- `LARP_VISE` (default: started only when `vise\vise_core.dll` is beside `larp.exe` or the folder or dll `LARP_VISE` names exists; no files = nothing happens, as before; `0`/`off` never): loads VISE's core and calls `vise_core_bootstrap(root)` after the layer's hooks and before the title runs, as VISE's own `xinput1_4.dll` proxy does; skipped when an `xinput1_4.dll` is beside `larp.exe` or VISE is already loaded. Loader contract from letilav0/VISE v0.3.2 (0f79f01, letilav0, MIT); no VISE code or binary in the tree. GPL-3.0.
- `LARP_VISE_WAIT_ATTACH` (default on: unset/`1`/`on`/`true`/`yes`; `0`/`off`/`false`/`no` = the old immediate return): after `vise_core_bootstrap`, when the core exports `vise_core_get_status` (VISE 0.3.2 already exports it with the same 40-byte ABI; a core without it is not waited on), poll its 40-byte status every 25 ms for at most 15 s, holding no lock and making no allocation while waiting, until the state leaves waiting-for-image, the call refuses (0), or the budget runs out; the outcome is logged with elapsed ms, state and loaded/failed plugin counts, and the title starts either way. VISE's worker pattern-scans and hooks (freezing other threads) while the loader formerly returned at once, so starting the title at once could race it. From VIctory-xmem 2ef0455b (Tim-van-Oudheusden, author), GPL-3.0, adapted; the status struct is VISE's published `vise_core_status_info_t` (40 bytes, size field reset each poll). Not measured on this PC.
- `LARP_VISE_STATUS_DEFAULT` (default on; `0`/`off`/`false`/`no` = leave unset): before loading `vise_core.dll`, set `VISE_STATUS_TOGGLE_VK=0` only when that variable is unset (a user value, even empty, stands), so VISE 0.6.0's bundled menu does not show its diagnostic overlay box or pin its software cursor at screen centre; the Insert trainer menu still works. A user who wants the key back sets `VISE_STATUS_TOGGLE_VK` themselves (for example HOME or END) before launch; this switch only fills the unset case. From VIctory-xmem f89a5870 (Tim-van-Oudheusden, author), GPL-3.0, adapted. Not measured on this PC.
- Launcher VISE add-on pin (no layer switch): the launcher's pinned VISE download is now the v0.6.0 runner bundle (https://github.com/letilav0/VISE, MIT; no VISE code or binary in the tree). The whole zip and vise_core.dll inside it are checked against their pins before anything is copied; only entries under the bundle's single top folder are unpacked (that folder is stripped), the bundled xinput1_4.dll proxy is dropped inside the vise folder, and plugins is never emptied, so an update from 0.3.2 (recorded under the old pin, shown as Update) keeps NativeSettings.asi/.xml, the player's vise.ini, menu settings, vise-mnk ini and plugins/locales. The manual staged-bundle apply script remains as a fallback.
- `LARP_NS_XML` (default on, `0`/`off` = never written): with `NativeSettings.asi` in VISE's plugins folder, the layer writes `NativeSettings.xml` beside it from this build's own settings table (a "Causeway" tab, the file's keys and values, `data-dir` pinned to the layer's data folder); it overwrites only a file with its own marker line. XML format from native-settings v0.2.1 (4458554, Julian) CUSTOM_SETTINGS_XML.md. GPL-3.0.
- `LARP_DS_HID_RETRY` (default on, `0`/`off` restores): the native HID output loop records a rumble/trigger/light-bar report as sent only after the write succeeded, so a failed motor stop or trigger release is sent again on the next pass. Source larp-duelsense d59d17f, iPrintScreen (iPrintScreen/larp-duelsense). GPL-3.0.
- `LARP_DS_PLAYER_LED` (default on, `0`/`off` restores): the native HID output loop lights the DualSense's centre player LED while a pad is open and clears it on disconnect. The SDL path is unchanged (it already has `LARP_DS_PLAYER_INDEX`). Source larp-duelsense d59d17f, iPrintScreen. GPL-3.0.
- Not ported from larp-duelsense: the controller speaker module and its high-pass and soft limiter (788eaf2), the speed limiter taper and the police dispatch route all rest on title addresses.

## Ports 12-13e (prep)

- `LARP_PRECOMPILE_ETA` (default on, `0`/`off` restores): `larp precompile` says the time left per kind of item (translation, compute compiled or loaded, graphics compiled or passed over), learned on this PC and kept in `precompile-times.txt` beside the stamp, also how far a cut-short run got; off: one rate over the phase and no times file. Source larp-dilih b01eee1 (dilih-stable 1.4.1, RicerBoy/DropItLikeItsHot, Claude_9800x3d_5080_32gb), `eta.rs`, GPL-3.0. Its unit tests come with it.
- `--progress` (a flag, not a switch; without it nothing changes): progress as stdout lines `progress <done>/<total> <phase> <seconds left>` for the launcher. Source larp-dilih b01eee1, GPL-3.0.
- `LARP_PRECOMPILE_MEMORY_CAP` (default on, DILIH's name, `0`/`off` restores): without `--jobs` the threads are held to 4 on 16 GB, 6 on 24, 12 on 32, 16 on 64 (24 above, 8 unknown); `--jobs` wins. Only the precompile; the game's pipeline pool is not capped (not ported). Source larp-dilih b01eee1 (from vodka PR 209, skuza-oss), GPL-3.0.
- `LARP_PRECOMPILE_QUAD` (default on, `0`/`off` restores): quad mask variants are also made for every used graphics pipeline and for every pipeline drawing to the targets variants are asked on most; off: only those a draw asked for. Source larp-dilih b01eee1 (no switch upstream), GPL-3.0.
- `LARP_PRECOMPILE_STAMP` (default on, `0`/`off` restores the earlier stamp and its all-or-nothing `--if-needed`): the stamp names larp's own build and the game's shader files (size and time, not their bytes), and when only the list grew `--if-needed` makes the pipelines without translating the files again. One full pass runs after the update (older stamps lack the new lines). Source larp-dilih b01eee1 (no switch upstream), GPL-3.0.
- Not ported: the write queue that waits for room (`LARP_BLOB_QUEUE_MB`; the rig's blob writer has no byte cap, a separate port), `LARP_CACHE_LISTS_ON_UPDATE=trim` and the cutscene list (not in the rig, off or separate upstream).

## Lessons from the v1.1.0 release (12-13)

- A kit that crashes every start is found fastest by halving: kits off as groups, then the one guilty
  group split into single switches (2-minute runs). Targeted barriers (kit 6) was the one; it ships off.
- After a change to a switch that is part of the shader key, the whole shader cache is translated again:
  short runs then sit at the account picker at 60 fps. Warm up for 12 minutes before measuring.
- Two 15-minute soaks on different builds drifted 4 fps apart (38.4 vs 34.4) with no real regression.
  Compare builds side by side in alternating 4-minute runs (3 or more each), not soak against soak.
  3+3 runs can still show a false gap of about 3 fps; confirm a close call with 5+5.
- Target-CPU codegen (raptorlake) measured no faster than the portable x86-64-v3 (35.2 vs 36.9), so the
  release keeps x86-64-v3.
- VISE with NativeSettings measured faster on than off (34.8 vs 32.9). It logs one handled access
  violation in vise_core.dll in about half of the runs; the game carries on.
- Tests that read title-data tables need `#[cfg(larp_title_data)]`, or a build from git fails them.
  Run `cargo test --workspace` once without `LARP_TITLE_DATA` before a release.
- The pad script (`LARP_INPUT_SCRIPT`) reaches the game's Settings screen with: menu, down x5, A, then
  right shoulder x8 for the Causeway tab (allow 4 s per tab change).

## Ports 12-14 (kit 8)

- `LARP_KEEP_WORLD_LOAD` (default on, upstream's name, `0`/`off` restores the old behaviour of no keep): the pipelines the title creates while its world loads (after the menu's hold, before its render phases) are made and kept, as many as Windows commit headroom allows (256 under 8 GiB, 512 from 8 GiB, 1024 from 16 GiB, none below the 4 GiB floor), instead of being made again at their first draws. Needs the render-phase detour to be placed. Source larpcity 41ad4993 (Dr.Jumbled, co-author vanya890) on e18ef2aad (morphberry), GPL-3.0.
- `LARP_MIPS_MAKE_AHEAD` (default on, `0`/`off` restores): a mip handle's host texture is made on its own thread (`larp-mips-ahead`) when a copy into it is queued, not by the submitting thread's drain. Source larpcity 3bb6c427 (Dr.Jumbled), GPL-3.0; the drain-line diagnostics of that commit are not ported.
- `LARP_MIPS_UPLOAD_STREAM` (default on, `0`/`off` restores): an unsent mip level is read from write-combined upload memory with aligned AVX2 streaming loads. Source larpcity fad4e5d2 (vanya890, co-author ows), GPL-3.0.
- `LARP_WARM_MANIFEST_KNOBS` (default on, `0`/`off` restores): `LARP_FG_MIDFRAME` and `LARP_SHADER_SAVE` no longer change the warm manifest's identity. Source larpcity 22e84b85 (Yahia Kemari) and 485281ae (mihalij), GPL-3.0.
- `LARP_SAMPLER_SANITIZE` (default on, `0`/`off` restores): sampler descriptors are sanitized (NaN and infinite LODs and bias, address modes, comparison functions, border colours, LOD range) and anisotropic samplers keep point mips where the device reports support (`D3D12_OPTIONS19`). Source larp-city 300595df, ExzoTikStyle (larpcity). GPL-3.0.
- `LARP_XASYNC_REUSE` (default on, `0`/`off` restores): a title that begins a new async call on a zeroed block whose earlier completed call was never fetched gets the old call retired (its cleanup runs) instead of `E_INVALIDARG` for good. Source larp-city 2f1f584c, ExzoTikStyle. GPL-3.0.
- `LARP_AFFINITY_MODES` (default on, `0`/`off` restores): `SetThreadAffinityMask` from a title image is handled in every `LARP_CORES` mode (dropped in `fast` and `free` with the thread's own mask as the answer, translated in `title`). Source larp-city 1a5c5002, ExzoTikStyle. GPL-3.0.
- `LARP_FOOTPRINT_FIX` (default on, `0`/`off` restores): `GetCopyableFootprints` tells depth and stencil planes apart (512-byte rows), places subresources relative to the caller's base, knows packed 2x1 formats and fails closed on overflow. Source larp-city de0315ce, ExzoTikStyle. GPL-3.0.
- `LARP_VIEW_RETIRE` (default on, `0`/`off` restores): when the title releases a resource, its staged views are retired once the table locks are dropped, before the resource's host copy is taken (no lock-order inversion with the view maker). Source larp-city 3384f9f0, ExzoTikStyle. GPL-3.0.
- `LARP_PAGER_HARDEN` (default on, `0`/`off` restores): the streamed pager refuses an arena that is empty or overflows, a zero or oversized block and resource maps whose chunk estimates overflow, instead of wrapping. Other arithmetic in the pager is now saturating or checked and gives the same answers for sane values. Source larp-city 308ebaca, ExzoTikStyle. GPL-3.0.
- `LARP_PAD_DROP_PAUSE` (default on, `0`/`off` restores): when the pad in use drops out, the keyboard's stand-in pad is held back so the title shows its own controller-disconnected screen; the next key or mouse use brings the stand-in back. Source larp-city 09efe789, tasoby. GPL-3.0.
- `LARP_TIMER_RES` (default on, `0` or `off` off): asks the kernel for a 0.5 ms timer through `NtSetTimerResolution`, on top of the 1 ms `timeBeginPeriod`, so short title sleeps wake without a 1.5 to 2 ms overshoot. Source: motherforge/mothercore a59c696 (author motherforge). GPL-3.0.
- `LARP_SLOTLESS_DRAW` (default on, `0` or `off` off): a draw whose layout reads no vertex slot and has no index buffer skips the vertex and index buffer pass; the recorded views stay for the next draw that reads some. Source: motherforge/mothercore a59c696 (author motherforge). GPL-3.0.

## Ports 12-14b (kit 9)

- `LARP_RT_RANGE_BOUND` (default on, `0`/`off` restores): every ray tracing build is bounded by the range the title gave its destination, not only builds in a reserved block, so a full build made from a refused update cannot overwrite neighbouring structures (NVIDIA Xid 13/109). Source larp-city 668486fa, gamingwithhomie. GPL-3.0.
- `LARP_INDIRECT_BOUNDS` (default on, `0`/`off` restores): ExecuteIndirect checks its argument and count reads against the buffers' sizes and drops a zero max count, instead of trusting the title's offsets. Zero-flag depth clears, ResolveQueryData overflow and same-texture copies were already guarded in the rig. Source larp-city f9b22d54, ExzoTikStyle. GPL-3.0.
- `LARP_FEED_RUNTIME_WRITES` (default on, `0`/`off` restores): the runtime's own writes into title memory (file or storage reads, title copies done in memory) are forwarded to the fed heap, as the layer's other writes are. Source larp-city 8e7b1501, Dr.Jumbled. GPL-3.0.
- `LARP_SLOT_HOLD_BUFFERS` (default on, `0`/`off` restores): a buffer view slot the title frees keeps its host slot and stride until it goes back to the title pool, so lists in flight that pick it by an old index do not read a nulled view. Source larp-city 7ad8040b, Dr.Jumbled. GPL-3.0.
- `LARP_SL_NGX_CHECK` (default on, `0`/`off` restores): before Streamline starts on Windows, the NVIDIA NGX model cache folder is probed; if Windows denies access, Streamline is skipped (DLSS upscaling stays) instead of risking an interposer crash. Source vodka 0.7.1 (0585b40), adapted from timorjay (VODKA #979). GPL-3.0.

## Ports 12-14c (kit 10, k10a: Androtim/MiniXS 375a678..4265fff)

Source for all: Androtim/MiniXS (author Androtim), GPL-3.0. Default on, `0` or `off` restores the old behaviour.

- `LARP_RESIDENCY_PRIORITY` (and `LARP_RESIDENCY_ALIAS_POOL`): WDDM residency priorities by tier (render targets, depth, frame generation surfaces, card buffer heaps and the alias pool's heaps high; shader-writable and CPU-visible card memory raised; upload, read-back and shared staging low). MiniXS 5cdc5e8, from larpcity PR 1450 and 7bf7cd8.
- `LARP_RT_DEFER_UNMAP` (`never` default, `1` or N frames, `0` off): idle chunks of live ray tracing sparse buffers stay mapped, ended ones are unmapped after their submissions and 4 frames. MiniXS 2b6a2ae, adapted from Alekesiii/JLVI 0.5.2.
- `LARP_PICKS_BUCKETS`: watched ranges of the buffer view passes kept in 1 MiB buckets. MiniXS 8b03945 (larpcity PR 2252).
- `LARP_LOOKED`: per-list memo of the answer for views without a staged slot. MiniXS 8b03945 (MiniXS#635).
- `LARP_RT_SHOWN_SAFE`: top levels built in place are shown only through their list's submission, and an ended top level is not brought back by a late Remake. MiniXS 8b03945 (Hunt 1 fixes).
## Ports 12-14c (kit 10)
- `LARP_FLIP_SCRATCH` (default on, `0`/`off` restores): the frame flip keeps the card-owned heap ranges in one per-thread list and builds the heap's named parts only in a diagnostics build, so a flip allocates nothing in a release build. Source VIctory-MA 23b77851 (MahanYTT), GPL-3.0.
- `LARP_DONE_WAKE` (default on, `0`/`off` restores): a pipeline worker wakes the waiters for a made pipeline only when one is counted as sleeping, instead of taking the lock for every pipeline. Source VIctory-MA 23b77851 (MahanYTT), GPL-3.0.
- `LARP_PRIORITY_BOOST` (default on, `0`, `off` or `allow` restore): the title's call that turns Windows' wake boosts off for the whole process is answered done and not passed on, so the layer's threads keep the boost. Source VIctory-MA 23b77851 (MahanYTT), GPL-3.0; same switch as larp-dilih 1.2.3.
- `LARP_RT_READ_INPLACE` (default on, `0`/`off` restores): the ray tracing builds' small reads of title memory are copied in place under the vectored handler first, falling back to the old read. Source VIctory-MA 23b77851 (MahanYTT), GPL-3.0.
- `LARP_MIMALLOC_PURGE` (default `2000` ms, `0` or `off` keeps mimalloc's 10 ms; a number is milliseconds, `-1` never): freed heap pages stay committed that long before mimalloc gives them back, for the heap and its arenas. An explicit `MIMALLOC_PURGE_DELAY` wins. Idea only from Dagorhir 397551c (dagorhir-larpiest, AGPL-3.0: no code taken); the value is ours and unmeasured. Our code is GPL-3.0.

## Ports 12-14d (kit 11)
- `LARP_PIPELINE_STUCK_S` (default `180` seconds, `0` or `off` restores the few-left rule alone; a number below 30 is raised to 30): with any number of pipelines waiting and none made for that long, the start's wait and the hold end and the title goes on, with a log line. Before, only a list of 16 or fewer could end that way. Source: ByBogdy/victory-bogdy engine/v1 0884664 (ByBogdy, `BOGDY_PIPELINE_STUCK_S`, V2.2), re-implemented on the tree's own wait. GPL-3.0.
- `LARP_FILES_BUFFERED` (default on, `0` or `off` restores): the title's opens of files for reading lose `FILE_FLAG_NO_BUFFERING` and gain `FILE_FLAG_SEQUENTIAL_SCAN` (unless `FILE_FLAG_RANDOM_ACCESS` is set), so reads go through the system file cache and a second load of the same data comes from memory. DirectStorage's own opens keep their flags. Source: LarpCeption (larp-rtx/REA) 799ee5c, author REA, Stage 5B. GPL-3.0.
Default on, `0` or `off` restores the old behaviour. Source licence for all: GPL-3.0.
- `LARP_SAVE_RETRY`: a save whose files another process holds (access denied, sharing or lock violation) is tried again up to 8 times, 290 ms apart. Source: ReVIctory 330fd13 (SovietBearz0r, from MiniXS #501).
- `LARP_DLSS_PAUSE_RESET`: the DLSS evaluation after more than a second without a good one (a pause or loading screen) is told to reset its history. Source: VIvidia f96e81f (RedLightDOWN).
- `LARP_SAMPLER_UPSCALER_BIAS`: the console sampler's second LOD bias word is added to the first (held to the console and host ranges), so textures are not left soft under an upscaler. Source: VIvidia f96e81f (RedLightDOWN). Not checked on the rig; only that fork reads the word.
- `LARP_DSP_IR_BOUND`: an audio impulse response over 0x80000 floats is not read at stream activation (the stream is then not convolved). Source: VIctory-xmem 7120e7a (nightvertex).

## Ports 12-14e (kit 12)

Source for all: recompdev/tequila 94e3ef8 (v0.2.0, author recompdev), a fork of vodka; GPL-3.0. Default on, `0` or `off` restores the old behaviour.

- `LARP_BG_ECORES`: the dstorage decompression workers, and the pipeline compile workers while the title plays (not while the start holds), are bound to the efficiency cores when the processor has at least four of each class. Tequila v0.1.0, as adapted in skuza-oss/vodka v0.6.3 360e65a. Not ported: the `effective_frame_threads` guards for 12 threads or fewer (no effect at the 16 bound threads of this CPU) and the title priority cap (the rig's `LARP_RECORD_SIDE` owns priorities).
- `LARP_DSTORAGE_PREFETCH`: before a worker reads a request, the next queued request of the same file is hinted to the system file cache (`PrefetchVirtualMemory`), unless the decoded-result store may hold it. Wiring in the worker loop, not in `execute`.
- `LARP_RT_BATCH_COPIES`: the ray tracing position copy pass writes two compatible geometries of a bottom level (shared vertices, own index buffers, 1 to 64 triangles each, no transform) in one dispatch. Credited by tequila to vodka#678. If the paired pass does not compile the plain pass is used.
- `LARP_LIST_WAIT_HIGHEST`: a graphics submission's lists wait once for the highest compute fence value (shared or untold), not twice. Switch name is ours; tequila has none.
- `LARP_RR_FRESH_FRAMES`: how many frames a G-buffer seen stays good for ray reconstruction, default 30 (was 8), `1..=600`. Only with `LARP_UPSCALER=dlss-rr`.

## Ports 12-14f (GimzzyLarp V4.8, Legend v0.3.0, CNF Inevitable Build v1.0.10)

- `LARP_VIEW_SLACK` (default on, `0`/`off` restores): typed and unordered buffer views reach up to 4096 bytes past their element count, still clamped to the host copy by `elements_inside`, so the fog's ray-tile list views' overflow entries are not cut and left null. Source: GimzzyLarp V4.8 (f250220), GPL-3.0-or-later.
- `LARP_KEPT_OVER_DROP` (default on, `0`/`off` restores): with card memory use over the target, kept mip textures are dropped oldest first for the excess, capped at 64 MiB a frame, before the heap-free calculation counts heap holes as room. Source: GimzzyLarp V4.8 (f250220), GPL-3.0-or-later.
- `LARP_SAMPLER_POINT_1X` (default on, `0`/`off` restores): a console point sampler at 1x anisotropy (both axes anisotropic point, anisotropy 1) is a single point tap, not an anisotropic filter, in both the sanitized and plain descriptor paths; the mip-none MaxLOD clamp was already present. Source: Legend v0.3.0 (4357d25) and GimzzyLarp V4.8, GPL-3.0-or-later.
- F9 medium performance panel integrity row (no switch): `drops / misses` under the pipelines row, from relaxed session counters incremented on drop paths only (`draw::dropped_total` + `list::indirect_dropped_total`) and `shader_cache::counts().1`; locale key `perf.drops_misses` added to all 10 catalogues. Source: Legend v0.3.0 (4357d25), GPL-3.0-or-later. No shader cache key change.
- `LARP_WATER_CLEAR` (default on, `0`/`off` restores; was opt-in `=1`): the water set A targets are zeroed on the card where the title clears them. Source: larp-dilih 1.2.4 / DelusionFix, default on from GIMZZY V4 via larp frontier and CNF Inevitable Build v1.0.10 (543cc28), GPL-3.0-or-later.
- `LARP_ALIAS_SHARE` (default off, `1` opts in; was on by itself under 10 GiB): alias-pool host copies do not share memory unless asked. Source: larp frontier RC11 via CNF Inevitable Build v1.0.10 (543cc28), GPL-3.0-or-later.
- `LARP_TEX_MEDIUM_KB` (default 2048, `0` restores): non-target textures up to this size get a fourth D3D12MA pool of heaps of their own, apart from large textures. Source: GimzzyLarp V4.8 (f250220), GPL-3.0-or-later.

## Ports 12-14g (larpcity 47207067 / d7baab88)

- `LARP_TEXHEAP_RETRY` (default on, `0`/`off` restores): a failed D3D12 Memory Allocator allocator make is retried after an exponential backoff of 1 s to 60 s from its failure instead of being cached for the run. One make runs at a time outside the lock; a concurrent ask waits on a condvar for the make in flight and shares its result (as the old blocking `OnceLock` did), a waiter woken by a failure returns `None` under the new backoff, and an unwinding make wakes waiters to retry. A placed-texture make that fails is cached as unmade only when the allocator was ready both before and after the attempt; otherwise it stays unsettled so a later frame retries. Concurrent hosted-texture asks also wait for the maker in flight and get its texture, so callers that finalise on `None` (`read_late`, slot asks) keep the old blocking contract. Normal path stays one `OnceLock::get`. Adapted from larpcity 47207067 (PR #4950, saurabhbhoir456; co-authored vanya890), GPL-3.0-or-later; Causeway's own block-size selection, `LARP_MIPS_MAKE_AHEAD` path and startup-cache manifest exemption are kept, so this is adapted rather than cherry-picked. Not measured on this rig yet. No shader-cache impact.
- `LARP_DESCRIPTOR_HEAP_RETRY` (default off, explicit `1`/`on`/`true`/`yes` only): a failed host descriptor heap make is retried after an exponential backoff of 1 s to 60 s from its failure instead of being cached for the run. One make runs at a time outside the pending lock; a concurrent ask waits on a condvar for the make in flight and shares its result (as the old blocking `OnceLock` did), a waiter woken by a failure returns none under the new backoff, and an unwinding make wakes waiters to retry. Writes queued while no heap is published are bounded (collapsed past twice the heap count) and replayed under the pending lock when a retry publishes; a draw bound to a heap with no host heap yet is dropped before descriptor heaps are set or cached, so a later heap in the same list still binds. Retry off keeps the old permanent `Some(None)` cache, plain pending push and partial bind exactly. Adapted from larpcity PR #4942 (saurabhbhoir456), GPL-3.0-or-later, unmerged upstream; Causeway keeps its old `OnceLock<Option<HostHeap>>` field and readers and adds the bounded queue and bind guard upstream did not need, so this is adapted rather than cherry-picked. Opt-in because there is no live transient-failure recovery evidence yet. Not measured on this rig yet. No shader-cache impact.
- DRED in-flight window (no switch; diagnostic only, under the existing `LARP_D3D12_DRED`): `in_flight()` bounds the listed commands at both legacy `D3D12_AUTO_BREADCRUMB_OP_RESOURCEBARRIER` and enhanced `D3D12_AUTO_BREADCRUMB_OP_BARRIER`, with unit tests for enhanced, legacy, mixed, barrier-less and edge windows. Source larpcity d7baab88 (PR #6826, Dr.Jumbled), GPL-3.0-or-later. No rendering, scheduling or shader-cache impact.

## Ports 12-15 (fw-pred; VODKA 58888e2 Frame Warp predictor v2)

- `LARP_FRAME_WARP_PREDICTOR` (adaptive by default when Frame Warp runs;
  `legacy`/`v1`/`0`/`off`/`false`/`no` restores the exact previous
  predictor): `AxisCalibrator` gains an eased trust weight (the legacy path
  reads the old direct smoothstep, so rollback is exact); the stick lead
  follows the title camera's own measured rate (`cam_rate`/`stick_mean`,
  speed-adaptive follow, reversal snap and `suppressed_cam_sign` across
  inertial frames, 50 ms stick / 150 ms camera-rate staleness cutoffs,
  `tuning.stick_pitch` applied inside `stick_rate` so the default PITCH 0
  still suppresses foretold stick pitch); the mouse lead blends exact counts
  with `mouse_rate` at the delay cutoff; `span`/`even` normalizes warp
  timing; `slow_fade` drops sub-visible leads. `reset_prediction` (v2 only)
  also clears camera rate, frame/warp timing and mouse-rate history, and
  `Prediction.calibrating` (mouse moved, scale unheld) maps to Causeway's
  existing status model as "calibrating mouse..." instead of the old
  idle "calibrating camera..." (legacy mode restores the old wording,
  its exact old trace line and calibrating = untrusted exactly; the
  startup log gains a predictor field in both modes). Causeway's
  build-5 defaults (ORBIT 0, PITCH 0, EDGE_PAD 96, WITH_FG/FG_FIELD
  on), direct/FG/rotation-field paths and NGX flow are unchanged; the
  upstream WarpState overlay rewrite and live reach control were not
  ported. Source: VODKA 58888e2, adapted from tomk134/vodka-fw Build 21
  0ede3b2 and the chasmlol calibrator, GPL-3.0-or-later. No shader changes
  and no shader-cache identity change (`crates/larp-shader` untouched).
  Not measured live yet: watch the next `LARP_FRAME_WARP_TRACE=1` log for
  dropouts on eased stick pans, reversal leaks, and calibrating wording.
## Ports 12-15 (VODKA v0.7.4 pickups: 24c529a, 4d323f0)

Source: skuza-oss/vodka v0.7.4 (GPL-3.0-or-later), commits 24c529a and 4d323f0. Runtime and compile-time only; no shader-cache impact.

- `LARP_REPLAY_DIRTY_FAST` (default on, `0`/`off` restores): `crates/larp-loader/src/replay.rs` ports upstream's `larp_replay_dirty_thunk`, `end_dirty`, `Entry::thunk`, the `recording_jump!` macro and the stub selection in `replay_install`. Dirty setters (dirty != 0) take a small hand-written thunk: recording threads jump to the original, others build a 0x68-byte frame, forward all register and eight stack arguments, call the original once, then `end_dirty` sets the dirty bits in the added slots' words without touching DEPTH or the TLS bytes. Causeway keeps the pre-change full replay thunk (its `begin`/`pass`/`restore`/`end` signatures and asm) untouched so the switch-off path is the old behaviour exactly; upstream's signature cleanup was not needed for the fast path. The upstream unit test is ported (with the rollback path checked through the old full thunk), plus tests of the switch parsing, thunk selection and stub bytes. As upstream, `REPLAYED`/`replayed()` is gated behind the `diagnostics` feature; release builds do not compile the counter, and no production log line currently prints it (diagnostics builds keep the real count for diagnostics/tests). `apps/larp/src/subrender.rs` already passes each setter's `(start, end, dirty)` and the `replay_dirty` rows, so no wiring change was needed.
- `LARP_DESC_SPIN_YIELD` (default on, `0`/`off` restores): `crates/larp-gpu/src/descriptor.rs` `read_record` now validates up to 128 times (yielding once at spin 64) before sleeping 1 ms, instead of 2048 pure spins, adapted to Causeway's `read_record` loop from upstream's `read_striped` (which parks differently). The flag lives in `perf_flags`; off restores the 2048-spin budget with no yield. Tests assert the constants and per-switch budget and read a 32-byte slot concurrently with striped writes to check no torn record.
- safecopy `Step` tracking (no switch; compile-time only): `crates/larp-gpu/src/safecopy.rs` ports upstream's gating of `how::NONE`, `NOT_STEP`, the `STEP` thread-local and `Step`'s `Drop` / `step()` / `step_read()` TLS work behind `#[cfg(feature = "diagnostics")]`, with `#[inline]` on the no-op helpers. Causeway already has the `diagnostics` feature on `larp-gpu` (enabled through `larp-hle/diagnostics` from `larp`'s `diagnostics` feature) and release builds do not enable it, so release copies and fills keep identical behaviour without TLS traffic while diagnostics builds still record the first read's `how`. No switch: the toggle is the existing compile-time feature, as with other diagnostics-only fields in this tree. Credit: VODKA 24c529a, adapted from larpcity/larp#1260.

## Launcher add-on: Frame Warp runtime fetch (VODKA v0.7.5 926b76c)

- The launcher's add-ons list gains one optional entry, "NVIDIA Reflex 2 Frame Warp runtime
  310.7": a single pinned file (`nvngx_latewarp.dll`, 931952 bytes, sha256
  4cd075c1602458f731480db39c8c84965fb15c36e77c5ecc3304a6c199a893d2) downloaded from
  `skuza-oss/vodka-runtimes` release `latewarp-310.7` into `play/bin/dlss/`. The idea and the
  pinned release are from VODKA v0.7.5 (926b76c, skuza-oss/vodka, GPL-3.0-or-later), whose
  "Get Runtimes" latewarp package this entry follows; the pinned hash matches the release
  asset digest reported by GitHub and the already-installed file, and the launcher checks
  every download against it before use.
- It is an explicit fetch only: the DLL is never bundled in this repository or the download,
  nothing downloads it unless the player presses its button in Settings > game files and
  add-ons, and no switch ever requires it (the intro check ignores it). While the game runs
  it is refused like every add-on, the download is sha256-checked before use, and the copy
  is atomic (a synced `.part` file renamed over the target), never over a protected file.
  Removing it deletes that one file. No `LARP_*` switch is added or changed: this is a
  launcher add-on, and the existing Frame Warp switches are untouched. No shader-cache impact.

## Ports Dec 15 (deep-dive-13 port #1: larpcity PR #6860 subrender strict)

Source: larpcity/larp pull request 6860 (ExzoTikStyle, GPL-3.0-or-later), adapted behind `LARP_SUBRENDER_STRICT` (on unless `0` or `off`); no shader-cache impact.

- `LARP_SUBRENDER_STRICT`: `apps/larp/src/subrender.rs` recording-thread install. Strict: all 8 viewport allocation/sized-free (`grown`) patches land before the viewport copy (`built`) hooks, `LIVE` callback state publishes only after every patch including the final thread-count patch succeeds (a duplicate install returns a distinct already-installed error), a `move_data` `MoveError::Protect` (the one error after which earlier sections may already point at the moved arrays; other move errors change nothing) is an error, and any other placement failure returns `Err` through `run.rs` (`?`, mapped with `anyhow::Error::msg`) so `PadReleaseGuard::drop` (save drain + `gameinput` shutdown) and normal startup error handling run instead of the title executing half-patched. Off (`0`/`off`) restores the old behaviour exactly: `LIVE` published via `get_or_init` before placement, built hooks before grown patches, placement and move failures only logged. The success path installs identical hooks. Adapted vs upstream: Causeway's guarded `recording_threads` returns are `Ok(())`, `place` takes the not-yet-published `Live` (the dirty-words home comes from it instead of `LIVE.get()`), and the order/publish helpers take plain slices so the unit tests run on synthetic sites without title data (Causeway's `KNOWN_BUILDS` table is stubbed without `LARP_TITLE_DATA`, unlike upstream's test). New tests: strict grow-before-hook order with failure at every grow position, legacy hook-first order, partial placement leaves callbacks unpublished with the incomplete-install error (and the strict=0 remedy in it), duplicate install preserves the first state, and the switch parse. Not measured on this rig yet; startup-only, and no live-title run was done for this port.
## Ports 12-15 (larpcity PR #6859: fence wait latch)

Source: larpcity/larp pull request 6859 by ExzoTikStyle, "fix(gpu/fence):
preserve satisfied fence waits across deferred signal rewinds" (GPL-3.0-or-later),
adapted to Causeway's simpler `crates/larp-gpu/src/fence.rs` (no `wake_address`/`blocked`
counter) and `queue.rs` (`drain_held(all)`, no PIX harness). No shader-cache impact.

- `LARP_FENCE_LATCH` (default on, `0`/`off` restores): a new `FenceWait` registers
  each pending wait's threshold in the fence's waiter list (as a
  `Completion::Threshold`) before any settle/drain; `publish_locked` latches it when a
  signal reaches the target, so a deferred 10-then-5 rewind cannot hide it from a
  sleeping null-event waiter, a not-yet-asleep one, or a queued `Held::Wait` on
  another queue (the cross-queue case Causeway's synchronous fence-signal drain
  only covered same-queue). `met()` still counts a direct bottom-of-pipe write.
  A wait behind queued work (`behind_work`) registers but does not latch a signal
  published before it registered. Event-handle waiters, current-value queries and
  `behind_work` ordering are unchanged; the waiters lock is still dropped before
  any queue drain, and the lock order is queue held -> fence waiters (also on
  `FenceWait` cancellation in `Drop`). Switch off registers nothing and waits on
  the raw value (old semantics). Tests: fence rewraps (sleeping/not-asleep/
  switch-off/cancel-peer/direct-write) and queue-object tests that drain for
  real through `drain_held`, each alone in a child process (a local lock between
  them would not exclude sibling tests draining the process-wide WAITING list).
  Upstream's host signal-line flights and PIX drain tests were not ported;
  no live soak yet.

## Ports 12-15 (deep-dive-13 #2: larpcity issue #6879 midframe wait bound)

Source: larpcity/larp issue #6879 by chrisohearn (Chris OHearn), "Bound the
frame-generation wait when midframe pacing is armed", and its unmerged branch
fix/refresh-midframe-wait at 3f1a41e7 (GPL-3.0-or-later). No shader-cache impact.

- `LARP_SL_MIDFRAME_WAIT_BOUND` (default on, `0`/`off`/`false` restores): adapted,
  not cherry-picked. Upstream's pacer waits unbounded while midframe pacing is
  armed (`made || (!mid_armed && took >= most)`); Causeway's pacer has no
  midframe pacer - its anchor exists only while pacing-from-made is armed and
  already ended at a quarter frame interval. The port therefore bounds that
  armed timeout path at the longest of the plain cap, four frame intervals and
  250 ms, logs fence + waited + bound once per stall, and keeps the existing
  capped shift (at most the plain cap) for the waiting pictures. The made path
  is unchanged whenever the fence signals, and switch-off (or pacing-from-made
  off, which never sets the anchor) is the old wait exactly. Tests:
  `midframe_wait_tests` (armed never-signalling bounded, armed early-signal,
  not-armed plain cap, switch parse/off, zero/large/huge intervals saturating,
  stall log fields). Upstream's live repro was not done and none was done here.
- Follow-up (adv-fgwait): that first version's bound was unreachable while presenting continued, because
  catch_up cleared the anchor at every present and a fresh anchor replaced it unconditionally, resetting
  the stall clock each present (and catch_up let the generated waiting pictures go). While the bound is
  on, catch_up now retains the earliest pending anchor and the generated waiting pictures (the title's
  own picture is still shown at once), and a present sets a fresh anchor only when none is pending, so
  the age reaches the bound and the warn fires once per stall. Bound off is the old clear/refresh/let-go
  exactly; give-up (pause/failure) still clears the anchor and counts the queued pictures, and the FG-off
  teardown counts retained generated pictures as dropped. Regression tests simulate repeated presents
  (anchor retained to the bound with its stall fields; retained queue resolved by take_due with the
  superseded count). A signal landing after the plain cap ends the wait when it lands, with superseded
  generated pictures skipped and counted as any late pictures are.
## Ports Dec 15 (deep-dive-13 item #3: larpcity PRs #6856 + #6855 pieces)

Source: larpcity/larp pull request 6856 ("fix(larp/pieces): check ib == 0 before reading index metadata in bvh_geometry", merged) and pull request 6855 ("fix(gpu/pieces): deduct only queued bytes in take and wake DRAINED on cancel", merged), both by ExzoTikStyle (GPL-3.0-or-later), adapted to Causeway's shapes. No shader-cache impact (`crates/larp-shader` untouched).

- `LARP_BVH_INDEX_GUARD` (default on, `0`/`off` restores): `apps/larp/src/pieces.rs` gains `bvh_index_count(packed, ib, guarded, read)`; `bvh_geometry` passes the switch. Guarded, a drawable with neither packed indices nor a plain index buffer counts 0 indices instead of reading `ib + 8` at address 0x8; packed still beats plain when both are nonzero. Switch off is the old unguarded read. Tests: no-buffer/no-read, packed precedence (packed-only, plain-only, both), and the switch-off read shape.
- `LARP_PIECES_UPLOAD_ACCOUNT` (default on, `0`/`off` restores): `crates/larp-gpu/src/pieces.rs` — `take()` becomes `take_accounted(switch)`; accounted, it deducts only the queued copies' byte sum from `State::bytes` (a concurrent `go_up` reservation being prepared survives) and notifies `DRAINED` after unlocking only when copies were removed. `release_room` now takes the caller's `STATE` guard: the no-upload-memory and stale-piece paths deduct under the lock, drop it, then `notify_all`, so cancelled uploads wake `wait_for_room` instead of the 1 s timeout stall. Causeway's `take()` has no submission number, pin/arena submitted bookkeeping or child-process `PieceRange` harness, so upstream's `take(number)`/pin loop and `in_test_child` D3D12 test are adapted: the hardware test inserts its buffer/piece directly and runs through the same child-process isolation helper. Each reservation is taken xor released exactly once (queued sum in `take`, or one `release_room`), so no double-subtract, underflow or leak; notifications always follow the unlock. Switch off: saturating deduct with no wakeup and `take` zeroing `bytes` across reservations, exactly as before. Tests: concurrent reservations preserved across a take (and zeroed switch-off), cancellation waking a `DRAINED` waiter (switch-off deducts without its own wakeup), and the ignored D3D12 stale-upload shape. Switch registered in `perf_flags::pieces_upload_account`. Not measured live yet.
## Ports 12-15 (deep-dive-13: VODKA card barriers + descriptor epoch)

Source: skuza-oss/vodka (GPL-3.0-or-later), commits 17b0a51 + 7e11294 (card copy barriers) and 24c529a (descriptor epoch hunk), adapted to Causeway behind `LARP_CARD_BARRIERS` and `LARP_DESC_TABLE_EPOCH` (both on unless `0` or `off`); no shader-cache impact, `crates/larp-shader` untouched.

- `LARP_CARD_BARRIERS`: `crates/larp-gpu/src/barriers.rs` gains `card_copy_barriers_before/after` (pure) and `card_copy_before/after`, emitting one enhanced buffer-barrier group through the existing `Buffer` layout as `clamp_after` does, plus a `SYNC_DRAW` constant. Final upstream masks (7e11294): source `shader_sync | SYNC_CLEAR_UAV | SYNC_COPY` with `ACCESS_UNORDERED_ACCESS | ACCESS_COPY_DEST` -> `SYNC_COPY`/`ACCESS_COPY_SOURCE`; destination readable `SYNC_DRAW | SYNC_ALL_SHADING` (direct) or `SYNC_COMPUTE_SHADING` (compute) <-> `SYNC_COPY`, access `ACCESS_CONSTANT_BUFFER | ACCESS_SHADER_RESOURCE` <-> `ACCESS_COPY_DEST`; no `SYNC_ALL`/`ACCESS_COMMON` anywhere. `host.rs::HostList::card_constants_at` uses them around its `CopyBufferRegion`; the private 1 MiB slab stays in COMMON the whole time (a fresh slab needs no before-barrier, a reused one's readable state is taken to copy-dest in the same group), and the preceding/following transitions of the old code are replaced, not duplicated. Off restores the old code exactly (legacy transitions, `uav_barrier_or_global` -- a global UAV drain while `LARP_TARGETED_BARRIERS` is off -- and the `LARP_BARRIER_BATCH` split). Adapted vs upstream: Causeway has no `card_srv_padded` promoted-bindings copy and no `record_buffers` helper (added here, minimal), and the switch is Causeway's (upstream shipped it unswitched). Upstream's `draw.rs` raw-SRV and `rain.rs` hunks of 17b0a51 are not Causeway's shape and were not taken. Tests: the pure mask test (direct/compute x fresh/reused x source/no-source). Not measured live yet; watch a debug-layer run under `LARP_ASYNC_COMPUTE=1` if one is available.
- `LARP_DESC_TABLE_EPOCH`: `descriptor.rs::write_words` publishes `tablefill::written(handle, 1)` under its stripe guard; all direct writers (`record` for constants/shaders/UAVs/samplers, `event_record`, `placed_record`) go through it, and `copy_simple` keeps its bulk call, so no path double-publishes a copy. `tablefill::written` was split into a pure `bump` over the table list so the hit logic is tested on synthetic tables; a `write_words` integration test (synthetic persistent table installed for the test process at a real slot's address) checks the epoch advances for that slot and not for one outside it. Off restores copy-only publishing. No extra lock is taken; `written` early-outs on one `OnceLock` get when no persistent tables are loaded.

## Ports 12-15 (deep-dive-13 item #3: Alt+Enter DXGI hardening)

Source: skuza-oss/vodka (GPL-3.0-or-later) commit 30e05ef, adapted from readmet3xt-lab/Beer-by-Foxhound b001b2f (GPL-3.0-or-later), behind `LARP_ALTENTER_FIX` (on unless `0` or `off`); no shader-cache impact, `crates/larp-shader` untouched.

- `LARP_ALTENTER_FIX`: `host.rs::presenter` keeps the plain factory before `streamline::upgrade_factory` and, when on, makes the `DXGI_MWA_NO_ALT_ENTER` association on the factory actually used, on the plain system factory when it is a different object, and on a distinct `GetParent` factory (pure `association_targets` over raw identities, deduplicated). Causeway has no XeSS-FG swap-chain branch, so upstream's separate XeSS parent arm is not ported; the parent arm here covers any distinct parent. `alt_enter` arms `CHECK_FULLSCREEN` (pure `wants_fullscreen_check`: shown window, `WM_ACTIVATE`/`WM_SIZE`) and `Host::present` calls `leave_dxgi_fullscreen` before both the Streamline-FG and plain present paths: one relaxed load on ordinary frames, one `GetFullscreenState` query per event (`exclusive_after_event`), and `SetFullscreenState(false)` only when exclusive. Off restores the old `GetParent`-only association and skips arming/checking entirely. Default on: the association target in the common no-proxy case is the same factory as before and the call is idempotent; recovery acts only on a confirmed exclusive state. Borderless/`switch_borderless`, F2 cursor, menu fullscreen message, overlay and HDR application are not touched. Tests: the three pure helpers above. Not measured live yet -- live check is Alt+Enter, Alt+Tab away/back and minimize/restore under Streamline FG, watching that the swap chain keeps presenting and the borderless toggle still works.

## Ports Dec 15 (deep-dive-13: larpcity PR #6863 MVFG history retire)

Source: larpcity/larp pull request 6863 (open: "fix(gpu/mvfg): retire replaced history pairs and size MVFG from motion grid") by ExzoTikStyle (GPL-3.0-or-later), adapted to Causeway behind `LARP_MVFG_RETIRE` (on unless `0` or `off`); no shader-cache impact, `crates/larp-shader` untouched.

- `LARP_MVFG_RETIRE`: `crates/larp-gpu/src/mvfg.rs` keeps the depth+motion history as one pair; replacement allocates both copies first, installs them together, and returns the replaced pair so `dlssfg::present` retires it through `Presenting::retire` once the recording list has run (off: the pair is dropped in `generate`, as before). The MVFG context is sized from the motion grid via `Generator::input_size` in `dlssfg.rs` (all other generators keep the render grid; Causeway's fourth generator is Streamline, not upstream's Ditto, and the upstream `streamline_rejection` extraction has no Causeway counterpart, so only the shared `input_sizes_fit` guard in `present` is taken). When the active depth rectangle differs from the motion grid, depth is point-resampled onto the grid by a new cs_5_1 pass under a minimal root signature (4 constants, t0 SRV + u0 UAV in its own descriptor ring) into a lazily allocated R32_FLOAT texture that is only published on allocation success; zero motion/depth sizes are refused up front. Context memory now counts that texture once allocated, reported after the first generation records it. Off restores the old render-sized context, vectors_size frame with unresampled depth, and unretired replacement. Tests: motion-grid sizing for both vector resolutions (and off), input-fit refusal, depth-table coverage, replaced-pair lifetime, scaled-depth retry/reuse, resample-on/off decision, and the depth pass compiling. Not measured live yet -- live check is an MVFG run with display-resolution motion vectors, watching for artifacts after a mode/resolution change.

## Ports Dec 15 (deep-dive-13 items 5 and 6: VODKA a99e7d9 micro-bundle + 24c529a heapfeed timer)

Source: skuza-oss/vodka (GPL-3.0-or-later), commits a99e7d9 ("integrate 18 zero-rebuild PRs") and 24c529a ("zero-rebuild Wave 1 + Wave 2"), deep-dive-13 items 5 and 6 only. No shader-cache impact, `crates/larp-shader` untouched. No new `LARP_*` switch anywhere below: same output, diagnostics-only text, compile-time gating or refusal to call a runtime on a removed device; rollback is by reverting this port.

- Heapfeed timing (24c529a): `heapfeed.rs` gains `FeedTimer`; `written()` takes `FeedTimer::start()`/`finish()` instead of an unconditional `Instant::now()` + `count(HELD_US, ...)`, and `HELD_US` exists only with the `diagnostics` feature. Causeway's `send()` never carried this timer (upstream's second site), so only `written()` converts; the per-frame `line()` clause is conditional the same way. Release builds drop the clock read and atomic per announcement; diagnostics builds are unchanged. Compiles checked with and without the feature.
- `draw::joined` (a99e7d9): in-place merge into the sorted change snapshot (write-behind-read, then truncate), replacing the second `Vec::with_capacity` allocation. Output identical; test pins gap keeping and storage-pointer reuse.
- `sgd5` (a99e7d9): `Record::unpack` gains `out.reserve_exact(next_len - out_pos)` before `resize`, so the last growth does not double capacity past the declared size that the preparation queue charges. Upstream's `unpacked()` iterator and `unpack_with` split were not taken: Causeway has no consumer for them (only `records().map(...)` in the app), and the capacity test used that shape instead with `records().filter_map(unpack)`.
- `mips::Store::note_drop` (a99e7d9): `drop_oldest` now coalesces into the last `going` entry when `(started, frame)` matches via `checked_add` (a new entry on overflow, as upstream). Same sums in `trim`; test pins the four retirement windows from upstream.
- `dlss::unavailable` (a99e7d9): `status()`'s `NOT_USED` branch reports the asked backend's recorded error via `unavailable(asked, why, &MISSING)`. Adapted: Causeway's backends are DLSS/FSR/DLSS_RR (no XeSS constant), so the test's third slot is DLSS Ray Reconstruction.
- FFX/FSR guards (a99e7d9): `ffx::device_removed()` wrapper; `ffx::versions` checks before its first query and again in the first query's failure condition; `fsr::create` refuses after the api check with "the host device is removed"; `fsr::dispatch` checks inside the list closure before any resource transition, counts one SKIPPED and returns without the SDK dispatch (Causeway has no upstream `runtime.missed()` list hook, so the count is the record).

## Ports Dec 15 (deep-dive-13: larpcity PR #6862 MSAA resolve validation)

Source: larpcity/larp pull request 6862 ("validate MSAA resolve endpoints", ExzoTikStyle, GPL-3.0-or-later), adapted to Causeway's older `list.rs` shapes behind `LARP_RESOLVE_VALIDATE` (on unless `0` or `off`); no shader-cache impact (`crates/larp-shader` untouched).

- `LARP_RESOLVE_VALIDATE` (default on, `0`/`off` restores): `crates/larp-gpu/src/list.rs` gains `resolve_dispatch`/`resolve_extent` (pure). Both sides must be Texture2D, source samples > 1 and destination == 1, subresource indices in range for each side's mips*slices*planes shape (this tree has no `barriers::subresource_in_range`), and selected mip extents inside the i32 rect range. Full `ResolveSubresource` only when base Width/Height/DepthOrArraySize and both selected mip extents match; otherwise `ResolveSubresourceRegion` bounded by min(dst, src) selected mip per axis. A refusal returns before `uses()`/`host_written` (after the existing `unlike` check), counted in an atomic and warned once with its reason, matching the `unlike` pattern. Adaptations vs upstream: Causeway's `resolve` binds `host_resource` references and a free `uses(list, resource, state)` wrapper, so the validated arm asks `host_copy` for the `HostTexture` shapes, keeps the free wrapper, and keeps the local `draw_fast` choice between List7 and a List1 cast for regions instead of upstream's direct List7 call; upstream's `list.leave_mesh` has no counterpart here and is not taken. Switch off leaves the old body byte-for-byte: full when base Width/Height match, else the base-clipped region (or nothing when neither fast path nor cast applies). Default ON because the normal valid case (equal bases, mip 0) dispatches identically and only dispatches that were invalid for D3D12 change. Tests: upstream's seven `resolve_dispatch` cases in `spec_guard_tests` (selected-mip clipping with non-zero subresources, matching mips of different bases, full for matching bases, array-size mismatch, per-axis clipping, Texture3D/sample-count refusals, extent-overflow refusals). Not measured live yet; no live run was done for this port.
- Skipped: `dlssfg::catch_up` pop-front. Upstream replaces `mem::take(&mut waiting)` with a `pop_front` loop that lets generated pictures go; Causeway's v27 `LARP_SL_MIDFRAME_WAIT_BOUND` catch_up instead retains generated pictures while a bounded anchor wait is pending (pure `catch_up_split`/`catch_up_keeps_generated` helpers with their regression tests). A pop-front port would have to re-queue retained pictures to preserve that, for no measurable gain (`Shown` carries no owning resource, and taking a `VecDeque` is already O(1)), so the v27 code and tests stand untouched.

## Ports Dec 15 (deep-dive-13: larpcity PR #6873 descriptor rebind, logical-extent piece)

Source: larpcity/larp pull request 6873 ("fix(gpu/descriptor): rebind indexed buffer views at submission and retry failed aliases", open) by ExzoTikStyle (GPL-3.0-or-later), adapting only the pieces that map cleanly to Causeway's older shape, behind `LARP_DESC_REBIND` (on unless `0` or `off`); no shader-cache impact, `crates/larp-shader` untouched.

- `LARP_DESC_REBIND`: `crates/larp-gpu/src/shadow.rs` gains the pure `logical_offset((start, len), address)` and `refresh_clamp` helpers; `offset_in` is `logical_offset` over the copy's span (identical), and `Shadow::refresh` / `refresh_asked` (the latter diagnostics-only) validate the asked address under the switch: outside the logical extent they refresh/answer nothing, inside they clamp to `len - offset` instead of `start + len - address`, which underflows for a padded view starting past a smaller registered buffer. Off restores the old unchecked clamp exactly, including for owned copies (the guarded path also skips holding an owned copy for an out-of-extent ask, as upstream). `descriptor.rs::entry_at` was split into the pure `entry_of` over the one record snapshot it already read (no behaviour change; upstream needed the split for its `BufferPick`). Tests: the logical offset/clamp (in, at/past the end, before the start, padded-view-no-refresh) and `entry_of` (unshifted view, kind-shifted, wrong tag). Not measured live yet.
- Skipped, with evidence: the stripe-locked BufferUsers/BufferRead slot revalidation with submission-drain handoff, bounded `refresh_holds` tied to `Flight`, the Acquire/Release lock-free swap check and the deterministic-vs-transient placed-alias refusal split (`Installed` weak memo, `BufferFailure` from `on_element`/`buffer_srv`/`buffer_uav`) all hang off upstream's `Again::Pick`/`BufferPick` make path and `draw` `Picks` keyed by (watch, window); Causeway's `make_from` has no pick mode, its `Picks` is bucketed (`LARP_PICKS_BUCKETS`) and built from `buffer_copy_watched` + `entry_at`, and `let_go_taken`/`insert` differ in shape -- porting them is the upstream rework, not an adaptation, so they stay out until that shape lands here. The adjacent-window `taken` widening is subsumed in Causeway by `buffer_copy_watched`'s whole-extent watch. `descriptor.rs`/`tablefill.rs` needed nothing further: the table epoch (`write_words` -> `tablefill::written`), the record-read yield budget and `entry_at`'s single snapshot were already in.

## Ports Dec 15 (deep-dive-13: larpcity PR #6097 assessment + PR #6869 strict resize)

Source: larpcity/larp PR #6097 (vanya890, GPL-3.0-or-later; reviewed, mostly already in Causeway in original form — see the report) and
PR #6869 (ExzoTikStyle, GPL-3.0-or-later), adapted behind `LARP_SL_SETOPTIONS_STRICT`. No shader-cache impact.

- `LARP_SL_SETOPTIONS_STRICT` (default on, `0`/`off`/`false` restores): `dlssfg::before_resize()` now returns whether the
  swap-chain change may proceed (`resize_may_proceed` pure helper + test). Strict and generation active: the switch-off
  attempt comes first, and a refused off (only a clean `RESULT_OK` accept counts — `streamline::dlssg` reports only that,
  never the out-of-VRAM warning) returns false before any DLSS-G state is cleared, so the earlier frame, tagged
  timestamp and stuck counters survive for the retry. Both host call sites (dead-window presenter replacement and the
  size-mismatch `ResizeBuffers`) return `None` for that present and retry at the next, where the same checks re-enter.
  Switch off: the old proceed-anyway exactly, including arming the rearm-release cycle on a refused resize off.
  Causeway already retried via those checks, so upstream's `replace_presenter` helper shape is not ported. Not measured live yet.

## Port Dec 15 (deep-dive-13: fast-turn motion vectors, larpcity/larp PR #3362)

Source: larpcity/larp PR #3362 by moistman7 (GPL-3.0-or-later), root-caused by SASKOMANDO in SAS CNF LARP LAUNCHER 1.4.2; addresses upstream issue #2908 (doubled silhouettes with frame generation). Behind `LARP_FAST_TURN_MV` (on unless `0`/`off`); no shader-cache impact, `crates/larp-shader` untouched.

- `LARP_FAST_TURN_MV`: the title turns the last frame's camera only part-way towards the current one when the between-frame turn exceeds about 330 degrees a second times the frame time, and the motion vectors are built from that last camera, so a fast turn reported a fraction of its real motion (upstream's recording: about a fifth) and the upscaler/frame generation drew the followed subject twice. `crates/larp-game/src/hooks.rs` gains `Hooks::turn_limit: Option<Load>` (the gated test pins the shape: one `ja rel32` made nops of its length, nothing else moved); `apps/larp/src/hooks.rs::turn_limit` applies it through the existing checked `larp_loader::patch` before the title runs, called from `run.rs` beside `rain_height_range`. Adapted vs upstream: Causeway's hook table is title data, so the entry's offset and bytes are NOT in git -- the local title-data file's hooks entry gains the one `turn_limit` field (the in-repo stub table is empty and needs no change), and the upstream test's exact-offset/byte assertions stay out of git with it. Upstream's opt-in escape hatch `LARP_TURN_LIMIT=1` is inverted to Causeway's default-on `LARP_FAST_TURN_MV` (`0`/`off` leaves the limit exactly); only the inverted name is carried. `crates/larp-gpu/src/pipeline/manifest.rs` lists the switch runtime-only, so an A/B keeps the warm manifest. Tests: the switch parse (`fast_turn_mv_enabled`) and the gated table-shape test. Not measured live yet -- live check is a fast mouse turn on foot with frame generation on, watching for doubled/broken silhouettes with the switch on versus off; slow turns should be unchanged either way.

## Ports Dec 15 (deep-dive-13 item: larpcity PR #6858 refused buffer SRVs)

Source: larpcity/larp pull request 6858 ("fix(gpu/byteviews): clear refused buffer SRVs and reuse null constants", ExzoTikStyle, GPL-3.0-or-later), adapted to Causeway's older shapes. No shader-cache impact (`crates/larp-shader` untouched).

- `LARP_SRV_REFUSAL_FIX` (default on, `0`/`off` restores): `byteviews::srv` returns `Option<&ID3D12Resource>`; with the fix on a refusal (by-element past 4 GiB, or a refused TryCreate by byte offset) writes a null buffer view instead of leaving the reused slot's old descriptor, and `finish_srv` is the pure seam (success writes the buffer, refusal with the fix writes `None`, refusal off writes nothing). Causeway has no stride table for raw views, so `raw_at` clears the shift before the attempt and, on refusal, clears the kept reference and returns `None` without publishing; `null_raw_at` uses the new `null_buffer_view(device, at)`; `heap_view` stores `u64::MAX` into its range start (its untried marker) on refusal so no range is cached for a view that was never made; `buffer_srv_on` returns `None` on a refused creation (counted in `REFUSED_VIEWS`, with the existing `left_null`/`null_buffer` diagnostics) so the caller's shift publish never happens. In `draw.rs`, `place` pushes a refused slot back to `singles` and returns `None` without inserting it into `list_views`, and the new `constant_slot` does the same but falls back to `null_constants()`, so a single refused constant SRV reads zeros and the draw/dispatch proceeds; diagnostics counting moves into `constant_slot`/`null_constants` only with the fix on (off keeps the old counts at the old sites). Upstream`s `descriptor/stage.rs` and `pipeline/blobs/hardware_test.rs` update does not apply here: Causeway's base has no `byteviews::srv` callers in those files (only `descriptor/host.rs` calls it, both updated). Tests: pure `refused_srv_clears_the_previous_buffer` (stale `Some(11)` reproduction, off behaviour) plus two ignored native-D3D12 tests (`refused_raw_srv_releases_the_slot_reference`, `refused_constants_keep_the_draw_and_reuse_the_null_slot`) that need `LARP_BYTE_VIEWS=0` in their own process; the `place`/`heap_view` refusal branches share the `raw_at` seam those cover and have no pure test (they need a scratch chunk / fed heap). Not measured live yet.


## Ports Dec 15 (deep-dive-13 item: larpcity PR #6864 Reflex submit end)

Source: larpcity/larp pull request 6864 ("fix(gpu/reflex): pin frame tokens across mode resets and end SubmitEnd at final signal", ExzoTikStyle, GPL-3.0-or-later), adapted to Causeway's older shapes. No shader-cache impact (`crates/larp-shader` untouched).

- `LARP_REFLEX_RESET_DEFER` (default on, `0`/`off` restores giving the mode at once): upstream replaces the `ACTIVE`/`LAST`/`TICK`/`FLIPPED`/`BUILT` atomics with one `Submitting` mutex holding `users`, plus a `Token` taken before numbering and a `GIVING` lock carrying the last invalidated frame. Causeway's shape differs (a `Backend` enum for Streamline vs NVAPI, the depth-sleep gate over `LAST`/`PRESENTED`, and the limiter's separate `LIMIT_GIVEN` re-give), so the statics stay and only the guard is ported: `Submitting` gains `users`; `tick_begin` takes a `Token` before numbering and holds it over the sleep and the simulation-start marker; `Presentation::pin` takes one over tagging and Present. `give()` (now under the module-level `GIVING` lock) defers while `users != 0` -- `GIVEN`/`LIMIT_GIVEN` unchanged, so the next `api()` retries without waiting on the driver -- and a landed change stores `LAST` into `INVALID_THROUGH`, clears the posted/current queues and the tick/flipped/built/presenting bookkeeping. `mark()` rechecks `frame > INVALID_THROUGH` under `GIVING`, so a caller that read its number just before a reset cannot mark under the new mode. Default ON because with no token in flight the driver call sequence is exactly the old one; the only changes are the deferral and the stale-frame drop on a mode change. With the switch off, no token is taken, nothing is invalidated or cleared, and `mark` does not take the lock: the old behaviour exactly.
- `LARP_REFLEX_SUBMIT_FINAL` (default OFF, `1`/`on`/`true`/`yes` takes it; anything else is the old path exactly): upstream adds a `Presentation` (reserve the submit thread's frame, `submitted()` after the last list, `present()` bracketing only the swap chain call, `before_fence` gating the synchronous wait registration on the signal) and threads it through `Host::run_own`/`send_frame`, `submit_locked`'s final group, `execute_own`, `present_swap_chain` and `dlssfg`'s show/proxy/pacer paths. Causeway has no `present_swap_chain` (its `Presenting::present` and the host present call `Present` directly), no `send_frame` staging (its `submit` waits its synchronous groups inline and `run_own` executes and signals at once), no FSR-proxy show path in `dlssfg`, and no `slfg::before_present` frame argument (Streamline tagging reads `presenting_frame()`), so those pieces are skipped with that evidence and the rest is adapted: `reflex::presentation()` reserves the frame at `Host::present` (empty while the switch is off) and sets `PRESENTING` as before, so Streamline tagging is unchanged; the host copy ends submission after `execute_own`'s sent-and-signalled submission or the synchronous `submit` (only when it sent); `run_own` calls `before_fence` after its `Signal`, so a failed signal emits no `SubmitEnd` and the caller's fallback copy ends it instead; `dlssfg`'s first-generated and kept-fallback shows carry the frame, its one-list painted case ends submission after the evaluation list that painted the back buffer, catch-up/paced shows pass `None`, and `PresentStart`/`PresentEnd` bracket each swap chain call through `reflex::present`. Streamline frame generation pins the frame for its constants tag and ends submission after its tagged HUD-less list is signalled (the Frame Warp record rides that list, as it does the host copy's); Streamline presents internally, so there is no Present call of ours to bracket there. `PRESENTED` is still counted once per reserved frame (in `clear()`), keeping the depth gate's accounting as `present_end` had it. Default OFF because the success-path timing of `SubmitEnd` changes (the marker order does not) across the frame-generation, Streamline and Frame Warp paths, and none of that could be run here; the queue keeps the exact old `present_begin`/`present_end` bracketing behind the switch. Upstream's `host/compare_landing_tests.rs`, `host/safe_stamp_tests.rs` and `barriers/scope_hardware_test.rs` signature updates do not apply: those files and their `run_own` callers do not exist in this shape (the one `run_own` caller is `dlssfg`, updated). Tests: pure switch/invalidation/`submit_end_due`/`before_fence` tests plus source-flow assertions over `queue.rs`/`host.rs`/`dlssfg.rs` (the real D3D12/Reflex/NVAPI calls need a device and a driver). Not measured live yet.

## Port Dec 15 (deep-dive-13 ds1450: DirectStorage 1450 reclaim-and-retry, vodka PR #2619)

Source: skuza-oss/vodka pull request 2619 (GPL-3.0-or-later), adapted to Causeway (it has no in-memory inflate cache to shed; the decoded-result store's pending writer queue, at most 256 MiB, is). No shader-cache impact (`crates/larp-shader` untouched).

- `LARP_DSTORAGE_PRESSURE_RETRY` (default on, `0`/`off` restores): `read_from`'s loop is extracted to `read_exact_with(out, offset, read, release)`; on a first `ERROR_NO_SYSTEM_RESOURCES` (1450) from `seek_read` it calls `store::release_queued()` once -- the queue under its lock is taken and dropped outside it, `WRITING` and the index are untouched, so unlike `stop_writing_with` later results store again -- then resumes at the first unread byte. A second 1450, EOF or any other error returns the old HRESULT (`0x800705aa` for 1450) with the partial prefix exactly as the old loop left it; switch off passes no release, disabling the arm so the old single-pass loop is verbatim. The same switch guards `store::load`'s header read: `header_verdict`/`header_action` keep a short or mismatched header emptying a foreign/new store, but any other read error fails the store open (files intact) instead of truncating both store files; off empties on any unreadable header as before. Tests: injected partial-read/1450 resume with release ordering and offset, the boundedness table (non-1450 passthrough, 1450-twice, 1450-then-other, 1450-then-EOF, switch-off), queue shed accounting and still-writing, and the header verdict/action table. Not measured live yet -- failure-path only, so a normal session should show no delta and no shed warning.

## Port Dec 15 (deep-dive-13: startup executable in place, larpcity/larp PR #6868)

Source: larpcity/larp pull request 6868 ("perf(larp): prepare startup executable in place", ExzoTikStyle, GPL-3.0-or-later), adapted to Causeway older shapes behind `LARP_STARTUP_EXEC_IN_PLACE` (on unless `0`/`off`). No shader-cache impact (`crates/larp-shader` untouched; the switch is runtime-only in the warm manifest).

- `LARP_STARTUP_EXEC_IN_PLACE`: `crates/larp-loader/src/prepare.rs` gains `prepare_owned(Vec<u8>)`, which hashes and parses the bytes then patches the same allocation; `prepare(&[u8])` delegates via `to_vec()`, so title-DLL preparation is unchanged and output bytes/hash/info are identical (loader unit test pins owned == borrowed on a synthetic PE32+ header, patched flag set). `apps/larp/src/run.rs` reads the exe into `prepare_owned` by default and retains no original copy; `prepared` still drops immediately after `load`. Off restores the old path exactly: read, `prepare(&original)`, original dropped after `load` (Causeway already dropped it there, unlike upstream where it was held to the virtual-HUD branch, so upstream whole-run retention removal has no counterpart here). Upstream re-reads the exe inside its opt-in virtual-HUD branch and BLAKE3-verifies it before `hud_virtual::install`; Causeway has no virtual-HUD branch, so `read_hud_original(exe, hash)` lands as the tested helper (hash match returns the bytes, mismatch errors) and the 32-byte hash is retained for its future caller instead of an executable-sized copy. Tests: loader owned/borrowed equivalence, run.rs helper match/mismatch. Not measured live yet -- live check is a normal start watching startup memory/peak and the build line.

## Port Dec 15 (deep-dive-13: 8 GB stream headroom, larpcity/larp PR #6865)

Source: larpcity/larp pull request 6865 ("fix(gpu): give 8 GB stream pools headroom, let thinning recover, split kept-drop logs", aptenstudio, GPL-3.0-or-later), adapted to Causeway's older shapes behind `LARP_STREAM_8GB_HEADROOM` (on unless `0`/`off`). No shader-cache impact (`crates/larp-shader` untouched; the switch is runtime-only in the warm manifest).

- `LARP_STREAM_8GB_HEADROOM`: Causeway's `pager.rs` had no automatic stream budget (only the explicit `--stream-budget` in `ASKED` lowered the title pool, warning when it could not), so the port adds upstream's `auto_stream_budget_for_adapter` (with `Host::adapter_memory`/`uma_classification` in `host.rs`) at the new end state: under the 10 GiB gate (dedicated memory discrete, uncapped system budget UMA) the automatic share is the room (`min(process budget, gate)`) less `DISCRETE_REST` (4 GiB), 64 KiB aligned, floored at `AUTO_FLOOR` (2400 MiB); without the headroom the pure helper still computes upstream's predecessor share (discrete a third, UMA a third either way) for its tests, but the runtime path with the switch off does no automatic lowering at all, which is Causeway's exact pre-port behaviour. An explicit `--stream-budget` still wins; a non-lowering automatic share logs at info (explicit still warns), and `budget_starved` now only warns for `BUDGET_ASKED`. `lower_budget` factors through the pure `lower_pool_budget`.
- Part 2 skipped, with evidence: upstream removes the `pool_milli >= 900` hold from `cardmem::Pressure::step`. Causeway's `cardmem.rs` has no Pressure machine at all (no `Pressure` struct, `Sample`, `pool_milli`, `adaptive_drop`, `RAISE_FRAMES`/`LOWER_FRAMES` -- searched; only `note_pressure`/`pressed`/`near_budget` over the system look), the same absence earlier noted for Vodka #2669's thinning. Nothing is invented to stand in for it.
- Kept-drop split (part 3): `mips::Store::drop_oldest(frame, why)` now takes a `cardmem::KeptDrop` from the pure `drop_reason(limit, kept, room)` (ceiling first, then the heaps-short look; Causeway's extra over-target loop labels its drops Target unless already over the ceiling). `cardmem` counts `Target` and `Ceiling` apart (two new counters) and `since_line` says them apart when the switch is on, summed into the old clause when off.
- Tests: pager budget table (6/7/8/10/16 GB, UMA gate/floor/exhaustion, 64 KiB alignment, missing figures, a monotonic sweep, only-lower), switch parse, starved gating by budget source; cardmem reason counts and both line wordings; mips drop-reason table. Not measured live yet (no game run here): live check is an 8 GB card with no `--stream-budget` asked, on versus off at the `streamed memory:` line and the account line's kept-drop split.

## Port Dec 15 (deep-dive-13: stage slot reclaim, larpcity/larp PR #6885)

Source: larpcity/larp pull request 6885 ("fix(gpu/descriptor): reclaim unused staging slots when a recording thread exits", ExzoTikStyle, GPL-3.0-or-later), adapted to Causeway's older `stage.rs` shape behind `LARP_STAGE_SLOT_RECLAIM` (on unless `0`/`off`). No shader-cache impact (`crates/larp-shader` untouched; the switch is runtime-only in the warm manifest).

- `LARP_STAGE_SLOT_RECLAIM`: `MINES` becomes weak (`Vec<Weak<Mutex<Mine>>>`, matching `OPEN_SETS`), `sweep` factors through `sweep_at(frame)` and prunes dead entries inside the registry lock (releasing it before locking a mine or dropping its last strong reference, so a worker exiting mid-sweep returns its slots from its own drop, not under the registry lock), and `Mine` gains a Drop that appends only its remaining unused `slots` to `heap.free` once (free-list guard gone before `self.set` drops and retires its views). Off restores the old behaviour exactly, not merely the slot return: mines are then also held strongly in `MINES_HELD` (never pruned, cloned by the sweep as before) and Drop returns nothing. Adapted: this tree's `sweep` has no incremental table/placed cursors (upstream's `TABLE_CURSOR`/`PLACED_CURSOR`), so only the frame moves into `sweep_at`; and there is no `crate::host::alone_in_process` here, so upstream's process-isolated tests become pure local-registry tests plus an ignored D3D12 test that skips if another test already made the staging region in the process. Tests: `return_unused` once-and-reuse and off (pure), `prune_mines` over a real spawned thread that exits (pure), and the ignored thread-exit D3D12 test. Not measured live yet (no game run here): live check is many short-lived recording threads, on versus off at the staged-region-full line and the account line.
## Ports Dec 15 (deep-dive-13 item: larpcity PR #6861 PadHaptics rearm)

Source: larpcity/larp pull request 6861 ("fix(gpu/hle): Resume PadHaptics on reconnect and reject stale mixer frames", ExzoTikStyle, GPL-3.0-or-later), adapted to Causeway's older `haptics.rs` shape behind `LARP_PAD_HAPTICS_REARM` (on unless `0`/`off`). No shader-cache impact (`crates/larp-shader` untouched).

- `LARP_PAD_HAPTICS_REARM` (default on; `0`/`off` restores the old behaviour exactly): `PLAYER_STARTED` is now a `Mutex<bool>` player-alive latch serializing F10 mode changes, pad-connection callbacks, player-thread exit and shutdown (taken before the ring lock; the mixer and playback loop take only the ring lock). Capture carries a generation (`CAPTURE_GENERATION`, odd = capturing): the mixer's output step takes a `Capture` token and rechecks it under `RING_STATE`, so a frame captured before a suspend+resume that cleared the ring is dropped while current-generation samples land, and a repeated connection (state unchanged) keeps queued samples. A `PlayerExit` drop guard in the spawned thread closure releases capture and the latch on any exit, including a panic unwinding out of the player (Causeway's `player::run` leaves `PLAYER_RUNNING` set on that path; the guard clears it too), so the next connection or mode change can start a new player thread; `LIVE_DISABLED` keeps an F10-off from being rearmed by a reconnect, and shutdown (`STOP` under the latch) never respawns. Adapted: this tree has `ACTIVE`/`STOP`/`PLAYER_RUNNING`, no `LIVE_DISABLED`, no `auto` value from its F10 row (the parser here still reads `auto`, present-gated, as upstream), no `wake_player` (the player re-finds the endpoint on its own loop) and no upstream `stop()` (the serialized half of `end()` is factored as `stop_haptics`); the connect callback is wired at the "PlayStation pad connected" site in playstation's host scan. Tests: child-process-isolated `delayed_mixer_write_is_dropped_after_resume`, `auto_reactivates_capture_on_reconnect` (duplicate connect keeps samples, F10-off blocks rearm, exit guard releases, shutdown does not respawn), `player_unwind_releases_capture_and_latch`, `rearm_off_restores_the_old_active_latch` (with `LARP_PAD_HAPTICS_REARM=0`), plus pure switch/mode parse tests. Not measured live yet (needs a DualSense on USB, reconnected mid-run): live check is haptics returning after a USB replug in `auto`/on, and staying off after an F10 off across a reconnect.

## Port Dec 15 (deep-dive-13: out-of-process crash dump, larpcity/larp PR #6904)

Source: larpcity/larp pull request 6904 ("fix(loader): write the crash dump from outside the crashing process", gamingwithhomie, GPL-3.0-or-later), adapted to Causeway's older `crates/larp-loader/src/crash_dump.rs` and `apps/larp/src/main.rs` shapes behind `LARP_CRASH_DUMP_OUT_OF_PROCESS` (on unless `0`/`off`/`false`/`no`). No shader-cache impact (`crates/larp-shader` untouched; the switch is runtime-only and normal runs are unchanged, only the crash path differs).

- `LARP_CRASH_DUMP_OUT_OF_PROCESS` (default ON; `0`/`off` restores the old behaviour exactly): the parked `larp-crash-dump` thread keeps its snapshot copy and now also the faulting thread's `EXCEPTION_POINTERS` address; it starts this same program as `larp crash-dump kind=... pid=... thread=... pointers=... out=...` (`CreateProcessW`, no window, no inherited handles) and waits a bounded time. The helper is dispatched in `main` before the CPU guard, the log, the D3D12 choice and the profiler (this tree parses the command line first thing in `main` for it, where upstream parses after them), opens the crashed process with query/read/dup-handle access, reads the exception there (`ClientPointers`), and writes with the same `Kind::flags()` as before. The `.part` is named `.dmp` only when the helper exits 0 with a non-empty file (`settle`: rename, remove, or leave a still-writing helper alone). Past its limit (2 min `small`, 20 min `full`) the helper ends the crashed process with the exception's code. The helper serves only another instance of this same program: it refuses its own pid and any process whose full image path differs from its own (case-insensitive), before writing anything or opening a terminate handle. Upstream's opt-out name `LARP_CRASH_DUMP_INSIDE=1` is inverted to this tree's default-on name, so `0`/`off` here is the old in-process path; Wine (no `larp_core::wine` in this tree, so a local ntdll `wine_get_version` check in `crash_dump.rs`) and a helper that does not start also keep the in-process dump, with its old hang risk. `apps/larp` has no upstream `nv-profile`/`tdr` commands, so the hidden-subcommand test checks this tree's `nvprofile` instead. Tests: command-line round trip and quoting, refused/incomplete requests, whole-only naming, a dump of a child process from outside (exception thread and code checked), the whole path through the helper with the test binary as helper, refusal of another program and of its own pid, the switch parse, and the hidden subcommand in `apps/larp`. Not measured on this PC yet: no crash of the game was run here (and none may be); live check is a crash with the switch on (dump written, process ends) versus `0` (old in-process dump), plus a security-product machine where the second process start might be blocked (which falls back inside).

### Fix round (approved head `78efbf00`, four commits after the reviewed head)

Upstream PR #6904 then got a CHANGES_REQUESTED review (hol0slic3r, fake-clock/synthetic checks) and four fix commits, approved at `78efbf00`; this port now carries the same logic, still behind `LARP_CRASH_DUMP_OUT_OF_PROCESS` (default on):

- `5afdc0eb` (helper input): the dump thread hands each helper its own never-freed, never-rewritten `Handed` copy (pointer pair + primary record + context, pointing into itself) made from the snapshot, instead of the faulting thread's own `EXCEPTION_POINTERS` address, whose wait can end before dequeue or during the dump. `Snapshot` no longer keeps the address at all. `Worker::dump` splits into `post`/`collect` so tests can order dequeue against wait-end without sleeping (`helper_input_survives_a_late_dequeue`, `helper_input_survives_a_timeout_during_work`, `no_exception_hands_over_nothing`).
- `6307e575` (deadline setup / wait failures): the helper fails before writing anything when it has no terminate handle or no deadline thread; the deadline waits on an `mpsc` channel (stands down on any return, only a full timeout is expiry, `expired`/`expiry_code` report whether ending the crashed process worked); waits are tri-state (`Waited`/`waited`, `Ended::of` reads the exit code only once the helper is known ended), and failed waits are reported as failed (`could not be waited for`, `the wait for the dump failed`), never as timeouts (`a_failed_wait_is_not_a_timeout`, `deadline_passes_only_by_time`).
- `2db402a8` (metadata error): after a clean helper exit, only `NotFound` means no file; any other `metadata` error keeps the part under `.part` (`Settle::Keep` via the new `apply`, which also owns rename/remove) with the error and path said, instead of deleting a whole dump (`a_part_that_could_not_be_looked_at_is_kept`, on-disk checked).
- `78efbf00` (in-process wait budget): `Kind::fault_wait_ms(outside)` restores the pre-helper wait (the dump's own limit) when no helper was chosen from the start (switch off, Wine); with a helper it stays limit + 60 s, and a helper that did not start leaves the longer wait (`wait_budgets`, `Worker::outside`).

Upstream's `docs/architecture.md` / environment-variables / troubleshooting updates for the fix round have no counterpart in the required Causeway doc set; their substance is in the `docs/switches.md` row above. Still not measured on this PC (no crash run); the new tests are the deterministic orderings the reviewer used. No shader-cache impact.
