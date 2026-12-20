// Run after cargo xtask policy. Only the built CSV validator is executed.
import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import {
  mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync, symlinkSync, writeFileSync,
} from 'node:fs'
import { tmpdir } from 'node:os'
import { basename, dirname, join } from 'node:path'
import { test } from 'node:test'
import { checkKit, writeKit } from './kit.mjs'
import { compare, filterFacts, readSummary } from './compare.mjs'
import { hardware, newFolder, summarize, verify } from './verify.mjs'

const offlinePrograms = 67

test('the checkout and kit guides match the offline shader receipt', () => {
  for (const file of ['README.md', 'docs/macos.md', 'docs/macos-kit.md', 'docs/macos-testing.md']) {
    const guide = readFileSync(new URL('../../' + file, import.meta.url), 'utf8')
    const counts = [...guide.matchAll(/\b(\d+) (?:offline shader checks|synthetic\s+programs)\b/g)]
    assert.deepEqual(counts.map(([, n]) => Number(n)), [offlinePrograms], file)
  }
})

const graphicsFacts = {
  lightPath: 'copy', lightCopyTexels: 24192,
  scaledUiPixels: 2304, fractionalUiPixels: 4608, centredUiPixels: 2560, hdrUiPixels: 2304,
  d24ShaderClear: true, d24ShaderUpload: true, d24ShaderClone: true,
  d24CopyClear: true, d24CopyUpload: true, d24CopyClone: true,
  d32ShaderClear: true, d32ShaderUpload: true, d32ShaderClone: true,
  d32CopyClear: true, d32CopyUpload: true, d32CopyClone: true,
}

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

const memoryFacts = {
  pageBytes: 4096, aliases: true, partialCommit: true,
  stores: 34, wideStores: 99, clears: 12, writeBacks: 20, pressureChecks: 8,
}

