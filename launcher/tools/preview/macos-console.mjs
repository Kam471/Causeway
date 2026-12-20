import assert from 'node:assert/strict'

// Runs while the synthetic Play session is live and the Wine output tab shows
// six lines: one plain line, three INFO lines, one warning and one error.
export async function checkConsole({ page, click, text, fits }) {
  assert.equal(await text('#console-count-all'), '6')
  assert.equal(await text('#console-count-info'), '4')
  assert.equal(await text('#console-count-warn'), '1')
  assert.equal(await text('#console-count-error'), '1')
  assert.match(await text('#console-count'), /6 lines · 1 warning · 1 error/)
  assert.equal(await page.locator('#output .log-line').count(), 6)
  assert.equal(await page.locator('#output .log-line[data-level=error]').count(), 1)
  assert.equal(await page.locator('#output .log-line[data-level=warn]').count(), 1)
  assert.ok(await page.isChecked('#follow'))
  await fits()

  await click('[data-console-filter=error]')
  assert.equal(await page.locator('#output .log-line').count(), 1)
  assert.match(await text('#output'), /synthetic present failure/)
  assert.match(await text('#console-count'), /1 of 6 lines · 1 warning · 1 error/)
  assert.ok(!(await page.isChecked('#follow')))

  await click('[data-console-filter=warn]')
  assert.equal(await page.locator('#output .log-line').count(), 1)
  assert.match(await text('#output'), /synthetic pacing warning/)

  await click('[data-console-filter=all]')
  await page.fill('#console-search', 'PACING')
  assert.equal(await page.locator('#output .log-line').count(), 2)
  assert.equal(await page.locator('#output mark').count(), 3)
  assert.doesNotMatch(await text('#output'), /present failure/)
  await page.press('#console-search', 'Escape')
  assert.equal(await page.inputValue('#console-search'), '')
  assert.equal(await page.locator('#output .log-line').count(), 6)

  await page.locator('#output').evaluate(node => { node.scrollTop = 0 })
  await click('#console-next-error')
  assert.equal(await page.locator('#output .log-line.is-jumped').getAttribute('data-level'), 'error')
  assert.match(await text('#console-count'), /Error 1 of 1/)
  await click('#console-prev-error')
  assert.match(await text('#console-count'), /Error 1 of 1/)

  await click('[data-console-filter=error]')
  await page.evaluate(() => {
    window.__copied = ''
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { writeText: async value => { window.__copied = value } },
    })
  })
  await click('#console-copy')
  await page.waitForFunction(() => window.__copied.includes('synthetic present failure'))
  const copied = await page.evaluate(() => window.__copied)
  assert.ok(copied.includes('synthetic present failure'))
  assert.ok(!copied.includes('pacing'))
  assert.match(await text('#console-count'), /Copied 1 line/)

  await click('[data-console-filter=all]')
  assert.equal(await page.locator('#output .log-line').count(), 6)
  await fits()
}
