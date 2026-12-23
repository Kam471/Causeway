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
  const original = { path: 'settings.ini', stamp: 'first', canUndo: false, rows, editable: location.search.includes('editor') }
  if (location.search.includes('savedFrames')) {
    rows.push(
      { row: 'frame_generator', var: 'LARP_FRAME_GENERATOR', iniValue: 'dlss', launcherVal: '"streamline"' },
      { row: 'frame_generation', var: 'LARP_FRAME_GENERATION', iniValue: '3x', launcherVal: '"4"' },
    )
  }
  let settings = original
  window.iniEdits = []
  api.invoke = async (cmd, args) => {
    if (location.search.includes('verifyFiles') && (cmd === 'game_check_quick' || cmd === 'game_check_full')) {
      const full = cmd === 'game_check_full'
      if (!full && location.search.includes('delayed')) {
        await new Promise(resolve => { window.completeOldCheck = resolve })
      }
      const ok = full ? (window.checkedOnce ? true : location.search.includes('mismatch')) : false
      if (full) window.checkedOnce = true
      return { full, checked: 1, ok, message: ok ? 'All files match' : 'Files differ <strong>test</strong>', differ: [], build: 'test' }
    }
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
    if (cmd === 'f10_rows') {
      window.requestedRows = args
      const menu = [
        { key: 'frame_rate', label: 'Frame-rate cap', variable: 'LARP_FRAME_RATE', choices: ['30', '40', '60'], selected: '40', repeated: true },
        { key: 'ray_tracing', label: 'Ray tracing', variable: 'LARP_RAY_TRACING', choices: ['off', 'reduced', 'full'], selected: 'off' },
        { key: 'resolution', label: 'Resolution', variable: 'LARP_RESOLUTION', choices: ['3840x1080', '5120x1440'], selected: null },
        { key: 'mouse_speed', label: 'Mouse speed', variable: null, choices: ['50%', '100%', '125%'], selected: 'default' },
        { key: 'ds_lightbar', label: 'Light bar', variable: null, choices: ['off', 'dynamic', 'blue', 'red', 'magenta'], selected: 'default' },
        { key: 'ds_haptics', label: 'DualSense haptics', variable: 'LARP_DS_HAPTICS', defaultVal: 'on', choices: ['off', 'on'], selected: 'default' },
        { key: 'graphics', label: 'Graphics', variable: 'LARP_GRAPHICS', choices: ['ultra'], selected: 'default' },
      ]
      return menu.map(m => ({ repeated: false, ...m }))
    }
    if (cmd === 'reset_ini_rows') {
      window.iniEdits.push(args)
      if (window.simulateStale) {
        settings = { ...original, stamp: 'external' }
        throw Error('settings.ini changed since this was shown. Refresh and review the rows again.')
      }
      if (args.stamp !== settings.stamp) throw Error('Stale test request')
      settings = args.change.op === 'undo' ? original : {
        ...original, stamp: 'second', canUndo: true, rows: args.change.op === 'set' ? rows.map(r => ({ ...r, iniValue: args.change.changes.find(c => c.key === r.row)?.value ?? r.iniValue })) : rows.filter(r => !args.change.rows.includes(r.row)),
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
  const cap = page.locator('.quick-hint:has([data-ini-focus="frame_rate"])').first()
  await cap.waitFor()
  assert.match(await cap.innerText(), /In-game · 40 FPS · 25\.0 ms per base frame · Up to 120 FPS at 3×/)
  assert.equal(await page.locator('[data-frame-pair]').count(), 0)
  assert.deepEqual(await page.evaluate(() => window.iniEdits), [])
  await page.click('[data-action="home-more"]')
  await page.click('#game-graphics')
  const review = page.locator('[data-ini-focus="frame_generator"]').first()
  await review.waitFor()
  assert.equal(await page.locator('[data-frame-pair]').count(), 0)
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
  const launchMenu = page.locator('#play-more')
  const editor = page.locator('dialog.f10-editor')
  const open = async () => {
    await launchMenu.click()
    await page.locator('#play-menu [data-action="open-f10"]').click()
    await editor.waitFor()
  }
  const view = new URL(url)
  view.searchParams.set('editor', '1')
  await page.goto(view.href)
  await page.keyboard.press('Control+k')
  await page.locator('#command-input').fill('F10 settings')
  await page.keyboard.press('Enter')
  await editor.waitFor()
  await page.keyboard.press('Escape')
  await editor.waitFor({ state: 'detached' })
  await open()
  assert.ok(await editor.locator('[data-f10=next]').isDisabled())
  assert.deepEqual(await page.evaluate(() => window.requestedRows),
    { stamp: 'first', expected: 'test-revision', expectedFrameRate: '30' })
  assert.equal(await editor.locator('select').count(), 6)
  // Boolean On/Off segmented toggle row coverage (no extra <select>)
  const hapticsRow = editor.locator('.f10-item', { hasText: 'DualSense haptics' })
  assert.equal(await hapticsRow.locator('.f10-bool button').count(), 2)
  assert.equal(await hapticsRow.locator('[data-f10-val="on"]').getAttribute('aria-pressed'), 'true')
  assert.equal(await hapticsRow.locator('.f10-reset').count(), 0)
  await hapticsRow.locator('[data-f10-val="off"]').click()
  assert.equal(await hapticsRow.locator('[data-f10-val="off"]').getAttribute('aria-pressed'), 'true')
  assert.equal(await hapticsRow.locator('.f10-reset').count(), 1)
  assert.ok(!await editor.locator('[data-f10=next]').isDisabled())
  await hapticsRow.locator('.f10-reset').click()
  assert.equal(await hapticsRow.locator('[data-f10-val="on"]').getAttribute('aria-pressed'), 'true')
  assert.equal(await hapticsRow.locator('.f10-reset').count(), 0)
  assert.ok(await editor.locator('[data-f10=next]').isDisabled())
  const bar = editor.getByLabel('Light bar')
  await bar.selectOption('magenta')
  assert.ok(await editor.locator('.f10-light-magenta').isVisible())
  await bar.selectOption('default')
  assert.equal(await editor.locator('.f10-light').count(), 0)
  assert.ok(await editor.locator('[data-f10=next]').isDisabled())
  assert.match(await editor.innerText(), /Last of multiple entries/)
  assert.match(await editor.innerText(), /outside the menu/)
  assert.ok(await editor.evaluate(d => d.scrollWidth === d.clientWidth && d.scrollHeight <= d.clientHeight + 1))
  await editor.locator('[data-filter="Overrides"]').click()
  assert.equal(await editor.locator('select').count(), 3)
  await editor.getByLabel('Frame-rate cap').selectOption('60')
  assert.match(await editor.innerText(), /16.7 ms per base frame/)
  await editor.locator('[data-filter="All"]').click()
  await editor.locator('#f10-find').fill('mouse')
  assert.equal(await editor.locator('select').count(), 1)
  await editor.getByLabel('Mouse speed').selectOption('125%')
  await editor.locator('[data-f10=next]').click()
  assert.match(await editor.innerText(), /Review in-game changes/)
  assert.equal(await editor.locator('.f10-impact').count(), 1)
  assert.match(await editor.locator('.f10-impact').innerText(), /Saved.*25\.0[\s\S]*Next start.*16\.7/s)
  assert.match(await editor.innerText(), /60 FPS/)
  assert.equal(await editor.locator('.edited').count(), 2)
  await editor.getByRole('button', { name: 'Remove change to Mouse speed' }).click()
  assert.equal(await editor.locator('.edited').count(), 1)
  assert.ok(await editor.getByRole('button', { name: 'Remove change to Frame-rate cap' }).evaluate(b => b === document.activeElement))
  await editor.locator('[data-f10=back]').click()
  assert.equal(await editor.getByLabel('Mouse speed').inputValue(), 'default')
  await editor.getByLabel('Mouse speed').selectOption('125%')
  await editor.locator('[data-filter="Changes"]').click()
  assert.equal(await editor.locator('#f10-find').inputValue(), 'mouse')
  assert.equal(await editor.locator('select').count(), 1)
  await editor.locator('#f10-find').fill('')
  assert.equal(await editor.locator('select').count(), 2)
  await editor.locator('[data-f10=close]').click()
  assert.match(await editor.innerText(), /Discard these edits/)
  await editor.locator('[data-f10=back]').click()
  assert.equal(await editor.getByLabel('Mouse speed').inputValue(), '125%')
  assert.deepEqual(await page.evaluate(() => window.iniEdits), [])
  await editor.locator('[data-f10=next]').click()
  await editor.locator('[data-f10=next]').click()
  await editor.waitFor({ state: 'detached' })
  await btn('undo').waitFor()
  assert.deepEqual(await page.evaluate(() => window.iniEdits[0]), {
    stamp: 'first', expected: 'test-revision', expectedFrameRate: '30',
    change: { op: 'set', changes: [{ key: 'frame_rate', value: '60' }, { key: 'mouse_speed', value: '125%' }] },
  })
  const settings = page.locator('[data-action="home-more"]')
  if (await settings.getAttribute('aria-expanded') !== 'true') await settings.click()
  await page.click('#game-graphics')
  await page.locator('[data-action="f10-revert"]').click()
  await btn('undo').waitFor({ state: 'hidden' })
  await page.locator('[data-action="f10-revert"]').waitFor({ state: 'hidden' })
  await page.locator('#canvas [data-action="open-f10"]').first().click()
  await editor.waitFor()
  await editor.getByLabel('Frame-rate cap').selectOption('default')
  await editor.locator('[data-f10=next]').click()
  await page.evaluate(() => { window.simulateStale = true })
  await editor.locator('[data-f10=next]').click()
  await editor.getByText(/Could not save/).waitFor()
  assert.ok(await editor.locator('[data-f10=next]').isDisabled())
  await page.keyboard.press('Escape')
  await editor.getByText('Discard these edits?').waitFor()
  await editor.getByRole('button', { name: 'Discard', exact: true }).click()
  await editor.waitFor({ state: 'detached' })
  assert.equal(await page.evaluate(() => window.iniEdits.length), 3)
  for (const mode of ['mismatch', 'delayed']) {
    const checkUrl = new URL(url)
    checkUrl.searchParams.set('verifyFiles', mode)
    await page.goto(checkUrl.href)
    const status = page.locator('button.foot-status')
    const verify = page.locator('[data-cw-addon=verify]')
    if (mode === 'mismatch') {
      await status.getByText('Check game files').waitFor()
      assert.equal(await page.locator('#topbar-title').textContent(), 'Check game files')
      await status.click()
    } else {
      await page.waitForFunction(() => !!window.completeOldCheck)
      await page.locator('#tab-support').click()
      await page.locator('[data-action=open-addons]').first().click()
    }
    await verify.click()
    if (mode === 'delayed') {
      await status.getByText('Check game files').waitFor()
      await page.evaluate(() => window.completeOldCheck())
      await page.waitForFunction(() => document.querySelector('#cw-addons')?.textContent.includes('Files differ'))
      await verify.click()
    }
    await status.getByText('Ready to play').waitFor()
    assert.equal(await page.locator('[data-cw-addon=hide-note]').count(), 0)
    assert.ok(await page.locator('#cw-addons').getByText('All files match', { exact: true }).isVisible())
  }
  assert.deepEqual(errors, [])
  await page.close()
}