function fixture(home, wine, change = () => {}, kit, rosetta = false, audio = false, loader = false, files = false, spatial = false) {
  const calls = []
  const call = (file, args, env) => {
    const tool = basename(file)
    calls.push([tool, ...args])
    if (tool === 'xtask') return spawnSync(kit ? 'target/debug/xtask' : file, args, { encoding: 'utf8' })
    const result = { status: 0, stderr: 'private diagnostic ' + home, stdout: '' }
    if (tool === 'rosetta') {
      assert.deepEqual(args, [])
      assert.equal(env.ROSETTA_ADVERTISE_AVX, '1')
      result.stdout = 'Rosetta: translated x86_64 process confirmed.\nCPU: x86-64-v3 arithmetic matched.\n'
    } else switch (args[0]) {
      case 'rev-parse': result.stdout = '1'.repeat(40); break
      case 'status': result.stdout = ' M ' + home; break
      case '--dry-run':
        assert.notEqual(env.HOME, home)
        assert.deepEqual(readdirSync(env.HOME), [])
        result.stdout = 'Test layer unavailable.\nPlay unavailable.'; break
      case '--metal-check': result.stdout = 'Offscreen draw\n12 indexed render cases matched\n20992 composited pixels matched across 7 passes.\n416 sample offset values matched across 13 cases. 384 gradient values matched across 12 cases.\nTexture uploads and sampling'; break
      case 'shader-check': result.stdout = `Offline shaders: ${offlinePrograms} synthetic programs checked.\n`; break
      case 'metal-info': result.stdout = info + '\n' + home; break
      case 'metal-draw': result.stdout = 'Both render passes matched'; break
      case 'metal-render':
        result.stdout = args[1] === '--planes' ? '20992 composited pixels matched across 7 passes.'
          : args[1] === '--gpu' ? '12 GPU-generated indexed render cases matched' : '12 indexed render cases matched'
        break
      case 'metal-textures':
        result.stdout = args[1] === '--lighting'
          ? '24192 packed light texels matched across 3 mips and 3 writes.'
          : args[1] === '--sampling' ? '416 sample offset values matched across 13 cases. 384 gradient values matched across 12 cases.' : '176 subresources matched'
        break
      case 'metal-check': result.stdout = trace(); break
      case '--test-layer':
        result.stdout = args[1] === 'loader' ? 'Guest facts: {"workers":4,"afterUnload":true,"reportPairs":256}\n' : ''
        if (args[1] === 'graphics') result.stdout = 'Guest facts: ' + JSON.stringify(graphicsFacts) + '\n'
        if (args[1] === 'devices') result.stdout = 'Guest facts: {"inputMasks":16384,"rosettaFocus":false,"shortcutCases":30,"rosettaKeys":false,"wheelCases":240,"rosettaScroll":false}\n'
        if (args[1] === 'memory') result.stdout = 'Guest facts: ' + JSON.stringify(memoryFacts) + '\n'
        if (args[1] === 'spatial') result.stdout = 'Guest facts: {"objects":2,"stereoMix":false,"outputRecovery":false,"sampleHz":48000,"maxFrames":480,"updates":48,"frames":23040}\n'
        if (args[1] === 'gamepads') result.stdout = 'Guest facts: {"nativePads":0,"snapshot":true,"slots":4,"packets":32,"hapticPads":0,"motorReplies":32,"hostVerified":true}\n'
        if (args[1] === 'files') result.stdout = 'Guest facts: {"bytesPerFile":131109,"hostVerified":true}\n'
        result.stdout += 'Guest test passed.\n'
        break
      default: assert.ok(['codesign', 'lipo'].includes(tool))
    }
    change(result, tool, args)
    return result
  }
  const report = verify({ home, wine, rosetta, audio, loader, files, spatial, kit, call, print() {} })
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
  assert.deepEqual(report.hardware.sampleCounts, [1, 2, 4])
  assert.equal(report.steps['Offline shaders'], 'pass')
  assert.ok(!calls.flat().includes('--validate'))
  assert.equal(report.indexedCases, 12)
  assert.equal(report.generatedCases, 12)
  assert.equal(report.steps['Packed lighting'], 'pass')
  assert.equal(report.steps['UI composition'], 'pass')
  assert.equal(report.compositedPixels, 20992)
  assert.equal(report.sampleValues, 416)
  assert.equal(report.gradientValues, 384)
  assert.equal(report.steps['Sample offsets'], 'pass')
  assert.equal(report.steps['GPU-generated draws'], 'pass')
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

test('generated draws must exercise the same combinations as CPU indexed rendering', t => {
  const { report } = fixture(sandbox(t), false, (result, tool, args) => {
    if (args[0] === 'metal-render' && args[1] === '--gpu') result.stdout = '4 GPU-generated indexed render cases matched'
  })
  assert.equal(report.ok, false)
  assert.equal(report.steps['Indexed rendering'], 'pass')
  assert.equal(report.steps['GPU-generated draws'], 'fail')
  assert.equal(report.steps.Textures, 'pass')
})

test('a missing Metal plane or filter pass fails only the incomplete check', t => {
  const { report } = fixture(sandbox(t), false, (result, tool, args) => {
    if (args[1] === '--planes') result.stdout = result.stdout.replace('7 passes', '6 passes')
  })
  assert.equal(report.ok, false)
  assert.equal(report.steps['UI composition'], 'fail')
  assert.equal(report.compositedPixels, null)
  assert.equal(report.steps['Packed lighting'], 'pass')
  assert.equal(report.steps.Textures, 'pass')
})

test('native sampling needs all lanes and the packaged kernel', t => {
  for (const [mode, field] of [['--sampling', 'Sample offsets'], ['--metal-check', 'Packaged Metal checks']]) {
    const { report } = fixture(sandbox(t), false, (result, tool, args) => {
      if (args.includes(mode)) result.stdout = result.stdout.replace('416 sample', '415 sample')
    })
    assert.equal(report.ok, false)
    assert.equal(report.steps[field], 'fail')
    assert.equal(report.sampleValues, mode === '--sampling' ? null : 416)
    assert.equal(report.steps.Textures, 'pass')
  }
})

test('an old sampling line or an incomplete gradient batch cannot pass', t => {
  for (const missing of [' 384 gradient values matched across 12 cases.', '12 cases.']) {
    const { report } = fixture(sandbox(t), false, (result, tool, args) => {
      if (args.includes('--sampling')) result.stdout = result.stdout.replace(missing, '')
    })
    assert.equal(report.ok, false)
    assert.equal(report.steps['Sample offsets'], 'fail')
    assert.equal(report.sampleValues, null)
    assert.equal(report.gradientValues, null)
  }
})

test('a partial native lighting comparison leaves the other texture results intact', t => {
  const { report } = fixture(sandbox(t), false, (result, tool, args) => {
    if (args[1] === '--lighting') result.stdout = result.stdout.replace('24192', '8064')
  })
  assert.equal(report.ok, false)
  assert.equal(report.steps['Packed lighting'], 'fail')
  assert.equal(report.steps.Textures, 'pass')
})

test('devices require both complete input suites with either switch setting', t => {
  const home = sandbox(t)
  for (const [before, after] of [['16384', '4096'], ['30', '29'], ['rosettaFocus', 'extra'], ['rosettaKeys', 'other'], ['240', '239'], ['rosettaScroll', 'missing']]) {
    const { report } = fixture(home, true, (result, tool, args) => {
      if (args[1] === 'devices') result.stdout = result.stdout.replace(before, after)
    })
    assert.equal(report.steps['Wine devices'], 'fail')
    assert.equal(report.steps['Wine graphics'], 'pass')
  }
})

test('isolates failed stages, rejects missing results and never invokes Play', t => {
  const home = sandbox(t)
  let i = 0
  const { report, calls } = fixture(home, true, (result, tool, args) => {
    if (args[0] === 'shader-check') result.stdout = 'Offline shaders: 24 synthetic programs checked.'
    if (args[0] === 'metal-draw') result.status = 1
    if (args[0] === 'metal-render') result.stdout = '0 indexed render cases matched'
    if (args[1] === 'memory') result.stdout = ''
    if (args[0] === 'metal-check') {
      ++i
      if (i === 1) result.stdout = trace(0)
      if (i === 2) result.stdout = trace().replace('first,1', 'first,2')
      if (i === 3) result.status = null
    }
  })
  assert.equal(report.ok, false)
  assert.equal(report.steps['Offline shaders'], 'fail')
  assert.equal(report.steps.Draw, 'fail')
  assert.equal(report.steps['Indexed rendering'], 'fail')
  assert.equal(report.steps['GPU-generated draws'], 'fail')
  assert.equal(report.steps.Textures, 'pass')
  assert.deepEqual(report.transfer.runs.map(r => r.run), [4])
  assert.equal(report.steps['Wine memory'], 'fail')
  assert.equal(report.steps['Wine graphics'], 'pass')
  assert.deepEqual(calls.filter(([, action]) => action === '--test-layer').map(a => a[2]),
    ['paths', 'runtime', 'memory', 'devices', 'graphics'])
  assert.ok(!calls.flat().includes('play'))
  assert.throws(() => summarize(trace(1)), /warmup/)
})

test('spatial audio needs an explicit request and two complete static objects', t => {
  assert.throws(() => verify({ home: sandbox(t), spatial: true }), /--wine/)
  const run = change => fixture(sandbox(t), true, change, undefined, false, false, false, false, true)
  const { report } = run()
  assert.equal(report.steps['Wine spatial'], 'pass')
  assert.equal(report.steps['Wine audio'], undefined)
  assert.equal(report.guest.spatial.frames, 23040)
  const stopped = run((result, tool, args) => {
    if (args[1] === 'spatial') result.stdout = result.stdout.replace('"objects":2', '"objects":2,"stopStage":"begin","completedBeforeStop":24,"fullBufferEvents":8')
  }).report
  assert.equal(stopped.steps['Wine spatial'], 'fail')
  assert.equal(stopped.guest.spatial.stopStage, 'begin')
  assert.equal(stopped.guest.spatial.completedBeforeStop, 24)
  assert.equal(stopped.guest.spatial.fullBufferEvents, 8)
  for (const [count, result] of [[12288, 'pass'], [0, 'fail'], [6145, 'fail'], [12032, 'fail']]) {
    const { report } = run((r, tool, args) => {
      if (args[1] === 'spatial') r.stdout = r.stdout.replace('false', 'true')
        .replace('23040', '12288').replace('"maxFrames":480', `"maxFrames":256,"written":${count}`)
    })
    assert.equal(report.steps['Wine spatial'], result)
  }
  for (const bad of ['', '"outputRecovery":true,', '"outputRecovery":false,"bufferRestart":true,']) {
    const { report } = run((r, tool, args) => {
      if (args[1] === 'spatial') r.stdout = r.stdout.replace('"outputRecovery":false,', bad)
    })
    assert.equal(report.steps['Wine spatial'], 'fail')
  }
  const buffered = run((r, tool, args) => {
    if (args[1] === 'spatial') r.stdout = r.stdout.replace('false', 'true')
      .replace('23040', '12288').replace('"maxFrames":480', '"maxFrames":256,"written":12288,"bufferRestart":true')
  }).report
  assert.equal(buffered.steps['Wine spatial'], 'pass')
  assert.equal(buffered.guest.spatial.bufferRestart, true)
  for (const bad of ['23041', '0', 'true']) {
    const { report } = run((result, tool, args) => {
      if (args[1] === 'spatial') result.stdout = result.stdout.replace('23040', bad)
    })
    assert.equal(report.steps['Wine spatial'], 'fail')
    assert.equal(report.steps['Wine graphics'], 'pass')
  }
})

test('silent playback needs explicit selection and its failure does not suppress graphics', t => {
  assert.throws(() => verify({ home: sandbox(t), audio: true }), /--wine/)
  const { report, calls } = fixture(sandbox(t), true, (result, tool, args) => {
    if (args[1] === 'audio') result.status = 1
  }, undefined, false, true)
  assert.equal(report.audioRequested, true)
  assert.equal(report.steps['Wine audio'], 'fail')
  assert.equal(report.steps['Wine graphics'], 'pass')
  assert.equal(calls.filter(([, action, name]) => action === '--test-layer' && name === 'audio').length, 1)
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

function stagedKit(t) {
  const kit = sandbox(t)
  for (const name of [
    'Causeway.app/Contents/MacOS/causeway', 'Causeway.app/Contents/Helpers/causeway-rosetta',
    'Guest/play/bin/larp.exe',
    'Tools/larp', 'Tools/xtask', 'Tools/rosetta', 'Tools/kit.mjs', 'Tools/verify.mjs', 'Tools/compare.mjs', 'Tools/comparison.mjs',
  ]) {
    const file = join(kit, name)
    mkdirSync(dirname(file), { recursive: true })
    writeFileSync(file, 'fixture')
  }
  return kit
}

test('a moved kit reports its build, uses no git and checks the guest before running anything', t => {
  const home = sandbox(t)
  const kit = stagedKit(t)
  const revision = '2'.repeat(40)
  writeKit(kit, revision, false, 'debug')
  assert.throws(() => writeKit(kit, revision, false, 'release'), /EEXIST/)
  const { calls, report } = fixture(home, true, undefined, kit)
  assert.equal(report.ok, true)
  assert.equal(report.checkout, revision)
  assert.equal(report.modified, false)
  assert.equal(report.kitGuest, 'debug')
  assert.equal(report.gamepadsRequested, true)
  assert.equal(report.steps['Wine gamepads'], 'pass')
  assert.deepEqual(report.guest.gamepads, { nativePads: 0, snapshot: true, slots: 4, packets: 32, hapticPads: 0, motorReplies: 32, hostVerified: true })
  assert.equal(report.filesRequested, true)
  assert.equal(report.steps['Wine files'], 'pass')
  assert.deepEqual(report.guest.files, { bytesPerFile: 131109, hostVerified: true })
  assert.equal(report.loaderRequested, true)
  assert.equal(report.steps['Wine loader'], 'pass')
  assert.equal(report.guest.loader.workers, 4)
  assert.equal(report.guest.loader.reportPairs, 256)
  assert.ok(!calls.some(([tool]) => tool === 'git'))
  assert.ok(!JSON.stringify(report).includes(kit))
  writeFileSync(join(kit, 'Guest/play/bin/larp.exe'), 'different')
  let launched = false
  assert.throws(() => verify({ home, kit, call() { launched = true } }), /Kit file differs/)
  assert.equal(launched, false)
})

test('a mismatched embedded Intel helper blocks a kit before execution', t => {
  const kit = stagedKit(t)
  writeKit(kit, '5'.repeat(40), false, 'release')
  writeFileSync(join(kit, 'Causeway.app/Contents/Helpers/causeway-rosetta'), 'other build')
  assert.throws(() => verify({ home: sandbox(t), kit, call() { assert.fail() } }), /Kit file differs/)
})

test('Rosetta runs only when requested and requires a signed x64 tool and both confirmations', t => {
  const kit = stagedKit(t)
  writeKit(kit, '4'.repeat(40), false, 'release')
  const run = (change, requested = true) => fixture(sandbox(t), false, change, kit, requested)
  const disabled = run(undefined, false)
  assert.equal(disabled.report.rosettaRequested, false)
  assert.ok(!disabled.calls.some(([tool]) => tool === 'rosetta'))
  const enabled = run()
  assert.equal(enabled.report.ok, true)
  assert.equal(enabled.report.steps['Rosetta arithmetic'], 'pass')
  assert.ok(!enabled.calls.some(([, action]) => action === '--test-layer'))
  for (const bad of ['codesign', 'lipo']) {
    const result = run((record, tool, args) => {
      if (tool === bad && args.includes(join(kit, 'Tools/rosetta'))) record.status = 1
    })
    assert.equal(result.report.ok, false)
    assert.ok(!result.calls.some(([tool]) => tool === 'rosetta'))
  }
  const incomplete = run((record, tool) => {
    if (tool === 'rosetta') record.stdout = 'CPU: x86-64-v3 arithmetic matched.'
  })
  assert.equal(incomplete.report.steps['Rosetta arithmetic'], 'fail')
})

test('kit source fields are bounded and file links cannot substitute for copied binaries', t => {
  const kit = stagedKit(t)
  for (const bad of [['personal path', false, 'release'], ['a'.repeat(40), null, 'debug'], ['a'.repeat(40), false, 'path']]) {
    assert.throws(() => writeKit(kit, ...bad), /Invalid kit/)
  }
  writeKit(kit, '3'.repeat(40), true, 'release')
  assert.equal(checkKit(kit).modified, true)
  const target = join(kit, 'Tools/xtask')
  rmSync(target)
  symlinkSync(join(kit, 'Tools/larp'), target)
  assert.throws(() => checkKit(kit), /link/)
})

test('graphics requires the three pixel comparisons including HDR', t => {
  for (const field of ['scaledUiPixels', 'fractionalUiPixels', 'centredUiPixels', 'hdrUiPixels']) {
    const { report } = fixture(sandbox(t), true, (result, tool, [action, stage]) => {
      if (action === '--test-layer' && stage === 'graphics') {
        const facts = { ...graphicsFacts, [field]: 17 }
        result.stdout = 'Guest facts: ' + JSON.stringify(facts) + '\nGuest test passed.'
      }
    })
    assert.equal(report.steps['Wine graphics'], 'fail')
    assert.equal(report.guest.graphics[field], undefined)
    assert.equal(report.guest.graphics.d32ShaderClear, true)
  }
})

test('graphics preserves partial depth results and requires both formats and both paths', t => {
  for (const bad of [false, undefined, 'true']) {
    const { report } = fixture(sandbox(t), true, (result, tool, [action, stage]) => {
      if (action === '--test-layer' && stage === 'graphics') {
        result.stdout = 'Guest facts: ' + JSON.stringify({ ...graphicsFacts, d24CopyUpload: bad }) + '\nGuest test passed.'
      }
    })
    assert.equal(report.steps['Wine graphics'], 'fail')
    assert.equal(report.guest.graphics.d32ShaderClear, true)
    assert.equal(report.guest.graphics.d24CopyUpload, bad === false ? false : undefined)
  }
})

test('packed lighting requires complete copies and the exact selected view', t => {
  const home = sandbox(t)
  function read(fields) {
    const { report } = fixture(home, true, (result, tool, args) => {
      if (args[1] === 'graphics') {
        result.stdout = 'Guest facts: ' + JSON.stringify({ ...graphicsFacts, ...fields }) + '\nGuest test passed.'
      }
    })
    return report
  }
  for (const valid of [
    { lightPath: 'copy' }, { lightPath: 'refused' },
    { lightPath: 'cast', lightCastTexels: 24192 }, { lightPath: 'forced', profile: 'D3DMetal' }
  ]) assert.equal(read(valid).steps['Wine graphics'], 'pass')
  for (const invalid of [
    { lightCopyTexels: 0 }, { lightPath: home }, { lightPath: 'cast' }, { lightPath: 'forced' },
    { lightPath: 'cast', lightCastTexels: 24191 }, { lightPath: 'cast', lightCastTexels: 24193 },
    { lightPath: 'copy', lightCastTexels: 24192 }
  ]) assert.equal(read(invalid).steps['Wine graphics'], 'fail')
  assert.equal(read({ lightCopyTexels: 0 }).guest.graphics.lightCopyTexels, 0)
  assert.equal(read({ lightPath: home }).guest.graphics.lightPath, undefined)
})

test('guest failures retain only typed facts from the current stage', t => {
  const home = sandbox(t)
  const { report } = fixture(home, true, (result, tool, [action, stage]) => {
    if (action !== '--test-layer') return
    const inputs = {
      memory: { pageBytes: 16384, aliases: true, partialCommit: true, stores: 34, wideStores: 99, clears: 12, writeBacks: 20, pressureChecks: 8, cpuV3: false },
      devices: { xinput: true, controllers: 0, inputMasks: 16384, rosettaFocus: false, shortcutCases: 30, rosettaKeys: true, wheelCases: 240, rosettaScroll: true, mice: 1, keyboards: 0, otherHid: 1, id: home },
      graphics: { mesh: false, shaderModel: '5.1', profile: 'D3DMetal', framePixels: 233576,
        present: true, frames: 4, meshLinked: true, indirectMode: home, wine: 1, driver: home },
    }
    if (inputs[stage]) result.stdout = 'Guest test passed.'
    if (inputs[stage]) result.stdout = 'Guest facts: ' + JSON.stringify(inputs[stage]) + '\r\n' + result.stdout
    if (stage === 'graphics') {
      result.status = 1
      result.stdout = result.stdout.split('\r')[0]
    }
    if (stage === 'runtime') result.stdout = 'Guest facts: {bad}\nGuest test passed.'
  })
  assert.equal(report.ok, false)
  assert.equal(report.steps['Wine graphics'], 'fail')
  assert.equal(report.steps['Wine runtime'], 'fail')
  assert.equal(report.steps['Wine memory'], 'pass')
  assert.equal(report.steps['Wine devices'], 'pass')
  assert.deepEqual(report.guest.graphics, { mesh: false, shaderModel: '5.1', profile: 'D3DMetal',
    framePixels: 233576, present: true, frames: 4, meshLinked: true })
  assert.deepEqual(report.guest.memory, { pageBytes: 16384, aliases: true, partialCommit: true, stores: 34, wideStores: 99, clears: 12, writeBacks: 20, pressureChecks: 8 })
  assert.equal(report.guest.devices.controllers, 0)
  assert.equal(report.guest.devices.inputMasks, 16384)
  assert.equal(report.guest.devices.rosettaFocus, false)
  assert.equal(report.guest.devices.shortcutCases, 30)
  assert.equal(report.guest.devices.rosettaKeys, true)
  assert.equal(report.guest.devices.rosettaScroll, true)
  assert.equal(report.guest.devices.wheelCases, 240)
  assert.deepEqual(filterFacts('devices', { inputMasks: 16385, rosettaFocus: 'private' }), {})
  assert.ok(!JSON.stringify(report).includes(home))
})

test('rejects duplicate facts and a nonzero exit even with a success marker', t => {
  const { report } = fixture(sandbox(t), true, (result, tool, [action, stage]) => {
    if (action !== '--test-layer') return
    if (stage === 'devices') result.stdout = 'Guest facts: {"controllers":4}\n'.repeat(2) + result.stdout
    if (stage === 'graphics') {
      result.status = 1
      result.stdout = 'Guest facts: {"mesh":true}\nGuest test passed.'
    }
  })
  assert.deepEqual(report.guest, { memory: memoryFacts, graphics: { mesh: true } })
  assert.equal(report.steps['Wine graphics'], 'fail')
  assert.equal(report.steps['Wine devices'], 'fail')
  assert.deepEqual(filterFacts('constructor', {}), {})
  const verified = { emulatedAtomics64: true, typedAtomics64: false, heapAtomics64: true, atomicTexels: 24, atomicReturns: 512,
    mipViews: 4, explicitMip: true, rayWords: 4781, rayPasses: 7, rayMode: 'hardware' }
  assert.deepEqual(filterFacts('graphics', verified), verified)
  const usage = { memoryQuery: true, localBudgetMiB: 0, localUsageIncreased: false,
    trackedHeaps: true, releasedHeaps: false, budgetCases: 4 }
  assert.deepEqual(filterFacts('graphics', usage), usage)
  assert.deepEqual(filterFacts('graphics', { memoryQuery: 'false', localBudgetMiB: -1,
    trackedHeaps: 'private', releasedHeaps: 1, budgetCases: 3 }), {})
  assert.deepEqual(filterFacts('graphics', { queueRecovery: true }), { queueRecovery: true })
  assert.deepEqual(filterFacts('graphics', { queueRecovery: 'true' }), {})
  const rgb = { rgbWords: 4992, rgbCases: 13 }
  assert.deepEqual(filterFacts('graphics', { meshWeights: 'true', meshWeightPixels: 33152 }), {})
  assert.deepEqual(filterFacts('graphics', { geometryWeights: 1, indexedWeightPixels: 33023 }), {})
  assert.deepEqual(filterFacts('graphics', rgb), rgb)
  assert.deepEqual(filterFacts('graphics', { rgbWords: 4991, rgbCases: '13' }), {})
  const library = { libraryWords: 64, libraryPixels: 33153 }
  assert.deepEqual(filterFacts('graphics', library), library)
  assert.deepEqual(filterFacts('graphics', { libraryWords: 63, libraryPixels: '33153' }), {})
  const tiles = { tileTier: 2, tileWords: 262144 }
  assert.deepEqual(filterFacts('graphics', tiles), tiles)
  assert.deepEqual(filterFacts('graphics', { tileTier: 1, tileWords: '262144' }), {})
  const groups = { indirectGroups: 259200, groupParts: 4 }
  assert.deepEqual(filterFacts('graphics', groups), groups)
  assert.deepEqual(filterFacts('graphics', { indirectGroups: 259201, groupParts: '4' }), {})
  const gradients = { gradientValues: 384, gradientPrograms: 12 }
  assert.deepEqual(filterFacts('graphics', gradients), gradients)
  assert.deepEqual(filterFacts('graphics', { gradientValues: 256, gradientPrograms: 8 }), { gradientValues: 256, gradientPrograms: 8 })
  assert.deepEqual(filterFacts('graphics', { gradientValues: 383, gradientPrograms: '12' }), {})
  const gather = { gatherValues: 512, gatherPrograms: 4 }
  assert.deepEqual(filterFacts('graphics', gather), gather)
  assert.deepEqual(filterFacts('graphics', { gatherValues: 511, gatherPrograms: '4' }), {})
  const samples = { sampleValues: 416, samplePrograms: 13 }
  assert.deepEqual(filterFacts('graphics', samples), samples)
  assert.deepEqual(filterFacts('graphics', { sampleValues: 415, samplePrograms: '13' }), {})
  const volume = { volumeTexels: 16384, volumeWrites: 4, volumeSplit: false }
  assert.deepEqual(filterFacts('graphics', volume), volume)
  assert.deepEqual(filterFacts('graphics', { volumeTexels: 4096, volumeWrites: 2, volumeSplit: 'true' }), {})
  const software = { dxr11: false, rayMode: 'software', softwareRays: 64, rayResults: 768 }
  assert.deepEqual(filterFacts('graphics', software), software)
  assert.deepEqual(filterFacts('graphics', { softwareRays: 63, rayResults: '768' }), {})
  assert.deepEqual(filterFacts('graphics', { atomicTexels: 23, atomicReturns: '512', mipViews: 3, rayWords: 4780, rayPasses: '7', rayMode: 'private' }), {})
  assert.deepEqual(filterFacts('devices', { controllers: -1, xinput: 'false', rawInput: null, channels: Infinity }), {})
  assert.deepEqual(filterFacts('graphics', { indirectMode: ['parallel'], framePixels: 0, shaderModel: '6.6\nbad' }), {})
})

test('spatial deferrals stay bounded and the room deadline survives comparison', () => {
  for (const n of [0, 8, 9, 96]) {
    const fields = { fullBufferEvents: n, longestDeferralRun: n, stopStage: 'room' }
    assert.deepEqual(filterFacts('spatial', fields), fields)
  }
  for (const n of [97, 1.2, -1, '1', ['3']]) {
    assert.deepEqual(filterFacts('spatial', { fullBufferEvents: n, longestDeferralRun: n, stopStage: 'unknown' }), {})
  }
})

test('only consistent native retry receipts pass and mixer differences are visible', t => {
  const run = (counts, stereo = false) => fixture(sandbox(t), true, (r, _, args) => {
    if (args[1] !== 'spatial') return
    r.stdout = r.stdout.replace('"objects":2', '"objects":2,' + JSON.stringify(counts).slice(1, -1))
    if (stereo) r.stdout = r.stdout.replace('"stereoMix":false', '"stereoMix":true,"written":12288')
      .replace('23040', '12288').replace('"maxFrames":480', '"maxFrames":256')
  }, undefined, false, false, false, false, true).report
  const good = { retryAttempts: 5, retrySuccesses: 4, fullBufferEvents: 2, longestDeferralRun: 1 }
  const a = run(good)
  assert.equal(a.steps['Wine spatial'], 'pass')
  assert.equal(a.guest.spatial.retrySuccesses, 4)
  for (const invalid of [
    { retryAttempts: 1 }, { retrySuccesses: 0 }, { ...good, retryAttempts: 3 },
    { ...good, retryAttempts: 7 }, { ...good, retrySuccesses: 49 }, { ...good, retryAttempts: 145 },
  ]) assert.equal(run(invalid).steps['Wine spatial'], 'fail')
  assert.equal(run(good, true).steps['Wine spatial'], 'fail')
  const b = run({ fullBufferEvents: 0, longestDeferralRun: 0 })
  const output = compare(a, b)
  assert.match(output, /Only one Mac reported Wine spatial retries/)
  assert.match(output, /Mac A completed spatial playback/)
  assert.match(output, /Updates recovered by retry \| 4 \| —/)
  b.guest.spatial.stereoMix = true
  assert.match(compare(a, b), /different mixers/)
  b.guest.spatial.stopStage = 'room'
  assert.match(compare(a, b), /Mac B ran out of time/)
})

test('only known graphics providers can appear in comparisons', () => {
  for (const label of ['D3DMetal', 'vkd3d', 'DXVK', 'DXMT', 'Wine', 'Apple', 'Microsoft', 'absent', 'unknown']) {
    const fields = { d3d12Provider: label, d3d12CoreProvider: label, dxgiProvider: label }
    assert.deepEqual(filterFacts('graphics', fields), fields)
  }
  assert.deepEqual(filterFacts('graphics', { d3d12Provider: 'Apple Inc.', d3d12CoreProvider: 'DXMT.dll', dxgiProvider: ['Wine'] }), {})
})

test('runtime facts never copy build suffixes, host names or custom CPU strings', () => {
  const facts = { wineVersion: '11.0.1', wineHost: 'Darwin', translationHint: 'VirtualApple', rosettaPath: true }
  assert.deepEqual(filterFacts('runtime', facts), facts)
  for (const wineVersion of ['11.0+build', '-1.2', '0.1', '15.0\\n', '11.0.1.2', '100.1', 11]) {
    assert.deepEqual(filterFacts('runtime', { wineVersion, wineHost: 'private', translationHint: 'private', rosettaPath: 1 }), {})
  }
})

test('compare sequential transfers and distinguish zero from unavailable without echoing free text', t => {
  const home = sandbox(t)
  const { report: a } = fixture(home, true)
  a.modified = false
  a.kitGuest = 'debug'
  a.hardware.chip = 'M2 Pro'
  a.guest = { devices: { controllers: 0, xinput: true }, graphics: { profile: 'D3DMetal', mesh: false,
    meshFallback: true, meshReplayPixels: 33153, meshWeights: true, meshWeightPixels: 33153,
    geometryWeights: true, indexedWeightPixels: 33024, meshArgumentWords: 288, indirectMeshPixels: 33153 } }
  Object.assign(a.guest.graphics, { d3d12Provider: 'vkd3d', d3d12CoreProvider: 'absent', dxgiProvider: 'DXVK' })
  a.guest.runtime = { wineVersion: '11.0', wineHost: 'Darwin', translationHint: 'VirtualApple', rosettaPath: true }
  const b = structuredClone(a)
  b.guest.runtime = { wineVersion: home, wineHost: home, translationHint: 'CrossArch', rosettaPath: false }
  b.hardware.chip = 'M5 Pro'
  b.guest.devices = { xinput: false }
  b.guest.graphics = { mesh: true, profile: 'Default', shaderModel: home, d3d12Provider: 'unknown', dxgiProvider: home }
  b.kitGuest = 'release'
  b.checkout = 'c'.repeat(40)
  b.rosettaRequested = true
  b.steps[home] = 'pass'
  b.steps['Wine devices'] = home
  b.steps['Transfer 2'] = 'fail'
  b.transfer.runs[3].p95 = 0
  b.hardware.macOS = '15.2 | ' + home
  b.hardware.sampleCounts = [1, 2, 4, home]
  b.hardware.memoryMiB = [7]
  const output = compare(a, b)
  assert.ok(output.includes('Chip | M2 Pro | M5 Pro |'))
  assert.ok(output.includes('Wine version | 11.0 | — |'))
  assert.ok(output.includes('Translator hint | VirtualApple | CrossArch |'))
  assert.ok(output.includes('Rosetta path selected | yes | no |'))
  assert.ok(output.includes('Connected XInput slots | 0 | — |'))
  assert.ok(output.includes('XInput available | yes | no |'))
  assert.ok(output.includes('Mac A selected D3DMetal but a loaded D3D12 library reports vkd3d'))
  assert.ok(output.includes('D3D12 library hint | vkd3d | unknown |'))
  assert.ok(output.includes('D3D12 Core library hint | absent | — |'))
  assert.ok(output.includes('DXGI library hint | DXVK | — |'))
  assert.ok(output.includes('Mesh shaders | no | yes |'))
  assert.ok(output.includes('Compute mesh pixels matched | 33153 |'))
  assert.ok(output.includes('Compute mesh fallback | yes |'))
  assert.ok(output.includes('Indexed triangle weight pixels matched | 33024 |'))
  assert.ok(output.includes('Vertex triangle weight fallback enabled | yes |'))
  assert.ok(output.includes('Indirect mesh words matched | 288 |'))
  assert.ok(output.includes('Indirect mesh pixels matched | 33153 |'))
  assert.ok(output.includes('Transfer 1 (ns) | 500 / 950 / 990 / 1000 | 500 / 950 / 990 / 1000 |'))
  for (const n of [2, 4]) assert.ok(output.includes('Transfer ' + n + ' (ns) | 500 / 950 / 990 / 1000 | — |'))
  for (const note of ['Source revisions', 'guest builds', 'Different checks', 'Graphics profiles differ']) {
    assert.ok(output.includes(note))
    assert.ok(!compare(a, a).includes(note))
  }
  assert.ok(!output.includes(home))
  assert.throws(() => compare({}, {}), /summaries/)
})

test('launcher reports distinguish skipped graphics, cancellation and CLI timing coverage', t => {
  const home = sandbox(t)
  const { report: cli } = fixture(home, true)
  const launcher = {
    source: 'launcher', launcherVersion: '2.2.2', cancelled: false, guestRequested: true,
    graphicsRequested: false, steps: { 'App signature': 'pass', 'Texture transfer': 'pass', 'Packed lighting': 'fail' },
    guest: { devices: { inputMasks: 16384, controllers: 0 } }
  }
  const stopped = { ...launcher, cancelled: true, launcherVersion: home, graphicsRequested: true }
  const text = compare(launcher, stopped)
  assert.ok(text.includes('Launcher version | 2.2.2 | —'))
  assert.ok(text.includes('Texture transfer | pass | pass'))
  assert.ok(text.includes('Packed lighting | fail | fail'))
  assert.ok(text.includes('A run was stopped.'))
  assert.ok(text.includes('Different checks were requested'))
  assert.ok(!text.includes(home) && !text.includes('p95'))
  assert.ok(compare(cli, launcher).includes('skips transfer timing runs'))
  assert.ok(compare(launcher, { ...stopped, ok: false, steps: {} }).includes('A run was stopped.'))
  assert.throws(() => compare(launcher, { ...launcher, ok: false, steps: {} }))
})

test('comparison CLI reads regular summaries only and never prints filenames or parse errors', t => {
  const home = sandbox(t)
  const { report } = fixture(home, false)
  const file = join(home, 'summary.json')
  writeFileSync(file, JSON.stringify(report))
  const run = path => spawnSync(process.execPath, ['tools/macos/compare.mjs', file, path], { encoding: 'utf8' })
  assert.deepEqual(readSummary(file), report)
  assert.equal(run(file).stdout, compare(report, report) + '\n')
  const link = join(home, 'link')
  const malformed = join(home, 'malformed')
  const oversized = join(home, 'large')
  symlinkSync(file, link)
  writeFileSync(malformed, home)
  writeFileSync(oversized, 'x'.repeat(131073))
  for (const path of [link, home, malformed, oversized, join(home, 'absent')]) {
    const result = run(path)
    assert.equal(result.status, 1)
    assert.equal(result.stdout, '')
    assert.match(result.stderr, /Could not compare/)
    assert.ok(!result.stderr.includes(home))
  }
})

test('memory checks require split stores and all the simulated pressure transitions', t => {
  for (const field of ['"pressureChecks":8', '"wideStores":99', '"partialCommit":true']) {
    const { report } = fixture(sandbox(t), true, (r, tool, [, stage]) => {
      if (stage === 'memory') r.stdout = r.stdout.replace(field, '"ignored":1')
    })
    assert.equal(report.steps['Wine memory'], 'fail')
    assert.equal(report.steps['Wine devices'], 'pass')
  }
})

test('only a complete image test proves the guest loader is available', t => {
  assert.throws(() => verify({ home: sandbox(t), loader: true }), /--wine/)
  const { report } = fixture(sandbox(t), true, (result, tool, [, name]) => {
    if (name === 'loader') result.stdout = 'Guest facts: {"workers":4,"afterUnload":true,"reportPairs":255}\nGuest test passed.'
  }, undefined, false, false, true)
  assert.equal(report.steps['Wine loader'], 'fail')
  assert.equal(report.steps['Wine memory'], 'pass')
  assert.equal(report.ok, false)
})

test('guest file success needs native readback of both full files', t => {
  assert.throws(() => verify({ home: sandbox(t), files: true }), /--wine/)
  for (const facts of [{ bytesPerFile: 131109 }, { hostVerified: true, bytesPerFile: 65536 }]) {
    const { report } = fixture(sandbox(t), true, (result, tool, [, name]) => {
      if (name === 'files') {
        result.stdout = 'Guest facts: ' + JSON.stringify({ ...facts, path: 'private' }) + '\nGuest test passed.'
      }
    }, undefined, false, false, false, true)
    assert.equal(report.steps['Wine files'], 'fail')
    assert.equal(report.steps['Wine memory'], 'pass')
    assert.equal(report.ok, false)
    assert.ok(!JSON.stringify(report).includes('private'))
  }
})

test('Apple gamepad checks need both a host snapshot and the full stream', t => {
  assert.throws(() => verify({ home: sandbox(t), gamepads: true }), /--wine/)
  const kit = stagedKit(t)
  writeKit(kit, '3'.repeat(40), false, 'debug')
  for (const missing of ['nativePads', 'snapshot', 'slots', 'packets', 'hapticPads', 'motorReplies', 'hostVerified', 'overcount']) {
    const { report } = fixture(sandbox(t), true, (result, tool, [, name]) => {
      if (name !== 'gamepads') return
      const facts = { nativePads: 0, snapshot: true, slots: 4, packets: 32, hapticPads: 0, motorReplies: 32, hostVerified: true, name: 'private' }
      if (missing === 'overcount') facts.hapticPads = 1
      else delete facts[missing]
      result.stdout = 'Guest facts: ' + JSON.stringify(facts) + '\nGuest test passed.'
    }, kit)
    assert.equal(report.steps['Wine gamepads'], 'fail')
    assert.equal(report.ok, false)
    assert.ok(!JSON.stringify(report).includes('private'))
  }
})
