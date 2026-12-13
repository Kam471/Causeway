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
