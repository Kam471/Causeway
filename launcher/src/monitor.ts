// The launcher monitor reads the console's local tail. No file polling,
// graphics hooks or new timers of its own.
import { budgetNote, envelope, frameTrace, isFresh, MonitorBuffer, parseReading, submissionStats, summary } from './monitor-data'
import type { MonitorChart, MonitorRange, Point, Reading } from './monitor-data'
import type { LogLine } from './types'
import './monitor.css'

const buffer = new MonitorBuffer()
let range: MonitorRange = 60
let chart: MonitorChart = 'time'
let serial = 0
let rendered = ''
let cursor: number | null = null
let lines: Point[][] = []
let end = 0

export function readMonitor(raw: string[], parsed: LogLine[], reset: boolean): Reading | undefined {
  if (reset) {
    buffer.clear()
    cursor = null
    serial++
  }
  for (let i = 0; i < parsed.length; i++) {
    const line = parsed[i]
    if (line.target === 'larp_gpu::pacing') {
      buffer.submissions(Date.parse(raw[i].split(/\s+/, 1)[0]), line.text)
      continue
    }
    if (line.target === 'larp_gpu::reflex') {
      buffer.driver(Date.parse(raw[i].split(/\s+/, 1)[0]), line.text)
      continue
    }
    if (line.target !== 'larp_gpu::monitor' && !line.target.endsWith('host::meter')) continue
    const stamp = raw[i].split(/\s+/, 1)[0]
    const row = parseReading(Date.parse(stamp), line.target, line.text)
    if (row && buffer.push(row) && !buffer.frozen) serial++
  }
  return buffer.latest
}

const time = (at: number) => new Date(at).toLocaleTimeString([], { hour12: false, hour: '2-digit', minute: '2-digit', second: '2-digit' })
const fmt = (v: number | undefined | null, places = 1) => v == null ? '—' : v.toFixed(places)
const button = (action: string, label: string) => `<button type="button" class="seg-btn" data-monitor="${action}" aria-pressed="false">${label}</button>`

export function monitorHtml(controls: string, timing = '', layout = ''): string {
  return `<section id="cw-monitor" aria-label="Performance monitor">
    <div class="monitor-top">
      <div id="monitor-state"></div>
      <div class="monitor-actions">
        <button type="button" class="btn sm" data-monitor="freeze" aria-pressed="false">Freeze</button>
        <button type="button" class="btn sm" data-monitor="copy">Copy summary</button>
      </div>
    </div>
    <div id="monitor-metrics" class="monitor-metrics"></div>
    <section class="monitor-graph" aria-label="Recent performance">
      <div class="monitor-head">
        <div class="segmented" role="group" aria-label="Chart">
          ${button('time', 'Frame time')}${button('fps', 'FPS')}${button('gaps', 'Output gaps')}
        </div>
        <div class="segmented" role="group" aria-label="Time range">
          ${button('15', '15 s')}${button('30', '30 s')}${button('60', '60 s')}
        </div>
      </div>
      <div id="monitor-key"></div>
      <div id="monitor-plot" tabindex="0" role="group" aria-label="Inspect the chart with left and right arrows. Escape clears the marker.">
        <div id="monitor-svg"></div>
        <div id="monitor-inspect" hidden><span role="status"></span></div>
      </div>
      <div id="monitor-axis"></div>
    </section>
    <div id="monitor-details"></div>
    <div class="monitor-settings">${controls}</div>
    ${layout}
    ${timing ? '<div class="monitor-settings">' + timing + '</div>' : ''}
  </section>`
}

const stat = (label: string, amount: string, unit: string, hint: string, tone = '') =>
  `<div class="monitor-stat ${tone}" title="${hint}"><span>${label}</span><strong>${amount}</strong>${amount === '—' ? '' : ` <small>${unit}</small>`}</div>`

function fpsTrace(rows: Reading[], output: boolean): Point[] {
  return rows.filter(r => !output || r.output !== null).map((r, i, all) => ({
    at: r.at, value: output ? r.output! : r.fps,
    gap: !!i && r.at - all[i - 1].at > (r.output === null ? 8000 : 2500),
  }))
}

