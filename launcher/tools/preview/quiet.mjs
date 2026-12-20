import assert from 'node:assert/strict'

// Exercise the live telemetry path with a real page and no game. The monitor
// must keep receiving logs while a second screen shows it in the background.
export async function verifyQuietGame(browser, url, mock) {
  const page = await browser.newPage({ viewport: { width: 960, height: 680 }, reducedMotion: 'no-preference' })
  const errors = []
  page.on('pageerror', e => errors.push(e.message))
  try {
    await page.route('**/*', r => r.request().url().startsWith(url) ? r.continue() : r.abort())
    // Finish the delayed PC check while observing the monitor. On a fast
    // machine it could otherwise land just outside the observation window.
    await page.addInitScript(mock.replaceAll('running: false', 'running: true') + `
      ;(() => {
        const api = window.__TAURI_INTERNALS__
        const call = api.invoke
        const wait = new Promise(resolve => { window.finishPcCheck = resolve })
        api.invoke = async (cmd, args) => {
          const result = await call(cmd, args)
          if (cmd === 'pc_checks') await wait
          return result
        }
      })()
    `)
    await page.addInitScript(() => {
      localStorage.setItem('causeway.mode', 'advanced')
      localStorage.setItem('causeway.onboarded', '1')
      localStorage.setItem('causeway.welcome.v2', '1')
      localStorage.setItem('causeway.seen', JSON.stringify({ version: '0.1.0', build: 'ab-1230', names: [] }))
      window.testFocus = false
      document.hasFocus = () => window.testFocus
      window.padReads = 0
      Object.defineProperty(navigator, 'getGamepads', { configurable: true, value: () => { window.padReads++; return [] } })
      const intervals = new Set()
      const put = window.setInterval.bind(window)
      const remove = window.clearInterval.bind(window)
      window.setInterval = (fn, ms, ...args) => {
        const id = put(fn, ms, ...args)
        if (ms === 90) intervals.add(id)
        return id
      }
      window.clearInterval = id => { intervals.delete(id); remove(id) }
      window.navTimers = () => intervals.size
    })
    await page.goto(url)
    await page.waitForSelector('.quiet-game #rail-status-dot.live')
    assert.equal(await page.evaluate(() => window.navTimers()), 0)
    assert.equal(await page.locator('#rail-status-dot').evaluate(el => getComputedStyle(el).animationName), 'none')
    await page.click('#tab-monitor')
    await page.evaluate(() => {
      window.navChanges = 0
      const watcher = new MutationObserver(list => { window.navChanges += list.length })
      watcher.observe(document.querySelector('#tab-monitor'), { attributes: true })
      const api = window.__TAURI_INTERNALS__
      const original = api.invoke
      api.invoke = async (cmd, args) => {
        if (cmd !== 'read_log') return original(cmd, args)
        if (window.testGaps) {
          const at = new Date().toISOString()
          return { stamp: 'gaps', exists: true, offset: 20, reset: true, lines: [
            at + '  INFO larp_gpu::pacing: v1 path=NGX target=4 us=' + Array(25).fill('8333,799,16900,8100').join(','),
            at + '  INFO larp_gpu::monitor: v1 render=29.00 output=116.00 path=NGX target=4 focus=1 gpu=93 vram=8600/15000 us=34000,35000',
          ] }
        }
        return { stamp: 'quiet', exists: true, offset: 10, reset: true, lines: [
          new Date().toISOString() + '  INFO larp_gpu::monitor: v1 render=29.00 output=116.00 path=Streamline target=4 focus=1 gpu=88 vram=8400/15000 us=34000,35000',
        ] }
      }
    })
    await page.waitForFunction(() => document.querySelector('#monitor-metrics')?.textContent.includes('116.0'))
    await page.waitForFunction(() => window.__MOCK_CALLS.includes('pc_checks'))
    await page.evaluate(() => window.finishPcCheck())
    assert.match(await page.innerText('#rail-status-text'), /29 FPS/)
    assert.equal(await page.evaluate(() => window.navChanges), 0)
    const gaps = page.locator('[data-monitor="gaps"]')
    assert.equal(await gaps.isVisible(), false)
    await page.evaluate(() => { window.testGaps = true })
    await gaps.click()
    await page.waitForSelector('#monitor-key:has-text("DXGI")')
    assert.match(await page.innerText('#monitor-details'), /100 output gaps/)
    assert.match(await page.innerText('#monitor-details'), /16\.90 ms/)
    await page.locator('#monitor-plot').press('End')
    assert.match(await page.innerText('#monitor-inspect'), /8\.10 ms/)
    await page.evaluate(() => { window.testGaps = false })
    await gaps.waitFor({ state: 'hidden' })
    assert.equal(await page.locator('[data-monitor="time"]').getAttribute('aria-pressed'), 'true')
    await page.click('#tab-settings')
    await page.click('#section-activity')
    const toggle = page.locator('[data-pref="quietGame"]')
    assert.ok(await toggle.isChecked())
    const quietSwitch = page.locator('label.switch').filter({ has: toggle })
    await quietSwitch.click()
    assert.equal(await toggle.isChecked(), false)
    assert.equal(await page.evaluate(() => window.navTimers()), 1)
    assert.equal(await page.evaluate(() => localStorage.getItem('causeway.quietGame')), '0')
    await quietSwitch.click()
    assert.ok(await toggle.isChecked())
    assert.equal(await page.evaluate(() => window.navTimers()), 0)
    await page.click('#section-controls')
    await page.waitForSelector('#pad-check')
    await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))))
    assert.equal(await page.evaluate(() => window.padReads), 0)
    for (const focused of [true, true, false, false, true]) {
      await page.evaluate(flag => {
        window.testFocus = flag
        window.dispatchEvent(new Event(flag ? 'focus' : 'blur'))
      }, focused)
      assert.equal(await page.evaluate(() => window.navTimers()), focused ? 1 : 0)
    }
    await page.waitForFunction(() => window.padReads > 0)
    const seen = await page.evaluate(() => {
      window.testFocus = false
      window.dispatchEvent(new Event('blur'))
      return window.padReads
    })
    await page.waitForTimeout(225)
    assert.equal(await page.evaluate(() => window.padReads), seen)
    assert.equal(await page.evaluate(() => window.navTimers()), 0)
    assert.deepEqual(errors, [])
  } finally {
    await page.close()
  }
}
