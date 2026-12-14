// The first-run intro's cards: `node --test tests/onboarding.test.ts` (Node 22.18+ strips the types).

import assert from 'node:assert/strict'
import { test } from 'node:test'

import { icons } from '../src/icons.ts'
import { ONBOARD_KEY, TOUR_STEPS, tourStep } from '../src/onboarding.ts'

test('the intro has eight cards with short text that starts with a capital', () => {
  assert.equal(TOUR_STEPS.length, 8)
  assert.equal(ONBOARD_KEY, 'causeway.onboarded')
  for (const s of TOUR_STEPS) {
    assert.ok(s.body.length >= 1 && s.body.length <= 3, `${s.id}: one to three sentences`)
    for (const t of [s.title, ...s.body, s.action?.label ?? '']) {
      if (t) assert.match(t, /^[A-Z0-9]/, `${s.id}: starts with a capital or a digit`)
      assert.ok(!/[–—]/.test(t), `${s.id}: no dashes`)
      assert.ok(t.length <= 110, `${s.id}: short`)
    }
    for (const k of s.art) assert.ok(k in icons, `${s.id}: icon ${k}`)
  }
  assert.equal(new Set(TOUR_STEPS.map(s => s.id)).size, 8)
})

test('the pc card shows its checks in place and the last card ends on play', () => {
  const pc = TOUR_STEPS.find(s => s.id === 'pc')
  assert.equal(pc?.live, 'pc')
  assert.equal(pc?.action?.id, 'check-pc')
  const last = TOUR_STEPS[TOUR_STEPS.length - 1]
  assert.equal(last.id, 'ready')
  assert.equal(last.live, 'ready')
  assert.equal(last.nav, 'play')
  assert.equal(last.action, undefined, 'the play button is the only way on')
})

test('the step moves stay on the list', () => {
  assert.equal(tourStep(0, -1), 0)
  assert.equal(tourStep(0, 1), 1)
  assert.equal(tourStep(7, 1), 7)
  assert.equal(tourStep(2, 9), 7)
})

test('the add-ons card lists what is missing in place and comes after the auto settings card', () => {
  const ids = TOUR_STEPS.map(s => s.id)
  assert.equal(ids.indexOf('addons'), ids.indexOf('auto') + 1)
  const a = TOUR_STEPS.find(s => s.id === 'addons')
  assert.equal(a?.live, 'addons')
  assert.equal(a?.action, undefined, 'its install button is drawn by addons.ts')
})

test('the auto settings card comes right after the pc card and proposes in place', () => {
  const ids = TOUR_STEPS.map(s => s.id)
  assert.equal(ids.indexOf('auto'), ids.indexOf('pc') + 1)
  const a = TOUR_STEPS.find(s => s.id === 'auto')
  assert.equal(a?.live, 'auto')
  assert.equal(a?.action, undefined, 'apply and keep mine are drawn by autoset.ts')
})
