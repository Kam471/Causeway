import type { Op } from './features'

export const promptModes = {
  live: ['Live', 'Follow the last input. Switch between keys, PlayStation and Xbox while you play.'],
  auto: ['At startup', 'Pick the controller symbols once when the game opens.'],
  keyboard: ['Keyboard', 'Show the keys from your keyboard bindings.'],
  playstation: ['PlayStation', 'Keep PlayStation symbols, even when you use the keyboard.'],
  xbox: ['Xbox', 'Keep Xbox buttons, even when you use the keyboard.'],
} as const
export type PromptMode = keyof typeof promptModes

// Auto is also what the layer does when the script omits LARP_PROMPTS.
export function promptMode(value: string, caps: boolean, padMeansXbox: boolean): PromptMode {
  switch (value.replace(/["']/g, '').trim().toLowerCase()) {
    case 'live': case 'follow': return 'live'
    case 'playstation': case 'ps': case 'dualsense': return 'playstation'
    case 'pad': return padMeansXbox ? (caps ? 'keyboard' : 'xbox') : 'auto'
    case 'xbox': return caps ? 'keyboard' : 'xbox'
    default: return 'auto'
  }
}

// Keyboard uses the existing key-cap overlay with native PS selection
// disabled, even if a DualSense is present at startup. Save as one edit.
export function promptChanges(mode: string, hasCaps: boolean): Op[] {
  if (!Object.hasOwn(promptModes, mode) || (mode === 'keyboard' && !hasCaps)) return []
  const next = mode === 'keyboard' ? 'xbox' : mode
  const ops: Op[] = [{ name: 'LARP_PROMPTS', on: true, val: `"${next}"` }]
  if (hasCaps) ops.push(mode === 'keyboard'
    ? { name: 'LARP_KEY_PROMPTS', on: true, val: '"1"' }
    : { name: 'LARP_KEY_PROMPTS', on: false })
  return ops
}

export type InputMode = 'auto' | 'kbm' | 'pad'

export function inputMode(keyboard: boolean, policy: string): InputMode {
  switch (policy.trim().toLowerCase()) {
    case 'pad': case 'controller': case 'gamepad': return 'pad'
    case 'mnk': case 'kbm': case 'kb': case 'mouse': case 'keyboard': return 'kbm'
    default: return keyboard ? 'kbm' : 'auto'
  }
}

export function inputChanges(mode: string, hasPolicy: boolean): Op[] {
  if (mode !== 'auto' && mode !== 'pad' && mode !== 'kbm') return []
  const rows: Op[] = [mode === 'kbm'
    ? { name: 'LARP_KEYBOARD', on: true, val: '"1"' }
    : { name: 'LARP_KEYBOARD', on: false }]
  if (hasPolicy) rows.push(mode === 'auto'
    ? { name: 'LARP_CONTROLS', on: false }
    : { name: 'LARP_CONTROLS', on: true, val: mode === 'pad' ? '"pad"' : '"mnk"' })
  return rows
}

// Mirror the native key selection. A separate add-on may also use
// these keys, so the help text never claims it can remap that add-on.
export function settingsKey(choice: string, firstPerson: string, photo: string): 'F6' | 'F10' | null {
  const option = choice.trim().toLowerCase()
  if (option === 'legacy') return 'F10'
  const assigned = [firstPerson, photo].map(v => /^f\+?0*(6|10)$/i.exec(v.trim())?.[1])
  if (option === 'f6' && !assigned.includes('6')) return 'F6'
  return assigned.includes('10') ? null : 'F10'
}

export interface KeyGuide {
  menuKey?: 'F6' | 'F10' | null
  mode: InputMode
  builtin: boolean
  menu: boolean
  live: boolean
  quickHide: boolean
  meterPad?: boolean
  padMenu?: boolean
  reset?: boolean
  driving: boolean
  flying: boolean
  drag: boolean
  triggerKeys?: boolean
  dpadKeys?: boolean
  shoulder?: boolean
  throttle?: string
  walk: string
}

export function guideRows(g: KeyGuide): [string, string][] {
  const rows: [string, string][] = [['F9', 'Cycle performance views']]
  if (g.quickHide) rows.push(['Shift + F9', 'Hide or restore the last view'], ['Ctrl + F9', 'Restart the graph and lows'])
  if (g.meterPad) rows.push(['L3 + R3', 'Hold for 1 second to cycle the meter'])
  if (g.menu && g.menuKey !== null) rows.push([g.menuKey ?? 'F10', g.live ? 'Settings, including mouse and aim speed' : 'Open quick settings'])
  if (g.menu && g.padMenu) rows.push(['View + Menu', 'Open settings from one controller'])
  if (g.menu && g.reset) rows.push(['Backspace', 'Reset or undo one setting. X or Square on a pad'])
  if (g.mode === 'pad') return rows
  if (g.builtin) rows.push(['F2', 'Release or recapture the pointer'])
  else rows.push(['Left click', 'Capture the mouse with the pad at rest'])
  rows.push(
    ['W A S D', 'Move'], ['Shift', 'Sprint'], ['Space', 'Jump'], ['F', 'Enter or leave a vehicle'],
    ['E', 'Interact'], ['Tab', 'Weapon wheel'], ['Q', 'Take cover'], ['R', 'Reload or go back'],
    ['V', 'Change camera'], ['1 2 3 4', 'D-pad up, down, left and right'],
  )
  if (!g.builtin) return rows
  if (g.dpadKeys) rows.push(['Left Alt + WASD', 'Use the D-pad. Release direction keys before moving again.'])
  if (g.triggerKeys) rows.push(
    ['Z / X', 'Hold LT or RT at half pressure. Each remembers its last level this run.'],
    ['− / +', 'Adjust the last trigger held in 5% steps. Use the main keyboard.'],
  )
  if (g.shoulder) rows.push([g.triggerKeys ? 'B' : 'X', 'Swap camera shoulder'])
  if (g.walk && !/^(none|off)$/i.test(g.walk)) rows.push([g.walk, 'Hold to walk'])
  if (g.driving) rows.push(['W / S', g.throttle ? `Full gas in ${g.throttle} ms. S brakes immediately.` : 'Accelerate or brake'], ['Space', 'Handbrake'], ['G / Q / H', 'Horn, radio and lights'])
  if (g.flying) rows.push(['Num pad', 'Aircraft controls in the pilot seat'])
  if (g.drag) rows.push(['Mouse 4', 'Hold and drag the left stick in puzzles'], ['R / Mouse 5', 'Hold and drag the right stick'])
  return rows
}
