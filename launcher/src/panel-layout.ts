// These keys and colours mirror overlay/panels.rs. Keep preview values closed
// over supported choices even when reading a hand-edited launch script.
import type { Op } from './features'
import { quote } from './features.ts'

export const swatches = {
  black: ['#000000', '#16161a'], graphite: ['#26282c', '#3e4146'],
  midnight: ['#0a0c1e', '#1a1e40'], navy: ['#0e183a', '#203468'],
  petrol: ['#08323c', '#125864'], forest: ['#10341e', '#225a34'],
  brown: ['#402816', '#68462a'], wine: ['#4c0e1e', '#7c1e34'],
  plum: ['#5a2e63', '#924d8a'], violet: ['#341a60', '#5a3496'],
} as const
export type Tint = keyof typeof swatches
type Point = { x: number; y: number }
type Rows = 'full' | 'graph' | 'rates'
export type Layout = Point & { tint: Tint; scale: number; opacity: number; detail: boolean; pacing: boolean; sensors: '0' | 'temp' | 'power' | '1'; seconds: '0' | '6' | '12' | '30'; rows: Rows }
export const anchors = [
  ['top-left', 0, 0], ['top-right', 100, 0], ['center', 50, 50],
  ['bottom-left', 0, 100], ['bottom-right', 100, 100],
] as const
export const basicPanelKeys = ['CORNER', 'SCALE', 'OPACITY', 'COLOR', 'ROWS', 'SMALL_DETAIL'].map(key => 'LARP_PANEL_' + key)
export const panelKeys = [...basicPanelKeys, 'LARP_PANEL_PACING', 'LARP_PANEL_SENSORS', 'LARP_PANEL_SECONDS']
export const percent = (v: number) => Math.max(0, Math.min(100, Math.round(v)))

function position(value: string): Point {
  const anchor = anchors.find(([name]) => name === value && name !== 'center')
  if (anchor) return { x: anchor[1], y: anchor[2] }
  if (value === 'right') return { x: 100, y: 0 }
  const pair = /^(\d+)x(\d+)$/.exec(value)
  if (pair && Number(pair[1]) <= 100 && Number(pair[2]) <= 100) return { x: Number(pair[1]), y: Number(pair[2]) }
  return { x: 0, y: 0 }
}

function integer(value: string, fallback: number) {
  return /^\d+$/.test(value) && Number(value) <= 0xffffffff ? Number(value) : fallback
}

export function readLayout(read: (key: string) => string): Layout {
  const [corner, scale, opacity, tint, rows, detail, pacing, sensors, seconds] = panelKeys.map(key => read(key).trim())
  return {
    ...position(corner),
    tint: Object.hasOwn(swatches, tint) ? tint as Tint : 'black',
    scale: Math.min(200, Math.max(50, integer(scale, 100))),
    opacity: percent(integer(opacity, 50)),
    rows: rows === 'rates' || rows === 'graph' ? rows : 'full',
    pacing: pacing === '1',
    seconds: seconds === '6' || seconds === '12' || seconds === '30' ? seconds : '0',
    sensors: sensors === 'power' || sensors === 'temp' ? sensors : ['1', 'both'].includes(sensors) ? '1' : '0',
    detail: !['0', 'off', 'false'].includes(detail),
  }
}

export const defaultLayout = readLayout(() => '')

function fields(l: Layout): string[] {
  const x = percent(l.x), y = percent(l.y)
  const anchor = anchors.find(([, ax, ay]) => ax === x && ay === y)
  const corner = anchor && anchor[0] !== 'center' ? anchor[0] : x + 'x' + y
  return [corner, String(l.scale), String(l.opacity), l.tint, l.rows, l.detail ? '1' : '0', l.pacing ? '1' : '0', l.sensors, l.seconds]
}

// Write only changed fields, in one review-key-guarded operation. An
// unrelated edit must not overwrite a value from a newer layer.
export function panelEdits(before: Layout, draft: Layout): Op[] {
  const old = fields(before), defaults = fields(defaultLayout)
  return fields(draft).flatMap<Op>((value, i) => {
    if (value === old[i]) return []
    const name = panelKeys[i]
    return value === defaults[i] ? [{ name, on: false, val: null }] : [{ name, on: true, val: quote(value) }]
  })
}

// Percent of space available to move, after subtracting the panel itself.
// A zero span is possible while a pane is hidden or being resized.
export function dragAxis(pointer: number, grab: number, start: number, span: number, previous: number) {
  return span > 0 ? percent((pointer - grab - start) * 100 / span) : previous
}
