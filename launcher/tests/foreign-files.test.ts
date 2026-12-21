import { test } from 'node:test'
import assert from 'node:assert/strict'
import { foreignGroups, foreignPromptText, foreignSummary, foreignWarning } from '../src/foreign-files.ts'

test('foreign files group by tool in a stable order with sorted paths', () => {
  const files = [
    { path: 'bin\\winmm.dll', kind: 'Other' },
    { path: 'bin\\OptiScaler.ini', kind: 'OptiScaler' },
    { path: 'bin\\ReShade64.dll', kind: 'ReShade' },
    { path: 'bin\\dxgi.dll', kind: 'OptiScaler' },
    { path: 'bin\\SpecialK.dll', kind: 'Special K' },
    { path: 'bin\\winmm.dll', kind: 'Other' },
  ]
  assert.deepEqual(foreignGroups(files), [
    { kind: 'OptiScaler', label: 'OptiScaler', paths: ['bin\\OptiScaler.ini', 'bin\\dxgi.dll'] },
    { kind: 'ReShade', label: 'ReShade', paths: ['bin\\ReShade64.dll'] },
    { kind: 'Special K', label: 'Special K', paths: ['bin\\SpecialK.dll'] },
    { kind: 'Other', label: 'Other loaders', paths: ['bin\\winmm.dll'] },
  ])
  assert.equal(
    foreignSummary(files),
    'OptiScaler: bin\\OptiScaler.ini, bin\\dxgi.dll; ReShade: bin\\ReShade64.dll; Special K: bin\\SpecialK.dll; Other loaders: bin\\winmm.dll',
  )
  assert.equal(foreignSummary([]), '')
})

test('foreign prompt names OptiScaler when present and always offers move aside', () => {
  const files = [{ path: 'bin\\dxgi.dll', kind: 'OptiScaler' }]
  const text = foreignPromptText(files, true)
  assert.match(text, /OptiScaler can replace or hook game files/)
  assert.match(text, /bin\\dxgi\.dll/)
  assert.match(text, /move them aside to play\\mods-off/i)
  assert.match(foreignWarning(false), /can cause crashes or graphics hangs/)
  assert.doesNotMatch(foreignWarning(false), /OptiScaler/)
})
