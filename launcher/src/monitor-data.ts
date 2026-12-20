/* Local play.log readings only. 'output' counts accepted Presents and
 * provider reports. Only an external display trace can confirm scanout. */
import { parseMeterFps } from './advice.ts'

export type MonitorRange = 15 | 30 | 60
export type MonitorChart = 'time' | 'fps' | 'gaps'
export interface ReflexReading { at: number; median: number; p95: number }
export interface Reading {
  at: number
  fps: number
  ms: number
  output: number | null
  provider: string
  target: number
  focus: boolean | null
  gpu: number | null
  vram: { used: number; budget: number } | null
  times: number[]
  reflex?: ReflexReading
  gaps?: number[]
}

// The other two sections on the same line measure different stages.
// A missing PC window must never silently substitute one of those.
const reflexLine = /^Reflex latency over (\d{1,2}) reports: PC latency, the game's part \(sim start to GPU render end\) median (\d{1,7}) us, p95 (\d{1,7}) us; sim start to present start /
export function parseReflex(at: number, text: string): ReflexReading | undefined {
  if (!Number.isFinite(at) || at < 0 || text.length > 1024) return
  const match = reflexLine.exec(text)
  if (!match) return
  const [, n, median, p95] = match.map(Number)
  if (n < 16 || n > 64 || !median || p95 < median || p95 > 1000000) return
  return { at, median: median / 1000, p95: p95 / 1000 }
}

export type Gaps = { at: number; provider: string; target: number; times: number[] }

// These lines only exist where the layer calls DXGI once per output
// picture. Never infer individual Streamline gaps from a multiplier.
export function parseGaps(at: number, text: string): Gaps | undefined {
  if (!Number.isFinite(at) || at < 0 || text.length > 2048) return
  const match = /^v1 path=(NGX|FSR|MVFG) target=([234]) us=(\d[\d,]*)$/.exec(text.trim())
  if (!match) return
  const [, provider, factor, encoded] = match
  const values = encoded.split(',')
  if (values.length > 240 || values.some(v => v.length > 7 || Number(v) < 1 || Number(v) > 1000000)) return
  return { at, provider, target: Number(factor), times: values.map(v => Number(v) / 1000) }
}

export function submissionStats(rows: Reading[], range: MonitorRange) {
  const last = rows.at(-1)
  if (!last?.gaps?.length || last.focus !== true) return
  let first = rows.length - 1
  while (first > 0 && rows[first - 1].gaps?.length && rows[first - 1].provider === last.provider &&
    rows[first - 1].target === last.target && rows[first - 1].focus === true &&
    rows[first].at - rows[first - 1].at <= 2500) first--
  const trace = frameTrace(rows.slice(first).map(r => ({ ...r, times: r.gaps! })), range)
  const sorted = trace.map(t => t.value).sort((a,b) => a - b)
  const n = sorted.length
  if (!n) return
  const p = (fraction: number) => sorted[Math.ceil(fraction * n) - 1]
  return {
    trace, count: n, median: p(.5), p95: n >= 20 ? p(.95) : null,
    short: sorted.filter(t => t < 4).length, long: sorted.filter(t => t > 1000 / 60).length,
  }
}

const monitorLine = /^v1 render=(\d+(?:\.\d+)?) output=(\d+(?:\.\d+)?) path=(Off|Streamline|NGX|FSR|MVFG) target=([1-4]) focus=(-1|0|1) gpu=(-1|\d{1,3}) vram=(\d{1,9})\/(\d{1,9}) us=([\d,]*)$/

// The driver can keep generating while Windows lowers the budget. Crossing
// it alone is not evidence of a refused switch-on or a dropped frame.
export function budgetNote(row: Reading): string {
  const memory = row.vram
  if (!memory || memory.budget <= 0 || memory.used <= memory.budget) return ''
  const gap = memory.used - memory.budget
  const note = `VRAM usage is ${gap} MiB over the current Windows budget.`
  return row.provider === 'Streamline' && row.target > 1
    ? note + ' Streamline may have trouble restarting generation after a pause.'
    : note
}

export function parseReading(at: number, target: string, text: string): Reading | null {
  if (!Number.isFinite(at) || at < 0 || text.length > 4096) return null
  if (target.endsWith('host::meter')) {
    const m = parseMeterFps(text)
    if (!m || !(m.fps > 0 && m.fps <= 5000 && m.ms > 0 && m.ms < 60000)) return null
    return { at, ...m, output: null, provider: '', target: 0, focus: null, gpu: null, vram: null, times: [] }
  }
  if (target !== 'larp_gpu::monitor') return null
  const match = monitorLine.exec(text.trim())
  if (!match) return null
  const [, base, submitted, provider, factor, focused, busy, used, budget, trace] = match
  const fps = Number(base), output = Number(submitted)
  if (fps <= 0 || fps > 5000 || output > 20000 || Number(busy) > 100) return null
  const values = trace ? trace.split(',') : []
  if (values.length > 240 || values.some(v => v.length < 1 || v.length > 10 || Number(v) > 4294967295)) return null
  return {
    at, fps, ms: 1000 / fps, output, provider, target: Number(factor),
    focus: focused === '-1' ? null : focused === '1',
    gpu: busy === '-1' ? null : Number(busy),
    vram: Number(budget) ? { used: Number(used), budget: Number(budget) } : null,
    times: values.map(v => Number(v) / 1000).filter(v => v > 0),
  }
}

