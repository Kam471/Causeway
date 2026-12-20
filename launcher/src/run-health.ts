// Numeric summaries only. SessionPerf is derived from the layer's monitor
// intervals in the bounded Rust recap pass. No log text or paths in the CSV.
// Both time fields are sums of the driver windows' respective percentiles.
interface Reflex { windows: number; medianUs: number; p95Us: number }
export interface Band { busyMs: number; singleMs: number; overMs: number; reflex?: Reflex }

export function reflexTiming(b?: Band): { windows: number; median: number; p95: number } | null {
  const t = b?.reflex
  if (!t || ![t.windows, t.medianUs, t.p95Us].every(Number.isSafeInteger) ||
      t.windows <= 0 || t.windows > 604801 || t.medianUs < t.windows ||
      t.p95Us < t.medianUs || t.p95Us > 1000000 * t.windows) return null
  return { windows: t.windows, median: t.medianUs / (t.windows * 1000), p95: t.p95Us / (t.windows * 1000) }
}
export interface SessionPerf extends Band {
  generatingTargetMs: number
  longestSingleMs: number
  singleOverMs: number
  lowestMarginMib: number | null
  baseFps: number
  reportedFps: number
  p95Ms: number
  p99Ms: number
  frames: number
  startOffset: number
  binWidth: number
  bands: Band[]
}

export function spanText(ms: number): string {
  if (!(ms > 0)) return '0s'
  if (ms < 1000) return '<1s'
  const s = Math.round(ms / 1000)
  const mins = Math.floor(s / 60)
  return [mins >= 60 ? Math.floor(mins / 60) + 'h' : '', mins % 60 ? mins % 60 + 'm' : '', s % 60 ? s % 60 + 's' : ''].filter(Boolean).join(' ')
}

function clock(s: number): string {
  const pad = (value: number) => String(value).padStart(2, '0')
  return [s >= 3600 ? Math.floor(s / 3600) : '', pad(Math.floor(s / 60) % 60), pad(s % 60)].filter(x => x !== '').join(':')
}

export function healthLine(s: SessionPerf): string {
  const parts = [spanText(s.busyMs) + ' under load', s.baseFps.toFixed(1) + ' base FPS', 'p95 ' + time(s.p95Ms)]
  if (s.generatingTargetMs) parts.push(spanText(s.singleMs) + ' at 1×')
  if (s.lowestMarginMib != null) parts.push(spanText(s.overMs) + ' above VRAM budget')
  const rt = reflexTiming(s)
  if (rt) parts.push('Reflex ' + time(rt.median) + ' mean of window medians')
  return parts.join(' · ')
}

function time(ms: number): string {
  return ms >= 1000 ? '≥1 s' : ms.toFixed(1) + ' ms'
}

export function bandText(s: SessionPerf, index: number): string {
  const b = s.bands[index]
  if (!b) return ''
  const start = s.startOffset + index * s.binWidth
  const label = clock(start) + '–' + clock(start + s.binWidth)
  if (!b.busyMs) return label + ' · No high-load samples'
  const parts = [label, spanText(b.busyMs) + ' under load']
  if (s.generatingTargetMs) parts.push(spanText(b.singleMs) + ' at 1×')
  if (s.lowestMarginMib != null) parts.push(spanText(b.overMs) + ' above budget')
  const latency = reflexTiming(b)
  if (latency) parts.push('Reflex ' + time(latency.median))
  return parts.join(' · ')
}

export function notableBand(s: SessionPerf): number {
  let best = 0
  for (let i = 1; i < s.bands.length; i++) {
    const a = s.bands[best], b = s.bands[i]
    if (b.singleMs > a.singleMs || (b.singleMs === a.singleMs && b.overMs > a.overMs)) best = i
  }
  return best
}

export function healthCsv(s: SessionPerf): string {
  const timed = !!reflexTiming(s)
  const lines = ['start_s,end_s,high_load_ms,one_x_with_fg_target_ms,over_local_vram_budget_ms' +
    (timed ? ',reflex_windows,mean_window_median_ms,mean_window_p95_ms' : '')]
  s.bands.forEach((b, i) => {
    const start = s.startOffset + i * s.binWidth
    const fields = [start, start + s.binWidth, b.busyMs, s.generatingTargetMs ? b.singleMs : null,
      s.lowestMarginMib !== null ? b.overMs : null].map(n => n !== null && Number.isSafeInteger(n) && n >= 0 ? String(n) : '')
    const t = reflexTiming(b)
    if (timed) fields.push(...(t ? [String(t.windows), t.median.toFixed(3), t.p95.toFixed(3)] : ['0', '', '']))
    lines.push(fields.join(','))
  })
  return lines.join('\r\n') + '\r\n'
}

