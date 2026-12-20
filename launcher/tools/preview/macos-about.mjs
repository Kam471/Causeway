import assert from 'node:assert/strict'

export async function checkAbout({ page, click, text, mock, calls, fits }) {
  assert.equal(await page.locator('#setup-checklist').evaluate(el => el.hidden), false)
  assert.match(await text('#checklist-progress'), /0 of 4 steps ready/)
  assert.equal(await page.locator('#checklist-steps [data-done=false]').count(), 4)
  assert.equal(await page.locator('#checklist-steps [data-open-setup]').count(), 4)
  await fits()

  await click('[data-page=play]')
  await click('#checklist-dismiss')
  assert.equal(await page.locator('#setup-checklist').evaluate(el => el.hidden), true)
  assert.equal(await page.evaluate(() => localStorage.getItem('causeway.macChecklistDismissed')), '1')
  await click('[data-page=settings]')

  await click('#about-open')
  await page.waitForSelector('#about-dialog[open]')
  assert.equal(await text('#about-version'), 'Causeway test · aarch64')
  assert.match(await text('#about-ready'), /0 of 4 setup steps ready/)
  assert.match(await text('#about-hardware'), /16384 MiB/)
  assert.match(await text('#about-limits'), /GPU 6400 MiB.*3072 MiB.*5 workers/)
  assert.ok(await page.locator('#about-dialog').evaluate(el =>
    el.scrollWidth <= el.clientWidth + 1 && el.getBoundingClientRect().top >= 0 && el.getBoundingClientRect().bottom <= innerHeight))
  await fits()

  await page.evaluate(() => {
    window.__aboutCopied = ''
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { writeText: async value => { window.__aboutCopied = value } },
    })
  })
  await click('#about-copy')
  await page.waitForFunction(() => document.querySelector('#about-report-status').textContent === 'Copied support report.')
  assert.equal((await calls('mac_support_report')).length, 1)
  const copied = await page.evaluate(() => window.__aboutCopied)
  assert.match(copied, /Causeway support report/)
  assert.match(copied, /~\/Library/)
  assert.doesNotMatch(copied, /\/Users\//)

  await click('#about-save')
  await page.waitForFunction(() => document.querySelector('#about-report-status').textContent === 'Saved support report.')
  assert.equal((await calls('mac_support_save')).length, 1)
  await mock({ cancelReportSave: true })
  await click('#about-save')
  await page.waitForFunction(() => document.querySelector('#about-report-status').textContent === 'Save cancelled.')
  await mock({ cancelReportSave: false })

  await mock({ fail: 'mac_support_report' })
  await click('#about-copy')
  await page.waitForFunction(() => /Could not prepare/.test(document.querySelector('#about-report-status').textContent))
  assert.equal(await page.locator('#about-dialog img').count(), 0)
  await mock({ fail: null })
  await click('#about-save')
  await page.waitForFunction(() => document.querySelector('#about-report-status').textContent === 'Saved support report.')
  await mock({ fail: 'mac_support_save' })
  await click('#about-save')
  await page.waitForFunction(() => /Could not prepare/.test(document.querySelector('#about-report-status').textContent))
  assert.equal(await page.locator('#about-dialog img').count(), 0)
  await mock({ fail: null })

  await click('#about-close')
  assert.equal(await page.locator('#about-dialog').evaluate(el => el.open), false)
  await click('#about-open')
  await click('#about-show-checklist')
  assert.equal(await page.locator('#setup-checklist').evaluate(el => el.hidden), false)
  assert.equal(await page.locator('#about-dialog').evaluate(el => el.open), false)
  assert.equal(await page.evaluate(() => localStorage.getItem('causeway.macChecklistDismissed')), null)
  assert.match(await text('#checklist-progress'), /0 of 4 steps ready/)
  await click('[data-page=play]')
  assert.ok(await page.isVisible('#setup-checklist'))
  assert.equal(await page.locator('#checklist-steps [data-done=false]').count(), 4)
  await click('[data-page=settings]')
  await fits()
}
