/**
 * Shareable Causeway settings codes for the Support tab.
 *
 * A code is "CAUSEWAY1:" followed by base64url JSON:
 *   { v: 1, overrides: { LARP_NAME: { on: boolean, val: string } }, seriesS?: boolean, intro?: boolean }
 * It carries switch overrides only (never saves, settings.ini or cache). Raw JSON and simple
 * LARP_NAME="value" lines are also accepted when pasted, so a helper can hand over a short text.
 */

import { META } from './features.ts'
import { shareableSwitch } from './setupcode.ts'
import type { SwitchView } from './types.ts'

export interface CodeSwitch {
  on: boolean
  /** PowerShell literal as launcher.json stores it, e.g. "\"1\""; omitted means keep current value */
  val?: string
}

export interface SettingsCode {
  /** Only a complete CAUSEWAY1 profile resets unlisted choices. */
  replace?: boolean
  overrides: Record<string, CodeSwitch>
  seriesS?: boolean
  intro?: boolean
}

const PREFIX = 'CAUSEWAY1:'
const MAX_CODE_CHARS = 65536
const NAME_RX = /^LARP_[A-Z0-9_]+$/
const QUOTED_RX = /^"(?:[^"`$\x00-\x1f\x7f])*"$/
const JOIN_RX = /^Join-Path \$(?:here|bin) '[^'`$\x00-\x1f\x7f]+'$/

function encodeBase64Url(text: string): string {
  const bytes = new TextEncoder().encode(text)
  let binary = ''
  for (const byte of bytes) binary += String.fromCharCode(byte)
  return btoa(binary).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '')
}

function decodeBase64Url(text: string): string {
  const padded = text.replace(/-/g, '+').replace(/_/g, '/') + '='.repeat((4 - (text.length % 4)) % 4)
  const binary = atob(padded)
  const bytes = Uint8Array.from(binary, ch => ch.charCodeAt(0))
  return new TextDecoder('utf-8', { fatal: true }).decode(bytes)
}

