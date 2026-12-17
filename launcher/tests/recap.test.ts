// Last-session recap formatting/hints and the density preference: node --test tests/recap.test.ts.

import assert from 'node:assert/strict'
import { test } from 'node:test'

import { formatDuration, formatWhen, recapChips, recapFixes, recapHints, recapPrimaryIssue, recapStatsLine, recapSummaryText } from '../src/recap.ts'
import type { SessionRecap } from '../src/recap.ts'
import { densityFrom, nextDensity } from '../src/density.ts'

function base(over: Partial<SessionRecap> = {}): SessionRecap {
  return {
    sourceName: 'play.log', exists: true, started: '2026-01-02T10:00:00', ended: '2026-01-02T10:10:00',
    seconds: 600, outcome: 'clean', cleanEnd: true, errors: 0, warns: 0, firstError: '', lines: 100,
    resolution: '1920x1080', upscaler: 'dlss-rr', upscalerScale: '0.5', hdr: 'HDR10', rayTracing: 'reduced',
    fpsMedian: 50, fpsLow: 30, fgPresentedEachLast: 2, fgPresentedEachMax: 2, fgResult39Lines: 0,
    fgResult39Episodes: 0, fgPausedLines: 0, frameWarpWarped: 0, warpOrbit: null, warpStickPitch: null,
    warpEdgePad: null, distortionField: 'not_seen', distortionLines: 0, rrFallbacks: 0, hitches: 0,
    ...over,
  }
}

test('Streamline windows distinguish repeated single-frame output from the latest sample', () => {
  const detailed = base({ fgSamples: 150, fgSingle: 2, fgFocusReports: 5, fgBackgroundReports: 1 })
  assert.ok(recapChips(detailed).includes('Streamline 1× in 2/150 samples'))
  assert.match(recapSummaryText(detailed), /background at 1 of 5 status checks/)
  for (const r of [base(), base({ fgSamples: 0, fgSingle: 0 }), base({ fgSamples: 5, fgSingle: 8 })]) {
    assert.ok(recapChips(r).includes('FG 2/present'))
    assert.doesNotMatch(recapSummaryText(r), /Streamline reported/)
  }
})

test('focus suggests a fair comparison without diagnosing a failure or changing settings', () => {
  const dropped = base({ fgSamples: 300, fgSingle: 300, fgFocusReports: 2, fgBackgroundReports: 1 })
  assert.ok(recapHints(dropped).some(h => h.tone === 'info' && h.text.includes('in focus')))
  assert.equal(recapPrimaryIssue(dropped), null)
  assert.deepEqual(recapFixes(dropped), [])
  assert.ok(recapHints({ ...dropped, fgBackgroundReports: 0 }).some(h => h.text.includes('multiplier in F10')))
  for (const r of [{ ...dropped, fgSingle: 1 }, { ...dropped, fgSamples: 1, fgSingle: 1 },
    { ...dropped, fgSingle: 301 }, { ...dropped, fgResult39Lines: 4 }]) {
    assert.ok(!recapHints(r).some(h => h.text.includes('often reported')))
  }
})

test('formatWhen and formatDuration say it plainly', () => {
  const local = (iso: string) => {
    const d = new Date(iso)
    const mon = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'][d.getMonth()]
    return `${d.getDate()} ${mon} ${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`
  }
  assert.equal(formatWhen('2026-01-02T10:00:00'), local('2026-01-02T10:00:00Z'))
  assert.equal(formatWhen('2026-01-02T10:00:00Z'), local('2026-01-02T10:00:00Z'))
  assert.equal(formatWhen(''), '')
  assert.equal(formatWhen('whenever'), 'whenever')
  assert.equal(formatDuration(0), 'under a minute')
  assert.equal(formatDuration(45), '45 s')
  assert.equal(formatDuration(720), '12 min')
  assert.equal(formatDuration(3900), '1 h 5 min')
  assert.equal(formatDuration(7200), '2 h')
})

