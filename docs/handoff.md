# Causeway rig handoff: 2026-12-14 11:20 UTC

For a fresh session on the rig PC. It picks up the rig (game build) work. The launcher and upstream threads have their own state; the coordinator's notes are merged below.

## Read first
- `%USERPROFILE%\victory-rig\HANDOFF-1213.md`: the full log of 12-13 and the night of 12-14. It has every build, A/B number and decision.
- The previous agent's memory folder on the rig (save safety, run hygiene, no routine screenshots, helper models).
- Repo `github.com/Kam471/Causeway` (public). Working clone: `%USERPROFILE%\victory-rig\causeway-main`.

## Where things stand
- **Released:** v1.2.0, 12-14 01:26. That's game exe f6bd7fdb (kit 8; KEEP_WORLD_LOAD and TIMER_RES off) plus launcher 1.2.0. Launcher 1.3.0 was published at 10:19 by the launcher thread.
- **No game release until the owner says.**
- **Installed on the PC:** ab-1236 = v1.2.0 (`C:\GTA6\play\bin\larp-200-fix.exe`, f6bd7fdb). The daily script is `C:\GTA6\play\bin\launch-200-fix.ps1`; the launcher runs it. The rollback scripts in `C:\GTA6\play\bin` are named `Rollback-To-ab<N>.cmd`.
- **main = 61fed867 (pushed 11:20):**
  - kits 9, 10, 11 and 12, all default on;
  - host-DLL loading for VIrage (`apps/larp/src/host_dlls.rs`: LARP_LOAD_DLLS, VICTORY_LOAD_DLLS, KELVAROQ_LOAD_DLLS; unset does nothing; LARP_HOST_DLLS=0 ignores them);
  - LARP_MODS_ONLY=1 (`apps/larp/src/mods.rs`), for the launcher's weather mod: the mods folder without meaning multiplayer;
  - one test fix in kit 12 (`placement.rs`: three slow cores is too few).
  - Kits 10 to 12 are not yet measured on the rig.
