// Global command palette: the pure search, ranking and key rules (src/command.ts).
// node --test tests/command.test.ts. No DOM: the overlay itself is wired in main.ts.

import assert from 'node:assert/strict'
import { test } from 'node:test'

import {
  buildCommandIndex,
  commandWords,
  isPaletteShortcut,
  moveSelection,
  paletteCurrentValue,
  paletteMayOpen,
  scoreCommand,
  searchCommands,
  shortSwitchName,
  switchCommand,
} from '../src/command.ts'
import type { SwitchCommandSource } from '../src/command.ts'

const SWITCHES: SwitchCommandSource[] = [
  { name: 'LARP_FRAME_WARP', label: 'Reflex 2 Frame Warp', hint: 'RTX only; your nvngx_latewarp.dll. Warps with Streamline FG', section: 'Frame generation and shaders', currentValue: 'Off' },
  { name: 'LARP_FRAME_WARP_FG_FIELD', label: 'Frame Warp distortion field', hint: 'On by default. DLSS-G gets the warped picture', section: 'Frame generation and shaders', currentValue: 'On' },
  { name: 'LARP_HDR', label: 'HDR10', hint: 'HDR output when Windows HDR is on', section: 'Picture', currentValue: 'On' },
  { name: 'LARP_UPSCALER', label: 'Upscaler', hint: 'DLSS on RTX, FSR on AMD', section: 'Picture', currentValue: 'DLSS' },
  { name: 'LARP_UPSCALER_SCALE', label: 'Render scale', hint: '0.5 is Performance', section: 'Picture', currentValue: '0.5 x' },
  { name: 'LARP_RT_PRESET', label: 'Faster ray tracing', hint: 'Fast = cheaper RT settings', section: 'Picture', currentValue: 'Normal' },
]
const PAGES = [
  { id: 'play', label: 'Play', keywords: 'home start game' },
  { id: 'switches', label: 'Switches', keywords: 'all toggles' },
  { id: 'setup', label: 'PC setup', keywords: 'checks driver' },
  { id: 'settings', label: 'Settings', keywords: 'about updates' },
  { id: 'console', label: 'Console', keywords: 'log live' },
]
const INDEX = buildCommandIndex(SWITCHES, PAGES)
const titles = (q: string, limit?: number) => searchCommands(INDEX, q, limit).map(i => i.title)

test('the index carries actions, pages and switches with their targets', () => {
  const warp = INDEX.find(i => i.switchName === 'LARP_FRAME_WARP')!
  assert.equal(warp.kind, 'switch')
  assert.match(warp.keywords, /LARP_FRAME_WARP/)
  assert.match(warp.keywords, /frame warp/)
  assert.match(warp.subtitle, /Off/)
  assert.equal(INDEX.find(i => i.tab === 'console')?.kind, 'page')
  const acts = INDEX.filter(i => i.kind === 'action')
  assert.deepEqual(acts.slice(0, 4).map(a => a.action), ['support', 'export-logs', 'open-logs', 'copy-support-report'])
  assert.ok(acts.some(a => a.action === 'toggle-density'))
  assert.ok(acts.some(a => a.action === 'check-updates'))
  assert.ok(acts.some(a => a.action === 'switches-tag' && a.tag === 'new'))
  assert.ok(acts.some(a => a.action === 'switches-tag' && a.tag === 'changed'))
  assert.equal(switchCommand(SWITCHES[2]).switchName, 'LARP_HDR')
  assert.equal(shortSwitchName('LARP_FRAME_WARP_FG_FIELD'), 'frame warp fg field')
})

test('F10 and controller tools open directly from search', () => {
  assert.equal(searchCommands(INDEX, 'F10 settings')[0]?.action, 'f10-edit')
  assert.equal(searchCommands(INDEX, 'test and tune')[0]?.action, 'pad-test')
})

test('an empty query shows actions first, then switches, then pages', () => {
  const all = searchCommands(INDEX, '', 100)
  assert.equal(all.length, INDEX.length)
  assert.equal(all[0].kind, 'action')
  const kinds = [...new Set(all.map(i => i.kind))]
  assert.deepEqual(kinds, ['action', 'switch', 'page'])
  // the quick actions include the co-op recap refresh
  assert.ok(INDEX.some(i => i.action === 'refresh-coop-recap'))
  assert.equal(searchCommands(INDEX, '   ', 3).length, 3)
  assert.equal(searchCommands(INDEX, '', 0).length, 0)
})

test('exact and prefix matches rank above substring and hint matches', () => {
  // the Upscaler switch itself beats a hint that merely mentions upscaling
  assert.equal(titles('upscaler')[0], 'Upscaler')
  assert.ok(titles('upscaler').includes('Render scale') === false || titles('upscaler').indexOf('Render scale') > 0)
  // a page named exactly beats switches that only carry the word in a hint
  assert.equal(titles('switches')[0], 'Switches')
  assert.equal(titles('play')[0], 'Play')
  // prefix of the label beats a word buried in a hint
  const warp = titles('frame warp')
  assert.ok(warp.indexOf('Reflex 2 Frame Warp') <= warp.indexOf('Frame Warp distortion field'))
})

