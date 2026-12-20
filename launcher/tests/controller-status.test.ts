import { test } from 'node:test'
import assert from 'node:assert/strict'
import { motionDetails, motionReport, padDetails, padLabel, padReport } from '../src/controller-status.ts'

const prefix = 'larp_hle::modules::gameinput::'

test('motion needs a real SDL sensor response and keeps a first success for mixed pads', () => {
  const ok = { target: prefix + 'sdl', text: 'gyro aim: SDL motion ready, hold LT on foot slot=1' }
  const no = { ...ok, text: 'gyro aim: no SDL motion sensor, using the stick slot=0' }
  assert.equal(motionReport('none', [{ ...ok, target: 'log' }], false), 'none')
  assert.equal(motionReport('none', [no], false), 'missing')
  assert.equal(motionReport('missing', [ok, no], false), 'ready')
  assert.equal(motionReport('ready', [no], false), 'ready')
  assert.equal(motionReport('ready', [], true), 'none')
  assert.match(motionDetails('missing'), /right stick still works/)
})
const host = prefix + 'playstation::host'
const output = prefix + 'haptics::player'
const armed = { target: output, text: 'haptics: no USB audio endpoint. Bluetooth output enabled for a connected DualSense (LARP_DS_BT_HAPTICS)' }
const sent = { target: host, text: 'DualSense Bluetooth haptics: sent first actuator report' }
const failed = { target: host, text: 'DualSense Bluetooth haptics write failed. Keeping rumble and retrying after two seconds' }
const usb = { target: output, text: "haptics: playing on the controller's channels 3 and 4" }
const lost = { target: output, text: 'haptics: playback stopped; looking for the controller again' }

test('an enabled Bluetooth transport does not imply a report was sent', () => {
  assert.equal(padReport('none', [armed], false), 'armed')
  assert.match(padDetails('armed'), /No wireless actuator report/)
  assert.equal(padReport('none', [armed, sent, armed], false), 'sent')
  assert.equal(padReport('sent', [], false), 'sent')
  assert.match(padLabel('sent'), /report sent/)
})

test('the last reported handoff, failed write or successful retry wins', () => {
  assert.equal(padReport('sent', [failed, armed], false), 'retry')
  assert.equal(padReport('retry', [sent], false), 'sent')
  assert.equal(padReport('sent', [usb], false), 'usb')
  assert.equal(padReport('usb', [lost], false), 'lost')
  assert.equal(padReport('none', [usb, lost, armed], false), 'armed')
  assert.equal(padReport('lost', [armed, sent], false), 'sent')
})

test('rotated logs and unrelated loggers cannot claim wireless output', () => {
  assert.equal(padReport('sent', [], true), 'none')
  assert.equal(padReport('retry', [armed], true), 'armed')
  assert.equal(padReport('none', [{ ...sent, target: 'other' }, { ...usb, target: host }], false), 'none')
  const error = { target: prefix + 'haptics', text: 'haptics: not hooked, private details' }
  assert.equal(padReport('none', [error], false), 'unavailable')
  assert.doesNotMatch(padDetails('unavailable'), /private/)
})
