// Press to bind: the key text fields of the switches page (LARP_WALK_KEY, LARP_FIRST_PERSON_KEY)
// get a "press a key" button that records the next key or mouse button.
// The idea, and the small trick of swallowing the mouse events that follow a recorded button press,
// come from Kira-Launcher's ui/keys.js (realBritakee/Kira-Launcher, GPL-3.0). Rewritten for causeway:
// it writes the names the daily script's own comments use (l, mouse4, F8), not key codes.
// Pure functions only, so `tests/keybind.test.ts` can run them without a window.

/** a text switch whose value is one key: its name ends in _KEY */
export function isKeySwitch(name: string, kind: string): boolean {
  return kind === 'text' && /^LARP_\w+_KEY$/.test(name)
}

/** keys that only wait for the real key (shift, ctrl, alt, the windows key) */
export const MODIFIER_KEYS = ['Shift', 'Control', 'Alt', 'AltGraph', 'Meta', 'OS']

/** the value for a pressed key, in the script's words: `l`, `7`, `F8`. null: a key with no name here */
export function keyValue(e: { key: string; code: string }): string | null {
  const f = /^F([1-9]|1\d|2[0-4])$/.exec(e.key)
  if (f) return `F${f[1]}`
  // letters by their place on the keyboard when the layout gives no plain letter (a cyrillic layout)
  if (/^[a-z]$/i.test(e.key)) return e.key.toLowerCase()
  const letter = /^Key([A-Z])$/.exec(e.code)
  if (letter) return letter[1].toLowerCase()
  const digit = /^Digit(\d)$/.exec(e.code)
  if (digit) return digit[1]
  return null
}

/** the value for a mouse button. left and right click are left for the page: they cancel */
export function mouseValue(button: number): string | null {
  // MouseEvent.button: 1 middle, 3 back, 4 forward
  return ({ 1: 'mouse3', 3: 'mouse4', 4: 'mouse5' } as Record<number, string>)[button] ?? null
}

/** input types a pad press may act on: a toggle or a button, never a field that takes typing */
const PRESS_INPUTS = ['checkbox', 'radio', 'button', 'submit', 'reset', 'range', 'color', 'file', 'image']

/** a focused element that takes typing or a choice: a text field, a select, a textarea or editable text */
export function isTypingTarget(e: { tagName?: string; type?: string; isContentEditable?: boolean } | null | undefined): boolean {
  if (!e) return false
  if (e.isContentEditable) return true
  const tag = (e.tagName ?? '').toUpperCase()
  if (tag === 'SELECT' || tag === 'TEXTAREA') return true
  return tag === 'INPUT' && !PRESS_INPUTS.includes((e.type ?? 'text').toLowerCase())
}

/** pad buttons that do nothing while a field has focus: A (press), Y (play), LB and RB (page) */
export function padIgnoredWhileTyping(button: number): boolean {
  return button === 0 || button === 3 || button === 4 || button === 5
}
