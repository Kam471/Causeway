// Press to bind: `node --test tests/keybind.test.ts` (Node 22.18+ strips the types).

import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'

import { isKeySwitch, isTypingTarget, keyValue, mouseValue, padIgnoredWhileTyping } from '../src/keybind.ts'

test('the key switches are the text switches named _KEY', () => {
  assert.ok(isKeySwitch('LARP_WALK_KEY', 'text'))
  assert.ok(isKeySwitch('LARP_FIRST_PERSON_KEY', 'text'))
  assert.ok(!isKeySwitch('LARP_FLIGHT_KEYS', 'bool'))
  assert.ok(!isKeySwitch('LARP_WALK_KEY', 'bool'))
  // every _KEY switch in the table is a text field, so each one gets the button
  const table = readFileSync(new URL('../src/features.ts', import.meta.url), 'utf8')
  const keys = [...table.matchAll(/^\s*(LARP_\w+_KEY): \[.*\{ kind: '(\w+)'/gm)].map(m => [m[1], m[2]])
  assert.ok(keys.length >= 2)
  for (const [name, kind] of keys) assert.ok(isKeySwitch(name, kind), name)
})

test('keys are written the way the hints write them', () => {
  assert.equal(keyValue({ key: 'L', code: 'KeyL' }), 'l')
  assert.equal(keyValue({ key: 'l', code: 'KeyL' }), 'l')
  assert.equal(keyValue({ key: 'д', code: 'KeyL' }), 'l')
  assert.equal(keyValue({ key: 'F8', code: 'F8' }), 'F8')
  assert.equal(keyValue({ key: 'F12', code: 'F12' }), 'F12')
  assert.equal(keyValue({ key: '!', code: 'Digit1' }), '1')
  assert.equal(keyValue({ key: 'Enter', code: 'Enter' }), null)
  assert.equal(keyValue({ key: 'Fn', code: '' }), null)
  assert.equal(mouseValue(3), 'mouse4')
  assert.equal(mouseValue(4), 'mouse5')
  assert.equal(mouseValue(1), 'mouse3')
  assert.equal(mouseValue(0), null, 'left click cancels')
  assert.equal(mouseValue(2), null, 'right click cancels')
})

test('a pad press never types into or acts on a field', () => {
  assert.ok(isTypingTarget({ tagName: 'INPUT', type: 'text' }))
  assert.ok(isTypingTarget({ tagName: 'input', type: 'search' }))
  assert.ok(isTypingTarget({ tagName: 'INPUT' }))
  assert.ok(isTypingTarget({ tagName: 'SELECT' }))
  assert.ok(isTypingTarget({ tagName: 'TEXTAREA' }))
  assert.ok(isTypingTarget({ tagName: 'DIV', isContentEditable: true }))
  // a toggle or a button is still pressed with A
  assert.ok(!isTypingTarget({ tagName: 'INPUT', type: 'checkbox' }))
  assert.ok(!isTypingTarget({ tagName: 'BUTTON' }))
  assert.ok(!isTypingTarget(null))
  // A, Y, LB and RB are ignored in a field; B and the d-pad are not
  for (const b of [0, 3, 4, 5]) assert.ok(padIgnoredWhileTyping(b), String(b))
  for (const b of [1, 12, 13, 14, 15]) assert.ok(!padIgnoredWhileTyping(b), String(b))
})
