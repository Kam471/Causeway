## Causeway 2.11.0 - Layer v63

**Causeway now names itself in the game window title, keeps a requested FSR reset across a skipped frame, and makes device-removed reports and the pipeline manifest more reliable.** This release bundles the pending batch of bounded layer fixes and diagnostic improvements. Your play folder, profiles, settings, saves and add-ons stay as they are.

### Window and frame generation

- **The game window title shows Causeway.** The caption now reads `Americas | Causeway | ... fps ... ms/frame ... draws/frame` instead of the old Larp/Gimzzy wording. The figures and monitor behaviour are unchanged.
- **An FSR reset asked too early is kept for the next recorded frame.** If the game asks for a reset while the FSR runtime is not ready, or a dispatch is skipped or fails, the reset stays pending until the next recorded dispatch; frame generation sees the same reset as the FSR runtime. This ports a bounded fix from Vertex v3.3.0 (originally Mothercore).

### Diagnostics and stability

- **Device-removed reports match command lists by name as well as by pointer.** With `LARP_D3D12_DRED` on, each command list is named `larp list 0x...` after the address the layer holds it at; the device-removed report matches breadcrumb nodes to stopped submissions by pointer first, then by that debug name, and a list that matches no run still prints its name. Adapted from Mothercore v0.4.0-rc1; diagnostic output only.
- **Diagnostics builds default to the `info` log filter.** Verbose title debug lines no longer flood stderr unless you set `LARP_LOG=info,larp=debug` yourself. Release builds were already `info`. Adapted from Vertex v3.3.0.
- **HLE override-name checks are O(1).** A fast set lookup replaces the image-path lookup for symbols that are not override exports, with the same behaviour as before. Adapted from Tequila via Vertex v3.3.0.
- **Saving the pipeline warm manifest creates missing parent folders** instead of failing when the cache folder is new. Ported from the warm-manifest work on the macOS branch.
- **The `regions` stale-read diagnostics and the single-second reset transient are unchanged and still open.** A/B testing of the opt-in descriptor submission rebind (`LARP_DESC_SUBMIT_REBIND=1`) did not reduce the `regions` errors and moved the window error site to the submit-rebind pick path, so no production `regions` change is included; the results and next design step are recorded in the port notes.

### Unchanged

- No new switches, launcher controls or shader-cache changes. The layer remains on the same title-data hooks and shader replacements as v62.
- Deferred upstream items (shader compiler speed wave, title-data masks, per-frame reset gating, Build-Once pipelines, AMD-only shader work, launcher/update items) are listed with evidence in the port notes.

### Known issues

- The single-second reset transient and the layer's `regions` stale-read diagnostics remain open (log triage and A/B results in the port notes).
- Title-data and shader-cache-dependent upstream items remain deferred; see the handoff notes and port notes.

Keep your current play folder. The update preserves your profiles, settings and saves. See [all switches](https://github.com/Kam471/Causeway/blob/v2.11.0/docs/switches.md#layer-v63).

[Port notes](https://github.com/Kam471/Causeway/blob/v2.11.0/docs/port-notes.md) - [Switches](https://github.com/Kam471/Causeway/blob/v2.11.0/docs/switches.md) - [Credits](https://github.com/Kam471/Causeway/blob/v2.11.0/CREDITS.md)