test('search is case-insensitive and reads switch names as words', () => {
  assert.deepEqual(titles('FRAME WARP'), titles('frame warp'))
  assert.deepEqual(titles('LARP_FRAME_WARP'), titles('larp frame warp'))
  assert.ok(titles('LARP_HDR').includes('HDR10'))
  assert.deepEqual(commandWords('Frame-Warp_FG!'), ['frame', 'warp', 'fg'])
})

test('fuzzy letters in order still find a switch, gibberish finds nothing', () => {
  assert.ok(titles('fw').includes('Reflex 2 Frame Warp'))
  assert.ok(titles('frmw').length > 0)
  assert.deepEqual(titles('zzqqx'), [])
  // every word must match somewhere: one good word cannot carry a bad one
  assert.deepEqual(titles('frame zzqqx'), [])
  assert.ok(scoreCommand(INDEX.find(i => i.title === 'Export logs zip')!, 'export') !== null)
  assert.equal(scoreCommand(INDEX.find(i => i.title === 'Play')!, 'export'), null)
})

test('the current value and the section are searchable', () => {
  assert.ok(titles('picture').length > 0)
  assert.ok(titles('0.5').some(t => t === 'Render scale'))
  assert.ok(titles('dlss').includes('Upscaler'))
})

test('the limit cuts the tail, keeping the best matches', () => {
  assert.equal(searchCommands(INDEX, 'frame', 2).length, 2)
  assert.equal(searchCommands(INDEX, 'frame', 2)[0], searchCommands(INDEX, 'frame', 50)[0])
})

test('selection movement wraps and survives an empty list', () => {
  assert.equal(moveSelection(0, 1, 5), 1)
  assert.equal(moveSelection(4, 1, 5), 0)
  assert.equal(moveSelection(0, -1, 5), 4)
  assert.equal(moveSelection(-1, 1, 5), 1)
  assert.equal(moveSelection(-1, -1, 5), 4)
  assert.equal(moveSelection(2, 0, 0), -1)
  assert.equal(moveSelection(0, 1, -3), -1)
})

test('only Ctrl or Cmd with K (no alt) opens the palette', () => {
  assert.ok(isPaletteShortcut({ key: 'k', ctrlKey: true }))
  assert.ok(isPaletteShortcut({ key: 'K', metaKey: true }))
  assert.ok(!isPaletteShortcut({ key: 'k' }))
  assert.ok(!isPaletteShortcut({ key: 'k', ctrlKey: true, altKey: true }))
  assert.ok(!isPaletteShortcut({ key: 'x', ctrlKey: true }))
  assert.ok(!isPaletteShortcut({ key: 'f', ctrlKey: true }))
})

test('sensitive switch values are masked in the palette index', () => {
  assert.equal(paletteCurrentValue('LARP_COOP', 'sixm-abcd-efgh-ijkl-mnop', true), 'set')
  assert.equal(paletteCurrentValue('LARP_COOP_NAME', 'BuddyPal', true), 'set')
  // unset switches keep their plain unset wording, and ordinary switches are untouched
  assert.equal(paletteCurrentValue('LARP_COOP', 'Off', false), 'Off')
  assert.equal(paletteCurrentValue('LARP_HDR', 'HDR10', true), 'HDR10')
  // and the masked value is what the index carries, in subtitle and keywords alike
  const masked = buildCommandIndex(
    [{ name: 'LARP_COOP', label: 'Co-op with a friend', hint: 'host or join', section: 'Game', currentValue: paletteCurrentValue('LARP_COOP', 'sixm-abcd-efgh', true) }],
    [],
  )
  const item = masked.find(i => i.switchName === 'LARP_COOP')!
  assert.ok(item.subtitle.includes('set'))
  assert.ok(!item.subtitle.includes('sixm') && !item.keywords.includes('sixm-abcd'))
})

test('the palette does not open over a sheet, the news, prep or the intro', () => {
  assert.ok(paletteMayOpen({}))
  assert.ok(!paletteMayOpen({ sheetOpen: true }))
  assert.ok(!paletteMayOpen({ newsOpen: true }))
  assert.ok(!paletteMayOpen({ prepOpen: true }))
  assert.ok(!paletteMayOpen({ tourOpen: true }))
})

test('section commands route searches straight to the relevant tools', () => {
  for (const [query, id] of [
    ['optional runtimes', 'settings:addons'], ['save backups', 'settings:storage'],
    ['controller test', 'settings:controls'], ['fastermp', 'game:multiplayer'],
    ['compare sessions', 'action:compare'], ['weather rain', 'game:world'], ['pinned switches', 'game:favorites'],
  ]) assert.ok(searchCommands(INDEX, query, 5).some(item => item.id === id), query)
})
