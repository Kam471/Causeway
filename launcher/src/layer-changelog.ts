// Layer changelog: what changed in each installed game-layer build, in plain words.
// The launcher reads the build name from the play folder marker (v32 <hash>), so the sheet can
// say what the player actually got. Data lives here, not on the network; tests in
// tests/layerchangelog.test.ts. Switches keep their technical names in Advanced only.

export interface LayerGroup {
  /** short heading, e.g. "Frame generation" */
  title: string
  /** one line per user-visible change */
  items: string[]
}

export interface LayerRelease {
  /** build number, as in the installed marker (v32 -> 32) */
  version: number
  /** Fresh installs have no previous snapshot to compare. */
  addedSwitches?: string[]
  /** a short name for the release, not a marketing title */
  name: string
  /** one sentence for the card and the release note */
  summary: string
  groups: LayerGroup[]
}

/** newest first. Keep user-facing wording; no addresses, hashes or title data. */
export const LAYER_RELEASES: LayerRelease[] = [
  {
    version: 46,
    addedSwitches: ['LARP_NGX_PACING', 'LARP_FG_REPORT', 'LARP_FPS_MONITOR', 'LARP_PERF_OVERLAY', 'LARP_WARM_PROFILES', 'LARP_RETIRE_GROUPS', 'LARP_PIPELINE_WORKERS', 'LARP_XMA_BLOCK_COPY', 'LARP_COOP_SESSION', 'LARP_DS_BT_HAPTICS', 'LARP_PAD_MIXER_GUARD'],
    name: "Smoother direct NGX frame delivery",
    summary: "Direct DLSS generation can now present on a separate queue. The launcher also gets more detail about Streamline sessions.",
    groups: [
      { title: "FPS monitor", items: [
        "Press F9 twice from Off for rendered and reported output rates, a frame-time plot, lows, CPU, GPU and local video memory.",
        "Choose a starting view in the launcher. Set FPS monitor to Off for the old cycle and no extra frame time log lines.",
      ] },
      { title: "Frame generation", items: [
        "Choose NGX and a multiplier before starting. Supported configurations space frames from GPU completion, with a fallback to the original queue.",
        "Streamline reports how often it returned one frame and whether the game had focus at each report. Session history shows the sample counts.",
      ] },
      { title: "Pipelines and sound", items: [
        "Switching settings or builds can reuse up to four matching warm indexes. Shader cache keys stay the same.",
        "The layer checks groups of GPU objects together when deciding which are safe to release.",
        "Decoded XMA samples copy in blocks at normal volume. Custom gain keeps the previous mixer.",
      ] },
      { title: "Controllers", items: [
        "DualSense haptics can play over Bluetooth when haptics and rumble are enabled. Wired USB audio takes priority. Turn off Bluetooth haptics for standard rumble.",
        "Idle pads no longer need a copy of each audio block. A busy pad can skip one effect block so game audio keeps moving.",
      ] },
      { title: "Co-op", items: [
        "The bundled play scripts restore your previous server and autojoin choices when a co-op session ends.",
      ] },
    ],
  },
  {
    version: 45,
    addedSwitches: ['LARP_ANISOTROPY'],
    name: "Optional texture filtering",
    summary: "Set a minimum anisotropy for angled textures in Play → Game settings → Graphics. Original keeps the existing image.",
    groups: [
      { title: "Texture filtering", items: [
        "Choose 2x, 4x, 8x or 16x for dynamic texture samplers that already use anisotropic filtering. Higher values can cost GPU time.",
        "Point taps, comparison filters, minimum and maximum filters, static samplers and shader cache keys stay unchanged.",
      ] },
    ],
  },
  {
    version: 44,
    name: "Corrections to the memory, readback and haptics guards",
    summary: "Fixes edge cases from the v43 guards: motor stops keep the DualSense stop flag, zero-budget pressure figures clear completely, and readback resend counters report both facts.",
    groups: [
      { title: "Controllers", items: [
        "DualSense reports that change running motors back to zero send the stop flag (0x03) again, while trigger and light-bar reports with motors already still keep audio haptics on. LARP_DS_HAPTICS_FLAGS=0 still restores 0x03 on every report.",
      ] },
      { title: "Memory and readbacks", items: [
        "A zero VRAM budget clears the cached pressure figures (0 MB use and budget) instead of leaving older figures behind, and the account line reports no figures; LARP_CARDMEM_ZERO_BUDGET=0 restores the old arithmetic.",
        "A readback close that resends an unsettled upload counts the resend even when the same close also finds a CPU write, and keeps the no-copy write count for that case.",
      ] },
    ],
  },
  {
    version: 43,
    name: "Cleaner memory pressure, readbacks and DualSense haptics",
    summary: "Readback uploads take their bytes and hash together, a zero VRAM budget no longer reads as always over target, and DualSense audio haptics stay on while its motors are still.",
    groups: [
      { title: "Stability and memory", items: [
        "A driver or Wine reporting 0 MB of VRAM budget no longer counts as always over target: texture heaps can grow and memory pressure is not latched over. LARP_CARDMEM_ZERO_BUDGET=0 restores the old arithmetic.",
        "Readback uploads snapshot title memory and its hash under the seqlock, retrying after a CPU landing and sending once more at the next close if still unsettled. LARP_READBACK_UPLOAD_SNAPSHOT=0 restores the old single read.",
      ] },
      { title: "Controllers", items: [
        "DualSense output reports set the rumble-emulation and audio-haptics-off flags only while a motor runs or in the release report, so trigger and light-bar reports with still motors keep USB audio haptics playing. LARP_DS_HAPTICS_FLAGS=0 restores 0x03 on every report.",
      ] },
    ],
  },
  {
    version: 42,
    name: "Steadier HDR picture",
    summary: "Linear-HDR DLSS output is left unsharpened by default so the light HDR sharpening pass cannot blow bright lamps and windows into bloom bursts; SDR sharpening is unchanged.",
    groups: [
      { title: "Picture", items: [
        "The light default sharpening (0.2) no longer runs on DLSS linear-HDR output: NIS/CAS has no local radiance ceiling and could turn bright lamps and windows into white-blue bloom bursts under HDR10. SDR output stays sharpened lightly by default.",
        "LARP_SHARPEN_HDR_SAFE=0 (or uncommenting its line in launch.ps1) restores the old linear-HDR sharpening pass exactly.",
      ] },
    ],
  },
  {
    version: 41,
    name: "Leaner pipeline setup and DirectStorage memory release",
    summary: "Live pipeline creation reuses identical graphics states, pending pipeline records stay compact until kept, and queued decoded DirectStorage blocks are released when a file closes.",
    groups: [
      { title: "Performance and memory", items: [
        "Live pipeline creation keeps the eight most recent identical graphics states per thread and shares them instead of rebuilding, while recorded streams, keys and shader selection stay unchanged.",
        "Pending pipeline records no longer reserve space for a full built pipeline while they wait; the built result is allocated only when a successful pipeline is kept, so skipped startup work uses far less memory.",
        "Closing a DirectStorage file now frees decoded blocks still waiting in the writer queue, while persisted data, open files and a second open of the same archive are untouched.",
      ] },
    ],
  },
  {
    version: 40,
    name: "Low-RAM worker pacing, watchdog feeding and sharper diagnostics",
    summary: "16 GiB PCs pause bulk pipeline workers sooner when memory gets tight, the title watchdog is fed during long no-frame stalls, and DirectStorage zlib errors distinguish oversized output from truncated streams.",
    groups: [
      { title: "Stability and memory", items: [
        "On PCs with 16 GiB RAM or less, extra pipeline workers pause at lower commit and free-memory thresholds (4/6 GiB to 2/3 GiB commit, 2/3 GiB to 1/1.5 GiB free); larger PCs keep the old thresholds.",
        "The title watchdog is fed during long no-frame stalls as well as while frames advance, preventing watchdog-ending during stalls that are still being worked on; the stall is still logged.",
      ] },
      { title: "Diagnostics", items: [
        "DirectStorage zlib failures now say whether output exceeded the destination or the stream was incomplete, instead of one ambiguous message; written bytes and results are unchanged.",
      ] },
    ],
  },
  {
    version: 39,
    name: "Lighter ray tracing searches and cleaner frame-generation shutdown",
    summary: "Ray tracing free-range searches skip gaps that are known to be too small, frame-generation input copies are released when the feature is switched off, and access violations show the fault offset.",
    groups: [
      { title: "Performance and memory", items: [
        "Ray tracing allocation searches skip free ranges that are already smaller than the request, so large scans do not re-walk every tiny gap; placement order is unchanged and the switch off restores the old scan.",
        "Switching frame generation off now releases completed input copies on later presents, reaps stopped sides, and keeps shared Frame Warp copies until Frame Warp stops, instead of leaving them for the rest of the session.",
      ] },
      { title: "Crash diagnostics", items: [
        "The launcher shows the game image fault offset (larp-image+0x...) for access violations without guessing a cause, so crash reports are easier to compare.",
      ] },
    ],
  },
  {
    version: 38,
    name: "Steadier mouse camera, commit-limit survival and crash dump fixes",
    summary: "The direct mouse camera stays fresh through slow frames, commit-limit exhaustion is survived and explained, crash dumps are written out of process, and opt-in descriptor rebinding is available.",
    groups: [
      { title: "Input", items: [
        "The direct mouse camera ignores stale queued reads during a slow frame and keeps the look lock and delivery timing steadier; an opt-in raw-input thread alias is available for troubleshooting.",
        "Native aim and sensitivity can be set in bindings.ini beside the existing keys.",
      ] },
      { title: "Stability and memory", items: [
        "When Windows runs out of commit memory, refused allocations are retried with backoff and the crash report explains the limit instead of failing silently.",
        "Out-of-process crash dumps use a safer handed-off exception copy, fail cleanly without a helper, and keep partial dumps on metadata errors.",
        "Watch counters for title memory reads are lock-free, and removal diagnostics were split out to keep the GPU host source within the project size limit.",
        "An opt-in submission-time descriptor rebind path is available behind a switch; it stays off by default.",
      ] },
    ],
  },
  {
    version: 37,
    name: "Lower memory churn and lighter background overhead",
    summary: "Descriptor heap snapshots and stale ray tracing tables are released, save and creation bookkeeping skips redundant copies, audio convolution and key polling take lighter paths, and diagnostics are easier to copy.",
    groups: [
      { title: "Memory and stability", items: [
        "Descriptor heap range snapshots are reused per thread under a generation instead of leaking a fresh list on every heap change, and stale ray tracing tables are released between builds.",
        "Cancelled staging sets with no work return immediately instead of queueing behind a live list, and whole-page streamed-geometry releases take each page list in one pass.",
        "Record copies for creations already found on disk are skipped after the first scan.",
      ] },
      { title: "Audio and input", items: [
        "Reverb and FFT convolution use an AVX2+FMA split-FFT path with a scalar fallback, and large safecopy reads can use AVX2 non-temporal stores when AVX2 copies are enabled.",
        "Keyboard polling skips the per-key scan while the PC is idle, such as while playing on a controller.",
        "An opt-in submit-thread fast-path bundle can batch waiting-slot drains, pool small lists in order and skip step-less deferred work; it stays off by default.",
      ] },
    ],
  },
  {
    version: 36,
    name: "Picture polish, HDR captures and input fixes",
    summary: "Upscaled games are lightly sharpened by default, HDR screenshots capture more accurately, map drags release cleanly outside the window, and root and pager handling is safer.",
    groups: [
      { title: "Picture and captures", items: [
        "Upscaled picture sharpening now defaults to a light 0.2 when no sharpening strength is set; explicit settings stay untouched and Off remains a choice.",
        "HDR10 screenshots and photos now decode PQ and scRGB correctly and tone-map to sRGB instead of using a crude 10-bit reading.",
      ] },
      { title: "Input and stability", items: [
        "Releasing a world-map drag outside the window now stops panning immediately instead of waiting for a later input poll.",
        "Root constant-buffer reads now reject invalid addresses, propagate view failures instead of uploading stale data, and drop draws with missing heap metadata.",
        "Pager release signals count once per waiter and missing Frame Warp runtime messages are shorter.",
      ] },
    ],
  },
  {
    version: 35,
    name: "Memory, storage and input polish",
    summary: "Late memory commits and shared-memory pressure are handled more safely, storage cache writes are grouped, the weapon wheel anchors to the active binding, and Reflex reports queue timing.",
    groups: [
      { title: "Memory and stability", items: [
        "Late memory commits inside reserved address ranges now succeed, and a failed partial commit rolls back cleanly instead of leaving broken ranges behind.",
        "On cards with separate shared memory, the memory manager now watches the shared segment too and starts trimming sooner when both local and shared memory get tight.",
        "Reflex latency reports now include OS queue timing whenever a valid queue pair is available.",
        "Descriptor heap bookkeeping for shared span endpoints now stores common values inline, reducing allocations while recording.",
      ] },
      { title: "Storage and input", items: [
        "DirectStorage cache writes are grouped into larger batches with a single index write per group, reducing overhead while shaders compile.",
        "Weapon-wheel mappings are now created only while the real jump binding is active, avoiding mappings anchored to a transient loading-screen state.",
      ] },
    ],
  },
  {
    version: 34,
    name: "Ray tracing, audio and 4K Frame Warp",
    summary: "Ray tracing updates are more reliable, audio memory is reused smoothly, abandoned graphics work releases memory, and 4K Frame Warp keeps the interface crisp.",
    groups: [
      { title: "Graphics and frame generation", items: [
        "Ray tracing updates now re-check their sources and reserve room in the right order before recording, so updated objects no longer show stale geometry or lose updates.",
        "On 4K screens, Frame Warp now draws the interface on its own separate layer, keeping menus and HUD crisp, and skips warping when only one layer is present.",
        "Graphics memory notes from cancelled or abandoned draw recordings are now released promptly instead of staying pinned until a reset.",
        "Reflex reporting now waits its turn instead of colliding with frame generation calls, and a missing optional Reflex call no longer disables Streamline features.",
      ] },
      { title: "Audio and stability", items: [
        "Audio streams and sound decoder buffers are reused when sounds start and stop, reducing allocation churn and stutter during busy scenes.",
        "An optional per-stage Reflex latency line is available in diagnostics for checking frame timing.",
      ] },
    ],
  },
  {
    version: 33,
    name: "Controllers, smoother frame generation and safer saves",
    summary: "Controller vibrations recover after reconnecting, generated frames stay steadier when toggling or turning, and saves, audio and crashes are handled more reliably.",
    groups: [
      { title: "Controllers and frame generation", items: [
        "Reconnecting a controller now brings vibrations and trigger feedback back instead of leaving haptics off until restart.",
        "Frame generation now receives the same smoothed camera motion as the main view during fast turns, so generated frames move more evenly.",
        "Switching DLSS frame generation off and straight back on now waits a few frames before re-enabling, avoiding a stuck half-on state.",
        "DLSS input sizes and exposure values are checked before use, preventing bad upscaling inputs.",
      ] },
      { title: "Stability, saves and audio", items: [
        "Readback copies keep their source texture alive until the graphics card finishes, avoiding rare visual glitches or crashes.",
        "Save reads are rejected safely if the file changes length mid-read, and XMA audio decoding is fixed at the end of a stream.",
        "A crash now writes its dump from a separate helper process, so a frozen game can still produce a complete crash report.",
        "Device-removal logs now give accurate advice: a longer TdrDelay is only suggested for timeouts, and NVIDIA's shader heap is named when needed.",
      ] },
    ],
  },
  {
    version: 32,
    name: "Longer sessions and safer loading",
    summary: "Long play sessions free up graphics memory again, and loading a new area no longer trips over another load.",
    groups: [
      { title: "Stability", items: [
        "Temporary graphics memory is released again once background upload work is finished, so long sessions are less likely to slow down or run out of memory.",
        "Fixed a rare loading problem where two world loads starting close together could get in each other's way and stall or crash the load.",
      ] },
    ],
  },
  {
    version: 31,
    name: "Memory fix for 8 GB graphics cards",
    summary: "Streaming now keeps a safety margin on 8 GB cards, and skipped pieces are logged with a clear reason.",
    groups: [
      { title: "Memory", items: [
        "On 8 GB graphics cards, streaming keeps a safety margin instead of assuming more video memory is free. This reduces stutter and out-of-memory crashes.",
        "When a stream piece has to be skipped, the log now says so clearly instead of mixing it into the main streaming line.",
      ] },
    ],
  },
  {
    version: 30,
    name: "Faster loading and startup",
    summary: "World loads no longer get stuck in a rare stall, and the game prepares its startup files in place.",
    groups: [
      { title: "Startup and loading", items: [
        "Fixed a rare stall during world loading that could leave a loading screen waiting far longer than it should.",
        "The startup program is prepared in place instead of being copied first, so the game starts faster and does less disk work.",
      ] },
    ],
  },
  {
    version: 29,
    name: "Steadier Reflex and storage",
    summary: "Reflex is less likely to stall when switching modes, and storage reads can recover from low-memory errors.",
    groups: [
      { title: "Stability", items: [
        "Changing Reflex settings no longer resets while a frame is still being processed, avoiding a brief stall (on by default).",
        "The final Reflex signal can wait for the last display update; off by default until it has been tested.",
        "A storage read hit by low memory now retries once instead of failing the whole read (on by default).",
        "A damaged or unreadable cache index no longer wipes the shader and pipeline cache files.",
      ] },
    ],
  },
  {
    version: 28,
    name: "Frame generation and fullscreen polish",
    summary: "Smoother fast turns and mode changes, safer fullscreen, and fewer graphics glitches.",
    groups: [
      { title: "Frame generation", items: [
        "Fast mouse turns now report their full motion, so generated frames stop doubling the player and surroundings (on by default).",
        "Frame-generation history is cleaned up properly when its graphics work finishes, and depth is resized to match the motion grid (on by default).",
        "A refused DLSS-G resize now keeps the previous frame-generation state and retries instead of resetting it (on by default).",
      ] },
      { title: "Graphics and stability", items: [
        "Alt+Enter and fullscreen recovery now use the correct display path and leave exclusive fullscreen cleanly (on by default).",
        "Anti-aliasing resolves are checked first; a mismatched size falls back to a safe smaller resolve instead of an invalid one (on by default).",
        "A refused buffer view now clears its slot instead of showing the previous buffer, and refused constants read as zeros (on by default).",
        "Refreshing a buffer's view now stays within its actual size instead of reading past it (on by default).",
        "Small VODKA CPU improvements: faster draw batching, a more accurate reserve size, less texture-format duplication, clearer missing-upscaler messages and safer FSR handling after a graphics device is lost.",
      ] },
    ],
  },
  {
    version: 27,
    name: "Pacing, waits and graphics memory updates",
    summary: "More reliable startup, frame pacing and graphics memory uploads.",
    groups: [
      { title: "Startup and stability", items: [
        "The startup graphics setup now applies every patch before going live; if one fails, startup stops cleanly instead of running half-patched.",
        "A display signal can no longer be missed by a waiting thread, avoiding hangs and timing glitches (on by default).",
        "Frame generation's wait for the frame pacer is now time-limited and logged once if it stalls, and waiting frames are kept instead of silently dropped (on by default).",
        "Drawing batches with no index buffer now count zero indices instead of reading near-null memory; uploads track only queued bytes and wake cancelled waits immediately (on by default).",
      ] },
      { title: "Graphics work", items: [
        "Copying card constants no longer stalls unrelated graphics work (on by default).",
        "Updating graphics lookup tables directly now invalidates cached copies so they refresh correctly (on by default).",
      ] },
    ],
  },
  {
    version: 26,
    name: "Frame Warp predictor v2",
    summary: "Better Frame Warp prediction and lighter replay and graphics lookup handling.",
    groups: [
      { title: "Frame generation", items: [
        "Adaptive Frame Warp predictor v2 is now the default; the older predictor is still available with one switch.",
        "Replay updates take a faster path, and extra step tracking only runs in diagnostic builds.",
        "Graphics lookup reads now pause sooner when idle, so a busy writer is not starved (on by default).",
      ] },
    ],
  },
  {
    version: 25,
    name: "VISE 0.6.0 compatibility",
    summary: "VISE menus attach cleanly without a stuck cursor or an extra diagnostic overlay.",
    groups: [
      { title: "Mods and overlays", items: [
        "The layer waits up to 15 seconds for VISE to attach before starting (on by default).",
        "VISE 0.6.0's diagnostic overlay stays off unless enabled, so there is no stuck centre cursor or extra overlay.",
      ] },
    ],
  },
  {
    version: 24,
    name: "Graphics memory retry",
    summary: "A failed graphics memory block is retried instead of staying unavailable forever.",
    groups: [
      { title: "Stability", items: [
        "A failed graphics descriptor heap can now be retried instead of being remembered as permanently missing (opt-in).",
        "Warnings about running out of descriptor slots are now rate-limited instead of filling the log.",
      ] },
    ],
  },
  {
    version: 23,
    name: "Texture memory retry",
    summary: "Failed texture allocations now retry instead of giving up permanently.",
    groups: [
      { title: "Streaming and stability", items: [
        "If a texture allocator or texture allocation fails, it now retries; simultaneous requests wait for the first attempt and share the result (on by default).",
        "Extra graphics crash diagnostics now narrow down which sync barrier caused a device removal.",
      ] },
    ],
  },
  {
    version: 22,
    name: "Frame generation recovery (optional)",
    summary: "An optional frame-generation restart that does not keep stale state, off by default.",
    groups: [
      { title: "Frame generation", items: [
        "An optional mode restarts frame generation cleanly instead of reusing stale state, and the recovery counters show each step: armed, off, on and pending.",
      ] },
    ],
  },
  {
    version: 21,
    name: "Frame generation after pause or resize",
    summary: "Frame generation recovers cleanly after a pause or resolution change.",
    groups: [
      { title: "Frame generation", items: [
        "A frame presented after a long gap now resets frame-generation continuity (on by default).",
        "Changing resolution now refreshes the sizes passed to Streamline and clears stuck recovery counters (on by default).",
        "The 10-second status log now counts backoffs, setting changes, toggles, skipped retries and reset reasons.",
      ] },
    ],
  },
  {
    version: 20,
    name: "Ray Reconstruction fixes",
    summary: "Ray Reconstruction setup is checked at startup, and the experimental mask option stays safely disabled.",
    groups: [
      { title: "Graphics", items: [
        "Ray Reconstruction's setup path is now compile-checked, so a driver compile error is caught instead of silently falling back to Super Resolution.",
        "Ray Reconstruction experimental options are properly gated and stay off by default.",
      ] },
    ],
  },
  {
    version: 19,
    name: "Analog throttle for keyboard driving",
    summary: "Keyboard drivers get partial throttle and brake for smoother control.",
    groups: [
      { title: "Controls", items: [
        "The LARP_KEY_STRENGTH switch turns key presses into partial throttle and brake for smoother keyboard driving (100 = full press, as before).",
      ] },
    ],
  },
  {
    version: 18,
    name: "Ray Reconstruction diagnostics and host fixes",
    summary: "Ray Reconstruction troubleshooting plus stability fixes from larpcity.",
    groups: [
      { title: "Graphics and stability", items: [
        "Ray Reconstruction diagnostics now explain a smaller-than-scene G-buffer and per-draw fallbacks.",
        "Ray Reconstruction guide experiments are available but off by default.",
        "Menu exemptions from warm-up, larger high-memory world-load tiers and a clean console exit come from larpcity.",
      ] },
    ],
  },
  {
    version: 17,
    name: "Safer Frame Warp defaults",
    summary: "Frame Warp now defaults to the safer turn-only setup with an edge margin and distortion correction.",
    groups: [
      { title: "Frame generation", items: [
        "Turn-only warp by default (no orbit or pitch movement).",
        "A 96 px edge margin and the DLSS-G distortion field are on by default.",
        "Result-39 backoff stops frame generation from retrying a refused start too aggressively.",
      ] },
    ],
  },
]

