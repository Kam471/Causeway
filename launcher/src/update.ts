// The update page: automatic launcher and game layer updates every launch, manual download and
// restart, the layer Yes/No prompt when pipelines need rebuilding, the test channel, history.
// The backend (update.rs) verifies every download against SHA256SUMS; the layer goes through the
// payload installer (saves, settings, cache and launcher.json are kept). Never while the game runs.

import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'

import {
  AUTO_LAUNCHER_KEY, AUTO_LAYER_KEY, UPDATE_AUTO_KEY, UPDATE_LAST_KEY,
  autoLauncherOn as parseAutoLauncherOn, autoLayerOn as parseAutoLayerOn,
  formatSize, layerNeedsRebuild, layerOfferName, percent, plainError, shouldAutoCheck,
} from './addons-data'
import type { PendingLayer, UpdateInfo } from './addons-data'
import { STAY_OFFLINE_KEY, stayOffline } from './offline-data'
import { PREP_MODE_KEY, PREP_READY_KEY } from './wins'

type Phase = 'idle' | 'checking' | 'downloading' | 'ready' | 'installing'
type LayerSource = 'bundled' | 'release'

interface LayerOffer {
  source: LayerSource
  version: number | null
  build: string | null
  rebuild: boolean
}

let info: UpdateInfo | null = null
let phase: Phase = 'idle'
let error = ''
let setupPath = ''
let prog: [number, number] = [0, 0]
let dismissed = false
/** reinstall previous: the version being put back, null for a normal update */
let putBack: string | null = null
let history: { version: string; since: string }[] = []
let previous: string | null = null
let armedPrev = false
let armTimer = 0
/** Automatic updates are normally applied at the next quiet exit. */
let autoQueued = false
let armedOnClose = false
let quietOffer = false
let revision = 0
let retryAfter = 0
let failures = 0
const RESTART_NOW = 'causeway.update.restartNow'
const restartNow = () => readStore(RESTART_NOW) === '1'
export const quietUpdates = () => autoLauncherOn() && !restartNow()

// Reuse the launcher's status poll. A game or shader preparation can
// extend past a startup check, especially when the launcher is in the tray.
export function resumeUpdates(busy: boolean): void {
  if (reviewInProgress()) return
  if (!started || !retryAfter || busy || offline() || phase !== 'idle' || layerBusy || layerPrompt || autoUpdating) return
  if (Date.now() < retryAfter || (!autoLayerOn() && !autoLauncherOn())) return
  retryAfter = 0
  void check(false)
}

function retryCheck(): void {
  // Bound unattended retries on a missing release or unreliable network.
  retryAfter = Date.now() + [60_000, 5 * 60_000, 30 * 60_000, 6 * 3600_000][Math.min(3, failures++)]
}

function cancelAutomatic(): void {
  revision++
  const cancel = autoQueued || armedOnClose
  quietOffer = cancel
  if ((autoQueued || armedOnClose) && phase === 'ready') {
    phase = 'idle'
    setupPath = ''
  }
  autoQueued = false
  if (cancel) {
    armedOnClose = false
    void invoke('update_on_close', { path: null, version: null }).catch(() => {})
  }
}

/** the layer update in flight, its progress and message */
let layerBusy = false
let layerProg: [number, number] = [0, 0]
let layerError = ''
let layerNote = ''
let bundledPending: PendingLayer | null = null
let manualLayer = false
let layerPrompt: LayerOffer | null = null
let layerSkippedBuild: string | null = null
let layerPromptShownFor: string | null = null
let autoLayerAttemptedFor: string | null = null
let promptWasOpen = false
let promptOpener: HTMLElement | null = null
/** the first check of this launch finished (or was skipped offline): the bundled layer prompt may show */
let checkAttempted = false
/** a launcher auto update is downloading/installing: layer offers wait for it */
let autoUpdating = false
let onLayerInstalledCb: ((rebuild: boolean) => void) | null = null

/** the test channel: also pre-releases (default off) */
export const UPDATE_TESTS_KEY = 'causeway.updateTests'
function tests(): boolean {
  return readStore(UPDATE_TESTS_KEY) === '1'
}

function readStore(key: string): string | null {
  try {
    return localStorage.getItem(key)
  } catch {
    return null
  }
}

function writeStore(key: string, value: string): void {
  try {
    localStorage.setItem(key, value)
  } catch {
    // kept for this session only
  }
}

function autoLauncherOn(): boolean {
  return parseAutoLauncherOn(readStore(AUTO_LAUNCHER_KEY), readStore(UPDATE_AUTO_KEY))
}

function autoLayerOn(): boolean {
  return parseAutoLayerOn(readStore(AUTO_LAYER_KEY))
}

