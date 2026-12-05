# Overnight leads: fps and long-session memory (2026-12-05)

Cloud research only. Nothing below was run in the game or measured on the 5070 Ti. Other forks' numbers are theirs, on their hardware.
The new switches are on PR 3 (this branch). All off by default; Play-Wide starts as before.

## Short version

- **Best fps lead:** `VICTORY_HOST_FLOAT=1`, ported tonight. It is the one change in any fork aimed at the title's own shader time, which is where our 34 ms goes. It replaces the old lead 1 (`HOST_RDNA` + `RDNA_FLOAT=2`), because it includes the legacy-product rewrite with the exact zero sign.
- **Memory:** run one 40 min diagnostic drive first (recipe below), then try `VICTORY_HW_RT_BLAS_GUARD=1`. The budget guard never touched ray-tracing memory, and the hang's last records were RT builds.
- **Ray Reconstruction:** feasible to probe, not yet to build. `VICTORY_PASS_PROBE=1` is stage 1: one drive says whether separate normal, roughness and albedo textures exist. RR costs more card time than DLSS SR, so it is a glass lead, not an fps lead.
- **SandBar arena (61 commits):** nothing cheap for a GPU-bound card. Most of it is CPU side or diagnostics.

## fps leads, ranked by gain for cost

| # | Lead | Size | Gain (theirs or a guess) | Risk | State |
|---|---|---|---|---|---|
| 1 | `VICTORY_HOST_FLOAT=1`: NVIDIA's native max/min/med3 and exact legacy products (VIctory-RTX 9bc4ee5 ← foxhound, Neo, corgi) | S, done | 3090 Ti 33.2 to 33.9 fps. 4070 SUPER: in 2 of 4 replays, pipelines -10 and -8 ms (a local-lights gather pass 5.0 to 1.2 ms, tiled lighting 4.1 to 0.2 ms) | picture: blotches or black ground. Bit-exact on 3080 Ti, 3090 Ti, 4080 and (their message) 5070 Ti | ported, off. Changes the cache key, so preload first |
| 2 | `VICTORY_RT_RESOLVE_CULL=1` (already in tree, never finished a drive) | none | fewer empty RT resolve ExecuteIndirects | reflections when turning into a street | untested |
| 3 | Darner translator pack (rig-lessons lead 3) | M | Darner's numbers on a 2080 Ti | translator | not started. Darner's host is blocked from the cloud (proxy 403); port from the PC |
| 4 | SandBar e89ad803 + 4d0f7c9e, shader writes stay on the card with RT (`HWRT_DIRECT`, `HWRT_CARD_WRITES`) | L, 3 conflict hunks in hwrt.rs | SandBar: no 16 to 18 ms CPU copy-back a frame (3080) | 1 device loss in 6 runs before their merge; RT lighting blinked in an earlier form | mostly CPU and PCIe. Card time gain is a guess |
| 5 | Barrier coalescing, `VICTORY_JOIN_BARRIERS` (MiniVI, ReVIctory) | M, 830 lines | no numbers published | a dropped barrier means a hang. MiniVI already fixed one wrong fold | CPU side; low for us |
| 6 | MiniVI translator passes (SimplifyCFG, LICM, InstCombine) | L, 4,700 lines | no numbers | high | ideas only for now |

Checked and dropped:
- xmem's upload buffer reuse (d7ee411): our `host/send.rs` already keeps spares by class and trims them.
- SandBar 9f7261d4 (21:05, readability cached by range; their Series S 12.3 to 14.2 fps): our `readable_len` already reads a byte per page instead of asking VirtualQuery (Darner 6dbe5dd), which is the same wait it removes.
- MiniVI `VICTORY_VIEW_EVICT`: it bounds the layer's own view tables in PC RAM, not card memory. Worth it only for the PC's commit charge.

Picture lead, not fps: ReVIctory PR 41 (`VICTORY_ROOT_REACH_KB`, from Zelbrad/VIda 471c423, about 100 lines in `shadow.rs`) fixes vehicles' black bodywork and missing panels. Port it if the owner sees that.

## Long-session memory leads, ranked

What the audit found in the code:
- The BLAS budget is 10 % of the card budget, so 1.45 GB here, and it counts only BLAS results. TLAS, scratch, instance buffers and BLASes pinned by TLASes in flight are outside it.
- BLAS compaction is never done.
- The budget guard frees mirror, texture-block and ready buffers only. It never touches RT, render targets or DLSS.
- Freed memory waits 64 submissions (`VICTORY_BURY_LAG`) with no byte counter.

