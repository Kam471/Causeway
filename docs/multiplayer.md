# Experimental multiplayer

One switch: **experimental multiplayer** in the launcher (`LARP_NATIVE_MODS`, in the game group
and the world quick toggles). Off, the game starts exactly as before. On, the next start puts
[sixm](https://github.com/traidy2222/sixm) in `play\bin\mods` and the game loads it. Causeway
has no netcode of its own: servers, player sync and voice are sixm's.

## What happens when it is on

1. `launch.ps1` runs `multiplayer.ps1`. If `bin\mods` has no `sixm_host.dll` and `sixm.dll`, it
   downloads sixm's release zip (pinned to `p11.190`, about 9 MB) from sixm's own GitHub release,
   checks its SHA-256, and unpacks it with its licence files. Any failure is a warning and the
   game starts without multiplayer. After that sixm updates itself.
2. The layer (`apps/larp/src/mods.rs`) loads every `*.dll` in the mods folder after its own
   hooks, before the title's first thread, in name order. LoadLibrary only: no API table, no
   export called, never unloaded. sixm's host DLL finds the title and hooks it itself.
3. The first person key moves from F8 to F12 (`larp_hle` gameinput), because sixm opens its
   server browser on F8. A key set by hand in `LARP_FIRST_PERSON_KEY` is kept.

In the game: F8 opens sixm's server browser, F9 its console. F9 also cycles the layer's perf
overlay; that clash is not fixed.

| Switch | Default | What |
|---|---|---|
| `LARP_NATIVE_MODS` | off | `1` turns it on |
| `LARP_MODS` | `bin\mods` | the mods folder (`LARP_MODS_DIR` is read too). Not in the script |

- A DLL whose name starts with `_` or `.` is skipped: rename one to park it.
- A DLL that fails to load is a line in `play.log` (`mods  x.dll not loaded (error N)`, N is the
  Windows error code).
- To turn it off, switch it off. `bin\mods` can stay; it is only read when the switch is on.
- sixm can reload your last save when you switch its modes: back up `data\` before trying it.

Nothing of sixm is in Causeway's repository or zip: the player's PC downloads it from sixm's
release page. sixm is GPL-3.0-or-later; its licence comes with it into `bin\mods`.

## Not tested

No game run with sixm on this layer yet. sixm's own notes say startup was tested on stock larp
1.3.0 and Neo; whether its hooks get along with this layer's is unknown until someone plays.

## Other mods checked (2026-12-13, source read only, nothing ported)

| Mod | What it is | What it needs | Licence |
|---|---|---|---|
| [sixm](https://github.com/traidy2222/sixm) | full multiplayer: QUIC server and client, server browser, Luau resources from the server, voice | a DLL mods folder | GPL-3.0-or-later |
| [GotTwoApples](https://github.com/TideOPL/GotTwoApples) | trainer menu plus experimental UDP co-op, own server exe | a `dxgi.dll` proxy beside `larp.exe`; controller input to its menu needs larpcity's `LARP_TRAINER`, which this layer does not have | GPL-3.0-or-later, credit line required |
| [furrVI launcher](https://github.com/furrVIco/furrVI-launcher) | launcher multiplayer page: server browser, host over Tailscale, squads | its own game plugin | no licence file: ideas only |

## Updating the pinned sixm

New release: change `$release` and `$sha256` in `package/play/bin/multiplayer.ps1` (SHA-256 of
`sixm-mod-p11.zip` from that release). A new protocol number (`p12`) also changes the file name.
