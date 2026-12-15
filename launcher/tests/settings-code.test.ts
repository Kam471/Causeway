import test from 'node:test'
import assert from 'node:assert/strict'
import { encodeSettingsCode, parseSettingsCode, quoteValue } from '../src/settings-code.ts'

test('settings code round-trips overrides and start choices', () => {
  const code = encodeSettingsCode({
    overrides: {
      LARP_HDR: { on: true, val: '"1"' },
      LARP_SHARPEN_HDR_SAFE: { on: true, val: '"0"' },
      LARP_DIR: { on: true, val: "Join-Path $bin 'dlss'" },
    },
    seriesS: false,
    intro: true,
  })
  assert.ok(code.startsWith('CAUSEWAY1:'))
  const got = parseSettingsCode('  ' + code + '\n')
  assert.deepEqual(got.overrides, {
    LARP_HDR: { on: true, val: '"1"' },
    LARP_SHARPEN_HDR_SAFE: { on: true, val: '"0"' },
    LARP_DIR: { on: true, val: "Join-Path $bin 'dlss'" },
  })
  assert.equal(got.seriesS, false)
  assert.equal(got.intro, true)
})

test('settings code accepts raw JSON and plain switch lines', () => {
  const json = parseSettingsCode('{"switches":{"LARP_RESOLUTION":"1920x1080","LARP_SHARPEN_HDR_SAFE":true},"seriesS":true}')
  assert.deepEqual(json.overrides.LARP_RESOLUTION, { on: true, val: '"1920x1080"' })
  assert.deepEqual(json.overrides.LARP_SHARPEN_HDR_SAFE, { on: true })
  assert.equal(json.seriesS, true)
  const lines = parseSettingsCode('LARP_HDR = 1\n# note\nLARP_UPSCALER = "dlss-rr"\n')
  assert.deepEqual(lines.overrides, {
    LARP_HDR: { on: true, val: '"1"' },
    LARP_UPSCALER: { on: true, val: '"dlss-rr"' },
  })
})

test('settings code rejects empty, damaged and unsafe input plainly', () => {
  assert.throws(() => parseSettingsCode('   '), /Paste a settings code first/)
  assert.throws(() => parseSettingsCode('CAUSEWAY1:not-base64!'), /damaged or incomplete/)
  assert.throws(() => parseSettingsCode('LARP_HDR = "$(calc)"'), /character that cannot go/)
  assert.throws(() => parseSettingsCode('NOT_A_SWITCH = 1'), /Not a Causeway switch/)
  assert.throws(() => parseSettingsCode('{"v":2,"overrides":{}}'), /newer Causeway version/)
  assert.equal(quoteValue('dlss-rr'), '"dlss-rr"')
})
