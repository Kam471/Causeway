// Automatic update switches and the layer rebuild guard: plain helpers, no tauri.

import assert from 'node:assert/strict'
import { test } from 'node:test'
import { autoLauncherOn, autoLayerOn, layerNeedsRebuild, layerOfferName } from '../src/addons-data.ts'

test('automatic updates default on and only an explicit 0 disables them', () => {
  assert.equal(autoLauncherOn(null), true)
  assert.equal(autoLauncherOn('1'), true)
  assert.equal(autoLauncherOn('0'), false)
  // an old 'Check by itself: Off' keeps automatic launcher installs off until the new switch is saved
  assert.equal(autoLauncherOn(null, '0'), false)
  assert.equal(autoLauncherOn(null, '1'), true)
  assert.equal(autoLauncherOn('1', '0'), true)
  assert.equal(autoLayerOn(null), true)
  assert.equal(autoLayerOn('1'), true)
  assert.equal(autoLayerOn('0'), false)
})

test('a layer update needs a prompt when pipelines were prepared for another build', () => {
  // the backend found precompiled pipelines: always a rebuild prompt
  assert.equal(layerNeedsRebuild('v37 abc', 'v38 def', true, null), true)
  assert.equal(layerNeedsRebuild(null, 'v38 def', true, 'auto'), true)
  // no prepared cache and no last prepare: automatic
  assert.equal(layerNeedsRebuild(null, 'v38 def', false, 'auto'), false)
  assert.equal(layerNeedsRebuild('', 'v38 def', false, null), false)
  // prepared for the same build: no rebuild
  assert.equal(layerNeedsRebuild('v38 def', 'v38 def', false, 'auto'), false)
  // prepared for an older build: prompt unless preparing is off
  assert.equal(layerNeedsRebuild('v37 abc', 'v38 def', false, 'auto'), true)
  assert.equal(layerNeedsRebuild('v37 abc', 'v38 def', false, null), true)
  assert.equal(layerNeedsRebuild('v37 abc', 'v38 def', false, 'full'), true)
  assert.equal(layerNeedsRebuild('v37 abc', 'v38 def', false, 'off'), false)
})

test('layer offers have a plain name', () => {
  assert.equal(layerOfferName(38, 'v38 abc'), 'Layer v38')
  assert.equal(layerOfferName(null, 'v38 abc'), 'Layer v38 abc')
  assert.equal(layerOfferName(null, null), 'A new game layer')
})
