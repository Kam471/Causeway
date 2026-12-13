// Share setup code: `node --test tests/setupcode.test.ts`. Synthetic switches only.

import assert from 'node:assert/strict'
import { test } from 'node:test'

import { META } from '../src/features.ts'
import { SETUP_PREFIX, encodeSetup, entryOp, parseSetup, readSetup, setupEntries } from '../src/setupcode.ts'
import type { SwitchView } from '../src/types.ts'

const view = (name: string, def: [boolean, string], eff: [boolean, string], lines: { off: boolean; val: string }[] = []): SwitchView => ({
  name,
  note: '',
  section: '',
  lines: lines.map((l, index) => ({ index, off: l.off, val: l.val, note: '' })),
  def: { on: def[0], val: def[1] },
  eff: { on: eff[0], val: eff[1] },
  overridden: def[0] !== eff[0] || def[1] !== eff[1],
})

const switches = (): SwitchView[] => [
  view('LARP_HDR', [false, '"1"'], [true, '"1"'], [{ off: true, val: '"1"' }]),
  view('LARP_HDR_PAPER_WHITE', [false, '"200"'], [true, '"300"'], [{ off: true, val: '"200"' }]),
  view('LARP_RAY_TRACING', [false, '"reduced"'], [true, '"reduced"'], [{ off: true, val: '"reduced"' }]),
  view('LARP_RESOLUTION', [false, '"1920x1080"'], [true, '"5120x1440"'], [{ off: true, val: '"1920x1080"' }]),
  view('LARP_COOP', [false, '"host"'], [true, '"host"'], [{ off: true, val: '"host"' }]),
  view('LARP_DLSS_PATH', [false, '"x"'], [true, '"x"'], [{ off: true, val: '"x"' }]),
  view('LARP_NO_TEARING', [false, '"1"'], [false, '"1"'], [{ off: true, val: '"1"' }]),
]

const b64 = (o: unknown) => SETUP_PREFIX + Buffer.from(JSON.stringify(o)).toString('base64url')

test('the code is cw1. + base64url json and reads back the same', () => {
  const { entries, left } = setupEntries(switches())
  assert.deepEqual(entries, {
    LARP_HDR: true,
    LARP_HDR_PAPER_WHITE: '300',
    LARP_RAY_TRACING: 'reduced',
    LARP_RESOLUTION: '5120x1440',
  })
  // the co-op invite and the path switch are left out, never carried
  assert.equal(left, 2)
  const code = encodeSetup(entries)
  assert.ok(code.startsWith('cw1.'))
  assert.match(code.slice(4), /^[A-Za-z0-9_-]+$/)
  const back = parseSetup(code)
  assert.ok('entries' in back)
  assert.deepEqual(back.entries, entries)
})

test('a reader shows the changes against this launcher', () => {
  const sw = switches()
  sw[0] = view('LARP_HDR', [false, '"1"'], [false, '"1"'], [{ off: true, val: '"1"' }])
  const r = readSetup(encodeSetup({ LARP_HDR: true, LARP_HDR_PAPER_WHITE: '300' }), sw)
  assert.ok(r.ok)
  assert.equal(r.same, 1)
  assert.equal(r.changes.length, 1)
  assert.equal(r.changes[0].name, 'LARP_HDR')
  assert.equal(r.changes[0].from, 'off')
  assert.equal(r.changes[0].to, 'on')
  assert.deepEqual(r.changes[0].op, { name: 'LARP_HDR', on: true, val: '"1"' })
})

test('a switch this script does not have is skipped, not applied', () => {
  const r = readSetup(encodeSetup({ LARP_ULTRAWIDE_HUD: true }), switches())
  assert.ok(r.ok)
  assert.equal(r.changes.length, 0)
  assert.equal(r.missing.length, 1)
})

