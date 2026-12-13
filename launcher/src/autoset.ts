// Auto settings: "recommended for your pc". Reads this pc (autoset.rs, read only) and the primary
// monitor, proposes a few switch changes (src/autoset-pick.ts) and applies them through the same
// set_switches path as every other choice, so they land in the run copy and back to daily undoes
// them. The frame cap is the one value outside the script: it lives in options.ini.
// This file keeps its own state and clicks (data-cw-auto); main.ts places autosetSectionHtml() on
// pc setup and autosetTourHtml() in the intro card, and calls initAutoset() once.

import { invoke } from '@tauri-apps/api/core'
import { currentMonitor, primaryMonitor } from '@tauri-apps/api/window'

import { featureOf, stateText } from './features'
import type { Op } from './features'
import { changesOnly, detectedMore, detectedText, pickFrameCap, pickNotes, pickProfile, WHY } from './autoset-pick'
import type { Detected } from './autoset-pick'
import type { SwitchValue, SwitchView } from './types'
import './autoset.css'

export interface AutosetHost {
  switches(): SwitchView[]
  running(): boolean
  /** options.ini's frame_rate as the snapshot has it */
  frameRate(): string
  setSwitches(ops: Op[]): Promise<void>
  setFrameRate(fps: number): Promise<void>
}

type Phase = 'idle' | 'looking' | 'ready' | 'error' | 'applied' | 'kept'

let host: AutosetHost | null = null
let phase: Phase = 'idle'
let found: Detected | null = null
let error = ''
let applying = false
let appliedCap = 0

