import assert from 'node:assert/strict'

// A standard WebView gamepad. Tests use the same modal and input handlers
// as the desktop app but never write to a real profile or launch the game.
function setup() {
  localStorage.setItem('causeway.mode', 'advanced')
  localStorage.setItem('causeway.onboarded', '1')
  localStorage.setItem('causeway.welcome.v2', '1')
  localStorage.setItem('causeway.prepMode', 'off')
  localStorage.setItem('causeway.seen', JSON.stringify({ version: '0.1.0', build: 'ab-1230', names: [] }))
  window.pad = index => ({
    connected: true, id: 'private product ' + index, mapping: 'standard', index,
    axes: [0.03, 0.04, 0, 0.01],
    buttons: Array.from({ length: 18 }, () => ({ pressed: false, value: 0 })),
  })
  window.testPads = []
  window.controllerEdits = []
  window.controllerReads = 0
  Object.defineProperty(navigator, 'getGamepads', { configurable: true, value: () => {
    if (window.denied) throw new DOMException('No controller access', 'SecurityError')
    window.controllerReads++
    return window.testPads
  } })
  const api = window.__TAURI_INTERNALS__
  const invoke = api.invoke
  api.invoke = async (cmd, args) => {
    if (cmd === 'load' && !window.__MOCK_SWITCHES) {
      const all = structuredClone((await invoke('load')).switches)
      const put = (name, value, on = false) => {
        const val = '"' + value + '"'
        const s = { name, section: '# --- input ---', note: '', overridden: false,
          lines: [{ index: 20 + all.length, off: !on, val, note: '' }], eff: { on, val }, def: { on, val } }
        const old = all.findIndex(row => row.name === name)
        if (old < 0) all.push(s)
        else all[old] = s
      }
      if (!location.search.includes('oldPad')) {
        put('LARP_PAD_TUNE', '8x8x4')
        put('LARP_PAD_FACE', 'both')
        put('LARP_DPAD_KEYS', '1')
      }
      put('LARP_PAD_DEADZONE', '1', true)
      put('LARP_KEYBOARD', '1', true)
      put('LARP_BUILTIN_BINDINGS', '0')
      window.__MOCK_SWITCHES = all
    }
    if (cmd === 'set_switches') {
      window.controllerEdits.push(args)
      if (window.rejectSave) throw Error('Settings changed on disk. Please review the current settings.')
      for (const op of args.ops) {
        const row = window.__MOCK_SWITCHES.find(s => s.name === op.name)
        if (!row) throw Error('Unexpected edit')
        row.eff = { on: op.on, val: op.val ?? row.def.val }
        row.overridden = op.on
      }
      return structuredClone(await invoke('load'))
    }
    if (cmd === 'load') return structuredClone(await invoke(cmd, args))
    return invoke(cmd, args)
  }
}

