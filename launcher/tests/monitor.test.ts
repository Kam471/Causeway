import { test } from 'node:test'
import assert from 'node:assert/strict'
import { budgetNote, envelope, frameTrace, isFresh, MonitorBuffer, parseGaps, parseReading, parseReflex, submissionStats, summary } from '../src/monitor-data.ts'
import { PlayFrames } from '../src/macos-frame-data.ts'

const values = 'v1 render=29.80 output=30.10 path=Streamline target=4 focus=0 gpu=95 vram=12346/15110 us=33000,34122,30211'
const current = (at: number) => parseReading(at, 'larp_gpu::monitor', values)!
const timing = "Reflex latency over 64 reports: PC latency, the game's part (sim start to GPU render end) median 45112 us, p95 57233 us; sim start to present start median 22000 us, p95 31000 us; present end to GPU render end no samples"

test('Reflex uses only the PC stage and keeps clear of short or invalid windows', () => {
  assert.deepEqual(parseReflex(9, timing), { at: 9, median: 45.112, p95: 57.233 })
  for (const [a,b] of [['64 reports', '8 reports'], ['64 reports', '65 reports'], ['45112', '0'], ['57233', '40000'], ['45112', '-1'], ['57233', '1000001'], ['median 45112 us, p95 57233 us', 'no samples']]) {
    assert.equal(parseReflex(9, timing.replace(a, b)), undefined)
  }
  assert.equal(parseReflex(NaN, timing), undefined)
})

test('frozen measurements keep their own timing and focus loss or a new log clears it', () => {
  const b = new MonitorBuffer()
  const focused = (at: number) => ({ ...current(at), focus: true })
  b.driver(100, timing)
  b.push(focused(200))
  b.freeze()
  b.driver(5000, timing.replace('45112', '52000'))
  b.push(focused(5500))
  assert.equal(b.latest?.reflex?.median, 52)
  assert.equal(b.view(15).at(-1)?.reflex?.median, 45.112)
  b.freeze()
  b.push(current(6000))
  b.push(focused(7000))
  assert.equal(b.latest?.reflex, undefined)
  b.driver(7100, timing)
  b.push(focused(15100))
  assert.equal(b.latest?.reflex, undefined)
  b.driver(16000, timing)
  b.clear()
  b.push(focused(17000))
  assert.equal(b.latest?.reflex, undefined)
})
const old = (at: number) => parseReading(at, 'larp_gpu::host::meter', '28.4 fps, 35.2 ms/frame (1.1 ms preparing)')!

test('a budget warning reports the exact overage without assuming generation stopped', () => {
  const row = { ...current(5000), vram: { used: 11333, budget: 11269 }, output: 120 }
  assert.match(budgetNote(row), /64 MiB over.*Streamline may/)
  assert.doesNotMatch(budgetNote({ ...row, target: 1 }), /Streamline/)
  assert.doesNotMatch(budgetNote({ ...row, provider: 'NGX' }), /Streamline/)
  assert.equal(budgetNote(current(5000)), '')
  assert.equal(budgetNote(old(5000)), '')
  assert.equal(budgetNote({ ...row, vram: { used: 1, budget: 1 } }), '')
  assert.equal(budgetNote({ ...row, vram: { used: 1, budget: 0 } }), '')
})

test('an observed 1x stays 1x despite the 4x target', () => {
  const r = current(30000)
  assert.equal(r.fps, 29.8)
  assert.equal(r.target, 4)
  assert.equal(r.output, 30.1)
  assert.equal(r.focus, false)
  assert.equal(r.gpu, 95)
  assert.deepEqual(r.times, [33, 34.122, 30.211])
  assert.deepEqual(r.vram, {used: 12346, budget: 15110})
  const noData = parseReading(1000, 'larp_gpu::monitor', 'v1 render=30 output=0 path=Off target=1 focus=-1 gpu=-1 vram=0/0 us=')!
  assert.deepEqual([noData.focus, noData.gpu, noData.vram, noData.output], [null, null, null, 0])
})