function graph(rows: Reading[], trace: Point[], raw: boolean): string {
  if (!rows.length) {
    lines = []
    return '<p class="monitor-blank">Start the game to see frame times here. You can leave this page open on a second screen.</p>'
  }
  end = rows.at(-1)!.at
  lines = chart !== 'fps' ? [trace] : [fpsTrace(rows, false), ...(raw ? [fpsTrace(rows, true)] : [])]
  const high = lines.reduce((max, line) => line.reduce((v, p) => Math.max(v, p.value), max), 0)
  const unit = chart !== 'fps' ? 'ms' : 'FPS'
  // Long loads should stay visible without flattening every gameplay frame.
  const scale = chart === 'gaps' ? Math.min(100, Math.max(24, Math.ceil(high / 12) * 12)) : chart === 'time' ? Math.max(50, Math.min(150, Math.ceil(high / 25) * 25)) : Math.max(60, Math.ceil(high / 30) * 30)
  const x = (at: number) => Math.max(0, 1000 * (1 - (end - at) / (range * 1000)))
  const y = (value: number) => 192 - Math.min(value / scale, 1) * 184
  const ticks = [scale, scale * 2 / 3, scale / 3, 0]
  const grid = ticks.map(t => `<path d="M0 ${y(t)}H1000"/>`).join('')
  const label = ticks.map(t => `<span style="top:${y(t)/2}%">${fmt(t, 0)}</span>`).join('')
  const strokes = lines.map((line, index) => {
    const points = envelope(line, 650)
    const color = index || chart === 'gaps' ? 'out' : 'base'
    let d = '', flags = ''
    for (const p of points) {
      const u = x(p.at).toFixed(1), v = y(p.value).toFixed(1)
      d += `${!d || p.gap ? 'M' : 'L'}${u},${v}`
      if (p.value > scale) flags += `<path class="monitor-clip" d="M${u} 0v12"/>`
    }
    if (!points.length) return ''
    const first = points[0], last = points.at(-1)!
    const shade = (index || chart === 'gaps' || points.some(p => p.gap)) ? '' :
      `<path fill="url(#monitor-fill)" d="${d}L${x(last.at)} 192H${x(first.at)}Z"/>`
    return `${shade}<path class="monitor-line ${color}" d="${d}"/>${flags}<circle class="${color}" cx="${x(last.at)}" cy="${y(last.value)}" r="3"/>`
  }).join('')
  return `<div class="monitor-scale" aria-hidden="true">${label}</div>
    <svg viewBox="0 0 1000 200" preserveAspectRatio="none" role="img" aria-label="${chart === 'time' ? 'Frame times' : chart === 'gaps' ? 'Output submission intervals' : 'FPS'} over the last ${range} seconds. Maximum ${fmt(high)} ${unit}.">
      <defs><linearGradient id="monitor-fill" x1="0" y1="0" x2="0" y2="1"><stop offset="0%" stop-color="currentColor" stop-opacity=".24"/><stop offset="100%" stop-color="currentColor" stop-opacity=".01"/></linearGradient></defs>
      <g class="monitor-grid">${grid}</g>${strokes}
    </svg>${high > scale ? `<span class="monitor-over">Peaks above ${scale} ms marked</span>` : ''}`
}

function inspect(): void {
  const marker = document.getElementById('monitor-inspect')
  if (!marker) return
  marker.hidden = cursor === null || !lines[0]?.length
  if (marker.hidden) return
  const value = lines[0][cursor!]
  if (!value) { marker.hidden = true; return }
  const percent = 100 * (1 - (end - value.at) / (1000 * range))
  marker.style.left = `${percent}%`
  marker.classList.toggle('near-end', percent >= 53)
  const extra = lines[1]?.[cursor!]
  const stats = chart !== 'fps' ? `${fmt(value.value, 2)} ms` : `${fmt(value.value)} FPS${extra ? ` · ${fmt(extra.value)} out` : ''}`
  marker.firstElementChild!.textContent = `−${fmt((end - value.at)/1000, 2)} s   ${stats}`
}

function gauge(label: string, value: string, fraction: number | null, tooltip: string) {
  return `<div class="monitor-gauge" title="${tooltip}"><div><span>${label}</span> <b>${value}</b></div>
    <div class="monitor-track"><i style="width:${fraction == null ? 0 : Math.max(0, Math.min(100, 100 * fraction))}%"></i></div></div>`
}

