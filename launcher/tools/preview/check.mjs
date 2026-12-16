// npm run build && npm run test:ui. An isolated, headless browser with a synthetic Tauri
// bridge. Uses installed Chrome by default, or set PW_CHROME to a Chromium executable.
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { preview } from 'vite'
import { parse } from '../../tests/switch-fixture.ts'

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
    window.writes = []
    api.invoke = async (command, args) => {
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
  await action('open-addons').click()
  await page.waitForSelector('#cw-addons-section h3:focus')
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
  await tab('play')
  await action('sessions').click()
  await page.waitForSelector('#run-comparison svg')
  assert.match(await page.innerText('.run-metrics'), /\+8\.0/)
  await action('swap-runs').click()
  assert.match(await page.innerText('.run-metrics'), /-8\.0/)
  await page.selectOption('#compare-baseline', { index: 2 })
  assert.match(await page.innerText('.run-metrics'), /\+4\.0/)
  await tab('switches')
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
  const full = await browser.newPage({ viewport: { width: 820, height: 560 }, reducedMotion: 'reduce' })
  full.on('pageerror', e => errors.push(e.message))
  await full.route('**/*', route => route.request().url().startsWith(url) ? route.continue() : route.abort())
  await full.addInitScript(mock)
  await full.addInitScript(catalog => {
    window.__MOCK_SWITCHES = catalog
    localStorage.setItem('causeway.mode', 'advanced')
    localStorage.setItem('causeway.lastNews', JSON.stringify({ build: 'ab-1230', names: ['LARP_ANISOTROPY'], added: 1, oldBuild: 'v44', oldVersion: '1.4.36' }))
    localStorage.setItem('causeway.onboarded', '1')
    localStorage.setItem('causeway.seen', JSON.stringify({ version: '0.1.0', build: 'ab-1230', names: [] }))
  }, shipped)
  await full.goto(url)
  await full.waitForSelector('#tab-play')
  await full.evaluate(() => {
    const api = window.__TAURI_INTERNALS__
    const invoke = api.invoke
    window.shaderEdits = []
    api.invoke = async (cmd, args) => {
      if (cmd !== 'set_switches' && cmd !== 'reset_switch') return invoke(cmd, args)
      window.shaderEdits.push({ cmd, args })
      const row = window.__MOCK_SWITCHES.find(s => s.name === 'LARP_SHADER_REPLACE')
      row.overridden = cmd === 'set_switches'
      row.eff = row.overridden ? { on: args.ops[0].on, val: args.ops[0].val } : row.def
      return structuredClone(await invoke('load'))
    }
  })
  await full.click('[data-action="home-more"]')
  await full.click('#game-graphics')
  const shaders = full.locator('[data-seg="shaders"]')
  assert.deepEqual(await shaders.allTextContents(), ['Automatic', 'Translator only'])
  assert.equal(await shaders.first().getAttribute('aria-pressed'), 'true')
  await shaders.last().click()
  await full.waitForSelector('[data-seg="shaders"][aria-pressed="true"]:has-text("Translator only")')
  await shaders.first().click()
  await full.waitForSelector('[data-seg="shaders"][aria-pressed="true"]:has-text("Automatic")')
  assert.deepEqual(await full.evaluate(() => window.shaderEdits), [
    { cmd: 'set_switches', args: { ops: [{ name: 'LARP_SHADER_REPLACE', on: true, val: '"0"' }] } },
    { cmd: 'reset_switch', args: { name: 'LARP_SHADER_REPLACE' } },
  ])
  await full.click('#tab-switches')
  await full.click('[data-action="new-only"]')
  assert.equal(await full.locator('#switch-list [data-row-key]').count(), 1)
  assert.equal(await full.getAttribute('#switch-list [data-row-key]', 'data-row-key'), 'LARP_ANISOTROPY')
  assert.equal(await full.getAttribute('#switch-list [data-group]', 'data-group'), 'picture')
  await full.click('[data-action="new-only"]')
  await full.click('[data-action="toggle-grouped"]')
  const allRows = full.locator('#switch-list [data-row-key]')
  assert.deepEqual(await allRows.evaluateAll(rows => rows.map(r => r.dataset.rowKey)), shipped.map(s => s.name))
  const search = full.locator('#switch-search')
  await search.fill('LARP')
  const firstRow = await allRows.first().elementHandle()
  await search.fill('LARP_')
  assert.ok(await firstRow.evaluate(el => el.isConnected), 'identical results should keep their controls')
  await search.fill('LARP_ANISOTROPY')
  assert.equal(await allRows.count(), 1)
  assert.equal(await allRows.first().getAttribute('data-row-key'), 'LARP_ANISOTROPY')
  await search.clear()
  assert.equal(await allRows.count(), shipped.length)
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
  await full.keyboard.press('Control+a')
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
  assert.deepEqual(errors, [])
  console.log('Launcher interaction checks passed with ' + shipped.length + ' shipped switches.')
} finally {
  await browser?.close()
  await server.close()
}
