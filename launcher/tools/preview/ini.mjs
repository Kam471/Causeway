import assert from 'node:assert/strict'

function setup() {
  localStorage.setItem('causeway.mode', 'advanced')
  localStorage.setItem('causeway.onboarded', '1')
  localStorage.setItem('causeway.welcome.v2', '1')
  localStorage.setItem('causeway.seen', JSON.stringify({ version: '0.1.0', build: 'ab-1230', names: [] }))
  const api = window.__TAURI_INTERNALS__
  const invoke = api.invoke
  const rows = [
    { row: 'frame_rate', var: 'LARP_FRAME_RATE', iniValue: '40', launcherVal: "$opt['frame_rate']" },
    { row: 'ray_tracing', var: 'LARP_RAY_TRACING', iniValue: 'off', launcherVal: '"reduced"' },
    { row: 'resolution', var: 'LARP_RESOLUTION', iniValue: '<b>ignore</b>', launcherVal: '"3840x1080"' },
  ]
  const original = { path: 'settings.ini', stamp: 'first', canUndo: false, rows }
  if (location.search.includes('savedFrames')) {
    rows.push(
      { row: 'frame_generator', var: 'LARP_FRAME_GENERATOR', iniValue: 'dlss', launcherVal: '"streamline"' },
      { row: 'frame_generation', var: 'LARP_FRAME_GENERATION', iniValue: '3', launcherVal: '"4"' },
    )
  }
  let settings = original
  window.iniEdits = []
  api.invoke = async (cmd, args) => {
    if (cmd === 'load' && location.search.includes('savedFrames') && !window.__MOCK_SWITCHES) {
      const switches = structuredClone((await invoke('load')).switches)
      const entry = (name, val, on = true) => ({
        name, section: '# --- frames ---', note: '', overridden: false,
        lines: [{ index: switches.length + 10, val, off: !on, note: '' }],
        eff: { on, val }, def: { on, val },
      })
      for (const [name, value] of [['LARP_RESOLUTION', '"3840x1080"'], ['LARP_FRAME_GENERATION', '"4"'], ['LARP_RAY_TRACING', '"reduced"']]) {
        switches.find(s => s.name === name).eff = { on: true, val: value }
      }
      switches.push(entry('LARP_FRAME_GENERATOR', '"streamline"'))
      switches.push(entry('LARP_STREAMLINE_DIR', "Join-Path $bin 'streamline'"))
      switches.push(entry('LARP_FRAME_WARP', '"on"', false))
      window.__MOCK_SWITCHES = switches
    }
    if (cmd === 'set_switches' && args.ops?.[0]?.name === 'LARP_FRAME_GENERATOR') {
      for (const op of args.ops) {
        const row = window.__MOCK_SWITCHES.find(s => s.name === op.name)
        row.eff = { on: op.on, val: op.val ?? row.def.val }
      }
      return { ...structuredClone(await invoke('load')), iniShadows: structuredClone(settings) }
    }
    if (cmd === 'reset_ini_rows') {
      window.iniEdits.push(args)
      if (window.simulateStale) {
        settings = { ...original, stamp: 'external' }
        throw Error('settings.ini changed since this was shown. Refresh and review the rows again.')
      }
      if (args.stamp !== settings.stamp) throw Error('Stale test request')
      settings = args.change.op === 'undo' ? original : {
        ...original, stamp: 'second', canUndo: true, rows: rows.filter(r => !args.change.rows.includes(r.row)),
      }
    }
    if (cmd === 'load' || cmd === 'reset_ini_rows') {
      return { ...structuredClone(await invoke('load')), iniShadows: structuredClone(settings) }
    }
    return invoke(cmd, args)
  }
}

