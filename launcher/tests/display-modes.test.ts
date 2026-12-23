import { test } from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { availableModes, consoleScale, frameBudget, framePairs, modes, profilePicture, requestedFrames, renderGrid, scaleModes, scaleNumber, screenInfo, supportsWide1080 } from '../src/display-modes.ts'

const desktop = { width: 5120, height: 1440, refresh: 120 }
const remote = { width: 1024, height: 768, refresh: 60 }

test('F10 multiplier labels and script digits have the same output budget', () => {
  for (const s of ['3x', '3×', ' 3X ']) assert.equal(frameBudget('40', s, remote), frameBudget('40', '3', remote))
  assert.equal(frameBudget('30', '4x', desktop), frameBudget('30', '4', desktop))
  assert.equal(frameBudget('60', '2x', null), frameBudget('60', '2', null))
  for (const s of ['1x', '4.0', 'x3', '0x3', '3x!', '2x3', '4 xx', '5']) {
    assert.equal(requestedFrames(s), '')
  }
  assert.doesNotMatch(frameBudget('30', '4x', remote, 'off', 'dlss'), /FPS/)
  assert.match(frameBudget('40', '3x', null, 'dlss', 'fsr'), /80 FPS at 2×/)
  assert.match(frameBudget('40', '3x', null, 'fsr', 'streamline'), /120 FPS at 3×/)
  assert.equal(requestedFrames('3x', '0'), '')
})

test('Series S substitutes Quality only at the native threshold', () => {
  assert.equal(consoleScale(.98, true), 2 / 3)
  assert.equal(consoleScale(1, true), 2 / 3)
  assert.equal(consoleScale(1, false), 1)
  assert.equal(consoleScale(.979, true), .979)
  assert.equal(consoleScale(.4, true), .4)
  for (const n of [null, NaN, Infinity, 0, 1.1]) assert.equal(consoleScale(n, true), null)
  assert.deepEqual(renderGrid('5120x1440', consoleScale(1, true)), renderGrid('5120x1440', scaleNumber('quality')))
})

test('Play explains the selected picture without a switch count', () => {
  assert.equal(profilePicture('dlss-rr', .5), 'DLSS RR · 50% scale')
  assert.equal(profilePicture('dlss', .4), 'DLSS · 40% scale')
  assert.equal(profilePicture('fsr', null), 'FSR')
  assert.equal(profilePicture('toString', 1), '')
})

test('pairing changes the cap and multiplier and respects fixed FSR and disabled paths', () => {
  for (const path of ['streamline', 'ngx', '']) {
    const options = framePairs('dlss-rr', path)
    assert.deepEqual(options.filter(x => x.target === 120).map(x => x.id), ['30x4', '40x3', '60x2'])
    assert.deepEqual(framePairs('off', path), [])
    assert.equal(framePairs('fsr', path).length, path ? 9 : 3)
    assert.deepEqual(framePairs('0', path), [])
    assert.equal(framePairs(path, '2').length, 3)
  }
  assert.deepEqual(framePairs('', 'fsr').map(p => p.target), [60, 80, 120])
})

test('every listed size maps to the corresponding pair in the layer', () => {
  const table = readFileSync(new URL('../../crates/larp-game/src/settings.rs', import.meta.url), 'utf8')
    .split('key: "resolution",')[1].split('env: Some("LARP_RESOLUTION")')[0]
  assert.match(table, /choices:\s*&RESOLUTIONS,/)
  // The Mac launcher and the guest share this list. Rust tests check the
  // generated names and the packed values actually consumed by the layer.
  const outputs = readFileSync(new URL('../../crates/larp-core/src/display.rs', import.meta.url), 'utf8')
    .split('= outputs![')[1].split('];')[0]
  const rows = [...outputs.matchAll(/\((\d+),\s*(\d+)\)/g)]
  assert.equal(rows.length, 14)
  assert.deepEqual(modes, rows.map(([, w, h]) => w + 'x' + h))
  assert.deepEqual(availableModes(true).filter(k => !availableModes(false).includes(k)), ['3840x1080', '2560x1080'])
  assert.equal(supportsWide1080('v51', true), false)
  assert.equal(supportsWide1080('v52', false), true)
  assert.equal(supportsWide1080('private', true), true)
  assert.equal(supportsWide1080(undefined, false), false)
})

test('compare the physical mode without changing the output on remote screens', () => {
  assert.match(screenInfo(remote, '5120x1440'), /1024×768 at 60 Hz.*shapes differ/)
  assert.match(screenInfo(desktop, '3840x1080'), /56%/)
  assert.match(screenInfo(desktop, '5120x1440'), /matches/)
  assert.match(screenInfo(desktop, '3440x1440'), /shapes differ/)
  assert.match(screenInfo(remote, ''), /game or F10/)
  assert.doesNotMatch(screenInfo({ ...remote, refresh: 1 }, ''), /Hz/)
  assert.match(screenInfo(desktop, '320x240'), /custom/)
  assert.match(screenInfo(null, '5120x1440'), /next start/)
})

test('base budget and hypothetical generated target are separate from the desktop and measured output', () => {
  assert.equal(frameBudget('40', '3', remote), '25.0 ms per base frame · Up to 120 FPS at 3× · primary display 60 Hz')
  assert.equal(frameBudget('30', '4', desktop), '33.3 ms per base frame · Up to 120 FPS at 4×')
  assert.equal(frameBudget('60', 'off', null), '16.7 ms per base frame')
  assert.doesNotMatch(frameBudget('40', '3', { ...desktop, refresh: 119 }), /Hz/)
  assert.doesNotMatch(frameBudget('0', '4', remote), /NaN|Infinity|ms|Hz/)
})

test('render scale uses the layer grid and respects the lighting limit and F10 names', () => {
  assert.deepEqual(renderGrid('5120x1440', scaleNumber('Performance')), { width: 2560, height: 720, limited: false, percent: 25 })
  assert.deepEqual(renderGrid('5120 × 1440', scaleNumber('0.4')), { width: 2048, height: 576, limited: false, percent: 16 })
  assert.deepEqual(renderGrid('5120x1440', scaleNumber('native')), { width: 4096, height: 1152, limited: true, percent: 64 })
  assert.equal(renderGrid('5120x1440', 1, false)?.width, 5120)
  assert.equal(renderGrid('3840x1080', .5)?.height, 544)
  assert.equal(renderGrid('1920x1080', 1)?.height, 1072)
  assert.equal(renderGrid('', 0.4), null)
  assert.equal(renderGrid('desktop', 1), null)
  assert.equal(scaleNumber(' Quality ', false), null)
  assert.equal(scaleNumber(' 0.333 '), 0.333)
  for (const s of ['', 'Ultra', '.3', '2', 'NaN', '50%', '1.0x', '0x1']) assert.equal(scaleNumber(s), null)
  for (const {name, value} of scaleModes) if (name) assert.equal(scaleNumber(name), Number(value))
})
