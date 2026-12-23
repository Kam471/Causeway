# Starts the game with the program in this folder, in its window, and waits for it to end. Started by
# series-x.cmd (the game sees an Xbox Series X) and series-s.cmd (which passes -SeriesS); both hand on
# -Intro, which keeps the game's intro video.
#
# The game's folder is read from game-dir.txt (configure.cmd writes it), the frame-rate cap and the
# stream budget from options.ini, both in the package's folder, at each launch. The shader cache, the
# game's saves and settings, and the log stay there too: cache\, data\, logs\play.log (written anew at
# each launch).
param([switch]$Intro, [switch]$SeriesS)
$ErrorActionPreference = 'Stop'
$bin = $PSScriptRoot
$here = Split-Path -Parent $bin

# One launch at a time: a second start would share bin, logs, cache and the co-op server.
# A named mutex is freed by Windows when this process ends for any reason (no stale lock).
$launchMutex = New-Object System.Threading.Mutex($false, 'Local\CausewayLaunch')
try { $acquired = $launchMutex.WaitOne(0) } catch [System.Threading.AbandonedMutexException] { $acquired = $true }
if (-not $acquired) { Write-Host 'Causeway is already starting/running; not starting a second copy.'; exit 1 }

$gameFile = Join-Path $here 'game-dir.txt'
if (-not (Test-Path $gameFile)) { throw 'no game-dir.txt: run configure.cmd first' }
$gameDir = (Get-Content -LiteralPath $gameFile -TotalCount 1 -Encoding UTF8).Trim()
$title = Join-Path $gameDir 'game_scarlett_master.exe'
if (-not (Test-Path $title)) { throw "no game at ${title}: run configure.cmd again" }

# options.ini: `key = value` lines, `;` starts a comment. A key left out keeps the value below.
$ini = Join-Path $here 'options.ini'
$opt = @{ frame_rate = '60'; stream_budget = 'default' }
if (Test-Path $ini) {
    foreach ($line in Get-Content -LiteralPath $ini -Encoding UTF8) {
        $t = ($line -replace '[;#].*$', '').Trim()
        if (-not $t) { continue }
        $k, $v = $t -split '=', 2 | ForEach-Object { $_.Trim().ToLowerInvariant() }
        if ($null -eq $v -or -not $opt.ContainsKey($k)) { throw "${ini}: not an option: $line" }
        $opt[$k] = $v
    }
}
if ($opt['frame_rate'] -notin '30', '40', '60') {
    throw "${ini}: frame_rate is 30, 40 or 60, not $($opt['frame_rate'])"
}
if ($opt['stream_budget'] -notmatch '^(default|[1-9][0-9]{0,6})$') {
    throw "${ini}: stream_budget is default or a number of MB (as 2000), not $($opt['stream_budget'])"
}

# Only these switches: none taken over from the shell this is started in.
Get-ChildItem env:LARP_* | ForEach-Object { Remove-Item "env:$($_.Name)" }
# $env:LARP_RESOLUTION = "5120x1440"  # v52 Output size on restart. Includes 3840x1080 and 2560x1080. Unset uses the game or F10.
# $env:LARP_D3DMETAL = "1"  # Wine with D3DMetal only (WinMac 9f4adbb9). Filter unsupported texture aliases and avoid unsafe native RGB32 writes, identify translated shaders and use fallback depth bounds and counters.
$env:LARP_CARD_WAIT_WATCH = "1"  # log long card waits (logging only)
$env:LARP_ALIAS_SHARE = "0"  # OFF 12-14 (CNF v1.0.10: water surfaces on small cards): alias share default off now; 1 opts in
# --- v1.1.0: measured on an RTX 5070 Ti, 12-10 to 12-13 (base fps; =0 / delete the line to change) ---
$env:LARP_LAND_SPLIT = "1"  # ON 12-10: 37.5 / 36.8 vs 33.6-37.9 base fps (not worse)
$env:LARP_SCOPED_COPY_BARRIER = "1"  # ON 12-10: with land-split: not worse
$env:LARP_PATCH_INSERTQ = "1"  # ON 12-10: 31.6 vs 30.7-33.3 base fps, 2 sites native, no crash
$env:LARP_BCPACK_AVX2 = "1"  # ON 12-10: byte-identical texture decode on AVX2; 3 runs, no crash, picture clean
$env:LARP_SL_BUFFERS = "2"  # ON 12-11: 35.3 vs 33.2 base fps, 44 vs 49 ms, p99 31.6 vs 33.5 ms: better
# $env:LARP_SUBMIT_FAST = "1"  # off by default: submit-thread fast paths (VODKA PR 2882); uncomment to try, only "1" turns it on
# $env:LARP_SL_39_BACKOFF = "0"  # on by default: a Streamline result-39 refusal is re-asked at most once a second, not every present; uncomment for the old immediate retry
# $env:LARP_SL_RESUME_RESET = "0"  # on by default: a tagged gap over 100 ms, or a refused switch-on, resets DLSS-G continuity instead of chaining onto the stale earlier frame; uncomment for the old chaining
# $env:LARP_SL_RESIZE_RESET = "0"  # on by default: a resize refreshes the sizes handed to Streamline and clears stale frame-gen stall counters; uncomment for the old first-frame latch
# $env:LARP_MVFG_RETIRE = "0"  # on by default (larpcity PR 6863, ExzoTikStyle): retire replaced MVFG depth/motion history with its list, size MVFG from the motion grid and resample mismatched depth; uncomment for the old unretired render-sized MVFG
# $env:LARP_SL_REARM_RELEASE = "1"  # off by default: a stuck one-frame DLSS-G rearms with a non-retaining off (resources released, then on; refused steps retried); uncomment only to A/B it
# $env:LARP_FG_OFF_HOLD = "0"  # on by default (vodka PR 2725): DLSS-G stays off 3 presents after a switch-off before it is asked on again; uncomment for the old immediate off/on
# $env:LARP_FG_OFF_CLEANUP = "0"  # on by default (vodka PR 2918): after frame generation switches off, finished depth/motion input copies are let go on later presents instead of staying in the pool; uncomment for the old one-check cleanup
# $env:LARP_HEAP_LOCK_ALLOC = "0"  # on by default (vodka PR 2834): heap-copy view spans keep their outer endpoints inline, so tracking a copy whose views share one range allocates no tree nodes under the heap lock; uncomment for the old two-tree spans
# $env:LARP_SL_SETOPTIONS_STRICT = "0"  # on by default: a refused DLSS-G switch-off for a resize defers the swap-chain change to the next present instead of resizing over buffers Streamline still holds (larpcity PR #6869); uncomment for the old proceed-anyway
# $env:LARP_NGX_PACING = "0"  # Direct NGX only. Space generated frames on a separate queue from GPU completion. Set to 0 for the old graphics queue.
# $env:LARP_FG_REPORT = "0"  # Include 1x sample counts and focus at report time in Streamline status lines. Set to 0 for the previous fields.
# $env:LARP_FPS_MONITOR = "0"  # Set to 0 for the old F9 cycle and no per-second monitor samples in the local log.
# $env:LARP_PERF_OVERLAY = "monitor"  # F9 starting view. 0 = off, mini = compact, monitor = FPS and plot, medium = full diagnostics.
# $env:LARP_SL_MIDFRAME_WAIT_BOUND = "0"  # on by default: while the FG pacer is armed on the first generated picture, a fence that never signals ends the wait at max(plain cap, 4 frame intervals, 250 ms) and logs fence+elapsed once; uncomment for the old plain cap
# $env:LARP_DLSS_INPUT_GUARDS = "0"  # on by default (larpcity PR 6894, gamingwithhomie): the DLSS feature render size is held to the output size (never below the dispatch size), so NGX is not handed a feature larger than its output; uncomment for the old largest-render-size feature (bad pre-exposure values were already sanitised here)
# $env:LARP_SUBRENDER_STRICT = "0"  # on by default: viewport allocation/sized-free patches land before the viewport copy hooks, callback state publishes only after the final thread-count patch, and a partial recording-thread install stops startup (pad release/cleanup run) instead of running half-patched; uncomment for the old hook order and swallowed failure (larpcity PR #6860)
$env:LARP_SUBMIT_AHEAD = "0"  # OFF 12-11: 33.4 off vs 33.3 on base fps, no gain; owner felt stutter with it on
$env:LARP_JOIN_WAKE = "0"  # OFF 12-11: 31.6 on vs 33.6 off base fps, 51 vs 48 ms: worse
$env:LARP_BARRIER_MERGE = "0"  # OFF 12-11 (with RT_BUILD_BARRIERS): 31.6 on vs 33.6 off base fps, 51 vs 49 ms: worse
$env:LARP_RT_BUILD_BARRIERS = "0"  # OFF 12-11 (with BARRIER_MERGE): see above
$env:LARP_VODKA_HOSTED_LOCKFREE = "0"  # OFF 12-11 (vodka waves 5-8 as a group): 33.7 on vs 34.5 off base fps, p99 33.0 vs 31.8 ms: no gain
$env:LARP_VODKA_STAGE_QUICK = "0"  # OFF 12-11 (vodka waves 5-8 as a group): 33.7 on vs 34.5 off base fps, p99 33.0 vs 31.8 ms: no gain
$env:LARP_VODKA_ARENA_CACHE = "0"  # OFF 12-11 (vodka waves 5-8 as a group): 33.7 on vs 34.5 off base fps, p99 33.0 vs 31.8 ms: no gain
$env:LARP_VODKA_VAS_SKIP = "0"  # OFF 12-11 (vodka waves 5-8 as a group): 33.7 on vs 34.5 off base fps, p99 33.0 vs 31.8 ms: no gain
$env:LARP_VODKA_SCRATCH_WORDS = "0"  # OFF 12-11 (vodka waves 5-8 as a group): 33.7 on vs 34.5 off base fps, p99 33.0 vs 31.8 ms: no gain
$env:LARP_VODKA_BYTE_VIEWS = "0"  # OFF 12-11 (vodka waves 5-8 as a group): 33.7 on vs 34.5 off base fps, p99 33.0 vs 31.8 ms: no gain
$env:LARP_VODKA_VBIB_DEDUP = "0"  # OFF 12-11 (vodka waves 5-8 as a group): 33.7 on vs 34.5 off base fps, p99 33.0 vs 31.8 ms: no gain
$env:LARP_VODKA_AVX2_COPY = "0"  # OFF 12-11 (vodka waves 5-8 as a group): 33.7 on vs 34.5 off base fps, p99 33.0 vs 31.8 ms: no gain (also disables LARP_SAFECOPY_NT below)
# $env:LARP_WATCH_LOCKFREE = "0"  # on by default (VODKA PR #2867, skuza-oss/vodka): a title-memory read that cannot overlap a mapping change registers lock-free and drops without the spans lock; uncomment for the old locked path
# $env:LARP_SAFECOPY_NT = "0"  # on by default (VODKA PR #2869, skuza-oss/vodka): copies of 4096 bytes or more use AVX2 non-temporal streaming stores so a large upload does not evict hot title/layer data from CPU cache; only with LARP_VODKA_AVX2_COPY on (off above); uncomment for the old plain AVX2 stores
$env:LARP_VODKA_MIPS_WAVE = "0"  # OFF 12-11 (vodka waves 5-8 as a group): 33.7 on vs 34.5 off base fps, p99 33.0 vs 31.8 ms: no gain
$env:LARP_VODKA_MIPS_TRIM_ONCE = "0"  # OFF 12-11 (vodka waves 5-8 as a group): 33.7 on vs 34.5 off base fps, p99 33.0 vs 31.8 ms: no gain
$env:LARP_VODKA_SKIP_USED_BY = "0"  # OFF 12-11 (vodka waves 5-8 as a group): 33.7 on vs 34.5 off base fps, p99 33.0 vs 31.8 ms: no gain
$env:LARP_TARGETED_BARRIERS = "0"  # OFF 12-13 (kit 6, LarpRTX): on, the game closed ~18 s after start (host command list would not close); off in code too
$env:LARP_KEEP_WORLD_LOAD = "0"  # OFF 12-14 (kit 8, larpcity): with timer resolution on, 30.8-33.2 vs 33.2 fps with both off; one start hung with both on
# $env:LARP_WARM_MANIFEST_LCITY = "0"  # larpcity 729379e1/79b713e0: panel, overlay, display, DualSense, haptics and host fast path switches keep the warm manifest (0 restores the old identity)
# $env:LARP_WARM_PROFILES = "0"  # Keep up to four warm pipeline indexes. Set to 0 to use the original single file.
# $env:LARP_RETIRE_GROUPS = "0"  # Group GPU objects waiting on the same submission. Set to 0 for the original per-object checks.
# $env:LARP_PIPELINE_WORKERS = "4"  # Shader compile threads, 1 to 24. Leave commented for Auto. Preload thread overrides take priority.
# $env:LARP_WORLD_LOAD_HIGH_CAP = "0"  # larpcity 79b713e0: world load caps 2048/4096 on PCs with 32/48 GiB commit headroom and enough physical RAM (0 restores the 1024 ceiling; only with LARP_KEEP_WORLD_LOAD on)
# $env:LARP_WORLD_PIPE_SERIAL = "0"  # on by default (larpcity PR #6886, ExzoTikStyle): world-load pipeline places are reserved and released under one lock, so a build finishing cannot drop a late world's place (0 restores the old reserve/release)
# $env:LARP_CONSOLE_ORDERLY = "0"  # larpcity 6d00aae1: Ctrl+C / console close drains queued saves before releasing the pads (0 restores the pad-only release)
# $env:LARP_REPLAY_DIRTY_FAST = "0"  # on by default (vodka 24c529a): dirty replay setters off recording threads skip the full save/restore/TLS thunk; uncomment for the old full thunk
# $env:LARP_DESC_SPIN_YIELD = "0"  # on by default (vodka 4d323f0): descriptor record reads yield at 64 spins and sleep after 128 instead of 2048 spins; uncomment for the old 2048-spin budget
# $env:LARP_FENCE_LATCH = "0"  # on by default (larpcity PR #6859, ExzoTikStyle): a fence wait that reached its value stays reached if a deferred signal rewinds the value (10 then 5); uncomment for the old raw-value wait
# $env:LARP_STARTUP_EXEC_IN_PLACE = "0"  # on by default (larpcity PR #6868, ExzoTikStyle): the startup executable is patched in its own allocation instead of original-plus-patched-copy; uncomment for the old two-copy preparation
# $env:LARP_BVH_INDEX_GUARD = "0"  # on by default (larpcity PR #6856, ExzoTikStyle): a drawable with no packed indices and no index buffer counts zero indices instead of reading index metadata at a null address; uncomment for the old unguarded read
# $env:LARP_PIECES_UPLOAD_ACCOUNT = "0"  # on by default (larpcity PR #6855, ExzoTikStyle): submissions deduct only queued upload bytes and cancelled uploads wake waiters instead of a 1 s timeout; uncomment for the old zeroing accounting
# $env:LARP_PIECES_RELEASE_TAKE = "0"  # on by default (vodka PR 2844): a whole-page streamed-geometry release takes each page list once instead of re-checking every piece for overlap; uncomment for the old overlap-filtered scan
# $env:LARP_RESOLVE_VALIDATE = "0"  # on by default (larpcity PR #6862, ExzoTikStyle): an MSAA resolve goes whole only when both sides are Texture2D with matching base and selected-mip sizes, clipped to the smaller selected mip otherwise, and a mismatched resolve is skipped instead of sent unchecked; uncomment for the old unchecked resolve
# $env:LARP_COMMIT_LOAD_FAST = "0"  # on by default (larpcity PR #6845, SergeAx): a full world load stops refreshing the commit guard on every pipeline creation, and system commit is read with GlobalMemoryStatusEx instead of K32GetPerformanceInfo; uncomment for the old readings
# $env:LARP_BULK_16G = "0"  # on by default (VODKA PR #2915, skuza-oss/vodka): on a PC with 16 GiB RAM or less the bulk shader-build pause thresholds are halved, so startup keeps more workers when free RAM is low; uncomment for the old thresholds
# $env:LARP_WATCHDOG_FEED_IDLE = "0"  # on by default (VODKA PR #2983, skuza-oss/vodka): the title watchdog is also fed while no frame has begun for a few seconds, so a long hitch outside pipeline building does not end the run; uncomment for feeding only during pipeline waits
# $env:LARP_LIVE_STATE_REUSE = "0"  # on by default (VODKA PR #2946, skuza-oss/vodka): identical graphics states are shared during live pipeline creation; uncomment for a fresh state per pipeline
# $env:LARP_PENDING_PIPELINE_BOX = "0"  # on by default (VODKA PR #2976, skuza-oss/vodka): pending pipeline records stay pointer-sized until a successful result is kept, saving memory under pressure; uncomment for the old publication
# $env:LARP_CARD_BARRIERS = "0"  # on by default (vodka 17b0a51 + 7e11294): card-side constants copies use scoped enhanced buffer barriers instead of legacy transitions + a (global) UAV barrier; uncomment for the old legacy path
# $env:LARP_DESC_TABLE_EPOCH = "0"  # on by default (vodka 24c529a): direct descriptor record writes advance the persistent tables' epochs so cached lists refresh; uncomment for copy-only publishing
# $env:LARP_DESC_REBIND = "0"  # on by default (larpcity PR #6873, ExzoTikStyle): a buffer refresh outside the logical extent refreshes nothing instead of underflowing the clamp; uncomment for the old unchecked clamp
# $env:LARP_DESC_SUBMIT_REBIND = "1"  # off by default (larpcity PR #6873, ExzoTikStyle): indexed buffer views rebind at the submission drain and failed placed aliases retry; unset/0/off keeps the old making
# $env:LARP_DESC_SNAPSHOT_RELEASE = "0"  # on by default (VODKA PR #2886, fantastic-candy): descriptor heap makes and drops reuse each recording thread's range list under a generation instead of leaking a boxed copy per change; uncomment for the old leaked whole-list publishing
# $env:LARP_ALTENTER_FIX = "0"  # on by default (vodka 30e05ef, Beer-by-Foxhound b001b2f): Alt+Enter association on the real (and plain) DXGI factory plus exclusive-fullscreen recovery at the next present; uncomment for the old parent-only association
# $env:LARP_FAST_TURN_MV = "0"  # on by default (larpcity PR #3362, moistman7, from SASKOMANDO): the title limit on the camera turn between frames is taken out so fast-turn motion vectors are not far too short; uncomment to leave the limit (old behaviour)
# $env:LARP_REFLEX_RESET_DEFER = "0"  # on by default (larpcity PR #6864, ExzoTikStyle): a Reflex mode/limit change waits while a frame token is pinned instead of splitting its markers; uncomment for the old give-at-once
# $env:LARP_REFLEX_SUBMIT_FINAL = "1"  # off by default (larpcity PR #6864, ExzoTikStyle): end the Reflex submission only after the final display list signals, instead of at the present entry; uncomment to take it (unverified live)

