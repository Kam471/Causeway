// Numeric summaries only. SessionPerf is derived from the layer's monitor
// intervals in the bounded Rust recap pass. No log text or paths in the CSV.
// Both time fields are sums of the driver windows' respective percentiles.
interface Reflex { windows: number; medianUs: number; p95Us: number }
interface ModeTime { provider: string; target: number; busyMs: number }

export function requestedMode(s?: SessionPerf): string {
  const modes = s?.modes
  if (!modes?.length || modes.length > 80) return ''
  const keys = new Set<string>()
  let total = 0
  for (const m of modes) {
    if (!['Off', 'Streamline', 'NGX', 'FSR', 'MVFG'].includes(m.provider) ||
        !Number.isInteger(m.target) || m.target < 1 || m.target > 16 ||
        !Number.isSafeInteger(m.busyMs) || m.busyMs < 1) return ''
    keys.add(m.provider === 'Off' ? 'Off' : m.provider + ' ' + m.target + '×')
    total += m.busyMs
  }
  if (!s || total !== s.busyMs) return ''
  const labels = [...keys].sort()
  return labels.length > 3 ? labels.slice(0, 3).join(' / ') + ' +' + (labels.length - 3) : labels.join(' / ')
}

interface Counts { count: number; short: number; long: number; peakUs: number }
interface OutputGroup extends Counts {
  provider: 'NGX' | 'FSR' | 'MVFG'
  target: number
  medianMs: number
  p95Ms: number | null
  p99Ms: number | null
}

function measured(c?: Counts): c is Counts {
  return !!c && [c.count, c.short, c.long, c.peakUs].every(v => Number.isSafeInteger(v) && v >= 0) &&
    c.count > 0 && c.short + c.long <= c.count && c.peakUs > 0 && c.peakUs <= 1000000
}

export function submissionGroups(s?: SessionPerf): OutputGroup[] {
  const valid = (n: number) => Number.isFinite(n) && n >= 0 && n <= 1000
  return (s?.submissions ?? []).slice(0, 9).filter(g => measured(g) &&
    ['NGX', 'FSR', 'MVFG'].includes(g.provider) && [2, 3, 4].includes(g.target) && valid(g.medianMs) &&
    (g.p95Ms === null || g.count >= 20 && valid(g.p95Ms) && g.p95Ms >= g.medianMs) &&
    (g.p99Ms === null || g.count >= 100 && g.p95Ms !== null && valid(g.p99Ms) && g.p99Ms >= g.p95Ms))
}

function gapSummary(s: SessionPerf): string {
  return submissionGroups(s).map(g => `<p class="rh-latency" title="Accepted DXGI calls under load. These measure submission timing on the CPU.">
    <span>${g.provider} · ${g.target}× target · ${g.count.toLocaleString()} output gaps</span>
    <b>${time(g.medianMs)} median</b>${g.p95Ms != null ? '<b>' + time(g.p95Ms) + ' p95</b>' : ''}
    ${g.p99Ms != null ? '<b>' + time(g.p99Ms) + ' p99</b>' : ''}
    <span>${g.short.toLocaleString()} under 4 ms · ${g.long.toLocaleString()} over 16.67 ms</span></p>`).join('')
}

export interface Band {
  gaps?: Counts
  busyMs: number
  singleMs: number
  overMs: number
  memoryMs?: number
  tightest?: { usedMib: number; budgetMib: number; second: number }
  reflex?: Reflex
  frames?: number
  frameUs?: number
  reportedFrames?: number
  over50?: number
  longestUs?: number
}

// Missing fields in older summaries are distinct from zero slow frames.
export function windowFrames(b?: Band) {
  if (!b?.busyMs) return null
  const { frames, frameUs, reportedFrames, over50, longestUs } = b
  if (frames == null || frameUs == null || reportedFrames == null || over50 == null || longestUs == null ||
      ![frames, frameUs, over50, longestUs].every(Number.isSafeInteger) || frames < 1 ||
      frameUs < frames || longestUs < 1 || longestUs > frameUs || over50 < 0 || over50 > frames ||
      !Number.isFinite(reportedFrames) || reportedFrames < 0 || reportedFrames > frameUs / 50) return null
  return { frames, base: frames * 1e6 / frameUs, output: reportedFrames * 1e6 / frameUs, over50, longest: longestUs / 1000 }
}

