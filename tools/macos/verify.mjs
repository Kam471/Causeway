// No package install or build here. Measure a previously built native app,
// keep raw logs private, and use the same guest actions as the launcher.
import { checkKit } from './kit.mjs'
import { filterFacts } from './compare.mjs'
import { spawnSync } from 'node:child_process'
import {
  appendFileSync, existsSync, lstatSync, mkdirSync, mkdtempSync, realpathSync, writeFileSync,
} from 'node:fs'
import { homedir } from 'node:os'
import { dirname, isAbsolute, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

const here = fileURLToPath(import.meta.url)
const checkout = resolve(dirname(here), '../..')
const warmup = 32
const samples = 1000
const write = (file, data) => writeFileSync(file, data, { flag: 'wx', mode: 0o600 })

function outsideSource(dir) {
  for (let path = dir; ; path = dirname(path)) {
    if (existsSync(join(path, '.larp-root'))) throw new Error('Keep test results outside the source tree.')
    if (path === dirname(path)) return
  }
}

export function newFolder(home) {
  if (!isAbsolute(home)) throw new Error('Expected an absolute home folder.')
  let dir = realpathSync(home)
  outsideSource(dir)
  for (const component of ['Library', 'Logs', 'Causeway']) {
    dir = join(dir, component)
    const entry = lstatSync(dir, { throwIfNoEntry: false })
    if (!entry) mkdirSync(dir, { mode: 0o700 })
    else if (!entry.isDirectory()) throw new Error('A log folder is a link or a non-directory.')
    outsideSource(dir)
  }
  return mkdtempSync(join(dir, 'check-'))
}

// Extract known fields only. Never put command lines, paths, log excerpts
// or arbitrary system strings in the shareable part of the report.
export function hardware(text) {
  const number = expression => Number(expression.exec(text)?.[1]) || null
  return {
    macOS: /^macOS (\d+(?:\.\d+){0,2}) ·/m.exec(text)?.[1] ?? null,
    chip: / · Apple (M\d+(?: Pro| Max| Ultra)?(?: \(Virtual\))?) ·/.exec(text)?.[1] ?? null,
    logicalCPUs: number(/ · (\d+) logical CPUs/),
    memoryMiB: number(/ · (\d+) MiB RAM/),
    appleGPUFamily: number(/ · Apple GPU family (\d+)/),
    recommendedMiB: number(/Recommended working set (\d+) MiB/),
    maxBufferMiB: number(/Max buffer (\d+) MiB/),
    sampleCounts: Array.from((/ · Samples (.+)$/m.exec(text)?.[1] ?? '').matchAll(/\b(1|2|4|8|16)×/g), m => Number(m[1])),
    bcTextures: /BC textures available/.test(text),
    rayTracingAPI: /Metal ray tracing API available/.test(text),
  }
}

// Call only after xtask has validated the CSV order, patterns, count and units.
export function summarize(csv) {
  const rows = csv.trimEnd().split(/\r?\n/).slice(1)
  if (rows.length !== 1 + warmup + samples) throw new Error('Wrong warmup count')
  const values = rows.slice(1 + warmup).map(row => Number(row.split(',')[3]))
  if (!values.every(v => Number.isSafeInteger(v) && v > 0)) throw new Error('Invalid duration')
  values.sort((a, b) => a - b)
  const rank = p => values[Math.ceil(values.length * p / 100) - 1]
  return { p50: rank(50), p95: rank(95), p99: rank(99), max: values.at(-1) }
}

function invoke(cwd, file, args, env) {
  // The launcher enforces a shorter timeout on the Wine child by process ID.
  return spawnSync(file, args, {
    cwd, encoding: 'utf8', timeout: 180_000, maxBuffer: 2 ** 20,
    stdio: ['ignore', 'pipe', 'pipe'], env,
  })
}

function checkoutInfo(call, env) {
  const revision = call('/usr/bin/git', ['rev-parse', '--verify', 'HEAD'], env)
  const head = revision.stdout?.trim()
  const state = call('/usr/bin/git', ['status', '--porcelain'], env)
  return {
    revision: revision.status === 0 && /^[a-f0-9]{40}$/.test(head) ? head : null,
    modified: state.status === 0 ? Boolean(state.stdout) : null,
  }
}

export function verify({ home, wine, rosetta = false, audio = false, spatial = false, loader = false, files = false, gamepads = false, kit, call = invoke.bind(null, kit ?? checkout), print = console.log }) {
  if (gamepads && !wine) throw new Error('Use --gamepads with --wine and a saved guest profile.')
  if (files && !wine) throw new Error('Use --files with --wine and a saved guest profile.')
  if (loader && !wine) throw new Error('Use --loader with --wine and a saved guest profile.')
  if (spatial && !wine) throw new Error('Use --spatial with --wine and a saved guest profile.')
  if (audio && !wine) throw new Error('Use --audio with --wine and a saved guest profile.')
  const metadata = kit ? checkKit(kit) : null
  const dir = newFolder(home)
  const app = kit ? join(kit, 'Causeway.app') : join(checkout, 'launcher/src-tauri/target/release/bundle/macos/Causeway.app')
  const launcher = join(app, 'Contents/MacOS/causeway')
  const cli = kit ? join(kit, 'Tools/larp') : join(checkout, 'target/release/larp')
  const validator = kit ? join(kit, 'Tools/xtask') : join(checkout, 'target/debug/xtask')
  const clean = { ...process.env }
  for (const key of Object.keys(clean)) {
    if (/^(LARP_|RUST_LOG$|CFFIXED_USER_HOME$)/i.test(key)) delete clean[key]
  }
  const source = metadata ?? checkoutInfo(call, clean)
  const report = {
    checkout: source.revision, modified: source.modified, kitGuest: source.guest ?? null,
    gamepadsRequested: Boolean(wine && (kit || gamepads)),
    filesRequested: Boolean(wine && (kit || files)),
    loaderRequested: Boolean(wine && (kit || loader)),
    guestRequested: wine, graphicsRequested: wine, rosettaRequested: rosetta, audioRequested: audio, spatialRequested: spatial, steps: {}, hardware: null, indexedCases: null, generatedCases: null, compositedPixels: null, sampleValues: null, gradientValues: null, guest: {},
    transfer: { warmup, samples, unit: 'ns', runs: [] },
  }
  print('Private results in ' + dir)
  const local = data => appendFileSync(join(dir, 'diagnostics.log'), data, { mode: 0o600 })
  function step(label, file, args, { env = clean, trace = false, partial = false, accept = () => true } = {}) {
    const result = call(file, args, env)
    const { stdout = '', stderr = '', error, status } = result
    local(`\n[${label}] exit ${status}\n` + (trace ? '' : stdout) + (stderr || '') + (error?.message || ''))
    let ok = !error && status === 0
    if (ok || partial) {
      try { ok = accept(stdout || '') && ok } catch (e) { ok = false; local('\n' + e.message + '\n') }
    }
    report.steps[label] = ok ? 'pass' : 'fail'
    print(`${ok ? 'PASS' : 'FAIL'}  ${label}`)
    return ok
  }

  const signature = step('App signature', '/usr/bin/codesign', ['--verify', '--deep', '--strict', app])
  const armApp = step('App architecture', '/usr/bin/lipo', [launcher, '-verify_arch', 'arm64'])
  const armCLI = step('CLI architecture', '/usr/bin/lipo', [cli, '-verify_arch', 'arm64'])
  if (signature && armApp) {
    const empty = join(dir, 'empty-home')
    mkdirSync(empty, { mode: 0o700 })
    step('Empty profile', launcher, ['--dry-run'], {
      env: { ...clean, HOME: empty },
      accept: text => text.includes('Test layer unavailable.') && text.includes('Play unavailable.'),
    })
    step('Packaged Metal checks', launcher, ['--metal-check'], {
      accept: text => text.includes('Offscreen draw') && text.includes('indexed render cases matched') &&
        text.includes('20992 composited pixels matched across 7 passes.') &&
        text.includes('416 sample offset values matched across 13 cases. 384 gradient values matched across 12 cases.') && text.includes('Texture uploads and sampling'),
    })
  }
  if (armCLI) {
    step('Offline shaders', cli, ['shader-check'], {
      accept: text => text.trim() === 'Offline shaders: 67 synthetic programs checked.',
    })
    step('Hardware', cli, ['metal-info'], { accept(text) {
      report.hardware = hardware(text)
      return text.includes('Unified memory ') && !text.includes('No default Metal device')
    } })
    step('Draw', cli, ['metal-draw'], { accept: text => text.includes('Both render passes matched') })
    step('Indexed rendering', cli, ['metal-render'], { accept(text) {
      const count = /^(4|8|12|16) indexed render cases matched\b/m.exec(text)
      if (!count) return false
      report.indexedCases = Number(count[1])
      print('Matched ' + report.indexedCases + ' indexed render cases')
      return true
    } })
    step('GPU-generated draws', cli, ['metal-render', '--gpu'], { accept(text) {
      const count = /^(4|8|12|16) GPU-generated indexed render cases matched\b/m.exec(text)
      if (!count) return false
      report.generatedCases = Number(count[1])
      print('Matched ' + report.generatedCases + ' GPU-generated indexed render cases')
      return report.indexedCases === null || report.generatedCases === report.indexedCases
    } })
    step('UI composition', cli, ['metal-render', '--planes'], { accept(text) {
      if (text.trim() !== '20992 composited pixels matched across 7 passes.') return false
      report.compositedPixels = 20992
      return true
    } })
    step('Packed lighting', cli, ['metal-textures', '--lighting'], {
      accept: text => text.trim() === '24192 packed light texels matched across 3 mips and 3 writes.',
    })
    step('Sample offsets', cli, ['metal-textures', '--sampling'], { accept(text) {
      if (text.trim() !== '416 sample offset values matched across 13 cases. 384 gradient values matched across 12 cases.') return false
      report.sampleValues = 416
      report.gradientValues = 384
      return true
    } })
    step('Textures', cli, ['metal-textures'], { accept: text => text.includes('subresources matched') })
    let baseline
    for (let run = 1; run <= 4; run++) {
      const csv = join(dir, `transfer-${run}.csv`)
      step(`Transfer ${run}`, cli, ['metal-check', '--warmup', String(warmup), '--samples', String(samples), '--csv'], {
        trace: true,
        accept(output) {
          write(csv, output)
          const args = ['metal-csv', csv, '--samples', String(samples)]
          if (baseline) args.push('--baseline', baseline)
          const check = call(validator, args, clean)
          local((check.stdout || '') + (check.stderr || '') + (check.error?.message || ''))
          if (check.error || check.status !== 0) return false
          report.transfer.runs.push({ run, ...summarize(output) })
          baseline ??= csv
          return true
        },
      })
    }
  }
  if (rosetta) {
    // Never request translation during a native-only check. This is the
    // same AVX request as the launcher's explicit D3DMetal profile.
    const tool = kit ? join(kit, 'Tools/rosetta') : join(checkout, 'target/macos/rosetta')
    const signed = step('Rosetta tool signature', '/usr/bin/codesign', ['--verify', '--strict', tool])
    const x64 = step('Rosetta tool architecture', '/usr/bin/lipo', [tool, '-verify_arch', 'x86_64'])
    if (signed && x64) {
      step('Rosetta arithmetic', tool, [], {
        env: { ...clean, ROSETTA_ADVERTISE_AVX: '1' },
        accept: text => text.includes('Rosetta: translated x86_64 process confirmed.') &&
          text.includes('CPU: x86-64-v3 arithmetic matched.'),
      })
    }
  }
  if (signature && armApp && wine) {
    const actions = ['paths', 'runtime']
    if (report.loaderRequested) actions.push('loader')
    if (report.filesRequested) actions.push('files')
    actions.push('memory', 'devices')
    if (report.gamepadsRequested) actions.push('gamepads')
    if (audio) actions.push('audio')
    if (spatial) actions.push('spatial')
    actions.push('graphics')
    for (const name of actions) {
      step('Wine ' + name, launcher, ['--test-layer', name], {
        // Failed guest checks can still report capabilities and readbacks.
        // A structured result alone is never a successful exit.
        partial: true,
        accept(text) {
          const lines = text.trim().split(/\r?\n/)
          if (lines[0].startsWith('Guest facts: ')) {
            const line = lines.shift()
            if (line.length > 4096 || lines.length > 1 || lines[0]?.startsWith('Guest facts: ')) return false
            const facts = filterFacts(name, JSON.parse(line.slice('Guest facts: '.length)))
            if (Object.keys(facts).length) report.guest[name] = facts
          }
          if (name === 'graphics') {
            const g = report.guest.graphics
            if (g?.scaledUiPixels !== 2304 || g.fractionalUiPixels !== 4608 || g.centredUiPixels !== 2560 || g.hdrUiPixels !== 2304) return false
            if (g.lightCopyTexels !== 24192 || !g.lightPath) return false
            if (g.lightPath === 'cast' ? g.lightCastTexels !== 24192 : g.lightCastTexels !== undefined) return false
            if (g.lightPath === 'forced' && g.profile !== 'D3DMetal') return false
            for (const depth of ['d24', 'd32']) {
              for (const path of ['Shader', 'Copy']) {
                for (const pass of ['Clear', 'Upload', 'Clone']) {
                  if (g?.[depth + path + pass] !== true) return false
                }
              }
            }
          }
          if (name === 'memory') {
            const m = report.guest.memory
            if (!m?.aliases || !m.partialCommit || !m.pageBytes || m.stores !== 34 ||
                m.wideStores !== 99 || m.clears !== 12 || m.writeBacks !== 20 ||
                m.pressureChecks !== 8) return false
          }
          if (name === 'spatial') {
            const s = report.guest.spatial
            if (s?.objects !== 2 || s.stopStage || s.sampleHz !== 48000 || s.updates !== 48 ||
                !s.maxFrames || !s.frames || s.frames > s.maxFrames * s.updates ||
                typeof s.stereoMix !== 'boolean' || typeof s.outputRecovery !== 'boolean' ||
                ((s.outputRecovery || s.bufferRestart) && !s.stereoMix)) return false
            if (s.retryAttempts !== undefined || s.retrySuccesses !== undefined) {
              if (s.stereoMix || s.retryAttempts === undefined || s.retrySuccesses === undefined ||
                  s.retrySuccesses > s.retryAttempts ||
                  s.retryAttempts - s.retrySuccesses > (s.fullBufferEvents ?? 0)) return false
            }
            if (s.stereoMix && (s.maxFrames !== 256 || s.frames !== 12288 ||
                s.written !== s.frames)) return false
          }
          if (name === 'devices') {
            const d = report.guest.devices
            if (d?.shortcutCases !== 30 || d.inputMasks !== 16384 ||
                d.wheelCases !== 240 || typeof d.rosettaScroll !== 'boolean' ||
                typeof d.rosettaFocus !== 'boolean' || typeof d.rosettaKeys !== 'boolean') return false
          }
          if (name === 'gamepads') {
            const p = report.guest.gamepads
            if (!p?.snapshot || p.slots !== 4 || p.packets !== 32 || p.nativePads == null ||
                p.motorReplies !== 32 || !p.hostVerified || p.hapticPads == null || p.hapticPads > p.nativePads) return false
          }
          if (name === 'files' && (report.guest.files?.bytesPerFile !== 131109 || !report.guest.files.hostVerified)) return false
          if (name === 'loader' && (report.guest.loader?.workers !== 4 || !report.guest.loader.afterUnload || report.guest.loader.reportPairs !== 256)) return false
          return lines.length === 1 && lines[0] === 'Guest test passed.'
        },
      })
    }
  }
  report.ok = Object.values(report.steps).every(status => status === 'pass')
  write(join(dir, 'summary.json'), JSON.stringify(report, null, 2) + '\n')
  print('Review summary.json before sharing. Keep diagnostics.log and Wine logs private.')
  return report
}

if (process.argv[1] && realpathSync(process.argv[1]) === here) {
  const args = process.argv.slice(2)
  if (new Set(args).size !== args.length || args.some(arg => !['--kit', '--wine', '--rosetta', '--audio', '--spatial', '--loader', '--files', '--gamepads'].includes(arg))) {
    console.log('Usage: node tools/macos/verify.mjs [--rosetta] [--wine [--loader] [--files] [--gamepads] [--audio] [--spatial]] or node Tools/verify.mjs --kit [--rosetta] [--wine [--audio] [--spatial]]')
    console.log('Tests an Apple Silicon build. --rosetta checks x64 translation. --wine uses the saved guest profile. --loader tests image loading. --files tests data and cache access. --gamepads checks Apple input and silent motor replies. All three run with --kit --wine. --audio checks silent playback. --spatial checks static audio objects with silence.')
    process.exitCode = args.length === 1 && args[0] === '--help' ? 0 : 2
  } else if (process.platform !== 'darwin' || process.arch !== 'arm64') {
    console.error('Use native arm64 Node on an Apple Silicon Mac.')
    process.exitCode = 1
  } else {
    try {
      const kit = args.includes('--kit') ? resolve(dirname(here), '..') : undefined
      const result = verify({ home: homedir(), wine: args.includes('--wine'),
        gamepads: args.includes('--gamepads'), files: args.includes('--files'), loader: args.includes('--loader'), rosetta: args.includes('--rosetta'), audio: args.includes('--audio'), spatial: args.includes('--spatial'), kit })
      process.exitCode = result.ok ? 0 : 1
    } catch (error) {
      console.error(error.message)
      process.exitCode = 1
    }
  }
}
