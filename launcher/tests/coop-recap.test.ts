// Co-op recap formatting/checklist/copy text: node --test tests/coop-recap.test.ts.

import assert from 'node:assert/strict'
import { test } from 'node:test'

import {
  coopModeLabel,
  coopSixmInstallItem,
  coopReadinessChecklist,
  coopRecapCanCopy,
  coopRecapCardState,
  coopRecapChip,
  coopRecapLines,
  coopRecapSummaryText,
  coopRejoinText,
} from '../src/coop-recap.ts'
import type { CoopRecap } from '../src/coop-recap.ts'

function base(over: Partial<CoopRecap> = {}): CoopRecap {
  return {
    exists: true, mode: 'host', phase: 'ready', outcome: 'ready', when: '2026-01-02T10:05:00',
    crashExitCode: null, crashAgeSecs: null, rejoinSecondsLeft: null,
    hasInvite: true, hasFriendCode: false, statusKind: 'ready', statusBlocked: false,
    firewallAllowed: true, sdl3Found: true, sixmReady: true, buildChecked: true,
    joins: 2, leaves: 1, playersMax: 2, serverWarns: 0, serverErrors: 0,
    serverLines: 9, serverListening: true, sixmPinned: 'p11.199', sixmBuild: 194, sixmInstallStatus: 'pinned', sixmUiRaw: false,
    ...over,
  }
}

test('no recap yet reads the files; no session is calm', () => {
  assert.deepEqual(coopRecapChip(null), { tone: 'wait', text: 'Reading co-op files' })
  assert.equal(coopRecapChip(base({ exists: false, outcome: 'none' })).text, 'No co-op session yet')
  assert.match(coopRecapLines(null)[0], /Reading/)
  assert.match(coopRecapLines(base({ exists: false, outcome: 'none' }))[0], /No co-op session recorded yet/)
  assert.equal(coopRejoinText(null), null)
})

