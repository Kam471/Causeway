// Recent-sessions history helpers: pure rows/sparkline/copy over synthetic recaps (no real log data).
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { changeMark, isLiveLog, markId, markLabel, readMarks, restoreHidden, sessionView } from '../src/session-tools.ts'
import { historyCanCopy, historyCollapsedFrom, historyCardState, historyCopyText, historyDetailLines, historyOutcome, historyRow, sparkline, visibleHistory, HISTORY_ROWS_SHOWN } from '../src/history.ts'
import type { SessionRecap } from '../src/recap.ts'

function base(over: Partial<SessionRecap> = {}): SessionRecap {
  return {
    sourceName: 'play.log', exists: true, started: '2026-01-02T10:00:00', ended: '2026-01-02T10:10:00',
    seconds: 600, outcome: 'clean', cleanEnd: true, errors: 0, warns: 0, firstError: '', lines: 100,
    resolution: '1920x1080', upscaler: 'dlss-rr', upscalerScale: '0.5', hdr: 'HDR10', rayTracing: 'reduced',
    fpsMedian: 50, fpsLow: 30, fgPresentedEachLast: 2, fgPresentedEachMax: 3, fgResult39Lines: 0,
    fgResult39Episodes: 0, fgPausedLines: 0, frameWarpWarped: 0, warpOrbit: null, warpStickPitch: null,
    warpEdgePad: null, distortionField: 'not_seen', distortionLines: 0, rrFallbacks: 0, hitches: 0,
    ...over,
  }
}

test('a row says when, how long, outcome, base fps, FG, result-39, RR fallbacks and hitches', () => {
  const row = historyRow(base({ fgResult39Episodes: 2, rrFallbacks: 1, hitches: 4 }))
  const ld = new Date('2026-01-02T10:00:00Z')
  const lm = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'][ld.getMonth()]
  const lw = `${ld.getDate()} ${lm} ${String(ld.getHours()).padStart(2, '0')}:${String(ld.getMinutes()).padStart(2, '0')}`
  assert.equal(row.when, lw)
  assert.equal(row.duration, '10 min')
  assert.equal(row.outcomeLabel, 'Clean')
  assert.equal(row.outcomeTone, 'ok')
  assert.equal(row.fpsText, '50 fps base')
  assert.equal(row.fgText, 'FG 2/present')
  assert.equal(row.result39, 2)
  assert.equal(row.rrFallbacks, 1)
  assert.equal(row.hitches, 4)
  assert.equal(historyRow(base({ outcome: 'error', fpsMedian: null, fgPresentedEachLast: null })).outcomeTone, 'bad')
  assert.equal(historyRow(base({ fpsMedian: null })).fpsText, 'no base fps logged')
})

test('local run labels survive rotation, hide and restore without changing the copied report', () => {
  const r = base()
  const archived = { ...r, sourceName: 'archived.log' }
  const next = base({ started: '2026-01-02T10:00:01' })
  const marks = changeMark([], r, { label: '  30  × 4  ' })
  assert.equal(sessionView([archived], marks, false).label(archived), '30 × 4')
  assert.equal(sessionView([next], marks, false).label(next), '')
  assert.equal(historyCopyText([r]).includes('30 × 4'), false)
  const saved = readMarks(JSON.stringify(changeMark(marks, archived, { hidden: true })))
  const { visible, hidden } = sessionView([archived, next], saved, false)
  assert.deepEqual(visible, [next])
  assert.equal(hidden, 1)
  assert.deepEqual(restoreHidden(saved), marks)
  assert.equal(isLiveLog(r, true), true)
  assert.deepEqual(sessionView([r], saved, true).visible, [r])
  assert.equal(sessionView([r], saved, true).label(r), '')
  assert.deepEqual(changeMark(marks, r, { label: '' }), [])
  assert.deepEqual(restoreHidden(changeMark([], next, { hidden: true })), [])
})

