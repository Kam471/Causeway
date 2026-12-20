# Causeway launcher

The launcher is a Tauri 2 Windows application. A TypeScript interface presents the settings that the local PowerShell launch script supports. The Rust backend keeps profile state, provisions the layer, prepares a run script and starts it. This keeps manual script changes separate from launcher choices.

Built on the [VODKA launcher](https://github.com/skuza-oss/vodka). See [launcher credits](CREDITS.md) and the [GPL-3.0-or-later license](LICENSE).

## Folder layout

```text
<root>\
  launcher\causeway.exe
  launcher.json
  play\
    bin\launch.ps1
    bin\larp.exe
    bin\_launcher-run.ps1
    options.ini
    data\
    logs\play.log
  backups\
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
