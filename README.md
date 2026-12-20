<div align="center">

# Causeway 2.5

**A launcher and compatibility layer for the Xbox Series build**

[![Windows release](https://img.shields.io/github/v/release/Kam471/Causeway?style=flat-square&label=Windows&color=168579)](https://github.com/Kam471/Causeway/releases/latest)
[![macOS developer preview](https://img.shields.io/badge/macOS-Apple_Silicon_preview-374561?style=flat-square)](docs/macos.md)
[![License](https://img.shields.io/badge/License-GPL--3.0--or--later-8c5265?style=flat-square)](LICENSE)

[Windows setup](#windows) · [Apple Silicon setup](#macos-on-apple-silicon) · [Troubleshooting](#troubleshooting) · [Build from source](#build-and-contribute)

</div>

Causeway translates console system calls and graphics commands on your computer. The launcher manages folders, settings and session logs. Choose the path for your machine.

| Platform | Available now | Start here |
| --- | --- | --- |
| **Windows 10 or 11 x64** | Installer or portable ZIP, Direct3D 12 layer, game profiles, save backups and updates | [Download for Windows](https://github.com/Kam471/Causeway/releases/latest) · [Install guide](docs/install.md) |
| **macOS on Apple Silicon** | Native arm64 app, offline tools and Metal checks. The x64 Windows layer runs as a separate experimental guest under Wine. **Gameplay remains unverified.** | [Build the preview](#macos-on-apple-silicon) · [Mac guide](docs/macos.md) |

> [!IMPORTANT]
> Playing requires your own legally obtained **Xbox Series build 1.0.2.1**. Causeway includes no game files. You can run the Mac hardware and guest checks without the game.

## Windows

Use an x86-64-v3 CPU with AVX2 and FMA, a Direct3D 12 GPU and several GB free for caches, play files and backups. We recommend 32 GB of RAM. NVIDIA RTX is the most tested path. See [performance notes](docs/performance.md) for the test hardware and measurements.

1. Get the **x64 setup** from [Releases](https://github.com/Kam471/Causeway/releases/latest) and [verify the download](docs/install.md#verify-your-download). Run the installer for your Windows user. Windows may flag the unsigned installer as an unknown publisher.
2. Open **Causeway** from Start. Choose an empty, writable **Causeway folder** for your saves, settings, logs and caches. For an existing setup choose the parent of `play`.
3. For **Game folder**, select the separate folder that contains `MicrosoftGame.Config` and `game_scarlett_master.exe`. Select **Use these folders**. Leave your game files where they are.
4. Review the settings suggested for your PC and press **Play**. Shader preparation can take several minutes. Check **More → Console** for progress before restarting.

[Portable ZIP](docs/install.md#the-zip-no-installer) · [Quick start in nine languages](docs/quick-start.md) · [Release notes](docs/release-notes.md) · [Switch reference](docs/switches.md)

Look for the **sunset bridge** icon in Windows and the tray. Keep your existing play folder when upgrading. In **Settings → Appearance**, choose Lagoon, the original Classic view or Compact for a smaller window. You can also replay the V2 tour. See [what changed in 2.5](docs/release-notes.md).

![Causeway 2.5 in Lagoon with profile and frame cap choices, direct settings shortcuts and a recent session. Example data.](docs/images/launcher-home.png)

## macOS on Apple Silicon

The native app targets **M1 and newer**, including base, Pro, Max and Ultra chips. It reads GPU features and memory limits from macOS. The native deployment target is macOS 13. The optional Wine, Rosetta and graphics runtime combination can require a newer OS. Chip names alone cannot predict support.

### Find your way around

Mac and Windows share the Play artwork, color presets, search, and in-game settings editor. On Mac, choose **Settings → Appearance** to follow macOS or switch between Lagoon, Classic and Compact. Use **⌘K** to find a control by name or by its `LARP_` key.

When all four paths are ready, **Play** shows quick frame caps and direct links to graphics, controls and the in-game editor. Save configurations under [**Profiles**](docs/macos.md#save-different-launch-settings). **Try once** uses the reviewed choices for one launch. **Apply profile** keeps them for later sessions. Paths, upscaler and backup preferences stay on the current setup.

### Build and check this Mac

From an arm64 terminal, install the Xcode Command Line Tools, [rustup](https://rustup.rs/) and Node 22.18 or later. Until the preview merges, use the [macOS branch](https://github.com/Kam471/Causeway/pull/19). From a fresh folder run

```sh
git clone --branch codex/first-run-and-macos https://github.com/Kam471/Causeway.git
cd Causeway
bash tools/macos/build.sh --hardware --rosetta
open launcher/src-tauri/target/release/bundle/macos/Causeway.app
```

Testing on two Macs? [Build one portable test kit](docs/macos-testing.md#use-one-build-on-two-macs) with the app, native tools, an [optional Rosetta check](docs/macos.md#test-rosetta-before-wine) and x64 guest. Open **Checks → Compare summaries** to compare both reports locally, filter differences and find failed tests.

The build signs the local app ad hoc, checks its signature and saves a [local hardware report](docs/macos-testing.md). **Mac setup** reports memory and Metal capabilities. Choose **Checks → Run checks** to verify the app and GPU, then **Show summary in Finder**. Use **Play → Check Metal** for detailed results. These checks cover texture readback, [sample offsets](docs/macos.md#texture-sample-offsets), [texture gradients](docs/macos.md#texture-gradient-precision), packed lighting, multiple render passes, CPU and GPU-generated indexed draws, depth, stencil, multisampling and [SDR and HDR10 interface blending](docs/macos.md#native-metal-checks). No game, Rosetta or Wine is needed for these steps.

Run `target/release/larp shader-check` for [63 offline shader checks](docs/macos.md#check-shader-translation-offline). They work without a game or a graphics driver. The portable kit runs them automatically.

The optional `--rosetta` flag adds an Intel helper without running it. Choose **Mac setup → Check Rosetta → Run check** to test x64 arithmetic before setting up Wine. macOS may offer to install Rosetta.

### Test the Windows layer

With [Zig 0.15.2](https://ziglang.org/download/) installed, build a test package in a new folder outside the checkout.

```sh
bash tools/macos/build-guest.sh "$HOME/Causeway guest"
```

Select that **Causeway folder**, then choose your runtime.

- With **Wine**, select a trusted app, `wine` or `wine64`. Under **Wine prefix**, choose a dedicated test prefix or use **New…** to create one.
- With **CrossOver**, select the app and choose an [existing test bottle](docs/macos.md#use-a-crossover-bottle).

Use **D3DMetal + Rosetta** only if that runtime is already configured. Causeway leaves installation of Wine and translation libraries to you. See [Wine setup](docs/macos.md#optional-wine-handoff) for drive mappings and requirements.

In **Checks**, turn on **Wine**. Include **Image loader** with the kit guest. Select **Silent and spatial audio** to test the current output. Add **D3D12 frame** when the graphics bridge is ready. **Run checks** saves a [local summary](docs/macos-testing.md#run-checks-in-the-app) even if a step fails.

To repeat one test, use **Play → Test layer**. If setup is complete, open **Paths and tests** on Play first. Open **Console** with **⌘L** for details.

| Check | What it verifies |
| --- | --- |
| **Startup & paths** | The guest sees the Mac data and cache folders through the prefix's drive mappings. |
| **CPU & threads** | Wine version, translator hint, x86-64-v3 arithmetic, thread-local storage, a cross-thread clock and Windows exception handling. |
| **Image loader** | The test guest maps its built-in program, resolves an import and checks static thread-local storage on four workers. Eight writers append 256 paired report records. |
| **File access** | Both the Mac and Wine verify temporary files in the data and cache folders, including Unicode names, mapped writes and file replacement. |
| **Memory** | Write tracking, physical page aliases, remapping, partial commits, translated vector writes and cache-line loops. |
| **Audio & input** | Playback format, Raw Input counts and XInput slots. Simulated controls check Mac shortcuts, focus, disconnects and rumble. Test physical devices separately. |
| **Apple controllers** | macOS extended gamepad count, a test snapshot, 32 synthetic packets to four guest slots and 32 replies. No physical vibration. |
| **Silent playback** | Optional shared audio stream, playback clock and buffer refills after restart. No tones or recording. |
| **Spatial audio** | Optional silent stream with separate left and right audio objects. Checks 48 updates across two starts. |
| **D3D12 frame** | [Loaded graphics libraries](docs/macos.md#d3dmetal-compatibility), four frame readbacks, resizing, UI scaling and HDR10 blending, simulated queue recovery on D3DMetal, indirect draws, mesh rendering and per-corner inputs on mesh and indexed draws, depth reads and copies, [packed lighting](docs/macos.md#packed-lighting), RGB32 buffers on D3DMetal, mip and 3D texture reads, image atomics and a ray path chosen from the guest driver’s capabilities. |

If **Spatial audio** reports full buffers and sound cuts out, try [**Retry a full spatial buffer**](docs/macos.md#stereo-for-spatial-audio). It can add up to 20 ms of waiting per affected update. If **Silent playback** works but **Spatial audio** fails, try [**Settings → Wine → Input and audio → Stereo for spatial audio**](docs/macos.md#stereo-for-spatial-audio) and repeat the test. It mixes fixed speaker positions to stereo.

In [**Mac setup → Display resolution**](docs/macos.md#match-the-display), **Fit** marks a size for the current screen. Start at 1280 × 720 to reduce the workload. Choose **Windowed** or **Borderless** separately under **Game window**. To keep the game resolution and reduce the final buffer size, try the [D3DMetal presentation limit](docs/macos.md#limit-the-final-image).

During Play, [**FPS monitor** or **Console → Frames**](docs/macos.md#read-frame-times-during-play) separates rendered FPS from accepted presents. Compare foreground frame times, thermal state and Low Power Mode across Macs. The synthetic Metal checks measure a separate workload.

Open [**Play → Session history**](docs/macos.md#compare-play-sessions) to compare two local runs. To compare across Macs, choose **Share A…**, review the summary, copy it, then use **Paste B…** on the other Mac. No logs or profile names are included.

Use **Mac setup → Test controllers…** to check buttons, sticks, triggers and an optional vibration pulse before starting Wine. [**Tune…**](docs/macos.md#tune-a-controller) previews dead zones and button swaps, measures drift and sets vibration strength for Play. If macOS sees a controller that Wine misses, try [**Settings → Wine → Input and audio → Apple gamepads**](docs/macos.md#apple-gamepads). This replaces Wine controller input during Play. Enable **Controller vibration** alongside it for short pulses on supported gamepads. Both options start off.

Choose [**Settings → Wine → Keyboard**](docs/macos.md#keyboard-and-mouse) for mouse and keyboard, controller or PC controls. In the game under Rosetta, try **left ⌥2** to free the pointer, **left ⌥9** for performance and **left ⌥0** for settings. **F2**, **F9** and **F10** still work when sent through Wine.

On **D3DMetal + Rosetta**, leave **Settings → D3DMetal → Meshes and rays → [Ray traversal](docs/macos.md#ray-traversal)** on **Auto** for the first test. It selects software traversal if the driver lacks DXR 1.1. This can be slow. The in-game ray tracing setting controls quality separately.

After setting up Wine, `node tools/macos/verify.mjs --wine` runs five checks alongside the native tests. Add `--loader --files --gamepads` with the test guest and `--audio --spatial` for the two silent playback checks. [Compare two summaries](docs/macos-testing.md#3-compare-the-results) with `node tools/macos/compare.mjs A/summary.json B/summary.json`.

With your own trusted installation selected, [**Game folder → Check imports…**](docs/macos.md#check-game-imports) lists how many imports resolved without starting the game. [**Windows layer → Prepare shaders…**](docs/macos.md#prepare-shaders) uses the same D3D12 profile as Play. Start with **Shaders only**. After playing, you can prepare recorded pipelines. Keep both logs private.

Open [**Settings → Game → In-game settings…**](docs/macos.md#edit-in-game-settings) after the first Play. Use the same F10 editor as Windows to search, review and undo picture and control changes. The editor flags Mac launcher settings that take priority.

Under [**Settings → Game → Upscaler**](docs/macos.md#choose-an-upscaler), keep **Layer default** for a first test. You can also choose the game's own upscaler or try FSR with a trusted Windows runtime. The Mac kit includes no FSR libraries.

Use [**Saves → Back up**](docs/macos.md#back-up-and-restore-saves) with the game closed. To protect changed save folders on each launch, enable **Back up before Play**. Keep a separate copy on another disk. The test guest uses public stubs and omits private fixes and replacement shaders. Wine uses its own D3D12 implementation.

[Mac file locations](docs/macos.md#use-the-launcher) · [Lower settings for a first test](docs/macos.md#start-with-a-smaller-workload) · [Port status](docs/macos.md#what-still-needs-porting) · [Reference projects](docs/macos.md#reference-projects)

## Windows launcher guide

| To do this | Open or press |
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
| Compare two runs | In **Play → Session history**, label each run. Select two to compare pacing, generation, latency and settings. Hide false starts without deleting logs. |
| Save a frame cap with a profile | Pick **Cap and multiplier** in **Play → Game settings → Graphics**. Include the cap when saving the profile. Older profiles keep your current cap. |
| Try a variation for one run | Under **Profiles → Details**, review the changes and choose **Play once**. It starts a solo run and leaves your usual profile and frame cap in place. To keep a separate variation, choose **Duplicate**. |
| Borrow a graphics setup | In **Profiles → Share graphics** choose **Review export** or **Open file**. An import creates a new profile. Review it before switching. Your paths, display, controls and mods stay local. |
| Rule out a mod issue | Open the menu next to **Play** and choose **Play once without VISE or native mods**. This starts solo with the same graphics settings. External graphics add-ons can still load. |
| Move a save | Use the import preview. Check the source, slot and date before accepting a replacement. Causeway backs up the destination first. |
| Install a runtime | Open **Settings → Game files and add-ons**. Each managed download is checked against its pinned checksum. Open an add-on's name to see its source and files. |
| Remove an add-on | Open **Settings → Game files and add-ons** and choose **Remove**. Causeway asks first and keeps settings such as `VarIableWeather.ini` unless you tick the box to delete them. |
| Send an advanced settings code | Open **Support** to preview a settings code. A full code can reset unlisted choices. JSON and switch lines only change the settings they name. |
| Replay the tour or make a shortcut | **Settings → Appearance** includes the V2 welcome and [Quick Play](launcher/README.md#desktop-shortcut-quick-play). |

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

With automatic updates enabled, Causeway downloads and verifies a release while idle. **Quit normally** to install it. Closing to the tray keeps the launcher open. Layer updates have a separate switch and custom play scripts keep their existing layer. [Updates and rollback](docs/install.md#automatic-updates)

<details>
<summary><strong>Graphics, frame generation and displays</strong></summary>

Start in **Play → Game settings → Graphics**. On supported RTX hardware, **Streamline** supports Frame Warp with frame generation. **NGX** runs generation directly. NGX uses a dedicated presentation queue to space generated frames more evenly. You can change the provider without losing your multiplier. Restart the game to apply it.

**Rendered FPS** measures frames the game produced. **Reported output** includes generation when available. At 30 rendered FPS, a 4× reading can say 120 FPS even if the frames arrive in bursts. Look at frame time as well. A long spike can explain a hitch that the average hides. Keep the game in focus when comparing runs. Menus and lost focus can make Streamline report 1×.

On supported RTX 50 cards, **30 × 4** and **40 × 3** both aim for 120 FPS. Switching to 40 × 3 alone can lower output if the GPU cannot render 40 FPS. A lighter DLSS mode helped on our test route, at a cost in image quality. Enable **Reflex PC latency** in the launcher’s FPS monitor to see the time from simulation start to GPU completion. Repeat the same stretch of road after a warm start. [Read the comparison and its limits](docs/performance.md).

| Hardware or goal | Starting point |
| --- | --- |
| Lower frame rates | Try a lower render scale, the Fast ray tracing preset or the Series S profile. |
| NVIDIA RTX | DLSS Super Resolution and Ray Reconstruction where supported. Try 2× generation on RTX 40 or 50. RTX 50 can also use 3× and 4×. |
| AMD or Intel | Start with the Direct3D 12 path and FSR. Results on these cards are less well tested. |
| 16∶9 or 16∶10 | Choose the monitor's native resolution and enable HDR if supported. |
| 21∶9 or 32∶9 | Try the optional HUD layout or [VI-Ultrawide](https://github.com/outcome/VI-Ultrawide/releases/tag/v0.1.11). In the VI-Ultrawide editor, check which component sets the output size. On a wide screen with a known resolution, **16∶9 range** or **21∶9 range** brings the HUD in from the edges and shows its width in pixels. Disabling the add-on keeps `uw-options.ini`. |
| Sharper textures | Try a minimum of 2×, 4×, 8× or 16× anisotropic filtering. Original keeps the game's choice. |

[Optional files](docs/install.md#optional-files) include Streamline, the Reflex 2 Frame Warp runtime, SDL3, VISE, NativeSettings, Variable Weather Everywhere and sixm. These are separate downloads from their makers.

![Windows Switches with search, filters and favorites. All values are examples.](docs/images/launcher-switches.png)

</details>

<details>
<summary><strong>Keyboard, mouse and controllers</strong></summary>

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

**Settings → Controls → Controller check** distinguishes an available wireless output from a packet sent. Confirm the effect on the controller itself.

</details>

### Compare two runs

1. In **FPS monitor → Design the F9 panel**, enable **Frame intervals**. If you have a supported NVIDIA card, you can also add temperature and board power. Set **Graph history** to **6**, **12** or **30 seconds** for a fixed time span. Open the F9 monitor in game. Check the source beside the percentiles. A render interval measures game frames. A submission interval measures calls to present frames. The display can still show different timing.
2. After the run, open **Play → Session history**. Reports use focused samples at 85% GPU load or higher after the first minute of monitoring. Short sessions now say which condition was missing. Compare the same route with one change at a time. Look at p95 and p99, where lower values mean shorter delays among the slowest frames. Switch the timeline between load, base FPS, frame time, spacing, Reflex and VRAM. **Spacing** compares neighbouring submission intervals inside one batch; lower is steadier. Check the smallest recorded video memory margin as well.
3. Choose **Image** in the report or comparison to preview a PNG. It keeps the chart view you selected. Copy it or save it locally. Run names, paths, chat and free-form log text stay out of the image. Missing measurements stay blank.

If the report shows a smaller window than the output, the game is drawing a larger image than the window can show. Check your window mode and desktop size, especially if you play through a remote connection. The two sizes alone cannot tell you how many frames reached your display.

If a controller feels slow, try **Controls → Active controller polling → Quick**. It can cut the wait for the next reading while you play. A faster rate may use more CPU. Your frame cap stays the same.

<details>
<summary><strong>Experimental co-op</strong></summary>

Use the same game build, layer and FasterMP release on both Windows PCs. In **Play → Game settings → Co-op**, turn on **Experimental multiplayer**. The host chooses **Host**, presses **Play** and shares the full invite privately. The guest chooses **Join**, pastes the code and presses **Play**. Turn the switch off for solo play.

Causeway manages the launch. [FasterMP](https://github.com/traidy2222/FasterMP/releases/tag/p11.201) handles the server, voice and synchronization. Expect shared free roam. Mission progress stays local. A fresh invite takes priority over a previous session, and the helper restores your sixm preferences on exit. [Hosting, rejoining and troubleshooting](docs/multiplayer.md)

</details>

## Troubleshooting

| Symptom | First check |
| --- | --- |
| Mac app builds but a guest check fails | Open **Console** and record the first failing stage. Check the [prefix drive mappings](docs/macos.md#optional-wine-handoff), runtime version and D3D12 feature report. |
| Metal passes but D3D12 fails | The two paths use different drivers. Check shader model and enhanced barriers in the guest log. If D3DMetal reports no mesh tier, check [compute mesh draws and triangle weights](docs/macos.md#d3dmetal-compatibility). Native Metal ray tracing does not guarantee DXR. |
| Black screen on Windows first start | Check [shader progress in Console](docs/install.md#black-screen-on-first-start) and free space on the play drive. |
| Settings revert | Check the in-game setting. An explicit in-game choice can override a launcher switch. |
| Streamline remains at 1× | Return to focused gameplay. For result 39, check the VRAM budget in **FPS monitor**. Try turning Frame Warp off or lowering output resolution. |
| Startup crash with Windows error 1455 | Check the page file, free disk space and **PC setup**. Windows has hit its memory commit limit. |
| Missing Windows files | **Updates → Repair game files** repairs Causeway. **Settings → Add-ons → Verify game files** checks your own copy. |

[Report an issue](https://github.com/Kam471/Causeway/issues/new/choose) with the release or commit, OS, CPU, GPU, memory and steps to reproduce. Include the driver version on Windows and Wine version and profile on Mac. Review logs first. Remove personal paths, machine names, addresses and invites. Never attach game files, screenshots of gameplay or saves.

## Build and contribute

The [launcher guide](launcher/README.md) describes both Tauri entry points. The Windows launcher prepares a temporary copy of `play\bin\launch.ps1`. The Mac app starts the selected Wine executable directly and keeps its own settings under the Mac user's Library.

Public builds skip hooks and per-shader fixes that need private data. Release notes state which build is included. Read the [asset policy](docs/asset-policy.md) and [contribution guide](CONTRIBUTING.md) before sending changes.

<details>
<summary><strong>Windows build and checks</strong></summary>

Use the pinned Rust toolchain, Visual Studio MSVC tools, Windows SDK with `dxc`, Node 22.18 or later and the Tauri 2 prerequisites. From a developer shell at the repository root run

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

[Launcher tests](launcher/README.md#build) cover the backend and Windows helpers. The [release workflow](.github/workflows/release.yml) assembles the downloads.

</details>

<details>
<summary><strong>Mac build and checks</strong></summary>

Run `bash tools/macos/build.sh --test --hardware` on Apple Silicon with Chrome installed or `PW_CHROME` set. The [Mac guide](docs/macos.md#individual-commands) lists individual commands. Linux can run [portable launcher checks](launcher/README.md#checking-the-mac-launcher-on-linux) and cross-build the x64 guest. The [CI workflow](.github/workflows/ci.yml) builds both Windows and Apple Silicon.

</details>

[Port notes](docs/port-notes.md) · [Measurements](docs/performance.md) · [Release notes](docs/release-notes.md)

## Credits and license

Causeway builds on [VIctory](https://github.com/Marvisak/VIctory) by Marvisak, larp by cnf and [larpcity](https://github.com/larpcity/larp), GIMZZY, [Darner](https://git.gtahub.st/TrustNo1/Darner), [jaxe](https://git.gtahub.st/MrEikka/jaxe), [VODKA](https://github.com/skuza-oss/vodka), [DILIH](https://github.com/RicerBoy/DropItLikeItsHot), [clancy-larp](https://github.com/ka1qux/clancy-larp), [LarpRTX](https://github.com/cixxwastaken/larp-rtx), [sixm](https://github.com/traidy2222/FasterMP) and [native-settings](https://git.gtahub.st/rdtg/native-settings). Thanks also to Delusion, OceanDrive, thanos-larp, SomeRandomGame, bandaid, LarpCeption, funk-larp, larp-duelsense and everyone in [CREDITS.md](CREDITS.md). That file records each contribution and license.

[GPL-3.0-or-later](LICENSE). GIMZZY material carries [an attribution term under section 7(b)](COPYRIGHT-GIMZZY.txt). [Third-party components](THIRD-PARTY-NOTICES.txt) retain their own licenses.

This community project is independent of the game's developer and publisher, Microsoft, NVIDIA, AMD and Intel.
