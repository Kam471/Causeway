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

interface Counts { count: number; short: number; long: number; peakUs: number; pairs?: number; changeUs?: number }
interface OutputGroup extends Counts {
  provider: 'NGX' | 'FSR' | 'MVFG'
  target: number
  medianMs: number
  p95Ms: number | null
  p99Ms: number | null
  changeMedianMs?: number | null
  changeP95Ms?: number | null
  gapsByCap?: { belowHalf: number; aboveOneAndAHalf: number }[]
}

function measured(c?: Counts): c is Counts {
  return !!c && [c.count, c.short, c.long, c.peakUs].every(v => Number.isSafeInteger(v) && v >= 0) &&
    c.count > 0 && c.short + c.long <= c.count && c.peakUs > 0 && c.peakUs <= 1000000
}

/** Differences between neighbours in one uninterrupted submission batch.
 * A zero difference is meaningful. An earlier report has no pairs. */
function changes(c?: Counts) {
  if (!measured(c)) return null
  const { pairs, changeUs } = c
  if (pairs == null || changeUs == null || !Number.isSafeInteger(pairs) || !Number.isSafeInteger(changeUs) ||
    pairs < 1 || pairs >= c.count || changeUs < 0 || changeUs > pairs * c.peakUs) return null
  return { pairs, mean: changeUs / pairs / 1000 }
}

export function gapChange(g?: OutputGroup) {
  const diff = changes(g)
  if (!diff || !g || diff.pairs < 10) return null
  const m = g.changeMedianMs, p = g.changeP95Ms
  if (m == null || !Number.isFinite(m) || m < 0 || m > Math.ceil(g.peakUs / 100) / 10) return null
  const p95 = p != null && Number.isFinite(p) && p >= m && p <= Math.ceil(g.peakUs / 100) / 10 && diff.pairs >= 20 ? p : null
  return { ...diff, median: m, p95 }
}

function changeLine(g: OutputGroup) {
  const d = gapChange(g)
  if (!d) return ''
  return '<span class="rh-reference" title="Absolute difference between consecutive submission intervals in the same batch. Smaller changes mean steadier spacing.">' +
    'Gap change · ' + time(d.median) + ' median' + (d.p95 == null ? '' : ' · ' + time(d.p95) + ' p95') +
    ' · ' + d.pairs.toLocaleString() + ' pairs</span>'
}

export function submissionGroups(s?: SessionPerf): OutputGroup[] {
  const valid = (n: number) => Number.isFinite(n) && n >= 0 && n <= 1000
  return (s?.submissions ?? []).slice(0, 9).filter(g => measured(g) &&
    ['NGX', 'FSR', 'MVFG'].includes(g.provider) && [2, 3, 4].includes(g.target) && valid(g.medianMs) &&
    (g.p95Ms === null || g.count >= 20 && valid(g.p95Ms) && g.p95Ms >= g.medianMs) &&
    (g.p99Ms === null || g.count >= 100 && g.p95Ms !== null && valid(g.p99Ms) && g.p99Ms >= g.p95Ms))
}

const launchCaps = [30, 40, 60]

export function capReference(s?: SessionPerf, cap?: number) {
  if (!s || !cap || !launchCaps.includes(cap) || !Number.isSafeInteger(s.busyMs) || s.busyMs < 15000 ||
    !Number.isSafeInteger(s.frames) || s.frames < 100 || !Number.isFinite(s.baseFps) || s.baseFps <= 0 ||
    s.baseFps > 1000 || !Number.isFinite(s.p95Ms) || s.p95Ms <= 0 || s.p95Ms > 1000) return null
  const budget = 1000 / cap
  return { cap, budget, p95Over: Math.max(0, s.p95Ms - budget) }
}

export function capLine(s?: SessionPerf, cap?: number): string {
  const ref = capReference(s, cap)
  if (!ref) return ''
  const over = ref.p95Over
  const tail = over < 0.05 ? 'p95 within budget at 0.1 ms precision' : 'p95 over by ' + time(over)
  return 'Starting cap ' + ref.cap + ' FPS · ' + time(ref.budget) + ' per base frame · ' + tail
}

