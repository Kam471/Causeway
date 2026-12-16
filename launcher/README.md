# causeway launcher

A small Windows launcher for a game layer that is started by a PowerShell script. It reads the
`$env:LARP_*` lines of that script (the "daily script"), shows them as switches, keeps your choices
in `launcher.json`, and starts the game from a copy of the script with your choices applied. The
daily script itself is never changed. It also shows the game log, backs up saves before each start
and checks a few PC settings.

It is built on the VODKA launcher. See [CREDITS.md](CREDITS.md). Licence: GPL-3.0-or-later
([LICENSE](LICENSE)).

## Folder layout

```
<root>\launcher\causeway.exe
<root>\play\bin\launch.ps1        the daily script (launch-200-fix.ps1 also works when launch.ps1 is absent)
<root>\play\bin\<layer exe>       the exe the script starts (larp.exe or larp-200-fix.exe)
<root>\game\                      your own game files
```

The launcher also uses `play\options.ini`, `play\logs\play.log` and `play\data` (saves), and writes
`play\bin\_launcher-run.ps1` and `<root>\backups`. Rollback scripts (`play\Rollback-To-*.cmd`) are
optional: the rollback section only shows when some exist.

## First run

The launcher looks for a `play\bin` folder with a supported launch script. It checks the
parent of the folder containing `causeway.exe`, then the executable folder itself, then
the saved location in `%LOCALAPPDATA%\Causeway\root.txt`. It also recognizes the older
default installation folder. When both launch scripts exist, `launch.ps1` wins.

For a first installation, choose a play folder and your own game folder when prompted.
The [install guide](../docs/install.md) covers installer and portable copies.

## Causeway 2

- **Play** keeps the profile and frame cap in reach. Expand **Game settings** for graphics,
  controls, weather, co-op and Favorites. Star a switch on the **Switches** page to pin it.
- **Ctrl+K** finds pages, settings, actions and switches. **New** shows switches added by the
  update on this PC. They also remain in their usual groups.
- **Session history** compares two recorded runs. The shared FPS scale is before frame
  generation. The horizontal axis shows progress through the samples in each run. The same
  position on the two curves may represent different times.
- **Support** previews a settings code before applying it. A copied profile can reset
  unlisted shared settings. JSON and individual switch lines only edit the specified switches.
  A change on disk invalidates the preview. Use **Undo last change** to restore the previous choices.

## Build

```
npm ci
npm run tauri build -- --no-bundle
```

Use Node 22.18+ with TypeScript stripping, Rust and the Tauri 2 prerequisites on Windows
(MSVC build tools and WebView2). The executable is written to `src-tauri\target\release\causeway.exe`.

From `launcher/`, run `npm run test:release` to build the page, run the unit tests and exercise
the production UI. The headless UI test uses installed Chrome or the executable named in `PW_CHROME`. It uses a simulated backend,
the shipped script and local assets. Run `cargo test --locked` in `src-tauri/` for backend tests.
Run `tools\test-coop-update.ps1` in Windows PowerShell to exercise updates and rollback with
temporary fixtures.

## Desktop shortcut (Quick Play)

Settings → Appearance → Desktop shortcut → Create shortcut adds `Causeway Quick Play.lnk` to your desktop (the
real Desktop folder, including a OneDrive-redirected one). The shortcut runs `causeway.exe --play`:
on success the game starts with no launcher window, and the result is written to
`causeway-launch.txt` beside the exe. If starting the game fails, the normal launcher opens so you
can see the error. Remove shortcut deletes only the shortcut this launcher made; a different or
customized shortcut with that name is left alone and reported as an error. `causeway.exe --launch`
still runs the same start with no window and exits 1 on failure (for scripts and tests), and
`--dry-run` prints the run copy diff as before.