test('a failed load has its own face, never perpetual Reading', () => {
  assert.equal(coopRecapCardState(null, false), 'loading')
  assert.equal(coopRecapCardState(null, true), 'failed')
  assert.equal(coopRecapCardState(base(), false), 'ready')
  assert.equal(coopRecapCardState(base(), true), 'ready')
  assert.deepEqual(coopRecapChip(null, true), { tone: 'bad', text: "Couldn't read co-op files" })
  assert.equal(coopRecapChip(null).text, 'Reading co-op files')
  assert.match(coopRecapLines(null, true)[0], /Couldn't read the co-op files\. Refresh/)
  assert.match(coopRecapLines(null)[0], /Reading/)
  // with a recap in hand the failed flag changes nothing
  assert.match(coopRecapLines(base(), true)[0], /Mode: Hosting/)
  assert.match(coopRecapSummaryText(null, [], true), /Couldn't read/)
})

test('copy is only enabled with a real recap in hand', () => {
  assert.equal(coopRecapCanCopy(null), false)
  assert.equal(coopRecapCanCopy(base({ exists: false, outcome: 'none' })), false)
  assert.equal(coopRecapCanCopy(base()), true)
})

test('outcome chips and mode labels', () => {
  assert.equal(coopRecapChip(base({ outcome: 'crashed', crashExitCode: -5 })).text, 'Crashed (exit -5)')
  assert.equal(coopRecapChip(base({ outcome: 'crashed' })).text, 'Crashed')
  assert.equal(coopRecapChip(base({ outcome: 'crashed' })).tone, 'bad')
  assert.equal(coopRecapChip(base({ outcome: 'blocked' })).text, 'Did not connect')
  assert.equal(coopRecapChip(base({ outcome: 'ready' })).text, 'Was ready')
  assert.equal(coopRecapChip(base({ outcome: 'waiting', statusKind: 'joining' })).text, 'Joining...')
  assert.equal(coopRecapChip(base({ outcome: 'waiting', statusKind: 'hosting' })).text, 'Waiting to be ready')
  assert.equal(coopRecapChip(base({ outcome: 'unknown' })).tone, 'info')
  assert.equal(coopModeLabel('host'), 'Hosting')
  assert.equal(coopModeLabel('join'), 'Joining a friend')
  assert.equal(coopModeLabel('rejoin'), 'Rejoining a friend')
  assert.equal(coopModeLabel('off'), 'Play alone')
  assert.equal(coopModeLabel('whatever'), 'Play alone')
})

test('the rejoin window counts down and then ends', () => {
  assert.equal(coopRejoinText(base({ outcome: 'crashed', rejoinSecondsLeft: 480 })), 'Rejoin window: about 8 min left of 15 min.')
  assert.equal(coopRejoinText(base({ outcome: 'crashed', rejoinSecondsLeft: 0 })), 'The 15-minute rejoin window has ended.')
  assert.equal(coopRejoinText(base({ outcome: 'ready', rejoinSecondsLeft: 480 })), null)
  assert.equal(coopRejoinText(base({ outcome: 'crashed', rejoinSecondsLeft: null })), null)
})

test('lines carry mode, outcome, counts and the pinned build, never a code', () => {
  const lines = coopRecapLines(base())
  assert.ok(lines.includes('Mode: Hosting'))
  assert.ok(lines.some(l => l.startsWith('Outcome: Was ready')))
  assert.ok(lines.some(l => /\d+ [A-Z][a-z]{2} \d{2}:\d{2}/.test(l) && l.startsWith('When:')))
  assert.ok(lines.some(l => l.includes('Server log: 2 joins, 1 leave, up to 2 playing')))
  assert.ok(lines.some(l => l.includes('Invite code: on file (not shown here)')))
  assert.ok(lines.some(l => l.includes('sixm: p11.199 pinned build installed (build 194)')))

  const warns = coopRecapLines(base({ serverWarns: 1, serverErrors: 3 }))
  assert.ok(warns.some(l => l.includes('1 warning') && l.includes('3 errors')))

  const crashed = coopRecapLines(base({ outcome: 'crashed', phase: 'crashed', crashExitCode: 42, rejoinSecondsLeft: 60, hasInvite: false }))
  assert.ok(crashed.some(l => l.includes('Rejoin window: about 1 min left')))
  assert.ok(crashed.some(l => l.includes('Invite code: none on file')))
})

test('the checklist covers firewall, UDP 30120, SDL3/DualSense and the save backup', () => {
  const host = coopReadinessChecklist(base(), 'host')
  const texts = host.map(i => i.text)
  assert.ok(texts.some(t => t.includes('sixm p11.199')))
  assert.ok(texts.some(t => t.includes('UDP 30120') && t.includes('UPnP')))
  assert.ok(texts.some(t => t.includes('Firewall: sixm-server was allowed')))
  assert.ok(texts.some(t => t.includes('DualSense') && t.includes('SDL3.dll was found')))
  assert.ok(texts.some(t => t.includes('Back up') && t.includes('saves')))

  const bad = coopReadinessChecklist(base({ firewallAllowed: false, sdl3Found: false, sixmReady: false }), 'host')
  assert.ok(bad.some(i => i.tone === 'warn' && i.text.includes('Firewall')))
  assert.ok(bad.some(i => i.tone === 'warn' && i.text.includes('no SDL3.dll')))
  // unchecked is a hint, not a failure
  const unchecked = coopReadinessChecklist(base({ firewallAllowed: null, sdl3Found: null }), 'host')
  assert.ok(unchecked.some(i => i.tone === 'info' && i.text.includes('Firewall: not checked')))
  assert.ok(unchecked.some(i => i.tone === 'info' && i.text.includes('DualSense: keep SDL3.dll')))

  // joining: the network line is about the friend's side, and there is no firewall row
  const join = coopReadinessChecklist(base({ mode: 'join' }), 'join')
  assert.ok(join.some(i => i.text.includes("friend's network")))
  assert.equal(join.some(i => i.text.startsWith('Firewall')), false)

  // no recap at all still gives the standing advice
  const none = coopReadinessChecklist(null)
  assert.ok(none.some(i => i.text.includes('Back up')))
  assert.ok(none.some(i => i.text.includes('UDP 30120')))
})

test('the copy summary is aggregates only: codes, names and paths are scrubbed', () => {
  const text = coopRecapSummaryText(base(), ['sixm-abcd-efgh-ijkl-mnop', 'SomeFriendName'])
  assert.match(text, /Last co-op session/)
  assert.match(text, /Mode: Hosting/)
  assert.match(text, /Readiness:/)
  assert.ok(text.endsWith('\n'))

  // even a hostile field cannot smuggle a code or a user path out
  const hostile = base({ when: 'C:\\Users\\someone\\play sixm-abcd-efgh-ijkl-mnop SomeFriendName' })
  const out = coopRecapSummaryText(hostile, ['SomeFriendName'])
  assert.equal(out.includes('sixm-abcd'), false)
  assert.equal(out.includes('SomeFriendName'), false)
  assert.equal(out.includes('someone'), false)
  assert.ok(out.includes('<hidden>') || out.includes('<you>'))

  // no session: one calm line, no checklist
  const empty = coopRecapSummaryText(base({ exists: false, outcome: 'none' }))
  assert.match(empty, /No co-op session recorded yet/)
  assert.equal(empty.includes('Readiness:'), false)
  assert.match(coopRecapSummaryText(null), /Reading the co-op files/)
})
test('the sixm install state is live, not the static pinned line', () => {
  assert.deepEqual(coopSixmInstallItem(base()), { tone: 'ok', text: 'sixm p11.199 pinned build installed (build 194).' })
  assert.deepEqual(coopSixmInstallItem(base({ sixmInstallStatus: 'older-or-different' })),
    { tone: 'warn', text: 'Older or different sixm files found — next co-op start replaces them with p11.199 (build 194).' })
  assert.deepEqual(coopSixmInstallItem(base({ sixmInstallStatus: 'missing' })),
    { tone: 'info', text: 'sixm not downloaded yet — first co-op start downloads p11.199 (build 194).' })
  assert.deepEqual(coopSixmInstallItem(base({ sixmInstallStatus: 'unknown' })),
    { tone: 'warn', text: 'Could not check the installed sixm files against p11.199 (build 194).' })

  // a live status outranks the last ready check's sixmReady boolean
  const older = coopReadinessChecklist(base({ sixmInstallStatus: 'older-or-different', sixmReady: true }), 'host')
  assert.ok(older.some(i => i.tone === 'warn' && i.text.includes('Older or different')))
  const missingLines = coopRecapLines(base({ sixmInstallStatus: 'missing' }))
  assert.ok(missingLines.some(l => l.includes('sixm: not downloaded yet; first co-op start downloads p11.199 (build 194)')))
  const unknownLines = coopRecapLines(base({ sixmInstallStatus: 'unknown' }))
  assert.ok(unknownLines.some(l => l.includes('sixm: installed files could not be checked against p11.199')))

  // an unrecognized status (an older backend) keeps the ready-check fallback
  assert.match(coopSixmInstallItem(base({ sixmInstallStatus: 'from-an-old-backend' })).text, /was installed at the last start/)
  assert.match(coopSixmInstallItem(base({ sixmInstallStatus: 'from-an-old-backend', sixmReady: false })).text, /Co-op runs sixm p11\.199, pinned/)
  assert.match(coopSixmInstallItem(null).text, /Co-op runs sixm p11\.199, pinned/)
})

test('the copy summary carries the live sixm state, scrubbed', () => {
  const text = coopRecapSummaryText(base({ sixmInstallStatus: 'older-or-different' }), ['sixm-abcd-efgh-ijkl-mnop'])
  assert.ok(text.includes('Older or different sixm files found'))
  assert.ok(text.includes('sixm: older or different files found; next co-op start installs p11.199 (build 194).'))
  assert.equal(text.includes('sixm-abcd'), false)
})
test('Raw sixm changes what an older sixm build means', () => {
  const raw = base({ sixmInstallStatus: 'older-or-different', sixmUiRaw: true })
  assert.deepEqual(coopSixmInstallItem(raw),
    { tone: 'warn', text: 'Older or different sixm files found — Raw sixm is on, so Causeway puts nothing back; turn it off to restore p11.199 (build 194).' })
  assert.equal(coopSixmInstallItem(raw).text.includes('next co-op start replaces'), false)
  assert.ok(coopReadinessChecklist(raw, 'host').some(i => i.tone === 'warn' && i.text.includes('Raw sixm is on')))
  assert.ok(coopRecapLines(raw).some(l => l.includes('sixm: older or different files found; Raw sixm is on, so the pinned build is not restored (build 194)')))
  assert.ok(coopRecapSummaryText(raw).includes('Raw sixm is on'))
  // missing still downloads on a co-op start, Raw or not: the script only skips putting
  // pinned files back over existing ones, it still fetches a missing sixm
  assert.match(coopSixmInstallItem(base({ sixmInstallStatus: 'missing', sixmUiRaw: true })).text, /first co-op start downloads/)
  // and pinned under Raw sixm is simply pinned
  assert.equal(coopSixmInstallItem(base({ sixmUiRaw: true })).tone, 'ok')
})