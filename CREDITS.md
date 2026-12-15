# Credits

Causeway is other people's work put together. This page lists every project it takes code from,
every project it took ideas from, and the tools it leans on. If something of yours is here and the
credit is wrong or missing, open an issue.

Each port in the layer names its source in the commit message and in a comment beside the code, and
each one sits behind its own switch. The launcher's own list, file by file, is in
[launcher/CREDITS.md](launcher/CREDITS.md).

## Code in this repository

| Project | By | Licence | What Causeway uses |
|---|---|---|---|
| [VIctory](https://github.com/Marvisak/VIctory) | Marvisak and contributors | GPL-3.0-or-later | The base of the layer: loader, runtime services, Direct3D 12 back end, shader recompiler |
| [larp (CNF build)](https://github.com/larpcity/larp) | cnf, larpcity and contributors | GPL-3.0-or-later | The VIctory fork the layer is built on; later fixes ported from its main branch (host float forms, Reflex sleep skip, the community overlay and menu look, the 10-language catalogue, the warm-manifest launcher/host exemptions and high-RAM world-load tiers of 729379e1/79b713e0, the console-control orderly shutdown of 6d00aae1, the placed-texture allocator and hosted-texture retry of 47207067 adapted by PR #4950, saurabhbhoir456 with vanya890, and the DRED enhanced-barrier in-flight window of d7baab88 by PR #6826, Dr.Jumbled, the fence wait latch of PR #6859 by ExzoTikStyle, and the descriptor host-heap retry of PR #4942, saurabhbhoir456, and the subrender strict install of PR #6860, ExzoTikStyle (adapted behind `LARP_SUBRENDER_STRICT`), the pieces BVH index-count guard of PR #6856 and the pieces upload-byte accounting of PR #6855, ExzoTikStyle (adapted behind `LARP_BVH_INDEX_GUARD` / `LARP_PIECES_UPLOAD_ACCOUNT`), and the fast-turn motion-vector camera-turn cap removal of PR #3362 (moistman7, from SASKOMANDO's SAS CNF LARP LAUNCHER recording; GPL-3.0-or-later, adapted behind `LARP_FAST_TURN_MV`); all GPL-3.0-or-later, adapted not cherry-picked) |
| GIMZZY build of larp | GIMZZY | GPL-3.0-or-later, with a 7(b) attribution term ([COPYRIGHT-GIMZZY.txt](COPYRIGHT-GIMZZY.txt)) | The layer tree this repository starts from: audio, 1440p, water and shadow fixes, Streamline frame generation, fullscreen, keyboard layout, drive mode. No public repository; the source came with the build |
| [Darner](https://git.gtahub.st/TrustNo1/Darner) | TrustNo1 and contributors | GPL-3.0 | Streamline frame generation, mouse look, mouse buttons and key prompts (through GIMZZY), the keyboard and mouse bindings, map and menu hooks, the PS5 haptics path; key press strength (commits 7ddf6d7 and de4dd7a, merged in b60715f, trustno1-coder, GPL-3.0-or-later); RR guide experiments (reactive mask guide from Vodka 08aa0a4, signed-NoV moire fix from Vodka 8c65543) |
| [VODKA](https://github.com/skuza-oss/vodka) | skuza and contributors | GPL-3.0-or-later | The launcher's base (window shell, themes, icons, Tauri layout, PC setup checks); in the layer: live button prompts, held CPU clocks, frame-wait spin, HDR metadata, depth pipeline wait, arena keep, pager backoff, one call for helper lists; VODKA v0.7.4 pickups (24c529a, 4d323f0): the replay dirty-setter fast thunk (`LARP_REPLAY_DIRTY_FAST`), safecopy step tracking only in diagnostics builds (adapted from larpcity/larp#1260), and the descriptor record read yield/sleep retune (`LARP_DESC_SPIN_YIELD`; predecessor 2048-spin budget from larpcity/larp#1419); the card-constants scoped copy barriers (`LARP_CARD_BARRIERS`, 17b0a51 + 7e11294) and the direct descriptor-write table epoch (`LARP_DESC_TABLE_EPOCH`, 24c529a); the Alt+Enter DXGI factory hardening and exclusive-fullscreen recovery (`LARP_ALTENTER_FIX`, 30e05ef, adapted from Beer-by-Foxhound b001b2f, GPL-3.0-or-later); the a99e7d9/24c529a micro-bundle: draw span joining in place, SGD5 exact reserve, mip-drop coalescing, upscaler-missing detail, and FFX/FSR device-removed guards (a99e7d9), plus heapfeed lock timing only in diagnostics builds (no switches; pure/compile-time/diagnostic fixes) |
| [VODKA](https://github.com/skuza-oss/vodka) v0.7.2 Frame Warp, [vodka-fw](https://github.com/tomk134/vodka-fw) (v0.7.0-fw4, 02792df) | skuza-oss and Vodka contributors; tomk134 | GPL-3.0-or-later | Experimental NVIDIA Reflex 2 Frame Warp (`LARP_FRAME_WARP`, off by default): `crates/larp-gpu/src/framewarp.rs` and `framewarp/` (look/pad input watermarks, online camera calibration, orbit inference, edge-pad shader, NGX Feature 15 backend); camera tuning from vodka-fw (orbit 0, stick pitch 0 and mirrored edge margin 96 defaults, tomk134 build 5; each `LARP_FRAME_WARP_*` variable still overrides); the frame-generation combination (warped HUD-less picture tagged for Streamline DLSS-G, rotation-field path behind `LARP_FRAME_WARP_FG_FIELD`) from VODKA v0.7.2, on by default from vodka-fw build 5 (`LARP_FRAME_WARP_WITH_FG=0` rolls back to FG-off only; the rotation distortion field is likewise on by default from vodka-fw build 5, `LARP_FRAME_WARP_FG_FIELD=0` rolls back to the un-fielded warp). Predictor v2 from VODKA 58888e2, adapted from tomk134/vodka-fw Build 21 (0ede3b2) and the chasmlol calibrator (GPL-3.0-or-later): adaptive camera-rate stick tracking, slow-pan mouse rate, even/span timing, slow_fade and eased calibrator trust behind `LARP_FRAME_WARP_PREDICTOR` (adaptive by default when Frame Warp runs, `legacy` restores the exact previous predictor). NGX Feature 15 contract notes from [chasmlol/reflex2-warp-lab](https://github.com/chasmlol/reflex2-warp-lab) (no code copied). `nvngx_latewarp.dll` is not included or distributed; the launcher can fetch the pinned 310.7 file from skuza-oss/vodka-runtimes (VODKA v0.7.5, 926b76c) into `play/bin/dlss/` only when the player presses its button in settings (never bundled, never required) |
| [DropItLikeItsHot](https://github.com/RicerBoy/DropItLikeItsHot) (DILIH) | RicerBoy and contributors | GPL-3.0 | Ray tracing preset (`LARP_RT_PRESET=fast`), write-combined page keep, mesh shader exact counts, shader loop and join clean-up, exit game in the pause menu, pad hides the cursor, photo mode, trigger strength, monitor pick, first person, audio gain and reverb |
| [Delusion](https://github.com/DelusionalWizard/Delusion) and [DelusionFix](https://github.com/DelusionalWizard/DelusionFix) | DelusionalWizard | GPL-3.0-or-later | View-finish guard, Reflex sleep skip, range-allocator lock, `v_interp_p2_f16` fix |
| [bandaid](https://github.com/dasidk/bandaid) | dasidk and contributors | GPL-3.0 | Mesh pipeline warm-up (`LARP_MESH_WARM`) |
| [LarpCeption](https://github.com/larpalpatin/LarpCeption) | larpalpatin | GPL-3.0 | Mip textures made on the DirectStorage worker (`LARP_MIPS_PRECREATE`) |
| [OceanDrive](https://oceanport.site/SpaYco/OceanDrive) | SpaYco | GPL-3.0-or-later | Early submit unlock, twin depth skip, batched ray tracing instance upload; launcher ideas (run history, presets, controller choice) |
| [thanos-larp](https://github.com/LovelyCrybaby/thanos-larp) | LovelyCrybaby | GPL-3.0 | Draw scratch reuse, inline root constants, barrier batching, buffer diffs (all off by default); launcher ideas (shader cache readout) |
| [SomeRandomGame](https://github.com/NoneNameDev/SomeRandomGame) | NoneNameDev | GPL-3.0 | Fed-heap copies with the lock released, time of day and weather steps in the settings menu |
| [gamingwithhomie/larp](https://github.com/gamingwithhomie/larp) | gamingwithhomie and contributors | GPL-3.0-or-later | Vehicle camera auto-centre, RAM speed check, `larp ziplogs`, MVFG frame generator ([CREDITS-HOMIE.txt](CREDITS-HOMIE.txt)) |
| [larp-weather-fix](https://github.com/sov87/larp-weather-fix) | sov87 | GPL-3.0 | Weather and seasons move again (`LARP_WEATHER_FIX`, through DILIH) |
| [Larp-Universal-Rain-Fix](https://github.com/KetcappDev/Larp-Universal-Rain-Fix) | KetcappDev | MIT | Rainy weather types given a preset that rains (`LARP_RAIN_FIX`) |
| larp-xmem | DekompileDisDih (Linux and AMD upstream: [lobomfz/VIctory-xmem](https://github.com/lobomfz/VIctory-xmem)); VISE 0.6.0 fixes by Tim-van-Oudheusden | GPL-3.0 | Shader wait budget for the newest frame; launcher start choices; VISE 0.6.0 status-box default and attach wait (f89a5870, 2ef0455b) |
| [clancy-larp](https://github.com/ka1qux/clancy-larp) | ka1qux | GPL-3.0 | Buffer-copy and streaming read fixes, barrier ranges that no longer wrap, unset constant views read zeros, vertex and index views cut to the host copy, recording thread priority |
| [LarpRTX](https://github.com/cixxwastaken/larp-rtx) | cixxwastaken, whysoparasocial, Lakanya | GPL-3.0 | Targeted barriers around the layer's own copies, memory windows kept clear of buffers the card took |
| [funk-larp](https://github.com/funkyraptorzz/funk-larp) | finn | GPL-3.0 | Heap feed fast path, mimalloc for the layer's own allocations (`LARP_HEAP`) |
| [GimzzyLarp](https://git.gtahub.st/gimzzy/GimzzyLarp) | GIMZZY and contributors | GPL-3.0-or-later | V4.8 view slack past buffer copies, kept-over-target mip drop, one-tap point sampler, medium texture heaps; water-clear default (GIMZZY V4) |
| [Legend](https://github.com/fixafail/Legend) | fixafail and contributors | GPL-3.0-or-later | v0.3.0 (4357d25) performance panel drops/misses integrity row, one-tap point sampler |
| [CNF Inevitable Build](https://git.gtahub.st/Thanontos/CNF-Inevitable-Build) | Thanontos, cnf and contributors | GPL-3.0-or-later | v1.0.10 (543cc28): water-clear default on, alias-share default off (after GIMZZY V4 via larp frontier) |
| [larp-duelsense](https://github.com/iPrintScreen/larp-duelsense) | iPrintScreen | GPL-3.0 | DualSense native HID: retried rumble and trigger writes, the player LED |
| [soggybiscot](https://git.gtahub.st/mackarelghost/soggybiscot) | mackarelghost and contributors | GPL-3.0-or-later | Save writer (`LARP_SAVE_WRITER`), from 14dec (build b124): commits on one FIFO writer thread, bounded queue, reads wait for issued commits, dead-writer fallback and exit drain; their `writer.rs` itself credits VCRR and jaxe's `ASYNC_SAVES` |
| [XCL](https://github.com/ivall/xcl) | ivall and contributors | GPL-2.0-only | Reference only: how the title behaves under another layer. No code copied |
| [OP-lite](https://git.gtahub.st/oplite/OP-lite) | oplite and contributors | GPL-3.0-or-later | RT refit lease (`LARP_RT_REFIT_LEASE`): an unfittable refit built in full in a range of the layer's own, refused refits keeping their standing structure, the layer's scratch, and the bounded refit counters; RR specular albedo as the pre-integrated environment BRDF (`LARP_RR_SPEC_ALBEDO=envbrdf`, aac3f7b) |
| larp-more-better v0.4.1 | larp-more-better contributors | GPL-3.0-or-later | CPUID/XGETBV startup CPU guard trimmed to x86-64-v3 (`apps/larp/src/cpu_guard.rs`), the `0xC000001D` / `0x4E4F4350` launch.ps1 messages, and delay-loaded XInput selection with the ViceHook proxy check (`mods::load_xinput`) |
| [gleb4456/LARP-no-rtx-fix](https://github.com/gleb4456/LARP-no-rtx-fix) | gleb4456 | GPL-3.0-or-later | `LARP_SOFT_RT` (skip the hardware RayQuery substitution so the walks run in the software emulation) and the no-DXR fail-fast gate: exit 78 on tier below 1.1 unless `LARP_ALLOW_NO_RT` or `LARP_SOFT_RT` |

## Ideas only, no code copied

| Project | By | Licence | What it gave |
|---|---|---|---|
| [Ignition](https://github.com/zro-zro-zro-zro/Ignition) | zro-zro-zro-zro | MIT | Crash help (exit codes and their meaning), play time, background picture, save details read from each slot's header (save format notes by ZeroNuxi), mission thumbnails (fetched from Ignition's repository at run time, not shipped) |
| [VIceStation](https://github.com/Nicknrss/VIceStation) | Nicknrss | GPL-3.0 | Driving the launcher with a controller, live session timer |
| [VI-Ultrawide](https://github.com/outcome/VI-Ultrawide) | outcome | none stated | The idea of a HUD shaped for 32:9 screens |
| [rickestrickster/larp](https://github.com/rickestrickster/larp) | rickestrickster | GPL-3.0 | Research: join wake, record-set guard, buffer counts for frame generation |
| [jaxe](https://git.gtahub.st/MrEikka/jaxe) | MrEikka | GPL-3.0 | Research: direct heap feed, barrier dedup; save writer idea (`ASYNC_SAVES`, carried by soggybiscot's writer) |
| larp research pack (December 14, 2026, v5) | Des and Shy | research notes, no code | Verified soggybiscot 14dec's SAVE_WRITER findings and gave the port checklist; credited with the pack's per-item credits kept |
| [furrVI-launcher](https://github.com/furrVIco/furrVI-launcher), [Kira-Launcher](https://github.com/realBritakee/Kira-Launcher), [GotTwoApples](https://github.com/TideOPL/GotTwoApples), [Meritline](https://github.com/iamdopamine/Meritline), [SumoNoir-Achievements](https://github.com/Sumo1433/SumoNoir-Achievements) | furrVIco, realBritakee, TideOPL, iamdopamine, Sumo1433 | GPL-3.0 (no licence stated counts as GPL-3.0 under the community rule) | Launcher ideas: onboarding, co-op invite flow, achievements |
| [hotscarlett](https://git.disroot.org/HotDaduska/hotscarlett) | HotDaduska | GPL-3.0 | Research only |
| [Parakeet](https://github.com/lowtidev/Parakeet) | lowtidev | GPL-3.0 | Research only |
| [dualsense-ps5-parity](https://github.com/Chris346logo/dualsense-ps5-parity) | Chris346logo | GPL-3.0 | A checklist for DualSense features against the PS5 |
| [SandBar](https://github.com/SandBar-developer/VIctory-SandBar), [foxhound](https://github.com/readmet3xt-lab/foxhound) | SandBar-developer, readmet3xt-lab | GPL-3.0 | The earlier Causeway (before 2026-12-09) was built on SandBar; its history is still in this repository |
| Causeway RR fallback investigation (deep-dive-13) | Causeway | Causeway-original, no code copied | Diagnosis of the brief per-dispatch Ray Reconstruction to Super Resolution fallbacks after pause/map transitions, and the opt-in LARP_RR_KEEP_LARGER_GBUFFER that keeps a fresh larger seen G-buffer over a transient smaller bind |
| Causeway FG stall recovery (deep-dive-13) | Causeway, from [larpcity/larp PR #6097](https://github.com/larpcity/larp/pull/6097) ideas | Causeway-original, no code copied | The tagged-gap (>100 ms) and refused-switch-on continuity resets (`LARP_SL_RESUME_RESET`) and the resize frame refresh and accounting clear (`LARP_SL_RESIZE_RESET`), plus the compact recovery counters on the running log line; Causeway's own stricter result-39 state acceptance, backoff and stuck-detector cadence are kept; the non-retaining OFF-before-ON rearm cycle (`LARP_SL_REARM_RELEASE`, default off) is likewise Causeway-original from the PR idea (no code copied), and the PR's present queue is not ported |
| larpcity/larp issue #6879 midframe wait bound | chrisohearn (Chris OHearn) | GPL-3.0-or-later | The bound formula (longest of the plain cap, four frame intervals, 250 ms) and fence+elapsed timeout log from issue #6879 / branch fix/refresh-midframe-wait (3f1a41e7), adapted to this tree's pace-from-made anchor behind LARP_SL_MIDFRAME_WAIT_BOUND; upstream's midframe pacer itself is not ported |
| Des and Shy larp research pack v5 | Des and Shy | research record, no code | `LARP_SMALL_CARD_HEAPS` design (32 MiB card heaps, a separate card kind for streamed geometry, the spare kept only while used and fitting the budget, 32 MiB texture heaps, 250 ms pressure unmap) and its measured -2.97 ms PRICED_WIN on their 8 GB laptop; half-wave reduce screening method |

## Add-ons the launcher can fetch

Not in this repository and not in the download. The launcher fetches them from their makers when
you turn on the switch that needs them, and each keeps its own licence.

| Project | By | Licence | What it does in Causeway |
|---|---|---|---|
| [sixm](https://github.com/traidy2222/sixm) | traidy2222 | GPL-3.0 | Experimental co-op with a friend: shared world, cars, traffic, radio, time and weather |
| [native-settings](https://git.gtahub.st/rdtg/native-settings) | Julian (rdtg) | GPL-3.0 | Causeway's settings inside the game's own Settings screen |
| [VISE](https://github.com/letilav0/VISE) | letilav0 | MIT | The loader native-settings runs in |

## Tools and runtime files

These are not part of this repository. Each keeps its own licence.

- NVIDIA [Streamline](https://github.com/NVIDIA-RTX/Streamline), DLSS and Reflex: loaded at run time from a folder you supply.
- AMD FidelityFX, SDL3 (zlib), the Microsoft D3D12 Agility SDK and the Visual C++ runtime: beside the layer in a package, under their own terms ([THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt)).
- D3D12 Memory Allocator and NVIDIA Image Scaling: in the source, with their licence files.
- [MFG Unlocker](https://github.com/dashdogy/MFG-Unlocker) by dashdogy (MIT): loaded if you add it, for frame generation on RTX 20 and 30 cards.
- [nvidiaProfileInspector](https://github.com/Orbmu2k/nvidiaProfileInspector) (MIT) and [PresentMon](https://github.com/GameTechDev/PresentMon) (MIT): used to set driver options and to measure frames while tuning. Not shipped.
- The Archivo font in the launcher: SIL Open Font License.
- Much of the merging, porting and testing was done with [Claude Code](https://claude.com/claude-code).
