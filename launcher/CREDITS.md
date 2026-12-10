# causeway: credits and licence

causeway is a modified version of the **VODKA launcher** by skuza and contributors
(https://github.com/skuza-oss/vodka), licensed GPL-3.0-or-later. Modified 2026-12-09.

causeway is licensed GPL-3.0-or-later as well. The full licence text is in [LICENSE](LICENSE).
If you share a causeway binary, share this source folder with it.

## what comes from vodka

- the window shell: frameless title bar, rail, page and footer action bar (`src/shell.css`, `src/style.css`)
- the 14 theme tokens and the six palettes, ember by default (`src/theme.css`, `src/palette.ts`)
- the palette studio drawer, settings rows, segmented controls, switches and the console pane
- the icons (`src/icons.ts`, trimmed from vodka's `controls.ts`; the ones marked "drawn for causeway" are new)
- the Tauri 2 + Vite + TypeScript project layout and the strict content security policy
- the Archivo font files in `src/fonts/`, under the SIL Open Font License (`src/fonts/OFL.txt`)
- second pass: the idea of quick presets and of a live fps readout read from the log's "N fps" lines
  (vodka's `ingestLogMetrics` in `src/main.ts`; causeway's version is rewritten for this log)

## what changed

- every page was rewritten for one job: starting the daily script (`play\bin\launch.ps1`, or `launch-200-fix.ps1`) with chosen switches
  (play, all switches, console on `play\logs\play.log`, settings with rollbacks)
- the Rust backend was replaced (`src-tauri/src/model.rs`, `rig.rs`, `main.rs`); its logic is ported
  from an earlier PowerShell prototype
- removed: the updater and every network call, runtime downloads and installer, the keybind
  editor, settings.ini handling, hardware probing, vodka's own exe and config handling, the
  community links
- all interface text is lowercase; the name is Causeway
- second pass (2026-12-09): easy and advanced modes, the speed-or-looks stops, profiles (the optional
  `profiles` key of launcher.json), the launch diff, grouped switches, run history and the
  last-session summary, log search and jump to errors, the shader cache size readout

## ideas from other launchers (second pass)

No code was copied from any of these; each idea was written anew for causeway.

- **OceanDrive** by SpaYco (https://oceanport.site/SpaYco/OceanDrive, GPL-3.0-or-later), `launcher/`:
  keeping the last runs' logs and picking one run to look at; a preset that shows what it sets
  before it is used; controller or keyboard and mouse as one plain choice; settings that save by themselves
- **Thanos Larp** by LovelyCrybaby (https://github.com/LovelyCrybaby/thanos-larp, GPL-3.0),
  `launcher/Thanos Larp.ps1`: the shader cache status readout (files and size), the graphics card
  summary, and a benchmark entry (here only a note on how to compare two setups by hand). Its
  THANOS_* switch names are not used, and causeway has no "clear cache" action
- **larp** by larpcity (https://github.com/larpcity/larp, GPL-3.0-or-later) and **larp-xmem** by
  DekompileDisDih (https://github.com/DekompileDisDih/larp-xmem, GPL-3.0), `docs/launchers/*.bat`: series s
  or series x and gamepad or keyboard and mouse as start choices
- **VI-Ultrawide** by outcome (https://github.com/outcome/VI-Ultrawide, no licence): looked at for
  ideas only. It is a display mod without a launcher, so nothing was taken from it

## third pass (2026-12-10)

- **pc setup** (settings): the idea and the list of checks (nvidia shader heap via the exe's `nvprofile`
  command, hardware gpu scheduling, pagefile, controller remappers and overlays, free disk) come from vodka's
  `launcher/src-tauri/src/pcsetup.rs`; the defender exclusion of only the shader cache folder comes from
  larpcity's `docs/launchers/2b-Optional-Defender-Exclusion-RunAsAdmin.bat` (GPL-3.0-or-later). causeway's
  `src-tauri/src/pcsetup.rs` is written anew. checks only read; each fix runs only from its button.
- also new: close game from the play button, a copy of play\data before every start, crash causes named in
  the last-run summary, the window coming back when the game ends.

## fourth pass (2026-12-10)

The look was rebuilt on vodka's layout, so easy and advanced now share one chrome. From vodka
(`launcher/src/main.ts`, `shell.css`, `style.css`, GPL-3.0-or-later):

- the frame: rail with the wordmark, the pages and a version card; the page; the full-width footer bar with
  the status on the left and the main button on the right (`mountShell`, `.rail`, `.actionbar`, `.btn-launch`)
- the home: a big title with one accent word, a one-line subtitle, "quick settings" with a link to the full
  list, rows of label, hint and segmented pills (`renderPlay`, `.quick-card`, `.quick-item`, `.segmented`)
- the feature card with a status dot under the rows (vodka's `.mfg-inline-bar`), here for weather and rain
- the status line at the bottom of the home (vodka's `.facts-bar`): here the gpu, the build, the play folder
  and the pc checks count
- pc setup as a page of its own with a count badge in the rail (vodka's `Setup` tab and `nav-badge-setup`)

Written for causeway: what the rows set (series s or x, frame cap, frame generation, shader set, speed or
looks, picture and controller pills, profiles), the daily bar with "back to daily", "apply all" on pc setup
(the fixes that need no restart, one after another, behind a second click), the quiet easy / advanced switch
in the rail, and the new icons (`arrowRight`, `wrench`, `shield`). vodka's name, logo, "by skuza" badge,
community and ko-fi buttons are not used.

Also in this pass: the switches the daily script gained in ab-1219 and ab-1220 got rows in `src/features.ts`,
and the dualsense touchpad became a pick (off, map, map and swipes, split) as the script now has it.

## fifth pass (2026-12-10)

- **Ignition** by zro-zro-zro-zro (https://github.com/zro-zro-zro-zro/Ignition, MIT): the crash help idea
  (an exit code in, its meaning and a fix out) and its list of exit codes and meanings, from `CrashHelp.cs`.
  The fixes are rewritten for this pc, and its game-image crash offsets are left out. Also the idea of a
  play time readout. No code copied.
- **Ignition** again, ui ideas only, no code copied (MIT): a background picture the user picks themselves
  (causeway ships none), a shortcuts list and a collapse button in the rail, play time shown big on the home,
  and a menu next to the play button. Its top tab bar, layout designs and settings modal are not used.
- reviews by Muse Ember 1.1 and Gemini Neon picked this pass's fixes: slim hero, named changes, a plain
  last-session verdict, pc setup badges, dated rollbacks.
- **VIceStation** by Nicknrss (https://github.com/Nicknrss/VIceStation, GPL-3.0): the ideas of using the launcher
  with a controller (d-pad moves, a picks, b back, lb/rb change page, y plays) and a live session timer.
  Written anew; no code copied. Its downloader, updater, auto-tuning and save tools are left out.
- save details (mission name, progress, autosave) are read from each save slot's small header file, read only,
  in the format Ignition's `Saves.cs` reads (MIT; save format notes by ZeroNuxi). Written anew.
