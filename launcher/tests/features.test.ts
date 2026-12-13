// The feature layer of the all-switches page: `node --test tests/` (Node 22.18+ strips the types).
// Synthetic switches only; the last test also reads the daily script when it is on this machine,
// to say which of its switches the table does not know yet.

import assert from 'node:assert/strict'
import { existsSync, readFileSync } from 'node:fs'
import { test } from 'node:test'

import {
  abTag,
  boolOn,
  boolOp,
  choiceIndex,
  choiceOp,
  choicesOf,
  easyShaderOptions,
  featureOf,
  GROUPS,
  lineText,
  META,
  numberOp,
  numberShown,
  packDir,
  quote,
  shaderOptions,
  showVal,
  stateText,
  textOp,
} from '../src/features.ts'
import type { Control } from '../src/features.ts'
import type { SwitchLine, SwitchValue, SwitchView } from '../src/types.ts'

const LINE_RX = /^(\s*)(#\s*)?\$env:(LARP_[A-Z0-9_]+)\s*=\s*("[^"]*"|Join-Path\s+\$\w+\s+'[^']*')(.*)$/
const HEADER_RX = /^\s*#\s*-{3,}\s*(.*?)\s*-*\s*$/

/** the backend's Daily::parse and default_of, enough of it for these tests */
function parse(text: string): SwitchView[] {
  const out: SwitchView[] = []
  let section = ''
  text.split(/\r\n|\n|\r/).forEach((raw, index) => {
    const m = LINE_RX.exec(raw)
    if (!m) {
      const h = HEADER_RX.exec(raw)
      if (h) section = h[1]
      return
    }
    const note = m[5].replace(/^\s*#\s*/, '').trim()
    const line: SwitchLine = { index, off: !!m[2], val: m[4], note }
    const have = out.find(s => s.name === m[3])
    if (have) {
      if (!have.note && note) have.note = note
      have.lines.push(line)
    } else {
      out.push({ name: m[3], note, section, lines: [line], def: { on: false, val: '' }, eff: { on: false, val: '' }, overridden: false })
    }
  })
  for (const s of out) {
    const active = [...s.lines].reverse().find(l => !l.off)
    s.def = active ? { on: true, val: active.val } : { on: false, val: s.lines[0].val }
    s.eff = { ...s.def }
  }
  return out
}

const one = (line: string): SwitchView => parse(line)[0]
const withEff = (s: SwitchView, eff: SwitchValue): SwitchView => ({ ...s, eff, overridden: true })
const bool = (c: Control) => {
  assert.equal(c.kind, 'bool')
  return c as Extract<Control, { kind: 'bool' }>
}

const INVERTED = [
  'LARP_PHOTO',
  'LARP_AUDIO_REVERB',
  'LARP_RT_BATCH',
  'LARP_DS_PLAYER_INDEX',
  'LARP_KEEP_DRAWN_PIPELINES',
]

test('an off-switch reads as its feature: on while the line is commented out', () => {
  const s = one('# $env:LARP_PHOTO = "0"  # ab-1215 (DILIH): photo mode (on by default; 0 = off)')
  const f = featureOf(s)
  const c = bool(f.control)
  assert.equal(f.label, 'photo mode')
  assert.equal(c.inverted, true)
  // daily: the line is off, so photo mode is ON
  assert.equal(boolOn(c, s.eff), true)
  assert.equal(stateText(s, f, s.def), 'on')
  assert.equal(lineText(s.name, s.eff), 'LARP_PHOTO not set')
  // turning the feature off turns the line on, with 0
  const off = boolOp(s.name, c, false)
  assert.deepEqual(off, { name: 'LARP_PHOTO', on: true, val: '"0"' })
  const after = withEff(s, { on: true, val: off.val! })
  assert.equal(boolOn(c, after.eff), false)
  assert.equal(lineText(s.name, after.eff), 'LARP_PHOTO = 0')
  // and on again is the daily state: the line off (the backend then drops the override)
  assert.deepEqual(boolOp(s.name, c, true), { name: 'LARP_PHOTO', on: false })
})

test('the inverted switches are exactly the "0" lines of the script', () => {
  const got = Object.entries(META)
    .filter(([, m]) => m[3].kind === 'bool' && m[3].inverted)
    .map(([n]) => n)
  assert.deepEqual(got.sort(), [...INVERTED].sort())
  for (const name of INVERTED) {
    const c = bool(META[name][3])
    assert.equal(boolOn(c, { on: false, val: '"0"' }), true, name)
    assert.equal(boolOn(c, { on: true, val: '"0"' }), false, name)
    // a hand-made "1" on an off-switch still means on
    assert.equal(boolOn(c, { on: true, val: '"1"' }), true, name)
  }
})

test('a plain switch: feature on = line on', () => {
  const s = one('$env:LARP_HDR = "1"  # quality: HDR10 output when Windows HDR is on (remove for SDR)')
  const c = bool(featureOf(s).control)
  assert.equal(boolOn(c, s.eff), true)
  assert.deepEqual(boolOp(s.name, c, false), { name: 'LARP_HDR', on: false })
  assert.deepEqual(boolOp(s.name, c, true), { name: 'LARP_HDR', on: true, val: '"1"' })
  assert.equal(boolOn(c, { on: false, val: '"1"' }), false)
})

test('a switch whose comment names 0 as off gets "0", and both off states read as off', () => {
  const s = one('$env:LARP_WIDE_FILLS = "1"  # cpu: batch upload-memory fills (0 = one at a time)')
  const c = bool(featureOf(s).control)
  assert.equal(c.zeroOff, true)
  assert.deepEqual(boolOp(s.name, c, false), { name: 'LARP_WIDE_FILLS', on: true, val: '"0"' })
  assert.equal(boolOn(c, { on: true, val: '"0"' }), false)
  assert.equal(boolOn(c, { on: false, val: '"1"' }), false)
  assert.deepEqual(boolOp(s.name, c, true), { name: 'LARP_WIDE_FILLS', on: true, val: '"1"' })
})

test('enumerations: a pick is a line state, and the current state is always one of the picks', () => {
  const rt = one('$env:LARP_RAY_TRACING = "reduced"  # perf: shadows off (remove to restore medium shadows)')
  const f = featureOf(rt)
  let all = choicesOf(rt, f.control)
  assert.deepEqual(all.map(c => c.label), ['lighter', 'full'])
  assert.equal(choiceIndex(all, rt.eff), 0)
  assert.deepEqual(choiceOp(rt.name, all[1]), { name: 'LARP_RAY_TRACING', on: false })
  assert.deepEqual(choiceOp(rt.name, all[0]), { name: 'LARP_RAY_TRACING', on: true, val: '"reduced"' })
  assert.equal(stateText(rt, f, { on: false, val: '"reduced"' }), 'full')
  // a value from a profile that the table does not name
  const odd = withEff(rt, { on: true, val: '"Ultra"' })
  all = choicesOf(odd, f.control)
  assert.equal(all.length, 3)
  assert.equal(all[choiceIndex(all, odd.eff)].label, 'Ultra')
  assert.deepEqual(choiceOp(odd.name, all[2]), { name: 'LARP_RAY_TRACING', on: true, val: '"Ultra"' })

  const pr = one('$env:LARP_PROMPTS = "live"  # ab-1215 (VODKA): prompts follow the device used last')
  all = choicesOf(pr, featureOf(pr).control)
  assert.deepEqual(all.map(c => c.label), ['live', 'auto', 'playstation', 'xbox'])
  assert.equal(choiceIndex(all, { on: true, val: '"XBOX"' }), 3)
  // the line switched off is shown as its own state, not as one of the four
  const unsetPr = withEff(pr, { on: false, val: '"live"' })
  all = choicesOf(unsetPr, featureOf(unsetPr).control)
  assert.equal(all[choiceIndex(all, unsetPr.eff)].label, 'not set')
})

test('numbers: range, unit, and what an empty field means', () => {
  const st = one('# $env:LARP_DS_TRIGGER_STRENGTH = "75"  # ab-1215 (DILIH): trigger strength in percent (100 = as the game asks)')
  const f = featureOf(st)
  assert.equal(f.control.kind, 'number')
  const c = f.control as Extract<Control, { kind: 'number' }>
  assert.deepEqual([c.min, c.max, c.unit, c.slider], [10, 100, '%', true])
  assert.equal(numberShown(c, st.eff), '100', 'line off: the slider sits at what the game uses')
  assert.equal(stateText(st, f, st.def), '100 %')
  assert.deepEqual(numberOp(st.name, c, '60'), { name: st.name, on: true, val: '"60"' })
  assert.deepEqual(numberOp(st.name, c, '5'), { name: st.name, on: true, val: '"10"' })
  assert.deepEqual(numberOp(st.name, c, '250'), { name: st.name, on: true, val: '"100"' })
  assert.deepEqual(numberOp(st.name, c, ''), { name: st.name, on: false })
  for (const bad of ['abc', '-5', '1e3', '$(x)', '7 %']) assert.equal(numberOp(st.name, c, bad), null, bad)

  const pw = META.LARP_HDR_PAPER_WHITE[3] as Extract<Control, { kind: 'number' }>
  assert.deepEqual([pw.min, pw.max, pw.unit], [80, 500, 'nits'])
  assert.equal(numberOp('LARP_HDR_PAPER_WHITE', pw, ''), null, 'no "unset" value: an empty field is refused')

  const sc = META.LARP_UPSCALER_SCALE[3] as Extract<Control, { kind: 'number' }>
  assert.deepEqual(numberOp('LARP_UPSCALER_SCALE', sc, '0,50'), { name: 'LARP_UPSCALER_SCALE', on: true, val: '"0.5"' })
})

test('text: typed text cannot break out of the script string', () => {
  assert.equal(quote(' info,a=debug '), '"info,a=debug"')
  assert.equal(quote('a"; Remove-Item x; "$env:X`n'), '"a; Remove-Item x; env:Xn"')
  const mon = META.LARP_MONITOR[3] as Extract<Control, { kind: 'text' }>
  assert.deepEqual(textOp('LARP_MONITOR', mon, '2'), { name: 'LARP_MONITOR', on: true, val: '"2"' })
  assert.deepEqual(textOp('LARP_MONITOR', mon, '  '), { name: 'LARP_MONITOR', on: false })
  const log = META.LARP_LOG[3] as Extract<Control, { kind: 'text' }>
  assert.equal(textOp('LARP_LOG', log, ''), null)
  assert.equal(showVal("Join-Path $bin 'dlss'"), 'bin\\dlss')
})

test('new: by the tag of the comment, else by the header the line sits under', () => {
  const sw = parse(
    [
      '$env:LARP_HDR = "1"  # quality: hdr',
      '# --- ab-1214 (12-09 evening): fork ports ---',
      '$env:LARP_HOLD_CLOCKS = "1"  # ab-1214 fps (VODKA): clocks',
      '$env:LARP_MESH_WARM = "1"  # ab-1209 fps (Bandaid): older, though under the header',
      '$env:LARP_TWIN_SKIP = "1"',
      '# --- ab-1215 (12-09 night): QoL ---',
      '$env:LARP_EXIT_GAME = "1"  # (DILIH): Exit Game in the pause menu',
      '# --- ab-1300: later ---',
      '# $env:LARP_FIRST_PERSON = "1"',
      '$env:LARP_SHADER_REPLACE = Join-Path $bin "x"',
    ].join('\r\n'),
  )
  const by = Object.fromEntries(sw.map(s => [s.name, featureOf(s)]))
  assert.equal(by.LARP_HDR.group, 'picture')
  assert.equal(by.LARP_HOLD_CLOCKS.group, 'new')
  assert.equal(by.LARP_HOLD_CLOCKS.home, 'performance')
  assert.equal(by.LARP_MESH_WARM.group, 'performance', "its own tag wins over the header's")
  assert.equal(by.LARP_TWIN_SKIP.group, 'new', 'no tag of its own: the header decides')
  assert.equal(by.LARP_EXIT_GAME.group, 'new')
  assert.equal(by.LARP_FIRST_PERSON.group, 'new', 'a newer ab number is new too')
  assert.equal(abTag(sw.find(s => s.name === 'LARP_FIRST_PERSON')!), 1300)
})

test('a switch the table does not know: generic, marked new, never guessed past its comment', () => {
  const [plain, offSwitch, number, odd] = parse(
    [
      '$env:LARP_FUTURE_THING = "1"  # some day',
      '# $env:LARP_FUTURE_OFF = "0"  # the thing is on by default; 0 = off',
      '# $env:LARP_FUTURE_MB = "0"  # megabytes',
      '$env:LARP_FUTURE_MODE = "fast"',
    ].join('\n'),
  )
  for (const s of [plain, offSwitch, number, odd]) {
    const f = featureOf(s)
    assert.equal(f.known, false)
    assert.equal(f.isNew, true)
    assert.equal(f.group, 'new')
  }
  assert.equal(featureOf(plain).label, 'future thing')
  assert.equal(featureOf(plain).hint, 'some day')
  assert.deepEqual(featureOf(plain).control, { kind: 'bool' })
  assert.deepEqual(featureOf(offSwitch).control, { kind: 'bool', inverted: true })
  assert.equal(featureOf(number).control.kind, 'raw', 'a commented "0" without "off" in its comment is not guessed')
  assert.equal(featureOf(odd).control.kind, 'raw')
})

test('shader sets: lines, then folders without a line, warnings, and what easy mode lists', () => {
  const s = one(
    [
      "$env:LARP_SHADER_REPLACE = Join-Path $bin 'shader-replace-200'  # default",
      "# $env:LARP_SHADER_REPLACE = Join-Path $here 'shader-packs\\forks'  # fork pack",
      "# $env:LARP_SHADER_REPLACE = Join-Path $here 'shader-packs\\forks-oceanfix'",
    ].join('\n'),
  )
  const pack = (dir: string, about = '') => ({ dir, val: `Join-Path $here 'shader-packs\\${dir}'`, about })
  const packs = [pack('safe-guess'), pack('forks'), pack('grp-gi-lighting', 'the default set + 23 rewritten shaders'), pack('grp-post'), pack('narrow-try')]
  assert.equal(packDir(packs[2].val), 'grp-gi-lighting')
  assert.equal(packDir("Join-Path $bin 'shader-replace-200'"), '')

  const all = shaderOptions(s, packs)
  assert.deepEqual(
    all.map(o => [o.label, o.warn]),
    [
      ['default', ''],
      ['experimental: post', ''],
      ['experimental: narrow try', ''],
      ['experimental: gi lighting', 'likely broken'],
      ['forks', 'broken indoors'],
      ['oceanfix', 'broken indoors'],
      ['safe guess', 'broken in game'],
    ],
    'a folder that is already a line is listed once',
  )
  assert.equal(all.filter(o => o.current).length, 1)
  assert.equal(all[0].current, true)
  assert.equal(all[3].tip, 'the default set + 23 rewritten shaders')
  assert.deepEqual(easyShaderOptions(all).map(o => o.easyLabel), ['standard'])

  // the saved pick is a set easy mode does not list: it is still shown as the current one
  const onForks = withEff(s, { on: true, val: "Join-Path $here 'shader-packs\\forks'" })
  const easy = easyShaderOptions(shaderOptions(onForks, packs))
  assert.deepEqual(easy.map(o => [o.easyLabel, o.current]), [['standard', false], ['other: forks', true]])

  // a saved pick whose folder is gone and has no line stays listed too
  const gone = withEff(s, { on: true, val: "Join-Path $here 'shader-packs\\grp-mesh'" })
  const left = shaderOptions(gone, [])
  assert.deepEqual(left.filter(o => o.current).map(o => o.label), ['experimental: mesh'])
  assert.deepEqual(easyShaderOptions(left).map(o => o.easyLabel), ['standard', 'test: mesh'])

  // the line switched off: nothing is current
  assert.equal(shaderOptions(withEff(s, { on: false, val: s.def.val }), packs).some(o => o.current), false)
})

test('the table: every entry has a group that exists and short lowercase words', () => {
  const ids = new Set(GROUPS.map(g => g.id))
  assert.equal(GROUPS[0].id, 'new')
  for (const [name, [label, home, hint]] of Object.entries(META)) {
    assert.ok(ids.has(home) && home !== 'new', `${name}: group ${home}`)
    assert.equal(label, label.toLowerCase(), `${name}: lowercase label`)
    assert.ok(label.length <= 40 && hint.length <= 80, `${name}: short`)
    assert.ok(!/[\u2013\u2014]/.test(label + hint), `${name}: no dashes`)
  }
})

test('experimental multiplayer: one on/off switch, off in the package script', () => {
  assert.deepEqual(META.LARP_NATIVE_MODS[3], { kind: 'bool' })
  assert.equal(META.LARP_NATIVE_MODS[1], 'game')
  assert.deepEqual(META.LARP_MODS[3], { kind: 'path' })
  const script = readFileSync(new URL('../../package/play/bin/launch.ps1', import.meta.url), 'utf8')
  const sw = parse(script).find(s => s.name === 'LARP_NATIVE_MODS')
  assert.ok(sw, 'the script has the line')
  assert.equal(boolOn({ kind: 'bool' }, sw.def), false, 'off by default: the game starts as always')
  assert.deepEqual(boolOp('LARP_NATIVE_MODS', { kind: 'bool' }, true), { name: 'LARP_NATIVE_MODS', on: true, val: '"1"' })
  // co-op: a text field, off in the script; typed text cannot break out of the script string
  assert.deepEqual(META.LARP_COOP[3], { kind: 'text', unset: 'off' })
  const coop = parse(script).find(s => s.name === 'LARP_COOP')
  assert.ok(coop && !coop.def.on, 'co-op is off in the package script')
  assert.deepEqual(textOp('LARP_COOP', { kind: 'text', unset: 'off' }, ' sixm-5nrh-cgnq-4tr4 '), { name: 'LARP_COOP', on: true, val: '"sixm-5nrh-cgnq-4tr4"' })
  // the folder line stays out: the default (bin\mods) is what the download fills
  assert.ok(!/\$env:LARP_MODS\b/.test(script))
})

// set CAUSEWAY_LIVE_SCRIPT to a daily script to check it against the table; unset: skipped
const LIVE = process.env.CAUSEWAY_LIVE_SCRIPT ?? ''
test('the daily script on this machine: every switch is in the table', { skip: (!LIVE || !existsSync(LIVE)) && 'CAUSEWAY_LIVE_SCRIPT not set to an existing script' }, () => {
  const sw = parse(readFileSync(LIVE, 'utf8').replace(/^\uFEFF/, ''))
  const unknown = sw.filter(s => !featureOf(s).known).map(s => s.name)
  assert.deepEqual(unknown, [], 'switches without a row of their own (they still show, as generic "new" rows)')
  for (const s of sw) {
    const f = featureOf(s)
    const c = f.control
    // the daily state must be expressible: a pick that is current, a number that parses
    if (c.kind === 'enum' || c.kind === 'variants') assert.ok(choiceIndex(choicesOf(s, c), s.def) >= 0, s.name)
    if (c.kind === 'number' && s.def.on) {
      assert.deepEqual(numberOp(s.name, c, numberShown(c, s.def)), { name: s.name, on: true, val: s.def.val }, `${s.name}: its daily value survives the field`)
    }
    if (c.kind === 'bool') {
      // every on/off switch of the script has only 0/1 lines, and only the inverted ones have "0"
      const vals = s.lines.map(l => l.val)
      assert.ok(vals.every(v => v === '"0"' || v === '"1"'), `${s.name}: ${vals}`)
      assert.equal(vals.includes('"0"'), !!c.inverted, `${s.name}: inverted exactly when its line is "0"`)
      // toggling to the daily state gives the daily line state back
      const back = boolOp(s.name, c, boolOn(c, s.def))
      assert.equal(back.on, s.def.on, s.name)
    }
    if (c.kind === 'path') assert.match(s.def.val, /^Join-Path/, s.name)
  }
})
