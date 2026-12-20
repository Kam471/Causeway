// The home's "Variable weather" row and its "Weather settings" fold, in "adjust before you play".
// Keeps its own state and its own clicks (data-cw-vw), so main.ts only places varWeatherHtml()
// and calls initVarWeather() once. Words and rules: src/varweather-data.ts.

import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'

import { formatSize, percent, plainError } from './addons-data'
import {
  VARIANCES,
  WEATHER_ADDON,
  WEATHER_LABEL,
  WEATHER_OFFER,
  WEATHER_SETTINGS_NOTE,
  WEATHER_ZIP_SIZE,
  onNeedsInstall,
  stepShare,
  weatherRow,
} from './varweather-data'
import type { WeatherView } from './varweather-data'

let view: WeatherView | null = null
let error = ''
/** the install offer shows (turning it on with the add-on missing) */
let offer = false
/** [done, total] while the add-on downloads */
let installing: [number, number] | null = null
let fold = false
let busy = false
/** what main.ts said at the last draw */
let coopNow = false
let lockedNow = false

function esc(value: unknown): string {
  return String(value ?? '').replace(/[&<>"']/g, ch => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[ch]!)
}

function item(label: string, hint: string, control: string, dim = false, warn = false): string {
  return `
    <div class="quick-item${dim ? ' is-dimmed' : ''}">
      <div class="quick-copy">
        <span class="quick-label">${esc(label)}</span>
        <small class="quick-hint${warn ? ' cw-warn' : ''}">${esc(hint)}</small>
      </div>
      <div class="quick-pair">${control}</div>
    </div>`
}

function box(what: string, checked: boolean, disabled: boolean, label: string): string {
  return `<label class="switch">
      <input type="checkbox" data-cw-vw="${what}" aria-label="${esc(label)}"${checked ? ' checked' : ''}${disabled ? ' disabled' : ''}>
      <span class="switch-track"></span>
    </label>`
}

function offerHtml(): string {
  if (installing) {
    const p = percent(installing[0], installing[1])
    return item('Weather add-on', p === null ? 'Downloading' : `Downloading, ${p}%`, '')
  }
  const off = busy || lockedNow ? ' disabled' : ''
  return item(
    'Weather add-on',
    `${WEATHER_OFFER} ${formatSize(WEATHER_ZIP_SIZE)}.`,
    `<button type="button" class="btn sm primary" data-cw-vw="install"${off}>Install and turn on</button>
     <button type="button" class="btn sm ghost" data-cw-vw="not-now"${off}>Not now</button>`,
  )
}

function settingsHtml(): string {
  const s = view?.settings
  if (!s) return ''
  const off = busy || lockedNow
  const dis = off ? ' disabled' : ''
  const share = `
    <button type="button" class="btn sm" data-cw-vw="share" data-step="-10" aria-label="Less fair weather"${dis || (s.fairShare <= 0 ? ' disabled' : '')}>-</button>
    <span class="cw-ro" aria-live="polite">${s.fairShare}%</span>
    <button type="button" class="btn sm" data-cw-vw="share" data-step="10" aria-label="More fair weather"${dis || (s.fairShare >= 100 ? ' disabled' : '')}>+</button>`
  const variance = `<div class="segmented" role="radiogroup" aria-label="Variance">${VARIANCES.map(
    ([v, l]) => `<button type="button" class="seg-btn" data-cw-vw="variance" data-val="${v}" aria-pressed="${s.variance === v}"${dis}>${l}</button>`,
  ).join('')}</div>`
  return [
    item('Fair weather', "Share of the time the game's own weather plays", share),
    item('Variance', 'How restless the stormy spells are', variance),
    item('Hurricanes', 'A rare hurricane in storm systems', box('hurricanes', s.hurricanes, off, 'Hurricanes')),
    `<small class="quick-hint">${esc(WEATHER_SETTINGS_NOTE)}</small>`,
  ].join('')
}

function inner(): string {
  const row = weatherRow(view, coopNow, lockedNow || busy || !!installing)
  const rows = [item(WEATHER_LABEL, row.hint, box('toggle', row.checked, row.disabled, WEATHER_LABEL), row.dim)]
  if (offer && !coopNow) rows.push(offerHtml())
  if (row.settings && !coopNow) {
    rows.push(`
      <button type="button" class="btn sm ghost cw-vw-fold" data-cw-vw="fold" aria-expanded="${fold}" aria-controls="cw-vw-settings">${fold ? 'Hide weather settings' : 'Weather settings'}</button>`)
    if (fold) rows.push(`<div class="quick-grid" id="cw-vw-settings">${settingsHtml()}</div>`)
  }
  if (error) rows.push(`<p class="cw-addon-err" role="alert">${esc(error)}</p>`)
  return rows.join('')
}

/** the row for the home's adjust drawer. `coop`: multiplayer or co-op by the switches now */
export function varWeatherHtml(opts: { coop: boolean; locked: boolean }): string {
  coopNow = opts.coop
  lockedNow = opts.locked
  return `<section class="quick-card cw-vw" id="cw-vw" aria-label="${WEATHER_LABEL}"><div class="quick-grid">${inner()}</div></section>`
}

/** draws the card again and gives focus back to the same control (the controller keeps its place) */
function redraw(): void {
  const host = document.getElementById('cw-vw')
  if (!host) return
  const active = document.activeElement as HTMLElement | null
  const key = active && host.contains(active) ? [active.dataset.cwVw, active.dataset.val ?? active.dataset.step ?? ''] : null
  host.innerHTML = `<div class="quick-grid">${inner()}</div>`
  if (!key) return
  const same =
    [...host.querySelectorAll<HTMLElement>('[data-cw-vw]')].find(e => e.dataset.cwVw === key[0] && (e.dataset.val ?? e.dataset.step ?? '') === key[1] && !(e as HTMLButtonElement).disabled) ??
    host.querySelector<HTMLElement>('[data-cw-vw]:not([disabled])')
  same?.focus()
}

/** reads the row again (after an add-on install or remove, or "go back to daily") */
export async function refreshVarWeather(): Promise<void> {
  try {
    view = await invoke<WeatherView>('weather_state')
    error = ''
  } catch (e) {
    error = plainError(e)
  }
  if (view?.installed) offer = false
  redraw()
}

async function run(task: () => Promise<void>): Promise<void> {
  if (busy) return
  busy = true
  error = ''
  redraw()
  try {
    await task()
  } catch (e) {
    error = plainError(e)
  } finally {
    busy = false
    redraw()
  }
}

async function setOn(on: boolean): Promise<void> {
  await run(async () => {
    view = await invoke<WeatherView>('weather_set', { on })
    window.dispatchEvent(new CustomEvent('cw-weather-chosen', { detail: on }))
  })
}

async function installThenOn(): Promise<void> {
  if (installing) return
  installing = [0, 0]
  error = ''
  redraw()
  try {
    await invoke<string>('addon_install', { id: WEATHER_ADDON })
    installing = null
    offer = false
    view = await invoke<WeatherView>('weather_set', { on: true })
    window.dispatchEvent(new CustomEvent('cw-weather-chosen', { detail: true }))
    fold = false
  } catch (e) {
    // what was there stays; the offer stays for another try
    error = plainError(e)
  } finally {
    installing = null
    window.dispatchEvent(new CustomEvent('cw-addons-changed', { detail: { from: 'weather' } }))
    redraw()
  }
}

async function setSetting(key: string, value: string): Promise<void> {
  await run(async () => {
    view = await invoke<WeatherView>('weather_setting', { key, value })
  })
}

function onClick(event: MouseEvent): void {
  const target = (event.target as HTMLElement | null)?.closest<HTMLElement>('[data-cw-vw]')
  if (!target || !target.closest('#cw-vw')) return
  const what = target.dataset.cwVw
  if (what === 'toggle' || what === 'hurricanes') {
    const input = target as HTMLInputElement
    if (coopNow || lockedNow) {
      event.preventDefault()
      return
    }
    if (what === 'hurricanes') {
      void setSetting('hurricanes', input.checked ? '1' : '0')
      return
    }
    if (input.checked && onNeedsInstall(view)) {
      // offered first; the switch stays off until the add-on is in
      event.preventDefault()
      offer = true
      redraw()
      return
    }
    void setOn(input.checked)
    return
  }
  event.preventDefault()
  if (what === 'install') void installThenOn()
  else if (what === 'not-now') {
    offer = false
    redraw()
  } else if (what === 'fold') {
    fold = !fold
    redraw()
  } else if (what === 'share' && view?.settings) {
    void setSetting('fair_share', String(stepShare(view.settings.fairShare, Number(target.dataset.step) || 0)))
  } else if (what === 'variance' && target.dataset.val) {
    void setSetting('variance', target.dataset.val)
  }
}

let started = false

/** once, from main(): the clicks, the install progress and the first read */
export function initVarWeather(): void {
  if (started) return
  started = true
  document.addEventListener('click', onClick)
  void listen<{ id: string; done: number; total: number }>('addon-progress', e => {
    if (e.payload.id !== WEATHER_ADDON || !installing) return
    installing = [e.payload.done, e.payload.total]
    redraw()
  }).catch(() => {})
  window.addEventListener('cw-addons-changed', e => {
    if ((e as CustomEvent).detail?.from !== 'weather') void refreshVarWeather()
  })
  void refreshVarWeather()
}