export async function verifyController(browser, url, mock) {
  const page = await browser.newPage({ viewport: { width: 820, height: 560 }, reducedMotion: 'reduce' })
  const errors = []
  page.on('pageerror', e => errors.push(e.message))
  page.setDefaultTimeout(6500)
  try {
    await page.route('**/*', r => r.request().url().startsWith(url) ? r.continue() : r.abort())
    await page.addInitScript({ content: mock + '\n;(' + setup.toString() + ')()' })
    const button = page.locator('[data-action="pad-test"]').first()
    const view = page.locator('dialog.controller-test[open]')
    const measure = view.locator('[data-ct="measure"]')
    const save = view.locator('[data-ct="apply"]')
    const feedback = view.locator('.ct-message')
    const open = async () => { await button.click(); await view.waitFor() }
    const back = async () => { await page.keyboard.press('Escape'); await view.waitFor({ state: 'detached' }) }
    const go = async address => {
      await page.goto(address)
      const more = page.locator('[data-action="home-more"]')
      await more.waitFor()
      if (await more.getAttribute('aria-expanded') !== 'true') await more.click()
      await page.click('#game-input')
      await open()
    }
    await go(url)
    assert.ok(await measure.isDisabled() && await save.isDisabled())
    assert.equal(await page.inputValue('#ct-mode'), 'legacy')
    assert.match(await view.innerText(), /Controller|controller|gamepad/)
    await page.evaluate(() => { window.testPads = [window.pad(0)] })
    await page.waitForSelector('#ct-state.ct-live')
    await page.locator('#ct-pairs').selectOption('ab')
    await page.evaluate(() => { window.testPads[0].buttons[0].pressed = true })
    await page.waitForSelector('[data-face="0"].ct-down')
    await page.waitForSelector('[data-face="1"].ct-hit')
    await page.evaluate(() => {
      window.testPads[0].buttons[0].pressed = false
      window.testPads[0].buttons[3].pressed = true
    })
    await page.waitForTimeout(180)
    await back()
    await page.waitForTimeout(180)
    // Y held on dismissal must not start the game.
    assert.deepEqual(await page.evaluate(() => window.controllerEdits), [])
    assert.ok(!await page.evaluate(() => window.__MOCK_CALLS.some(c => /^launch/.test(c))))
    assert.ok(await button.evaluate(el => el === document.activeElement))
    await page.evaluate(() => { window.testPads[0].buttons[3].pressed = false })
    await open()
    assert.equal(await page.inputValue('#ct-pairs'), 'off')
    await measure.click()
    await page.evaluate(() => window.dispatchEvent(new Event('blur')))
    await feedback.filter({ hasText: 'lost focus' }).waitFor()
    assert.ok(await save.isDisabled())
    await measure.click()
    await page.evaluate(() => {
      const ev = new Event('gamepaddisconnected')
      Object.defineProperty(ev, 'gamepad', { value: window.testPads[0] })
      window.dispatchEvent(ev)
    })
    await feedback.filter({ hasText: 'disconnected' }).waitFor()
    assert.ok(await save.isDisabled())
    await page.evaluate(() => { window.testPads[0].axes[0] = 0.7 })
    await measure.click()
    await feedback.filter({ hasText: 'Too much movement' }).waitFor()
    await page.evaluate(() => {
      window.testPads = [window.pad(0), null, window.pad(2)]
      window.testPads[2].buttons[7].value = 0.1
    })
    await page.locator('#ct-source').selectOption('2')
    await page.locator('#ct-state').filter({ hasText: 'Controller 3' }).waitFor()
    await measure.click()
    assert.ok(await save.isDisabled())
    await feedback.filter({ hasText: 'Suggested' }).waitFor()
    assert.equal(await view.locator('[data-channel="left"]').inputValue(), '7')
    assert.equal(await view.locator('[data-channel="right"]').inputValue(), '3')
    assert.equal(await view.locator('[data-channel="trigger"]').inputValue(), '12')
    await page.locator('#ct-mode').selectOption('smooth')
    await view.locator('[data-channel="left"]').press('ArrowRight')
    await page.locator('#ct-pairs').selectOption('both')
    assert.ok(!await view.evaluate(el => el.textContent.includes('private product')))
    for (const [width, height] of [[390, 720], [1180, 820], [820, 560]]) {
      await page.setViewportSize({ width, height })
      // The browser can report the new viewport one paint before it has
      // resolved a dialog's max-height and inner scroll container.
      await page.evaluate(() => new Promise(resolve =>
        requestAnimationFrame(() => requestAnimationFrame(() => resolve()))))
      assert.ok(await view.evaluate(el => {
        const b = el.getBoundingClientRect()
        const scroller = el.querySelector('.ct-scroll')
        return b.x > 0 && b.y > 0 && b.right <= innerWidth && b.bottom <= innerHeight &&
          (innerWidth < 571 || scroller.scrollHeight <= scroller.clientHeight + 1) &&
          [...el.querySelectorAll('header, .ct-scroll, footer')].every(e => e.scrollWidth <= e.clientWidth + 1)
      }), 'controller preview must fit at ' + width)
    }
    await save.click()
    await view.waitFor({ state: 'detached' })
    const [args] = await page.evaluate(() => window.controllerEdits)
    assert.equal(args.expected, 'test-revision')
    assert.deepEqual(args.ops, [
      { name: 'LARP_PAD_TUNE', on: true, val: '"8x3x12s"' },
      { name: 'LARP_PAD_FACE', on: true, val: '"both"' },
    ])
    await open()
    assert.equal(await page.inputValue('#ct-mode'), 'smooth')
    await page.locator('#ct-mode').selectOption('legacy')
    await page.evaluate(() => { window.rejectSave = true })
    await save.click()
    await feedback.filter({ hasText: /could not be saved|Could not save/ }).waitFor()
    assert.equal(await page.inputValue('#ct-mode'), 'legacy')
    await back()
    await open()
    assert.equal(await page.inputValue('#ct-mode'), 'smooth')
    await page.evaluate(() => { window.rejectSave = false })
    await page.locator('#ct-mode').selectOption('legacy')
    await save.click()
    await view.waitFor({ state: 'detached' })
    assert.deepEqual(await page.evaluate(() => window.controllerEdits.at(-1).ops), [{ name: 'LARP_PAD_TUNE', on: false, val: null }])
    const old = new URL(url)
    old.searchParams.set('oldPad', '1')
    await go(old.href)
    await page.evaluate(() => { window.denied = true })
    await page.locator('#ct-state').filter({ hasText: 'unavailable' }).waitFor()
    assert.ok(await measure.isDisabled() && await save.isDisabled())
    assert.ok(await page.isDisabled('#ct-mode') && await page.isDisabled('#ct-pairs'))
    await back()
    assert.deepEqual(errors, [])
    console.log('Controller test, input guard, calibration, interrupted measurement, stale edits and reset passed.')
  } finally {
    await page.close()
  }
}
