import assert from 'node:assert/strict'

export async function checkCache({ page, click, text, mock, calls, fits }) {
  const detail = '#cache-detail'
  await page.waitForFunction(() => /2.50 MiB in 12 files/.test(document.querySelector('#cache-detail').textContent))
  assert.equal(await text('#cache-title'), 'D3DMetal shader cache')
  const loads = (await calls('mac_cache_info')).length
  assert.ok(loads >= 1)
  await fits()

  await click('#cache-refresh')
  await page.waitForFunction(count => window.mock.calls.filter(c => c.name === 'mac_cache_info').length > count, loads)
  await page.waitForSelector('#cache-refresh:enabled')
  assert.equal((await calls('mac_cache_clear')).length, 0)

  await click('#cache-clear')
  await page.waitForSelector('#cache-dialog[open]')
  assert.match(await text('#cache-dialog-note'), /removes 2\.50 MiB.*D3DMetal cache.*saves and settings stay in place/)
  assert.ok(await page.locator('#cache-dialog').evaluate(el =>
    el.scrollWidth <= el.clientWidth + 1 && el.getBoundingClientRect().top >= 0 && el.getBoundingClientRect().bottom <= innerHeight))
  assert.equal((await calls('mac_cache_clear')).length, 0)
  await click('#cache-cancel')
  assert.equal(await page.locator('#cache-dialog').evaluate(el => el.open), false)
  assert.equal((await calls('mac_cache_clear')).length, 0)

  await click('#cache-clear')
  await click('#cache-confirm')
  await page.waitForSelector('#cache-dialog', { state: 'hidden' })
  await page.waitForSelector('#cache-clear:disabled', { state: 'attached' })
  assert.equal((await calls('mac_cache_clear')).length, 1)
  assert.match(await text('#cache-message'), /Cleared the shader cache/)
  assert.equal(await text('#cache-detail'), 'No compiled shaders cached for this profile.')
  assert.match(await text('#cache-title'), /D3DMetal shader cache/)
  await fits()

  await mock({ cache: { label: 'Wine', bytes: 2048, files: 2, special: 1 } })
  await click('#cache-refresh')
  await page.waitForFunction(() => /1 other item.*Finder/.test(document.querySelector('#cache-detail').textContent))
  assert.equal(await text('#cache-title'), 'Wine shader cache')
  assert.equal(await page.locator('#cache-clear').isEnabled(), false)

  await mock({ cache: { label: 'Wine', bytes: 2048, files: 2, special: 0 }, clearFail: true })
  await click('#cache-refresh')
  await page.waitForFunction(() => /2\.00 KiB in 2 files/.test(document.querySelector('#cache-detail').textContent))
  await click('#cache-clear')
  await click('#cache-confirm')
  await page.waitForFunction(() => /link or special file/.test(document.querySelector('#cache-dialog-status').textContent))
  assert.equal(await page.locator('#cache-dialog').evaluate(el => el.open), true)
  assert.equal(await page.locator('#cache-confirm').isEnabled(), true)
  assert.equal(await page.locator('#cache-cancel').isEnabled(), true)
  await click('#cache-cancel')
  await page.waitForFunction(() => document.querySelector('#cache-dialog-status').textContent === '')
  assert.equal((await calls('mac_cache_clear')).length, 2)
  assert.equal(await text('#cache-message'), 'Could not clear the shader cache.')
  assert.match(await text('#cache-detail'), /2\.00 KiB in 2 files/)
  assert.equal(await page.locator('#cache-clear').isEnabled(), true)
  await mock({ clearFail: false })

  await mock({ fail: 'mac_cache_info' })
  await click('#cache-refresh')
  await page.waitForSelector('#cache-refresh:enabled')
  assert.match(await text('#cache-detail'), /unavailable/)
  assert.equal(await page.locator('#cache-clear').isEnabled(), false)
  assert.equal(await page.locator('#notice').isVisible(), false)
  await mock({ fail: null })
  await click('#cache-refresh')
  await page.waitForFunction(() => /2\.00 KiB in 2 files/.test(document.querySelector('#cache-detail').textContent))

  await mock({ cache: { label: 'D3DMetal', bytes: 2621440, files: 12, special: 0 } })
  await click('#cache-refresh')
  await page.waitForFunction(() => /2\.50 MiB in 12 files/.test(document.querySelector('#cache-detail').textContent))
  await fits()
}