test('a clean quiet session gets one ok hint and friendly chips', () => {
  const r = base()
  assert.deepEqual(recapHints(r), [{ tone: 'ok', text: 'Clean session, nothing in the log asks for attention.' }])
  const chips = recapChips(r)
  assert.ok(chips.includes('10 min'))
  assert.ok(chips.includes('1920x1080'))
  assert.ok(chips.some(c => c.includes('50 fps median')))
})

test('result-39 episodes earn an actionable hint', () => {
  const hints = recapHints(base({ fgResult39Episodes: 2, fgResult39Lines: 3 }))
  const h = hints.find(x => x.text.includes('result 39'))
  assert.ok(h)
  assert.equal(h.tone, 'warn')
  assert.ok(h.text.includes('VRAM'))
  // a single stray line is not a pattern
  assert.equal(recapHints(base({ fgResult39Episodes: 1, fgResult39Lines: 1 })).some(x => x.text.includes('result 39')), false)
})

test('RR fallback, hitches and warp-without-field each get their hint', () => {
  const r = base({ rrFallbacks: 2, hitches: 25, frameWarpWarped: 120, distortionField: 'unavailable' })
  const hints = recapHints(r)
  assert.ok(hints.some(x => x.text.includes('Ray Reconstruction fell back')))
  assert.ok(hints.some(x => x.tone === 'bad' && x.text.includes('25 long frames')))
  assert.ok(hints.some(x => x.text.includes('distortion field')))
  const few = recapHints(base({ hitches: 5 }))
  assert.ok(few.some(x => x.tone === 'warn' && x.text.includes('5 long frames')))
  const quiet = recapHints(base({ hitches: 2 }))
  assert.equal(quiet.some(x => x.text.includes('long frames')), false)
})

test('warp with no distortion line in the log is informational, not a warning', () => {
  const hints = recapHints(base({ frameWarpWarped: 10, distortionField: 'not_seen' }))
  const h = hints.find(x => x.text.includes('Frame Warp warped'))
  assert.ok(h)
  assert.equal(h.tone, 'info')
})

test('animation of an errored session names the first error', () => {
  const hints = recapHints(base({ outcome: 'error', cleanEnd: false, firstError: 'present failed badly' }))
  assert.ok(hints[0].tone === 'bad' && hints[0].text.includes('present failed badly'))
  const cut = recapHints(base({ outcome: 'interrupted', cleanEnd: false }))
  assert.ok(cut[0].text.includes('stopped without the game closing'))
})

test('no log at all: one gentle hint, no chips', () => {
  const r = base({ exists: false, outcome: 'unknown', seconds: 0, resolution: '', upscaler: '', hdr: '', rayTracing: '', fpsMedian: null, fpsLow: null, fgPresentedEachLast: null })
  assert.deepEqual(recapChips(r), [])
  assert.equal(recapHints(r)[0].tone, 'info')
  assert.match(recapSummaryText(r), /no readable session log/)
})

test('the summary scrubs user paths and carries the numbers', () => {
  const r = base({ firstError: 'failed at C:\\Users\\someone\\play\\x.dll', outcome: 'error', cleanEnd: false, hitches: 3, frameWarpWarped: 10, warpOrbit: 0.25 })
  const text = recapSummaryText(r)
  assert.ok(!text.includes('someone'))
  assert.ok(text.includes('<you>'))
  assert.match(text, /Base fps: median 50, low 30/)
  assert.match(text, /Camera tuning: orbit 0\.25/)
  assert.match(text, /Worth knowing:/)
})

test('the summary runs the full report redaction, not only the user-path scrub', () => {
  // the first-error line is free-form log text: a friend nickname (a listed secret),
  // an invite-shaped token, friend codes in both cases and a Users path all ride in it
  const r = base({
    outcome: 'error', cleanEnd: false, hitches: 3,
    firstError: 'BuddyPal sent sixm-abcd-efgh-ijkl for K7QM-4RTX / k7qm-4rtx at C:\\Users\\someone\\play\\x.dll',
  })
  const text = recapSummaryText(r, ['BuddyPal'])
  assert.ok(!text.includes('BuddyPal'), text)
  assert.ok(!text.includes('sixm-abcd'), text)
  assert.ok(!text.includes('K7QM-4RTX'), text)
  assert.ok(!text.includes('k7qm-4rtx'), text)
  assert.ok(!text.includes('someone'), text)
  assert.ok(text.includes('<hidden>'), text)
  assert.ok(text.includes('<you>'), text)
  // the numbers survive the redaction
  assert.match(text, /Base fps: median 50, low 30/)
  // without secrets the code- and path-shaped tokens are still scrubbed
  const bare = recapSummaryText(r)
  assert.ok(!bare.includes('sixm-abcd') && !bare.includes('K7QM-4RTX') && !bare.includes('k7qm-4rtx'), bare)
})

