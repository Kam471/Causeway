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
<root>\play\bin\launch.ps1        the daily script (launch-200-fix.ps1 also works and wins if both exist)
<root>\play\bin\<layer exe>       the exe the script starts (larp.exe or larp-200-fix.exe)
<root>\game\                      your own game files
```

The launcher also uses `play\options.ini`, `play\logs\play.log` and `play\data` (saves), and writes
`play\bin\_launcher-run.ps1` and `<root>\backups`. Rollback scripts (`play\Rollback-To-*.cmd`) are
optional: the rollback section only shows when some exist.

## First run

The launcher finds `<root>` in this order:

1. the folder above the one `causeway.exe` is in, if it holds `play\bin\launch.ps1`
2. the `CAUSEWAY_ROOT` environment variable
3. the folder you saved on the first-run screen (kept in `%APPDATA%\Causeway\root.txt`)

If none of them works, the window asks for the folder. Type or paste it (the one that holds `play`),
press the button, and the launcher restarts on it.

## Build

```
npm ci
npm run tauri build -- --no-bundle
```

This needs Node, Rust and the Tauri 2 prerequisites for Windows (MSVC build tools and WebView2).
The exe is written to `src-tauri\target\release\causeway.exe`. Tests: `npm test` (set
`CAUSEWAY_LIVE_SCRIPT` to a daily script to also check it against the switch table) and
`cargo test` in `src-tauri` on Windows.
