## Causeway 2.15.0 - Layer v68

**Causeway 2.15.0 / layer v68 fixes Beer RR Ray Reconstruction 1:1 against larp-more-better v0.8.1, resolves shader compiler data races and recent layer defects, and declutters the launcher presets and switch list.** Your play folder, profiles, settings and saves stay as they are. Because shader optimizer bugs were fixed, the first launch rebuilds translated shaders once.

### Beer RR and Ray Reconstruction

- **Fixed RR guide decode descriptor alignment.** Fixed an off-by-one descriptor heap bug (`VIEWS = 11`, UAVs at slots `6..10`) that previously overwrote `t5` and shifted diffuse albedo, normals/roughness, specular albedo and hit distance outputs.
- **Environment BRDF specular albedo by default (`LARP_RR_SPEC_ALBEDO`).** Uses larp-more-better v0.8.1's Environment BRDF fit and fixed camera projection scaling by default (`f0` remains available as opt-out).
- **InColor sanitization and reactive/firefly mask combine (`LARP_RR_SANITIZE_COLOR`, `LARP_DLSS_RR_MASK`).** Clamps NaN/Inf/negative HDR values before NGX and combines the title's reactive mask, transparency/composition mask and a 3×3 HDR firefly guard into `DLSS.Input.Bias.Current.Color.Mask` by default.
- **Correct NGX exposure contract, Preset F and 32-phase jitter floor (`LARP_DLSS_JITTER_32`).** Stops setting `DLSS_AUTO_EXPOSURE` alongside `ExposureTexture` on Ray Reconstruction, maps default RR preset to Preset F on NVIDIA drivers ≥ 580 (`E` below), and raises the RR jitter phase floor to 32.
- **G-buffer pairing and water/glass surface guide recovery.** Pairs G-buffers to the dispatch's `(motion_vectors, depth)` with explicit guide barrier bracketing, fixes direct-list `ring_miss` and cross-list layout drops for water/glass surfaces, and skips `LARP_FULL_REFLECTIONS` table patching with a warning when Beer RR raw is requested.

### Shader compiler, GPU and stability

- **Shader optimizer correctness.** Preserves live WAR TGSM barriers in `optimize_tgsm_barriers` (`LARP_WAVEC_BARRIERS`), checks operand uniformity before promoting `cbufferLoadLegacy` / `createHandleFromBinding` in `promote_uniform_registers` (`LARP_REG_OPT`), guards negative-constant `-0.0` sign flips in `simplify_finite_legacy_muls`, checks the 32 KiB TGSM cap in `LARP_EXCHANGE_BANKS`, and includes `host_is_amd` in the shader cache key.
- **Visual and sampler cleanup.** Defaults `LARP_SAMPLER_UPSCALER_BIAS` off (opt-in `1`) to avoid unvalidated aggressive LOD bias shimmer, and removes broken `LARP_FINITE_BLOOM` and `LARP_SHARPEN_HDR_HIGHLIGHTS`.
- **GPU and HLE fixes.** Fixes Streamline start-skip generator detection, cold-PSO TOCTOU eviction race, DXCache startup probe and pressure-trim locking, FSR early-exit history reset, `LARP_MFG_BUILTIN=0` capping external MFG DLLs, `present_policy` effective FG gating, `HostList` prelude snapshot reuse, F10 overlay key guard, `waits.rs` critical-section headroom hook, and DirectStorage priority/switch parsing.

### Launcher and presets

- **Three clean presets with Beer RR built in.** Replaces conflicting preset controls (`Speed or looks` removed) with **Low**, **Balanced**, and **Ultra** — with **Beer RR crisp reflections** included in **Balanced** and **Ultra** (enforcing `LARP_ALIAS_SHARE=0` and clearing `LARP_FULL_REFLECTIONS`, while preserving Streamline/FG choices and avoiding `settings.ini` override banners).
- **Clean dark window frame.** Sets Windows 11 dark frame / borderless DWM attributes and dark background erase to eliminate bright white border lines on the launcher window.
- **Progressive disclosure on Switches.** Shows the ~80 curated player settings by default and tucks ~370 internal developer/rollback switches behind a **Developer** filter pill (always revealed when modified or searched via Search / `Ctrl+K`). Fixes duplicate `Swap chain buffers` labels and cleans duplicate/dead entries in `launch.ps1`.

Keep your current play folder. The update preserves your profiles, settings and saves. See [all switches](https://github.com/Kam471/Causeway/blob/v2.15.0/docs/switches.md).

[Port notes](https://github.com/Kam471/Causeway/blob/v2.15.0/docs/port-notes.md) - [Switches](https://github.com/Kam471/Causeway/blob/v2.15.0/docs/switches.md) - [Credits](https://github.com/Kam471/Causeway/blob/v2.15.0/CREDITS.md)