/** A reset is a new log or the final join of play.log.err. Never append
 * the same session to itself. A newer layer writes both formats. */
export class MonitorBuffer {
  private reflex?: ReflexReading
  private pending?: Gaps
  private live: Reading[] = []
  private held: Reading[] | null = null
  get frozen(): boolean { return this.held !== null }
  get latest(): Reading | undefined { return this.live.at(-1) }
  clear(): void { this.live = []; this.held = null; this.reflex = undefined; this.pending = undefined }
  submissions(at: number, text: string): void {
    if (this.pending && at < this.pending.at) return
    this.pending = parseGaps(at, text)
  }
  driver(at: number, text: string): void {
    if (!text.startsWith('Reflex latency over ')) return
    if (this.reflex && at < this.reflex.at) return
    this.reflex = parseReflex(at, text)
  }
  freeze(): void { this.held = this.held ? null : this.live.length ? this.live.slice() : null }

  push(row: Reading): boolean {
    const prev = this.latest
    if (prev && (row.at < prev.at || (row.output === null && prev.output !== null))) return false
    if (prev?.output === null && row.output !== null) this.live = []
    else if (prev?.at === row.at) this.live.pop()
    // A report is emitted about every five seconds. Never hold across a
    // focus change, log rotation or long gap. Frozen rows stay immutable.
    if (row.focus === false || (this.reflex && row.at - this.reflex.at > 7500)) this.reflex = undefined
    if (this.reflex && row.at >= this.reflex.at && row.focus === true) row = { ...row, reflex: this.reflex }
    // One batch belongs to the immediately following meter line only.
    // The host meter average can also appear between them on older builds.
    if (this.pending && row.output !== null) {
      const gap = this.pending
      this.pending = undefined
      if (row.at >= gap.at && row.at - gap.at <= 200 && row.focus === true &&
        row.target === gap.target && row.provider === gap.provider) row = { ...row, gaps: gap.times }
    }
    this.live.push(row)
    // A fixed ceiling also bounds malformed logs containing many lines a second.
    while (this.live.length > 90 || this.live[0].at < row.at - 65000) this.live.shift()
    return true
  }

  view(seconds: MonitorRange): Reading[] {
    const from = this.held ?? this.live
    const end = from.at(-1)?.at ?? 0
    return from.filter(r => r.at > end - seconds * 1000)
  }
}

export interface Point { at: number; value: number; gap: boolean }

/** Reconstruct approximate x positions by walking backward from a log
 * timestamp. The actual frame durations on the y axis come from the layer. */
export function frameTrace(readings: Reading[], seconds: MonitorRange): Point[] {
  const first = (readings.at(-1)?.at ?? 0) - seconds * 1000
  const points: Point[] = []
  for (const row of readings) {
    if (row.output === null) {
      const prev = points.at(-1)
      points.push({ at: row.at, value: row.ms, gap: !!prev && row.at - prev.at > 8000 })
      continue
    }
    let at = row.at
    const batch: Point[] = []
    for (let i = row.times.length - 1; i >= 0 && at > first; --i) {
      batch.push({ at, value: row.times[i], gap: false })
      at -= row.times[i]
    }
    const prior = points.at(-1)
    const oldest = batch.at(-1)
    if (prior && oldest && at - prior.at > 500) oldest.gap = true
    // The meter line can be a few ms late, especially during loading.
    // Preserve every duration and never draw a segment backwards.
    for (const p of batch.reverse()) {
      p.at = Math.max(p.at, points.at(-1)?.at ?? first)
      points.push(p)
    }
  }
  return points
}

export function summary(rows: Reading[], trace: Point[]) {
  const raw = rows.at(-1)?.output != null
  const sorted = raw ? trace.map(p => p.value).sort((a, b) => b - a) : []
  const n = sorted.length
  const low = (part: number) => {
    if (n < part) return null
    const count = Math.ceil(n / part)
    return 1000 * count / sorted.slice(0, count).reduce((sum, v) => sum + v, 0)
  }
  return {
    raw, count: n, low1: low(100), low01: low(1000),
    p99: n >= 100 ? sorted[n - 1 - Math.round((n - 1) * 0.99)] : null,
    max: sorted[0] ?? null,
    long: n ? sorted.filter(t => t > 50).length : null,
    background: rows.filter(r => r.focus === false).length,
    focusedSamples: rows.filter(r => r.focus !== null).length,
  }
}

export function isFresh(row: Reading, now: number): boolean {
  // Old meter lines arrive every five seconds, new samples every second.
  return now >= row.at - 1500 && now - row.at <= (row.output === null ? 12000 : 4000)
}

/** Keep worst excursions when reducing a dense chart to a few points per pixel. */
export function envelope(points: Point[], groups: number): Point[] {
  if (points.length <= groups * 2 || groups < 1) return points
  const kept: Point[] = []
  const stride = Math.ceil(points.length / groups)
  for (let start = 0; start < points.length; start += stride) {
    const last = Math.min(start + stride, points.length)
    let min = start, max = start, gap = false
    for (let i = start; i < last; i++) {
      if (points[i].value < points[min].value) min = i
      if (points[i].value > points[max].value) max = i
      gap ||= points[i].gap
    }
    const a = Math.min(min, max), b = Math.max(min, max)
    kept.push({ ...points[a], gap })
    if (b !== a) kept.push({ ...points[b], gap: false })
  }
  if (kept.at(-1)?.at !== points.at(-1)?.at) kept.push(points.at(-1)!)
  return kept
}
