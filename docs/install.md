# Installing Causeway on Windows

For Apple Silicon, follow the [macOS developer preview guide](https://github.com/Kam471/Causeway/blob/codex/first-run-and-macos/docs/macos.md). The downloads below are for Windows.

You need Windows 10 or 11 x64, an x86-64-v3 CPU (including AVX2 and FMA), a Direct3D 12 graphics card and your own Xbox Series game build **1.0.2.1**.

[Installer](#the-installer-recommended) · [Portable ZIP](#the-zip-no-installer) · [Black screen on first start](#black-screen-on-first-start) · [Quick start in other languages](quick-start.md)

Keep the two folders separate.

| Folder in the launcher | What to select |
| --- | --- |
| **Causeway folder** | An empty, writable folder with several GB free. For an existing installation, select the parent folder of `play`. |
| **Game folder** | The folder containing both `MicrosoftGame.Config` (checked by the launcher) and `game_scarlett_master.exe` (needed by the launch script). Leave the game there. |

| If you want… | Download from [Releases](https://github.com/Kam471/Causeway/releases/latest) |
| --- | --- |
| A Start menu shortcut and a per-user installation | `Causeway_<version>_x64-setup.exe` |
| A folder you can move yourself | `Causeway-v<version>.zip` |
| To check either download | `SHA256SUMS` or the corresponding `.sha256` file |

The installer and portable ZIP both include Causeway's launcher, compatibility layer, scripts and compiled shader replacements. The GitHub **Source code** archives are for developers.

## Verify your download

The installer is unsigned. If Windows shows an unknown publisher warning, confirm that the file came from the release you intended to download. In the download folder, run PowerShell with the actual file name.

```powershell
Get-FileHash -LiteralPath '.\Causeway_2.2.0_x64-setup.exe' -Algorithm SHA256
```

Match all 64 characters against the **same filename** in that release's `SHA256SUMS`. A mismatch means you should discard the download. The checksum detects mismatched or damaged files. It does not establish a publisher's identity.

## The installer (recommended)

1. Run setup. It installs under `%LOCALAPPDATA%\Causeway` for the current Windows user. Normal setup does not need administrator rights.
2. Open **Causeway** from Start. If it finds an existing installation, skip to step 4.
3. On **Where is Causeway?**, pick the **Causeway folder** first, then the **Game folder**. Select **Use these folders**. Causeway saves the game path in `play\game-dir.txt` and restarts.
4. Follow the welcome tour. Existing players see the V2 highlights once. New players can check their PC, review individual recommendations and choose add-ons. **Skip** leaves those choices alone. **Settings → Appearance** lets you replay the highlights or run setup again.
5. Press **Play**. Shader preparation can take several minutes on the first start. [If the game window stays black, check the live log](#black-screen-on-first-start).

Opening **PC setup** and reading the checks changes nothing. Some optional Windows fixes ask for administrator permission when you choose to apply them.

## The zip (no installer)

1. Extract the entire release ZIP to a writable location. Open the extracted folder containing `Causeway.cmd`, `launcher` and `play`. Keep them together.
2. Run `play\configure.cmd` once. Paste the path to the **Game folder** and press Enter. This writes `play\game-dir.txt`. Run it again if you move the game.
3. Open `Causeway.cmd`. If asked for the **Causeway folder**, choose the folder containing `Causeway.cmd`. Review the settings and press **Play**.

A writable portable folder updates in place. With a read-only copy, check which shortcut or executable you opened. A per-user update cannot change an executable on read-only media.

If you're reading `README.md` in a ZIP without the linked guides, open the link in `SOURCE.txt` and select `docs`. That takes you to the guides for your release.

## Black screen on first start

- **Before the game opens**, watch **Preparing shaders** in the launcher. Its log is `play\logs\precompile.log`. Later starts reuse compatible shaders.
- **If the game window is black**, bring Causeway back from the taskbar or choose **show** from its tray icon by the clock. Under **More**, open **Console**. Select **Live · follows the game**, clear the search box and choose **All**. Turn on **Follow** to see new lines. If shader or pipeline counts are advancing, let them finish.
- **If progress stops or the game exits**, check free space on the drive containing `play` and look for the first error in **Console**. After exit, **Logs** opens the folder containing `play.log`. Check it before launching again. See [Problems](#problems) for what to include in a report.

## Automatic updates

With automatic launcher updates on, Causeway checks GitHub shortly after startup and about every six hours while idle. It downloads a release ZIP in the background and verifies it against a fresh `SHA256SUMS`. Play stays available. If you play or prepare shaders first, Causeway waits for an idle moment to check again.

Quit normally using the close button or **Quit** in the tray. If the download is ready, Causeway checks the file again and installs the verified launcher and bundled files. Your next launch opens the new version. There is no setup window, administrator prompt or automatic restart. If the installation folder is read-only, your shortcut opens the updated per-user copy. Only the copy that checked for the update is updated.

- If the game or shader preparation is still active when you quit, the update waits for another session. A completed download can be reused after its checksum is checked against the current release.
- Open **Updates** to see progress, install immediately with **Update now**, or turn automatic updates off. Switching off automatic launcher updates, changing channels or choosing **Stay offline** cancels an automatic install queued for exit. **Restart immediately** is available in advanced options. Setup-only releases and switching back to an earlier version require manual action.
- The **Automatic layer updates** switch controls the game layer separately. A standard play folder can receive the layer and scripts without changing your saves or settings. Causeway asks before replacing a build that needs prepared pipelines rebuilt. Custom launch scripts keep their own layer. When a recognized v47–v52 build supports a new control missing from the script, Causeway writes the choice to the generated run copy. Rolling back below that control’s version suspends the extra line and keeps your choice. Existing script lines stay in charge of their own defaults.

If you are upgrading from an older version, that version’s update and restart behavior still applies for the first upgrade.

## Folder layout

```text
<Causeway folder>\
  launcher\launcher.json       your launcher settings
  play\
    configure.cmd              sets the game folder for the portable ZIP
    game-dir.txt               path to your game folder
    series-x.cmd, series-s.cmd start the game without the launcher
    options.ini                frame-rate cap and stream budget
    bin\launch.ps1             the daily script and its switch defaults
    bin\larp.exe               the layer
    data\                      saves and settings
    logs\                      play.log and precompile.log
    cache\                     shader and pipeline caches
  backups\causeway-saves\      save backups made by the launcher
```

## Optional files

Open **Settings → Add-ons** and look for **Game files and add-ons**. Causeway checks managed downloads against pinned hashes. Each component comes from its maker under its own license.

| Add-on | What it provides |
| --- | --- |
| NVIDIA Streamline 2.14.16 | DLSS Super Resolution, Ray Reconstruction, frame generation and Reflex. The bundle lives in `play\bin\streamline`. |
| NVIDIA Reflex 2 Frame Warp runtime | Optional `nvngx_latewarp.dll` for supported paths. |
| SDL3 3.4.22 | DualSense support through `play\bin\SDL3.dll`. |
| Microsoft Visual C++ runtime | The x64 runtime libraries for Windows. |
| [VISE 0.9.1](https://github.com/letilav0/VISE/releases/tag/v0.9.1) and NativeSettings 0.2.1 | Enable or disable individual plugins and script packages. The managed install leaves the controller proxy out and keeps your settings. F10 works independently of VISE. |
| [VI-Ultrawide 0.1.11](https://github.com/outcome/VI-Ultrawide/releases/tag/v0.1.11) | Start once to create `uw-options.ini`, then select **Adjust** to edit safe zone limits, camera, HUD size or artwork. **Undo last save** restores the previous file while the launcher stays open. Disabling keeps the file. An unrelated `dxgi.dll` stays in place. |
| [VarIable Weather Everywhere 0.2.2](https://github.com/Adstar123/VarIable-Weather-Everywhere/releases/tag/v0.2.2) | Weather variations for solo play. Turn this off for co-op. |
| [FasterMP p11.201](multiplayer.md) | The sixm client and a server for hosting. Read the co-op guide before inviting a friend. |

For troubleshooting, the menu beside **Play** offers a single solo start without VISE, native mods or Variable Weather. It keeps your graphics choices and installed files. External graphics proxies may still load. Check **PC setup** for a list.

Manual installations can use `play\bin\dlss` for DLSS or `play\bin\fsr` for AMD FidelityFX. Check [the switch reference](switches.md) before mixing providers.

## About the download

Read the build line at the end of the release notes. In builds made without title data, the layer skips the hooks and shader fixes that depend on that data. The launcher and its controls are still available. See the [asset policy](asset-policy.md) for details.

## Problems

| What happened | What to check |
| --- | --- |
| The launcher rejects the game folder | Check that `MicrosoftGame.Config` and `game_scarlett_master.exe` are together in the folder you picked. Use **Settings → Add-ons → Verify game files** to check the game once setup is complete. |
| Black screen or a slow first start | [Check shader progress and the live log](#black-screen-on-first-start). |
| A friend cannot join | [Check the invite, builds and host status](multiplayer.md#if-a-friend-cannot-get-in). |
| The launcher updated but the layer did not | Review **Automatic layer updates**, your selected play folder and any pending shader rebuild prompt. Custom scripts keep their original layer. |
| A profile looks wrong | Try **Undo last change**. Check for choices made in the game's settings that override launcher defaults. |
| A patch or add-on failed | Close the game and check free space. Retry the download from **Updates** or **Settings → Add-ons**. Keep your backups. |
| A launch failed | Read the crash explanation in Causeway or open `play\logs\play.log`. Preview your report in **Support**. Remove personal paths, names, addresses and invites before sharing logs. Never attach game files or saves. |

Include the Causeway and layer versions, Windows version, graphics card, driver and the last action you took when [reporting a problem](https://github.com/Kam471/Causeway/issues/new/choose).
