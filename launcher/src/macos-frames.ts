import { PlayFrames, seconds } from './macos-frame-data'
import { envelope } from './monitor-data'
import './macos-frames.css'

const label = (id: string) => document.getElementById('frames-' + id)!
const set = (id: string, value: string) => {
  const field = label(id)
  if (field.textContent !== value) field.textContent = value
}
const fixed = (n?: number | null, unit = '') => n == null ? '—' : n.toFixed(1) + unit

export function renderFrames(buffer: PlayFrames, running: boolean) {
  const { latest, fresh, stats, excluded, frames, from, power, fps, pixels, gaps } = buffer.view()
  const mode = !running ? 'Final sample' : !fresh ? 'Last sample' : 'Live'
  const focus = latest?.focus === true ? 'foreground' : latest?.focus === false ? 'background' : 'unknown focus'
  const state = latest ? mode + ' · ' + focus : running ? 'Waiting for the first rendered frames' : 'No monitor samples received'
  set('state', state)
  set('render', fixed(latest?.fps))
  set('output', fixed(latest?.output))
  set('gpu', latest?.gpu != null ? latest.gpu + '%' : '—')
  set('memory', latest?.vram ? latest.vram.used + ' / ' + latest.vram.budget : '—')
  set('provider', !latest ? '—' : latest.provider === 'Off' ? 'Off' : latest.provider + ' · target ' + latest.target + '×')
  const smaller = pixels && (pixels.width > pixels.clientWidth || pixels.height > pixels.clientHeight)
  label('window').hidden = !pixels
  label('window').classList.toggle('scaled', !!smaller)
  set('window', pixels ? 'Output ' + pixels.width + ' × ' + pixels.height + ' · Window ' +
    pixels.clientWidth + ' × ' + pixels.clientHeight + (smaller ? ' · Smaller window' : '') : '')
  label('gaps').hidden = !gaps
  set('gaps', gaps ? gaps.count + ' output intervals · Median ' + fixed(gaps.median, ' ms') +
    ' · P95 ' + fixed(gaps.p95, ' ms') : '')
  set('power', power ? (running ? 'Mac' : 'Last Mac reading') + ' · Thermal state ' + power.thermal +
    ' · Low Power Mode ' + (power.lowPower ? 'on' : 'off') : 'Mac power state unavailable')
  label('power').classList.toggle('hot', power?.thermal === 'serious' || power?.thermal === 'critical')

  set('mean', fixed(fps))
  set('low', fixed(stats.low1))
  set('p99', fixed(stats.p99, ' ms'))
  set('long', stats.long == null ? '—' : String(stats.long))
  set('count', stats.count + ' rendered frames · ' + excluded + ' samples outside known focus')
  const top = Math.max(40, Math.ceil((stats.max ?? 0) / 10) * 10)
  set('scale', top + ' ms')
  const trace = envelope(frames, 540)
  const path = trace.map((p, i) => {
    const x = (p.at - from) * 600 / (1000 * seconds)
    const y = 88 - 86 * p.value / top
    return (!i || p.gap ? 'M' : 'L') + x.toFixed(1) + ' ' + y.toFixed(1)
  }).join('')
  label('trace').setAttribute('d', path)
  label('graph').setAttribute('aria-label', frames.length
    ? 'Foreground render time. Longest frame ' + fixed(stats.max, ' milliseconds') + '.'
    : 'No foreground render times.')
  label('empty').hidden = !!frames.length
}
