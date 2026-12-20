// Prepare and clear are simulated. A real shader cache must never be touched here.
import assert from 'node:assert/strict'

export async function checkPrepStatus(browser, url, mock) {
  const p = await browser.newPage({ viewport: { width: 1000, height: 710 }, reducedMotion: 'reduce' })
  const errors = []
  try {
    p.on('pageerror', e => errors.push(e.message))
    await p.route('**/*', r => r.request().url().startsWith(url) ? r.continue() : r.abort())
    await p.addInitScript(mock)
    await p.addInitScript(() => {
      localStorage.setItem('causeway.mode', 'advanced')
      localStorage.setItem('causeway.onboarded', '1')
      localStorage.setItem('causeway.welcome.v2', '1')
      localStorage.setItem('causeway.seen', JSON.stringify({ version: '0.1.0', build: 'ab-1230', names: [] }))
    })
    await p.goto(url)
    await p.waitForSelector('#tab-play')
    await p.evaluate(() => {
      const api = window.__TAURI_INTERNALS__
      const invoke = api.invoke
      window.prepared = window.cleared = 0
      api.invoke = async (cmd, args) => {
        if (cmd === 'precompile_run') {
          window.prepared++
          return { code: 0, cancelled: false, summary: 'precompile: up to date', log: 'test.log' }
        }
        if (cmd === 'clear_cache') {
          window.cleared++
          if (window.cleared === 1) throw Error('The cache is in use')
          return 42
        }
        return invoke(cmd, args)
      }
    })
    await p.click('#tab-settings')
    const show = () => p.click('#section-controls')
    const read = () => p.innerText('#prep-state')
    const clear = async count => {
      await p.click('#section-storage')
      const remove = p.locator('#cache-card [data-action="clear-cache"]')
      await remove.click()
      await remove.click()
      await p.waitForFunction(n => window.cleared === n, count)
      await show()
    }
    await show()
    await p.click('.adv-section [data-action="prep-now"]')
    await p.waitForFunction(() => window.prepared === 1 && document.querySelector('#prep-state')?.innerText.includes('up to date'))
    // Switching modes and going back cannot fabricate success for the other mode.
    const chosen = await p.locator('[data-seg="prep"][aria-pressed="true"]').getAttribute('data-val')
    await p.click('[data-seg="prep"][data-val="fast"]')
    assert.doesNotMatch(await read(), /up to date/i)
    await p.click('[data-seg="prep"][data-val="' + chosen + '"]')
    assert.match(await read(), /up to date/)
    await clear(1)
    assert.match(await read(), /up to date/)
    await clear(2)
    assert.doesNotMatch(await read(), /up to date|Shaders ready/i)
    assert.deepEqual(await p.evaluate(() => [localStorage.getItem('causeway.shadersReady'), localStorage.getItem('causeway.prepDriver')]), [null, null])
    assert.deepEqual(errors, [])
  } finally { await p.close() }
}