function report(): string {
  const rows = buffer.view(range)
  const row = rows.at(-1)
  if (!row) return ''
  const m = summary(rows, frameTrace(rows, range))
  const gaps = submissionStats(rows, range)
  return [
    `Causeway · ${buffer.frozen ? 'Frozen' : 'Latest'} reading at ${time(row.at)}`,
    `Rendered ${fmt(row.fps)} FPS · ${fmt(row.ms)} ms/frame`,
    ...(m.raw ? [
      `Reported output ${fmt(row.output)} FPS · ${row.provider} · ${row.target}× target`,
      `Local renderer/provider counts. Display timing was not measured.`,
      `${m.count} frame times in the last ${range} s · 1% low ${fmt(m.low1)} FPS · 0.1% low ${fmt(m.low01)} FPS`,
      `P99 ${fmt(m.p99)} ms · longest ${fmt(m.max)} ms · over 50 ms ${m.long ?? '—'}`,
      `GPU busy estimate ${fmt(row.gpu, 0)}% · local VRAM ${row.vram ? `${row.vram.used}/${row.vram.budget} MiB` : '—'}`,
      ...(gaps ? [`${gaps.count} DXGI submission intervals · median ${fmt(gaps.median, 2)} ms · p95 ${fmt(gaps.p95, 2)} ms · under 4 ms ${gaps.short} · over 16.67 ms ${gaps.long}`] : []),
      ...(budgetNote(row) ? [budgetNote(row)] : []),
      ...(row.reflex ? ['Reflex, simulation start to GPU completion at ' + time(row.reflex.at) +
        ' · median ' + fmt(row.reflex.median) + ' ms · p95 ' + fmt(row.reflex.p95) + ' ms'] : []),
      `Background readings ${m.background} of ${m.focusedSamples} focus checks`,
    ] : ['Meter averages only. No output count or individual frame times recorded.']),
  ].join('\n')
}

export function refreshMonitor(running: boolean, force = false): void {
  const root = document.getElementById('cw-monitor')
  if (!root) return
  const rows = buffer.view(range)
  const row = rows.at(-1)
  const fresh = !!row && isFresh(row, Date.now())
  const key = [serial, range, chart, buffer.frozen, running, fresh].join('/')
  if (!force && key === rendered) return
  rendered = key
  const out = (name: string, html: string) => { root.querySelector<HTMLElement>('#monitor-' + name)!.innerHTML = html }
  const trace = frameTrace(rows, range)
  const m = summary(rows, trace)
  const gaps = submissionStats(rows, range)
  if (!gaps && chart === 'gaps') { chart = 'time'; cursor = null }
  for (const b of root.querySelectorAll<HTMLButtonElement>('[data-monitor]')) {
    const kind = b.dataset.monitor!
    if (kind === 'gaps') b.hidden = !gaps
    if (kind === 'copy' || kind === 'freeze') b.disabled = !row
    if (kind === 'freeze') b.textContent = buffer.frozen ? 'Resume' : 'Freeze'
    if (kind !== 'copy') b.setAttribute('aria-pressed', String(kind === 'freeze' ? buffer.frozen : kind === chart || kind === String(range)))
  }
  const state = buffer.frozen ? 'Frozen' : !running ? (row ? 'Last session' : 'No session') : !row ? 'Waiting for frames' : !fresh ? 'No recent samples' : row.focus === false ? 'Game in background' : 'Live'
  const status = state === 'Live' ? 'ok' : state === 'Game in background' || state === 'No recent samples' ? 'warn' : ''
  const path = !m.raw ? 'Meter averages' : row?.provider === 'Off' ? 'Generation off' : `${row?.provider} · ${row?.target}× target`
  out('state', `<b class="${status}"><i></i>${state}</b>${row ? `<span>${time(row.at)} · ${path}</span>` : ''}`)
  out('metrics', [
    stat('Rendered', fmt(row?.fps), 'FPS', 'Game frames per second before generation', 'base'),
    stat('Reported output', fmt(row?.output), 'FPS', 'Presents plus extra frames reported by the provider. Scanout requires a display trace.', 'out'),
    stat('Frame time', fmt(row?.ms), 'ms', 'Average rendered frame time in the latest reading'),
    stat('1% low', fmt(m.low1), 'FPS', 'Rate of the slowest 1% of rendered frames. Needs 100 frames.'),
    stat('0.1% low', fmt(m.low01), 'FPS', 'Rate of the slowest 0.1% of rendered frames. Needs 1,000 frames.'),
  ].join(''))
  out('key', chart === 'gaps' ? '<span class="out">Time between DXGI submissions (ms)</span>' :
    chart === 'time' ? `<span class="base">${m.raw ? 'Rendered frame time' : 'Average frame time'} (ms)</span>` :
    '<span class="base">Rendered FPS</span>' + (m.raw ? '<span class="out">Reported output FPS</span>' : ''))
  out('svg', graph(rows, chart === 'gaps' && gaps ? gaps.trace : trace, m.raw))
  out('axis', row ? `<span>−${range} s</span><span>−${range/2} s</span><span>${buffer.frozen || !running || !fresh ? time(row.at) : 'Now'}</span>` : '')
  const memory = row?.vram
  const pressure = row && budgetNote(row)
  const pacing = gaps ? `<div class="monitor-intervals" title="Consecutive accepted DXGI calls with this provider and multiplier. These are CPU submission times.">
    <span>${gaps.count.toLocaleString()} output gaps</span>
    <span>Median <b>${fmt(gaps.median, 2)} ms</b></span><span>p95 <b>${fmt(gaps.p95, 2)} ms</b></span>
    <span>&lt; 4 ms <b>${gaps.short}</b></span><span>&gt; 16.67 ms <b>${gaps.long}</b></span></div>` : ''
  const timing = row?.reflex
  const reflex = timing ? '<div class="monitor-intervals" title="Simulation start to GPU completion. Excludes device and display delay.">' +
    '<span>Reflex · sim to GPU</span><span>Median <b>' + fmt(timing.median) + ' ms</b></span>' +
    '<span>p95 <b>' + fmt(timing.p95) + ' ms</b></span><span>' + time(timing.at) + '</span></div>' : ''
  const view = !row ? '' : !m.raw ? '<p>This log contains rendered averages. Layer v46 with FPS monitor on adds individual frame times and reported output.</p>' :
    `<div class="monitor-intervals"><span><b>${m.count.toLocaleString()}</b> frames</span>
      <span>99th percentile <b>${fmt(m.p99)} ms</b></span>
      <span>Longest <b>${fmt(m.max)} ms</b></span><span>Over 50 ms <b>${m.long ?? '—'}</b></span>
    </div>
    ${pacing}
    ${reflex}
    <div class="monitor-load">
      ${gauge('GPU busy', row.gpu == null ? '—' : row.gpu + '%', row.gpu == null ? null : row.gpu / 100, 'Estimated from how long the game kept GPU work queued')}
      ${gauge('VRAM budget', memory ? `${fmt(memory.used/1024)} / ${fmt(memory.budget/1024)} GiB` : '—', memory ? memory.used / memory.budget : null, 'Local video memory used by the process and its current Windows budget')}
    </div>
    <p>${pressure ? `<strong>${pressure}</strong> ` : ''}${m.background ? `<strong>Game in background for ${m.background} of ${m.focusedSamples} focus checks. Frame generation may pause.</strong> ` : ''}Output counts presents and extra frames reported by the provider. Actual display timing requires a display trace.</p>`
  out('details', view)
  if (!buffer.frozen) cursor = null
  inspect()
}

