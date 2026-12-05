# Rig lessons: what was measured, what worked, what did not

Notes for the next agent working on Causeway on the reference PC. Read [AGENTS.md](../AGENTS.md) first. Every
number here was measured on that PC unless it says otherwise; numbers from other forks are labelled as theirs.

The reference PC: RTX 5070 Ti 16 GB, Core i7-14700KF, 32 GB RAM, Windows 11, Samsung G9 at 5120x1440, DualSense
over Bluetooth. The owner plays through `Play-Wide.cmd`: Series X profile, 5120x1440, DLSS Performance, frame
generation 2x, a 30 fps cap on purpose, hardware ray tracing on.

## Where the frame goes (2026-12-04)

- **The card is the limit.** The log line "the card's clock per frame" shows the card's queue busy 96-97 % of the
  time; the card meter ("the card's time per frame by kind of list") shows about 34 ms of title work in a 42 ms
  frame, the rest is our own work on the card (copies, frame generation, ray tracing builds). Cutting CPU work does
  not raise the frame rate here: `VICTORY_STATE_CACHE=1` skipped 19 % of the repeated state calls and changed
  nothing (23.4 fps against 23.6).
- **Card time follows the number of draws**: about 20.2 ms + 1.48 ms per 1,000 draws (a fit over many drives on
  2026-12-04). A drive through the city has 8,000-8,700 draws a frame. The scene a drive happens to see moves the
  frame rate by about ±0.7 fps between identical runs; compare drives at similar draw counts, never trust one run.
