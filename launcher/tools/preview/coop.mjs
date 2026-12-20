import assert from 'node:assert/strict'

// No friends, sockets, clipboard, game or real profile. Use the production controls
// and an asynchronous Tauri double, including a refused write after a good invite.
export async function verifyCoop(browser, url, mock, catalog) {
  const page = await browser.newPage({ viewport: { width: 1050, height: 770 }, reducedMotion: 'reduce' })
  const errors = []
  page.on('pageerror', e => errors.push(e.message))
  page.setDefaultTimeout(5000)
  try {
    await page.route('**/*', route => route.request().url().startsWith(url) ? route.continue() : route.abort())
    await page.addInitScript(mock)
    await page.addInitScript(rows => {
      window.__MOCK_SWITCHES = rows
      for (const [name, val] of [['LARP_COOP', 'sixm-04hm-asw9-nf6y'], ['LARP_NATIVE_MODS', '1']]) {
        const row = rows.find(item => item.name === name)
        row.eff = { on: true, val: JSON.stringify(val) }
        row.overridden = true
      }
      localStorage.setItem('causeway.mode', 'advanced')
      localStorage.setItem('causeway.onboarded', '1')
      localStorage.setItem('causeway.welcome.v2', '1')
      localStorage.setItem('causeway.seen', JSON.stringify({ version: '0.1.0', build: 'ab-1230', names: [] }))
    }, catalog)
    await page.goto(url)
    await page.waitForSelector('#tab-play')
    await page.evaluate(() => {
      const api = window.__TAURI_INTERNALS__
      const invoke = api.invoke
      window.attempts = []
      window.starts = []
      api.invoke = async (cmd, args) => {
        const sw = name => window.__MOCK_SWITCHES.find(row => row.name === name)
        if (cmd === 'set_switches') {
          window.attempts.push(args.ops)
          if (window.rejectCoop) throw new Error('Could not save the invite')
          if (window.holdCoop) await new Promise(resolve => { window.releaseCoop = resolve })
          for (const op of args.ops) {
            const row = sw(op.name)
            row.overridden = true
            row.eff = { on: op.on, val: op.val ?? row.def.val }
          }
          return structuredClone(await invoke('load'))
        }
        if (cmd === 'launch') {
          window.starts.push(sw('LARP_COOP').eff.val)
          return null
        }
        return invoke(cmd, args)
      }
    })
    // Declined setup changes must stay reviewable and retryable. Editing
    // the code between preview and apply invalidates that preview.
    await page.click('#tab-profiles')
    const draft = page.locator('#setup-code')
    const read = page.locator('[data-action="read-setup"]')
    const apply = page.locator('[data-action="apply-setup"]')
    const hdr = await page.evaluate(() => window.__MOCK_SWITCHES.find(r => r.name === 'LARP_HDR').eff.on)
    const setup = 'cw1.' + Buffer.from(JSON.stringify({ v: 1, s: { LARP_HDR: !hdr } })).toString('base64url')
    await draft.fill(setup)
    await read.click()
    await apply.waitFor()
    await draft.fill(setup + 'x')
    assert.equal(await apply.count(), 0)
    await draft.fill(setup)
    await read.click()
    await page.evaluate(() => { window.rejectCoop = true })
    await apply.click()
    await page.waitForFunction(() => document.querySelector('#notice')?.textContent.includes('Could not save'))
    assert.equal(await draft.inputValue(), setup)
    assert.equal(await apply.isEnabled(), true)
    await page.evaluate(() => { window.rejectCoop = false })
    await apply.click()
    await page.waitForFunction(() => document.querySelector('#notice')?.textContent.includes('Applied'))
    assert.equal(await draft.inputValue(), '')
    assert.equal(await apply.count(), 0)
    assert.equal(await page.evaluate(() => window.attempts.length), 2)
    await page.evaluate(() => { window.attempts = [] })
    await page.click('#tab-play')
    await page.click('[data-action="home-more"]')
    await page.click('#game-multiplayer')
    const code = page.locator('#coop-code')
    const play = () => page.evaluate(() => document.querySelector('.cw-hero-play').click())
    const type = async text => {
      await code.fill(text)
      await code.press('Tab')
    }
    assert.equal(await code.inputValue(), 'sixm-04hm-asw9-nf6y')
    await page.evaluate(() => { window.rejectCoop = true })
    await page.click('[data-seg="coop"][data-val="host"]')
    await page.waitForFunction(() => document.querySelector('#notice')?.textContent.includes('Could not save'))
    assert.equal(await page.locator('[data-seg="coop"][data-val="join"]').getAttribute('aria-pressed'), 'true')
    assert.equal(await code.inputValue(), 'sixm-04hm-asw9-nf6y')
    await page.evaluate(() => { window.rejectCoop = false; window.attempts = [] })
    await type('broken invite')
    await play()
    await page.waitForSelector('#coop-code[aria-invalid=true]')
    assert.equal(await page.evaluate(() => window.starts.length), 0)
    assert.match(await page.innerText('#notice'), /one word/i)
    await page.evaluate(() => { window.rejectCoop = true })
    await type('sixm-1111-2222-3333')
    await page.waitForFunction(() => window.attempts.length === 1)
    await play()
    await page.waitForFunction(() => document.querySelector('#notice')?.textContent.includes('Finish saving'))
    assert.deepEqual(await page.evaluate(() => window.starts), [])
    await page.evaluate(() => { window.rejectCoop = false })
    await type('')
    await page.waitForFunction(() => window.attempts.length === 2)
    await play()
    assert.deepEqual(await page.evaluate(() => window.starts), [])
    await page.evaluate(() => { window.holdCoop = true })
    await type('sixm-4444-5555-6666')
    await page.waitForFunction(() => !!window.releaseCoop)
    await play()
    assert.equal(await page.evaluate(() => window.starts.length), 0)
    await page.evaluate(() => window.releaseCoop())
    await page.waitForFunction(() => window.starts.length === 1)
    assert.deepEqual(await page.evaluate(() => window.starts), ['"sixm-4444-5555-6666"'])
    assert.deepEqual(await page.evaluate(() => window.attempts.at(-1).map(op => op.name)), ['LARP_COOP', 'LARP_NATIVE_MODS'])
    assert.deepEqual(errors, [])
    console.log('Setup retry and co-op invite checks passed for invalid, rejected, empty and delayed edits.')
  } finally {
    await page.close()
  }
}
