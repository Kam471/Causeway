// Layer changelog: what changed in each installed game-layer build, in plain words.
// The launcher reads the build name from the play folder marker (v29 <hash>), so the sheet can
// say what the player actually got. Data lives here, not on the network; tests in
// tests/layerchangelog.test.ts. Switches keep their technical names in Advanced only.

export interface LayerGroup {
  /** short heading, e.g. "Frame generation" */
  title: string
  /** one line per user-visible change */
  items: string[]
}

export interface LayerRelease {
  /** build number, as in the installed marker (v29 -> 29) */
  version: number
  /** a short name for the release, not a marketing title */
  name: string
  /** one sentence for the card and the release note */
  summary: string
  groups: LayerGroup[]
}

/** newest first. Keep user-facing wording; no addresses, hashes or title data. */
export const LAYER_RELEASES: LayerRelease[] = [
  {
    version: 32,
    name: "Staging slots and world-load reservations",
    summary: "Unused staging slots come back when a recording thread exits, and world-load pipeline reservations no longer race each other.",
    groups: [
      { title: "Stability", items: [
        "When a recording thread exits, the unused staging slots it held are returned instead of being kept forever (on by default).",
        "World-load pipeline place reservations and worker releases are serialized, so concurrent loads cannot claim or lose the same place (on by default).",
      ] },
    ],
  },
  {
    version: 31,
    name: "8 GB stream-pool headroom",
    summary: "Stream pools keep headroom on 8 GB cards, and the kept-drop log line is split so it is easier to read.",
    groups: [
      { title: "Memory", items: [
        "Stream pools keep 8 GB headroom instead of assuming more VRAM is free (on by default).",
        "The kept-drop diagnostic line is split from the main stream log line.",
      ] },
    ],
  },
  {
    version: 30,
    name: "Faster world loads and startup",
    summary: "World loads no longer stall in the commit guard, and the startup executable is prepared in place.",
    groups: [
      { title: "Startup and loading", items: [
        "The commit guard takes a fast path so a world load does not stall waiting on it (on by default).",
        "The startup executable is prepared in place instead of through a separate copy step (on by default).",
      ] },
    ],
  },
  {
    version: 29,
    name: "Reflex and storage robustness",
    summary: "Fewer Reflex mode-reset stalls, and a one-shot recover from a DirectStorage memory-pressure error.",
    groups: [
      { title: "Stability", items: [
        "Reflex mode resets wait for an in-flight frame token instead of resetting underneath it (on by default).",
        "The final Reflex submit marker can be deferred to the last display signal; opt-in until measured.",
        "A DirectStorage read that hits Windows memory pressure sheds queued decode work once and retries the unread part (on by default).",
        "A damaged or unreadable store header no longer wipes the shader and pipeline store files.",
      ] },
    ],
  },
  {
    version: 28,
    name: "Frame generation and fullscreen polish",
    summary: "Smoother fast turns and mode changes, safer fullscreen, and clearer handling of refused GPU resources.",
    groups: [
      { title: "Frame generation", items: [
        "Fast mouse turns no longer report a fraction of their real motion, so generated frames stop doubling the player and scenery (on by default).",
        "MVFG history is retired with its GPU work instead of being dropped in flight; depth is resized to the motion grid (on by default).",
        "A refused DLSS-G resize keeps the previous generation state and retries instead of clearing it (on by default).",
      ] },
      { title: "Graphics and stability", items: [
        "Alt+Enter and fullscreen recovery work through the factory the swap chain really uses and leave exclusive fullscreen cleanly (on by default).",
        "MSAA resolves are validated; mismatched sizes fall back to a bounded region resolve instead of an invalid full resolve (on by default).",
        "A refused buffer view clears its descriptor slot instead of showing the previous buffer; refused constants read zeros (on by default).",
        "Descriptor refreshes clamp to the buffer's logical extent instead of underflowing for padded views (on by default).",
        "Small VODKA CPU pickups: in-place draw-span joining, exact SGD5 reserve, mip-drop coalescing, clearer upscaler-missing text, FFX/FSR device-removed guards.",
      ] },
    ],
  },
  {
    version: 27,
    name: "Pacing, fences and upload accounting",
    summary: "Stricter startup install, correct fence waits across deferred signals, and steadier piece uploads.",
    groups: [
      { title: "Startup and stability", items: [
        "The strict subrender install applies every viewport patch before publishing its live state; a failure stops startup instead of running half-patched.",
        "A fence signal that is published and then rewound cannot hide from a sleeping or not-yet-asleep waiter (on by default).",
        "The frame-generation wait for an armed pacer is bounded and logged once per stall, and waiting pictures are kept instead of silently dropped (on by default).",
        "Pieces with no index buffer count zero indices instead of reading near-null memory; piece uploads deduct only queued bytes and wake cancelled waiters at once (on by default).",
      ] },
      { title: "GPU work", items: [
        "Card-constant copies use scoped barriers instead of draining unrelated UAV work (on by default).",
        "Direct descriptor writes advance the persistent-table epoch, so cached tables refresh correctly (on by default).",
      ] },
    ],
  },
  {
    version: 26,
    name: "Frame Warp predictor v2",
    summary: "Smoother Frame Warp prediction and lower-overhead replay and descriptor paths.",
    groups: [
      { title: "Frame generation", items: [
        "Adaptive Frame Warp predictor v2 is the default; the legacy predictor is one switch away.",
        "The replay dirty setter uses a fast thunk, and safecopy step tracking runs only in diagnostics builds.",
        "Descriptor record reads back off to sleep sooner so a busy writer is not starved (on by default).",
      ] },
    ],
  },
  {
    version: 25,
    name: "VISE 0.6.0 compatibility",
    summary: "VISE menus attach cleanly without a stuck cursor or a diagnostic overlay.",
    groups: [
      { title: "Mods and overlays", items: [
        "The layer waits up to 15 seconds for VISE to attach before starting (on by default).",
        "The VISE 0.6.0 diagnostic status toggle is left off when unset, so no stuck centre cursor or overlay.",
      ] },
    ],
  },
  {
    version: 24,
    name: "Descriptor heap retry",
    summary: "A failed host descriptor heap is retried instead of being cached as permanently missing.",
    groups: [
      { title: "Stability", items: [
        "Opt-in retry for a failed descriptor heap make; descriptor-slot exhaustion logs are rate-limited.",
      ] },
    ],
  },
  {
    version: 23,
    name: "Texture heap retry",
    summary: "Failed texture allocators and placed textures retry instead of sticking forever.",
    groups: [
      { title: "Streaming and stability", items: [
        "A failed texture-heap allocator or placed-texture make retries; concurrent asks wait for the in-flight make and share it (on by default).",
        "Enhanced DRED barrier breadcrumbs narrow down device-removed ranges.",
      ] },
    ],
  },
  {
    version: 22,
    name: "Opt-in FG rearm",
    summary: "A non-retaining frame-generation rearm cycle for silent stalls, off by default.",
    groups: [
      { title: "Frame generation", items: [
        "Opt-in LARP_SL_REARM_RELEASE re-arms frame generation without retaining the stale cycle; recovery counters show armed, off, on and pending.",
      ] },
    ],
  },
  {
    version: 21,
    name: "FG resume and resize resets",
    summary: "Frame generation recovers cleanly after a pause or a resolution change.",
    groups: [
      { title: "Frame generation", items: [
        "A tagged present after a long gap resets the FG continuity state (on by default).",
        "A resize refreshes the sizes handed to Streamline and clears the stuck counters (on by default).",
        "The 10-second running log line counts backoff, set calls, toggles, result-39 skips and reset reasons.",
      ] },
    ],
  },
  {
    version: 20,
    name: "Ray Reconstruction fixes",
    summary: "RR guide decode is verified to compile and the reactive-mask experiment is gated safely.",
    groups: [
      { title: "Graphics", items: [
        "The RR guide decode path is compile-checked, so a driver compile failure is caught instead of silently falling back to Super Resolution.",
        "Reactive-mask experiment gating is fixed; experiments stay off by default.",
      ] },
    ],
  },
  {
    version: 19,
    name: "Analog key strength",
    summary: "Keyboard driving gets analog throttle and brake.",
    groups: [
      { title: "Controls", items: [
        "LARP_KEY_STRENGTH turns key presses into partial throttle and brake for smoother keyboard driving (100 = full press, as before).",
      ] },
    ],
  },
  {
    version: 18,
    name: "RR diagnostics and host ports",
    summary: "Ray Reconstruction troubleshooting plus host-side stability ports.",
    groups: [
      { title: "Graphics and stability", items: [
        "Ray Reconstruction G-buffer diagnostics explain a smaller-than-scene G-buffer and per-dispatch fallbacks.",
        "RR guide experiments are available but off by default.",
        "Warm-manifest menu exemptions, larger high-RAM world-load tiers and an orderly console exit come from larpcity.",
      ] },
    ],
  },
  {
    version: 17,
    name: "Safer Frame Warp defaults",
    summary: "Frame Warp now defaults to the safer turn-only setup with an edge margin and distortion field.",
    groups: [
      { title: "Frame generation", items: [
        "Turn-only warp by default (no orbit or pitch translation).",
        "A 96 px edge margin and the DLSS-G distortion field are on by default.",
        "Result-39 backoff stops frame generation hammering a refused start.",
      ] },
    ],
  },
]

/** the build number in an installed marker/build name (v29 ..., v28, 29 ...), or null */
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