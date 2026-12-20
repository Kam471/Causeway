import { test } from 'node:test'
import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { readFileSync } from 'node:fs'
import { macTheme } from '../src/macos-appearance.ts'
import { PALETTE_PRESETS } from '../src/palette.ts'
import { artFor, lookPicker, playLook } from '../src/play-look.ts'

test('the Mac launcher can use each desktop preset and ignores invalid stored colors', () => {
  for (const preset of PALETTE_PRESETS) assert.equal(macTheme(preset.id), preset)
  assert.equal(macTheme('system'), null)
  for (const raw of [null, '', 'SYSTEM', '#fff', 'constructor', 'coast;opacity:0']) {
    assert.equal(macTheme(raw)?.id, 'coast')
  }
})

test('the local Play illustration is the reviewed artwork and stays under 400 KiB', () => {
  const art = readFileSync(new URL(artFor('lagoon', ''), import.meta.url))
  assert.ok(art.length < 400 * 1024)
  assert.equal(art.toString('ascii', 8, 12), 'WEBP')
  assert.equal(createHash('sha256').update(art).digest('hex'), '8a0f3d95a384a1e25987e47a0f0846a62ce58f055c7fabf4bec8f88d44416202')
})

test('the two new README views are the reviewed launcher previews with example data', () => {
  for (const [view, sha] of [
    ['home', 'cc88e8087f5bcb5c17f9483558c710621d92bfa08ebb32df263c64d79a3343bb'],
    ['f10', 'c2919e0fcabd7c5b0f9ce84cd33bc9b32bf182104e71041af04dc003215814b4'],
  ]) {
    const png = readFileSync(new URL(`../../docs/images/launcher-${view}.png`, import.meta.url))
    assert.ok(png.length <= 768 * 1024)
    assert.equal(png.toString('hex', 0, 8), '89504e470d0a1a0a')
    assert.equal(createHash('sha256').update(png).digest('hex'), sha, view)
  }
})

test('Play screen restores only local choices and Compact leaves the image unloaded', () => {
  assert.equal(artFor('compact', 'classic.svg'), '')
  assert.equal(artFor('classic', 'classic.svg'), 'classic.svg')
  for (const raw of [null, '', 'other', 'constructor', 'https://example.org/image']) {
    assert.equal(playLook(raw), 'lagoon')
  }
  for (const key of ['classic', 'lagoon', 'compact'] as const) {
    assert.equal(playLook(key), key)
    const picker = lookPicker(key, 'classic.svg')
    assert.equal(picker.match(/aria-pressed="true"/g)?.length, 1)
    assert.ok(picker.includes(`data-look-choice="${key}" aria-pressed="true"`))
  }
})
