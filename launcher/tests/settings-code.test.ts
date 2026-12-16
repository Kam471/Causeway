import test from 'node:test'
import assert from 'node:assert/strict'
import { encodeSettingsCode, parseSettingsCode, quoteValue, planSettingsCode, sharedOverrides } from '../src/settings-code.ts'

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

const row = (name: string, val: string) => ({
  name, eff: { on: true, val }, def: { on: false, val: '"1"' }, overridden: true,
})

test('a copied default setup can reset shared choices and explicitly turn off start options', () => {
  const code = encodeSettingsCode({ overrides: {}, intro: false, seriesS: false })
  const plan = planSettingsCode(parseSettingsCode(code), [row('LARP_HDR', '"1"')], true, true)
  assert.deepEqual(plan.switches, {})
  assert.equal(plan.changes.length, 3)
  assert.equal(plan.intro, false)
  assert.equal(plan.seriesS, false)
})

test('unrelated JSON, malformed containers and bad flags cannot reset settings', () => {
  for (const text of ['{}', '{"name":"hello"}', '{"intro":true}', '{"overrides":null}', '{"switches":[]}',
    '{"overrides":{}}', '{"LARP_HDR":true,"intro":"false"}', 'CAUSEWAY1:e30', '{"LARP_HDR":"a\nb"}']) {
    assert.throws(() => parseSettingsCode(text), text)
  }
})

test('copy and review leave names, invites, unknown controls and paths on this PC', () => {
  const local = [row('LARP_COOP', '"sixm-private"'), row('LARP_COOP_NAME', '"Player"'),
    row('LARP_DLSS_PATH', '"local"'), row('LARP_BY_HASH_DIR', '"custom"'), row('LARP_FUTURE', '"value"')]
  const rows = [...local, row('LARP_HDR', '"1"')]
  const copy = sharedOverrides(rows)
  assert.equal(copy.omitted, local.length)
  assert.deepEqual(Object.keys(copy.overrides), ['LARP_HDR'])
  const plan = planSettingsCode(parseSettingsCode('LARP_HDR=0\nLARP_COOP=host'), rows, false, false)
  assert.equal(plan.skipped, 1)
  assert.equal(plan.changes.length, 1)
  assert.equal(plan.switches.LARP_HDR.val, '"0"')
  for (const item of local) assert.deepEqual(plan.switches[item.name], item.eff)
  assert.throws(() => planSettingsCode(parseSettingsCode('LARP_COOP=host'), rows, false, false), /No shareable/)
})

test('review and apply use the same resolved values and report no-op imports', () => {
  const rows = [row('LARP_HDR', '"1"')]
  const parsed = parseSettingsCode('{"LARP_HDR":true}')
  assert.equal(planSettingsCode(parsed, rows, false, false).changes.length, 0)
  assert.throws(() => planSettingsCode(parseSettingsCode('{"LARP_HDR":{"on":true,"val":"broken"}}'), rows, false, false))
})

test('pasted fixes keep unrelated overrides while a shared profile restores defaults', () => {
  const rows = [row('LARP_HDR', '"1"'), row('LARP_SHARPEN_HDR_SAFE', '"0"')]
  for (const text of ['LARP_HDR=0', '{"LARP_HDR":0}', '{"switches":{"LARP_HDR":"0"}}']) {
    const plan = planSettingsCode(parseSettingsCode(text), rows, false, false)
    assert.deepEqual(plan.switches.LARP_SHARPEN_HDR_SAFE, rows[1].eff)
    assert.equal(plan.changes.length, 1)
  }
  const code = encodeSettingsCode({ overrides: { LARP_HDR: { on: true, val: '"0"' } } })
  const plan = planSettingsCode(parseSettingsCode(code), rows, false, false)
  assert.equal(plan.changes.length, 2)
  assert.equal(plan.switches.LARP_SHARPEN_HDR_SAFE, undefined)
})

test('a disabled line uses the default literal, matching the backend', () => {
  const rows = [row('LARP_HDR', '"0"')]
  const plan = planSettingsCode(parseSettingsCode('{"LARP_HDR":false}'), rows, false, false)
  assert.deepEqual(plan.switches.LARP_HDR, { on: false, val: '"1"' })
  assert.match(plan.changes[0], /unset/)
})

test('a partial fix keeps explicitly configured choices that equal the displayed default', () => {
  const local = { ...row('LARP_SHARPEN_HDR_SAFE', '"1"'), overridden: false, configured: true }
  const plan = planSettingsCode(parseSettingsCode('LARP_HDR=0'), [row('LARP_HDR', '"1"'), local], false, false)
  assert.deepEqual(plan.switches[local.name], local.eff)
})