test('local run labels are bounded and invalid preferences do not hide sessions', () => {
  for (const raw of [null, '', '{}', '[null]', 'invalid', '[{"id":5,"hidden":true}]']) assert.deepEqual(readMarks(raw), [])
  assert.equal(markId(base({ ended: '' })), '')
  assert.equal(markLabel('a\u202eb\n  c'), 'a b c')
  assert.equal(Array.from(markLabel('😺'.repeat(100))).length, 48)
  assert.deepEqual(changeMark([], base({ started: '' }), { hidden: true }), [])
  const saved = Array.from({ length: 110 }, (_, i) => ({ id: String(i), hidden: true }))
  assert.equal(readMarks(JSON.stringify(saved)).length, 96)
})

test('visibleHistory caps rows at the newest few', () => {
  const many = Array.from({ length: 12 }, (_, i) => base({ started: `2026-01-${String(i + 1).padStart(2, '0')}T10:00:00` }))
  assert.equal(visibleHistory(many).length, HISTORY_ROWS_SHOWN)
  assert.equal(visibleHistory(many)[0].started, many[0].started)
  assert.deepEqual(visibleHistory([], 8), [])
})

test('sparkline plots oldest first and scales to the box', () => {
  // backend order is newest first: 60 then 30 -> plotted 30 (low, bottom) then 60 (top)
  const s = sparkline([base({ fpsMedian: 60 }), base({ fpsMedian: 30 })])
  assert.ok(s)
  assert.deepEqual(s.values, [30, 60])
  assert.equal(s.points, '3.0,25.0 117.0,3.0')
  assert.equal(s.min, 30)
  assert.equal(s.max, 60)
})

test('sparkline needs two logged medians and handles a flat series', () => {
  assert.equal(sparkline([]), null)
  assert.equal(sparkline([base()]), null)
  assert.equal(sparkline([base(), base({ fpsMedian: null })]), null)
  const flat = sparkline([base({ fpsMedian: 50 }), base({ fpsMedian: 50 }), base({ fpsMedian: 50 })])
  assert.ok(flat)
  assert.equal(flat.points, '3.0,14.0 60.0,14.0 117.0,14.0')
})

test('detail lines carry settings, FG mode, result-39, warp tuning/field, RR and hitches — and no free error text', () => {
  const r = base({
    outcome: 'error', cleanEnd: false, errors: 2, warns: 3, fgResult39Lines: 4, fgResult39Episodes: 2, fgPausedLines: 1,
    frameWarpWarped: 120, warpOrbit: 0.25, warpStickPitch: 0.5, warpEdgePad: 8, distortionField: 'unavailable',
    rrFallbacks: 2, hitches: 5, firstError: 'failed at C:\\Users\\someone\\play\\x.dll',
  })
  const text = historyDetailLines(r).join('\n')
  assert.match(text, /1920x1080/)
  assert.match(text, /Base fps: median 50, low 30/)
  assert.match(text, /2 presented each \(last; max 3\)/)
  assert.match(text, /Result-39 pauses: 2 episode/)
  assert.match(text, /Frame Warp: 120 warped/)
  assert.match(text, /Camera tuning: orbit 0\.25/)
  assert.match(text, /Distortion field: unavailable/)
  assert.match(text, /Ray Reconstruction fell back/)
  assert.match(text, /Hitches: 5/)
  assert.match(text, /Errors: 2/)
  // history never shows free-form log text, even if a caller hands it over
  assert.ok(!text.includes('someone'))
  assert.ok(!text.includes('x.dll'))
})