const LAYER_SKIP_KEY = 'causeway.layer.skip'
const UPDATE_PIN_KEY = 'causeway.update.pin'

function loadSkippedLayer(): string | null {
  return readStore(LAYER_SKIP_KEY)
}

function saveSkippedLayer(key: string): void {
  writeStore(LAYER_SKIP_KEY, key)
}

function pinnedVersion(): string | null {
  const p = (readStore(UPDATE_PIN_KEY) ?? '').trim()
  return p || null
}

/** the launcher was put back to this version with Reinstall previous: automatic updates stay paused */
function isPinnedToCurrent(): boolean {
  const p = pinnedVersion()
  return !!p && !!info && p === info.current
}

function prepReady(): string | null {
  try {
    return localStorage.getItem(PREP_READY_KEY)
  } catch {
    return null
  }
}

function prepModeRaw(): string | null {
  try {
    return localStorage.getItem(PREP_MODE_KEY)
  } catch {
    return null
  }
}

function esc(value: unknown): string {
  return String(value ?? '').replace(/[&<>"']/g, ch => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[ch]!)
}

function offline(): boolean {
  return stayOffline(readStore(STAY_OFFLINE_KEY))
}

let onInfo: (() => void) | null = null

/** main.ts: called when a check brought the release (the home shows its first notes line) */
export function onUpdateInfo(fn: () => void): void {
  onInfo = fn
}

/** main.ts: runs after a layer install landed; reloads the snapshot and, with rebuild, prepares shaders */
export function onLayerInstalled(fn: (rebuild: boolean) => void): void {
  onLayerInstalledCb = fn
}

/** main.ts, after every snapshot load: the bundled layer update waiting for a choice, if any */
export function setBundledPending(pending: PendingLayer | null, manual = false): void {
  manualLayer = manual
  bundledPending = manual ? null : pending
  if (started) {
    if (manualLayer) layerPrompt = null
    if (bundledPending) {
      if (checkAttempted) maybeAutoLayer()
    } else {
      if (layerPrompt?.source === 'bundled') layerPrompt = null
      redraw()
    }
  }
}

/** the first line of the latest release's notes, "" when the check has not run or the release has none */
export function releaseNotesLine(): string {
  return info?.notesLine ?? ''
}

function auto(): boolean {
  return readStore(UPDATE_AUTO_KEY) !== '0'
}

async function gameBusy(): Promise<boolean> {
  try {
    const st = await invoke<{ running: boolean; preparing?: boolean }>('status')
    return !!st.running || !!st.preparing
  } catch {
    // A failed probe is never permission to replace files.
    return true
  }
}

function offerKey(offer: LayerOffer): string {
  return offer.build ?? (offer.version ? `v${offer.version}` : offer.source)
}

function releaseOffer(): LayerOffer | null {
  const l = info?.layer
  if (!l?.available) return null
  return {
    source: 'release',
    version: l.version,
    build: l.build,
    rebuild: layerNeedsRebuild(prepReady(), l.build, l.rebuild, prepModeRaw()),
  }
}

function bundledOffer(p: PendingLayer): LayerOffer {
  return {
    source: 'bundled',
    version: p.version,
    build: p.build,
    rebuild: p.rebuild || layerNeedsRebuild(prepReady(), p.build, false, prepModeRaw()),
  }
}

function currentLayerOffer(): LayerOffer | null {
  if (manualLayer) return null
  const b = bundledPending ? bundledOffer(bundledPending) : null
  const r = releaseOffer()
  if (b && r) return (r.version ?? 0) > (b.version ?? 0) ? r : b
  return b ?? r
}

function actionHtml(): string {
  if (phase === 'checking') return '<span class="cw-ro">Checking</span>'
  if (phase === 'downloading') {
    const p = percent(prog[0], prog[1])
    return `<div class="cw-addon-bar${p === null ? ' is-unknown' : ''}" role="progressbar"><span style="width:${p ?? 100}%"></span></div>`
  }
  if (phase === 'ready') return `<button type="button" class="btn sm primary" data-cw-update="install">${armedOnClose ? 'Update now' : 'Restart to update'}</button>`
  if (phase === 'installing') return '<span class="cw-ro">Updating</span>'
  if (info?.available) {
    const size = formatSize(info.zipSize || info.setupSize)
    return `<button type="button" class="btn sm" data-cw-update="download">Download ${esc(info.latest ?? '')}${size ? ` (${size})` : ''}</button>`
  }
  return '<button type="button" class="btn sm" data-cw-update="check">Check now</button>'
}

function statusLine(): string {
  if (error) return `<p class="cw-addon-err">${esc(error)}</p>`
  if (armedOnClose) return `<p class="cw-addon-ok">Causeway ${esc(info?.latest ?? '')} is verified. It will install when you quit with the game and shader preparation closed.</p>`
  if (phase === 'ready') return `<p class="cw-addon-ok">${putBack ? `Causeway ${esc(putBack)} is downloaded and its hash matches.` : 'The update is downloaded and its hash matches.'}</p>`
  if (isPinnedToCurrent()) return `<p class="cw-ro">Put back to ${esc(pinnedVersion() ?? '')}: automatic updates are paused. Download a newer version to resume them.</p>`
  if (info?.available) return `<p class="cw-addon-ok">Causeway ${esc(info.latest)} is out.</p>`
  if (info?.note) return `<p class="cw-ro">${esc(info.note)}</p>`
  return ''
}

function layerStatusHtml(): string {
  if (manualLayer) {
    const l = info?.layer
    const release = l?.version && Number.isSafeInteger(l.version) ? ` Release layer v${l.version}.` : ''
    const current = l?.current ? ` Installed ${esc(l.current)}.` : ''
    return `<p class="setting-desc" id="custom-layer-note">This folder uses a custom launch script. Update the game layer separately. Launcher updates leave your layer and script in place.${current}${release}</p>`
  }
  if (layerError) return `<p class="cw-addon-err">${esc(layerError)}</p>`
  if (layerBusy) {
    const p = percent(layerProg[0], layerProg[1])
    return `<p class="cw-addon-ok">Updating the game layer...</p><div class="cw-addon-bar${p === null ? ' is-unknown' : ''}" role="progressbar"><span style="width:${p ?? 100}%"></span></div>`
  }
  if (layerNote) return `<p class="cw-addon-ok">${esc(layerNote)}</p>`
  const offer = currentLayerOffer()
  if (offer) {
    const name = layerOfferName(offer.version, offer.build)
    return `<p class="cw-addon-ok">${esc(name)} is out.${offer.rebuild ? ' Pipelines have to be rebuilt.' : ''}</p>`
  }
  if (info?.layer?.note) return `<p class="cw-ro">${esc(info.layer.note)}</p>`
  return ''
}

function layerActionHtml(): string {
  if (manualLayer) return '<span class="cw-ro">Manual</span>'
  if (layerBusy) return '<span class="cw-ro">Updating layer</span>'
  if (currentLayerOffer()) return '<button type="button" class="btn sm primary" data-cw-update="layer-update">Update layer</button>'
  return ''
}

function layerPromptHtml(): string {
  if (!layerPrompt) return ''
  const name = layerOfferName(layerPrompt.version, layerPrompt.build)
  return `
    <div class="cw-layer-dialog-backdrop">
      <div class="cw-layer-dialog" role="dialog" aria-modal="true" aria-labelledby="cw-layer-dialog-title">
        <h2 id="cw-layer-dialog-title">${esc(name)} is available</h2>
        <p>Pipelines have to be rebuilt to use it. Update the layer now and rebuild the pipelines?</p>
        <div class="cw-layer-dialog-buttons">
          <button type="button" class="btn primary" data-cw-update="layer-yes">Yes, update and rebuild</button>
          <button type="button" class="btn" data-cw-update="layer-no">No</button>
        </div>
      </div>
    </div>`
}

const CONSOLE_KEY = 'causeway.showConsole'
function showConsole(): boolean {
  return readStore(CONSOLE_KEY) === '1'
}
/** tells the backend once at start and on every change */
export function syncShowConsole(): void {
  void invoke('set_show_console', { on: showConsole() }).catch(() => {})
}

/** mirrors the two automatic update switches to the backend (payload guard before the page loads) */
async function syncUpdatePrefsImpl(): Promise<void> {
  try {
    await invoke('set_update_prefs', { prefs: { autoLauncher: autoLauncherOn(), autoLayer: autoLayerOn() } })
  } catch {
    // the page keeps its own switches; the next save retries
  }
}

function syncPrefs(): void {
  void syncUpdatePrefsImpl()
}

/** main.ts calls this before the first snapshot load, so the backend guard sees the saved switches */
export function syncUpdatePrefs(): Promise<void> {
  return syncUpdatePrefsImpl()
}

function preference(id: string, label: string, help: string, checked: boolean): string {
  return `<div class="setting-row">
    <div class="setting-info">
      <div class="setting-label-row"><label class="setting-label" for="update-${id}">${label}</label></div>
      <p class="setting-desc" id="update-${id}-help">${help}</p>
    </div>
    <div class="setting-control-cell">
      <input type="checkbox" role="switch" class="coast-toggle" id="update-${id}" data-cw-update="${id}"
        aria-describedby="update-${id}-help"${checked ? ' checked' : ''}>
    </div>
  </div>`
}

function rowInner(): string {
  const autoLauncher = autoLauncherOn()
  const autoLayer = autoLayerOn()
  const channel = tests() ? 'Includes test builds.' : 'Stable releases only.'
  const launcherDesc = offline() ? 'Automatic checks are paused while offline.' : channel + ' Downloads are checked against the release checksum.'
  const layerAction = layerActionHtml()
  const historyText = history.length
    ? history.slice(0, 5).map(h => `v${h.version.replace(/^v/, '')} · ${h.since}`).join('  /  ')
    : 'Versions appear here when you start a new release.'
  return `
    <div class="setting-row">
      <div class="setting-info">
        <div class="setting-label-row"><span class="setting-label">Check for updates</span></div>
        <p class="setting-desc">${launcherDesc}</p>
        ${statusLine()}
      </div>
      <div class="setting-control-cell">${actionHtml()}</div>
    </div>
    ${layerAction || layerStatusHtml() ? `<div class="setting-row">
      <div class="setting-info">
        <div class="setting-label-row"><span class="setting-label">Game layer</span></div>
        ${layerStatusHtml()}
      </div>
      <div class="setting-control-cell">${layerAction}</div>
    </div>` : ''}
    ${preference('autoInstall', 'Automatic launcher updates', restartNow() ? 'Download a verified release and restart Causeway when ready.' : 'Download quietly and install when you quit. The next launch uses the update.', autoLauncher)}
    ${manualLayer ? '' : preference('autoLayer', 'Automatic layer updates', 'Update the layer at launch. Ask first if the pipelines need rebuilding.', autoLayer)}
    ${preference('offline', 'Stay offline', 'Pause update checks, friends, remote images and Discord status. Manual add-on downloads remain available.', offline())}
    <details class="coast-expand" id="update-advanced">
      <summary>Test builds, console and manual checks</summary>
      ${preference('tests', 'Include test releases', 'Try early builds that may be less stable.', tests())}
      ${preference('restart', 'Restart immediately', 'For automatic updates, restart as soon as the download is verified instead of waiting for you to quit.', restartNow())}
      ${preference('console', 'Show the game console', 'Open the console for troubleshooting. Logs are saved either way.', showConsole())}
      ${preference('auto', 'Daily update check', 'Check once a day when both automatic update options are off.', auto())}
    </details>
    <div class="setting-row">
      <div class="setting-info">
        <div class="setting-label-row"><span class="setting-label">Update history</span></div>
        <p class="setting-desc">${esc(historyText)}</p>
      </div>
      <div class="setting-control-cell">${
        previous
          ? `<button type="button" class="btn sm${armedPrev ? ' is-armed' : ''}" data-cw-update="previous"${phase !== 'idle' ? ' disabled' : ''}>${armedPrev ? `Put back ${esc(previous)}? Click again` : `Reinstall ${esc(previous)}`}</button>`
          : ''
      }</div>
    </div>`
}

/** a new causeway is out (for the status chip on the home) */
export function updateAvailable(): boolean {
  return !!info?.available && !quietOffer
}

/** settings > about and Updates & news: the update rows */
export function updateRowHtml(): string {
  return `<div id="cw-update-row">${rowInner()}</div>`
}

/** the backend's text when the owner refuses the update's administrator prompt (update.rs UPDATE_CANCELLED) */
export const UPDATE_CANCELLED = 'Update cancelled'

/** a refused prompt is not a failure: the setup stays downloaded and "Restart to update" asks again */
export function cancelledInstall(message: string): boolean {
  return message.trim().toLowerCase().startsWith(UPDATE_CANCELLED.toLowerCase())
}

function bannerHtml(): string {
  if ((quietOffer || offline()) && !putBack) return ''
  const cancelled = phase === 'ready' && cancelledInstall(error)
  if (dismissed || (error && !cancelled) || !(info?.available || putBack || phase === 'ready' || phase === 'downloading' || phase === 'installing')) return ''
  const label = cancelled
    ? esc(UPDATE_CANCELLED)
    : putBack
      ? `Causeway ${esc(putBack)} is ready to put back`
      : phase === 'installing' || (phase === 'downloading' && autoQueued)
        ? `Updating Causeway to ${esc(info?.latest ?? '')}`
        : `Causeway ${esc(info?.latest ?? '')} is out`
  const later = autoLauncherOn() && !putBack && !cancelled ? '' : '<button type="button" class="btn sm ghost" data-cw-update="later">Later</button>'
  return `
    <div class="cw-update-banner" role="status">
      <span>${label}</span>
      ${actionHtml()}
      ${later}
    </div>`
}

let bannerExtra = ''

/** a second line in the banner (the game file check uses it); empty clears it */
export function setBannerNote(html: string): void {
  bannerExtra = html
  redraw()
}

function redraw(): void {
  const row = document.getElementById('cw-update-row')
  if (row) {
    // a controller or keyboard keeps its place: focus goes back to the same control
    const a = document.activeElement as HTMLElement | null
    const kept = a && row.contains(a) ? a.dataset.cwUpdate : undefined
    const open = row.querySelector<HTMLDetailsElement>('#update-advanced')?.open
    const inSummary = a?.matches('#update-advanced > summary')
    row.innerHTML = rowInner()
    if (open) row.querySelector('#update-advanced')?.setAttribute('open', '')
    if (inSummary) row.querySelector<HTMLElement>('#update-advanced > summary')?.focus({ preventScroll: true })
    if (kept) row.querySelector<HTMLElement>(`[data-cw-update="${kept}"]:not(:disabled)`)?.focus()
  }
  let host = document.getElementById('cw-update-host')
  if (!host) {
    host = document.createElement('div')
    host.id = 'cw-update-host'
    document.body.appendChild(host)
  }
  let dialogHost = document.getElementById('cw-layer-dialog-host')
  if (!dialogHost) {
    dialogHost = document.createElement('div')
    dialogHost.id = 'cw-layer-dialog-host'
    document.body.appendChild(dialogHost)
  }
  const active = document.activeElement as HTMLElement | null
  const inDialog = !!active?.closest?.('.cw-layer-dialog')
  const promptAction = inDialog ? active?.dataset.cwUpdate : undefined
  if (layerPrompt && !promptWasOpen) {
    promptOpener = active && active !== document.body && !inDialog ? active : null
  }
  host.innerHTML = bannerHtml() + bannerExtra
  dialogHost.innerHTML = layerPromptHtml()
  // the app and the small banner are inert while the modal question is open (keyboard, pad, clicks)
  const appFrame = document.getElementById('app-frame')
  if (appFrame) {
    if (layerPrompt) appFrame.setAttribute('inert', '')
    else appFrame.removeAttribute('inert')
  }
  if (layerPrompt) host.setAttribute('inert', '')
  else host.removeAttribute('inert')
  if (layerPrompt) {
    if (promptAction) dialogHost.querySelector<HTMLElement>(`[data-cw-update="${promptAction}"]`)?.focus()
    else if (!promptWasOpen) dialogHost.querySelector<HTMLElement>('[data-cw-update="layer-yes"]')?.focus()
  } else if (promptWasOpen) {
    if (promptOpener?.isConnected) promptOpener.focus()
    else document.querySelector<HTMLElement>('[data-cw-update="layer-update"]')?.focus()
    promptOpener = null
  }
  promptWasOpen = !!layerPrompt
}

async function check(manual: boolean): Promise<void> {
  if (phase !== 'idle' || layerBusy) return
  if (offline()) {
    if (manual) {
      error = 'Stay offline is on. Turn it off to check'
      redraw()
    }
    return
  }
  const token = revision
  phase = 'checking'
  quietOffer = !manual && quietUpdates()
  error = ''
  redraw()
  let ok = false
  try {
    if (!manual && (await gameBusy() || reviewInProgress())) {
      retryAfter = Date.now()
      return
    }
    if (token !== revision || offline()) return
    const result = await invoke<UpdateInfo>('update_check', { tests: tests() })
    if (token !== revision || offline()) return
    info = result
    quietOffer = quietOffer && (!!result.zipName || !result.available || isPinnedToCurrent())
    writeStore(UPDATE_LAST_KEY, String(Date.now()))
    if (manual) dismissed = false
    if (!result.available || manual || !autoLauncherOn() || !result.zipName) failures = 0
    retryAfter = Date.now() + 6 * 3600_000
    ok = true
  } catch (e) {
    if (token !== revision) return
    error = plainError(e)
    retryCheck()
  } finally {
    phase = 'idle'
    checkAttempted = true
    redraw()
    // A quiet check must not replace a focused field or reset Play's scroll.
    if (!quietOffer) onInfo?.()
  }
  if (ok && !manual) await afterCheck()
  else if (autoLayerOn() && !(await gameBusy())) maybeAutoLayer()
}

async function afterCheck(): Promise<void> {
  if (!info || isPinnedToCurrent() || offline()) return
  if (autoLauncherOn() && info.available && !putBack && info.zipName) {
    // The ZIP already includes the game layer. Do not send a second
    // request for the same archive if the first attempt failed.
    await autoUpdate()
    return
  }
  if (autoLayerOn() && !(await gameBusy())) maybeAutoLayer()
}

/** Keep unattended work in the trusted ZIP path. A setup-only release,
 * downgrade or manual check still offers an explicit install action. */
async function autoUpdate(): Promise<void> {
  const offered = info
  if (autoUpdating || phase !== 'idle' || !offered?.available || !offered.zipName || !offered.latest
    || !autoLauncherOn() || putBack || isPinnedToCurrent() || offline()) return
  const token = revision
  const current = () => token === revision && autoQueued && autoLauncherOn() && !offline() && !putBack
  autoUpdating = true
  autoQueued = true
  quietOffer = !restartNow()
  try {
    await download(false)
    if (!current() || (phase as Phase) !== 'ready' || !setupPath) return
    if (restartNow()) {
      await installNow()
      return
    }
    await invoke('update_on_close', { path: setupPath, version: offered.latest })
    if (!current()) {
      await invoke('update_on_close', { path: null, version: null })
      return
    }
    armedOnClose = true
    failures = 0
  } catch (e) {
    if (current()) {
      error = plainError(e)
      phase = 'idle'
      setupPath = ''
      retryCheck()
    }
  } finally {
    autoQueued = false
    autoUpdating = false
    redraw()
  }
}

async function loadHistory(): Promise<void> {
  try {
    const h = await invoke<{ history: { version: string; since: string }[]; previous: string | null }>('update_history')
    history = h.history
    previous = h.previous
  } catch {
    history = []
    previous = null
  }
  redraw()
}

/** reinstall previous: the release of the version before, hash checked like an update */
async function downloadPrevious(): Promise<void> {
  if (phase !== 'idle' || !previous) return
  quietOffer = false
  if (offline()) {
    error = 'Stay offline is on. Turn it off first'
    redraw()
    return
  }
  phase = 'downloading'
  prog = [0, 0]
  error = ''
  putBack = previous
  dismissed = false
  autoQueued = false
  redraw()
  if (await gameBusy()) {
    error = 'Close the game first: Causeway never updates while it runs'
    putBack = null
    phase = 'idle'
    redraw()
    return
  }
  try {
    setupPath = await invoke<string>('update_download', { tests: false, version: previous })
    phase = 'ready'
  } catch (e) {
    error = plainError(e)
    putBack = null
    phase = 'idle'
  }
  redraw()
}

async function download(manual = true): Promise<void> {
  if (phase !== 'idle' || layerBusy) return
  const token = revision
  if (manual) quietOffer = false
  if (offline()) {
    error = 'Stay offline is on. Turn it off first'
    redraw()
    return
  }
  if (manual && !putBack) writeStore(UPDATE_PIN_KEY, '')
  phase = 'downloading'
  prog = [0, info?.zipSize ?? info?.setupSize ?? 0]
  error = ''
  dismissed = false
  redraw()
  if (await gameBusy()) {
    if (manual) error = 'Close the game or finish shader preparation first.'
    else retryAfter = Date.now()
    phase = 'idle'
    redraw()
    return
  }
  try {
    if (token !== revision || offline()) {
      phase = 'idle'
      redraw()
      return
    }
    const path = await invoke<string>('update_download', { tests: tests(), version: null, expected: manual ? null : info?.latest })
    if (token !== revision || offline()) {
      phase = 'idle'
      redraw()
      return
    }
    setupPath = path
    putBack = null
    phase = 'ready'
  } catch (e) {
    // a hash mismatch lands here: the archive was deleted and is never run
    if (token === revision) {
      error = plainError(e)
      if (!manual && error === 'Background update paused') {
        error = ''
        retryAfter = Date.now()
      } else if (!manual) retryCheck()
    }
    phase = 'idle'
  }
  redraw()
}

async function installNow(): Promise<void> {
  if (phase !== 'ready' || !setupPath || layerBusy) return
  const token = revision
  phase = 'installing'
  redraw()
  const busy = await gameBusy()
  // A game, shader pass or editor can start during the download. Leave
  // the verified archive in its cache. On the next idle poll recheck the
  // selected channel and version instead of running a stale offer.
  if (autoUpdating && token === revision && (busy || reviewInProgress())) {
    setupPath = ''
    phase = 'idle'
    quietOffer = true
    retryAfter = Date.now()
    redraw()
    return
  }
  if (autoUpdating && (token !== revision || !autoLauncherOn() || offline() || !restartNow())) {
    phase = 'idle'
    setupPath = ''
    redraw()
    return
  }
  if (busy) {
    error = 'Close the game or finish shader preparation first.'
    phase = 'ready'
    redraw()
    return
  }
  if (putBack) writeStore(UPDATE_PIN_KEY, putBack)
  else writeStore(UPDATE_PIN_KEY, '')
  armedOnClose = false
  quietOffer = false
  try {
    await invoke('update_install', { path: setupPath })
  } catch (e) {
    const text = plainError(e)
    error = cancelledInstall(text) ? UPDATE_CANCELLED : text
    phase = 'ready'
    redraw()
  }
}

/* ---- game layer updates ---- */

let promptsDeferred = false

function reviewInProgress(): boolean {
  return promptsDeferred || !!document.querySelector('dialog[open]')
}

/** Let the welcome or setup finish before asking to rebuild pipelines. */
export function deferLayerPrompts(active: boolean): void {
  promptsDeferred = active
  if (!active && !layerPrompt) void gameBusy().then(busy => { if (!busy) maybeAutoLayer() })
}

function maybeAutoLayer(): void {
  if (promptsDeferred) return
  if (!started || !autoLayerOn() || !checkAttempted) return
  if (reviewInProgress()) { retryAfter = Date.now(); return }
  if (layerBusy || phase !== 'idle' || layerPrompt || autoUpdating) return
  if (isPinnedToCurrent()) return
  const offer = currentLayerOffer()
  if (!offer) return
  const key = offerKey(offer)
  if (layerSkippedBuild === null) layerSkippedBuild = loadSkippedLayer()
  if (layerSkippedBuild === key || layerPromptShownFor === key || autoLayerAttemptedFor === key) return
  if (offer.rebuild) {
    layerPromptShownFor = key
    layerPrompt = offer
    redraw()
    return
  }
  autoLayerAttemptedFor = key
  void installLayerOffer(offer, false, false)
}

function requestLayerUpdate(): void {
  if (layerBusy) return
  const offer = currentLayerOffer()
  if (!offer) return
  if (offer.source === 'release' && offline()) {
    layerError = 'Stay offline is on. Turn it off first'
    redraw()
    return
  }
  layerError = ''
  layerNote = ''
  if (offer.rebuild) {
    layerPromptShownFor = offerKey(offer)
    layerPrompt = offer
    redraw()
    return
  }
  void installLayerOffer(offer, false, false)
}

/** main.ts: Repair hit the rebuild gate; ask the same Yes / No question as Update layer */
export function promptLayerUpdate(): void {
  const offer = currentLayerOffer()
  if (!offer) return
  layerPrompt = { ...offer, rebuild: true }
  layerPromptShownFor = offerKey(offer)
  redraw()
}

/** main.ts: the game must not start while a layer install is writing play\bin */
export function layerBusyNow(): boolean {
  return layerBusy
}

function dismissLayerPrompt(): void {
  if (!layerPrompt) return
  const key = offerKey(layerPrompt)
  layerSkippedBuild = key
  saveSkippedLayer(key)
  layerPrompt = null
  layerNote = 'Layer update skipped until a newer layer is out.'
  redraw()
}

async function installLayerOffer(offer: LayerOffer, allowRebuild: boolean, rebuildAfter: boolean): Promise<void> {
  if (layerBusy) return
  if (offer.source === 'release' && offline()) {
    layerError = 'Stay offline is on. Turn it off first'
    redraw()
    return
  }
  layerBusy = true
  layerError = ''
  layerNote = ''
  layerProg = [0, 0]
  redraw()
  if (await gameBusy()) {
    layerBusy = false
    layerError = 'Close the game first: Causeway never updates while it runs'
    redraw()
    return
  }
  try {
    if (offer.source === 'bundled') {
      const line = await invoke<string>('payload_repair', { allowRebuild })
      layerNote = line || 'Game layer updated.'
      bundledPending = null
    } else {
      const res = await invoke<{ build: string; line: string; status: string }>('layer_update', { tests: tests(), allowRebuild })
      layerNote = res.line || 'Game layer updated.'
      if (info) info = { ...info, layer: info.layer ? { ...info.layer, available: false, note: 'The game layer is up to date' } : info.layer }
    }
    layerBusy = false
    layerPrompt = null
    layerPromptShownFor = offerKey(offer)
    autoLayerAttemptedFor = offerKey(offer)
    redraw()
    onInfo?.()
    onLayerInstalledCb?.(rebuildAfter)
  } catch (e) {
    layerBusy = false
    layerError = plainError(e)
    redraw()
    if (!allowRebuild && /pipelines have to be rebuilt/i.test(layerError)) {
      layerPromptShownFor = offerKey(offer)
      layerPrompt = offer
      redraw()
    }
  }
}

function onClick(event: MouseEvent): void {
  const el = (event.target as HTMLElement | null)?.closest<HTMLElement>('[data-cw-update]')
  if (!el) return
  const what = el.dataset.cwUpdate
  if (what === 'offline') {
    writeStore(STAY_OFFLINE_KEY, (el as HTMLInputElement).checked ? '1' : '0')
    cancelAutomatic()
    retryAfter = offline() ? 0 : Date.now()
    error = ''
    redraw()
    window.dispatchEvent(new CustomEvent('causeway-offline'))
    return
  }
  if (what === 'console') {
    writeStore(CONSOLE_KEY, (el as HTMLInputElement).checked ? '1' : '0')
    syncShowConsole()
    redraw()
    return
  }
  if (what === 'tests') {
    writeStore(UPDATE_TESTS_KEY, (el as HTMLInputElement).checked ? '1' : '0')
    // the next check asks the other channel
    cancelAutomatic()
    if (phase === 'ready' && !putBack) {
      phase = 'idle'
      setupPath = ''
    }
    retryAfter = Date.now()
    info = null
    layerPrompt = null
    redraw()
    return
  }
  if (what === 'auto') {
    writeStore(UPDATE_AUTO_KEY, (el as HTMLInputElement).checked ? '1' : '0')
    syncPrefs()
    redraw()
    return
  }
  if (what === 'autoInstall') {
    writeStore(AUTO_LAUNCHER_KEY, (el as HTMLInputElement).checked ? '1' : '0')
    cancelAutomatic()
    syncPrefs()
    redraw()
    if (autoLauncherOn()) retryAfter = Date.now()
    return
  }
  if (what === 'restart') {
    writeStore(RESTART_NOW, (el as HTMLInputElement).checked ? '1' : '0')
    cancelAutomatic()
    retryAfter = Date.now()
    redraw()
    return
  }
  if (what === 'autoLayer') {
    writeStore(AUTO_LAYER_KEY, (el as HTMLInputElement).checked ? '1' : '0')
    syncPrefs()
    redraw()
    if (autoLayerOn()) maybeAutoLayer()
    return
  }
  event.preventDefault()
  if (what === 'check') void check(true)
  else if (what === 'download') {
    autoQueued = false
    void download(true)
  }
  else if (what === 'install' && !autoUpdating) void installNow()
  else if (what === 'layer-update') requestLayerUpdate()
  else if (what === 'layer-yes') {
    const offer = layerPrompt
    if (!offer) return
    layerPrompt = null
    layerPromptShownFor = offerKey(offer)
    redraw()
    void installLayerOffer(offer, true, true)
  }
  else if (what === 'layer-no') dismissLayerPrompt()
  else if (what === 'previous') {
    if (!armedPrev) {
      armedPrev = true
      redraw()
      window.clearTimeout(armTimer)
      armTimer = window.setTimeout(() => {
        armedPrev = false
        redraw()
      }, 3500)
      return
    }
    armedPrev = false
    window.clearTimeout(armTimer)
    void downloadPrevious()
  }
  else if (what === 'later') {
    dismissed = true
    redraw()
  }
}

let started = false

/** once, from main(): the clicks, the download progress and the every-launch check */
export function initUpdate(): void {
  if (started) return
  started = true
  syncShowConsole()
  syncPrefs()
  document.addEventListener('click', onClick)
  void listen<{ id?: string; done: number; total: number }>('update-progress', e => {
    if (e.payload.id === 'layer') {
      layerProg = [e.payload.done, e.payload.total]
      if (layerBusy) redraw()
      return
    }
    prog = [e.payload.done, e.payload.total]
    if (!quietOffer || document.getElementById('cw-update-row')) redraw()
  }).catch(() => {})
  document.addEventListener('keydown', e => {
    if (!layerPrompt) return
    if (e.key === 'Escape') {
      e.preventDefault()
      dismissLayerPrompt()
      return
    }
    if (e.key === 'Tab') {
      const host = document.getElementById('cw-layer-dialog-host')
      const buttons = Array.from(host?.querySelectorAll<HTMLElement>('.cw-layer-dialog [data-cw-update]') ?? [])
      if (!buttons.length) return
      const at = buttons.indexOf(document.activeElement as HTMLElement)
      const next = e.shiftKey ? (at <= 0 ? buttons.length - 1 : at - 1) : at < 0 || at >= buttons.length - 1 ? 0 : at + 1
      e.preventDefault()
      buttons[next]?.focus()
    }
  })
  redraw()
  void loadHistory()
  const anyAuto = autoLauncherOn() || autoLayerOn()
  if (offline() || !anyAuto) {
    checkAttempted = true
    window.setTimeout(() => maybeAutoLayer(), 150)
  }
  if (anyAuto) {
    window.setTimeout(() => {
      if (!offline()) void check(false)
      else {
        checkAttempted = true
        maybeAutoLayer()
      }
    }, 1500)
  } else if (shouldAutoCheck(readStore(UPDATE_AUTO_KEY), readStore(UPDATE_LAST_KEY), Date.now(), readStore(STAY_OFFLINE_KEY))) {
    window.setTimeout(() => void check(false), 4000)
  }
}