const summaries = new WeakMap<HTMLElement, SessionPerf>()
// Index points into the typed sessions supplied to the same render. No JSON in HTML.
export function runHealth(s: SessionPerf | undefined, id: number): string {
  if (!s?.bands?.length || s.bands.length > 96 || !s.binWidth || !s.busyMs) return ''
  const current = notableBand(s)
  const bars = s.bands.map(b => {
    const scale = 100 / Math.max(s.binWidth * 1000, b.busyMs)
    return '<span><i style="height:' + (b.busyMs * scale).toFixed(2) + '%"></i><b style="height:' +
      (b.singleMs * scale).toFixed(2) + '%"></b><em style="height:' + (b.overMs * scale / 4).toFixed(2) + '%"></em></span>'
  }).join('')
  const stat = (label: string, value: string) => '<div><strong>' + value + '</strong><span>' + label + '</span></div>'
  const problem = s.singleMs >= 5000
  const detail = problem
    ? 'Output stayed at 1× for up to ' + spanText(s.longestSingleMs) + ' at a time.' +
      (s.singleOverMs ? ' Of all 1× time, ' + spanText(s.singleOverMs) + ' overlapped VRAM pressure.' : '')
    : ''
  const fg = s.generatingTargetMs > 0
  const initial = bandText(s, current)
  const rt = reflexTiming(s)
  const reflex = rt ? '<p class="rh-latency"><span>Reflex · sim to GPU</span><b>' + time(rt.median) +
    ' median</b><b>' + time(rt.p95) + ' p95</b><span>Mean across ' + rt.windows +
    (rt.windows === 1 ? ' sample window' : ' sample windows') + '</span></p>' : ''
  return '<section class="run-health" data-summary="' + id + '" aria-label="Performance under load">' +
    '<header><h3>Under load <small>' + spanText(s.busyMs) + '</small></h3>' +
    '<button type="button" class="btn sm ghost" data-action="health-export" title="Save a table of time windows, without log text or file paths">Export CSV</button></header>' +
    '<div class="rh-stats">' + stat('Base FPS', s.baseFps.toFixed(1)) + (fg ? stat('Reported FPS', s.reportedFps.toFixed(1)) : '') +
    stat('Frame time p95', time(s.p95Ms)) + stat('Frame time p99', time(s.p99Ms)) + '</div>' + reflex +
    '<div class="rh-legend"><span>High load</span>' +
    (fg ? '<span class="rh-single">' + spanText(s.singleMs) + ' at 1× with generation requested</span>' : '') +
    (s.lowestMarginMib != null ? '<span class="rh-over">' + spanText(s.overMs) + ' above VRAM budget</span>' : '') + '</div>' +
    '<div class="rh-plot"><div class="rh-bars" aria-hidden="true">' + bars + '</div>' +
    '<input type="range" aria-label="Inspect timeline from the first monitor sample" aria-valuetext="' + initial +
    '" min="0" max="' + (s.bands.length - 1) + '" step="1" value="' + current + '" data-health-range></div>' +
    '<output>' + initial + '</output>' + (detail ? '<p class="rh-finding">' + detail + '</p>' : '') +
    '<p class="rh-method">In focus at 85% GPU or higher, after the first minute. Menus can count. Times start at the first monitor sample. ' +
    'Frame times use base frames. Reported FPS includes provider estimates.' +
    (rt ? ' Reflex runs from simulation start to the end of GPU rendering. Input devices and display delay are excluded.' : '') +
    '</p></section>'
}

export function currentHealth(host: HTMLElement, lookup: (id: number) => SessionPerf | undefined): SessionPerf | undefined {
  const old = summaries.get(host)
  if (old) return old
  const s = lookup(Number(host.dataset.summary))
  if (s) summaries.set(host, s)
  return s
}

export function scrubHealth(t: HTMLInputElement, lookup: (id: number) => SessionPerf | undefined): void {
  const host = t.closest<HTMLElement>('[data-summary]')
  if (!host) return
  const s = currentHealth(host, lookup)
  const out = host.querySelector('output')
  if (!s || !out) return
  const label = bandText(s, Number(t.value))
  t.setAttribute('aria-valuetext', label)
  out.textContent = label
}
