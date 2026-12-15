## Causeway v1.4.30

Causeway now updates itself and the game layer on every launch, without an administrator prompt. When a new layer would need its prepared pipelines rebuilt, the launcher asks first with a clear Yes / No choice. Shader preparation also no longer blocks the window: it runs as a compact dock in the corner while you keep using the launcher. Layer v38 brings a steadier mouse camera, commit-limit survival, out-of-process crash-dump fixes and lock-free watch counters. No title shader source changed, so existing shader caches stay valid.

### What's new

- **Automatic launcher updates (new, on by default).** Every launch checks GitHub for a new Causeway release, downloads the portable archive, verifies it against the release's `SHA256SUMS`, then swaps itself in place and restarts into the new version. No administrator prompt is needed: the installer now installs per-user under `%LOCALAPPDATA%\Causeway`, and existing Program Files installs automatically hand off to a per-user copy on the first update. Turn off **Install launcher updates automatically** in Updates & news or Settings > About to return to manual Download and Restart to update.
- **Automatic game layer updates (new, on by default).** When a new release carries a new game layer, the launcher updates the layer, scripts and compiled shader replacements without touching saves, settings, cache or `launcher.json`. If pipelines were already prepared for another layer build, the layer is not changed automatically: a pop-up says the new layer is available but pipelines have to be rebuilt, with **Yes, update and rebuild** and **No** choices. Turn off **Update the game layer automatically** to keep layer updates manual.
- **Non-blocking shader preparation.** The shader and pipeline builder used to cover the window with a modal sheet. It now appears as a compact dock in the bottom-right corner with its progress bar, percentage, phase and time left always visible. Use **Details** to expand the notes and **Minimize** to fold it back; the launcher stays fully usable while pipelines build.
- **Steadier mouse camera (layer v38).** The direct mouse camera ignores stale queued reads during a slow frame and keeps its look lock and delivery timing steadier, with an opt-in raw-input thread alias.
- **Commit-limit survival and crash dumps (layer v38).** When Windows runs out of commit memory, refused allocations are retried with backoff and reported clearly. Out-of-process crash dumps now use a safer handed-off exception copy, handle missing helpers and partial dumps cleanly, and keep the previous pre-helper wait when the helper is off.
- **Lock-free watch counters and opt-in descriptor rebind (layer v38).** Title-memory watch counters read lock-free. Submission-time descriptor rebinding is available behind an opt-in switch and stays off by default.
- **Crash recovery improvements.** **Safe start** now also turns copy slabs and one maker off, must-be-zero diagnostics point to the safe-start advice, and the game's exit code is written to the play log for easier troubleshooting.
- **Non-ASCII folder paths.** Game folders with accented or non-Latin characters now read correctly from `game-dir.txt` instead of showing "no game".

### Downloads

Run the setup (recommended): it installs Causeway for your Windows user with no administrator prompt, and carries the play scripts, compiled shader replacements and layer. Pick a new empty play folder and your game folder on first start; the game files are laid into the play folder, and later updates refresh the layer without touching saves, settings, cache or `launcher.json`. The setup is not code-signed: Windows SmartScreen may ask for More info > Run anyway.

The zip is still offered for people who prefer no installer: unzip anywhere, run `play\configure.cmd` once to name your game folder, then start `Causeway.cmd`. Full steps: [docs/install.md](https://github.com/Kam471/Causeway/blob/main/docs/install.md).

No game files are included in either download: you need your own copy of the title's Xbox Series build 1.0.2.1. DLSS, Streamline and SDL3 files are not bundled either (see the install guide).

Check the setup and zip against `SHA256SUMS` / the `.sha256` files. Source for this build: `SOURCE.txt` in the zip. Who made what: [CREDITS.md](https://github.com/Kam471/Causeway/blob/main/CREDITS.md).