test('quick fixes follow the hints that earn them, and a quiet session has none', () => {
  assert.deepEqual(recapFixes(base()), [])
  assert.deepEqual(recapFixes(base({ exists: false })), [])
  // a single stray line earns neither the hint nor the fix
  assert.deepEqual(recapFixes(base({ fgResult39Episodes: 1, fgResult39Lines: 1 })), [])
})

test('a long refusal with empty driver windows suggests reviewing active Frame Warp', () => {
  const r = base({ frameWarpEnabled: true, fgPresentedEachMax: 4, fgPresentedEachLast: 1, fgPausedLines: 1,
    fgResult39Episodes: 1, fgResult39Lines: 2, fgResult39Pending: true, fgSamples: 0 })
  const issue = recapPrimaryIssue(r)!
  assert.match(issue.text, /result 39/)
  assert.match(issue.text, /No later report/)
  assert.deepEqual(issue.fixes.map(f => f.id), ['result39-warp', 'result39-ngx'])
  assert.equal(issue.fixes[0].kind, 'open-switches')
  assert.equal(issue.fixes[0].search, 'LARP_FRAME_WARP')
  assert.deepEqual(recapFixes({ ...r, frameWarpEnabled: false }).map(f => f.id), ['result39-ngx'])
  assert.deepEqual(recapFixes({ ...r, fgResult39Lines: 1 }), [])
  assert.deepEqual(recapFixes({ ...r, fgResult39Pending: false, fgPresentedEachLast: 4 }), [])
  const recovered = recapPrimaryIssue({ ...r, fgResult39Pending: false, fgPresentedEachLast: 4, fgResult39Lines: 5 })!
  assert.match(recovered.text, /running again/)
  assert.ok(!recovered.fixes.some(f => f.id === 'result39-warp'))
})

test('result-39 stalls map to the existing NGX next-start fix', () => {
  const fixes = recapFixes(base({ fgResult39Episodes: 2, fgResult39Lines: 3 }))
  assert.deepEqual(fixes, [{ id: 'result39-ngx', label: 'Switch to NGX frame generation for next start', kind: 'fg-ngx' }])
})

test('RR fallback opens the upscaler family and the RT preset; hitches open Play for the frame cap', () => {
  const fixes = recapFixes(base({ rrFallbacks: 2, hitches: 25 }))
  assert.deepEqual(fixes.map(f => [f.kind, f.search ?? f.tab]), [
    ['open-switches', 'LARP_UPSCALER'],
    ['open-switches', 'LARP_RT_PRESET'],
    ['open-tab', 'play'],
  ])
  // below the hitch threshold there is no frame-cap fix
  assert.ok(!recapFixes(base({ hitches: 4 })).some(f => f.kind === 'open-tab'))
})

test('Frame Warp without a distortion field, or off-default tuning, opens the warp switches with the rollback note', () => {
  const gone = recapFixes(base({ frameWarpWarped: 120, distortionField: 'unavailable' }))
  assert.equal(gone.length, 1)
  assert.equal(gone[0].kind, 'open-switches')
  assert.equal(gone[0].search, 'LARP_FRAME_WARP')
  assert.match(gone[0].note ?? '', /LARP_FRAME_WARP_FG_FIELD=0|turn LARP_FRAME_WARP_FG_FIELD off/)
  // off-default tuning (orbit moved) earns the same door even when the field was mentioned
  const tuned = recapFixes(base({ frameWarpWarped: 10, distortionField: 'mentioned', warpOrbit: 0.5 }))
  assert.ok(tuned.some(f => f.search === 'LARP_FRAME_WARP'))
  // default tuning with the field mentioned: nothing to fix
  assert.deepEqual(recapFixes(base({ frameWarpWarped: 10, distortionField: 'mentioned', warpOrbit: 0, warpEdgePad: 96 })), [])
  // fixes never duplicate the same door
  const many = recapFixes(base({ frameWarpWarped: 10, distortionField: 'not_seen', warpOrbit: 1 }))
  assert.equal(many.filter(f => f.search === 'LARP_FRAME_WARP').length, 1)
})

