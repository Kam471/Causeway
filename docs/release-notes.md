## Causeway v1.4.37

**Co-op players should update together.** The optional client and host server now use [FasterMP p11.199 (sixm build 194)](https://github.com/traidy2222/FasterMP/releases/tag/p11.199). Build 194 requires matching clients and servers. Causeway checks the archives and installed binaries against pinned SHA-256 hashes. Multiplayer stays off by default.

### Launcher

- **Coast.** A new illustrated Play screen puts your profile, frame cap and runtime downloads up front. Open Game settings for graphics, controller and co-op options. Session history loads when you expand it.
- **Settings.** Six sections separate appearance, add-ons, saves and files, controls, activity and build management. Your saved palette stays selected. Choose Coast under Settings → Appearance to try the new colors.

- **Support codes.** Paste a code and choose Review changes. Check the switches that will change or reset, then choose Apply changes. A copied profile replaces shared choices. Plain lines and JSON change only the listed switches. You can undo from the same tab. Codes copied from default setups work, including disabled start options.
- **Private settings.** Co-op names, invites and local paths stay on your PC. Unrelated JSON and codes with no compatible switches leave your choices alone.
- **Optional runtimes.** The Home shortcut takes you directly to Game files and add-ons in Settings.

Layer v44 and the shader cache format are unchanged. Validation covers launcher logic, archive integrity and the co-op startup format. In-game performance and live multiplayer have not been tested for this release.

### Downloads

Run the setup (recommended): it installs Causeway for your Windows user with no administrator prompt, and carries the play scripts, compiled shader replacements and layer. Pick a new empty play folder and your game folder on first start; later updates refresh the layer without touching saves, settings, cache or `launcher.json`. The setup is not code-signed: Windows SmartScreen may ask for More info > Run anyway.

The zip is still offered for people who prefer no installer: unzip anywhere, run `play\configure.cmd` once to name your game folder, then start `Causeway.cmd`. Full steps: [docs/install.md](https://github.com/Kam471/Causeway/blob/main/docs/install.md).

No game files are included in either download: you need your own copy of the title's Xbox Series build 1.0.2.1. DLSS, Streamline and SDL3 files are not bundled either (see the install guide).

Check the setup and zip against `SHA256SUMS` / the `.sha256` files. Source for this build: `SOURCE.txt` in the zip. Who made what: [CREDITS.md](https://github.com/Kam471/Causeway/blob/main/CREDITS.md).