- **Exes in `%USERPROFILE%\victory-rig\ab-1209\`:**

  | Exe | sha (first 16) | What it is |
  |---|---|---|
  | larp-ab1236.exe | f6bd7fdb | v1.2.0 |
  | larp-ab1237.exe | e022c9e1 | plus kit 9 |
  | larp-ab1239.exe | cf388a93 | kits 9-12 + host DLLs |
  | larp-ab1240.exe | 1fc0b09a | the same + MODS_ONLY = main's game code |
  | larp-vbase.exe | 895c2f3b | v1.2.0 code + host DLLs only, the VIrage baseline |

- **Install a build:** `pwsh -File %USERPROFILE%\victory-rig\ab-1209\install.ps1 -New abNNNN -Old abMMMM`. It needs `larp-abNNNN.exe` in ab-1209, backs up data and writes the rollback cmd. Never install while larp-200-fix or game_scarlett is running.
- **Build:** in `causeway-main`, run `LARP_TITLE_DATA='%USERPROFILE%\victory-rig\title-data-ab1230\title-data' CARGO_TARGET_DIR=<clone>\target-rel cargo build --locked --release -p larp`.
- **Tests (stub):** `env -u LARP_TITLE_DATA CARGO_TARGET_DIR=<clone>\target-stub cargo test --locked --release --workspace --exclude larp-loader --exclude xtask`. Last run: 1054 passed, 0 failed.
- **Before a push:**
  - scan the diff for title-data values;
  - `cargo xtask policy` fails only on the untracked target-* folders.

## Running and queued tests (detached; they survive a session drop)
The log is `%USERPROFILE%\victory-rig\ab-1209\ct-seq.txt`, with start/END lines and `CTnn DONE` markers.
1. **ct49 (running, done ~12:30):** VIrage A/B, 4+4: `v2kA1-4` = ab1240 (kits 9-12) vs `v2kB1-4` = vbase.
2. **ct50 (queued, starts after "CT49 DONE", ~1 h 40 min):** the reddit claims, 3 rounds on vbase.
   - `v3D` = default (game TAA auto-off under DLSS, VRS off);
   - `v3V` = VRS on (title settings `%USERPROFILE%\victory-rig\virage-study\ts-vrs`);
   - `v3T` = `LARP_KEEP_GAME_TAA=1` (the game's TAA back on alongside DLSS).
   - Round 1 takes stills at each pass's "quarter" checkpoint: `%USERPROFILE%\victory-rig\virage-runs\shot-v3*-p<N>.png`. Eye-check the trees: checkerboard foliage means jitter or TAA is missing.
3. **Summaries:** `python -I %USERPROFILE%\victory-rig\virage-study\vsum.py v2k` (or `v3`). It prints per-run fps, p50/p95/p99 and group medians.
4. **Decide:**
   - Kits 9-12: keep them on unless A is clearly worse over 4+4. If a group looks worse, split it by switch, the same way kit 8 was split (see HANDOFF-1213).
   - Report the TAA/VRS numbers and stills to the owner. On Causeway the game's TAA is already off by default whenever DLSS, FSR or RR upscales (`crates/larp-game/src/settings.rs`, the "taa" row).

## VIrage (owner's pick for repeatable A/B)
- Source: `%USERPROFILE%\victory-rig\virage-study\src` (github.com/VIrage-bench/VIrage, MIT, 649213c). Tools are built from source in `src\local\tools`.
- It pins ScriptHook VI (modpapi, bfb9a3e3); its source was scanned: no network calls, only a crash-helper process.
- Rig wrapper: `pwsh -File %USERPROFILE%\victory-rig\virage-study\virage-run.ps1 -Tag <tag> -Exe <larp exe> [-ExtraEnv 'K=V',...] [-TitleSettings <folder>] [-Shots]`.
  - It copies the exe in as larp-200-fix.exe and restores the old one afterwards.
  - It takes the daily script's LARP_ lines and sets LARP_VISE=0 (VISE is a script hook: no other hook may load in the same run).
  - Save: the frozen save `%USERPROFILE%\victory-rig\rt-ab\data-frozen-1209`. Cache: `C:\GTA6\play\cache-1209`.
  - Output: `%USERPROFILE%\victory-rig\virage-runs\<tag>.out.txt`, plus a run folder holding `run.json`, whose summary is `fps_mean` and p50/p95/p99.
- One reference run is 6 zones in about 10 minutes. The first run (ab1239) gave 103.2 fps presented (4x FG), p99 29.2 ms, all 6 passes complete.
- The exe must have host-DLL loading, so v1.2.0 itself cannot run VIrage: use larp-vbase.exe as its stand-in.
- Not supported: VIrage's camera nudge goes through VICTORY_KEYS_FILE, a keyboard replay larp doesn't have. The runs completed anyway.

## Open todos
- Read ct49 and ct50, report to the owner (short; numbers and stills), and decide the kit switches.
- Kit 12 by-hash shader replacements (Tequila's RT shadow fixes): /mnt/project-files/gpu-levers/ports-1218/by-hash/k12. These are local only and never go in git. They weren't in the project files listing at 09:40; check again, then eye-check them.
- Launcher 1.3.1 (weather toggle) waits for a PC pause to rebuild and publish (launcher thread). Its env for the run: LARP_MODS_ONLY=1, LARP_MODS=play\mods-weather, LARP_WEATHER_FIX=0. Don't set LARP_NATIVE_MODS.
- Upstream: watch recompdev/tequila for 0.3.0. The full 36-fork audit is /mnt/project-files/upstream/audit-36-1214.md.
- "Playing as" presence: the title asks only for an achievements token while offline (logged once per service, `xbox service asked for:`). It never sets rich presence offline, so the launcher uses its own status.

## Coordinator notes (merged)
### Owner rules
- Push only to Kam471/Causeway main, fast-forward, never force. Nothing posted on other repos or services unless asked.
- Every port goes behind a switch, default ON unless measured worse, broken or a matter of taste; 0/off restores. List every off switch with its measured reason. Credit sources (unlicensed scene repos count as GPL-3.0).
- Run A,B,A,B, never one run. 3+3 can show a false ~3 fps gap, so confirm with 5+5 (or VIrage) before turning anything off.
- Never claim a bottleneck without a measurement.
- Never public: real game files, assets or copyrighted material. Hashes and addresses are fine. Title data stays out of git; releases ship the full larp.exe (the owner's call).
- Never run saves-back.sh by hand. Test drives stop on input, so the owner stays off the PC during them.
- Product UI uses normal capitalisation. Helper models: Muse Ember (opencode, free), DeepSeek 4.1 Flash, Gemini Neon/Hydrogen sparingly.
- While the owner is away: a short status about every hour.
- Ask before anything paid. The online backend is the owner's Cloudflare free tier.

### Key facts
- PC: i7-14700KF, RTX 5070 Ti, 5120x1440. Game and play folders are in C:\GTA6 (game\, play\, release\). The launcher is installed in C:\Program Files\Causeway.
- Measured wins: 4x FG, RT_PRESET=fast (+16%), DLSS preset K (+15%), SL_BUFFERS=2, VISE on. FG needs Reflex on.
- Multiplayer: sixm runs under the hood, hidden. Co-op weather is decided by the sixm server. Still open: sixm's 15 s "loaded" note needs our own sixm build.
- Discord app ids: Causeway 1581761074414358620, GTA VI 1581761718328229910. The owner still needs to upload the art assets (logo, seriesx, seriess, host, guest).
- Kits: /mnt/project-files/gpu-levers/ports-1214 (kit 8) to ports-1218 (kit 12). Local copies are in %USERPROFILE%\victory-rig\gpu-levers\.



## Update 14:55 UTC
- **Launcher 1.3.1 published 14:21 UTC:** tag v1.3.1 and main = c1e4a009. Release v1.3.1 (launcher-only: setup sha256 6D026B24...59A0B8 + SHA256SUMS). Tests: npm 115 pass, cargo 121 pass. Manual release first, then main fast-forwarded.
- **ct53:** resumed 13:59. One default round contaminated and excluded; VRS and game-TAA rounds complete; the first two kits A/B rounds contaminated by background CPU bursts from the agent tooling. No valid frame-generation-on kits round yet. ct49 stands: kits 9-12 even vs baseline (34.2 vs 34.4 base fps, p99 equal).
- **Branch rig/ab-1241** has applied, not yet built or tested: hardened package scripts (server stop on throw, env clearing, build tag on both exe names, single-instance mutex), launcher fixes (explicit 0/off for multiplayer off, stale invite reset, firewall targets sixm-server.exe, save-send guard, variable weather path and scan fixes), layer fixes (settings re-read before save, co-op log UTF-8 and atomic status write, mods log gating).
- **larp-more-better v0.4.1 source reviewed** (different fork base, GPL-3.0-or-later): portable candidates queued after the deliverable (audio device floor and priority, shader IO FP16 fix, subrender worker scaling).


## Update 15:28 UTC
- CT53 DONE with a valid FG-on pair: kits 9-12 build 109.6 fps, p50 8.81 ms, p99 27.90 vs baseline 108.4 fps, p50 8.88, p99 28.14 (n=1 each; gate passes). Three rounds excluded as contaminated.
- Neon launcher review found three regressions in the uncommitted hardening diff; all fixed with unit tests. Layer tests exit 0, launcher npm 115 pass, launcher cargo 123 pass. Layer ab1241 built (sha256 e43094ac...), installed with rollback to ab1236, hardened multiplayer.ps1 installed with backup.
- Launcher 1.3.2 adds real upscaler/ray-tracing choices, honest settings copy, low-end autoset tuning, CPU instruction check, inverted pill fix, stay-offline guards for thumbnails and achievement icons, baseline x86-64 launcher build, and docs updates. NSIS bundle building.


## Update 15:40 UTC
- Launcher 1.3.2 rebuilt after a second Gemini 4 Neon review (deep-dive-8\agy-review2-neon-xhigh.md): Cargo override now non-empty rustflags target-cpu=x86-64 (empty list fell back to x86-64-v3); LARP_KEPT_MIPS_MB has unset Auto (number field can clear to auto, stateText prints Auto without MB); removed the Lighter RT quick pill and fixed Frame generation row reading new generator values (streamline only when value is streamline); About network copy no longer claims Stay offline stops add-on downloads; achievement icons load cached pictures offline (download false); stale SL_BUFFERS/NATIVE_MODS impact text, launch.ps1 kept-mips comment and docs/switches LARP_UPSCALER row fixed.
- Tests: launcher npm 115 pass, npm run build pass; launcher cargo test --release rerun after baseline rebuild; layer tests exit 0 earlier. Host multiplayer smoke mp1241 passed: game 362 s exit 0, sixm server up, host joined, 3 shots, 1 logged exception, exe and sixm profile restored (clean=True exeRestored=True).
- Final launcher 1.3.2 bundle: Causeway_1.3.2_x64-setup.exe 3,574,162 bytes sha256 fac9d406100a0855e68eb913ab0650492a2fc578551b0c2602e2ab9d00466529 (up132 + SHA256SUMS + notes132.md).


## Update 16:20 UTC
- Branch rig/v14 merged: launcher 1.4 work (conditional one-line-if parser + Safe Start release-shape fix, settings.ini override banner and one-click reset with backup, AMD/Intel driver cache dirs and HAGS/nvprofile wording, FSR version/exposure rows, friend Join build guard, backup pruning), layer SAVE_WRITER port from soggybiscot 14dec behind LARP_SAVE_WRITER (default off), experimental NVIDIA Reflex 2 Frame Warp adapted from Vodka v0.7.2 behind LARP_FRAME_WARP (default off, direct present path only, user-supplied nvngx_latewarp.dll, FG combination disabled), layer ports RT_REFIT_LEASE (OP-lite, on), SMALL_CARD_HEAPS (Des and Shy pack design, on), LARP_SOFT_RT/LARP_ALLOW_NO_RT gate (gleb4456), CPUID/XGETBV guard + delay-loaded XInput (larp-more-better), and extras view slack, kept-over drop, one-tap point samplers, F9 drops/misses row, water clear default, alias share opt-in, medium texture heaps (Gimzzy V4.8 / Legend v0.3 / CNF v1.0.10).
- Validation on merged rig/v14: launcher npm test 125 pass, npm run build pass, cargo test --release 145 pass; layer cargo test --locked --release --workspace (exclude larp-loader/xtask) exit 0, cargo build --locked --release -p larp exit 0; launch.ps1 parser 0 errors, 278 CRLF. Launcher 1.4.0 setup built 3,601,349 bytes sha256 86efe74cfaf1a2a5aa37609e9ebc009345aa582aa9e4ab2fc4ea968531bf99aa. Combined layer exe larp-v14.exe 19,848,192 bytes sha256 d490b441cd0aaff816ac681147b62937caf5606194d50e84123d223d4bb68afa, installed as bin\larp-200-fix.exe marker v14 with rollback to ab1241 and data backup data-before-v14-20261214-1619.
- Not measured in game: Frame Warp (no nvngx_latewarp.dll on this machine), SAVE_WRITER, RT_REFIT_LEASE, SMALL_CARD_HEAPS, SOFT_RT gate. Runtime check with LARP_FRAME_WARP=on in progress. Upstream watch reports in deep-dive-11\watch-*.md (Vodka v0.7.2 unchanged; OP-lite exp/reflex-margin watch; larpcity main Dec 14 has new RT barrier/range commits not in our SandBar base).
