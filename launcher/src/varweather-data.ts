// Words and rules of the home's "Variable weather" row (VarIable Weather Everywhere by Adstar123,
// GPL-3.0-or-later): no window, no tauri, so `tests/varweather.test.ts` can read them.
// src/varweather.ts draws the row; the backend is src-tauri/src/varweather.rs.

/** varweather.rs Mode: on (solo, loads), off, coop (never loads), missing (chosen, not installed) */
export type WeatherMode = 'on' | 'off' | 'coop' | 'missing'

/** varweather.rs Settings: three keys of VarIableWeather.ini */
export interface WeatherSettings {
  fairShare: number
  variance: string
  hurricanes: boolean
}

/** varweather.rs View */
export interface WeatherView {
  mode: WeatherMode
  chosen: boolean
  installed: boolean
  settings: WeatherSettings | null
}

/** the add-on's id in deps.rs */
export const WEATHER_ADDON = 'variable-weather'
/** the release zip's size, for the install offer */
export const WEATHER_ZIP_SIZE = 181911

export const WEATHER_LABEL = 'Variable weather'
export const WEATHER_HINT = "More varied weather and storms. Solo only: co-op uses the server's weather."
export const WEATHER_COOP_HINT = "Off in co-op: the server sets everyone's weather"
export const WEATHER_MISSING_HINT = 'The weather add-on is not installed. Turn this on to install it.'
export const WEATHER_OFFER = 'The weather add-on is not installed yet. Install it now?'
export const WEATHER_SETTINGS_NOTE = 'Saved in VarIableWeather.ini. Used from the next start.'

export const VARIANCES: [string, string][] = [
  ['low', 'Low'],
  ['medium', 'Medium'],
  ['high', 'High'],
  ['extreme', 'Extreme'],
]

export interface WeatherRow {
  checked: boolean
  disabled: boolean
  hint: string
  dim: boolean
  /** the settings fold is offered */
  settings: boolean
}

/** the row as it shows: co-op (the launcher's switches right now) wins over everything */
export function weatherRow(view: WeatherView | null, coop: boolean, locked: boolean): WeatherRow {
  if (coop) return { checked: false, disabled: true, hint: WEATHER_COOP_HINT, dim: true, settings: false }
  if (!view) return { checked: false, disabled: true, hint: WEATHER_HINT, dim: false, settings: false }
  const on = view.chosen && view.installed
  return {
    checked: on,
    disabled: locked,
    hint: view.chosen && !view.installed ? WEATHER_MISSING_HINT : WEATHER_HINT,
    dim: false,
    settings: view.installed && !!view.settings,
  }
}

/** turning it on: install first when the add-on is not there */
export function onNeedsInstall(view: WeatherView | null): boolean {
  return !view?.installed
}

/** the fair weather share after a step of the minus or plus button: 0 to 100 in tens */
export function stepShare(current: number, delta: number): number {
  const base = Number.isFinite(current) ? Math.round(current / 10) * 10 : 40
  return Math.max(0, Math.min(100, base + delta))
}

/** multiplayer or co-op by the launcher's switches, as varweather.rs reads them */
export function multiplayerOn(nativeMods: { on: boolean; val: string } | null, coop: { on: boolean; val: string } | null): boolean {
  const v = (s: { on: boolean; val: string } | null) => (s && s.on ? s.val.trim().replace(/^["']+|["']+$/g, '').trim().toLowerCase() : null)
  const mods = v(nativeMods)
  const c = v(coop)
  return (mods !== null && mods === '1') || (c !== null && c !== '' && c !== '0' && c !== 'off')
}
