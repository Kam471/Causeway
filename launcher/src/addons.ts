// Settings > game files and add-ons, the add-ons card of the intro, and the game file check.
// The backend is deps.rs and gamefiles.rs; this file keeps its own state and its own clicks
// (data-cw-addon), so main.ts only places the html: addonsSectionHtml() in settings and
// addonsTourHtml() in the intro card, and calls initAddons() once.

import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'

import { STATUS_TEXT, addonGuide, addonGroups, addonHint, addonState, canInstall, canRemove, formatSize, missingNeeded, packageSource, percent, plainError } from './addons-data'
import type { Addon, GameReport, GuideContext } from './addons-data'
import { setBannerNote } from './update'
import { initVise, refreshVise, viseHtml } from './vise'
import { initUltrawide, uwButton, uwEditor } from './ultrawide'
import './addons.css'
import './addon-package.css'

let list: Addon[] = []
let listError = ''
let loaded = false
/** id -> [done, total] while downloading */
const progress = new Map<string, [number, number]>()
const errors = new Map<string, string>()
const done = new Map<string, string>()
let busy = ''

let game: GameReport | null = null
let gameError = ''
let gameRun: { done: number; total: number; file: string } | null = null
let showDiffs = false

/** sixm's own switches (marker files in its data folder) */
let sixm: { keepUpdated: boolean; rejoin: boolean } | null = null
let sixmError = ''

function sixmToggle(which: 'keep-updated' | 'rejoin', label: string, desc: string, on: boolean): string {
  return `
    <div class="setting-row cw-addon cw-addon-sub">
      <div class="setting-info">
        <div class="setting-label-row"><span class="setting-label">${label}</span></div>
        <p class="setting-desc">${desc}</p>
      </div>
      <div class="setting-control-cell">
        <label class="cw-update-toggle"><input type="checkbox" data-cw-sixm="${which}"${on ? ' checked' : ''}> <span>${on ? 'On' : 'Off'}</span></label>
      </div>
    </div>`
}

function sixmRows(): string {
  if (sixmError) return `<p class="cw-addon-err">${esc(sixmError)}</p>`
  if (!sixm) return ''
  return (
    sixmToggle('keep-updated', 'Keep multiplayer up to date', 'The multiplayer add-on updates itself, so you and your friends match.', sixm.keepUpdated) +
    sixmToggle('rejoin', 'Rejoin the last server', 'Multiplayer joins the server you played on last once the world is up.', sixm.rejoin)
  )
}

