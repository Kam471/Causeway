/* Auto settings, the pure part: what this pc has (from `autoset_detect` and the monitor) turned
 * into switch changes. No DOM, no backend, so `tests/autoset.test.ts` reads it without a window.
 * src/autoset.ts draws the card and applies the changes through set_switches (the run copy only).
 *
 * Every value here is one the daily script itself names (launch-200-fix.ps1, 12-10 lines). A
 * switch the script does not have right now is left out. */

import type { Op } from './features'
import type { SwitchValue } from './types'

export type Vendor = 'nvidia' | 'amd' | 'intel' | 'other'
/** the nvidia line, read from the name by the backend; '' when it is no geforce */
export type Series = 'rtx50' | 'rtx40' | 'rtx30' | 'rtx20' | 'gtx' | ''

export interface Detected {
  gpu: { name: string; vendor: Vendor; vramMb: number; series: Series }
  cores: number
  threads: number
  ramMb: number
  /** the primary monitor's native mode; 0 when unknown */
  width: number
  height: number
  refresh: number
}

export const AUTO_SWITCHES = [
  'LARP_RESOLUTION',
  'LARP_ULTRAWIDE_HUD',
  'LARP_FRAME_GENERATION',
  'LARP_RT_PRESET',
  'LARP_DLSS_PRESET',
  'LARP_UPSCALER_SCALE',
  'LARP_UPSCALER',
  'LARP_RAY_TRACING',
  'LARP_KEPT_MIPS_MB',
] as const

/** measured on the test rig (rtx 5070 ti, 16 gb), for the why under each change */
export const WHY: Record<string, string> = {
  LARP_RT_PRESET: 'Fast RT: +16% FPS on the test rig',
  LARP_DLSS_PRESET: 'DLSS K: +15% FPS on the test rig',
  LARP_FRAME_GENERATION: '4x frame generation: about 138 FPS shown on the test rig',
  LARP_UPSCALER_SCALE: 'A lower render scale is faster and a bit softer',
  LARP_RESOLUTION: "Your screen's own mode",
  LARP_ULTRAWIDE_HUD: 'HUD in the corners on a wide screen',
  LARP_UPSCALER: 'DLSS on RTX cards, FSR on AMD and Intel',
  LARP_RAY_TRACING: 'Off is the biggest GPU saving on weak cards',
  LARP_KEPT_MIPS_MB: 'Smaller kept texture cache suits cards under 16 GB',
}

/** reflex stays as daily: skip would be faster but laggy */
export const REFLEX_NOTE = 'Reflex wait stays on: Skip is +9% FPS but 92 ms lag'
export const NOT_NVIDIA_NOTE = 'Tested on NVIDIA RTX. AMD/Intel use FSR; version/exposure untested'

export function vramGb(d: Detected): number {
  return Math.round(d.gpu.vramMb / 1024)
}

/** the model number of an rtx card (5070 for "rtx 5070 ti"), 0 when there is none */
export function rtxModel(name: string): number {
  const m = /rtx\s*(\d{4})/i.exec(name)
  return m ? Number(m[1]) : 0
}

/** an rtx 4080 or 5080 class card or above with 16 gb or more */
export function highEnd(d: Detected): boolean {
  const n = rtxModel(d.gpu.name)
  const series = d.gpu.series === 'rtx40' || d.gpu.series === 'rtx50'
  return d.gpu.vendor === 'nvidia' && series && n % 100 >= 80 && vramGb(d) >= 16
}

export function lowEnd(d: Detected): boolean {
  return vramGb(d) <= 8 || (d.cores > 0 && d.cores <= 6)
}

export function aspectLabel(w: number, h: number): string {
  if (!w || !h) return ''
  const r = w / h
  if (r >= 3.4) return '32:9'
  if (r >= 2.2) return '21:9'
  if (r >= 1.7) return '16:9'
  if (r >= 1.55) return '16:10'
  return '4:3'
}

export function renderScale(d: Detected): string {
  const gb = vramGb(d)
  if (gb <= 8 || d.width >= 5120) return '0.5'
  if (gb >= 16 && d.width > 0 && d.width <= 2560) return '0.67'
  return '0.58'
}

