## Causeway 2.1.0 · Layer v46

**See a hitch in the frame-time graph, compare the next run and switch frame generators without losing your multiplier.** The launcher also has a new first-run tour and can update when you quit.

[Installation and upgrades](https://github.com/Kam471/Causeway/blob/v2.1.0/docs/install.md) · [Performance measurements](https://github.com/Kam471/Causeway/blob/v2.1.0/docs/performance.md) · [Co-op guide](https://github.com/Kam471/Causeway/blob/v2.1.0/docs/multiplayer.md)

### Start here

- **Returning players** see the four V2 highlights once on the next normal launch. Pause, skip or use the arrow keys. Replay the tour in **Settings → Appearance**. It respects reduced motion.
- **New players** can continue into PC checks and choose individual recommendations. The frame cap stays unchecked. Review add-ons before installing any of them.
- **Automatic launcher updates** download in the background, verify the ZIP against the release checksum and install on a normal quit. Next time you open Causeway, the new version is ready. Closing to the tray keeps the app open. You can still update immediately in **Updates**. Older versions use their existing updater for this first upgrade.

### Find a stutter

Open **More → FPS monitor**. Freeze the graph, inspect a frame and compare rendered FPS with reported output. In game, press **F9 twice** from Off for the new overlay. Session history shows how often Streamline reported 1× and whether the game had focus at the time.

**Direct NGX** can now present generated frames on a separate queue and space them from GPU completion. In **Play → Game settings → Graphics**, pick Streamline or NGX before starting. Frame Warp still requires Streamline. You can turn off **Direct NGX pacing** to compare the old behavior.

**If Streamline stays at 1× after a pause**, check the monitor for video memory use above the Windows budget. The session recap flags repeated refusals (result 39) even when the provider sends no valid FPS samples. It also shows whether a later report confirmed recovery. You can review Frame Warp without switching providers.

On an RTX 5070 Ti at 5120 × 1440 HDR with a 30 FPS render cap and 4× generation, direct NGX went from **84.0 to 114.5 displayed FPS** downtown. The 99th-percentile gap fell from **41.3 to 14.5 ms**. The night drive still favored Streamline for consistent spacing. These figures come from warm, alternating runs on one PC.

At 2×, intervals over 25 ms dropped from 81 to 10 across two city passes. The longest single gap grew from 31 to 42 ms. Occasional hitches remain.

Layer v46 also keeps up to four warm pipeline indexes, groups completed GPU resources for cleanup and copies decoded audio in blocks at normal gain. The shader cache key is unchanged. If shader preparation takes over your CPU, search **Ctrl+K** for **Shader compile threads**.

### Saves, friends and add-ons

- Save import distinguishes copies of the same slot, warns about older saves and checks the selected files again before replacement.
- Joining a friend waits for the current invite to save. Temporary join settings are restored after play. Offline tests covered the helper and the pinned client and server archives. A live multiplayer session remains untested.
- Find add-ons by purpose in **Settings**. **VI-Ultrawide 0.1.11** can be disabled without losing your layout. **VISE 0.7.1** includes the pause-map fix. Both are optional.
- DualSense haptics can play over Bluetooth. This experimental feature is on when haptics and rumble are enabled. Wired USB audio takes priority. The controller mixer can skip a busy block instead of delaying game audio. See the latest output message in **Settings → Controls → Controller check**. Report and handoff tests passed. Physical vibration over Bluetooth still needs a hands-on check. Search **Bluetooth haptics** to go back to standard rumble.
- The launcher distinguishes a Windows commit limit error from a video memory error so you can address the right problem.

### Pick one download

| Download | How to start |
| --- | --- |
| **x64 setup** | Install for your Windows user. Open Causeway from Start and choose your play folder and game folder. |
| **Portable ZIP** | Extract to a writable folder. Run `play\configure.cmd` once, then open `Causeway.cmd`. |

Keep your existing play folder on upgrade. The launcher and the game layer update separately. Custom scripts keep their layer until you update it yourself. **The new F9 monitor, direct NGX pacing and Bluetooth haptics require v46.**

You need your own legally obtained Xbox Series build 1.0.2.1. Neither download includes the game, DLSS, Streamline or SDL3. The installer is unsigned. Compare the SHA-256 of your download with `SHA256SUMS`. The portable ZIP includes `SOURCE.txt`. See [credits](https://github.com/Kam471/Causeway/blob/v2.1.0/CREDITS.md) for the projects and contributors behind this release.
