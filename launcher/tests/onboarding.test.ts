import assert from 'node:assert/strict'
import { test } from 'node:test'
import { HIGHLIGHTS, ONBOARD_KEY, TOUR_STEPS, WELCOME_KEY, tourFor, tourStep } from '../src/onboarding.ts'

test('the v2 welcome has a separate marker so a previous setup can see it once', () => {
  assert.equal(ONBOARD_KEY, 'causeway.onboarded')
  assert.equal(WELCOME_KEY, 'causeway.welcome.v2')
  assert.equal(tourFor(true), HIGHLIGHTS)
  assert.deepEqual(HIGHLIGHTS.map(s => s.id), ['welcome', 'play', 'monitor', 'updates'])
  assert.ok(HIGHLIGHTS.every(s => !s.live && !s.action))
})

test('new players see the same introduction, then live checks and opt-in settings', () => {
  const steps = tourFor(false)
  assert.deepEqual(steps.slice(0, 4), HIGHLIGHTS)
  assert.deepEqual(steps.slice(4).map(s => s.live), ['pc', 'auto', 'addons', 'ready'])
  assert.equal(steps[4].action?.id, 'check-pc')
  assert.equal(new Set(steps.map(s => s.id)).size, steps.length)
  for (const step of steps) {
    assert.match(step.title, /^[A-Z]/)
    assert.ok(step.title.length <= 35 && step.body.length <= 170)
  }
})

test('navigation clamps to the active welcome length', () => {
  for (const { length } of [TOUR_STEPS, HIGHLIGHTS]) {
    assert.equal(tourStep(0, -1, length), 0)
    assert.equal(tourStep(0, 1, length), 1)
    assert.equal(tourStep(0, 99, length), length - 1)
    assert.equal(tourStep(length - 1, 1, length), length - 1)
  }
})
