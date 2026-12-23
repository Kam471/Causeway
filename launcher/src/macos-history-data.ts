// Save a bounded summary of what the launcher requested and what the
// foreground monitor saw. Never persist child output, paths or profile names.
import type { PlayFrames, Power } from './macos-frame-data.ts'
import type { Options, Status } from './macos.ts'

interface System {
  chip: string | null
  os: string | null
  memoryMib: number | null
}
interface Limits {
  cardMib: number
  streamMib: number
  workers: number
}

export interface Completed {
  system: System
  version: string
  checkout: string | null
  modified: boolean | null
  limits: Limits | null
  at: number
  seconds: number
  clean: boolean
  crossover: boolean
  requested: Options
}

const format = 'causeway-mac-play-1'
export const storageKey = 'causeway.mac.runs.v1'
export const limit = 20
export const pasteLimit = 4096

type Sample = {
  count: number
  fps: number
  low: number | null
  p99: number | null
  over50: number
  periodMs: number
  output: string | null
  window: string | null
  p95: number | null
  accepted: number | null
  reports: number
  provider: string
  target: number
  outside: number
}

export type Run = Omit<Completed, 'requested'> &
  Pick<Options, 'frameRate' | 'seriesS' | 'd3dMetal' | 'resolution' | 'borderless' | 'presentMax' | 'upscaler' | 'rayTracing' | 'rayWalks' | 'sharedLimits'> & {
    format: typeof format
    trial: boolean
    monitoring: boolean
    thermal: Power['thermal'] | null
    lowPower: boolean | null
    sample: Sample | null
  }

const bool = (v: unknown) => typeof v === 'boolean'
const anyOf = (...list: unknown[]) => (v: unknown) => list.includes(v)
const nullable = (check: (v: unknown) => boolean) => (v: unknown) => v === null || check(v)
const whole = (min: number, max: number) => (v: unknown) => typeof v === 'number' && Number.isSafeInteger(v) && min <= v && v <= max
const positive = (max: number) => (v: unknown) => typeof v === 'number' && v > 0 && v <= max
const pixels = nullable(v => typeof v === 'string' && /^[1-9]\d{1,4}x[1-9]\d{1,4}$/.test(v) &&
  v.split('x').every(n => whole(64, 32768)(Number(n))))

// Accept only an exact public shape on both paste and local storage reads.
// Never feed these values back into a launch request.
type Rules<T> = Record<keyof T, (value: unknown) => boolean>
function shape<T extends object>(v: unknown, rules: Rules<T>): v is T {
  if (!v || typeof v !== 'object' || Array.isArray(v) || Object.keys(v).length !== Object.keys(rules).length) return false
  return (Object.keys(rules) as (keyof T)[]).every(key => Object.hasOwn(v, key) && rules[key]((v as T)[key]))
}

function sample(v: unknown) {
  return shape<Sample>(v, {
    count: whole(1, 90 * 240), fps: positive(1000000), low: nullable(positive(1000000)), p99: nullable(positive(4294968)),
    over50: whole(0, 90 * 240), periodMs: positive(4294968 * 90), output: pixels, window: pixels, p95: nullable(positive(4294968)),
    accepted: nullable(v => v === 0 || positive(20000)(v)), reports: whole(1, 90),
    provider: anyOf('Off', 'Streamline', 'FSR', 'NGX', 'MVFG'), target: whole(1, 4), outside: whole(0, 90),
  }) && v.reports + v.outside <= 90 && v.count <= v.reports * 240 && Math.abs(v.fps * v.periodMs / 1000 - v.count) < 0.000001 && v.over50 <= v.count && (v.output === null) === (v.window === null) &&
    (v.count >= 100) === (v.p99 !== null) && (v.count >= 100) === (v.low !== null)
}

