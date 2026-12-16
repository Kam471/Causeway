import assert from 'node:assert/strict'
import { test } from 'node:test'
import { favoriteRows, readFavorites, toggleFavorite } from '../src/favorites.ts'

test('only ordered, distinct switch names survive damaged or old storage', () => {
  for (const text of [null, 'broken', '{}', '"a"']) assert.deepEqual(readFavorites(text), [])
  const list = ['LARP_HDR', 'LARP_HDR', {}, null, 'friends', 'LARP_TEXT=private', 'LARP_FG']
  assert.deepEqual(readFavorites(JSON.stringify(list)), ['LARP_HDR', 'LARP_FG'])
})

test('favorites follow the active model, including missing switches and changed values', () => {
  const names = toggleFavorite(['LARP_HDR', 'LARP_MISSING'], 'LARP_FG')
  const rows = [{ name: 'LARP_FG', value: '2' }, { name: 'LARP_HDR', value: '1' }]
  assert.deepEqual(favoriteRows(names, rows), [rows[1], rows[0]])
  assert.deepEqual(favoriteRows(names, [{ name: 'LARP_FG', value: '4' }]), [{ name: 'LARP_FG', value: '4' }])
  assert.deepEqual(toggleFavorite(names, 'LARP_HDR'), ['LARP_MISSING', 'LARP_FG'])
  assert.deepEqual(toggleFavorite(names, 'LARP_TEST=secret'), names)
})