test('copy text is newest first and redacts paths, secrets, friend codes and invites', () => {
  const secretName = 'BuddyName'
  const sessions = [
    base({ sourceName: 'play.log', firstError: 'at C:\\Users\\someone\\x.dll ' + secretName }),
    base({ sourceName: 'play-20260101-090000.log', started: '2026-01-01T09:00:00', outcome: 'interrupted' }),
  ]
  const text = historyCopyText(sessions, [secretName, 'ABCD-EFGH', 'sixm-invite-code-123'])
  assert.ok(text.startsWith('Recent sessions (newest first)'))
  assert.ok(text.indexOf('2 Jan') < text.indexOf('1 Jan'))
  assert.ok(!text.includes('someone'))
  assert.ok(!text.includes(secretName))
  assert.ok(!text.includes('ABCD-EFGH'))
  // the invite-shaped token from the secrets must not survive either (redact patterns + secrets list)
  assert.ok(!text.toLowerCase().includes('invite-code'))
  assert.match(text, /play-20260101-090000\.log/)
  const pathy = historyCopyText([base({ sourceName: 'C:\\Users\\someone\\play.log' })], [])
  assert.ok(!pathy.includes('someone'))
  assert.ok(pathy.includes('<you>'))
  assert.match(historyCopyText([]), /no readable session logs/)
})

test('history card distinguishes loading from a failed load', () => {
  assert.equal(historyCardState(null, false), 'loading')
  assert.equal(historyCardState(null, true), 'failed')
  assert.equal(historyCardState({ sessions: [], scanned: 0, skipped: 0 }, false), 'ready')
  assert.equal(historyCardState({ sessions: [], scanned: 0, skipped: 0 }, true), 'ready')
})

test('the running session reads as in progress, not interrupted', () => {
  const live = base({ outcome: 'interrupted', cleanEnd: false })
  assert.deepEqual(historyOutcome(live, true), { label: 'This session so far', tone: 'warn' })
  // even an errored-so-far live log is the session in progress, like the recap card
  assert.equal(historyOutcome(base({ outcome: 'error' }), true).label, 'This session so far')
  assert.equal(historyRow(live, true).outcomeLabel, 'This session so far')
  assert.equal(historyRow(live).outcomeLabel, 'Interrupted')
  assert.match(historyDetailLines(live, true)[0], /this session so far/)
  assert.match(historyDetailLines(live)[0], /interrupted/)
  // and the copy text labels the live newest session the same way when asked
  assert.match(historyCopyText([live], [], true), /this session so far/)
})

test('copy is only enabled with sessions in hand', () => {
  assert.equal(historyCanCopy(null), false)
  assert.equal(historyCanCopy({ sessions: [], scanned: 0, skipped: 0 }), false)
  assert.equal(historyCanCopy({ sessions: [base()], scanned: 1, skipped: 0 }), true)
})

test('the sparkline window is the displayed rows, not every returned session', () => {
  const many = Array.from({ length: 12 }, (_, i) => base({ fpsMedian: 40 + i }))
  const shown = visibleHistory(many)
  const s = sparkline(shown)
  assert.ok(s)
  assert.equal(s.values.length, HISTORY_ROWS_SHOWN)
  // newest 8 shown (fps 40..47 in backend order), plotted oldest first
  assert.deepEqual(s.values, [47, 46, 45, 44, 43, 42, 41, 40])
})

test('collapse preference defaults to expanded', () => {
  assert.equal(historyCollapsedFrom('1'), true)
  assert.equal(historyCollapsedFrom('0'), false)
  assert.equal(historyCollapsedFrom(null), false)
  assert.equal(historyCollapsedFrom(undefined), false)
  assert.equal(historyCollapsedFrom('yes'), false)
})

import { comparison, comparisonCsv, comparisonHtml, comparisonRuns, deltaText, resolvePair, sessionId } from '../src/compare.ts'

test('session comparisons use log identities, exclude live and empty runs and survive rotation', () => {
  const a = base({ sourceName: 'one.log' })
  const b = base({ sourceName: 'two.log' })
  const rows = comparisonRuns([base(), base({ exists: false }), b, a, a], true)
  assert.deepEqual(rows, [b, a])
  assert.deepEqual(resolvePair(rows), { a, b })
  assert.deepEqual(resolvePair([base(), b, a], { baseline: sessionId(a), candidate: sessionId(b) }), { a, b })
  assert.equal(resolvePair([a]), null)
  assert.deepEqual(comparisonRuns([base({ fpsLow: null, fpsMedian: null })], false), [])
})

