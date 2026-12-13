// Discord status lines: `node --test tests/discord.test.ts`.

import assert from 'node:assert/strict'
import { test } from 'node:test'

import { CUSTOM_MAX, DEFAULT_OPTS, activityKey, buildActivity, coopText, parseOpts } from '../src/discord-activity.ts'
import type { DiscordOpts, Facts } from '../src/discord-activity.ts'

const facts: Facts = { mission: 'Car Service', percent: 41.6, coop: 'join', coopLine: 'connected, 2 of 2', startedAt: 1700000000, build: 'ab-1231' }
const none: DiscordOpts = { ...DEFAULT_OPTS, mission: false, story: false, coop: false, elapsed: false, build: false, custom: '' }

test('with every option off only the fixed line shows', () => {
  assert.deepEqual(buildActivity(none, facts), { details: 'playing causeway', state: '', start: 0, smallText: '' })
})

test('each toggle adds its own field', () => {
  assert.equal(buildActivity({ ...none, mission: true }, facts).details, 'Car Service')
  assert.equal(buildActivity({ ...none, story: true }, facts).state, '42% of the story')
  assert.equal(buildActivity({ ...none, coop: true }, facts).state, 'in co-op (2 of 2)')
  assert.equal(buildActivity({ ...none, elapsed: true }, facts).start, 1700000000)
  assert.equal(buildActivity({ ...none, build: true }, facts).smallText, 'build ab-1231')
  assert.equal(buildActivity({ ...none, story: true, coop: true }, facts).state, '42% of the story · in co-op (2 of 2)')
})

test('co-op text, hosting and alone', () => {
  assert.equal(coopText('host', null), 'hosting co-op')
  assert.equal(coopText('alone', '2 of 2'), '')
  assert.equal(buildActivity({ ...none, coop: true }, { ...facts, coop: 'alone' }).state, '')
})

test('custom text replaces the state line and is capped', () => {
  const a = buildActivity({ ...none, story: true, custom: 'x'.repeat(200) }, facts)
  assert.equal(a.state.length, CUSTOM_MAX)
  assert.equal(buildActivity({ ...none, story: true, custom: 'chilling' }, facts).state, 'chilling')
  assert.equal(parseOpts(JSON.stringify({ custom: 'y'.repeat(200) })).custom.length, CUSTOM_MAX)
})

test('no friend or invite codes ever appear', () => {
  const code = 'sixm-abcd-1234-wxyz'
  const o = { ...DEFAULT_OPTS, coop: true, build: true, custom: `join me ${code}` }
  const a = buildActivity(o, { ...facts, mission: `go ${code}`, coopLine: `invite ${code} 2 of 2`, build: 'ab-1231' })
  assert.ok(!JSON.stringify(a).includes('sixm'))
  assert.ok(!JSON.stringify(a).includes('abcd'))
  assert.equal(a.state, 'join me')
  assert.equal(buildActivity({ ...o, custom: '' }, { ...facts, coopLine: `invite ${code}` }).state.includes('abcd'), false)
})

test('options parse safely and the key changes with the output', () => {
  assert.deepEqual(parseOpts(null), DEFAULT_OPTS)
  assert.deepEqual(parseOpts('not json'), DEFAULT_OPTS)
  assert.equal(parseOpts('{"showAs":"game","coop":true}').showAs, 'game')
  const a = buildActivity(DEFAULT_OPTS, facts)
  assert.equal(activityKey(a, 'causeway'), activityKey({ ...a }, 'causeway'))
  assert.notEqual(activityKey(a, 'causeway'), activityKey(a, 'game'))
})
