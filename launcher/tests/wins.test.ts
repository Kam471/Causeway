// Status chip, safe start, support report, links, build switch and prepare shaders: `node --test tests/wins.test.ts`.

import assert from 'node:assert/strict'
import { test } from 'node:test'

import { diffFriends, mergeFeed, readFeed, FEED_MAX } from '../src/friends-data.ts'
import type { FriendCard, FriendsList } from '../src/friends-data.ts'
import {
  EtaSmoother,
  inviteLink,
  parseLink,
  pcCounts,
  pcFixState,
  prepContext,
  prepStatus,
  prepFlags,
  prepProgress,
  prepSummary,
  readPrepMode,
  rollbackFor,
  roundMinutes,
  scrubUser,
  iniAuditLines,
  iniAuditSummary,
  exportPcText,
  statusChip,
  supportReport,
  twoCrashes,
  fgLogIssue,
  fgIssueClearedBy,
  fgIssuePriority,
  fgNextIssue,
  frameWarning,
  redact,
} from '../src/wins.ts'

test('the chip folds checks, game files and the update', () => {
  assert.equal(statusChip({ checks: null, gameMismatch: null, update: false }).tone, 'wait')
  assert.deepEqual(statusChip({ checks: [{ tone: 'ok', title: 'a' }, { tone: 'info', title: 'b' }], gameMismatch: null, update: false }).text, 'PC ready')
  const one = statusChip({ checks: [{ tone: 'warn', title: 'pagefile' }], gameMismatch: null, update: false })
  assert.equal(one.tone, 'warn')
  assert.equal(one.text, '1 thing to check')
  const two = statusChip({ checks: [{ tone: 'ok', title: 'a' }], gameMismatch: null, update: true })
  assert.equal(two.text, '1 thing to check')
  const red = statusChip({ checks: [{ tone: 'warn', title: 'a' }], gameMismatch: '3 files differ', update: false })
  assert.equal(red.tone, 'bad')
  assert.equal(red.text, '2 things to fix')
  assert.match(red.detail, /Game files: 3 files differ/)
})

const run = (cleanEnd: boolean, cause = '', lines = 10) => ({ summary: { started: '2026-12-13T10:00:00', cleanEnd, cause, lines } })

test('two real crashes in a row offer safe start (killed runs do not)', () => {
  const crash = 'the graphics driver reset (a gpu crash)'
  assert.equal(twoCrashes([run(false, crash), run(false, crash)]), true)
  assert.equal(twoCrashes([run(false, ''), run(false, '')]), false)
  assert.equal(twoCrashes([run(false, crash), run(false, '')]), false)
  assert.equal(twoCrashes([run(false, crash), run(true)]), false)
  assert.equal(twoCrashes([run(false, crash)]), false)
  assert.equal(twoCrashes([run(false, crash, 0), run(false, crash)]), false)
})

test('the user name leaves every path', () => {
  assert.equal(scrubUser(String.raw`C:\Users\alex\AppData\Local\x.log`), String.raw`C:\Users\<you>\AppData\Local\x.log`)
  assert.equal(scrubUser('d:/users/Some.One/saves'), 'd:/users/<you>/saves')
  assert.equal(scrubUser(String.raw`C:\Users\<you>\x`), String.raw`C:\Users\<you>\x`)
  const r = supportReport({
    version: '0.1.0',
    build: 'ab-1230',
    gpu: 'rtx 5070 ti · driver 591.44 · 16 gb',
    ramMb: 32768,
    lastRun: { label: 'latest', cleanEnd: false, cause: 'the graphics driver reset (a gpu crash)', firstError: String.raw`open C:\Users\alex\x failed` },
    checks: [{ title: 'pagefile', tone: 'warn', detail: 'small' }],
    log: ['a', String.raw`cache C:\Users\alex\cache`],
    now: '2026-12-13 12:00',
  })
  assert.doesNotMatch(r, /alex/)
  assert.match(r, /RAM: 32 GB/)
  assert.match(r, /Ended: the graphics driver reset/)
  assert.match(r, /Last 2 lines of play.log/)
})