export function pickFrameCap(d: Detected): 30 | 60 {
  return lowEnd(d) ? 30 : 60
}

const set = (name: string, val: string): Op => ({ name, on: true, val: `"${val}"` })
const off = (name: string): Op => ({ name, on: false })

/** the switch changes for this pc. Only names in `available` (the daily script's switches) */
export function pickProfile(d: Detected, available: Iterable<string>): Op[] {
  const has = new Set(available)
  const nvidia = d.gpu.vendor === 'nvidia'
  const rtx = nvidia && d.gpu.series !== 'gtx' && d.gpu.series !== ''
  const ops: Op[] = []
  if (d.width > 0 && d.height > 0) {
    ops.push(set('LARP_RESOLUTION', `${d.width}x${d.height}`))
    ops.push(d.width / d.height >= 2.2 ? set('LARP_ULTRAWIDE_HUD', '1') : off('LARP_ULTRAWIDE_HUD'))
  }
  // frame generation: 4x on rtx 50, 2x on rtx 40, none elsewhere
  if (nvidia && d.gpu.series === 'rtx50') ops.push(set('LARP_FRAME_GENERATION', '4'))
  else if (nvidia && d.gpu.series === 'rtx40') ops.push(set('LARP_FRAME_GENERATION', '2'))
  else ops.push(off('LARP_FRAME_GENERATION'))
  // a big card keeps the daily rt preset
  if (!highEnd(d)) ops.push(set('LARP_RT_PRESET', 'fast'))
  if (nvidia && (d.gpu.series === 'rtx40' || d.gpu.series === 'rtx50')) ops.push(set('LARP_DLSS_PRESET', 'K'))
  ops.push(set('LARP_UPSCALER_SCALE', renderScale(d)))
  // ray reconstruction is dlss: only on an rtx card
  if (!rtx) ops.push(off('LARP_UPSCALER'))
  // weak cards: ray tracing off and a kept-mip cache sized for the card instead of the daily 2 GiB
  const gb = vramGb(d)
  if (lowEnd(d)) {
    ops.push(set('LARP_RAY_TRACING', 'off'))
    ops.push(off('LARP_KEPT_MIPS_MB'))
  } else if (gb > 0 && gb <= 12) {
    ops.push(set('LARP_KEPT_MIPS_MB', '1024'))
  }
  return ops.filter(o => has.has(o.name))
}

/** the notes shown with the plan */
export function pickNotes(d: Detected): string[] {
  const notes = [REFLEX_NOTE]
  if (d.gpu.vendor !== 'nvidia') notes.unshift(NOT_NVIDIA_NOTE)
  return notes
}

const unq = (v: string): string => v.replace(/^"(.*)"$/, '$1')

/** the ops that change something: a switch already at the target is left out */
export function changesOnly(ops: Op[], now: Record<string, SwitchValue>): Op[] {
  return ops.filter(o => {
    const v = now[o.name]
    if (!v) return true
    if (v.on !== o.on) return true
    return o.on && unq(v.val).toLowerCase() !== unq(o.val ?? '').toLowerCase()
  })
}

/** "RTX 5070 Ti" from "NVIDIA GeForce RTX 5070 Ti" */
export function gpuWords(name: string): string {
  return name
    .replace(/\((r|tm)\)/gi, '')
    .replace(/\b(nvidia|geforce|amd|intel|graphics)\b/gi, '')
    .replace(/\s+/g, ' ')
    .trim()
}

/** what was found, in plain words: "RTX 5070 Ti, 16 GB, 2560x1440, 16:9" */
export function detectedText(d: Detected): string {
  const parts = [gpuWords(d.gpu.name) || 'Unknown graphics card']
  if (d.gpu.vramMb) parts.push(`${vramGb(d)} GB`)
  if (d.width && d.height) parts.push(`${d.width}x${d.height}`, aspectLabel(d.width, d.height))
  return parts.join(', ')
}

export function detectedMore(d: Detected): string {
  const parts: string[] = []
  if (d.cores) parts.push(`${d.cores} cores, ${d.threads || d.cores} threads`)
  if (d.ramMb) parts.push(`${Math.round(d.ramMb / 1024)} GB RAM`)
  if (d.refresh) parts.push(`${d.refresh} Hz`)
  return parts.join(', ')
}
