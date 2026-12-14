// Discord status lines: `node --test tests/discord.test.ts`.

import assert from 'node:assert/strict'
import { test } from 'node:test'

import { CUSTOM_MAX, DEFAULT_OPTS as SHIPPED_OPTS, PRESETS, ROTATE_MS, UNLOCK_MS, activityKey, advance, applyStyle, buildActivity, buildLauncherActivity, cleanLine, coopText, newPartyId, parseOpts, scrubCodes, trackUnlock } from '../src/discord-activity.ts'
import type { DiscordOpts, Facts } from '../src/discord-activity.ts'

const PARTY = '3b1f7c2e-8d4a-4f6b-9c0d-5e7a1b2c3d4e'
const facts: Facts = {
  mission: 'Car Service',
  percent: 41.6,
  chapter: 3,
  achDone: 18,
  achTotal: 55,
  gamerscore: 1240,
  console: 'x',
  coop: 'join',
  coopLine: 'connected, 2 of 3',
  startedAt: 1700000000,
  build: 'ab-1231',
  partyId: PARTY,
  character: null,
  partner: null,
  playSeconds: null,
  unlock: null,
  now: 1700000000_000,
}
const alone: Facts = { ...facts, coop: 'alone', coopLine: null }
// the shipped default is spoiler-free; most tests below check what the lines say with spoilers on
const DEFAULT_OPTS: DiscordOpts = { ...SHIPPED_OPTS, spoilerFree: false }
const blank: DiscordOpts = { ...DEFAULT_OPTS, style: 'custom', line1: 'none', line2: 'none', time: 'hidden', badge: 'none', party: false }

test('simple preset: mode in details, no mission, time on', () => {
  const o = applyStyle(DEFAULT_OPTS, 'simple')
  const a = buildActivity(o, alone)
  assert.equal(a.details, 'In story mode')
  assert.equal(a.state, '')
  assert.equal(a.start, 1700000000)
  assert.equal(buildActivity(o, { ...facts, coop: 'host', coopLine: '2 of 3' }).details, 'Hosting co-op (2 of 3)')
  assert.ok(!JSON.stringify(a).includes('Car Service'))
})

test('story preset: mission and story percent', () => {
  const story = applyStyle(DEFAULT_OPTS, 'story')
  const a = buildActivity(story, alone)
  assert.equal(a.details, 'Car Service')
  assert.equal(a.state, 'Story 42%')
  assert.equal(a.start, 1700000000)
  assert.equal(a.smallImage, '')
  assert.equal(a.partySize, null)
})

test('full preset: achievements, badge and party in co-op', () => {
  const o = applyStyle(DEFAULT_OPTS, 'full')
  const a = buildActivity(o, facts)
  assert.equal(a.state, 'Story 42% · 18/55 achievements')
  assert.equal(a.smallImage, 'seriesx')
  assert.equal(a.smallText, 'Series X')
  assert.deepEqual(a.partySize, [2, 3])
  assert.equal(a.partyId, PARTY)
  assert.equal(buildActivity(o, alone).partySize, null)
  assert.equal(buildActivity(o, { ...alone, console: 's' }).smallImage, 'seriess')
})

test('every advanced change flips the style to custom, a style click fills the fields', () => {
  for (const patch of [{ line1: 'chapter' }, { line2: 'gamerscore' }, { time: 'hidden' }, { display: 'line1' }, { badge: 'role' }, { party: true }, { launcher: true }, { spoilerFree: true }, { text: 'hi' }] as const) {
    assert.equal(advance(applyStyle(DEFAULT_OPTS, 'full'), patch).style, 'custom')
  }
  const back = applyStyle(advance(DEFAULT_OPTS, { line1: 'chapter' }), 'simple')
  assert.equal(back.style, 'simple')
  assert.equal(back.line1, PRESETS.simple.line1)
  assert.equal(back.line2, 'none')
})

