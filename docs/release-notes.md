## Causeway v1.4.29

Layer v37 lightens memory churn and background overhead, and the launcher adds a one-click full diagnostics copy for easier troubleshooting. No title shader source changed, so existing shader caches stay valid.

### What's new

- **Copy full diagnostics (new).** In the Console toolbar, the Ask for help row in Settings/PC setup, or Ctrl+K → **Copy full diagnostics**, one click copies a single redacted text containing the support report plus the entire selected run log. Paste it in chat to troubleshoot without hunting through files; user paths, nicknames, friend codes and invite codes are scrubbed.
- **Descriptor heap snapshots and stale RT tables are released.** Per-thread descriptor heap snapshots are reused under a generation instead of leaking a list per heap change, and obsolete ray tracing tables are retired between builds.
- **Less bookkeeping churn.** Empty ended staging sets return immediately, whole-page streamed-geometry releases avoid scanning every piece, and creation records already found on disk skip their second copy.
- **Lighter audio and input paths.** Reverb/FFT convolution uses an AVX2+FMA split-FFT path with scalar fallback, large safecopy reads can use AVX2 non-temporal stores when AVX2 copies are enabled, and keyboard polling skips per-key scans while the PC is idle.
- **Opt-in submit fast paths.** `LARP_SUBMIT_FAST=1` batches waiting-slot drains, pools small lists in order and skips step-less deferred work; it stays off by default.

### Downloads

The recommended setup includes the launcher, play scripts, compiled shader replacements, and layer. Pick a new empty play folder and your game folder on first start; later updates refresh the layer without touching saves, settings, cache, or `launcher.json`. The portable zip is still available for anyone who prefers no installer.

---

Run the setup (recommended): it installs the launcher and carries the play scripts and layer. Pick a new empty play folder and your game folder on first start; the game files are laid into the play folder, and later launcher updates refresh the layer without touching saves, settings, cache or launcher.json. No separate zip is needed. The setup is not code-signed: Windows SmartScreen may ask for More info > Run anyway.

The zip is still offered for people who prefer no installer: unzip anywhere, run `play\configure.cmd` once to name your game folder, then start `Causeway.cmd`. Full steps: [docs/install.md](https://github.com/Kam471/Causeway/blob/main/docs/install.md).

No game files are included in either download: you need your own copy of the title's Xbox Series build 1.0.2.1. DLSS, Streamline and SDL3 files are not bundled either (see the install guide).

Check the setup and zip against `SHA256SUMS` / the `.sha256` files. Source for this build: `SOURCE.txt` in the zip. Who made what: [CREDITS.md](https://github.com/Kam471/Causeway/blob/main/CREDITS.md).
