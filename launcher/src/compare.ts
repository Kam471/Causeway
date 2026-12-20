import { memoryFacts } from './memory-trail.ts'
import type { SessionRecap } from './recap.ts'
import { formatDuration, formatWhen, singleShare } from './recap.ts'
import { capReference, gapChange, gapReference, reflexTiming, requestedMode, slowShare, spanText, submissionGroups } from './run-health.ts'

type Value = number | null
export type Pair = { baseline: string; candidate: string }
type Metric = { primary?: boolean; label: string; a: Value; b: Value; digits: number }
const valid = (v: Value) => v != null && Number.isFinite(v) && v >= 0 ? v : null

export function sessionId(r: SessionRecap): string {
  return JSON.stringify([r.sourceName.trim().toLowerCase(), r.started, r.ended])
}

/** A log can rotate as a new session starts. Preserve the picks by identity, never by row number. */
export function comparisonRuns(sessions: SessionRecap[], live: boolean) {
  const seen = new Set<string>()
  return sessions.filter(r => {
    if (!r.exists || r.partial || !r.started || (live && r.sourceName.trim().toLowerCase() === 'play.log')) return false
    const key = sessionId(r)
    if (seen.has(key)) return false
    seen.add(key)
    return valid(r.fpsMedian) !== null || valid(r.fpsLow) !== null
  })
}

export function resolvePair(runs: SessionRecap[], picked?: Pair) {
  if (runs.length < 2) return null
  // A quick failed boot should not displace the last useful run. Manual choices always win.
  const preferred = runs.filter(r => r.cleanEnd && r.seconds >= 60)
  const b = runs.find(r => sessionId(r) === picked?.candidate) ?? preferred[0] ?? runs[0]
  const a = runs.find(r => r !== b && sessionId(r) === picked?.baseline)
    ?? preferred.find(r => r !== b) ?? runs.find(r => r !== b)!
  return { a, b }
}

