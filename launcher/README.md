# Causeway launcher

Causeway uses Tauri 2, TypeScript and Rust. On Windows the interface presents the settings that the local PowerShell launch script supports. The Rust backend keeps profile state, provisions the layer, prepares a run script and starts it. This keeps manual script changes separate from launcher choices.

The instructions below cover Windows. For the separate Mac interface, see the [macOS developer preview](#macos-developer-preview).

Built on the [VODKA launcher](https://github.com/skuza-oss/vodka). See [launcher credits](CREDITS.md) and the [GPL-3.0-or-later license](LICENSE).

## Folder layout

```text
<root>\
  launcher\causeway.exe
  launcher\launcher.json
  play\
    bin\launch.ps1
    bin\larp.exe
    bin\_launcher-run.ps1
    options.ini
    data\
    logs\play.log
  backups\causeway-saves\
```

The installer can place `causeway.exe` outside the play folder. At startup, Causeway checks the executable's parent, its own directory, the location in `%LOCALAPPDATA%\Causeway\root.txt` and the older default install location. A supported `play\bin` script identifies a play folder. `launch.ps1` takes priority over `launch-200-fix.ps1`. The latter can use a custom `larp-200-fix.exe`.

On Play, the launcher writes `_launcher-run.ps1` with the effective switches, takes a save backup and follows the game's log. Changing switches through the interface leaves the daily script intact. Rollback appears when the folder contains `play\Rollback-To-*.cmd` scripts.

## First run

Choose the play and game folders as described in the [install guide](../docs/install.md). On a normal interactive start, the V2 welcome runs once per local WebView profile. The stored `causeway.welcome.v2` flag controls the highlights independently from the original `causeway.onboarded` setup flag. Finishing or skipping saves the choice. Merely rendering a page leaves the tour available.

Returning players see four highlights. Fresh installations also get PC checks, selective settings review, add-ons and a final review. Stepping through the highlights manually pauses automatic progress. Window focus, document visibility and the system or launcher reduced-motion preference control playback. Use **Settings → Appearance** to replay the tour or open setup again.

## Working on the launcher

| Change | Start here | Check |
| --- | --- | --- |
| Add a layer switch | `src/features.ts` and `../package/play/bin/launch.ps1` | `tests/features.test.ts` reads the real script. Review the version gate for older play folders. |
| Change navigation or search | `src/main.ts` and `src/command.ts` | **Ctrl+K**, Favorites and both modes at narrow and wide sizes |
| Change the tour | `src/onboarding.ts`, `src/welcome.ts`, `src/shoreline.ts` and `src/welcome.css` | `tools/preview/welcome.mjs` |
| Check controller output | `src/controller-status.ts` and `tests/controller-status.test.ts` | Keep the last recognized log event separate from the Bluetooth preference. Clear it when the log changes. |
| Change live metrics | `src/monitor-data.ts`, `src/monitor.ts` and `src-tauri/src/recap.rs` | Check stale data, sparse logs and a new session. Preserve the distinction between rendered FPS and reported generation. |
| Change updates | `src/update.ts` and `src-tauri/src/update/` | `tools/preview/updates.mjs` and the native replace, rollback and running-copy tests |
| Change co-op | `src/main.ts`, `src-tauri/src/coop_recap.rs` and `../package/play/bin/multiplayer.ps1` | `tools/preview/coop.mjs` and the [offline Windows helper tests](../docs/multiplayer.md#maintainer-checks) |

A settings review is valid only for the snapshot it came from. Recheck the version on disk before applying a preview. A full settings code can reset unlisted shared choices. JSON and individual switch lines apply only the choices they name.

## Build

Install Node 22.18 or newer, Rust, MSVC build tools and the Windows Tauri 2 prerequisites, including WebView2. Run these commands in `launcher`.

```powershell
npm ci
npm run test:release
npm run tauri build -- --no-bundle
Set-Location src-tauri
cargo test --locked
```

The local executable is `src-tauri\target\release\causeway.exe`. `npm run test:release` builds and type-checks the frontend, runs the unit tests and exercises the production UI with a simulated Tauri backend. The headless checks use installed Chrome or the Chromium executable specified by `PW_CHROME`. The preview uses synthetic data and local assets.

The [release workflow](../.github/workflows/release.yml) assembles the layer, scripts, shader replacements and installer resources. The installer and ZIP have separate checksums. See [automatic updates](../docs/install.md#automatic-updates) for staging, cancellation and normal exit.

## Desktop shortcut (Quick Play)

Choose **Settings → Appearance → Desktop shortcut → Create shortcut**. Causeway creates `Causeway Quick Play.lnk` in the Windows desktop folder, including redirected desktops. Removing it checks that the shortcut belongs to this launcher and leaves customized shortcuts alone.

| Command | Behavior |
| --- | --- |
| `causeway.exe --play` | Starts without a launcher window. A failure opens the normal launcher. The result goes into `causeway-launch.txt` beside the executable. |
| `causeway.exe --launch` | Runs without a window and returns exit code 1 on failure. |
| `causeway.exe --dry-run` | Prints the run-script differences without starting the game. |

Use the regular launcher to view the V2 welcome. A successful Quick Play launch leaves it for the next interactive start.

## macOS developer preview

The Mac build uses a native title bar, the system appearance and application menus. Press **⌘,** for Settings, **⌘O** to pick the game folder, **⌘R** to recheck paths or **⌘L** for Console. **Check Metal** works without Wine or a game folder. **Test layer** and **Play** are experimental Wine commands.

Run these commands from `launcher` on a Mac with Node 22.18 or newer, Rust and the Xcode Command Line Tools. The UI tests use Chrome or `PW_CHROME` and simulated responses.

```sh
npm ci
npm run build:macos
npm run test:ui:macos
(cd src-tauri && cargo test --locked)
npm run tauri build -- --bundles app
app=src-tauri/target/release/bundle/macos/Causeway.app
"$app/Contents/MacOS/causeway" --dry-run
"$app/Contents/MacOS/causeway" --metal-check
open "$app"
```

`--dry-run` reports missing or invalid paths without launching Wine. `--metal-check` runs a synthetic transfer and an offscreen draw on a real Metal device. See [Causeway on macOS](../docs/macos.md) for file locations, prerequisites and the remaining porting work.

The [Tauri overlay](src-tauri/tauri.macos.conf.json) selects `macos.html`, `src/macos.ts` and `src/macos.css`. The Mac bundle uses `dist-macos`. The Windows build still uses `index.html` and `dist`. Rust selects [the Mac backend](src-tauri/src/macos/mod.rs) or [the Windows backend](src-tauri/src/windows.rs) at compile time.

### Checking the Mac launcher on Linux

Run `cargo test --locked` in `launcher/src-tauri`. Linux runs the shared model and the Mac profile,
Wine command, locking and log tests with temporary files and a local argument recorder. It needs
neither GTK nor a Wine installation. The native menus, file panels, app bundle and Metal hardware
still need a Mac. The Mac page build and browser tests above work on Linux too.