| # | Lead | Size | Notes |
|---|---|---|---|
| 1 | One 40 min drive with `VICTORY_CARD_COUNT=1 VICTORY_HWRT_EVENTS=1 VICTORY_D3D12_DRED=light`. Compare "BLAS live/pinned" and "bytes freed past their fence" with the growth in "no counter names" | none | names what grows. Do it before more code |
| 2 | `VICTORY_HW_RT_BLAS_GUARD=1` with `VICTORY_BUDGET_GUARD=1` (BLAS budget 2/3 over the line, 1/2 far over), or `VICTORY_HW_RT_BLAS_BUDGET_MB=1024` | S, done | cost: rebuilds of BLASes named again |
| 3 | SandBar c6fe5a38 (mirror textures take only the levels read) | M | the PC session is porting it |
| 4 | MiniVI `VICTORY_VIEW_EVICT` (16241b7): caps placed-view shapes, retires idle views | M | candidate for "no counter names" if the drive shows descriptor or view growth |
| 5 | `VICTORY_BURY_LAG=16` (exists) | none | frees sooner. Risk: page faults on early frees, which is why it is 64 |
| 6 | Real BLAS compaction (postbuild size, then COMPACT copy) | L | commonly a large BLAS saving. No number here |
| 7 | SandBar `HOMES_EVICT` (280750ea), only with `VICTORY_PAGES_ON_CARD=1` | L, 10 conflict hunks | pages-on-card measured 24.3 fps here with 28 to 30 ms card time but went over budget. With evict it might keep the speed. A guess, and a big port |

## Ray Reconstruction (rr-plan stage 1), checked against Streamline's real headers

- These are verified from NVIDIA-RTX/Streamline main (2.14.16): feature id `kFeatureDLSS_RR = 1001`, `slDLSSDSetOptions`, and `DLSSDOptions` (mode, sizes, normalRoughnessMode, `worldToCameraView`, `cameraViewToWorld`). Evaluate is the same `slEvaluateFeature` we already call.
- Required inputs:
  - the noisy colour
  - depth and motion vectors
  - diffuse albedo
  - specular albedo
  - normals with roughness, packed in alpha or in a separate texture
- Strongly recommended: specular motion vectors or hit distance.
- Camera matrices are likely reachable from `streamline/fsr/camera.rs` (it already decodes view rotation and position from the velocity pass). Not checked for DLSS.
- Not verified:
  - whether the 2.14.16 zip ships `sl.dlss_d.dll` / `nvngx_dlssd.dll`
  - whether RR coexists with frame generation
  - RR's card cost
- Blocker: the reflections are traced at half the render size, and RR wants everything at render size. Stage 1 (`VICTORY_PASS_PROBE=1`, one drive) decides whether to go on.

## 01:30 check (2026-12-05)

- SandBar arena was rebased, with 3 new commits: trims released on their own thread, slot eviction backing off, and readable-cache remaps. All three are CPU-side card idle time, measured on a Series S profile with a 3080. Low value while our card is 96 % busy.
- SandBar main dropped `Play-MyRig.cmd`, `play-rig.ps1` and `docs/rig-launcher.md`, and moved to x86-64-v3 and Play-VIctory.cmd. Keep ours when merging main.
- ReVIctory, new tonight:
  - `VICTORY_LDS_BOUNDS` (34dcb01): we already have it, since 2026-11-27.
  - Page budgets scaled by card size (6261a70): unchanged above 9 GB.
  - `VICTORY_TEXTURE_MIP_DROP` (17d8931): drops top mip levels from placed texture copies. It cuts texture memory but costs sharpness, so it needs the owner's yes.
- VIctory-RTX, MiniVI and xmem: nothing new since 21:00.

## 06:30 check

- SandBar main, 03:58 to 05:05:
  - `VICTORY_CARD_WC_POOL=1795` and `VICTORY_POOL_LEAD_IN_PLACE=1`, set by default for its Series S profile.
  - `VICTORY_PLACED_NO_REFRESH=1`.
  - All of it is submitting-thread CPU time on a 3080. The pool move adds 0.7 GB of card memory, and SandBar keeps it off for Series X because that profile already fills the card. Wrong direction for us. `PLACED_NO_REFRESH` is cheap, but it only applies with card pools, which are off here.
  - SandBar also took the game's addresses out of its comments and docs. Merging main brings that in.
- ReVIctory 627da77 (2,100 lines, "VRAM/RAM leak fixes"):
  - Mostly bounds on the layer's own maps in PC RAM: partly-mapped texture views, warning maps.
  - A residency-priority helper for render targets and BVH heaps.
  - Worth a read on the PC for the commit charge. The card memory problem is not obviously in it.
- Nothing new in VIctory-RTX, MiniVI or xmem.

## Build

A release exe of this branch (raptorlake) was built on GitHub Actions: https://github.com/Kam471/Causeway/actions/runs/47419032160 (artifact victory-97488873). The PC session's own build after measuring is the one to install. The Build workflow now runs by hand only.

## Test order for the PC (each A, B, A, B; preload first)

1. Run the ignored test `cargo test -p victory-shader --lib host_forms_give_what_the_spelled_out_ones_give -- --ignored` on the 5070 Ti.
2. Preload with `VICTORY_HOST_FLOAT=1`. Then do 240 s drives against x-n11 at similar draw counts. Take sunset screenshots for blotches.
3. Run the 40 min memory diagnostic drive (memory lead 1).
4. Do a 40 min drive with `BUDGET_GUARD=1 HW_RT_BLAS_GUARD=1` against `own1.log`'s per-minute card memory and card time.
5. One drive with `VICTORY_PASS_PROBE=1`, and grep `pass probe`.
