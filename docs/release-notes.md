## Causeway 2.13.2 - Layer v66

**Layer v66 keeps a DualSense trigger held at its end at full pressure while trigger resistance, trigger vibration or the R2 throttle notch push it back a few percent.** This stops the throttle from swinging between about 90% and 100% and the automatic gearbox from shifting up and down by itself. The launcher is 2.13.2. No new switches; your play folder, profiles, settings and saves stay as they are.

### Input

- **Steady full-press latch for DualSense triggers.** Triggers already read full at 95% of their travel (`LARP_DS_FULL_PRESS`, on by default). Once a trigger reaches its end, it now stays full until it is let back below 80% of its raw travel, on both the HID and SDL pad paths. Pulls that never reach the end stay proportional, and `LARP_DS_FULL_PRESS=0` restores the raw travel exactly.
- **Everything from 2.13.0 and 2.13.1 is included.** Layer v65 Ray Reconstruction completeness, the loose-window memory fix, the periodic driver-cache re-trim and the larpcity allocation cleanups are unchanged from [2.13.0](https://github.com/Kam471/Causeway/releases/tag/v2.13.0); the optional Defender process-exclusion row in PC setup is unchanged from [2.13.1](https://github.com/Kam471/Causeway/releases/tag/v2.13.1).

### Unchanged

- No new switches and no shader or title-data changes. The layer is v66; the launcher is 2.13.2.

Keep your current play folder. The update preserves your profiles, settings and saves. See [all switches](https://github.com/Kam471/Causeway/blob/v2.13.2/docs/switches.md#layer-v66).

[Port notes](https://github.com/Kam471/Causeway/blob/v2.13.2/docs/port-notes.md) - [Switches](https://github.com/Kam471/Causeway/blob/v2.13.2/docs/switches.md) - [Credits](https://github.com/Kam471/Causeway/blob/v2.13.2/CREDITS.md)