test('line sources, your text, spoiler-free, member list and badges', () => {
  const o = { ...blank, line1: 'chapter', line2: 'text', text: 'chilling' } as DiscordOpts
  const a = buildActivity(o, alone)
  assert.equal(a.details, 'Chapter 3')
  assert.equal(a.state, 'chilling')
  assert.equal(buildActivity({ ...blank, line1: 'gamerscore' }, alone).details, '1240 gamerscore')
  assert.equal(buildActivity({ ...blank, line1: 'build' }, alone).details, 'Build ab-1231')
  assert.equal(buildActivity({ ...blank, line1: 'achievements' }, alone).details, '18/55 achievements')
  assert.equal(buildActivity({ ...blank, line1: 'mission', spoilerFree: true }, alone).details, 'Chapter 3')
  assert.equal(buildActivity({ ...blank, line1: 'mission', line2: 'story', display: 'line1' }, alone).display, 2)
  assert.equal(buildActivity({ ...blank, line1: 'mission', line2: 'story', display: 'line2' }, alone).display, 1)
  assert.equal(buildActivity({ ...blank, line1: 'mission', display: 'line2' }, alone).display, 0)
  assert.equal(buildActivity({ ...blank, badge: 'role' }, { ...facts, coop: 'host' }).smallImage, 'host')
  assert.equal(buildActivity({ ...blank, badge: 'role' }, facts).smallImage, 'guest')
  assert.equal(buildActivity({ ...blank, badge: 'role' }, alone).smallImage, '')
  assert.equal(buildActivity(blank, alone).details, 'Playing Causeway')
  assert.ok(buildActivity({ ...blank, line1: 'text', text: 'x'.repeat(200) }, alone).details.length <= CUSTOM_MAX)
})

test('co-op text, hosting and alone', () => {
  assert.equal(coopText('host', null), 'Hosting co-op')
  assert.equal(coopText('alone', '2 of 2'), '')
  assert.equal(coopText('join', '2 of 2'), 'In co-op (2 of 2)')
})

test('your text is capped, with no hidden override of other lines', () => {
  const parsed = parseOpts(JSON.stringify({ ...DEFAULT_OPTS, text: 'y'.repeat(200) }))
  assert.equal(parsed.text.length, CUSTOM_MAX)
  const a = buildActivity({ ...applyStyle(DEFAULT_OPTS, 'story'), text: 'ignored' }, alone)
  assert.equal(a.state, 'Story 42%')
})

test('scrubbing: friend codes, invites, hex and base32 runs never appear in any field', () => {
  const bad = ['sixm-abcd-1234-wxyz', 'ABCD-1234', 'abcd-ef12-3456', 'discord.gg/AbCdEf', 'https://discord.com/invite/xyz', 'invite: Zq81x', '0123456789abcdef0123', 'JBSWY3DPEHPK3PXPJBSWY3DP', 'Q4ZB8MNV', '3b1f7c2e-8d4a-4f6b-9c0d-5e7a1b2c3d4e']
  for (const b of bad) {
    assert.equal(cleanLine(`join me ${b} now`, 64), 'join me now', b)
    const o = { ...blank, line1: 'text', line2: 'mission', text: `see ${b}` } as DiscordOpts
    const a = buildActivity(o, { ...facts, mission: `go ${b}`, build: b })
    assert.ok(!JSON.stringify(a).includes(b.split(/[\s/:]/).pop()!), b)
    assert.equal(a.details, 'see')
    assert.equal(a.state, 'go')
  }
  assert.equal(scrubCodes('Car Service build ab-1231 chapter 3'), 'Car Service build ab-1231 chapter 3')
  assert.equal(scrubCodes('the long con'), 'the long con')
})

test('the party id is random per session and never an invite or session code', () => {
  const id = newPartyId()
  assert.match(id, /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/)
  assert.notEqual(id, newPartyId())
  const invites = ['sixm-7k3q-h9dm-2xwp', 'Q4ZB8MNV', 'ABCD-1234', 'connected, 2 of 3']
  const o = applyStyle(DEFAULT_OPTS, 'full')
  const a = buildActivity(o, { ...facts, partyId: id, coopLine: 'invite sixm-7k3q-h9dm-2xwp 2 of 3' })
  assert.equal(a.partyId, id)
  for (const i of invites) {
    assert.notEqual(a.partyId, i)
    assert.ok(!a.partyId.includes(i))
  }
  assert.ok(!JSON.stringify(a).includes('7k3q'))
  // no party id without a party size, and none when the player turned the size off
  assert.equal(buildActivity(o, { ...facts, coopLine: 'waiting' }).partyId, '')
  assert.equal(buildActivity({ ...o, party: false }, facts).partyId, '')
})