function esc(value: unknown): string {
  return String(value ?? '').replace(/[&<>"']/g, ch => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[ch]!)
}

interface Plan {
  ops: Op[]
  fps: number | null
  rows: { label: string; from: string; to: string; why: string }[]
}

function plan(): Plan | null {
  if (!found || !host) return null
  const list = host.switches()
  const byName = new Map(list.map(s => [s.name, s]))
  const now: Record<string, SwitchValue> = {}
  for (const s of list) now[s.name] = s.eff
  const ops = changesOnly(pickProfile(found, byName.keys()), now)
  const rows = ops.map(o => {
    const s = byName.get(o.name)!
    const f = featureOf(s)
    return { label: f.label, from: stateText(s, f, s.eff), to: stateText(s, f, { on: o.on, val: o.val ?? '' }), why: WHY[o.name] ?? '' }
  })
  const cap = pickFrameCap(found)
  const fps = host.frameRate() === String(cap) ? null : cap
  if (fps !== null) rows.push({ label: 'frame cap', from: host.frameRate() || 'not set', to: String(cap), why: cap === 30 ? 'steadier on this pc' : '' })
  return { ops, fps, rows }
}

function inner(): string {
  if (phase === 'idle') {
    return `<p class="cw-ro">reads your graphics card, cpu, memory and screen, and proposes settings. nothing changes until you press apply.</p>
      <div class="cw-auto-actions"><button type="button" class="btn sm" data-cw-auto="detect">auto settings</button></div>`
  }
  if (phase === 'looking') return '<p class="cw-ro">looking at this pc...</p>'
  if (phase === 'error') {
    return `<p class="cw-auto-err">${esc(error)}</p>
      <div class="cw-auto-actions"><button type="button" class="btn sm" data-cw-auto="detect">try again</button></div>`
  }
  if (phase === 'kept') {
    return `<p class="cw-ro">kept your settings.</p>
      <div class="cw-auto-actions"><button type="button" class="btn sm ghost" data-cw-auto="show">show again</button></div>`
  }
  const d = found!
  const more = detectedMore(d)
  const head = `<p class="cw-auto-found">${esc(detectedText(d))}</p>${more ? `<p class="cw-ro">${esc(more)}</p>` : ''}`
  if (phase === 'applied') {
    const cap = appliedCap ? ` the frame cap is ${appliedCap} now; back to daily does not change it.` : ''
    return `${head}<p class="cw-auto-ok">applied to the run copy. back to daily undoes it.${esc(cap)}</p>`
  }
  const p = plan()!
  const notes = pickNotes(d)
    .map(n => `<li>${esc(n)}</li>`)
    .join('')
  const list = p.rows.length
    ? `<ul class="cw-auto-list">${p.rows
        .map(
          r =>
            `<li><span class="cw-auto-k">${esc(r.label)}:</span> <span class="cw-auto-v">${esc(r.from)} to ${esc(r.to)}</span>${r.why ? `<span class="cw-auto-why">${esc(r.why)}</span>` : ''}</li>`,
        )
        .join('')}</ul>`
    : '<p class="cw-auto-ok">your settings already fit this pc.</p>'
  const lock = host?.running() ?? false
  const none = !p.rows.length
  return `${head}${list}<ul class="cw-auto-notes">${notes}</ul>
    <div class="cw-auto-actions">
      <button type="button" class="btn sm primary" data-cw-auto="apply"${lock || none || applying ? ' disabled' : ''} title="${lock ? 'close the game first' : 'changes the run copy, never the daily script'}">apply</button>
      <button type="button" class="btn sm ghost" data-cw-auto="keep"${applying ? ' disabled' : ''}>keep mine</button>
    </div>
    ${lock ? '<p class="cw-ro">close the game first.</p>' : ''}`
}

function box(where: string): string {
  return `<div class="cw-auto" data-cw-auto-host="${where}" aria-live="polite">${inner()}</div>`
}

/** pc setup: the "recommended for your pc" section */
export function autosetSectionHtml(): string {
  return `
    <div class="adv-section">
      <h3 class="adv-section-title">recommended for your pc</h3>
      ${box('setup')}
    </div>`
}

/** the intro's card: looks at the pc as soon as it is shown */
export function autosetTourHtml(): string {
  if (phase === 'idle') queueMicrotask(() => void detect())
  return box('tour')
}

function redraw(): void {
  const html = inner()
  for (const n of document.querySelectorAll<HTMLElement>('[data-cw-auto-host]')) {
    // keep a controller's or keyboard's place: focus goes back to the same button
    const focused = (document.activeElement as HTMLElement | null)?.closest('[data-cw-auto-host]') === n ? (document.activeElement as HTMLElement).dataset.cwAuto : undefined
    n.innerHTML = html
    if (focused) (n.querySelector<HTMLElement>(`[data-cw-auto="${focused}"]:not(:disabled)`) ?? n.querySelector<HTMLElement>('button:not(:disabled)'))?.focus()
  }
}

/** the primary monitor in physical pixels; the window's own monitor when there is no primary */
async function monitor(): Promise<{ width: number; height: number } | null> {
  try {
    const m = (await primaryMonitor()) ?? (await currentMonitor())
    return m ? { width: m.size.width, height: m.size.height } : null
  } catch {
    return null
  }
}

async function detect(): Promise<void> {
  if (phase === 'looking') return
  phase = 'looking'
  redraw()
  try {
    const [d, m] = await Promise.all([invoke<Detected>('autoset_detect'), monitor()])
    if (m && m.width > 0 && m.height > 0) {
      d.width = m.width
      d.height = m.height
    }
    found = d
    phase = 'ready'
  } catch (e) {
    error = `could not read this pc: ${String(e).toLowerCase()}`
    phase = 'error'
  }
  redraw()
}

async function applyPlan(): Promise<void> {
  const p = plan()
  if (!p || !host || host.running() || applying) return
  applying = true
  redraw()
  try {
    if (p.ops.length) await host.setSwitches(p.ops)
    if (p.fps !== null) await host.setFrameRate(p.fps)
    appliedCap = p.fps ?? 0
    // a failed write shows its own notice (main.ts) and leaves the changes listed
    const left = plan()
    phase = left && left.rows.length ? 'ready' : 'applied'
  } finally {
    applying = false
  }
  redraw()
}

function onClick(event: MouseEvent): void {
  const btn = (event.target as HTMLElement | null)?.closest<HTMLButtonElement>('[data-cw-auto]')
  if (!btn || btn.disabled) return
  event.preventDefault()
  const what = btn.dataset.cwAuto
  if (what === 'detect') void detect()
  else if (what === 'apply') void applyPlan()
  else if (what === 'keep') {
    phase = 'kept'
    redraw()
  } else if (what === 'show') {
    phase = found ? 'ready' : 'idle'
    redraw()
  }
}

let started = false

/** once, from main() */
export function initAutoset(h: AutosetHost): void {
  host = h
  if (started) return
  started = true
  document.addEventListener('click', onClick)
}
