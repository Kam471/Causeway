import assert from 'node:assert/strict'
import { test } from 'node:test'
import { widePreview } from '../src/ultrawide-options.ts'

test('the game resolution wins and an inactive HUD scale stays editable', () => {
  const preferred = { mode: 'manual', width: 3440, height: 1440 } as const
  const view = widePreview(preferred, { resolution: '5120X1440' })
  assert.equal(view.center, '0.5')
  assert.equal(view.layer, true)
  assert.match(view.title, /5120 × 1440/)
  const mod = widePreview(preferred, { resolution: 'default' })
  assert.equal(mod.center, '0.7442')
  assert.equal(mod.layer, false)
  assert.equal(mod.w, 3440)
  assert.equal(widePreview({ mode: 'layer' }, { resolution: '' }).layer, true)
})

test('center a 16∶9 region inside each preview without exceeding the add-on limits', () => {
  for (const [w, h] of [[5120, 1440], [3840, 1200], [3840, 1600], [2560, 1080], [3440, 1440]]) {
    const v = widePreview({ mode: 'automatic' }, { resolution: '', desktop: { width: w, height: h } })
    assert.match(v.title, /desktop/)
    assert.ok(Number(v.center) >= .1 && Number(v.center) <= .93)
    assert.ok(Math.abs(w * Number(v.center) - h * 16 / 9) < 1)
  }
  assert.equal(widePreview(undefined, { resolution: '1920x1080' }).center, '')
  assert.equal(widePreview(undefined, { resolution: '1920x1200' }).center, '')
  for (const resolution of ['-1x0', '', '0x1080', '2048x0', '<b>', '1000x3000']) {
    const v = widePreview(undefined, { resolution })
    assert.equal(v.title, '32∶9 example')
    assert.equal(v.center, '0.5')
  }
})