test('comparison normalizes hitches, distinguishes missing samples, and flags different settings', () => {
  const a = base({ seconds: 120, hitches: 4, fpsLow: null })
  const b = base({ seconds: 60, hitches: 2, fpsMedian: 55, rayTracing: 'full' })
  const c = comparison(a, b)
  assert.deepEqual(c.metrics.map(deltaText), ['+5.0', '—', '0.00'])
  assert.deepEqual(c.changed, [['Ray tracing', 'reduced', 'full']])
  const short = comparison(a, base({ seconds: 0, cleanEnd: false, fpsMedian: NaN }))
  assert.equal(short.metrics[2].b, null)
  assert.equal(short.metrics[0].b, null)
  assert.equal(short.notes.length, 2)
})

test('the single-frame share is a percentage of valid Streamline readings, with no inferred baseline', () => {
  const a = base({ fgSamples: 100, fgSingle: 1, fgBackgroundReports: 1 })
  const b = base({ fgSamples: 40, fgSingle: 2 })
  const c = comparison(a, b)
  assert.equal(deltaText(c.metrics.at(-1)!), '+4.00')
  assert.match(c.notes.join(' '), /background/)
  assert.equal(deltaText(comparison(base(), b).metrics.at(-1)!), '—')
  assert.equal(comparison(b, base({ fgSamples: 0, fgSingle: 0 })).metrics.at(-1)?.b, null)
})

test('the comparison UI never renders unescaped log values or paths', () => {
  const html = comparisonHtml([base(), base({ sourceName: 'run.log', resolution: '<b>oops</b>' })], false, undefined,
    v => String(v).replaceAll('<', '&lt;').replaceAll('"', '&quot;'))
  assert.ok(!html.includes('<b>oops'))
  assert.ok(html.includes('&lt;b>oops'))
})

test('a short or interrupted launch stays available without displacing two complete runs', () => {
  const newest = base({ seconds: 19, cleanEnd: false })
  const b = base({ sourceName: 'two.log' })
  const a = base({ sourceName: 'one.log' })
  const runs = comparisonRuns([newest, b, a], false)
  assert.deepEqual(resolvePair(runs), { a, b })
  assert.deepEqual(resolvePair(runs, { baseline: sessionId(a), candidate: sessionId(newest) }), { a, b: newest })
  assert.deepEqual(resolvePair([newest, b]), { a: newest, b })
})

test('traces share a scale and need at least two valid readings on both sides', () => {
  const a = base({ sourceName: 'one.log', fpsTrace: [30, 60], fpsSamples: 2, longestHitchMs: 430, severeHitches: 2 })
  const b = base({ fpsTrace: [40, 60, 50], fpsSamples: 3 })
  const render = (row: SessionRecap) => comparisonHtml([row, a], false, undefined, String)
  const html = render(b)
  assert.ok(html.includes('0.00,50.00 600.00,4.00'))
  assert.ok(html.includes('300.00,4.00'))
  assert.ok(html.includes('2 ≥250 ms'))
  assert.ok(html.includes('Longest hitch (ms)'))
  assert.equal(comparison(a, b).metrics[3].b, null)
  for (const fpsTrace of [undefined, [1], [2, NaN], [10, Infinity], [1, -1], new Array(91).fill(50)]) {
    assert.ok(!render({ ...b, fpsTrace }).includes('<svg'))
  }
})

import { bandText, healthCsv, healthLine, memoryBudget, memoryGauge, notableBand, requestedMode, runHealth, slowShare, spanText, windowFrames, type SessionPerf } from '../src/run-health.ts'

