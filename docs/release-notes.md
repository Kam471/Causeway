<!-- Update the What's new section below before tagging a release. The release workflow
     prepends this file to the GitHub release notes and appends the title-data kind line. -->

## Causeway v1.4.26

Layer v34 focused on ray tracing reliability, 4K Frame Warp polish, cleaner audio memory reuse, and safer Reflex reporting. No title shader source changed, so existing shader caches stay valid.

### What's new

- **Ray tracing updates are now checked in the right order.** Updates re-check their sources before recording, catch batch refusals in order, and reacquire fallback spans, so updated objects no longer show stale geometry or lose updates.
- **4K Frame Warp keeps the interface crisp.** On 4K displays the UI renders on its own plane with a dedicated memory budget, and single-plane frames skip warping instead of stretching.
- **Memory from abandoned recordings is released.** Cancelled or abandoned draw recordings now drop their pinned card-copy notes promptly instead of holding them until a reset.
- **Audio buffers are reused.** Deactivated APU streams go into bounded per-channel buckets and XMA decoder buffers use a lazy, bounded pool, reducing allocation churn and stutter in busy scenes.
- **Reflex reporting is serialized safely.** Streamline Reflex state, sleep, options and marker calls take turns instead of colliding with frame generation, and a missing optional Reflex state call no longer disables Streamline features. An optional per-stage latency line is available with `LARP_LATENCY_REPORT=1`.
- **Updates page changelog** now includes layer v34 in plain English.

### Downloads

The recommended setup includes the launcher, play scripts, and layer. Pick a new empty play folder and your game folder on first start; later updates refresh the layer without touching saves, settings, cache, or `launcher.json`. The portable zip is still available for anyone who prefers no installer.

---

Run the setup (recommended): it installs the launcher and carries the play scripts and layer. Pick a new empty play folder and your game folder on first start; the game files are laid into the play folder, and later launcher updates refresh the layer without touching saves, settings, cache or launcher.json. No separate zip is needed. The setup is not code-signed: Windows SmartScreen may ask for More info > Run anyway.

The zip is still offered for people who prefer no installer: unzip anywhere, run `play\configure.cmd` once to name your game folder, then start `Causeway.cmd`. Full steps: [docs/install.md](https://github.com/Kam471/Causeway/blob/main/docs/install.md).

No game files are included in either download: you need your own copy of the title's Xbox Series build 1.0.2.1. DLSS, Streamline and SDL3 files are not bundled either (see the install guide).

Check the setup and zip against `SHA256SUMS` / the `.sha256` files. Source for this build: `SOURCE.txt` in the zip. Who made what: [CREDITS.md](https://github.com/Kam471/Causeway/blob/main/CREDITS.md).