// Indices mirror the raw sample counts computed in session_perf/gaps.rs.
// A cap can change in play. Only compare to a labelled starting reference.
export function gapReference(g: OutputGroup, cap?: number) {
  const index = launchCaps.indexOf(cap ?? 0)
  const w = g.gapsByCap
  if (!cap || index < 0 || !Array.isArray(w) || w.length !== launchCaps.length ||
      !measured(g) || g.count < 100 || ![2, 3, 4].includes(g.target)) return null
  const c = w[index]
  if (!c || ![c.belowHalf, c.aboveOneAndAHalf].every(n => Number.isSafeInteger(n) && n >= 0) ||
      c.belowHalf + c.aboveOneAndAHalf > g.count) return null
  const hz = cap * g.target
  return { hz, short: c.belowHalf, long: c.aboveOneAndAHalf, earlyMs: 500 / hz, lateMs: 1500 / hz }
}

export function gapLine(g: OutputGroup, cap?: number): string {
  const ref = gapReference(g, cap)
  if (!ref) return ''
  const label = (n: number) => (100 * n / g.count).toFixed(2) + '%'
  const ms = (v: number) => Number(v.toFixed(2)) + ' ms'
  return ref.hz + ' FPS reference · ' + ref.short.toLocaleString() + ' under ' + ms(ref.earlyMs) +
    ' (' + label(ref.short) + ') · ' + ref.long.toLocaleString() + ' over ' + ms(ref.lateMs) + ' (' + label(ref.long) + ')'
}