test('causeway links are checked like the fields', () => {
  assert.deepEqual(parseLink('causeway://add/abcd-efgh'), { kind: 'add', code: 'ABCDEFGH' })
  assert.deepEqual(parseLink('CAUSEWAY://add/K7QM4RTX/'), { kind: 'add', code: 'K7QM4RTX' })
  assert.equal(parseLink('causeway://add/abc'), null)
  assert.deepEqual(parseLink('causeway://join/sixm-7k3q-h9dm-2xwp'), { kind: 'join', invite: 'sixm-7k3q-h9dm-2xwp' })
  assert.equal(parseLink('causeway://join/host'), null)
  assert.equal(parseLink('causeway://join/a%20b'), null)
  assert.equal(parseLink('causeway://join/a%22b'), null)
  assert.equal(parseLink('https://example.com'), null)
  assert.equal(parseLink('causeway://join/%E0%A4%A'), null)
  assert.equal(inviteLink('Q4ZB8MNV'), 'causeway://add/Q4ZB-8MNV')
})

test('a friend build is switched to only through its rollback', () => {
  const rb = [{ name: 'ab-1229', path: 'p1' }, { name: 'AB-1226', path: 'p2' }]
  assert.equal(rollbackFor('ab-1226', rb)?.path, 'p2')
  assert.equal(rollbackFor('ab-1198', rb), null)
  assert.equal(rollbackFor('unknown', rb), null)
  assert.equal(rollbackFor(undefined, rb), null)
})

test('prepare shaders reads its progress lines', () => {
  assert.deepEqual(prepProgress('progress 12/90 pipelines 300'), { phase: 'pipelines', done: 12, total: 90, secs: 300 })
  assert.deepEqual(prepProgress('progress 0/0 list ?'), { phase: 'list', done: 0, total: 0, secs: null })
  assert.equal(prepProgress('progress 1/2 pipelines 3 extra'), null)
  assert.equal(prepProgress('precompile: translation key x'), null)
  assert.equal(prepProgress('precompile: translate only: 7 of 10 shader containers ready in 2 s; no pipelines made'), null)
  assert.deepEqual(prepProgress('pipelines [#####.....] 50/200  12/s  ETA 0:01:05   '), { phase: 'pipelines', done: 50, total: 200, secs: 65 })
  assert.equal(prepSummary('precompile: up to date (nothing changed since the last precompile)'), 'Shaders are up to date.')
  assert.equal(prepSummary('precompile: translate only: 1234 of 5678 shader containers ready in 2 s; no pipelines made'), 'Shaders translated only: 1,234 of 5,678 ready, 2 s. No pipelines made.')
  assert.match(prepSummary('precompile: 84482 pipelines in 218 s (388/s): 11837 compiled, 72645 already cached'), /11,837 made, 72,645 already there, 218 s/)
})

