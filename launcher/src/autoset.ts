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
import { CAP_KEY, changesOnly, detectedMore, detectedText, pickFrameCap, pickNotes, pickProfile, reviewedChanges, WHY } from './autoset-pick'
import type { Detected } from './autoset-pick'
import { pickSig, readPickSeen, REOFFER_KEY, shouldReoffer } from './advice'
import type { PickSeen } from './advice'
import type { SwitchValue, SwitchView } from './types'
import './autoset.css'

export interface AutosetHost {
  build(): string | undefined
  switches(): SwitchView[]
  running(): boolean
  /** options.ini's frame_rate as the snapshot has it */
  frameRate(): string
  reviewKey(): string
  openReview(): void
  setSwitches(ops: Op[], expected: string, frameCap?: { fps: number; expected: string }): Promise<boolean>
  setFrameRate(fps: number, expected: string): Promise<boolean>
}

type Phase = 'idle' | 'looking' | 'ready' | 'error' | 'applied' | 'kept'

let host: AutosetHost | null = null
let phase: Phase = 'idle'
let found: Detected | null = null
/** Last detected GPU info, or null before detection completes. */
export function detectedGpu(): Detected['gpu'] | null {
  return found?.gpu ?? null
}
let error = ''
let applying = false
let appliedCap = 0
let appliedSwitches = 0
let result = ''
const skipped = new Set<string>([CAP_KEY])