# $env:LARP_SRV_REFUSAL_FIX = "0"  # on by default (larpcity PR #6858, ExzoTikStyle): a refused buffer SRV clears its slot (no stale shift/kept buffer), a refused constant reads zeros and a refused scratch view caches nothing; uncomment for the old slot-left-as-it-was publishing
# $env:LARP_STREAM_8GB_HEADROOM = "0"  # on by default (larpcity PR #6865, aptenstudio): no --stream-budget asked on a card under 10 GiB lowers the title pool automatically to the room less 4 GiB (never below 2400 MB), and kept drops are logged apart for the target and the kept side's ceiling; uncomment for the old title budget with no automatic lowering
# $env:LARP_CARD_NONLOCAL_PRESSURE = "0"  # on by default (larpcity PR #6911, ExzoTikStyle): on a discrete adapter at 95% of the shared segment, optional copies stop past 75% local use and the account line says both segments; uncomment for the old local-only figures
# $env:LARP_CARDMEM_ZERO_BUDGET = "0"  # on by default (VODKA 19c68e65 / funk-larp 72572227): a zero DXGI budget counts as no figures for pressure, room and growth instead of always over target; uncomment for the old arithmetic
# $env:LARP_SHARPEN_UPSCALED = "0"  # on by default (larpcity PR #6916, gamingwithhomie, adapted): where the settings name no sharpening strength, the upscaled picture is sharpened lightly at 0.2 (FSR RCAS / DLSS pass; a strength you set is kept); uncomment for the old unset-is-off (the console's unsharpened picture)
# $env:LARP_SHARPEN_HDR_SAFE = "0"  # on by default (layer v42 fix): DLSS linear-HDR output is left unsharpened because NIS/CAS have no local radiance ceiling (v41 default 0.2 blew highlights into bloom bursts); uncomment to restore the old HDR sharpening pass
# $env:LARP_STAGE_SLOT_RECLAIM = "0"  # on by default (larpcity PR #6885, ExzoTikStyle): a recording thread that exits returns its unused staging descriptor slots to the free list and its sweep entry is pruned; uncomment for the old strong holding of every exited thread's mine and slots
# $env:LARP_STAGE_EMPTY_SET_FAST = "0"  # on by default (VODKA PR #2855, skuza-oss/vodka, adapted): an ended staging set that made no views is given back at once instead of queueing an empty record behind a live list; uncomment for the old queueing of every ended set
# $env:LARP_CREATED_RECORD_SKIP = "0"  # on by default (VODKA PR #2874, skuza-oss/vodka, adapted): after the first save scan, pipelines already saved do not copy their record into the save queue again (their shaders still do); uncomment for the old copy-every-record queue
# $env:LARP_TDR_ADVICE = "0"  # on by default (larpcity PR #6875, gamingwithhomie, adapted): the device-removal report advises a longer TdrDelay only for a timeout reason and names NVIDIA's shader heap when its driver-profile bit is not set; uncomment for the old report
# $env:LARP_REFLEX_STATE_GATE = "0"  # on by default (larpcity PR #6897, ExzoTikStyle, adapted): Streamline Reflex sleep, mode changes and markers are serialized, the latency sample is skipped while one is in flight and a missing slReflexGetState no longer ends Streamline setup; uncomment for the old unguarded calls
# $env:LARP_LATENCY_REPORT = "1"  # off by default. Sample Reflex simulation-to-GPU latency every 5 s for F9, monitor and history. The state gate adds per-stage averages and maxima.
# $env:LARP_COPYBACK_RETAIN = "0"  # on by default (larpcity PR #6889, ExzoTikStyle): a recorded readback copy keeps its source texture until the submission runs, and a released texture forgets its pending first copy before its host copy retires; uncomment for the old behaviour
# $env:LARP_READBACK_UPLOAD_SNAPSHOT = "0"  # on by default (funk-larp 6db1130d / DILIH 3cce94856): readback uploads take their bytes and hash under the seqlock, retrying or resending after a landing; uncomment for the old single read
# $env:LARP_THIN_LIST_RELEASE = "0"  # on by default (VODKA PR #2817, skuza-oss/vodka): a list done recording lets go of its card-copy notes instead of holding them into its next recording; uncomment for the old notes held until the next submission
# $env:LARP_XMEM_LATE_COMMIT = "0"  # on by default (larpcity PR #6901, ExzoTikStyle): a later partial MEM_COMMIT inside a 64 KiB placeholder reservation replaces the placeholder gaps it spans (mapped views and committed private pages stay, alias-pool views stay reserved; commit-only requests only, failures roll back); uncomment for the old plain host commit that fails there
# $env:LARP_WINE_XMEM = "0"  # on by default under Wine. Verify split allocations and keep adjacent 64 KiB placeholders usable after replacement.
# $env:LARP_ROSETTA_ZERO = "0"  # on for Apple Wine. Translate AMD cache-line clearing loops at load time.
# $env:LARP_ROSETTA_CLWB = "0"  # Leave CLWB loops to the existing exception path on Rosetta
# $env:LARP_ROSETTA_WIDE = "1"  # split unaligned AVX stores on Rosetta (WinMac 9f4adbb9)
# $env:LARP_WINE_PCM = "1"  # Optional static spatial objects to stereo on Wine (WinMac 9f4adbb9).
# $env:LARP_APPLE_PADS = "1"  # Optional controller pipe from the Mac launcher.
# $env:LARP_APPLE_RUMBLE = "1"  # Optional handle vibration with Apple gamepads in the Mac launcher.
# $env:LARP_ROSETTA_FOCUS = "0"  # 0 keeps controller input while another Mac app is in front
# $env:LARP_ROSETTA_KEYS = "0"  # Mac Wine: F2, F9 and F10 alone. Use the old pointer handling.
# $env:LARP_ROSETTA_SCROLL = "0"  # use the original mouse wheel handling on Rosetta
# $env:LARP_APPLE_PRESSURE = "0"  # ignore macOS memory warnings and use existing GPU limits alone
# $env:LARP_APPLE_BUDGET = "0"  # Mac memory preset only. Use the original streaming share and DXGI figures alone
# $env:LARP_CROSSOVER_BOTTLE = "0"  # Mac launcher only. Use WINEPREFIX alone for a custom CrossOver wrapper.
# $env:LARP_APPLE_BACKUP = "1"  # Mac launcher only. Protect save folders before Play. Off to keep backups manual.
# $env:LARP_APPLE_HOME = "0"  # 0 before opening the Mac launcher restores the original system layout
# $env:LARP_APPLE_PROFILES = "0"  # 0 hides named profiles in the Mac launcher only
# $env:LARP_APPLE_REVIEW = "0"  # 0 restores launching with the latest Mac setup even after it changed
# $env:LARP_APPLE_HISTORY = "0"  # 0 skips session summaries in the Mac launcher
# $env:LARP_WINE_PCM_FOLLOW = "0"  # keep Wine stereo on its original output
# $env:LARP_WINE_SPATIAL_WAIT = "0"  # Restore the eight-event limit for the Wine spatial audio check
# $env:LARP_WINE_SPATIAL_RETRY = "1"  # allow one more event for a full Wine spatial buffer in Play
# $env:LARP_WINE_PCM_BUFFER = "1"  # Wine stereo: add four packets and refill after a gap
# $env:LARP_ROSETTA_AVX = "0"  # on for Rosetta. Verify advertised AVX2, FMA and F16C in an isolated process if OSXSAVE is absent.
# $env:LARP_CROSSARCH_DETECT = "0"  # Use the old Wine CPU brand check even with CrossArch.
# $env:LARP_ROSETTA_STORES = "0"  # on for Apple Wine. Use resumable writes on tracked pages. Set 0 for original stores.
# $env:LARP_WINE_TLS_UNLOAD = "0"  # Do not restore the original static TLS index on Wine before unloading
# $env:LARP_METAL_MESH_GUARD = "0"  # on with D3DMetal. Skip oversized meshes to avoid a GPU stall (WinMac 9f4adbb9).
# $env:LARP_METAL_MESH_LINK = "0"  # on with the D3DMetal mesh limit. Keep only needed outputs on oversized meshes (WinMac 9f4adbb9).
# $env:LARP_METAL_MESH_REPLAY = "0"  # D3DMetal: skip mesh draws that require the compute fallback.
# $env:LARP_METAL_MESH_WEIGHTS = "0"  # skip mesh draws that require unavailable pixel barycentrics
# $env:LARP_METAL_TRIANGLE_WEIGHTS = "0"  # skip vertex draws that require unavailable pixel barycentrics
# $env:LARP_METAL_AUTO_RT = "0"  # D3DMetal: restore the DXR 1.1 requirement and original builder hooks.
# $env:LARP_METAL_VIEW_FILLS = "0"  # Allow queue submissions during D3DMetal view heap initialization
# $env:LARP_METAL_RGB32 = "0"  # D3DMetal: use the old RGB32 reads and drop unsupported writes
# $env:LARP_METAL_QUEUE_RECOVERY = "0"  # D3DMetal: disable queue health checks and recovery
# $env:LARP_METAL_SHADER_INDEX = "0"  # keep the complete recorded shader catalog in memory when using D3DMetal
# $env:LARP_METAL_PIPELINE_LIBRARY = "1"  # D3DMetal: store one checked library per compiled pipeline
# $env:LARP_METAL_SPLIT_UNKNOWN = "0"  # keep the original list of indirect dispatches to split under D3DMetal
# $env:LARP_METAL_TILES = "1"  # D3DMetal: check and map large geometry buffers on Rosetta
# $env:LARP_METAL_LOCK_RECOVERY = "0"  # D3DMetal: leave abandoned image locks alone.
# $env:LARP_METAL_VOLUME_READS = "0"  # D3DMetal: keep writable to readable 3D texture transitions in the original queue call.
# $env:LARP_METAL_UAV_SIZE = "0"  # Restore implicit writable texture levels on Wine with D3DMetal
# $env:LARP_METAL_SAMPLE_OFFSETS = "0"  # keep the earlier texture sample coverage on D3DMetal
# $env:LARP_METAL_GRADIENTS = "0"  # use the earlier texture gradient packing on D3DMetal
# $env:LARP_METAL_GATHER = "0"  # use the earlier f32 gather footprint on D3DMetal
# $env:LARP_METAL_PRESENT_MAX = "720"  # D3DMetal: bound the final image to 720, 1080 or 1440p
# $env:LARP_METAL_LIGHT_COPY = "1"  # D3DMetal: copy packed lighting to a separate texture
# $env:LARP_METAL_ATOMIC_LOCKS = "0"  # Restore native 64-bit image atomics on Wine with D3DMetal
# $env:LARP_METAL_LOCK_BALLOT = "0"  # D3DMetal: use the shorter image lock vote
# $env:LARP_METAL_ATOMIC_UMAX = "1"  # D3DMetal: combine unsigned maxima before locking
# $env:LARP_WINE_HLSL = "0"  # on by default under Wine. Use Wine-compatible screen, overlay, compute and ray preparation helpers.
# $env:LARP_DRIVER_CACHE_TRIM = "60"  # seconds between NVIDIA cache checks. Automatic uses 60 on Windows and 0 under Wine.
# $env:LARP_MAP_DRAG_RELEASE = "0"  # on by default (larpcity PR #6921, tasoby with s-shipkov): a world-map drag let go outside the window stops panning at the next move instead of sticking until the next click; uncomment for the old drag-until-next-button-up
# $env:LARP_DSTORAGE_PRESSURE_RETRY = "0"  # on by default (vodka PR #2619, skuza-oss): a streaming read that fails with ERROR_NO_SYSTEM_RESOURCES frees the queued decoded results once and retries the rest of the read once, and a transient store-header read error no longer empties the store; uncomment for the old single try
# $env:LARP_DSTORAGE_GROUP_WRITES = "0"  # on by default (VODKA PR #2826, skuza-oss, adapted: no append_batch here, the writer drains queued entries): small streamed textures group toward 256 KiB per data write with one index write per group, publish only after both land; "0"/"off" = old one-entry-at-a-time writes
# $env:LARP_DSTORAGE_CLOSE_RELEASE = "0"  # on by default (VODKA PR #2967, fantastic-candy, skuza-oss, adapted: no in-memory inflate cache here, so the shed blocks are the decoded-result store's queued entries): closing a streaming file frees its still-queued decoded blocks at once, other opens and the saved cache untouched; uncomment for the old drain-on-schedule behaviour
# $env:LARP_ZLIB_OVERFLOW_PROVE = "0"  # on by default (VODKA PR 2947, hodenbaer, adapted: no archive retry here): an oversized zlib stream is proved by decoding one byte past a full destination, so a truncated exact fit is not reported as overflow; uncomment for the old single message
$env:LARP_TIMER_RES = "0"  # OFF 12-14 (kit 8, mothercore): tested with keep world load, see above
if (-not $env:LARP_BY_HASH_DIR -and (Test-Path (Join-Path $bin 'by-hash'))) { $env:LARP_BY_HASH_DIR = Join-Path $bin 'by-hash' }  # shader-fix lists shipped in bin\by-hash
# --- end v1.1.0 ---
$env:LARP_KEPT_MIPS_MB = "2048"  # cap the kept mip cache at 2 GiB (sized for a 16 GB card); 0 = keep nothing, remove the line to auto-size
# --- 1.4 layer ports (12-14): default on where the layer default is on; "0" turns them off ---
# $env:LARP_RT_REFIT_LEASE = "1"  # OP-lite opt-in (default off until the same-call lease hazard is fixed): refits that cannot happen in place build in layer memory
$env:LARP_SMALL_CARD_HEAPS = "1"  # Des and Shy pack v5 design: 32 MiB card heaps and tighter spares for 8 GB cards (LARP_TEX_BLOCK_MB still wins)
# $env:LARP_TEXHEAP_RETRY = "0"  # on by default: a failed placed-texture allocator make is retried with 1 s..60 s backoff, and a texture miss while the allocator is not ready is left for a later frame instead of cached for the run; uncomment for the old permanent failure cache (larpcity 47207067 #4950)
# $env:LARP_DESCRIPTOR_HEAP_RETRY = "1"  # off by default: a failed host descriptor heap make is retried with 1 s..60 s backoff and queued writes replayed, instead of the failure being cached for the run; uncomment for the retry (larpcity PR #4942, adapted)
$env:LARP_VIEW_SLACK = "1"  # Gimzzy V4.8: typed views reach 4096 bytes past their count, clamped to the host copy
$env:LARP_KEPT_OVER_DROP = "1"  # Gimzzy V4.8: drop kept mips oldest first over target, at most 64 MiB a frame
$env:LARP_SAMPLER_POINT_1X = "1"  # Gimzzy V4.8 / Legend: a 1x point sampler stays a point tap
$env:LARP_WATER_CLEAR = "1"  # CNF v1.0.10 / Gimzzy V4: clear water targets where the title clears them (0 restores the old way)
$env:LARP_TEX_MEDIUM_KB = "2048"  # Gimzzy V4.8: medium texture heaps up to this size; 0 puts them with the large ones
# $env:LARP_SOFT_RT = "1"  # gleb4456: software ray walks for cards without hardware ray tracing (slower; clear the shader cache after flipping)
# $env:LARP_ALLOW_NO_RT = "1"  # gleb4456: run below ray-tracing tier 1.1 instead of exit 78
$env:LARP_STALL_S = "5"  # stall reports at 5 s and every thread's stack at 15 s
$env:LARP_LONG_FRAME_MS = "250"  # a line for each frame over 250 ms (0 = off)
$env:LARP_AUDIO_BUFFER_MS = "100"  # 60 ms of XMA decoded ahead crackled at ~26 fps; 100 rides the heavy sections
$env:LARP_AUDIO_LOCK = "1"  # keep the APU heap in the working set (long-session crackle)
# $env:LARP_XMA_BLOCK_COPY = "0"  # VODKA fcffdc1. Copy decoded samples in blocks at normal volume. Set to 0 for the original loop.
$env:LARP_MEM_ACCOUNT = "1"  # the card account at info while over the target
$env:LARP_FULLSCREEN = "on"  # legacy borderless alias (set LARP_WINDOW_MODE for windowed, borderless or fullscreen)
# $env:LARP_HDR = "1"  # quality: HDR10 output when Windows HDR is on
$env:LARP_HDR_PAPER_WHITE = "150"  # quality: SDR UI brightness on the HDR10 output, nits (80..500)
# $env:LARP_RAY_TRACING = "reduced"  # optional: disables RT dynamic shadows (commented to avoid conflicting with LARP_RT_PRESET below)
$env:LARP_RT_FAST_TRACE = "1"  # perf: structures built to be walked, not to be built (same geometry and hits; 0 = the title flags, 2 = every build)
# $env:LARP_RT_UPDATE_REVALIDATE = "1"  # deep-dive-13 (larpcity PR #6887): ray tracing updates are rechecked when recorded and a fallback full build reacquires its span; on by default, 0/off restores the old reserved-size build
# $env:LARP_RT_TABLE_RELEASE = "0"  # on by default (VODKA PR 2892): a stale ray tracing instance table is handed to host retirement between builds once it has been obsolete for a sweep, instead of being held until the next build; uncomment for the old keep-until-next-build behaviour
# $env:LARP_RT_SKIP_SMALL_RUNS = "0"  # on by default (VODKA PR 2954): ray tracing allocation searches skip free ranges too small for the request instead of rescanning them; uncomment for the old scan-from-the-start behaviour
$env:LARP_F16_NATIVE = "1"  # perf: the 16-bit narrowing by a shorter sequence, bit-identical to the emulation (GIMZZY 3.0 port; first start rebuilds the shader cache)
$env:LARP_MESH_EXACT = "1"  # perf: mesh programs pass their own vertex/primitive counts, not the declared maxima (GIMZZY 3.0 port; no plan = today's path)
$env:LARP_WEATHER_FIX = "1"  # 12-09: weather and seasons move again (sov87/DILIH #209); the season catch-up is saved: data backed up first
$env:LARP_RAIN_FIX = "1"  # 12-09 (ab-1212: no more 2 s hitch): rainy weather types given a preset that rains (KetcappDev, MIT); memory only, nothing saved
# --- Extras (12-09): performance items from the Extras package and the Delusion view-finish guard; folded into the daily launcher 12-09 17:25 ---
$env:LARP_BUFFER_AHEAD = "1"
$env:LARP_HEAP_AHEAD = "1"
$env:LARP_COPY_SLABS = "1"             # v73 default (was "verify"): removes sampled zero-check & double-read overhead
$env:LARP_ONE_MAKER = "1"
$env:LARP_VIEW_SHAPES = "1"
$env:LARP_RECORD_SIDE = "1"
$env:LARP_RECORD_SIDE_PARTS = "priority"
$env:LARP_VIEW_FINISH_GUARD = "1"      # acts: leaves an absent entry out instead of crashing (report mode saw none)
# $env:LARP_FG_ONE_LIST = "1"  # perf: FG eval and first shown picture in one list/present (A/B: neutral on this GPU-bound scene; uncomment to try)  # perf: frame generation's evaluation and first shown picture in one list and one present
$env:LARP_HEAPFEED_PRUNE = "1"  # perf: drop heap-feed copies a later copy of the same send covers whole
$env:LARP_UPSCALER_SCALE = "0.5"  # quality: DLSS Performance, the mode preset M is tuned for (0.45 was tagged UltraPerformance)
$env:LARP_WIDE_FILLS = "1"  # cpu: batch upload-memory fills at their dependency points (0 = one at a time)
$env:LARP_TEXTURE_AT_CACHE = "1"  # cpu: per-thread placed-texture lookup cache (0 = global map each time)
# $env:LARP_KEEP_DRAWN_PIPELINES = "0"  # if the seeded 4,969-PSO menu warmup feels too slow
# $env:LARP_QUAD_VARIANT_WAIT = "1"  # restore waiting for quad-mask variants (default: draw with the base pipeline)
# $env:LARP_KEYBOARD = "1"  # GIMZZY: mouse and keyboard play (WASD, mouse look; F2 frees the pointer)
# $env:LARP_OWNED = "STORE_ID1,STORE_ID2"  # add-ons you own: the log's "durable licence asked" names them
$env:LARP_PROMPTS = "live"  # ab-1215 (VODKA): prompts follow the device used last (keyboard/mouse, DualSense, Xbox pad), no relaunch; "auto" = picked once at start
# $env:LARP_DS_NOTCH = "1"  # v56 Optional R2 bump in vehicles. Requires DualSense triggers.
$env:LARP_DS_TRIGGERS = "1"  # 2.0.0: the title's DualSense trigger effects
$env:LARP_DS_HAPTICS = "1"  # 2.0.0: PS5 audio haptics on the DualSense actuators (Darner path)
# $env:LARP_DS_RELEASE_RETRY = "0"  # v56 Restore previous trigger reset handling on HID and SDL.
# $env:LARP_DS_BT_HAPTICS = "0"  # Layer v46: wireless DualSense haptics with haptics and rumble on. USB takes priority. Set to 0 for standard rumble over Bluetooth.
# $env:LARP_PAD_MIXER_GUARD = "0"  # Layer v46: skip inactive pad audio, never stall the game mixer and back off idle USB checks. Set to 0 for the old capture path.
# $env:LARP_PAD_HAPTICS_REARM = "0"  # on by default (larpcity PR #6861, ExzoTikStyle): pad haptics mode changes, pad connection, player exit and shutdown share one latch and capture carries a generation, so reconnecting the pad rearms capture and stale mixer frames from before a suspend are dropped; uncomment for the old behaviour
# $env:LARP_DS_HAPTICS_FLAGS = "0"  # on by default (larpcity #3116 / funk-larp 50bc6834): DualSense rumble/haptics-off flags are set only while motors run or on release, keeping USB audio haptics on when idle; uncomment for 0x03 on every report
# $env:LARP_XGAMESAVE_READ_LENGTH = "0"  # on by default (larpcity PR #6905, ExzoTikStyle): a save blob is read against the length from its opened handle and refused (NO_ACCESS, buffers untouched) if it shrinks or grows during the read, reading at most one probe byte past the expected length; uncomment for the old unbounded read
# $env:LARP_XMA_DECODE_FIX = "0"  # on by default (larpcity PR #6906, ExzoTikStyle): the XMA quantisation step reads a 5-bit extension ending exactly at the frame end and refuses a step cut off mid-extension instead of corrupting the channel step (checked/saturating arithmetic); uncomment for the old step loop
# $env:LARP_SL_FRESH_OPTIONS = "0"  # v52 on by default. Reconfirm DLSS-G after a refused options change.
# $env:LARP_PRESSURE_RELIEF = "0"  # v52 on by default. Allow texture drops and trim idle RT pages at the Windows local VRAM limit.
# $env:LARP_DESCRIPTOR_FAST = "0"  # v52 on by default (VODKA #4539 idea). Inline small descriptor ranges and share the placed-view lookup.
# $env:LARP_VISE = "0"  # v52 Start VISE when installed. Set to 0 to skip VISE, its plugins and scripts.
# $env:LARP_F9_GUIDE = "0"  # v52 Show a p95 interval, budget headroom and 1x reasons in F9. Shift+F9 hides or restores the panel. Ctrl+F9 resets the graph and lows. Set to 0 for the earlier view.
# $env:LARP_WARM = "all"  # v52 Auto queues previously used pipelines once there is enough history. all = previous full queue, used = short list even on first launch, 0 = none.
# $env:LARP_BUFFER_GUARD = "0"  # v52 Guard ahead buffer copies against stale writes and duplicate budget charges. Set to 0 for previous behavior.
# $env:LARP_MENU = "1"  # v52 Legacy F10 settings overlay (off by default). Uncomment to enable F10; use the native in-game Settings tab otherwise.
# $env:LARP_LIVE_MOUSE = "0"  # v52 Mouse look and aim scales apply live in F10 or through NativeSettings. Set to 0 to keep only launch values.
# $env:LARP_BUILTIN_BINDINGS = "0"  # v52 Use the built-in direct layout when Mouse + keys is selected. Set to 0 for controls.ini.
# $env:LARP_CONTROLS = "pad"  # v52 Mouse capture policy. Auto when unset, mnk for mouse, pad to leave the cursor alone.
# $env:LARP_NS_XML = "0"  # v52 Generate the Causeway tab when NativeSettings is installed. Custom XML is preserved.
# $env:LARP_NS_LIVE = "0"  # v52 Apply the pause menu live actions, including mouse speed, within a second of saving.
# $env:LARP_MENU_COAST = "0"  # v52 F10 with the original plum colours and row numbers.
# $env:LARP_OVERLAY_DIRECT = "0"  # v52 Restore the extra overlay copies, resize pass and trial paint.
# $env:LARP_OVERLAY_FIT = "0"  # v52 Restore F9 and F10 sizing based on the game resolution.
# $env:LARP_PROXY_REPORT = "0"  # v52 Hide the optional PC setup list of game proxy libraries.
# $env:LARP_F10_SETTLE = "0"  # v57 Request a picture reset on every step in F10.
# $env:LARP_MAP_KEYS = "0"  # v57 Let mouse movement own the map cursor until the map closes.
# $env:LARP_PANEL_SECONDS = "12"  # v57 Use a 6, 12 or 30 second time axis on the F9 monitor.
# $env:LARP_ALIAS_SYNC = "0"  # v58 On by default with shared alias copies. A texture taken into use waits for the work before it; uncomment for the old no-wait activation.
# $env:LARP_FG_RESET_KEPT = "0"  # v58 On by default. A camera cut or reset shows the game's own picture instead of a generated one from the old shot; uncomment for the old behaviour.
# $env:LARP_PAGER_SMALL_BUDGETS = "0"  # v58 On by default when the stream pool budget is lowered. Keep small map and interface stream budgets; uncomment to scale every category.
# $env:LARP_MVFG_GRID_SCALE = "0"  # v58 On by default. Scale MVFG history motion to the current render grid after a render-scale change; uncomment for the old behaviour.
# $env:LARP_DEFER_UPSCALER_RESET = "1"  # v58 Optional. Keep upscaler and render-scale changes for the next start instead of resetting live in F10; uncomment to defer.
# $env:LARP_ALIAS_LET_GO = "0"  # v59 On by default. After a live render-scale or upscaler reset, free the previous alias pool layout once earlier submissions have finished; uncomment for the old keeping.
# $env:LARP_DESC_READ_YIELD = "0"  # v60 On by default. Yield to preempted writers at 64, 80, 96 and 112 spins before the 1 ms descriptor read wait; uncomment for the single yield at 64.
# $env:LARP_REFLEX_FIRST_FLIP = "0"  # v60 On by default. End Reflex simulation at the first frame heap flip, or at tick return when a tick builds no frame; uncomment for tick-return end.
# $env:LARP_XMEM_STALE_RESERVATIONS = "0"  # v60 On by default. Forget stale XMem reservation entries on reuse and successful 32-bit release; uncomment for the old bookkeeping.
# $env:LARP_D16_BIAS = "0"  # v61 On by default. Scale the console's 16-bit depth bias x256 when hosted as 24-bit depth; uncomment to keep the title's bias as given.
# $env:LARP_BARRIER_COMPUTE_WRITES = "0"  # v62 On by default. Count the compute queue's unordered-access and copy-destination write layouts as written for barrier ordering; uncomment for the old list without them.
# $env:LARP_REFLEX_SLEEP_GUARD = "0"  # v62 On by default. Stop asking the driver for the pre-tick Reflex sleep after five 250 ms+ sleeps in a row until the mode or frame generation changes; uncomment for the old unguarded sleeps.
# $env:LARP_RT_SHORT_SCRATCH = "0"  # v62 On by default. Build a ray-tracing structure in the layer's scratch when the title's scratch range is too small (and keep title-scratch builds when the layer buffer fails); uncomment for the old refusal.
# $env:LARP_MFG_BUILTIN = "0"  # v64 On by default. Built-in MFG unlocker offers up to 5 generated frames on newer NVIDIA cards; uncomment for the old 4x cap.
# $env:LARP_D3D12_BG_MODE = "default"  # v64 D3D12 background processing mode after pipelines drain. Unset or no-work disables it; default keeps the driver's mode. Also allowed or no-profiling.
# $env:LARP_SAVE_RETRY = "0"  # v64 On by default. Retry a busy save read four times over 0.4 s; uncomment for a single try.
# $env:LARP_STORE_MIN_FREE_GB = "50"  # v64 Free GB the texture cache store leaves on its drive; 0 turns the floor off.
# $env:LARP_LOW_RAM_GUARD = "0"  # v64 On by default. Give back decoded data and trim the shader cache when RAM is low; uncomment to disable.
# $env:LARP_FRAME_PACING = "0"  # v64 On by default. Block on picture flips for steady frame pacing; uncomment for the old pacing.
# $env:LARP_FRAME_WAITABLE_TIMER = "0"  # v64 On by default. Use a reusable high-resolution frame wait timer; uncomment for the old sleep/spin wait.
# $env:LARP_VSYNC = "1"  # v64 Off by default. Present with VSync and exact refresh divisors; uncomment to enable.
# $env:LARP_READBACK_BOX = "0"  # v64 On by default. Copy only the requested box and rows in read-backs; uncomment for the old whole-footprint path.
# $env:LARP_TEX_SHAPE_CACHE = "0"  # v64 On by default. Bound the texture shape cache and release evictions outside the lock; uncomment for the old unbounded map.
# $env:LARP_DS_PS5_FEEL = "1"  # v64 Auto applies the PS5 haptic feel when a PlayStation pad is connected; 1 forces it, 0 disables.
# $env:LARP_DSTORAGE_INFLATE_RECLAIM = "0"  # v64 On by default. Shed queued store copies when decode memory runs short and retry once; uncomment to disable.
# $env:LARP_PANEL_KEY = "f9"  # v64 Key that cycles the performance overlay. F10 stays the settings key; off disables the shortcut.
# $env:LARP_SWAPCHAIN_BUFFERS = "3"  # v64 Native swap-chain buffer count, 2 to 4; unset uses 3, 2 restores the old count.
# $env:LARP_PRESENT_MAX_INFLIGHT = "1"  # v64 Presents in flight limit, 0 disables; unset keeps at most buffers minus 2 with frame generation off.
# $env:LARP_SL_PRELOAD = "1"  # v64 Off by default. Load Streamline at startup even with frame generation off; uncomment to enable.
# $env:LARP_HAIR_TABLES = "0"  # v64 On by default. Snapshot hair colour uploads at recording time; uncomment for deferred fills.
# $env:LARP_FED_CBV_SNAPSHOT = "0"  # v64 On by default. Snapshot fed frame-heap CBVs when lists record; uncomment for deferred fills.
# $env:LARP_PROMOTED_CBV_BOUNDS = "0"  # v64 On by default. Bind table constant views to their real descriptor size; uncomment for the old window.
# $env:LARP_DRIVER_CACHE_PRESSURE_TRIM = "0"  # v64 On by default. Take mapped driver-cache views out when RAM pressure starts; uncomment to disable.
# $env:LARP_DECAL_FINITE_MATH = "0"  # v64 On by default. Guard decal roots and reciprocals against zero or non-finite input; uncomment for unguarded math.
# $env:LARP_ROAD_NORMAL_GRADIENTS = "0"  # v64 On by default. Rewrite road material normal gradients with the local by-hash list; uncomment to disable. Rebuilds the shader cache.
# $env:LARP_HEAP_PASS_PARALLEL = "0"  # v64 On by default. Build the per-frame GPU heap view pass with a work-stealing pool; uncomment for the serial pass.
# $env:LARP_COPY_MEMO = "0"  # v64 On by default. Remember shadow-copy lookups within a command list; uncomment for uncached lookups.
# $env:LARP_HEAP_PASS_TRACE_MS = "0"  # v64 Log heap passes slower than this many milliseconds with counts; 0 = off.
# $env:LARP_WAVEC_BARRIERS = "0"  # v64 On by default. Remove redundant thread-group shared-memory barriers in translated compute; uncomment to keep every barrier. Rebuilds the shader cache.
# $env:LARP_FINITE_LEGACY_MUL = "0"  # v64 On by default (off on AMD). Prune legacy multiply sequences proven not to affect finite output; uncomment to keep them. Rebuilds the shader cache.
# $env:LARP_REG_OPT = "0"  # v64 On by default. Sink inputs, rematerialize cb0 loads and promote uniform registers to lower shader register pressure; uncomment to disable. Rebuilds the shader cache.
# $env:LARP_EXCHANGE_BANKS = "0"  # v64 On by default. Alternate two exchange banks in Wave64 compute split across Wave32 halves; uncomment for the old single exchange. Rebuilds the shader cache.
# $env:LARP_TILE_BALANCE_CLAMP = "0"  # v64 On by default. Clamp the ray-traced shadow tile balance cost to its valid range; uncomment to disable. Rebuilds the shader cache.
# $env:LARP_SOUND_LEGACY_MULS = "0"  # v64 On by default. Rewrite legacy sound multiply sequences for programs in the local by-hash list; uncomment to disable. Rebuilds the shader cache.
# $env:LARP_COLD_PSO_EVICT = "1"  # v64 Off by default. Let cold host pipelines go and make them again from their blob; uncomment to enable.
# $env:LARP_COLD_PSO_AFTER_S = "120"  # v64 Seconds a cold host pipeline is kept before eviction; unset 120, floor 30.
# $env:LARP_DSTORAGE_LOW_IO_PRIO = "1"  # v64 Off by default. Hint bulk DirectStorage reader handles as low I/O priority; uncomment to enable.
# $env:LARP_DSTORAGE_MIP_NORMAL_PRIO = "0"  # v64 On by default. Keep foreground mip reads on a normal priority handle; uncomment to use the bulk handle.
# $env:LARP_LOG_HITCH_DETAIL = "1"  # v64 Off by default. Log the lock, prep, submit and wait breakdown on long hitch reports; needs a hitch threshold.
# $env:LARP_FG_F9_ACCEPTED_PRESENT = "0"  # v64 On by default. Count generated frames in F9 only after the preceding Present was accepted; uncomment for unconditional counting.
# $env:LARP_CARD_CBV_ZERO_PAD = "0"  # v64 On by default. Zero-pad short card constant-buffer copies to the full 256-byte slot; uncomment for the old copy.
# $env:LARP_DISPLAY_MODE_ROW = "0"  # v64 On by default. F10 offers one display mode row and migrates the old fullscreen option; uncomment for the old row and switching.
# $env:LARP_WINDOW_MODE = "borderless"  # v64 Windowed, borderless or fullscreen; unset uses the F10 display mode row or the old fullscreen setting.
# $env:LARP_GEOMETRY_CHUNK_MB = "1"  # v64 1 or 2 MiB chunks for streamed geometry large buffers; unset keeps 4 MiB.
# $env:LARP_SHADER_CACHE_FAST_WRITE = "1"  # v64 Off by default. Checksummed shader cache writes without a flush per entry; uncomment to enable.
# $env:LARP_REFLEX_CPU_SLEEP = "always"  # v64 Auto adapts Reflex sleep to CPU load; always restores sleep every tick, never skips sleep unless frame generation or a limit holds.
# $env:LARP_CS_SPIN_FLOOR = "0"  # v64 Critical-section spin floor in cycles, 1 to 16384; 0 = off.
# $env:LARP_SHARPEN_IDLE_TRIM = "0"  # v64 On by default. Free sharpen scratch and copy after 240 idle frames or when sharpening is disabled; uncomment to keep them.
# $env:LARP_WARP_IDLE_TRIM = "0"  # v64 On by default. Free Frame Warp margin targets and output when it is idle or disabled; uncomment to keep them.
# $env:LARP_RR_IDLE_GUIDES = "0"  # v64 On by default. Free decoded RR guide targets when RR is refused or inactive; uncomment to keep them cached.
# $env:LARP_CREATED_HINTS_SPLIT = "0"  # v64 On by default. Draw hints use their own lock instead of sharing the creation record lock; uncomment for the old shared lock.
# $env:LARP_PIPELINE_LOOKUP_FAST = "0"  # v64 On by default. Reuse root-signature lookup buffers and format shader names once; uncomment for fresh allocations.
# $env:LARP_RESIDENCY_FAST_SETTLE = "0"  # v64 On by default. Residency settlement queries only the matching paging fence; uncomment to prune every pending fence.
# $env:LARP_CORES = "split"  # v64 Auto splits AMD CCDs (title on its preferred L3 domain, layer workers on the other); fast restores core binding; title/free also available.
# $env:LARP_RR_RAW = "1"  # v64 Off by default. Beer RR raw reflections with DLSS Ray Reconstruction; needs NVIDIA RTX and DLSS RR.
# $env:LARP_RR_RAW_TITLE = "beer"  # v64 Beer RR title mode: beer, hooks or full. Beer needs LARP_RR_RAW=1 and DLSS Ray Reconstruction.
# $env:LARP_RR_RAW_KEEP = "0x444"  # v64 Beer RR cull keep mask in hex; default 0x444, other masks need diagnostics.
# $env:LARP_RR_RAW_GUIDES = "off"  # v64 On by default. Restore water and glass reflection guide layers; uncomment for off.
# $env:LARP_RR_RAW_SPECMV = "1"  # v64 Off by default. Experimental specular motion vectors for diagnostics builds.
# $env:LARP_RR_RAW_PROBE = "1"  # v64 Off by default. Log reflection probe frames: sparse or 1 (dense).
# $env:LARP_RR_HIT_DISTANCE = "0"  # v64 On by default. Supply the reflection hit-distance guide to DLSS Ray Reconstruction; uncomment to omit.
# $env:LARP_RR_HIT_SOURCE = "prespatial"  # v64 Hit-distance guide source: postspatial (default) or prespatial.
# $env:LARP_RR_HIT_FILTER = "nearest"  # v64 Hit-distance decode filter: bilateral3 (default), nearest or legacy.
# $env:LARP_RR_DENOISER = "light"  # v64 RT reflection denoiser: stock (default), light or raw.
# $env:LARP_RR_RT_BLEND = "on"  # v64 Off by default. Opaque RT denoiser blend: off/stock, strip/on, raw/bypass or 0 to 1.
# $env:LARP_RT_ULTRA = "crisp"  # v64 Off by default. RT Ultra live denoiser preset: auto, crisp, max or raw.
# $env:LARP_RT_EXPERIMENTAL = "1"  # v64 Off by default. Enable Q2+ experimental ray tracing.
# $env:LARP_RT_GI_ULTRA = "1"  # v64 Off by default. Allow Ultra global illumination above High when Q3 is ready.
# $env:LARP_RT_Q3_PROBES = "16"  # v64 Ray-tracing Q3 probe count: 32 (default), 16 or 8.
# $env:LARP_RT_PROBE_ATLAS_32 = "1"  # v64 Off by default. Raise the radiance probe atlas from 16 to 32; breaks interior mirrors.
# $env:LARP_MENU_SHORTCUT = "f6"  # v56 Use F6 to keep F10 free, or legacy for the earlier shortcut behavior.
# $env:LARP_MENU_KEYS = "0"  # v52 Disable reset, undo and device-aware prompts in F10.
# $env:LARP_MENU_PAD = "1"  # v52 Optional, View + Menu on one controller opens F10. The game may see the first press.
# $env:LARP_PERF_PAD = "0"  # v52 Disable L3 + R3 holding for F9.
# $env:LARP_PAD_LOST_NOTICE = "0"  # v52 Disable the controller disconnect notice.
# $env:LARP_CARD_COPY_INDEX = "0"  # v52 On by default. Use the old vector scans for GPU copy conflicts.
# $env:LARP_DLSS_RR_PRESET = "F"  # v52 Optional. Ray Reconstruction model D, E or F, independent of DLSS SR.
# $env:LARP_GYRO_AIM = "normal"  # v52 Off by default. Hold L2 or LT on foot for motion aiming with SDL3. gentle, normal or quick.
# $env:LARP_PANEL_CORNER = "top-right"  # v52 F9 position. Choose a corner or two percentages like 80x20 across the free area.
# $env:LARP_PANEL_COLOR = "navy"  # v52 Background tint for the compact and monitor views.
# $env:LARP_PANEL_SCALE = "120"  # v52 Size of the compact and monitor views in percent, 50 to 200.
# $env:LARP_PANEL_OPACITY = "35"  # v52 Shade strength for the compact and monitor views, 0 to 100. Unset uses 50.
# $env:LARP_PANEL_SMALL_DETAIL = "0"  # v52 Hide frame time and 1% low on the compact strip.
# $env:LARP_WINDOW_REPORT = "0"  # v56 Stop logging output and game window sizes for the session report.
# $env:LARP_PANEL_SENSORS = "1"  # v56 F9 NVIDIA temperature and board power. Use temp or power to show just one.
# $env:LARP_PANEL_PACING = "1"  # v56 Add frame intervals to the F9 monitor. Also adjustable in FPS monitor.
# $env:LARP_PANEL_ROWS = "graph"  # v52 Monitor layout. rates, graph or full. Also adjustable in FPS monitor.
# $env:LARP_PAGING_SHED = "0"  # v53 on by default. Watch texture waits and release spare memory sooner on a full card.
# $env:LARP_TRIGGER_KEYS = "1"  # v53 Optional built-in PC layout. Z and X hold LT and RT. Use - and + for pressure. Shoulder swap moves to B.
# $env:LARP_GAS_RISE_MS = "500"  # v53 Optional W-key time to full gas in ms, 100 to 2000. Releasing W cuts it immediately.
# $env:LARP_ALIAS_SWEEP = "0"  # v54 On with alias sharing. Skip blocked positions during memory layout. 0 restores the original search.
# $env:LARP_SCALE_NAMES = "0"  # v54 Accept F10 mode words as well as numbers for render scale. Set 0 for numbers only.
# $env:LARP_PRESENT_GAPS = "0"  # v54 Record accepted NGX, FSR and MVFG submission gaps for the FPS monitor. Set 0 to leave them out.
# $env:LARP_NGX_HANDOFF = "0"  # v54 On with direct NGX pacing. Space the first flip after each real picture. Set 0 for immediate submission.
# $env:LARP_CRASH_RECORD = "0"  # v54 On by default. Keep each crash header and report together. Set 0 for separate writes.
# $env:LARP_REFLEX_SLEEP = "depth"  # v54 Reflex wait. Default on. Set depth to wait only with a queued frame, or 0 to skip. Skipping can increase latency.
# $env:LARP_SAMPLER_FILL = "0"  # v56 clear the entire sampler heap with the original staging block
# $env:LARP_WHEEL_RELEASE = "0"  # v56 use the scheduled release time for wheel presses
# $env:LARP_WARM_SESSION = "0"  # v57 split the warm pipeline index by session options, including swap chain buffers
# $env:LARP_FENCE_TARGET = "0"  # v55 wait for all queued work even after the requested fence signal arrives
# $env:LARP_URGENT_READS = "0"  # v55 prefer background reads when priority groups have equal service time
# $env:LARP_STREAMED_RANGES = "0"  # v55 always copy streamed ranges before registering a placement
# $env:LARP_UPLOAD_CURSOR = "0"  # v55 rescan every staged upload after each read
# $env:LARP_PAD_TUNE = "8x8x4"  # v55 left, right and trigger dead zones in percent, 0 to 90. End in s for smooth travel
# $env:LARP_PAD_FACE = "both"  # v55 swap the A and B pair, X and Y or both on a controller (ab, xy, both)
# $env:LARP_KEY_PROMPTS = "1"  # v55 keyboard key caps with Xbox prompts. Live changes with input.
# $env:LARP_WC_CHARGES = "0"  # v55 return to counting refused commits on free
# $env:LARP_HISTORY_BOM = "0"  # v55 read pipeline lists without recognizing a UTF-8 byte order mark
# $env:LARP_DPAD_KEYS = "1"  # v55 left Alt and WASD act as the D-pad on the built-in keyboard layout
# $env:LARP_PAD_POLL_MS = "4"  # v56 Sample an active controller every 4 or 2 ms. Unset keeps the normal 8 ms clock.
# $env:LARP_PAD_VIBRATION = "65"  # v55 controller motor and DualSense audio haptics level in percent, 0 to 100
# $env:LARP_SHADOW_EDGES = "0"  # v55 compare GPU changes using the previous run list
# $env:LARP_NGX_OVERLAP = "0"  # v55 use the previous spacing inside direct NGX 4x groups
# $env:LARP_QUAD_FAINT_HIDE = "0"  # on by default (layer v47, Tequila 0.4.2 e39ba54/e3a51c1): a quad mask enabling at most one pixel hides the draw with empty scissors (vertices still store) or drops it storeless while its mask variant is made; uncomment for the old draw-whole fallback
# $env:LARP_KEPT_HOLE_CREDIT = "0"  # on by default (layer v47, larp-more-better v0.7.0 / Tequila 0.4.0 f4227ff): below 15 GiB dedicated VRAM, texheap holes no longer count as free room for kept mips; uncomment to credit holes on every card again
# $env:LARP_DROP_HOLD_MS = "0"  # auto (layer v47, ryuki-v1 v1.3.2): 2000 ms drop hold on cards with 15 GiB or more dedicated VRAM, off below; a number sets ms, 0 turns it off
# $env:LARP_TITLE_WINDOW = "0"  # on by default (layer v47, VODKA #3996 via J-BOX v1.6.0): the swap chain prefers the title's own window (larp.wndproc) and ignores tool/transparent/small process windows; uncomment for the old first-visible-window pick
# $env:LARP_HDR_UI_PREMULT = "0"  # on by default (layer v49, larpcity #240): SDR UI plane over an HDR10 PQ back buffer converts straight colour and weights PQ by the plane alpha for the ONE / INV_SRC_ALPHA blend; uncomment for the old HDR UI branch
# $env:LARP_MIPS_COMPLETE_REPAIR = "0"  # on by default (layer v49, VODKA PR #4020): a complete unshifted 2D read supplies missing levels and slices at the expected base, published only when every piece landed; uncomment for the old partial range
# $env:LARP_WATCH_AFTER_WRITE = "0"  # on by default (layer v49, larpcity #207): our_write tells texevents and heapfeed after the write completed and the guards lock was dropped; uncomment for the old pre-write notification order
# $env:LARP_PIECES_OVERLAP_REPORT = "1"  # default follows diagnostics (off in release): =1 forces the piece-creation overlap scan on, =0 forces it off
# $env:LARP_BUDGET_FIT = "0"  # on by default (layer v49, VODKA PR #4269): planning budget adds up to 3/32 of the system local budget (capped at 768 MiB, LARP_BUDGET_FIT_CAP_MB); uncomment to pass the system budget through
# $env:LARP_LAYOUT_CACHE = "0"  # on by default (layer v49, VODKA a389ba2b / PengVIn): normalized texture layouts cached in 1024 four-way shards; uncomment for the uncached sizing path
# $env:LARP_PLACED_RT = "0"  # auto (layer v51, clancy-larp 970adcc): 2D single-sample render targets in four formats placed in dedicated heaps on RTX 50 native Windows; 1 forces on, 0/off disables; uncomment to disable
# $env:LARP_ALIAS_OWN = "off"  # default auto isolates R11G11B10_FLOAT (format 26) from the shared alias pool when LARP_ALIAS_SHARE=1; uncomment to disable isolation (an explicit list like "26" is strict with no automatic fallback)
# $env:LARP_ALIAS_HEADROOM = "0"  # on by default (layer v51, VIvidia/VIctory-MA): automatic isolation requires VRAM headroom and falls back to the shared layout otherwise; uncomment to disable the gate and keep heap-failure fallback only
# $env:LARP_RT_DECODE_POOL = "0"  # on by default (layer v51, larpcity #340): reuse up to 8 decoded RT input pages (4 under card pressure, 0 over budget) and skip instance UAV waits with no top-level tables; uncomment for a fresh buffer per call
# $env:LARP_MIPS_CPU_DETILE_ONCE = "0"  # on by default (layer v51, funk-larp f6b054d): detile CPU-readable level 0 once into the CPU image and copy rows into the upload footprint; uncomment for the old double detile
# $env:LARP_DSTORAGE_DIRECT_MIP = "0"  # on by default (layer v51, LMB #219 / VODKA 7971c019): plain file reads into held mip buffers read directly into the buffer (keeps READ_RANGE and 1450 split/backoff); uncomment for read-beside-copy
# $env:LARP_BUFFER_SEQ_ISOLATE = "0"  # on by default (layer v51, Tequila v0.3.0 via funk-larp): placed-texture changes stay out of the buffer memo and IA sequence; uncomment for the old shared sequence
# $env:LARP_IA_DEDUP = "0"  # on by default (layer v51, Tequila v0.3.0 via funk-larp): skip identical vertex/index input-assembler sets on the same host list; uncomment to set them every draw
# $env:LARP_RR_FEATURE_RESET = "0"  # on by default (layer v51, Vertex 3.1.2 G3): a freshly made Ray Reconstruction feature resets its history on its first evaluation; uncomment for the old behaviour
# $env:LARP_RT_INSTANCE_SANITIZE = "0"  # on by default (layer v51, VIvidia 3.0.0): non-finite or zero-row RT instance transforms become identity with no BLAS in the internal instance pass; uncomment for the old pass
# $env:LARP_NGX_RELEASE_ASYNC = "0"  # on by default (layer v51, VIctory-MA b3816bd1): NGX feature release/destroy runs on a worker and replaced features retire past in-flight lists; uncomment for synchronous release
# $env:LARP_RAIN_ATMOSPHERE_SYNC = "0"  # on by default (layer v51, VODKA #4407): rainy shower types pick their base from the precipitation tag and copy its atmosphere word while LARP_RAIN_FIX is on; uncomment for the old mapping
# $env:LARP_ANISOTROPY = "16"  # opt-in graphics (layer v51, VODKA #4136): raise 7 title static samplers to 16x; uncomment to enable (first enabled start needs a pipeline re-warm; shader translator cache keys stay valid)
# $env:LARP_RR_DECODE_RING = "0"  # on by default (LMB v0.8.1): VRAM and render-size gated RR guide decode output ring; uncomment for the old single output set
# $env:LARP_VRAM_PRESSURE = "0"  # on by default (LMB v0.8.1): adapt streamed texture detail under sustained VRAM pressure; uncomment to keep fixed texture detail
# $env:LARP_VRAM_TRIM = "0"  # on by default (LMB v0.8.1): age-tiered background VRAM trimmer releases cold caches and empty heaps before budget overrun; uncomment to turn off
# $env:LARP_MID_TIER_COMPACT = "0"  # on by default (LMB v0.8.1): live compaction of fragmented 32 MiB texture heaps on cards under 16 GiB; uncomment to disable
# $env:LARP_COMMIT_GIVE_BACK = "0"  # on by default (LMB v0.8.1): reclaim spare caches and retry once on GPU allocation out-of-memory; uncomment to fail immediately
# $env:LARP_CARD_POOL = "0"  # on by default (LMB v0.8.1): pack small device-local UAV buffers into shared 4 MiB heaps; uncomment for individual committed buffers
# $env:LARP_UPSCALER_ROOM_MB = "512"  # opt-in tuning (LMB v0.8.1): MB of VRAM headroom reserved under the placement cap for frame generation; auto reserves 512 MiB under 16 GiB
# $env:LARP_DLSS_SR_IDLE_RELEASE = "0"  # on by default on tight cards (LMB v0.8.1): release idle DLSS Super Resolution feature while Ray Reconstruction runs; uncomment to keep SR resident
# $env:LARP_LOW_MEMORY = "1"  # opt-in (LMB v0.8.1): force tighter low-memory VRAM guards and upscaler retention; off by default
# $env:LARP_KEPT_FLOOR_MB = "0"  # opt-in tuning (LMB v0.8.1): minimum MB of kept texture mips preserved over budget; default 0 allows full eviction
# $env:LARP_KEPT_RAM_GATE = "0"  # on by default (LMB v0.8.1): gate the kept texture mip cache on free physical RAM and commit; uncomment to ignore host RAM
# $env:LARP_RT_OWN_COMPACTION = "0"  # on by default on non-AMD GPUs (LMB v0.8.1): compact static ray-tracing BLAS allocations to save VRAM; uncomment to keep uncompacted BLAS
# $env:LARP_RT_SPARE_SLABS = "4"  # opt-in tuning (LMB v0.8.1): max spare RT slabs kept pooled (0 to 32, default 4); trimmed under VRAM pressure
# $env:LARP_RT_TRANSIENT_POOL = "0"  # on by default (LMB v0.8.1): pool transient RT UAV scratch buffers across recording passes; uncomment for per-call allocation
# $env:LARP_GATHER_BARRIERS = "auto"  # LMB v0.8.1: BVH gather barrier grouping (auto, on, off); auto enables on non-NVIDIA GPUs
# $env:LARP_LOAD_VEC = "0"  # on by default (LMB v0.8.1): DXIL raw-buffer load/store alignment and vectorization; uncomment to disable (rebuilds shader cache)
# $env:LARP_PHI_FORWARDERS = "0"  # on by default (LMB v0.8.1): DXIL 0-ULP empty PHI-forwarder folding; uncomment to disable (rebuilds shader cache)
# $env:LARP_CBV_REMAT = "0"  # on by default (LMB v0.8.1): DXIL high-pressure host-CBV and constant-offset rematerialization; uncomment to disable (rebuilds shader cache)
# $env:LARP_LOCAL_SCHED = "0"  # on by default (LMB v0.8.1): DXIL intra-block latency-aware load/ALU scheduling; uncomment to disable (rebuilds shader cache)
# $env:LARP_FUSE_CBV_ROWS = "0"  # on by default (LMB v0.8.1): DXIL scalar cbuffer-row fusion; uncomment to disable (rebuilds shader cache)
# $env:LARP_BUFFER_RADIX = "0"  # on by default (LMB v0.8.1): lock-free 2-level 64 KiB buffer address radix table; uncomment for legacy locked map lookup
# $env:LARP_FED_DIRECT = "auto"  # LMB v0.8.1: ReBAR GPU_UPLOAD 4 MiB slab sub-allocator for fed buffers (auto/under16g, all/1, 0/off)
# $env:LARP_REBAR_UPLOADED = "1"  # opt-in (LMB v0.8.1): direct GPU_UPLOAD heap backing for uploaded buffers; off by default
# $env:LARP_RAM_TRIM = "1"  # opt-in (LMB v0.8.1): incremental VirtualUnlock trimmer for cold mapped shader-cache pages; off by default
# $env:LARP_CAS_SHARPEN = "0"  # on by default (LMB v0.8.1): AMD FidelityFX CAS sharpener default when LARP_SHARPEN_MODE is unset; uncomment for NIS
# $env:LARP_HDR_AUTO = "0"  # on by default when LARP_HDR=1 (LMB v0.8.1): auto-toggle Windows HDR on for the game monitor and restore on exit; uncomment to disable
# $env:LARP_DLSS_REACTIVE = "off"  # opt-in (LMB v0.8.1): bind title reactive/transparency masks on DLSS Super Resolution (off, 1 for Preset F, force for any preset)
# $env:LARP_TITLE_PRIORITY_MAX = "0"  # v71: cap title job threads at normal priority on <=12-thread pools (audio stays time-critical)
# --- Layer v72 ---
# $env:LARP_GPU_COUNTERS = "1"  # opt-in (v72): poll Windows GPU counters every 10 s and warn if other apps use >=300 MiB VRAM
# $env:LARP_DS_BT_BUFFER_MS = "64"  # default 64 ms (v72): wireless DualSense Bluetooth haptics buffer (8..=255; was 255)
# $env:LARP_DS_BT_MIN_RATE = "100"  # default 100 Hz (v72): minimum DualSense BT report rate before pausing BT haptics with 10 s recovery (0 = off)
# $env:LARP_DS_RUMBLE_SYNTH = "1"  # opt-in (v72): ducked USB/BT rumble synthesis so motor rumble does not mute game audio haptics
# $env:LARP_DS_LOW_BATTERY_PULSE = "0"  # on by default (v72): gentle low-battery lightbar pulse when wireless DualSense <= 15%
# $env:LARP_DS_IDLE_MINUTES = "15"  # opt-in (v72): auto-power-off idle Bluetooth DualSense after N minutes, ignoring gyro (0 = off)
# --- Layer v73 ---
# $env:LARP_PRELUDE_COPIES = "1"  # opt-in (v73): record plain buffer drains (<2 MiB, <32 MiB on NVIDIA) inline on the graphics submission
# $env:LARP_GLOBAL_TABLE_STRIPES = "1"  # opt-in (v73): 64-stripe per-block global descriptor-table lock
# $env:LARP_SAMPLER_UPSCALER_BIAS = "1"  # opt-in (VODKA texture sharpness): off by default; uncomment to keep the title upscaler LOD bias on material samplers
# $env:LARP_FULL_REFLECTIONS = "1"  # opt-in graphics (vodka 951d0324): trace reflections on the full grid at every quality level, as Ultra does; costs GPU time
# $env:LARP_RR_CAMERA_RH = "1"  # opt-in A/B (LMB v0.8.1): right-handed DLSS RR camera matrix splice; algebraically equivalent, off by default
# $env:LARP_MENU_SIDES = "0"  # on by default: side blur/darken/fade and cutscene bar carry for a centred 16:9 plane; uncomment to turn menu sides off
# $env:LARP_SL_PICTURE_EXTENT = "0"  # on by default: Streamline back-buffer and HUD-less tags use the barred picture rectangle; uncomment for the full window extent
# $env:LARP_COPY_SLABS_LATE_FIX = "0"  # on by default (layer v50, Causeway): rare card copy-slab classes arm low stock only when eligible, low clears before making ends, and a bounded busy card turn counts as answering; uncomment for the old LateStock judgement
# $env:LARP_RR_KEEP_USABLE_GBUFFER = "0"  # on by default (layer v50, Causeway): a transient smaller G-buffer bind falls back to the newest same-layout history entry at least render-size within 4 frames; uncomment for the old single-seen fallback
# $env:LARP_RR_GBUFFER_LOG_MS = "0"  # default 5000 ms per (old,new,kept) size-change line; 0 restores one line per change
# $env:LARP_CARDMEM_REPORT = "0"  # on by default (layer v50, Causeway): INFO card-memory account (card/PC totals, kept mips, system figures, budget/per-class/drop counters) every 30 s and on passing the raw DXGI budget; uncomment for the old debug-only line
# $env:LARP_HITCH_UNATTRIBUTED = "0"  # on by default (layer v50, Causeway): a hitch whose every layer slot is under 5 ms is marked unattributed; uncomment for the old line
# $env:LARP_SL_TOKEN_CACHE = "0"  # on by default (layer v50, VODKA PR #3905): Streamline frame tokens remembered by frame index so interleaved update/submit lookups do not advance its token ring; uncomment for the direct call every time
# $env:LARP_RR_HOLD_FRAMES = "0"  # default 8 (max 60): a Ray Reconstruction guide miss within this many dispatches of the last RR evaluation holds the last RR picture while the RR feature still answers; 0 turns the hold off
# $env:LARP_UI_AREA_FILTER = "0"  # on by default (layer v50, VODKA PR #4290): UI planes larger than the output are area-filtered (coverage-weighted texel average, max 8x8); uncomment for plain bilinear
# $env:LARP_SL_STALL_RESTART = "0"  # on by default (layer v50, larpcity #124): a silent one-frame-a-present DLSS-G stall is retried after 90 presents (~3 s at 30 fps), up to 3 fast tries before the old slow 6000-present retry; uncomment for the old 600-present one-try wait
# $env:LARP_DSTORAGE_SPLIT_RETRY = "0"  # on by default (layer v50, larpcity #255): a 1450 file read above 64 KiB halves its chunk and at or below it retries with bounded backoff under a 500 ms deadline; uncomment for the old single-pass/one-release path
# $env:LARP_DRIVER_CACHE_WARM = "0"  # auto (layer v50, clancy-larp 36fe69f): on for NVIDIA on native Windows (off on Wine/other; 1 forces): map the driver DXCache at the end of loading with a tiny probe compute pipeline on a background thread; uncomment to turn off
# $env:LARP_NVPROFILE_PRESERVE_HEAP = "0"  # on by default (layer v50, VIctory-MA b3816bd1): keep an already-enlarged NVIDIA shader-heap value (1024/2048 MiB) as it is instead of ORing the bit again; uncomment for the old before | BIT write
# $env:LARP_WORKER_STACK_MB = "0"  # default is now 8 MiB on native Windows (layer v50, LarpRTX/clancy-larp; 64 MiB under Wine); 0 restores the platform default, n sets MiB
# $env:LARP_PAGER_SLOT_REST = "0"  # on by default (layer v48, VODKA PR #4232 via J-BOX v1.6.0): released shared pager slots with a pending storage write stay out of reuse until it settles; uncomment for the old immediate reuse
# $env:LARP_APU_RETAIN = "0"  # on by default (larpcity PR #1955, HolyRoses): APU streams and XMA sample buffers kept across activations in bounded buckets/pool, reset on reuse, instead of freed and remade; uncomment for the old behaviour
# $env:LARP_CRASH_DUMP_OUT_OF_PROCESS = "0"  # on by default (larpcity PR #6904, gamingwithhomie): a crashing game starts a second copy of itself (hidden crash-dump subcommand) to write the dump from outside, so a lock a stopped thread holds cannot hang the dump and the game; uncomment for the old in-process dump
# $env:LARP_COMMIT_LIMIT_SURVIVE = "0"  # on by default (larpcity PR #6784): when Windows commit is full (os error 1455) refused commits are retried, recorded for the crash report and explained, streamed data is evicted so the title frees commit, and the crash dump thread stack is precommitted; uncomment for the old behaviour, refusals fail as before with no explanation
# $env:LARP_DS_PLAYER_INDEX = "0"  # 2.0.0: player LEDs from the slot; 0 turns them off
if (Test-Path (Join-Path $bin 'shader-replace-200')) { $env:LARP_SHADER_REPLACE = Join-Path $bin 'shader-replace-200' }  # 2.0.0: the build's compiled shader replacements, when the package has them
if (-not $env:LARP_SHADER_REPLACE) { $env:LARP_SHADER_REPLACE = "0" }  # no compiled replacements in this copy: fall back to the translator instead of stopping
if (Test-Path (Join-Path $bin 'streamline')) { $env:LARP_STREAMLINE_DIR = Join-Path $bin 'streamline' }  # 12-09: Streamline 2.14.16 (DLSS-G with hardware flip metering); 'no-streamline' = the layer's NGX path
if ($env:LARP_STREAMLINE_DIR) { $env:LARP_FRAME_GENERATOR = "streamline" }  # 12-09: frame generation through Streamline when the package has it, else the NGX path
$env:LARP_LOG = "info"  # log level; "info,larp_hle::modules::gameinput=debug" adds pad diagnostics
$env:LARP_CACHE_DIR = Join-Path $here 'cache'  # this package's shader and pipeline cache
$env:LARP_DATA_DIR = Join-Path $here 'data'  # this package's saves and settings
$env:LARP_FRAME_RATE = $opt['frame_rate']
$dlssDir = Join-Path $bin 'dlss'  # 12-15: the one-click Streamline add-on keeps NVIDIA's DLLs in bin\streamline; use that folder when bin\dlss has none
if (-not (Test-Path (Join-Path $dlssDir 'nvngx_dlss.dll')) -and (Test-Path (Join-Path (Join-Path $bin 'streamline') 'nvngx_dlss.dll'))) { $dlssDir = Join-Path $bin 'streamline' }
$env:LARP_DLSS_PATH = $dlssDir
$env:LARP_FSR_PATH = Join-Path $bin 'fsr'