test('the stats line is duration, resolution, median fps, upscaler - only what the log said', () => {
  assert.equal(recapStatsLine(base()), '10 min · 1920x1080 · 50 fps median · dlss-rr @ 0.5')
  // missing parts are omitted, never invented; a rounded median matches the chips
  assert.equal(recapStatsLine(base({ seconds: 0, fpsMedian: null, resolution: '', upscalerScale: '' })), 'dlss-rr')
  assert.equal(recapStatsLine(base({ fpsMedian: 49.6, upscaler: '', upscalerScale: '' })), '10 min · 1920x1080 · 50 fps median')
  assert.equal(recapStatsLine(base({ exists: false, seconds: 0 })), '')
})

test('the primary issue is the first bad/warn hint, with only its own fixes', () => {
  // a quiet clean session and an info-only warp note are not issues for the quiet default
  assert.equal(recapPrimaryIssue(base()), null)
  assert.equal(recapPrimaryIssue(base({ frameWarpWarped: 10, distortionField: 'not_seen' })), null)
  assert.equal(recapPrimaryIssue(base({ exists: false })), null)
  // an errored outcome outranks every secondary issue and maps to no fix
  const errored = recapPrimaryIssue(base({ outcome: 'error', cleanEnd: false, firstError: 'present failed badly', fgResult39Episodes: 2, fgResult39Lines: 3 }))
  assert.equal(errored?.tone, 'bad')
  assert.ok(errored?.text.includes('present failed badly'))
  assert.deepEqual(errored?.fixes, [])
  // result-39 outranks RR fallback and hitches, and carries only the NGX fix
  const r39 = recapPrimaryIssue(base({ fgResult39Episodes: 2, fgResult39Lines: 3, rrFallbacks: 2, hitches: 25 }))
  assert.ok(r39?.text.includes('result 39'))
  assert.deepEqual(r39?.fixes.map(f => f.id), ['result39-ngx'])
  // RR fallback carries its two fixes; warp-without-field outranks hitches
  assert.deepEqual(recapPrimaryIssue(base({ rrFallbacks: 2, hitches: 25 }))?.fixes.map(f => f.id), ['rr-upscaler', 'rr-rt-preset'])
  const warp = recapPrimaryIssue(base({ frameWarpWarped: 120, distortionField: 'unavailable', hitches: 25 }))
  assert.ok(warp?.text.includes('distortion field'))
  assert.deepEqual(warp?.fixes.map(f => f.id), ['warp-field'])
  // hitches alone carry the frame-cap fix
  const hitch = recapPrimaryIssue(base({ hitches: 25 }))
  assert.equal(hitch?.tone, 'bad')
  assert.deepEqual(hitch?.fixes.map(f => f.id), ['hitches-frame-cap'])
})

test('density parses stored values and toggles', () => {
  assert.equal(densityFrom('compact'), 'compact')
  assert.equal(densityFrom('comfort'), 'comfort')
  assert.equal(densityFrom(null), 'comfort')
  assert.equal(densityFrom('roomy'), 'comfort')
  assert.equal(nextDensity('comfort'), 'compact')
  assert.equal(nextDensity('compact'), 'comfort')
})
test('occasional long frames on a long run do not trigger an unnecessary settings change', () => {
  const long = base({ seconds: 3600, hitches: 20 })
  assert.equal(recapPrimaryIssue(long), null)
  assert.equal(recapFixes(long).length, 0)
  const frequent = base({ seconds: 1200, hitches: 40, longestHitchMs: 275.2 })
  assert.equal(recapPrimaryIssue(frequent)?.tone, 'bad')
  assert.match(recapPrimaryIssue(frequent)!.text, /2.0 per minute.*275 ms/)
})
