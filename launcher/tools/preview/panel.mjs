// Exercise a real drag in a small viewport, the keyboard equivalent,
// one atomic write, a rejected write and the normal undo path.
import assert from 'node:assert/strict'

export async function verifyPanel(browser, url, mock, shipped) {
  const page = await browser.newPage({ viewport: { width: 820, height: 560 }, reducedMotion: 'reduce' })
  const errors = []
  page.on('pageerror', e => errors.push(e.message))
  await page.route('**/*', route => route.request().url().startsWith(url) ? route.continue() : route.abort())
  await page.addInitScript(mock)
  await page.addInitScript(catalog => {
    window.__MOCK_SWITCHES = catalog
    localStorage.setItem('causeway.mode', 'advanced')
    localStorage.setItem('causeway.onboarded', '1')
    localStorage.setItem('causeway.welcome.v2', '1')
    localStorage.setItem('causeway.seen', JSON.stringify({ version: '0.1.0', build: 'ab-1230', names: [] }))
  }, shipped)
  await page.goto(url)
  await page.waitForSelector('#tab-play')
  await page.evaluate(() => {
    const api = window.__TAURI_INTERNALS__
    const invoke = api.invoke
    window.panelWrites = []
    api.invoke = async (cmd, args) => {
      if (cmd === 'apply_settings_code') {
        window.panelUndo = args
        return { snapshot: structuredClone(await invoke('load')), skipped: 0 }
      }
      if (cmd !== 'set_switches') return invoke(cmd, args)
      window.panelWrites.push(args)
      if (window.panelWrites.length === 1) throw Error('The file is busy')
      const state = structuredClone(await invoke('load'))
      for (const { name, on, val } of args.ops) state.switches.find(s => s.name === name).eff = { on, val }
      state.reviewKey = 'edited-f9'
      return state
    }
  })
  await page.click('#tab-monitor')
  await page.click('#panel-editor summary')
  const sample = page.locator('#pe-sample')
  const coords = () => page.textContent('#pe-coords')
  const inside = async () => {
    const rect = await sample.boundingBox()
    const area = await page.locator('.pe-area').boundingBox()
    assert.ok(rect.x >= area.x - 1 && rect.y >= area.y - 1 &&
      rect.x + rect.width <= area.x + area.width + 1 && rect.y + rect.height <= area.y + area.height + 1)
    assert.equal(await page.locator('#panel-editor').evaluate(el => el.scrollWidth <= el.clientWidth + 1), true)
  }
  await page.locator('.pe-screen').scrollIntoViewIfNeeded()
  const from = await sample.boundingBox()
  const to = await page.locator('.pe-area').boundingBox()
  await page.mouse.move(from.x + 15, from.y + 10)
  await page.mouse.down()
  await page.mouse.move(to.x + to.width - 10, to.y + to.height - 10, { steps: 6 })
  await page.mouse.up()
  assert.equal(await coords(), '100% across · 100% down')
  await inside()
  await sample.press('Shift+ArrowUp')
  await sample.press('ArrowLeft')
  assert.equal(await coords(), '99% across · 95% down')
  await page.click('#pe-cancel')
  assert.equal(await coords(), '0% across · 0% down')
  await page.click('[data-anchor="center"]')
  await page.click('[data-rows="rates"]')
  assert.equal(await page.locator('.pe-plot').isVisible(), false)
  await page.click('[data-view="compact"]')
  await page.uncheck('#pe-detail input')
  assert.equal(await page.locator('.pe-low').isVisible(), false)
  await page.locator('#pe-scale').press('End')
  await inside()
  await page.click('[data-view="monitor"]')
  await page.click('[data-rows="full"]')
  await inside()
  await page.click('#pe-reset')
  assert.equal(await page.isDisabled('#pe-save'), true)
  assert.deepEqual(await page.evaluate(() => window.panelWrites), [])

  await page.setViewportSize({ width: 1180, height: 820 })
  await page.click('[data-anchor="bottom-right"]')
  await page.click('[data-tint="navy"]')
  await page.click('[data-rows="graph"]')
  assert.ok(await page.isVisible('.pe-guide .pe-stat'))
  assert.equal(await page.inputValue('#pe-seconds'), '0')
  assert.equal(await page.isVisible('#pe-period'), false)
  await page.selectOption('#pe-seconds', '12')
  assert.equal(await page.innerText('#pe-period'), '12 s')
  assert.ok(await page.isVisible('#pe-span-hint'))
  await page.click('[data-rows="rates"]')
  assert.equal(await page.isVisible('#pe-history'), false)
  assert.equal(await page.isVisible('#pe-period'), false)
  await page.click('[data-rows="graph"]')
  assert.equal(await page.inputValue('#pe-seconds'), '12')
  await page.check('#pe-pacing')
  assert.equal(await page.isVisible('.pe-guide .pe-stat'), false)
  assert.ok(await page.isVisible('.pe-guide .pe-slow'))
  assert.match(await page.innerText('.pe-guide .pe-slow'), />50 ms\s+1/)
  await page.selectOption('#pe-sensors', 'temp')
  assert.equal(await page.innerText('.pe-sensors b'), '65 °C')
  await page.selectOption('#pe-sensors', 'power')
  assert.equal(await page.innerText('.pe-sensors b'), '224 W')
  await page.selectOption('#pe-sensors', '1')
  assert.match(await page.innerText('.pe-sensors b'), /65 °C\s+224 W/)
  assert.ok(await page.isVisible('.pe-distribution'))
  await page.locator('#pe-opacity').press('Home')
  await sample.press('ArrowLeft')
  await inside()
  const expected = { expected: 'test-revision', ops: [
    { name: 'LARP_PANEL_CORNER', on: true, val: '"99x100"' },
    { name: 'LARP_PANEL_OPACITY', on: true, val: '"0"' },
    { name: 'LARP_PANEL_COLOR', on: true, val: '"navy"' },
    { name: 'LARP_PANEL_ROWS', on: true, val: '"graph"' },
    { name: 'LARP_PANEL_PACING', on: true, val: '"1"' },
    { name: 'LARP_PANEL_SENSORS', on: true, val: '"1"' },
    { name: 'LARP_PANEL_SECONDS', on: true, val: '"12"' },
  ] }
  await page.click('#pe-save')
  await page.waitForFunction(() => window.panelWrites.length === 1 && !document.querySelector('#pe-save').disabled)
  assert.deepEqual(await page.evaluate(() => window.panelWrites[0]), expected)
  assert.equal(await coords(), '99% across · 100% down')
  await page.click('#pe-save')
  await page.waitForSelector('#panel-editor [data-action="undo-last"]')
  assert.equal(await page.isDisabled('#pe-save'), true)
  assert.deepEqual(await page.evaluate(() => window.panelWrites[1]), expected)
  await page.click('#panel-editor [data-action="undo-last"]')
  await page.waitForFunction(() => window.panelUndo?.expected === 'edited-f9')
  assert.equal(await coords(), '0% across · 0% down')
  assert.equal(await page.getAttribute('[data-tint="black"]', 'aria-pressed'), 'true')
  assert.deepEqual(errors, [])
  await page.close()
}
