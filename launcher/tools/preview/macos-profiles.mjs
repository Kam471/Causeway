import assert from 'node:assert/strict'
import { configureMac } from './macos-home.mjs'

export function mockProfiles() {
  const entries = []
  let revision = 0
  const snapshot = active => ({ ...structuredClone(active), upscaler: 'layer', backupBeforePlay: false })
  window.launchChoices = name => structuredClone(entries.find(p => p.name === name)?.options)
  window.profileName = options => entries.find(p => JSON.stringify(p.options) === JSON.stringify(snapshot(options)))?.name ?? null
  window.mockExportProfiles = () => {
    if (window.mock.cancelExport) return { saved: false, count: entries.length }
    return { saved: true, count: entries.length }
  }
  window.mockImportProfiles = (overview, expected) => {
    if (window.mock.cancelImport) return null
    if (window.mock.staleProfiles || expected !== String(revision)) throw new Error('Setup changed')
    let added = 0, skipped = 0
    for (const incoming of window.mock.importEntries ?? []) {
      const entry = structuredClone(incoming)
      const existing = entries.find(p => p.name.toLowerCase() === entry.name.toLowerCase())
      if (existing) {
        if (existing.name === entry.name && JSON.stringify(existing.options) === JSON.stringify(entry.options)) { skipped++; continue }
        throw new Error('A profile named "' + entry.name + '" already exists. Rename or delete it first, or remove it from the export.')
      }
      if (entries.length >= 24) throw new Error('Keep up to 24 profiles on this Mac. Delete some before importing.')
      entries.push(entry)
      added++
    }
    if (added > 0) revision++
    overview.active_profile = window.profileName(overview.options)
    window.mock.profileRevision = String(revision)
    return { catalog: structuredClone({ overview, revision: String(revision), entries }), added, skipped }
  }
  window.mockProfiles = (overview, request) => {
    if (request.kind === 'change') {
      if (window.mock.staleProfiles || request.expected !== String(revision)) throw new Error('Setup changed')
      const { kind, name, to } = request.operation
      const entry = entries.find(p => p.name === name)
      const next = snapshot(overview.options)
      switch (kind) {
        case 'save': entries.push({ name, options: next }); break
        case 'rename': entry.name = to; break
        case 'replace': entry.options = next; break
        case 'delete': entries.splice(entries.indexOf(entry), 1); break
        case 'duplicate': entries.push({ name: to, options: structuredClone(entry.options) }); break
        case 'apply': {
          const { backupBeforePlay, upscaler } = overview.options
          overview.options = { ...structuredClone(entry.options), backupBeforePlay, upscaler }
          break
        }
        default: throw new Error('Unexpected change')
      }
      revision++
    }
    overview.active_profile = window.profileName(overview.options)
    window.mock.profileRevision = String(revision)
    return structuredClone({ overview, revision: String(revision), entries })
  }
}