test('launcher status only when asked, as watching', () => {
  assert.equal(buildLauncherActivity(DEFAULT_OPTS), null)
  const a = buildLauncherActivity({ ...DEFAULT_OPTS, launcher: true })!
  assert.equal(a.kind, 'watching')
  assert.equal(a.details, 'In the launcher')
  assert.equal(a.start, 0)
  assert.equal(buildActivity(DEFAULT_OPTS, alone).kind, 'playing')
  assert.equal(buildLauncherActivity({ ...DEFAULT_OPTS, launcher: true })!.state, '')
})

test('migration from the 1.1.3 shape', () => {
  const old = JSON.parse(JSON.stringify({ showAs: 'game', mission: true, story: true, coop: false, elapsed: true, build: false, custom: '' }))
  const m = parseOpts(JSON.stringify(old))
  assert.equal(m.showAs, 'game')
  assert.equal(m.style, 'story')
  assert.equal(m.line1, 'mission')
  assert.equal(m.line2, 'story')
  const c = parseOpts(JSON.stringify({ ...old, mission: false, coop: true, story: false, elapsed: false, custom: 'hello sixm-abcd-1234' }))
  assert.equal(c.style, 'custom')
  assert.equal(c.line1, 'none')
  assert.equal(c.line2, 'text')
  assert.equal(c.text, 'hello')
  assert.equal(c.time, 'hidden')
  assert.equal(parseOpts(JSON.stringify({ ...old, story: false, coop: true, custom: '' })).line2, 'coop')
  assert.equal(parseOpts(JSON.stringify({ ...old, story: false, build: true })).line2, 'build')
})

test('options parse safely and the key changes with the output', () => {
  assert.deepEqual(parseOpts(null), SHIPPED_OPTS)
  assert.deepEqual(parseOpts('not json'), SHIPPED_OPTS)
  assert.deepEqual(parseOpts('{}'), SHIPPED_OPTS)
  assert.deepEqual(parseOpts(JSON.stringify(applyStyle(DEFAULT_OPTS, 'full'))), applyStyle(DEFAULT_OPTS, 'full'))
  assert.equal(parseOpts('{"style":"bogus","line1":"nope"}').line1, DEFAULT_OPTS.line1)
  const a = buildActivity(DEFAULT_OPTS, alone)
  assert.equal(activityKey(a, 'causeway'), activityKey({ ...a }, 'causeway'))
  assert.notEqual(activityKey(a, 'causeway'), activityKey(a, 'game'))
  assert.notEqual(activityKey(a, 'causeway'), activityKey({ ...a, display: 2 }, 'causeway'))
})

const live = DEFAULT_OPTS
const T0 = 1700000000_000
const at = (min: number, f: Facts): Facts => ({ ...f, now: T0 + min * ROTATE_MS })
const coopJoin: Facts = { ...facts, coop: 'join', coopLine: '2 of 2', partner: 'Sam' }

test('live is the default for new users and keeps an existing choice', () => {
  assert.equal(DEFAULT_OPTS.style, 'live')
  assert.equal(parseOpts(null).style, 'live')
  assert.equal(parseOpts(JSON.stringify(applyStyle(DEFAULT_OPTS, 'story'))).style, 'story')
  assert.equal(parseOpts(JSON.stringify(applyStyle(DEFAULT_OPTS, 'full'))).style, 'full')
  assert.deepEqual(parseOpts(JSON.stringify(live)), live)
  // a stored live whose fields were edited by hand is custom
  assert.equal(parseOpts(JSON.stringify({ ...live, line2: 'story' })).style, 'custom')
  assert.equal(advance(live, { party: false }).style, 'custom')
  assert.equal(advance(live, { badge: 'console' }).style, 'custom')
  assert.equal(applyStyle(advance(live, { line1: 'chapter' }), 'live').line1, 'livedetails')
})

