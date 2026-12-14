// Friends page words and rules: `node --test tests/friends.test.ts`.

import assert from 'node:assert/strict'
import { test } from 'node:test'

import {
  SHARED_TEXT,
  achievementTotals,
  bestSlot,
  buildDiffers,
  canJoin,
  cleanCode,
  cleanNick,
  compareRows,
  diffFriends,
  listFromHeartbeat,
  normalizeFriendsList,
  inviteToShare,
  joinBlockText,
  plainOnlineError,
  presenceDot,
  presenceText,
  showCode,
} from '../src/friends-data.ts'
import type { FriendCard } from '../src/friends-data.ts'

const friend = (over: Partial<FriendCard> = {}): FriendCard => ({
  code: 'ABCDEFGH',
  nick: 'bob',
  online: true,
  status: 'playing',
  story_percent: 40,
  mission: 'Car Service',
  achievements_unlocked: 10,
  gamerscore: 200,
  causeway_build: 'b1',
  game_build: '1.0.2.1',
  coop_invite: 'sixm-1',
  ...over,
})

test('friend codes: 8 chars of the unambiguous base32, typed any way', () => {
  assert.equal(cleanCode('abcd-efgh'), 'ABCDEFGH')
  assert.equal(cleanCode(' abcd efgh '), 'ABCDEFGH')
  assert.equal(cleanCode('ABCDEFG0'), null)
  assert.equal(cleanCode('ABCDEFGI'), null)
  assert.equal(cleanCode('ABCDEFG'), null)
  assert.equal(showCode('ABCDEFGH'), 'ABCD-EFGH')
  assert.equal(cleanCode(showCode('23456789')), '23456789')
})

test('nicknames', () => {
  assert.equal(cleanNick('  kam '), 'kam')
  assert.equal(cleanNick('José_99'), 'José_99')
  assert.equal(cleanNick(''), null)
  assert.equal(cleanNick('<b>'), null)
  assert.equal(cleanNick('x'.repeat(25)), null)
})

test('achievement totals come from the stored marks, known ids only', () => {
  const list = [
    { id: 'a', gamerscore: 10 },
    { id: 'b', gamerscore: 20 },
    { id: 'c', gamerscore: 5 },
  ]
  const raw = JSON.stringify({ version: 1, unlocked: { a: { at: 'x' }, c: { at: 'y' }, zz: { at: 'z' } } })
  assert.deepEqual(achievementTotals(raw, list), { unlocked: 2, gamerscore: 15 })
  assert.deepEqual(achievementTotals(null, list), { unlocked: 0, gamerscore: 0 })
  assert.deepEqual(achievementTotals('{broken', list), { unlocked: 0, gamerscore: 0 })
  assert.deepEqual(achievementTotals('[1,2]', list), { unlocked: 0, gamerscore: 0 })
})

test('story is the save with the most progress', () => {
  assert.deepEqual(
    bestSlot([
      { mission: 'A', percent: 10 },
      { mission: 'B', percent: 31 },
      { mission: 'C', percent: 30 },
    ]),
    { percent: 31, mission: 'B' },
  )
  assert.equal(bestSlot([]), null)
  assert.equal(bestSlot(undefined), null)
  assert.equal(bestSlot([{ mission: 'x', percent: 250 }])?.percent, 100)
})

test('the invite is shared only while playing and hosting, and only a clean code', () => {
  assert.equal(inviteToShare(true, true, 'sixm-abcd'), 'sixm-abcd')
  assert.equal(inviteToShare(false, true, 'sixm-abcd'), '')
  assert.equal(inviteToShare(true, false, 'sixm-abcd'), '')
  assert.equal(inviteToShare(true, true, null), '')
  assert.equal(inviteToShare(true, true, 'two words'), '')
  assert.equal(inviteToShare(true, true, 'q"uote'), '')
  assert.equal(inviteToShare(true, true, 'x'.repeat(201)), '')
})

test('cards: presence words, dots, build warning and the join button', () => {
  assert.equal(presenceText(friend()), 'Playing · Car Service')
  assert.equal(presenceText(friend({ status: 'launcher' })), 'In the launcher')
  assert.equal(presenceText(friend({ status: 'offline' })), 'Offline')
  assert.equal(presenceDot('playing'), 'ok')
  assert.equal(presenceDot('offline'), 'hollow')
  assert.ok(buildDiffers('b1', 'b2'))
  assert.ok(!buildDiffers('b1', 'B1'))
  assert.ok(!buildDiffers(undefined, 'b2'))
  assert.ok(!buildDiffers('b1', ''))
  assert.ok(canJoin(friend(), false))
  assert.ok(!canJoin(friend(), true))
  assert.ok(!canJoin(friend({ coop_invite: '' }), false))
  assert.ok(!canJoin(friend({ status: 'launcher' }), false))
})

