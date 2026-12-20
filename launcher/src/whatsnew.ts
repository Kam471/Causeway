// What's new: after the launcher or the installed build changes, a small sheet names the new build
// and the switches that came with it. The ideas follow Kira-Launcher's changelog window
// (realBritakee/Kira-Launcher, GPL-3.0) and VODKA 0.7's release notes (skuza-oss/vodka, GPL-3.0); written anew, and
// read only from this pc (the snapshot), never from the network.
// Pure functions only, so `tests/whatsnew.test.ts` can run them without a window.

export const SEEN_KEY = 'causeway.seen'

/** what the window saw last: the launcher version, the build and the names of the switches */
export interface Seen {
  version: string
  build: string
  names: string[]
}

export interface News {
  /** the build before, when it changed */
  oldBuild: string | null
  /** the launcher version before, when it changed */
  oldVersion: string | null
  /** switch names that were not there last time, in the order of the script */
  added: string[]
}

/** a stored record, or null when there is none or it is broken */
export function readSeen(raw: string | null): Seen | null {
  if (!raw) return null
  try {
    const j = JSON.parse(raw) as Partial<Seen>
    if (typeof j.version !== 'string' || typeof j.build !== 'string' || !Array.isArray(j.names)) return null
    return { version: j.version, build: j.build, names: j.names.filter(n => typeof n === 'string') }
  } catch {
    return null
  }
}

/** what changed since `prev`; null when nothing did, or on the first start (nothing to compare) */
export function newsSince(prev: Seen | null, now: Seen): News | null {
  if (!prev) return null
  const before = new Set(prev.names)
  const added = now.names.filter(n => !before.has(n))
  const oldBuild = prev.build !== now.build ? prev.build : null
  const oldVersion = prev.version !== now.version ? prev.version : null
  if (oldBuild === null && oldVersion === null) return null
  return { oldBuild, oldVersion, added }
}

