import test from 'node:test'
import assert from 'node:assert/strict'
import { MFG_DOWNLOAD_LABEL, mfgInstalled, mfgLabel, mfgStatus, mfgWarning } from '../src/mfg.ts'

test('MFG Unlocker status names managed paths and warns on two proxies', () => {
  assert.equal(mfgStatus([]), 'Not installed in bin\\mfg.')
  assert.equal(mfgStatus(['MFGUnlocker.dll']), 'Installed: bin\\mfg\\MFGUnlocker.dll')
  assert.equal(mfgStatus(['MFGUnlocker.dll', 'winmm.dll']), 'Installed: bin\\mfg\\MFGUnlocker.dll, bin\\mfg\\winmm.dll')
  assert.equal(mfgWarning(['MFGUnlocker.dll']), '')
  assert.match(mfgWarning(['MFGUnlocker.dll', 'winmm.dll']), /Keep one DLL/)
  assert.deepEqual(mfgInstalled(undefined), [])
  assert.deepEqual(mfgInstalled({ installed: ['winmm.dll'] }), ['winmm.dll'])
  assert.equal(mfgLabel({ installed: [] }), MFG_DOWNLOAD_LABEL)
  assert.equal(mfgLabel({ installed: [], downloadLabel: 'Pinned build' }), 'Pinned build')
  assert.equal(mfgLabel(null), 'Download MFG-Unlocker 1.7.3')
})
