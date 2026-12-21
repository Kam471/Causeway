## Causeway 2.13.0 - Layer v65

**Layer v65 completes the DLSS Ray Reconstruction port from larp-more-better v0.8.1, keeps loose memory windows clear of GPU-owned buffers, and adds two small allocation cleanups from larpcity.** The launcher is 2.13.0 and the game layer is v65. No new switches; your play folder, profiles, settings and saves stay as they are.

### Ray Reconstruction (larp-more-better v0.8.1)

- **Sustained fallback state.** After more than four consecutive Super Resolution fallbacks, Ray Reconstruction hands the title's own reflection denoisers back; sixteen consecutive reconstructed frames bypass them again. A single reconstructed frame resets the fallback run.
- **Sticky boot failure latch.** A stock Ray Reconstruction failure is remembered for the rest of the boot even across a frame reset, so the raw-reflection state stays honest; raw-route failures still leave the stock state alone, and a permanently failed guide decode pass now latches the failure.
- **Camera carry and GPU-synchronous camera.** Ray Reconstruction reads the GPU-synchronous resolve camera when available (with the viewport camera as fallback), carries the last valid matrix pair over one missed read, and clears it on reset, teardown, dispatch reset, resize and failure instead of feeding identity matrices.
- **Live upscaler toggles.** A frame reset refreshes every live upscaler context's Ray Reconstruction flag, so G-buffer watching follows a live toggle without relying on the title recreating its FidelityFX context.

### Memory, windows and loading

- **Loose windows over GPU-owned buffers (CNF Inevitable Build 1.0.17; rollback `LARP_WINDOW_CLEAR_OF_TAKEN=0`).** Loose memory windows no longer copy title-memory bytes inside buffers the GPU owns, including windows whose own ask meets such a buffer. A buffer taken over a loose window retires that window so later asks make clipped windows or find the buffer's own copy, and an ask whose memory was taken while its lookup ran is looked up again. This removes the stale-read errors from window copies in reset/swap runs.
- **Driver-cache re-trim under sustained RAM pressure (Tequila `23e524a`).** `LARP_DRIVER_CACHE_PRESSURE_TRIM` now asks the driver cache to trim its mappings again every 30 seconds while physical RAM pressure lasts, instead of only at its onset.
- **Allocation cleanups (larpcity #655, #660).** XMem scatter mapping reuses a bounded per-thread snapshot instead of allocating a `Vec` per call, and the device-type registry name check compares in place without building a `String`.

### Launcher

- Version 2.13.0. The launcher carries no behaviour changes beyond the layer notes and the updated switch description.

Keep your current play folder. The update preserves your profiles, settings and saves. See [all switches](https://github.com/Kam471/Causeway/blob/v2.13.0/docs/switches.md#layer-v65).

[Port notes](https://github.com/Kam471/Causeway/blob/v2.13.0/docs/port-notes.md) - [Switches](https://github.com/Kam471/Causeway/blob/v2.13.0/docs/switches.md) - [Credits](https://github.com/Kam471/Causeway/blob/v2.13.0/CREDITS.md)
