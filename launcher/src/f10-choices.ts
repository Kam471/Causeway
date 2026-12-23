import { frameBudget, type ScreenMode } from './display-modes.ts'

/** Names and allowed tokens come from the layer's Picture table. */
export type MenuChoice = {
  key: string
  label: string
  variable: string | null
  defaultVal?: string | null
  choices: string[]
  selected: string | null
  repeated: boolean
}

export type MenuGroup = 'Display' | 'Picture' | 'Controls'
export type MenuFilter = 'All' | MenuGroup | 'Overrides' | 'Changes'
export type MenuPick = { key: string, value: string }
export type MenuDraft = ReadonlyMap<string, string>

const display = new Set([
  'resolution', 'frame_rate', 'frame_generation', 'frame_generator',
  'fullscreen', 'mfg_unlocker', 'reflex', 'ultrawide_hud', 'sync_interval',
])

const controls = new Set([
  'keyboard_prompts', 'ds_lightbar', 'ds_haptics', 'haptics_gain',
  'ds_trigger_rumble', 'pad_rumble', 'mouse_speed', 'mouse_aim_speed',
  'vehicle_camera', 'first_person', 'first_person_fov', 'exit_game', 'pad_hides_cursor',
])

export function category(key: string): MenuGroup {
  return display.has(key) ? 'Display' : controls.has(key) ? 'Controls' : 'Picture'
}

export function changed(row: MenuChoice, draft: MenuDraft): boolean {
  return draft.has(row.key) && draft.get(row.key) !== row.selected
}

export function pick(row: MenuChoice, draft: Map<string, string>, token: string): void {
  if (token === row.selected || (!token && row.selected === null)) draft.delete(row.key)
  else if (token === 'default' || row.choices.includes(token)) draft.set(row.key, token)
}

export function edits(rows: MenuChoice[], draft: MenuDraft): MenuPick[] {
  return rows.flatMap(row => {
    const value = draft.get(row.key)
    return changed(row, draft) && value && (value === 'default' || row.choices.includes(value))
      ? [{ key: row.key, value }] : []
  })
}

const aliases: Record<string,string> = {
  frame_rate: 'base fps limit target render rendered',
  frame_generation: 'multiplier generated frames fps',
  frame_generator: 'dlss direct ngx streamline',
  upscaler: 'ray reconstruction sr rr',
  keyboard_prompts: 'button prompts',
  ds_haptics: 'dualsense controller vibration',
  ds_lightbar: 'dualsense color',
  ds_trigger_rumble: 'dualsense triggers vibration',
  pad_rumble: 'controller vibration',
  first_person_fov: 'fov camera',
}

export function visible(rows: MenuChoice[], draft: MenuDraft, filter: MenuFilter, query: string): MenuChoice[] {
  const terms = query.trim().toLowerCase().split(/\s+/)
  return rows.filter(row => {
    const matches = filter === 'All' || filter === category(row.key) ||
      (filter === 'Overrides' && row.selected !== 'default') ||
      (filter === 'Changes' && changed(row, draft))
    if (!matches) return false
    const text = [row.key, row.label, row.variable, ...row.choices, category(row.key), aliases[row.key]]
      .join(' ').toLowerCase().replaceAll('_', ' ')
    return terms.every(t => text.includes(t.replaceAll('_', ' ')))
  })
}

const names: Record<string, string> = {
  'dlss-rr': 'DLSS Ray Reconstruction', dlss: 'DLSS', fsr: 'FSR', mvfg: 'MVFG',
  streamline: 'Streamline', on: 'On', off: 'Off', auto: 'Auto', game: 'Game',
}

export function menuLabel(key: string, token: string | null): string {
  if (token == null) return 'Unrecognized value'
  if (token === 'default') return 'Game default'
  if (key === 'frame_rate') return token + ' FPS'
  if (key === 'frame_generator' && token === 'dlss') return 'DLSS · Direct NGX'
  if (key === 'haptics_gain') return token + ' dB'
  if (key === 'first_person_fov' && /^\d+$/.test(token)) return token + '°'
  if (key === 'resolution') return token.replace('x', ' × ')
  if (/^[234]x$/.test(token)) return token.replace('x', '×')
  return Object.hasOwn(names, token) ? names[token] : token.charAt(0).toUpperCase() + token.slice(1)
}