test('the time left is smoothed and rounded', () => {
  assert.equal(roundMinutes(10), 1)
  assert.equal(roundMinutes(14 * 60 + 1), 15)
  assert.equal(roundMinutes(16 * 60), 20)
  assert.equal(roundMinutes(61 * 60), 70)
  const e = new EtaSmoother()
  assert.equal(e.text(0), 'Working out the time left')
  e.push(30, 0)
  assert.equal(e.text(0), 'Under a minute left')
  assert.equal(e.text(40_000), 'Under a minute left')
  const f = new EtaSmoother()
  f.push(10 * 60, 0)
  assert.equal(f.text(0), 'About 10 min left')
  // one step up is held, two steps up is shown
  f.push(11 * 60 + 30, 1000)
  assert.equal(f.text(1000), 'About 10 min left')
  const g = new EtaSmoother()
  g.push(5000, 0)
  assert.equal(g.text(0), 'About 1 h 30 min left')
  assert.equal(readPrepMode('on'), 'full')
  assert.equal(readPrepMode('full'), 'full')
  assert.equal(readPrepMode('balanced'), 'balanced')
  assert.equal(readPrepMode('fast'), 'fast')
  assert.equal(readPrepMode('auto'), 'auto')
  assert.equal(readPrepMode('off'), 'off')
  assert.equal(readPrepMode('nonsense'), 'auto')
  assert.equal(readPrepMode(null), 'auto')
  assert.deepEqual(prepFlags('auto', 'ab-1230', 'ab-1229'), { ifNeeded: true, usedOnly: true, translateOnly: false })
  assert.deepEqual(prepFlags('auto', 'ab-1230', 'ab-1230'), { ifNeeded: true, usedOnly: false, translateOnly: false })
  assert.deepEqual(prepFlags('fast', 'ab-1230', 'ab-1230'), { ifNeeded: true, usedOnly: false, translateOnly: true })
  assert.deepEqual(prepFlags('balanced', 'ab-1230', 'ab-1230'), { ifNeeded: true, usedOnly: true, translateOnly: false })
  assert.deepEqual(prepFlags('full', 'ab-1230', 'ab-1229'), { ifNeeded: true, usedOnly: false, translateOnly: false })
  assert.equal(prepFlags('off', 'ab-1230', null), null)
})

const card = (o: Partial<FriendCard>): FriendCard => ({
  code: 'K7QM4RTX',
  nick: 'mara',
  online: false,
  status: 'offline',
  story_percent: 40,
  mission: '',
  achievements_unlocked: 10,
  gamerscore: 0,
  causeway_build: 'ab-1230',
  game_build: '',
  coop_invite: '',
  ...o,
})
const list = (friends: FriendCard[], incoming: { code: string; nick: string }[] = []): FriendsList => ({ friends, incoming, outgoing: [] })

test('the feed comes from two list replies', () => {
  const a = list([card({})])
  assert.deepEqual(diffFriends(null, a, 1), [])
  const b = list([card({ status: 'playing', online: true, story_percent: 46, achievements_unlocked: 13, coop_invite: 'sixm-x' })], [{ code: 'P3HWN8ZD', nick: 'jules' }])
  const got = diffFriends(a, b, 5).map(x => x.text)
  assert.deepEqual(got, ['mara is online', 'mara reached 46% story', 'mara unlocked 3 achievements', 'mara is hosting co-op', 'jules wants to be friends'])
  const feed = mergeFeed([], diffFriends(a, b, 5))
  assert.deepEqual(feed.map(x => x.kind), ['story', 'ach', 'host'])
  const many = Array.from({ length: 60 }, (_, i) => ({ at: i, code: 'x', nick: 'x', kind: 'story' as const, text: `t${i}` }))
  assert.equal(mergeFeed([], many).length, FEED_MAX)
  assert.equal(readFeed(JSON.stringify(many)).length, FEED_MAX)
  assert.deepEqual(readFeed('nope'), [])
})

test('the report hides names, codes and invites', () => {
  const r = supportReport({
    version: '0.1.0', build: 'ab-1230', gpu: '', ramMb: null, lastRun: null, checks: null,
    log: ['mara joined K7QM-4RTX', 'invite sixm-7k3q-h9dm-2xwp', '$env:LARP_COOP = "abc123"', '$env:LARP_COOP = "host"', 'nick sunny here', '$env:LARP_COOP_NAME = "Old Pal"', 'at LARP_COOP_NAME=Other99 ok'],
    now: 'x', secrets: ['sunny', 'mara'],
  })
  // Old Pal / Other99 are in no secret list (the switch off, or the name since
  // changed): the LARP_COOP_NAME= shape alone masks them, like rig.rs
  assert.doesNotMatch(r, /mara|K7QM|7k3q|abc123|sunny|Old Pal|Other99/)
  assert.match(r, /LARP_COOP = "host"/)
  assert.match(r, /LARP_COOP_NAME = <hidden>/)
})

