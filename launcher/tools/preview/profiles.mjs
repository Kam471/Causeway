import assert from 'node:assert/strict'

// The browser bridge is synthetic. Filesystem and revision checks live in profiles.rs.
export async function verifyProfiles(browser, url, mock) {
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
      const call = api.invoke
      const state = structuredClone(await call('load'))
      const profile = state.profiles[0]
      state.profiles.push({ ...profile, name: 'City', active: false, frameRate: 40, revision: 'city-id' })
      window.edits = []
      window.reads = []
      api.invoke = async (cmd, args) => {
        if (cmd === 'profile_preview') {
          window.reads.push(args)
          if (args.name === 'daily') return new Promise(resolve => { window.late = resolve })
          if (window.stale) {
            window.stale = false
            state.profiles[1].revision = 'disk-copy'
            throw 'Settings changed on disk. Review the profile again.'
          }
          return { skipped: 1, changes: [
            { name: 'LARP_COOP', before: null, after: null },
            { name: 'LARP_<img>', before: null, after: null, inactive: true },
          ] }
        }
        if (cmd === 'load') return structuredClone(state)
        if (cmd === 'manage_profile') {
          window.edits.push(args)
          const index = state.profiles.findIndex(p => p.name === args.name)
          if (index < 0 || args.revision !== state.profiles[index].revision) throw 'Stale!'
          if (args.action === 'delete') state.profiles.splice(index, 1)
          else if (args.action.duplicate) state.profiles.push({ ...state.profiles[index], name: args.action.duplicate })
          else if (args.action.rename) {
            if (args.action.rename === 'daily') throw 'Duplicate name'
            state.profiles[index].name = args.action.rename
          }
          return structuredClone(state)
        }
        return call(cmd, args)
      }
    })
    await page.click('#tab-profiles')
    await page.keyboard.press('F5')
    await page.waitForSelector('[data-profile-details="City"]')
    const details = name => page.locator('[data-profile-details="' + name + '"]')
    const draft = page.locator('#profile-edit')
    const diff = page.locator('#profile-diff')
    await details('daily').click()
    await page.waitForFunction(() => typeof window.late === 'function')
    await details('City').click()
    await diff.locator('table').waitFor()
    await page.evaluate(() => window.late({ changes: [], skipped: 0 }))
    assert.match(await diff.innerText(), /40 FPS/)
    assert.match(await diff.innerText(), /Value hidden/)
    assert.match(await diff.innerText(), /1 unavailable switch/)
    assert.equal(await diff.locator('img').count(), 0)
    assert.deepEqual(await page.evaluate(() => window.edits), [])
    await page.click('[data-profile-rename]')
    await draft.fill('daily')
    await draft.press('Enter')
    await page.waitForFunction(() => window.edits.length === 1)
    assert.equal(await draft.inputValue(), 'daily')
    await draft.press('Escape')
    await page.click('[data-profile-duplicate]')
    assert.equal(await draft.inputValue(), 'City copy')
    await draft.press('Enter')
    await details('City copy').click()
    await page.click('[data-profile-rename]')
    await draft.fill('Night   sky')
    await page.click('[data-profile-confirm]')
    await details('Night sky').click()
    await page.click('[data-profile-delete]')
    assert.equal(await page.evaluate(() => window.edits.length), 3)
    assert.match(await page.innerText('[data-profile-delete]'), /Delete\?/)
    await page.click('[data-profile-delete]')
    await details('Night sky').waitFor({ state: 'hidden' })
    const edits = await page.evaluate(() => window.edits)
    assert.deepEqual(edits[1].action, { duplicate: 'City copy' })
    assert.deepEqual(edits[2].action, { rename: 'Night sky' })
    assert.deepEqual(edits[3], { name: 'Night sky', action: 'delete', expected: edits[1].expected, revision: 'city-id' })
    await page.evaluate(() => { window.stale = true })
    await details('City').click()
    await page.waitForFunction(() => !window.stale && !document.querySelector('#profile-review'))
    await details('City').click()
    await diff.locator('table').waitFor()
    assert.equal(await page.evaluate(() => window.reads.at(-1).revision), 'disk-copy')
    assert.equal(await page.evaluate(() => window.edits.length), 4)
    // Profile highlights bleed 10 px into the pane gutter. The scrollable
    // canvas, the review and each action still need to fit.
    for (const selector of ['#canvas', '.profile-review', '.profile-scroll', '.profile-actions']) {
      const overflow = await page.locator(selector).evaluate(e => e.scrollWidth - e.clientWidth)
      assert.ok(overflow <= 1, 'horizontal scrolling in ' + selector)
    }
    assert.deepEqual(errors, [])
    console.log('Profile review, stale reads, edit, duplicate and confirmed delete passed.')
  } finally {
    await page.close()
  }
}