test('live details: character, partner, co-op, mission, spoiler-free', () => {
  const d = (f: Partial<Facts>, o: Partial<DiscordOpts> = {}) => buildActivity({ ...live, ...o }, { ...alone, ...f }).details
  assert.equal(d({ character: 'lucia' }), 'Playing as Lucia')
  assert.equal(d({ character: 'jason' }), 'Playing as Jason')
  assert.equal(d({ character: 'jason', coop: 'host', partner: 'Sam', coopLine: '2 of 2' }), 'Playing as Jason, with Sam')
  assert.equal(d({ character: 'jason', coop: 'host', partner: null, coopLine: '2 of 2' }), 'Playing as Jason')
  assert.equal(d({ coop: 'host', partner: null }), 'Hosting co-op')
  assert.equal(d({ coop: 'join', partner: null }), 'In co-op')
  assert.equal(d({ coop: 'join', partner: 'Sam' }), 'In co-op with Sam')
  assert.equal(d({ coop: 'host', partner: 'Sam' }), 'In co-op with Sam')
  assert.equal(d({}), 'Car Service')
  assert.equal(d({}, { spoilerFree: true }), 'Story mission')
  assert.equal(d({ mission: '' }), 'Playing Causeway')
  // a partner nickname only counts in co-op
  assert.equal(d({ partner: 'Sam' }), 'Car Service')
})

test('live details never rotate with time', () => {
  for (const f of [alone, coopJoin, { ...alone, character: 'lucia' as const }, { ...coopJoin, character: 'jason' as const }]) {
    const seen = new Set<string>()
    for (let m = 0; m < 30; m++) seen.add(buildActivity(live, at(m, { ...f, playSeconds: 367200 })).details)
    assert.equal(seen.size, 1, [...seen].join('|'))
  }
})

test('live state rotates every minute among the true items, skipping what is on the details line', () => {
  const f: Facts = { ...alone, playSeconds: 367200, startedAt: 1700000000 }
  const states = (x: Facts, n: number) => Array.from({ length: n }, (_, m) => buildActivity(live, at(m, x)).state)
  // alone: the mission is the details line, so only two items rotate
  assert.deepEqual(states(f, 5), ['Story 42% · 18/55 achievements', '102 hours played', 'Story 42% · 18/55 achievements', '102 hours played', 'Story 42% · 18/55 achievements'])
  // a character: the mission moves to the state line, first in order
  assert.deepEqual(states({ ...f, character: 'lucia' }, 4), ['Mission: Car Service', 'Story 42% · 18/55 achievements', '102 hours played', 'Mission: Car Service'])
  // items that are not true are skipped
  assert.deepEqual(states({ ...f, character: 'lucia', mission: '', playSeconds: null }, 3), ['Story 42% · 18/55 achievements', 'Story 42% · 18/55 achievements', 'Story 42% · 18/55 achievements'])
  assert.deepEqual(states({ ...f, percent: null, achDone: null, playSeconds: 3600 }, 2), ['1 hour played', '1 hour played'])
  assert.equal(buildActivity(live, { ...f, percent: null, achDone: null, playSeconds: null }).state, '')
  // inside one minute the state holds
  const a = buildActivity(live, { ...f, character: 'lucia', now: T0 + 5_000 }).state
  assert.equal(buildActivity(live, { ...f, character: 'lucia', now: T0 + ROTATE_MS - 1 }).state, a)
})

test('a fresh unlock takes the state line for two minutes, then rotation resumes', () => {
  const f: Facts = { ...alone, character: 'lucia', playSeconds: 367200, unlock: { name: 'Vice Got a Price!', at: T0 } }
  const st = (ms: number, o: DiscordOpts = live) => buildActivity(o, { ...f, now: T0 + ms }).state
  assert.equal(st(0), 'Just unlocked: Vice Got a Price!')
  assert.equal(st(UNLOCK_MS - 1), 'Just unlocked: Vice Got a Price!')
  assert.equal(st(UNLOCK_MS), '102 hours played')
  assert.equal(st(UNLOCK_MS + ROTATE_MS), 'Mission: Car Service')
  // an unlock the launcher has not seen yet (clock behind) is not shown
  assert.equal(st(-1000), 'Mission: Car Service')
  // detection: only a higher count between polls is an unlock
  assert.equal(trackUnlock(null, null, 18, 'A', 5), null)
  assert.equal(trackUnlock(18, null, 18, 'A', 5), null)
  assert.equal(trackUnlock(18, null, 17, 'A', 5), null)
  assert.deepEqual(trackUnlock(18, null, 19, 'A', 5), { name: 'A', at: 5 })
  assert.deepEqual(trackUnlock(18, { name: 'old', at: 1 }, 18, 'A', 9), { name: 'old', at: 1 })
  assert.equal(trackUnlock(18, null, 19, null, 5), null)
})

