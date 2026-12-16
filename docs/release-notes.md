## Causeway v1.4.35

Layer v43 hardens three edge cases from upstream (VODKA, funk-larp and DropItLikeItsHot) and the launcher now names a title-side unhandled exception as the crash cause instead of misreading an earlier copy-slab warning. No title shader source changed, so existing shader caches stay valid.

### What's new

- **Zero VRAM budget guard (`LARP_CARDMEM_ZERO_BUDGET`, on by default).** A driver or Wine reporting a 0 MB DXGI budget used to make the memory target 0, so the layer always read as over budget: heaps refused to grow (texture pop-in) and tight-memory checks could latch. Zero-budget figures now count as no figures for pressure, room and growth. `LARP_CARDMEM_ZERO_BUDGET=0` restores the old arithmetic.
- **Consistent readback uploads (`LARP_READBACK_UPLOAD_SNAPSHOT`, on by default).** Readback uploads now read title memory and publish their hash as one snapshot under the seqlock, retrying if a CPU write lands meanwhile, and resending at the next close if still unsettled. `LARP_READBACK_UPLOAD_SNAPSHOT=0` restores the old single read.
- **DualSense audio haptics flags (`LARP_DS_HAPTICS_FLAGS`, on by default).** Rumble-emulation and audio-haptics-off flags are set only while a motor runs or on release, so quiet trigger and light-bar reports keep USB audio haptics on. `LARP_DS_HAPTICS_FLAGS=0` restores the old flag on every report.
- **Clearer crash summaries.** A copy-slab "(must be zero; said once)" warning is no longer treated as a panic; an unhandled Windows exception inside the title is reported as its own cause with safe-start advice.
- **Carries forward v1.4.34**: HDR sharpening guard (layer v42), Support tab with settings codes, Optional runtimes add-ons jump, and automatic launcher/layer updates.

### Downloads

Run the setup (recommended): it installs Causeway for your Windows user with no administrator prompt, and carries the play scripts, compiled shader replacements and layer. Pick a new empty play folder and your game folder on first start; later updates refresh the layer without touching saves, settings, cache or `launcher.json`. The setup is not code-signed: Windows SmartScreen may ask for More info > Run anyway.

The zip is still offered for people who prefer no installer: unzip anywhere, run `play\configure.cmd` once to name your game folder, then start `Causeway.cmd`. Full steps: [docs/install.md](https://github.com/Kam471/Causeway/blob/main/docs/install.md).

No game files are included in either download: you need your own copy of the title's Xbox Series build 1.0.2.1. DLSS, Streamline and SDL3 files are not bundled either (see the install guide).

Check the setup and zip against `SHA256SUMS` / the `.sha256` files. Source for this build: `SOURCE.txt` in the zip. Who made what: [CREDITS.md](https://github.com/Kam471/Causeway/blob/main/CREDITS.md).
