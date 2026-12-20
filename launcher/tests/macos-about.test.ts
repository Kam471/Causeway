import assert from 'node:assert/strict'
import { test } from 'node:test'
import { checklistSteps, checklistSummary } from '../src/macos-about.ts'

test('Mac getting started checklist counts only configured paths without problems', () => {
  const steps = checklistSteps([
    { selection: 'game', path: '/games/sample', problem: null },
    { selection: 'package', path: '/package', problem: 'Missing folder' },
    { selection: 'wine', path: null, problem: 'Choose a path' },
    { selection: 'prefix', path: '/prefix', problem: null },
  ])
  assert.deepEqual(steps.map(step => [step.key, step.done]), [
    ['game', true], ['package', false], ['wine', false], ['prefix', true],
  ])
  assert.equal(checklistSummary(steps), '2 of 4 steps ready')
  assert.equal(checklistSteps([]).length, 4)
  assert.equal(checklistSummary(checklistSteps([
    { selection: 'game', path: '/g', problem: null },
    { selection: 'package', path: '/p', problem: null },
    { selection: 'wine', path: '/w', problem: null },
    { selection: 'prefix', path: '/x', problem: null },
  ])), 'All 4 steps ready')
  assert.equal(checklistSummary([]), 'All 0 steps ready')
})
