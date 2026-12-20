// A closed, numeric model keeps file names, paths, invite codes, free text,
// machine details and log excerpts out of both the image and its alt text.
import { gapChange, gapReference, reflexTiming, reportTrack, requestedMode, slowShare, submissionGroups, windowReading, type SessionPerf } from './run-health.ts'

export interface FrameReport {
  sizes: ReturnType<typeof windowReading>
  mode: string
  cap: number | null
  seconds: number
  base: number
  reported: number
  render95: number
  render99: number
  output95: number | null
  output99: number | null
  late: { fraction: number; ms: number } | null
  slow: number | null
  pcMs: number | null
  pcWindows: number
  headroom: number | null
  change: { median: number; p95: number | null } | null
  chart: string
  unit: string
  trend: (number | null)[]
  frames: number
}

const positive = (v: number, max: number) => Number.isFinite(v) && v > 0 && v <= max

export function frameReport(s: SessionPerf | undefined, cap?: number, choice?: string): FrameReport | null {
  if (!s || !Number.isSafeInteger(s.busyMs) || !positive(s.busyMs, 1e12) ||
      !Number.isSafeInteger(s.frames) || !positive(s.frames, 1e12) ||
      !positive(s.baseFps, 1000) || !positive(s.reportedFps, 16000) ||
      !positive(s.p95Ms, 1000) || !positive(s.p99Ms, 1000) || s.p95Ms > s.p99Ms ||
      !Array.isArray(s.bands) || s.bands.length > 96) return null

  const groups = submissionGroups(s)
  const mode = requestedMode(s)
  const single = groups.length === 1 && mode === groups[0].provider + ' ' + groups[0].target + '×'
    ? groups[0] : null
  const variation = single && gapChange(single)
  const timing = reflexTiming(s)
  const rate = single && gapReference(single, cap)
  const slow = slowShare(s)
  const room = s.lowestMarginMib
  return {
    sizes: windowReading(s),
    mode: mode.includes(' / ') ? 'Mixed targets' : mode || 'Target unrecorded',
    cap: cap && [30, 40, 60].includes(cap) ? cap : null,
    seconds: s.busyMs / 1000,
    frames: s.frames,
    base: s.baseFps, reported: s.reportedFps, render95: s.p95Ms, render99: s.p99Ms,
    output95: single?.p95Ms ?? null, output99: single?.p99Ms ?? null,
    late: rate && single ? { fraction: 100 * rate.long / single.count, ms: rate.lateMs } : null,
    slow: slow != null && slow >= 0 && slow <= 100 ? slow : null,
    pcMs: timing?.median ?? null, pcWindows: timing?.windows ?? 0,
    headroom: typeof room === 'number' && Number.isSafeInteger(room) && Math.abs(room) <= 4194304 ? room : null,
    change: variation ? { median: variation.median, p95: variation.p95 } : null,
    ...reportTrack(s, choice),
  }
}

export const reportCaption = (reports: FrameReport[]): string => reports.map((v, i) => [
  reports.length > 1 ? (i ? 'Comparison' : 'Baseline') : 'Session',
  v.mode,
  v.sizes ? 'Last output ' + v.sizes.output + ' in a ' + v.sizes.client + ' window' : '',
  v.sizes ? 'Scaled down in ' + v.sizes.scaled + ' of ' + v.sizes.samples + ' samples' : '',
  v.cap ? 'Start cap ' + v.cap + ' FPS' : '',
  v.base.toFixed(1) + ' base FPS',
  v.reported.toFixed(1) + ' reported FPS',
  v.render95.toFixed(1) + ' ms render p95',
  v.render99.toFixed(1) + ' ms render p99',
  v.output99 == null ? '' : v.output99.toFixed(1) + ' ms submission p99',
  v.change ? v.change.median.toFixed(1) + ' ms median gap change' : '',
  v.change?.p95 == null ? '' : v.change.p95.toFixed(1) + ' ms p95 gap change',
  v.chart + ' by time window',
  v.pcMs == null ? '' : v.pcMs.toFixed(1) + ' ms Reflex PC',
].filter(Boolean).join(' · ')).join('\n')