export function comparison(a: SessionRecap, b: SessionRecap) {
  const rate = (r: SessionRecap) => r.seconds > 0 ? valid(r.hitches * 60 / r.seconds) : null
  const metrics: Metric[] = [
    { primary: true, label: 'Median FPS', a: valid(a.fpsMedian), b: valid(b.fpsMedian), digits: 1 },
    { primary: !a.perf || !b.perf, label: '10th percentile FPS', a: valid(a.fpsLow), b: valid(b.fpsLow), digits: 1 },
    { primary: !a.perf || !b.perf, label: 'Hitches / min', a: rate(a), b: rate(b), digits: 2 },
  ]
  if (a.longestHitchMs != null || b.longestHitchMs != null) {
    metrics.push({ label: 'Longest hitch (ms)', a: valid(a.longestHitchMs ?? null), b: valid(b.longestHitchMs ?? null), digits: 0 })
  }
  const oneA = singleShare(a), oneB = singleShare(b)
  if (a.perf || b.perf) {
    const share = (r: SessionRecap) => r.perf?.generatingTargetMs ? 100 * r.perf.singleMs / r.perf.generatingTargetMs : null
    if (slowShare(a.perf) !== null || slowShare(b.perf) !== null) {
      metrics.push({ label: 'Loaded frames over 50 ms (%)', a: slowShare(a.perf), b: slowShare(b.perf), digits: 2 })
    }
    metrics.push(
      { primary: true, label: 'Base FPS under load', a: valid(a.perf?.baseFps ?? null), b: valid(b.perf?.baseFps ?? null), digits: 1 },
      { primary: true, label: 'Output FPS under load', a: valid(a.perf?.reportedFps ?? null), b: valid(b.perf?.reportedFps ?? null), digits: 1 },
      { primary: true, label: 'Loaded p95 (ms)', a: valid(a.perf?.p95Ms ?? null), b: valid(b.perf?.p95Ms ?? null), digits: 1 },
      { label: 'Loaded p99 (ms)', a: valid(a.perf?.p99Ms ?? null), b: valid(b.perf?.p99Ms ?? null), digits: 1 },
      { primary: !!(a.perf?.singleMs || b.perf?.singleMs), label: 'Loaded time at 1× (%)', a: valid(share(a)), b: valid(share(b)), digits: 1 },
    )
  }
  if (oneA !== null || oneB !== null) {
    metrics.push({ label: 'Streamline 1× samples (%)', a: oneA, b: oneB, digits: 2 })
  }
  const fields = [
    ['Resolution', a.resolution, b.resolution],
    ['Upscaler', a.upscaler, b.upscaler],
    ['Render scale', a.upscalerScale, b.upscalerScale],
    ['Ray tracing', a.rayTracing, b.rayTracing],
    ['HDR', a.hdr, b.hdr],
    ['Last frames per present', a.fgPresentedEachLast?.toString(), b.fgPresentedEachLast?.toString()],
  ]
  const modeA = requestedMode(a.perf), modeB = requestedMode(b.perf)
  const configured = [
    ['Starting cap', cap(a), cap(b)],
    ['Generation target', modeA, modeB],
  ]
  const changed = [...fields, ...configured].filter(([, x, y]) => x && y && x !== y)
  const modesDiffer = Boolean(modeA && modeB && modeA !== modeB)
  const alerts: string[] = []
  if (changed.some(([key]) => key !== 'Last frames per present' && key !== 'Generation target')) alerts.push('Different starting settings')
  if (modesDiffer) alerts.push('Different generation targets')
  if (a.perf && b.perf) {
    const span = [a.perf.busyMs, b.perf.busyMs]
    if (Math.min(...span) < 60000) alerts.push('Less than a minute under load')
    if (Math.max(...span) > 1.25 * Math.min(...span) && Math.abs(span[0] - span[1]) >= 5000) alerts.push('Uneven time under load')
  } else if (a.perf || b.perf) {
    alerts.push('Only one run measured under load')
  }
  if (!a.cleanEnd || !b.cleanEnd) alerts.push('Incomplete session')
  if (a.fgBackgroundReports || b.fgBackgroundReports) alerts.push('Background samples')
  const notes: string[] = []
  const startA = capReference(a.perf, a.frameCap)
  const startB = capReference(b.perf, b.frameCap)
  if (startA || startB) {
    metrics.push(
      { label: 'Starting frame budget (ms)', a: startA?.budget ?? null, b: startB?.budget ?? null, digits: 2 },
      { label: 'Render p95 above budget (ms)', a: startA?.p95Over ?? null, b: startB?.p95Over ?? null, digits: 1 },
    )
    notes.push('Frame budgets use the starting cap. In-game changes can differ.')
  }
  const memA = memoryFacts(a.memoryTrail), memB = memoryFacts(b.memoryTrail)
  if (memA || memB) {
    metrics.push(
      { label: 'Periodic VRAM reports', a: memA?.reports ?? null, b: memB?.reports ?? null, digits: 0 },
      { label: 'Least room in reports (MiB)', a: memA?.margin ?? null, b: memB?.margin ?? null, digits: 0 },
      { label: 'First to last VRAM change (MiB)', a: memA?.change ?? null, b: memB?.change ?? null, digits: 0 },
    )
    notes.push('Periodic memory reports include loading and background time. Negative room means usage exceeded the Windows budget.')
  }
  const first = submissionGroups(a.perf), second = submissionGroups(b.perf)
  if (first.length || second.length) {
    const keys = new Set([...first, ...second].map(g => g.provider + ' ' + g.target + '×'))
    for (const key of keys) {
      const x = first.find(g => g.provider + ' ' + g.target + '×' === key)
      const y = second.find(g => g.provider + ' ' + g.target + '×' === key)
      if (x?.p95Ms == null && y?.p95Ms == null) continue
      metrics.push({ primary: true, label: key + ' gap p95 (ms)', a: x?.p95Ms ?? null, b: y?.p95Ms ?? null, digits: 1 })
      if (x?.p99Ms != null || y?.p99Ms != null) {
        metrics.push({ label: key + ' gap p99 (ms)', a: x?.p99Ms ?? null, b: y?.p99Ms ?? null, digits: 1 })
      }
      const dx = gapChange(x), dy = gapChange(y)
      if (dx || dy) {
        metrics.push({ label: key + ' gap change median (ms)', a: dx?.median ?? null, b: dy?.median ?? null, digits: 1 })
        if (dx?.p95 != null || dy?.p95 != null) {
          metrics.push({ label: key + ' gap change p95 (ms)', a: dx?.p95 ?? null, b: dy?.p95 ?? null, digits: 1 })
        }
      }
      const u = x && gapReference(x, a.frameCap), v = y && gapReference(y, b.frameCap)
      if (x && y && u && v && u.hz === v.hz) {
        const mark = key + ' at ' + u.hz + ' FPS'
        metrics.push(
          { label: mark + ' gaps below ½ interval (%)', a: 100 * u.short / x.count, b: 100 * v.short / y.count, digits: 2 },
          { label: mark + ' gaps above 1½ intervals (%)', a: 100 * u.long / x.count, b: 100 * v.long / y.count, digits: 2 },
        )
      }
      if (x && y && x.count >= 100 && y.count >= 100) {
        metrics.push({ label: key + ' under 4 ms (%)', a: 100 * x.short / x.count, b: 100 * y.short / y.count, digits: 1 },
          { label: key + ' over 16.67 ms (%)', a: 100 * x.long / x.count, b: 100 * y.long / y.count, digits: 1 })
      }
    }
    if ([...first, ...second].some(g => gapChange(g))) {
      notes.push('Gap change measures how much consecutive intervals differ within each batch. Smaller is steadier.')
    }
    notes.push('Output gaps measure CPU time between accepted DXGI calls for each generation target. Streamline handles its own intermediate frames. Display timing is unavailable.')
  }
  const rtA = reflexTiming(a.perf), rtB = reflexTiming(b.perf)
  if (rtA || rtB) {
    metrics.push(
      { primary: true, label: 'Reflex median (ms)', a: rtA?.median ?? null, b: rtB?.median ?? null, digits: 1 },
      { label: 'Reflex p95 (ms)', a: rtA?.p95 ?? null, b: rtB?.p95 ?? null, digits: 1 },
    )
    notes.push('Reflex covers simulation start to GPU completion. Values average ' +
      (rtA?.windows ?? 0) + ' and ' + (rtB?.windows ?? 0) + ' driver windows under load. Device and display delay are excluded.')
  }
  if (a.perf || b.perf) {
    notes.push('Loaded figures use focused samples at 85% GPU or higher after one minute. 1× share counts only time with generation requested.')
    if (Math.min(a.perf?.busyMs ?? 0, b.perf?.busyMs ?? 0) < 60000) notes.push('Limited high-load coverage. Repeat the same route before drawing conclusions.')
  }
  if (a.fgBackgroundReports || b.fgBackgroundReports) notes.push('The game was in the background at some Streamline checks.')
  if (!a.cleanEnd || !b.cleanEnd) notes.push('One or both runs ended unexpectedly.')
  if (Math.min(a.seconds, b.seconds) < 60) notes.push('At least one run is shorter than a minute.')
  if (fields.some(([, x, y]) => !x || !y)) notes.push('Some graphics settings were not logged.')
  return { metrics, changed, notes, alerts }
}