function esc(value: unknown): string {
  return String(value ?? '').replace(/[&<>"']/g, ch => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[ch]!)
}

function bar(p: number | null): string {
  return `<div class="cw-addon-bar${p === null ? ' is-unknown' : ''}" role="progressbar" aria-valuemin="0" aria-valuemax="100"${p === null ? '' : ` aria-valuenow="${p}"`}><span style="width:${p ?? 100}%"></span></div>`
}

// Show one panel at a time. A routine refresh must not dismiss a review,
// or turn a second click on the row into a confirmation.
let packageId = ''
let confirming = ''
let clearSettings = false
let sourceNote = ''

function packageTitle(a: Addon): string {
  if (!a.package) return `<span class="setting-label">${esc(a.name)}</span>`
  return `<button type="button" class="setting-label cw-package-title" data-cw-package="details"
    data-id="${esc(a.id)}" aria-label="Source and files for ${esc(a.name)}" aria-expanded="${packageId === a.id}"
    title="Source and files">${esc(a.name)}<span aria-hidden="true">⌄</span></button>`
}

function packagePanel(a: Addon): string {
  if (confirming === a.id) {
    const items = a.package?.removable ?? []
    const settings = a.package?.settings ?? []
    const list = clearSettings ? [...items, ...settings] : items
    const clear = settings.length ? `<label><input type="checkbox" data-cw-package="clear" data-id="${esc(a.id)}"${clearSettings ? ' checked' : ''}>
      Also delete ${esc(settings.join(', '))}</label>` : ''
    return `<section class="cw-package cw-package-remove" aria-label="Review removal">
      <strong>Remove ${esc(a.name)}?</strong>
      <p aria-live="polite">${list.length ? 'Deletes ' + esc(list.join(', ')) + '.' : 'Removes the listed add-on files.'}
        ${settings.length && !clearSettings ? 'Your settings will stay in place.' : ''}</p>
      ${clear}
      <div class="cw-package-buttons">
        <button type="button" class="btn sm ghost" data-cw-package="cancel" data-id="${esc(a.id)}">Cancel</button>
        <button type="button" class="btn sm" data-cw-package="confirm" data-id="${esc(a.id)}"${busy ? ' disabled' : ''}>Remove${clearSettings ? ' and delete settings' : ' add-on'}</button>
      </div>
    </section>`
  }
  const pkg = a.package
  if (!pkg || packageId !== a.id) return ''
  const src = packageSource(pkg)
  const target = a.byGame ? 'Managed by co-op' : pkg.target || 'Windows installer'
  const check = pkg.signer ? 'Windows signature · ' + pkg.signer : pkg.sha256 ? 'SHA-256 · ' + pkg.sha256.slice(0, 12) + '…' : 'Individual file checks'
  const keep = a.id === 'vi-ultrawide' ? ['uw-options.ini'] : pkg.preserved
  const body = (label: string, value: string) => value ? `<dt>${label}</dt><dd>${esc(value)}</dd>` : ''
  return `<section class="cw-package" aria-label="Source and files">
    <dl>
      ${body('Source', src.title)}
      ${body('Package', src.asset)}
      ${body('Destination', target)}
      ${body('Download check', check)}
      ${body('Selected files', pkg.selected.join(', '))}
      ${body('Keeps on update', keep.join(', '))}
    </dl>
    ${a.id === 'vise' || a.id === 'native-settings' ? '<p>Disabled plugins stay disabled during updates.</p>' : ''}
    <div class="cw-package-buttons">
      ${src.release ? `<button type="button" class="btn sm ghost" data-cw-package="link" data-id="${esc(a.id)}">Copy release link</button>` : ''}
      ${pkg.sha256 ? `<button type="button" class="btn sm ghost" data-cw-package="hash" data-id="${esc(a.id)}">Copy SHA-256</button>` : ''}
      <span aria-live="polite">${esc(sourceNote)}</span>
    </div>
  </section>`
}

function addonRow(a: Addon): string {
  const prog = progress.get(a.id)
  const err = errors.get(a.id)
  const ok = done.get(a.id)
  let control = ''
  if (prog) control = `${bar(percent(prog[0], prog[1]))}<span class="cw-ro">${formatSize(prog[0])}</span>`
  else if (canInstall(a)) {
    const label = err ? 'Try again' : a.status === 'disabled' ? 'Enable' : a.status === 'update' ? 'Update' : 'Download'
    control = `<button type="button" class="btn sm" data-cw-addon="install" data-id="${esc(a.id)}" aria-label="${label} ${esc(a.name)}"${busy ? ' disabled' : ''}>${label}</button>`
  }
  if (!prog && canRemove(a)) {
    const label = a.id === 'vi-ultrawide' ? 'Disable' : 'Remove'
    control += `<button type="button" class="btn sm ghost" data-cw-addon="remove" data-id="${esc(a.id)}" aria-label="${label} ${esc(a.name)}"${busy ? ' disabled' : ''}>${label}</button>`
  }
  const uw = a.id === 'vi-ultrawide' && (a.status === 'installed' || a.status === 'disabled') && !prog
  if (uw) control = uwButton() + control
  const size = canInstall(a) && a.status !== 'disabled' ? formatSize(a.size) : ''
  const note = err ? `<p class="cw-addon-err">${esc(err)}</p>` : ok ? `<p class="cw-addon-ok">${esc(ok)}</p>` : ''
  return `
    <div class="setting-row cw-addon cw-addon-item" data-status="${esc(a.status)}" data-needed="${a.needed}">
      <div class="setting-info">
        ${packageTitle(a)}
        <p class="setting-desc">${esc(addonHint(a))}${size ? ` · ${size}` : ''}</p>
        ${note}
      </div>
      <span class="cw-addon-state">${esc(addonState(a))}</span>
      <div class="setting-control-cell">${control}</div>
    </div>${packagePanel(a)}${uw ? uwEditor() : ''}`
}

function gameRow(): string {
  let desc = 'Checks that your game files are the build Causeway supports. It only reads them.'
  let control = `<button type="button" class="btn sm" data-cw-addon="verify">Verify game files</button>`
  let extra = ''
  if (gameRun) {
    const p = percent(gameRun.done, gameRun.total)
    desc = `Checking ${esc(gameRun.file || 'the files')}`
    control = `${bar(p)}<button type="button" class="btn sm ghost" data-cw-addon="verify-stop">Stop</button>`
  } else if (gameError) {
    extra = `<p class="cw-addon-err">${esc(gameError)}</p>`
  } else if (game) {
    extra = `<p class="${game.ok ? 'cw-addon-ok' : 'cw-addon-err'}">${esc(game.message)}${game.full ? '' : ' (quick check)'}</p>`
    if (!game.ok) {
      extra += `<button type="button" class="cw-addon-link" data-cw-addon="diffs">${showDiffs ? 'Hide the list' : 'Show the list'}</button>`
      if (showDiffs) {
        extra += `<ul class="cw-addon-diffs">${game.differ
          .slice(0, 200)
          .map(d => `<li><code>${esc(d.path)}</code> ${esc(d.why === 'size' ? 'Size differs' : d.why === 'content' ? 'Content differs' : 'Missing')}</li>`)
          .join('')}</ul>`
      }
    }
  }
  return `
    <div class="setting-row cw-addon">
      <div class="setting-info">
        <div class="setting-label-row"><span class="setting-label">Game files</span>
          ${game ? `<span class="cw-addon-pill">${esc(game.ok ? game.build : 'Not supported')}</span>` : ''}
        </div>
        <p class="setting-desc">${desc}</p>
        ${extra}
      </div>
      <div class="setting-control-cell">${control}</div>
    </div>`
}

let helpContext: () => GuideContext = () => ({ menu:null, pointer:false, vise:false })
let helpOpen = false
const guideRendered = new WeakMap<HTMLElement,string>()

function guideHtml(): string {
  if (listError || !loaded) return ''
  const context = helpContext()
  const hints = list.flatMap(a => {
    const hint = addonGuide(a, context)
    if (!hint) return []
    const open = hint.folder ? `<button type="button" class="btn sm ghost" data-open="addon-${esc(a.id)}" aria-label="Open folder for ${esc(a.name)}">Open folder</button>` : ''
    return [`<div class="cw-guide-entry">
      <div><h5>${esc(a.name)}</h5>
        ${hint.folder ? `<code>play/${esc(hint.folder)}</code>` : ''}
        <p>${esc(hint.note)}</p>
        ${hint.warning ? `<p class="cw-guide-hint">${esc(hint.warning)}</p>` : ''}
      </div>${open}
    </div>`]
  })
  return hints.length ? `<details id="cw-guide"${helpOpen ? ' open' : ''}>
    <summary>Using your add-ons <span>Shortcuts and bundled folders</span></summary>
    ${hints.join('')}
  </details>` : ''
}

function syncGuide(): void {
  const at = document.getElementById('cw-guide-slot')
  if (!at) return
  const next = guideHtml()
  if (guideRendered.get(at) === next) return
  const control = document.activeElement
  const focus = control instanceof HTMLElement && at.contains(control) ? control : null
  at.innerHTML = next
  guideRendered.set(at, next)
  if (focus) {
    const match = Array.from(at.querySelectorAll<HTMLButtonElement>('[data-open]')).find(b => b.dataset.open === focus.dataset.open)
    const target = match ?? at.querySelector<HTMLElement>('summary')
    target?.focus({ preventScroll:true })
  }
}

function sectionInner(): string {
  const rows = listError ? `<p class="cw-addon-err">${esc(listError)}</p><button type="button" class="btn sm" data-cw-addon="retry-list">Try again</button>`
    : addonGroups(list).map(({ label, rows }) => `
        <section class="cw-addon-group">
          <h4>${esc(label)}</h4>
          ${rows.map(a => addonRow(a) + (a.id === 'sixm' ? sixmRows() : '')).join('')}
        </section>`).join('')
  return `<div class="flat-rows">${gameRow()}</div>${rows}`
}

/** settings: the whole "game files and add-ons" section */
export function addonsSectionHtml(): string {
  return `
    <div class="adv-section" id="cw-addons-section">
      <h3 class="adv-section-title" tabindex="-1">Game files and add-ons</h3>
      ${viseHtml()}
      <div id="cw-guide-slot">${guideHtml()}</div>
      <div id="cw-addons">${sectionInner()}</div>
    </div>`
}

function tourInner(): string {
  if (listError) return `<p class="cw-addon-err">${esc(listError)}</p>`
  if (!loaded) return '<p class="cw-ro">Looking</p>'
  const missing = missingNeeded(list)
  const waiting = list.filter(a => a.needed && a.status === 'waiting-for-hash')
  const items = list
    .filter(a => a.needed)
    .map(a => {
      const p = progress.get(a.id)
      const pct = p ? percent(p[0], p[1]) : null
      const state = p ? (pct === null ? 'Downloading' : `${pct}%`) : errors.get(a.id) ?? STATUS_TEXT[a.status]
      return `<li><span>${esc(a.name)}</span><span class="cw-ro">${esc(state)}</span></li>`
    })
    .join('')
  const button = missing.length
    ? `<button type="button" class="btn sm" data-cw-addon="install-missing"${busy ? ' disabled' : ''}>Install what's missing (${missing.length})</button>`
    : waiting.length
      ? '<p class="cw-ro">Some add-ons wait for a verified hash. They show up in settings.</p>'
      : '<p class="cw-addon-ok">Everything you need is here.</p>'
  return `<ul class="cw-addon-tour">${items}</ul>${button}`
}

/** the intro's add-ons card: what is missing and one button for all of it */
export function addonsTourHtml(): string {
  return `<div class="cw-tour-addons" id="cw-tour-addons" aria-live="polite">${tourInner()}</div>`
}

function redraw(): void {
  const s = document.getElementById('cw-addons')
  if (s) {
    // Progress and the quick file check refresh this list in place. Keep a
    // keyboard user on the same control without moving the scroll position.
    const active = document.activeElement
    const prev = active instanceof HTMLElement && s.contains(active) ? active.dataset : undefined
    s.innerHTML = sectionInner()
    if (prev?.cwPackage && prev.id) focusRow(prev.id, prev.cwPackage)
    else if (prev?.cwAddon || prev?.cwSixm) {
      const controls = s.querySelectorAll<HTMLElement>('[data-cw-addon], [data-cw-sixm]')
      Array.from(controls).find(c => c.dataset.id === prev.id && c.dataset.cwAddon === prev.cwAddon &&
        c.dataset.cwSixm === prev.cwSixm)?.focus({ preventScroll: true })
    }
  }
  const t = document.getElementById('cw-tour-addons')
  if (t) t.innerHTML = tourInner()
  const p = document.getElementById('cw-play-runtimes')
  if (p) p.outerHTML = playRuntimesHtml()
}

async function loadList(): Promise<void> {
  try {
    list = await invoke<Addon[]>('addons_list')
    if (confirming && !list.some(a => a.id === confirming && canRemove(a))) closePanel()
    listError = ''
    loaded = true
  } catch (error) {
    listError = plainError(error)
  }
  syncGuide()
  redraw()
}

async function installOne(id: string): Promise<boolean> {
  errors.delete(id)
  done.delete(id)
  progress.set(id, [0, 0])
  redraw()
  try {
    done.set(id, plainError(await invoke<string>('addon_install', { id })))
    return true
  } catch (error) {
    // what was there stays; the row offers "try again"
    errors.set(id, plainError(error))
    return false
  } finally {
    progress.delete(id)
  }
}

async function install(ids: string[]): Promise<void> {
  if (busy) return
  busy = ids.join(',')
  try {
    for (const id of ids) {
      const ok = await installOne(id)
      await loadList()
      if (!ok) break
    }
  } finally {
    busy = ''
    changed()
    redraw()
  }
}

/** tells the other cards (variable weather) that an add-on came or went */
function changed(): void {
  refreshVise()
  window.dispatchEvent(new CustomEvent('cw-addons-changed', { detail: { from: 'addons' } }))
}

async function removeOne(id: string, wipe: boolean): Promise<void> {
  if (busy) return
  busy = id
  errors.delete(id)
  done.delete(id)
  redraw()
  try {
    done.set(id, plainError(await invoke<string>('addon_remove', { id, clearSettings: wipe })))
  } catch (error) {
    errors.set(id, plainError(error))
  } finally {
    busy = ''
    await loadList()
    changed()
  }
}

/** the quick check: every size and a few small key files */
// The delayed size check must not replace a more recent full result.
// A check can finish while a different tab is open. Invalidate the footer,
// the Play headline and the chip together, including after a successful repair.
let fileChecks = 0
function publishCheck(): void {
  const mismatch = gameMismatch()
  setBannerNote(mismatch ? `<div class="cw-update-banner is-warn" role="alert"><span>${esc(mismatch)}</span><button type="button" class="btn sm ghost" data-action="open-addons">Check files</button><button type="button" class="btn sm ghost" data-cw-addon="hide-note">Hide</button></div>` : '')
  redraw()
  window.dispatchEvent(new CustomEvent('cw-file-check'))
}

async function quickCheck(): Promise<void> {
  if (fileChecks) return
  const revision = ++fileChecks
  try {
    const report = await invoke<GameReport>('game_check_quick')
    if (revision !== fileChecks) return
    game = report
    gameError = ''
  } catch (error) {
    if (revision !== fileChecks) return
    gameError = plainError(error)
  }
  publishCheck()
}

async function fullCheck(): Promise<void> {
  if (gameRun) return
  fileChecks++
  gameRun = { done: 0, total: 0, file: '' }
  gameError = ''
  redraw()
  try {
    game = await invoke<GameReport>('game_check_full')
    showDiffs = false
  } catch (error) {
    gameError = plainError(error)
  } finally {
    gameRun = null
    publishCheck()
  }
}

async function loadSixm(): Promise<void> {
  try {
    sixm = await invoke<{ keepUpdated: boolean; rejoin: boolean }>('sixm_options')
    sixmError = ''
  } catch (error) {
    sixmError = plainError(error)
  }
  redraw()
}

async function setSixm(which: string, on: boolean): Promise<void> {
  try {
    sixm = await invoke<{ keepUpdated: boolean; rejoin: boolean }>('set_sixm_option', { which, on })
    sixmError = ''
  } catch (error) {
    sixmError = plainError(error)
  }
  redraw()
}

async function changeAddon(btn: HTMLElement, id: string, installRequested: boolean, wipe = false): Promise<void> {
  const section = btn.closest('#cw-addons')
  const returnFocus = section && btn === document.activeElement
  if (installRequested) await install([id])
  else await removeOne(id, wipe)
  // The action may have changed, e.g. Disable is now Enable. Never pull
  // focus back if the user moved elsewhere while the installer was busy.
  if (returnFocus && section.isConnected && document.activeElement === document.body) {
    const buttons = section.querySelectorAll<HTMLButtonElement>('button[data-cw-addon]:enabled')
    Array.from(buttons).find(b => b.dataset.id === id)?.focus({ preventScroll: true })
  }
}

function closePanel(): void {
  confirming = packageId = sourceNote = ''
  clearSettings = false
}

function focusRow(id: string, action: string): void {
  const root = document.getElementById('cw-addons')
  if (!root) return
  Array.from(root.querySelectorAll<HTMLElement>('[data-cw-addon],[data-cw-package]')).find(el =>
    el.dataset.id === id && (el.dataset.cwAddon || el.dataset.cwPackage) === action)?.focus({ preventScroll: true })
}

async function packageAction(button: HTMLElement): Promise<void> {
  const { id, cwPackage: action } = button.dataset
  const a = list.find(item => item.id === id)
  if (!a || !id) return
  if (action === 'details') {
    const open = packageId !== id
    closePanel()
    if (open) packageId = id
    redraw()
    return
  }
  if (action === 'link' || action === 'hash') {
    if (id !== packageId || !a.package) return
    const value = action === 'link' ? packageSource(a.package).release : a.package.sha256
    if (!value) return
    let note = action === 'link' ? 'Release link copied.' : 'SHA-256 copied.'
    try { await navigator.clipboard.writeText(value) }
    catch { note = 'Could not copy. Check clipboard permissions.' }
    if (id === packageId) {
      sourceNote = note
      redraw()
    }
    return
  }
  if (confirming !== id) return
  if (action === 'clear' && button instanceof HTMLInputElement) {
    clearSettings = button.checked
    redraw()
  } else if (action === 'cancel') {
    closePanel()
    redraw()
    focusRow(id, 'remove')
  } else if (action === 'confirm' && !busy && canRemove(a)) {
    const wipe = clearSettings && !!a.package?.settings.length
    closePanel()
    await changeAddon(button, id, false, wipe)
  }
}

function onClick(event: MouseEvent): void {
  const pkg = (event.target as HTMLElement | null)?.closest<HTMLElement>('[data-cw-package]')
  if (pkg) {
    void packageAction(pkg)
    return
  }
  const box = (event.target as HTMLElement | null)?.closest<HTMLInputElement>('input[data-cw-sixm]')
  if (box) {
    void setSixm(box.dataset.cwSixm ?? '', box.checked)
    return
  }
  const btn = (event.target as HTMLElement | null)?.closest<HTMLElement>('[data-cw-addon]')
  if (!btn) return
  event.preventDefault()
  const what = btn.dataset.cwAddon
  if (what === 'remove' && btn.dataset.id && btn.dataset.id !== 'vi-ultrawide') {
    const id = btn.dataset.id
    if (busy || !list.some(a => a.id === id && canRemove(a))) return
    closePanel()
    confirming = id
    redraw()
    focusRow(id, 'cancel')
  } else if ((what === 'install' || what === 'remove') && btn.dataset.id) {
    closePanel()
    void changeAddon(btn, btn.dataset.id, what === 'install')
  }
  else if (what === 'install-missing') void install(missingNeeded(list).map(a => a.id))
  else if (what === 'verify') void fullCheck()
  else if (what === 'verify-stop') void invoke('game_check_cancel')
  else if (what === 'retry-list') void loadList()
  else if (what === 'hide-note') setBannerNote('')
  else if (what === 'diffs') {
    showDiffs = !showDiffs
    redraw()
  }
}

/** the optional runtime row on Play: only what is missing or has an update */
export function playRuntimesHtml(): string {
  if (!list) {
    if (!listError) return '<div id="cw-play-runtimes" hidden></div>'
    return `<div id="cw-play-runtimes" class="cw-runtimes"><p class="cw-runtimes-head">Optional runtimes</p><p class="cw-runtime-why">Could not read the add-on list: ${esc(listError)}</p><button type="button" class="btn sm" data-cw-addon="retry-list">Try again</button></div>`
  }
  const wanted = ['streamline', 'frame-warp-runtime', 'sdl3']
  const rows = list.filter(a => wanted.includes(a.id) && (a.status === 'missing' || a.status === 'update'))
  if (!rows.length) return '<div id="cw-play-runtimes" hidden></div>'
  const items = rows.map(a => {
    const installing = progress.has(a.id)
    const size = formatSize(a.size)
    return `<li class="cw-runtime" title="${esc(a.why)}"><span class="cw-runtime-name">${esc(a.name)}</span><button type="button" class="btn sm" data-cw-addon="install" data-id="${esc(a.id)}"${installing ? ' disabled' : ''}>${installing ? 'Installing' : `Install${size ? ` (${size})` : ''}`}</button></li>`
  }).join('')
  return `<div id="cw-play-runtimes" class="cw-runtimes"><p class="cw-runtimes-head">Optional runtimes <span class="cw-ro">one click, hash checked</span></p><ul class="cw-runtime-list">${items}</ul></div>`
}
let started = false

/** once, from main(): the clicks, the progress events, the list and the quick game check */
export function initAddons(context: () => GuideContext): void {
  if (started) return
  helpContext = context
  document.addEventListener('toggle', e => {
    if (e.target instanceof HTMLDetailsElement && e.target.id === 'cw-guide' && e.target.isConnected) helpOpen = e.target.open
  }, true)
  started = true
  initVise()
  initUltrawide(() => helpContext().output)
  document.addEventListener('click', onClick)
  document.addEventListener('keydown', event => {
    if (event.key !== 'Escape' || (!confirming && !packageId)) return
    if (!(event.target instanceof Element) || !event.target.closest('.cw-package, .cw-package-title')) return
    const id = confirming || packageId
    const action = confirming ? 'remove' : 'details'
    event.preventDefault()
    event.stopPropagation()
    closePanel()
    redraw()
    focusRow(id, action)
  }, true)
  window.addEventListener('cw-addons-changed', e => {
    if ((e as CustomEvent).detail?.from !== 'addons') void loadList()
  })
  void listen<{ id: string; done: number; total: number }>('addon-progress', e => {
    if (!progress.has(e.payload.id)) return
    progress.set(e.payload.id, [e.payload.done, e.payload.total])
    redraw()
  }).catch(() => {})
  void listen<{ done: number; total: number; file: string }>('game-check-progress', e => {
    if (!gameRun) return
    gameRun = e.payload
    redraw()
  }).catch(() => {})
  void loadList()
  void loadSixm()
  window.setTimeout(() => void quickCheck(), 2000)
}

/** The last completed check or a failed attempt. The check never blocks play. */
export function gameMismatch(): string | null {
  if (gameError) return 'File check unavailable. Review game files in Settings.'
  return game && !game.ok ? game.message.trim() || 'Check game files in Settings.' : null
}