export async function checkProfiles({ page, click, text, menu, mock, calls, fits }) {
  const nav = '[data-page=profiles]'
  const play = '[data-page=play]'
  const active = selector => page.locator(selector).isEnabled()
  const title = 'Test <img src=x>'
  const confirm = async () => {
    await click('#profile-confirm')
    await page.waitForSelector('#profile-dialog', { state: 'hidden' })
  }
  await configureMac({ page, click })
  await click('[data-cap="40"]')
  await click('#profile-open')
  await page.waitForSelector('#profiles-empty')
  await fits()
  await click('#profiles-new')
  await menu('console')
  assert.ok(await page.isVisible('#profiles'))
  assert.equal(await active('#profile-confirm'), false)
  await page.fill('#profile-name', title)
  await confirm()
  await page.waitForSelector('#profile-equal')
  assert.equal(await active('#profile-apply'), false)
  assert.equal(await page.inputValue('#profile-picker'), title)
  await click(play)
  assert.equal(await text('#profile-open'), title)
  assert.equal(await page.locator('#profile-open img').count(), 0)
  await click('[data-cap="60"]')
  await click('[data-page=settings]')
  await page.selectOption('#console-model', 's')
  await click('#settings-metal')
  await click('#metal-mesh')
  await click(nav)
  await page.waitForSelector('#profile-apply:enabled')
  const review = await text('#profile-rows')
  assert.match(review, /Series SSeries X/)
  assert.match(review, /60 FPS40 FPS/)
  assert.match(review, /OffOn/)
  await fits()
  await click('#profile-try')
  await menu('game')
  assert.equal((await calls('mac_start')).length, 0)
  assert.ok(await page.isVisible('#profile-dialog'))
  await click('#profile-cancel')
  await click('#profile-apply')
  await page.waitForSelector('#profile-undo:visible')
  assert.equal(await page.inputValue('#rate'), '40')
  assert.equal(await page.inputValue('#console-model'), 'x')
  await click('#profile-undo')
  await page.waitForSelector('#profile-undo', { state: 'hidden' })
  assert.equal(await page.inputValue('#rate'), '60')
  assert.equal(await page.inputValue('#console-model'), 's')
  await click('#profile-apply')
  await click(play)
  await click('[data-cap="30"]')
  await click(nav)
  assert.ok(await page.isHidden('#profile-undo'))
  await click('#profile-duplicate')
  assert.equal(await page.inputValue('#profile-name'), title + ' copy')
  await page.fill('#profile-name', title.toUpperCase())
  assert.equal(await active('#profile-confirm'), false)
  await page.fill('#profile-name', 'Copy')
  await confirm()
  await click('#profile-rename')
  await page.fill('#profile-name', '日常')
  await confirm()
  await page.waitForFunction(() => document.querySelector('#profile-picker').value === '日常')
  await click('#profile-replace')
  await confirm()
  await page.waitForSelector('#profile-equal')
  await click('#profiles-export')
  await page.waitForFunction(() => document.querySelector('#profile-status').textContent === 'Exported 2 profiles.')
  assert.equal((await calls('mac_profiles_export')).length, 1)
  await mock({ cancelExport: true })
  await click('#profiles-export')
  await page.waitForFunction(() => document.querySelector('#profile-status').textContent === 'Export cancelled.')
  await mock({ cancelExport: false, fail: 'mac_profiles_export' })
  await click('#profiles-export')
  await page.waitForSelector('#notice')
  assert.equal(await text('#profile-status'), 'Export failed.')
  await click('#dismiss')
  await mock({ fail: null })
  const currentName = await page.inputValue('#profile-picker')
  const snapshot = await page.evaluate(name => window.launchChoices(name), currentName)
  assert.ok(snapshot)
  const beforeImport = await page.evaluate(() => window.mock.profileRevision)
  await mock({ importEntries: [
    { name: currentName, options: snapshot },
    { name: 'Portable', options: { ...snapshot, frameRate: 60 } },
  ] })
  await click('#profiles-import')
  await page.waitForFunction(() => document.querySelector('#profile-status').textContent === 'Imported 1 profile. 1 already matched.')
  assert.equal((await calls('mac_profiles_import')).at(-1).args.expected, beforeImport)
  assert.equal(await page.locator('#profile-picker option').count(), 3)
  assert.equal(await page.inputValue('#profile-picker'), currentName)
  await mock({ importEntries: [{ name: 'Portable', options: { ...snapshot, frameRate: 30 } }] })
  await click('#profiles-import')
  await page.waitForSelector('#notice')
  assert.equal(await text('#profile-status'), 'Import failed.')
  assert.match(await text('#notice'), /already exists/)
  assert.equal(await page.locator('#profile-picker option').count(), 3)
  await click('#dismiss')
  await mock({ importEntries: [] })
  await mock({ cancelImport: true })
  await click('#profiles-import')
  await page.waitForFunction(() => document.querySelector('#profile-status').textContent === 'Import cancelled.')
  await mock({ cancelImport: false })
  await mock({ fail: 'mac_profiles_import' })
  await click('#profiles-import')
  await page.waitForSelector('#notice')
  assert.equal(await text('#profile-status'), 'Import failed.')
  await click('#dismiss')
  await mock({ fail: null, staleProfiles: true, importEntries: [{ name: 'Stale', options: snapshot }] })
  await click('#profiles-import')
  await page.waitForSelector('#notice')
  assert.match(await text('#notice'), /Setup changed/)
  assert.equal(await page.locator('#profile-picker option').count(), 3)
  await click('#dismiss')
  await mock({ staleProfiles: false, importEntries: [] })
  await click('#profile-delete')
  await click('#profile-cancel')
  assert.equal(await page.locator('#profile-picker option').count(), 3)
  await click('#profile-delete')
  await confirm()
  await page.waitForSelector('#profile-apply:enabled')
  assert.equal(await page.locator('#profile-picker option').count(), 2)
  await mock({ staleProfiles: true })
  await click('#profile-apply')
  await page.waitForSelector('#notice')
  assert.equal(await page.inputValue('#rate'), '30')
  assert.ok(await page.isHidden('#profile-review'))
  await mock({ staleProfiles: false })
  await click('#retry')
  await page.waitForSelector('#profile-apply:enabled')
  assert.equal((await calls('mac_start')).length, 0)
  await click('#profile-try')
  await confirm()
  await page.waitForSelector('#console')
  const launches = await calls('mac_start')
  assert.equal(launches.length, 1)
  const expected = await page.evaluate(() => window.mock.profileRevision)
  assert.deepEqual(launches[0].args.trial, { name: title, expected })
  assert.equal(launches[0].args.action, 'play')
  assert.match(await text('#session'), /One-time profile/)
  assert.equal(await page.inputValue('#rate'), '30')
  await page.evaluate(() => window.mock.finish())
  await page.waitForSelector('#launch:enabled', { state: 'attached' })
  await click(play)
  await mock({ profilesDisabled: true })
  await menu('refresh')
  await page.waitForSelector(nav, { state: 'hidden' })
  await click('#profile-open')
  assert.ok(await page.isVisible('#console-model'))
  await page.reload()
  await page.waitForSelector('[data-select=game]')
}
