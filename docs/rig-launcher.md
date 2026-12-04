# The rig launcher (`Play-MyRig.cmd`, `scripts\play-rig.ps1`)

A wrapper around `victory.exe play` that looks at the PC first and starts the game with settings
worked out for it. It changes nothing in the layer or in the title's files: it picks options and
`--set` switches, checks what made earlier runs fail, and watches the game's process while it runs.

```powershell
.\Play-MyRig.cmd                                    # double click: checks, then plays
.\scripts\play-rig.ps1 -Exe 'D:\MyDump\game_scarlett_master.exe'   # once; the path is remembered
.\scripts\play-rig.ps1 -Check                       # the checks, the settings and the command only
.\scripts\play-rig.ps1 -Summary                     # the newest run's log: fps, stalls, memory, crash
```

It was built on, and for, this PC:

| | |
|---|---|
| CPU | Intel Core i5-13600K: 6 fast cores (12 threads) and 8 slow cores |
| GPU | GeForce RTX 4080 16 GB, driver 621.40 |
| RAM | 32 GB DDR5 (at 4800 MT/s; the sticks are rated 5600) |
| Windows | Windows 10 22H2 (build 19045), D3D12 Agility runtime 1.614 beside victory.exe |
| Disk | the dump on an NVMe drive |
| Display | 2560x1440 at 240 Hz, hardware-accelerated GPU scheduling on |

Everything it decides is read from the PC at each start, so it also picks sensible settings
elsewhere, but the measured basis below is from this one.

## What two runs on this PC showed

Both runs used `victory.exe` on its own (Series X, native 1440p, DLSS Quality, no frame generation).

1. **It ran out of memory to commit.** Six seconds in, the layer warned of host memory pressure with
   3.9 GB of commit left (Windows' commit limit is RAM plus page file: 47.8 GB here, with a fixed
   16 GB page file, and about 20 GB already taken by other programs). Two minutes later, 89
   `no shared buffer ... 0x8007000E` warnings ended in `a host command list did not close`, and
   the run was over. This is the failure in [windows-memory.md](windows-memory.md).
2. **It sat at 2-3 frames a second after loading into the world** for about 30 s, with the card
   about 9 % busy. The driver was building the world's pipelines for the first time (the log's
   pipeline library: 662 made at the end). A shader preload builds them ahead.

## What it does about it

| On this PC | Why |
|---|---|
| Stops before starting if a `victory.exe` is still running, and offers to end it | the F1 menu's SAVE AND RESTART can leave one behind without a window, holding its memory |
| Checks free commit: wants about 32 GB, lists what holds the most if there is less | the crash above |
| `VICTORY_PIPELINE_WORKERS=4` under 32 GB free, `2` under 26 GB (the layer's own choice here: 8) | the 32 GB reports in windows-memory.md ran out while pipelines were being made; fxceless #777 throttles the same workers. A preload leaves few to make in play |
| Recommends a page file that puts the commit limit at RAM + 32 GB (here: 32,768 MB or "System managed") | a change only you make: sysdm.cpl, then a restart |
| Preloads shaders (`play --preload`) once for each victory.exe and graphics driver, asked first | the 2-3 fps stretch above; both change what the pipelines are |
| DLSS frame generation 2x | an RTX 40 with GPU scheduling on; the layer renders near 30 fps, so this is where smoothness comes from |
| `VICTORY_TEXTURE_ROOM_PERCENT=84` | the launcher's 80 keeps a fifth of the card's budget for frame generation, sized for a 12 GB card; it needs about 2 GB, so a 16 GB card keeps 2.4 GB and gives the rest to textures |
| Series X at native 1440p, DLSS Quality, no frame cap | the monitor is 2560x1440 at 240 Hz |
| Makes the window borderless full screen 15 s after the game's log shows frames being presented, and again after an F1 restart (done 3 s after the window appeared, a start froze in its DirectStorage set-up; `-NoFullscreen` leaves the window alone). In the picture's own shape, black bars on a wider monitor (see "Full screen on a wider monitor") | the layer fits its window inside the screen (2488x1400 here), which scales a 2560x1440 picture down; full screen shows it pixel for pixel. Frame generation also needs the window in focus |
| Writes a summary after each run and a line in `%LOCALAPPDATA%\victory\rig-runs.csv` | so a change of settings can be measured, not guessed |

The settings go to `victory.exe play` as options and `--set` switches, so the F1 menu's SAVE AND
RESTART keeps them. What the F1 menu saved still wins over the options, as at every start.

It also notes what only you can change: XMP/EXPO off in the BIOS (memory speed matters to this
CPU-bound layer), a power-saving plan, the game on a hard disk or SATA drive.

## The fast and slow cores (`-Cores pcores`)

The layer already keeps its own threads that a frame waits for on the fast cores
(`VICTORY_FAST_CORES`, `crates\victory-gpu\src\cores.rs`; the log says `fast=12 of=20` here).
The title's own threads are left to Windows, and Windows 10 has no Thread Director to steer them.

`-Cores pcores` sets the game process's default CPU sets to the fast cores, so that every thread that
picks none of its own prefers them: the title's, and also the layer's pipeline, streaming and
list-translating workers. It is a preference, not a hard affinity mask. It is off by default because
`cores.rs` measured the opposite for the list-translating threads (more threads than the fast cores
run at once, with the slow cores idle), and it is not measured on this PC yet. Compare it:

```powershell
.\scripts\play-rig.ps1                  # play the same stretch, then
.\scripts\play-rig.ps1 -Cores pcores    # the same stretch again
Import-Csv $env:LOCALAPPDATA\victory\rig-runs.csv | Format-Table
```

Or let the launcher alternate for you and keep the score:

```powershell
.\scripts\play-rig.ps1 -Try cores      # each start takes the variant with fewer runs so far
.\scripts\play-rig.ps1 -Try room       # texture room: the launcher's 80 % against the 16 GB card's 84 %
.\scripts\play-rig.ps1 -Compare        # medians by settings, a verdict once each side has three runs
```

`-Compare` counts only runs with a minute or more in the game, calls a difference under 3 % of median
fps noise, and also reports how much of Windows' commit the game took (free at the start minus the least
free while it ran, sampled every 5 s). That is what the 32 GB / 26 GB thresholds above should be checked
against: they came from one crashed run.

The summary's numbers come from the layer's own once-a-second frame-time lines. Seconds drawn faster
than 125 frames a second (menus, loading screens) are left out; "under 10 fps" counts the stalls.

## A fast core of its own for the submitting thread (`-SubmitCore`, branch `rig/14700kf-5070ti`)

The title's threads ask for its processors 0-13 (the console's seven cores of two threads each), and
`VICTORY_TITLE_AFFINITY=fast` puts those on the host's first 14 processors, fastest first. On an
i7-14700K(F) or i9-14900K (8 fast cores with two threads each, logical processors 0-15) that is fast
cores 0-6: the eighth (14 and 15) is not one of them. `victory-submit`, the one thread every frame waits
for, was only asked onto all 16 fast threads, beside the title's busiest workers at "highest" and the
layer's helpers, and `VICTORY_SUBMIT_CORE_ALONE=1` did nothing on a processor with two kinds of core.

On this branch it keeps that eighth core for `victory-submit` alone: the process's default sets leave
it out, the threads the layer asks onto the fast cores leave it out, and the submitting thread is put on
its first logical processor at `THREAD_PRIORITY_HIGHEST`, as the V-Cache placement does on a 9950X3D.
Where the title's numbers reach every fast core (an i5-13600K's 12 fast threads, a Core Ultra 7 265K's 8)
nothing is kept and the log says why. The launcher turns it on where such a core exists (`-SubmitCore
auto`, the default; `on` / `off` override it) and says so under "Settings for this PC".

**Not measured yet.** It is the reasoning above and a unit test of the core choice, not a run. Measure it:

```powershell
.\scripts\play-rig.ps1 -Try submit     # alternates on / off, one per start; play the same stretch each time
.\scripts\play-rig.ps1 -Compare        # a verdict once each side has three runs of a minute or more
```

If it loses, `-SubmitCore off` (or remove `VICTORY_SUBMIT_CORE_ALONE` from
`%LOCALAPPDATA%\victory\victory-settings.txt` if the F1 menu saved it) puts things back as they were.

The branch also builds for this processor (`.cargo/config.toml`: `-C target-cpu=raptorlake`) and, on an
RTX 50 with a monitor of 120 Hz or more, picks frame generation 3x (near 90 shown from near 30 rendered)
in place of 2x.

## Taken from the other forks (branch `rig/14700kf-5070ti`, 2026-12-02)

Each one is behind a switch that puts the old behaviour back. None is measured on SandBar or on this PC yet;
the numbers are the source's, on the hardware named.

| Change | Source | Their measurement | Off with |
|---|---|---|---|
| The title is never told it uses more than 85 % of its memory limit. It was told the whole process's commit (mostly the layer's own memory), read 0 MB available and stopped itself at its own breakpoint 10 to 80 minutes in | Darner 55722bd9 (`crates/victory-hle/src/modules/xmem.rs` `title_used`) | Darner #63 (RTX 5090, 64 GB, stop after 77 min), #70 (i7-14700K + RTX 4070 Ti + 32 GB, after 13 min) | `VICTORY_TITLE_MEMORY=process` |
| With the relay on, the submitting thread no longer resets landed lists and buries retired objects itself after every send: the helper thread already poked on each landing does it | Darner `DARNER_ASYNC_LAND` (`host.rs` `helper_handles_landing`) | Core Ultra 9 275HX + RTX 5080 Laptop: 2.3 to 3.8 ms a frame of the submitting thread's `AFTER_SEND` was this | `VICTORY_ASYNC_LAND=0`, or `-Try land` |
| A pipeline drawn under the console's sample mask in an earlier run has its masked pixel-shader variant started at the title's creation of the pipeline, not on the first masked draw (until it is made those draws are unmasked and the build competes with play) | Darner ee0136e (`crates/victory-gpu/src/pipeline.rs` `masked_pending`, `make.rs` `masked_wanted`; GPL-3.0, credited in the code) | Darner measured RTX 5080: plain pipelines ~6 ms in play, masked ~440 ms each after a full preload; here not measured (needs a second run for the early list entry) | `VICTORY_MASKED_EARLY=0` (also writes no "+mask" entries then; `VICTORY_SAMPLE_MASK=0` builds no masked variants) |
| Texture memory is hashed with AES-NI, eight lanes (`texture.rs` `digest_aes`) | mandy ProjectLeonida/mandy#2802 | 117 to 143 GB/s from cache against 23.5 on a 7800X3D; here (an Intel Xeon) 59 to 72 GB/s against 13 to 18. The digests only meet each other within one run | `VICTORY_DIGEST_AES=0` |
| A DirectStorage or Bink write over memory with nothing guarded no longer takes the guards' lock (`watch.rs` `lock_trim`) | foxhound `VICTORY_LOCK_TRIM`, after readmet3xt-lab/foxhound#413 patch 09 | its author, another base, 5700X + RTX 5080: the lock's wait 1.80 to 0.90 ms, worst frame 155.9 to 73.1 ms | `VICTORY_LOCK_TRIM=0` |
| The view heaps' table of strides and guest addresses is back in write-combined upload memory (`descriptor/host.rs` `strides_wb`). SandBar's lineage moved it to write-back (26d1d102) for a lock-free lookup on the CPU; every shader that picks a buffer by a computed index reads it on the card, and reads from write-back memory are slow there. Write-combined, the CPU lookup `copied_view_address_sync` takes its slower path: not measured | Darner `DARNER_STRIDES_WB` | RTX 5090, the game's opening: 26 compute programs (skinning, the compute graph, hair, meshlet culling) 6.9 to 1.0 ms of the card a frame, the title's lists 23 to 15 ms, the card 97 to 72 % busy at the same power | `VICTORY_STRIDES_WB=1`, or `-Try strides` |
| A group of resources placed one after another is padded to its largest member's alignment, as the native driver answers (a 4 MiB-aligned MSAA texture and two 64 KiB buffers: 8 MiB, not 4 MiB + 128 KiB); a title that sized its heap by the old answer ran out of room it thought it had (`resource.rs` `place`) | SandBar PR SandBar-developer/VIctory-SandBar#13 (open), by pwu2775-dev, after fxceless/victory-fork#1449 | the native D3D12 driver on its author's PC: 8, 12 and 8 MiB for the three positions of the texture; unit tests | `VICTORY_GROUP_PAD=0` |

