## Causeway v1.4.27

Layer v35 polishes memory handling, storage writes and input, and the packages now include the compiled shader replacements. No title shader source changed, so existing shader caches stay valid.

### What's new

- **Safer memory commits.** Late partial memory commits inside a reserved 64 KiB placeholder range now replace the placeholder gaps they span, and a failed partial commit restores prior spans and protections so it can be retried cleanly.
- **Shared-memory pressure watched.** On discrete cards the memory manager now looks at both local and shared memory segments and starts trimming when both get tight, while keeping the 8 GB headroom rules.
- **Batch storage cache writes.** DirectStorage cache writes are grouped toward 256 KiB with one index write per group, reducing overhead while shaders compile.
- **Weapon-wheel mappings anchor correctly.** PC wheel mappings are created only while the real jump binding is active, instead of being anchored to a transient loading-screen state.
- **Reflex queue timing.** The opt-in Reflex latency report (`LARP_LATENCY_REPORT=1`) now includes OS queue timing when a valid queue pair is available, alongside the existing stages.
- **Shader replacements bundled.** Both the setup and portable zip now include `play\bin\shader-replace-200` (compiled replacement shaders and view declarations), fixing fresh play folders on v1.4.25. If the folder is ever missing, `launch.ps1` now falls back to translated shaders instead of stopping.
- **Times use your local clock.** Last session, session history, co-op recap times and the support report header now show your PC's local time instead of mixing UTC log timestamps with local times.
- **Updates page** lists layer v35 in plain English.

### Downloads

The recommended setup includes the launcher, play scripts, compiled shader replacements, and layer. Pick a new empty play folder and your game folder on first start; later updates refresh the layer without touching saves, settings, cache, or `launcher.json`. The portable zip is still available for anyone who prefers no installer.

---

Run the setup (recommended): it installs the launcher and carries the play scripts and layer. Pick a new empty play folder and your game folder on first start; the game files are laid into the play folder, and later launcher updates refresh the layer without touching saves, settings, cache or launcher.json. No separate zip is needed. The setup is not code-signed: Windows SmartScreen may ask for More info > Run anyway.

The zip is still offered for people who prefer no installer: unzip anywhere, run `play\configure.cmd` once to name your game folder, then start `Causeway.cmd`. Full steps: [docs/install.md](https://github.com/Kam471/Causeway/blob/main/docs/install.md).

No game files are included in either download: you need your own copy of the title's Xbox Series build 1.0.2.1. DLSS, Streamline and SDL3 files are not bundled either (see the install guide).

Check the setup and zip against `SHA256SUMS` / the `.sha256` files. Source for this build: `SOURCE.txt` in the zip. Who made what: [CREDITS.md](https://github.com/Kam471/Causeway/blob/main/CREDITS.md).