test('malformed or implausible lines cannot supply markup, giant arrays or stale data', () => {
  for (const text of [values + ',junk', values.replace('Streamline', '<svg>'), values.replace('gpu=95', 'gpu=125'),
    values.replace('target=4', 'target=6'), values.replace('29.80','0'), values + ',1'.repeat(241), values + ',',
    values + ',99999999999', values + '0'.repeat(5000)]) {
    assert.equal(parseReading(1,'larp_gpu::monitor',text), null)
  }
  assert.equal(parseReading(NaN, 'larp_gpu::monitor', values), null)
  assert.equal(parseReading(1,'another::monitor', values), null)
  assert.equal(parseReading(1,'host::meter', values), null)
  assert.ok(!isFresh(current(20000), 10000))
  assert.ok(!isFresh(current(0), 4010))
  assert.ok(isFresh(old(0), 6000))
  assert.ok(!isFresh(old(0), 15000))
})

test('old meter readings are averages, never samples of a low or a display rate', () => {
  const b = new MonitorBuffer()
  for (let i = 0; i <= 120; i++) b.push(old(i * 1000))
  const view = b.view(60)
  assert.equal(view.length, 60)
  const trace = frameTrace(view, 60)
  assert.equal(trace.at(-1)?.value, 35.2)
  assert.equal(b.latest?.output, null)
  assert.equal(summary(view, trace).low1, null)
  assert.equal(summary(view, trace).long, null)
  assert.ok(b.push(current(120020)))
  assert.equal(b.view(60).length, 1)
  assert.ok(!b.push(old(120100)))
  assert.ok(!b.push(current(10)))
})

test('freeze does not stop recording, and log replacement resets the view', () => {
  const b = new MonitorBuffer()
  b.freeze()
  assert.equal(b.frozen, false)
  for (let i = 1; i <= 20; i++) b.push(current(i * 1000))
  b.freeze()
  for (let i = 21; i <= 180; i++) b.push(current(i * 1000))
  assert.equal(b.view(60).at(-1)?.at, 20000)
  assert.equal(b.latest?.at, 180000)
  b.freeze()
  assert.equal(b.view(60).length, 60)
  assert.equal(b.view(15).length, 15)
  b.push(current(180000))
  assert.equal(b.view(15).length, 15)
  b.freeze()
  b.clear()
  assert.equal(b.frozen, false)
  assert.equal(b.view(60).length, 0)
  assert.equal(b.latest, undefined)
})

test('the lows use the slowest frames, with the same sample floors as F9', () => {
  const points = Array.from({length:1000}, (_,i) => ({at:i, gap:false, value:i === 16 ? 110 : 10}))
  const stats = (count: number) => summary([current(1)], points.slice(0,count))
  assert.equal(stats(99).low1, null)
  assert.equal(stats(100).low1, 1000 / 110)
  assert.equal(stats(999).low01, null)
  assert.equal(stats(1000).low1, 50)
  assert.equal(stats(1000).low01, 1000 / 110)
  assert.equal(stats(1000).p99, 10)
  assert.equal(stats(1000).long, 1)
  assert.equal(stats(1000).background, 1)
  const reduced = envelope(points, 20)
  assert.ok(reduced.length < 50)
  assert.equal(Math.max(...reduced.map(p => p.value)), 110)
  assert.equal(reduced.at(-1)?.at, 999)
})

test('a missing period breaks the trace, log timestamp jitter cannot reverse it', () => {
  const trace = frameTrace([current(1000), current(1090), current(5000)], 15)
  assert.equal(trace.length, 9)
  assert.ok(trace.every((p,i) => !i || p.at >= trace[i-1].at))
  assert.equal(trace.filter(p=>p.gap).length, 1)
  assert.ok(envelope(trace,2).some(p=>p.gap))
  assert.ok(frameTrace([current(2000),current(16988)],15).every(p=>p.at > 1988))
})

