# Causeway launcher

Causeway has two Tauri 2 frontends and a Rust backend selected at compile time. The platform determines which settings can be changed and which process starts when you press Play.

| Platform | Interface | Execution and storage |
| --- | --- | --- |
| [Windows x64](#folder-layout) | [index.html](index.html), [main.ts](src/main.ts) → `dist` | [Windows backend](src-tauri/src/windows.rs) prepares a temporary PowerShell script with the selected profile. The original script stays intact. |
| [Apple Silicon preview](#macos-developer-preview) | [macos.html](macos.html), [macos.ts](src/macos.ts) → `dist-macos` | [Mac backend](src-tauri/src/macos/mod.rs) runs native Metal checks and can launch a separate x64 guest via Wine. The profile lives in Application Support. |

[Windows build](#build) · [Mac build](#macos-developer-preview) · [Linux tests](#checking-the-mac-launcher-on-linux) · [Player guide](../README.md)

Built on the [VODKA launcher](https://github.com/skuza-oss/vodka). See [launcher credits](CREDITS.md) and the [GPL-3.0-or-later license](LICENSE).

## Folder layout

On Windows the portable layout is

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

On Windows choose the play and game folders as described in the [install guide](../docs/install.md). On a normal interactive start, the V2 welcome runs once per local WebView profile. The stored `causeway.welcome.v2` flag controls the highlights independently from the original `causeway.onboarded` setup flag. Finishing or skipping saves the choice. Merely rendering a page leaves the tour available.

Returning players see four highlights. Fresh installations also get PC checks, selective settings review, add-ons and a final review. Stepping through the highlights manually pauses automatic progress. Window focus, document visibility and the system or launcher reduced-motion preference control playback. Use **Settings → Appearance** to replay the tour or open setup again.

## Working on the launcher

| Change | Start here | Check |
| --- | --- | --- |
| Add a layer switch | `src/features.ts` and `../package/play/bin/launch.ps1` | `tests/features.test.ts` reads the real script. Review the version gate for older play folders. |
| Change navigation or search | `src/main.ts` and `src/command.ts` | **Ctrl+K**, Favorites and both modes at narrow and wide sizes |
| Change the Play screen | `src/play-look.ts`, `src/play-look.css`, `src/coast.ts` | Test Lagoon, Classic and Compact, shortcuts, keyboard focus, and the reduced-motion brand mark. The local Lagoon WebP is decorative and needs no network connection. |
| Tune a controller | `src/controller-filter.ts` and `src/controller-test.ts` | Check unplug, focus loss, held buttons, stale settings, dead zones and curve endpoints. Compare with `pad_tune.rs` in the layer. |
| Undo a setting | `src/choice-history.ts` and `tools/preview/edits.mjs` | Exercise failed writes, redo branches, profile and cap revisions, external edits, text fields and selective F10 Undo. |
| Try a profile | `src-tauri/src/profiles.rs` and `src-tauri/src/precompile.rs` | Review restrictions, revalidate before launch, discard the temporary choices at exit and retain the active profile. |
| Change the tour | `src/onboarding.ts`, `src/welcome.ts`, `src/shoreline.ts` and `src/welcome.css` | `tools/preview/welcome.mjs` |
| Check controller output | `src/controller-status.ts` and `tests/controller-status.test.ts` | Keep the last recognized log event separate from the Bluetooth preference. Clear it when the log changes. |
| Change live metrics | `src/monitor-data.ts`, `src/monitor.ts` and `src-tauri/src/recap.rs` | Check stale data, sparse logs and a new session. Preserve the distinction between rendered FPS and reported generation. |
| Edit the in-game panel | `src/panel-layout.ts`, `src/panel-editor.ts` and `../crates/larp-gpu/src/overlay/panels.rs` | Check keyboard and pointer movement, preview bounds, rejection and undo with `tools/preview/panel.mjs`. |
| Compare runs | `src-tauri/src/session_perf.rs`, `src/run-health.ts` and `src/session-tools.ts` | Replay samples across focus loss, low GPU load and trailing pauses. Keep private labels and hidden runs out of exports. |
| Edit a profile | `src-tauri/src/profiles.rs` and `src/main.ts` | Exercise old profiles without caps, guarded writes, failure rollback and undo. |
| Change updates | `src/update.ts` and `src-tauri/src/update/` | `tools/preview/updates.mjs` and the native replace, rollback and running-copy tests |
| Change co-op | `src/main.ts`, `src-tauri/src/coop_recap.rs` and `../package/play/bin/multiplayer.ps1` | `tools/preview/coop.mjs` and the [offline Windows helper tests](../docs/multiplayer.md#maintainer-checks) |
| Change Mac controls or menus | `macos.html`, `src/macos.ts`, `src/macos.css` and `src-tauri/src/macos/app.rs` | Run `npm run build:macos` and `npm run test:ui:macos`. Verify the native picker and shortcuts on Mac. |
| Change the Mac guest launch | `src-tauri/src/macos/config.rs`, `crossover.rs`, `drives.rs` and `session.rs` | Check path mapping, literal arguments, locking, cancellation and the optional [real Wine test](../docs/macos.md#optional-wine-handoff). |

A settings review is valid only for the snapshot it came from. Recheck the version on disk before applying a preview. A full settings code can reset unlisted shared choices. JSON and individual switch lines apply only the choices they name.

## Build

For Windows install Node 22.18 or newer, Rust, MSVC build tools and the Windows Tauri 2 prerequisites, including WebView2. Run these commands in `launcher`.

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

Build the app from an arm64 terminal. From the repository root, `bash tools/macos/build.sh --test --hardware` builds both native programs and checks the packaged app. To work on just the launcher, use the commands below.

The Mac build uses a native title bar, the system appearance and application menus. Press **⌘,** for Settings, **⌘O** to pick the game folder, **⌘R** to recheck paths or **⌘L** for Console.

| Action | What runs |
| --- | --- |
| **Mac setup** | Reads the chip, OS, memory and Metal feature support. The smaller test preset and shared memory limits are opt-in. |
| **Check Rosetta** | Available in the test kit or with the `build.sh --rosetta` flag. Runs a signed Intel helper on request, checking the translation and arithmetic separately. |
| **Saves** | [Back up, verify or restore](../docs/macos.md#back-up-and-restore-saves) a local save folder after closing the game. Enable **Back up before Play** to protect all changed folders on launch. Restore keeps the old files in a separate backup. |
| **Mac setup → Limit memory and shader workers** | Uses the [unified memory preset](../docs/macos.md#start-with-a-smaller-workload) on Play. **Settings → Game → Count shared GPU memory** keeps the limit usable when Wine has no memory budget. |
| **Settings → Wine → Keyboard** | Choose the [control layout](../docs/macos.md#keyboard-and-mouse), Mac shortcuts and the built-in PC layout’s throttle, trigger and flight options. |
| **Settings → Wine → Controller** | Filter idle input and stick drift, hide the fullscreen pointer or open settings with Menu and View. |
| **Test controllers** | Shows live gamepad input while focused. **Test vibration** requests a single short pulse from the selected controller. |
| **Checks** | [Run a group of tests](../docs/macos-testing.md#run-checks-in-the-app) without a game. Start with native checks, then add Rosetta and Wine. **Show summary in Finder** selects the local comparison file. **Show log** selects an individual private Wine log. |
| **Check Metal** | Runs the linked native Metal library with synthetic inputs. Neither Wine nor game files are required. |
| **Wine prefix → New…** | After confirmation, a selected Wine installation initializes a fresh 64-bit prefix. Selecting CrossOver.app instead offers [**CrossOver bottle**](../docs/macos.md#use-a-crossover-bottle) for an existing private bottle. |
| **Test layer** | Runs `config` or one of the [guest checks](../docs/macos.md#build-a-test-guest) through a dedicated prefix. **Image loader** uses the test program built into the Mac guest. **File access** verifies data and cache writes from both sides. No game path is passed. **Stop test** applies only to the current test process. |
| **Check imports…** | After confirmation, [maps your selected installation](../docs/macos.md#check-game-imports) into temporary data and cache directories and reports import counts. Stops before execution. Keep the local log private. |
| **Play** | Starts the guest with the selected game folder. Gameplay on macOS is unverified. |

Run these commands from `launcher` on a Mac with Node 22.18 or newer, Rust and the Xcode Command Line Tools. The UI tests use Chrome or `PW_CHROME` and simulated responses.

```sh
npm ci
npm run build:macos
npm run test:ui:macos
(cd src-tauri && cargo test --locked)
npm run tauri build -- --bundles app
app=src-tauri/target/release/bundle/macos/Causeway.app
"$app/Contents/MacOS/causeway" --dry-run
"$app/Contents/MacOS/causeway" --metal-info
"$app/Contents/MacOS/causeway" --metal-check
open "$app"
```

`--dry-run` reports missing or invalid paths without launching Wine. `--metal-info` reads the hardware report. `--metal-check` tests transfers, CPU and GPU-generated indexed draws, packed lighting, depth, stencil, blending, multisampling, mip chains, array sampling, volumes and supported BC formats. The [Mac guide](../docs/macos.md) covers prerequisites, runtime choices and the remaining porting work.

The [Tauri overlay](src-tauri/tauri.macos.conf.json) selects the Mac frontend. The app writes `~/Library/Application Support/Causeway/macos.json` atomically and keeps [data, logs and caches separate](../docs/macos.md#use-the-launcher). It does not read Windows `launcher.json` or execute `launch.ps1`. The guest command starts with inherited `LARP_*` values removed. It uses the selected prefix's existing drive mappings.

With a saved Wine profile, `"$app/Contents/MacOS/causeway" --test-layer memory` runs one test without a window. The other accepted tests are `paths`, `runtime`, `loader`, `files`, `devices`, `gamepads`, `audio`, `spatial` and `graphics`. Devices reports counts, the output format and synthetic input checks. Gamepads checks the Apple controller pipe with generated packets. Use [**Mac setup → Test controllers…**](../docs/macos.md#apple-gamepads) for live input without Wine. Audio streams silence to the default output and checks the clock and buffer after restart. Spatial audio checks 48 event-driven updates with two silent static objects. Graphics opens a temporary DXGI window. A check needs both a successful exit and its expected output. A timeout stops only the test child. Use the [first-session guide](../docs/macos-testing.md) to run them together.

### Checking the Mac launcher on Linux

Run `cargo test --locked` in `launcher/src-tauri`. Linux runs the shared model and the Mac profile,
Wine command, locking and log tests with temporary files and a local argument recorder. It needs
neither GTK nor a Wine installation. The native menus, file panels, app bundle and Metal hardware
still need a Mac. The Mac page build and browser tests above work on Linux too.
