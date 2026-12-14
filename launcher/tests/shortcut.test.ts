// Desktop Quick Play shortcut messages: `node --test tests/shortcut.test.ts`.

import assert from 'node:assert/strict'
import { test } from 'node:test'

import {
  SHORTCUT_OUTCOMES,
  isShortcutOutcome,
  shortcutErrorMessage,
  shortcutOutcomeMessage,
} from '../src/shortcut-data.ts'

test('every shortcut outcome has its own plain sentence', () => {
  assert.deepEqual([...SHORTCUT_OUTCOMES], ['created', 'updated', 'removed', 'absent'])
  const messages = SHORTCUT_OUTCOMES.map(shortcutOutcomeMessage)
  assert.equal(new Set(messages).size, 4)
  for (const m of messages) {
    assert.match(m, /^[A-Z]/, m)
    assert.ok(m.endsWith('.'), m)
    assert.ok(m.includes('Causeway Quick Play'), m)
    assert.ok(!/[—–]/.test(m), m)
    assert.ok(m.length <= 80, m)
  }
  assert.match(shortcutOutcomeMessage('created'), /added to your desktop/)
  assert.match(shortcutOutcomeMessage('updated'), /already on your desktop/)
  assert.match(shortcutOutcomeMessage('removed'), /removed from your desktop/)
  assert.match(shortcutOutcomeMessage('absent'), /^No Causeway Quick Play/)
})

test('only the four backend outcomes are accepted', () => {
  for (const o of SHORTCUT_OUTCOMES) assert.equal(isShortcutOutcome(o), true)
  for (const bad of ['Created', 'updated ', '', null, undefined, 1, {}]) assert.equal(isShortcutOutcome(bad), false)
})

test('shortcut errors get a clear prefix without leaking an Error label', () => {
  assert.equal(
    shortcutErrorMessage('Another file already exists'),
    'Could not change the desktop shortcut: Another file already exists',
  )
  assert.equal(shortcutErrorMessage('Error: Access is denied'), 'Could not change the desktop shortcut: Access is denied')
  assert.equal(
    shortcutErrorMessage('Uncaught (in promise): customized shortcut'),
    'Could not change the desktop shortcut: customized shortcut',
  )
  assert.equal(shortcutErrorMessage(''), 'Could not change the desktop shortcut.')
  assert.equal(shortcutErrorMessage(undefined), 'Could not change the desktop shortcut.')
})
