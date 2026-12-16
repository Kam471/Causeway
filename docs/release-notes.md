## Causeway v1.4.36

Layer v44 corrects three edge cases in v43's new guards (DualSense motor stops, stale zero-budget pressure figures and readback resend accounting). No title shader source changed, so existing shader caches stay valid.

### What's changed

- **DualSense motor stops (`LARP_DS_HAPTICS_FLAGS`, on by default).** Normal reports that change running motors back to zero now send the stop flag (`0x03`) again, in both the native rumble sink and the pad reader. Trigger and light-bar reports with motors already still continue to send `0x00`, so USB audio haptics stay on when idle; `LARP_DS_HAPTICS_FLAGS=0` restores `0x03` on every report.
- **Zero-budget pressure cache (`LARP_CARDMEM_ZERO_BUDGET`, on by default).** When a zero DXGI budget is treated as no figures, the cached pressure pair clears to 0 MB use and 0 MB budget instead of leaving older figures behind for heap decisions and diagnostics; the account line reports no figures. The wide `u128` sum applies only with the guard on; `LARP_CARDMEM_ZERO_BUDGET=0` restores the old arithmetic and readings exactly.
- **Readback resend counters (`LARP_READBACK_UPLOAD_SNAPSHOT`, on by default).** A close with a pending resend now counts `UPLOAD_RESENT` on its own, and when the same close also finds a differing CPU write it still counts the write and the no-copy case.
- **Carries forward v1.4.35 and v1.4.34**: clear crash cause for title unhandled exceptions and copy-slab warnings, zero-budget guard, readback upload snapshots, DualSense audio-haptics flags, HDR sharpening guard (layer v42), Support tab with settings codes and automatic launcher/layer updates.

### Downloads

Run the setup (recommended): it installs Causeway for your Windows user with no administrator prompt, and carries the play scripts, compiled shader replacements and layer. Pick a new empty play folder and your game folder on first start; later updates refresh the layer without touching saves, settings, cache or `launcher.json`. The setup is not code-signed: Windows SmartScreen may ask for More info > Run anyway.

The zip is still offered for people who prefer no installer: unzip anywhere, run `play\configure.cmd` once to name your game folder, then start `Causeway.cmd`. Full steps: [docs/install.md](https://github.com/Kam471/Causeway/blob/main/docs/install.md).

No game files are included in either download: you need your own copy of the title's Xbox Series build 1.0.2.1. DLSS, Streamline and SDL3 files are not bundled either (see the install guide).

Check the setup and zip against `SHA256SUMS` / the `.sha256` files. Source for this build: `SOURCE.txt` in the zip. Who made what: [CREDITS.md](https://github.com/Kam471/Causeway/blob/main/CREDITS.md).