export function slowShare(s?: SessionPerf): number | null {
  return s && Number.isSafeInteger(s.frames) && s.frames > 0 && s.over50 != null &&
    Number.isSafeInteger(s.over50) && s.over50 >= 0 && s.over50 <= s.frames ? s.over50 * 100 / s.frames : null
}

export function reflexTiming(b?: Band): { windows: number; median: number; p95: number } | null {
  const t = b?.reflex
  if (!t || ![t.windows, t.medianUs, t.p95Us].every(Number.isSafeInteger) ||
      t.windows <= 0 || t.windows > 604801 || t.medianUs < t.windows ||
      t.p95Us < t.medianUs || t.p95Us > 1000000 * t.windows) return null
  return { windows: t.windows, median: t.medianUs / (t.windows * 1000), p95: t.p95Us / (t.windows * 1000) }
}
export interface SessionPerf extends Band {
  modes?: ModeTime[]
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
  submissions?: OutputGroup[]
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

// Only compare numbers reported together. The highest allocation can be
// many minutes away from the smallest budget, particularly on laptops.
function localSample(b: Band) {
  const p = b.tightest
  const coverage = b.memoryMs ?? 0
  if (!p || ![coverage, p.usedMib, p.budgetMib, p.second, b.busyMs, b.overMs].every(Number.isSafeInteger) ||
      coverage < 1 || coverage > b.busyMs || b.overMs > coverage || b.overMs < 0 ||
      p.second < 0 || p.second > 604800 || p.usedMib < 0 || p.usedMib > 0xffffffff ||
      p.budgetMib <= 0 || p.budgetMib > 0xffffffff) return null
  return { ...p, coverage, margin: p.budgetMib - p.usedMib }
}

export function memoryBudget(s?: SessionPerf) {
  if (!s || !s.bands.length || s.bands.length > 96) return null
  let low: ReturnType<typeof localSample> = null
  let index = 0, sampled = 0, over = 0
  for (const [i, b] of s.bands.entries()) {
    const m = localSample(b)
    if (!m) continue
    sampled += m.coverage
    over += b.overMs
    if (!low || m.margin < low.margin) {
      low = m
      index = i
    }
  }
  if (!low || low.margin !== s.lowestMarginMib || sampled > s.busyMs || over !== s.overMs) return null
  return { ...low, index, sampled, over }
}

function room(margin: number) {
  if (!margin) return 'At budget'
  const n = Math.abs(margin)
  return (n >= 1024 ? (n / 1024).toFixed(2) + ' GiB' : n + ' MiB') + (margin < 0 ? ' over' : ' free')
}

/** Treat session labels, including the old settings in a log, as text. */
export function memoryGauge(s?: SessionPerf, context = ''): string {
  const m = memoryBudget(s)
  if (!m) return ''
  const fill = Math.min(100, 100 * m.usedMib / m.budgetMib).toFixed(2)
  const detail = m.usedMib.toLocaleString('en-US') + ' / ' + m.budgetMib.toLocaleString('en-US') +
    ' MiB at ' + clock(m.second)
  const link = context ? '<button type="button" class="btn sm ghost" data-action="memory-history">Inspect run</button>' :
    '<button type="button" class="btn sm ghost" data-health-jump="' + m.index + '">Find in chart</button>'
  const actions = m.margin < 0 ? '<div class="rh-mem-actions">' + link +
    '<button type="button" class="btn sm" data-action="gpu-now">Check apps now</button></div>' : link
  return '<div class="rh-memory' + (m.margin < 0 ? ' exceeded' : '') + '">' +
    '<div class="rh-mem-read"><div><span>VRAM · ' + (context ? 'last run' : 'lowest headroom') + '</span>' +
    '<strong>' + room(m.margin) + '</strong></div>' +
    '<div class="rh-mem-track" aria-hidden="true"><i style="width:' + fill + '%"></i></div>' +
    '<div><span>' + detail + '</span><span>' + spanText(m.over) + ' over budget in ' +
    spanText(m.sampled) + ' measured</span></div>' +
    (context ? '<p>' + context.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;') + '</p>' : '') +
    '</div>' + actions + '</div>'
}

export function healthLine(s: SessionPerf): string {
  const parts = [spanText(s.busyMs) + ' under load', s.baseFps.toFixed(1) + ' base FPS', 'p95 ' + time(s.p95Ms)]
  if (s.generatingTargetMs) parts.push(spanText(s.singleMs) + ' at 1×')
  if (s.lowestMarginMib != null) parts.push(spanText(s.overMs) + ' above VRAM budget')
  for (const g of submissionGroups(s)) if (g.p95Ms != null) {
    parts.push(g.provider + ' ' + g.target + '× target · DXGI gap p95 ' + time(g.p95Ms))
  }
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
  const frames = windowFrames(b)
  if (frames) {
    parts.push(frames.base.toFixed(1) + ' base' + (s.generatingTargetMs ? ' / ' + frames.output.toFixed(1) + ' reported' : '') + ' FPS')
    parts.push(frames.over50 + ' over 50 ms', frames.longest.toFixed(1) + ' ms max')
  }
  if (s.generatingTargetMs) parts.push(spanText(b.singleMs) + ' at 1×')
  const sample = localSample(b)
  if (sample) parts.push('VRAM ' + room(sample.margin) + ' at ' + clock(sample.second))
  if (s.lowestMarginMib != null && (sample || b.memoryMs == null)) parts.push(spanText(b.overMs) + ' above budget')
  if (measured(b.gaps)) parts.push(b.gaps.count + ' output gaps, ' + b.gaps.short + ' under 4 ms, ' +
    b.gaps.long + ' over 16.67 ms, ' + time(b.gaps.peakUs / 1000) + ' max')
  const latency = reflexTiming(b)
  if (latency) parts.push('Reflex ' + time(latency.median))
  return parts.join(' · ')
}

export function notableBand(s: SessionPerf): number {
  let best = 0
  for (let i = 1; i < s.bands.length; i++) {
    const a = s.bands[best], b = s.bands[i]
    if (b.singleMs > a.singleMs || (b.singleMs === a.singleMs && (b.overMs > a.overMs ||
      (b.overMs === a.overMs && (b.longestUs ?? 0) > (a.longestUs ?? 0))))) best = i
  }
  return best
}

export function healthCsv(s: SessionPerf): string {
  const timed = !!reflexTiming(s)
  const pacing = s.bands.some(b => windowFrames(b))
  const submissions = s.bands.some(b => measured(b.gaps))
  const memory = !!memoryBudget(s)
  const lines = ['start_s,end_s,high_load_ms,one_x_with_fg_target_ms,over_local_vram_budget_ms' +
    (pacing ? ',base_frames,base_fps,reported_fps,frames_over_50_ms,longest_frame_ms' : '') +
    (timed ? ',reflex_windows,mean_window_median_ms,mean_window_p95_ms' : '') +
    (memory ? ',vram_measured_ms,lowest_headroom_s,local_used_mib,local_budget_mib,headroom_mib' : '') +
    (submissions ? ',dxgi_gaps,dxgi_under_4ms,dxgi_over_1_60s,dxgi_longest_ms' : '')]
  s.bands.forEach((b, i) => {
    const start = s.startOffset + i * s.binWidth
    const fields = [start, start + s.binWidth, b.busyMs, s.generatingTargetMs ? b.singleMs : null,
      s.lowestMarginMib !== null && (!memory || localSample(b)) ? b.overMs : null].map(n => n !== null && Number.isSafeInteger(n) && n >= 0 ? String(n) : '')
    const p = windowFrames(b)
    if (pacing) fields.push(...(p ? [String(p.frames), p.base.toFixed(3), p.output.toFixed(3),
      String(p.over50), p.longest.toFixed(3)] : ['', '', '', '', '']))
    const t = reflexTiming(b)
    if (timed) fields.push(...(t ? [String(t.windows), t.median.toFixed(3), t.p95.toFixed(3)] : ['0', '', '']))
    if (memory) {
      const m = localSample(b)
      fields.push(...(m ? [m.coverage, m.second, m.usedMib, m.budgetMib, m.margin].map(String) : ['0', '', '', '', '']))
    }
    if (submissions) {
      const g = b.gaps
      fields.push(...(measured(g) ? [String(g.count), String(g.short), String(g.long), (g.peakUs / 1000).toFixed(3)] : ['', '', '', '']))
    }
    lines.push(fields.join(','))
  })
  return lines.join('\r\n') + '\r\n'
}

const summaries = new WeakMap<HTMLElement, SessionPerf>()
// Index points into the typed sessions supplied to the same render. No JSON in HTML.
export function runHealth(s: SessionPerf | undefined, id: number): string {
  if (!s?.bands?.length || s.bands.length > 96 || !s.binWidth || !s.busyMs) return ''
  const current = notableBand(s)
  const bars = s.bands.map((b, i) => {
    const scale = 100 / Math.max(s.binWidth * 1000, b.busyMs)
    return '<span data-health-jump="' + i + '"' + (i === current ? ' class="picked"' : '') + '><i style="height:' +
      (b.busyMs * scale).toFixed(2) + '%"></i><b style="height:' +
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
  const jump = (label: string, value: (b: Band) => number) => {
    const values = s.bands.map(value)
    const peak = Math.max(...values)
    return peak > 0 ? '<button type="button" class="btn sm ghost" data-health-jump="' + values.indexOf(peak) +
      '">' + label + '</button>' : ''
  }
  const links = s.bands.length > 1 ? jump('Slowest frame', b => windowFrames(b)?.longest ?? 0) +
    jump('Longest output gap', b => measured(b.gaps) ? b.gaps.peakUs : 0) +
    jump('Most time at 1×', b => b.singleMs) + jump('Most time over budget', b => b.overMs) : ''
  const rt = reflexTiming(s)
  const reflex = rt ? '<p class="rh-latency"><span>Reflex · sim to GPU</span><b>' + time(rt.median) +
    ' median</b><b>' + time(rt.p95) + ' p95</b><span>Mean across ' + rt.windows +
    (rt.windows === 1 ? ' sample window' : ' sample windows') + '</span></p>' : ''
  return '<section class="run-health" data-summary="' + id + '" aria-label="Performance under load">' +
    '<header><h3>Under load <small>' + spanText(s.busyMs) + '</small></h3>' +
    '<button type="button" class="btn sm ghost" data-action="health-export" title="Save a table of time windows, without log text or file paths">Export CSV</button></header>' +
    '<div class="rh-stats">' + stat('Base FPS', s.baseFps.toFixed(1)) + (fg ? stat('Reported FPS', s.reportedFps.toFixed(1)) : '') +
    stat('Frame time p95', time(s.p95Ms)) + stat('Frame time p99', time(s.p99Ms)) + '</div>' + gapSummary(s) + reflex + memoryGauge(s) +
    '<div class="rh-legend"><span>High load</span>' +
    (fg ? '<span class="rh-single">' + spanText(s.singleMs) + ' at 1× with generation requested</span>' : '') +
    (s.lowestMarginMib != null ? '<span class="rh-over">' + spanText(s.overMs) + ' above VRAM budget</span>' : '') + '</div>' +
    '<div class="rh-plot"><div class="rh-bars" aria-hidden="true">' + bars + '</div>' +
    '<input type="range" aria-label="Inspect timeline from the first valid monitor sample" aria-valuetext="' + initial +
    '" min="0" max="' + (s.bands.length - 1) + '" step="1" value="' + current + '" data-health-range></div>' +
    '<output>' + initial + '</output>' +
    (links ? '<div class="rh-jumps">Jump to' + links + '</div>' : '') +
    (detail ? '<p class="rh-finding">' + detail + '</p>' : '') +
    '<p class="rh-method">In focus at 85% GPU or higher, after the first minute. Menus can count. Times start at the first valid monitor sample. ' +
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
  host.querySelector('.rh-bars .picked')?.classList.remove('picked')
  host.querySelector('.rh-bars')?.children.item(t.valueAsNumber)?.classList.add('picked')
  t.setAttribute('aria-valuetext', label)
  out.textContent = label
}
