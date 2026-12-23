# Causeway launcher (V3)

The Causeway 3.0.0 launcher is a Tauri 2 Windows application with a clean-slate TypeScript frontend (`src/v3/`) and a single tonal dark stylesheet (`src/v3.css`). The Rust backend (`src-tauri/`) manages profile state, hardware/PC checks, save backups, shader precompile, DualSense telemetry (`pad_status`), updates, and launching `_launcher-run.ps1` without mutating the shipped `play\bin\launch.ps1`.

Originally forked from the [VODKA launcher](https://github.com/skuza-oss/vodka) (GPL-3.0-or-later) and rewritten in V3 to remove the stacked legacy skins and monolithic frontend. See [launcher credits](CREDITS.md) and [LICENSE](LICENSE).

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

The installer can place `causeway.exe` outside the play folder (for example `C:\Program Files\Causeway\causeway.exe`). At startup, Causeway checks the executable's parent, its own directory, `%LOCALAPPDATA%\Causeway\root.txt`, and the default install path. `launch.ps1` takes priority over `launch-200-fix.ps1`.

## Architecture (`src/v3/`)

| File | Responsibility |
| --- | --- |
| `src/v3.css` | Single tonal dark design system (`#0c1220` -> `#11192a` -> `#172238`, `#ff8e72` coral accent, zero card borders, hairline row dividers). |
| `src/main.ts` | Zero-flash bootstrap (window starts `visible: false` and reveals after first painted frame), global `Ctrl+K` listener, Tauri event subscriptions. |
| `src/v3/state.ts` & `ipc.ts` | Reactive store and typed wrappers over all Tauri Rust IPC commands. |
| `src/v3/shell.ts` | Custom frameless titlebar (paired with `src-tauri/src/window_state.rs` dark `WM_NCPAINT` frame), collapsible 196 px / 56 px left rail, and route host. |
| `src/v3/play.ts` | Hero launch card, single flight-check & VRAM readout, Switch Guard conflict banner, and Quick Setup rows. |
| `src/v3/graphics.ts` | Display & Quality (live stacked VRAM Headroom Bar), In-game Settings (`settings.ini`), and Pro Switches search/toggles. |
| `src/v3/controller.ts` | DualSense Live Deck, 4 feel presets, BT haptics sliders, stick/trigger calibration tester, and prompt/input selectors. |
| `src/v3/mods.ts` | Bundled add-ons, VISE plugins/scripts, MFG Unlocker, co-op sessions, profiles, and save backups. |
| `src/v3/diagnostics.ts` | Session summary & Hitch Coach, live `play.log` console, PC Setup checks, and shader cache management. |
| `src/v3/settings.ts` & `palette.ts` | UI scale (`90%–120%`), install path, updates, rollbacks, shortcuts, and `Ctrl+K` command palette. |

Pure domain logic modules (`features.ts`, `switch-guard.ts`, `vram-budget.ts`, `hitch-coach.ts`, `dualsense-deck.ts`, `hardware-presets.ts`, `f10-choices.ts`, `controller-filter.ts`, `command.ts`, `wins.ts`, `recap.ts`) remain DOM-free and covered by `node --test`.

## Build and test

Requires Node 22.18+, Rust, MSVC build tools, and Windows Tauri 2 / WebView2 prerequisites. Run from `launcher/`:

```powershell
npm ci
npm run test:release
npm run tauri build -- --no-bundle
Set-Location src-tauri
cargo test --locked
```

`npm run test:release` runs `npm test` (unit tests), `npm run build` (`tsc --noEmit` + Vite production bundle), and `npm run test:ui` (headless Chromium/Edge Playwright verification via `tools/preview/check.mjs`). Set `PW_CHROME` to point at Edge or Chrome if Chrome is not installed, and optionally `V3_SHOTS_DIR` to capture screenshots of every V3 view.

## Desktop shortcut (Quick Play)

Create or remove a desktop shortcut under **Settings → Interface & Install → Desktop shortcut**.

| Command | Behavior |
| --- | --- |
| `causeway.exe --play` | Launches without opening the launcher window; falls back to the UI on error and logs to `causeway-launch.txt`. |
| `causeway.exe --launch` | Runs headless and returns exit code 1 on failure. |
| `causeway.exe --dry-run` | Prints run-script differences without starting the game. |