const load: SessionPerf = {
  busyMs: 92000, generatingTargetMs: 80000, singleMs: 20000, longestSingleMs: 12000,
  overMs: 22000, singleOverMs: 19000, lowestMarginMib: -140, baseFps: 27.2, reportedFps: 94.3,
  p95Ms: 44.6, p99Ms: 51.9, frames: 2501, startOffset: 60, binWidth: 80,
  bands: [{ busyMs: 62000, singleMs: 1000, overMs: 2000 }, { busyMs: 30000, singleMs: 19000, overMs: 20000 }],
}
test('local budget pairs usage with the same sample, counts known time and preserves signed margins', () => {
  const real = { ...load, bands: [
    { ...load.bands[0], memoryMs: 50000, tightest: { usedMib: 14225, budgetMib: 14100, second: 78 } },
    { ...load.bands[1], memoryMs: 30000, tightest: { usedMib: 13240, budgetMib: 13100, second: 162 } },
  ] }
  assert.equal(memoryBudget(real)?.index, 1)
  assert.equal(memoryBudget(real)?.sampled, 80000)
  assert.match(memoryGauge(real), /140 MiB over.*13,240 \/ 13,100 MiB at 02:42.*22s over budget in 1m 20s measured/)
  assert.match(memoryGauge(real, '<img src=x>'), /&lt;img src=x&gt;.*memory-history/)
  assert.match(healthCsv(real), /30000,162,13240,13100,-140\r\n$/)
  assert.match(runHealth(real, 3), /data-health-jump="1">Find in chart/)
  assert.equal(memoryGauge(load), '')
  assert.equal(memoryGauge({ ...real, lowestMarginMib: 99 }), '')
  assert.equal(memoryGauge({ ...real, bands: [{ ...real.bands[1], memoryMs: NaN }] }), '')
  const ok = { ...real, lowestMarginMib: 2048, overMs: 0, bands: [
    { ...real.bands[1], overMs: 0, memoryMs: 20000, tightest: { usedMib: 2048, budgetMib: 4096, second: 72 } },
    { busyMs: 1500, overMs: 0, memoryMs: 0, singleMs: 0 },
  ] }
  assert.match(memoryGauge(ok), /2\.00 GiB free.*width:50\.00%/)
  assert.doesNotMatch(bandText(ok, 1), /above budget/)
  assert.match(healthCsv(ok), /140,220,1500,0,,0,,,,\r\n$/)
})

test('load timeline uses measured time, marks missing windows and exports numbers alone', () => {
  assert.equal(spanText(0), '0s')
  assert.equal(spanText(3601000), '1h 1s')
  assert.equal(notableBand(load), 1)
  assert.match(bandText(load, 1), /02:20–03:40.*19s at 1×/)
  assert.match(bandText({ ...load, bands: [{ busyMs: 0, singleMs: 0, overMs: 0 }] }, 0), /No high-load samples/)
  assert.match(healthLine(load), /27\.2 base FPS.*44\.6 ms/)
  assert.match(healthCsv(load), /60,140,62000,1000,2000\r\n140,220,30000,19000,20000\r\n$/)
  assert.match(healthCsv({ ...load, lowestMarginMib: null, generatingTargetMs: 0 }), /60,140,62000,,\r\n/)
  assert.equal(runHealth(undefined, 0), '')
  assert.match(runHealth(load, 0), /19s overlapped VRAM pressure/)
  assert.doesNotMatch(runHealth({ ...load, singleMs: 0, generatingTargetMs: 0 }, 0), /1× with generation/)
})

