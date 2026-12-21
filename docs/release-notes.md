## Causeway 2.8.0 - Layer v60

**Upstream fixes for timing, memory bookkeeping and descriptor contention.** This release ports three small changes from VODKA 0.9.0-rc.3 (adapted from larp-more-better v0.8.0). Your play folder, profiles, settings and saves stay as they are.

### Timing and memory

- **Reflex simulation ends at the first frame heap flip.** The layer now places the Reflex simulation-end marker at the first heap flip instead of waiting for the game tick to return; a tick that builds no frame still ends at tick return. Switch `LARP_REFLEX_FIRST_FLIP` (on by default; `0` or `off` restores the old tick-return end).
- **Stale XMem reservations are pruned.** Reusing an address forgets stale overlapping reservation entries, and a successful release of a 32-bit reservation removes its exact entry while serialized with reuse. Switch `LARP_XMEM_STALE_RESERVATIONS` (on by default; `0` or `off` restores the old bookkeeping).
- **Contended descriptor record reads yield more.** A reader that keeps losing a stripe to a preempted writer now yields every 16 retries from 64 to 128 spins before sleeping for 1 ms. Switch `LARP_DESC_READ_YIELD` (on by default; `0` or `off` restores the single yield at 64 spins).

Checked in two A/B pairs of isolated road flyovers (Streamline 4x, 30 cap): all runs complete, 0 log errors, rendered frames within noise, and the simulation marker moved earlier as intended; no latency improvement is claimed on this PC.

### Known issues

- The single-second reset transient and the layer's `regions` stale-read warnings from 2.7.0 remain unchanged.
- Title-data and shader-cache-dependent upstream items remain deferred; see the handoff notes and port notes.

Keep your current play folder. The update preserves your profiles, settings and saves. See [all switches](https://github.com/Kam471/Causeway/blob/v2.8.0/docs/switches.md#layer-v60).

[Port notes](https://github.com/Kam471/Causeway/blob/v2.8.0/docs/port-notes.md) - [Switches](https://github.com/Kam471/Causeway/blob/v2.8.0/docs/switches.md) - [Credits](https://github.com/Kam471/Causeway/blob/v2.8.0/CREDITS.md)
