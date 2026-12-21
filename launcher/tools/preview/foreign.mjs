import assert from 'node:assert/strict'

const FILES = [
  { path: 'bin\\dxgi.dll', kind: 'OptiScaler' },
  { path: 'bin\\ReShade64.dll', kind: 'ReShade' },
]

async function open(browser, url, mock, scenario) {
  const page = await browser.newPage({ viewport: { width: 1040, height: 700 }, reducedMotion: 'reduce' })
  const errors = []
  page.on('pageerror', e => errors.push(e.message))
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
  await page.evaluate(scenario => {
    const api = window.__TAURI_INTERNALS__
    const invoke = api.invoke
    window.foreign = { calls: [], prompt: scenario, launch: 0 }
    api.invoke = async (cmd, args) => {
      if (cmd === 'foreign_check') return window.foreign.prompt
      if (cmd === 'foreign_move') {
        window.foreign.calls.push('move')
        window.foreign.prompt = null
        return 'Moved 2 files to play\\mods-off\\test.'
      }
      if (cmd === 'foreign_keep') {
        window.foreign.calls.push('keep')
        window.foreign.prompt = null
        return 'Kept 2 files.'
      }
      if (cmd === 'precompile_run') return { code: 1, cancelled: true, summary: '', log: '' }
      if (cmd === 'launch' || cmd === 'launch_safe' || cmd === 'launch_solo' || cmd === 'launch_rejoin' || cmd === 'launch_profile') {
        window.foreign.calls.push('launch')
        window.foreign.launch++
        return null
      }
      if (cmd === 'next_start') return null
      return invoke(cmd, args)
    }
  }, scenario)
  return { page, errors }
}

export async function verifyForeignFiles(browser, url, mock) {
  // Move aside: the sheet names the tools/files, the move runs first and the game starts after it.
  {
    const { page, errors } = await open(browser, url, mock, { files: FILES, optiscaler: true })
    await page.click('.cw-hero-play')
    await page.waitForSelector('#cw-sheet:not([hidden])')
    const text = await page.innerText('#cw-sheet')
    assert.match(text, /not part of Causeway/)
    assert.match(text, /OptiScaler: bin\\dxgi\.dll/)
    assert.match(text, /ReShade: bin\\ReShade64\.dll/)
    assert.match(text, /OptiScaler can replace or hook game files/)
    assert.match(text, /Move them aside to play\\mods-off/)
    await page.click('[data-action="foreign-move"]')
    await page.waitForFunction(() => window.foreign.calls.includes('launch'))
    assert.deepEqual(await page.evaluate(() => window.foreign.calls), ['move', 'launch'])
    assert.ok(await page.isHidden('#cw-sheet'))
    assert.match(await page.innerText('#notice'), /started/i)
    assert.deepEqual(errors, [])
    await page.close()
  }
  // Keep them and play: remembers the keep choice, no move, game starts.
  {
    const { page, errors } = await open(browser, url, mock, { files: [{ path: 'bin\\winmm.dll', kind: 'Other' }], optiscaler: false })
    await page.click('.cw-hero-play')
    await page.waitForSelector('#cw-sheet:not([hidden])')
    const text = await page.innerText('#cw-sheet')
    assert.match(text, /Other loaders: bin\\winmm\.dll/)
    assert.match(text, /can cause crashes or graphics hangs/)
    await page.click('[data-action="foreign-keep"]')
    await page.waitForFunction(() => window.foreign.calls.includes('launch'))
    assert.deepEqual(await page.evaluate(() => window.foreign.calls), ['keep', 'launch'])
    assert.ok(await page.isHidden('#cw-sheet'))
    assert.deepEqual(errors, [])
    await page.close()
  }
  // Cancel (Escape): neither moves nor launches.
  {
    const { page, errors } = await open(browser, url, mock, { files: FILES, optiscaler: true })
    await page.click('.cw-hero-play')
    await page.waitForSelector('#cw-sheet:not([hidden])')
    await page.keyboard.press('Escape')
    await page.waitForFunction(() => document.querySelector('#cw-sheet').hidden)
    await page.waitForTimeout(150)
    assert.deepEqual(await page.evaluate(() => window.foreign.calls), [])
    assert.equal(await page.evaluate(() => window.foreign.launch), 0)
    assert.deepEqual(errors, [])
    await page.close()
  }
  console.log('Foreign files launch prompt checks passed.')
}
