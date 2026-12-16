import test from 'node:test'
import assert from 'node:assert/strict'
import { coastArt } from '../src/coast.ts'
import { PALETTE_PRESETS, THEME_TOKENS, buildThemeForPreset, detectActivePreset, resolveEffectiveTokens } from '../src/palette.ts'

test('Coast and existing palettes retain their identity and all color tokens', () => {
  for (const preset of PALETTE_PRESETS) {
    const theme = buildThemeForPreset(preset.id)
    assert.equal(detectActivePreset(theme), preset.id)
    const tokens = resolveEffectiveTokens(theme)
    for (const { key } of THEME_TOKENS) assert.match(tokens[key], /^#[a-f0-9]{6}$/i)
  }
  const custom = { preset: 'ember', colors: { accent: '#abcdef' } }
  assert.equal(detectActivePreset(custom), 'ember')
  assert.equal(resolveEffectiveTokens(custom).accent.toLowerCase(), '#abcdef')
})

test('the Play illustration is a local SVG with no external references', () => {
  assert.ok(coastArt.startsWith('data:image/svg+xml'))
  const svg = decodeURIComponent(coastArt.slice(coastArt.indexOf(',') + 1))
  assert.match(svg, /<svg xmlns=/)
  assert.doesNotMatch(svg, /<script|<image|href="[^#]|url\([^)#]/i)
})