Added 2026-12-02 (evening). Frame rate effect on this PC: not measured yet.

| Change | Source | What is known | Off with |
|---|---|---|---|
| The DualSense's own buttons in the title's prompts (`VICTORY_PROMPTS=dualsense`), in pad mode too | the player's VIctory-NVIDIA commits d2726409 and f2048103 | unit tests; the prompt movie is redrawn and loaded (log); not seen on screen yet on this base | remove the line, or `VICTORY_PROMPTS=gamepad` |
| A list's own view is made without a raw twin where heaps have none (`raw_twins=false`, NVIDIA) | a player's write-up (RTX 3080, Linux), done here for the whole program instead of per heap | this PC, Series S: 14,676 to 18,712 twins made a frame in the world, read by nothing | `VICTORY_LISTED_TWINS=1` |
| Table entries already brought up to date are found by slot, not by going through up to 256 | the same write-up; here an epoch forgets the earlier ones, as before | unit tests | `VICTORY_SAME_DIRECT=0` |
| The launcher asks Windows whether GPU scheduling is on (the registry value is missing where it is on by default) | this fork | this PC: reported off, is on | none |
| SandBar 0.3.1 merged: reservations in the title's window never left to the system's search (#25), CUDA started before the title so DLSS does not take 52 GB of that window (#26) | SandBar `d16230da` | its author, RTX 3080, Series X 1440p DLSS Quality: 23.1 to 23.9 fps against 21.4 and 21.9 with the window held instead | `VICTORY_XMEM_OWN_SEARCH=0`, `VICTORY_CUDA_PRELOAD=0` |
| `VICTORY_D3D12_DRED=faults` works in release builds (it was diagnostics only), and the launcher sets it: a hung card leaves the address it faulted at | this fork; upstream VIctory-NVIDIA kept the address in every build | not seen at work yet | `-Set VICTORY_D3D12_DRED=0` |
| The launcher sets `VICTORY_D3D12_BACKGROUND=0` on NVIDIA: the driver's background shader work off | VIctory-Neo 9230ed4; mandy issue #2781 | **Refused on this PC** (17:27 run, `ok=false`): Microsoft's reference gives the mode as available in Windows developer mode only, which is off here, so it has had no effect; the refusal is a warning in the log now. Neo: 0.25 fps slower standing (33.47 against 33.72), longest load frame under 0.3 s. mandy #2781, RTX 4070 Ti SUPER: device lost after 33 min on average against 15, few runs | `-Set VICTORY_D3D12_BACKGROUND=1` |
| `VICTORY_PRELOAD_COMPUTE=1`: `preload` also makes every known compute pipeline, so none is compiled in game for the first time | SandBar PR SandBar-developer/VIctory-SandBar#28 (open) | its author: one 12.6 s stop of the game in 5 runs before it, none in 2 after. This PC, the 17:27 run below: 4.0 and 3.8 s waits for compute pipelines back to back | off by default; unset it for `preload` |
| The launcher sets `VICTORY_BURY_LAG=64`: the wait of a PC with more RAM (32 GB: 16) | the layer's own default elsewhere | a precaution, no measurement | `-Set VICTORY_BURY_LAG=16` |
| `VICTORY_POOL_WORDS=1`: the changed dwords of the pool mirror's coherent set (`VICTORY_POOL_COHERENT_DIFF`) go to the card as one scatter dispatch per window, not a copy command and 256 bytes of upload memory for each run | this fork (`arena/mirror.rs`, `host/arena_uploads.rs`, with `host/send.rs`'s scatter pass) | this PC, 5120x1440, 2026-12-02, standing at the save: 7,000 to 15,000 runs of about 15 bytes a frame; sending to the mirrors 4.9 to 7.9 ms of the submit thread without, 2.5 with; picture the same in the screenshots. Fps hardly moves where the card is the limit | off by default, Play-Wide sets it; unset it |
| `VICTORY_PRELOAD_FAMILIES=1`: `preload` also makes the other known states of every shader family drawn here (for the driver's cache, not the pipeline library) | this fork (`apps/victory/src/warm.rs`, `pipeline/known.rs`) | every wait over 0.5 s in the 20:39 run was such a one; 16,588 pipelines of 233,016 known. Not measured in play yet | off by default; unset it for `preload` |
| Four small fixes from Darner: a queue's line is taken off the waiting list while locked (7679e3e, `VICTORY_RELEASE_LOCKED=0` off; only without async submit), replaced texture copies wait until no slot shows them (3b2560f, `VICTORY_REPLACED_SHOWN=0` off), a copy that names no object is left out (8d4ca16, `VICTORY_COPY_GUARD=0` off), an indirect window does not read past the arguments (ff80a7a, `VICTORY_INDIRECT_FIT=0` off) | Darner (CodeFloe PRs #151, #190 and main) | theirs: a crash after 93 minutes for the third; the others no numbers. Here: tests only | the four switches |

Runs on this PC, 2026-12-02:

- 16:41, the build before these (`fad04b7f`'s zip): Series S, 1440, DLSS Quality, 2x, 552 s in game, menus partly
  counted: median 31.8 fps, slowest 5 % 22.2, no out-of-memory error.
- 17:05, with the first four rows and #25 alone: Series X, 1440, DLSS Quality, 2x, 438 s in game: median 25.8 fps,
  slowest 5 % 21.0, then the card hung (`0x887A0006`, three nvlddmkm 153 events, driver 621.24). 27 submissions were
  in the air, nothing of ours was running on the submitting thread, 11.4 of 14.4 GB of card memory and 5.2 GB shared in
  use, no faulting address kept. SandBar issue #21 is the same crash, line for line, on an RTX 5070 Ti with the
  unchanged 0.3.0 (Series S, 16 min in, 29 submissions in the air), so these changes are probably not its cause;
  one run does not rule them out. Not a comparison of the two builds: other console, other scene.
- 17:27, with everything in the table but #28, and the two switches below: Series X, 1440, DLSS Quality, 2x, 1,401 s in game,
  closed by the player, no GPU error: median 26.9 fps, slowest 5 % 20.4. By draws a frame it is the 17:05 run again
  (4,000 to 6,000: 28.3 against 27.7; 6,000 to 8,000: 24.9 against 24.8), so nothing got faster or slower that shows.
  10 freezes over 1 s, the longest 4.7 s; 9 of the 10 stand beside a logged wait for a pipeline being made (screen passes
  0.9 to 1.9 s, compute 3.8 and 4.0 s). Under memory pressure (3.0 GB of RAM free) from 17:36:49 to the end.
- 18:01 to 18:15, unattended (`bench.ps1`, not in the repo: load the save, stand still, 75 s measured), with #28's preload
  done (14,320 of 14,329 pipelines in the library, 58 s): `VICTORY_LISTED_TWINS` and `VICTORY_SAME_DIRECT` as before
  the change, then as changed, twice each. Median fps 24.3 and 25.7 before, 24.2 and 25.4 changed: no difference that
  shows. The idle camera moved, so draws a frame were 7,900 to 12,500 in the mean of a run; only seconds with like draws
  compare (8,000 to 9,000: 24.7 and 25.8 before, 25.5 and 24.9 changed). No GPU error, no logged wait for a pipeline,
  longest frame 400 ms. A place the save had already been in, so this does not show what #28 does in new places.
- After that crash, on this PC only (victory-settings.txt, not a default): `VICTORY_LISTED_TWINS=1` and
  `VICTORY_SAME_DIRECT=0`, so that the next run tells whether these two had a part in it.

The launcher also sets, on this PC:

- `VICTORY_WINDOWS_BAR_MB=4096` on an NVIDIA card of 16 GB with 24 GB of RAM or more. The layer puts title memory
  straight into the card (resizable BAR) only while the card's budget reads 14 GB or more; a 16 GB card reads about
  15 GB idle and less with a browser or a second screen, so it could turn off. On an RTX 5080 16 GB with 32 GB of
  RAM, shared GPU memory was 1.6 to 2.4 GB higher without it (`shadow.rs` `window_mapped_default`). On a 32 GB PC
  the shared budget (about half the RAM) is what runs out first in the forks' reports, so less of it matters.
- `VICTORY_DUE_INDEX=1`: the texture queue indexed by the frame each entry is due, so its pass stops scanning 25 to
  33 thousand entries under the queue's lock (RTX 3060 A/B in `descriptor/host.rs`: the lock held 75 to 41 ms per
  5 s, 3D frames p95 125 to 109 ms, the longest 641 to 269 ms).

And two more A/B tests: `-Try fills` (`VICTORY_PLACED_FILLS`, off by default upstream: on an RTX 3060 it took
the median frame from 192.6 to 100.8 ms where the card steps refused submissions, but the F1 menu still calls it a
test, so watch for wrong constants: flicker, skin) and `-Try land` (the second change above, on or off).
`-Compare` now gives a verdict for `-Try submit`, `fills`, `land` and `strides` as well (it knew only `cores` and
`room`). `-Try strides` takes `wc` (this branch) or `wb` (`VICTORY_STRIDES_WB=1`, as SandBar had it).

## Full screen on a wider monitor (21:9, 32:9)

Before this branch the launcher made the window borderless over the whole monitor 15 s into play. The swap chain
keeps the title's size (2560x1440, 16:9) whatever the window is, and the system scales it to the window, so on a
5120x1440 monitor the picture was stretched twice as wide. Alt+Enter did the same. Now both keep a shape:

| Shape (`-Aspect`, `VICTORY_ASPECT`, F1 PICTURE SHAPE) | On 5120x1440 (32:9) | The picture |
|---|---|---|
| `auto` / `picture` (default) | 2560x1440 in the middle, 1280 px black bars each side | as drawn, pixel for pixel |
| `21:9` | 3360x1440, 880 px bars | stretched 1.31 times across |
| `32:9` or `fill` | the whole 5120x1440 | stretched 2 times across |
| any `W:H` (or a number from 1 to 4) | that shape, as large as fits, centred | stretched to it |

- **F6** while playing steps through the shapes the screen has room for: as drawn, 21:9, 32:9, a shape `-Aspect`
  asked for, the whole screen (one more than 5 % narrower than the screen is left out: on 3440x1440, 21:9 would leave
  40 px bars). In a window, F6 only picks the shape Alt+Enter will use.
- **Alt+Enter** goes borderless in the shape asked for, on the monitor the window is on, with a black window
  behind it for the bars, and back.
- The launcher no longer resizes the window itself: it posts the layer a message (`victory.borderless`, in
  `lifecycle.rs`), which does what Alt+Enter does. A victory.exe that does not answer within 3 s gets the launcher's
  own resize in the same shape, without the black bars.
- F1's PICTURE SHAPE changes it live and saves it for the next start (what the menu saved wins over `-Aspect`).

Drawing the monitor's own shape, not stretching a 16:9 one, is `-Wide` (`VICTORY_NATIVE_WIDE=1`; `-Set
VICTORY_NATIVE_SIZE=5120x1440` for an exact size). SandBar left it off by default: past 2560 columns the title's
upscaler and window stayed 2560 wide, and players saw a seam at 74 % of the width and a ghosted half-head
(`apps/victory/src/native_1440p.rs`). Darner keeps it off for the same reason (`DARNER_NATIVE_WIDE`). foxhound ships a 3440x1440 output
(`VICTORY_NATIVE_ULTRAWIDE`, its README says it fills the screen; whether the seam is gone there it does not say),
drawn at 0.7 of the output without an upscaler. mandy's notes (`docs/ultrawide.md`) list what is still unread in the
executable (the camera's projection, where the HUD anchors). None of them reports 5120x1440 working, and it is twice
the pixels of 1440p. Worth one run to look at; judge it by the picture, not the fps.

Looked at and left out for now: Darner's graphics-heap twin (conflicts with the card pools), mandy's 4 KiB
refresh blocks (SandBar turned the same mechanism off for its faces), Darner's present on the sender with frame
generation (untested at 3x), foxhound's card steps recorded aside (unmeasured design), the title-patch merge of the
cache-flush submission (measured on AMD only), 16 or 64 MiB sections for the title's physical pages (in-place
landing needs ranges in one section; smaller here because of `VICTORY_SOFT_VIEWS=copies`).

### 32:9 at 5120x1440 (`Play-Wide.cmd`, 2026-12-02)

SandBar PR #20 (applied as it is; only with `VICTORY_NATIVE_SIZE` or `VICTORY_NATIVE_WIDE`) draws the world at 5120x1440:
no bars, no seam in the one place looked at. `Play-Wide.cmd` (`scripts\play-wide.ps1`) starts `victory.exe` with it, DLSS
Performance and frame generation off, and puts the saved DLSS and frame generation settings and the remembered
victory.exe back afterwards (`-FrameGen 2`, `-Dlss`, `-Size`, `-Extra VICTORY_NAME=value`). Measured on this PC, Series X:

Since 2026-12-03 it starts the one `victory.exe` (not `wideictory.exe`), with the frame generation saved in the F1 menu (`-FrameGen 0`: off, `2`, `3`, `4`) and the
switches of the two nights below: room for geometry on the card, `VICTORY_POOL_WORDS`, `VICTORY_ARENA_AHEAD`, the split
submission, `VICTORY_WINDOW_STICKY_S=30`, `VICTORY_PRESENT_SENT`, `VICTORY_ALIAS_DIRECT`. Runs before that:


- Frame generation 2x, 40 minutes played (18:24): 17 to 23 fps at first, then the card's memory passed its budget at minute
  14 (12.0 GB at the start, 15.0 at the end, budget 13.2 to 13.6; 23,111 Streamline warnings) and it stayed at 14 to 16 fps:
  at like draws a frame took about 45 % longer (7,000 to 9,000: 49 against 71 ms). 22,000 textures waited for room.
- Frame generation off, standing at the save: 36 ms a frame against 43 to 45 with it (6,000 to 7,000 draws), one short run.
- Frame generation off, 16 minutes played (19:58): 20 to 33 fps, 11.1 to 11.3 GB of card memory, no warning. 15 seconds had
  a freeze over 250 ms (8 over 500, the longest 2.0 s); 6 stand beside a logged wait for a screen pass's pipeline, and all
  over 1 s do. In busy places 50 to 100 MB/s came back from the page file (798 MB of RAM free at the least).
- The same with `VICTORY_PRESSURE_RELATIVE=1`, `VICTORY_POOL_TIGHTEST=1`, `VICTORY_SCREEN_EARLY=1` and a preload, 15 minutes
  played (20:39; 34 in all): 24 to 36 fps, 5 freezes over 250 ms (4 over 500, the longest 1.75 s), 18 seconds with a frame over
  100 ms against 35. Other places than the run before, so not a clean A/B; by draws 5 to 15 % faster from 4,000 to 9,000,
  none above. Card memory reached 12.7 GB of 13.1, so longer busy play could still pass it. At 20:39:43 Windows emptied every
  program's working set (the game 26 to 5 GB); no RAM cleaner was found. `VICTORY_KEEP_RAM_GB` is there for that, untested.
- `VICTORY_WINDOWS_BAR_MB=0` did not lower the card's memory (11.1 GB against 11.4: its copies go to the card another way).

`VICTORY_PRESSURE_RELATIVE=1` (off; foxhound 804431e, `crates/victory-gpu/src/residency.rs`): host memory pressure by the
PC's own sizes, and half the texture budget under it, not a flat 64 MB a frame. With the fixed rule this PC entered pressure in
the first minute of the 18:24 run and never left it. Unset: as before. Their number: none alone (with three more settings
19.9 to 25.1 fps on a 12 GB RTX card). Here: no number of its own. Left out: foxhound 6b06f67 (stale slots made null; its
record keys are not ours), Darner's page buffers mode 3 (about 2.8 GB less commit there; about 3,200 lines).

Night of 2026-12-02, 5120x1440, frame generation off, DLSS Performance, Series X, standing at the save (8,100 draws), 3 to 4
minutes a run, runs one after the other:

- More room for geometry on the card (`VICTORY_TEXTURE_ROOM_PERCENT=92`, `VICTORY_CARD_WINDOWS_PERCENT=97`,
  `VICTORY_CARD_WINDOWS_MB=5120`): the card's time with heavy reads over the bus in the vertex and mesh stage 15.4 to 2.0 % (nsys),
  24.3 to 26.3 fps in one pair of runs (9,059 against 8,648 draws). Not driven for long yet.
- The card's time is flat: 1,135 pipelines, the largest 1.2 ms a frame, about 2,800 transitions and 900 UAV waits.
- No gain, measured with controls between (31.3 to 31.7 fps): `VICTORY_NARROW_BARRIERS` (27.9 and 29.2 against 30.1),
  `VICTORY_WIDE_SPIN=150`, `VICTORY_WIDE_THREADS=12`, `VICTORY_ASK_FIRST=1`, `VICTORY_SEND_BESIDE=1`, `VICTORY_SEND_BAR=1`,
  `VICTORY_SCRATCH_WB=0`. A run an hour earlier is no control: the same settings gave 30.1 fps then.
- `VICTORY_SUBMIT_SPLIT=1` + `VICTORY_OFF_LINE=1` with `VICTORY_COMING_AT_SUBMIT=0`: the submit thread 29.6 to 25.1 ms, the fps the
  same where the card is the limit. SandBar saw picture glitches with the third on; that is why it is off.

Night of 2026-12-03, 5120x1440, DLSS Performance, Series X, outside on the deck (7,000 to 12,000 draws a frame). "Frames over
100 ms" are counted a minute. Where it says "paired", the switch was flipped every 8 seconds in one run (`VICTORY_AB`, an `ab`
build) and the pairs compared.

| Switch | Source | Measured here | Default, and off with |
|---|---|---|---|
| `VICTORY_WINDOW_STICKY_S=30`: windows of title memory made again soon after they were let go are kept that many seconds (not at critical commit). `VICTORY_WINDOW_ALIAS=1`: covering ones are shared | SandBar PR #29 (open) | the freezes when the camera turns: frame generation 2x 36.8 and 10.8 frames over 100 ms without, 1.1, 2.8 and 0.3 with; off 0.8. Card memory flat at 11.5 of 13.4 GB, committed 27.3 GB | off in the layer, `Play-Wide` sets 30; ALIAS off, not measured |
| `VICTORY_PRESENT_SENT=1`: with frame generation the sending thread makes the present call (needs `VICTORY_SUBMIT_SPLIT=1`) | Darner 5b273e1 | paired, 2x: 40.0 to 38.5 ms a frame (-1.27 +- 0.94), p90 45.4 to 43.2, the worst of a second 53 to 49 | off, `Play-Wide` sets it |
| `VICTORY_ARENA_AHEAD=1`: the arenas' write watch is asked ahead of a refresh, by its threads | this fork, `watch.rs` | part of the settings all runs above had; alone not measured again | off, `Play-Wide` sets it |
| `VICTORY_TRIM_ASIDE`: what a trim lets go of is released by a thread of its own (`victory-release`): UAV spares, linear spares, snapshots, pool blocks | this fork, `host.rs`; pool blocks Darner aba9588 | one frame over 170 ms in 150 s with it against 23 in 300 s, other runs, other views: not a clean comparison | on, `=0` |
| `VICTORY_SPLIT_CAREFUL`: what the split (`VICTORY_SUBMIT_SPLIT`) sends is taken, filled and numbered in order in three cases where it was not | Darner `split2`, cases 1, 2 and 4 | correctness, no number | on, `=0` |
| `VICTORY_PRELUDES_PRESSED=N`: preludes kept under memory pressure (unset: a quarter of the usual, 16 to 64) | this fork, `host.rs` | no number of its own | `=` the usual count |
| `VICTORY_ALIAS_DIRECT=1` (SandBar's own switch) | | indoors, controls 31.5, 29.0, 26.8, 27.7 ms on the card while the scene drifted: 27.5 and 25.7 with it, about 2 ms less than its neighbours | off, `Play-Wide` sets it |
| `VICTORY_PRELUDES_OFF_LINE=1`: preludes that only move states are recorded by the sending thread | this fork, `host.rs` | the submit thread 1.1 to 1.5 ms a frame less, the frame 0.00 +- 0.82 (generation off) and -0.12 +- 0.95 ms (2x): no gain where the card is the limit | off |
| `VICTORY_PRELUDES_SENT=1`: every prelude of a published submission is recorded by the sending thread, the card's fills, uploads and detiles among them (needs `VICTORY_SUBMIT_SPLIT=1`; takes in `VICTORY_PRELUDES_OFF_LINE`) | this fork, `host.rs` | 2026-12-03, switched on and off every 8 s in one run (ii1, 35 phases, the arena mirror on): the submit thread 35.1 ms at 12,000 draws, -5.0 +- 0.9 with it; the frame -0.85 +- 0.7 (the card was then the limit); the sender 5.6 to about 10 ms a frame, so it has room | off, `Play-Wide` sets it |
| `VICTORY_JOIN_SEND=1`: the parts of a submission that are prepared together (`VICTORY_JOIN_PARTS`) go to the card in one call, with a small list between two parts that waits for everything before it. Does nothing with `VICTORY_ASYNC_QUEUE`, with `VICTORY_HW_RT=1`, with the frame recorder (`VICTORY_RECORD`) or on a card without enhanced barriers. `VICTORY_JOIN_SEND_NOWAIT=1` with it: the wait is left out where the title waits for nothing the parts before do (a flag those parts write is waited for even if memory already holds its value; a value a shader writes is not noticed); the risky half, look at the picture. Both can be flipped in a run (`VICTORY_AB`) | ReVIctory `host/joints.rs` and b90eeea (GPL-3.0); here all waits share one allocator, and nothing changes with the switch off | not measured here. In fin2 19.8 of 43.7 submissions a frame were parts prepared with the one before, so about 20 calls a frame could go; 0.3 to 1 ms of card time hoped for. ReVIctory measured idle between submissions 2.29 to 0.33 ms, on AMD, in a replay. The new line "calls that send the title's submissions" counts calls and joined parts, with the switch off too | off |
| `VICTORY_MIRROR_BESIDE=1`: what goes to the pool's mirror is found, copied and recorded by a kept thread beside a submission's steps, where none of them writes title memory under it | this fork, `host.rs` | not measured. The 2.3 to 2.6 ms is an upper bound (1 to 2 ms expected); judge by the beside, behind and waited-for counters | off |
| `VICTORY_ARENA_MIRROR=1` with `VICTORY_ARENA_MIRROR_MAX_MB=64`, `VICTORY_ARENA_MIRROR_MB=3584` (SandBar's switch, off there): the streamed 3D data is kept once on the card | SandBar | 2026-12-03, the player's save, the same walk: windows had held 3.1 to 6.5 GB for 1.3 to 2.5 GB of title memory and spilled to PC memory (4.4 GB shared with the card, 2.1 with it). Card time at 12,000 draws 35 ms (b0) to 29 to 30 (am1, pg2). Settings as `Play-Wide` now has them, in turns with the build before: f1 26.3 fps, g1 (before) 22.3, f2 24.3 | off, `Play-Wide` sets it |
| `VICTORY_ARENA_MIRROR_GIVE_BACK`: tiles of the mirror no view uses any more are released after `VICTORY_ARENA_MIRROR_KEEP_S` (20) seconds, down to `VICTORY_ARENA_MIRROR_FLOOR_MB` (1024). `VICTORY_ARENA_MIRROR_FRESH`: a tile mapped anew is sent once | this fork, `arena/mirror.rs` | card memory 12.0 to 12.3 GB in ii1, f1, f2, e1 (budget 13.4 to 13.8); not compared against it off | on with the mirror, `=0` |
| `VICTORY_ARENA_MIRROR_HEAPS_BACK`: the mirror's empty memory blocks go back to Windows. With less than 90 % of the card's budget in use: after 30 s empty, and 256 MB of them stay ready. From 90 %: after 5 s, and 64 MB stay. Over the guard's line (next row): after 1 s, and none stays. At most 128 MB go at a time, twice a second. A new range goes to the fullest block with room for all of it, so the others empty out; if none has, the longest row of free tiles is used first. The pool's tiles have blocks of their own. `VICTORY_ARENA_MIRROR_HEAP_MB` (4, 8, 16, 32 or 64; 16): the size of a block, 64 before | this fork, `arena/slabs.rs`, `arena/mirror.rs` | not measured. Why: in the player's session of 2026-12-03 13,892 free tiles (868 MB) were held for nothing. Read the mirror's tiles line: free tiles, blocks, empty blocks, blocks given back. If many tiles stay free but few blocks are empty, the free tiles are scattered and less comes back (a smaller block helps, but costs more calls while the world loads) | on with the mirror and its give-back, `=0`; `VICTORY_ARENA_MIRROR_HEAP_MB=64` for the old size |
| `VICTORY_BUDGET_GUARD=1`: the card's budget and our use are read at every frame. After 1 s at 97 % of the budget or more (`VICTORY_BUDGET_GUARD_PERCENT`, 80 to 120), level 1: empty mirror blocks go after 1 s, mirror tiles nothing uses after 5 s (not 20), one empty texture block of each kind stays (not two), ready-made buffers and spare detile buffers go, and no new card windows are made. After another second at 105 % or more, level 2: sticky card windows go after 10 s (not 30), no empty texture block stays, and new data stays in the PC's memory: no card copies of title buffers, and no new mirror blocks past `VICTORY_ARENA_MIRROR_FLOOR_MB` (1024; blocks are still made when the PC's memory is low). The mirror refuses only ranges that are new to it: one that had mirror memory before gets it again, as a descriptor slot may still show it there. Each level ends 4 and 5 points under its line, after 5 s there. At level 0 again, copies made for what was refused are let go (64 MB a second at most) and the next use asks for the card again; not those shaders wrote, and not while a list or a slot holds them | this fork, `cardbudget.rs`, `arena/mirror.rs`, `shadow.rs` | not measured. No texture gets smaller and nothing in use is taken. It cannot make a use that is all needed fit: then more of the 3D data is read from the PC's memory, which costs processor time and PC memory. Look for `budget guard` in the log | off |
| `VICTORY_RESIDENCY_PRIORITY=1` (SandBar's switch), wider here: the swap chain's buffers high too, the arena mirror's blocks and the card windows low (the title's PC memory has the same bytes; not with `VICTORY_RESIDENCY_HIGH=1`, which asks to keep them), also with `VICTORY_RESIDENT_LATER=1` | SandBar, this fork `host.rs` | not measured here. SandBar: an RTX 4060 Ti 8 GB 3.4 to 14.9 fps; a laptop with 16 GB of RAM lost the device, so watch the PC's free memory | off |
| `card memory by kind` (a log line every 5 s): the MB of every kind we count, the budget, the use, what no counter names, what went back since the last line (empty mirror blocks, ready-made buffers, and card windows the guard let go before their time; a mirror tile released is not counted, as only its block going frees memory). `VICTORY_CARD_LINE=0`: not, and nothing is counted for it | this fork, `cardbudget.rs` | a log line, no number | on, `=0` |
| `VICTORY_BALLAST_MB` (tests only, off): that much of the card's memory taken and kept, unused, so that a test run with the monitor off has as much in use as a session with the monitor and Windows HDR on (the swap chain's buffers are three times as big then). | not a speed switch | | |
| `VICTORY_INDIRECT_BATCH_WRITTEN` (with `VICTORY_INDIRECT_BATCH=2`; 2, on): an indirect execution whose record a shader may have written since the open batch's pass gets a pass of its own, though the title did not wait in between. 1: only where the list was told that the record was written; 0: as before. The title's meshlet culling is three indirect dispatches with no wait between them, the last of which reads what the first two write; in one batch it read what lay there before them, and a card hung on it (Darner 4938c39, GPL-3.0: an Arc A770 lost its device there about 110 s in, 2 runs of 2, and not with the fix). A likely cause of this PC's 0x887A0006 | not proven here: no hang caught with breadcrumbs yet | | |
| `VICTORY_SWAP_BUFFERS=N` (2 to 8): how many pictures of the window's size the swap chain has. With frame generation it is never fewer than the frames shown for each rendered one plus 2: 4 at 2x, 6 at 4x, 8 at 6x. If the F1 menu asks for more frames later, the swap chain gets more (never fewer). Streamline is told the real number. Why 8: commit 04a98cb3 raised it from 2 so that 3x to 6x does not run out of pictures; Streamline's DLSS-G guide names no least number, and 2x ran with 2 before | this fork, `host.rs` `back_buffers` | not measured. By size 28 MB a picture at 5120x1440, so 8 to 4 is 112 MB. With the monitor on, everything of the swap chain was about 3 times as large in the kept logs (next row), so up to 360 MB then. Watch the frame pacing (p99, `presented=2` in the frame generation lines) | unset: 8 |
| A line and a warning when the swap chain is made: its size, by how much the card's use rose, and which overlay files are in the process. The warning comes if it took about 3 times what it needs | this fork, `host.rs` `say_swap_chain` | a log line. 130 kept runs have two kinds and nothing between: 240 MB (426 with frame generation) or 720 MB (1,267 with it). The graphics driver's own log has the number of connected monitors: the small kind is the monitor off, the large one the monitor on, at all five changes. So a run at night with the monitor off does not show what the card holds when the player plays (about 2 GB less in the world). Why is not known; to try: Windows' HDR off | always |
| `VICTORY_CARD_COUNT=1`: every block of card memory made through D3D12 is counted until it goes, by kind (targets, textures, buffers, heaps, acceleration structures, descriptor heaps) and by the program file that asked: `victory.exe`, `nvngx_dlssg.dll`, `nvngx_dlss.dll`, `sl.dlss_g.dll` and so on. A line every 15 s says them, and how much of the card's use nobody asked for there (swap chain, pipelines, the driver, overlays). It also asks frame generation once, each time it is switched on, how much it takes. Does nothing with `VICTORY_RECORD` | this fork, `cardcount.rs` | not measured; for one run that looks for the missing GB, not for play | off |
| `card memory by kind` also names the swap chain's pictures; a second line says the render targets by when the layer last asked for them, the twins of depth textures, the largest ones not asked for in 30 s, how many it did not look at, and the targets of 4 MB and more made since the last line (which menu or scene brings which). **"Not asked for" is not "not used"**: a shader that picks a texture by index reads it without asking, so a target in that list may be read every frame | this fork, `cardbudget.rs`, `targetidle.rs` | a log line | on, `VICTORY_CARD_LINE=0` |
| `VICTORY_IDLE_TARGETS_LOW=1`: with 90 % of the card's budget or more in use, render targets that nothing uses get a low priority, so that Windows moves those out of the card first. "Nothing uses" means: the layer did not ask for it for 30 s, no list holds it, and every descriptor slot that shows it is one shaders only read and that no draw's table showed and no shader marked for 30 s. What is not known counts as used: a slot shaders write through, or no marks (`VICTORY_SAMPLED_MARKS=1` is needed; `play-nvidia.ps1` sets it). A target used again gets its usual priority back within 2 to 3 s (the marks come every 30 frames, the look every second), also if a newer target took its address. The look runs on a thread of its own; every 5 s it looks at all slots and lowers 64 textures at most, in one call. Switched off during a run (A/B builds), all get their usual priority back. Nothing is let go: their content is only on the card, and nothing proves that the title will not read it again (the reasons are at the top of the file) | this fork, `targetidle.rs` | not measured. Look for `idle targets` in the log: how many were lowered and how many were kept because they may be read | off |
| `VICTORY_TEXTURE_BLOCK_MB` (16, 32 or 64): the size of the blocks textures are cut from. A block goes back to Windows only when all of it is free, so smaller ones go back sooner. Textures over half a block lie in blocks of 64 MB of their own, so no pool has two sizes. The memory kept ready for the other textures is the same as before (128 MB near the budget). The large ones have their own ready blocks, up to 128 MB more near the budget; for the very small textures 64 MB less (32) or 96 MB less (16) stays ready. So the ready memory can grow by up to 64 MB at 32 and 32 MB at 16, and the free room in blocks must fall by more than that to be worth it | this fork, `pool.rs` | not measured. Try 32 first. The player's session held 365 to 590 MB of free room in blocks | 64 |
| `VICTORY_SPARE_TIGHT=1`: from 92 % of the card's budget on, one empty texture block of each kind stays, not two (64 to 128 MB). Two again once the use was under 88 % for 5 s (with one line for both, blocks were let go and made again every second). `VICTORY_BUDGET_GUARD=1` does this too, later and with more | this fork, `pool.rs` | not measured | off |
| `VICTORY_FRAMEGEN_FREE_S=N` (2 to 600): when frame generation has been switched off in the F1 menu for N seconds, its memory is freed (`slFreeResources`). Not in pause menus, movies or loading, where it is off for a moment only: Streamline's guide, 6.4, says that leaving the menu stutters then. Without this switch it keeps its memory while off; with it, the first frames after it is switched on again may hitch | Streamline's DLSS-G guide, 6.4; `streamline.rs` `free_when_off` | not measured (the line says the use before and after) | unset: never |
| `VICTORY_D3D12_DRED=marks` (for play) and `=light` (for hunting, slower): when the card hangs (0x887A0006) the log names the program it was stuck in (stage, four digits, the program's own name). Both work in every build; `light` needed a diagnostics build before. `light`: Windows notes every command the card finishes, and each list gets a marker at every program it binds; the log gives the command the list stopped at, how many draws, dispatches and indirect commands came before it, and the program bound there. `marks`: the card itself writes a small number into memory of ours at the start and end of every list, where the compute or mesh program changes, before every indirect dispatch, and at every eighth change of another drawing program (at most 2,000 a frame besides starts and ends, `VICTORY_D3D12_DRED_MARKS=<n>`; a frame that wants more gets every second, third and so on). That memory outlives the device. The stuck program is one of those between the last finished mark and the next, or a copy, clear or pass of ours recorded after one of them (most of those have no mark). The copies ahead of a list are named only if all work before them was finished. Both also log: the first submission not finished, its place in the frame and its lists; for every queue the last value reached, the last sent, and the waits of the direct queue that were not met; the last three looks at card memory, use / budget. `marks` keeps the faulting address too. `faults` keeps the address alone, as before: no thread, no lock, no list | this fork, `crates/victory-gpu/src/hang.rs` | not measured (no frame time, no hang caught yet). Unit tests, and one test on this PC's card: marks stay readable and the program is named after the device is removed | off; `-Set VICTORY_D3D12_DRED=faults` (what the launcher sets) or `0` |
| `VICTORY_REMOVAL_WAIT_MS` (3000): when the card is lost, several threads notice at once and each ends the game. The later ones now wait, this many ms at most, until the first has put its whole report in the log | this fork, `crates/victory-gpu/src/hang.rs`, `host.rs` | not measured (nothing runs until the card is lost; unit tests). In the nine old crash logs no line was missing, so a lost report is rare | on; `=0`: nobody waits, as before |
| `VICTORY_ARENA_DUE_DIFF=1`: of the arena's due blocks only the 4 KiB parts whose digest changed are sent | this fork, `arena/due_diff.rs` | 26 to 45 MB a frame to 3.6 (homes) and 14 to 17 (mirror); the submit thread no shorter by itself; needed by `VICTORY_ARENA_HOT` | off, `Play-Wide` sets it |
| `VICTORY_TAKE_BLOCKS=1`: every page a copy in the card's memory held before and that is written since is compared 4 KiB at a time with the CPU's side, and only the 4 KiB that changed go up (`VICTORY_LAND_ECHO` does so for landed pages only); not for a copy shaders were declared to write or that any unordered view shows (such a write may be unseen) | Darner, PR #340 (`8f9a6c0`, hingeowl, GPL-3.0), after Mandy; its `left` guard here is `written` | not measured. Judge by the log lines "bytes of submissions' own sent up per frame (VICTORY_SEND_OWN)" (MB and runs; fin2 ended at 17 to 19 MB in 251 to 563 runs; one 64 KiB copy can become several 4 KiB copies, so check the runs too), "the sending thread's part of the preparing" (8.5 ms in fin2) and the refresh ms; the echo line is printed only by a diagnostics build; a copy whose title page was rewritten with the same bytes sends nothing | off |
| `VICTORY_ARENA_HOT=1`: blocks the title writes again and again are left open for 60 frames and compared once a frame, not made read-only at every asking (what is written into one reaches its copy at the next frame's first asking) | this fork, `arena/heat.rs` | in one run, switched every 8 s (ii1): sending 11.1 ms, -2.6 +- 0.3 with it; the submit thread -2.3 +- 0.9; the frame -0.96 +- 0.7 | off, `Play-Wide` sets it |
| `VICTORY_PAGES_ON_CARD=1` (SandBar's side branch `bink-homes`, merged; `VICTORY_PAGES_DUE_COPY=0` leaves the title's other writes out) | SandBar | pg2: 24.3 fps, the card 28 to 30 ms, but 14.5 GB of card memory in use against a budget of 13.8 | off, not set |
| MSI Center (`AI Engine`, Gaming list) switches to Extreme Performance for `victory.exe` | the player's PC, 2026-12-03 | the processor's package power 125 W to 175 W in play, P cores 4.85 to 5.35 GHz; the submit thread 27 to 24.6 ms (e1 against f1 and f2); frames the same where the card is the limit (25.4 fps) | a Windows setting, not this build |
| `VICTORY_PRESENT_COPY_SENT=1`: the present's copy into the back buffer is published for the sending thread like the title's submissions, so the line's thread no longer waits for the sender and the heaps' records there once a frame (needs `VICTORY_PRESENT_SENT=1`; a present the line's thread makes itself waits until the copy is sent) | this fork, `host.rs` | not measured yet. An earlier build of it: the submit thread 24.3 to 22.9 ms, the frame -0.13 +- 0.35 ms (2x, card-bound), so judge it where the processor limits | off |
| `VICTORY_ASK_SPIN=1` (with `VICTORY_ASK_FIRST=1`): the thread that asks the write watch beside a submission's first steps polls for its next job for `VICTORY_ASK_SPIN_US` (1500) instead of sleeping, and the submission polls up to 0.5 ms for the asking before it sleeps | this fork, `watch.rs` | not measured yet. Why ASK_FIRST alone gained nothing (kept log s4 against its four controls): the wait for the asking went from 2.8 to 6.4 ms a frame, the work it hides behind is 1.2 ms, and 25 submissions a frame pay two wake-ups each. Read the new line "the asking begun beside the first steps" (ms handing over, asking there, waited for, slept). Costs one busy core | off |
| `VICTORY_SWEEP_BESIDE=1`: with the arena mirror on (`VICTORY_ARENA_MIRROR=1` or `VICTORY_PAGES_ON_CARD=1`), the sweep that finds what goes to the mirror (the arena's cover and due notes, the pool's journal) is begun by a kept thread right after the refreshes and finished inline, in front of taking, copying and recording, with only what came meanwhile; the due notes take the to-send lock once, and the views of a block are read into a reused list (`VICTORY_SWEEP_BESIDE_POOL=0` leaves the pool's part to the inline one) | this fork, `host.rs`, `arena/mirror.rs`, `watch.rs` | not measured yet. The sweep was 8 to 11 ms of the send on the submitting thread; judge by the beside, kept-thread and waited-for counters of the mirror's sweep line, and by the send's time. A hot block is noted only by the inline part (once a frame, as before); the inline part looks at every run again, so the arena's cost inline is the cover of what is still due | off |
| `VICTORY_HEAP_SYNC_JOIN=1`: a wait for the descriptor heaps' records joins a round already running | this fork, `heap_marks.rs` | no difference | off |
| `VICTORY_ASYNC_QUEUE=plan`: where the title's compute work would go on a host queue of its own, what stands in the way, and, from the card's own times (needs the card meter, on by default), the most that could save, also "as VICTORY_ASYNC_QUEUE=run would have it". Only measured: everything runs on the one queue as before | this fork, `host/two_queues.rs`, `cardmeter.rs` | not measured | off |
| `VICTORY_ASYNC_QUEUE` at its other stages, each with what the ones before do. `dry`: the title's compute lists are recorded as a compute list may be, still on the direct queue, and what they hold that it may not is counted. `serial`: they are compute lists on a compute queue, and the direct queue waits for each. `careful`: the direct queue goes on beside them where nothing is shared. `run` or `1`: also beside bytes sent up that the compute work does not touch. What cannot be told apart waits for all compute work; a list that holds what it may not turns the lists back to direct ones for the rest of the run (said in the log). Take the stages in this order: each shows one thing that the next one relies on | this fork, `host/second_queue.rs`, `host/second_queue/order.rs`, `host/two_queues.rs` | not measured | off |
| `VICTORY_STATE_CACHE=1`: a draw or dispatch does not set again what the list already holds (root constants, root views, one-view tables, vertex and index buffers), and heaps, root signature and pipeline are kept while a list is recorded, not set again at every move of its epoch. What a list holds is forgotten at a reset, a cut, `ClearState` and after work of ours on it; a root signature set forgets its side, heaps both sides, a clamp pass the compute side | jaxe `rootcache.rs` (d284ef9, GPL-3.0), checked against Darner `root_args.rs` (GPL-3.0); the key by recording, the kept heaps and the line are this fork's | not measured here. mandy's profile: a quarter of the recording threads' time is the driver copying such calls. Judge by the log line "state cache per frame over 600 frames" (calls made and left out, by kind; in every build), the list threads' time (fin2: 56,106 calls, 159.7 ms a frame) and the card's time. A wrong skip is a wrong picture: look for flicker and wrong objects | off |
| `VICTORY_FIND_INDEX`: which title buffer holds an address is found in a sorted index, not by a walk down the buffers; the index is made at the 17th ask after a buffer came, went or changed its length (until then: the walk) | Darner 1f84fae (IridiumLotus, GPL-3.0); the first 16 asks by the walk are this fork's | not measured here. Darner (RTX 5080, 5800X3D): the list threads' time 12 to 13 % less, the median frame 1.96 ms (+-0.47) less | on, `=0` |
| `VICTORY_ASK_NEXT=1`: while a submission is in its later steps, a kept thread walks the lists of the line's next one and asks the write watch about them; that one asks only what is left and what we wrote since (needs `VICTORY_ASK_ONCE`, not with `VICTORY_ASK_FIRST=1`) | this fork, `host/scout.rs`, `watch.rs`, `queue/behind.rs` | not measured yet. 2.5 to 3.5 ms a frame expected on the submit thread; judge by "looked at ahead" (taken whole against not known, for nothing and made anew; waited for) and by "asking the write watch", and compare the picture over some minutes | off |
| `VICTORY_NEUTRAL_INT_ZERO=1`: a texture whose view holds whole numbers (indices, masks, packed counts) reads as zeros while it is not there, not as the gray stand-in (`VICTORY_NEUTRAL_ALL_KINDS`), whose bits are a large whole number. Meant for the shadow tiles' cost pass (`CS_ShadowTileBalanceRTCost`, 1.13 ms a frame whatever the scene): if its light table is shown the gray texel, tile (0,0) loops over 16128 words until the translator's cap of 4096 ends it | this fork, `descriptor/host.rs` | not measured. That the pass reads the stand-in is inferred, not seen. The line "a whole-number view gets a stand-in" names the first 24 sorts of each kind (a 3D one: dimension 8, the light table about 13 deep). It shows that a stand-in was made, not that the pass read it (slots the title only writes, or that were unmade, get one too), and no line is no proof against it. What decides, before this switch: the pass's time (`VICTORY_CARD_METER_PIPELINES=1`) with `VICTORY_NEUTRAL_ALL_KINDS=0` (3D views read zeros) against the default, 3 runs each or more. Then the same with this switch, and compare the picture: materials and shadows near lights may change | off |
| UAV spares given back are taken once the card is done with them (`take_completed`) | Darner 11d3b75 | correctness and memory, no number | always |
| Fewer argument checks on the card. Before indirect draws the layer runs a small pass of its own that checks their arguments, and each one stops the card twice. `VICTORY_BATCH_TEXTURE_DISPATCHES`: a dispatch that stores to no buffer no longer ends the group of checked records (in every mode, so in the play setting 2 as well). `VICTORY_INDIRECT_BATCH=4`: neither does one that stores only through buffer views its binding declares, and a record is checked again only if it lies in a range declared written since; a shader that can write elsewhere (by raw address, through views picked by an index, one not looked at yet) still ends the group. `VICTORY_BATCH_HEAP_READS` (mode 4 only): reading through views picked by an index does not end it. `VICTORY_INDIRECT_BATCH_WIDE=1`: 1,024 records of 8 buffers a pass, not 256 of 4. The log says each second how many passes a frame there were ("indirect argument checks per frame"), `VICTORY_BATCH_WHY=1` what ended the groups. `VICTORY_AB` takes `VICTORY_INDIRECT_BATCH_2`, `_3` and `_4`. With `VICTORY_AB` naming `_3` or `_4` both sides keep the write log: use it for card time only, and compare CPU time and fps with separate runs of `VICTORY_INDIRECT_BATCH=2` and `=4` | jaxe d284ef9 (GPL-3.0; `draw.rs`, `pipeline.rs`), the wide pass ReVIctory ea1c570 (GPL-3.0; `indirect/batch.rs`, without its `VICTORY_CLAMP_SCAN`) | not measured here. jaxe's author, RTX 4060 Ti: 748 passes a frame fewer and 3.67 ms less card time, about 5 us a pass; here mode 2 ran 292 passes a frame in a heavy place (gt1), so 0.5 to 0.8 ms is what to look for | `VICTORY_BATCH_TEXTURE_DISPATCHES` on, `=0`; `VICTORY_BATCH_HEAP_READS` on, `=0`; mode 4 off (play keeps 2); wide off; why off |
| `VICTORY_INDIRECT_BATCH_WIDE=2` (takes in `=1`): a check pass reads 16 buffers, not 8 (the most a job's four bits can name; 38 of the root signature's 64 dwords). Its table has 1,024 records as with `=1`, and the pass behind one that was full has 4,096. Why not 4,096 in each: a pass among draws is recorded before its records are known, so it runs at its full width (16 groups for 1,024, 64 for 4,096). Filling in the group count afterwards would make the card's front end wait for a read over the bus in every pass. The scratch buffers become 128 KiB each. The log line now counts "a full table" and "a record of another buffer" apart (they were one number). Both wide settings charge one job for 8 executions at most (31 before): a job runs whole or not at all, so a record of 5 million threads that was read 31 times asked for more than the list's budget, and none of the 31 ran. Not solved: a pass charges its jobs in groups of 64, in any order, so two garbage records late in a pass can use up the budget before good ones early in it. Never seen. In long runs look for "ran empty for want of their list's budget" above 0 | this fork, `indirect/batch.rs`, `host.rs` | not measured here. Look for: the 25 a frame that mode 4 with `=1` had for both reasons together | off |
| `VICTORY_INDIRECT_BATCH_FRONT=1` (only with `VICTORY_INDIRECT_BATCH=4`): records that nothing earlier in their list can have written are checked in the list's prelude, where the card stops anyway, and not among its draws. The pass is exactly as wide as its records and takes a new buffer whenever one comes (up to what WIDE allows). It waits for all shader writes in front of it. In the list itself, a record in a range some shader was told to write is checked among the draws as before; after a shader whose stores are not all known, or a copy placed in the list, every record is. The list's budget of indirect work is zeroed in the prelude too. `=2`: the lists of one part of a submission share one place: a list's pass goes into the prelude of an earlier list if no list from there up to it can have written what it reads. One wait then serves them all. Not across parts (each is a call of its own), and not with `VICTORY_HW_RT=1` or two queues. Refused with a warning where `VICTORY_INDIRECT_BATCH` is not 4. A list that one call names twice is checked at each place, and the lists of that call share no place. A log line each second, "indirect argument checks in front of lists per frame": the passes, the preludes they are in, the lists that only have their budget zeroed there, and the preludes that are there for nothing else (what the switch costs). With `VICTORY_D3D12_DRED=marks` a hang in such a pass is told from one in the copies ahead of a list. `VICTORY_AB` takes `VICTORY_INDIRECT_BATCH_FRONT` and `..._FRONT_2` | this fork, `indirect/front.rs`, `host/front.rs` | not measured here. Look for: most of the 54 passes a frame that are the first of their list, and part of the 25 for another buffer. Costs if it goes wrong: with a write the log does not know of, a list reads old arguments, which a card hang can come from | off |
| `VICTORY_BATCH_CALLS_KNOWN=1` (mode 4): two things no longer count as "stores not all known". A vertex program's call of its vertex fetch code, which the host never runs; and a far jump whose target is in the program, which is followed, so what it stores is judged like the rest. Why: nine programs ended groups each frame in two kept runs. Six were vertex programs that store nothing, three were large compute programs with far jumps. A jump to code nobody looked at, a call in a compute program and any store by address count as before. The answer is worked out once, with the translation | this fork, `pipeline.rs` | not measured here. Look for: the 6 a frame that ended for stores not all known (checked against the kept shaders: all of them are now known) | off |
| `VICTORY_CLAMP_WAITS_NARROW=1` (always on with `VICTORY_INDIRECT_BATCH=3` and `4`, which read old arguments without it): the wait before an argument check no longer counts as a full wait. Since ca992125 it waits only for the check's own buffers, but `VICTORY_QUIET_WAITS=1` (on in play) still takes it for a full one and leaves out the title's next full wait, so a later draw can read a buffer too early. Not part of the row above: a fault that was there before it | this fork, `draw.rs` | not measured here. A correctness fix that keeps more waits of the title's, so it may cost card time; measure before it goes on. Compare mode 4 with mode 2 and this switch: without it mode 2 leaves out waits that mode 4 keeps | off (on with modes 3 and 4) |
| `VICTORY_CLAMP_WAIT_ALL=1`: where a check reads title memory itself (arenas, card pools), it waits for every shader write, not for those to the buffers it reads. Two host buffers can lie over the same title memory, and a wait that names one of them does not hold for what a shader wrote through the other. As such a wait is what the title's own full wait is, it counts as one. `=0`: never | this fork, `draw.rs`, `indirect.rs` | not measured here. Look for: the same card time (NVIDIA cards are thought to wait for everything at any such barrier) | on with `VICTORY_INDIRECT_BATCH=3` and `4`, off with the others |
| `VICTORY_SPARE_WARM=1`: while the PC's memory is short but its commit is not, the once-a-second trims keep 16 MiB of the card's scratch buffers (was 0) and 64 MiB of spare scratch chunks and of each kind of copy source (was 16). With commit critical nothing stays, as before; of the card's buffers also none with the card's memory critical. F7 and the trim for a commit Windows refused give back what they did before | this fork, `host.rs`, `host/uav_pool.rs` | not measured here. Why: this PC is under memory pressure at every look (`fin2`: 60 of 60, 1.3 GB of RAM free, 24.8 GB of commit left), so the spares went once a second and were made again at once. Costs up to 144 MiB of RAM. Judge by the two "waited for" lines a minute | off |
| `VICTORY_RESIDENT_AHEAD=1`: a thread of low priority keeps a few scratch chunks and 64 KiB card buffers made, resident and mapped, so list threads need not wait for them (at most 76 MiB; only kinds lists asked for in the last 8 s; emptied at critical commit, when memory was refused to others, and on F7, not at the once-a-second trim). Memory refused to this thread itself frees no spares and does not count as critical commit; that kind rests for 5 s. No wait is left out, `VICTORY_WAIT_RESIDENT` means what it did | Darner `DARNER_RESIDENT_AHEAD` (`host/reserve.rs`, d8a3dec, GPL-3.0), without its card-memory chunks; Darner's is emptied at every trim | not measured here. Darner, RTX 5080, 31 GB: the waits were the largest part of 13 to 27 frames over 100 ms in two minutes. `fin2` here, 12 minutes: 44,000 waits for residency (15.4 s; the longest, 275 ms, in the first two minutes) and 16,400 for mappings (1.6 s), of every kind of memory. How many waits this can move is at the end of both "waited for" lines now, with the switch on or off ("threads that asked for a list's scratch chunk or card buffer waited ... times", and how many took 20 ms or more): read that first. Compare on against off by these figures, not by the "mapped" total before them: waits that join another thread's flush, this thread's too, are not in that total, but are in these. With it on, the line "new memory for lists made ahead" splits the waits into list threads and its own | off |
| `VICTORY_RAM_TRIM=census`: once a minute, how much of the working set is driver shader-cache files, other read-only mapped files, and the rest; takes nothing. `=soft`: the census, and cold pages of those two kinds of file handed back to Windows a few MB a frame (`VICTORY_RAM_TRIM_SLICE_MB=4`) while free RAM is under `VICTORY_RAM_TRIM_FREE_MB` (a tenth of the PC's, 3 to 8 GB) or the working set over `VICTORY_RAM_TRIM_SET_MB` (two fifths, 6 to 20 GB). Never while pipelines are made (10 s after the last one, a minute for the driver's caches; looked at again before every 4 MiB), never a page that is locked, large, guarded or may be written, nor the pipeline library's file | Darner `DARNER_RAM_TRIM` (`ramtrim.rs`, d8a3dec, GPL-3.0; the pipeline gate is KyleS98/VIctory-Neo's, GPL-3.0). Left out: `whole`, and the classes `own` and `title`. Added: `census`, the per-page protection check | not measured here, and `soft` nowhere. Run `census` first: if "'soft' may take at most" is a few hundred MB, stop there. Their number is for `whole`, left out (5070 Ti, 31 GB: 17.5 to 19.1 fps, with 2 s hitches). It frees RAM, not commit | off |
| `VICTORY_TITLE_SUBMIT_MERGE=1`: the game's submission thread sends a tiny cache-flush list in a call of its own, and cuts the call before it, whenever a list asks for one; a change of 7 bytes of its code at load puts that list into the call of the lists around it, in the same order. The game records that list once, and our layer empties it after its first submission, so until now the end of each call was the only wait. With the switch on the layer makes up for it: a full wait for shader writes (one UAV barrier) in place of the empty list; the call is cut there again where a later list reads on the CPU what an earlier one writes; and the game's own bytes go up for the lists behind as they did for a call of their own. The game's code is compared by length and hash first (the player's own exe matches); another build is left alone and the log says which piece differed. Refused, with the reason in the log, with `VICTORY_LIST_LAZY=1`, `VICTORY_FRESH_OPEN=0` or submissions not sent ahead part by part (`VICTORY_CUT_WAITS=0`, `VICTORY_LATE_WAIT=0`). Every 600 frames the log says how many lists were merged, how many waits were recorded and how many calls were cut after all (each of those gains nothing) | the patch: ReVIctory 59143e23 by zeex64 (GPL-3.0), `victory-loader/src/submit_merge.rs`; Hydra has it too. The cut: ReVIctory `host/early.rs` (GPL-3.0), here `victory-gpu/src/host/resubmit.rs`; the wait is ours | not measured here, not driven yet. There, one AMD PC: 27.8 to 29.0 fps, the submit thread 3 ms a frame less; probably taken without any wait in the flush list's place (it is left out there too) and without the cut, so it may not hold here. Here 43.7 submissions a frame (fin2); about 10 fewer expected, less those cut. Look for flicker in compute effects | off |
| `VICTORY_BVH_STUB=1`: with ray tracing off, the game's structure-builder library (`XboxBvhBuilder.dll`) does not do its builds, copies, rehydrations and validations, whose dispatches are dropped anyway; its constructor, destructor and prebuild sizes still run. Does nothing with `VICTORY_BVH_BUILDER=1` or hardware ray tracing. The first build that asks for post-build information and the first copy are logged; every 600 frames the log says how many calls were skipped | foxhound PR #418 by wellisrite, 467bbf6 (GPL-3.0), `victory-hle/src/modules/xboxbvh.rs` | not measured here, not driven yet. There 320 to 357 dropped dispatches a frame were the builder's; VIctory-RTX saw 1.7 GB less commit on a 5070 Ti, with other changes in the same run. Less CPU and maybe memory, no card time expected. Look for a crash at load | off |
| `VICTORY_RETIRE_SCAN`: resources let go while a submission may still name them wait in 16 shards by submission number. A shard whose entries arrived out of order (producers sample the number before taking its lock) is scanned whole, so an entry behind a later-numbered head is released once its submission has finished; ordered shards keep the prefix drain. Off here: numbers are out of order all the time in this tree (a submission's number goes up and down by one around it) and 300,000 to 400,000 entries wait, so the scan would walk all of them at about every landing (reviewed, not measured). Off: the old prefix rule only, in which everything behind a later-numbered entry waits for that submission | Darner 412a0ec (GPL-3.0; `crates/darner-gpu/src/host.rs`, `RetirementQueue::select_ready`) | not measured here. The unit tests cover the ordered fast path, an inversion, objects moved without being dropped, and every 5-entry sequence of 4 numbers; no session number | off, `=1` |
| the removal report (no switch): the first thread that finds the device removed writes it; another thread that finds it too now waits up to 3 s for that report to be in the log before its own failure can end the process | Darner 6520fb2 (GPL-3.0; `crates/darner-gpu/src/host.rs`, `log_removal_context`) | not measured here. There 5 of 13 losses on an RTX 3090 had no report at all | always |
| `VICTORY_DLSS_VRAM_STEP`: DLSS's "warning: out of VRAM" (39) answers lower the planned budget 512 MB a step, 2,048 MB at most, when 30 of the last 120 upscalings answered so; 1,800 upscalings in a row without one give a step back. The budget is never taken under half, and nothing changes while DLSS answers normally. Only the budget half of the source: our tree takes no frame-generation reserve off the budget, so there is no reserve for the source's quarter cap to bound. A step holds for 10 s before the next, and one such answer starts the count for giving back again (both ours). Off: failures are counted and logged as before; on this PC the answer came for every upscaling for minutes (it means the use is past the budget, DLSS goes on), so on, it would make textures wait | foxhound c06ef76 (GPL-3.0; `crates/victory-gpu/src/host.rs`, `dlss_out_of_memory`, and `streamline.rs`'s window) | not measured here. There: "15,209 MB to 13,691 MB on a 16 GB card" when frame generation made its own textures; sessions planned to the whole budget filled the card 20 to 30 minutes in and DLSS answered 39 for every upscaling. Judge by the `DLSS is out of the card's memory` lines and the budget in the memory line | off, `=1` |
| `VICTORY_VRAM_GAP=1`: the line new textures are refused at stays at least three points of the budget above the line the slot sweep drains to (`VICTORY_SLOT_EVICT_LOW_PERCENT`), so the sweep works while new textures are still admitted. With no slot sweep on there is no drain line and nothing changes; nor when the texture line is already that far above it, as our 90 to 95 % line is against the sweep's 75 % | ReVIctory 0f7d986 (GPL-3.0; `crates/victory-gpu/src/vram.rs`, `lines_for`); here against our slot sweep, whose lines differ | not measured here. There, both lines at 90 in one session: 257,313 copies let go in four minutes and 112,771 of them made again. Ours are not both at 90, so judge before turning it on | off, `=1` |
| `XMemMapPhysicalPages` (no switch): a page count whose bytes overflow, or a range that runs past the end of the address space, is refused with null before the card-pool checks, the copy counter or the page slice look at it. Before, `n * PAGE` wrapped (a panic in a debug build) and `pages` was read as a slice of the wrapped `n` | SandBar `upstream/nvictory-port` 346afb7a (GPL-3.0; `crates/victory-hle/src/modules/xmem.rs`, after upstream PR #2552) | not measured here: a correctness guard on an overflow path, with a unit test | always |
| `VICTORY_THIN_UPLOAD_ORDER=1` with thin lists: uploads a texture pass records are queued and claimed by the next submission ahead of its own lists, so a list translated after the pass but submitted before it cannot sample a host copy whose upload has not run. The submission waits at most `VICTORY_THIN_UPLOAD_WAIT_US` (50,000) for the pass. Off: uploads stay on their own list's prelude, as before. `VICTORY_THIN_HEAP_ORDER=1` with thin lists: the refreshes the once-a-frame heap buffer pass finds are queued the same way and go in front of the first list's steps; off: they stay steps of the pass's list. A five-second line reports queued, claimed, skipped, waits and timeouts for each | fork-VIctory-MA b2b1843 (GPL-3.0; `crates/victory-gpu/src/texture/hoist.rs`, `host/heap_order.rs`) | not measured here: there is no number in the source, only the described failure (a frame of black skin or a poster with no alpha; a palette read by index with every character black). Judge by the two `thin upload order` / `thin heap order` lines, and compare the picture with each on | both off, `=1` |
| `VICTORY_PLACE_OURS`, our threads placed beside the title's: `victory-hle` tells `victory-gpu` each affinity mask the title gives a thread, and `cores::decide` places the submitting thread, list translators and helpers from the machine's CPU sets, cores, SMT siblings and last-level caches; on a V-Cache part all of ours stay under the title's larger cache. Off (that fork has it on always): the placement of before. On this CPU the one change would be the eight list translators on the E-cores only | SandBar `upstream/main` cc0f7969 and 6f0c7751 (GPL-3.0; `crates/victory-gpu/src/cores.rs`, `victory-hle/src/modules/kernel.rs`), merged here | not measured here. There (i9-13900K + RTX 5090, opening cutscene): the submitting thread 27.3-28.6 ms and 31.2-33.3 fps against 28.7-29.6 ms and 30.9-31.7; on a 7900X3D the first form was 1.7-3.4 ms slower, which the second commit fixes | off, `=1` |
| `VICTORY_LIST_CPU=1`: the view table and the two tables of host copies of title memory (the title's buffers, and the windows of memory outside them) are read under a lock of the reading thread's own (16 shards, 128 bytes apart, so readers on different processors write no line another reads), and a thread that reads again while it reads takes no lock again; a writer takes every lock in order. Also, a placed texture asked for twice takes what the thread was given before instead of locking the table of them, keyed to the host-copy generation so a decoration bake is never masked. Off: one `RwLock` per table and the table asked every time, as before | fork-VIctory-RTX `e49340b`, `listcpu.rs` (GPL-3.0; from Androtim/MiniVI PR #331) | not measured here. The fork, RTX 5070 Ti 12 GB, 1440p DLSS Quality: the submission's lock wait 8.2 to 3.4 ms, frames over 50 ms 353 to 215, in a bundle with its other CPU cuts | off |
| `VICTORY_TITLE_PRIORITY_MAX=n` (-1 to 2; unset: off): every title thread that asks for a priority held at `n` at most for the whole run (with `VICTORY_STARTUP_PRIORITIES` that switch's own rule comes first), but for "time critical" (the title's audio thread), which is kept. Ten of the title's job threads ask for "highest" and spin while they wait; above the submitting thread and its helpers they take their processors from them | Darner `a606a44` (GPL-3.0) | not measured here. Darner, Series S, RTX 5070 + Ryzen 5 7500X3D: heavy part 44.7 to 40.8 ms a frame, p99 55.6 to 50.5, the texture stand-in read about five times less often; `=0` (held at normal) is Darner's own default | off |
| A message Streamline repeats is logged the first time and then every 1000th, with how many times it was said; the error still feeds the present-missing and NGX checks on every occurrence. Streamline's leading bracketed marks (time, thread) are left out of what makes two messages the same | Darner `3e6c82f` (GPL-3.0) | not measured here; its #111 had 68,876 identical lines in one 73 MB log | always |
| The settings menu's "save and close" and its restarts save the host pipeline library before the process ends at once, without the rebuild a run's own end does, so the next start does not rebuild what was made since the last save (8 s at most are waited for it; a restart saves before the new start) | Darner `21801e5` (GPL-3.0) | not measured here; the source has no number | always |
| `VICTORY_LOOP_TOTAL=1`: the nested loops of one shader thread stop after a number of rounds together: 65,536 in a compute program, 8,192 in a vertex or mesh program, 4,096 in a pixel program. `=20000` (any number from 2) sets that limit for all of them, `=0` is the old code byte for byte. Until now each loop had a limit of its own (4,096, 256, 128) that began anew each time the loop was entered, so nested loops multiplied. Only programs whose nested loops can pass the limit change. A loop whose count the program itself fixes is left out if the loops around it are fixed too. Loops that all lanes go round together, or that hold a barrier, are counted apart from those each lane leaves alone, so that no lane is missing at a barrier. A loop that holds a waiting barrier and that the lanes leave one by one keeps its own limit only. Past the limit a loop ends as it does at its own limit. Where one branch closes two loops at once, each loop has its own test, and a thread past the limit leaves the program there. (Without the switch the outer one has no limit at all.) Where `VICTORY_LOOPS_WAVE` makes a wave leave a loop together, its threads also stop together. A loop with scalar conditions, in a branch only some threads take, is still cut thread by thread: past the limit, code behind it can see only a part of the wave | this fork, `victory-shader/src/emit/lower/total.rs`; the idea is Leonardo's (its loop guard, GPL-3.0), without its share of a dispatch (LE-165) | not measured. Counted on this PC's book of 19,138 programs: 2,581 change (1,013 compute, 1,567 pixel, 1 vertex, no mesh), all translate and validate, with 0.4 % more code; none has run on the card. Of those, 9 (all compute, among them the tree and prop batch culls) have a branch that closes two loops. For 4 of the 9 the way out of the program is new; none of the 4 has a barrier. 34 have a loop whose wave stops together. Both were run on WARP only, with hand-written programs. In the review such a nest ran 265,519 rounds at a limit of 65,536; in the test now it runs 65,536. A mesh program with such a branch would keep its outer loop without a test; there is none. The first start with it on translates every program again and makes the pipelines of those again: preload. Meant for the hang 0x887A0006 without a page fault; that a nest running away on data not yet there is its cause is a guess. `CS_BatchCullPreSkinnedMeshlets_Prev`, the program others traced, has no loop at all, so this cannot help there. Judge by minutes to a hang against off, several runs each, and by the card's time. Look for holes (a pixel stopped in a loop closed by a plain jump is thrown away) and missing parts of light lists, fog and probes (the programs that nest most): a thread that really needs more rounds is cut short. One loop alone keeps its own limit. 65,536 rounds may still be too many in a dispatch of millions of threads: then try 16384 | off |

Long runs of `Play-Wide` as it is now (frame generation 2x, walked about by itself):

- 27 minutes: median 29.0 rendered fps (slowest 5 % 22.6), card memory 10.6 to 11.4 of 13.5 GB, flat; then the card hung
  (0x887A0006, two nvlddmkm 153 events, 30 submissions in the air, no page fault): the crash of 17:05 on 2026-12-02 and of
  SandBar #21, #42, #43, #44 and #46. A player in #43 traced it twice with DRED to one culling program
  (`CS_BatchCullPreSkinnedMeshlets_Prev`), and played 58 minutes without it.
- 52 minutes with that program left out (`VICTORY_LEAVE_OUT` in this PC's victory-settings.txt, not a default here): no hang,
  characters looked right in the screenshots; median 23.9 fps, in heavier places, so no comparison of the two. One 15 s
  stretch of 0.4 to 1.7 s frames with the card and the submitting thread idle (cause unknown, seen once). One run each way
  proves nothing on its own.
- 56 minutes more the same way, the program left out, SandBar main a1bc0cc4 merged: no hang, closed cleanly; median 28.7
  rendered fps, slowest 5 % 25.9, 0.6 seconds a minute with a frame over 100 ms after the first minutes, the 15 s stretch did
  not come back. Two runs (108 minutes) without a hang with it left out, one hang at 27 minutes with it in.
- Frame generation 3x and 4x, one minute each: 24.7 rendered, 78 shown (12,800 draws); 22.9 rendered, 92 shown (10,700 draws);
  2x the same hour: 29.0 and 60 (7,900 draws).
  Correction, 2026-12-03 08:00: that run's walk stayed in one small area. A fourth run (13 min measured, ended early, no
  hang) walked through new places: 27.9 fps median, slowest 5 % 21.8, 8.8 frames over 100 ms a minute. The slow seconds go
  with texture refreshes, not with pipelines. Over the four runs, frames over 100 ms a minute: 4.8, 3.6, 0.6, 8.8.

Upstream main up to a1bc0cc4 is merged, without 004eef61's change (settings under another file name: what is saved here would
no longer be read). Tried without gain and not kept: the copies of a refresh longest first, batches of clamps in buffers of their
own, `VICTORY_INDIRECT_BATCH=3`, and the swap chain on a queue of its own with frame generation, so that the next frame does not
stand behind it on the card (paired: +0.11 +- 0.86 ms), and the present's copy sent by the sending thread (paired, 2x: the submit
thread 24.3 to 22.9 ms, the frame -0.13 +- 0.35: the card is the limit with frame generation on). All geometry left out (`VICTORY_MESH_TEST=skip`, a broken picture) takes the card from 25.6 to
17.8 ms and the frame from 33.2 to 29.1: translating mesh shaders with tighter counts could win a part of that at most.

## Live watch (`scripts\watch-rig.ps1`, or `-Watch`)

Read-only, at below-normal priority, every 5 s: the newest play log, Windows' commit, the game's
processes and `nvidia-smi`. Every minute (`-ReportEvery`) a line with rendered fps (median and slowest
5 %), seconds under 10 fps, commit free, the game's memory and CPU, GPU load, VRAM, temperature and power;
while the shader preload runs, its progress instead. At once (and not more than every minute or two):
commit under 5 GB, the layer's memory-pressure and out-of-memory lines, errors in the log, 15 s under
10 fps, the GPU at 84 C, and a hang: the game's log still for 60 s (not with `VICTORY_LOG=warn`) or
Windows finding its window not responding for 15 s. When the game has ended, one line for the whole run.

## Processes left behind

Before a start the launcher lists every `victory.exe` with what it is: the game (`play` / `run`), the
shader preload, or one of its pipeline workers (`warm`). It offers to end only those left behind: a game
without a window, or a preload or worker whose parent process is gone (a closed window or a killed
preload leaves those). A game with its window, or a preload or warm run whose parent still runs, is
listed but left alone: it may be someone's work in progress.

## Tests

```powershell
Invoke-Pester .\scripts\tests      # Pester 3.4 (Windows 10's own) or later 3.x / 4.x; about 3 minutes
```

They run the launcher and the watcher as separate processes against a stand-in `victory.exe` compiled
for the purpose, in a temporary `VICTORY_HOME`: no game files, and nothing of a real setup is read or
changed. Covered: the log summary (crash, close, menus left out), `-Compare` (verdict, noise, too few
runs), `-Set` with commas, `-Check` starting nothing, processes left behind vs work in progress, the
preload's exit code (stopped early, done), the skip choice, the runs file's new columns with older rows
kept, and the watcher's end-of-run line. Not covered: the real game, the window changes and the
fast-core preference (see above for those).

`Play-Wide-Safe.cmd` (`play-wide.ps1 -Safe`) starts `safe\victory.exe` next to the launcher with the switches of the last clean
long drive (2026-12-03 16:34, 11 minutes: no freeze, no crash, 27.7 fps median, 2 to 18 frames over 100 ms a minute).
`Play-Wide.cmd` adds `VICTORY_ASK_NEXT=1`, `VICTORY_SWEEP_BESIDE=1` and `VICTORY_PRESENT_COPY_SENT=1`: built, never run yet (the player
asked for the newest without a test).

## Options

| Option | What |
|---|---|
| `-Exe`, `-Victory` | the title's exe and victory.exe; remembered in `%LOCALAPPDATA%\victory\rig-launcher.json` |
| `-Check` | checks, settings and the command, nothing started |
| `-Summary [-Log <file>]` | a run's summary only |
| `-Cores layer` / `pcores` | see above |
| `-Dlss`, `-Res`, `-FrameGen 0..6`, `-NoFrameGen`, `-SeriesS`, `-Fps` | override what it picked |
| `-Preload auto` / `yes` / `no` | the shader preload. Auto asks yes / no this time / skip for this version (remembered). It counts as done only when victory.exe's preload process exits with 0; stopped early, the next start says how many pipelines are built and offers to go on |
| `-SubmitCore auto` / `on` / `off` | a fast core kept for the submitting thread alone (above) |
| `-Try cores` / `room` / `submit` / `fills` / `land` / `strides`, `-Compare` | A/B tests and their comparison (above) |
| `-NoFullscreen` | leave the window as the layer makes it |
| `-Aspect auto` / `fill` / `21:9` / `32:9` / any `W:H` | full screen's shape (above); F6 steps through them in game |
| `-Wide` | EXPERIMENTAL: the title draws the monitor's shape (above) |
| `-Watch` | a second window with `scripts\watch-rig.ps1` (below) |
| `-Set VICTORY_X=1` | add or override any switch (`-Set "VICTORY_A=1,VICTORY_B=2"` from cmd) |
| `-Yes` | take the default answer to every question |