test('jump links and CSV use measured frame spans with no false zeros on older runs', () => {
  const frames = { frames: 125, frameUs: 4000000, reportedFrames: 500, longestUs: 71234, over50: 3 }
  const band = { ...load.bands[0], ...frames, busyMs: 4000, singleMs: 0, overMs: 0 }
  const trace = { ...load, frames: 250, over50: 3, longestUs: 71234, bands: [
    band, { busyMs: 0, singleMs: 0, overMs: 0 }, { ...band, over50: 0, longestUs: 40000 },
  ] }
  assert.deepEqual(windowFrames(band), { frames: 125, base: 31.25, output: 125, over50: 3, longest: 71.234 })
  assert.equal(slowShare(trace), 1.2)
  assert.equal(slowShare(load), null)
  assert.equal(slowShare({ ...trace, over50: 0 }), 0)
  assert.equal(windowFrames({ ...band, frameUs: 0 }), null)
  assert.equal(windowFrames({ ...band, reportedFrames: Number.NaN }), null)
  assert.equal(windowFrames({ ...band, over50: 126 }), null)
  assert.equal(notableBand(trace), 0)
  assert.equal(notableBand({ ...trace, bands: [...trace.bands].reverse() }), 2)
  assert.match(bandText(trace, 0), /31\.3 base \/ 125\.0 reported FPS.*3 over 50 ms.*71\.2 ms max/)
  assert.match(healthCsv(trace), /125,31\.250,125\.000,3,71\.234\r\n140,220,0,0,0,,,,,\r\n/)
  assert.match(runHealth(trace, 1), /data-health-jump="0">Slowest frame/)
  assert.match(runHealth(load, 1), /data-health-jump="1">Most time at 1×/)
  assert.doesNotMatch(runHealth(load, 1), /Slowest frame/)
  const comparisonResult = comparison(base({ perf: trace }), base({ sourceName: 'b.log', perf: load }))
  const metric = comparisonResult.metrics.find(m => m.label.includes('over 50 ms'))
  assert.equal(metric?.a, 1.2)
  assert.equal(metric?.b, null)
})

test('Reflex windows are averaged as windows and absent readings stay absent', () => {
  const reflex = { windows: 3, medianUs: 154500, p95Us: 190500 }
  const sample = { ...load, reflex, bands: [{ ...load.bands[0], reflex }, load.bands[1]] }
  const cmp = comparison(base({ perf: sample }), base({ sourceName: 'b.log', perf: load }))
  const row = cmp.metrics.find(m => m.label === 'Reflex p95 (ms)')!
  assert.equal(row.a, 63.5)
  assert.equal(row.b, null)
  assert.equal(deltaText(row), '—')
  assert.match(bandText(sample, 0), /Reflex 51\.5 ms/)
  assert.doesNotMatch(bandText(sample, 1), /Reflex/)
  assert.match(runHealth(sample, 1), /Mean across 3 sample windows/)
  assert.match(healthCsv(sample), /3,51\.500,63\.500\r\n140,220,30000,19000,20000,0,,\r\n$/)
  assert.doesNotMatch(healthCsv(load), /reflex/)
  const bogus = { ...sample, reflex: { ...reflex, medianUs: Number.NaN } }
  assert.doesNotMatch(runHealth(bogus, 0), /NaN|Reflex/)
})

test('comparisons exclude round-tripped duplicates, live Windows names and capped sessions', () => {
  const a = base({ sourceName: 'one.log', perf: load })
  const b = base({ sourceName: 'two.log', perf: { ...load, singleMs: 0 } })
  assert.deepEqual(comparisonRuns([a, { ...a, sourceName: 'One.LOG' }, base({ sourceName: 'PLAY.LOG' }), { ...b, partial: true }], true), [a])
  assert.equal(historyRow({ ...b, partial: true }).outcomeLabel, 'Partial log')
  const c = comparison(a,b)
  assert.equal(c.metrics.find(m => m.label.includes('time at 1×'))?.a, 25)
  assert.equal(c.metrics.find(m => m.label.includes('time at 1×'))?.b, 0)
  assert.equal(c.metrics.find(m => m.label.includes('p95'))?.a, 44.6)
})