const gaps = 'v1 path=NGX target=4 us=' + Array(6).fill('8500,800,17300,8450').join(',')
const ngx = (at: number) => ({ ...current(at), provider: 'NGX', focus: true })

test('output gaps use actual submissions, never inferred Streamline intervals', () => {
  const b = new MonitorBuffer()
  b.submissions(10, gaps)
  b.push(ngx(11))
  b.freeze()
  b.push(ngx(1011))
  const sample = submissionStats(b.view(15), 15)!
  assert.equal(sample.count, 24)
  assert.equal(sample.short, 6)
  assert.equal(sample.long, 6)
  assert.equal(sample.median, 8.45)
  assert.equal(sample.p95, 17.3)
  assert.deepEqual(b.view(15)[0].times, [33,34.122,30.211])
  b.freeze()
  assert.equal(submissionStats(b.view(15), 15), undefined)
  for (const line of [gaps.replace('NGX', 'Streamline'), gaps + ',', gaps + '0,0',
    gaps.replace('800', '1000001'), gaps + ',12'.repeat(241), gaps.replace('4 us', '9 us')]) {
    assert.equal(parseGaps(0, line), undefined)
  }
  assert.equal(parseGaps(Number.NaN, gaps), undefined)
})

test('a gap batch cannot cross a focus, generator, multiplier, time or log boundary', () => {
  for (const row of [current(110), { ...ngx(110), focus: false }, { ...ngx(110), target: 2 },
    { ...ngx(110), provider: 'FSR' }, ngx(500), ngx(99)]) {
    const b = new MonitorBuffer()
    b.submissions(100, gaps)
    b.push(row)
    assert.equal(b.latest?.gaps, undefined)
  }
  const b = new MonitorBuffer()
  b.submissions(101, gaps)
  b.clear()
  b.push(ngx(111))
  assert.equal(b.latest?.gaps, undefined)
  for (const t of [200,1200,2200]) {
    b.submissions(t, gaps)
    b.push(ngx(t))
  }
  assert.equal(submissionStats(b.view(60), 60)?.count, 72)
  b.submissions(5200, gaps)
  b.push(ngx(5200))
  assert.equal(submissionStats(b.view(60), 60)?.count, 24)
})

const end = Date.parse('2026-01-01T00:01:00.000Z')
const record = (ms: number, focus = 1, times = '16000,20000') =>
  new Date(ms).toISOString().replace('Z', '123Z') + '  INFO larp_gpu::monitor: v1 render=50.00 output=98.00 path=FSR target=2 focus=' +
  focus + ' gpu=-1 vram=0/0 us=' + times + '\r\n'

test('Mac Play accepts only complete, well-formed local monitor records and deduplicates the log tail', () => {
  const run = new PlayFrames()
  const valid = record(end)
  for (const line of [
    valid.slice(0, -2),
    'prefix ' + valid,
    valid.replace('INFO', 'WARN'),
    valid.replace('larp_gpu::monitor', 'other::monitor'),
    valid.replace('FSR', 'path'),
    valid.replace('16000', '1'.repeat(8000)),
    valid.replace('gpu=-1', 'gpu=110'),
    record(end + 2000),
  ]) run.update(1, line, null, end)
  assert.equal(run.view(end).latest, undefined)
  const tail = record(end - 1000) + valid
  for (let i = 0; i < 3; i++) run.update(1, tail, null, end)
  run.update(1, record(end - 5000) + record(end) + 'cut', null, end)
  const { latest, stats, fresh } = run.view(end)
  assert.equal(latest?.output, 98)
  assert.equal(latest?.fps, 50)
  assert.equal(stats.count, 4)
  assert.equal(fresh, true)
  assert.equal(run.view(end + 5000).fresh, false)
})