function esc(value: unknown): string {
  return String(value ?? '').replace(/[&<>"']/g, ch => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[ch]!)
}

interface Plan {
  ops: Op[]
  fps: number | null
  rows: { key: string; label: string; from: string; to: string; why: string }[]
  revision: string
  currentCap: string
  picked: ReturnType<typeof reviewedChanges>
  mark: string
}

function plan(): Plan | null {
  if (!found || !host) return null
  const list = host.switches()
  const byName = new Map(list.map(s => [s.name, s]))
  const now: Record<string, SwitchValue> = {}
  for (const s of list) now[s.name] = s.eff
  const ops = changesOnly(pickProfile(found, byName.keys(), host.build()), now)
  const rows = ops.map(o => {
    const s = byName.get(o.name)!
    const f = featureOf(s)
    return { key: o.name, label: f.label, from: stateText(s, f, s.eff), to: stateText(s, f, { on: o.on, val: o.val ?? '' }), why: WHY[o.name] ?? '' }
  })
  const cap = pickFrameCap(found)
  const currentCap = host.frameRate()
  const fps = currentCap === String(cap) || !['30', '40', '60'].includes(currentCap) ? null : cap
  if (fps !== null) rows.push({ key: CAP_KEY, label: 'Frame cap', from: currentCap, to: `${cap} FPS`, why: 'Saved in options.ini. Undo restores it together with selected switches.' })
  const revision = host.reviewKey()
  const base = { ops, fps, rows, revision, currentCap }
  return { ...base, ...selection(base) }
}

function selection({ ops, fps, rows, revision, currentCap }: Omit<Plan, 'picked' | 'mark'>) {
  const picked = reviewedChanges(ops, fps, new Set(rows.filter(r => !skipped.has(r.key)).map(r => r.key)))
  return { picked, mark: JSON.stringify([revision, currentCap, picked]) }
}

// Replacing a focused checkbox while Space is being dispatched can lose the
// keyboard's place. Patch both review surfaces in place for selection-only
// edits. A different or stale plan still gets a full review before saving.
function refreshChoices(previous: Plan): void {
  const { picked, mark } = selection(previous)
  const rows = previous.rows
  for (const n of document.querySelectorAll<HTMLElement>('[data-cw-auto-host]')) {
    const apply = n.querySelector<HTMLButtonElement>('[data-cw-auto="apply"]')
    const toggle = n.querySelector<HTMLButtonElement>('[data-cw-auto="toggle"]')
    const count = n.querySelector<HTMLElement>('.cw-auto-count > span')
    const inputs = Array.from(n.querySelectorAll<HTMLInputElement>('input[data-cw-pick]'))
    if (!apply || !toggle || !count || apply.dataset.cwReviewed !== previous.mark ||
        inputs.length !== rows.length || inputs.some((box, i) => box.dataset.cwPick !== rows[i].key || box.disabled)) {
      redraw()
      return
    }
    for (const input of inputs) input.checked = !skipped.has(input.dataset.cwPick!)
    count.textContent = `${picked.count} of ${rows.length} changes selected`
    toggle.textContent = rows.length === picked.count ? 'Clear selection' : 'Select all'
    apply.disabled = !picked.count
    apply.dataset.cwReviewed = mark
  }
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
    const picked = appliedSwitches ? `${appliedSwitches} run setting${appliedSwitches === 1 ? '' : 's'} saved. Undo last change restores the previous choices.` : ''
    const cap = appliedCap ? ` Frame cap set to ${appliedCap} FPS in options.ini.` : ''
    return `${head}<p class="cw-auto-ok">${esc(picked + cap)}</p>
      <div class="cw-auto-actions"><button type="button" class="btn sm ghost" data-cw-auto="show">Review again</button></div>`
  }
  const p = plan()!
  const notes = pickNotes(d).map(n => `<li>${esc(n)}</li>`).join('')
  const lock = host?.running() ?? false
  const disabled = applying || lock ? ' disabled' : ''
  if (!p.rows.length) return `${head}<p class="cw-auto-ok">Your settings already fit this PC.</p>`
  const list = p.rows.map(r => `
    <li><label class="cw-auto-choice">
      <input type="checkbox" data-cw-pick="${esc(r.key)}"${skipped.has(r.key) ? '' : ' checked'}${disabled}>
      <span><span class="cw-auto-k">${esc(r.label)}</span><span class="cw-auto-v">${esc(r.from)} → ${esc(r.to)}</span>
      ${r.why ? `<span class="cw-auto-why">${esc(r.why)}</span>` : ''}</span>
    </label></li>`).join('')
  const all = p.rows.length === p.picked.count
  return `${head}<div class="cw-auto-count">
      <span>${p.picked.count} of ${p.rows.length} changes selected</span>
      <button type="button" class="link-btn" data-cw-auto="toggle"${disabled}>${all ? 'Clear selection' : 'Select all'}</button>
    </div>
    <ul class="cw-auto-list">${list}</ul>
    <ul class="cw-auto-notes">${notes}</ul>
    <div class="cw-auto-actions">
      <button type="button" class="btn sm primary" data-cw-auto="apply" data-cw-reviewed="${esc(p.mark)}"${lock || !p.picked.count || applying ? ' disabled' : ''}>${applying ? 'Saving…' : 'Apply selected'}</button>
      <button type="button" class="btn sm ghost" data-cw-auto="keep"${applying ? ' disabled' : ''}>Keep mine</button>
    </div>
    ${result ? `<p class="cw-auto-err">${esc(result)}</p>` : ''}
    ${lock && !applying ? '<p class="cw-ro">Finish other changes and close the game to apply.</p>' : ''}`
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
    const current = document.activeElement as HTMLElement | null
    const focused = current?.closest('[data-cw-auto-host]') === n ? current.dataset : undefined
    n.innerHTML = html
    if (focused) {
      const selector = focused.cwPick ? `[data-cw-pick="${CSS.escape(focused.cwPick)}"]` : `[data-cw-auto="${CSS.escape(focused.cwAuto ?? '')}"]`
      const next = n.querySelector<HTMLElement>(selector + ':not(:disabled)') ?? n.querySelector<HTMLElement>('button:not(:disabled)')
      next?.focus({ preventScroll: true })
    }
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

// The delayed startup check and a manual review can arrive together. Share
// one hardware probe, and let the manual review own the displayed controls.
let scanning: Promise<Detected> | undefined
function scanPc(): Promise<Detected> {
  return scanning ??= Promise.all([invoke<Detected>('autoset_detect'), monitor()]).then(([d, m]) => {
    if (m && m.width > 0 && m.height > 0) {
      if (d.width !== m.width || d.height !== m.height) d.refresh = 0
      d.width = m.width
      d.height = m.height
    }
    return d
  }).finally(() => { scanning = undefined })
}

async function detect(): Promise<void> {
  if (phase === 'looking') return
  phase = 'looking'
  redraw()
  try {
    found = await scanPc()
    phase = 'ready'
  } catch (e) {
    error = `Could not read this PC: ${String(e)}`
    phase = 'error'
  }
  redraw()
}

async function applyPlan(mark: string | undefined): Promise<void> {
  const p = plan()
  if (!p || !host || host.running() || applying || !p.picked.count) return
  if (mark !== p.mark) {
    result = 'Settings changed. Review the new choices and apply again.'
    redraw()
    return
  }
  applying = true
  result = ''
  redraw()
  const { ops, fps } = p.picked
  try {
    if (ops.length) {
      if (!await host.setSwitches(ops, p.revision, fps === null ? undefined : { fps, expected: p.currentCap })) {
        result = 'Settings could not be saved. Review the current choices and try again.'
        return
      }
    } else if (fps !== null && !await host.setFrameRate(fps, p.currentCap)) {
      result = 'Frame cap was not saved. Check the current value and try again.'
      return
    }
    appliedCap = fps ?? 0
    appliedSwitches = ops.length
    phase = 'applied'
    closeReoffer()
  } catch (e) {
    result = String(e)
  } finally {
    applying = false
    redraw()
  }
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
  if (!plan()?.rows.length) return ''
  return `
    <section class="cw-safe-offer cw-reoffer" aria-label="New recommended settings">
      <span class="dot warn" aria-hidden="true"></span>
      <span class="cw-safe-text">New recommended settings for your PC after the update.</span>
      <button type="button" class="btn sm primary" data-cw-auto="review">Review changes</button>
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
    d = found ?? await scanPc()
  } catch {
    return
  }
  const names = host.switches().map(s => s.name)
  const now: PickSeen = { version, build, sig: pickSig(pickProfile(d, names, build), pickFrameCap(d)) }
  // This check runs a little after startup. Do not replace an active list
  // under a keypress or offer changes the user has already reviewed.
  if (phase !== 'idle') {
    if (phase !== 'error') remember(now)
    return
  }
  found = d
  phase = 'ready'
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
  else if (what === 'apply') void applyPlan(btn.dataset.cwReviewed)
  else if (what === 'review') {
    phase = 'ready'
    host?.openReview()
    const section = document.querySelector<HTMLElement>('[data-cw-auto-host="setup"]')
    section?.scrollIntoView({ block: 'center' })
    section?.querySelector<HTMLElement>('input:enabled')?.focus({ preventScroll: true })
  } else if (what === 'toggle') {
    const p = plan()
    if (!p || applying || host?.running()) return
    const clear = p.rows.length === p.picked.count
    for (const r of p.rows) {
      if (clear) skipped.add(r.key)
      else skipped.delete(r.key)
    }
    refreshChoices(p)
  } else if (what === 're-keep' || what === 'keep') {
    closeReoffer()
    result = ''
    phase = 'kept'
    redraw()
  } else if (what === 'show') {
    skipped.add(CAP_KEY)
    result = ''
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
  document.addEventListener('change', event => {
    const input = event.target
    if (!(input instanceof HTMLInputElement) || !input.dataset.cwPick || input.disabled || applying) return
    const p = plan()
    if (!p || host?.running() || !p.rows.some(row => row.key === input.dataset.cwPick)) return redraw()
    if (input.checked) skipped.delete(input.dataset.cwPick)
    else skipped.add(input.dataset.cwPick)
    refreshChoices(p)
  })
}
