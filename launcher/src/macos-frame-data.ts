// Every poll repeats the last 64 KiB of a private log. Pick complete
// monitor records once. Keep numeric samples only, never paths or messages.
import { frameTrace, isFresh, MonitorBuffer, parseReading, submissionStats, summary } from './monitor-data.ts'

const target = 'larp_gpu::monitor'
const message = /^(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d)(?:\.(\d{1,9}))?Z +INFO +larp_gpu::(window|pacing|monitor): ([^\r\n]*)\r?$/

type Pixels = { width: number, height: number, clientWidth: number, clientHeight: number }
type Stamp = { micros: number, value: string }

function dimensions(line: string): Pixels | undefined {
  const m = /^v1 output=([1-9]\d{1,4})x([1-9]\d{1,4}) client=([1-9]\d{1,4})x([1-9]\d{1,4})$/.exec(line)
  if (!m) return
  const sizes = m.slice(1).map(Number)
  if (sizes.some(n => n < 64 || n > 32768)) return
  const [width, height, clientWidth, clientHeight] = sizes
  return { width, height, clientWidth, clientHeight }
}

// The guest emits a window measurement and optional submission gaps
// immediately before the frame record. Use v56's 200 ms pairing limit.
function paired(batch: Stamp | undefined, micros: number) {
  if (batch && batch.micros <= micros && micros - batch.micros <= 200000) return batch.value
}

export const seconds = 60

export type Power = {
  thermal: 'nominal' | 'fair' | 'serious' | 'critical' | 'unknown'
  lowPower: boolean
}

export class PlayFrames {
  private session?: number
  private buffer = new MonitorBuffer()
  private last = -1
  private power: Power | null = null
  private pixels?: Pixels

  update(id: number | undefined, tail: string, power: Power | null | undefined, now = Date.now()) {
    if (id !== this.session) {
      this.session = id
      this.buffer.clear()
      this.last = -1
      this.power = null
      this.pixels = undefined
    }
    if (id == null) return
    if (power) this.power = power
    if (!tail.includes(target)) return
    const lines = tail.split('\n')
    // A concurrent write can leave a valid-looking prefix of the trace.
    lines.pop()
    let window: Stamp | undefined
    let pacing: Stamp | undefined
    for (const line of lines) {
      const match = line.length <= 4200 ? message.exec(line) : null
      if (!match) {
        if (line.includes('larp_gpu::window:')) window = undefined
        if (line.includes('larp_gpu::pacing:')) pacing = undefined
        if (line.includes(target + ':')) window = pacing = undefined
        continue
      }
      // Parse seconds at full UTC precision. Preserve the guest's
      // microseconds for pairing, then use milliseconds for the chart.
      const [, stamp, fraction = '', kind, value] = match
      const micros = Date.parse(stamp + 'Z') * 1000 + Number(fraction.padEnd(6, '0').slice(0, 6))
      if (kind === 'window') { window = { micros, value }; continue }
      if (kind === 'pacing') { pacing = { micros, value }; continue }
      const size = paired(window, micros)
      const gaps = paired(pacing, micros)
      window = pacing = undefined
      const at = Math.floor(micros / 1000)
      if (!(at > this.last && at <= now + 1500)) continue
      const row = parseReading(at, target, value)
      if (!row) continue
      if (gaps) this.buffer.submissions(at, gaps)
      if (this.buffer.push(row)) {
        this.last = at
        if (row.focus === true) this.pixels = size ? dimensions(size) : undefined
      }
    }
  }

  view(now = Date.now()) {
    const latest = this.buffer.latest
    const rows = this.buffer.view(seconds)
    const focused = rows.filter(row => row.focus === true)
    // Retain the last foreground reading while switching to the launcher.
    // Keep intervening background rows as breaks in output timing.
    const lastFocus = focused.at(-1)
    const gaps = lastFocus ? submissionStats(rows.slice(0, rows.indexOf(lastFocus) + 1), seconds) : undefined
    const trace = frameTrace(focused, seconds)
    // Trim relative to the latest log sample even if the user left
    // the game to inspect the graph.
    const from = this.last - seconds * 1000
    const frames = trace.filter(p => p.at > from)
    const stats = summary(focused, frames)
    const duration = frames.reduce((sum, frame) => sum + frame.value, 0)
    return {
      latest, lastFocus, reports: focused.length,
      fresh: !!latest && isFresh(latest, now),
      power: this.power,
      pixels: lastFocus ? this.pixels : undefined,
      gaps,
      stats,
      excluded: rows.length - focused.length,
      fps: duration ? 1000 * frames.length / duration : null,
      frames, from,
    }
  }
}