test('join blocked by causeway mismatch', () => {
  const f = friend({ causeway_build: 'b2' })
  assert.equal(canJoin(f, false, { causeway_build: 'b1', game_build: '1.0.2.1' }), false)
  assert.equal(canJoin(f, false, { causeway_build: 'b1' }), false)
  const text = joinBlockText(f, { causeway_build: 'b1', game_build: '1.0.2.1' })
  assert.equal(text, "Different Causeway build (b2). Switch to bob's build first.")
})

test('join blocked by game mismatch even when causeway matches', () => {
  const f = friend({ game_build: '2.0' })
  assert.equal(canJoin(f, false, { causeway_build: 'b1', game_build: '1.0.2.1' }), false)
  assert.equal(joinBlockText(f, { causeway_build: 'b1', game_build: '1.0.2.1' }), 'Different game build (2.0).')
})

test('causeway mismatch takes precedence when both differ', () => {
  const f = friend({ causeway_build: 'b2', game_build: '2.0' })
  assert.equal(joinBlockText(f, { causeway_build: 'b1', game_build: '1.0.2.1' }), "Different Causeway build (b2). Switch to bob's build first.")
})

test('no block when same (case/space-insensitive), missing, empty or unknown on either side', () => {
  const same = { causeway_build: 'b1', game_build: '1.0' }
  assert.equal(joinBlockText(friend({ causeway_build: ' B1 ', game_build: '1.0' }), same), null)
  assert.equal(joinBlockText(friend({ causeway_build: '', game_build: '' }), same), null)
  assert.equal(joinBlockText(friend({ causeway_build: 'b1', game_build: '1.0' }), null), null)
  assert.equal(joinBlockText(friend({ causeway_build: 'b1', game_build: '1.0' }), {}), null)
  assert.equal(joinBlockText(friend({ causeway_build: 'unknown', game_build: '1.0' }), same), null)
  assert.equal(joinBlockText(friend({ causeway_build: 'b1', game_build: 'UNKNOWN' }), same), null)
  assert.equal(buildDiffers('unknown', '1.0'), false)
  assert.equal(buildDiffers('b1', 'unknown'), false)
  assert.equal(canJoin(friend({ game_build: 'unknown' }), false, same), true)
  assert.equal(canJoin(friend({ causeway_build: 'B1', game_build: ' 1.0 ' }), false, same), true)
})

test('heartbeat-only friend (builds empty) can join; running, no invite and not playing still cannot', () => {
  const hb = listFromHeartbeat({
    friends: [{ code: 'ABCDEFGH', nick: 'bob', status: 'playing', hosting: true, story: 10, achievements: 1 }],
    requests: [],
  })!
  const f = hb.friends[0]
  assert.equal(f.causeway_build, '')
  assert.equal(f.game_build, '')
  const mine = { causeway_build: 'b1', game_build: '1.0' }
  assert.equal(canJoin(f, false, mine), true)
  assert.equal(canJoin(f, true, mine), false)
  assert.equal(canJoin(friend({ coop_invite: '' }), false, mine), false)
  assert.equal(canJoin(friend({ status: 'launcher' }), false, mine), false)
  // the block texts have no em or en dash
  for (const t of [
    joinBlockText(friend({ causeway_build: 'b2' }), mine)!,
    joinBlockText(friend({ game_build: '2.0' }), mine)!,
  ]) {
    assert.ok(!/[–—]/.test(t))
    assert.match(t, /^[A-Z]/)
  }
})

test('compare marks who leads', () => {
  const rows = compareRows({ story_percent: 50, mission: 'X', achievements_unlocked: 10, gamerscore: 100 }, friend(), 55)
  assert.deepEqual(
    rows.map(r => [r.label, r.mine, r.theirs, r.lead]),
    [
      ['Story', '50%', '40%', -1],
      ['Mission', 'X', 'Car Service', 0],
      ['Achievements', '10/55', '10/55', 0],
      ['Gamerscore', '100', '200', 1],
    ],
  )
})

test('words are short and start with a capital, no em dashes', () => {
  for (const t of [SHARED_TEXT, presenceText(friend()), plainOnlineError(new Error('No Connection — Try Again'))]) {
    assert.match(t, /^[A-Z0-9]/)
    assert.ok(!/[–—]/.test(t))
  }
  assert.ok(SHARED_TEXT.length < 200)
})

import { daysLeft, inboxLine, sendConfirmText, sentLine, usedText } from '../src/friends-data.ts'
import type { SaveItem } from '../src/friends-data.ts'

