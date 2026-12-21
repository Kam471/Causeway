## Causeway 2.10.0 - Layer v62

**Steadier barrier ordering, fewer hung Reflex sleeps, a ray-tracing scratch fallback and a crash guardrail for Object detail distance.** This release bundles bounded fixes from Legend, Ryuki and CNF's published backlog. Your play folder, profiles, settings and saves stay as they are.

### GPU ordering, Reflex and ray tracing

- **Compute-queue write layouts count as written.** Barriers that leave a texture in a compute unordered-access or copy-destination layout now count when the layer orders work between its queues, instead of falling outside the written-layout table. Switch `LARP_BARRIER_COMPUTE_WRITES` (on by default; `0` or `off` restores the old list).
- **Reflex sleeps that keep hanging are given up.** If five pre-tick Reflex sleeps in a row each take longer than 250 ms, the layer stops asking the driver to sleep until the mode or frame generation changes and says so once. Normal pacing and single long sleeps are untouched. Switch `LARP_REFLEX_SLEEP_GUARD` (on by default; `0` or `off` keeps asking on every tick).
- **Too little title scratch no longer drops a ray-tracing build.** A structure build whose title scratch range is smaller than the host needs now runs in the layer's shared scratch buffer; if that buffer cannot be made, only the builds that need the layer's scratch wait. Switch `LARP_RT_SHORT_SCRATCH` (on by default; `0` or `off` restores the old refusal). The opt-in `LARP_RT_REFIT_LEASE` stays off.

### Loading and settings

- **Object detail distance tops out at 2.** The 4 choice exhausted the title's fixed culling-record pool and crashed; the F10 option now offers up to 2 only.
- **NVAPI comes from System32 only**, so a proxy DLL beside the game cannot stand in for the driver's NVAPI.
- **A mod finds its own libraries first:** a mod DLL now looks beside itself for bundled dependencies before falling back to the plain Windows search.
- The existing F10 settle (`LARP_F10_SETTLE`, 240 ms after input stops and held keys are waited out) already covers the same ground as CNF's reset debounce; no new debounce was added.

### Known issues

- The single-second reset transient and the layer's `regions` stale-read diagnostics remain unchanged and open (log triage in the port notes).
- Title-data and shader-cache-dependent upstream items remain deferred; see the handoff notes and port notes.

Keep your current play folder. The update preserves your profiles, settings and saves. See [all switches](https://github.com/Kam471/Causeway/blob/v2.10.0/docs/switches.md#layer-v62).

[Port notes](https://github.com/Kam471/Causeway/blob/v2.10.0/docs/port-notes.md) - [Switches](https://github.com/Kam471/Causeway/blob/v2.10.0/docs/switches.md) - [Credits](https://github.com/Kam471/Causeway/blob/v2.10.0/CREDITS.md)
