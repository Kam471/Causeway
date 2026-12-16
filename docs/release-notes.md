## Causeway v2.0.0

Causeway 2 brings a redesigned launcher, local session comparisons and a new texture filtering option in layer v45. Your profiles and saved palette carry over.

**Co-op players should update together.** Hosts and guests need [FasterMP p11.199 (sixm build 194)](https://github.com/traidy2222/FasterMP/releases/tag/p11.199). Multiplayer stays off by default.

### A quieter Play screen

- **Coast** puts Play, profiles, the frame cap and runtime downloads up front. Open Game settings for Graphics, Controls, Weather, Co-op and Favorites. You can select the new palette under Settings → Appearance.
- Press **Ctrl+K** to find a page, command or switch. Paste a switch name to jump straight to it. Exact names take priority over related controls. Star switches to keep them on Play. Favorites follow the current profile and stay on this PC. The New filter uses the changes since your last build and keeps known switches in their usual categories.
- **Settings** now has six sections. **Optional runtimes** takes you straight to Game files and add-ons. Passed PC checks and advanced update controls fold away.

### Compare two runs

Open **Play → Session history** and choose two runs. Swap them to change the baseline. The chart shows base FPS before frame generation. Compare the median, 10th percentile, hitches per minute, longest hitch and recorded graphics settings. Short or interrupted runs carry a warning. Test the same route with a warm cache several times before drawing conclusions.

History loads on demand. The launcher reuses summaries of unchanged rotated logs and always rereads the active log.

### Settings and add-ons

- **Support** now previews changes and resets before you apply shared settings. A full `CAUSEWAY1` code replaces shareable choices. Plain lines and JSON affect only listed switches. Undo is available from Support. A stale preview cannot overwrite newer choices.
- Co-op names, invites and local paths stay out of shared settings. Codes from a default setup work too.
- **VISE 0.6.2** is available through the optional add-on manager. Updating the runner keeps local settings and additional plugins.
- Co-op checks the downloaded archives and the installed client and server binaries against pinned SHA-256 hashes. If copying fails, the helper attempts to restore the previous files. Server configuration and admin lists are preserved.

### Layer v45

**Shader set** distinguishes Automatic from Translator only. Automatic keeps both lines of the release script, so the layer can fall back to translation when the bundled folder is missing.

Choose **Play → Game settings → Graphics → Texture filtering**. Original is the default. Pick 2x, 4x, 8x or 16x to set a minimum for dynamic textures that already use anisotropic filtering. Higher levels may cost GPU time. One-tap point, comparison, min/max and static samplers stay unchanged. The setting does not change the shader cache key. Adapted from VIctory Bogdy via [clancy-larp](https://github.com/ka1qux/clancy-larp).

Checks covered launcher interactions and upgrades, session analysis, GPU sampler behavior, archive integrity and co-op file replacement. In-game performance and live multiplayer were not tested for this release.

### Downloads

**Recommended** — Run the x64 setup to install for your Windows user. Administrator rights are not required. It includes the layer, scripts and compiled shader replacements. Choose an empty play folder and your game folder on first start. Existing installations keep saves, settings and cache. The installer is unsigned and Windows SmartScreen may warn about an unknown publisher.

**Portable** — Unzip the release, run `play\configure.cmd` once to choose your game folder, then start `Causeway.cmd`. See the [installation guide](https://github.com/Kam471/Causeway/blob/main/docs/install.md).

You need your own copy of the Xbox Series build 1.0.2.1. Both downloads exclude game files, DLSS, Streamline and SDL3. Check the setup and zip against `SHA256SUMS` or the corresponding `.sha256` file. The zip includes `SOURCE.txt`. See [credits](https://github.com/Kam471/Causeway/blob/main/CREDITS.md) for the projects and contributors behind Causeway.
