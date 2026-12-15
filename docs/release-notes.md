<!-- Update the What's new section below before tagging a release. The release workflow
     prepends this file to the GitHub release notes and appends the title-data kind line. -->

## Causeway v1.4.25

Layer v33 and a clearer first-run experience. No title shader source changed, so existing shader caches stay valid.

### What's new

- **Layer v33 - controllers, smoother frame generation and safer saves.** Reconnecting a controller brings haptics back, generated frames move more evenly during fast turns and quick off/on toggles, DLSS inputs are checked, save reads and XMA audio decode edge cases are fixed, and crashes write their dump from a helper process so reports still complete.
- **Multiplayer add-on updated to sixm p11.197 (build 192).** Smoother other-player movement, punches that should now show in testing, a talking-players list and voice-range map, race fixes, a sky camera for teleports and server switches, and server/launcher improvements. The pinned files and their SHA-256 hashes were verified against sixm's release.
- **README rebuilt for newcomers.** A quicker start, feature and compatibility tables, one-click add-ons, controls, troubleshooting, requirements, and documentation links, all in plain language.
- **Layer changelog in plain English.** The Updates and news page now includes readable entries for layers v30 to v33, so you can see what changed without reading technical notes.

### Layer v33 details

- Reconnecting a controller now brings vibrations and trigger feedback back instead of leaving haptics off until restart.
- Frame generation receives the same smoothed camera motion as the main view during fast turns.
- Turning DLSS frame generation off and straight back on waits a few frames before re-enabling, avoiding a stuck half-on state.
- DLSS input sizes and exposure values are checked before use.
- Readback copies keep their source texture alive until the graphics card finishes.
- Save reads are rejected safely if a file changes length mid-read, and XMA audio decoding is fixed at the end of a stream.
- A crash writes its dump from a separate helper process, so a frozen game can still produce a complete crash report.
- Device-removal logs give accurate advice: a longer TdrDelay is only suggested for timeouts, and NVIDIA's shader heap is named when needed.
- Every change sits behind its usual `LARP_*` switch; see [docs/switches.md](https://github.com/Kam471/Causeway/blob/main/docs/switches.md).

### Downloads

The recommended setup includes the launcher, play scripts, and layer. Pick a new empty play folder and your game folder on first start; later updates refresh the layer without touching saves, settings, cache, or `launcher.json`. The portable zip is still available for anyone who prefers no installer.

---

Run the setup (recommended): it installs the launcher and carries the play scripts and layer. Pick a new empty play folder and your game folder on first start; the game files are laid into the play folder, and later launcher updates refresh the layer without touching saves, settings, cache or launcher.json. No separate zip is needed. The setup is not code-signed: Windows SmartScreen may ask for More info > Run anyway.

The zip is still offered for people who prefer no installer: unzip anywhere, run `play\configure.cmd` once to name your game folder, then start `Causeway.cmd`. Full steps: [docs/install.md](https://github.com/Kam471/Causeway/blob/main/docs/install.md).

No game files are included in either download: you need your own copy of the title's Xbox Series build 1.0.2.1. DLSS, Streamline and SDL3 files are not bundled either (see the install guide).

Check the setup and zip against `SHA256SUMS` / the `.sha256` files. Source for this build: `SOURCE.txt` in the zip. Who made what: [CREDITS.md](https://github.com/Kam471/Causeway/blob/main/CREDITS.md).
