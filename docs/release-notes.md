## Causeway 2.9.0 - Layer v61

**Cleaner shadow bias on 16-bit shadow passes, and streamed textures keep their complete picture.** This release ports two bounded fixes from larp-more-better v0.8.1. Your play folder, profiles, settings and saves stay as they are.

### Shadows and textures

- **16-bit depth bias is scaled for the host's 24-bit depth.** The game sets depth bias for shadow passes in 16-bit depth units, while the layer hosts that depth as 24-bit; a bias is now multiplied by 256 so the offset matches and concentric ripples around car headlights do not appear. Switch `LARP_D16_BIAS` (on by default; `0` or `off` passes the title's value unchanged). Shadow passes that use it get new pipeline states once, so the first launch after updating may pause briefly while the driver caches them.
- **Streamed textures stay complete.** A texture already shown complete now stays on screen when a later mip growth arrives with a missing level or slice, and a volume texture change asks for its whole missing suffix when a gap is possible. This extends the existing `LARP_MIPS_COMPLETE_REPAIR` switch (on by default; `0` or `off` restores the earlier repair only).

### Known issues

- The single-second reset transient and the layer's `regions` stale-read warnings from 2.7.0 remain unchanged.
- Title-data and shader-cache-dependent upstream items remain deferred; see the handoff notes and port notes.

Keep your current play folder. The update preserves your profiles, settings and saves. See [all switches](https://github.com/Kam471/Causeway/blob/v2.9.0/docs/switches.md#layer-v61).

[Port notes](https://github.com/Kam471/Causeway/blob/v2.9.0/docs/port-notes.md) - [Switches](https://github.com/Kam471/Causeway/blob/v2.9.0/docs/switches.md) - [Credits](https://github.com/Kam471/Causeway/blob/v2.9.0/CREDITS.md)
