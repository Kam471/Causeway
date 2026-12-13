// The game id map of the achievements page: `node --test tests/achievements.test.ts`.

import assert from 'node:assert/strict'
import { test } from 'node:test'

import { ACHIEVEMENTS, GAME_IDS, entryOfGameId, gameIdOfEntry } from '../src/achievements.ts'

test('the id map has the 54 game ids, 1 to 54', () => {
  const ids = Object.keys(GAME_IDS).map(Number).sort((a, b) => a - b)
  assert.equal(ids.length, 54)
  assert.deepEqual(ids, Array.from({ length: 54 }, (_, i) => i + 1))
})

test('every mapped slug is an entry of the list, none twice, the mythic one is not mapped', () => {
  const slugs = Object.values(GAME_IDS)
  const known = new Set(ACHIEVEMENTS.map(a => a.id))
  for (const s of slugs) assert.ok(known.has(s), `unknown entry ${s}`)
  assert.equal(new Set(slugs).size, slugs.length, 'a slug is mapped twice')
  const mythic = ACHIEVEMENTS.find(a => a.mythic)
  assert.ok(mythic && !slugs.includes(mythic.id))
  // 55 entries, 54 of them have a game id
  assert.equal(ACHIEVEMENTS.filter(a => !slugs.includes(a.id)).length, 1)
})

test('lookups both ways', () => {
  assert.equal(entryOfGameId(1), 'just-like-paradise')
  assert.equal(entryOfGameId('54'), 'on-the-spot')
  assert.equal(entryOfGameId(55), undefined)
  assert.equal(entryOfGameId(0), undefined)
  assert.equal(gameIdOfEntry('on-the-spot'), 54)
  assert.equal(gameIdOfEntry('vice-got-a-price'), undefined)
})