/** the headline changes per version, shown in the what's-new sheet for those versions */
export const RECENT_HIGHLIGHTS: { version: string; lines: string[] }[] = [
  {
    version: '2.3.0',
    lines: [
      'Open Graphics, Controls, Weather, Co-op or Favorites directly from Play. Choose Lagoon, Classic or Compact in Settings → Appearance.',
      'Undo and redo recent switch and frame cap edits with Ctrl+Z and Ctrl+Y.',
      'Choose Play once in profile details to try a solo setup without changing your usual settings or frame cap.',
      'Open Test and tune in Controls. See both sticks and triggers, measure drift and preview a response curve before saving.',
      'Swap A and B, X and Y or both pairs on a controller. Adjust vibration independently of trigger resistance.',
      'With built-in keyboard controls, turn on Left Alt + WASD to keep the D-pad within reach.',
    ],
  },
  {
    version: '2.2.2',
    lines: [
      'Use Profiles to review, rename, duplicate or update a setup. Share graphics files without sending personal details or overwriting the current setup.',
      'Choose a named render scale in Graphics and see its estimated resolution before starting.',
      'If an in-game setting takes priority, select Review to check just that setting. You can undo a reset.',
      'See which apps may be using video memory in PC setup. Estimates are local and refresh on request.',
      'Inspect output gaps for direct NGX, FSR and MVFG with layer v54. Compare matching modes or jump to the longest gap in Console.',
      'PC setup keeps your keyboard focus. The launcher does less background work while you play.',
    ],
  },
  {
    version: '2.2.1',
    lines: [
      'Under Graphics, see how much video memory was left in the last measured run. Jump to the tightest point in the session chart.',
      'Choose Review on Play to hand individual in-game settings back to the launcher. Undo restores the exact previous file while it is unchanged.',
      'The latest session loads once when Play and history open together.',
      'Profiles keep pinned shader choices, including when you undo a profile change.',
      'Recognized custom layers can now launch a solo session with managed weather and the other selected add-ons.',
    ],
  },
  {
    version: '2.2.0',
    lines: [
      'Name and compare sessions, hide failed starts and export the performance timeline as CSV.',
      'Drag the F9 panel into place in FPS monitor. Pick a compact strip, live graph or shorter readout.',
      'Turn on Reflex PC latency in FPS monitor to see simulation-to-GPU timing live and in comparisons.',
      'Save a frame cap with each profile. Switch between combinations like 30 FPS at 4× and 40 FPS at 3×, then undo in one click.',
      'Manage VISE plugins individually or try one solo launch with VISE and native mods off.',
      'Find the keyboard guide and optional gyro aiming under Controls. Tune mouse speed and aim speed in F10.',
      'Adjust VI-Ultrawide in Game files and add-ons. Preview the safe area and undo the last save.',
      'The new sunset icon identifies Causeway in the taskbar, tray and setup.',
      'PC setup lists common game libraries that stay in place during solo play.',
      'Managed co-op uses the matched FasterMP p11.201 client and server. Custom voice bindings are preserved.',
    ],
  },
  {
    version: '2.1.0',
    lines: [
      'Take the Causeway 2 tour. Replay it or revisit PC setup from Settings → Appearance.',
      'Automatic launcher updates install quietly when you quit. See Updates to install sooner or change the timing.',
      'FPS monitor charts frame times and reported output. Freeze the chart to inspect a spike. With v46, press F9 twice from Off to see it in game.',
      'PC setup now lets you select individual recommendations. It keeps your frame cap unless you check that row.',
      'Choose Streamline or NGX under Play → Game settings → Graphics, or press Ctrl+K. Your frame multiplier stays the same.',
      'Layer v46 adds experimental DualSense haptics over Bluetooth. USB audio takes priority. Check the latest output message in Settings → Controls.',
      'The controller audio guard skips unused haptic samples and keeps a busy controller from holding up the audio mixer.',
      'The graphics page explains when Frame Warp can run. Streamline needs its runtime files before you can select it.',
      'Settings groups add-ons by purpose. You can download VI-Ultrawide there, then disable or enable it without losing your safe zone settings.',
      'The optional VISE 0.7.1 update includes the pause map fix. Your plug-ins and settings stay in place.',
      'Search Switches for Shader compile threads to limit CPU use during shader builds. Auto keeps your existing behavior.',
      'Save imports distinguish copies of the same slot and recheck the selection before replacing anything.',
      'Joining a friend checks the saved invite before launch. Temporary guest settings are restored after the session.',
      'Layer v46 spaces direct NGX frames from GPU completion and remembers up to four warm pipeline indexes.',
      'With layer v46, Session history shows how often Streamline reported a single frame between updates.',
    ],
  },
  {
    version: '2.0.0',
    lines: [
      'Coast brings a new Play screen and six Settings sections. Game settings and session history open on demand. Your saved palette is preserved.',
      'Review Support codes before applying. See which switches reset, undo from Support and keep co-op names, invites and local paths private.',
      'Press Ctrl+K to find a page or setting. Star switches to reach them from Play → Game settings → Favorites.',
      'Compare two runs in Session history. See base FPS, hitches per minute and the graphics settings that differed.',
      'Optional runtimes now opens Game files and add-ons directly. VISE 0.6.2 is available there.',
      'Co-op uses FasterMP p11.199 (build 194). Hosts and guests need the same build, so update together.',
      'Layer v45 adds optional texture filtering under Graphics. Original keeps your current filtering.',
      'On the standard script, Automatic uses bundled shaders when available. Translator only disables replacements.',
    ],
  },
  {
    version: '1.4.36',
    lines: [
      'Layer v44: corrections to v43 — DualSense motor stops keep the stop flag, zero-budget pressure figures clear completely, and readback resend counters stay accurate',
      'Includes v43: zero VRAM budget guard, readback upload snapshots and DualSense audio-haptics flags; credits in CREDITS.md',
      'Carries forward v1.4.35 and v1.4.34: clear crash cause for title unhandled exceptions and copy-slab warnings, HDR sharpening guard, Support tab and settings codes',
    ],
  },
  {
    version: '1.4.35',
    lines: [
      'Layer v43: a zero VRAM budget counts as no limit instead of always over target, readback uploads take bytes and hash as one seqlock snapshot, and DualSense reports keep audio haptics on while motors are still',
      'Crash history: copy-slab warnings no longer hide the real crash; an unhandled Windows exception inside the title is named as its own cause with safe-start advice',
      'Upstream fixes from VODKA, funk-larp and DropItLikeItsHot (credits in CREDITS.md); new switches roll back each change',
    ],
  },
  {
    version: '1.4.34',
    lines: [
      'Layer v42: DLSS linear-HDR output is left unsharpened by default so the light HDR sharpening pass cannot blow bright lamps and windows into white-blue bloom bursts; SDR sharpening stays',
      'New Support tab in the sidebar: Export support zip, Copy support report / full diagnostics, open the logs folder, and paste or copy a settings code in one place',
      'Optional runtimes → Open add-ons now jumps straight to the add-ons list in Settings instead of the top of the page',
    ],
  },
  {
    version: '1.4.33',
    lines: [
      'Layer v41: live pipeline creation reuses identical graphics states, pending pipeline records stay compact until kept, and closing a DirectStorage file releases its queued decoded blocks',
      'Keeps v1.4.32 low-RAM worker pacing, watchdog feeding and zlib diagnostics, plus v1.4.30 automatic launcher/layer updates with the Yes / No pipeline-rebuild prompt',
    ],
  },
  {
    version: '1.4.32',
    lines: [
      'Layer v40: 16 GiB PCs pause bulk pipeline workers sooner under memory pressure, the title watchdog is fed during long no-frame stalls, and DirectStorage zlib errors say overflow vs incomplete',
      'Keeps v1.4.31 fault-offset crash diagnostics and v1.4.30 automatic launcher/layer updates with the Yes / No pipeline-rebuild prompt and compact shader dock',
    ],
  },
  {
    version: '1.4.31',
    lines: [
      'Layer v39: ray tracing allocation searches skip free gaps that are too small for the request, and switching frame generation off releases completed input copies and stopped sides',
      'Crash diagnostics: access violations now show the game image fault offset (larp-image+0x...) without guessing the cause',
      'Keeps v1.4.30 automatic launcher and layer updates, the Yes / No pipeline-rebuild prompt, the non-modal shader dock, and per-user no-UAC installer',
    ],
  },
  {
    version: '1.4.30',
    lines: [
      'New: automatic launcher updates every launch, installed without an administrator prompt, with a switch to turn it off',
      'New: automatic game layer updates when no pipeline rebuild is needed; when pipelines must be rebuilt, Causeway asks with a Yes / No prompt first',
      'New: shader preparation is now a compact, minimizable corner dock so you can keep using the launcher while pipelines build',
      'Installer now installs per-user with no administrator prompt; existing per-machine installs hand off to the per-user copy on the first automatic update',
      'Layer v38: steadier mouse camera, commit-limit survival and explanation, approved out-of-process crash-dump fixes, lock-free watch counters, opt-in descriptor rebind',
      'Crash recovery: Safe start turns copy slabs and one maker off, must-be-zero errors point to the safe-start advice, and the game exit code is saved in the play log',
    ],
  },
  {
    version: '1.4.29',
    lines: [
      'New: Copy full diagnostics — from Ctrl+K, the Console toolbar or Ask for help, one click copies the redacted support report plus the entire selected run log into a single text for troubleshooting',
      'Layer v37: descriptor heap snapshots and stale ray tracing tables are released, redundant record copies are skipped, AVX2 reverb/FFT runs with scalar fallback, and idle keyboard polling stops scanning',
    ],
  },
  {
    version: '1.4.28',
    lines: [
      'Layer v36: upscaled picture sharpening defaults to a light 0.2, HDR10/scRGB captures tone-map correctly, map drags release outside the window, and root CBV/pager handling is safer',
      'Carries forward v1.4.27: local-time displays, bundled compiled shader replacements, and the safe translated-shader fallback if the folder is missing',
    ],
  },
  {
    version: '1.4.27',
    lines: [
      'Layer v35: late partial memory commits and failed-commit rollback are handled safely, shared-memory pressure is watched on discrete cards, DirectStorage cache writes are batched, and weapon-wheel mappings wait for the active jump binding',
      'Packaging fix: compiled shader replacements now ship inside the setup and zip, with a safe fallback to translated shaders if the folder is ever missing',
      'Times now show in your local time: Last session, session history, co-op recaps and the support report header all use your PC clock instead of mixing UTC and local',
    ],
  },
  {
    version: '1.4.26',
    lines: [
      'Layer v34: ray tracing updates are reordered and rechecked for reliability, 4K Frame Warp puts the interface on its own plane, cancelled recordings release pinned memory, and audio buffers are reused',
      'Reflex reporting is serialized with frame generation and no longer disables Streamline if an optional Reflex call is missing; the Updates page changelog covers v34 in plain English',
    ],
  },
  {
    version: '1.4.25',
    lines: [
      'Layer v33: controller vibrations recover after reconnecting, generated frames stay steadier during fast turns and quick off/on toggles, and saves, audio and crash reports are more reliable',
      'Multiplayer add-on updated to sixm p11.197 (build 192): smoother other-player movement, visible punches in testing, voice-range list, race and server fixes',
      'README rebuilt for newcomers: quicker start, feature and add-on tables, controls, troubleshooting and clearer requirements',
    ],
  },
  {
    version: '1.4.24',
    lines: [
      'Layer v32: temporary graphics memory is released again after background upload work finishes, and loading a new area is more reliable when two loads run close together',
      'Launcher: a tidier Play page — Last session is one short summary with Details when you want more, What\'s new opens the Updates page instead of covering Play, and optional add-ons fit on one compact line',
    ],
  },
  {
    version: '1.4.23',
    lines: [
      'Layer v31: graphics cards with 8 GB of memory now keep a safety margin while streaming, and skipped pieces are logged with a clear reason',
      'Launcher: a dedicated Updates & news page, one-click optional add-on setup on Play, game-file repair, easier-to-read small text and a one-line Play title',
    ],
  },
  {
    version: '1.4.22',
    lines: [
      'Plug and play: the setup now carries the play files and layer, sets up a new play folder on first use, and updates them on later starts without touching saves, settings, cache or launcher.json',
      'What\'s new now includes a game-layer changelog: the installed layer build, what changed, grouped by area, and the previous builds on demand',
      'Layer v29: steadier Reflex setting changes, a safer final Reflex signal, storage reads that recover from low memory and a cache-index guard',
    ],
  },
  {
    version: '1.4.21',
    lines: [
      'Layer v28: larpcity MVFG history retire, fast-turn motion vectors, MSAA resolve validation, descriptor refresh guard, strict DLSS-G resize, refused-buffer-SRV clearing (all on; switches restore old)',
      'Launcher: settings.ini stream/card budgets are no longer silently ignored (they belong in play/options.ini), and the result-39 hint no longer points at a nonexistent control',
    ],
  },
  {
    version: '1.4.20',
    lines: [
      'Layer v27: larpcity stability ports - subrender strict install, fence wait latch, pieces BVH guard/upload accounting, bounded FG anchor wait (all on; switches restore old)',
      'VODKA 0.7.4 card-copy scoped barriers and descriptor persistent-table epoch (LARP_CARD_BARRIERS, LARP_DESC_TABLE_EPOCH)',
      'VODKA Alt+Enter DXGI factory hardening and exclusive-fullscreen recovery (LARP_ALTENTER_FIX, on by default)',
      'Fast mouse turns no longer double silhouettes in generated frames: the title camera-turn cap is removed (LARP_FAST_TURN_MV, on by default)',
      'Launcher: VISE add-on pin updated to 0.6.0 (prefix-aware zip, preserves NativeSettings/user plugins, offers Update from 0.3.2)',
    ],
  },
  {
    version: '1.4.19',
    lines: [
      'Add-ons: optional one-click download of the NVIDIA Reflex 2 Frame Warp runtime (nvngx_latewarp.dll) with pinned SHA-256 - never bundled, fetched only on click',
      'Add-ons show an Optional pill; the intro/tour never requires the runtime',
    ],
  },
  {
    version: '1.4.18',
    lines: [
      'Layer v26: VODKA 0.7.4 pickups - Frame Warp adaptive predictor v2 (LARP_FRAME_WARP_PREDICTOR=legacy rolls back)',
      'Replay dirty-setter fast thunk (LARP_REPLAY_DIRTY_FAST), safecopy step tracking only in diagnostics builds, descriptor spin yield (LARP_DESC_SPIN_YIELD)',
    ],
  },
  {
    version: '1.4.17',
    lines: [
      'Layer v25: VISE 0.6.0 loader compatibility - diagnostic overlay and stuck centre cursor hidden by default (VISE_STATUS_TOGGLE_VK=0 when unset)',
      'Title start waits up to 15 s for VISE to finish attaching (LARP_VISE_WAIT_ATTACH, LARP_VISE_STATUS_DEFAULT; both on, 0 restores old behaviour)',
    ],
  },
  {
    version: '1.4.16',
    lines: [
      'Co-op sixm check follows LARP_MODS (relocated mods folders) and words Raw sixm honestly when LARP_SIXM_UI=1',
      'LARP_COOP_NAME is scrubbed from reports/logs even when the switch is off; oversized sixm DLLs classify without hashing',
    ],
  },
  {
    version: '1.4.15',
    lines: [
      'Co-op recap now shows the live installed sixm build state: pinned p11.196, older or different, not downloaded yet, or unknown',
      'Copy co-op summary includes the sixm build state; pinned hashes are drift-tested against multiplayer.ps1',
    ],
  },
  {
    version: '1.4.14',
    lines: [
      'Layer v24: opt-in LARP_DESCRIPTOR_HEAP_RETRY retries a failed host descriptor heap make instead of caching it forever (default off; 1/on enables)',
      'Dynamic descriptor-slot exhaustion warning logs first and every 1024th occurrence instead of once',
    ],
  },
  {
    version: '1.4.13',
    lines: [
      'Co-op recap shows a failure state with Refresh; Copy buttons disable when there is nothing to copy',
      'History labels the running session as "This session so far" and the sparkline follows the shown rows',
      'TS and Rust scrub parity (incl. friend code and LARP_COOP_NAME); palette Enter uses the drawn item; NGX fix refuses while running',
    ],
  },
  {
    version: '1.4.12',
    lines: [
      'Co-op recap ignores stale server logs; a real joining status outranks a guessed hosting session',
      'Log reading is byte-capped during read and survives invalid UTF-8; last-session Copy/Export now fully redacted',
      'Command palette masks LARP_COOP / LARP_COOP_NAME values; recap card shows a failure state',
    ],
  },
  {
    version: '1.4.11',
    lines: [
      'Layer v23: retry a failed texture-heap allocator or placed-texture make instead of caching it forever (LARP_TEXHEAP_RETRY, on by default; 0 restores old)',
      'Concurrent texture/allocator asks now wait for the in-flight make and share its result; enhanced DRED barrier breadcrumbs narrow device-removed ranges',
    ],
  },
  {
    version: '1.4.10',
    lines: [
      'Layer v22: opt-in LARP_SL_REARM_RELEASE non-retaining FG rearm cycle for silent stalls (default off)',
      'Recovery line adds rearm_armed / rearm_off_ok / rearm_on_ok / rearm_pending counters (counted independently)',
    ],
  },
  {
    version: '1.4.9',
    lines: [
      'Layer v21: FG resume/resize continuity resets (LARP_SL_RESUME_RESET, LARP_SL_RESIZE_RESET, default on)',
      'FG recovery counters on the 10 s running log line: backoff_suppressed, set_calls, toggles, skips39, resume_resets, gap_resets, rejected_clears, resize_resets',
    ],
  },
  {
    version: '1.4.8',
    lines: [
      'Last co-op session recap with readiness checklist and scrubbed Copy co-op summary',
      'History card now reports read failures instead of staying on Reading...',
      'Layer v20: RR guide decode verified to compile; reactive-mask experiment gating fixed',
    ],
  },
  {
    version: '1.4.7',
    lines: [
      'Recent sessions and trends card on Play with a base-FPS sparkline and Copy history',
      'Layer v19: key press strength (LARP_KEY_STRENGTH) gives keyboard driving analog throttle and brake',
    ],
  },
  {
    version: '1.4.6',
    lines: [
      'Ctrl+K command palette, and one-click fixes on the last-session recap card',
      'Layer v18: Ray Reconstruction G-buffer diagnostics and default-off guide experiments',
      'larpcity host ports: warm-manifest menu exemptions, larger world-load tiers, orderly console exit',
    ],
  },
  {
    version: '1.4.5',
    lines: [
      'Co-op help: a clearer cannot-connect card and the sixm p11.196 pin',
      'A last-session recap card on Play, with one-click fixes for what it spots',
      'Comfort / compact density for the launcher spacing',
    ],
  },
  {
    version: '1.4.4',
    lines: [
      'Frame Warp build-5 defaults, the distortion field on by default (LARP_FRAME_WARP_FG_FIELD=0 rolls back)',
      'Result-39 backoff so frame generation stops hammering a refused start',
      'A read-only settings.ini audit banner on Play',
      'One-file redacted logs export zip',
    ],
  },
]

function versionParts(v: string): number[] | null {
  const m = /^(\d+)\.(\d+)\.(\d+)/.exec(v.trim())
  return m ? [Number(m[1]), Number(m[2]), Number(m[3])] : null
}

/** Only notes for the installed launcher are shown next to layer notes. */
export function installedHighlights(version: string): string[] {
  const current = version.trim().replace(/^v/, '').split('+')[0]
  return RECENT_HIGHLIGHTS.find(h => h.version === current)?.lines ?? []
}

/** Highlights through the requested version in reverse release order. */
export function recentHighlights(version: string): string[] {
  const now = versionParts(version)
  if (!now) return []
  const out: string[] = []
  for (const h of RECENT_HIGHLIGHTS) {
    const p = versionParts(h.version)
    if (p && (p[0] < now[0] || (p[0] === now[0] && (p[1] < now[1] || (p[1] === now[1] && p[2] <= now[2]))))) {
      out.push(...h.lines)
    }
  }
  return out
}