const cap = (r: SessionRecap) => [30, 40, 60].includes(r.frameCap ?? 0) ? r.frameCap + ' FPS' : ''

// Keep timestamps, paths, local labels and arbitrary log values out of the export.
export function comparisonCsv(a: SessionRecap, b: SessionRecap): string {
  const { metrics, alerts } = comparison(a, b)
  const rows = [
    ['Metric', 'Baseline', 'Comparison', 'Change'],
    ['Starting cap', cap(a), cap(b), ''],
    ['Generation target', requestedMode(a.perf), requestedMode(b.perf), ''],
    ['Loaded seconds', ...[a, b].map(r => r.perf ? String(r.perf.busyMs / 1000) : ''), ''],
    ...metrics.map(m => [
      m.label, m.a?.toFixed(m.digits) ?? '', m.b?.toFixed(m.digits) ?? '',
      m.a == null || m.b == null ? '' : (m.b - m.a).toFixed(m.digits),
    ]),
    ...alerts.map(v => ['Check', v, '', '']),
  ]
  return rows.map(row => row.join(',')).join('\r\n') + '\r\n'
}

export function deltaText(m: Metric): string {
  if (m.a === null || m.b === null) return '—'
  const diff = Number((m.b - m.a).toFixed(m.digits))
  return (diff > 0 ? '+' : '') + diff.toFixed(m.digits)
}

const number = (n: Value, digits: number) => n === null ? '—' : n.toFixed(digits)
const label = (r: SessionRecap) => formatWhen(r.started) + ' · ' + (r.seconds > 0 ? formatDuration(r.seconds) : 'Unknown duration')

/** Shared vertical scale, independent sample progress. No path or log text in SVG markup. */
function traceHtml(a: SessionRecap, b: SessionRecap): string {
  const traces = [a.fpsTrace, b.fpsTrace]
  if (!traces.every(row => row && row.length >= 2 && row.length <= 90 && row.every(n => valid(n) !== null))) return ''
  const top = Math.max(10, Math.ceil(Math.max(...traces[0]!, ...traces[1]!) / 10) * 10)
  const line = (row: number[], name: string) => {
    const points = row.map((n, i) => (i * 600 / (row.length - 1)).toFixed(2) + ',' + (96 - 92 * n / top).toFixed(2))
    return `<polyline class="run-${name}" points="${points.join(' ')}" vector-effect="non-scaling-stroke"/>`
  }
  return `<figure class="run-trace">
    <figcaption><strong>Base FPS</strong><span>Baseline</span><span>Comparison</span></figcaption>
    <div><span>${top}</span><span>0</span>
      <svg viewBox="0 0 600 100" preserveAspectRatio="none" role="img" aria-label="Average base FPS by sample group, from the first to last reading in each run. Scale 0 to ${top}.">
        <path d="M0 4H600M0 50H600M0 96H600" vector-effect="non-scaling-stroke"/>
        ${line(traces[0]!, 'baseline')}
        ${line(traces[1]!, 'candidate')}
      </svg>
    </div>
    <footer><span>First</span><span>Sample order · grouped averages</span><span>Last</span></footer>
  </figure>`
}

