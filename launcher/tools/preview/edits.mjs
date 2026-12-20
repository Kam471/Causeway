import assert from 'node:assert/strict'

export async function verifyHistory(browser, url, mock) {
  const page = await browser.newPage({ viewport: { width: 820, height: 560 }, reducedMotion: 'reduce' })
  const errors = []
  page.on('pageerror', e => errors.push(e.message))
  try {
    await page.route('**/*', r => r.request().url().startsWith(url) ? r.continue() : r.abort())
    await page.addInitScript(mock)
    await page.addInitScript(() => {
      localStorage.setItem('causeway.mode', 'advanced')
      localStorage.setItem('causeway.onboarded', '1')
      localStorage.setItem('causeway.welcome.v2', '1')
      localStorage.setItem('causeway.seen', JSON.stringify({ version: '0.1.0', build: 'ab-1230', names: [] }))
    })
    await page.goto(url)
    await page.waitForSelector('#tab-play')
    await page.evaluate(async () => {
      const api = window.__TAURI_INTERNALS__
      const invoke = api.invoke
      const state = window.disk = structuredClone(await invoke('load'))
      window.writes = []
      api.invoke = async (cmd, args) => {
        if (cmd === 'set_frame_rate') {
          window.writes.push(args)
          if (args.expected !== state.frameRate) throw Error('Frame cap changed on disk')
          if (window.refuse) throw Error('File busy')
          state.frameRate = String(args.fps)
          return structuredClone(state)
        }
        if (cmd === 'load') return structuredClone(state)
        if (cmd === 'apply_settings_code') throw Error('Cap-only edits must leave switches alone')
        return invoke(cmd, args)
      }
    })
    const cap = fps => page.locator(`[data-seg="fps"][data-val="${fps}"]`).first()
    const picked = fps => page.locator(`[data-seg="fps"][data-val="${fps}"][aria-pressed="true"]`).first().waitFor()
    const undo = page.locator('[data-action="undo-last"]').first()
    const redo = page.locator('[data-action="redo-last"]').first()
    await cap(40).click()
    await picked(40)
    await cap(60).click()
    await picked(60)
    assert.match(await undo.innerText(), /2/)
    await page.keyboard.press('Control+z')
    await picked(40)
    await redo.waitFor()
    await page.click('#tab-profiles')
    const name = page.locator('#profile-name')
    await name.fill('Typing')
    await name.press('Control+z')
    assert.equal(await page.evaluate(() => window.writes.length), 3)
    await page.click('#tab-play')
    await undo.click()
    await picked(30)
    assert.match(await redo.innerText(), /2/)
    await page.keyboard.press('Control+Shift+z')
    await picked(40)
    await page.keyboard.press('Control+y')
    await picked(60)
    await page.evaluate(() => { window.refuse = true })
    await undo.click()
    await page.waitForSelector('#notice:has-text("File busy")')
    await picked(60)
    assert.match(await undo.innerText(), /2/)
    await page.evaluate(() => { window.refuse = false })
    await undo.click()
    await picked(40)
    await cap(30).click()
    await picked(30)
    assert.equal(await redo.count(), 0)
    await page.evaluate(() => { window.disk.frameRate = '60' })
    await undo.click()
    await page.waitForSelector('#notice:has-text("Frame cap changed")')
    await picked(60)
    assert.equal(await undo.count(), 0)
    assert.equal(await redo.count(), 0)
    assert.deepEqual(errors, [])
    console.log('Settings undo, redo, typing guard, failed write, branching and external cap changes passed.')
  } finally {
    await page.close()
  }
}
