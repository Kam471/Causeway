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
      window.trialCalls = []
      window.reads = []
      window.files = []
      const graphics = { format: 'causeway-graphics-1', frameRate: 40, choices: [
        { name: 'LARP_UPSCALER_SCALE', value: '0.4' },
        { name: 'LARP_FRAME_GENERATOR', value: 'ngx' },
        { name: 'LARP_FRAME_GENERATION', value: '3' },
        { name: 'LARP_DLSS_PRESET', value: 'K' },
      ] }
      api.invoke = async (cmd, args) => {
        if (cmd === 'precompile_run' && args.trial) {
          window.trialCalls.push([cmd, args.trial])
          return { code: 0 }
        }
        if (cmd === 'launch_profile') {
          window.trialCalls.push([cmd, args.trial])
          if (window.failTrial) throw 'Settings changed on disk. Review the profile again.'
          window.trialRunning = true
          return null
        }
        if (cmd === 'launch' || cmd === 'apply_profile') {
          window.trialCalls.push([cmd, args])
          throw 'Unexpected persistent profile or ordinary launch'
        }
        if (cmd === 'export_graphics_file') {
          window.files.push(args)
          if (!args.source) return new Promise(resolve => { window.waiting = () => resolve(graphics) })
          return structuredClone(graphics)
        }
        if (cmd === 'review_graphics_file') {
          window.files.push(args)
          return { graphics, skipped: 1 }
        }
        if (cmd === 'import_graphics_file') {
          window.files.push(args)
          state.profiles.push({ ...profile, active: false, name: args.name, revision: 'new' })
          return structuredClone(state)
        }
        if (cmd === 'profile_preview') {
          window.reads.push(args)
          if (args.name === 'Shared setup') {
            return { skipped: 0, changes: [
              { name: 'LARP_FRAME_GENERATION', before: { on: true, val: '"2"' }, after: { on: true, val: '"3"' }, pinned: true },
            ] }
          }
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
        if (cmd === 'status' && window.trialRunning !== undefined) return { ...await call(cmd, args), running: window.trialRunning }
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
    assert.equal(await diff.locator('[data-profile-once]').count(), 0)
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
    await details('City').click()
    const graphics = verb => page.locator('[data-action="graphics-' + verb + '"]')
    await graphics('toggle').click()
    await graphics('export').click()
    await page.waitForFunction(() => !!window.waiting)
    await graphics('back').click()
    await page.evaluate(() => window.waiting())
    await page.selectOption('#graphics-source', 'City')
    await graphics('export').click()
    await graphics('download').waitFor()
    assert.deepEqual(await page.evaluate(() => window.files.at(-1).source), { name: 'City', revision: 'disk-copy' })
    const content = await page.innerText('#profile-files')
    assert.match(content, /40%/)
    assert.match(content, /Direct NGX/)
    const [save] = await Promise.all([page.waitForEvent('download'), graphics('download').click()])
    assert.equal(save.suggestedFilename(), 'causeway-graphics.json')
    const { readFile } = await import('node:fs/promises')
    const exported = await readFile(await save.path(), 'utf8')
    const doc = JSON.parse(exported)
    assert.equal(doc.frameRate, 40)
    assert.doesNotMatch(exported, /City|disk-copy|streamline|expected/)
    await graphics('back').click()
    const input = page.locator('#graphics-open')
    const file = { name: 'test.json', mimeType: 'application/json' }
    await input.setInputFiles({ ...file, buffer: Buffer.alloc(16385) })
    assert.equal(await page.evaluate(() => window.files.length), 2)
    const [chooser] = await Promise.all([page.waitForEvent('filechooser'), graphics('open').click()])
    await chooser.setFiles({ ...file, buffer: Buffer.from('first review discards unavailable choices') })
    const imported = page.locator('#graphics-name')
    await imported.waitFor()
    assert.match(await page.innerText('#profile-files'), /1 skipped/)
    assert.equal(await page.locator('#profile-name').count(), 0)
    for (const selector of ['#canvas', '#profile-files', '.gfx-actions', '#profile-files > .gfx-grid']) {
      assert.ok(await page.locator(selector).evaluate(e => e.scrollWidth - e.clientWidth) <= 1, selector)
    }
    await page.click('.gfx-more summary')
    assert.match(await page.innerText('.gfx-more'), /K/)
    await imported.fill('CITY')
    await imported.press('Enter')
    assert.equal(await page.evaluate(() => window.files.length), 3)
    await imported.fill('Shared setup')
    await imported.press('Enter')
    await details('Shared setup').waitFor()
    const calls = await page.evaluate(() => window.files)
    assert.equal(calls.length, 4)
    assert.equal(calls[3].name, 'Shared setup')
    assert.deepEqual(JSON.parse(calls[3].text), doc)
    await details('Shared setup').click()
    const once = page.locator('[data-profile-once="Shared setup"]')
    await once.waitFor()
    await page.evaluate(() => {
      localStorage.setItem('causeway.prepMode', 'full')
      localStorage.removeItem('causeway.shadersReady')
      window.failTrial = true
    })
    await once.click()
    await page.locator('#notice:has-text("Review the profile again")').waitFor()
    const request = await page.evaluate(() => window.reads.at(-1))
    assert.equal(request.name, 'Shared setup')
    assert.equal(request.revision, 'new')
    assert.equal(request.expectedFrameRate, '30')
    assert.equal(await page.evaluate(() => localStorage.getItem('causeway.shadersReady')), null)
    await page.evaluate(() => { window.failTrial = false })
    await once.click()
    await page.waitForFunction(() => window.trialCalls.length >= 4)
    const expected = [['precompile_run', request], ['launch_profile', request]]
    assert.deepEqual(await page.evaluate(() => window.trialCalls), [...expected, ...expected])
    assert.match(await page.innerText('#notice'), /Playing this profile once/)
    await page.locator('.cw-profile:has-text("Shared setup") .cw-tag:has-text("This run")').waitFor()
    await page.locator('.cw-profile.is-active .cw-tag:has-text("Next start")').waitFor()
    assert.deepEqual((await diff.locator('thead th').allTextContents()).slice(1), ['Next start', 'This run'])
    assert.equal(await once.count(), 0)
    assert.match(await diff.innerText(), /Playing once/)
    await page.waitForFunction(() => !document.getElementById('nav-dot-console').hidden)
    await page.evaluate(() => { window.trialRunning = false })
    await page.locator('.cw-profile.is-active .cw-tag:has-text("In use")').waitFor()
    assert.equal(await page.locator('.cw-profile .cw-tag:has-text("This run")').count(), 0)
    assert.equal(await page.locator('.cw-profile.is-active').count(), 1)
    assert.match(await page.locator('.cw-profile.is-active').innerText(), /daily/)
    assert.deepEqual(errors, [])
    console.log('Profile review, stale reads, edit, duplicate, delete and graphics file round trip passed.')
  } finally {
    await page.close()
  }
}