export async function verifyIniReview(browser, url, mock) {
  const page = await browser.newPage({ viewport: { width: 820, height: 560 }, reducedMotion: 'reduce' })
  page.setDefaultTimeout(6000)
  const errors = []
  page.on('pageerror', e => errors.push(e.message))
  await page.route('**/*', r => r.request().url().startsWith(url) ? r.continue() : r.abort())
  await page.addInitScript({ content: mock + '\n;(' + setup.toString() + ')()' })
  await page.goto(url)
  const btn = name => page.locator('[data-action="ini-' + name + '"]')
  const all = page.locator('[data-ini-all]')
  const fields = page.locator('[data-ini-row]')
  await btn('toggle').click()
  assert.equal(await fields.count(), 3)
  assert.equal(await page.locator('.ini-row b').count(), 0)
  assert.match(await page.innerText('#ini-options'), /40\s+30/)
  assert.ok(await btn('reset').isDisabled())
  await fields.first().check()
  assert.ok(await all.evaluate(el => el.indeterminate))
  await btn('toggle').click()
  await btn('toggle').click()
  assert.ok(await all.evaluate(el => el.indeterminate))
  assert.match(await btn('reset').innerText(), /1 selected/)
  assert.ok(await page.locator('.ini-review').evaluate(el => el.scrollWidth <= el.clientWidth + 1))
  await btn('reset').click()
  await btn('undo').waitFor()
  assert.equal(await fields.count(), 2)
  assert.deepEqual(await page.evaluate(() => window.iniEdits[0]), {
    stamp: 'first', expected: 'test-revision', expectedFrameRate: '30',
    change: { op: 'reset', rows: ['frame_rate'] },
  })
  await btn('undo').click()
  await btn('undo').waitFor({ state: 'hidden' })
  await btn('toggle').click()
  await all.check()
  assert.equal(await page.locator('[data-ini-row]:checked').count(), 3)
  await btn('reset').click()
  await btn('undo').waitFor()
  assert.equal(await btn('toggle').count(), 0)
  await btn('undo').click()
  await btn('toggle').click()
  await page.evaluate(() => { window.simulateStale = true })
  await all.check()
  await btn('reset').click()
  await page.waitForFunction(() => window.iniEdits.length === 5)
  await btn('toggle').filter({ hasText: 'Review' }).waitFor()
  await btn('toggle').click()
  assert.equal(await fields.count(), 3)
  assert.ok(await btn('reset').isDisabled())
  await btn('dismiss').click()
  assert.equal(await btn('toggle').count(), 0)
  const saved = new URL(url)
  saved.searchParams.set('savedFrames', '1')
  await page.goto(saved.href)
  await page.click('[data-action="home-more"]')
  await page.click('#game-graphics')
  const review = page.locator('[data-ini-focus="frame_generator"]').first()
  await review.waitFor()
  await page.evaluate(() => document.fonts.ready)
  assert.ok(await page.evaluate(() => {
    const foot = document.querySelector('.actionbar').getBoundingClientRect().top
    return ['.rail', '#canvas'].every(s => document.querySelector(s).getBoundingClientRect().bottom <= foot + 1)
  }), 'the card and navigation cannot obscure Play at minimum window size')
  assert.ok(await page.locator('[data-display-mode]').first().evaluate(el => {
    const style = getComputedStyle(el)
    const ctx = document.createElement('canvas').getContext('2d')
    ctx.font = style.fontWeight + ' ' + style.fontSize + ' ' + style.fontFamily
    const content = el.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight)
    return ctx.measureText(el.selectedOptions[0].text).width <= content
  }), 'the current resolution is fully visible')
  await page.getByText('Frame Warp pauses while NGX generates frames.', { exact: false }).first().waitFor()
  await page.locator('[data-seg="fg"][data-val="ngx"]').first().click()
  await page.locator('[data-seg="fg"][data-val="streamline"]').first().click()
  await page.locator('#notice:has-text("F10 requests NGX")').waitFor()
  await review.click()
  const checked = page.locator('[data-ini-row]:checked')
  assert.equal(await checked.count(), 1)
  assert.equal(await checked.getAttribute('data-ini-row'), 'frame_generator')
  assert.ok(await checked.evaluate(el => el === document.activeElement))
  assert.deepEqual(await page.evaluate(() => window.iniEdits), [])
  assert.match(await page.innerText('#ini-options'), /NGX\s+Streamline/)
  await btn('reset').click()
  await btn('undo').waitFor()
  assert.equal(await review.count(), 0)
  assert.deepEqual(await page.evaluate(() => window.iniEdits[0].change), { op: 'reset', rows: ['frame_generator'] })
  await btn('undo').click()
  await review.waitFor()
  await page.locator('[data-ini-focus="frame_generation"]').first().click()
  assert.equal(await checked.getAttribute('data-ini-row'), 'frame_generation')
  assert.ok(await page.locator('#canvas').evaluate(e => e.scrollWidth <= e.clientWidth + 1))
  assert.deepEqual(errors, [])
  await page.close()
}