/** the build number in an installed marker/build name (v32 ..., v28, 29 ...), or null */
export function layerBuildNumber(build: string | null | undefined): number | null {
  if (!build) return null
  const m = /^\s*v?(\d+)\b/i.exec(build)
  return m ? Number(m[1]) : null
}

/** the release record for a build number */
export function layerRelease(version: number | null | undefined): LayerRelease | undefined {
  if (version == null) return undefined
  return LAYER_RELEASES.find(r => r.version === version)
}

/** releases to show for a build: the installed one and a few previous ones, newest first */
export function layerNewsFor(build: string | null | undefined, older = 2): { current: LayerRelease | null; previous: LayerRelease[] } {
  const n = layerBuildNumber(build)
  const current = layerRelease(n) ?? null
  if (!current) return { current: null, previous: [] }
  const previous = LAYER_RELEASES.filter(r => r.version < current.version).slice(0, Math.max(0, older))
  return { current, previous }
}

/** one-line label for cards: Layer v29: Reflex and storage robustness */
export function layerLabel(r: LayerRelease): string {
  return `Layer v${r.version}: ${r.name}`
}

/** short bullets for a compact card: the summary first, then the top items across groups */
export function layerSummaryLines(release: LayerRelease | null | undefined, maxBullets = 4): string[] {
  if (!release) return []
  const items = release.groups.flatMap(g => g.items)
  return [release.summary, ...items].slice(0, Math.max(1, maxBullets))
}