export function isBoolChoice(row: MenuChoice): boolean {
  return row.choices.length === 2
    && row.choices.includes('off')
    && row.choices.includes('on')
}

export type ResolvedDefault = {
  /** Normalized choice token ('on', 'off', etc.) if statically or launcher-known. */
  token: string | null
  /** Human-readable label (never bare "Default"). */
  label: string
  source: 'launcher' | 'layer' | 'game'
}

export function resolveDefault(row: MenuChoice, launcherValue: string): ResolvedDefault {
  const raw = launcherValue.trim()
  if (raw) {
    if (isBoolChoice(row)) {
      const lower = raw.toLowerCase()
      if (['1', 'on', 'true', 'yes'].includes(lower)) return { token: 'on', label: 'On (launcher)', source: 'launcher' }
      if (['0', 'off', 'false', 'no'].includes(lower)) return { token: 'off', label: 'Off (launcher)', source: 'launcher' }
    }
    const matched = row.choices.find(c => c.toLowerCase() === raw.toLowerCase())
    const text = matched ? menuLabel(row.key, matched) : raw
    return { token: matched ?? null, label: `${text} (launcher)`, source: 'launcher' }
  }
  const layer = row.defaultVal?.trim()
  if (layer && layer.toLowerCase() !== 'default') {
    const matched = row.choices.find(c => c.toLowerCase() === layer.toLowerCase())
    const text = matched ? menuLabel(row.key, matched) : menuLabel(row.key, layer)
    return { token: matched ?? null, label: `${text} (default)`, source: 'layer' }
  }
  return { token: null, label: 'Game default', source: 'game' }
}

// Keep the content adjacent to each potentially expensive or ambiguous choice.
export function caution(key: string, token: string | null): string {
  if (token === 'default') return ''
  if (token === null) return 'This file value is outside the menu. Leave it unchanged or choose a supported value.'
  if (key === 'upscaler_mode' && token === 'native') return 'Native resolution uses more video memory.'
  if (key === 'graphics' && token === 'ultra') return 'Ultra can override individual quality choices and reduce frame rate.'
  if (key === 'frame_rate') return 'Sets the target for rendered frames, before frame generation.'
  if (key === 'frame_generator') return 'A provider needs its files and compatible hardware.'
  if (key === 'ds_haptics' && token === 'on') return 'Audio haptics need a compatible controller and connection.'
  if (key === 'keyboard_prompts') return 'Changing prompts leaves your bindings alone.'
  return ''
}

export type Output = { cap: string, multiplier: string, upscaler: string, generator: string, screen: ScreenMode | null }

/** Show the budget for the two settings together, including a pending reset.
 *  An unknown F10 token has no reliable fallback. */
export type Timing = { budget: string, warning: string }

export function ratePreview(rows: MenuChoice[], draft: MenuDraft, base: Output): Timing {
  const current = (name: string, backup: string) => {
    const row = rows.find(r => r.key === name)
    const value = draft.get(name) ?? row?.selected
    return !row || value === 'default' ? backup : value ?? ''
  }
  const cap = current('frame_rate', base.cap)
  const multiplier = current('frame_generation', base.multiplier).replace(/x$/, '')
  const upscaler = current('upscaler', base.upscaler)
  const generator = current('frame_generator', base.generator)
  if (['2','3','4'].includes(multiplier) && ['off','0'].includes(upscaler)) {
    return { budget: '', warning: 'The upscaler is off. Frame generation may stay at 1×.' }
  }
  if (['3','4'].includes(multiplier) && (generator === 'fsr' || upscaler === 'fsr')) {
    return { budget: '', warning: 'FSR supports up to 2× here. Choose 2× or select a compatible DLSS setup.' }
  }
  return {
    budget: ['30','40','60'].includes(cap) ? frameBudget(cap, multiplier, base.screen) : '',
    warning: '',
  }
}
