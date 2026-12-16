# Experimental multiplayer and co-op

Two launcher settings, both off by default (off: the game starts exactly as before):

- **experimental multiplayer** (`LARP_NATIVE_MODS=1`, also available under Co-op): loads
  [sixm](https://github.com/traidy2222/FasterMP), the community multiplayer mod.
- **co-op with a friend** (`LARP_COOP`): `host` to host for a friend, a friend's invite code to
  join theirs, or `rejoin` for the last code given. Turns on experimental multiplayer by itself.

Both are also rows in the game's own Settings screen (pause, Settings, Causeway tab, Multiplayer),
so a pad can change them: Multiplayer (Off, On) and Co-op with a friend (Off, Host for a friend,
Rejoin last friend). They take effect at the next start, and the launcher's switch wins when it is
set. The tab is native-settings' (see `LARP_NS_XML`); `LARP_NS_MULTIPLAYER=0` leaves the section
out.

Causeway has no netcode of its own: servers, player sync, voice and chat are sixm's.

## How a start goes

1. Choose **Play → Game settings → Co-op**. On the next start with multiplayer enabled,
   `launch.ps1` runs `multiplayer.ps1`. If either client DLL is missing or differs from the pinned
   version, the helper downloads [FasterMP p11.199](https://github.com/traidy2222/FasterMP/releases/tag/p11.199)
   (sixm build 194) to a temporary folder. It checks the archive and both client DLLs before
   copying files to `play\bin\mods`. Hosting uses the same checks for the server archive and executable.
   The helper keeps existing `server.toml` and `admins.txt` files. It checks installed files again
   and tries to restore the previous files if a copy fails. Close any running client or server
   before retrying an update. Hosts and guests must use the same build.
2. sixm runs underneath, Causeway runs it (unless `LARP_SIXM_UI=1`). In
   `%LOCALAPPDATA%\larp\mods-data\sixm` the script writes `no-browser.txt` (its server browser
   does not open on start), `no-update.txt` (it does not update itself), a `bindings.json` that
   moves its server browser to Insert and its console to End with no pad button (sixm's defaults
   are F8 and F9, the layer's keys), and `name.txt` (`LARP_COOP_NAME`, else the name it had, else
   `Player-<4 digits>` once), so sixm never stops to ask for a name. Its chat (T, LB + Right),
   player list (RB + Down), ride along (H, RB + Right), spawn (F3, LB + Left) and talk (N) stay.
   A `bindings.json` the player saved in sixm's own menu is kept. First person stays on F8.
   What is left of sixm's own on screen: its short "sixm is loaded" note at the start, and its
   chat and join messages.
   `LARP_SIXM_UI=1` takes Causeway's files out again (sixm as it comes: browser on start and on
   Home, console on F8, updates) and first person moves to F12.
3. `LARP_COOP=host`: sixm's server (`sixm-server-p11.zip`, same release, pinned and checked) goes
   into `play\coop-server` once, with a `server.toml` for friends by invite code, at most 4
   players, not listed. It starts with no window of its own (it shares the launch window, which the
   launcher keeps hidden; output in `server.log`); its invite code is copied to the clipboard, printed in
   the launch window and written to `play\coop-invite.txt`. It stays the same every time. The
   server stops when the game ends. Windows may ask about network access for `sixm-server` the
   first time: allow it. The server exe is pinned too: a `play\coop-server` from an older pin is
   replaced with the pinned server and resources, keeping your `server.toml` and `admins.txt`.
4. `LARP_COOP=<invite code>`: sixm joins that server once the world is up. The host's game joins
   its own server the same way. (Both use sixm's own "join the last server" file; a later start
   without co-op takes that entry out again, so nobody joins a server that is gone.)
   The code is kept in `play\coop-friend.txt` for `rejoin`.
5. Same build: the host's invite code ends in a build tag (`sixm-xxxx-xxxx-xxxx-tttt`), made on the
   host's PC from its `larp.exe` (SHA-256) and the game exe's version and size. A friend whose own
   tag differs does not join: the launch window and `play\coop-status.txt` say to update first.
   A plain sixm code (no tag) joins without the check.
6. The layer (`apps/larp/src/mods.rs`) loads the DLLs in the mods folder after its own hooks and
   before the title's first thread. LoadLibrary only. A DLL that exports `larp_mod_main` is a mod
   for a mod API host and is left to its host (from a copy, so sixm's updater can write over it),
   unless its name ends in `_host`: so `sixm_host.dll` is loaded and `sixm.dll` is not.
   `sixm_host.dll` then finds the title, hooks its script update and runs `sixm.dll` itself.
7. The first person key moves from F8 to F12 while mods are on (`larp_hle` gameinput), unless
   `LARP_FIRST_PERSON_KEY` is set: step 2 sets it to F8, since sixm is off F8. A key set by hand
   is kept.

## In the game

With native-settings (see `LARP_NS_XML`), the pause menu's Settings screen has a Causeway tab.
Besides the layer's options it shows:

- **Quick actions** (`LARP_NS_ACTIONS`): Next start (Normal, Safe mode, Back to tested setup: the
  launcher reads `next_start` from `settings.ini` at the next Play, does it once and sets it back),
  Performance panel (Off, Small, Full), Make a support zip (logs and settings, never saves, into
  `play\support`).
- **Multiplayer** (`LARP_NS_MULTIPLAYER`): the two rows above, and while hosting the invite code, a
  Copy invite code row, and the ready check.
- **Controls** (`LARP_NS_ACTIONS`): the keys and pad buttons of this build, chat, players, ride
  along and talk too when multiplayer is on.

native-settings only writes `settings.ini`. `LARP_NS_LIVE` has the layer look at the file once a
second, so the performance panel, the support zip and the copy act at once; each action row is
set back to "Not now" after.

Notices (`LARP_NOTICES`) show at the bottom of the screen for a few seconds: controller
disconnected (`LARP_PAD_LOST_NOTICE`, until it is back; the game is not paused), friend joined or
left on the host (`LARP_COOP_TOASTS`, read from the co-op server's log), support zip saved, invite
code copied. Holding L3 + R3 for a second steps the performance panel like F9 (`LARP_PERF_PAD`).

## Files the launcher reads

| File (in `play`) | Written by | What |
|---|---|---|
| `coop-status.txt` | script, then the layer | hosting: "server up, your game is loading", then "ready" once the host's game is in; joining: "joining ..."; or why not (other build, no server) |
| `coop-ready.txt` | script | the ready check: build tag, sixm, SDL3.dll for a DualSense, firewall (hosting). The launcher multiplayer card shows the firewall and DualSense notes from it |
| `coop-invite.txt` | script | the host's invite code |
| `coop-crash.txt` | `launch.ps1` | `time=`, `exit=`, `coop=host` or `join`, when a co-op game ended with an error: the launcher offers a rejoin for 15 minutes, and the offer says about how long is left |

The multiplayer card's "Last co-op session" recap reads those files (and `coop-server\server.log`) read-only through the `coop_recap` command: mode, outcome, the crash rejoin window, readiness booleans from `coop-ready.txt`, and join/leave and warning/error counts from the server log. It also checks the installed sixm DLLs in the effective mods folder (the `LARP_MODS` launcher switch when set, else `play\bin\mods`, the folder `multiplayer.ps1` itself resolves) read-only: their SHA-256 against the hashes pinned in `multiplayer.ps1` (hashed once, then cached by file size and time, so the card's polling does not rehash them), reported only as pinned, older-or-different, missing or unknown. A differing build is put back at the next co-op start, unless Raw sixm (`LARP_SIXM_UI=1`) is on: then the script keeps the files as they are (its own updates included) and the card says that instead of promising a replacement. The checklist shows that state instead of a standing line, and "Copy co-op summary" includes it. Invite codes and player names never leave the launcher; "Copy co-op summary" copies only those scrubbed aggregates. This is a read-only display check: nothing is downloaded, replaced or written back, and there is no new switch for it.

## If a friend cannot get in

The launcher's multiplayer card has a "Cannot connect?" help (sixm's `HOSTING.md`): it opens by
itself when `coop-status.txt` says co-op did not happen, and stays one click away otherwise.
For a host: turn on UPnP in the router or forward UDP 30120 (UDP, not TCP) to this PC; on a
shared address ask the provider for a public IPv4 address or use a UDP tunnel to
`localhost:30120` (endpoint under `[list]` in `play\coop-server\server.toml`); allow
`sixm-server` through the firewall (the PC checks have that fix). For a guest: copy the whole
invite (the last 4 characters are the host's build tag), run the same Causeway release and game
version, and check the host is still hosting. The join field only saves shapes that can work
(a Causeway invite `sixm-xxxx-xxxx-xxxx-tttt`, a plain sixm code, `host:port`, or `rejoin`) and
says why when it refuses. The host row can copy a `causeway://join/...` link for a friend with
Causeway. Status lines are shown without the invite code itself; invite codes are never sent to
the support report (a half-typed code in the join field is treated the same way).

## On a pad

sixm reads the pad itself, including a DualSense through the layer's `SDL3.dll`, and holds it
(and the keyboard and mouse) from the game while its menus or chat are open. Its pad shortcuts,
as Causeway sets them: LB + Right chat, RB + Down player list, RB + Right ride along, LB + Left
spawn; then the d-pad, A and B in its menus, LB and RB for pages. Typing a chat message needs a
keyboard. Without `SDL3.dll` the layer reads a DualSense straight from HID, which sixm does not
see: keep `SDL3.dll` in `bin` for co-op on a DualSense.

What sixm syncs in free roam: players, cars and passengers (H rides along), traffic, car radio,
time of day, weather, outfits, voice. Story mode (`story on` in its console, End) is each player's own
story: you see each other, but missions are not shared.

FasterMP build 194 improves vehicle synchronization. Hosts and guests must update together. The client and server archives still use the sixm name.

What the pinned build (sixm builds 187 to 194, releases `p11.192` to `p11.199`) adds for players:
races where everyone gets their own car and the start waits for stragglers, Tab completion and
`/help` in chat commands, hats visibly falling off, other players' car steering fixed, early
steering-wheel and pedal support, joining a busy server again (a 12 MB join message instead of
failing at 1 MB), and updates installing before a rejoin instead of after. Build 192 adds
smoother other-player movement, punches that should now show (tested with test players, not yet
between two real people), a fix for punched players locking up on screen, a talking-players list
and F11 voice range map, race fixes (no street life during races, cars carried along, room made
for refused race cars), a sky camera for teleports and server switches, and launcher/server
improvements. Do not rely on full melee sync yet.

| Switch | Default | What |
|---|---|---|
| `LARP_NATIVE_MODS` | off | `1` turns it on |
| `LARP_COOP` | off | `host`, `rejoin`, or an invite code (`sixm-xxxx-xxxx-xxxx-tttt`) or `host:port` |
| `LARP_COOP_NAME` | not set | the name friends see (3 to 16 letters, digits, spaces, `_`, `-`) |
| `LARP_SIXM_UI` | off | `1`: sixm as it comes (its browser on start, its keys, its updates) |
| `LARP_NS_MULTIPLAYER` | on | the Multiplayer rows on the game's Settings screen (with native-settings) |
| `LARP_NS_ACTIONS` | on | the Quick actions and Controls rows there |
| `LARP_NS_LIVE` | on | those rows act within a second |
| `LARP_NOTICES` | on | notices at the bottom of the screen |
| `LARP_PAD_LOST_NOTICE` | on | the controller disconnected notice |
| `LARP_PERF_PAD` | on | L3 + R3 held for the performance panel |
| `LARP_COOP_TOASTS` | on | friend joined or left, and the ready line, on the host |
| `LARP_MODS` | `bin\mods` | the mods folder (`LARP_MODS_DIR` is read too). Not in the script |

- A DLL whose name starts with `_` or `.` is skipped: rename one to park it.
- A DLL that fails to load is a line in `play.log`.
- sixm can reload your last save when you switch its modes: back up `data\` first.

Nothing of sixm is in Causeway's repository or zip: the player's PC downloads it from sixm's
release page. sixm is GPL-3.0-or-later; its licence comes with it.

## Known gaps

- **Not run yet.** No game has been started with sixm on this layer, and `multiplayer.ps1` has
  not been run. sixm's notes say it was tested on stock larp 1.3.0 and Neo.
- Input while sixm's menus are open is held from the game by sixm (it patches the layer's
  imports of the keyboard, mouse and XInput reads and its SDL3 pad reads). Read in sixm's source,
  not seen working on this layer yet.
- Story co-op (shared missions) is not in sixm or any mod checked. Research, not plumbing.
- Some home internet (shared addresses) blocks the invite code: sixm's `HOSTING.md` has the fixes
  (UPnP, forwarding UDP 30120, a UDP tunnel), and the launcher's multiplayer card repeats them
  under "Cannot connect?".

## Other mods checked (2026-12-13, source read only, nothing ported)

| Mod | What it is | What it needs | Licence |
|---|---|---|---|
| [sixm](https://github.com/traidy2222/FasterMP) | full multiplayer: QUIC server and client, invite codes, server browser, Luau resources, voice | a DLL mods folder | GPL-3.0-or-later |
| [GotTwoApples](https://github.com/TideOPL/GotTwoApples) | trainer menu plus experimental co-op (players, cars, traffic, police, radio, time, weather), Cloudflare link hosting | a `dxgi.dll` proxy beside `larp.exe`; pad input to its menu needs larpcity's `LARP_TRAINER` (not ported) | GPL-3.0-or-later, credit line required |
| [furrVI launcher](https://github.com/furrVIco/furrVI-launcher) | launcher multiplayer page: server browser, host over Tailscale, squads, Lucia/Jason pick | its own game plugin | GPL-3.0 per the community's rule |

## Updating the pinned sixm

New release: change `$release`, both zip `Sha256` values, the `$modFiles` DLL hashes and
`$serverExeSha256` in `package/play/bin/multiplayer.ps1`, and the sixm entry (url, sha256, size)
in `launcher/src-tauri/src/deps.rs`. The matching pin constants in
`launcher/src-tauri/src/coop_recap.rs` are checked against `multiplayer.ps1` by a test, so
they move together. Check every hash against the release's `SHA256SUMS.txt`
before pinning. A new protocol
number (`p12`) also changes the file names and the server zip's folder name.
