// Pure pieces of the 1.3 round, kept apart so `tests/advice.test.ts` runs them without a window:
// crash advice that points at a fix (the idea follows clancy-larp's crash_hint), the live frame
// time next to fps (vodka 0.7.1's frameMetrics), the re-offer of recommended settings after an
// update (clancy-larp's m_reco_new) and the cache card's numbers. Written anew for causeway.

/* ---- crash advice ---- */

/** what the button under the advice does */
export type CrashAction = 'safe-start' | 'open-setup' | 'prepare' | 'driver'

export interface CrashAdvice {
  text: string
  action: CrashAction
  label: string
}

/** model.rs CAUSES, by the plain words it gives for each cause */
export const CAUSE_GPU = 'the graphics driver reset (a gpu crash)'
export const CAUSE_MEMORY = 'it ran out of memory'
export const CAUSE_COMMIT = 'Windows reached its memory commit limit'
export const CAUSE_VRAM = 'the graphics card ran out of video memory'
export const CAUSE_PANIC = 'the game layer stopped on an internal error (a panic)'
export const CAUSE_ACCESS = 'the game crashed (access violation)'
export const CAUSE_TITLE_EXCEPTION = 'the game crashed inside the title (unhandled Windows exception)'

const LABELS: Record<CrashAction, string> = {
  'safe-start': 'Safe start',
  'open-setup': 'Open PC setup',
  prepare: 'Prepare shaders',
  driver: 'Update your driver',
}

const ADVICE: Record<string, { text: string; action: CrashAction }> = {
  [CAUSE_GPU]: { text: 'The graphics card was reset. Raise the shader heap and the GPU timeout in PC setup.', action: 'open-setup' },
  [CAUSE_MEMORY]: { text: 'Close other apps, then try Safe start to reduce memory use.', action: 'safe-start' },
  [CAUSE_COMMIT]: { text: 'Close memory-heavy apps and check Windows pagefile in PC setup. Windows may need more free space on the drive that holds it.', action: 'open-setup' },
  [CAUSE_VRAM]: { text: 'Close other apps that use the GPU and try Safe start. If it happens again, lower texture quality or resolution.', action: 'safe-start' },
  [CAUSE_PANIC]: { text: 'Try Safe start with optional features off. If the problem returns, include the error from the log in your report.', action: 'safe-start' },
  [CAUSE_ACCESS]: { text: 'Prepare the shaders again: a stale cache after an update is one cause of this.', action: 'prepare' },
  [CAUSE_TITLE_EXCEPTION]: { text: 'The game hit an unhandled error inside its own code. Play once with safe start, and share a support report if it repeats.', action: 'safe-start' },
}

/** one sentence and one button for a crash cause; null for a cause the launcher does not know.
 * driverOld: PC setup found the driver below its minimum, which then comes first for a gpu reset.
 * fault: where an access violation in the game image faulted (from VODKA pull request 2951);
 * with a site known the cause stays unknown - the offset is named, no remedy is guessed. */
export function crashAdvice(cause: string, driverOld = false, fault = ''): CrashAdvice | null {
  const a = ADVICE[cause]
  if (!a) return null
  if (driverOld && (cause === CAUSE_GPU || cause === CAUSE_ACCESS)) {
    return { text: 'Your graphics driver is older than this build is tested with. Update it first.', action: 'driver', label: LABELS.driver }
  }
  if (cause === CAUSE_ACCESS && fault) {
    return { text: `The game tried to access invalid memory at ${fault}. The cause is unknown.`, action: 'safe-start', label: LABELS['safe-start'] }
  }
  return { ...a, label: LABELS[a.action] }
}

/** the driver page key (pcsetup.rs PAGES) for a graphics card name; null when unknown */
export function driverPage(gpu: string): string | null {
  if (/nvidia|geforce|rtx|gtx/i.test(gpu)) return 'driver-nvidia'
  if (/\bamd\b|radeon/i.test(gpu)) return 'driver-amd'
  if (/intel|\barc\b/i.test(gpu)) return 'driver-intel'
  return null
}

/* ---- live frame time ---- */

export interface LiveFrame {
  fps: number
  /** ms a frame: the meter's own number when it gives one, else 1000 / fps */
  ms: number
}

/** the meter's line: `29.5 fps, 33.9 ms/frame (...)`, or an older `29.5 fps` alone */
export function parseMeterFps(text: string): LiveFrame | null {
  const m = /^(\d+(?:\.\d+)?) fps\b(?:,\s*(\d+(?:\.\d+)?) ms\/frame)?/.exec(text.trim())
  if (!m) return null
  const fps = Number(m[1])
  const measured = m[2] !== undefined ? Number(m[2]) : NaN
  const ms = Number.isFinite(measured) && measured > 0 ? measured : fps > 0 ? 1000 / fps : 0
  return { fps, ms }
}

/** a median fps of a run (no measured frame time): 1000 / fps */
export function fromFps(fps: number): LiveFrame {
  return { fps, ms: fps > 0 ? 1000 / fps : 0 }
}

/** "29 FPS · 33.9 ms" */
export function fpsText(f: LiveFrame): string {
  return f.ms > 0 && Number.isFinite(f.ms) ? `${Math.round(f.fps)} FPS · ${f.ms.toFixed(1)} ms` : `${Math.round(f.fps)} FPS`
}

/* ---- recommended settings again after an update ---- */

export const REOFFER_KEY = 'causeway.autoset.seen'

/** what auto settings picked when the launcher last looked: the launcher version, the build and
 * a signature of the whole pick */
export interface PickSeen {
  version: string
  build: string
  sig: string
}

export function readPickSeen(raw: string | null): PickSeen | null {
  if (!raw) return null
  try {
    const j = JSON.parse(raw) as Partial<PickSeen>
    return typeof j.version === 'string' && typeof j.build === 'string' && typeof j.sig === 'string' ? { version: j.version, build: j.build, sig: j.sig } : null
  } catch {
    return null
  }
}

/** a stable signature of a pick: the switch values in name order and the frame cap */
export function pickSig(ops: readonly { name: string; on: boolean; val?: string | null }[], cap: number | null): string {
  const parts = [...ops].sort((a, b) => a.name.localeCompare(b.name)).map(o => `${o.name}=${o.on ? (o.val ?? '') : 'off'}`)
  if (cap !== null) parts.push(`cap=${cap}`)
  return parts.join(';')
}

/** show "new recommended settings": the build or the launcher changed since the last look, the
 * pick is different from then, and applying it would change something. Never on the first start
 * (the intro offers it there). */
export function shouldReoffer(prev: PickSeen | null, now: PickSeen, changes: number): boolean {
  if (!prev) return false
  if (prev.version === now.version && prev.build === now.build) return false
  return changes > 0 && prev.sig !== now.sig
}

/* ---- the shader cache card ---- */

export interface PrepStats {
  pipelines: number
  compiled: number
  cached: number
  seconds: number
  when: string
}

/** "Last prepare 12-13 21:58: 10,738 pipelines, 1 compiled, 10,734 cached, 51 s" */
export function prepStatsText(p: PrepStats | null | undefined): string {
  if (!p) return 'No prepare in the logs yet.'
  const n = (x: number) => x.toLocaleString('en')
  const when = /^\d{4}-(\d\d-\d\d \d\d:\d\d)$/.exec(p.when)?.[1] ?? p.when
  return `Last prepare${when ? ` ${when}` : ''}: ${n(p.pipelines)} pipelines, ${n(p.compiled)} compiled, ${n(p.cached)} cached, ${p.seconds} s.`
}