# --- ab-1214 (12-09 evening): fork ports. Lines that are ON cannot change the picture; picture-changing ones stay commented to try ---
$env:LARP_HOLD_CLOCKS = "1"  # ab-1214 fps (VODKA): Windows keeps full CPU clocks for the game and its shader compilers when the window is not in front
$env:LARP_SUBMIT_EARLY_UNLOCK = "1"  # ab-1214 fps (OceanDrive): other threads can submit while one waits for in-flight lists (only acts with 256+ lists in flight)
$env:LARP_MESH_WARM = "1"  # ab-1209 fps (Bandaid): mesh pipelines warmed on their worker, fewer first-use stalls
$env:LARP_MIPS_PRECREATE = "1"  # ab-1209 fps (LarpCeption): mip textures made on the DirectStorage worker, fewer streaming stalls
$env:LARP_FRAME_SPIN = "1500"  # A positive margin selects precise frame waits. Zero sleeps normally.
# $env:LARP_SHORT_SPIN = "0"  # v56 Spin for the chosen margin instead of yielding for the last 250 microseconds.
# $env:LARP_TWIN_SKIP = "1"  # off by default (depth flicker risk with RR); uncomment to skip unused depth copies
$env:LARP_HDR_METADATA = "1"  # ab-1214 picture (VODKA): send HDR10 mastering metadata; the monitor may tone map differently: compare
$env:LARP_DEPTH_PSO_WAIT = "1"  # ab-1214 picture (VODKA): shadows wait for their shaders, no missing shadows early on, but can STUTTER on a cold cache
# $env:LARP_RT_BATCH = "0"  # ab-1214 (OceanDrive): 0 = old ray-tracing instance upload (the new batched one is on by default)
# $env:LARP_DRAW_SCRATCH = "1"  # OFF 12-10 A/B (3 runs each): no fps gain, 3 long frames on vs 0 off. ab-1216 (thanos-larp): reuse each list's draw staging buffers instead of new ones per draw (CPU side; remove the line to turn off)
# $env:LARP_CONST_WORDS = "1"  # OFF 12-10 A/B (3 runs each): no fps gain, 3 long frames on vs 0 off. ab-1216 (thanos-larp): root constants up to 16 words kept inline, no heap vector (CPU side; remove the line to turn off)
# $env:LARP_BARRIER_BATCH = "1"  # OFF 12-10 A/B (3 runs each): no fps gain, 3 long frames on vs 0 off. ab-1216 (thanos-larp): barrier bookkeeping batched, two back-to-back barriers sent as one call (CPU side; remove the line to turn off)
# $env:LARP_BUFOBJ_DIFF = "1"  # ab-1216 (thanos-larp): only the changed 256-byte chunks of written buffers go to the GPU; off until an A/B shows a gain with no frozen or wrong geometry
# $env:LARP_CLAMP_SCOPED = "1"  # OFF 12-10 A/B (3 runs each): no fps gain, 3 long frames on vs 0 off. ab-1217 (OceanDrive): the indirect-draw clamp orders only its own buffer instead of a full GPU barrier (remove the line to turn off)
# $env:LARP_ROOTSIG_CACHE = "1"  # OFF 12-10 A/B (3 runs each): no fps gain, 3 long frames on vs 0 off. ab-1217 (OceanDrive): pipelines with the same root layout share one root signature; faster pipeline creation (remove the line to turn off)
# $env:LARP_MAINT_BATCH = "1"  # OFF 12-10 A/B (3 runs each): no fps gain, 3 long frames on vs 0 off. ab-1217 (OceanDrive): the two per-submission upkeep lists go to the GPU in one call (remove the line to turn off)
$env:LARP_PAGER_BACKOFF = "1"  # ab-1218 (VODKA/larpcity): a refused memory hand-out waits 1 ms instead of spinning a title thread at 100% (stutter while streaming; remove the line to turn off)
# $env:LARP_PAGER_EPOCH = "0"  # on by default (VODKA PR 2858): a full memory release counts once for every waiting slot size instead of twice for small waits; uncomment for the old double count
# $env:LARP_ROOT_BIND_VALID = "0"  # on by default (VODKA PR 2843): a zero or misaligned root constant address, a GPU-owned range with no card copy, or a missing stride/shift heap table stops the draw instead of reading the previous root argument; uncomment for the old stale reads
$env:LARP_ARENA_KEEP = "256"  # ab-1218 (VODKA): keep up to 256 MB of given-back pages committed, fewer VirtualAlloc stalls while streaming (remove the line to turn off)
# $env:LARP_ALIAS_DIRECT = "1"  # ab-1218 (VODKA): copy aliased textures in one GPU copy instead of two; off until a visual A/B
# --- ab-1219 in-game QoL (12-10). ON by default; the commented ones are off on purpose, see their notes. ---
# $env:LARP_FRAME_GENERATION = "4"  # Frame multiplier. 0 forces it off. 2, 3 or 4 for supported hardware. Unset leaves control to F10.
# $env:LARP_FRAME_WARP = "on"  # experimental NVIDIA Reflex 2 Frame Warp (needs a user-supplied nvngx_latewarp.dll in bin\dlss or bin\streamline, or LARP_FRAME_WARP_DLL; also alongside Streamline frame generation by default, see LARP_FRAME_WARP_WITH_FG below; off by default)
# $env:LARP_FRAME_WARP_WITH_FG = "0"  # roll back the FG combo: Frame Warp runs only with frame generation off (unset = runs alongside Streamline DLSS-G; "0"/"off"/"false"/"no" = off; read at launch, restart to change; menus/exposure/non-whole frames stay unwarped)
# $env:LARP_FRAME_WARP_FG_FIELD = "0"  # on by default (tomk134 build 5): tag the warped HUD-less picture plus a rotation distortion field for DLSS-G; "0"/"off"/"false"/"no" = the old un-fielded warp (also set 0 if you raise LARP_FRAME_WARP_ORBIT above 0 under FG; direct path unaffected); read at launch, restart to change
# $env:LARP_FRAME_WARP_FG_ALIGN = "0"  # on by default (VODKA PR #2746): DLSS-G gets the warped camera depth, motion vectors and constants (no distortion field tagged, warp translation kept); "0"/"off"/"false"/"no" = the old LARP_FRAME_WARP_FG_FIELD choice; read at launch, restart to change
# $env:LARP_FW_UI_PLANE = "0"  # on by default (VODKA PR #2808): at 3840x2160 the title keeps its separate UI overlay plane (scene plane stays HUD-less) and single-plane presents are never warped; "0"/"off"/"false"/"no" = exact old single plane at 4K and warp anyway; read at launch, restart to change
# $env:LARP_FRAME_WARP_ORBIT = "1"  # how much of the inferred orbit the warp follows (unset = 0, rotation only, the tomk134 build-5 default; 1 = full orbit, values between blend; mouse unaffected either way; read at launch, restart to change)
# $env:LARP_FRAME_WARP_PITCH = "1"  # how much of the stick foretold up/down turn the warp makes (unset = 0, no foretold stick pitch, mouse unaffected; 1 = full; read at launch, restart to change)
# $env:LARP_FRAME_WARP_PREDICTOR = "legacy"  # adaptive camera-rate predictor by default when Frame Warp runs (VODKA 58888e2); "legacy"/"v1"/"0"/"off"/"false"/"no" = exact old fixed-gain predictor; unset/unrecognised = adaptive; read at launch, restart to change
# $env:LARP_FRAME_WARP_EDGE_PAD = "0"  # mirrored margin in output pixels per side for revealed edges (unset = 96, clamped 256 aligned to 8; 0 = no margin, edge scanline repeats; margin is a reflected edge, not the scene beyond it; read at launch, restart to change)
# $env:LARP_UPSCALER = "dlss-rr"  # DLSS Ray Reconstruction (picture: NVIDIA's AI denoiser for RT reflections/shadows, cleaner but costs a little GPU). Off; uncomment to try. LARP_DLSS_RR_PRESET picks its model
# $env:LARP_RR_KEEP_LARGER_GBUFFER = "1"  # opt-in (Causeway, RR fallback investigation): a smaller transient G-buffer bind does not replace a larger fresh one, so DLSS Ray Reconstruction does not briefly fall back to Super Resolution; only with LARP_UPSCALER=dlss-rr, off by default
# $env:LARP_RR_SPEC_ALBEDO = "f0"  # RR only: environment BRDF guide is on by default (LMB v0.8.1); uncomment to restore bare F0
# $env:LARP_RR_SANITIZE_COLOR = "0"  # RR only: on by default; sanitize non-finite color/guide inputs before DLSS Ray Reconstruction; uncomment for off
# $env:LARP_DLSS_RR_MASK = "off"  # RR only: bias mask on by default; uncomment to disable the DLSS Ray Reconstruction bias mask
# $env:LARP_DLSS_JITTER_32 = "0"  # DLSS only: on by default; use 32-phase jitter sequence for DLSS; uncomment for old phase count
# $env:LARP_RR_REACTIVE_MASK = "1"  # RR only, experimental: reactive mask guide from bright pixels, saturate((luma-4)/12)*0.85 (from Vodka 08aa0a4 car-glass fix). Off by default; A/B on car paint/glass
# $env:LARP_RR_MOIRE_FIX = "1"  # RR only, experimental: signed N.V clamped saturate(abs()) inside the env BRDF (from Vodka 8c65543). Pairs with LARP_RR_SPEC_ALBEDO=envbrdf; no effect with bare F0. Off by default
# $env:LARP_FSR_VERSION = "3.1"  # FSR path only: "3" = first FSR 3.x the runtime lists, "3.1", "4.0.2"; unset = newest offered. A version the runtime lacks falls back to newest (log: "FSR: upscaler version")
# $env:LARP_FSR_AUTO_EXPOSURE = "0"  # FSR path only: stop FSR auto-exposure (FSR 4 dark shadows on RDNA 3/4); pair with the 0.25 below. Any other value = title auto on
# $env:LARP_FSR_PRE_EXPOSURE = "0.25"  # FSR path only: fixed pre-exposure per dispatch, replaces the title's; >0 only, invalid ignored. Works alone too (on top of auto exposure)
$env:LARP_RT_PRESET = "fast"  # 12-10 (DILIH RT defaults: soft shadows + RT structures Low, sun shadows Medium floor). A/B 2+2 runs: 34.3 vs 29.7 base fps (+16%), picture checked. Remove the line for the title's High
$env:LARP_DLSS_PRESET = "K"  # 12-10: DLSS upscaler model K instead of M (cheaper on RTX 50, NVIDIA guide). A/B 2+2 runs: 34.2 vs 29.7 base fps. Remove the line for M (a touch sharper)
$env:LARP_WATER_TAA_SKIP = "1"  # removes the bright blue streaks along shore lines (skips the water reflection resolve); remove to turn off
$env:LARP_KEEP_AWAKE = "1"  # the PC and screen never sleep while the game runs
$env:LARP_NATIVE_ACTIONS = "1"  # game's own PC actions: wheel = weapons, H headlights, G throw, X shoulder swap, Ctrl dive, RMB aim from cars (mouse+keyboard play)
# $env:LARP_WHEEL_ANCHOR_ACTIVE = "0"  # on by default (VODKA PR #2840, skuza-oss): mouse-wheel weapon mappings are created only from an active INPUT_JUMP anchor, so they wait for the on-foot context instead of a loading-screen one; "0"/"off" = old first-inactive anchor
$env:LARP_KEYBOARD_DRIVING = "1"  # WASD pedals/steer, Space handbrake, Shift/Ctrl lean, G/Q/H horn/radio/lights at the wheel
# $env:LARP_IDLE_KEY_POLL = "0"  # on by default (VODKA PR #2871, skuza-oss/vodka): the keyboard scan is skipped while GetLastInputInfo shows no new key or mouse input (32 ms settle, window-message wakeup, 1 s safety rescan, held keys always scan); uncomment for the old scan-every-poll
$env:LARP_KEY_STRENGTH = "100"  # Darner 7ddf6d7/de4dd7a (trustno1-coder, GPL-3.0-or-later): keys and mouse buttons press LT/RT at 1-100 percent; 100 = full press as before, lower (e.g. 60) for analog throttle/brake at the wheel; unset/0/off also full
$env:LARP_FLIGHT_KEYS = "1"  # keyboard flight controls in the pilot seat
$env:LARP_FLIGHT_MOUSE = "1"  # the mouse pitches and rolls planes/helis
$env:LARP_WALK_KEY = "L"  # hold to walk (also Mouse4 etc.); LARP_WALK_SCALE 0.1-0.95 sets how slow
# $env:LARP_ADS_SENS = "0.7"  # mouse look multiplier while aiming on foot (0.1-2.0)
$env:LARP_LMB_MELEE = "1"  # left click melees when unarmed
$env:LARP_STICK_DRAG = "1"  # puzzles: hold R/Mouse5 (right stick) or Mouse4 (left stick) and move the mouse
$env:LARP_MAP_MOUSE = "wheel"  # map: wheel zooms, mouse stays captured; LARP_MAP_DRAG_SENS / LARP_MAP_DRAG_INVERT=1 tune drag
# $env:LARP_MOUSE_SENS_VEHICLE = "1.0"  # mouse look multiplier in cars (0.05-10); LARP_MOUSE_SENS_AIRCRAFT for aircraft
$env:LARP_MOUSE_SWIPE = "1"  # fast mouse swipes are no longer dropped; LARP_RAWINPUT_THREAD=1 reads the mouse on its own thread
# $env:LARP_MOUSE_CAMERA_STEADY = "0"  # on by default (larpcity PR #6923, gamingwithhomie, from VODKA): a slow frame up to 250 ms (350 ms with LARP_MOUSE_SWIPE=1) while the mouse keeps moving keeps its motion, a look the game locks adds nothing, play.log gets a 5 s mouse-delivery line; uncomment for the old drop rule and full-sensitivity locked look
# $env:LARP_MOUSE_RAW_THREAD = "1"  # larpcity PR #6923 name for LARP_RAWINPUT_THREAD=1: read the mouse on its own thread instead of through the game window messages; the thread stops and the game window reads again if another part takes the mouse
# $env:LARP_MNK_TOLERANT = "0"  # on by default (vodka e9debac0): one unreadable bindings.ini line keeps the rest of the layout on; uncomment for the old strict parser
$env:LARP_PAD_DEADZONE = "1"  # pad stick/trigger dead zone (1 = XInput default, or 0-0.9)
$env:LARP_KBM_RETURN = "1"  # ab-1220: keyboard/mouse take control back 1.5 s after the pad goes idle
$env:LARP_PAD_WAKE = "1"  # a resting pad no longer steals control from keyboard+mouse
# $env:LARP_IGNORE_PADS = "1"  # hide physical pads from the game
$env:LARP_DS_TOUCHPAD = "map"  # DualSense touchpad: map = pan/pinch on the map, on = also swipes as D-pad, split = also right-half click = Menu
# $env:LARP_DS_TRIGGER_RUMBLE = "wall"  # firm trigger wall instead of vibration (also an F10 row)
# $env:LARP_RUMBLE = "off"  # pad motors off (also an F10 row)
# $env:LARP_FIRST_PERSON_KEY = "F8"  # first-person toggle key (default F8; off to disable). FOV: F10 row or LARP_FIRST_PERSON_FOV 70-120
$env:LARP_WEATHER_ROWS = "1"  # adds weather set/cycle rows to F10 (the season catch-up is saved: back up your save first)
# $env:LARP_SAVE_WRITER = "1"  # soggybiscot 14dec: save commits on a writer thread, the title call waits for its files; off = inline as before, "report" = timed inline. Back up saves first
# $env:LARP_NO_TEARING = "1"  # no tearing (vsync-style presents)
$env:LARP_BORDERLESS_EXACT = "1"  # borderless window always covers the whole monitor
$env:LARP_FF_DEDUP = "1"  # CPU: skip re-sending unchanged viewport/scissor/blend state
# $env:LARP_FEED_UNLOCKED_COPY = "1"  # CPU: copy fed-heap bytes with the lock released (experimental)
# $env:LARP_NO_BG_SHADER_WORK = "1"  # CPU: stop the D3D12 runtime re-optimising shaders in the background (may need Developer Mode)
# $env:LARP_VIEWPASS_AHEAD = "1"  # experimental: heap view pass at present on its own thread; may show stale geometry
# --- ab-1215 (12-09 night): QoL from VODKA, DILIH, VI-Ultrawide idea, larp-xmem ---
# $env:LARP_ULTRAWIDE_HUD = "1"  # 32:9 screens: the HUD sits in the corners. Leave off on 16:9 and 21:9
$env:LARP_EXIT_GAME = "1"  # ab-1215 (DILIH): Exit Game in the pause menu
$env:LARP_PAD_HIDES_CURSOR = "1"  # ab-1215 (DILIH): the mouse cursor hides while you play with a pad; moving the mouse shows it
# $env:LARP_PHOTO = "0"  # ab-1215 (DILIH): photo mode saves PNGs to Pictures\larp photos (on by default; 0 = off)
# $env:LARP_CAPTURE_HDR10_PQ = "0"  # on by default (larpcity PR #6918, Logan1h): HDR capture frames and photos tone mapped from PQ/scRGB to sRGB PNGs; uncomment for the old 8-bit-only capture (photos keep PQ values)
# $env:LARP_DS_TRIGGER_STRENGTH = "75"  # ab-1215 (DILIH): DualSense adaptive trigger strength in percent (100 = as the game asks)
# $env:LARP_MONITOR = "2"  # ab-1215 (DILIH): which monitor the game window opens on (primary by default)
# $env:LARP_FIRST_PERSON = "1"  # ab-1215 (DILIH): first-person view (also in the F10 menu, Display > camera)
# $env:LARP_AUDIO_GAIN = "1.2"  # ab-1215 (DILIH): game audio volume multiplier
# $env:LARP_AUDIO_REVERB = "0"  # ab-1215 (DILIH): 0 turns the game's reverb off
# $env:LARP_DSP_AVX2 = "0"  # on by default (VODKA PR 2866): AVX2+FMA reverb convolution and FFT butterflies where the CPU has them, scalar otherwise; uncomment for the old scalar math
# $env:LARP_PIPELINE_BUDGET_NEWEST = "1"  # ab-1215 (larp-xmem): the per-frame shader wait budget belongs to the newest frame

