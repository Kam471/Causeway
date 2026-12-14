# Causeway rig handoff: 2026-12-14 11:20 UTC

For a fresh session on the rig PC. It picks up the rig (game build) work. The launcher and upstream threads have their own state; the coordinator's notes are merged below.

## Read first
- `%USERPROFILE%\victory-rig\HANDOFF-1213.md`: the full log of 12-13 and the night of 12-14. It has every build, A/B number and decision.
- Memory: `%USERPROFILE%\.claude\projects\C--Users-kam-leonardo\memory\MEMORY.md`, with the rig rules: save safety, run hygiene, no routine screenshots, and helper models.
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

