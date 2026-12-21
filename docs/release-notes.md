## Causeway 2.7.0 · Layer v59

**Old alias pool memory is freed after a live reset.** Changing the render scale or upscaler while you play makes the game rebuild its alias pool. The layer used to keep the previous pool's memory alive until its descriptor slots were rewritten, so two or three pools could sit in video memory at once and a change of scale could spike memory about 1.7-1.9 GB over the budget and stall for two to three seconds. Layer v59 lets those old copies go about a second after the next reset, once earlier work has finished. Your play folder, profiles and saves stay as they are.

### Rendering and memory

- After a live render-scale or upscaler reset, mirrored descriptor slots the layer alone still kept for the old pool are made null again once earlier submissions have finished, so the old pool layout is freed about a second later instead of lingering. Switch `LARP_ALIAS_LET_GO` (on by default; `0` restores the old keeping).
- Measured on one PC in an isolated road drive with a render-scale change every 16 seconds (test hook, not shipped): the peak fell from 16.8-17.0 GB to 14.9-15.3 GB against a 15.1 GB budget, rendered frames rose from 22.6-22.8 to 23.9-25.1 FPS and the slowest frame from 2.7-2.9 s to 1.6-2.2 s. Normal city and road drives were unchanged.

### Known issues

- A single-second moment at a reset can still reach slightly over the budget (up to about 0.2 GB in the test) while the game builds its new G-buffer.
- The layer's `regions` stale-read warnings at resets are separate and unchanged.
- If you prefer not to reset the upscaler live at all, `LARP_DEFER_UPSCALER_RESET=1` still keeps upscaler and render-scale changes for the next start.

Keep your current play folder. The update preserves your profiles, settings and saves. See [all switches](https://github.com/Kam471/Causeway/blob/v2.7.0/docs/switches.md#layer-v59).

[Port notes](https://github.com/Kam471/Causeway/blob/v2.7.0/docs/port-notes.md) · [Switches](https://github.com/Kam471/Causeway/blob/v2.7.0/docs/switches.md) · [Credits](https://github.com/Kam471/Causeway/blob/v2.7.0/CREDITS.md)