# $env:LARP_VISE_WAIT_ATTACH = "0"  # on by default (VIctory-xmem 2ef0455b): wait until VISE finishes attaching before the title starts (15 s max); 0 = old immediate start; VISE 0.3.2+ exports vise_core_get_status, a core without it is skipped
# $env:LARP_VISE_STATUS_DEFAULT = "0"  # on by default (VISE 0.6.0, VIctory-xmem f89a5870): default VISE_STATUS_TOGGLE_VK=0 when unset, hiding its diagnostic box and stuck cursor; set VISE_STATUS_TOGGLE_VK=HOME (or another key) to choose your own; 0 = leave it unset
# --- ab-1229: experimental multiplayer ---
# $env:LARP_NATIVE_MODS = "1"  # ab-1229: experimental multiplayer (sixm, GPL-3.0) underneath, run by Causeway: the pinned sixm goes into bin\mods on the first start, its browser and console stay closed (Insert, End), first person stays on F8. off = as always
# $env:LARP_COOP_NAME = "Player"  # co-op: the name friends see (3 to 16 letters or digits). not set: the name you had, else a Player number
# $env:LARP_SIXM_UI = "1"  # co-op: sixm as it comes (its own browser, keys and updates) instead of run by Causeway
# $env:LARP_COOP_SESSION = "0"  # Restore the sixm profile after each invite. Set to 0 for the old persistent autojoin behaviour.
# $env:LARP_COOP = "host"  # ab-1229: co-op with a friend (turns on experimental multiplayer): host = host for a friend, the invite code is copied for you; or a friend's invite code to join theirs
$coopServer = $null
# causeway: multiplayer-start
if (Test-Path -LiteralPath (Join-Path $bin 'multiplayer.ps1')) {
    try { $coopServer = & (Join-Path $bin 'multiplayer.ps1') -Bin $bin -Title $title }  # does nothing unless the switches above or the game's Settings screen ask for multiplayer
    catch {
        Write-Warning "multiplayer setup failed, starting without it: $($_.Exception.Message)"
        $coopServer = $null
        Remove-Item -Path 'env:LARP_COOP_MODE', 'env:LARP_COOP_SERVER_LOG', 'env:LARP_COOP_INVITE', 'env:LARP_MODS_ONLY', 'env:LARP_MODS' -ErrorAction SilentlyContinue
        $env:LARP_NATIVE_MODS = '0'
    }
}
# causeway: multiplayer-end