test('names must be in the table', () => {
  assert.ok('error' in entryOp('LARP_NOT_A_SWITCH', true))
  assert.ok('error' in entryOp('__proto__', true))
  assert.ok('error' in entryOp('constructor', true))
  assert.ok('error' in entryOp('LARP_hdr', true))
  const r = readSetup(b64({ v: 1, s: { LARP_MADE_UP: true } }), switches())
  assert.equal(r.ok, false)
})

test('path switches, shader sets, the invite and fix list folder are refused', () => {
  const paths = Object.entries(META).filter(([, m]) => m[3].kind === 'path')
  assert.ok(paths.length >= 5)
  for (const [name] of paths) assert.ok('error' in entryOp(name, 'C:/x'), name)
  assert.ok('error' in entryOp('LARP_SHADER_REPLACE', 'Join-Path $bin x'))
  assert.ok('error' in entryOp('LARP_COOP', 'host'))
  assert.ok('error' in entryOp('LARP_BY_HASH_DIR', 'fixes'))
  assert.equal(readSetup(encodeSetup({ LARP_DLSS_PATH: 'x' }), switches()).ok, false)
})

test('values must be of the right kind', () => {
  assert.ok('op' in entryOp('LARP_HDR', false))
  assert.ok('error' in entryOp('LARP_HDR', 'yes'))
  assert.ok('error' in entryOp('LARP_HDR', 1))
  assert.ok('error' in entryOp('LARP_HDR', null))
  assert.ok('op' in entryOp('LARP_HDR_PAPER_WHITE', '250'))
  assert.ok('error' in entryOp('LARP_HDR_PAPER_WHITE', 'abc'))
  assert.ok('error' in entryOp('LARP_HDR_PAPER_WHITE', '1e9'))
  assert.ok('error' in entryOp('LARP_HDR_PAPER_WHITE', true))
  assert.ok('error' in entryOp('LARP_HDR_PAPER_WHITE', '"; calc'))
  assert.ok('op' in entryOp('LARP_RAY_TRACING', 'reduced'))
  assert.ok('op' in entryOp('LARP_RAY_TRACING', null))
  assert.ok('error' in entryOp('LARP_RAY_TRACING', 'anything else'))
  assert.ok('error' in entryOp('LARP_RAY_TRACING', ['reduced']))
})

test('text values: plain characters only, no quotes, $, backticks, slashes or newlines', () => {
  assert.deepEqual(entryOp('LARP_RESOLUTION', '5120x1440'), { op: { name: 'LARP_RESOLUTION', on: true, val: '"5120x1440"' } })
  for (const bad of ['a"b', 'a$b', 'a`b', 'a\\b', 'a/b', "a'b", 'a\nb', ' lead', 'trail ', '', 'x'.repeat(121), '$(calc)']) {
    assert.ok('error' in entryOp('LARP_RESOLUTION', bad), JSON.stringify(bad))
  }
  assert.ok('error' in entryOp('LARP_RESOLUTION', null))
})

test('one bad entry refuses the whole code', () => {
  const r = readSetup(b64({ v: 1, s: { LARP_HDR: true, LARP_DLSS_PATH: 'x' } }), switches())
  assert.equal(r.ok, false)
})

test('damaged or foreign codes are refused with a reason', () => {
  const bad = ['', 'hello', 'cw2.abc', 'cw1.', 'cw1.!!!', 'cw1.' + 'a'.repeat(7000), b64([1, 2]), b64({ v: 2, s: {} }), b64({ v: 1 }), b64({ v: 1, s: [] }), 'cw1.' + Buffer.from('not json').toString('base64url')]
  for (const code of bad) {
    const r = parseSetup(code)
    assert.ok('error' in r, code.slice(0, 30))
    assert.match(r.error, /\S/)
  }
  const many: Record<string, boolean> = {}
  for (let i = 0; i < 401; i++) many[`LARP_X${i}`] = true
  assert.ok('error' in parseSetup(b64({ v: 1, s: many })))
  // surrounding whitespace from a paste is fine
  assert.ok('entries' in parseSetup(`  ${encodeSetup({ LARP_HDR: true })}\n`))
})