/** Wraps a plain switch value the way the launcher stores it, or keeps an already safe literal. */
export function quoteValue(raw: string): string {
  const v = raw.trim()
  if (!v) return '""'
  if (QUOTED_RX.test(v) || JOIN_RX.test(v)) return v
  if (/["`$\x00-\x1f\x7f]/.test(v)) throw new Error('That value has a character that cannot go in a settings code')
  return '"' + v + '"'
}

export function encodeSettingsCode(input: {
  overrides: Record<string, { on: boolean; val: string }>
  seriesS?: boolean
  intro?: boolean
}): string {
  const overrides: Record<string, { on: boolean; val: string }> = {}
  for (const [name, value] of Object.entries(input.overrides)) {
    if (!NAME_RX.test(name) || typeof value?.on !== 'boolean' || typeof value?.val !== 'string') continue
    overrides[name] = { on: value.on, val: value.val }
  }
  const payload: Record<string, unknown> = { v: 1, overrides }
  if (typeof input.seriesS === 'boolean') payload.seriesS = input.seriesS
  if (typeof input.intro === 'boolean') payload.intro = input.intro
  return PREFIX + encodeBase64Url(JSON.stringify(payload))
}

function entriesFromObject(src: Record<string, unknown>): Record<string, CodeSwitch> {
  const out: Record<string, CodeSwitch> = {}
  for (const [name, raw] of Object.entries(src)) {
    if (!NAME_RX.test(name)) continue
    if (raw && typeof raw === 'object' && !Array.isArray(raw)) {
      const o = raw as Record<string, unknown>
      if (typeof o.on !== 'boolean') throw new Error(`Settings code entry ${name} needs an on true/false`)
      if (o.val !== undefined && typeof o.val !== 'string') throw new Error(`Settings code entry ${name} has a bad value`)
      out[name] = { on: o.on, val: o.val === undefined ? undefined : o.val }
    } else if (typeof raw === 'boolean') {
      out[name] = { on: raw }
    } else if (typeof raw === 'string' || typeof raw === 'number') {
      out[name] = { on: true, val: quoteValue(String(raw)) }
    } else {
      throw new Error(`Settings code entry ${name} has a bad value`)
    }
  }
  return out
}

/** Parses a settings code, raw JSON, or LARP_NAME="value" lines. Throws a plain-language Error. */
export function parseSettingsCode(text: string): SettingsCode {
  const trimmed = text.trim()
  if (!trimmed) throw new Error('Paste a settings code first.')
  if (trimmed.length > MAX_CODE_CHARS) throw new Error('That settings code is too long.')

  let obj: unknown
  const encoded = trimmed.toUpperCase().startsWith(PREFIX)
  if (encoded) {
    try {
      const decoded = decodeBase64Url(trimmed.slice(PREFIX.length).trim())
      obj = JSON.parse(decoded)
    } catch {
      throw new Error('That settings code is damaged or incomplete. Copy the whole CAUSEWAY1: code again.')
    }
  } else {
    try {
      obj = JSON.parse(trimmed)
    } catch {
      // Plain NAME=value lines
      const out: Record<string, CodeSwitch> = {}
      let lines = 0
      for (const rawLine of trimmed.split(/\r?\n/)) {
        const line = rawLine.trim()
        if (!line || line.startsWith('#')) continue
        const at = line.indexOf('=')
        if (at < 0) throw new Error('Paste a CAUSEWAY1: code, JSON, or LARP_NAME="value" lines.')
        const name = line.slice(0, at).trim()
        const value = line.slice(at + 1).trim()
        if (!NAME_RX.test(name)) throw new Error(`Not a Causeway switch: ${name}`)
        out[name] = { on: true, val: quoteValue(value) }
        lines++
      }
      if (!lines) throw new Error('Paste a CAUSEWAY1: code, JSON, or LARP_NAME="value" lines.')
      return { overrides: out }
    }
  }

  if (!obj || typeof obj !== 'object' || Array.isArray(obj)) throw new Error('That settings code is not a Causeway settings object.')
  const root = obj as Record<string, unknown>
  if (root.v !== undefined && root.v !== 1) throw new Error('That settings code is from a newer Causeway version.')
  if (encoded && (root.v !== 1 || !Object.hasOwn(root, 'overrides'))) {
    throw new Error('That settings code is incomplete.')
  }
  if (root.overrides !== undefined && root.switches !== undefined) throw new Error('Use either overrides or switches, not both.')
  for (const key of ['seriesS', 'intro']) {
    if (root[key] !== undefined && typeof root[key] !== 'boolean') throw new Error('Expected true or false for ' + key)
  }
  const source = root.overrides !== undefined ? root.overrides : root.switches !== undefined ? root.switches : root
  if (!source || typeof source !== 'object' || Array.isArray(source)) throw new Error('Expected a switch list.')
  const overrides = entriesFromObject(source as Record<string, unknown>)
  // A copied default profile has an explicit, empty v1 envelope. Arbitrary JSON must never reset a profile.
  if (!Object.keys(overrides).length && !(encoded && Object.keys(source).length === 0)) {
    throw new Error('That settings code has no LARP_ switches.')
  }
  const seriesS = typeof root.seriesS === 'boolean' ? root.seriesS : undefined
  const intro = typeof root.intro === 'boolean' ? root.intro : undefined
  return { overrides, seriesS, intro, replace: encoded }
}

type Choice = { on: boolean; val: string }
type Current = Pick<SwitchView, 'name' | 'eff' | 'def' | 'overridden' | 'configured'>

function localOnly(name: string, val: string): boolean {
  return !shareableSwitch(name) || /[\\/]|\$|[\x00-\x1f\x7f]/.test(val)
}

export function sharedOverrides(rows: Current[]) {
  const overrides: Record<string, Choice> = {}
  let omitted = 0
  for (const row of rows) {
    if (!row.overridden) continue
    if (localOnly(row.name, row.eff.val)) omitted++
    else overrides[row.name] = { on: row.eff.on, val: row.eff.val }
  }
  return { overrides, omitted }
}

/** Resolve the exact replacement before showing it. Local overrides survive a reset. */
export function planSettingsCode(parsed: SettingsCode, rows: Current[], seriesS: boolean, intro: boolean) {
  const switches: Record<string, Choice> = {}
  const changes: string[] = []
  let accepted = 0
  for (const row of rows) {
    const { name, eff, def, overridden } = row
    const choice = parsed.overrides[name]
    const val = choice?.on === false ? def.val : choice?.val || eff.val || def.val
    if ((!choice && !parsed.replace) || localOnly(name, eff.val) || (choice && localOnly(name, val))) {
      if (row.configured ?? overridden) switches[name] = { on: eff.on, val: eff.val }
      continue
    }
    if (choice) {
      if (choice.on && !QUOTED_RX.test(val)) throw new Error('Invalid value for ' + name)
      switches[name] = { on: choice.on, val }
      accepted++
    }
    const next = switches[name] ?? def
    if (next.on !== eff.on || (next.on && next.val !== eff.val)) {
      const show = (c: Choice) => c.on ? c.val : 'unset'
      changes.push(META[name][0] + ' (' + name + ')  ' + show(eff) + ' → ' + show(next) + (choice ? '' : ' (default)'))
    }
  }
  const skipped = Object.keys(parsed.overrides).length - accepted
  if (skipped && !accepted) throw new Error('No shareable switches in this code match your launcher.')
  if (parsed.seriesS !== undefined && parsed.seriesS !== seriesS) changes.push('Series S mode → ' + (parsed.seriesS ? 'on' : 'off'))
  if (parsed.intro !== undefined && parsed.intro !== intro) changes.push('Intro → ' + (parsed.intro ? 'on' : 'off'))
  return { switches, changes, skipped, seriesS: parsed.seriesS ?? null, intro: parsed.intro ?? null }
}
