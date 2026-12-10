# Installing Causeway

You need your own copy of the title's Xbox Series build, version 1.0.2.1 (the folder that holds
`game_scarlett_master.exe`). Nothing from the game comes with Causeway.

## Folder layout

```
Causeway\
  Causeway.cmd                 opens the launcher
  launcher\causeway.exe        the launcher
  play\
    configure.cmd              names your game folder (writes play\game-dir.txt)
    series-x.cmd, series-s.cmd start the game without the launcher
    options.ini                frame-rate cap and stream budget
    bin\launch.ps1             the switches (the launcher shows them; edit by hand if you like)
    bin\larp.exe               the layer
  game\                        optional: put the game here, or anywhere else
```

The launcher and the game keep everything inside this folder: the shader cache in `play\cache`,
saves and settings in `play\data`, logs in `play\logs`, save backups in `backups`.

## First start

1. Unzip anywhere with a few GB free (the shader cache grows to a few GB).
2. Run `play\configure.cmd` and paste the folder that holds `game_scarlett_master.exe`.
3. Start `Causeway.cmd`. If you moved `causeway.exe` out of its folder, the launcher asks for the
   Causeway folder on its first start.
4. Press play. The first start builds every shader before the first frame: this takes a while,
   once per version.

## Optional files

These are not in the zip; each comes from its maker under its own licence. Put them in `play\bin`:

- **DLSS**: NVIDIA's `nvngx_dlss.dll` (and `nvngx_dlssg.dll` for frame generation) in `play\bin\dlss`.
- **Streamline frame generation**: NVIDIA Streamline's runtime files in `play\bin\streamline`.
  Without it, frame generation uses the layer's own NGX path.
- **DualSense**: `SDL3.dll` (zlib licence) beside `larp.exe`.
- **FSR**: AMD FidelityFX runtime in `play\bin\fsr`.

## About the download

A release built without the title data has the hooks and shader fixes that need it turned off;
the release notes say which kind each zip is. Builds you make yourself with `LARP_TITLE_DATA`
have everything.

## Problems

Open the launcher's console page for the log, or `play\logs\play.log`. When asking for help, say
your GPU, driver, Windows version and the release, and attach the log. Check it first for your
Windows user name.