test('DXGI gap history preserves exact thresholds, exports numeric bands and matches generator plus target', () => {
  const gaps = { count: 1100, short: 220, long: 110, peakUs: 20016 }
  const group = { ...gaps, provider: 'NGX', target: 4, medianMs: 8.5, p95Ms: 18.6, p99Ms: 19.2 }
  const sample = { ...load, submissions: [group], bands: [{ ...load.bands[0], gaps }, load.bands[1]] }
  assert.match(healthLine(sample), /NGX 4× target · DXGI gap p95 18.6 ms/)
  assert.match(runHealth(sample, 1), /Longest output gap/)
  assert.match(bandText(sample, 0), /220 under 4 ms, 110 over 16.67 ms/)
  assert.doesNotMatch(bandText(sample, 1), /output gaps/)
  assert.match(healthCsv(sample), /1100,220,110,20\.016\r\n140,220,30000,19000,20000,,,,\r\n$/)
  assert.doesNotMatch(healthCsv(load), /dxgi/)
  assert.doesNotMatch(runHealth({ ...sample, submissions: [{ ...group, provider: '<raw>' }] }, 1), /raw|output gaps</)
  const improved = { ...group, p95Ms: 11.1, p99Ms: 12.5, short: 0 }
  const compare = g => comparison(base({ perf: sample }), base({ perf: { ...sample, submissions: [g] } }))
  const same = compare(improved)
  assert.equal(same.metrics.find(x => x.label === 'NGX 4× gap p95 (ms)')?.b, 11.1)
  assert.equal(same.metrics.find(x => x.label.includes('under 4 ms'))?.a, 20)
  assert.equal(same.metrics.find(x => x.label.includes('under 4 ms'))?.b, 0)
  const diff = compare({ ...improved, target: 3 })
  assert.equal(diff.metrics.find(x => x.label === 'NGX 4× gap p95 (ms)')?.b, null)
  assert.equal(diff.metrics.find(x => x.label === 'NGX 3× gap p95 (ms)')?.a, null)
  assert.match(diff.notes.join(' '), /Display timing is unavailable/)
})

test('comparison distinguishes a requested target from a 1× report, with no inferred matches', () => {
  const mode = { provider: 'Streamline', target: 4, busyMs: load.busyMs }
  const a = base({ frameCap: 30, fgPresentedEachLast: 1, perf: { ...load, modes: [mode] } })
  const b = base({ sourceName: 'b.log', frameCap: 30, fgPresentedEachLast: 4, perf: { ...load, modes: [mode] } })
  const same = comparison(a, b)
  assert.ok(!same.alerts.some(k => k.startsWith('Different')))
  assert.ok(!same.changed.some(([k]) => k === 'Generation target'))
  const c = { ...b, frameCap: 40, perf: { ...load, busyMs: 2000, modes: [{ ...mode, target: 3, busyMs: 2000 }] } }
  const diff = comparison(a, c)
  assert.deepEqual(diff.changed.find(([k]) => k === 'Generation target'), ['Generation target', 'Streamline 4×', 'Streamline 3×'])
  assert.ok(diff.alerts.includes('Different starting settings'))
  assert.ok(diff.alerts.includes('Uneven time under load'))
  const csv = comparisonCsv({ ...a, fpsLow: null, resolution: '=launch()' }, c)
  assert.doesNotMatch(csv, /launch|\.log/)
  assert.match(csv, /Starting cap,30 FPS,40 FPS,/)
  assert.match(csv, /10th percentile FPS,,[\d.]+,\r\n/)
  for (const row of csv.trim().split('\r\n')) assert.equal(row.split(',').length, 4)
  const invalid = { ...load, modes: [{ ...mode, provider: '<b>oops</b>' }] }
  assert.equal(requestedMode(invalid), '')
  assert.equal(requestedMode({ ...load, modes: [{ ...mode, busyMs: 1 }] }), '')
  assert.ok(comparison(a, base()).alerts.includes('Only one run measured under load'))
})
