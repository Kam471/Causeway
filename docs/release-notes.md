## Causeway 2.5.0 · Layer v57

**Read the run, not just the average.** The F9 monitor now has a fixed time axis. Open **Session history** to switch its timeline between load, base FPS, frame time, spacing, Reflex and VRAM, then export the same view as an image.

### See how frames are spaced

- Choose **6**, **12** or **30 seconds** under **FPS monitor → Design the F9 panel → Graph history**, or set `LARP_PANEL_SECONDS`. Each column averages rendered frames and keeps its slowest frame marked in amber. Empty periods stay blank. P95 still uses the latest 120 rendered frames.
- **Gap change** compares neighbouring output intervals inside one batch. A run with the same median and p95 can still be uneven; **Most uneven spacing** jumps to its roughest window. The comparison report and exported image include the new metric when the log has it.
- Short or lightly loaded sessions now say why there is no frame report, such as lost focus, low GPU load or a session under one minute.

### Safer add-ons and settings

- Every managed add-on lists its source, selected files, destination and what an update keeps. **Remove** asks first and keeps settings such as `VarIableWeather.ini` or `uw-options.ini` unless you tick the box to delete them. Removal checks every listed file before moving anything.
- A custom launch script keeps its own layer. Causeway shows **Manual** instead of offering a layer update that would replace it.
- The launcher keeps live FPS and controller readings working after a very large burst of log lines.
- F10 waits for 240 ms without another adjustment, or for the direction keys to be released, before applying a live change that resets the picture. Every step still saves, and closing F10 applies immediately. Set `LARP_F10_SETTLE=0` to reset on every step.
- Pressing a movement stick or D-pad binding on the keyboard takes back map navigation after using the mouse cursor. Set `LARP_MAP_KEYS=0` for the earlier mouse behavior.
- VI-Ultrawide width previews show **16∶9** and **21∶9** presets for the known output size, with the width in pixels at the lower limit. An example preview never supplies a value to save.
- Play shows what the active profile requests, including the render scale and generated frames, and notes when F10 overrides a row.

Keep your current play folder. The update preserves your profiles, settings and saves. Three new layer switches restore the earlier behavior; see [all switches](https://github.com/Kam471/Causeway/blob/v2.5.0/docs/switches.md#layer-v57).

[Port notes](https://github.com/Kam471/Causeway/blob/v2.5.0/docs/port-notes.md) · [Switches](https://github.com/Kam471/Causeway/blob/v2.5.0/docs/switches.md) · [Credits](https://github.com/Kam471/Causeway/blob/v2.5.0/CREDITS.md)