test('live spoiler-free: no mission names, achievement names or story percent', () => {
  const o = { ...live, spoilerFree: true }
  const f: Facts = { ...alone, character: 'lucia', playSeconds: 367200, unlock: { name: 'Vice Got a Price!', at: T0 } }
  assert.equal(buildActivity(o, f).state, 'Achievement unlocked')
  const seen = new Set<string>()
  for (let m = 3; m < 12; m++) {
    const a = buildActivity(o, at(m, f))
    seen.add(a.state)
    assert.ok(!/Car Service|Vice Got|story \d/.test(JSON.stringify(a)), a.state)
  }
  assert.deepEqual([...seen].sort(), ['102 hours played', '18/55 achievements'])
  assert.equal(buildActivity(o, { ...alone, unlock: null }).details, 'Story mission')
})

test('live badge and party: character, else co-op role, else none', () => {
  const b = (f: Partial<Facts>) => buildActivity(live, { ...alone, ...f })
  assert.equal(b({ character: 'jason' }).smallImage, 'jason')
  assert.equal(b({ character: 'lucia' }).smallText, 'Lucia')
  assert.equal(b({ character: 'lucia', coop: 'host', coopLine: '2 of 3' }).smallImage, 'lucia')
  assert.equal(b({ coop: 'host', coopLine: '2 of 3' }).smallImage, 'host')
  assert.equal(b({ coop: 'join', coopLine: '2 of 3' }).smallImage, 'guest')
  assert.equal(b({}).smallImage, '')
  assert.deepEqual(b({ coop: 'join', coopLine: '2 of 3' }).partySize, [2, 3])
  assert.equal(b({ coop: 'join', coopLine: '2 of 3' }).partyId, PARTY)
  assert.equal(b({}).partySize, null)
})

test('live shows the partner nickname from friend data only, and no code ever', () => {
  // no partner from friend data: no name, whatever the co-op line says
  const noFriend: Facts = { ...coopJoin, partner: null, coopLine: 'connected to sam, 2 of 2' }
  assert.equal(buildActivity(live, noFriend).details, 'In co-op')
  assert.ok(!JSON.stringify(buildActivity(live, noFriend)).includes('sam'))
  // codes in a nickname, mission, or the unlock name are cut
  const codes = ['sixm-abcd-1234-wxyz', 'ABCD-1234', 'Q4ZB8MNV', 'discord.gg/AbCdEf', '3b1f7c2e-8d4a-4f6b-9c0d-5e7a1b2c3d4e']
  for (const c of codes) {
    const tail = c.split('/').pop()!
    const f: Facts = { ...coopJoin, character: 'jason', partner: `Sam ${c}`, mission: `go ${c}`, build: c, unlock: { name: `x ${c}`, at: T0 }, partyId: newPartyId(), coopLine: `invite ${c} 2 of 2` }
    for (let m = 0; m < 4; m++) {
      const a = buildActivity(live, at(m, f))
      assert.ok(!JSON.stringify(a).includes(tail), `${c}: ${JSON.stringify(a)}`)
    }
    assert.equal(buildActivity(live, f).details, 'Playing as Jason, with Sam')
  }
  assert.ok(!JSON.stringify(buildActivity(live, coopJoin)).includes('7k3q'))
})

test('a new player is spoiler-free: no mission name until they turn it off', () => {
  assert.equal(SHIPPED_OPTS.spoilerFree, true)
  assert.equal(parseOpts(null).spoilerFree, true)
  const a = buildActivity(SHIPPED_OPTS, alone)
  assert.ok(!`${a.details} ${a.state}`.includes('Car Service'))
  // a stored choice wins over the default
  assert.equal(parseOpts(JSON.stringify({ ...SHIPPED_OPTS, spoilerFree: false })).spoilerFree, false)
})
