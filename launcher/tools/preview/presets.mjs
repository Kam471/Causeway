import assert from 'node:assert/strict'

// Browser bridge is synthetic. Preset values/catalog checks and file rollback live in presets.rs.
export async function verifyHardwarePresets(browser, url, mock) {
  const page = await browser.newPage({ viewport: { width: 820, height: 560 }, reducedMotion: 'reduce' })
  const errors = []
  page.on('pageerror', e => errors.push(e.message))
  try {
    await page.route('**/*', r => r.request().url().startsWith(url) ? r.continue() : r.abort())
    await page.addInitScript(mock)
    await page.addInitScript(() => {
      localStorage.setItem('causeway.mode', 'easy')
      localStorage.setItem('causeway.onboarded', '1')
      localStorage.setItem('causeway.welcome.v2', '1')
      localStorage.setItem('causeway.seen', JSON.stringify({ version: '0.1.0', build: 'ab-1230', names: [] }))
    })
    await page.goto(url)
    await page.waitForSelector('[data-hw-preset="ps5_pro"]')
    await page.evaluate(async () => {
      const api = window.__TAURI_INTERNALS__
      const call = api.invoke
      const state = window.hwState = structuredClone(await call('load'))
      state.reviewKey = 'test-revision'
      state.iniShadows = { path: 'settings.ini', stamp: 'ini-1', rows: [] }
      state.hardwarePresets = state.hardwarePresets.map(p => ({ ...p, active: false }))
      state.presetRestore = null
      window.hwPreviewCalls = []
      window.hwWrites = []
      const previewFor = args => {
        const p = state.hardwarePresets.find(x => x.id === args.id) ?? state.hardwarePresets[0]
        return {
          id: p.id, label: p.label, tag: p.tag, summary: p.summary,
          switches: [{ name: 'LARP_UPSCALER', before: { on: false, val: '"dlss-rr"' }, after: { on: true, val: '"dlss-rr"' }, pinned: true }],
          settings: [{ key: 'reflex', label: 'NVIDIA Reflex', before: null, after: args.id === 'low_end' ? 'on' : 'boost' }],
          skipped: args.id === 'low_end' ? 1 : 0,
          seriesSBefore: false, seriesSAfter: args.id === 'low_end', capBefore: '30',
          capAfter: args.id === 'low_end' ? '30' : '', settingsAvailable: true, settingsNote: null,
          iniStamp: 'ini-1', blocked: null, active: p.active,
        }
      }
      api.invoke = async (cmd, args) => {
        if (cmd === 'load') return structuredClone(state)
        if (cmd === 'status') return { ...await call(cmd, args), running: false, preparing: false }
        if (cmd === 'hardware_preset_preview') {
          window.hwPreviewCalls.push(args)
          if (window.rejectPreview) throw Error('settings.ini changed since this was shown. Refresh and review the preset again.')
          return previewFor(args)
        }
        if (cmd === 'apply_hardware_preset') {
          window.hwWrites.push([cmd, args])
          if (window.rejectApply) throw Error('settings.ini changed since this was shown. Refresh and review the preset again.')
          const p = state.hardwarePresets.find(x => x.id === args.id)
          state.hardwarePresets.forEach(x => { x.active = x.id === args.id })
          state.presetRestore = p.label
          state.reviewKey = 'after-' + args.id
          state.iniShadows.stamp = 'ini-2'
          const up = state.switches.find(s => s.name === 'LARP_UPSCALER') ?? state.switches.find(s => s.name === 'LARP_UPSCALER_SCALE')
          up.eff = { on: true, val: args.id === 'low_end' ? '"dlss"' : '"dlss-rr"' }
          up.overridden = true
          state.seriesS = args.id === 'low_end'
          return structuredClone(state)
        }
        if (cmd === 'restore_hardware_preset') {
          window.hwWrites.push([cmd, args])
          if (window.rejectRestore) throw Error('Settings changed since the preset was applied. Refresh before restoring.')
          state.hardwarePresets.forEach(x => { x.active = false })
          state.presetRestore = null
          state.reviewKey = 'restored'
          state.iniShadows.stamp = 'ini-1'
          const up = state.switches.find(s => s.name === 'LARP_UPSCALER') ?? state.switches.find(s => s.name === 'LARP_UPSCALER_SCALE')
          up.eff = { on: false, val: '"dlss-rr"' }
          up.overridden = false
          state.seriesS = false
          return structuredClone(state)
        }
        return call(cmd, args)
      }
    })
    const preset = id => page.locator(`[data-hw-preset="${id}"]`)
    const restore = page.locator('[data-action="hw-restore"]')
    const review = () => page.locator('[data-action="hw-review"]').first()
    assert.equal(await page.locator('[data-hw-preset]').count(), 4)
    assert.deepEqual(await page.locator('[data-hw-preset]').allTextContents(), ['PS5 Pro', 'High End PC', 'Low End', 'Beer RR'])
    assert.equal(await restore.count(), 0)
    await preset('ps5_pro').click()
    await page.waitForFunction(() => window.hwWrites.length === 1)
    assert.deepEqual(await page.evaluate(() => window.hwWrites[0]), [
      'apply_hardware_preset',
      { id: 'ps5_pro', expected: 'test-revision', expectedFrameRate: '30', expectedIniStamp: 'ini-1' },
    ])
    await page.locator('#notice:has-text("PS5 Pro preset applied")').waitFor()
    await page.waitForSelector('[data-hw-preset="ps5_pro"][aria-pressed="true"]:disabled')
    await restore.waitFor()
    assert.match(await page.locator('#canvas').innerText(), /PS5 Pro active · 12-16 GB/)
    // Review opens without writing; switching the picker fetches that preset; applying closes it.
    await review().click()
    await page.locator('#hw-preview table').waitFor()
    assert.match(await page.locator('#hw-preview').innerText(), /upscaler/i)
    assert.match(await page.locator('#hw-preview').innerText(), /NVIDIA Reflex/)
    assert.equal(await page.evaluate(() => window.hwPreviewCalls.at(-1).id), 'ps5_pro')
    await page.locator('[data-hw-pick="high_end"]').click()
    await page.waitForFunction(() => window.hwPreviewCalls.at(-1)?.id === 'high_end' && document.querySelector('#hw-preview')?.innerText.includes('Apply High End PC'))
    await page.locator('[data-hw-apply="high_end"]').click()
    await page.waitForFunction(() => window.hwWrites.length === 2)
    await page.locator('#notice:has-text("High End PC preset applied")').waitFor()
    await page.waitForSelector('#hw-preview', { state: 'detached' })
    await page.waitForSelector('[data-hw-preset="high_end"][aria-pressed="true"]:disabled')
    assert.ok(await page.locator('#canvas').evaluate(e => e.scrollWidth <= e.clientWidth + 1), 'Play page fits while reviewing')
    // Review a blocked/stale error path without replacing the active preset.
    await review().click()
    await page.locator('#hw-preview table').waitFor()
    await page.locator('[data-hw-pick="low_end"]').click()
    await page.waitForFunction(() => document.querySelector('#hw-preview')?.innerText.includes('Apply Low End'))
    assert.match(await page.locator('#hw-preview').innerText(), /1 unavailable switch will be skipped/)
    await page.evaluate(() => { window.rejectApply = true })
    await page.locator('[data-hw-apply="low_end"]').click()
    await page.locator('#notice:has-text("settings.ini changed since this was shown")').waitFor()
    assert.equal(await page.evaluate(() => window.hwWrites.length), 3)
    assert.equal(await preset('high_end').getAttribute('aria-pressed'), 'true')
    await page.evaluate(() => { window.rejectApply = false })
    await review().click()
    // Restore previous puts the prior launcher choices back; stale restore is refused.
    await page.evaluate(() => { window.rejectRestore = true })
    await restore.click()
    await page.locator('#notice:has-text("Settings changed since the preset was applied")').waitFor()
    await restore.waitFor()
    await page.evaluate(() => { window.rejectRestore = false })
    await restore.click()
    await page.locator('#notice:has-text("Previous settings restored")').waitFor()
    await restore.waitFor({ state: 'detached' })
    assert.equal(await page.locator('[data-hw-preset][aria-pressed="true"]').count(), 0)
    const restoreCall = await page.evaluate(() => window.hwWrites.at(-1))
    assert.equal(restoreCall[0], 'restore_hardware_preset')
    assert.equal(restoreCall[1].expected, 'after-high_end')
    // The fourth preset (Beer RR) opens from the same picker, applies and restores.
    await review().click()
    await page.locator('#hw-preview table').waitFor()
    await page.locator('[data-hw-pick="beer-rr"]').click()
    await page.waitForFunction(() => window.hwPreviewCalls.at(-1)?.id === 'beer-rr' && document.querySelector('#hw-preview')?.innerText.includes('Apply Beer RR'))
    assert.match(await page.locator('#hw-preview').innerText(), /Beer RR raw reflections with DLSS Ray Reconstruction/)
    await page.locator('[data-hw-apply="beer-rr"]').click()
    await page.waitForFunction(() => window.hwWrites.length === 6)
    await page.locator('#notice:has-text("Beer RR preset applied")').waitFor()
    await page.waitForSelector('[data-hw-preset="beer-rr"][aria-pressed="true"]:disabled')
    await restore.waitFor()
    const beerApply = await page.evaluate(() => window.hwWrites.at(-1))
    assert.equal(beerApply[0], 'apply_hardware_preset')
    assert.equal(beerApply[1].id, 'beer-rr')
    await restore.click()
    await page.locator('#notice:has-text("Previous settings restored")').waitFor()
    await restore.waitFor({ state: 'detached' })
    const beerRestore = await page.evaluate(() => window.hwWrites.at(-1))
    assert.equal(beerRestore[0], 'restore_hardware_preset')
    assert.equal(beerRestore[1].expected, 'after-beer-rr')
    assert.equal(await page.locator('[data-hw-preset][aria-pressed="true"]').count(), 0)
    assert.deepEqual(errors, [])
    console.log('Hardware presets one-click apply, review, stale guard and restore passed.')
  } finally {
    await page.close()
  }
}
