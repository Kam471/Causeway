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
import { pickSig, readPickSeen, REOFFER_KEY, shouldReoffer } from './advice'
import type { PickSeen } from './advice'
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
  if (fps !== null) rows.push({ label: 'Frame cap', from: host.frameRate() || 'Not set', to: String(cap), why: cap === 30 ? 'Steadier on this PC' : '' })
  return { ops, fps, rows }
}

function inner(): string {
  if (phase === 'idle') {
    return `<p class="cw-ro">Reads your graphics card, CPU, memory and screen, and proposes settings. Nothing changes until you press apply.</p>
      <div class="cw-auto-actions"><button type="button" class="btn sm" data-cw-auto="detect">Auto settings</button></div>`
  }
  if (phase === 'looking') return '<p class="cw-ro">Looking at this PC...</p>'
  if (phase === 'error') {
    return `<p class="cw-auto-err">${esc(error)}</p>
      <div class="cw-auto-actions"><button type="button" class="btn sm" data-cw-auto="detect">Try again</button></div>`
  }
  if (phase === 'kept') {
    return `<p class="cw-ro">Kept your settings.</p>
      <div class="cw-auto-actions"><button type="button" class="btn sm ghost" data-cw-auto="show">Show again</button></div>`
  }
  const d = found!
  const more = detectedMore(d)
  const head = `<p class="cw-auto-found">${esc(detectedText(d))}</p>${more ? `<p class="cw-ro">${esc(more)}</p>` : ''}`
  if (phase === 'applied') {
    const cap = appliedCap ? ` the frame cap is ${appliedCap} now; back to usual does not change it.` : ''
    return `${head}<p class="cw-auto-ok">Applied to the run copy. Back to usual undoes it.${esc(cap)}</p>`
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
    : '<p class="cw-auto-ok">Your settings already fit this PC.</p>'
  const lock = host?.running() ?? false
  const none = !p.rows.length
  return `${head}${list}<ul class="cw-auto-notes">${notes}</ul>
    <div class="cw-auto-actions">
      <button type="button" class="btn sm primary" data-cw-auto="apply"${lock || none || applying ? ' disabled' : ''} title="${lock ? 'Close the game first' : 'Changes the run copy, never the usual script'}">Apply</button>
      <button type="button" class="btn sm ghost" data-cw-auto="keep"${applying ? ' disabled' : ''}>Keep mine</button>
    </div>
    ${lock ? '<p class="cw-ro">Close the game first.</p>' : ''}`
}

function box(where: string): string {
  return `<div class="cw-auto" data-cw-auto-host="${where}" aria-live="polite">${inner()}</div>`
}

/** pc setup: the "recommended for your pc" section */
export function autosetSectionHtml(): string {
  return `
    <div class="adv-section">
      <h3 class="adv-section-title">Recommended for your PC</h3>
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
    error = `Could not read this PC: ${String(e)}`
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

/* ---- "new recommended settings for your pc" after an update (the idea of clancy-larp's m_reco_new) ---- */

/** the look this start took, kept once the card is answered (or when there is nothing to offer) */
let reofferNow: PickSeen | null = null
let reofferShown = false

function remember(seen: PickSeen): void {
  try {
    localStorage.setItem(REOFFER_KEY, JSON.stringify(seen))
  } catch {
    // a full or blocked storage only means the card may come again
  }
}

/** the home's card; empty unless an update changed what auto settings would pick */
export function reofferHtml(): string {
  if (!reofferShown) return ''
  const p = plan()
  const lock = host?.running() ?? false
  const list = p?.rows.length
    ? `<ul class="cw-auto-list">${p.rows.map(r => `<li><span class="cw-auto-k">${esc(r.label)}:</span> <span class="cw-auto-v">${esc(r.from)} to ${esc(r.to)}</span></li>`).join('')}</ul>`
    : ''
  return `
    <section class="cw-safe-offer cw-reoffer" aria-label="New recommended settings">
      <span class="dot warn" aria-hidden="true"></span>
      <span class="cw-safe-text">New recommended settings for your PC after the update.${list}</span>
      <button type="button" class="btn sm primary" data-cw-auto="re-apply"${lock || applying ? ' disabled title="Close the game first"' : ''}>Apply</button>
      <button type="button" class="btn sm ghost" data-cw-auto="re-keep"${applying ? ' disabled' : ''}>Keep mine</button>
    </section>`
}

function drawReoffer(): void {
  const n = document.getElementById('home-reoffer')
  if (n && !n.contains(document.activeElement)) n.innerHTML = reofferHtml()
  else if (n && !reofferShown) n.innerHTML = ''
}

/** once a start, after the snapshot: looks at the pc only when the launcher or the build changed
 * since the last look, and shows the card when the pick changed and would change something */
export async function checkReoffer(version: string, build: string): Promise<void> {
  if (!host || !version || !build) return
  const prev = readPickSeen(localStorage.getItem(REOFFER_KEY))
  if (prev && prev.version === version && prev.build === build) return
  let d: Detected
  try {
    const [got, m] = await Promise.all([invoke<Detected>('autoset_detect'), monitor()])
    if (m && m.width > 0 && m.height > 0) {
      got.width = m.width
      got.height = m.height
    }
    d = got
  } catch {
    return
  }
  if (!found) found = d
  if (phase === 'idle') phase = 'ready'
  const names = host.switches().map(s => s.name)
  const now: PickSeen = { version, build, sig: pickSig(pickProfile(d, names), pickFrameCap(d)) }
  const changes = plan()?.rows.length ?? 0
  if (shouldReoffer(prev, now, changes)) {
    reofferNow = now
    reofferShown = true
  } else {
    remember(now)
  }
  redraw()
  drawReoffer()
}

function closeReoffer(): void {
  if (reofferNow) remember(reofferNow)
  reofferShown = false
  drawReoffer()
}

function onClick(event: MouseEvent): void {
  const btn = (event.target as HTMLElement | null)?.closest<HTMLButtonElement>('[data-cw-auto]')
  if (!btn || btn.disabled) return
  event.preventDefault()
  const what = btn.dataset.cwAuto
  if (what === 'detect') void detect()
  else if (what === 'apply') void applyPlan()
  else if (what === 're-apply') void applyPlan().then(() => (phase === 'applied' ? closeReoffer() : drawReoffer()))
  else if (what === 're-keep') {
    closeReoffer()
    phase = 'kept'
    redraw()
  }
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
