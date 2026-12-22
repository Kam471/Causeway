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

- the Windows pages start `play\bin\launch.ps1` with chosen switches
  (play, all switches, console on `play\logs\play.log`, settings with rollbacks)
- the Windows backend (`src-tauri/src/model.rs`, `rig.rs`, `windows.rs`) was ported
  from the owner's `gimzzy-launcher.ps1` prototype
- removed: the updater and every network call, runtime downloads and installer, the keybind
  editor, settings.ini handling, hardware probing, vodka's own exe and config handling, the
  community links
- all interface text is lowercase; the name is Causeway
- second pass (2026-12-09): easy and advanced modes, the speed-or-looks stops, profiles (the optional
  `profiles` key of launcher.json), the launch diff, grouped switches, run history and the
  last-session summary, log search and jump to errors, the shader cache size readout

## macOS developer preview

The Mac page reuses Causeway's artwork and branding. Its Rust backend and Metal check are
new. See the [porting notes](../docs/macos.md#reference-projects) for design references.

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
  larpcity's `docs/launchers/2b-Optional-Defender-Exclusion-RunAsAdmin.bat` (GPL-3.0-or-later), and the
  optional process exclusion for the game layer executable follows larp-rtx `c5d6ac55` (GPL-3.0). causeway's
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
- **VIceStation** again, for the achievements page (Nicknrss, GPL-3.0), this time with code ported:
  the achievement list (names, descriptions, gamerscore, hidden flags) comes from its `shared/achievements.ts`
  (gathered from gta.wiki and gamesfuze); the record formats follow its `electron/achievement-watch.ts`; the
  unlock rules (a game id is linked once, each event counts once, the mythic entry follows the others) are
  ported from `electron/achievements.ts`; the page and toast layout follow `AchievementsPage.tsx` and
  `AchievementToast.tsx`; the badge drawings in `src/achievement-icons.ts` are ported from its
  `AchievementIcon.tsx` (VIceStation's own drawings, no official art). The trophy in the rail, the tier
  colours and the css are our own. Its toast sound, search box and translations are left out.

## sixth pass (2026-12-13)

- **Kira-Launcher** by realBritakee (https://github.com/realBritakee/Kira-Launcher, GPL-3.0):
  - the setup flow, after `src/setup.rs`, `ui/setup.html` and `ui/setup.js`: the pc checks answer inside
    their intro card (green, yellow and red rows from the existing `pc_checks`), and a last "you're set"
    card shows the build and the graphics card and ends on play. written anew.
  - key binding, after `ui/keys.js`: a "press a key" button on the key switches that records the next key
    or mouse button. ported in small part: the swallowing of the mouse events that follow a recorded press
    (marked in `src/main.ts`); the key names (`l`, `mouse4`, `F8`) are causeway's (`src/keybind.ts`).
  - the changelog window as the idea for the what's new sheet.
- **VODKA 0.7** by skuza and contributors (https://github.com/skuza-oss/vodka, GPL-3.0-or-later): the release
  notes as the idea for the what's new sheet. it reads only this pc (the new build and the switches that
  came since last time), never the network. no code copied (`src/whatsnew.ts`).
- also new: the intro cards slide (not with reduced motion) and the dots can be clicked, notices fade,
  a "new" filter on the switches page, and launcher.json is written through a .tmp file with one .bak
  copy kept; a damaged file falls back to the copy and says so in one line.
- **sixm** by traidy2222 (https://github.com/traidy2222/FasterMP, GPL-3.0-or-later) is the multiplayer mod behind
  the multiplayer card on the home page (experimental multiplayer, host or join by invite code). the launcher
  only sets the script's switches and reads `play\coop-invite.txt`; nothing of sixm is in it, and it makes
  no network calls. the play script fetches sixm from its own release page.
- **furrVI-launcher** by furrVIco (https://github.com/furrVIco/furrVI-launcher; no licence file, counted as
  GPL-3.0 by the scene's rule for repos without one): the idea of a lucia or jason pick, here a disabled
  "soon" slot in the multiplayer card. no code copied.

## seventh pass (2026-12-13): an installer, updates and add-ons

causeway now makes network calls, and only these: the update check (`releases/latest` of
Kam471/Causeway on GitHub, unauthenticated, user agent `causeway-launcher`, nothing about the user)
and the add-on downloads the user starts. Every download is checked against a pinned sha256 first.

- **VISE** by letilav0 (https://github.com/letilav0/VISE, MIT): the v0.9.1 runner bundle, downloaded
  from its own release into `play\bin\vise\` when the user asks (its single top folder is stripped,
  the bundled xinput1_4.dll proxy is omitted, and updates retain plugins). Nothing
  of it is in causeway.
- **native-settings** by rdtg (https://git.gtahub.st/rdtg/native-settings, GPL-3.0): the VISE edition's
  `NativeSettings.asi`, downloaded from its own release into `play\bin\vise\plugins\` when the user asks.
- **sixm** by traidy2222 (https://github.com/traidy2222/FasterMP, GPL-3.0-or-later): listed only. the play
  script fetches and checks it itself on the first start with multiplayer on.
- **Microsoft Visual C++ 2015-2022 redistributable** (x64): downloaded from Microsoft and run by its own installer.
- **VarIable Weather Everywhere** 0.2.2 by Adstar123 (https://github.com/Adstar123/VarIable-Weather-Everywhere,
  GPL-3.0-or-later): the "Variable weather" add-on. Its release zip is downloaded when the user asks, checked
  against its pinned sha256, and only `VarIableWeather.dll` and `VarIableWeather.ini` are unpacked into
  `play\mods-weather\`. causeway loads it for solo runs only (never in co-op, where sixm's server sets the
  weather) and edits three keys of its ini. Nothing of it is in causeway.
- the game file check compares the game folder with `game/xbox-1.0.2.1.json` of the Leonardo repository
  (file sizes and sha256 values only, no game content). it only reads the files.
- Rust crates added: `ureq` (MIT or Apache-2.0) with rustls, and `zip` (MIT).

## achievements page, console style

- **SumoNoir-Achievements** by Sumo1433 (https://github.com/Sumo1433/SumoNoir-Achievements, treated as GPL-3.0 by
  the owner): ideas only, rewritten for causeway. the 100% checklist view and its groups (story, activities,
  collectibles, other), the progress-list layout and the controller walk through the list. nothing of its code or
  art is copied. rarity is shown as the tier (common to ultra rare) because causeway has no global statistics.
- **larp-achievements-icons** by Sumo1433 (https://github.com/Sumo1433/larp-achievements-icons, pinned commit
  cdadc53): the 54 achievement pictures. They are Rockstar Games artwork and are not part of causeway: they are
  downloaded at run time on the player's PC (only when the "pictures" switch on the achievements page is on),
  checked against pinned sha256 values, and kept in `launcher\achievements\icons`. Never in git or the release.
- **SumoNoir-Achievements** names list (`pack/achievements/names.en.tsv`, treated as GPL-3.0 by the owner): the
  game's numeric achievement ids 1 to 54 and their names, used to link each id to its entry by itself
  (`GAME_IDS` in `src/achievements.ts`).

## prepare shaders, safe start, tray, links

- **DILIH 1.4.1's launcher** (`launcher/Prepare.cs`, `Shell.cs`, commit b01eee1, as the rig's notes describe it):
  the prepare shaders protocol only (the `precompile --progress` lines, auto / on / off, "cancel and play", the
  smoothed and rounded time left, the log with the user name taken out). causeway's code is written anew in Rust
  and TypeScript; nothing of DILIH's C# is copied.
- Rust crates added: `tauri-plugin-deep-link`, `tauri-plugin-single-instance` and `tauri-plugin-notification`
  (MIT or Apache-2.0), and tauri's `tray-icon` feature.

## driver and gpu timeout rows, save import, crash advice, cache card, test updates

- **clancy-larp's launcher** (`apps/clancy-launcher`, read for ideas only): the driver age and gpu timeout (TDR)
  rows, the old-cache and driver-cache clean up, crash hints that point at a fix, recommended settings offered
  again after an update, and the opt-in test builds. No clancy code or text is copied; causeway's is written anew.
- **VODKA 0.7.1** by skuza and contributors (https://github.com/skuza-oss/vodka, GPL-3.0-or-later): the ideas of
  the save import from another install, the shader prepare counters, the live frame time next to fps and the
  update history with a step back. Written anew in Rust and TypeScript.

## settings.ini audit and one-file logs export

- **Legend v0.3.2** (GPL-3.0-or-later, `apps/legend-launcher/src/settings_ini.rs`): the read-only
  settings.ini audit idea, its risky texture/VRAM key list and renamed-key pairs, translated onto
  causeway's current settings keys and written anew in `src-tauri/src/rig.rs` (`ini_audit_in`).
  The audit writes nothing; no cleanup is offered for audited keys.
- **CNF 1.0.11** (GPL-3.0-or-later, `scripts/export-log.ps1`): the one-file redacted logs export
  idea (one zip, user name scrubbed, written via a `.part` then renamed), written anew as the
  launcher's `export_logs` command with causeway's own support report and PC checks.