const save = (over: Partial<SaveItem> = {}): SaveItem => ({
  id: '0'.repeat(32),
  code: 'ABCDEFGH',
  nick: 'bob',
  size: 1000,
  sha256: 'a'.repeat(64),
  mission: 'Car Service',
  percent: 42,
  slot: 'SARC0015',
  created: 0,
  expires: 7 * 86_400_000,
  ...over,
})

test('save inbox lines', () => {
  assert.equal(inboxLine(save(), 0), 'bob sent you a save: Car Service, 42%, expires in 7 days')
  assert.equal(inboxLine(save(), 6 * 86_400_000 + 1), 'bob sent you a save: Car Service, 42%, expires in 1 day')
  assert.equal(inboxLine(save({ mission: '' }), 7 * 86_400_000), 'bob sent you a save: a story save, 42%, expired')
  assert.equal(sentLine(save({ nick: 'amy', percent: 100.4 }), 0), 'Sent to amy: Car Service, 100%, expires in 7 days')
  assert.equal(daysLeft(10, 0), 1)
  assert.equal(daysLeft(0, 10), 0)
})

test('save confirm and result words', () => {
  assert.equal(sendConfirmText({ slot: 'SARC0015', mission: 'Island Dreams', percent: 50 }, 'bob'), 'Send Island Dreams, 50% to bob?')
  assert.equal(sendConfirmText(null, 'bob'), 'No story save to send yet')
  const used = { backup: 'before-friend-save-1', folder: 'SARC0015~ab', mission: 'Chapter 3', percent: 69, replaced: true }
  assert.match(usedText(used, 'bob'), /took the place of your sarc0015/)
  assert.match(usedText({ ...used, replaced: false }, 'bob'), /other saves are as they were/)
  for (const t of [inboxLine(save(), 0), sendConfirmText(null, 'x'), usedText(used, 'bob')]) assert.doesNotMatch(t, /[–—]/)
})

test('an old worker reply has no summary, so no notifications', () => {
  assert.equal(listFromHeartbeat({ ok: true }), null)
  assert.equal(listFromHeartbeat(null), null)
})

test('the heartbeat summary notifies like the friends list did', () => {
  const sum = (status: string, hosting: boolean, story = 10, achievements = 1) => ({
    ok: true,
    friends: [{ code: 'ABCDEFGH', nick: 'bob', status, hosting, story, achievements }],
    requests: [],
  })
  const a = listFromHeartbeat(sum('offline', false))!
  const b = listFromHeartbeat(sum('playing', true, 20, 3))!
  assert.equal(diffFriends(null, a, 1).length, 0)
  const kinds = diffFriends(a, b, 1).map(x => x.kind).sort()
  assert.deepEqual(kinds, ['ach', 'host', 'online', 'story'])
  const withReq = { ...sum('offline', false), requests: [{ code: 'JKLMNPQR', nick: 'eve' }] }
  assert.deepEqual(diffFriends(a, listFromHeartbeat(withReq)!, 1).map(x => x.kind), ['request'])
})

test('a friends list from the network is coerced before it reaches markup', () => {
  const hostile = {
    friends: [
      {
        code: 'ABCD1234',
        nick: 'sam',
        status: 'x" onmouseover="alert(1)',
        story_percent: '<img src=x onerror=alert(1)>',
        achievements_unlocked: '9" autofocus onfocus="x',
        gamerscore: 1e12,
        mission: 42,
        causeway_build: null,
      },
      { code: 5, nick: 'no code' },
      'junk',
    ],
    incoming: [{ code: 'EFGH5678', nick: 'kim' }, { code: {}, nick: 'bad' }],
    outgoing: 'nope',
  }
  const l = normalizeFriendsList(hostile)
  assert.equal(l.friends.length, 1)
  const f = l.friends[0]
  assert.equal(f.status, 'offline')
  assert.equal(f.online, false)
  assert.equal(f.story_percent, 0)
  assert.equal(f.achievements_unlocked, 0)
  assert.equal(f.gamerscore, 10000000)
  assert.equal(f.mission, '')
  assert.equal(f.causeway_build, '')
  assert.deepEqual(l.incoming, [{ code: 'EFGH5678', nick: 'kim' }])
  assert.deepEqual(l.outgoing, [])
  assert.deepEqual(normalizeFriendsList(null), { friends: [], incoming: [], outgoing: [] })
  const ok = normalizeFriendsList({ friends: [{ code: 'A', nick: 'b', status: 'playing', story_percent: 41.6 }] }).friends[0]
  assert.equal(ok.status, 'playing')
  assert.equal(ok.online, true)
  assert.equal(ok.story_percent, 42)
})