// Only update numbered fields and the chart on a tick. The focused
// button, chart element and pending setting changes stay in place.
export function wireMonitor(running: () => boolean, notice: (s: string, bad?: boolean) => void): void {
  const root = document.getElementById('cw-monitor')
  if (!root) return
  cursor = null
  refreshMonitor(running(), true)
  root.addEventListener('click', async event => {
    const button = (event.target as HTMLElement).closest<HTMLButtonElement>('[data-monitor]')
    if (!button || button.disabled) return
    const what = button.dataset.monitor
    if (what === 'time' || what === 'fps' || what === 'gaps') chart = what
    else if (what === '15' || what === '30' || what === '60') range = Number(what) as MonitorRange
    else if (what === 'freeze') buffer.freeze()
    else if (what === 'copy') {
      try {
        await navigator.clipboard.writeText(report())
        notice('Copied the performance summary.')
      } catch {
        notice('Could not copy the summary. Check clipboard access.', true)
      }
      return
    }
    cursor = null
    refreshMonitor(running(), true)
  })
  const plot = root.querySelector<HTMLElement>('#monitor-plot')!
  plot.addEventListener('pointermove', event => {
    const samples = lines[0]
    if (!samples?.length) return
    const box = plot.getBoundingClientRect()
    const at = end + ((event.clientX - box.left) / box.width - 1) * range * 1000
    let lo = 0, hi = samples.length - 1
    while (lo < hi) {
      const mid = (lo + hi) >> 1
      if (samples[mid].at < at) lo = mid + 1
      else hi = mid
    }
    cursor = lo && at - samples[lo-1].at < samples[lo].at - at ? lo - 1 : lo
    inspect()
  })
  const clear = () => { cursor = null; inspect() }
  plot.addEventListener('pointerleave', clear)
  plot.addEventListener('blur', clear)
  plot.addEventListener('keydown', event => {
    if (!lines[0]?.length || event.ctrlKey || event.altKey || event.metaKey) return
    const last = lines[0].length - 1
    switch (event.key) {
      case 'ArrowLeft': cursor = Math.max(0, (cursor ?? last + 1) - 1); break
      case 'ArrowRight': cursor = Math.min(last, (cursor ?? -1) + 1); break
      case 'Home': cursor = 0; break
      case 'End': cursor = last; break
      case 'Escape': clear(); break
      default: return
    }
    event.stopPropagation()
    event.preventDefault()
    inspect()
  })
}