- **Ray tracing costs about 4-5 fps here.** The night before (RT off) the same city drive ran 26-29 fps; with RT on
  (`VICTORY_HW_RT=1`, the owner's choice for the reflections) 23.5-24.5 fps.

Measured on 2026-12-04, rendered fps (before frame generation), 240 s drives through the city from the owner's save:

| Build and settings | fps | card ms | notes |
|---|---|---|---|
| x-n9 (SandBar + Darner + jaxe merged), `VICTORY_KEEP_RAM_GB=0` | 23.5, 23.5, 23.8 | 34.7 | 3 of 3 loaded |
| x-n9, the title's motion blur first pass left out | 24.2, 23.5 | 34.2-35.2 | against 23.8, 24.2 without: no speed change |
| Darner with its open pull requests (fb79f4b), its defaults | 18.9 | 41.7 | **ran at DLSS Quality**, not Performance: not comparable (see below) |
| x-n10 (x-n9 + Darner pull requests 268, 279) | 23.6, 24.1, 24.5 | 33.5-34.2 | the base for comparisons |
| x-n10 + `VICTORY_STATE_CACHE=1` + `VICTORY_RAW_VIEWS=0` | 23.4 | 34.8 | no gain: the card is the limit |
| x-n10 + DLSS model K (`VICTORY_DLSS_PRESET=k`) + motion blur out | 23.9, 24.3 | 33.9-34.5 | costs nothing measurable; sharper |
| x-n10 + all of the above + `VICTORY_RAYMISS_KEEP=0` | 25.1, 23.6 | 32.4, 34.6 | the 25.1 was a lighter scene; see below |
| x-n10 + DLSS model K + motion blur out, a later drive | 23.2 | 29.6 | one stall of several seconds (slowest 5 %: 0.5 fps); another drive stopped by input at the PC |
| **x-n11** (x-n10 + Darner's translation levers, constant-buffer row clamp, reflection ports; rig/p7), K + blur out | 24.0, 26.0 | 33.4, 30.8 | after a full shader preload; card time 0.4 and -1.6 ms against the per-draw fit, x-n10's drives +2.4, +1.7. **Installed for the owner at 15:57** |
| x-n11 installed, 12 min soak with `VICTORY_D3D12_DRED=light` and `VICTORY_COMING_AT_SUBMIT=1` | 23.4 (slowest 5 %: 21.4) | 34.7 | 0 losses, 0 hangs, worst frame 109 ms, about 9,000 draws; card memory rose from 10.3 to 12.3 GB over the 12 min |
| x-n11 installed, DLSS **Balanced** | 24.0 | 34.3 | about 2 ms of card time over Performance at equal draws: about 1 fps. `Play-Wide-Balanced.cmd` |
| x-n11 installed, DLSS **Quality** | 22.3 | 37.2 | about 4.5 ms over Performance: about 2 fps. `Play-Wide-Quality.cmd` |

## Crashes and hangs

**The owner's first long session on x-n11 (2026-12-04, 17:38 to 18:39, Play-Wide at DLSS Performance).** It ran an
hour, against frequent early crashes before. The owner said it was much better, but 3D models and textures loaded
much slower and the frame rate was shaky. It ended in a hang. The log's `memory now` and `card memory by kind` lines
show why:

- **For the first 20 minutes:** card time about 30 ms, 22-25 fps.
- **From about 20 minutes:** the card's memory reached its budget: 12.5 GB at 17:41, 14.0 GB at 17:57, 15.0 GB of a
  14.5 GB budget (103 %) at 18:38. Shared memory (the PC's, used by the card) jumped from 2.3 to 3.8-4.1 GB. Card time
  went to 50-60 ms at the same draw counts, and fps fell to 14-17 for the remaining 40 minutes.
- **What grew between 17:41 and 18:38:**
  - textures the title fills: 2.3 to 3.4 GB;
  - render targets: 2.5 to 3.4 GB;
  - "no counter names" (DLSS and frame generation, pipelines, descriptor heaps, the driver, likely the ray tracing
    structures): 3.6 to 4.9 GB.
  - The arena mirror shrank by compaction, 2.1 to 1.2 GB.
- **The PC's memory was over-committed the whole time:** a commit charge of 62-65 GB against 32.5 GB of RAM. The game
  held 31-34 GB. After the game closed, Windows still showed 23 GB committed with nothing large open, after about 20
  test starts that day, and the page file had grown to 51 GB. Reboot before a long session.
- **The hang was 0x887A0006, with no page fault.** Play-Wide runs without DRED breadcrumbs, so the command list it hung
  in is unknown; the last records were ray tracing structure builds.
- **Next session, first:**
  - Measure a 40-minute drive past the 20-minute mark with `VICTORY_BUDGET_GUARD=1`. Below 97 % of the budget it does
    nothing; above it, our own copies and windows go first. Not measured here.
  - Try `VICTORY_RESIDENCY_PRIORITY=1`, which keeps the title's textures above our copies.
  - Find what grows in "no counter names" (`VICTORY_CARD_COUNT=1`).
  - Consider `VICTORY_D3D12_DRED=light` in Play-Wide, so the next hang names its list. It cost about 1 ms in the soak,
    not separated from `COMING_AT_SUBMIT`.

- **SandBar's automatic RAM keeping lost the card while loading on 32 GB.** With `VICTORY_KEEP_RAM_GB` unset
  (automatic: a hard working-set minimum up to 28 GiB), 3 of 4 starts lost the card about a minute in
  (0x887A0007, the PC down to 0.4-0.7 GB free RAM, no page fault). With `=0`, 3 of 3 loaded, and every start after
  that (more than 15) loaded too. `Play-Wide` sets `=0`.
- A shader that reads a constant buffer past its 64 KiB limit makes the card drop out at once (0x887A0005, no page
  fault, no TDR). Darner fixed it in 0f5138d (clamp the row index); ported as `VICTORY_CBUF_ROW_CLAMP`, on.
- Hangs (0x887A0006) could not be traced because DRED breadcrumbs were off in every one. Run soaks with
  `VICTORY_D3D12_DRED=light` (breadcrumbs, the faulting address and the programs) and `VICTORY_COMING_AT_SUBMIT=1`
  so the next one names the command list it hung in. The values are `faults`, `light` and `marks` only
  (`crates/victory-gpu/src/hang.rs`): anything else, such as a comma list, turns DRED **off** in a release build.
  `marks` cost about 1 ms a frame (2-3 %); leave them out of normal play.
- Large bursts of ray tracing structure builds in one submission can trip Windows' 2 s TDR; Darner pull request 268
  spreads them (`VICTORY_HW_RT_SMALL_BURSTS`, on).

## Picture

- **Glass and the reflections' miss program.** With RT on, the program that gives a ray that hit nothing the sky's
  light must run, or sky-facing windows and glass show black squares. `VICTORY_RAYMISS_KEEP` unset follows ray
  tracing (runs with RT on); do not set `=0` with RT on, even though one drive looked faster with it. An analysis
  pass recommended `=0` for "squares and grain": that is the RT-off symptom, the opposite case.
- DLSS model K (the transformer) via `VICTORY_DLSS_PRESET=k` (also the F1 menu's DLSS MODEL row) costs nothing
  measurable here and is sharper than the default.
- DLSS Ray Reconstruction (the denoiser that sharpens ray-traced reflections) is not bound anywhere: not in our
  tree, Darner or the forks on this PC. The Streamline layer binds only DLSS, Reflex, PCL and frame generation
  (`crates/victory-gpu/src/streamline/abi.rs`). Darner's `DARNER_NR` (c0cedc4, about 830 lines) is a neural
  rendering of the presented frame, not a reflection denoiser.
- **Why glass looks soft with RT on.** The title traces its reflections at half its render size
  (`crates/victory-gpu/src/ambient.rs`, the comment near the top). At DLSS Performance on 5120x1440, the render size
  is 2560x720, so reflections are traced at about 1280x360. The only denoiser is the title's own temporal pass. No
  switch in our tree or in Darner sets reflection resolution, ray count or a roughness cut-off. The cheap lever is the
  DLSS mode (`play-wide.ps1 -Dlss balanced|quality`, or the F1 DLSS row). The card is the limit, so it costs frame
  rate; see the final results below.
- The reflection ports from Darner (`VICTORY_AMBIENT_SPECULAR_FILL`, `VICTORY_RAYMISS_CLEAR`,
  `VICTORY_RAYMISS_ESTIMATED`) only act with RT off. With ray tracing on, `ambient::on` never runs the miss role
  (`ambient.rs`, `runs()`), so they do nothing for the owner's setup. Leave them off.
- Darner has two fixes for one house-window glass program, both off by default there and not ported:
  `DARNER_GLASS_DITHER_OFF` (dark stripes every other frame) and `DARNER_GLASS_DIRT_OPACITY` (grey drips), in
  `crates/darner-shader/src/emit/glass_dither.rs` and `glass_dirt.rs`. They are the only glass-specific levers found.
  Whether the stripes show with RT on is not known.
- Darner also has a post-DLSS sharpen (`DARNER_SHARPEN`, CAS or NIS, off by default, an F1 slider). We have none.
  Our DLSS sharpness is fixed at 0 (`streamline/abi.rs`).
- The title's motion blur leaves smears and blocky leftovers on camera turns below 30 fps; Darner (pull request
  289) leaves its first pass out. It is set in the owner's local `VICTORY_LEAVE_OUT`, not in code: the list names
  shaders by hash, and hashes stay out of git.

## Where the card's time goes (from the 2026-12-04 logs)

- The card meter splits only three kinds of list. Our own lists (bringing the card's copies of title memory up to
  date, compare passes) take 0.6-0.8 ms of a 34 ms frame. Everything else is inside the title's own lists.
- The cost per draw, about 1.5 µs per indirect mesh command, is mostly the title's own shaders and the card's
  geometry front end. An older per-pass profile (`VICTORY_GPU_TIMES`, NIGHT.md) agrees.
- What our layer adds inside those lists, per frame:
  - about 120 indirect argument-check passes (`indirect/batch.rs`), estimated 0.6-3 ms, not split out;
  - about 4,600 card fills (`host/card_fills.rs`). Keep them on: without them the CPU becomes the limit.
  - With RT on: about 3 new BLAS builds, 15 whole rebuilds (refit is off) and 5 TLAS builds.
- One `VICTORY_GPU_TIMES=1` drive at today's draw counts would split the 33 ms by pass kind. Do that before guessing.

## Leads not done yet (ranked, 2026-12-04 evening)

The overnight cloud survey (2026-12-05) reranks these: see [overnight-leads.md](overnight-leads.md). Its top fps lead,
`VICTORY_HOST_FLOAT=1`, supersedes lead 1 below.

Every gain named here is the other fork's number or an estimate, not measured on this PC.

1. **`VICTORY_HOST_RDNA=1` with `VICTORY_RDNA_FLOAT=2`**: Darner 6f070e3, built from switches we already have. It
   applies the RDNA "legacy product" rewrite on every card. Darner measured -2.9 ms on an RTX 2080 Ti. It changes
   the shader cache key, so preload first, then alternate A and B. Compare roads at sunset by screenshot for dark
   blotches. If it wins, port the 13-line commit so it is on by default. Size S.
2. **`VICTORY_RT_RESOLVE_CULL=1`**, ported today and off. The title records 220-1,100 ray-tracing resolve
   ExecuteIndirects a frame, most with zero groups. "Indirect executions per frame" should fall from about 8,800.
   Watch reflections when turning into a street. Size S.
3. **Darner's translator pack**: 6dc94f8, 438bf5b (mask recipes), ffa2a26 (guard facts), dc9ff96 (first-lane
   uniform), 1520679 (fold movrel), 72f5029 (view start fast); c55f1ac turns them on. Add every new switch to KEYED
   in `shader_cache.rs`. Size M.
4. **Crash and picture fixes from Darner pull requests**:
   - 914fcef + 53817d2: constant reads stay inside real constant buffer views. This is the 0x887A0005/6 class,
     which our row clamp only partly closes.
   - 4f54eb1 (`OCCLUSION_FAR`): the scene empties for a blink when the occlusion image is a stand-in.
   - Soak with `VICTORY_D3D12_DRED=light`.
5. **Glass**: the DLSS mode (see the final results), Darner's two window-glass fixes (above), then DLSS Ray Reconstruction: plan in [rr-plan.md](rr-plan.md), start with its stage 1 (log the G-buffer formats in one drive). Ray
   Reconstruction (large: new Streamline feature, title buffers as its inputs).
6. Yasmani's `CLAMP_GONE` (b58e5bb) replaces the argument-check passes by reading the arguments where the title's
   barriers name them. Large, risk of hangs; do it after 1-3. Yasmani's world LOD scale (500f2a7) cuts draws but
   lowers the picture: only with the owner's consent.
7. Darner's graphics-heap twin and 256-byte constant buffers (`HEAP_TWIN`, `CBV_ALIGN`; ea36ba9, 48dab5c,
   0f8f872, 1c43510, ef01f05, 79548f7). Ported on branch rig/p8 (three commits on 65bdd993, both off by default).
   It builds and the unit tests pass, but it has never run in the game.
   - **Darner's "slower here" was the DLSS mode.** Its drive ran at DLSS Quality: its log says `mode="quality"`.
     Darner reads `DARNER_MENU_DLSS` from `darner-settings.txt` in its home folder before its command line
     (`apps/darner/src/play.rs`, `saved_dlss`), and that file held `quality`.
   - In the card meter (settled), the passes that scale with pixels were about 2x slower on Darner, and the mesh
     passes that don't were equal. The heap twin's own card copies were small: 13 MB and 0.18 ms a frame.
   - Darner's card was also idle 14 ms a frame against our 2 ms: it has split sending off. That is a CPU feed
     difference, not card work.
   - Before finishing the port:
     - Measure Darner at Performance, three drives with the twin on and three with it off (`DARNER_HEAP_TWIN=0`,
       `DARNER_CBV_ALIGN=0`).
     - Decide between the twin and our card pools: `xmem.rs` reserves the twin before the card pools, so turning
       the twin on silently turns the card pools off. Both do the same job.
     - Darner fixes still missing on rig/p8:
       - 595c42e: old write epochs filtered in `watch.rs`.
       - 5f72767: `WRITE_SITES=auto`, which Darner turns on together with the twin.
       - 6980b52: quote marks stripped from settings values.
       - f50bac0: the resizable-BAR warning.
       - 097f80e: the raw-twin staging skip.
Tried or ruled out:
- `VICTORY_MESH_DIET` and `VICTORY_INDIRECT_BATCH_FRONT_RT=1` were within noise (about 0.6 ms).
- `VICTORY_INDIRECT_MERGE=1`: 0 of about 8,800 executions could join.
- `VICTORY_GROUP_WAITS=named`: no gain.
- `VICTORY_HW_RT_REFIT=1`: skinned characters lit from an older pose (`hwrt.rs`).
- `VICTORY_CARD_FILLS=0`: the CPU becomes the limit.
- Upstream on 2026-12-04 evening:
  - Darner's main had not moved since the night before; 86 new commits sit on its open pull requests.
  - The jaxe remote answered "Repository not found".
  - Hydra, MA and RTX had nothing new.

## How to test on this PC

- **Saves first.** On 2026-12-04 at 18:44 a cleanup after a killed test ran the old `saves-back.sh`, which mirrored
  (`robocopy /MIR`) a snapshot taken at 17:20, before the owner's hour of play, over the live saves folder. The test
  had been killed before its own `saves-take.sh` ran, so the snapshot was stale, and the mirror deleted every save of
  that hour. The disk is an NVMe SSD with TRIM on and Windows had no shadow copies: nothing could be recovered.
  Rules since then:
  - The take and put-back scripts name the run. A put-back refuses unless the snapshot was taken by the same run,
    less than 6 hours ago, and not put back already, and it copies the live saves to an archive folder before it
    changes anything. Nothing in that archive is deleted by script. The rig's `test-saves.sh` checks this, including
    a replay of the 2026-12-04 sequence.
  - The owner's launcher keeps its own copies (`scripts\save-backup.ps1`, see rig-launcher.md).
  - Never run a put-back by hand. Never `robocopy /MIR` or delete in the saves folder without a fresh copy first.
  - Before telling the owner what happened to a file, check timestamps against your own transcript: the first
    explanation here ("the game never wrote the save") was wrong, because it was built from folders that the put-back
    had already changed.
- The test scripts live outside the repo (they hold the owner's paths). Their shape: start the game with the exact
  `Play-Wide` switches plus the ones under test (so the shader cache they warm is the owner's), wait for the world,
  drive a seeded walk through the city, measure from 90 s for 240 s, take two screenshots, close the game, restore
  the owner's saves and settings, and append a row (fps median, slowest 5 %, card ms, draws) to a CSV.
- **Alternate** A and B (A, B, A, B), never A, A, B, B. Two drives each is the minimum for a speed claim.
- **No compiling while a drive is measured**, including other agents' builds. A cold shader cache also spoils the
  numbers: translator switches that are on by default and ray tracing change the cache key, so the first start
  rebuilds every shader (minutes at 0.1-6 fps). Preload first (`victory play --preload`, or `-Preload yes` in
  `play-rig.ps1`).
- **Warm up the exe where the owner runs it.** On 2026-12-04, x-n11 was warmed from its build folder and then copied
  over the owner's exe. Its first start there compiled pipelines again: about 1 fps for minutes, RAM full with up to
  14 compiles at once, and the soak marked it FROZEN. The same build from the build folder logged no compiles. The
  likely cause is that the driver's pipeline cache follows the exe's path (not confirmed). After installing, run one
  preload and warm-up drive with the installed exe before any soak or measurement, and before the owner plays.
- **Check the DLSS mode in every test log** (`grep -m1 'mode="' <log>`) before comparing two builds. A saved menu value
  can override the command line: the 2026-12-04 Darner drive ran at Quality while the script asked for Performance.
- A drive stops itself when someone touches the PC (`away.sh`). The 2026-12-04 x-n10 drive n10c stopped that way;
  compare with the drives that finished.
- Close a test game by its process id, only a test build's; a game still in its preload has no window to close.
  The game writes its menu settings when it closes, so restore the settings file only after it has exited, and
  keep its CRLF line endings (sed in Git Bash strips them).
- Stopping a background task's shell does not always stop the msys bash under it: check for leftover processes
  before starting another drive, or two games start at once and overwrite the saved settings.
- Keep C: above 40 GB free. Debug build folders grow to 8-18 GB each; release folders are what is worth keeping.
- Two `victory-gpu` watch tests (`what_was_asked_ahead_is_asked_again_where_we_wrote`, `a_late_fault_leaves_the_guard_taken_since`) depended on test order and failed now and then beside the others; a592de45 (2026-12-04) makes them start from a clean state. If one fails again, run it alone before calling it a regression.

## Working with helper models

- DeepSeek (via opencode) did the bulk reading and mechanical ports well, but check every claim against the code:
  one port said a switch restored the old behaviour when the code did not, and one survey recommended a setting
  whose docs row says it breaks the picture in exactly our case. Give it the switch, docs and test rules in the
  prompt, tell it to use parallel helpers, and set a hard stop time and a no-compile window.
- `opencode run --format json` gives an event stream that renders into a readable progress page.
- **Pick helper models by checking them, not by their names.** DeepSeek 4.1 Flash beats the older V4 Pro on coding
  and agent benchmarks; V4 Pro used up the owner's OpenCode Go 5-hour limit in one afternoon. Pass `-m` explicitly.
- Quotas run out mid-afternoon on a heavy day: the free opencode models ("Free usage limit reached") and the Go
  5-hour limit. Codex on a free ChatGPT plan ran three jobs for 12 minutes before its limit (reset two weeks later).
  When the outside helpers are out, Claude subagents on a smaller model did the reading and research well.
- In Codex's read-only sandbox, `date` fails, and Codex worked out the time in the wrong time zone, then quit
  "past its deadline". Give deadlines in UTC and say how to read the clock.
- Have every survey check its claims against the code. On 2026-12-04, checking showed that a reflection fix only acts
  with RT off, and that a "Darner is slower" result was a different DLSS mode.
