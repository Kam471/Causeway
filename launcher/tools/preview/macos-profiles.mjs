import assert from 'node:assert/strict'
import { configureMac } from './macos-home.mjs'

export function mockProfiles() {
  const entries = []
  let revision = 0
  const snapshot = active => ({ ...structuredClone(active), upscaler: 'layer', backupBeforePlay: false })
  window.launchChoices = name => structuredClone(entries.find(p => p.name === name)?.options)
  window.profileName = options => entries.find(p => JSON.stringify(p.options) === JSON.stringify(snapshot(options)))?.name ?? null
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
  await click('#profile-delete')
  await click('#profile-cancel')
  assert.equal(await page.locator('#profile-picker option').count(), 2)
  await click('#profile-delete')
  await confirm()
  await page.waitForSelector('#profile-apply:enabled')
  assert.equal(await page.locator('#profile-picker option').count(), 1)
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
