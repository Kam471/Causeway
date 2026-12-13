# Multiplayer groundwork

Causeway does not do multiplayer itself. Multiplayer comes from a mod the player installs; the
layer only has to be a runner such a mod can load into. This page is what is in place, what is
not, and what to do when a multiplayer mod gets added. All of it is hidden for now: no line in
`package/play/bin/launch.ps1`, so the launcher does not list it (the one exception to "ship
switches on").

## What the layer does

`LARP_NATIVE_MODS=1` (`apps/larp/src/mods.rs`): after the layer's own hooks and before the
title's first thread, every `*.dll` in the mods folder is loaded, in name order. No table of
functions is handed over and no export is called, so a mod that needs a mod API brings its own
host. Unset or anything but `1`: nothing is loaded and the start is the same as before.

| Switch | Default | What |
|---|---|---|
| `LARP_NATIVE_MODS` | off | `1` loads the mods folder |
| `LARP_MODS` | `mods` beside `larp.exe` | the folder (`LARP_MODS_DIR` is read too, for runners that use that name) |

- A name starting with `_` or `.` is skipped: rename a mod to park it.
- Mods are never unloaded. A mod that fails to load is a line in `play.log`
  (`mods  x.dll not loaded (error N)`, N is the Windows error code); the game still starts.
- With mods on and the first person key on F8 (the default), `play.log` says so. sixm opens its
  server browser on F8 and its console on F9; the layer has first person on F8, the perf overlay
  on F9, capture on F7, the menu on F10 and photos on F11.

This is separate from the VISE script extender (`.asi` plugins with `vise_plugin_init`), which
loads through its own proxy DLL.

## Mods checked (2026-12-13, source read only, nothing ported)

| Mod | What it is | What it needs from the runner | Licence |
|---|---|---|---|
| [sixm](https://github.com/traidy2222/sixm) | full multiplayer: QUIC server and client, server browser (F8), console (F9), Luau resources sent by the server, voice | loads `sixm_host.dll` and `sixm.dll` from a mods folder (`bin\mods`); the host DLL finds the title and hooks it itself. `LARP_MODS` names the folder | GPL-3.0-or-later |
| [GotTwoApples](https://github.com/TideOPL/GotTwoApples) | trainer menu plus experimental UDP co-op, own server exe | a `dxgi.dll` proxy beside `larp.exe` (no layer switch); controller input to its menu needs larpcity's `LARP_TRAINER` pad page, which this layer does not have | GPL-3.0-or-later, credit line required |
| [furrVI launcher](https://github.com/furrVIco/furrVI-launcher) | launcher multiplayer page: server browser, host over Tailscale, squads | writes the server address to a file its own game plugin reads | no licence file: ideas only |

sixm is the closest fit: it asks nothing of the layer but the mods folder.

## Not done yet

- No netcode, player sync or server code in this repository.
- No launcher page. The launcher thread can add one later: switch on `LARP_NATIVE_MODS`, pick
  the folder, move the first person key off F8.
- `LARP_TRAINER` (larpcity's pad page for mod menus) is not ported.
- Multiplayer mods reload saves when switching modes: back up `data\` before trying one.

## Turning it on by hand

Add to `play\bin\launch.ps1`:

```powershell
$env:LARP_NATIVE_MODS = "1"
$env:LARP_FIRST_PERSON_KEY = "F12"  # free F8 for the mod's menu
```

and put the mod's DLLs in `play\bin\mods\`.
