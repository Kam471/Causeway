## Causeway 2.15.1 - Layer v69

**Causeway 2.15.1 / layer v69 fixes Beer RR camera-motion reflection glitches, fixes a monotonic fed-CBV prelude VRAM leak, ports larp-more-better v0.8.1 VRAM trimming, live texture-heap compaction and ray-tracing optimizations, stops Streamline result-39 frame-generation storms, and cleans up preset conflicts.** Your play folder, profiles, settings and saves stay as they are. No shader-cache rebuild is required when updating from v68.

### Beer RR and Ray Reconstruction

- **Eliminated Beer RR stale glass/water surface guide glitches during camera motion.** Replaces out-of-phase global sequence keys, the 4-frame lag window and blind cross-frame water-owner bridging with exact `BootFrame` capture matching (`surfaces::capture_key_for`), so moving cameras and cars never stamp stale reflection guides across glossy surfaces.
- **Multi-frame prepass ray storage and exact RR feature reuse.** Replaces the single-slot boot prepass ray binding with a bounded 4-frame ring across concurrent recording threads, requires exact render-size matching for DLSS-RR feature reuse, runs `mask_combine` before guide decode with explicit barrier flushing, and wires opt-in `MotionVectorsReflection` (`LARP_RR_RAW_SPECMV`).
- **Alias-aware G-buffer matching and main-pair isolation.** Matches aliased G-buffer views by shared host backing and isolates transient secondary binds (such as `[2560, 736]` / `[1024, 1024]`) so they never hijack the active main G-buffer.

### VRAM leak fix and larp-more-better v0.8.1 optimizations

- **Fixed monotonic fed-CBV prelude slab VRAM leak.** `PreludeSnapshots` now tracks its active slab index across command-list resets, reuses retained 64 KiB slabs from slab 0, caps steady retention per list and clears slabs on list release—eliminating unbounded `Pool::Bind` VRAM growth during long sessions.
- **Live 32 MiB texture-heap compaction (`LARP_MID_TIER_COMPACT`).** Relocates streamed textures out of sparse 32 MiB heaps into fuller heaps on cards under 16 GiB (including 12 GB and 16 GB GPUs) so emptied heaps return to the driver instead of stranding gigabytes of fragmented holes.
- **Proactive background VRAM trimmer and OOM reclaim (`LARP_VRAM_TRIM`, `LARP_COMMIT_GIVE_BACK`, `LARP_CARD_POOL`).** Ports LMB v0.8.1's age-tiered background trimmer covering cold title textures, cold card-backed shadow buffers, kept mips, empty texture/card heaps, idle card slabs and spare RT slabs (zero work below 70% VRAM), adds single-retry OOM reclaim, and packs small overwrite-before-read UAV buffers into shared 4 MiB heaps.
- **Upscaler headroom, idle DLSS-SR release and 16 GB budget fixes (`LARP_UPSCALER_ROOM_MB`, `LARP_DLSS_SR_IDLE_RELEASE`, `LARP_LOW_MEMORY`, `LARP_KEPT_FLOOR_MB`, `LARP_KEPT_RAM_GATE`).** Stops `LARP_BUDGET_FIT` from inflating past DXGI's real budget on >= 12 GiB GPUs, disables over-target fragmented mip hole-crediting by default, reserves 512 MiB of FG placement headroom under 16 GiB, releases idle DLSS-SR while DLSS-RR runs, and enables need-based alias-pool sharing when `LARP_ALIAS_SHARE` is unset (while keeping Beer RR unshared below 85% VRAM).
- **Ray-tracing BLAS compaction and staging leak fix (`LARP_RT_OWN_COMPACTION`, `LARP_RT_SPARE_SLABS`, `LARP_RT_TRANSIENT_POOL`, `LARP_GATHER_BARRIERS`).** Ports static BLAS compaction on non-AMD GPUs, RT optimization and scratch reuse passes, bounded RT spare slabs and transient UAV pooling, and fixes unbounded `SLOTS` `Arc<PostBuild>` retention.

### Streamline Frame Generation and launcher presets

- **Stopped Streamline result-39 refusal storms and permanent 2× step-down locks.** Backs off repeated `OFF` refusals after 3 attempts, prevents `dlssg(false)` from clearing `REFUSED_39`, eliminates same-frame multi-call step-down spam, drops `RETAIN_RESOURCES_WHEN_OFF` on sustained VRAM exhaustion so Streamline releases FG buffers, and automatically restores full FG multiplier once VRAM headroom recovers.
- **Removed preset conflicts.** Drops `LARP_RT_PRESET=fast` and `LARP_RT_ULTRA=crisp` from Balanced and Ultra presets, warns when explicit `LARP_RT_ULTRA` conflicts with Beer RR/DLSS-RR, and sets `LARP_KEPT_MIPS_MB` to `512` on Balanced/Ultra (`256` on Low with `LARP_ALIAS_SHARE=1`).

Keep your current play folder. The update preserves your profiles, settings and saves. See [all switches](https://github.com/Kam471/Causeway/blob/v2.15.1/docs/switches.md).

[Port notes](https://github.com/Kam471/Causeway/blob/v2.15.1/docs/port-notes.md) - [Switches](https://github.com/Kam471/Causeway/blob/v2.15.1/docs/switches.md) - [Credits](https://github.com/Kam471/Causeway/blob/v2.15.1/CREDITS.md)
