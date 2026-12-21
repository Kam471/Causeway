<div align="center">

# Causeway 2.5

**A Windows launcher and Direct3D 12 compatibility layer for the Xbox Series build.**

[![Latest version](https://img.shields.io/github/v/release/Kam471/Causeway?style=flat-square&label=Download&color=168579)](https://github.com/Kam471/Causeway/releases/latest)
![Windows 10 and 11 x64](https://img.shields.io/badge/Windows_10_%2F_11-x64-374561?style=flat-square)
[![GPL 3.0 or later](https://img.shields.io/badge/License-GPL--3.0--or--later-8c5265?style=flat-square)](LICENSE)

[Get Causeway](https://github.com/Kam471/Causeway/releases/latest) · [Installation](docs/install.md) · [What's new](docs/release-notes.md) · [Every switch](docs/switches.md) · [Get help](https://github.com/Kam471/Causeway/issues/new/choose)

</div>

![Causeway 2.5 in Lagoon with profile and frame cap choices, direct settings shortcuts and a recent session. Example data.](docs/images/launcher-home.png)

> [!IMPORTANT]
> Bring your own legally obtained **Xbox Series build 1.0.2.1**. Causeway runs it on your PC. Neither the installer nor the portable download contains the game or its assets.

## Play for the first time

1. Get the **x64 setup** from [the latest release](https://github.com/Kam471/Causeway/releases/latest). It includes the launcher, layer and play scripts. You only need one download.
2. [Check the download](docs/install.md#verify-your-download), then run setup. It installs for your Windows user. The installer is unsigned, so Windows may show an unknown publisher warning.
3. Open **Causeway** from Start. Pick a writable **play folder** for saves, settings, logs and caches. Then point **game folder** at the folder containing `game_scarlett_master.exe`. Leave the original game where it is.
4. Review the settings suggested for your PC and press **Play**. Preparing shaders can take several minutes on the first launch. Later starts reuse compatible work.

Prefer to keep everything together? [Use the portable ZIP](docs/install.md#the-zip-no-installer).

## Coming back to Causeway

Look for the **sunset bridge** icon in Windows and the tray. Keep your existing play folder when upgrading. In **Settings → Appearance**, choose Lagoon, the original Classic view or Compact for a smaller window. You can also replay the V2 tour. See [what changed in 2.7](docs/release-notes.md).

| I want to… | Where to go |
| --- | --- |
| Find a setting quickly | Press **Ctrl+K** and type a name, such as `NGX` or `frame cap`. |
| Keep a few settings on Play | Star a row in **Switches**. Open **Play → Game settings → Favorites**. |
| Try a recommendation | Open **PC setup** and review the changes. Check only the ones you want. |
| Find another app using video memory | In **PC setup**, choose **Check apps**. Windows estimates appear only in that panel. Hide them or leave the panel to clear the list. |
| Fix a drifting stick | Open **Controls → Test and tune**. Let the controller rest flat, measure drift and try the suggested dead zones before saving. |
| Change the buttons shown on screen | In **Controls → Button prompts**, choose **Live** to follow each input. **At startup** picks a controller once. You can also keep keyboard, PlayStation or Xbox symbols. This does not change the controls. |
| Undo a setting | Press **Ctrl+Z** after a switch or frame cap edit. Use **Ctrl+Y** or **Ctrl+Shift+Z** to redo it. The launcher keeps up to 20 edits during the session. Text fields keep their own Undo. |
| Drive with a keyboard | Under **Controls → Mouse + keys**, try **Progressive throttle**. **Adjustable trigger keys** gives Z and X separate pressure levels. |
| Find a video memory spike | In **Graphics**, choose **Inspect run** to check a measured session. Use **Find in chart** to jump to its smallest memory margin. |
| See a hitch as it happens | Open **More → FPS monitor**, or click the live FPS value on Play. Freeze the graph to inspect a spike. |
| Check uneven frame generation | Choose **Output gaps** when available. Each point measures the time between two submissions to Windows. See [what this tells you](docs/performance.md#reading-output-gaps). |
| Resolve a setting that keeps coming back | Look for **Review** beside the setting in **Play**. Check the value saved in F10 and return just that row to the launcher. **Undo** restores the previous file. |
| Move the in-game panel | Under **FPS monitor → Design the F9 panel**, drag the preview or use arrow keys. Choose a tint, size and layout, then save for the next run. |
| Give the F9 graph a fixed time span | Under **FPS monitor → Design the F9 panel**, set **Graph history** to **6**, **12** or **30 seconds**. Each column keeps its slowest frame marked in amber. |
| Compare two runs | In **Play → Session history**, label each run. Select two to compare pacing, generation, latency and settings. Hide false starts without deleting logs. |
| See how a run was spaced | Open a session report and pick a timeline view such as **Base FPS**, **Frame time**, **Spacing**, **Reflex** or **VRAM**. **Most uneven spacing** jumps to the roughest window. |
| Save a frame cap with a profile | Pick **Cap and multiplier** in **Play → Game settings → Graphics**. Include the cap when saving the profile. Older profiles keep your current cap. |
| Try a variation for one run | Under **Profiles → Details**, review the changes and choose **Play once**. It starts a solo run and leaves your usual profile and frame cap in place. To keep a separate variation, choose **Duplicate**. |
| Borrow a graphics setup | In **Profiles → Share graphics** choose **Review export** or **Open file**. An import creates a new profile. Review it before switching. Your paths, display, controls and mods stay local. |
| Rule out a mod issue | Open the menu next to **Play** and choose **Play once without VISE or native mods**. This starts solo with the same graphics settings. External graphics add-ons can still load. |
| Move a save | Use the import preview. Check the source, slot and date before accepting a replacement. Causeway backs up the destination first. |
| Install a runtime | Open **Settings → Game files and add-ons**. Each managed download is checked against its pinned checksum. Open an add-on's name to see its source and files. |
| Remove an add-on | Open **Settings → Game files and add-ons** and choose **Remove**. Causeway asks first and keeps settings such as `VarIableWeather.ini` unless you tick the box to delete them. |
| Send an advanced settings code | Open **Support** to preview a settings code. A full code can reset unlisted choices. JSON and switch lines only change the settings they name. |

### Edit the game menu before you launch

Close the game, press **Ctrl+K** and search for **F10**. Pick **Edit F10 settings**.
Use **Ctrl+F** to find a setting by its name or value. **Overrides** shows what the
game remembers. Choose the default to return a row to the launcher.

Nothing changes until you review the differences and click **Save changes**. The
launcher keeps a backup next to `settings.ini`. **Undo** restores that entire file.
If another app changes the file while you are editing, reopen the editor first.

![F10 editor in the launcher with a search, filters and a review action. Example settings.](docs/images/launcher-f10.png)

If **F10** opens two menus with a mod installed, choose **F6** in **Quick settings key**.
First-person and photo bindings keep priority. See the [v56 switches](docs/switches.md#layer-v56) for compatibility options.

### Updates that wait for you

With automatic launcher updates enabled, Causeway downloads a new release while idle and verifies it against `SHA256SUMS`. **Quit normally** to install it. Your next launch opens the new version. If you start playing or preparing shaders, the update can wait. Closing to the tray keeps Causeway open.

**Updates** shows the download and lets you install immediately. Game layer updates have their own switch. A custom play script keeps its existing layer. Older launchers follow their previous update behavior for the first upgrade. [How updates and rollback work](docs/install.md#automatic-updates)

## Make motion smoother

Start in **Play → Game settings → Graphics**. On supported RTX hardware, **Streamline** supports Frame Warp with frame generation. **NGX** runs generation directly. NGX uses a dedicated presentation queue to space generated frames more evenly. You can change the provider without losing your multiplier. Restart the game to apply it.

**Rendered FPS** measures frames the game produced. **Reported output** includes generation when available. At 30 rendered FPS, a 4× reading can say 120 FPS even if the frames arrive in bursts. Look at frame time as well. A long spike can explain a hitch that the average hides. Keep the game in focus when comparing runs. Menus and lost focus can make Streamline report 1×.

On supported RTX 50 cards, **30 × 4** and **40 × 3** both aim for 120 FPS. Switching to 40 × 3 alone can lower output if the GPU cannot render 40 FPS. A lighter DLSS mode helped on our test route, at a cost in image quality. Enable **Reflex PC latency** in the launcher’s FPS monitor to see the time from simulation start to GPU completion. Repeat the same stretch of road after a warm start. [Read the comparison and its limits](docs/performance.md).

<details>
<summary><strong>Graphics, displays and add-ons</strong></summary>

| Hardware or goal | Starting point |
| --- | --- |
| Lower frame rates | Try a lower render scale, the Fast ray tracing preset or the Series S profile. |
| NVIDIA RTX | DLSS Super Resolution and Ray Reconstruction where supported. Try 2× generation on RTX 40 or 50. RTX 50 can also use 3× and 4×. |
| AMD or Intel | Start with the Direct3D 12 path and FSR. Results on these cards are less well tested. |
| 16∶9 or 16∶10 | Choose the monitor's native resolution and enable HDR if supported. |
| 21∶9 or 32∶9 | Try the optional HUD layout or [VI-Ultrawide](https://github.com/outcome/VI-Ultrawide/releases/tag/v0.1.11). In the VI-Ultrawide editor, check which component sets the output size. On a wide screen with a known resolution, **16∶9 range** or **21∶9 range** brings the HUD in from the edges and shows its width in pixels. Disabling the add-on keeps `uw-options.ini`. |
| Sharper textures | Try a minimum of 2×, 4×, 8× or 16× anisotropic filtering. Original keeps the game's choice. |

[Optional files](docs/install.md#optional-files) include Streamline, the Reflex 2 Frame Warp runtime, SDL3, VISE, NativeSettings, Variable Weather Everywhere and sixm. These are separate downloads from their makers.

![Search, filters and favorite stars above the graphics options in Switches. All values are examples.](docs/images/launcher-switches.png)

</details>

<details>
<summary><strong>Keyboard, controllers and shortcuts</strong></summary>

| Control | Action |
| --- | --- |
| **F10** or optional **F6** | Open in-game settings. Use arrows and Enter, or the d-pad and A. In **Controls**, adjust look and aim independently. Escape or B goes back. |
| **Backspace**, **X** on Xbox or **Square** on PlayStation | Reset an editable F10 row. Press again on that row to undo. |
| **F9** | Cycle through compact, monitor, detailed and off. Older layers may have fewer views. |
| **Shift+F9** | Hide the panel and bring the last view back. |
| **Ctrl+F9** | Restart the live graph and lows after loading. The log stays intact. |
| **F8** | First person. Raw sixm uses **F12** instead. |
| **F2** | Release or recapture the mouse. |
| On foot | **WASD** to move, mouse to look, **Shift** to sprint, **Space** to jump, **R** to reload and **C** or **Ctrl** to crouch. |
| Driving | **WASD** to drive, **Space** for the handbrake, **G** for the horn, **Q** for radio and **H** for lights. |
| Flying | **W/S** for throttle, **A/D** for yaw, **I J K L** for pitch and roll and **G** for landing gear. |

Xbox controllers and DualSense are supported. DualSense features include adaptive triggers, haptics, light bar and the touchpad map. In the launcher, **Play → Game settings → Controls → Controller** includes **Bluetooth**. Wireless haptics are experimental and on by default with haptics and rumble. USB audio takes priority. To keep standard rumble over Bluetooth, turn the Bluetooth switch off and restart the game.

Hold both stick buttons to cycle F9. **Gyro aim** is optional. Pick a strength under game controls, then hold the left trigger on foot to fine-tune a shot with a motion-capable controller. This feature is experimental.

Open **Settings → Controls → Controller check** to read the latest output message from the game. “Bluetooth enabled” means wireless output is available. “Bluetooth report sent” means the game sent a packet to the controller. Only the player can confirm how it felt.

Use **Settings → Appearance** to create a [Quick Play shortcut](launcher/README.md#desktop-shortcut-quick-play).

</details>

### Compare two runs

1. In **FPS monitor → Design the F9 panel**, enable **Frame intervals**. If you have a supported NVIDIA card, you can also add temperature and board power. Set **Graph history** to **6**, **12** or **30 seconds** for a fixed time span. Open the F9 monitor in game. Check the source beside the percentiles. A render interval measures game frames. A submission interval measures calls to present frames. The display can still show different timing.
2. After the run, open **Play → Session history**. Reports use focused samples at 85% GPU load or higher after the first minute of monitoring. Short sessions now say which condition was missing. Compare the same route with one change at a time. Look at p95 and p99, where lower values mean shorter delays among the slowest frames. Switch the timeline between load, base FPS, frame time, spacing, Reflex and VRAM. **Spacing** compares neighbouring submission intervals inside one batch; lower is steadier. Check the smallest recorded video memory margin as well.
3. Choose **Image** in the report or comparison to preview a PNG. It keeps the chart view you selected. Copy it or save it locally. Run names, paths, chat and free-form log text stay out of the image. Missing measurements stay blank.

If the report shows a smaller window than the output, the game is drawing a larger image than the window can show. Check your window mode and desktop size, especially if you play through a remote connection. The two sizes alone cannot tell you how many frames reached your display.

If a controller feels slow, try **Controls → Active controller polling → Quick**. It can cut the wait for the next reading while you play. A faster rate may use more CPU. Your frame cap stays the same.

## Play with a friend

Co-op is experimental and off by default. Both players should use the same game build, layer and FasterMP release. Open **Play → Game settings → Co-op**. One player selects **Host** and shares the full invite privately. The other selects **Join** and pastes it. Start the game on both PCs.

Causeway manages the launch. [FasterMP](https://github.com/traidy2222/FasterMP/releases/tag/p11.201) handles the server, voice and synchronization. Expect shared free roam. Mission progress stays local. A fresh invite takes priority over a previous session, and the helper restores your sixm preferences on exit. [Hosting, rejoining and troubleshooting](docs/multiplayer.md)

## Before you report a problem

| Symptom | First check |
| --- | --- |
| Black screen on first start | Look at **Console** for shader progress. Keep free space on the play drive. |
| Settings seem to revert | Check the matching in-game setting. An explicit in-game choice can override the launcher's switch. |
| A high FPS reading still feels uneven | Check the monitor for spikes, repeat the route with the game focused and compare with generation off. |
| Streamline stays at 1× after closing the map | Return to gameplay with the window focused. If the session reports result 39, check the Windows VRAM budget in **FPS monitor**. Free video memory, try turning Frame Warp off for a run or lower the output resolution. |
| Crashes at startup | Check the exit message and **PC setup**. Windows error 1455 points to the memory commit limit. Check the page file and free disk space. |
| A file went missing | Use **Updates → Repair game files** for Causeway's files. For the game itself, check the selected folder. |

[Open an issue](https://github.com/Kam471/Causeway/issues/new/choose) with the release, layer version, GPU, driver, Windows version and steps to reproduce. Preview the report in **Support**. Remove personal paths, invites and addresses from any extra logs. Never attach game files or saves.

## Requirements

| Component | What you need |
| --- | --- |
| Windows | 10 or 11, 64-bit |
| CPU | AVX2 and FMA support. The packaged build targets x86-64-v3. |
| GPU | Direct3D 12. NVIDIA RTX is the most tested path. |
| Memory | 32 GB of RAM recommended |
| Storage | Your copy of the game, plus several GB for play files, caches and backups |

The main test system runs Windows 11 with a Core i7-14700KF, 32 GB RAM and a 16 GB RTX 5070 Ti. See [test notes](docs/performance.md) before comparing numbers from another PC.

## Build and contribute

The [launcher](launcher/README.md) stores your choices in `launcher.json` and applies them to a temporary copy of `play\bin\launch.ps1`. The script starts `play\bin\larp.exe`, which renders through Direct3D 12. Causeway reads the session log and reports back on Play.

Public source excludes title-specific data. Without it, the layer skips the hooks and per-shader fixes that require it. Each release states which kind of build it contains. Read the [asset policy](docs/asset-policy.md) before contributing.

<details>
<summary><strong>Build commands and checks</strong></summary>

Use the pinned Rust toolchain, Visual Studio's MSVC tools and the Windows SDK with `dxc`. For the launcher, install Node 22.18 or later and the Tauri 2 prerequisites. Run from a Windows developer shell at the repository root.

```powershell
cargo build --release --locked -p larp
cargo xtask policy
cargo clippy --workspace --all-targets --locked
cargo test --workspace --locked

Set-Location launcher
npm ci
npm run test:release
npm run tauri build
```

Builders with a private data folder can set `LARP_TITLE_DATA` before compiling the layer. [Launcher tests](launcher/README.md#build) cover the native backend and Windows helpers too. The [release workflow](.github/workflows/release.yml) assembles and verifies the downloads.

</details>

[Contributing](CONTRIBUTING.md) · [Port notes](docs/port-notes.md) · [Switch reference](docs/switches.md) · [Release notes](docs/release-notes.md)

## Credits and license

Causeway builds on [VIctory](https://github.com/Marvisak/VIctory) by Marvisak, larp by cnf and [larpcity](https://github.com/larpcity/larp), GIMZZY, [Darner](https://git.gtahub.st/TrustNo1/Darner), [jaxe](https://git.gtahub.st/MrEikka/jaxe), [VODKA](https://github.com/skuza-oss/vodka), [DILIH](https://github.com/RicerBoy/DropItLikeItsHot), [clancy-larp](https://github.com/ka1qux/clancy-larp), [LarpRTX](https://github.com/cixxwastaken/larp-rtx), [sixm](https://github.com/traidy2222/FasterMP) and [native-settings](https://git.gtahub.st/rdtg/native-settings). Thanks also to Delusion, OceanDrive, thanos-larp, SomeRandomGame, bandaid, LarpCeption, funk-larp, larp-duelsense and everyone in [CREDITS.md](CREDITS.md). That file records each contribution and license.

[GPL-3.0-or-later](LICENSE). GIMZZY material carries [an attribution term under section 7(b)](COPYRIGHT-GIMZZY.txt). [Third-party components](THIRD-PARTY-NOTICES.txt) retain their own licenses.

This community project is independent of the game's developer and publisher, Microsoft, NVIDIA, AMD and Intel.
