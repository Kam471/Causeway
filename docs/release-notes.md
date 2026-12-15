## Causeway v1.4.31

Layer v39 trims two waste paths: ray tracing free-range searches skip gaps too small for the request, and turning frame generation off now releases completed input copies instead of keeping them. The launcher also reports the game image fault offset for access violations so crashes on other PCs are easier to diagnose. No title shader source changed, so existing shader caches stay valid.

### What's new

- **Faster ray tracing free-range searches.** When a ray tracing allocation asks for a range, the search now skips free gaps that are already smaller than the request. The chosen placement is unchanged; `LARP_RT_SKIP_SMALL_RUNS=0` restores the old scan.
- **Cleaner frame-generation shutdown.** Switching frame generation off no longer waits for the next generation-on to clean completed inputs: later presents reap stopped sides, trim pool-only input copies, and keep shared Frame Warp copies only until Frame Warp stops. `LARP_FG_OFF_CLEANUP=0` restores the old one-check cleanup.
- **Access-violation fault offsets.** When the loader's exception header is present in the game log, the launcher's crash card now shows a short `larp-image+0x...` fault offset and says the cause is not guessed. No title addresses are stored in the launcher or repository.
- **Carries forward v1.4.30.** Automatic launcher updates on every launch without an administrator prompt, automatic layer updates with a Yes / No prompt when prepared pipelines have to be rebuilt, the compact minimizable shader-preparation dock, per-user installer, crash recovery improvements (Safe start disables copy slabs and one maker; exit code saved in the play log), and non-ASCII game-folder paths.

### Downloads

Run the setup (recommended): it installs Causeway for your Windows user with no administrator prompt, and carries the play scripts, compiled shader replacements and layer. Pick a new empty play folder and your game folder on first start; later updates refresh the layer without touching saves, settings, cache or `launcher.json`. The setup is not code-signed: Windows SmartScreen may ask for More info > Run anyway.

The zip is still offered for people who prefer no installer: unzip anywhere, run `play\configure.cmd` once to name your game folder, then start `Causeway.cmd`. Full steps: [docs/install.md](https://github.com/Kam471/Causeway/blob/main/docs/install.md).

No game files are included in either download: you need your own copy of the title's Xbox Series build 1.0.2.1. DLSS, Streamline and SDL3 files are not bundled either (see the install guide).

Check the setup and zip against `SHA256SUMS` / the `.sha256` files. Source for this build: `SOURCE.txt` in the zip. Who made what: [CREDITS.md](https://github.com/Kam471/Causeway/blob/main/CREDITS.md).
