// DualSense Live Deck: pure status formatting, 1-click feel presets,
// and inline control descriptors for v72 Bluetooth/haptics switches.

import type { Op } from './features.ts'
import type { SwitchView } from './types.ts'

export interface PadStatus {
  connection: 'usb' | 'bluetooth' | 'none' | string
  batteryPct: number | null
  charging?: boolean
  btRateHz?: number | null
  btHapticsActive?: boolean
  updatedAt?: number | null
  deviceName?: string | null
}

export interface DualSensePreset {
  id: 'ps5_native' | 'wireless_crisp' | 'punchy' | 'quiet'
  label: string
  tagline: string
  ops: Op[]
}

export const DUALSENSE_PRESETS: readonly DualSensePreset[] = [
  {
    id: 'ps5_native',
    label: 'PS5 Native',
    tagline: 'Balanced haptics & triggers',
    ops: [
      { name: 'LARP_DS_HAPTICS', on: true, val: '"1"' },
      { name: 'LARP_DS_TRIGGERS', on: true, val: '"1"' },
      { name: 'LARP_DS_BT_BUFFER_MS', on: true, val: '"64"' },
      { name: 'LARP_DS_RUMBLE_SYNTH', on: false },
    ],
  },
  {
    id: 'wireless_crisp',
    label: 'Wireless Crisp',
    tagline: 'Low-latency BT + rate guard',
    ops: [
      { name: 'LARP_DS_HAPTICS', on: true, val: '"1"' },
      { name: 'LARP_DS_BT_HAPTICS', on: false }, // inverted: unset = on
      { name: 'LARP_DS_BT_BUFFER_MS', on: true, val: '"64"' },
      { name: 'LARP_DS_BT_MIN_RATE', on: true, val: '"100"' },
      { name: 'LARP_DS_RUMBLE_SYNTH', on: true, val: '"1"' },
      { name: 'LARP_DS_HID_RETRY', on: false }, // inverted: unset = on
    ],
  },
  {
    id: 'punchy',
    label: 'Punchy',
    tagline: '100% triggers + synth rumble',
    ops: [
      { name: 'LARP_DS_HAPTICS', on: true, val: '"1"' },
      { name: 'LARP_DS_TRIGGERS', on: true, val: '"1"' },
      { name: 'LARP_DS_RUMBLE_SYNTH', on: true, val: '"1"' },
      { name: 'LARP_DS_TRIGGER_STRENGTH', on: true, val: '"100"' },
      { name: 'LARP_DS_LIGHTBAR_TITLE', on: true, val: '"1"' },
    ],
  },
  {
    id: 'quiet',
    label: 'Quiet',
    tagline: 'Soft triggers, no battery pulse',
    ops: [
      { name: 'LARP_DS_TRIGGER_STRENGTH', on: true, val: '"40"' },
      { name: 'LARP_DS_RUMBLE_SYNTH', on: false },
      { name: 'LARP_DS_LOW_BATTERY_PULSE', on: true, val: '"0"' },
    ],
  },
]

function unq(v: string): string {
  return v.trim().replace(/^["']|["']$/g, '').toLowerCase()
}

export function filterPresetOps(preset: DualSensePreset, switches: readonly SwitchView[]): Op[] {
  const known = new Set(switches.map(s => s.name))
  return preset.ops.filter(op => known.has(op.name))
}

// Layer defaults when numeric/boolean switches are unset, so presets stay highlighted
const UNSET_DEFAULTS: Readonly<Record<string, string>> = {
  LARP_DS_BT_BUFFER_MS: '64',
  LARP_DS_BT_MIN_RATE: '100',
  LARP_DS_TRIGGER_STRENGTH: '100',
  LARP_DS_LOW_BATTERY_PULSE: '1',
}

export function activePresetId(switches: readonly SwitchView[]): DualSensePreset['id'] | null {
  const byName = new Map(switches.map(s => [s.name, s]))
  for (const preset of DUALSENSE_PRESETS) {
    const ops = preset.ops.filter(op => byName.has(op.name))
    if (!ops.length) continue
    const matches = ops.every(op => {
      const s = byName.get(op.name)!
      if (!op.on) return !s.eff.on
      const target = unq(op.val ?? '')
      if (s.eff.on) return unq(s.eff.val) === target
      const def = UNSET_DEFAULTS[op.name]
      return def !== undefined && unq(def) === target
    })
    if (matches) return preset.id
  }
  return null
}

export function isLowBattery(status: PadStatus | null | undefined): boolean {
  return !!status && typeof status.batteryPct === 'number' && status.batteryPct <= 15 && !status.charging
}

export function padConnectionBadge(status: PadStatus | null | undefined): {
  label: string
  tone: 'ok' | 'info' | 'warn' | 'muted'
  batteryText: string
  rateText: string
} {
  if (!status || status.connection === 'none') {
    return { label: 'Standby', tone: 'muted', batteryText: '—', rateText: '—' }
  }
  const conn = status.connection.toLowerCase()
  const isBt = conn === 'bluetooth' || conn === 'bt'
  const isUsb = conn === 'usb' || conn === 'wired'
  const label = isUsb ? 'USB' : isBt ? 'Bluetooth' : status.connection
  const low = isLowBattery(status)
  const tone = low ? 'warn' : isUsb ? 'ok' : isBt ? 'info' : 'muted'
  const batteryText = typeof status.batteryPct === 'number'
    ? `${Math.max(0, Math.min(100, Math.round(status.batteryPct)))}%${status.charging ? ' · Charging' : low ? ' · Low' : ''}`
    : '—'
  const rateText = isBt && typeof status.btRateHz === 'number' && status.btRateHz > 0
    ? `${Math.round(status.btRateHz)} Hz`
    : isUsb ? 'Wired' : '—'
  return { label, tone, batteryText, rateText }
}

export function dsSwitchInt(switches: readonly SwitchView[], name: string, fallback: number): number {
  const s = switches.find(x => x.name === name)
  if (!s || !s.eff.on) return fallback
  const n = Number(unq(s.eff.val))
  return Number.isFinite(n) ? n : fallback
}

export function dsSwitchBool(switches: readonly SwitchView[], name: string, defaultOn: boolean): boolean {
  const s = switches.find(x => x.name === name)
  if (!s) return defaultOn
  if (!s.eff.on) return defaultOn
  const v = unq(s.eff.val)
  return v !== '0' && v !== 'off' && v !== 'false'
}
