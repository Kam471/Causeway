## Causeway v1.4.34

Layer v42 fixes the HDR bloom/whiteout bursts introduced by v41's light default sharpening, and the launcher gains a dedicated Support tab for support zips, logs and shareable settings codes. No title shader source changed, so existing shader caches stay valid.

### What's new

- **HDR sharpening guard (`LARP_SHARPEN_HDR_SAFE`, on by default).** v41 turned on a light 0.2 sharpening pass when no strength was set, but the NIS/CAS linear-HDR math has no local radiance ceiling: on HDR10 output bright lamps and windows could spike into white-blue bloom/whiteout bursts. Linear-HDR DLSS output is now left unsharpened by default; SDR sharpening and explicit SDR strengths are unchanged. `LARP_SHARPEN_HDR_SAFE=0` restores the old HDR sharpening pass.
- **New Support tab.** One page in the sidebar (also in Easy mode and Ctrl+K) with Export support zip, Copy support report, Copy full diagnostics and Open logs folder, plus a settings-code box.
- **Settings codes.** Copy a compact `CAUSEWAY1:` code of your switch choices and paste it on another PC's Support tab; or paste JSON / simple `LARP_NAME="value"` lines. It replaces switch overrides only; saves and settings.ini are untouched, and Undo last change restores the previous choices.
- **Optional runtimes fix.** The PC setup → Optional runtimes button now opens Settings and scrolls straight to the Game files and add-ons list instead of the top of the page.
- **Carries forward v1.4.33 through v1.4.30**: live state reuse, compact pending pipeline records, DirectStorage close release, low-RAM worker pacing, watchdog feeding, fault offsets, automatic launcher/layer updates with the Yes/No rebuild prompt, compact shader dock, per-user installer and crash recovery.

### Downloads

Run the setup (recommended): it installs Causeway for your Windows user with no administrator prompt, and carries the play scripts, compiled shader replacements and layer. Pick a new empty play folder and your game folder on first start; later updates refresh the layer without touching saves, settings, cache or `launcher.json`. The setup is not code-signed: Windows SmartScreen may ask for More info > Run anyway.

The zip is still offered for people who prefer no installer: unzip anywhere, run `play\configure.cmd` once to name your game folder, then start `Causeway.cmd`. Full steps: [docs/install.md](https://github.com/Kam471/Causeway/blob/main/docs/install.md).

No game files are included in either download: you need your own copy of the title's Xbox Series build 1.0.2.1. DLSS, Streamline and SDL3 files are not bundled either (see the install guide).

Check the setup and zip against `SHA256SUMS` / the `.sha256` files. Source for this build: `SOURCE.txt` in the zip. Who made what: [CREDITS.md](https://github.com/Kam471/Causeway/blob/main/CREDITS.md).