function gapSummary(s: SessionPerf, cap?: number): string {
  return submissionGroups(s).map(g => `<p class="rh-latency" title="Accepted DXGI calls under load. These measure submission timing on the CPU.">
    <span>${g.provider} · ${g.target}× target · ${g.count.toLocaleString()} output gaps</span>
    <b>${time(g.medianMs)} median</b>${g.p95Ms != null ? '<b>' + time(g.p95Ms) + ' p95</b>' : ''}
    ${g.p99Ms != null ? '<b>' + time(g.p99Ms) + ' p99</b>' : ''}
    ${changeLine(g)}
    ${gapReference(g, cap)
      ? '<span class="rh-reference" title="Gaps below half or above one and a half times the interval at the starting cap. Counts use exact thresholds.">' + gapLine(g, cap) + '</span>'
      : `<span>${g.short.toLocaleString()} under 4 ms · ${g.long.toLocaleString()} over 16.67 ms</span>`}</p>`).join('')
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
// Only four bounded dimensions and two counts may enter the PNG.
// Never copy arbitrary text, even from an imported history row.
export function windowReading(s?: Pick<SessionPerf, 'window'>) {
  const view = s?.window
  if (!view || !Array.isArray(view.last) || view.last.length !== 4 ||
      !Array.from(view.last).every(v => Number.isSafeInteger(v) && v >= 64 && v <= 32768) ||
      typeof view.changed !== 'boolean' || !Number.isSafeInteger(view.samples) ||
      view.samples < 1 || view.samples > 1e8 || !Number.isSafeInteger(view.scaledDown) ||
      view.scaledDown < 0 || view.scaledDown > view.samples) return null
  const [w, h, cw, ch] = view.last
  return {
    output: w + '×' + h, client: cw + '×' + ch, changed: view.changed,
    scaled: view.scaledDown, samples: view.samples,
  }
}

export interface SessionPerf extends Band {
  window?: { last: number[]; samples: number; scaledDown: number; changed: boolean }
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

/** Short-session context only. A partial log cannot account for the whole run.
 * This view never contributes samples to comparisons, charts or performance images. */
export interface MonitorCoverage {
  lastSecond: number
  samples: number
  afterWarmup: number
  knownFocus: number
  focused: number
  knownGpu: number
  peakGpu: number
  window?: SessionPerf['window']
}

interface WithMonitor {
  perf?: SessionPerf
  monitorCoverage?: MonitorCoverage
  partial?: boolean
}

export function monitorNote(r: WithMonitor): string {
  const m = r.monitorCoverage
  if (r.perf || !m || r.partial) return ''
  const { lastSecond: t, samples, afterWarmup: warm, knownFocus, focused, knownGpu, peakGpu } = m
  if (![t, samples, warm, knownFocus, focused, knownGpu, peakGpu].every(
    n => Number.isSafeInteger(n) && n >= 0 && n <= 1e8,
  ) || samples < 1 || t > 7 * 86400 || (t >= 60) !== (warm > 0) ||
    warm >= samples || knownFocus > warm || focused > knownFocus ||
    knownGpu > focused || (!knownGpu && peakGpu) || peakGpu >= 85) return ''
  const reason = !warm
    ? 'The last reading was ' + (t ? t + ' s after the first' : 'in the first second') + '. Reports start after 60 s of monitoring.'
    : !knownFocus ? 'Window focus was unavailable after the first minute.'
    : !focused ? 'The game had no confirmed foreground samples after the first minute. Keep its window in focus.'
    : !knownGpu ? 'GPU usage was unavailable while the game was in focus after the first minute.'
    : 'Focused GPU load peaked at ' + peakGpu + '% after the first minute. Reports use samples at 85% or higher.'
  const v = windowReading(m)
  if (v && v.samples > samples) return reason
  return reason + (v ? ' Last focused output ' + v.output + ' in a ' + v.client +
    ' window. Downscaled in ' + v.scaled + ' of ' + v.samples + ' samples.' : '')
}

export function monitorHint(r: WithMonitor): string {
  const m = monitorNote(r)
  return m ? '<p class="rh-coverage"><strong>No frame report.</strong> ' + m + '</p>' : ''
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
    '<button type="button" class="btn sm ghost" data-jump-view="memory" data-health-jump="' + m.index + '">Find in chart</button>'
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

export function healthLine(s: SessionPerf, cap?: number): string {
  const parts = [spanText(s.busyMs) + ' under load', s.baseFps.toFixed(1) + ' base FPS', 'p95 ' + time(s.p95Ms)]
  const targetLine = capLine(s, cap)
  if (targetLine) parts.push(targetLine)
  if (s.generatingTargetMs) parts.push(spanText(s.singleMs) + ' at 1×')
  if (s.lowestMarginMib != null) parts.push(spanText(s.overMs) + ' above VRAM budget')
  for (const g of submissionGroups(s)) if (g.p95Ms != null) {
    parts.push(g.provider + ' ' + g.target + '× target · DXGI gap p95 ' + time(g.p95Ms) +
      (g.p99Ms == null ? '' : ' · p99 ' + time(g.p99Ms)))
    const d = gapChange(g)
    if (d?.p95 != null) parts.push('Gap change p95 ' + time(d.p95))
    const reference = gapLine(g, cap)
    if (reference) parts.push(reference)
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
  const diff = changes(b.gaps)
  if (diff && diff.pairs >= 10) parts.push(time(diff.mean) + ' mean gap change')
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
  const adjacent = s.bands.some(b => changes(b.gaps))
  const memory = !!memoryBudget(s)
  const lines = ['start_s,end_s,high_load_ms,one_x_with_fg_target_ms,over_local_vram_budget_ms' +
    (pacing ? ',base_frames,base_fps,reported_fps,frames_over_50_ms,longest_frame_ms' : '') +
    (timed ? ',reflex_windows,mean_window_median_ms,mean_window_p95_ms' : '') +
    (memory ? ',vram_measured_ms,lowest_headroom_s,local_used_mib,local_budget_mib,headroom_mib' : '') +
    (submissions ? ',dxgi_gaps,dxgi_under_4ms,dxgi_over_1_60s,dxgi_longest_ms' : '') +
    (adjacent ? ',dxgi_adjacent_pairs,dxgi_mean_gap_change_ms' : '')]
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
    if (adjacent) {
      const d = changes(b.gaps)
      fields.push(...(d ? [String(d.pairs), d.mean.toFixed(3)] : ['', '']))
    }
    lines.push(fields.join(','))
  })
  return lines.join('\r\n') + '\r\n'
}

type View = 'load' | 'fps' | 'frame' | 'spacing' | 'reflex' | 'memory'
interface Track {
  key: View
  label: string
  hint: string
  read(b: Band): number | null
}

function spacing(b: Band) {
  const d = changes(b.gaps)
  return d && d.pairs >= 20 ? d.mean : null
}

const tracks: readonly Track[] = [
  { key: 'load', label: 'Load', hint: 'High GPU load, single frames and time over budget', read: b => b.busyMs },
  { key: 'fps', label: 'Base FPS', hint: 'Rendered frames per second', read: b => windowFrames(b)?.base ?? null },
  { key: 'frame', label: 'Frame time', hint: 'Slowest rendered frame per window', read: b => windowFrames(b)?.longest ?? null },
  { key: 'spacing', label: 'Spacing', hint: 'Mean gap change · lower is steadier', read: spacing },
  { key: 'reflex', label: 'Reflex', hint: 'PC latency · mean of window medians', read: b => reflexTiming(b)?.median ?? null },
  { key: 'memory', label: 'VRAM', hint: 'Budget used at lowest headroom', read: b => {
    const m = localSample(b)
    return m ? 100 * m.usedMib / m.budgetMib : null
  } },
]

function valueAt(track: Track, b: Band) {
  const y = b.busyMs > 0 ? track.read(b) : null
  return y != null && Number.isFinite(y) && y >= 0 ? y : null
}

function viewControls(s: SessionPerf) {
  if (s.bands.length < 2) return ''
  const visible = tracks.filter(t => t.key === 'load' ||
    ((t.key !== 'reflex' || reflexTiming(s)) && s.bands.some(b => valueAt(t, b) != null)))
  if (visible.length < 2) return ''
  return '<div class="rh-views" role="group" aria-label="Timeline metric">' +
    visible.map(t => '<button type="button" data-health-view="' + t.key + '" aria-pressed="' +
      (t.key === 'load') + '" title="' + t.hint + '">' + t.label + '</button>').join('') + '</div>'
}

const unit = (v: View) => v === 'fps' ? ' FPS' : v === 'memory' ? '%' : ' ms'

/** Only fixed labels and measured numbers can enter an exported chart.
 * Opening an image from the original load view keeps the base FPS graph. */
export function reportTrack(s: SessionPerf, choice?: string) {
  const t = tracks.find(a => a.key === choice && a.key !== 'load' && (a.key !== 'reflex' || reflexTiming(s))) ?? tracks[1]
  const labels = { fps: 'Base FPS', load: 'Base FPS', frame: 'Slowest frame',
    spacing: 'Mean gap change', memory: 'VRAM budget used', reflex: 'Reflex PC, average of medians' }
  return {
    chart: labels[t.key], unit: unit(t.key),
    trend: s.bands.map(b => {
      const v = valueAt(t, b)
      return v == null || v > (t.key === 'memory' ? 1e5 : 1000) ? null : v
    }),
  }
}

function drawTimeline(s: SessionPerf, current: number, track: Track) {
  const metric = track.key
  const load = metric === 'load'
  const values = s.bands.map(b => valueAt(track, b))
  const peak = Math.max(0, ...values.map(n => n ?? 0))
  const top = metric === 'memory' ? Math.max(100, peak) : peak
  const bars = s.bands.map((b, i) => {
    const head = '<span data-health-jump="' + i + '"' + (i === current ? ' class="picked"' : '')
    if (!load) {
      const y = values[i]
      if (y == null) return head + ' data-empty="true"></span>'
      const percent = top > 0 ? y / top * 100 : 0
      const risk = metric === 'memory' && y > 100 ? ' class="rh-hot"' : ''
      return head + '><i' + risk + ' style="height:' + percent.toFixed(2) + '%"></i></span>'
    }
    const scale = 100 / Math.max(s.binWidth * 1000, b.busyMs)
    return head + '><i style="height:' + (b.busyMs * scale).toFixed(2) + '%"></i><b style="height:' +
      (b.singleMs * scale).toFixed(2) + '%"></b><em style="height:' + (b.overMs * scale / 4).toFixed(2) + '%"></em></span>'
  }).join('')
  const caption = load ? '<div class="rh-legend"><span>High load</span>' +
    (s.generatingTargetMs ? '<span class="rh-single">' + spanText(s.singleMs) + ' at 1× with generation requested</span>' : '') +
    (s.lowestMarginMib != null ? '<span class="rh-over">' + spanText(s.overMs) + ' above VRAM budget</span>' : '') + '</div>'
    : '<div class="rh-scale"><span>' + track.hint + '</span>' +
      (values.includes(null) ? '<span>Striped · no sample</span>' : '') +
      '<strong>Peak ' + peak.toFixed(1) + unit(metric) + '</strong></div>'
  return '<div data-health-metric="' + metric + '">' + caption +
    '<div class="rh-bars" aria-hidden="true">' + bars + '</div></div>'
}

function windowLabel(s: SessionPerf, i: number, key: string | undefined) {
  const detail = bandText(s, i)
  const track = tracks.find(t => t.key === key)
  const b = s.bands[i]
  if (!b || !track || track.key === 'load') return detail
  const v = valueAt(track, b)
  const start = s.startOffset + i * s.binWidth
  const when = clock(start) + '–' + clock(start + s.binWidth) + ' · '
  if (v == null) return when + track.label + ' · No sample'
  const value = v.toFixed(1) + unit(track.key)
  const frames = windowFrames(b)
  const fps = frames && track.key !== 'fps' ? ' · ' + frames.base.toFixed(1) + ' base FPS' : ''
  if (track.key === 'spacing' && measured(b.gaps)) {
    return when + value + ' mean gap change · ' + b.gaps.pairs?.toLocaleString() + ' pairs · ' +
      time(b.gaps.peakUs / 1000) + ' longest gap' + fps
  }
  if (track.key === 'memory') {
    const m = localSample(b)
    if (m) return when + value + ' used · ' + room(m.margin) + ' at ' + clock(m.second) +
      ' · ' + spanText(b.overMs) + ' over budget' + fps
  }
  if (track.key === 'reflex') {
    const t = reflexTiming(b)
    if (t) return when + value + ' average median · ' + time(t.p95) + ' mean p95 · ' + t.windows +
      (t.windows === 1 ? ' sample window' : ' sample windows') + fps
  }
  if (frames && track.key === 'fps') {
    return when + frames.base.toFixed(1) + ' base FPS' + (s.generatingTargetMs ? ' · ' + frames.output.toFixed(1) +
      ' reported FPS' : '') + ' · ' + frames.frames + ' frames · ' + frames.longest.toFixed(1) + ' ms longest'
  }
  return when + value + ' slowest frame' + (frames ? ' · ' + frames.over50 + ' over 50 ms' : '') + fps
}

export function changeTimeline(button: HTMLElement, key: string, lookup: (id: number) => SessionPerf | undefined) {
  const host = button.closest<HTMLElement>('[data-summary]')
  const range = host?.querySelector<HTMLInputElement>('[data-health-range]')
  const slot = host?.querySelector<HTMLElement>('[data-health-metric]')
  const tabs = host?.querySelectorAll<HTMLButtonElement>('button[data-health-view]')
  const track = tracks.find(t => t.key === key)
  if (!host || !range || !slot || !tabs?.length || !track || !Array.from(tabs).some(t => t.dataset.healthView === key)) return
  const s = currentHealth(host, lookup)
  if (!s) return
  for (const t of tabs) t.setAttribute('aria-pressed', String(t.dataset.healthView === key))
  slot.outerHTML = drawTimeline(s, range.valueAsNumber, track)
  scrubHealth(range, lookup)
}

const summaries = new WeakMap<HTMLElement, SessionPerf>()
// Index points into the typed sessions supplied to the same render. No JSON in HTML.
export function runHealth(s: SessionPerf | undefined, id: number, cap?: number): string {
  if (!s?.bands?.length || s.bands.length > 96 || !s.binWidth || !s.busyMs) return ''
  const size = windowReading(s)
  const reference = capLine(s, cap)
  const current = notableBand(s)
  const stat = (label: string, value: string) => '<div><strong>' + value + '</strong><span>' + label + '</span></div>'
  const problem = s.singleMs >= 5000
  const detail = problem
    ? 'Output stayed at 1× for up to ' + spanText(s.longestSingleMs) + ' at a time.' +
      (s.singleOverMs ? ' Of all 1× time, ' + spanText(s.singleOverMs) + ' overlapped VRAM pressure.' : '')
    : ''
  const fg = s.generatingTargetMs > 0
  const initial = bandText(s, current)
  const jump = (label: string, value: (b: Band) => number, view: View = 'load') => {
    const values = s.bands.map(value)
    const peak = Math.max(...values)
    return peak > 0 ? '<button type="button" class="btn sm ghost" data-jump-view="' + view + '" data-health-jump="' + values.indexOf(peak) +
      '">' + label + '</button>' : ''
  }
  const links = s.bands.length > 1 ? jump('Slowest frame', b => windowFrames(b)?.longest ?? 0, 'frame') +
    jump('Longest output gap', b => measured(b.gaps) ? b.gaps.peakUs : 0) +
    jump('Most uneven spacing', b => spacing(b) ?? 0, 'spacing') +
    jump('Most time at 1×', b => b.singleMs) + jump('Most time over budget', b => b.overMs) : ''
  const rt = reflexTiming(s)
  const reflex = rt ? '<p class="rh-latency"><span>Reflex · sim to GPU</span><b>' + time(rt.median) +
    ' median</b><b>' + time(rt.p95) + ' p95</b><span>Mean across ' + rt.windows +
    (rt.windows === 1 ? ' sample window' : ' sample windows') + '</span></p>' : ''
  return '<section class="run-health" data-summary="' + id + '" data-start-cap="' + (cap && launchCaps.includes(cap) ? cap : 0) + '" aria-label="Performance under load">' +
    '<header><h3>Under load <small>' + spanText(s.busyMs) + '</small></h3>' +
    '<span class="run-png-tools"><button type="button" class="btn sm ghost" data-action="health-image" title="Preview a report without log names or paths">Image</button>' +
    '<button type="button" class="btn sm ghost" data-action="health-export" title="Save a table of time windows, without log text or file paths">Export CSV</button></span></header>' +
    '<div class="rh-stats">' + stat('Base FPS', s.baseFps.toFixed(1)) + (fg ? stat('Reported FPS', s.reportedFps.toFixed(1)) : '') +
    stat('Frame time p95', time(s.p95Ms)) + stat('Frame time p99', time(s.p99Ms)) + '</div>' +
    (reference ? '<p class="rh-reference">' + reference + '</p>' : '') + gapSummary(s, cap) + reflex + memoryGauge(s) +
    viewControls(s) + '<div class="rh-plot">' + drawTimeline(s, current, tracks[0]) +
    '<input type="range" aria-label="Inspect timeline from the first valid monitor sample" aria-valuetext="' + initial +
    '" min="0" max="' + (s.bands.length - 1) + '" step="1" value="' + current + '" data-health-range></div>' +
    '<output>' + initial + '</output>' +
    (links ? '<div class="rh-jumps">Jump to' + links + '</div>' : '') +
    (detail ? '<p class="rh-finding">' + detail + '</p>' : '') +
    (size ? '<p class="rh-method">' + (size.changed ? 'Last output ' : 'Output ') + size.output + ' in a ' +
      size.client + ' window. ' + (size.scaled
      ? 'Scaled down in ' + size.scaled + ' of ' + size.samples + ' readings. Check the window and remote desktop size before comparing runs.'
      : 'No downscaling observed in the paired readings.') + '</p>' : '') +
    '<details class="rh-explain"><summary>How to read these numbers</summary>' +
    '<p class="rh-method">In focus at 85% GPU or higher, after the first minute. Menus can count. Times start at the first valid monitor sample. ' +
    'Frame times use base frames. Reported FPS includes provider estimates.' +
    (rt ? ' Reflex runs from simulation start to the end of GPU rendering. Input devices and display delay are excluded.' : '') +
    (submissionGroups(s).length ? ' Output gaps measure time between accepted DXGI calls. Spacing compares neighbouring gaps in the same batch. Screen timing can differ.' : '') +
    '</p></details></section>'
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
  const label = windowLabel(s, Number(t.value), host.querySelector<HTMLElement>('[data-health-metric]')?.dataset.healthMetric)
  host.querySelector('.rh-bars .picked')?.classList.remove('picked')
  host.querySelector('.rh-bars')?.children.item(t.valueAsNumber)?.classList.add('picked')
  t.setAttribute('aria-valuetext', label)
  out.textContent = label
}
