import assert from 'node:assert/strict'

export async function configureMac({ page, click }) {
  for (const key of ['wine', 'prefix', 'package', 'game']) {
    await click('[data-select=' + key + ']')
    await page.waitForSelector('[data-forget=' + key + ']', { state: 'attached' })
  }
  await page.waitForSelector('#play-home')
}

export async function checkHome({ page, click, text, menu, mock, calls, fits }) {
  assert.ok(await page.isHidden('#play-home'))
  await configureMac({ page, click })
  assert.equal(await text('#play-title'), 'Ready to launch')
  assert.match(await text('#home-note'), /experimental/)
  assert.ok(await page.isHidden('#paths'))
  assert.equal((await calls('mac_options')).length, 0)
  await fits()
  const cap = value => `[data-cap="${value}"]`
  await click(cap(''))
  assert.equal((await calls('mac_options')).length, 0)
  for (const value of [30, 40, 60, null]) {
    const next = cap(value ?? '')
    await click(next)
    await page.waitForSelector(next + '[aria-pressed=true]')
    const { options, previous, expectedPackage } = (await calls('mac_options')).at(-1).args
    assert.ok(expectedPackage.endsWith('/package'))
    assert.deepEqual(options, { ...previous, frameRate: value })
    assert.equal(await page.inputValue('#rate'), String(value ?? ''))
    if (value) assert.ok((await text('#cap-note')).includes((1000 / value).toFixed(1)))
  }
  await mock({ fail: 'mac_options' })
  await click(cap(60))
  await page.waitForSelector('#notice')
  assert.equal(await page.getAttribute(cap(''), 'aria-pressed'), 'true')
  assert.equal(await page.inputValue('#rate'), '')
  await mock({ fail: null })
  await click('#dismiss')

  await click('#home-prepare')
  await page.waitForSelector('#prepare-dialog[open]')
  await menu('search')
  assert.ok(await page.isHidden('#search-panel'))
  await click('#prepare-cancel')
  await click('#home-f10')
  await page.waitForSelector('#f10-prompt[open]')
  await page.keyboard.press('Escape')
  await click('[data-page=play]')
  await click('#play-home [data-section=graphics]')
  assert.ok(await page.locator('#resolution:focus').count())
  await click('[data-page=play]')
  await click('#play-home [data-section=input]')
  assert.ok(await page.locator('#controls-layout:focus').count())
  await click('[data-page=play]')
  await menu('search')
  await page.fill('#search-query', 'Check Metal')
  await page.press('#search-query', 'Enter')
  assert.ok(await page.isVisible('#metal'))
  await click('#back-to-home')
  assert.ok(await page.isVisible('#play-home'))
  await click('#manage-paths')
  await mock({ invalid: true })
  await click('[data-select=wine]')
  await page.waitForSelector('#paths .problem')
  assert.ok(await page.isHidden('#play-home'))
  assert.ok(await page.isHidden('#back-to-home'))
  assert.ok(await page.locator('#launch').isDisabled())
  assert.equal((await calls('mac_start')).length, 0)
  await page.reload()
  await page.waitForSelector('[data-select=game]')
}
