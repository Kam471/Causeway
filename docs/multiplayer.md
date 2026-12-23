# Playing with a friend

Co-op is experimental and off by default. Causeway handles downloads, invites, launch and shutdown. [FasterMP p11.201](https://github.com/traidy2222/FasterMP/releases/tag/p11.201) supplies the sixm client, server, synchronization and voice. Both players need the same game version, layer and sixm build. This release pins **sixm build 196**.

Start solo on each PC first. If the window stays black, [check shader progress in Console](install.md#black-screen-on-first-start). Back up your saves before trying free roam together. Friends can share a world, vehicles, traffic, radio, time and weather. Each player keeps their own story progress.

[Host or join](#host-or-join) · [Connection problems](#if-a-friend-cannot-get-in) · [Quick start in other languages](quick-start.md)

Update the host and every guest together. Build 196 changes both the client and host DLLs. Managed mode checks both before launching. A fresh managed profile leaves Hot mic, Radio and Radio 2 unassigned. You can bind those in sixm. Switching to Raw keeps personal bindings and retires only the original Causeway defaults.

## Host or join

Close the game on both PCs. Turn off solo weather mods. If you use a DualSense, [install SDL3](install.md#optional-files) under **Settings → Add-ons**. Open **Play → Game settings → Co-op** and enable **Experimental multiplayer** on each PC. Both players need the sixm client. Only the host needs the server. Causeway downloads missing components at launch.

1. **Host** selects **Host** and presses **Play**. Wait for **Invite code** to appear. Choose **Copy** and send the entire code privately, including the final four characters. Keep the host's game open.
2. **Guest** selects **Join**, pastes the code into **Invite code** and presses **Play**. If the host used **Copy join link** instead, open the link with Causeway, select **Set join**, then press **Play**. If the link does not open, ask for the code.
3. Let both games finish loading. Check that you can see each other in free roam. If either player is still waiting, open **Show help** under **Co-op** and [check the session status](#if-a-friend-cannot-get-in).

For another session, the host starts first. The guest can enter `rejoin` under **Join** to reuse the last saved invite. If either build has changed, use the host's current code. After a co-op crash, Causeway also offers to rejoin for 15 minutes.

**For solo play, turn off Experimental multiplayer.** This explicitly switches off both multiplayer and co-op. **No invite** leaves sixm loaded and sixm may rejoin a server from its own history.

> [!IMPORTANT]
> A new host configuration allows four players and stays off the public list. Anyone with the invite may be able to join. Send it privately. Existing `server.toml` settings take precedence, including any choice to list the server publicly. Closing the game ends the server that Causeway started.

## How a start goes

The launcher applies the choices to a copy of the daily script. Explicit choices take priority. Unset switches can fall back to the **Causeway** tab in the game's settings. Multiplayer and co-op changes there take effect at the next start.

- **Invite check.** A Causeway code looks like `sixm-xxxx-xxxx-xxxx-tttt`. The last group compares the layer binary and the game executable's version and size. It catches common mismatches. It cannot guarantee compatibility or identify a person. A plain sixm invite or direct `host:port` has no Causeway build check.
- **Client and server.** The helper checks the release ZIP, both client DLLs and the server executable against pinned SHA-256 values. It stages replacements, checks installed files and rolls back failed copies. It preserves `server.toml` and `admins.txt`. The managed client stays pinned. **Raw sixm** leaves the client's own version and updates to sixm.
- **One-game profile.** A new managed invitation supersedes the previous game's temporary reload hint. Causeway saves the prior target, server mode, startup mode and autojoin marker in the local sixm profile. It requests free roam and lets sixm wait for the world to load. It restores the saved choices on exit and retries after an interrupted launch on the next multiplayer start. A different server you choose during the session stays selected.
- **Failure.** The launcher blocks Play if the invite is incomplete, invalid or still unsaved. If the helper later finds a missing saved invite, an incompatible build, a failed install or a server that cannot start, the game can start without multiplayer. Read the reason in the launcher.

The server lives in `play\coop-server`. The mod folder defaults to `play\bin\mods`. The layer loads `sixm_host.dll`, which runs `sixm.dll`. Keep unrelated native DLLs out of this folder. Managed mode prevents an automatic browser or client update and preserves personal bindings. The [upstream hosting guide](https://github.com/traidy2222/FasterMP/blob/p11.201/apps/sixm-server/HOSTING.md) explains server visibility, reachability and router behavior.

## In the game

| Task | Keyboard | Controller |
| --- | --- | --- |
| Chat | T | LB + Right |
| Players | Backtick | RB + Down |
| Ride along | H | RB + Right |
| Spawn | F3 | LB + Left |
| Push to talk | N | Check your sixm bindings |
| Browser / console | Insert / End in managed mode | Use the d-pad, A and B in menus |
| First person | F8 in managed mode, F12 with Raw sixm | Check your layer settings |
| Performance panel | F9 | Hold L3 + R3 |

A keyboard is needed for typing. SDL3 lets sixm see a DualSense. Saved bindings can change these defaults. The **Causeway** tab provided by NativeSettings can show the invite, copy action and ready check. Host notices use the server log.

## If a friend cannot get in

| Message or symptom | What to try |
| --- | --- |
| Different build | Compare both the layer version and the game build. A local or custom build can differ from a public build with the same version. Update together and copy a fresh code. |
| No friend saved | `rejoin` needs a saved invite. Choose **Join** and paste the host's full code first. |
| Play is blocked after an edit | Paste just the code, without spaces or quotes. Click outside the field and check for a save error. Open a join link separately. |
| Client files are different | Close other games using sixm and retry. Check whether Raw sixm is enabled. |
| Host is ready but the guest cannot connect | Confirm the host is still in the game. On the host PC, check **PC setup → Co-op hosting through the Windows firewall**. Read the [hosting guide](https://github.com/traidy2222/FasterMP/blob/p11.199/apps/sixm-server/HOSTING.md) before changing router or firewall settings. |
| Joining never becomes connected | Verify the game has finished loading. Compare the host's server log with the guest's status. A shared address or a restrictive network can prevent a connection. |
| Crash after joining | Start solo, then check the co-op recap and try a clean session without extra plugins. |

Open **Play → Game settings → Co-op → Last co-op session** and select **Refresh** to review the mode, outcome, join/leave counts and client checks. A ready server, a firewall entry or a pending join alone cannot confirm that a guest connected. Use **Copy co-op summary** to share aggregate information. Keep invites, addresses, names, settings and server logs private.

## Files the launcher reads

| File or folder | Contents |
| --- | --- |
| `play\coop-status.txt` | Current start, ready state or failure |
| `play\coop-ready.txt` | Build check, client, SDL3 and hosting firewall hints |
| `play\coop-invite.txt` | Host invite for this launch |
| `play\coop-friend.txt` | Last guest invite, including the build tag when present |
| `play\coop-crash.txt` | Exit information for the 15-minute rejoin offer |
| `play\coop-server\server.log` | Server details, including joins and leaves |
| `%LOCALAPPDATA%\larp\mods-data\sixm` | Personal sixm profile. `causeway-join-v1.json` is a temporary restore record. |

The launcher reads a cached summary of the installed DLL hashes for the recap. The helper independently verifies managed files at startup. The profile restore record can contain private connection details. Leave it in place if an interrupted session still needs recovery.

## Switch reference

| Switch | Default | Purpose |
| --- | --- | --- |
| `LARP_NATIVE_MODS` | Off | `1` loads native multiplayer mods. |
| `LARP_COOP` | Unset | `host`, `rejoin`, an invite or a direct address. `off` overrides the in-game co-op choice. |
| `LARP_COOP_SESSION` | On | `0` keeps the older behavior with persistent autojoin and sixm's startup mode. |
| `LARP_COOP_NAME` | Unset | A display name of 3 to 16 characters. Use ASCII letters, digits, spaces, underscores or hyphens. Start and end with a letter or digit. |
| `LARP_SIXM_UI` | Off | `1` uses sixm's own browser, console and updates. |
| `LARP_NS_MULTIPLAYER` | On | Show the multiplayer rows in NativeSettings. |
| `LARP_NS_ACTIONS` / `LARP_NS_LIVE` | On | Show quick actions and apply live actions such as copying an invite. |
| `LARP_NOTICES` / `LARP_COOP_TOASTS` | On | Show notices and host join/leave messages. |
| `LARP_PAD_LOST_NOTICE` / `LARP_PERF_PAD` | On | Show controller disconnects and allow the performance shortcut. |
| `LARP_MODS` | `bin\mods` | Alternate native mod folder. The layer also understands `LARP_MODS_DIR`. |

## What was checked

The V2 checks run the actual PowerShell helper in a disposable profile. They exercise first install, checksum refusal, rollback, hosting, guest joins, malformed invites, mismatched builds, an interrupted session and restoration of personal settings. The Windows rollback test locks a file. On macOS, where an open file can be replaced, the test blocks the last move with a directory. The UI tests cover an invalid, empty, rejected or delayed invite edit immediately before Play.

The helper tests substitute the server process, clipboard and firewall calls. They never open a port or submit a real invite. Two-PC connectivity, mission behavior, voice, pad capture and live synchronization remain unverified on this layer.

### Maintainer checks

Run the following commands from the repository root. The default fixtures use synthetic archives. To exercise the published hashes as well, supply both original release ZIPs in a local folder.

```powershell
.\launcher\tools\test-coop-update.ps1
.\launcher\tools\test-coop-flow.ps1
.\launcher\tools\test-coop-flow.ps1 -BundleDirectory 'D:\Test\FasterMP'
```

## Updating the pinned sixm

Update the release, both archive hashes, both client DLL hashes and the server executable hash in `package/play/bin/multiplayer.ps1`. Update the add-on metadata in `launcher/src-tauri/src/deps.rs` and the matching constants in `launcher/src-tauri/src/coop_recap.rs`. Check the release's `SHA256SUMS.txt`, filenames and server directory layout. A new protocol may change all three.

Compare the pinned [startup join logic](https://github.com/traidy2222/FasterMP/blob/p11.201/mods/sixm/src/net.rs), [mode selection](https://github.com/traidy2222/FasterMP/blob/p11.201/mods/sixm/src/story.rs) and [invite format](https://github.com/traidy2222/FasterMP/blob/p11.201/crates/larp-net/src/meet.rs) before changing the session helper. Check actual server output before updating the readiness parser.

Causeway downloads sixm separately. The upstream archive includes its GPL-3.0-or-later license.
