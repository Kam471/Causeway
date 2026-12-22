## Causeway 2.16.0 - Layer v70

**Causeway 2.16.0 / layer v70 ports five generic DXIL shader optimizer passes for higher GPU throughput, lock-free 64 KiB buffer radix lookup, ReBAR 4 MiB direct-slab uploads, opt-in cold shader-cache RAM trimming, AMD FidelityFX CAS default sharpening, Windows HDR auto-toggle, and decoupled DLSS Super Resolution reactive mask support from larp-more-better v0.8.1.** Your play folder, profiles, settings and saves stay as they are. **Note:** Because five new DXIL shader optimizer passes are active by default, the first launch after upgrading from v69 will rebuild translated shaders once.

### DXIL Shader Optimizer (GPU Throughput & Lower Register Pressure)

- **Raw-buffer alignment and vectorization (`LARP_LOAD_VEC`).** Propagates proven 8/16-byte alignment on `rawBufferLoad`/`rawBufferStore` and coalesces contiguous `+4` scalar `rawBufferLoad.f32` instructions into `v2`/`v3`/`v4` vector loads.
- **Zero-ULP PHI-forwarder folding and cbuffer-row fusion (`LARP_PHI_FORWARDERS`, `LARP_FUSE_CBV_ROWS`).** Collapses trivial empty pass-through PHI blocks and fuses matching scalar constant-buffer row loads across all shaders.
- **High-pressure CBV rematerialization and local latency scheduling (`LARP_CBV_REMAT`, `LARP_LOCAL_SCHED`).** Rematerializes host constant-buffer and constant-offset integer loads near their uses in heavy shaders (`>= 120` live registers, loop-guarded) to cut register spills, and runs intra-block latency-aware load/ALU scheduling (`>= 64` instructions) with narrowing sinks.

### CPU Draw Path & Memory Efficiency

- **Lock-free 2-level 64 KiB buffer radix table (`LARP_BUFFER_RADIX`).** Replaces contended buffer-table map locks on the draw/compute hot path with a lock-free `256 × 65,536` atomic page table, monotonic epoch check, and thread-local `Weak` cache.
- **ReBAR 4 MiB `GPU_UPLOAD` direct-slab sub-allocator (`LARP_FED_DIRECT`, `LARP_REBAR_UPLOADED`).** Sub-allocates small fed buffers (up to 48 KiB) in shared 4 MiB D3D12 `GPU_UPLOAD` slabs automatically on GPUs under 16 GiB VRAM (including 16 GB cards), with clean copy-slab/committed fallback and automatic per-sweep reclamation.
- **Opt-in incremental shader-cache working-set trimmer (`LARP_RAM_TRIM`).** Periodically runs `VirtualUnlock` over cold mapped NVIDIA shader-cache pages in `4 MiB` slices (`<= 2 ms` budget per sweep) once pipelines finish compiling to reduce system RAM usage when enabled.

### Picture Quality & HDR

- **AMD FidelityFX CAS default sharpening (`LARP_CAS_SHARPEN`).** Defaults upscaler sharpening to AMD CAS when `LARP_SHARPEN_MODE` is unset (`0`/`off` restores NIS; explicit `LARP_SHARPEN_MODE` still takes precedence), preserving HDR safety and idle trimming.
- **Automatic Windows HDR toggle (`LARP_HDR_AUTO`).** When `LARP_HDR=1`, automatically switches Windows HDR on for the chosen monitor (`LARP_MONITOR`, else primary) before swap-chain creation if supported and currently off, and restores SDR on exit only if this run turned it on.
- **Decoupled DLSS Super Resolution reactive mask (`LARP_DLSS_REACTIVE`) & `LARP_RR_PRESET` alias.** Opt-in §3.15 binary reactive/transparency mask binding for DLSS-SR (`1` for Preset F, `force` for any preset) independent of Ray Reconstruction's `LARP_DLSS_RR_MASK`, plus `LARP_RR_PRESET` compatibility fallback for `LARP_DLSS_RR_PRESET`.

Keep your current play folder. The update preserves your profiles, settings and saves. See [all switches](https://github.com/Kam471/Causeway/blob/v2.16.0/docs/switches.md).

[Port notes](https://github.com/Kam471/Causeway/blob/v2.16.0/docs/port-notes.md) - [Switches](https://github.com/Kam471/Causeway/blob/v2.16.0/docs/switches.md) - [Credits](https://github.com/Kam471/Causeway/blob/v2.16.0/CREDITS.md)
