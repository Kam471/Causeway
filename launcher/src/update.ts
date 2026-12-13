// The self-update: settings > about shows the version, a "check now" button and the automatic
// check switch; a small banner offers a new version. The backend (update.rs) downloads the setup
// with SHA256SUMS from the latest Kam471/Causeway release and uses it only when the hash matches.
// Never while the game runs. main.ts places updateRowHtml() in about and calls initUpdate().

import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'

import { UPDATE_AUTO_KEY, UPDATE_LAST_KEY, formatSize, percent, plainError, shouldAutoCheck } from './addons-data'
import type { UpdateInfo } from './addons-data'
import { STAY_OFFLINE_KEY, stayOffline } from './offline-data'

type Phase = 'idle' | 'checking' | 'downloading' | 'ready' | 'installing'

let info: UpdateInfo | null = null
let phase: Phase = 'idle'
let error = ''
let setupPath = ''
let prog: [number, number] = [0, 0]
let dismissed = false

function esc(value: unknown): string {
  return String(value ?? '').replace(/[&<>"']/g, ch => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[ch]!)
}

function offline(): boolean {
  try {
    return stayOffline(localStorage.getItem(STAY_OFFLINE_KEY))
  } catch {
    return false
  }
}

let onInfo: (() => void) | null = null

/** main.ts: called when a check brought the release (the home shows its first notes line) */
export function onUpdateInfo(fn: () => void): void {
  onInfo = fn
}

/** the first line of the latest release's notes, "" when the check has not run or the release has none */
export function releaseNotesLine(): string {
  return info?.notesLine ?? ''
}

function auto(): boolean {
  return localStorage.getItem(UPDATE_AUTO_KEY) !== '0'
}

async function gameRunning(): Promise<boolean> {
  try {
    return (await invoke<{ running: boolean }>('status')).running
  } catch {
    return false
  }
}

function actionHtml(): string {
  if (phase === 'checking') return '<span class="cw-ro">checking</span>'
  if (phase === 'downloading') {
    const p = percent(prog[0], prog[1])
    return `<div class="cw-addon-bar${p === null ? ' is-unknown' : ''}" role="progressbar"><span style="width:${p ?? 100}%"></span></div>`
  }
  if (phase === 'ready') return '<button type="button" class="btn sm primary" data-cw-update="install">restart to update</button>'
  if (phase === 'installing') return '<span class="cw-ro">updating</span>'
  if (info?.available) {
    const size = formatSize(info.setupSize)
    return `<button type="button" class="btn sm" data-cw-update="download">download ${esc(info.latest ?? '')}${size ? ` (${size})` : ''}</button>`
  }
  return '<button type="button" class="btn sm" data-cw-update="check">check now</button>'
}

function statusLine(): string {
  if (error) return `<p class="cw-addon-err">${esc(error)}</p>`
  if (phase === 'ready') return '<p class="cw-addon-ok">the update is downloaded and its hash matches.</p>'
  if (info?.available) return `<p class="cw-addon-ok">causeway ${esc(info.latest)} is out.</p>`
  if (info?.note) return `<p class="cw-ro">${esc(info.note)}</p>`
  return ''
}

function rowInner(): string {
  return `
    <div class="setting-row">
      <div class="setting-info">
        <div class="setting-label-row"><span class="setting-label">updates</span></div>
        <p class="setting-desc">causeway asks github once a day for a new version and never updates while the game runs. nothing about you is sent.</p>
        ${statusLine()}
      </div>
      <div class="setting-control-cell">${actionHtml()}</div>
    </div>
    <div class="setting-row">
      <div class="setting-info">
        <div class="setting-label-row"><span class="setting-label">stay offline</span></div>
        <p class="setting-desc">on: causeway sends nothing to the friends server and never checks for updates. everything else works.</p>
      </div>
      <div class="setting-control-cell">
        <label class="cw-update-toggle"><input type="checkbox" data-cw-update="offline"${offline() ? ' checked' : ''}> <span>${offline() ? 'on' : 'off'}</span></label>
      </div>
    </div>
    <div class="setting-row">
      <div class="setting-info">
        <div class="setting-label-row"><span class="setting-label">check by itself</span></div>
        <p class="setting-desc">off: causeway only checks when you press check now.</p>
      </div>
      <div class="setting-control-cell">
        <label class="cw-update-toggle"><input type="checkbox" data-cw-update="auto"${auto() ? ' checked' : ''}> <span>${auto() ? 'on' : 'off'}</span></label>
      </div>
    </div>`
}

/** a new causeway is out (for the status chip on the home) */
export function updateAvailable(): boolean {
  return !!info?.available
}

/** settings > about: the update rows */
export function updateRowHtml(): string {
  return `<div id="cw-update-row">${rowInner()}</div>`
}

function bannerHtml(): string {
  if (dismissed || error || !(info?.available || phase === 'ready' || phase === 'downloading' || phase === 'installing')) return ''
  return `
    <div class="cw-update-banner" role="status">
      <span>causeway ${esc(info?.latest ?? '')} is out</span>
      ${actionHtml()}
      <button type="button" class="btn sm ghost" data-cw-update="later">later</button>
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
  if (row) row.innerHTML = rowInner()
  let host = document.getElementById('cw-update-host')
  if (!host) {
    host = document.createElement('div')
    host.id = 'cw-update-host'
    document.body.appendChild(host)
  }
  host.innerHTML = bannerHtml() + bannerExtra
}

async function check(manual: boolean): Promise<void> {
  if (phase !== 'idle') return
  if (offline()) {
    if (manual) {
      error = 'stay offline is on. turn it off to check'
      redraw()
    }
    return
  }
  phase = 'checking'
  error = ''
  redraw()
  try {
    info = await invoke<UpdateInfo>('update_check')
    localStorage.setItem(UPDATE_LAST_KEY, String(Date.now()))
    if (manual) dismissed = false
  } catch (e) {
    error = plainError(e)
  } finally {
    phase = 'idle'
    redraw()
    onInfo?.()
  }
}

async function download(): Promise<void> {
  if (phase !== 'idle') return
  if (await gameRunning()) {
    error = 'close the game first: causeway never updates while it runs'
    redraw()
    return
  }
  phase = 'downloading'
  prog = [0, info?.setupSize ?? 0]
  error = ''
  redraw()
  try {
    setupPath = await invoke<string>('update_download')
    phase = 'ready'
  } catch (e) {
    // a hash mismatch lands here: the setup was deleted and is never run
    error = plainError(e)
    phase = 'idle'
  }
  redraw()
}

async function installNow(): Promise<void> {
  if (phase !== 'ready' || !setupPath) return
  if (await gameRunning()) {
    error = 'close the game first: causeway never updates while it runs'
    redraw()
    return
  }
  phase = 'installing'
  redraw()
  try {
    await invoke('update_install', { path: setupPath })
  } catch (e) {
    error = plainError(e)
    phase = 'ready'
    redraw()
  }
}

function onClick(event: MouseEvent): void {
  const el = (event.target as HTMLElement | null)?.closest<HTMLElement>('[data-cw-update]')
  if (!el) return
  const what = el.dataset.cwUpdate
  if (what === 'offline') {
    localStorage.setItem(STAY_OFFLINE_KEY, (el as HTMLInputElement).checked ? '1' : '0')
    error = ''
    redraw()
    window.dispatchEvent(new CustomEvent('causeway-offline'))
    return
  }
  if (what === 'auto') {
    localStorage.setItem(UPDATE_AUTO_KEY, (el as HTMLInputElement).checked ? '1' : '0')
    redraw()
    return
  }
  event.preventDefault()
  if (what === 'check') void check(true)
  else if (what === 'download') void download()
  else if (what === 'install') void installNow()
  else if (what === 'later') {
    dismissed = true
    redraw()
  }
}

let started = false

/** once, from main(): the clicks, the download progress and the daily check */
export function initUpdate(): void {
  if (started) return
  started = true
  document.addEventListener('click', onClick)
  void listen<{ done: number; total: number }>('update-progress', e => {
    prog = [e.payload.done, e.payload.total]
    redraw()
  }).catch(() => {})
  redraw()
  if (shouldAutoCheck(localStorage.getItem(UPDATE_AUTO_KEY), localStorage.getItem(UPDATE_LAST_KEY), Date.now(), localStorage.getItem(STAY_OFFLINE_KEY))) {
    window.setTimeout(() => void check(false), 4000)
  }
}