test('redact matches secrets and friend codes in any case', () => {
  // parity with rig.rs scrub_for_export: another-case spellings in a raw log line go too
  const out = redact('SUNNY here, sunny too, Sunny Secret; codes k7qm-4rtx and K7qM-4RtX', ['sunny', 'Sunny Secret'])
  assert.doesNotMatch(out.toLowerCase(), /sunny/)
  assert.doesNotMatch(out.toLowerCase(), /k7qm|4rtx/)
  assert.ok(out.includes('<hidden>'))
  // a secret full of regex characters matches literally, not as a pattern
  const dotted = redact('the value a.b*c here and aXbYc there', ['a.b*c'])
  assert.ok(!dotted.includes('a.b*c'))
  assert.ok(dotted.includes('aXbYc'))
})

test('settings.ini audit lines: unknown, risky gated on VRAM, bulk', () => {
  assert.equal(iniAuditSummary({ unknownKeys: [], riskyUntested: [], untestedCount: 0 }, true), '')
  assert.equal(iniAuditSummary(null, true), '')
  // unknown keys show on any card
  const unk = iniAuditSummary({ unknownKeys: ['fog_mode', 'weather_fix'], riskyUntested: [], untestedCount: 0 }, false)
  assert.match(unk, /keys this launcher does not know \(2\): fog_mode, weather_fix/)
  assert.match(unk, /Nothing was changed/)
  // risky lines wait for the VRAM half of the low-tier gate (off and unknown fail open)
  const risky = { unknownKeys: [], riskyUntested: ['people_texture_limit'], untestedCount: 1 }
  assert.equal(iniAuditSummary(risky, false), '')
  assert.match(iniAuditSummary(risky, true), /1 risky texture\/video-memory settings for this 8 GB card: people_texture_limit/)
  assert.match(iniAuditSummary({ ...risky, riskyUntested: ['people_texture_limit', 'texture_distance_distant'] }, true, 6), /for this 6 GB card/)
  // a bulk dump flags even on a big card, when nothing else shows
  assert.match(iniAuditSummary({ unknownKeys: [], riskyUntested: [], untestedCount: 12 }, false), /12 non-default \[untested\] settings/)
  assert.deepEqual(iniAuditLines({ unknownKeys: [], riskyUntested: [], untestedCount: 3 }, true), [])
})

