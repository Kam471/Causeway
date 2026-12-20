// Check the built Mac page in isolation. No OS dialogs, external requests,
// Windows bridge, Metal device, installed game or Wine process are involved.
import assert from 'node:assert/strict'
import { createRequire } from 'node:module'
import { preview } from 'vite'

const { chromium } = createRequire(import.meta.url)('playwright-core')
const server = await preview({ mode: 'macos', preview: { host: '127.0.0.1', port: 0, open: false } })
let browser
try {
  const url = server.resolvedUrls.local[0]
  browser = await chromium.launch({ headless: true, ...(process.env.PW_CHROME
    ? { executablePath: process.env.PW_CHROME } : { channel: 'chrome' }) })
  const page = await browser.newPage({ viewport: { width: 1040, height: 700 }, colorScheme: 'light' })
  page.setDefaultTimeout(5000)
  const errors = []
  page.on('pageerror', e => errors.push(e.message))
  await page.route('**/*', route => {
    if (route.request().url().startsWith(url)) return route.continue()
    errors.push('external request')
    return route.abort()
  })
  await page.addInitScript(() => {
    const overview = {
      version: 'test', architecture: 'aarch64', rosetta: true,
      hardware: {
        report: 'macOS test · Synthetic CPU · 10 logical CPUs · 16384 MiB RAM\nTest GPU · Apple GPU family 8\nUnified memory yes · Recommended working set 10000 MiB · Max buffer 8000 MiB\nBC textures available · Metal ray tracing API available · Samples 1×, 2×, 4×',
        limits: { cardMib: 6400, streamMib: 3072, workers: 5 },
      },
      resolutions: ['3840x2160', '3440x1440', '2880x1800', '2560x1600', '2560x1440', '1920x1080', '1664x936', '1280x720'],
      languages: [['en', 'English'], ['fr', 'Français']],
      options: { seriesS: false, intro: false, language: null, frameRate: null, upscaler: 'layer',
        controls: { layout: 'auto', throttle: null, triggerKeys: false, flightMouse: false, padWake: false, deadzone: false, hidePointer: false, padMenu: false },
      d3dMetal: false, sharedLimits: false, legacyMemory: false, legacyShaders: false, legacyMesh: false, legacyLink: false, legacyReplay: false, legacyWeights: false, legacyTriangle: false, rayWalks: 'auto', legacyViews: false, legacyRgb32: false, legacyQueue: false, legacyLockRecovery: false, legacyVolume: false, legacySize: false, legacyOffsets: false, lightCopy: false, presentMax: null, legacyAtomics: false, legacyBallot: false, umax: false, legacyStores: false, legacyTls: false, legacyZero: false, legacyClwb: false, splitWide: false, legacyFocus: false, legacyKeys: false, legacyPressure: false, legacyBudget: false, legacyOutput: false, applePads: false, appleRumble: false, backupBeforePlay: false, legacyReports: false, stereoMix: false, legacyAvx: false, resolution: null, borderless: null, rayTracing: null },
      locations: ['game', 'package', 'wine', 'prefix'].map(selection => ({ selection, path: null, problem: 'Choose a path' })),
    }
    let callback, finishChecks
    let checks = { id: 0, running: false, stopping: false, cancelled: false, saved: false, rows: [] }
    let session = { id: 0, action: null, running: false, exit: null, output: '' }
    window.mock = {
      screen: { width: 3024, height: 1964, scale: 2, fit: '2880x1800' },
      pads: [null, null, null, null],
      calls: [], fail: null, cancel: false, invalid: false,
      saves: { slots: [], copies: [], incomplete: 0, message: '' },
      menu: payload => callback({ event: 'mac-action', payload }),
      finish: () => { session = { ...session, running: false, exit: 'Exited with code 7.', output: 'last line' } },
    }
    window.__TAURI_INTERNALS__ = {
      transformCallback: fn => { callback = fn; return 1 },
      invoke: async (name, args = {}) => {
        window.mock.calls.push({ name, args })
        if (window.mock.fail === name) throw new Error('Synthetic failure <img src=x>')
        switch (name) {
          case 'plugin:event|listen': return 1
          case 'mac_screen': return window.mock.screen
          case 'mac_overview':
            overview.backup_override = window.mock.backupOverride ?? null
            overview.fsr_available = !!window.mock.fsrAvailable
            break
          case 'mac_status': return structuredClone(session)
          case 'mac_check_status': return structuredClone(checks)
          case 'mac_run_checks': {
            const { wine, loader, rosetta, audio, graphics } = args.options
            const native = ['App signature', 'Hardware', 'Transfers', 'Offscreen draw',
              'Indexed rendering', 'GPU-generated draws', 'UI composition', 'Packed lighting', 'Texture uploads and sampling']
            if (rosetta) native.push('Rosetta arithmetic')
            const guest = wine ? ['Startup and paths', 'CPU and threads', ...(loader ? ['Image loader'] : []),
              'File access', 'Memory', 'Audio and input', 'Apple controllers',
              ...(audio ? ['Silent playback', 'Spatial audio'] : []), ...(graphics ? ['D3D12 frame'] : [])] : []
            const rows = [...native, ...guest].map((label, i) =>
              ({ label, status: 'pass', guest: i >= native.length, note: '', log: i >= native.length }))
            checks = { ...checks, id: checks.id + 1, saved: false, cancelled: false, stopping: false, rows, options: args.options }
            if (window.mock.holdChecks) {
              checks.running = true
              const current = rows.findIndex(row => row.label === 'Image loader')
              for (const [i, row] of rows.entries()) {
                if (i >= current) row.status = i === current ? 'running' : 'waiting'
                if (i > current) row.log = false
              }
              return new Promise(resolve => { finishChecks = resolve })
            }
            if (window.mock.failedStage) rows.at(-1).status = 'fail'
            if (window.mock.failedStage) rows.at(-1).note = '<b>Sample failure</b>'
            checks.saved = true
            return structuredClone(checks)
          }
          case 'mac_cancel_checks': {
            if (args.id !== checks.id || !checks.running) throw new Error('Stale check')
            for (const row of checks.rows) {
              if (row.status === 'waiting') row.status = 'skipped'
              if (row.status === 'running') row.status = 'stopped'
            }
            checks = { ...checks, running: false, cancelled: true, saved: true }
            finishChecks(structuredClone(checks))
            return structuredClone(checks)
          }
          case 'mac_reveal_report':
            if (args.id !== checks.id || !checks.saved) throw new Error('Wrong report')
            return
          case 'mac_metal': return { device: 'Test device', summary: 'Synthetic transfers\np95 test result' }
          case 'mac_gamepads': return structuredClone(window.mock.pads)
          case 'mac_gamepads_end': return
          case 'mac_test_vibration': return true
          case 'mac_rosetta': return { passed: true, summary: 'Synthetic arithmetic passed.' }
          case 'mac_finder': return
          case 'mac_saves': {
            if (session.running) throw new Error('Access during a session')
            const catalog = window.mock.saves
            const { kind, slot } = args.request
            if (kind === 'backup') catalog.copies.unshift({ id: 'selected', slot, previous: false, time: Date.now(), files: 4, bytes: 1152 })
            catalog.message = kind === 'list' ? '' : kind + ' done'
            return structuredClone(catalog)
          }
          case 'mac_start':
            session = { id: session.id + 1, running: true, action: args.action, exit: null, output: 'loading <b>literal</b>' }
            if (args.action === 'translate') session.progress = { phase: 'Translating shaders', done: 1, total: 3, seconds: 12 }
            if (args.action === 'prepareUsed') session.progress = { phase: 'Reading pipeline list', done: 0, total: 0, seconds: null }
            if (args.action === 'prepareAll') session.progress = { phase: 'Building pipelines', done: 2, total: 8, seconds: 79 }
            return structuredClone(session)
          case 'mac_stop_test':
            if (args.id !== session.id || session.action === 'play') throw new Error('Wrong session')
            session = { ...session, running: false, exit: 'Test stopped.' }
            return structuredClone(session)
          case 'mac_options': overview.options = args.options; break
          case 'mac_new_prefix': {
            const prefix = overview.locations.find(row => row.selection === 'prefix')
            if (prefix.path || overview.locations.find(row => row.selection === 'wine').path !== args.wine) throw new Error('Wrong profile')
            prefix.path = '/Private prefix'
            prefix.problem = null
            break
          }
          case 'mac_choose':
          case 'mac_forget': {
            if (window.mock.cancel) break
            const loc = overview.locations.find(row => row.selection === args.selection)
            const forget = name === 'mac_forget'
            if (args.selection === 'wine') overview.crossover = !forget && !!window.mock.crossover
            loc.path = forget ? null : '/Volume with spaces/' + 'deep/'.repeat(40) + args.selection
            loc.problem = forget ? 'Missing' : window.mock.invalid ? 'Wrong file <b>literal</b>' : null
            break
          }
          default: throw new Error('Unexpected command ' + name)
        }
        return structuredClone(overview)
      },
    }
  })

  const click = selector => page.locator(selector).click()
  const active = selector => page.locator(selector).isEnabled()
  const text = selector => page.locator(selector).textContent()
  const menu = payload => page.evaluate(value => window.mock.menu(value), payload)
  const mock = patch => page.evaluate(patch => Object.assign(window.mock, patch), patch)
  const calls = command => page.evaluate(cmd => window.mock.calls.filter(call => call.name === cmd), command)
  async function fits() {
    const overflow = await page.evaluate(() => ['body', 'main', 'aside', 'section:not([hidden])'].filter(selector => {
      const el = document.querySelector(selector)
      return el.scrollWidth > el.clientWidth + 1 || el.scrollHeight > el.clientHeight + 1
    }))
    assert.deepEqual(overflow, [])
  }

  await page.goto(url + 'macos.html')
  await page.waitForSelector('[data-select=game]')
  assert.equal(await page.locator('[data-select]').count(), 4)
  assert.equal(await active('#launch'), false)
  assert.equal(await active('#check'), false)
  assert.equal(await active('#test-kind'), false)
  assert.equal((await calls('mac_start')).length, 0)
  assert.equal(await page.locator('[data-tauri-drag-region]').count(), 0)
  assert.ok(await page.locator('#coast').evaluate(el => el.complete && el.naturalWidth > 0))
  await fits()
  await page.setViewportSize({ width: 820, height: 560 })
  await page.emulateMedia({ colorScheme: 'dark' })
  await fits()

  await click('[data-page=checks]')
  await fits()
  assert.equal(await active('#checks-wine'), false)
  assert.equal(await active('#checks-run'), true)
  assert.equal((await calls('mac_run_checks')).length, 0)
  await click('#checks-run')
  await page.waitForSelector('#checks-state[data-result=passed]')
  assert.match(await text('#checks-state'), /9 passed/)
  assert.match(await text('#checks-results'), /UI composition/)
  assert.deepEqual((await calls('mac_run_checks'))[0].args.options,
    { wine: false, rosetta: false, audio: false, graphics: false, loader: false })
  await fits()
  await click('#checks-show')
  assert.deepEqual((await calls('mac_reveal_report'))[0].args, { id: 1 })
  await mock({ failedStage: true })
  await click('#checks-rosetta')
  await click('#checks-run')
  await page.waitForSelector('#checks-state[data-result=failed]')
  assert.equal((await calls('mac_run_checks')).at(-1).args.options.rosetta, true)
  assert.match(await text('#checks-results'), /<b>Sample failure/)
  assert.equal(await page.locator('#checks-results b').count(), 0)
  assert.equal((await calls('mac_start')).length, 0)
  await click('#checks-rosetta')
  await fits()
  await mock({ failedStage: false })
  await click('[data-page=play]')
  await mock({ fail: 'mac_metal' })
  await click('#metal')
  await click('#results')
  assert.match(await text('#output'), /Synthetic failure/)
  assert.equal(await page.locator('#output img').count(), 0)
  await click('[data-page=play]')
  await mock({ fail: null })
  await click('#metal')
  await click('#results')
  assert.match(await text('#output'), /p95 test result/)
  assert.match(await text('#console-hint'), /do not measure game FPS/)
  assert.equal((await calls('mac_start')).length, 0)
  await fits()

  await menu('settings')
  await fits()
  await mock({ backupOverride: true })
  await menu('refresh')
  await page.waitForFunction(() => document.querySelector('#backup-before-play').checked)
  assert.equal(await active('#backup-before-play'), false)
  assert.match(await text('#backup-note'), /LARP_APPLE_BACKUP/)
  await page.selectOption('#rate', '40')
  assert.equal((await calls('mac_options')).at(-1).args.options.backupBeforePlay, false)
  assert.equal(await page.isChecked('#backup-before-play'), true)
  await mock({ backupOverride: null })
  await menu('refresh')
  await page.waitForFunction(() => !document.querySelector('#backup-before-play').checked)
  await page.selectOption('#language', 'fr')
  await page.selectOption('#console-model', 's')
  await click('#intro')
  assert.deepEqual((await calls('mac_options')).at(-1).args.options,
    { seriesS: true, language: 'fr', intro: true, frameRate: 40, upscaler: 'layer',
      controls: { layout: 'auto', throttle: null, triggerKeys: false, flightMouse: false, padWake: false, deadzone: false, hidePointer: false, padMenu: false },
      d3dMetal: false, sharedLimits: false, legacyMemory: false, legacyShaders: false, legacyMesh: false, legacyLink: false, legacyReplay: false, legacyWeights: false, legacyTriangle: false, rayWalks: 'auto', legacyViews: false, legacyRgb32: false, legacyQueue: false, legacyLockRecovery: false, legacyVolume: false, legacySize: false, legacyOffsets: false, lightCopy: false, presentMax: null, legacyAtomics: false, legacyBallot: false, umax: false, legacyStores: false, legacyTls: false, legacyZero: false, legacyClwb: false, splitWide: false, legacyFocus: false, legacyKeys: false, legacyPressure: false, legacyBudget: false, legacyOutput: false, applePads: false, appleRumble: false, backupBeforePlay: false, legacyReports: false, stereoMix: false, legacyAvx: false, resolution: null, borderless: null, rayTracing: null })
  assert.equal(await page.inputValue('#upscaler'), 'layer')
  assert.match(await text('#upscaler-note'), /not found/)
  assert.equal(await page.locator('#upscaler optgroup').getAttribute('disabled'), '')
  await page.selectOption('#upscaler', 'game')
  const switched = (await calls('mac_options')).at(-1).args
  assert.equal(switched.previous.upscaler, 'layer')
  assert.equal(switched.options.upscaler, 'game')
  assert.equal(switched.expectedPackage, null)
  await mock({ fsrAvailable: true })
  await menu('refresh')
  await page.waitForFunction(() => !document.querySelector('#upscaler optgroup').disabled)
  await page.selectOption('#upscaler', 'fsrNative')
  assert.match(await text('#upscaler-note'), /Series S will use FSR Quality/)
  await page.selectOption('#upscaler', 'fsrBalanced')
  assert.equal((await calls('mac_options')).at(-1).args.options.upscaler, 'fsrBalanced')
  await mock({ fsrAvailable: false })
  await menu('refresh')
  await page.waitForFunction(() => document.querySelector('#upscaler optgroup').disabled)
  assert.match(await text('#upscaler-note'), /FSR is unavailable/)
  await page.selectOption('#upscaler', 'layer')
  await fits()
  assert.equal(await page.isChecked('#apple-pressure'), true)
  await click('#apple-pressure')
  assert.equal((await calls('mac_options')).at(-1).args.options.legacyPressure, true)
  assert.equal(await page.isChecked('#apple-budget'), true)
  await click('#apple-budget')
  assert.equal((await calls('mac_options')).at(-1).args.options.legacyBudget, true)
  await click('#settings-wine')
  assert.equal(await page.locator('#settings-wine').getAttribute('aria-pressed'), 'true')
  assert.equal(await page.locator('#options').isVisible(), false)
  await fits()
  assert.equal(await page.locator('#runtime-options').isVisible(), false)
  assert.equal(await page.isDisabled('#apple-rumble'), true)
  assert.equal(await page.isChecked('#apple-pads'), false)
  await click('#apple-pads')
  assert.equal((await calls('mac_options')).at(-1).args.options.applePads, true)
  assert.equal(await page.isDisabled('#apple-rumble'), false)
  assert.equal(await page.isChecked('#apple-rumble'), false)
  await click('#apple-rumble')
  assert.equal((await calls('mac_options')).at(-1).args.options.appleRumble, true)
  assert.equal(await page.isChecked('#stereo-mix'), false)
  assert.equal(await page.isDisabled('#follow-output'), true)
  await click('#stereo-mix')
  assert.equal((await calls('mac_options')).at(-1).args.options.stereoMix, true)
  assert.equal(await page.isChecked('#follow-output'), true)
  await click('#follow-output')
  assert.equal((await calls('mac_options')).at(-1).args.options.legacyOutput, true)
  await click('#wine-keyboard')
  await fits()
  assert.equal(await page.inputValue('#controls-layout'), 'auto')
  for (const id of ['throttle', 'flight-mouse', 'trigger-keys']) assert.equal(await active('#' + id), false)
  assert.equal(await page.isChecked('#rosetta-keys'), true)
  await click('#rosetta-keys')
  assert.equal((await calls('mac_options')).at(-1).args.options.legacyKeys, true)
  await page.selectOption('#controls-layout', 'pc')
  await page.selectOption('#throttle', '500')
  await click('#flight-mouse')
  await click('#trigger-keys')
  await page.selectOption('#controls-layout', 'controller')
  assert.equal(await active('#throttle'), false)
  assert.match(await text('#controls-note'), /pointer free/)
  await page.selectOption('#controls-layout', 'standard')
  assert.match(await text('#controls-note'), /standard keyboard/)
  await page.selectOption('#controls-layout', 'pc')
  assert.equal(await page.inputValue('#throttle'), '500')
  await fits()
  await click('#wine-controller')
  await fits()
  for (const id of ['pad-wake', 'pad-deadzone', 'pad-hide', 'pad-menu']) await click('#' + id)
  await click('#wine-runtime')
  await fits()
  assert.equal(await page.locator('#device-options').isVisible(), false)
  assert.equal(await page.isChecked('#wine-reports'), true)
  await click('#wine-reports')
  assert.equal((await calls('mac_options')).at(-1).args.options.legacyReports, true)
  assert.equal(await page.isChecked('#wine-memory'), true)
  await click('#wine-memory')
  assert.equal((await calls('mac_options')).at(-1).args.options.legacyMemory, true)
  assert.equal(await page.isChecked('#wine-shaders'), true)
  assert.equal(await page.isChecked('#wine-tls'), true)
  await click('#wine-tls')
  assert.equal((await calls('mac_options')).at(-1).args.options.legacyTls, true)
  await click('#wine-shaders')
  assert.equal((await calls('mac_options')).at(-1).args.options.legacyShaders, true)
  await click('#settings-rosetta')
  assert.equal(await page.locator('#settings-rosetta').getAttribute('aria-pressed'), 'true')
  assert.equal(await page.locator('#wine-options').isVisible(), false)
  await fits()
  assert.equal(await page.isChecked('#rosetta-stores'), true)
  await click('#rosetta-stores')
  assert.equal((await calls('mac_options')).at(-1).args.options.legacyStores, true)
  assert.equal(await page.isChecked('#rosetta-zero'), true)
  await click('#rosetta-zero')
  assert.equal((await calls('mac_options')).at(-1).args.options.legacyZero, true)
  assert.equal(await page.isChecked('#rosetta-clwb'), true)
  await click('#rosetta-clwb')
  assert.equal((await calls('mac_options')).at(-1).args.options.legacyClwb, true)
  assert.equal(await page.isChecked('#rosetta-wide'), false)
  await click('#rosetta-wide')
  assert.equal((await calls('mac_options')).at(-1).args.options.splitWide, true)
  assert.equal(await page.isChecked('#rosetta-focus'), true)
  await click('#rosetta-focus')
  assert.equal((await calls('mac_options')).at(-1).args.options.legacyFocus, true)
  assert.equal(await page.isChecked('#rosetta-avx'), true)
  await click('#rosetta-avx')
  assert.equal((await calls('mac_options')).at(-1).args.options.legacyAvx, true)
  await click('#settings-metal')
  await fits()
  assert.equal(await page.locator('#settings-metal').getAttribute('aria-pressed'), 'true')
  assert.equal(await page.locator('#wine-options').isVisible(), false)
  assert.equal(await page.locator('#metal-profile-status').textContent(), 'D3DMetal profile off')
  assert.equal(await page.isChecked('#metal-mesh'), true)
  await click('#metal-mesh')
  assert.equal((await calls('mac_options')).at(-1).args.options.legacyMesh, true)
  assert.equal(await page.isChecked('#mesh-link'), true)
  await click('#mesh-link')
  assert.equal((await calls('mac_options')).at(-1).args.options.legacyLink, true)
  assert.equal(await page.isChecked('#mesh-replay'), true)
  await click('#mesh-replay')
  assert.equal((await calls('mac_options')).at(-1).args.options.legacyReplay, true)
  assert.equal(await page.isChecked('#mesh-weights'), true)
  await click('#mesh-weights')
  assert.equal((await calls('mac_options')).at(-1).args.options.legacyWeights, true)
  assert.equal(await page.isChecked('#triangle-weights'), true)
  await click('#triangle-weights')
  assert.equal((await calls('mac_options')).at(-1).args.options.legacyTriangle, true)
  assert.equal(await page.inputValue('#ray-walks'), 'auto')
  for (const mode of ['requireDxr', 'software']) {
    await page.selectOption('#ray-walks', mode)
    assert.equal((await calls('mac_options')).at(-1).args.options.rayWalks, mode)
  }
  assert.equal(await page.locator('#texture-options').isVisible(), false)
  await click('#metal-buffers')
  await fits()
  assert.equal(await page.locator('#geometry-options').isVisible(), false)
  assert.equal(await page.locator('#settings-metal').getAttribute('aria-pressed'), 'true')
  assert.equal(await page.isChecked('#metal-views'), true)
  await click('#metal-views')
  assert.equal((await calls('mac_options')).at(-1).args.options.legacyViews, true)
  assert.equal(await page.isChecked('#metal-rgb32'), true)
  await click('#metal-rgb32')
  assert.equal((await calls('mac_options')).at(-1).args.options.legacyRgb32, true)
  assert.equal(await page.isChecked('#metal-queue'), true)
  await click('#metal-queue')
  assert.equal((await calls('mac_options')).at(-1).args.options.legacyQueue, true)
  await click('#metal-textures')
  await fits()
  assert.equal(await page.locator('#buffer-options').isVisible(), false)
  assert.equal(await page.isChecked('#metal-volume'), true)
  await click('#metal-volume')
  assert.equal((await calls('mac_options')).at(-1).args.options.legacyVolume, true)
  assert.equal(await page.isChecked('#metal-size'), true)
  await click('#metal-size')
  assert.equal((await calls('mac_options')).at(-1).args.options.legacySize, true)
  assert.equal(await page.isChecked('#metal-offsets'), true)
  await click('#metal-offsets')
  assert.equal((await calls('mac_options')).at(-1).args.options.legacyOffsets, true)
  assert.equal(await page.inputValue('#present-max'), '')
  for (const cap of ['720', '1440', '', '1080']) {
    await page.selectOption('#present-max', cap)
    assert.equal((await calls('mac_options')).at(-1).args.options.presentMax, Number(cap) || null)
    assert.equal(await page.inputValue('#present-max'), cap)
  }
  await fits()
  assert.equal(await page.isChecked('#metal-light-copy'), false)
  await click('#metal-light-copy')
  assert.equal((await calls('mac_options')).at(-1).args.options.lightCopy, true)
  await click('#metal-images')
  await fits()
  assert.equal(await page.locator('#texture-options').isVisible(), false)
  assert.equal(await page.isChecked('#metal-lock-recovery'), true)
  await click('#metal-lock-recovery')
  assert.equal((await calls('mac_options')).at(-1).args.options.legacyLockRecovery, true)
  assert.equal(await page.isChecked('#metal-atomics'), true)
  await click('#metal-atomics')
  assert.equal((await calls('mac_options')).at(-1).args.options.legacyAtomics, true)
  assert.equal(await page.isChecked('#metal-ballot'), true)
  await click('#metal-ballot')
  assert.equal((await calls('mac_options')).at(-1).args.options.legacyBallot, true)
  assert.equal(await page.isChecked('#metal-umax'), false)
  await click('#metal-umax')
  assert.equal((await calls('mac_options')).at(-1).args.options.umax, true)
  await click('#open-mac-setup')
  assert.equal(await page.locator('#mac').isVisible(), true)
  await menu('settings')
  await click('#settings-game')
  assert.equal(await page.locator('#settings-game').getAttribute('aria-pressed'), 'true')
  assert.equal(await page.locator('#wine-options').isVisible(), false)
  await mock({ fail: 'mac_options' })
  await page.selectOption('#rate', '30')
  await page.waitForSelector('#notice')
  assert.equal(await page.inputValue('#rate'), '40')
  assert.equal(await page.locator('#notice img').count(), 0)
  await click('#dismiss')
  await mock({ fail: null })
  await click('#settings-folders')
  assert.equal(await page.locator('#settings-folders').getAttribute('aria-pressed'), 'true')
  for (const id of ['options', 'metal-options', 'launch-heading', 'saved']) {
    assert.equal(await page.locator('#' + id).isVisible(), false)
  }
  await fits()
  for (const folder of ['data', 'cache', 'logs', 'settings']) await click(`#settings [data-folder="${folder}"]`)
  assert.deepEqual((await calls('mac_finder')).map(c => c.args.folder), ['data', 'cache', 'logs', 'settings'])

  await click('#settings-game')
  for (const id of ['options', 'launch-heading', 'saved']) assert.equal(await page.locator('#' + id).isVisible(), true)
  assert.equal(await page.locator('#folder-options').isVisible(), false)
  await click('[data-page=saves]')
  await page.waitForSelector('#reload-saves:enabled')
  assert.equal(await active('#back-up'), false)
  assert.match(await text('#backup-list'), /No backups/)
  const auto = page.locator('#backup-before-play')
  assert.equal(await auto.isChecked(), false)
  await auto.check()
  assert.equal((await calls('mac_options')).at(-1).args.options.backupBeforePlay, true)
  await auto.uncheck()
  assert.equal((await calls('mac_options')).at(-1).args.options.backupBeforePlay, false)
  await fits()
  await mock({ saves: { slots: ['first', 'second'], copies: [], incomplete: 1, message: '' } })
  await click('#reload-saves')
  await page.waitForSelector('#save-warning')
  await page.selectOption('#save-slot', 'second')
  await click('#back-up')
  await page.waitForSelector('[data-action=Verify]')
  assert.match(await text('#backup-list'), /second.*Manual/)
  assert.equal(await page.inputValue('#save-slot'), 'second')
  await fits()
  await click('[data-action=Verify]')
  assert.match(await text('#save-status'), /verify done/)
  await click('[data-action=Restore]')
  await page.waitForSelector('#restore-dialog[open]')
  assert.match(await text('#restore-detail'), /second/)
  await page.keyboard.press('Escape')
  assert.equal((await calls('mac_saves')).at(-1).args.request.kind, 'verify')
  await click('[data-action=Restore]')
  await click('#restore-cancel')
  assert.equal((await calls('mac_saves')).at(-1).args.request.kind, 'verify')
  await click('[data-action=Restore]')
  await click('#restore-confirm')
  assert.deepEqual((await calls('mac_saves')).at(-1).args.request, { kind: 'restore', id: 'selected' })
  await mock({ fail: 'mac_saves' })
  await click('[data-action=Verify]')
  await page.waitForSelector('#notice')
  assert.equal(await page.locator('#notice img').count(), 0)
  await mock({ fail: null })
  await click('#retry')
  await mock({ saves: { slots: ['second'], copies: [{ id: 'sample', slot: 'second', automatic: true, previous: false, time: Date.now(), files: 3, bytes: 234 }], incomplete: 0, message: '' } })
  await click('#reload-saves')
  await page.waitForFunction(() => document.querySelector('#backup-list').textContent.includes('Before Play'))
  await fits()
  await click('[data-folder=backups]')
  assert.equal((await calls('mac_finder')).at(-1).args.folder, 'backups')

  await click('[data-page=mac]')
  assert.equal((await calls('mac_gamepads')).length, 0)
  await click('#pads-open')
  await page.waitForFunction(() => document.querySelector('#pads-status').textContent.includes('Connect'))
  await menu('settings')
  assert.ok(await page.locator('#pads-dialog').isVisible())
  const held = { revision: 2, haptics: false, buttons: 0x1001, triggers: [0, 255], axes: [-32768, 0, 0, 32767] }
  const second = { revision: 7, haptics: true, buttons: 0x2000, triggers: [128, 0], axes: [0, -32768, 0, 0] }
  await mock({ pads: [held, null, second, null] })
  await page.waitForSelector('#pads-face[data-active=true]')
  assert.equal(await page.locator('#pads-list option').count(), 2)
  assert.equal(await text('#pads-reading'), 'Pressed ↑  ·  A')
  assert.ok(await page.isDisabled('#pads-vibrate'))
  assert.match(await text('#pads-feedback'), /unavailable/)
  assert.equal(await page.locator('.pad-signal.pressed').count(), 2)
  assert.equal(await page.locator('#pads-triggers progress').last().evaluate(el => el.value), 255)
  assert.equal(await page.locator('#pads-sticks b').first().evaluate(el => el.style.left), '8%')
  assert.equal(await page.locator('#pads-sticks b').last().evaluate(el => el.style.top), '8%')
  for (const colorScheme of ['light', 'dark']) {
    await page.emulateMedia({ colorScheme })
    assert.ok(await page.locator('#pads-dialog').evaluate(el =>
      el.scrollWidth <= el.clientWidth && el.scrollHeight <= el.clientHeight &&
      el.getBoundingClientRect().bottom <= innerHeight && el.getBoundingClientRect().top >= 0))
  }
  await page.selectOption('#pads-list', '2')
  assert.equal(await text('#pads-reading'), 'Pressed B')
  assert.equal((await calls('mac_test_vibration')).length, 0)
  await click('#pads-vibrate')
  await page.waitForFunction(() => document.querySelector('#pads-feedback').textContent === 'Pulse sent.')
  assert.deepEqual((await calls('mac_test_vibration')).map(c => c.args), [{ slot: 2, revision: 7 }])
  assert.ok(await page.isDisabled('#pads-vibrate'))
  await mock({ pads: [held, null, { ...second, revision: 8 }, null] })
  await page.waitForFunction(() => document.querySelector('#pads-feedback').textContent.includes('short'))
  await mock({ fail: 'mac_test_vibration' })
  await click('#pads-vibrate')
  await page.waitForFunction(() => document.querySelector('#pads-feedback').textContent.includes('Could not send'))
  assert.equal(await page.locator('#pads-dialog img').count(), 0)
  await mock({ fail: null, pads: [held, null, { ...second, buttons: 0xf3ff }, null] })
  await page.waitForFunction(() => document.querySelectorAll('.pad-signal.pressed').length === 14)
  assert.ok(await page.locator('#pads-dialog').evaluate(el =>
    el.scrollHeight <= el.clientHeight && el.scrollWidth <= el.clientWidth))
  await page.evaluate(() => window.dispatchEvent(new Event('blur')))
  assert.equal(await page.locator('.pad-signal.pressed').count(), 0)
  await mock({ pads: [held, null, second, null] })
  await page.evaluate(() => window.dispatchEvent(new Event('focus')))
  await page.waitForSelector('#pads-face[data-active=true]')
  assert.equal(await text('#pads-reading'), 'Pressed B')
  await mock({ pads: [held, null, null, null] })
  await page.waitForFunction(() => document.querySelector('#pads-list').value === '0')
  await mock({ pads: null })
  await page.waitForSelector('#pads-face[data-active=false]')
  assert.match(await text('#pads-status'), /Paused/)
  assert.equal(await page.locator('.pad-signal.pressed').count(), 0)
  await mock({ fail: 'mac_gamepads' })
  await page.waitForFunction(() => document.querySelector('#pads-status').textContent.includes('Retrying'))
  assert.equal(await page.locator('#pads-dialog img').count(), 0)
  await mock({ fail: null, pads: [held, null, null, null] })
  await page.waitForSelector('#pads-face[data-active=true]')
  const priorStops = (await calls('mac_gamepads_end')).length
  assert.ok(priorStops >= 1)
  await page.keyboard.press('Escape')
  await page.waitForSelector('#pads-dialog[open]', { state: 'detached' })
  await page.waitForFunction(n => window.mock.calls.filter(c => c.name === 'mac_gamepads_end').length > n, priorStops)
  assert.equal((await calls('mac_test_vibration')).length, 2)
  const stoppedAt = (await calls('mac_gamepads')).length
  await click('#pads-open')
  await page.waitForSelector('#pads-face[data-active=true]')
  assert.ok((await calls('mac_gamepads')).length > stoppedAt)
  const stoppedBeforeDone = (await calls('mac_gamepads_end')).length
  await click('#pads-close')
  assert.equal(await page.locator('#pads-dialog').isVisible(), false)
  assert.equal((await calls('mac_gamepads_end')).length, stoppedBeforeDone + 1)
  const closedAt = (await calls('mac_gamepads')).length
  assert.equal((await calls('mac_rosetta')).length, 0)
  await click('#rosetta')
  await page.waitForSelector('#rosetta-dialog[open]')
  assert.equal((await calls('mac_rosetta')).length, 0)
  await click('#rosetta-close')
  await click('#rosetta')
  await mock({ fail: 'mac_rosetta' })
  await click('#rosetta-run')
  await page.waitForSelector('#rosetta-result[data-state=failed]')
  assert.equal(await page.locator('#rosetta-result img').count(), 0)
  await mock({ fail: null })
  await click('#rosetta-run')
  await page.waitForSelector('#rosetta-result[data-state=passed]')
  assert.match(await text('#rosetta-result'), /arithmetic passed/)
  await page.keyboard.press('Escape')
  assert.equal((await calls('mac_rosetta')).length, 2)
  assert.match(await text('#hardware'), /16384 MiB/)
  assert.match(await text('#limits-note'), /6400 MiB/)
  await fits()
  await page.selectOption('#backend', 'metal')
  await click('#limits')
  assert.match(await text('#resolution-note'), /3024 × 1964 pixels at 2×/)
  assert.equal(await page.locator('#resolution optgroup').count(), 3)
  assert.equal(await page.locator('#resolution option[value="1600x900"]').count(), 0)
  assert.match(await text('#resolution option[value="2880x1800"]'), /Fit/)
  await page.selectOption('#resolution', '1664x936')
  assert.equal((await calls('mac_options')).at(-1).args.options.resolution, '1664x936')
  await page.selectOption('#resolution', '2880x1800')
  const changes = (await calls('mac_options')).length
  await mock({ screen: { width: 1920, height: 1080, scale: 1, fit: '1920x1080' } })
  await menu('screen')
  await page.waitForFunction(() => document.querySelector('#resolution-note').textContent.includes('exceeds'))
  assert.equal((await calls('mac_options')).length, changes)
  assert.equal(await page.inputValue('#resolution'), '2880x1800')
  assert.match(await text('#resolution option[value="1920x1080"]'), /Fit/)
  await fits()
  await mock({ screen: null })
  await menu('screen')
  await page.waitForFunction(() => document.querySelector('#resolution-note').textContent.includes('next launch'))
  assert.equal(await page.inputValue('#resolution'), '2880x1800')
  await page.selectOption('#window-mode', 'window')
  assert.equal((await calls('mac_options')).at(-1).args.options.borderless, false)
  await page.selectOption('#window-mode', 'borderless')
  assert.equal((await calls('mac_options')).at(-1).args.options.borderless, true)
  await page.selectOption('#resolution', '1920x1080')
  await page.selectOption('#rays', 'reduced')
  assert.match(await text('#backend-note'), /AVX/)
  await click('#baseline')
  await fits()
  assert.deepEqual((await calls('mac_options')).at(-1).args.options,
    { seriesS: true, language: 'fr', intro: true, frameRate: 30, upscaler: 'layer',
      controls: { layout: 'pc', throttle: 500, triggerKeys: true, flightMouse: true, padWake: true, deadzone: true, hidePointer: true, padMenu: true },
      d3dMetal: true, sharedLimits: true, legacyMemory: true, legacyShaders: true, legacyMesh: true, legacyLink: true, legacyReplay: true, legacyWeights: true, legacyTriangle: true, rayWalks: 'software', legacyViews: true, legacyRgb32: true, legacyQueue: true, legacyLockRecovery: true, legacyVolume: true, legacySize: true, legacyOffsets: true, lightCopy: true, presentMax: 1080, legacyAtomics: true, legacyBallot: true, umax: true, legacyStores: true, legacyTls: true, legacyZero: true, legacyClwb: true, splitWide: true, legacyFocus: true, legacyKeys: true, legacyPressure: true, legacyBudget: true, legacyOutput: true, applePads: true, appleRumble: true, backupBeforePlay: false, legacyReports: true, stereoMix: true, legacyAvx: true, resolution: '1280x720', borderless: true, rayTracing: 'off' })
  await menu('settings')
  assert.equal(await page.inputValue('#rate'), '30')
  assert.equal(await page.inputValue('#console-model'), 's')

  await mock({ cancel: true })
  await menu('game')
  await page.waitForSelector('[data-select=game]:enabled')
  assert.equal(await page.locator('[data-forget]').count(), 0)
  await mock({ cancel: false, invalid: true })
  await click('[data-select=wine]')
  assert.match(await text('#paths .problem'), /Wrong file/)
  assert.equal(await page.locator('#paths b').count(), 0)
  await mock({ invalid: false })
  assert.equal(await page.locator('#prefix-new').count(), 0)
  await mock({ crossover: true })
  await click('[data-select=wine]')
  await page.waitForSelector('[aria-label="Choose CrossOver bottle"]')
  assert.match(await text('#paths'), /dedicated bottle/)
  assert.match(await text('#readiness'), /CrossOver bottle/)
  assert.equal(await page.locator('#prefix-new').count(), 0)
  await mock({ crossover: false })
  for (const field of ['package', 'wine']) await click(`[data-select=${field}]`)
  await click('#prefix-new')
  await page.waitForSelector('#prefix-dialog[open]')
  assert.match(await text('#prefix-wine'), /Volume with spaces/)
  await menu('settings')
  await click('#prefix-cancel')
  assert.equal((await calls('mac_new_prefix')).length, 0)
  await mock({ fail: 'mac_new_prefix' })
  await click('#prefix-new')
  await click('#prefix-create')
  await page.waitForSelector('#prefix-result[data-state=failed]')
  assert.equal(await active('#check'), false)
  await mock({ fail: null })
  await click('#prefix-create')
  await page.waitForSelector('#prefix-dialog[open]', { state: 'detached' })
  assert.equal((await calls('mac_new_prefix')).length, 2)
  assert.equal(await page.locator('#prefix-new').count(), 0)
  assert.equal(await active('#check'), true)
  await click('[data-forget=prefix]')
  await click('[data-select=prefix]')
  assert.equal(await active('#launch'), false)
  assert.equal(await active('#check'), true)
  await fits()
  await click('[data-page=checks]')
  assert.equal(await active('#checks-wine'), true)
  await click('#checks-wine')
  for (const control of ['loader', 'audio', 'graphics']) await click('#checks-' + control)
  await mock({ holdChecks: true })
  await click('#checks-run')
  await page.waitForSelector('#checks-results [data-status=running]')
  assert.deepEqual((await calls('mac_run_checks')).at(-1).args.options,
    { wine: true, rosetta: false, loader: true, graphics: true, audio: true })
  assert.equal(await active('#checks-audio'), false)
  assert.equal(await active('#checks-cancel'), true)
  assert.ok(await page.locator('#checks-results [data-status=running]').evaluate(row => {
    const rect = row.getBoundingClientRect(), outer = row.parentNode.getBoundingClientRect()
    return rect.y >= outer.y && rect.bottom <= outer.bottom
  }))
  await fits()
  await click('[data-page=play]')
  assert.equal(await active('#check'), false)
  assert.equal(await active('#metal'), false)
  await menu('game')
  assert.equal((await calls('mac_start')).length, 0)
  await click('[data-page=checks]')
  await click('#checks-cancel')
  await page.waitForSelector('#checks-results [data-status=stopped]')
  await page.waitForSelector('#checks-run:enabled')
  assert.match(await text('#checks-state'), /Stopped/)
  assert.deepEqual((await calls('mac_cancel_checks'))[0].args, { id: 3 })
  assert.equal(await page.locator('#checks-results [data-status=skipped]').count(), 7)
  assert.equal(await page.locator('#checks-results button').count(), 3)
  await click('#checks-results [data-status=stopped] button')
  assert.deepEqual((await calls('mac_reveal_report')).at(-1).args, { id: 3, step: 11 })
  await fits()
  await mock({ holdChecks: false })
  await click('#checks-wine')
  await click('#checks-run')
  await page.waitForSelector('#checks-state[data-result=passed]')
  assert.deepEqual((await calls('mac_run_checks')).at(-1).args.options,
    { wine: false, rosetta: false, loader: false, graphics: false, audio: false })
  await click('[data-page=play]')
  await click('#check')
  assert.equal((await calls('mac_start'))[0].args.action, 'check')
  assert.equal(await text('#output'), 'loading <b>literal</b>')
  assert.equal(await page.locator('#output b').count(), 0)
  await click('[data-page=play]')
  assert.equal(await active('#check'), false)
  assert.equal(await active('#metal'), false)
  await page.evaluate(() => window.mock.finish())
  await menu('console')
  await page.waitForFunction(() => document.querySelector('#output').textContent === 'last line')
  assert.match(await text('#session'), /code 7/)

  await click('[data-page=play]')
  await page.selectOption('#test-kind', 'runtime')
  assert.match(await text('#readiness'), /exceptions/)
  await click('#check')
  await click('#stop-test')
  assert.match(await text('#session'), /Test stopped/)
  assert.equal((await calls('mac_stop_test'))[0].args.id, 2)
  for (const [kind, note] of [['loader', /built-in/], ['files', /temporary files/], ['memory', /remapping/], ['devices', /simulated/], ['gamepads', /synthetic controls/], ['audio', /silence/], ['spatial', /two static audio objects/]]) {
    await click('[data-page=play]')
    await page.selectOption('#test-kind', kind)
    assert.match(await text('#readiness'), note)
    await fits()
    await click('#check')
    await click('#stop-test')
    assert.match(await text('#session'), /Test stopped/)
  }
  await click('[data-page=play]')
  await page.selectOption('#test-kind', 'graphics')
  assert.match(await text('#readiness'), /temporary window/)
  await fits()
  await click('#check')
  await mock({ fail: 'mac_status' })
  await page.waitForSelector('#notice')
  await mock({ fail: null })
  await page.evaluate(() => window.mock.finish())
  await page.waitForFunction(() => document.querySelector('#session').textContent.includes('code 7'))
  await click('#dismiss')
  assert.equal(await page.locator('#stop-test').isVisible(), false)

  await menu('game')
  await page.waitForSelector('#launch:enabled')
  await click('[data-forget=game]')
  assert.equal(await active('#launch'), false)
  assert.equal(await page.locator('#check-imports').count(), 0)
  assert.equal(await active('#prepare-open'), false)
  await click('[data-select=game]')
  await fits()
  await click('#check-imports')
  await page.waitForSelector('#preflight-dialog[open]')
  await menu('settings')
  assert.match(await text('#preflight-path'), /Volume with spaces/)
  assert.equal(await page.locator('#preflight-path img').count(), 0)
  await click('#preflight-cancel')
  assert.equal((await calls('mac_start')).filter(c => c.args.action === 'preflight').length, 0)
  await click('#check-imports')
  await click('#preflight-start')
  await page.waitForSelector('#stop-test')
  const preflight = (await calls('mac_start')).at(-1).args
  assert.equal(preflight.action, 'preflight')
  assert.deepEqual(preflight.confirmed.map(path => path.split('/').at(-1)), ['game', 'package', 'wine', 'prefix'])
  await click('#stop-test')
  await click('[data-page=play]')
  await click('#prepare-open')
  await page.waitForSelector('#prepare-dialog[open]')
  await menu('settings')
  assert.equal(await page.inputValue('#prepare-mode'), 'translate')
  assert.match(await text('#prepare-path'), /Volume with spaces/)
  assert.equal(await page.locator('#prepare-path img').count(), 0)
  const beforePrep = (await calls('mac_start')).length
  await click('#prepare-cancel')
  assert.equal((await calls('mac_start')).length, beforePrep)
  for (const [action, phase, done] of [
    ['translate', /Translating shaders · 1 of 3 · About 12 s/, '1'],
    ['prepareUsed', /Reading pipeline list/, null],
    ['prepareAll', /Building pipelines · 2 of 8 · About 2 min/, '2'],
  ]) {
    await click('#prepare-open')
    await page.selectOption('#prepare-mode', action)
    assert.ok((await text('#prepare-detail')).length > 35)
    await fits()
    await click('#prepare-start')
    await page.waitForSelector('#prepare-progress')
    const request = (await calls('mac_start')).at(-1).args
    assert.deepEqual(request, { action, confirmed: preflight.confirmed })
    assert.match(await text('#session'), phase)
    assert.equal(await page.locator('#prepare-progress').getAttribute('value'), done)
    assert.equal(await text('#stop-test'), 'Stop preparation')
    assert.equal(await active('#launch'), false)
    await fits()
    await click('#metal-output')
    assert.equal(await page.locator('#prepare-progress').isVisible(), false)
    await click('#wine-output')
    await click('#stop-test')
    await page.waitForSelector('#prepare-progress', { state: 'hidden' })
    await click('[data-page=play]')
  }
  await click('#launch')
  assert.deepEqual((await calls('mac_start')).map(c => c.args.action), ['check', 'runtime', 'loader', 'files', 'memory', 'devices', 'gamepads', 'audio', 'spatial', 'graphics', 'preflight', 'translate', 'prepareUsed', 'prepareAll', 'play'])
  assert.equal(await page.locator('#stop-test').isVisible(), false)
  await menu('busy')
  assert.match(await text('#notice'), /Quit the game/)
  const count = (await calls('mac_saves')).length
  await click('[data-page=saves]')
  assert.equal(await active('#back-up'), false)
  assert.equal(await active('[data-action=Restore]'), false)
  assert.equal((await calls('mac_saves')).length, count)
  await page.evaluate(() => window.mock.finish())
  await click('#retry')
  await page.waitForSelector('#notice', { state: 'hidden' })
  assert.equal((await calls('mac_gamepads')).length, closedAt)
  assert.deepEqual(errors, [])
  console.log('Mac preview passed. Checked layout, native menu events, controllers, Metal, batch checks, settings, saves, paths, launch and session logs.')
} finally {
  await browser?.close()
  await server.close()
}
