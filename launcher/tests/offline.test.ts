// Stay offline and the what's new line: `node --test tests/offline.test.ts`.

import assert from 'node:assert/strict'
import { test } from 'node:test'

import { shouldAutoCheck } from '../src/addons-data.ts'
import { OFFLINE_TEXT, STAYING_TEXT, STAY_OFFLINE_KEY, friendsMayConnect, isUnreachable, newsSub, stayOffline } from '../src/offline-data.ts'

test('stay offline is off unless the stored value is 1', () => {
  assert.equal(STAY_OFFLINE_KEY, 'causeway.stayOffline')
  assert.equal(stayOffline(null), false)
  assert.equal(stayOffline('0'), false)
  assert.equal(stayOffline(''), false)
  assert.equal(stayOffline('1'), true)
})

test('the toggle gates all friends traffic', () => {
  assert.equal(friendsMayConnect(null), true)
  assert.equal(friendsMayConnect('0'), true)
  assert.equal(friendsMayConnect('1'), false)
})

test('the toggle gates the update check, however old the last one is', () => {
  const now = Date.now()
  assert.equal(shouldAutoCheck(null, null, now), true)
  assert.equal(shouldAutoCheck(null, null, now, '0'), true)
  assert.equal(shouldAutoCheck(null, null, now, '1'), false)
  assert.equal(shouldAutoCheck('1', String(now - 9 * 24 * 3600 * 1000), now, '1'), false)
  assert.equal(shouldAutoCheck('0', null, now, null), false)
  assert.equal(shouldAutoCheck(null, String(now - 9 * 24 * 3600 * 1000), now, null), true)
})

test('only "no connection" counts as offline; a server answer is a real error', () => {
  assert.equal(isUnreachable('no connection to the friends server'), true)
  assert.equal(isUnreachable(new Error('No connection to the friends server')), true)
  assert.equal(isUnreachable('the friends server answered 500'), false)
  assert.equal(isUnreachable('too many changes, wait a minute'), false)
  assert.equal(isUnreachable(null), false)
})

test('the offline words start with a capital, are short and have no em dash', () => {
  for (const t of [OFFLINE_TEXT, STAYING_TEXT]) {
    assert.match(t, /^[A-Z]/)
    assert.ok(!/[–—]/.test(t))
    assert.ok(t.length < 80)
  }
  assert.equal(OFFLINE_TEXT, "Offline. Friends come back when you're online")
})

test("what's new shows the first notes line, else the build text", () => {
  assert.equal(newsSub('build b1', 'Faster friends list'), 'Faster friends list')
  assert.equal(newsSub('build b1', null), 'build b1')
  assert.equal(newsSub('build b1', undefined), 'build b1')
  assert.equal(newsSub('build b1', '   \n '), 'build b1')
  assert.equal(newsSub('build b1', 'a  b\nc'), 'a b c')
  const long = newsSub('x', 'w'.repeat(200))
  assert.ok(long.length <= 90 && long.endsWith('...'))
})