function runDetail(r: SessionRecap): string {
  const parts: string[] = []
  if (r.perf?.busyMs && Number.isFinite(r.perf.busyMs)) parts.push(spanText(r.perf.busyMs) + ' loaded')
  if (cap(r)) parts.push(cap(r) + ' cap')
  const mode = requestedMode(r.perf)
  if (mode) parts.push(mode)
  if (r.fpsSamples && Number.isSafeInteger(r.fpsSamples)) parts.push(`${r.fpsSamples} samples`)
  if (Number.isSafeInteger(r.hitches)) parts.push(`${r.hitches} hitches`)
  if (r.longestHitchMs != null && Number.isSafeInteger(r.severeHitches)) parts.push(`${r.severeHitches} ≥250 ms`)
  return parts.join(' · ')
}

export function comparisonHtml(sessions: SessionRecap[], live: boolean, picked: Pair | undefined, esc: (v: unknown) => string,
  localName: (r: SessionRecap) => string = () => '', all = false): string {
  const runs = comparisonRuns(sessions, live)
  const pair = resolvePair(runs, picked)
  if (!pair) return '<p class="cw-ro">Run comparison needs two logs with FPS samples. The active run is excluded.</p>'
  const { a, b } = pair
  const { metrics, changed, notes, alerts } = comparison(a, b)
  const picker = (side: keyof Pair, title: string, selected: SessionRecap, other: SessionRecap) =>
    `<label><span>${title}</span><select class="input" id="compare-${side}" data-compare="${side}">
      ${runs.map((r, i) => `<option value="${esc(sessionId(r))}"${selected === r ? ' selected' : ''}${other === r ? ' disabled' : ''}>${i + 1}. ${esc([localName(r), label(r)].filter(Boolean).join(' · '))}</option>`).join('')}
    </select><small>${esc(runDetail(selected))}</small></label>`
  const meter = (v: Value, max: number, digits: number) =>
    `<td><span>${number(v, digits)}</span><div aria-hidden="true"><i style="width:${max && v !== null ? 100 * v / max : 0}%"></i></div></td>`
  const highlights = metrics.filter(m => m.primary)
  const extra = metrics.filter(m => !m.primary)
  const expanded = all || extra.length < 3
  const row = (m: Metric) => {
    const max = Math.max(m.a ?? 0, m.b ?? 0)
    return `<tr><th scope="row">${m.label}</th>${meter(m.a, max, m.digits)}${meter(m.b, max, m.digits)}<td>${deltaText(m)}</td></tr>`
  }
  const disclosure = extra.length < 3 ? '' : `<button class="btn sm ghost" type="button" data-action="compare-details" aria-controls="compare-extra" aria-expanded="${expanded}" data-count="${extra.length}">${expanded ? 'Show highlights' : 'Show ' + extra.length + ' more metrics'}</button>`
  return `<div class="run-pickers">
    ${picker('baseline', 'Baseline', a, b)}
    <button class="btn sm" type="button" data-action="swap-runs" aria-label="Swap sessions" title="Swap sessions">⇄</button>
    ${picker('candidate', 'Comparison', b, a)}
  </div>
  <div class="run-match">
    <div>${alerts.length ? `<strong>Check before comparing</strong><span>${alerts.join(' · ')}</span>` :
      '<strong>Compare the same route</strong><span>Settings alone cannot confirm a match.</span>'}</div>
    <span class="run-png-tools">
      ${a.perf && b.perf ? '<button type="button" class="btn sm ghost" data-action="compare-image" title="Preview a comparison without run names or paths">Image</button>' : ''}
      <button type="button" class="btn sm ghost" data-action="compare-export">Export comparison</button>
    </span>
  </div>
  ${changed.length ? `<ul class="run-differences">${changed.map(([key, x, y]) => `<li><strong>${esc(key)}</strong> ${esc(x)} → ${esc(y)}</li>`).join('')}</ul>` : ''}
  ${traceHtml(a, b)}
  <table class="run-metrics">
    <thead><tr><th scope="col">Metric</th><th scope="col">Baseline</th><th scope="col">Comparison</th><th scope="col">Change</th></tr></thead>
    <tbody>${highlights.map(row).join('')}</tbody>
    <tbody id="compare-extra"${expanded ? '' : ' hidden'}>${extra.map(row).join('')}</tbody>
  </table>
  <div class="run-footer">
    ${disclosure}
    <details>
      <summary>How to read this</summary>
      <p class="cw-ro run-caution">${notes.join(' ')} Output FPS includes generated frames. Base FPS and the traces count rendered frames. Compare the same route with a warm shader cache. Two runs alone cannot establish a cause.</p>
    </details>
  </div>`
}
