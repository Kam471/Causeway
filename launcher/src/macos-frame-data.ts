// Every poll repeats the last 64 KiB of a private log. Pick complete
// monitor records once. Keep numeric samples only, never paths or messages.
import { frameTrace, isFresh, MonitorBuffer, parseReading, summary } from './monitor-data.ts'

const target = 'larp_gpu::monitor'
const message = /^(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d{1,9})?Z) +INFO +larp_gpu::monitor: (v1 [^\r\n]+)\r?$/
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

  update(id: number | undefined, tail: string, power: Power | null | undefined, now = Date.now()) {
    if (id !== this.session) {
      this.session = id
      this.buffer.clear()
      this.last = -1
      this.power = null
    }
    if (id == null) return
    if (power) this.power = power
    if (!tail.includes(target)) return
    const lines = tail.split('\n')
    // A concurrent write can leave a valid-looking prefix of the trace.
    lines.pop()
    for (const line of lines) {
      if (line.length > 4200) continue
      const match = message.exec(line)
      if (!match) continue
      // tracing writes microseconds. Give WebKit the three-digit
      // fraction covered by the ECMAScript timestamp grammar.
      const stamp = match[1].replace(/\.(\d+)Z$/, (_, part: string) => '.' + part.padEnd(3, '0').slice(0, 3) + 'Z')
      const at = Date.parse(stamp)
      if (!(at > this.last && at <= now + 1500)) continue
      const row = parseReading(at, target, match[2])
      if (row && this.buffer.push(row)) this.last = at
    }
  }

  view(now = Date.now()) {
    const latest = this.buffer.latest
    const rows = this.buffer.view(seconds)
    const focused = rows.filter(row => row.focus === true)
    const trace = frameTrace(focused, seconds)
    // Trim relative to the latest log sample even if the user left
    // the game to inspect the graph.
    const from = this.last - seconds * 1000
    const frames = trace.filter(p => p.at > from)
    const stats = summary(focused, frames)
    const duration = frames.reduce((sum, frame) => sum + frame.value, 0)
    return {
      latest,
      fresh: !!latest && isFresh(latest, now),
      power: this.power,
      stats,
      excluded: rows.length - focused.length,
      fps: duration ? 1000 * frames.length / duration : null,
      frames, from,
    }
  }
}