$logs = Join-Path $here 'logs'
# In-game choices win (v1.1.1): a row of the game's Settings screen (Causeway tab) or F10 that the
# player set to anything but "default" in settings.ini drops this script's variable for it, so the
# player's choice is the one used. "Default" in game = this script's value. LARP_LAUNCHER_WINS=1 = old way.
# The launcher's Play page names these rows and can reset them to default (a copy is kept beside settings.ini).
# $env:LARP_F10_ORDER = "0"  # v56 Turn off the F10 editor and use the previous handling of repeated rows.
# causeway: f10-begin
if ($env:LARP_LAUNCHER_WINS -ne '1') {
  $rowVars = @{ resolution='LARP_RESOLUTION'; frame_rate='LARP_FRAME_RATE'; upscaler='LARP_UPSCALER'; upscaler_mode='LARP_UPSCALER_SCALE';
    upscaler_sharpening='LARP_SHARPENING'; frame_generation='LARP_FRAME_GENERATION'; frame_generator='LARP_FRAME_GENERATOR'; fullscreen='LARP_FULLSCREEN';
    mfg_unlocker='LARP_MFG_UNLOCKER_SETTING'; keyboard_prompts='LARP_KEY_PROMPTS'; ds_haptics='LARP_DS_HAPTICS'; ds_bt_buffer='LARP_DS_BT_BUFFER_MS'; haptics_gain='LARP_HAPTICS_GAIN_DB';
    ds_trigger_rumble='LARP_DS_TRIGGER_RUMBLE'; pad_rumble='LARP_RUMBLE'; vehicle_camera='LARP_VEHICLE_AUTO_CENTER'; ray_tracing='LARP_RAY_TRACING';
    graphics='LARP_GRAPHICS'; reflex='LARP_REFLEX'; texture_detail='LARP_TEXTURE_DETAIL'; first_person='LARP_FIRST_PERSON';
    first_person_fov='LARP_FIRST_PERSON_FOV'; ultrawide_hud='LARP_ULTRAWIDE_HUD'; exit_game='LARP_EXIT_GAME'; pad_hides_cursor='LARP_PAD_HIDES_CURSOR'; display_mode='LARP_WINDOW_MODE'; panel_key='LARP_PANEL_KEY' }
  $dataDir = if ($env:LARP_DATA_DIR) { $env:LARP_DATA_DIR } else { Join-Path $env:LOCALAPPDATA 'larp\data' }
  if ($env:LARP_F10_ORDER -notin '0', 'off') {
    # Same one-folder layout and link rules as the editor. A top-level
    # scratch copy must never release the launcher variables for a title.
    $ini = $null
    $dataRoot = Get-Item -LiteralPath $dataDir -Force -ErrorAction SilentlyContinue
    if ($dataRoot -and $dataRoot.PSIsContainer -and -not ($dataRoot.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
      Get-ChildItem -LiteralPath $dataDir -Directory -Force -ErrorAction SilentlyContinue |
        Where-Object { -not ($_.Attributes -band [IO.FileAttributes]::ReparsePoint) } |
        ForEach-Object { Get-Item -LiteralPath (Join-Path $_.FullName 'settings.ini') -Force -ErrorAction SilentlyContinue } |
        Where-Object { -not $_.PSIsContainer -and -not ($_.Attributes -band [IO.FileAttributes]::ReparsePoint) } |
        ForEach-Object {
          if (-not $ini -or $_.LastWriteTimeUtc -gt $ini.LastWriteTimeUtc -or
              ($_.LastWriteTimeUtc -eq $ini.LastWriteTimeUtc -and [string]::CompareOrdinal($_.FullName.ToLowerInvariant(), $ini.FullName.ToLowerInvariant()) -lt 0)) {
            $ini = $_
          }
        }
    }
  } else {
    $ini = Get-ChildItem -LiteralPath $dataDir -Filter settings.ini -Recurse -Depth 1 -ErrorAction SilentlyContinue | Sort-Object LastWriteTime -Descending | Select-Object -First 1
  }
  if ($ini) {
    $lastChoice = $env:LARP_F10_ORDER -notin '0', 'off'
    $chosen = @{}
    foreach ($line in Get-Content -LiteralPath $ini.FullName -Encoding UTF8) {
      if ($line -match '^\s*([a-z0-9_]+)\s*=\s*(.+?)\s*$') {
        $row = $Matches[1]; $raw = $Matches[2]
        # mirror the launcher's parser: strip a trailing comment, surrounding quotes and spaces before comparing to default
        $val = ($raw -replace '\s*[;#].*$', '').Trim()
        if (-not $lastChoice) {
          $val = $val.Trim('"', "'").Trim()
        } elseif ($val.Length -ge 2 -and ($val[0] -eq '"' -or $val[0] -eq "'") -and $val[0] -eq $val[$val.Length-1]) {
          $val = $val.Substring(1, $val.Length-2).Trim()
        }
        if ($rowVars.ContainsKey($row) -and $val -ne '') {
          if ($val -eq 'default') {
            if ($lastChoice) { $chosen.Remove($row) }
          } elseif ($lastChoice -or -not $chosen.ContainsKey($row)) {
            $chosen[$row] = $raw
          }
        }
      }
    }
    foreach ($row in $chosen.Keys) {
      $v = $rowVars[$row]
      if (Test-Path "env:$v") { Remove-Item "env:$v"; Write-Host "in-game choice $row = $($chosen[$row]) wins over $v" }
    }
  }
}
# causeway: f10-end
New-Item -ItemType Directory -Force $env:LARP_CACHE_DIR, $env:LARP_DATA_DIR, $logs | Out-Null
$log = Join-Path $logs 'play.log'
if (Test-Path $log) { Copy-Item $log (Join-Path $logs ("play-" + (Get-Item $log).LastWriteTime.ToString("yyyyMMdd-HHmmss") + ".log")) }  # keep each run's log
Set-Location $here
$args_ = @('run', "`"$title`"", '--execute')
if ($SeriesS) { $args_ += @('--console', 'series-s') }
if ($opt['stream_budget'] -ne 'default') { $args_ += @('--stream-budget', $opt['stream_budget']) }
# $args_ += @('--card-budget', '13824')  # aim the card's memory below its size (MB), e.g. 13824 on a 16 GB card
$args_ += '--'
if (-not $Intro) { $args_ += '-skipToIIS' }
Write-Host "game: $title, as an Xbox Series $(if ($SeriesS) { 'S' } else { 'X' })"
Write-Host "options.ini: $($opt['frame_rate']) frames a second, stream budget $($opt['stream_budget'])"
Write-Host "log:  $log"
$exitCode = 1
$p = $null
try {
    $p = Start-Process -FilePath (Join-Path $bin 'larp.exe') -ArgumentList $args_ -NoNewWindow -PassThru `
        -RedirectStandardOutput $log -RedirectStandardError "$log.err"
    $null = $p.Handle
    $p.WaitForExit()
    $exitCode = $p.ExitCode
    if (($p.ExitCode -band 0xFFFFFFFF) -eq 0xC000001D) { Write-Host "exit 0xC000001D (illegal instruction): this CPU lacks AVX2/FMA/BMI2 that bin\larp.exe was built for (x86-64-v3, Haswell/Zen or newer). The CPU check should have caught this - please report it with zip-logs." }
    elseif ($p.ExitCode -eq 0x4E4F4350) { Write-Host "larp.exe stopped on its CPU check (exit 0x4E4F4350); the missing features are printed above." }
    if ($env:LARP_COOP_MODE -and $p.ExitCode -ne 0) { Set-Content -LiteralPath (Join-Path $here 'coop-crash.txt') -Encoding ASCII -Value @("time=$((Get-Date).ToUniversalTime().ToString('o'))", "exit=$($p.ExitCode)", "coop=$env:LARP_COOP_MODE") }  # the launcher offers a rejoin for 15 minutes
} catch {
    Write-Warning "game start failed: $($_.Exception.Message)"
    $exitCode = 1
} finally {
    if ($coopServer) { Stop-Process -Id $coopServer.Id -Force -ErrorAction SilentlyContinue }  # the co-op server ends with the game
    if ($env:LARP_COOP_MODE) {
        try { & (Join-Path $bin 'multiplayer.ps1') -Bin $bin -EndJoin }
        catch { Write-Warning "co-op: could not restore sixm preferences. The next multiplayer start will try again: $($_.Exception.Message)" }
    }
}
if (Test-Path "$log.err") { Get-Content "$log.err" -ErrorAction SilentlyContinue | Add-Content $log; Remove-Item -LiteralPath "$log.err" -ErrorAction SilentlyContinue }
# The exit code used to exist only in this console, which the launcher hides by default.
# Record it as the last line of the log (it travels with this run's rotated log) and in
# logs\last-exit.txt, so a support report can name the crash instead of guessing.
try {
    $exitHex = '0x{0:X8}' -f [uint32]($exitCode -band 0xFFFFFFFF)
    Add-Content -LiteralPath $log -Value "larp.exe exit code $exitCode ($exitHex)" -ErrorAction Stop
    Set-Content -LiteralPath (Join-Path $logs 'last-exit.txt') -Encoding ASCII -Value @("time=$((Get-Date).ToUniversalTime().ToString('o'))", "exit=$exitCode", "hex=$exitHex")
} catch { Write-Warning "could not record the exit code: $($_.Exception.Message)" }
Write-Host "exit $exitCode"
exit $exitCode
