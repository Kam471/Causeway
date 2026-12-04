# DLSS Ray Reconstruction for the glass: a plan

The owner's glass and window reflections look soft and grainy with ray tracing on. The title traces reflections at
half of the DLSS render size (1280x360 at DLSS Performance on 5120x1440) and denoises them with its own temporal
pass. DLSS Ray Reconstruction (RR, Streamline's `sl.dlss_d`) replaces such a denoiser and does the upscaling too.
This page is a research plan from 2026-12-04. Nothing in it is built or measured yet.

Facts checked on the reference PC on 2026-12-04:

- **The RR files are missing.** The installed Streamline 2.14.16 has `sl.dlss.dll`, `sl.dlss_g.dll`, `sl.reflex.dll`,
  `sl.pcl.dll` and the NGX DLLs for DLSS and frame generation, but no `sl.dlss_d.dll` or `nvngx_dlssd.dll`.
  `scripts/get-nvidia-sdks.ps1` fetches a fixed list of files, so adding the two names to that list would fetch them,
  if the 2.14.16 zip ships them (not checked).
- **The driver already has RR models.** NVIDIA's model store (`%ProgramData%\NVIDIA\NGX\models\dlssd`) holds seven
  versions.
- **No Streamline headers are on disk.** Every RR struct and option name below comes from memory, not from a header
  on this PC: read `sl_dlss_d.h` and NVIDIA's RR programming guide from the SDK zip before writing code.
- Our layer binds only DLSS super resolution, Reflex, PCL and frame generation
  (`crates/victory-gpu/src/streamline/abi.rs`, `FEATURE_*`).
- **The title passes no camera matrices** (`streamline/plan.rs`, `constants`): the projection is built from the field
  of view; the camera stands at the origin.

## What RR needs, and what we have

| RR input (from memory) | Where it would come from | State |
|---|---|---|
| Output colour, depth, motion vectors | the title's FidelityFX upscale dispatch, as DLSS super resolution uses today | have |
| Noisy input colour, before the title's denoise | a new capture point before the title's reflection temporal pass | to find |
| Normals and roughness | the title's G-buffer; its layout is not described anywhere in the repo | unknown |
| Diffuse and specular albedo | the G-buffer, or lighting constants | unknown |
| Camera matrices (view, projection, previous) | the title's own constant buffers | to find |
| Specular hit distance or specular motion vectors (strongly recommended) | the title's ray-tracing resolve, if it makes them | unknown |

The colour at the FidelityFX dispatch is already denoised and composited. Fed to RR as its "noisy input", RR could
only upscale, likely worse than super resolution. Real RR has to run where the reflections are still noisy, with the
title's own reflection denoise skipped.

The reflection rays are inline ray queries inside ordinary compute dispatches (`hwrt.rs`). So passes are recognised
at pipeline creation by container role names (`ambient::role`, stamped in `pipeline.rs`). They are hooked at dispatch
in `draw.rs`, where the ambient stand-ins already read the bound root tables. A new role name needs no shader hash.

## Stages (each behind a switch; unset keeps today's behaviour)

0. **Detect (S, low risk).** Add RR's feature id; under `VICTORY_DLSS_RR_PROBE=1`, load the plugin and log whether
   RR is supported, beside the DLSS and frame-generation lines; add it to `victory upscaler-check`. Add an opt-in to
   `get-nvidia-sdks.ps1` for the two DLLs (ask the owner before fetching).
1. **Observe the G-buffer first (S-M, low risk). This is the cheapest decisive experiment.** Under an off-by-default
   switch, at the `draw.rs` role hook, log once a second the formats, sizes and bind slots of the textures that the
   reflection-resolve and temporal-denoise passes read and write. Log no pixels and no hashes. One drive answers
   whether separate normal, roughness and albedo textures and a separable noisy reflection exist. If they do not, RR
   is not feasible without heavy work: stop there.
2. **RR in place of super resolution (M-L, medium risk).** `VICTORY_DLSS_RR=1` calls RR at the FidelityFX dispatch
   with stand-in normals and albedo. It proves the plugin, tags, states and frame-generation coexistence, but will
   not improve reflections. Fall back to super resolution on any RR error.
3. **Real inputs (L, high risk).** Convert the title's G-buffer to RR's packing in a compute pass of ours, and find
   the camera matrices. Check them with a depth-reprojection overlay.
4. **Noisy colour and skip the title's denoise (L, high risk).** Tag the pre-denoise reflection colour as RR's input,
   and skip the title's reflection temporal pass for that frame (`VICTORY_DLSS_RR_SKIP=0` restores it).
   Measure glass on the same save and view: RR on and off, frame generation on and off, frame time. RR costs more card
   time than super resolution.

## If RR is not feasible

- Darner's post-DLSS sharpen (`DARNER_SHARPEN`, CAS or NIS, GPL-3.0) sharpens the whole frame. It cannot remove
  reflection grain, and it amplifies it.
- A higher DLSS mode: `Play-Wide-Balanced.cmd` (about 1 fps) and `Play-Wide-Quality.cmd` (about 2 fps), measured
  on 2026-12-04, see [rig-lessons.md](rig-lessons.md).
