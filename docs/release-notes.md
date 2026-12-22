## Causeway 2.13.1 - Launcher update (Layer v65)

**PC setup now offers an optional Windows Defender process exclusion for the game layer executable, alongside the existing shader-cache folder exclusion.** This is a launcher-only update: the game layer stays at v65, and no layer switches or shader caches change. Your play folder, profiles, settings, saves and add-ons stay as they are.

### PC setup

- **Defender and the game process.** A new optional row explains that Defender scans the game files the layer reads and the shader cache it writes. Its **Exclude the game** button adds one process exclusion for the active layer executable (`larp-200-fix.exe` in a custom play folder, `larp.exe` in the release layout) through a single administrator prompt. Other programs' access to those files is still scanned. The row remembers the excluded path in the cache folder, asks again if the play folder moves, and does nothing unless you click the button.
- **Everything from 2.13.0 is included.** Layer v65 with DLSS Ray Reconstruction completeness, the loose-window memory fix, the periodic driver-cache re-trim and the larpcity allocation cleanups are unchanged from [2.13.0](https://github.com/Kam471/Causeway/releases/tag/v2.13.0).

### Unchanged

- The layer remains v65 with the same switches and shader/title data as 2.13.0.

Keep your current play folder. The update preserves your profiles, settings and saves. See [all switches](https://github.com/Kam471/Causeway/blob/v2.13.1/docs/switches.md#layer-v65).

[Port notes](https://github.com/Kam471/Causeway/blob/v2.13.1/docs/port-notes.md) - [Switches](https://github.com/Kam471/Causeway/blob/v2.13.1/docs/switches.md) - [Credits](https://github.com/Kam471/Causeway/blob/v2.13.1/CREDITS.md)
