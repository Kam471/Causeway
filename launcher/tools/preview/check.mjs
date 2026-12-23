// Causeway 3.0.0 V3 UI verification suite: `npm run build && npm run test:ui`.
// Runs headless Chromium/Edge against the Vite preview build with a synthetic Tauri bridge.
// Set V3_SHOTS_DIR to a directory path to save screenshots of every V3 view.

import assert from 'node:assert/strict'
import { mkdirSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { createRequire } from 'node:module'
import { preview } from 'vite'

const { chromium } = createRequire(import.meta.url)('playwright-core')
const mock = readFileSync(new URL('./mock.js', import.meta.url), 'utf8')
const shotsDir = process.env.V3_SHOTS_DIR || ''
if (shotsDir) mkdirSync(shotsDir, { recursive: true })

const server = await preview({ preview: { host: '127.0.0.1', port: 0, open: false } })
let browser

async function shot(page, name) {
  if (!shotsDir) return
  await page.screenshot({ path: join(shotsDir, `${name}.png`), fullPage: false })
}

async function assertNoOverflow(page, label) {
  const { scrollW, clientW } = await page.evaluate(() => ({
    scrollW: document.documentElement.scrollWidth,
    clientW: document.documentElement.clientWidth,
  }))
  assert.ok(scrollW <= clientW + 1, `${label}: horizontal overflow ${scrollW} > ${clientW}`)
}

try {
  browser = await chromium.launch({
    headless: true,
    ...(process.env.PW_CHROME ? { executablePath: process.env.PW_CHROME } : { channel: 'chrome' }),
  })
  const page = await browser.newPage({ viewport: { width: 1040, height: 700 }, reducedMotion: 'reduce' })
  const errors = []
  page.on('pageerror', e => errors.push(e.message))
  page.on('console', msg => {
    if (msg.type() === 'error') errors.push(msg.text())
  })

  const url = server.resolvedUrls.local[0]
  await page.route('**/*', route => route.request().url().startsWith(url) ? route.continue() : route.abort())
  await page.addInitScript(mock)
  await page.addInitScript(() => {
    const api = window.__TAURI_INTERNALS__
    if (!api) return
    const orig = api.invoke.bind(api)
    api.invoke = async (cmd, args) => {
      if (cmd === 'pad_status') {
        return {
          connection: 'bluetooth',
          batteryPct: 82,
          charging: false,
          btRateHz: 250,
          btHapticsActive: true,
          deviceName: 'DualSense Wireless Controller',
        }
      }
      if (cmd === 'primary_screen') {
        return { width: 5120, height: 1440, refresh: 240 }
      }
      if (cmd === 'autoset_detect') {
        return {
          gpu: { name: 'NVIDIA GeForce RTX 5070 Ti', vendor: 'nvidia', vramMb: 16384, series: 'rtx50' },
          cores: 16, threads: 24, ramMb: 32768, width: 5120, height: 1440, refresh: 240,
        }
      }
      return orig(cmd, args)
    }
  })

  await page.goto(url)
  await page.waitForSelector('[data-testid="page-play"]')
  await page.waitForTimeout(150)

  // 1. Play view: hero card, single status line, quick setup, no card border noise
  assert.ok(await page.isVisible('[data-testid="play-hero"]'), 'Play hero visible')
  assert.ok(await page.isVisible('[data-testid="play-button"]'), 'Play button visible')
  assert.ok(await page.isVisible('[data-testid="play-status-line"]'), 'Status line visible')
  await assertNoOverflow(page, 'play@1040')
  await shot(page, 'v3_play_1040')

  // 1b. Hero three-dots menu must float unclipped outside hero card
  await page.click('[data-testid="play-more"]')
  await page.waitForSelector('.v3-menu')
  const menuClip = await page.evaluate(() => {
    const hero = document.querySelector('[data-testid="play-hero"]')
    const menu = document.querySelector('.v3-menu')
    const items = menu ? [...menu.querySelectorAll('.v3-menu-item')] : []
    const last = items[items.length - 1]
    return {
      heroOverflow: hero ? getComputedStyle(hero).overflow : '',
      itemCount: items.length,
      lastVisible: last ? last.getBoundingClientRect().height >= 28 : false,
      menuHeight: menu ? menu.getBoundingClientRect().height : 0,
    }
  })
  assert.notEqual(menuClip.heroOverflow, 'hidden', 'Hero must not clip dropdown menu')
  assert.ok(menuClip.itemCount >= 4 && menuClip.lastVisible && menuClip.menuHeight >= 120, `Hero menu clipped: ${JSON.stringify(menuClip)}`)
  await shot(page, 'v3_play_menu_open')
  await page.click('[data-testid="play-more"]')

  // Frame cap toggle works
  await page.click('[data-testid="fps-40"]')
  await page.waitForTimeout(80)
  assert.ok(await page.locator('[data-testid="fps-40"]').evaluate(el => el.classList.contains('active')), 'FPS 40 active')

  // 2. Graphics view: Display & Quality (VRAM bar), In-game Settings, Pro Switches
  await page.click('[data-testid="nav-graphics"]')
  await page.waitForSelector('[data-testid="vram-headroom-bar"]')
  await assertNoOverflow(page, 'graphics-display@1040')
  await shot(page, 'v3_graphics_display')

  await page.click('[data-testid="sub-switches"]')
  await page.waitForSelector('[data-testid="switches-list"]')
  await page.fill('[data-testid="switch-search"]', 'HDR')
  await page.waitForTimeout(100)
  const swCount = await page.locator('[data-testid="switches-list"] .v3-row').count()
  assert.ok(swCount >= 1, `Expected HDR switch match, got ${swCount}`)
  await shot(page, 'v3_graphics_switches')

  // 3. Controller view: DualSense Live Deck + 4 presets
  await page.click('[data-testid="nav-controller"]')
  await page.waitForSelector('[data-testid="dualsense-live-deck"]')
  assert.ok(await page.isVisible('[data-testid="ds-preset-wireless_crisp"]'), 'Wireless Crisp preset visible')
  await assertNoOverflow(page, 'controller@1040')
  await shot(page, 'v3_controller')

  // 4. Mods & Saves view
  await page.click('[data-testid="nav-mods"]')
  await page.waitForSelector('[data-testid="page-mods"]')
  await assertNoOverflow(page, 'mods@1040')
  await shot(page, 'v3_mods')

  // 5. Diagnostics view
  await page.click('[data-testid="nav-diagnostics"]')
  await page.waitForSelector('[data-testid="page-diagnostics"]')
  await assertNoOverflow(page, 'diagnostics@1040')
  await shot(page, 'v3_diagnostics')

  // 6. Settings view
  await page.click('[data-testid="nav-settings"]')
  await page.waitForSelector('[data-testid="page-settings"]')
  await assertNoOverflow(page, 'settings@1040')
  await shot(page, 'v3_settings')

  // 7. Ctrl+K Command Palette opens, filters, and closes cleanly
  await page.click('[data-testid="cmd-trigger"]')
  await page.waitForSelector('[data-testid="command-palette"]')
  await page.fill('[data-testid="palette-input"]', 'DualSense')
  await page.waitForTimeout(80)
  assert.ok((await page.locator('.v3-palette-item').count()) >= 1, 'Palette returned results')
  await shot(page, 'v3_palette')
  await page.keyboard.press('Escape')
  await page.waitForTimeout(60)
  assert.equal(await page.locator('[data-testid="command-palette"]').count(), 0, 'Palette closed on Escape')

  // 8. Typing + idle poll stability check (no 2.5s DOM blink or focus drop)
  await page.click('[data-testid="nav-graphics"]')
  await page.click('[data-sub="switches"]')
  const swInput = page.locator('[data-testid="switch-search"]')
  await swInput.fill('')
  await swInput.click()
  await swInput.evaluate(el => { window.__origSwInput = el })
  await page.keyboard.type('dlss', { delay: 30 })
  assert.equal(await swInput.inputValue(), 'dlss', 'Continuous typing must not drop characters')
  assert.ok(await swInput.evaluate(el => el === window.__origSwInput && document.activeElement === el), 'Search input must keep exact DOM node & focus while typing')
  await page.waitForTimeout(2800)
  assert.ok(await swInput.evaluate(el => el === window.__origSwInput && document.activeElement === el), '2.5s status poll must not re-render or drop focus when unchanged')
  await page.keyboard.type('_rr')
  assert.equal(await swInput.inputValue(), 'dlss_rr', 'Typing after 2.5s poll tick must keep working seamlessly')
  await swInput.fill('')

  // 9. Compact 820x560 layout + collapsed rail check
  await page.click('[data-testid="nav-play"]')
  await page.waitForSelector('[data-testid="page-play"]')
  await page.setViewportSize({ width: 820, height: 560 })
  await page.click('[data-testid="rail-collapse"]')
  await page.waitForTimeout(100)
  assert.ok(await page.locator('[data-testid="v3-app"]').evaluate(el => el.classList.contains('rail-collapsed')), 'Rail collapsed')
  await assertNoOverflow(page, 'play@820-collapsed')
  await shot(page, 'v3_play_820_collapsed')

  assert.deepEqual(errors, [], `Console/page errors: ${errors.join('; ')}`)
  console.log('V3 UI preview suite: all checks passed')
} finally {
  if (browser) await browser.close()
  server.httpServer.close()
}
