## Causeway v1.4.28

Layer v36 brings a lightly sharpened default picture for upscaling, accurate HDR10/scRGB capture readback, cleaner world-map drag release, and safer root/pager handling. No title shader source changed, so existing shader caches stay valid.

### What's new

- **Light sharpen by default.** When no sharpening strength is configured, the upscaled picture is sharpened at 0.2. Explicit settings-file or switch values stay untouched, and Off remains a choice; the in-game menu text follows the switch.
- **HDR10 and scRGB captures.** Screenshots and photos now decode PQ and half-float scRGB correctly and tone-map to sRGB instead of the old rough 10-bit reading. Standard 8-bit captures are unchanged.
- **World-map drag release fixed.** Letting go of a map drag outside the window now stops panning immediately instead of continuing until a later input poll.
- **Safer root binds.** Root constant-buffer reads reject zero or misaligned addresses, view failures stop the draw instead of uploading stale data, and missing heap stride metadata drops the draw.
- **Pager epochs.** Release notifications count once per waiter, and missing Frame Warp runtime messages are shorter.
- Also carries forward v1.4.27: local-time displays across the launcher, bundled compiled shader replacements in both setup and zip, and the translated-shader fallback if the folder is missing.

### Downloads

The recommended setup includes the launcher, play scripts, compiled shader replacements, and layer. Pick a new empty play folder and your game folder on first start; later updates refresh the layer without touching saves, settings, cache, or `launcher.json`. The portable zip is still available for anyone who prefers no installer.

---

Run the setup (recommended): it installs the launcher and carries the play scripts and layer. Pick a new empty play folder and your game folder on first start; the game files are laid into the play folder, and later launcher updates refresh the layer without touching saves, settings, cache or launcher.json. No separate zip is needed. The setup is not code-signed: Windows SmartScreen may ask for More info > Run anyway.

The zip is still offered for people who prefer no installer: unzip anywhere, run `play\configure.cmd` once to name your game folder, then start `Causeway.cmd`. Full steps: [docs/install.md](https://github.com/Kam471/Causeway/blob/main/docs/install.md).

No game files are included in either download: you need your own copy of the title's Xbox Series build 1.0.2.1. DLSS, Streamline and SDL3 files are not bundled either (see the install guide).

Check the setup and zip against `SHA256SUMS` / the `.sha256` files. Source for this build: `SOURCE.txt` in the zip. Who made what: [CREDITS.md](https://github.com/Kam471/Causeway/blob/main/CREDITS.md).
