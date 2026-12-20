// Add-ons, game file check and self-update words and rules: `node --test tests/addons.test.ts`.

import assert from 'node:assert/strict'
import { test } from 'node:test'
import { adjustments, percentage, type Options } from '../src/ultrawide-options.ts'

import { STATUS_TEXT, addonGroups, addonHint, addonState, canInstall, canRemove, formatSize, missingNeeded, percent, plainError, shouldAutoCheck } from '../src/addons-data.ts'
import type { Addon } from '../src/addons-data.ts'

const row = (id: string, status: Addon['status'], needed = true, byGame = false, optional = false): Addon => ({
  id, name: id, why: '', size: 1, status, needed, byGame, optional,
})

test('add-ons keep their places when a download completes and optional items are not warnings', () => {
  const rows = [
    row('vi-ultrawide', 'missing', false, false, true), row('variable-weather', 'installed', false),
    row('vise', 'update'), row('streamline', 'installed', false, false, true), row('sixm', 'by-game', false, true),
  ]
  const groups = () => addonGroups(rows).map(g => g.rows.map(a => a.id))
  const order = [['vise'], ['vi-ultrawide', 'streamline'], ['variable-weather', 'sixm']]
  assert.deepEqual(groups(), order)
  assert.equal(addonState(rows[0]), 'Available')
  assert.equal(addonState(row('vcredist', 'missing')), 'Missing')
  assert.equal(addonState(rows[2]), 'Update available')
  rows[0].status = 'installed'
  assert.deepEqual(groups(), order)
  assert.match(addonHint(rows[0]), /uw-options.ini/)
  assert.match(addonHint({ ...rows[0], status: 'dxgi-in-use' }), /keeps it in place/)
  assert.match(addonHint({ ...rows[0], status: 'disabled' }), /without downloading/)
  assert.deepEqual(addonGroups([]), [])
})

test('VI-Ultrawide can be restored locally and never joins bulk setup', () => {
  const off = row('vi-ultrawide', 'disabled', false, false, true)
  const clash = { ...off, status: 'dxgi-in-use' as const, removable: true }
  assert.ok(canInstall(off))
  assert.ok(!canInstall(clash))
  assert.ok(!canRemove(clash))
  assert.ok(!canInstall(row('other', 'disabled')))
  assert.deepEqual(missingNeeded([{ ...off, needed: true }, { ...off, status: 'missing', needed: true }]), [])
})

test('the status words are short and start with a capital', () => {
  for (const t of Object.values(STATUS_TEXT)) {
    assert.match(t, /^[A-Z]/)
    assert.ok(!/[–—]/.test(t))
  }
  assert.equal(STATUS_TEXT['waiting-for-hash'], 'Waiting for a verified hash')
})

test('only missing or outdated add-ons with a hash get a button, and never the game\'s own', () => {
  assert.ok(canInstall(row('a', 'missing')))
  assert.ok(canInstall(row('a', 'update')))
  assert.ok(!canInstall(row('a', 'installed')))
  assert.ok(!canInstall(row('sixm', 'different-build', true, true)))
  assert.ok(!canInstall(row('sixm', 'unverified', true, true)))
  assert.ok(!canInstall(row('a', 'waiting-for-hash')))
  assert.ok(!canInstall(row('a', 'missing', true, true)))
  const list = [row('vise', 'missing'), row('native', 'missing'), row('sixm', 'by-game', true, true), row('x', 'missing', false)]
  assert.deepEqual(missingNeeded(list).map(a => a.id), ['vise', 'native'])
  // an optional add-on (the Frame Warp runtime) can be fetched from settings, but the
  // intro's one-button install never picks it up: it is never needed
  const warp = row('frame-warp-runtime', 'missing', false, false, true)
  assert.ok(canInstall(warp))
  assert.deepEqual(missingNeeded([warp, row('vise', 'missing')]).map(a => a.id), ['vise'])
})

test('the automatic update check runs at most once a day and can be off', () => {
  const now = 10 * 86_400_000
  assert.ok(shouldAutoCheck(null, null, now))
  assert.ok(!shouldAutoCheck('0', null, now))
  assert.ok(!shouldAutoCheck('1', String(now - 3_600_000), now))
  assert.ok(shouldAutoCheck('1', String(now - 86_400_000), now))
  assert.ok(shouldAutoCheck(null, 'garbage', now))
  assert.ok(shouldAutoCheck(null, String(now + 86_400_000), now), 'a clock set back does not stop it for good')
})

test('sizes, progress and errors read plainly', () => {
  assert.equal(formatSize(3768827), '3.6 MB')
  assert.equal(formatSize(397587), '388 KB')
  assert.equal(formatSize(0), '')
  assert.equal(percent(5, 10), 50)
  assert.equal(percent(5, 0), null)
  assert.equal(percent(20, 10), 100)
  assert.equal(plainError(new Error('The Download — broke\nmore')), 'The Download, broke')
})

test('ultrawide edits touch only selected controls and keep custom precision', () => {
  const old = { safezone_min_x: '0.5625', loading_art: 'fit', fov_scale: '1.20' }
  assert.equal(percentage(old, 'safezone_min_x'), 56.25)
  assert.equal(percentage(old, 'safezone_min_y'), 93)
  assert.equal(percentage({ hud_scale: 'too large' }, 'hud_scale'), 100)
  assert.deepEqual(adjustments(old, { ...old, safezone_min_y: '' }), {})
  const draft: Options & { auto_res: string } = { auto_res: '1', fov_scale: '', safezone_min_y: '0.725', loading_art: 'fill' }
  assert.deepEqual(adjustments(old, draft), { fov_scale: '', safezone_min_y: '0.725', loading_art: 'fill' })
})
