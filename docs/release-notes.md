## Causeway 2.12.1 - Launcher update (Layer v64)

**The one-click Beer RR preset now turns Pack alias copies off so raw reflections can arm on every play folder, including custom launch scripts.** This is a launcher-only update: the game layer stays at v64, and no layer switches or shader caches change. Your play folder, profiles, settings, saves and add-ons stay as they are.

### Beer RR preset

- **The Beer RR preset sets `LARP_ALIAS_SHARE=0`.** Raw reflections refuse to arm while the alias pool is shared (`alias_pool_shared`), and custom launch scripts such as the one in this play folder keep `LARP_ALIAS_SHARE=1` active. Applying **Beer RR** now turns Pack alias copies off in the same step as DLSS Ray Reconstruction, raw reflections in Beer mode, fast ray tracing and RT Ultra Crisp. Restoring the preset restores the previous choice.
- **Everything from 2.12.0 is included.** Beer RR raw reflections, the built-in Multi Frame Generation unlocker, one-click hardware presets, the shader compiler speed wave and the full batch of performance, memory and stability ports are unchanged from [2.12.0](https://github.com/Kam471/Causeway/releases/tag/v2.12.0).

### Unchanged

- The layer remains v64 with the same switches and shader/title data as 2.12.0.
- The single-second reset VRAM transient and the layer's `regions` stale-read diagnostics remain open as recorded in the port notes.

Keep your current play folder. The update preserves your profiles, settings and saves. See [all switches](https://github.com/Kam471/Causeway/blob/v2.12.1/docs/switches.md#layer-v64).

[Port notes](https://github.com/Kam471/Causeway/blob/v2.12.1/docs/port-notes.md) - [Switches](https://github.com/Kam471/Causeway/blob/v2.12.1/docs/switches.md) - [Credits](https://github.com/Kam471/Causeway/blob/v2.12.1/CREDITS.md)
