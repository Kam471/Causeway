// Check the built Mac page in isolation. No OS dialogs, external requests,
// Windows bridge, Metal device, installed game or Wine process are involved.
import assert from 'node:assert/strict'
import { createRequire } from 'node:module'
import { preview } from 'vite'
import { checkProfiles, mockProfiles } from './macos-profiles.mjs'
import { checkRunHistory } from './macos-history.mjs'
import { checkHome } from './macos-home.mjs'
import { checkSearch } from './macos-search.mjs'
import { checkAppearance } from './macos-appearance.mjs'
import { checkConsole } from './macos-console.mjs'
import { checkAbout } from './macos-about.mjs'
import { checkCache } from './macos-cache.mjs'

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
  await page.addInitScript(mockProfiles)
  await page.addInitScript(() => {
    const overview = {
      version: 'test', architecture: 'aarch64', rosetta: true, launch_revision: 'shown',
      hardware: {
        report: 'macOS test · Synthetic CPU · 10 logical CPUs · 16384 MiB RAM\nTest GPU · Apple GPU family 8\nUnified memory yes · Recommended working set 10000 MiB · Max buffer 8000 MiB\nBC textures available · Metal ray tracing API available · Samples 1×, 2×, 4×',
        limits: { cardMib: 6400, streamMib: 3072, workers: 5 },
      },
      resolutions: ['3840x2160', '3440x1440', '2880x1800', '2560x1600', '2560x1440', '1920x1080', '1664x936', '1280x720'],
      languages: [['en', 'English'], ['fr', 'Français']],
      options: { seriesS: false, intro: false, language: null, frameRate: null, upscaler: 'layer',
        controls: { tune: null, face: 'off', vibration: null, layout: 'auto', throttle: null, triggerKeys: false, flightMouse: false, aimSpeed: null, vehicleLook: null, mapWheel: false, fastSwipe: false, rawThread: false, menuF6: false, legacyWheel: false, padPoll: null, padWake: false, deadzone: false, hidePointer: false, padMenu: false },
      d3dMetal: false, sharedLimits: false, legacyMemory: false, legacyShaders: false, legacyMesh: false, legacyLink: false, legacyReplay: false, legacyWeights: false, legacyTriangle: false, rayWalks: 'auto', legacyViews: false, legacyRgb32: false, legacyQueue: false, legacyIndex: false, library: false, legacySplitUnknown: false, tiles: false, legacyLockRecovery: false, legacyVolume: false, legacySize: false, legacyOffsets: false, legacyGradients: false, legacyGather: false, lightCopy: false, presentMax: null, legacyAtomics: false, legacyBallot: false, umax: false, legacyStores: false, legacyTls: false, legacyZero: false, legacyClwb: false, splitWide: false, legacyFocus: false, legacyKeys: false, legacyScroll: false, legacyPressure: false, legacyBudget: false, legacyOutput: false, legacySpatialWait: false, spatialRetry: false, cushion: false, applePads: false, appleRumble: false, backupBeforePlay: false, legacyMonitor: false, legacyReports: false, stereoMix: false, legacyAvx: false, legacyTranslator: false, resolution: null, borderless: null, rayTracing: null },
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
      cache: { label: 'D3DMetal', bytes: 2621440, files: 12, special: 0 },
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
            overview.f10_enabled = !window.mock.f10Disabled
            overview.shared_home = !window.mock.homeDisabled
            overview.history_enabled = overview.shared_home && !window.mock.historyDisabled
            overview.profiles_enabled = overview.shared_home && !window.mock.profilesDisabled
            break
          case 'mac_status': return structuredClone(session)
          case 'mac_check_status': return structuredClone(checks)
          case 'mac_read_summary': {
            const first = args.current === checks.id && checks.saved
            if (!first && window.mock.summaryOverride !== undefined) return window.mock.summaryOverride
            return JSON.stringify({
              source: 'launcher', checkout: 'a'.repeat(40), modified: false,
              guestRequested: true, kitGuest: null, cancelled: false,
              hardware: { chip: first ? 'M2 Pro' : 'M5 Pro', macOS: first ? '15.8.3' : '26.7.3', memoryMiB: 16384 },
              steps: { 'App signature': 'pass', 'Wine graphics': first ? 'fail' : 'pass', 'private <img src=x>': 'fail' },
              guest: {
                runtime: { wineVersion: first ? '10.0' : '11.0', wineHost: 'Darwin', translationHint: 'VirtualApple' },
                graphics: { profile: 'D3DMetal', d3d12Provider: first ? 'vkd3d' : 'D3DMetal', dxgiProvider: 'private <img src=x>' },
              },
            })
          }
          case 'mac_run_checks': {
            if (args.expected !== (args.options.wine ? overview.launch_revision : '')) throw new Error('Unreviewed setup')
            const { wine, loader, rosetta, audio, graphics } = args.options
            const native = ['App signature', 'Hardware', 'Transfers', 'Offscreen draw',
              'Indexed rendering', 'GPU-generated draws', 'UI composition', 'Packed lighting', 'Sample offsets', 'Texture uploads and sampling']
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
          case 'mac_gamepads':
            if (window.mock.padClock != null) window.mock.padClock += 60
            return structuredClone(window.mock.pads)
          case 'mac_gamepads_end': return
          case 'mac_test_vibration': return true
          case 'mac_rosetta': return { passed: true, summary: 'Synthetic arithmetic passed.' }
          case 'mac_finder': return
          case 'mac_cache_info': return structuredClone(window.mock.cache)
          case 'mac_cache_clear': {
            if (window.mock.clearFail) throw new Error('Shader cache contains a link or special file. Remove it in Finder instead.')
            window.mock.cache = { ...window.mock.cache, bytes: 0, files: 0, special: 0 }
            return { info: structuredClone(window.mock.cache), message: 'Cleared the shader cache. The next run compiles shaders again.' }
          }
          case 'mac_support_report':
            return 'Causeway support report\nMade: synthetic\nLauncher: Causeway test (aarch64)\nReadiness:\n  game folder: ready\nLast log (synthetic.log):\n  INFO path=~/Library/Logs/Causeway/synthetic.log\n'
          case 'mac_support_save': return !window.mock.cancelReportSave
          case 'mac_f10': {
            const { kind, slot } = args.request
            if (kind === 'list') return { slots: window.mock.f10Slots ?? [] }
            if (kind === 'open') return {
              slot, revision: 'review', fixed: { LARP_FRAME_RATE: '40' },
              rows: [
                { key: 'frame_rate', label: 'Frame rate', selected: '30', choices: ['30', '40', '60'], variable: 'LARP_FRAME_RATE', repeated: true },
                { key: 'upscaler', label: 'Upscaler', selected: 'default', choices: ['off', 'fsr', 'dlss'], variable: 'LARP_UPSCALER', repeated: false },
                { key: 'pad_rumble', label: 'Vibration', selected: null, choices: ['on', 'off'], variable: 'LARP_RUMBLE', repeated: false },
              ],
            }
            if (kind === 'save') {
              if (window.mock.f10Stale) throw new Error('File changed. Review the latest settings.')
              return { kind: 'saved', slot, revision: 'result' }
            }
            if (kind === 'undo') return { kind: 'undone' }
            throw new Error('Unexpected settings request')
          }
          case 'mac_saves': {
            if (session.running) throw new Error('Access during a session')
            const catalog = window.mock.saves
            const { kind, slot, id } = args.request
            if (kind === 'backup') catalog.copies.unshift({ id: 'selected', slot, previous: false, time: Date.now(), files: 4, bytes: 1152 })
            if (kind === 'delete') catalog.copies = catalog.copies.filter(copy => copy.id !== id)
            catalog.message = kind === 'list' ? '' : kind + ' done'
            return structuredClone(catalog)
          }
          case 'mac_start':
            if (args.expected !== overview.launch_revision) throw new Error('Stale launch')
            session = { trial: !!args.trial, id: session.id + 1, running: true, action: args.action, exit: null, output: 'loading <b>literal</b>' }
            if (args.action === 'play') {
              const requested = args.trial ? window.launchChoices(args.trial.name) : structuredClone(overview.options)
              session.monitoring = !requested.legacyMonitor
              if (overview.history_enabled) session.completed = {
                system: { chip: 'M2 Pro', os: '15.8.3', memoryMib: 16384 }, version: '2.4.0', checkout: null, modified: null,
                limits: requested.sharedLimits ? overview.hardware.limits : null,
                at: Date.now() - 130000, seconds: 130, clean: false, crossover: !!overview.crossover, requested,
              }
              session.power = { thermal: 'fair', lowPower: true }
              const at = new Date(Date.now() - 1000).toISOString()
              session.output = 'Private session text <img src=x>\n' + at +
                '  INFO larp_gpu::window: v1 output=2560x1440 client=1280x720\r\n' + at +
                '  WARN larp_gpu::pacing: v1 synthetic pacing warning\r\n' + at +
                '  ERROR larp_gpu::present: v1 synthetic present failure\r\n' + at +
                '  INFO larp_gpu::pacing: v1 path=FSR target=2 us=' + Array(25).fill('10500').join(',') + '\r\n' + at +
                '  INFO larp_gpu::monitor: v1 render=50.00 output=85.00 path=FSR target=2 focus=1 gpu=-1 vram=2500/4096 us=' +
                Array(100).fill('20000').join(',') + '\r\n'
            }
            if (args.action === 'translate') session.progress = { phase: 'Translating shaders', done: 1, total: 3, seconds: 12 }
            if (args.action === 'prepareUsed') session.progress = { phase: 'Reading pipeline list', done: 0, total: 0, seconds: null }
            if (args.action === 'prepareAll') session.progress = { phase: 'Building pipelines', done: 2, total: 8, seconds: 79 }
            return structuredClone(session)
          case 'mac_stop_test':
            if (args.id !== session.id || session.action === 'play') throw new Error('Wrong session')
            session = { ...session, running: false, exit: 'Test stopped.' }
            return structuredClone(session)
          case 'mac_profiles': return window.mockProfiles(overview, args.request)
          case 'mac_profiles_export': return window.mockExportProfiles()
          case 'mac_profiles_import': return window.mockImportProfiles(overview, args.expected)
          case 'mac_options':
            overview.options = args.options
            overview.active_profile = window.profileName(overview.options)
            break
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
    const { overflow, detail } = await page.evaluate(() => {
      const selectors = ['body', 'main', 'aside', 'section:not([hidden])']
      const sizes = Object.fromEntries(selectors.map(selector => {
        const el = document.querySelector(selector)
        return [selector, { sw: el.scrollWidth, cw: el.clientWidth, sh: el.scrollHeight, ch: el.clientHeight }]
      }))
      const overflow = selectors.filter(selector => {
        const el = document.querySelector(selector)
        return el.scrollWidth > el.clientWidth + 1 || (selector !== 'main' && el.scrollHeight > el.clientHeight + 1)
      })
      const main = document.querySelector('main').getBoundingClientRect()
      const wide = [...document.querySelectorAll('main *')].filter(el => el.getBoundingClientRect().right > main.right + 1 && getComputedStyle(el).display !== 'none')
        .slice(0, 8).map(el => `${el.tagName.toLowerCase()}#${el.id}.${el.className} right=${Math.round(el.getBoundingClientRect().right)} mainRight=${Math.round(main.right)}`)
      return { overflow, detail: { sizes, wide } }
    })
    assert.deepEqual(overflow, [], JSON.stringify(detail))
  }

  await page.goto(url + 'macos.html')
  await page.waitForSelector('[data-select=game]')
  assert.equal(await page.locator('[data-select]').count(), 4)
  assert.equal(await active('#launch'), false)
  assert.equal(await active('#check'), false)
  assert.equal(await active('#test-kind'), false)
  assert.equal((await calls('mac_start')).length, 0)
  assert.equal(await page.locator('[data-tauri-drag-region]').count(), 0)
  await page.waitForFunction(() => document.querySelector('#coast').naturalWidth > 0)
  assert.ok(await page.isVisible('#setup-checklist'))
  assert.match(await text('#checklist-progress'), /0 of 4 steps ready/)
  assert.equal(await page.locator('#checklist-steps [data-done=false]').count(), 4)
  assert.equal(await page.locator('#checklist-steps [data-open-setup]').count(), 4)
  await fits()
  await page.setViewportSize({ width: 820, height: 560 })
  await page.emulateMedia({ colorScheme: 'dark' })
  await checkAppearance({ page, click, text, menu, mock, calls, fits })
  await checkSearch({ page, click, text, menu, mock, calls, fits })
  await checkHome({ page, click, text, menu, mock, calls, fits })
  await checkProfiles({ page, click, text, menu, mock, calls, fits })
  await checkRunHistory({ page, click, text, menu, mock, calls, fits })
  await fits()

  await click('[data-page=checks]')
  await fits()
  assert.equal(await active('#checks-wine'), false)
  assert.equal(await active('#checks-run'), true)
  assert.equal((await calls('mac_run_checks')).length, 0)
  await click('#checks-run')
  await page.waitForSelector('#checks-state[data-result=passed]')
  assert.match(await text('#checks-state'), /10 passed/)
  assert.match(await text('#checks-results'), /UI composition/)
  assert.match(await text('#checks-results'), /Sample offsets/)
  assert.deepEqual((await calls('mac_run_checks'))[0].args.options,
    { wine: false, rosetta: false, audio: false, graphics: false, loader: false })
  await fits()
  await click('#checks-show')
  assert.deepEqual((await calls('mac_reveal_report'))[0].args, { id: 1 })
  await click('#checks-compare')
  await page.waitForFunction(() => document.querySelector('#compare-name-a').textContent === 'M2 Pro')
  assert.deepEqual((await calls('mac_read_summary'))[0].args, { current: 1 })
  await menu('settings')
  assert.equal(await page.isVisible('#checks'), true)
  await click('#compare-b')
  await page.waitForSelector('#compare-panel')
  assert.deepEqual((await calls('mac_read_summary'))[1].args, { current: null })
  assert.equal(await text('#compare-name-b'), 'M5 Pro')
  assert.doesNotMatch(await text('#compare-dialog'), /private/)
  assert.equal(await page.locator('#compare-dialog img').count(), 0)
  await click('#compare-notes summary')
  assert.match(await text('#compare-warnings'), /Mac A selected D3DMetal/)
  assert.equal(await page.locator('#compare-dialog').evaluate(el => el.scrollHeight <= el.clientHeight && el.scrollWidth <= el.clientWidth), true)
  await click('[data-compare=failed]')
  assert.equal(await page.locator('#compare-rows tr:has(td)').count(), 1)
  assert.equal(await text('#compare-rows tr:has(td) td:first-of-type'), 'fail')
  await click('#compare-swap')
  assert.equal(await text('#compare-rows tr:has(td) td:first-of-type'), 'pass')
  assert.match(await text('#compare-warnings'), /Mac B selected D3DMetal/)
  await click('[data-compare=different]')
  assert.doesNotMatch(await text('#compare-rows'), /Memory|App signature/)
  await page.fill('#compare-search', 'WINE VERSION')
  assert.equal(await page.locator('#compare-rows tr:has(td)').count(), 1)
  assert.match(await text('#compare-rows'), /11\.0/)
  await mock({ summaryOverride: null })
  await click('#compare-a')
  assert.equal(await text('#compare-name-a'), 'M5 Pro')
  await mock({ summaryOverride: '{"private":"file"}' })
  await click('#compare-a')
  await page.waitForSelector('#compare-error')
  assert.equal(await text('#compare-name-a'), 'M5 Pro')
  await page.keyboard.press('Escape')
  await page.waitForSelector('#compare-dialog', { state: 'hidden' })
  await page.waitForFunction(() => document.querySelector('#compare-rows').children.length === 0)
  await click('#checks-compare')
  await page.waitForFunction(() => document.querySelector('#compare-name-a').textContent === 'M2 Pro')
  assert.equal(await page.inputValue('#compare-search'), '')
  assert.equal(await text('#compare-name-b'), 'No summary')
  await click('#compare-done')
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
      controls: { tune: null, face: 'off', vibration: null, layout: 'auto', throttle: null, triggerKeys: false, flightMouse: false, aimSpeed: null, vehicleLook: null, mapWheel: false, fastSwipe: false, rawThread: false, menuF6: false, legacyWheel: false, padPoll: null, padWake: false, deadzone: false, hidePointer: false, padMenu: false },
      d3dMetal: false, sharedLimits: false, legacyMemory: false, legacyShaders: false, legacyMesh: false, legacyLink: false, legacyReplay: false, legacyWeights: false, legacyTriangle: false, rayWalks: 'auto', legacyViews: false, legacyRgb32: false, legacyQueue: false, legacyIndex: false, library: false, legacySplitUnknown: false, tiles: false, legacyLockRecovery: false, legacyVolume: false, legacySize: false, legacyOffsets: false, legacyGradients: false, legacyGather: false, lightCopy: false, presentMax: null, legacyAtomics: false, legacyBallot: false, umax: false, legacyStores: false, legacyTls: false, legacyZero: false, legacyClwb: false, splitWide: false, legacyFocus: false, legacyKeys: false, legacyScroll: false, legacyPressure: false, legacyBudget: false, legacyOutput: false, legacySpatialWait: false, spatialRetry: false, cushion: false, applePads: false, appleRumble: false, backupBeforePlay: false, legacyMonitor: false, legacyReports: false, stereoMix: false, legacyAvx: false, legacyTranslator: false, resolution: null, borderless: null, rayTracing: null })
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
  await click('#f10-open')
  assert.match(await text('#f10-prompt-title'), /No in-game settings/)
  await page.keyboard.press('Escape')
  await page.waitForSelector('#f10-open:enabled')
  const firstSlot = (7).toString(16).padStart(8, '0')
  const secondSlot = (11).toString(16).padStart(8, '0').toUpperCase()
  await mock({ f10Slots: [firstSlot, secondSlot] })
  await click('#f10-open')
  await page.selectOption('#f10-slot', secondSlot)
  await click('#f10-prompt [value=continue]')
  await page.waitForSelector('#f10-find')
  await menu('console')
  assert.equal(await page.locator('#settings').isVisible(), true)
  assert.match(await text('#f10-list'), /Launcher takes priority · 40 FPS/)
  assert.match(await text('#f10-list'), /Last of multiple entries/)
  assert.match(await text('#f10-list'), /Keep unrecognized value/)
  await click('.f10-editor [data-filter=Controls]')
  assert.equal(await page.locator('[data-f10-row]').count(), 1)
  await click('.f10-editor [data-filter=All]')
  await page.fill('#f10-find', 'fps')
  assert.equal(await page.locator('[data-f10-row]').count(), 1)
  await page.selectOption('[data-f10-row="0"]', '60')
  await page.fill('#f10-find', '')
  await page.selectOption('[data-f10-row="1"]', 'dlss')
  assert.match(await text('#f10-list'), /NVIDIA hardware/)
  assert.equal(await page.locator('dialog.f10-editor').evaluate(el => el.scrollHeight <= el.clientHeight + 1 &&
    el.scrollWidth <= el.clientWidth + 1 && el.querySelector('#f10-list').clientHeight >= 100), true)
  await click('[data-f10=next]')
  assert.match(await text('#f10-title'), /Review/)
  assert.match(await text('#f10-list'), /25.0 ms per base frame/)
  await click('[data-f10-remove="1"]')
  await page.keyboard.press('Escape')
  assert.match(await text('#f10-title'), /Discard/)
  await click('[data-f10=back]')
  assert.equal((await calls('mac_f10')).some(c => c.args.request.kind === 'save'), false)
  await click('[data-f10=next]')
  await page.waitForSelector('#f10-undo:enabled')
  assert.deepEqual((await calls('mac_f10')).at(-1).args.request, {
    kind: 'save', slot: secondSlot, revision: 'review', changes: [{ key: 'frame_rate', value: '60' }],
  })
  await fits()
  await click('#f10-undo')
  await click('#f10-prompt [value=cancel]')
  assert.equal((await calls('mac_f10')).at(-1).args.request.kind, 'save')
  await click('#f10-undo')
  await click('#f10-prompt [value=continue]')
  await page.waitForSelector('#f10-undo', { state: 'hidden' })
  assert.deepEqual((await calls('mac_f10')).at(-1).args.request, { kind: 'undo', slot: secondSlot, revision: 'result' })
  await mock({ f10Slots: [firstSlot], f10Stale: true })
  await click('#f10-open')
  await page.selectOption('[data-f10-row="2"]', 'off')
  await click('[data-f10=next]')
  await click('[data-f10=next]')
  assert.match(await text('#f10-info'), /File changed/)
  await page.keyboard.press('Escape')
  await click('[data-f10=next]')
  await page.waitForSelector('#notice')
  assert.match(await text('#notice'), /File changed/)
  await click('#dismiss')
  await mock({ f10Stale: false, f10Disabled: true })
  await menu('refresh')
  await page.waitForSelector('#f10-open', { state: 'hidden' })
  await mock({ f10Disabled: false })
  await menu('refresh')
  await page.waitForSelector('#f10-open:enabled')
  await click('#settings-wine')
  assert.equal(await page.locator('#f10-open').isVisible(), false)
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
  assert.equal(await page.isChecked('#spatial-wait'), true)
  await click('#spatial-wait')
  assert.equal((await calls('mac_options')).at(-1).args.options.legacySpatialWait, true)
  assert.equal(await page.isChecked('#spatial-retry'), false)
  await click('#spatial-retry')
  assert.equal((await calls('mac_options')).at(-1).args.options.spatialRetry, true)
  assert.equal(await page.isChecked('#stereo-mix'), false)
  assert.equal(await page.isDisabled('#follow-output'), true)
  assert.equal(await page.isDisabled('#pcm-cushion'), true)
  await click('#stereo-mix')
  assert.equal((await calls('mac_options')).at(-1).args.options.stereoMix, true)
  assert.equal(await page.isChecked('#follow-output'), true)
  await click('#follow-output')
  assert.equal((await calls('mac_options')).at(-1).args.options.legacyOutput, true)
  assert.equal(await page.isDisabled('#spatial-wait'), true)
  assert.equal(await page.isDisabled('#spatial-retry'), true)
  assert.equal(await page.isChecked('#spatial-retry'), true)
  assert.equal(await page.isChecked('#pcm-cushion'), false)
  assert.equal(await page.isDisabled('#pcm-cushion'), false)
  await click('#pcm-cushion')
  assert.equal((await calls('mac_options')).at(-1).args.options.cushion, true)
  await click('#stereo-mix')
  assert.equal(await page.isDisabled('#pcm-cushion'), true)
  await click('#stereo-mix')
  assert.equal(await page.isChecked('#pcm-cushion'), true)
  await fits()
  await click('#wine-keyboard')
  await fits()
  assert.equal(await page.inputValue('#controls-layout'), 'auto')
  for (const id of ['throttle', 'flight-mouse', 'trigger-keys']) assert.equal(await active('#' + id), false)
  assert.equal(await page.inputValue('#menu-key'), 'f10')
  await page.selectOption('#menu-key', 'f6')
  assert.equal((await calls('mac_options')).at(-1).args.options.controls.menuF6, true)
  assert.equal(await page.isChecked('#rosetta-keys'), true)
  await click('#rosetta-keys')
  assert.equal((await calls('mac_options')).at(-1).args.options.legacyKeys, true)
  await click('#wine-mouse')
  await fits()
  for (const id of ['vehicle-look', 'map-wheel', 'raw-thread', 'fast-swipe']) assert.equal(await active('#' + id), false)
  await page.selectOption('#aim-speed', '75')
  assert.equal((await calls('mac_options')).at(-1).args.options.controls.aimSpeed, 75)
  assert.equal(await page.isChecked('#wheel-release'), true)
  await click('#wheel-release')
  assert.equal((await calls('mac_options')).at(-1).args.options.controls.legacyWheel, true)
  assert.equal(await page.isChecked('#rosetta-scroll'), true)
  await click('#rosetta-scroll')
  assert.equal((await calls('mac_options')).at(-1).args.options.legacyScroll, true)
  await click('#wine-keyboard')
  await page.selectOption('#controls-layout', 'pc')
  await page.selectOption('#throttle', '500')
  await click('#flight-mouse')
  await click('#trigger-keys')
  await click('#wine-mouse')
  assert.equal(await active('#rosetta-scroll'), false)
  await page.selectOption('#vehicle-look', '125')
  for (const id of ['map-wheel', 'raw-thread', 'fast-swipe']) await click('#' + id)
  await fits()
  await click('#wine-keyboard')
  await page.selectOption('#controls-layout', 'controller')
  assert.equal(await active('#throttle'), false)
  assert.match(await text('#controls-note'), /pointer free/)
  await click('#wine-mouse')
  assert.equal(await active('#aim-speed'), false)
  assert.equal(await active('#rosetta-scroll'), false)
  assert.equal(await active('#vehicle-look'), false)
  assert.equal(await active('#wheel-release'), false)
  await click('#wine-keyboard')
  await page.selectOption('#controls-layout', 'standard')
  assert.match(await text('#controls-note'), /standard keyboard/)
  await click('#wine-mouse')
  assert.equal(await active('#rosetta-scroll'), true)
  assert.equal(await page.inputValue('#aim-speed'), '75')
  assert.equal(await page.inputValue('#vehicle-look'), '125')
  await click('#wine-keyboard')
  await page.selectOption('#controls-layout', 'pc')
  assert.equal(await page.inputValue('#throttle'), '500')
  await fits()
  await click('#wine-controller')
  await fits()
  assert.equal(await page.inputValue('#pad-poll'), '')
  for (const [rate, expected] of [['2', 2], ['', null], ['4', 4]]) {
    await page.selectOption('#pad-poll', rate)
    assert.equal((await calls('mac_options')).at(-1).args.options.controls.padPoll, expected)
    assert.equal(await page.inputValue('#pad-poll'), rate)
  }
  for (const id of ['pad-wake', 'pad-deadzone', 'pad-hide', 'pad-menu']) await click('#' + id)
  await click('#wine-runtime')
  await fits()
  assert.equal(await page.locator('#device-options').isVisible(), false)
  assert.equal(await page.isChecked('#wine-monitor'), true)
  await click('#wine-monitor')
  assert.equal((await calls('mac_options')).at(-1).args.options.legacyMonitor, true)
  await click('#wine-monitor')
  assert.equal((await calls('mac_options')).at(-1).args.options.legacyMonitor, false)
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
  assert.equal(await page.isChecked('#rosetta-translator'), true)
  await click('#rosetta-translator')
  assert.equal((await calls('mac_options')).at(-1).args.options.legacyTranslator, true)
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
  await click('#metal-cache')
  assert.equal(await page.locator('#cache-options').isVisible(), true)
  assert.equal(await page.locator('#buffer-options').isVisible(), false)
  assert.equal(await page.isChecked('#metal-index'), true)
  await click('#metal-index')
  assert.equal((await calls('mac_options')).at(-1).args.options.legacyIndex, true)
  assert.equal(await page.isChecked('#metal-library'), false)
  await click('#metal-library')
  assert.equal((await calls('mac_options')).at(-1).args.options.library, true)
  await click('#metal-buffers')
  assert.equal(await page.locator('#cache-options').isVisible(), false)
  assert.equal(await page.isChecked('#metal-split-unknown'), true)
  await click('#metal-split-unknown')
  assert.equal((await calls('mac_options')).at(-1).args.options.legacySplitUnknown, true)
  assert.equal(await page.isChecked('#metal-tiles'), false)
  await click('#metal-tiles')
  assert.equal((await calls('mac_options')).at(-1).args.options.tiles, true)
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
  assert.equal(await page.isChecked('#metal-gradients'), true)
  await click('#metal-gradients')
  assert.equal((await calls('mac_options')).at(-1).args.options.legacyGradients, true)
  assert.equal(await page.isChecked('#metal-gather'), true)
  await click('#metal-gather')
  assert.equal((await calls('mac_options')).at(-1).args.options.legacyGather, true)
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
  await checkCache({ page, click, text, mock, calls, fits })
  for (const folder of ['data', 'cache', 'logs', 'settings']) await click(`#settings [data-folder="${folder}"]`)
  assert.deepEqual((await calls('mac_finder')).map(c => c.args.folder), ['data', 'cache', 'logs', 'settings'])
  await checkAbout({ page, click, text, mock, calls, fits })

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
  await click('[data-action=Delete]')
  await page.waitForSelector('#delete-dialog[open]')
  assert.match(await text('#delete-detail'), /second/)
  assert.match(await text('#delete-note'), /live saves are not changed/)
  await page.keyboard.press('Escape')
  assert.notEqual((await calls('mac_saves')).at(-1).args.request.kind, 'delete')
  await click('[data-action=Delete]')
  await click('#delete-cancel')
  assert.notEqual((await calls('mac_saves')).at(-1).args.request.kind, 'delete')
  await click('[data-action=Delete]')
  await click('#delete-confirm')
  assert.deepEqual((await calls('mac_saves')).at(-1).args.request, { kind: 'delete', id: 'sample' })
  await page.waitForFunction(() => /No backups/.test(document.querySelector('#backup-list').textContent))
  await fits()
  await mock({ saves: { slots: ['second'], copies: [{ id: 'sample', slot: 'second', automatic: true, previous: false, time: Date.now(), files: 3, bytes: 234 }], incomplete: 0, message: '' } })
  await click('#reload-saves')
  await page.waitForSelector('[data-action=Restore]')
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
  // Model a 60 ms gap between native reads. Real timers on a busy CI
  // host can legitimately trigger the 250 ms suspension guard.
  await page.evaluate(() => {
    window.mock.padClock = performance.now()
    Object.defineProperty(performance, 'now', { configurable: true, value: () => window.mock.padClock })
  })
  const resting = { ...held, buttons: 0, axes: [6500, 0, 0, -2620], triggers: [0, 10] }
  await mock({ pads: [resting, null, second, null] })
  const beforeTuning = (await calls('mac_options')).length
  await click('#pads-open')
  await page.waitForSelector('#pads-face[data-active=true]')
  await click('#pads-tune')
  assert.equal(await page.isChecked('#tune-custom'), false)
  assert.equal(await text('#tune-left-value'), '24%')
  assert.equal(await page.locator('#pads-sticks span').first().textContent(), '0.00  0.00')
  assert.ok(await page.locator('#pads-dialog').evaluate(el => el.scrollWidth <= el.clientWidth &&
      el.scrollHeight <= el.clientHeight && el.getBoundingClientRect().bottom <= innerHeight))
  await click('#tune-raw')
  await page.waitForFunction(() => document.querySelector('#pads-sticks span').textContent.startsWith('0.20'))
  await click('#tune-measure')
  assert.ok(await page.isDisabled('#tune-save'))
  await page.selectOption('#pads-list', '2')
  assert.match(await text('#tune-note'), /interrupted/)
  await page.selectOption('#pads-list', '0')
  await click('#tune-measure')
  await mock({ pads: [{ ...resting, revision: 9 }, null, null, null] })
  await page.waitForFunction(() => document.querySelector('#tune-note').textContent.includes('interrupted'))
  await click('#tune-measure')
  await page.evaluate(() => window.dispatchEvent(new Event('blur')))
  assert.match(await text('#tune-note'), /interrupted/)
  await page.evaluate(() => window.dispatchEvent(new Event('focus')))
  await page.waitForSelector('#pads-face[data-active=true]')
  await click('#tune-measure')
  await page.evaluate(() => { window.mock.padClock += 300 })
  await page.waitForFunction(() => document.querySelector('#tune-note').textContent.includes('interrupted'))
  await click('#tune-measure')
  await mock({ pads: [null, null, null, null] })
  await page.waitForFunction(() => document.querySelector('#tune-note').textContent.includes('interrupted'))
  assert.ok(await page.isDisabled('#tune-measure'))
  await mock({ pads: [{ ...resting, buttons: 256 }, null, null, null] })
  await page.waitForSelector('#pads-face[data-active=true]')
  await click('#tune-measure')
  await page.waitForFunction(() => document.querySelector('#tune-note').textContent.includes('Input detected'))
  await mock({ pads: [resting, null, null, null] })
  await click('#tune-measure')
  await page.waitForFunction(() => document.querySelector('#tune-note').textContent.includes('Suggested'), null, { timeout: 10000 })
  await page.evaluate(() => {
    delete performance.now
    delete window.mock.padClock
  })
  assert.equal(await page.inputValue('#tune-left'), '22')
  assert.equal(await page.inputValue('#tune-right'), '10')
  assert.equal(await page.inputValue('#tune-trigger'), '6')
  assert.equal(await page.isChecked('#tune-raw'), false)
  assert.ok(await page.isChecked('#tune-custom'))
  await click('#tune-smooth')
  await page.locator('#tune-vibration').press('Home')
  await page.selectOption('#tune-face', 'both')
  await mock({ pads: [{ ...resting, buttons: 0x5008 }, null, null, null] })
  await page.waitForFunction(() => document.querySelector('#pads-reading').textContent === 'Pressed →  ·  Y  ·  B')
  assert.equal((await calls('mac_options')).length, beforeTuning)
  await mock({ fail: 'mac_options' })
  await click('#tune-save')
  await page.waitForFunction(() => document.querySelector('#tune-note').textContent.includes('Could not save'))
  assert.equal(await page.locator('#pads-dialog img').count(), 0)
  await mock({ fail: null })
  await click('#tune-save')
  await page.waitForSelector('#pads-dialog[open]', { state: 'detached' })
  const tuned = (await calls('mac_options')).at(-1).args.options.controls
  assert.deepEqual(tuned.tune, { left: 22, right: 10, trigger: 6, smooth: true })
  assert.equal(tuned.vibration, 0)
  assert.equal(tuned.face, 'both')
  assert.equal(tuned.deadzone, true)
  await click('[data-page=settings]')
  await click('#settings-wine')
  await click('#wine-controller')
  assert.ok(await page.isDisabled('#pad-deadzone'))
  assert.match(await text('#pad-tune-note'), /Vibration 0%/)
  await fits()
  await click('#pad-hide')
  assert.deepEqual((await calls('mac_options')).at(-1).args.options.controls.tune, tuned.tune)
  await click('#pad-hide')
  await mock({ pads: [null, null, null, null] })
  await click('#pads-settings')
  assert.equal(await page.inputValue('#tune-left'), '22')
  await click('#tune-reset')
  await click('#pads-close')
  await click('#pads-settings')
  assert.equal(await page.inputValue('#tune-left'), '22')
  await click('#tune-reset')
  await click('#tune-save')
  await page.waitForSelector('#pads-dialog[open]', { state: 'detached' })
  assert.equal((await calls('mac_options')).at(-1).args.options.controls.tune, null)
  assert.ok(await active('#pad-deadzone'))
  assert.ok(await page.isChecked('#pad-deadzone'))
  await click('[data-page=mac]')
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
      controls: { tune: null, face: 'off', vibration: null, layout: 'pc', throttle: 500, triggerKeys: true, flightMouse: true, aimSpeed: 75, vehicleLook: 125, mapWheel: true, fastSwipe: true, rawThread: true, menuF6: true, legacyWheel: true, padPoll: 4, padWake: true, deadzone: true, hidePointer: true, padMenu: true },
      d3dMetal: true, sharedLimits: true, legacyMemory: true, legacyShaders: true, legacyMesh: true, legacyLink: true, legacyReplay: true, legacyWeights: true, legacyTriangle: true, rayWalks: 'software', legacyViews: true, legacyRgb32: true, legacyQueue: true, legacyIndex: true, library: true, legacySplitUnknown: true, tiles: true, legacyLockRecovery: true, legacyVolume: true, legacySize: true, legacyOffsets: true, legacyGradients: true, legacyGather: true, lightCopy: true, presentMax: 1080, legacyAtomics: true, legacyBallot: true, umax: true, legacyStores: true, legacyTls: true, legacyZero: true, legacyClwb: true, splitWide: true, legacyFocus: true, legacyKeys: true, legacyScroll: true, legacyPressure: true, legacyBudget: true, legacyOutput: true, legacySpatialWait: true, spatialRetry: true, cushion: true, applePads: true, appleRumble: true, backupBeforePlay: false, legacyMonitor: false, legacyReports: true, stereoMix: true, legacyAvx: true, legacyTranslator: true, resolution: '1280x720', borderless: true, rayTracing: 'off' })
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
  assert.deepEqual((await calls('mac_reveal_report')).at(-1).args, { id: 3, step: 12 })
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
  await click('#manage-paths')
  await click('[data-forget=game]')
  assert.equal(await active('#launch'), false)
  assert.equal(await page.locator('#check-imports').count(), 0)
  assert.equal(await active('#prepare-open'), false)
  await click('[data-select=game]')
  assert.match(await text('#checklist-progress'), /All 4 steps ready/)
  assert.equal(await page.locator('#checklist-steps [data-done=true]').count(), 4)
  assert.equal(await page.locator('#checklist-steps [data-open-setup]').count(), 0)
  assert.equal(await page.locator('#about-ready').textContent(), 'All setup steps are ready.')
  await fits()
  await click('#manage-paths')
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
    assert.deepEqual(request, { action, confirmed: preflight.confirmed, expected: 'shown' })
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
  assert.ok(await page.isHidden('#frames-output-tab'))
  assert.equal(await active('#fps-monitor'), false)
  await click('#launch')
  await click('#fps-monitor')
  assert.equal(await page.getAttribute('#fps-monitor', 'aria-current'), 'page')
  await click('[data-page=console]')
  assert.equal(await page.getAttribute('[data-page=console]', 'aria-current'), 'page')
  assert.ok(await page.isHidden('#frames'))
  await click('#frames-output-tab')
  await fits()
  assert.ok(await page.locator('#frames').evaluate(panel => panel.scrollWidth <= panel.clientWidth && panel.scrollHeight <= panel.clientHeight))
  assert.equal(await text('#frames-render'), '50.0')
  assert.match(await text('#frames-window'), /Output 2560 × 1440 · Window 1280 × 720 · Smaller window/)
  assert.match(await text('#frames-gaps'), /25 output intervals · Median 10.5 ms · P95 10.5 ms/)
  assert.equal(await text('#frames-output'), '85.0')
  assert.equal(await text('#frames-gpu'), '—')
  assert.equal(await text('#frames-memory'), '2500 / 4096')
  assert.equal(await text('#frames-mean'), '50.0')
  assert.equal(await text('#frames-low'), '50.0')
  assert.equal(await text('#frames-p99'), '20.0 ms')
  assert.match(await text('#frames-power'), /fair.*Low Power Mode on/)
  assert.match(await text('#frames-count'), /100 rendered frames/)
  assert.match(await page.getAttribute('#frames-trace','d'), /^M[0-9]/)
  assert.doesNotMatch(await text('#frames'), /Private session/)
  assert.equal(await page.locator('#frames img').count(), 0)
  assert.ok(await page.isHidden('#output'))
  assert.ok(await page.isHidden('#follow'))
  await click('#wine-output')
  assert.match(await text('#output'), /Private session/)
  await checkConsole({ page, click, text, fits })
  assert.ok(await page.isHidden('#frames'))
  await click('#frames-output-tab')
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
  // The next session poll refreshes Saves automatically and hides the
  // busy notice. Clicking Retry here can race its removal on a slow Mac.
  await page.waitForFunction(n => window.mock.calls.filter(c => c.name === 'mac_saves').length > n, count)
  assert.equal((await calls('mac_saves')).at(-1).args.request.kind, 'list')
  await page.waitForSelector('#notice', { state: 'hidden' })
  await click('[data-page=console]')
  await click('#frames-output-tab')
  assert.match(await text('#frames-state'), /Final sample/)
  assert.match(await text('#frames-count'), /100 rendered frames/)
  assert.match(await text('#frames-power'), /Last Mac reading/)
  await click('#console-history')
  await page.waitForSelector('#run-table')
  assert.equal(await page.locator('#run-a option').count(), 1)
  assert.match(await text('#run-rows'), /50\.0/)
  await click('#run-close')
  assert.equal((await calls('mac_gamepads')).length, closedAt)
  assert.deepEqual(errors, [])
  console.log('Mac preview passed. Checked layout, native menu events, controllers, Metal, batch checks, settings, saves, paths, launch and session logs.')
} finally {
  await browser?.close()
  await server.close()
}
