# Installing Causeway

You need Windows 10 or 11 x64, a Direct3D 12 graphics card and your own Xbox Series game build **1.0.2.1**. Check that your game folder contains `game_scarlett_master.exe`. Keep that folder separate from your Causeway files.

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
2. Start Causeway. Choose a writable **play folder** with several GB free. Choose an empty folder for a new installation, or the top folder of an existing portable installation to keep that setup.
3. Select your **game folder**. Causeway remembers its location. The game stays where it is.
4. Follow the welcome tour. Existing players see the V2 highlights once. New players can check their PC, review individual recommendations and choose add-ons. **Skip** leaves those choices alone. **Settings → Appearance** lets you replay the highlights or run setup again.
5. Press **Play**. Shader preparation can take several minutes on the first start. Open **Console** to see progress.

Opening **PC setup** and reading the checks changes nothing. Some optional Windows fixes ask for administrator permission when you choose to apply them.

## Automatic updates

With automatic launcher updates on, Causeway checks GitHub shortly after startup and about every six hours while idle. It downloads a release ZIP in the background and verifies it against a fresh `SHA256SUMS`. Play stays available. If you play or prepare shaders first, Causeway waits for an idle moment to check again.

Quit normally using the close button or **Quit** in the tray. If the download is ready, Causeway checks the file again and installs the verified launcher and bundled files. Your next launch opens the new version. There is no setup window, administrator prompt or automatic restart. If the installation folder is read-only, your shortcut opens the updated per-user copy. Only the copy that checked for the update is updated.

- If the game or shader preparation is still active when you quit, the update waits for another session. A completed download can be reused after its checksum is checked against the current release.
- Open **Updates** to see progress, install immediately with **Update now**, or turn automatic updates off. Switching off automatic launcher updates, changing channels or choosing **Stay offline** cancels an automatic install queued for exit. **Restart immediately** is available in advanced options. Setup-only releases and switching back to an earlier version require manual action.
- The **Automatic layer updates** switch controls the game layer separately. A standard play folder can receive the layer and scripts without changing your saves or settings. Causeway asks before replacing a build that needs prepared pipelines rebuilt. Custom launch scripts keep their own layer. When a recognized v47–v52 build supports a new control missing from the script, Causeway writes the choice to the generated run copy. Rolling back below that control’s version suspends the extra line and keeps your choice. Existing script lines stay in charge of their own defaults.

If you are upgrading from an older version, that version’s update and restart behavior still applies for the first upgrade.

## The zip (no installer)

1. Extract the release ZIP to a writable folder. Keep `launcher` and `play` together.
2. Run `play\configure.cmd` once and paste the path to the folder containing `game_scarlett_master.exe`.
3. Open `Causeway.cmd`. If the launcher asks for its play folder, pick the parent of `play`.

A writable portable folder updates in place. With a read-only copy, check which shortcut or executable you opened. A per-user update cannot change an executable on read-only media.

## Folder layout

```
<play folder>\
  launcher.json                your launcher settings
  play\
    configure.cmd              names your game folder (writes play\game-dir.txt)
    series-x.cmd, series-s.cmd start the game without the launcher
    options.ini                frame-rate cap and stream budget
    bin\launch.ps1             the daily script and its switch defaults
    bin\larp.exe               the layer
    data\                      saves and settings
    logs\                      play.log and friends
    cache\                     the shader cache
  backups\                     save backups taken before each start
```

## Optional files

Open **Settings → Game files and add-ons**. Causeway checks managed downloads against pinned hashes. Each component comes from its maker under its own license.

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
| The game folder is missing | Select the folder containing the executable itself, one level below any enclosing archive folder. |
| The first start takes a long time | Look for shader progress in **Console**. Allow time for a cold cache to fill. |
| The launcher updated but the layer did not | Review **Automatic layer updates**, your selected play folder and any pending shader rebuild prompt. Custom scripts keep their original layer. |
| A profile looks wrong | Try **Undo last change**. Check for choices made in the game's settings that override launcher defaults. |
| A patch or add-on failed | Close the game and check free space. Retry the download from **Updates** or **Game files and add-ons**. Keep your backups. |
| A launch failed | Read the crash explanation in Causeway or open `play\logs\play.log`. Preview your report in **Support** and remove personal information before sharing it. |

Include the Causeway and layer versions, Windows version, graphics card, driver and the last action you took when [reporting a problem](https://github.com/Kam471/Causeway/issues/new/choose).
