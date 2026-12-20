## Causeway 2.6.0 · Layer v58

**Steadier resets, shared memory and small cards.** Five new layer switches: four on by default, one opt-in. Your play folder, profiles and saves stay as they are.

### Rendering and memory

- Shared alias-pool copies wait for earlier work before a texture is taken into use, so a pass cannot draw into memory another pass still reads (`LARP_ALIAS_SYNC`, on by default when shared alias copies are on). From Shiraz.
- On the layer's own frame generation (direct NGX, FSR and MVFG), a camera cut or reset shows the game's own picture instead of a generated picture that may hold the old shot (`LARP_FG_RESET_KEPT`, on). Streamline presents its own way and is unchanged.
- Streamed texture levels finish with per-slice bitmasks instead of a per-level set, cutting bookkeeping while driving (no switch).
- MVFG history motion is matched to the current render grid after a render-scale change (`LARP_MVFG_GRID_SCALE`, on).

### Small cards and settings

- When the streamed-memory pool budget is lowered (an explicit `--stream-budget` or automatic sizing on a card under 10 GiB), small map and interface stream budgets (up to 64 MiB) are kept and larger categories take the difference (`LARP_PAGER_SMALL_BUDGETS`, on).
- An opt-in switch, `LARP_DEFER_UPSCALER_RESET=1`, keeps Upscaler and Upscaler mode changes in F10 (including render scale) for the next start instead of resetting the picture live. Frame generation and other live options still switch at once. Useful if a live upscaler change loses the GPU device or hits the temporary memory spike when changing render scale.

### Known issue

Changing the render scale live (for example between the 0.4 and 0.5 presets) can still spike video memory about 1.7-1.9 GB over the Windows budget for a moment and log buffer warnings. The opt-in defer switch above avoids the live reset; a full fix is still under investigation.

Keep your current play folder. The update preserves your profiles, settings and saves. Four new layer switches restore earlier behavior with `0`; the defer switch is off until you set it. See [all switches](https://github.com/Kam471/Causeway/blob/v2.6.0/docs/switches.md#layer-v58).

[Port notes](https://github.com/Kam471/Causeway/blob/v2.6.0/docs/port-notes.md) · [Switches](https://github.com/Kam471/Causeway/blob/v2.6.0/docs/switches.md) · [Credits](https://github.com/Kam471/Causeway/blob/v2.6.0/CREDITS.md)
