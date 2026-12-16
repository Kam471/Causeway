// Share setup code: the switch overrides of this launcher as one short line (`cw1.` + base64url JSON),
// and the strict reading of such a line from somebody else. No paths, no friend data: a switch is
// carried only when the table (features.ts META) knows it and its control is an on/off, a number,
// a pick or a short plain text. Path switches, shader sets (their values are script paths), the
// co-op invite and the fix list folder are never carried. Pure functions, no window, no tauri.

import { boolOn, boolOp, choiceIndex, choicesOf, featureOf, META, numberOp, stateText, textOp, unq } from './features.ts'
import type { Op } from './features.ts'
import type { SwitchView } from './types.ts'

export const SETUP_PREFIX = 'cw1.'
const MAX_CODE = 6000
const MAX_ENTRIES = 400
const MAX_TEXT = 120
/** switches that are text or a pick but still personal or a path in disguise */
const NEVER = new Set(['LARP_COOP', 'LARP_COOP_NAME', 'LARP_BY_HASH_DIR', 'LARP_MONITOR', 'LARP_OWNED'])

/** Both sharing formats leave personal and machine-specific switches on this PC. */
export function shareableSwitch(name: string): boolean {
  if (!Object.hasOwn(META, name) || NEVER.has(name)) return false
  const kind = META[name][3].kind
  return kind !== 'path' && kind !== 'variants' && kind !== 'raw'
}
/** letters, digits, space and a few joiners: a resolution, a key, a list of ids. never a quote, a $, a slash */
const TEXT_RX = /^[A-Za-z0-9 _.,:+@#()-]+$/

/** a carried value: a feature on or off, a number or text, or null = the line is not set */
export type SetupValue = boolean | string | null
export type SetupEntries = Record<string, SetupValue>

export interface SetupChange {
  name: string
  label: string
  from: string
  to: string
  op: Op
}

export type SetupRead =
  | { ok: true; changes: SetupChange[]; same: number; missing: string[] }
  | { ok: false; error: string }

/** the op a carried value stands for, or a short reason it is refused */
export function entryOp(name: string, value: unknown): { op: Op } | { error: string } {
  if (!Object.hasOwn(META, name) || !/^LARP_[A-Z0-9_]+$/.test(name)) return { error: `Unknown switch ${name.slice(0, 40).toLowerCase()}` }
  const c = META[name][3]
  const label = META[name][0]
  if (!shareableSwitch(name)) return { error: `${label} is not shared` }
  const bad = { error: `${label}: that value does not fit` }
  switch (c.kind) {
    case 'bool':
      return typeof value === 'boolean' ? { op: boolOp(name, c, value) } : bad
    case 'number': {
      if (value === null) return c.unset !== undefined ? { op: { name, on: false } } : bad
      if (typeof value !== 'string' || value.length > 12) return bad
      const op = numberOp(name, c, value)
      return op ? { op } : bad
    }
    case 'enum': {
      if (value === null) return c.choices.some(ch => !ch.on) ? { op: { name, on: false } } : bad
      if (typeof value !== 'string') return bad
      const ch = c.choices.find(x => x.on && x.raw === undefined && x.val === value)
      return ch ? { op: { name, on: true, val: `"${value}"` } } : bad
    }
    case 'text': {
      if (value === null) return c.unset !== undefined ? { op: { name, on: false } } : bad
      if (typeof value !== 'string' || value.length > MAX_TEXT || value !== value.trim() || !TEXT_RX.test(value)) return bad
      const op = textOp(name, c, value)
      return op ? { op } : bad
    }
    default: return bad
  }
}

/** what one overridden switch carries, or undefined when it is not shareable */
function carried(s: SwitchView): SetupValue | undefined {
  if (!shareableSwitch(s.name)) return undefined
  const f = featureOf(s)
  const c = f.control
  let value: SetupValue
  if (c.kind === 'bool') value = boolOn(c, s.eff)
  else if (c.kind === 'number' || c.kind === 'text') value = s.eff.on ? unq(s.eff.val) : null
  else if (c.kind === 'enum') {
    const all = choicesOf(s, c)
    const ch = all[choiceIndex(all, s.eff)]
    if (!ch) return undefined
    value = ch.on ? (ch.raw === undefined ? (ch.val ?? null) : null) : null
    if (ch.on && ch.raw !== undefined) return undefined
  } else return undefined
  // only what a reader would accept
  return 'error' in entryOp(s.name, value) ? undefined : value
}

/** the overrides of this launcher that can be shared */
export function setupEntries(switches: SwitchView[]): { entries: SetupEntries; left: number } {
  const entries: SetupEntries = {}
  let left = 0
  for (const s of switches) {
    if (!s.overridden) continue
    const v = carried(s)
    if (v === undefined) left++
    else entries[s.name] = v
  }
  return { entries, left }
}

function toB64Url(text: string): string {
  const bytes = new TextEncoder().encode(text)
  let bin = ''
  for (const b of bytes) bin += String.fromCharCode(b)
  return btoa(bin).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '')
}

export function encodeSetup(entries: SetupEntries): string {
  return SETUP_PREFIX + toB64Url(JSON.stringify({ v: 1, s: entries }))
}

/** the entries of a code, or why it is not one. checks the shape only; entryOp checks each value */
export function parseSetup(code: string): { entries: SetupEntries } | { error: string } {
  const t = code.trim()
  if (!t.startsWith(SETUP_PREFIX)) return { error: 'That is not a setup code. It starts with cw1.' }
  if (t.length > MAX_CODE) return { error: 'That code is too long' }
  const body = t.slice(SETUP_PREFIX.length)
  if (!body || !/^[A-Za-z0-9_-]+$/.test(body)) return { error: 'The code has stray characters' }
  let json: unknown
  try {
    const bin = atob(body.replace(/-/g, '+').replace(/_/g, '/') + '='.repeat((4 - (body.length % 4)) % 4))
    const bytes = Uint8Array.from(bin, ch => ch.charCodeAt(0))
    json = JSON.parse(new TextDecoder('utf-8', { fatal: true }).decode(bytes))
  } catch {
    return { error: 'The code is damaged' }
  }
  if (!json || typeof json !== 'object' || Array.isArray(json)) return { error: 'The code is damaged' }
  const o = json as { v?: unknown; s?: unknown }
  if (o.v !== 1) return { error: 'This code is from a newer Causeway. Update first' }
  if (!o.s || typeof o.s !== 'object' || Array.isArray(o.s)) return { error: 'The code is damaged' }
  const keys = Object.keys(o.s)
  if (keys.length > MAX_ENTRIES) return { error: 'The code has too many switches' }
  return { entries: o.s as SetupEntries }
}

/** a code against this launcher's switches: what it would change. any bad entry refuses the whole code */
export function readSetup(code: string, switches: SwitchView[]): SetupRead {
  const parsed = parseSetup(code)
  if ('error' in parsed) return { ok: false, error: parsed.error }
  const changes: SetupChange[] = []
  const missing: string[] = []
  let same = 0
  for (const [name, value] of Object.entries(parsed.entries)) {
    const r = entryOp(name, value)
    if ('error' in r) return { ok: false, error: r.error }
    const s = switches.find(x => x.name === name)
    if (!s) {
      missing.push(META[name][0])
      continue
    }
    const f = featureOf(s)
    const from = stateText(s, f, s.eff)
    const to = stateText(s, f, { on: r.op.on, val: r.op.val ?? '' })
    if (from === to) same++
    else changes.push({ name, label: f.label, from, to, op: r.op })
  }
  return { ok: true, changes, same, missing }
}