test('export pc text: existing data only, secrets and profile scrubbed', () => {
  const pc = exportPcText({
    now: '2026-12-14 10:15',
    version: '1.4.3',
    build: 'ab-9999',
    gpu: 'rtx 5070 ti · driver 591.44 · 16 gb',
    detected: {
      gpu: { name: 'NVIDIA GeForce RTX 5070 Ti', vendor: 'nvidia', vramMb: 16303, series: 'rtx50' },
      cores: 8, threads: 16, ramMb: 32768, width: 3840, height: 2160, refresh: 144,
    },
    checks: [{ title: 'pagefile', tone: 'warn', detail: 'small for C:\\Users\\alex' }],
    lastRun: { label: 'latest', cleanEnd: false, cause: 'the graphics driver reset', firstError: 'boom sunny-secret', warns: 2, errors: 1, freezes: 3, fps: 87.6 },
    iniAudit: { unknown: 2, risky: 1, untested: 4 },
    secrets: ['sunny-secret'],
    profile: String.raw`D:\Profiles\alex`,
  })
  assert.match(pc, /Detected GPU: NVIDIA GeForce RTX 5070 Ti \(nvidia, rtx50, 16303 MB VRAM\)/)
  assert.match(pc, /CPU: 8 cores, 16 threads/)
  assert.match(pc, /RAM: 32768 MB/)
  assert.match(pc, /Screen: 3840x2160 @ 144 Hz/)
  assert.match(pc, /warn pagefile: small for C:\\Users\\<you>/)
  assert.match(pc, /Warnings: 2, errors: 1, freezes: 3, fps: 88/)
  assert.match(pc, /settings\.ini audit: 2 unknown keys, 1 risky overrides, 4 non-default/)
  assert.doesNotMatch(pc, /sunny-secret|alex/)
  assert.equal(scrubUser(String.raw`cache D:\Profiles\alex\pso`, String.raw`D:\Profiles\alex`), String.raw`cache %USERPROFILE%\pso`)
})
test('pc setup: recommended and optional counts, and what waits for a restart', () => {
  type C = { id: string; tone: 'ok' | 'warn' | 'bad' | 'info'; fix: string | null; reboot: boolean }
  const checks: C[] = [
    { id: 'hags', tone: 'warn', fix: 'Turn on', reboot: true },
    { id: 'pagefile', tone: 'bad', fix: 'Grow', reboot: false },
    { id: 'driver', tone: 'warn', fix: null, reboot: false },
    { id: 'defender', tone: 'info', fix: 'Add exclusion', reboot: false },
    { id: 'disk', tone: 'ok', fix: null, reboot: false },
  ]
  const ids = (l: C[]) => l.map(c => c.id)
  const none = pcCounts(checks, new Map())
  assert.deepEqual(ids(none.todo), ['hags', 'pagefile', 'driver'])
  // the primary button runs the recommended fixes only, never the optional one
  assert.deepEqual(ids(none.recommended), ['hags', 'pagefile'])
  assert.deepEqual(ids(none.optional), ['defender'])
  assert.deepEqual(none.restart, [])
  // a blocked fix (the nvidia profile while the game runs) is not counted
  assert.deepEqual(ids(pcCounts(checks, new Map(), c => c.id === 'pagefile').recommended), ['hags'])

  // hags fixed but the recheck still says warn: it waits for a restart, no button, not counted
  const fixed = new Map([
    ['hags', { ok: true, text: 'on' }],
    ['pagefile', { ok: true, text: 'grown' }],
  ])
  const after = pcCounts(checks, fixed)
  assert.deepEqual(ids(after.restart), ['hags'])
  assert.deepEqual(ids(after.recommended), ['pagefile'])
  assert.equal(pcFixState(checks[0], fixed.get('hags')), 'restart')
  // a fix without a restart that the recheck disagrees with: no tick, the button comes back
  assert.equal(pcFixState(checks[1], fixed.get('pagefile')), null)
  assert.equal(pcFixState({ ...checks[1], tone: 'ok' }, fixed.get('pagefile')), 'fixed')
  assert.equal(pcFixState(checks[1], { ok: false, text: 'denied' }), 'failed')
  assert.equal(pcFixState(checks[1], undefined), null)
  // Defender is informational and cannot be read back without admin: a successful fix counts as fixed
  const def = new Map([['defender', { ok: true, text: 'excluded' }]])
  assert.equal(pcFixState(checks[3], def.get('defender')), 'fixed')
  assert.deepEqual(ids(pcCounts(checks, def).optional), [])
  assert.equal(pcFixState(checks[3], { ok: false, text: 'denied' }), 'failed')
  // once windows restarted the check is fine: nothing waits any more
  assert.deepEqual(pcCounts([{ ...checks[0], tone: 'ok' }], fixed).restart, [])
})

test('generation advice distinguishes focus, budget and switch-off messages', () => {
  assert.match(frameWarning('oneframe'), /focus/)
  assert.match(frameWarning('budget'), /result 39/)
  assert.match(frameWarning('off'), /resumes/)
})

