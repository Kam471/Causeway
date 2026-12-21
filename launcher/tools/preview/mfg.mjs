import assert from 'node:assert/strict'

export async function verifyMfgUnlocker(browser, url, mock) {
  const page = await browser.newPage({ viewport: { width: 1040, height: 700 }, reducedMotion: 'reduce' })
  const errors = []
  page.on('pageerror', e => errors.push(e.message))
  await page.route('**/*', route => route.request().url().startsWith(url) ? route.continue() : route.abort())
  await page.addInitScript(mock)
  await page.addInitScript(() => {
    localStorage.setItem('causeway.mode', 'advanced')
    localStorage.setItem('causeway.onboarded', '1')
    localStorage.setItem('causeway.welcome.v2', '1')
    localStorage.setItem('causeway.seen', JSON.stringify({ version: '0.1.0', build: 'ab-1230', names: [] }))
  })
  try {
    await page.goto(url)
    await page.waitForSelector('#tab-play')
    await page.click('#tab-settings')
    await page.click('#section-addons')
    await page.waitForSelector('#cw-mfg-section')
    const section = page.locator('#cw-mfg-section')
    assert.match(await section.innerText(), /MFG Unlocker DLL/)
    assert.match(await section.innerText(), /Download MFG-Unlocker 1\.7\.3/)
    assert.match(await section.innerText(), /Not installed in bin\\mfg/)
    assert.equal(await page.locator('#cw-mfg-section [data-action="mfg-remove"]').count(), 0)
    assert.equal(await page.evaluate(() => window.__MOCK_CALLS.filter(c => /^mfg_/.test(c)).length), 0)

    await section.locator('[data-action="mfg-download"]').click()
    await page.waitForSelector('#cw-mfg-section [data-action="mfg-remove"]')
    assert.match(await section.innerText(), /Installed: bin\\mfg\\MFGUnlocker\.dll/)
    await page.locator('#notice').filter({ hasText: /Installed MFG Unlocker: bin\\mfg\\MFGUnlocker\.dll/ }).waitFor()
    assert.equal(await page.evaluate(() => window.__MOCK_CALLS.includes('mfg_download')), true)

    await page.evaluate(() => { window.__MOCK_MFG_FAIL = 'remove' })
    await section.locator('[data-action="mfg-remove"]').click()
    await page.locator('#notice').filter({ hasText: /Could not|MFG Unlocker: The DLL is in use/ }).waitFor()
    assert.match(await section.innerText(), /Installed: bin\\mfg\\MFGUnlocker\.dll/)
    await page.evaluate(() => { window.__MOCK_MFG_FAIL = '' })

    await section.locator('[data-action="mfg-remove"]').click()
    await page.waitForSelector('#cw-mfg-section [data-action="mfg-download"]')
    assert.match(await section.innerText(), /Not installed in bin\\mfg/)
    await page.locator('#notice').filter({ hasText: /Removed MFGUnlocker\.dll from bin\\mfg/ }).waitFor()

    await page.evaluate(() => { window.__MOCK_PICK = 'C:\\temp\\winmm.dll' })
    await section.locator('[data-action="mfg-pick"]').click()
    await page.waitForSelector('#cw-mfg-section [data-action="mfg-remove"]')
    assert.match(await section.innerText(), /Installed: bin\\mfg\\winmm\.dll/)
    const installCall = await page.evaluate(() => window.__MOCK_CALLS.includes('mfg_install'))
    assert.equal(installCall, true)
    await section.locator('[data-action="mfg-remove"]').click()
    await page.waitForSelector('#cw-mfg-section [data-action="mfg-download"]')

    await page.evaluate(() => { window.__MOCK_MFG_FAIL = 'download' })
    await section.locator('[data-action="mfg-download"]').click()
    await page.locator('#notice').filter({ hasText: /MFG Unlocker: Verified download failed/ }).waitFor()
    assert.equal(await page.locator('#cw-mfg-section [data-action="mfg-download"]').count(), 1)
    await page.evaluate(() => { window.__MOCK_MFG_FAIL = '' })

    await page.setViewportSize({ width: 820, height: 560 })
    const overflow = await page.locator('#canvas').evaluate(e => e.scrollWidth - e.clientWidth)
    assert.ok(overflow <= 1, 'horizontal scrolling in MFG section')
    assert.deepEqual(errors, [])
  } finally {
    await page.close()
  }
}