const matches = (pattern: RegExp) => (v: unknown) => typeof v === 'string' && pattern.test(v)
function valid(v: unknown): v is Run {
  return shape<Run>(v, {
    system: s => shape<System>(s, {
      chip: nullable(matches(/^M\d{1,3}(?: Pro| Max| Ultra)?(?: \(Virtual\))?$/)),
      os: nullable(matches(/^\d{1,3}(?:\.\d{1,3}){0,2}$/)), memoryMib: nullable(whole(1, 16 * 1024 * 1024)),
    }),
    limits: nullable(l => shape<Limits>(l, {
      cardMib: whole(1, 16 * 1024 * 1024), streamMib: whole(0, 16 * 1024 * 1024), workers: whole(1, 1024),
    })),
    version: matches(/^\d{1,3}\.\d{1,3}\.\d{1,3}$/), checkout: nullable(matches(/^[a-f0-9]{40}$/i)), modified: nullable(bool),
    format: anyOf(format), at: whole(Date.UTC(2020, 0), Date.UTC(2100, 0)), seconds: whole(0, 366 * 86400),
    clean: bool, crossover: bool, trial: bool, monitoring: bool, frameRate: anyOf(null, 30, 40, 60),
    seriesS: bool, d3dMetal: bool, sharedLimits: bool, resolution: pixels, borderless: nullable(bool),
    presentMax: anyOf(null, 720, 1080, 1440),
    upscaler: anyOf('layer', 'game', 'fsrUltraPerformance', 'fsrPerformance', 'fsrBalanced', 'fsrQuality', 'fsrUltraQuality', 'fsrNative'),
    rayTracing: anyOf(null, 'off', 'reduced', 'full'), rayWalks: anyOf('auto', 'software', 'requireDxr'),
    thermal: anyOf(null, 'unknown', 'nominal', 'fair', 'serious', 'critical'), lowPower: nullable(bool),
    sample: nullable(sample),
  }) && (!v.limits || v.sharedLimits) && (v.checkout !== null || v.modified === null) &&
    (v.thermal === null) === (v.lowPower === null) && (v.monitoring || (v.sample === null && v.thermal === null))
}

export function summarizeRun(status: Status, frames: PlayFrames): Run | null {
  if (status.action !== 'play' || status.running || !status.completed) return null
  const { at, clean, seconds, crossover, requested, system, limits, version, checkout, modified } = status.completed
  const { frameRate, seriesS, d3dMetal, resolution, borderless, presentMax, upscaler, rayTracing, rayWalks, sharedLimits } = requested
  const monitoring = !!status.monitoring
  const view = monitoring ? frames.view() : null
  const run: Run = {
    format, at, clean, seconds, crossover, system, limits, version, checkout, modified,
    trial: !!status.trial, monitoring, frameRate, seriesS, d3dMetal, resolution,
    borderless, presentMax, upscaler, rayTracing, rayWalks, sharedLimits, sample: null,
    thermal: view?.power?.thermal ?? null, lowPower: view?.power?.lowPower ?? null,
  }
  if (view && view.lastFocus && view.fps && view.stats.count) {
    const { stats, gaps, pixels: size, lastFocus } = view
    run.sample = {
      count: stats.count, fps: view.fps, low: stats.low1, p99: stats.p99, over50: stats.long ?? 0,
      periodMs: view.frames.reduce((sum, frame) => sum + frame.value, 0),
      output: size ? size.width + 'x' + size.height : null,
      window: size ? size.clientWidth + 'x' + size.clientHeight : null,
      p95: gaps?.p95 ?? null, accepted: lastFocus.output, reports: view.reports,
      provider: lastFocus.provider, target: lastFocus.target, outside: view.excluded,
    }
  }
  return valid(run) ? run : null
}

export function importRun(text: string): Run | null {
  if (text.length > pasteLimit) return null
  try {
    const value: unknown = JSON.parse(text)
    return valid(value) ? value : null
  } catch { return null }
}

export function keepRun(entries: Run[], next: Run): Run[] {
  if (!valid(next) || entries.some(e => e.at === next.at)) return entries
  return [next, ...entries.slice(0, limit - 1)]
}

export function readRuns(text: string | null): Run[] {
  if (!text || text.length > pasteLimit * limit) return []
  try {
    const values: unknown = JSON.parse(text)
    if (!Array.isArray(values)) return []
    const entries: Run[] = []
    for (const item of values.slice(0, limit)) {
      if (valid(item) && !entries.some(e => e.at === item.at)) entries.push(item)
    }
    return entries
  } catch { return [] }
}
