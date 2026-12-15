## Causeway v1.4.33

Layer v41 trims pipeline-setup memory and work: live pipeline creation shares identical graphics states, pending pipeline records stay compact until a result is kept, and DirectStorage releases queued decoded blocks when a file closes. No title shader source changed, so existing shader caches stay valid.

### What's new

- **Reused live graphics states.** Creating pipelines live now keeps the eight most recent identical graphics states per thread and shares them instead of rebuilding duplicates; recorded streams, shader selection, keys and disk formats are unchanged. `LARP_LIVE_STATE_REUSE=0` restores a fresh state per live pipeline.
- **Compact pending pipeline records.** Pending pipeline entries no longer reserve space for a full built pipeline while waiting; the built pipeline is allocated only when a successful result is kept. Skipped startup jobs use far less memory. `LARP_PENDING_PIPELINE_BOX=0` restores the old publication behavior.
- **DirectStorage blocks released on file close.** Closing a DirectStorage file now frees decoded blocks still waiting in its writer queue (up to 256 MiB); persisted data and open files are untouched, and another open of the same archive keeps its own blocks. `LARP_DSTORAGE_CLOSE_RELEASE=0` restores the old behavior.
- **Carries forward v1.4.32 through v1.4.30.** Low-RAM worker pacing, watchdog feeding during stalls, zlib diagnostics, fault offsets, automatic launcher/layer updates with the Yes / No rebuild prompt, the compact shader dock, per-user installer and crash recovery.

### Downloads

Run the setup (recommended): it installs Causeway for your Windows user with no administrator prompt, and carries the play scripts, compiled shader replacements and layer. Pick a new empty play folder and your game folder on first start; later updates refresh the layer without touching saves, settings, cache or `launcher.json`. The setup is not code-signed: Windows SmartScreen may ask for More info > Run anyway.

The zip is still offered for people who prefer no installer: unzip anywhere, run `play\configure.cmd` once to name your game folder, then start `Causeway.cmd`. Full steps: [docs/install.md](https://github.com/Kam471/Causeway/blob/main/docs/install.md).

No game files are included in either download: you need your own copy of the title's Xbox Series build 1.0.2.1. DLSS, Streamline and SDL3 files are not bundled either (see the install guide).

Check the setup and zip against `SHA256SUMS` / the `.sha256` files. Source for this build: `SOURCE.txt` in the zip. Who made what: [CREDITS.md](https://github.com/Kam471/Causeway/blob/main/CREDITS.md).
