# Installing Causeway

You need your own copy of the title's Xbox Series build, version 1.0.2.1 (the folder that holds
`game_scarlett_master.exe`). Nothing from the game comes with Causeway.

## The installer (recommended)

1. Download `Causeway_<version>_x64-setup.exe` from the newest
   [release](https://github.com/Kam471/Causeway/releases/latest).
2. Run it. It installs the launcher for your Windows user under `%LOCALAPPDATA%\Causeway`
   with no administrator prompt, and adds a Start menu shortcut. The installer includes the
   play scripts and the layer: no separate zip is needed. On first use the launcher copies
   them into your play folder, refreshing them when a newer build arrives and never
   overwriting saves, settings or `launcher.json`. The installer is not code-signed, so
   Windows SmartScreen may say the publisher is unknown: choose *More info*, then *Run
   anyway*. You can check the file against the release's `SHA256SUMS` first. Existing
   per-machine installs under `C:\Program Files\Causeway` hand off to a per-user copy on
   their first automatic update.
3. Open Causeway from the Start menu. The intro asks for:
   - a **play folder**: a new empty folder is fine (the game files are copied in), or the
     folder from an existing zip install. The game build, saves, logs and the shader cache
     go here, so pick a drive with a few GB free;
   - your **game folder**: the one that holds `game_scarlett_master.exe`.
4. Press play. The first start builds every shader before the first frame: this takes a while,
   once per version.

The launcher checks this repository's releases on every launch and updates itself and the game
layer automatically, verifying each download against `SHA256SUMS`. Launcher updates install
without an administrator prompt and restart Causeway. A layer update installs only when no
prepared pipelines need rebuilding; when they do, Causeway asks with a Yes / No pop-up before
updating and rebuilding them. Both automatic updates have switches in Updates & news and
Settings > About to return to manual Download and Restart. Your play folder, saves and settings
are kept across updates: the layer, scripts and compiled shader replacements are refreshed and
the rest is yours.

## The zip (no installer)

Each release also has the game build as a zip (still offered), for people who would rather not install anything.

1. Unzip anywhere with a few GB free.
2. Run `play\configure.cmd` and paste the folder that holds `game_scarlett_master.exe`.
3. Start `Causeway.cmd`. If you moved `causeway.exe` out of its folder, the launcher asks for the
   Causeway folder on its first start.

The zip launcher also updates itself when its folder is writable; if you keep it in a read-only folder, download the next release and unzip it over the old one.

## Folder layout

```
<play folder>\
  launcher.json                your launcher settings
  play\
    configure.cmd              names your game folder (writes play\game-dir.txt)
    series-x.cmd, series-s.cmd start the game without the launcher
    options.ini                frame-rate cap and stream budget
    bin\launch.ps1             the switches (the launcher shows them; edit by hand if you like)
    bin\larp.exe               the layer
    data\                      saves and settings
    logs\                      play.log and friends
    cache\                     the shader cache
  backups\                     save backups taken before each start
```

## Optional files

These are not bundled; each comes from its maker under its own licence. The launcher's Add-ons page installs the pinned versions with one click and checks their SHA-256, so you do not have to visit SDK pages:

- **Streamline + DLSS**: one Add-ons entry installs NVIDIA Streamline 2.14.16 and the matching `nvngx_dlss`, `nvngx_dlssd` and `nvngx_dlssg` DLLs into `play\bin\streamline`. The launcher points DLSS at that folder when `play\bin\dlss` has none. Without it, frame generation uses the layer's own NGX path.
- **Reflex 2 Frame Warp runtime**: the optional `nvngx_latewarp.dll`, in the same Add-ons page.
- **DualSense**: the Add-ons page installs `SDL3.dll` (zlib licence) into `play\bin`.
- **FSR**: AMD FidelityFX runtime in `play\bin\fsr`; bring AMD's own files if the Add-ons page does not list it.
- Manual installs still work: put the files in the same folders.

## About the download

A release built without the title data has the hooks and shader fixes that need it turned off;
the release notes say which kind each one is. Builds you make yourself with `LARP_TITLE_DATA`
have everything.

## Problems

Open the launcher's console page for the log, or `play\logs\play.log`. When asking for help, say
your GPU, driver, Windows version and the release, and attach the log. Check it first for your
Windows user name.

| It says | Try |
|---|---|
| Windows protected your PC | *More info*, then *Run anyway* (the installer is not code-signed) |
| The first start sits on a black screen | It is building shaders; the console page shows progress. Once per version |
| Stutters in the first minutes | Shaders still warming; it settles. The PC setup page checks the NVIDIA shader heap |
| Game folder not found | Point the launcher at the folder that holds `game_scarlett_master.exe` itself |
| Crashes on start | The launcher's crash help names the exit code and the usual fix |