test('FG warning: reads the live failure lines from play.log', () => {
  // the HDR10 line is a live one-frame-per-present failure, not proof HDR10+Streamline always fails
  assert.equal(fgLogIssue('WARN larp_gpu::dlssfg: DLSS frame generation: an HDR10 picture (R10G10B10A2 in the HDR10 colour space) has shown one frame a present in every Streamline run on this rig'), 'oneframe')
  assert.equal(fgLogIssue("WARN larp_gpu::dlssfg: DLSS frame generation: still off after 10 s of world frames (Streamline did not switch DLSS-G on, result 39 (the card's memory is over Streamline's budget))"), 'budget')
  assert.equal(fgLogIssue('WARN larp_gpu::dlssfg: DLSS frame generation: showed one frame a present that long; switched off to be switched on again'), 'off')
  assert.equal(fgLogIssue('INFO larp_gpu::dlssfg: DLSS frame generation: running status=0x0 presented_each=1'), null)
  assert.equal(fgLogIssue('INFO larp_gpu::host::meter: 29.1 fps'), null)
})

test('FG warning: budget outranks off, which outranks oneframe, and nothing lower replaces a higher issue', () => {
  assert.ok(fgIssuePriority('budget') > fgIssuePriority('off'))
  assert.ok(fgIssuePriority('off') > fgIssuePriority('oneframe'))
  assert.ok(fgIssuePriority('oneframe') > fgIssuePriority(null))
  const oneframe = 'WARN x: DLSS frame generation: an HDR10 picture has shown one frame a present'
  const budget = 'WARN x: DLSS frame generation: still off after 10 s of world frames (result 39)'
  const off = 'WARN x: DLSS frame generation: showed one frame a present that long; switched off'
  assert.equal(fgNextIssue(null, oneframe), 'oneframe')
  assert.equal(fgNextIssue('oneframe', budget), 'budget')
  assert.equal(fgNextIssue('budget', oneframe), 'budget')
  assert.equal(fgNextIssue('budget', off), 'budget')
  assert.equal(fgNextIssue('off', oneframe), 'off')
  assert.equal(fgNextIssue('oneframe', off), 'off')
  assert.equal(fgNextIssue('budget', 'INFO x: something else'), 'budget')
})

test('FG warning: a generating running line clears a sticky issue, a one-frame running line does not', () => {
  const generating = 'INFO larp_gpu::dlssfg: DLSS frame generation: running status=0x0 presented_each=4'
  const oneFrame = 'INFO larp_gpu::dlssfg: DLSS frame generation: running status=0x0 presented_each=1'
  assert.equal(fgIssueClearedBy(generating), true)
  assert.equal(fgIssueClearedBy(oneFrame), false)
  assert.equal(fgIssueClearedBy('INFO x: presented_each=4'), false)
  assert.equal(fgNextIssue('budget', generating), null)
  assert.equal(fgNextIssue('oneframe', generating), null)
  assert.equal(fgNextIssue('budget', oneFrame), 'budget')
  assert.equal(fgNextIssue(null, generating), null)
})

test('a shader result belongs to one launch setup and does not outlive a clear', () => {
  const src = {
    paths: { root: 'example', src: 'daily', exe: 'layer' }, build: 'build-a',
    reviewKey: 'options', frameRate: '40', seriesS: false, iniShadows: { stamp: 'aa' },
  }
  const origin = prepContext(src, 'auto', 'driver')
  const status = (key: string) => prepStatus('Ready', origin, key, src.build)
  assert.equal(status(origin), 'Ready')
  for (const change of [
    { paths: { ...src.paths, root: 'other' } }, { build: 'build-b' }, { frameRate: '30' },
    { seriesS: true }, { reviewKey: 'changed' }, { iniShadows: { stamp: 'bb' } },
  ]) {
    assert.notEqual(status(prepContext({ ...src, ...change }, 'auto', 'driver')), 'Ready')
  }
  assert.notEqual(status(prepContext(src, 'fast', 'driver')), 'Ready')
  assert.notEqual(status(prepContext(src, 'auto', 'updated')), 'Ready')
  assert.doesNotMatch(prepStatus('Ready', '', origin, null), /Ready/)
  assert.doesNotMatch(prepStatus('Ready', '', '', src.build), /Ready/)
})
