// Keep the preview in sync with GameInput's radial stick filter. No
// controller IDs or samples go through the Tauri bridge.
import type { Op } from './features.ts'

export type Face = 'off' | 'ab' | 'xy' | 'both'
export type Radius = 'left' | 'right' | 'trigger'
export type Filter = Record<Radius, number> & { smooth: boolean }
export type Setting = { tune: Filter | null; face: Face }
export type Sample = {
  left: [number, number]
  right: [number, number]
  triggers: [number, number]
  buttons: number
}
export const channels = ['left', 'right', 'trigger'] as const
export const tuneKey = 'LARP_PAD_TUNE'
export const faceKey = 'LARP_PAD_FACE'
export const emptyPad = (): Sample => ({ left: [0, 0], right: [0, 0], triggers: [0, 0], buttons: 0 })
export const rawFilter = (): Filter => ({ left: 0, right: 0, trigger: 0, smooth: false })

export function readTune(raw: string): Filter | null {
  const m = /^(\d{1,2})x(\d{1,2})x(\d{1,2})(s?)$/.exec(raw.trim())
  if (!m) return null
  const [left, right, trigger] = m.slice(1, 4).map(Number)
  return Math.max(left, right, trigger) <= 90 ? { left, right, trigger, smooth: !!m[4] } : null
}

export function encode(t: Filter): string {
  if (channels.some(k => !Number.isInteger(t[k]) || t[k] < 0 || t[k] > 90)) throw new Error('Check the three dead zones.')
  return `${t.left}x${t.right}x${t.trigger}${t.smooth ? 's' : ''}`
}

export function readFace(value: string): Face {
  value = value.trim()
  return value === 'ab' || value === 'xy' || value === 'both' ? value : 'off'
}

export function padOps(before: Setting, draft: Setting): Op[] {
  const ops: Op[] = []
  if ((before.tune && encode(before.tune)) !== (draft.tune && encode(draft.tune))) {
    ops.push(draft.tune ? { name: tuneKey, on: true, val: `"${encode(draft.tune)}"` } : { name: tuneKey, on: false })
  }
  if (draft.face !== before.face) {
    if (readFace(draft.face) !== draft.face) throw new Error('Choose a button layout.')
    ops.push(draft.face === 'off' ? { name: faceKey, on: false } : { name: faceKey, on: true, val: `"${draft.face}"` })
  }
  return ops
}

export function legacyFilter(setting: string): Filter {
  const text = setting.trim().toLowerCase()
  if (!text || /^(0|off|false|no)$/.test(text)) return rawFilter()
  const stock = /^(1|on|true|yes)$/.test(text)
  const num = Number(text)
  if (!stock && (!/^[+-]?(?:\d+(?:\.\d*)?|\.\d+)(?:e[+-]?\d+)?$/.test(text) || !Number.isFinite(Math.fround(num)))) return rawFilter()
  const left = stock ? 7849 / 32767 : Math.min(0.9, Math.max(num, 0))
  const right = stock ? 8689 / 32767 : Math.max(left, 8689 / 32767)
  return { left: left * 100, right: right * 100, trigger: 30 / 255 * 100, smooth: false }
}

export function rounded(t: Filter): Filter {
  return { left: Math.round(t.left), right: Math.round(t.right), trigger: Math.round(t.trigger), smooth: t.smooth }
}

const ratio = (m: number, percent: number, smooth: boolean) => {
  m = Math.fround(m)
  const min = Math.fround(percent / 100)
  if (!Number.isFinite(m) || m <= min) return 0
  return smooth && m < 1 ? (m - min) / (1 - min) : m
}
const stick = ([x, y]: [number, number], dz: number, smooth: boolean): [number, number] => {
  const r = Math.fround(Math.hypot(Math.fround(x), Math.fround(y)))
  const out = ratio(r, dz, smooth)
  return !out ? [0, 0] : out === r ? [x, y] : [x * (out / r), y * (out / r)]
}
export function preview(input: Sample, filter: Filter, face: Face): Sample {
  // The standard Gamepad API lists the four face buttons S, E, W, N.
  const lows = face === 'both' ? 5 : face === 'ab' ? 1 : face === 'xy' ? 4 : 0
  const diff = ((input.buttons >> 1) ^ input.buttons) & lows
  return {
    left: stick(input.left, filter.left, filter.smooth),
    right: stick(input.right, filter.right, filter.smooth),
    triggers: [ratio(input.triggers[0], filter.trigger, filter.smooth), ratio(input.triggers[1], filter.trigger, filter.smooth)],
    buttons: input.buttons ^ diff ^ (diff << 1),
  }
}

export function readSample(pad: Gamepad): Sample | null {
  if (!pad.connected || pad.mapping !== 'standard' || pad.axes.length < 4 || pad.buttons.length < 8) return null
  const [x, y, z, w] = pad.axes
  const lt = pad.buttons[6]?.value, rt = pad.buttons[7]?.value
  if (![x, y, z, w, lt, rt].every(v => Number.isFinite(v) && Math.abs(v) <= 1) || lt < 0 || rt < 0) return null
  const hit = (i: number) => pad.buttons[i]?.pressed ? 1 << i : 0
  return { left: [x, y], right: [z, w], triggers: [lt, rt], buttons: hit(0) | hit(1) | hit(2) | hit(3) }
}

type DriftResult = { status: 'moving' | 'interrupted' } | { status: 'measuring'; percent: number } | { status: 'done'; result: Filter }

// Require two seconds of consecutive, focused samples. A stick bump,
// a held trigger or a suspended WebView must not create a huge dead zone.
export class Drift {
  private last: number
  private start: number
  private samples = 0
  private max = rawFilter()
  private ended = false

  constructor(now: number) { this.last = this.start = now }

  read(now: number, pad: Sample | null): DriftResult {
    if (this.ended || !pad || !Number.isFinite(now) || now < this.last || now - this.last > 250) {
      this.ended = true
      return { status: 'interrupted' }
    }
    this.last = now
    const elapsed = now - this.start
    if (elapsed >= 400) {
      const values = [Math.hypot(...pad.left), Math.hypot(...pad.right), Math.max(...pad.triggers)]
      if (pad.buttons || values.some(v => !Number.isFinite(v) || v > 0.25)) {
        this.ended = true
        return { status: 'moving' }
      }
      this.samples++
      channels.forEach((k, i) => { this.max[k] = Math.max(this.max[k], Math.ceil(values[i] * 100) + 2) })
    }
    if (elapsed < 2400) return { status: 'measuring', percent: Math.floor(100 * elapsed / 2400) }
    this.ended = true
    return this.samples < 30 ? { status: 'interrupted' } : { status: 'done', result: { ...this.max } }
  }
}
