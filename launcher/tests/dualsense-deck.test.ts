import assert from 'node:assert/strict'
import { test } from 'node:test'
import {
  DUALSENSE_PRESETS,
  activePresetId,
  dsSwitchBool,
  dsSwitchInt,
  filterPresetOps,
  isLowBattery,
  padConnectionBadge,
} from '../src/dualsense-deck.ts'
import type { SwitchView } from '../src/types.ts'

function sw(name: string, on: boolean, val: string): SwitchView {
  return {
    name,
    note: '',
    section: '',
    lines: [{ index: 0, off: !on, val, note: '' }],
    def: { on: false, val },
    eff: { on, val },
    overridden: on,
  }
}

test('exposes all 4 DualSense feel presets and matches active state', () => {
  assert.deepEqual(
    DUALSENSE_PRESETS.map(p => p.id),
    ['ps5_native', 'wireless_crisp', 'punchy', 'quiet'],
  )
  const nativeSwitches = [
    sw('LARP_DS_HAPTICS', true, '"1"'),
    sw('LARP_DS_TRIGGERS', true, '"1"'),
    sw('LARP_DS_BT_BUFFER_MS', true, '"64"'),
    sw('LARP_DS_RUMBLE_SYNTH', false, '"1"'),
  ]
  assert.equal(activePresetId(nativeSwitches), 'ps5_native')
  assert.equal(filterPresetOps(DUALSENSE_PRESETS[0], nativeSwitches).length, 4)

  const nativeUnsetBuf = [
    sw('LARP_DS_HAPTICS', true, '"1"'),
    sw('LARP_DS_TRIGGERS', true, '"1"'),
    sw('LARP_DS_BT_BUFFER_MS', false, '"64"'),
    sw('LARP_DS_RUMBLE_SYNTH', false, '"1"'),
  ]
  assert.equal(activePresetId(nativeUnsetBuf), 'ps5_native')

  const customBuf = [
    sw('LARP_DS_HAPTICS', true, '"1"'),
    sw('LARP_DS_TRIGGERS', true, '"1"'),
    sw('LARP_DS_TRIGGER_STRENGTH', false, '"100"'),
    sw('LARP_DS_BT_BUFFER_MS', true, '"128"'),
    sw('LARP_DS_RUMBLE_SYNTH', false, '"1"'),
    sw('LARP_DS_LOW_BATTERY_PULSE', false, '"0"'),
  ]
  assert.equal(activePresetId(customBuf), null)
})

test('formats USB, Bluetooth, low-battery and standby badges cleanly', () => {
  assert.equal(padConnectionBadge(null).label, 'Standby')
  const bt = padConnectionBadge({ connection: 'bluetooth', batteryPct: 12, charging: false, btRateHz: 118 })
  assert.equal(bt.label, 'Bluetooth')
  assert.equal(bt.tone, 'warn')
  assert.equal(bt.batteryText, '12% · Low')
  assert.equal(bt.rateText, '118 Hz')
  assert.equal(isLowBattery({ connection: 'bluetooth', batteryPct: 12, charging: false }), true)
  assert.equal(isLowBattery({ connection: 'bluetooth', batteryPct: 12, charging: true }), false)

  const usb = padConnectionBadge({ connection: 'usb', batteryPct: 80, charging: true })
  assert.equal(usb.label, 'USB')
  assert.equal(usb.tone, 'ok')
  assert.equal(usb.batteryText, '80% · Charging')
  assert.equal(usb.rateText, 'Wired')
})

test('reads DualSense integer and boolean switch helpers', () => {
  const list = [
    sw('LARP_DS_BT_BUFFER_MS', true, '"48"'),
    sw('LARP_DS_LOW_BATTERY_PULSE', true, '"0"'),
  ]
  assert.equal(dsSwitchInt(list, 'LARP_DS_BT_BUFFER_MS', 64), 48)
  assert.equal(dsSwitchInt(list, 'LARP_DS_IDLE_MINUTES', 0), 0)
  assert.equal(dsSwitchBool(list, 'LARP_DS_LOW_BATTERY_PULSE', true), false)
  assert.equal(dsSwitchBool(list, 'LARP_DS_RUMBLE_SYNTH', false), false)
})