test('Mac frame statistics exclude unfocused and unknown batches, keep accepted presents separate and reset between sessions', () => {
  const run = new PlayFrames()
  const power = { thermal: 'serious' as const, lowPower: true }
  run.update(9, record(end - 61000) + record(end - 3000, 1, Array(100).fill('10000').join(',')) +
    record(end - 2000, 1, '100000') + record(end - 1000, -1) + record(end, 0, '900000'), power, end)
  const { stats, latest, fps, excluded } = run.view(end)
  assert.equal(excluded, 2)
  assert.equal(stats.count, 101)
  assert.equal(stats.max, 100)
  assert.equal(stats.long, 1)
  assert.equal(stats.p99, 10)
  assert.equal(fps, 101000 / 1100)
  assert.equal(latest?.focus, false)
  run.update(9, '', null, end)
  assert.deepEqual(run.view(end).power, power)
  run.update(10, record(end - 5000, 0), null, end)
  assert.equal(run.view(end).power, null)
  assert.equal(run.view(end).fps, null)
  assert.equal(run.view(end).stats.count, 0)
  run.update(undefined, record(end), power, end)
  assert.equal(run.view(end).latest, undefined)
})

const detail = (ms: number, kind: string, value: string) =>
  new Date(ms).toISOString().replace('Z', '123Z') + '  INFO larp_gpu::' + kind + ': v1 ' + value + '\r\n'
const size = 'output=2560x1440 client=1280x720'
const pacing = 'path=FSR target=2 us=' + Array(25).fill('8500').join(',')

test('Mac foreground size and output timing pair once, survive an app switch and expire', () => {
  const run = new PlayFrames()
  const before = detail(end - 200, 'window', size) + detail(end - 2, 'pacing', pacing)
  const tail = before + record(end)
  for (let i = 0; i < 3; i++) run.update(7, tail, null, end)
  const expected = { width: 2560, height: 1440, clientWidth: 1280, clientHeight: 720 }
  assert.deepEqual(run.view(end).pixels, expected)
  assert.equal(run.view(end).gaps?.count, 25)
  assert.equal(run.view(end).gaps?.median, 8.5)
  assert.equal(run.view(end).gaps?.p95, 8.5)
  run.update(7, record(end + 1000, 0), null, end + 1000)
  assert.deepEqual(run.view(end + 1000).pixels, expected)
  assert.equal(run.view(end + 1000).gaps?.count, 25)
  run.update(7, record(end + 60000, 0), null, end + 60000)
  assert.equal(run.view(end + 60000).pixels, undefined)
  assert.equal(run.view(end + 60000).gaps, undefined)
  run.update(8, tail, null, end)
  run.update(8, record(end + 1000), null, end + 1000)
  assert.equal(run.view(end + 1000).pixels, undefined)
  assert.equal(run.view(end + 1000).gaps, undefined)
  run.update(9, tail, null, end)
  run.update(10, '', null, end)
  assert.equal(run.view(end).pixels, undefined)
  assert.equal(run.view(end).gaps, undefined)
})

test('Mac size and output records reject stale, out-of-order, invalid and unmatched samples', () => {
  const now = (v: string) => detail(end, 'window', v)
  const gaps = detail(end, 'pacing', pacing)
  const late = detail(end - 200, 'window', size).replace('800123Z', '800122Z')
  const early = gaps.replace('000123Z', '000124Z')
  for (const tail of [
    late + early + record(end),
    now(size) + gaps + record(end, 0),
    now(size) + gaps + record(end, -1),
    now(size) + gaps + record(end).replace('gpu=-1', 'gpu=150') + record(end),
    now(size) + gaps + now('broken') + detail(end, 'pacing', 'broken') + record(end),
    now('output=1x2 client=3x4') + gaps.replace('FSR', 'NGX') + record(end),
    now(size.replace('2560', '32769')) + gaps.replace('target=2', 'target=4') + record(end),
    now(size + ' private') + record(end),
    now(size) + gaps + record(end).trimEnd(),
  ]) {
    const run = new PlayFrames()
    run.update(1, tail, null, end)
    assert.equal(run.view(end).pixels, undefined)
    assert.equal(run.view(end).gaps, undefined)
  }
})
