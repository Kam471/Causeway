// Press to bind and what's new: `node --test tests/keybind.test.ts` (Node 22.18+ strips the types).

import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'
import { installedHighlights } from '../src/whatsnew.ts'

import { isKeySwitch, isTypingTarget, keyValue, mouseValue, padIgnoredWhileTyping } from '../src/keybind.ts'
import { newsSince, readSeen, recentHighlights } from '../src/whatsnew.ts'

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

test('what is new: a new build or launcher, with the switches added since', () => {
  const was = { version: '0.1.0', build: 'ab-1226', names: ['LARP_A', 'LARP_B'] }
  assert.equal(newsSince(null, was), null, 'the first start only remembers')
  assert.equal(newsSince(was, { ...was, names: ['LARP_A', 'LARP_B', 'LARP_C'] }), null, 'same build and launcher')
  assert.deepEqual(newsSince(was, { version: '0.1.0', build: 'ab-1230', names: ['LARP_C', 'LARP_A'] }), {
    oldBuild: 'ab-1226',
    oldVersion: null,
    added: ['LARP_C'],
  })
  assert.deepEqual(newsSince(was, { ...was, version: '0.2.0' }), { oldBuild: null, oldVersion: '0.1.0', added: [] })
  assert.deepEqual(readSeen(JSON.stringify(was)), was)
  assert.equal(readSeen('{broken'), null)
  assert.equal(readSeen('{"version":1}'), null)
  assert.equal(readSeen(null), null)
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

test('the installed launcher has its own notes even with a different layer', () => {
  assert.match(installedHighlights('v2.3.0').join(' '), /Play once/)
  assert.match(installedHighlights('v2.3.0').join(' '), /Test and tune/)
  assert.doesNotMatch(installedHighlights('v2.2.2').join(' '), /measure drift/)
  assert.match(installedHighlights('v2.2.2').join(' '), /graphics files/)
  assert.doesNotMatch(installedHighlights('v2.2.1').join(' '), /output gaps/)
  assert.match(installedHighlights('v2.2.1').join(' '), /video memory/)
  assert.doesNotMatch(installedHighlights('2.2.0').join(' '), /pinned shader/)
  assert.match(installedHighlights('v2.2.0+test').join(' '), /CSV/)
  assert.doesNotMatch(installedHighlights('2.1.0').join(' '), /p11.201/)
  assert.deepEqual(installedHighlights('2.2.0-preview'), [])
  assert.deepEqual(installedHighlights('unknown'), [])
})

test('recent highlights name 1.4.5 and 1.4.4 for those versions, newest first', () => {
  const v145 = recentHighlights('1.4.5')
  assert.ok(v145.some(l => l.includes('recap')))
  assert.ok(v145.some(l => l.includes('density')))
  // the palette shipped in 1.4.6, not 1.4.5: it must not be claimed under 1.4.5
  assert.ok(!v145.some(l => l.includes('Ctrl+K')))
  assert.ok(recentHighlights('1.4.6').some(l => l.includes('Ctrl+K')))
  assert.ok(v145.some(l => l.includes('sixm p11.196')))
  assert.ok(v145.some(l => l.includes('logs export zip')))
  assert.ok(v145.some(l => l.includes('settings.ini audit')))
  const recapAt = v145.findIndex(l => l.includes('recap'))
  const zipAt = v145.findIndex(l => l.includes('logs export zip'))
  assert.ok(recapAt >= 0 && zipAt > recapAt, '1.4.5 lines before 1.4.4 lines')
  assert.ok(recentHighlights('1.4.4').some(l => l.includes('Frame Warp')))
  assert.ok(!recentHighlights('1.4.4').some(l => l.includes('recap')))
  assert.deepEqual(recentHighlights('1.3.9'), [])
  assert.deepEqual(recentHighlights('nonsense'), [])
  assert.deepEqual(recentHighlights(''), [])
})
