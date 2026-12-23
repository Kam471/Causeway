// npm run build && npm run test:ui. An isolated, headless browser with a synthetic Tauri
// bridge. Uses installed Chrome by default, or set PW_CHROME to a Chromium executable.
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { preview } from 'vite'
import { REOFFER_KEY } from '../../src/advice.ts'
import { parse } from '../../tests/switch-fixture.ts'
import { verifyUpdateFlow } from './updates.mjs'
import { verifyWelcome } from './welcome.mjs'
import { verifyCoop } from './coop.mjs'
import { verifyPanel } from './panel.mjs'
import { verifyIniReview } from './ini.mjs'
import { checkPrepStatus } from './prep.mjs'
import { verifyController } from './controller.mjs'
import { verifyProfiles } from './profiles.mjs'
import { verifyHardwarePresets } from './presets.mjs'
import { verifyHistory } from './edits.mjs'
import { verifyQuietGame } from './quiet.mjs'
import { verifyForeignFiles } from './foreign.mjs'
import { verifyMfgUnlocker } from './mfg.mjs'

const { chromium } = createRequire(import.meta.url)('playwright-core')
const mock = readFileSync(new URL('./mock.js', import.meta.url), 'utf8')
const server = await preview({ preview: { host: '127.0.0.1', port: 0, open: false } })
let browser
try {
  browser = await chromium.launch({ headless: true, ...(process.env.PW_CHROME
    ? { executablePath: process.env.PW_CHROME } : { channel: 'chrome' }) })
  const page = await browser.newPage({ viewport: { width: 1040, height: 700 }, reducedMotion: 'reduce' })
  const errors = []
  page.on('pageerror', e => errors.push(e.message))
  const url = server.resolvedUrls.local[0]
  await page.route('**/*', route => route.request().url().startsWith(url) ? route.continue() : route.abort())
  await page.addInitScript(mock)
  await page.addInitScript(() => {
    localStorage.setItem('causeway.onboarded', '1')
    localStorage.setItem('causeway.welcome.v2', '1')
    localStorage.setItem('causeway.seen', JSON.stringify({ version: '0.1.0', build: 'ab-1230', names: [] }))
  })
  await page.goto(url)
  await page.waitForSelector('#tab-play')
  await page.evaluate(() => {
    const api = window.__TAURI_INTERNALS__
    const invoke = api.invoke
    const runs = [54, 46, 42].map((fpsMedian, i) => ({
      exists: true, sourceName: i ? 'run' + i + '.log' : 'play.log',
      started: '2026-01-01T' + (12 - i) + ':00:00', ended: '2026-01-01T' + (12 - i) + ':05:00',
      outcome: 'clean', cleanEnd: true, seconds: 300, fpsMedian, fpsLow: 30, fpsSamples: 3,
      fpsTrace: [45, fpsMedian, 52], hitches: i, errors: 0, warns: 0, firstError: '', lines: 30,
      resolution: '1920x1080', upscaler: 'DLSS', upscalerScale: '0.5', hdr: 'off', rayTracing: 'full',
      fgPresentedEachLast: 2, fgResult39Episodes: 0, fgResult39Lines: 0, rrFallbacks: 0, frameWarpWarped: 0,
    }))
    runs[0].fgSamples = 100
    runs[0].fgSingle = 5
    runs[0].longestHitchMs = 161
    runs[0].perf = {
      busyMs: 60000, generatingTargetMs: 60000, singleMs: 3000, longestSingleMs: 3000, overMs: 18000,
      singleOverMs: 2000, lowestMarginMib: -256, baseFps: 54, reportedFps: 101, p95Ms: 24, p99Ms: 32,
      frames: 3240, startOffset: 60, binWidth: 30,
      bands: [
        { busyMs: 30000, singleMs: 3000, overMs: 3000, memoryMs: 30000, tightest: { usedMib: 13150, budgetMib: 13000, second: 88 } },
        { busyMs: 30000, singleMs: 0, overMs: 15000, memoryMs: 30000, tightest: { usedMib: 12256, budgetMib: 12000, second: 102 } },
      ],
    }
    runs[0].frameCap = 60
    runs[0].memoryTrail = {
      reports: 3, firstUsed: 12600, lastUsed: 12018,
      tightest: { used: 12256, budget: 12000, tracked: 10900, free: 490, kept: 600, shared: 970, sharedBudget: 16500 },
    }
    runs[1].perf = {
      ...runs[0].perf, lowestMarginMib: null, baseFps: 46, reportedFps: 92, frames: 2760,
      singleMs: 0, overMs: 0, singleOverMs: 0, longestSingleMs: 0, bands: [],
    }
    runs[0].perf.reflex = { windows: 3, medianUs: 156000, p95Us: 189000 }
    Object.assign(runs[0].perf.bands[0], {
      frames: 1500, frameUs: 30000000, reportedFrames: 3000, over50: 1, longestUs: 54000,
      gaps: { count: 21, short: 0, long: 1, peakUs: 17400, pairs: 20, changeUs: 34000 },
      reflex: { windows: 3, medianUs: 156000, p95Us: 189000 },
    })
    Object.assign(runs[0].perf.bands[1], {
      frames: 1740, frameUs: 30000000, reportedFrames: 3060, over50: 0, longestUs: 36000,
    })
    runs[2].monitorCoverage = {
      samples: 52, lastSecond: 51, afterWarmup: 0, knownFocus: 0, focused: 0, knownGpu: 0, peakGpu: 0,
      window: { last: [5120, 1440, 1024, 768], samples: 47, scaledDown: 46, changed: true },
    }
    window.sessionRequests = []
    window.writes = []
    let ultrawide = 'installed'
    window.removals = []
    Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText: async t => { window.packageCopy = t } } })
    const uwOriginal = { revision: '1', resolution: { mode: 'layer' }, fields: { safezone_min_x: '0.5625', loading_art: 'fit' }, canUndo: false }
    let uw = uwOriginal
    window.uwWrites = []
    api.invoke = async (command, args) => {
      if (command === 'ultrawide_read') return structuredClone(uw)
      if (command === 'ultrawide_edit') {
        window.uwWrites.push(args.change)
        if (window.rejectWide || args.change.revision !== uw.revision) throw Error('Reload before saving.')
        uw = args.change.op === 'undo' ? uwOriginal : {
          revision: '2', resolution: uw.resolution, fields: { ...uw.fields, ...args.change.edits }, canUndo: true,
        }
        return structuredClone(uw)
      }
      if (command === 'addons_list') {
        return [...await invoke(command, args), {
          id: 'vi-ultrawide', name: 'VI-Ultrawide', why: 'Keeps uw-options.ini', size: 433152, optional: true,
          needed: false, byGame: false, removable: ultrawide === 'installed', status: ultrawide,
        }, {
          id: 'variable-weather', name: 'Variable Weather', why: '', size: 128, needed: false, byGame: false,
          removable: true, status: 'installed',
          package: {
            source: 'https://github.com/example/Weather/releases/download/v2/test.zip', target: 'mods-weather',
            selected: ['w.dll', 'w.ini'], preserved: ['w.ini', '<img src=x>'], sha256: 'a'.repeat(64),
            removable: ['w.dll', 'w.log'], settings: ['w.ini'], signer: null,
          },
        }]
      }
      if (command === 'addon_remove' && args?.id === 'variable-weather') {
        window.removals.push(args.clearSettings)
        return 'Removed'
      }
      if (args?.id === 'vi-ultrawide') {
        if (command === 'addon_remove') ultrawide = 'disabled'
        else if (command === 'addon_install') ultrawide = 'installed'
        else throw Error('Unexpected command for VI-Ultrawide')
        return 'VI-Ultrawide ' + ultrawide
      }
      if (command === 'last_session' || command === 'session_history') window.sessionRequests.push([command, args.request])
      if (command === 'last_session') return runs[0]
      if (command === 'session_history') return { sessions: runs, scanned: 3, skipped: 0 }
      if (command === 'apply_settings_code') {
        window.writes.push(args)
        if (window.failWrite) throw Error('Simulated write error')
        const state = structuredClone(await invoke('load'))
        for (const row of state.switches) {
          row.eff = args.switches[row.name] ?? row.def
          row.overridden = Boolean(args.switches[row.name])
        }
        state.reviewKey = 'new-revision'
        return { snapshot: state, skipped: 0, kept: Object.keys(args.switches).length }
      }
      return invoke(command, args)
    }
    // Initial add-on discovery can finish before the test bridge is installed.
    window.dispatchEvent(new CustomEvent('cw-addons-changed'))
  })
  const action = name => page.locator('[data-action="' + name + '"]').first()
  const tab = name => page.locator('#tab-' + name).click()
  const star = page.locator('[data-action="favorite"][data-name="LARP_HDR"]')
  const command = async query => {
    await page.keyboard.press('Control+k')
    await page.fill('#command-input', query)
    await page.keyboard.press('Enter')
  }
  const fits = async () => {
    const overflow = await page.locator('#canvas').evaluate(e => e.scrollWidth - e.clientWidth)
    assert.ok(overflow <= 1, 'horizontal scrolling in launcher')
  }
  assert.ok(!await page.evaluate(() => window.__MOCK_CALLS.includes('session_history')))
  await tab('support')
  await action('open-addons').click()
  await page.waitForSelector('#cw-addons-section h3:focus')
  // The local package review stays intact over list refreshes. Never touch
  // the desktop clipboard or let confirmation spill into the next review.
  const pkg = action => page.locator('[data-cw-package="' + action + '"][data-id="variable-weather"]')
  const removeWeather = page.locator('[data-cw-addon="remove"][data-id="variable-weather"]')
  await pkg('details').click()
  assert.match(await page.innerText('.cw-package'), /example\/Weather.*v2/)
  assert.match(await page.innerText('.cw-package'), /Keeps on update/)
  assert.equal(await page.locator('.cw-package img').count(), 0)
  await pkg('link').click()
  assert.equal(await page.evaluate(() => window.packageCopy), 'https://github.com/example/Weather/releases/tag/v2')
  await pkg('hash').click()
  assert.equal(await page.evaluate(() => window.packageCopy), 'a'.repeat(64))
  await fits()
  await page.keyboard.press('Escape')
  assert.equal(await pkg('details').getAttribute('aria-expanded'), 'false')
  await removeWeather.click()
  assert.ok(await pkg('cancel').evaluate(e => document.activeElement === e))
  assert.equal(await pkg('clear').isChecked(), false)
  assert.match(await page.innerText('.cw-package-remove'), /settings will stay/)
  await pkg('clear').check()
  assert.match(await pkg('confirm').innerText(), /delete settings/)
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('cw-addons-changed')))
  await page.waitForFunction(() => document.querySelector('[data-cw-package="clear"]')?.checked)
  await pkg('cancel').click()
  assert.ok(await removeWeather.evaluate(e => document.activeElement === e))
  assert.deepEqual(await page.evaluate(() => window.removals), [])
  await removeWeather.click()
  assert.equal(await pkg('clear').isChecked(), false)
  await pkg('confirm').click()
  await removeWeather.waitFor()
  await removeWeather.click()
  await pkg('clear').check()
  await pkg('confirm').click()
  await page.waitForFunction(() => window.removals.length === 2)
  assert.deepEqual(await page.evaluate(() => window.removals), [false, true])
  await page.evaluate(() => { delete navigator.clipboard })
  const wideButton = page.locator('[data-cw-addon][data-id="vi-ultrawide"]')
  await wideButton.waitFor()
  assert.equal(await wideButton.innerText(), 'Disable')
  await wideButton.click()
  await page.waitForSelector('[data-cw-addon="install"][data-id="vi-ultrawide"]:enabled')
  assert.equal(await wideButton.innerText(), 'Enable')
  assert.ok(await wideButton.evaluate(button => document.activeElement === button), 'Return focus to Enable')
  await page.keyboard.press('Enter')
  await page.waitForSelector('[data-cw-addon="remove"][data-id="vi-ultrawide"]:enabled')
  assert.equal(await wideButton.innerText(), 'Disable')
  assert.ok(await wideButton.evaluate(button => document.activeElement === button), 'Return focus to Disable')
  const uw = op => page.locator('[data-uw="' + op + '"]').first()
  await uw('toggle').click()
  const safeX = page.locator('#uw-safezone_min_x')
  await safeX.waitFor()
  assert.match(await page.innerText('#uw-editor .uw-caption'), /5120 × 1440/)
  assert.match(await page.innerText('#uw-mode'), /HUD size stays saved/)
  assert.equal(await page.getAttribute('#uw-fov_scale', 'aria-valuetext'), 'Default')
  await page.locator('#uw-fov_scale').press('ArrowRight')
  assert.equal(await page.getAttribute('#uw-fov_scale', 'aria-valuetext'), '101%')
  await page.locator('[data-uw="reset"][data-key="fov_scale"]').click()
  assert.equal(await page.getAttribute('#uw-fov_scale', 'aria-valuetext'), 'Default')
  assert.equal(await safeX.inputValue(), '56.25')
  assert.equal(await uw('apply').isDisabled(), true)
  const safeY = page.locator('#uw-safezone_min_y')
  const initialY = await safeY.inputValue()
  assert.equal(await uw('cinema').getAttribute('aria-pressed'), 'false')
  await uw('cinema').click()
  assert.equal(await uw('cinema').getAttribute('aria-pressed'), 'true')
  assert.equal(await safeX.inputValue(), '65.63')
  assert.equal(await safeY.inputValue(), initialY)
  assert.match(await page.innerText('#uw-width'), /3360 px.*880 px per side/)
  await uw('center').click()
  assert.equal(await uw('cinema').getAttribute('aria-pressed'), 'false')
  assert.equal(await uw('center').getAttribute('aria-pressed'), 'true')
  assert.match(await page.innerText('#uw-width'), /2560 px.*1280 px per side/)
  assert.match(await page.innerText('#uw-help'), /in the game/)
  await page.locator('[data-uw-art]').selectOption('fill')
  assert.equal(await safeX.inputValue(), '50')
  await safeX.press('ArrowLeft')
  assert.equal(await safeX.inputValue(), '49')
  assert.equal(await uw('center').getAttribute('aria-pressed'), 'false')
  await safeX.press('ArrowRight')
  assert.equal(await safeX.inputValue(), '50')
  await page.evaluate(() => { window.rejectWide = true })
  await uw('apply').click()
  await page.locator('#uw-editor [role="alert"]').waitFor()
  await uw('toggle').click()
  await uw('toggle').click()
  assert.equal(await safeX.inputValue(), '50')
  await page.evaluate(() => { window.rejectWide = false })
  await uw('apply').click()
  await uw('undo').waitFor()
  assert.deepEqual(await page.evaluate(() => window.uwWrites[1]), {
    op: 'apply', revision: '1', edits: { safezone_min_x: '0.5', loading_art: 'fill' },
  })
  await uw('undo').click()
  await page.locator('#uw-editor .uw-note', { hasText: 'Restored' }).waitFor()
  assert.equal(await safeX.inputValue(), '56.25')
  assert.deepEqual(await page.evaluate(() => window.uwWrites[2]), { op: 'undo', revision: '2' })
  await fits()
  await uw('toggle').click()
  assert.ok(await page.locator('#cw-addons .cw-addon-group').count() >= 2)
  const mods = page.locator('#cw-vise')
  await mods.locator('[data-vm="open"]').click()
  const luau = mods.getByRole('switch', { name: 'Luau', exact: true })
  await luau.click()
  await mods.getByText(/Luau is off/).waitFor()
  assert.equal(await luau.getAttribute('aria-checked'), 'false')
  await luau.click()
  await mods.locator('[data-vm="cancel"]').click()
  assert.equal(await luau.getAttribute('aria-checked'), 'false')
  await luau.press('Enter')
  await mods.locator('[data-vm="confirm"]').click()
  await mods.locator('[data-id="plugin/vise-luau.asi"][aria-checked="true"]').waitFor()
  assert.ok(await luau.evaluate(e => e === document.activeElement))
  const modSearch = mods.getByRole('searchbox')
  await modSearch.fill('scenic')
  assert.equal(await mods.getByRole('switch').count(), 1)
  await modSearch.fill('')
  assert.equal(await mods.getByRole('switch').count(), 10)
  await page.setViewportSize({ width: 820, height: 560 })
  await fits()
  await mods.locator('[data-vm="open"]').click()
  await page.setViewportSize({ width: 1040, height: 700 })
  await fits()
  for (const id of ['appearance', 'addons', 'storage', 'controls', 'activity', 'about']) {
    await page.click('#section-' + id)
    assert.equal(await page.getAttribute('#section-' + id, 'aria-pressed'), 'true')
    await fits()
  }
  await tab('updates')
  await page.click('#update-advanced summary')
  await page.click('#update-tests')
  await page.waitForSelector('#update-advanced[open] #update-tests:checked')
  await tab('setup')
  await page.click('#pc-passed summary')
  await page.waitForSelector('#pc-passed[open] .cw-pc-row')
  await tab('support')
  const input = page.locator('#settings-code')
  const apply = action('apply-settings-code')
  await input.fill('LARP_HDR=0')
  await apply.click()
  assert.match(await page.innerText('#settings-preview'), /LARP_HDR/)
  assert.equal(await page.evaluate(() => window.writes.length), 0)
  await input.fill('LARP_HDR=1')
  assert.equal(await page.isVisible('#settings-preview'), false)
  await input.fill('LARP_HDR=0')
  await apply.click()
  await apply.click()
  await action('undo-last').waitFor()
  const first = await page.evaluate(() => window.writes[0])
  assert.equal(first.expected, 'test-revision')
  assert.equal(first.switches.LARP_HDR_PAPER_WHITE.val, '"240"')
  await page.evaluate(() => { window.failWrite = true })
  await action('undo-last').click()
  await page.waitForFunction(() => window.writes.length === 2)
  assert.equal(await page.evaluate(() => window.writes[1].expected), 'new-revision')
  await page.evaluate(() => { window.failWrite = false })
  await action('undo-last').click()
  await action('undo-last').waitFor({ state: 'hidden' })
  await input.fill('{}')
  await apply.click()
  assert.equal(await page.evaluate(() => window.writes.length), 3)
  await tab('profiles')
  await page.evaluate(() => {
    const api = window.__TAURI_INTERNALS__
    const invoke = api.invoke
    window.capWrites = []
    window.rejectProfile = true
    api.invoke = async (cmd, args) => {
      if (cmd === 'save_profile' || cmd === 'apply_profile') {
        window.capWrites.push([cmd, args])
        if (window.rejectProfile) throw Error('Cannot write launcher.json')
        const state = structuredClone(await invoke('load'))
        state.profiles.push({ ...state.profiles[0], name: 'City', active: cmd === 'apply_profile',
          frameRate: 40, revision: 'city-id' })
        if (cmd === 'apply_profile') {
          state.profiles[0].active = false
          state.frameRate = '40'
          state.reviewKey = 'city-active'
        }
        return state
      }
      return invoke(cmd, args)
    }
  })
  const nameField = page.locator('#profile-name')
  const capSwitch = page.locator('#remember-profile-cap')
  assert.equal(await capSwitch.isChecked(), true)
  await nameField.fill('Retry')
  await action('save-profile').click()
  await page.waitForFunction(() => window.capWrites.length === 1)
  assert.equal(await nameField.inputValue(), 'Retry')
  assert.equal(await page.evaluate(() => window.capWrites[0][1].frameRate), '30')
  await page.evaluate(() => { window.rejectProfile = false })
  await capSwitch.uncheck()
  await action('save-profile').click()
  const choose = page.locator('[data-profile-apply="City"]')
  await choose.waitFor()
  assert.equal(await page.evaluate(() => window.capWrites[1][1].frameRate), null)
  assert.equal(await nameField.inputValue(), '')
  assert.match(await page.innerText('.cw-profile:last-child'), /40 FPS cap/)
  await fits()
  await choose.click()
  await action('undo-last').waitFor()
  assert.deepEqual(await page.evaluate(() => window.capWrites[2][1]), {
    name: 'City', revision: 'city-id', expected: 'test-revision', expectedFrameRate: '30',
  })
  await action('undo-last').click()
  await action('undo-last').waitFor({ state: 'hidden' })
  const undo = await page.evaluate(() => window.writes.at(-1))
  assert.equal(undo.expected, 'city-active')
  assert.deepEqual(undo.restore?.cap, { expected: '40', fps: 30 })
  await tab('play')
  if (!await page.locator('#game-graphics').count()) await action('home-more').click()
  await page.click('#game-graphics')
  await page.waitForSelector('[data-graphics-memory] .rh-memory')
  assert.match(await page.innerText('[data-graphics-memory]'), /256 MiB over/)
  await action('memory-history').click()
  await page.waitForSelector('#run-comparison svg')
  const calls = await page.evaluate(() => window.sessionRequests.slice(-2))
  assert.deepEqual(calls.map(c => c[0]), ['last_session', 'session_history'])
  assert.equal(calls[0][1], calls[1][1])
  assert.ok(calls[0][1] > 0)
  await page.locator('[data-recap] .rh-memory [data-health-jump]').click()
  assert.equal(await page.inputValue('[data-recap] [data-health-range]'), '1')
  const timeline = page.locator('[data-recap] .run-health')
  const pressed = () => timeline.locator('button[data-health-view][aria-pressed=true]').getAttribute('data-health-view')
  const view = name => timeline.locator('button[data-health-view="' + name + '"]')
  const output = () => timeline.locator('output').innerText()
  assert.match(await output(), /256 MiB over at 01:42/)
  assert.equal(await pressed(), 'memory')
  await view('spacing').click()
  assert.match(await output(), /Spacing · No sample/)
  assert.equal(await timeline.locator('.rh-bars [data-empty]').count(), 1)
  await timeline.getByRole('button', { name: 'Most uneven spacing' }).click()
  assert.equal(await pressed(), 'spacing')
  assert.match(await output(), /1\.7 ms mean gap change/)
  await timeline.locator('[data-health-range]').press('ArrowRight')
  assert.match(await output(), /No sample/)
  assert.equal(await timeline.locator('[data-health-range]').getAttribute('aria-valuetext'), await output())
  await view('fps').click()
  assert.match(await output(), /58\.0 base FPS/)
  await timeline.getByRole('button', { name: 'Slowest frame' }).click()
  assert.equal(await pressed(), 'frame')
  assert.match(await output(), /54\.0 ms slowest frame/)
  await view('reflex').click()
  assert.match(await output(), /52\.0 ms/)
  await timeline.locator('.rh-bars span').last().click()
  assert.equal(await pressed(), 'reflex')
  assert.match(await output(), /No sample/)
  await view('load').click()
  assert.match(await output(), /256 MiB over at 01:42/)
  assert.equal(await timeline.locator('.rh-legend').count(), 1)
  await fits()
  const snapshots = page.locator('[data-recap] .cw-memory-trail')
  await snapshots.locator('summary').click()
  assert.match(await snapshots.innerText(), /1,356 MiB/)
  await snapshots.locator('summary').click()
  await view('spacing').click()
  for (const [button, filename, width] of [
    [page.locator('[data-recap] [data-action="health-image"]'), 'causeway-session.png', 970],
    [action('compare-image'), 'causeway-comparison.png', 1584],
  ]) {
    await button.click()
    const modal = page.locator('dialog.cw-png-preview')
    await modal.waitFor()
    const alt = await modal.locator('canvas').getAttribute('aria-label')
    assert.match(alt, /54.0 base FPS/)
    assert.doesNotMatch(alt, /play\.log|run1\.log/i)
    const download = page.waitForEvent('download')
    await modal.locator('[data-png=save]').click()
    const saved = await download
    assert.equal(saved.suggestedFilename(), filename)
    const raw = readFileSync(await saved.path())
    assert.equal(raw.slice(1, 4).toString(), 'PNG')
    assert.equal(raw.readUInt32BE(16), width)
    assert.equal(raw.readUInt32BE(20), width === 970 ? 1197 : 1116)
    if (width === 970) assert.match(alt, /Mean gap change by time window/)
    await page.keyboard.press('Escape')
    await modal.waitFor({ state: 'detached' })
    assert.ok(await button.evaluate(node => document.activeElement === node))
  }
  assert.match(await page.innerText('.run-metrics'), /\+8\.0/)
  assert.equal(await page.locator('#compare-extra').isVisible(), false)
  await action('compare-details').click()
  assert.equal(await page.locator('#compare-extra').isVisible(), true)
  await action('swap-runs').click()
  assert.equal(await page.locator('#compare-extra').isVisible(), true)
  await action('compare-details').click()
  assert.equal(await page.locator('#compare-extra').isVisible(), false)
  assert.match(await page.innerText('.run-metrics'), /-8\.0/)
  await page.selectOption('#compare-baseline', { index: 2 })
  assert.match(await page.innerText('.run-metrics'), /\+4\.0/)
  await page.locator('[data-action="history-toggle"]').last().click()
  assert.match(await page.innerText('.cw-history-detail .rh-coverage'), /51 s.*60 s.*5120×1440.*46 of 47/)
  assert.equal(await page.locator('.cw-history-detail [data-action="health-image"]').count(), 0)
  await page.locator('[data-action="history-toggle"]').last().click()
  const names = page.locator('[data-session-label]')
  await action('history-toggle').first().click()
  await names.first().fill('City 30×4 <b>local</b>')
  await names.first().press('Enter')
  await page.waitForSelector('.cw-session-name')
  assert.equal(await page.innerText('.cw-session-name'), 'City 30×4 <b>local</b>')
  assert.equal(await page.locator('.cw-session-name b').count(), 0)
  assert.match(await page.innerText('#compare-baseline'), /City 30×4/)
  const exportWait = page.waitForEvent('download')
  await action('compare-export').click()
  const exportFile = await exportWait
  assert.equal(exportFile.suggestedFilename(), 'causeway-comparison.csv')
  const comparison = readFileSync(await exportFile.path(), 'utf8')
  assert.match(comparison, /Median FPS,[\d.]+,[\d.]+,4\.0/)
  assert.doesNotMatch(comparison, /City|local|\.log/i)
  await action('session-hide').click()
  assert.equal(await page.locator('[data-graphics-memory] .rh-memory').count(), 0)
  assert.equal(await page.locator('.cw-history-row').count(), 2)
  assert.doesNotMatch(await page.innerText('#compare-baseline'), /City 30×4/)
  await action('history-refresh').click()
  await action('history-restore').click()
  assert.equal(await page.locator('.cw-history-row').count(), 3)
  assert.equal(await page.innerText('.cw-session-name'), 'City 30×4 <b>local</b>')
  await names.first().fill('')
  await action('session-label').click()
  assert.equal(await page.locator('.cw-session-name').count(), 0)
  await page.evaluate(() => {
    const api = window.__TAURI_INTERNALS__
    const invoke = api.invoke
    window.gpuChecks = 0
    api.invoke = async (cmd, args) => {
      if (cmd !== 'gpu_apps') return invoke(cmd, args)
      window.gpuChecks++
      return new Promise(resolve => { window.gpuResult = resolve })
    }
  })
  await page.locator('[data-recap] [data-action="gpu-now"]').click()
  const checkApps = action('gpu-check')
  const results = page.locator('#gpu-results')
  await page.waitForSelector('.gpu-apps button[aria-busy="true"]')
  await checkApps.evaluate(b => b.click())
  assert.equal(await page.evaluate(() => window.gpuChecks), 1)
  await page.evaluate(() => window.gpuResult([{ name: 'Editor <img>', mib: 1024 }, { name: '文'.repeat(64), mib: 240 }]))
  await results.locator('ol').waitFor()
  assert.equal(await results.locator('li').count(), 2)
  assert.match(await results.innerText(), /Editor <img>/)
  assert.equal(await results.locator('img').count(), 0)
  assert.equal(await page.evaluate(() => JSON.stringify(localStorage).includes('Editor <img>')), false)
  await fits()
  await action('gpu-hide').click()
  assert.equal(await results.textContent(), '')
  assert.ok(await checkApps.evaluate(b => b === document.activeElement))
  await checkApps.click()
  await page.evaluate(() => window.gpuResult([]))
  await results.getByText(/No other readable/).waitFor()
  await checkApps.click()
  await page.evaluate(() => window.gpuResult([{ name: 'Q:/private/sample.exe', mib: 512 }]))
  await results.getByText(/No GPU estimate/).waitFor()
  assert.doesNotMatch(await results.innerText(), /private/)
  await checkApps.click()
  await tab('switches')
  await page.evaluate(() => window.gpuResult([{ name: 'Late entry', mib: 640 }]))
  assert.equal(await page.evaluate(() => window.gpuChecks), 4)
  assert.equal(await results.count(), 0)
  await star.click()
  assert.equal(await star.getAttribute('aria-pressed'), 'true')
  await page.reload()
  await page.waitForSelector('#tab-play')
  await command('pinned switches')
  assert.equal(await star.getAttribute('aria-pressed'), 'true')
  await page.setViewportSize({ width: 820, height: 560 })
  await fits()
  await star.click()
  await action('favorite-browse').click()
  assert.equal(await star.getAttribute('aria-pressed'), 'false')
  await command('optional runtimes')
  await page.waitForSelector('#cw-addons-section')
  await fits()
  // Exercise the actual release catalog, including the guarded assignments missing from
  // the short demo fixture. Use a fresh page so the fixtures have no shared local state.
  const shipped = parse(readFileSync(new URL('../../../package/play/bin/launch.ps1', import.meta.url), 'utf8'))
  await verifyPanel(browser, url, mock, shipped)
  const full = await browser.newPage({ viewport: { width: 820, height: 560 }, reducedMotion: 'reduce' })
  full.on('pageerror', e => errors.push(e.message))
  await full.route('**/*', route => route.request().url().startsWith(url) ? route.continue() : route.abort())
  await full.addInitScript(mock)
  await full.addInitScript(({ catalog, seenKey }) => {
    window.__MOCK_SWITCHES = catalog
    localStorage.setItem('causeway.mode', 'advanced')
    localStorage.setItem('causeway.lastNews', JSON.stringify({ build: 'ab-1230', names: ['LARP_ANISOTROPY'], added: 1, oldBuild: 'v44', oldVersion: '1.4.36' }))
    localStorage.setItem('causeway.onboarded', '1')
    localStorage.setItem('causeway.welcome.v2', '1')
    const current = { version: '0.1.0', build: 'ab-1230' }
    localStorage.setItem('causeway.seen', JSON.stringify({ ...current, names: [] }))
    // Exercise a manual scan on a returning profile. Otherwise the delayed
    // update check can finish mid-click and remove the button under the pointer.
    localStorage.setItem(seenKey, JSON.stringify({ ...current, sig: '' }))
  }, { catalog: shipped, seenKey: REOFFER_KEY })
  await full.goto(url)
  await full.waitForSelector('#tab-play')
  assert.equal(await full.locator('.coast-mark title').textContent(), 'Causeway')
  assert.equal(await full.locator('#cw-mark-sun').count(), 1)
  const iconURL = await full.locator('link[rel="icon"]').evaluate(link => link.href)
  const iconResponse = await full.request.get(iconURL)
  assert.ok(iconResponse.ok())
  const iconData = await iconResponse.body()
  assert.deepEqual(iconData, readFileSync(new URL('../../src-tauri/icons/icon.ico', import.meta.url)))
  const dimensions = Array.from({ length: iconData.readUInt16LE(4) }, (_, i) => {
    const pos = 6 + 16 * i
    assert.equal(iconData[pos], iconData[pos + 1])
    assert.equal(iconData.readUInt16LE(pos + 6), 32)
    return iconData[pos] || 256
  })
  assert.deepEqual(dimensions, [16, 24, 32, 48, 64, 256])
  await full.evaluate(() => {
    const api = window.__TAURI_INTERNALS__
    const invoke = api.invoke
    window.shaderEdits = []
    window.frameEdits = []
    window.padEdits = []
    window.pairEdits = []
    api.invoke = async (cmd, args) => {
      if (cmd === 'apply_settings_code' && args.restore?.cap) {
        window.pairUndo = args
        return { snapshot: structuredClone(await invoke('load')), skipped: 0 }
      }
      if (cmd !== 'set_switches' && cmd !== 'reset_switch') return invoke(cmd, args)
      if (args.ops?.[0]?.name === 'LARP_FRAME_GENERATION') {
        window.pairEdits.push(args)
        const state = structuredClone(await invoke('load'))
        state.switches.find(s => s.name === 'LARP_FRAME_GENERATION').eff = { on: true, val: args.ops[0].val }
        if (args.frameCap) state.frameRate = String(args.frameCap.fps)
        state.reviewKey = 'pair-revision'
        return state
      }
      if (['LARP_KEYBOARD', 'LARP_PROMPTS', 'LARP_RESOLUTION', 'LARP_UPSCALER_SCALE', 'LARP_REFLEX_SLEEP'].includes(args.ops?.[0]?.name)) {
        for (const op of args.ops) {
          const row = window.__MOCK_SWITCHES.find(s => s.name === op.name)
          row.eff = { on: op.on, val: op.val ?? row.def.val }
          row.overridden = row.eff.on !== row.def.on
        }
        return structuredClone(await invoke('load'))
      }
      if (['LARP_DS_BT_HAPTICS', 'LARP_GYRO_AIM', 'LARP_TRIGGER_KEYS', 'LARP_GAS_RISE_MS', 'LARP_DPAD_KEYS', 'LARP_PAD_VIBRATION'].includes(args.ops?.[0]?.name)) {
        if (args.ops[0].name === 'LARP_DS_BT_HAPTICS') window.padEdits.push(args.ops)
        const op = args.ops[0]
        const row = window.__MOCK_SWITCHES.find(s => s.name === op.name)
        row.eff = { on: op.on, val: op.val ?? row.def.val }
        row.overridden = row.eff.on !== row.def.on
        return structuredClone(await invoke('load'))
      }
      if (args.ops?.[0]?.name === 'LARP_FRAME_GENERATOR') {
        if (window.failFrameEdit) throw new Error('Frame choices could not be saved')
        window.frameEdits.push(args.ops)
        for (const op of args.ops) {
          const row = window.__MOCK_SWITCHES.find(s => s.name === op.name)
          row.overridden = true
          row.eff = { on: op.on, val: op.val ?? row.def.val }
        }
        return structuredClone(await invoke('load'))
      }
      window.shaderEdits.push({ cmd, args })
      const row = window.__MOCK_SWITCHES.find(s => s.name === 'LARP_SHADER_REPLACE')
      row.overridden = cmd === 'set_switches'
      row.eff = row.overridden ? { on: args.ops[0].on, val: args.ops[0].val } : row.def
      return structuredClone(await invoke('load'))
    }
  })
  await full.waitForSelector('.play-shortcuts')
  assert.equal(await full.locator('.play-shortcuts button').count(), 5)
  assert.ok(await full.locator('.coast-art').evaluate(async e => { await e.decode(); return e.naturalWidth > 1024 }))
  for (const choice of ['compact', 'classic', 'lagoon']) {
    await full.click('#tab-settings')
    await full.click(`[data-look-choice="${choice}"]`)
    assert.equal(await full.getAttribute(`[data-look-choice="${choice}"]`, 'aria-pressed'), 'true')
    await full.click('#tab-play')
    assert.equal(await full.getAttribute('#app-frame', 'data-look'), choice)
    assert.equal(await full.locator('.play-shortcuts').count(), choice === 'classic' ? 0 : 1)
    assert.equal(await full.locator('.coast-art').isVisible(), choice !== 'compact')
    assert.equal(await full.locator('.cw-hero-play').isVisible(), true)
  }
  await full.click('.play-shortcuts [data-section="input"]')
  await full.waitForSelector('#game-input[aria-pressed="true"]')
  assert.equal(await full.evaluate(() => document.activeElement.id), 'game-input')
  const prompt = full.locator('[data-prompt-mode]')
  for (const [kind, val] of [['auto', 'auto'], ['keyboard', 'xbox'], ['xbox', 'xbox'], ['playstation', 'playstation'], ['live', 'live']]) {
    await prompt.selectOption(kind)
    await full.waitForFunction(([caps, name]) => {
      const read = key => window.__MOCK_SWITCHES.find(s => s.name === key).eff
      return read('LARP_KEY_PROMPTS').on === caps && read('LARP_PROMPTS').val === `"${name}"`
    }, [kind === 'keyboard', val])
    assert.equal(await prompt.inputValue(), kind)
  }
  await full.click('#game-keys summary')
  await full.click('[data-seg="input"][data-val="kbm"]')
  await full.waitForSelector('[data-seg="input"][data-val="kbm"][aria-pressed="true"]')
  assert.ok(await full.locator('#game-keys').evaluate(el => el.open && el.innerText.includes('Mouse 4')))
  const triggerKeys = full.locator('[data-feat="LARP_TRIGGER_KEYS"]')
  const dpadKeys = full.locator('[data-feat="LARP_DPAD_KEYS"]')
  assert.equal(await dpadKeys.isChecked(), false)
  await dpadKeys.locator('..').click()
  await full.waitForSelector('[data-feat="LARP_DPAD_KEYS"]:checked', { state: 'attached' })
  assert.match(await full.innerText('#game-keys'), /Left Alt \+ WASD/)
  const gas = '[data-feat-pick="LARP_GAS_RISE_MS"]'
  await full.click(gas + '[data-val="2"]')
  await full.waitForSelector(gas + '[data-val="2"][aria-pressed="true"]')
  assert.match(await full.innerText('#game-keys'), /500 ms/)
  assert.ok(!await triggerKeys.isChecked())
  await triggerKeys.locator('..').click()
  await full.waitForSelector('[data-feat="LARP_TRIGGER_KEYS"]:checked', { state: 'attached' })
  assert.match(await full.innerText('#game-keys'), /Z \/ X/)
  assert.match(await full.innerText('#game-keys'), /5% steps/)
  assert.ok(await full.locator('#canvas').evaluate(e => e.scrollWidth <= e.clientWidth + 1))
  await full.click('[data-seg="input"][data-val="pad"]')
  await full.waitForSelector('[data-seg="input"][data-val="pad"][aria-pressed="true"]')
  assert.ok(!(await full.innerText('#game-keys')).includes('Mouse 4'))
  assert.equal(await triggerKeys.count(), 0)
  assert.equal(await dpadKeys.count(), 0)
  const motors = full.getByRole('slider', { name: 'Vibration strength' })
  assert.equal(await motors.inputValue(), '100')
  await motors.press('Home')
  await full.waitForSelector('[data-feat-num="LARP_PAD_VIBRATION"][value="0"]')
  await motors.press('ArrowRight')
  await full.waitForSelector('[data-feat-num="LARP_PAD_VIBRATION"][value="5"]')
  await motors.press('End')
  await full.waitForSelector('[data-feat-num="LARP_PAD_VIBRATION"][value="100"]')
  assert.equal(await full.locator(gas).count(), 0)
  await full.click('[data-seg="input"][data-val="auto"]')
  await full.waitForSelector('[data-seg="input"][data-val="auto"][aria-pressed="true"]')
  await full.click('#game-keys summary')
  const padToggle = '[data-pill="LARP_DS_BT_HAPTICS"]'
  const gyro = '[data-feat-pick="LARP_GYRO_AIM"]'
  await full.click(gyro + '[data-val="2"]')
  await full.waitForSelector(gyro + '[data-val="2"][aria-pressed="true"]')
  await full.click(gyro + '[data-val="0"]')
  await full.waitForSelector(gyro + '[data-val="0"][aria-pressed="true"]')
  assert.ok(await full.locator('.quick-hint:visible').evaluateAll(rows =>
    rows.length > 0 && rows.every(el => el.scrollWidth <= el.clientWidth + 1 && el.scrollHeight <= el.clientHeight + 1)))
  assert.equal(await full.getAttribute(padToggle, 'aria-pressed'), 'true')
  await full.click(padToggle)
  await full.waitForSelector(padToggle + '[aria-pressed="false"]')
  await full.click(padToggle)
  await full.waitForSelector(padToggle + '[aria-pressed="true"]')
  assert.deepEqual(await full.evaluate(() => window.padEdits.map(ops => ops.map(o => [o.name, o.on]))), [
    [['LARP_DS_BT_HAPTICS', true]], [['LARP_DS_BT_HAPTICS', false]],
  ])
  assert.ok(await full.locator('#canvas').evaluate(e => e.scrollWidth <= e.clientWidth + 1))
  await full.click('#game-graphics')
  const outputSize = full.locator('[data-display-mode]')
  assert.ok(await outputSize.locator('option[value="5120x1440"]').innerText().then(x => x.includes('Desktop')))
  const scale = full.locator('[data-render-scale]')
  await outputSize.selectOption('5120x1440')
  await scale.selectOption('0.4')
  await full.waitForSelector('.quick-hint:has-text("2048 × 576")')
  await scale.selectOption('1')
  await full.waitForSelector('.quick-hint:has-text("4096 px limit")')
  await scale.selectOption('0.5')
  await full.waitForSelector('.quick-hint:has-text("2560 × 720")')
  await outputSize.selectOption('3840x1080')
  await full.waitForSelector('.quick-hint:has-text("56%")')
  await outputSize.selectOption('')
  await full.waitForSelector('.quick-hint:has-text("Using the game")')
  assert.equal(await outputSize.inputValue(), '')
  const waitMode = '[data-seg="val:LARP_REFLEX_SLEEP"]'
  assert.deepEqual(await full.locator(waitMode).allTextContents(), ['On', 'Adaptive', 'Skip'])
  assert.equal(await full.locator(waitMode + '[aria-pressed="true"]').getAttribute('data-val'), 'on')
  for (const mode of ['depth', '0', 'on']) {
    await full.click(waitMode + '[data-val="' + mode + '"]')
    await full.waitForSelector(waitMode + '[data-val="' + mode + '"][aria-pressed="true"]')
    const eff = await full.evaluate(() => window.__MOCK_SWITCHES.find(s => s.name === 'LARP_REFLEX_SLEEP').eff)
    assert.equal(eff.on, mode !== 'on')
    if (eff.on) assert.equal(eff.val, '"' + mode + '"')
  }
  const pair = full.locator('[data-frame-pair]')
  await pair.selectOption('40x3')
  await full.waitForSelector('#notice:has-text("40 FPS base cap")')
  assert.deepEqual(await full.evaluate(() => window.pairEdits[0]), {
    expected: 'test-revision', frameCap: { expected: '30', fps: 40 },
    ops: [{ name: 'LARP_FRAME_GENERATION', on: true, val: '"3"' }],
  })
  assert.equal(await pair.inputValue(), '40x3')
  await full.locator('[data-action="undo-last"]').first().click()
  await full.waitForSelector('[data-action="undo-last"]', { state: 'hidden' })
  const pairUndo = await full.evaluate(() => window.pairUndo)
  assert.deepEqual(pairUndo.restore?.cap, { expected: '40', fps: 30 })
  assert.equal(pairUndo.expected, 'pair-revision')
  assert.ok(pairUndo.restore)
  await full.locator('[data-seg="val:LARP_FRAME_GENERATION"][data-val="0"]').click()
  await full.waitForSelector('[data-seg="val:LARP_FRAME_GENERATION"][data-val="0"][aria-pressed="true"]')
  assert.deepEqual(await full.evaluate(() => window.pairEdits.at(-1).ops), [{ name: 'LARP_FRAME_GENERATION', on: true, val: '"0"' }])
  assert.ok(await full.locator('#canvas').evaluate(e => e.scrollWidth <= e.clientWidth + 1))
  const frames = full.locator('[data-seg="fg"]')
  assert.deepEqual(await frames.allTextContents(), ['Streamline', 'NGX'])
  assert.equal(await frames.first().getAttribute('aria-pressed'), 'true')
  await full.evaluate(() => { window.failFrameEdit = true })
  await frames.last().click()
  await full.waitForSelector('#notice:has-text("Frame choices could not be saved")')
  assert.equal(await frames.first().getAttribute('aria-pressed'), 'true')
  await full.evaluate(() => { window.failFrameEdit = false })
  await frames.last().click()
  await full.waitForSelector('[data-seg="fg"][data-val="ngx"][aria-pressed="true"]')
  await full.getByText('Frame Warp pauses while NGX generates frames.', { exact: false }).first().waitFor()
  await full.keyboard.press('Control+k')
  await full.fill('#command-input', 'streamline')
  await full.keyboard.press('Enter')
  await full.waitForSelector('[data-seg="fg"][data-val="streamline"][aria-pressed="true"]')
  assert.deepEqual(await full.evaluate(() => window.frameEdits), [
    [{ name: 'LARP_FRAME_GENERATOR', on: false, val: null }, { name: 'LARP_STREAMLINE_DIR', on: true, val: "Join-Path $bin 'no-streamline'" }],
    [{ name: 'LARP_FRAME_GENERATOR', on: true, val: '"streamline"' }, { name: 'LARP_STREAMLINE_DIR', on: true, val: "Join-Path $bin 'streamline'" }],
  ])
  const shaders = full.locator('[data-seg="shaders"]')
  assert.deepEqual(await shaders.allTextContents(), ['Automatic', 'Translator only'])
  assert.equal(await shaders.first().getAttribute('aria-pressed'), 'true')
  await shaders.last().click()
  await full.waitForSelector('[data-seg="shaders"][aria-pressed="true"]:has-text("Translator only")')
  await shaders.first().click()
  await full.waitForSelector('[data-seg="shaders"][aria-pressed="true"]:has-text("Automatic")')
  assert.deepEqual(await full.evaluate(() => window.shaderEdits), [
    { cmd: 'set_switches', args: { expected: 'test-revision', ops: [{ name: 'LARP_SHADER_REPLACE', on: true, val: '"0"' }] } },
    { cmd: 'reset_switch', args: { expected: 'test-revision', name: 'LARP_SHADER_REPLACE' } },
  ])
  await full.click('#tab-switches')
  await full.click('[data-action="new-only"]')
  assert.equal(await full.locator('#switch-list [data-row-key]').count(), 1)
  assert.equal(await full.getAttribute('#switch-list [data-row-key]', 'data-row-key'), 'LARP_ANISOTROPY')
  assert.equal(await full.getAttribute('#switch-list [data-group]', 'data-group'), 'picture')
  await full.click('[data-action="new-only"]')
  await full.click('[data-action="toggle-grouped"]')
  const allRows = full.locator('#switch-list [data-row-key]')
  const playerCount = await allRows.count()
  assert.ok(playerCount >= 65 && playerCount <= 95, `playerCount=${playerCount}`)
  assert.match(await full.innerText('#switches-summary'), /developer switches hidden/)
  // Search always surfaces dev switches even when Developer filter is off.
  const search = full.locator('#switch-search')
  await search.fill('LARP_RR_SANITIZE_COLOR')
  assert.equal(await allRows.count(), 1)
  await search.clear()
  // Toggling Developer reveals every shipped switch.
  await full.click('[data-action="show-dev"]')
  assert.match(await full.innerText('#switches-summary'), /developer switches shown/)
  assert.deepEqual(await allRows.evaluateAll(rows => rows.map(r => r.dataset.rowKey)), shipped.map(s => s.name))
  await search.fill('LARP')
  const firstRow = await allRows.first().elementHandle()
  await search.fill('LARP_')
  assert.ok(await firstRow.evaluate(el => el.isConnected), 'identical results should keep their controls')
  await search.fill('LARP_ANISOTROPY')
  assert.equal(await allRows.count(), 1)
  assert.equal(await allRows.first().getAttribute('data-row-key'), 'LARP_ANISOTROPY')
  await search.clear()
  assert.equal(await allRows.count(), shipped.length)
  await full.click('[data-action="show-dev"]')
  await full.click('[data-action="toggle-grouped"]')
  await full.click('[data-action="changed-only"]')
  await search.fill('no results')
  await search.fill('no results here')
  assert.match(await full.innerText('#switch-list'), /no results here/)
  await full.keyboard.press('Control+k')
  await full.fill('#command-input', 'LARP_ANISOTROPY')
  await full.keyboard.press('Enter')
  await full.waitForSelector('[data-row-key="LARP_ANISOTROPY"].cw-command-flash')
  assert.equal(await full.getAttribute('[data-action="changed-only"]', 'aria-pressed'), 'false')
  assert.equal(await search.inputValue(), '')
  assert.ok(await full.locator('#canvas').evaluate(e => e.scrollWidth <= e.clientWidth + 1))
  // A jump into a long, initially offscreen group must finish in view after layout.
  const last = await allRows.last().getAttribute('data-row-key')
  await full.keyboard.press('Control+k')
  await full.fill('#command-input', last)
  await full.keyboard.press('Enter')
  const target = full.locator('[data-row-key="' + last + '"].cw-command-flash')
  await target.waitFor()
  await full.waitForFunction(name => {
    const box = document.querySelector('[data-row-key="' + name + '"]').getBoundingClientRect()
    const canvas = document.querySelector('#canvas').getBoundingClientRect()
    return box.top > canvas.top && box.top < canvas.bottom - 12
  }, last, { timeout: 3000 })
  // Exact keys win even when a sibling has a stronger human label. Preserve the
  // drawn rows during keyboard travel, without taking over native text editing.
  await full.keyboard.press('Control+k')
  const palette = full.locator('#command-input')
  await palette.fill('LARP_UPSCALER_SCALE')
  const active = full.locator('#command-results [aria-selected="true"]')
  assert.match(await active.locator('.cw-command-sub').textContent(), /^LARP_UPSCALER_SCALE · /)
  assert.equal(await full.locator('#command-results [role="option"]').count(), 1)
  await full.keyboard.press('ControlOrMeta+a')
  assert.equal(await palette.evaluate(e => e.selectionEnd - e.selectionStart), 'LARP_UPSCALER_SCALE'.length)
  // Exercise Ctrl+V dispatch without reading or writing the desktop clipboard.
  assert.ok(await palette.evaluate(e => e.dispatchEvent(new KeyboardEvent('keydown',
    { bubbles: true, cancelable: true, ctrlKey: true, key: 'v' }))))
  await full.keyboard.press('Enter')
  await full.waitForSelector('[data-row-key="LARP_UPSCALER_SCALE"].cw-command-flash')
  await full.keyboard.press('Control+k')
  await palette.fill('frame')
  const options = full.locator('#command-results [role="option"]')
  const n = await options.count()
  assert.ok(n > 2)
  await options.first().evaluate(e => { e.dataset.original = 'yes' })
  for (const [key, index] of [['ArrowDown', 1], ['End', n - 1], ['ArrowDown', 0], ['ArrowUp', n - 1], ['Home', 0]]) {
    await full.keyboard.press(key)
    assert.equal(await active.getAttribute('id'), 'command-opt-' + index)
    assert.equal(await palette.getAttribute('aria-activedescendant'), 'command-opt-' + index)
  }
  assert.equal(await options.first().getAttribute('data-original'), 'yes')
  await options.nth(1).hover()
  await full.waitForSelector('#command-opt-1[aria-selected="true"]')
  await palette.fill('zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz')
  await full.keyboard.press('ArrowUp')
  assert.equal(await options.count(), 0)
  await full.keyboard.press('Escape')
  // The optional frame cap writes a different file. Never change it
  // on a failed switch review or if only a switch was selected.
  await full.evaluate(() => {
    const api = window.__TAURI_INTERNALS__
    const invoke = api.invoke
    window.autoWrites = []
    window.failAuto = true
    api.invoke = async (cmd, args) => {
      if (cmd !== 'set_switches' && cmd !== 'set_frame_rate') return invoke(cmd, args)
      window.autoWrites.push({ cmd, args })
      if (window.failAuto) throw Error('Could not save recommendations')
      const state = structuredClone(await invoke('load'))
      for (const op of args.ops ?? []) {
        state.switches.find(s => s.name === op.name).eff = { on: op.on, val: op.val ?? '' }
      }
      if (cmd === 'set_frame_rate') state.frameRate = String(args.fps)
      return state
    }
  })
  await full.click('#tab-setup')
  const auto = full.locator('[data-cw-auto-host="setup"]')
  const detect = auto.locator('[data-cw-auto="detect"]')
  const beforeDetect = await full.evaluate(() => window.__MOCK_CALLS.filter(c => c === 'autoset_detect').length)
  await detect.click()
  const capChoice = auto.locator('[data-cw-pick="frame_rate"]')
  const runChoice = auto.locator('[data-cw-pick^="LARP_"]').first()
  const saveAuto = auto.locator('[data-cw-auto="apply"]')
  await capChoice.waitFor()
  assert.equal(await full.evaluate(() => window.__MOCK_CALLS.filter(c => c === 'autoset_detect').length) - beforeDetect, 1)
  assert.equal(await capChoice.isChecked(), false)
  assert.ok(await runChoice.isChecked())
  const toggle = auto.locator('[data-cw-auto="toggle"]')
  // A selection change keeps the original checkbox in the accessibility tree.
  await runChoice.evaluate(e => { window.firstRecommendation = e })
  await toggle.click()
  assert.equal(await capChoice.isChecked(), true)
  await toggle.click()
  assert.ok(await saveAuto.isDisabled())
  assert.ok(await runChoice.evaluate(e => e === window.firstRecommendation))
  const chosen = await runChoice.getAttribute('data-cw-pick')
  await runChoice.focus()
  // The delayed startup check must not remove a user's open review.
  await full.waitForFunction(() => localStorage.getItem('causeway.autoset.seen') !== null)
  assert.ok(await runChoice.evaluate(e => e === document.activeElement && e === window.firstRecommendation))
  for (const checked of [true, false, true]) {
    await full.keyboard.press('Space')
    assert.ok(await runChoice.evaluate(e => e === document.activeElement && e === window.firstRecommendation))
    assert.equal(await runChoice.isChecked(), checked)
    assert.equal(await saveAuto.isEnabled(), checked)
    assert.ok((await auto.locator('.cw-auto-count > span').textContent()).startsWith(checked ? '1 of ' : '0 of '))
  }
  await capChoice.check()
  await saveAuto.click()
  await auto.locator('.cw-auto-err').waitFor()
  assert.deepEqual(await full.evaluate(() => window.autoWrites.map(w => w.cmd)), ['set_switches'])
  assert.deepEqual(await full.evaluate(() => window.autoWrites[0].args.frameCap), { fps: 60, expected: '30' })
  await full.evaluate(() => { window.failAuto = false })
  await capChoice.uncheck()
  await saveAuto.click()
  await auto.locator('.cw-auto-ok').waitFor()
  const writes = await full.evaluate(() => window.autoWrites)
  assert.deepEqual(writes.map(w => w.cmd), ['set_switches', 'set_switches'])
  assert.equal(writes[1].args.expected, 'test-revision')
  assert.equal(writes[1].args.frameCap, undefined)
  assert.deepEqual(writes[1].args.ops.map(o => o.name), [chosen])
  await auto.locator('[data-cw-auto="show"]').click()
  await capChoice.check()
  await saveAuto.click()
  await auto.locator('.cw-auto-ok').waitFor()
  assert.deepEqual(await full.evaluate(() => window.autoWrites.at(-1)), { cmd: 'set_frame_rate', args: { fps: 60, expected: '30' } })
  // Local-only monitor. Feed actual log syntax, including a provider
  // falling back to one present per frame despite its higher target.
  await full.evaluate(() => {
    const invoke = window.__TAURI_INTERNALS__.invoke
    const stamp = Date.now() - 10000
    const line = (n, fps, focus) => new Date(stamp + n * 1000).toISOString()
      + '  INFO larp_gpu::monitor: v1 render=30.00 output=' + fps + '.00 path=Streamline target=4 focus=' + focus
      + ' gpu=91 vram=' + (n === 2 ? '11333/11269' : '12000/15100') + ' us=33333,33000,54000'
    window.logBatches = [{ lines: [line(1, 120, 1), line(2, 30, 0)], reset: true }]
    const timing = new Date(stamp + 2800).toISOString() +
      "  INFO larp_gpu::reflex: Reflex latency over 64 reports: PC latency, the game's part (sim start to GPU render end) median 49900 us, p95 56800 us; sim start to present start median 40000 us, p95 50000 us; present end to GPU render end no samples"
    window.nextSample = () => window.logBatches.push({ lines: [timing, line(3, 117, 1)], reset: false })
    window.imported = []
    Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText: async text => { window.summary = text } } })
    window.__TAURI_INTERNALS__.invoke = async (cmd, args) => {
      if (cmd === 'read_log') return { stamp: 'test', exists: true, offset: 100, reset: false, lines: [], ...window.logBatches.shift() }
      if (cmd === 'plugin:dialog|open') return 'fixtures'
      if (cmd === 'save_import_scan') return [{
        slot: 'SARC0003', when: '2026-10-01 08:59', selection: 'a', mission: 'Old', percent: 30,
        local: { when: '2026-11-01 12:30', mission: 'New <img>', percent: 55, older: true, count: 2 },
      }]
      if (cmd === 'save_import') {
        window.imported.push(args)
        return { backup: 'test', mission: 'Old', percent: 30, replaced: true }
      }
      return invoke(cmd, args)
    }
  })
  await full.click('#tab-monitor')
  await full.waitForSelector('#monitor-svg svg')
  const monitor = key => full.locator('[data-monitor="' + key + '"]')
  assert.match(await full.innerText('#monitor-state'), /Streamline · 4× target/)
  assert.match(await full.innerText('#monitor-details'), /background for 1 of 2/)
  assert.match(await full.innerText('#monitor-details'), /64 MiB over/)
  await monitor('freeze').click()
  await monitor('15').click()
  await monitor('fps').click()
  assert.equal(await monitor('15').getAttribute('aria-pressed'), 'true')
  await full.focus('#monitor-plot')
  await full.keyboard.press('Home')
  assert.ok(await full.isVisible('#monitor-inspect'))
  await full.keyboard.press('End')
  assert.match(await full.innerText('#monitor-inspect'), /30/)
  await full.keyboard.press('Escape')
  assert.ok(await full.isHidden('#monitor-inspect'))
  await full.evaluate(() => window.nextSample())
  await full.waitForFunction(() => !window.logBatches.length)
  await monitor('copy').click()
  const summary = await full.evaluate(() => window.summary)
  assert.match(summary, /Frozen/)
  assert.match(summary, /Reported output 30.0 FPS/)
  assert.match(summary, /64 MiB over/)
  assert.match(summary, /over 50 ms 2/)
  assert.doesNotMatch(summary, /Reflex/)
  await monitor('freeze').click()
  assert.match(await full.innerText('#monitor-metrics'), /117\.0/)
  assert.doesNotMatch(await full.innerText('#monitor-details'), /MiB over/)
  assert.match(await full.innerText('#monitor-details'), /49\.9 ms/)
  assert.equal(await full.locator('#monitor-reflex').count(), 1)
  await monitor('copy').click()
  await full.waitForFunction(() => window.summary?.includes('p95 56.8 ms'))
  await full.evaluate(() => window.logBatches.push({ reset: true, lines: [
    new Date().toISOString() + '  INFO larp_gpu::host::meter: 28.4 fps, 35.2 ms/frame (1.1 ms preparing)',
  ] }))
  await full.waitForFunction(() => document.querySelector('#monitor-state').textContent.includes('Meter averages'))
  assert.match(await full.innerText('#monitor-metrics'), /28\.4/)
  assert.doesNotMatch(await full.innerText('#monitor-metrics'), /117\.0/)
  assert.doesNotMatch(await full.innerText('#monitor-details'), /49\.9 ms/)
  // A large read of short lines must advance both the meter and
  // Console. An expired match must leave even with a filter active.
  await full.click('#tab-console')
  await full.fill('#log-search', 'pulse')
  await full.evaluate(() => {
    const meter = new Date().toISOString() + '  INFO larp_gpu::host::meter: 39.2 fps, 25.5 ms/frame (1.1 ms preparing)'
    const lines = new Array(200000).fill('sample')
    lines[0] = meter
    lines[100] = 'pulse outside'
    lines[lines.length - 8000] = 'pulse expires'
    lines[lines.length - 1] = 'pulse recent'
    window.logBatches.push({ reset: true, lines })
  })
  const stream = full.locator('#log-console')
  await stream.getByText('expires', { exact: false }).first().waitFor()
  assert.doesNotMatch(await stream.innerText(), /outside/)
  assert.match(await stream.innerText(), /recent/)
  await full.evaluate(() => window.logBatches.push({ reset: false, lines: ['unrelated'] }))
  await full.waitForFunction(() => !document.querySelector('#log-console').textContent.includes('expires'))
  assert.match(await stream.innerText(), /recent/)
  await full.click('#tab-monitor')
  assert.match(await full.innerText('#monitor-metrics'), /39\.2/)
  await full.evaluate(() => window.logBatches.push({ reset: true, lines: [] }))
  await full.waitForSelector('.monitor-blank')
  assert.ok(await monitor('copy').isDisabled())
  assert.ok(await monitor('freeze').isDisabled())
  await full.click('#tab-settings')
  await full.click('#section-controls')
  const padNote = full.locator('#pad-output')
  assert.match(await padNote.innerText(), /No output report/)
  const outputLine = (from, text) => full.evaluate(([target, message]) => window.logBatches.push({
    lines: [new Date().toISOString() + '  INFO larp_hle::modules::gameinput::' + target + ': ' + message],
  }), [from, text])
  await outputLine('haptics::player', 'haptics: no USB audio endpoint. Bluetooth output enabled for a connected DualSense (LARP_DS_BT_HAPTICS)')
  await padNote.filter({ hasText: 'No wireless actuator report' }).waitFor()
  await outputLine('playstation::host', 'DualSense Bluetooth haptics: sent first actuator report')
  await padNote.filter({ hasText: 'sent a Bluetooth actuator report' }).waitFor()
  await outputLine('haptics::player', "haptics: playing on the controller's channels 3 and 4")
  await padNote.filter({ hasText: 'wired output takes priority' }).waitFor()
  const motionNote = full.locator('#motion-output')
  await outputLine('sdl', 'gyro aim: no SDL motion sensor, using the stick')
  await motionNote.filter({ hasText: 'right stick still works' }).waitFor()
  await outputLine('sdl', 'gyro aim: SDL motion ready, hold LT on foot')
  await motionNote.filter({ hasText: 'enabled a motion sensor' }).waitFor()
  await full.evaluate(() => window.logBatches.push({ reset: true, lines: [] }))
  await padNote.filter({ hasText: 'No output report' }).waitFor()
  await motionNote.filter({ hasText: 'No motion sensor report' }).waitFor()
  // Cache reads stay lazy. A reply that crosses a game/preparation
  // boundary cannot repaint the old total or trigger a second active walk.
  const storage = await browser.newPage({ viewport: { width: 920, height: 680 }, reducedMotion: 'reduce' })
  storage.setDefaultTimeout(6700)
  storage.on('pageerror', e => errors.push(e.message))
  await storage.route('**/*', route => route.request().url().startsWith(url) ? route.continue() : route.abort())
  await storage.addInitScript({ content: mock + `\n;localStorage.setItem('causeway.mode','advanced')
    localStorage.setItem('causeway.onboarded','1')
    localStorage.setItem('causeway.welcome.v2','1')
    localStorage.setItem('causeway.seen',JSON.stringify({version:'0.1.0',build:'ab-1230',names:[]}))` })
  await storage.goto(url)
  await storage.click('#tab-settings')
  await storage.evaluate(() => {
    const api = window.__TAURI_INTERNALS__
    const original = api.invoke
    window.countTest = { busy: false, counts: 0, driver: 0 }
    api.invoke = async (name, args) => {
      const test = window.countTest
      if (name === 'status') return { ...await original(name, args), preparing: test.busy }
      if (name === 'cache_info') {
        if (++test.counts === 1) await new Promise(resolve => { window.finishCounting = resolve })
        return { path: 'cache', exists: true, files: test.counts === 1 ? 3 : 8, bytes: 64000 }
      }
      if (name === 'cache_card') {
        test.driver++
        return { old: [], prep: null, driver: { files: 50 + test.driver, bytes: 22000 } }
      }
      return original(name, args)
    }
  })
  await storage.click('#section-storage')
  await storage.waitForFunction(() => !!window.finishCounting)
  await storage.evaluate(() => { window.countTest.busy = true })
  await storage.locator('#set-cache').filter({hasText:/resume after play/}).waitFor({ timeout: 6100 })
  await storage.evaluate(() => { window.finishCounting() })
  await storage.waitForFunction(() => window.countTest.counts === 1)
  assert.doesNotMatch(await storage.innerText('#set-cache'), /3 files/)
  await storage.evaluate(() => { window.countTest.busy = false })
  await storage.locator('#set-cache').filter({hasText:/8 files/}).waitFor({ timeout: 6100 })
  await storage.locator('#cache-card').getByText(/52 files/).waitFor()
  await storage.click('#cache-card [data-action="measure-cache"]')
  await storage.locator('#cache-card').getByText(/53 files/).waitFor()
  assert.deepEqual(await storage.evaluate(() => window.countTest), { busy: false, counts: 3, driver: 3 })
  assert.ok(await storage.locator('#cache-card [data-action="measure-cache"]').evaluate(e => e === document.activeElement))
  await storage.close()
  await full.click('#section-storage')
  await full.click('[data-action="import-pick"]')
  const bring = full.locator('[data-import="a"]')
  await bring.waitFor()
  assert.match(await full.innerText('#save-import'), /Older than your local save/)
  assert.match(await full.innerText('#save-import'), /2 copies.*New <img>, 55%/)
  assert.equal(await full.locator('#save-import img').count(), 0)
  await bring.click()
  assert.match(await bring.innerText(), /replace newer save/)
  assert.deepEqual(await full.evaluate(() => window.imported), [])
  await bring.click()
  await full.waitForFunction(() => window.imported.length === 1)
  assert.deepEqual(await full.evaluate(() => window.imported), [{ dir: 'fixtures', selection: 'a' }])
  assert.deepEqual(errors, [])
  await verifyIniReview(browser, url, mock)
  await checkPrepStatus(browser, url, mock)
  await verifyController(browser, url, mock)
  await verifyProfiles(browser, url, mock)
  await verifyHardwarePresets(browser, url, mock)
  await verifyHistory(browser, url, mock)
  await verifyQuietGame(browser, url, mock)
  console.log('Launcher interaction checks passed with ' + shipped.length + ' shipped switches.')
  await verifyUpdateFlow(browser, url, mock)
  await verifyWelcome(browser, url, mock)
  await verifyCoop(browser, url, mock, shipped)
  await verifyForeignFiles(browser, url, mock)
  await verifyMfgUnlocker(browser, url, mock)
} finally {
  await browser?.close()
  await server.close()
}
