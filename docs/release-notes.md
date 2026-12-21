## Causeway 2.10.1 - Launcher update (Layer v62)

**Your launcher now names foreign files that hook or replace the game, and asks what to do before starting.** This is a launcher-only safety update: the game layer stays at v62, and no layer switches or shader caches change. Your play folder, profiles, settings, saves and add-ons stay as they are.

### Files that are not part of Causeway

- **OptiScaler, ReShade, MFG Unlocker, Special K and other loaders are named before you play.** Causeway scans `play\bin` and tool-identified files in `play\bin\mods`, reading file names, PE version information and sibling `OptiScaler.ini` / `ReShade.ini` files. Stock runtime libraries, the usual VI-Ultrawide `dxgi.dll` proxy, and ordinary native and weather mods are left alone.
- **Choose once per set of files.**
  - **Move aside and play** moves the named files to `play\mods-off\<time>\...` with their folder layout kept, so you can move them back. It refuses while the game is running.
  - **Keep them and play** remembers that exact set, so you are not asked again until it changes.
  - **Cancel** stops the start.
- **PC setup shows the same finding** as a warning row, with a non-elevated **Move them aside** fix. Unknown loaders beside the game are listed as Other; a plain `dxgi.dll` without a tool identity stays in the optional proxy note instead of being treated as foreign.

### Unchanged from 2.10.0

- The layer remains v62 with the same switches and shader/title data.
- The single-second reset VRAM transient and the layer's `regions` stale-read diagnostics remain unchanged and open; the root-cause analysis and deferred design are recorded in the port notes.

Keep your current play folder. The update preserves your profiles, settings and saves. See [all switches](https://github.com/Kam471/Causeway/blob/v2.10.1/docs/switches.md#layer-v62).

[Port notes](https://github.com/Kam471/Causeway/blob/v2.10.1/docs/port-notes.md) - [Switches](https://github.com/Kam471/Causeway/blob/v2.10.1/docs/switches.md) - [Credits](https://github.com/Kam471/Causeway/blob/v2.10.1/CREDITS.md)
