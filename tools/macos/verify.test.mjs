// Run after cargo xtask policy. Only the built CSV validator is executed.
import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import {
  mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync, symlinkSync, writeFileSync,
} from 'node:fs'
import { tmpdir } from 'node:os'
import { basename, join } from 'node:path'
import { test } from 'node:test'
import { hardware, newFolder, summarize, verify } from './verify.mjs'

function sandbox(t) {
  const home = mkdtempSync(join(tmpdir(), 'Causeway test home '))
  t.after(() => rmSync(home, { recursive: true, force: true }))
  return home
}

const info = 'macOS 15.8.3 · Apple M1 (Virtual) · 3 logical CPUs · 7168 MiB RAM\n' +
  'Apple Paravirtual device\nUnified memory yes · Recommended working set 4778 MiB · Max buffer 3584 MiB\n' +
  'BC textures available · Metal ray tracing API unavailable · Samples 1×, 2×, 4×'
function trace(warmup = 32) {
  const rows = ['phase,transfer,pattern,wall_ns', 'first,1,0,99999']
  for (let i = 1; i <= warmup; i++) rows.push(`warmup,${i + 1},${i % 2},9000`)
  for (let i = 1; i <= 1000; i++) rows.push(`sample,${i + warmup + 1},${(i + warmup) % 2},${1001 - i}`)
  return rows.join('\n') + '\n'
}

function fixture(home, wine, change = () => {}) {
  const calls = []
  const call = (file, args, env) => {
    const tool = basename(file)
    calls.push([tool, ...args])
    if (tool === 'xtask') return spawnSync(file, args, { encoding: 'utf8' })
    const result = { status: 0, stderr: 'private diagnostic ' + home, stdout: '' }
    switch (args[0]) {
      case 'rev-parse': result.stdout = '1'.repeat(40); break
      case 'status': result.stdout = ' M ' + home; break
      case '--dry-run':
        assert.notEqual(env.HOME, home)
        assert.deepEqual(readdirSync(env.HOME), [])
        result.stdout = 'Test layer unavailable.\nPlay unavailable.'; break
      case '--metal-check': result.stdout = 'Offscreen draw\nTexture uploads and sampling'; break
      case 'metal-info': result.stdout = info + '\n' + home; break
      case 'metal-draw': result.stdout = 'Both render passes matched'; break
      case 'metal-textures': result.stdout = '176 subresources matched'; break
      case 'metal-check': result.stdout = trace(); break
      case '--test-layer': result.stdout = 'Guest test passed.\n'; break
      default: assert.ok(['codesign', 'lipo'].includes(tool))
    }
    change(result, tool, args)
    return result
  }
  const report = verify({ home, wine, call, print() {} })
  return { report, calls }
}

test('checks four traces with xtask and shares no paths, names or raw logs', t => {
  const home = sandbox(t)
  const { report, calls } = fixture(home, false)
  assert.equal(report.ok, true)
  assert.equal(report.modified, true)
  assert.equal(report.transfer.runs.length, 4)
  assert.deepEqual(report.transfer.runs[0], { run: 1, p50: 500, p95: 950, p99: 990, max: 1000 })
  assert.equal(report.hardware.chip, 'M1 (Virtual)')
  assert.equal(report.hardware.rayTracingAPI, false)
  assert.equal(report.hardware.appleGPUFamily, null)
  assert.equal(calls.filter(([tool]) => tool === 'xtask').length, 4)
  assert.equal(calls.filter(args => args.includes('--baseline')).length, 3)
  assert.ok(!calls.flat().includes('--test-layer'))
  const root = join(home, 'Library/Logs/Causeway')
  const dir = join(root, readdirSync(root)[0])
  assert.notEqual(newFolder(home), dir)
  assert.deepEqual(report, JSON.parse(readFileSync(join(dir, 'summary.json'), 'utf8')))
  assert.equal(JSON.stringify(report).includes(home), false)
  assert.equal(statSync(join(dir, 'diagnostics.log')).mode & 0o077, 0)
  assert.ok(readFileSync(join(dir, 'diagnostics.log'), 'utf8').includes(home))
})

test('isolates failed stages, rejects missing results and never invokes Play', t => {
  const home = sandbox(t)
  let i = 0
  const { report, calls } = fixture(home, true, (result, tool, args) => {
    if (args[0] === 'metal-draw') result.status = 1
    if (args[1] === 'memory') result.stdout = ''
    if (args[0] === 'metal-check') {
      ++i
      if (i === 1) result.stdout = trace(0)
      if (i === 2) result.stdout = trace().replace('first,1', 'first,2')
      if (i === 3) result.status = null
    }
  })
  assert.equal(report.ok, false)
  assert.equal(report.steps.Draw, 'fail')
  assert.equal(report.steps.Textures, 'pass')
  assert.deepEqual(report.transfer.runs.map(r => r.run), [4])
  assert.equal(report.steps['Wine memory'], 'fail')
  assert.equal(report.steps['Wine graphics'], 'pass')
  assert.deepEqual(calls.filter(([, action]) => action === '--test-layer').map(a => a[2]),
    ['paths', 'runtime', 'memory', 'devices', 'graphics'])
  assert.ok(!calls.flat().includes('play'))
  assert.throws(() => summarize(trace(1)), /warmup/)
})

test('does not launch an app that failed its signature check', t => {
  const { report, calls } = fixture(sandbox(t), true, (result, tool) => {
    if (tool === 'codesign') result.status = 1
  })
  assert.equal(report.ok, false)
  assert.ok(!calls.some(([tool]) => tool === 'causeway'))
})

test('model recognition is optional and does not gate hardware checks', () => {
  for (const model of ['M1', 'M2 Pro', 'M3 Max', 'M4', 'M5 Pro', 'M8 Ultra']) {
    assert.equal(hardware(info.replace('M1 (Virtual)', model)).chip, model)
  }
  assert.equal(hardware(info.replace('M1 (Virtual)', 'unrecognized model')).chip, null)
})

test('rejects linked log directories and source checkouts', t => {
  const home = sandbox(t)
  const folder = join(home, 'other')
  mkdirSync(folder)
  symlinkSync(folder, join(home, 'Library'))
  assert.throws(() => newFolder(home), /log folder/)
  assert.deepEqual(readdirSync(folder), [])
  writeFileSync(join(folder, '.larp-root'), '')
  assert.throws(() => newFolder(folder), /source tree/)
  assert.throws(() => newFolder('relative'), /absolute/)
})
