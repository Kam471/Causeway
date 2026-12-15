## Causeway v1.4.32

Layer v40 improves stability on smaller-memory PCs and during long stalls: bulk pipeline workers pause sooner on 16 GiB or less hosts, the title watchdog keeps getting fed while a stall is still being worked on, and DirectStorage zlib errors now say whether output overflowed or the stream was incomplete. No title shader source changed, so existing shader caches stay valid.

### What's new

- **Low-RAM pipeline pacing.** On PCs with 16 GiB RAM or less, extra bulk pipeline workers now pause at lower memory thresholds (commit 4/6 GiB to 2/3 GiB, free RAM 2/3 GiB to 1/1.5 GiB). Larger PCs keep the old thresholds. `LARP_BULK_16G=0` restores the old values.
- **Watchdog feeding during no-frame stalls.** The title watchdog is fed during long stretches where no frame begins (after four unchanged frame ticks), covering the empty-queue stall case where the watchdog previously ended the run at about 30 seconds. The stall is still logged. `LARP_WATCHDOG_FEED_IDLE=0` restores the old feed condition.
- **Clearer DirectStorage zlib diagnostics.** Failed zlib reads now distinguish an output buffer overflow from an incomplete or truncated stream by probing one byte past a full destination. Results and written bytes are unchanged; `LARP_ZLIB_OVERFLOW_PROVE=0` restores the single message.
- **Carries forward v1.4.31 and v1.4.30.** Ray tracing free-range skips, frame-generation shutdown cleanup, access-violation fault offsets, automatic launcher and layer updates with the Yes / No pipeline-rebuild prompt, the compact shader dock, per-user installer, crash recovery, and non-ASCII folder paths.

### Downloads

Run the setup (recommended): it installs Causeway for your Windows user with no administrator prompt, and carries the play scripts, compiled shader replacements and layer. Pick a new empty play folder and your game folder on first start; later updates refresh the layer without touching saves, settings, cache or `launcher.json`. The setup is not code-signed: Windows SmartScreen may ask for More info > Run anyway.

The zip is still offered for people who prefer no installer: unzip anywhere, run `play\configure.cmd` once to name your game folder, then start `Causeway.cmd`. Full steps: [docs/install.md](https://github.com/Kam471/Causeway/blob/main/docs/install.md).

No game files are included in either download: you need your own copy of the title's Xbox Series build 1.0.2.1. DLSS, Streamline and SDL3 files are not bundled either (see the install guide).

Check the setup and zip against `SHA256SUMS` / the `.sha256` files. Source for this build: `SOURCE.txt` in the zip. Who made what: [CREDITS.md](https://github.com/Kam471/Causeway/blob/main/CREDITS.md).
