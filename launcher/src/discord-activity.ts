// The Discord status lines, built from the options. No dom and no tauri here, so `node --test`
// can check them (tests/discord.test.ts). Only the mission, the story percent, a co-op count, the
// start time, the build and the player's own text go in. Never a friend code or an invite code.

export type ShowAs = 'causeway' | 'game'

export interface DiscordOpts {
  showAs: ShowAs
  mission: boolean
  story: boolean
  coop: boolean
  elapsed: boolean
  build: boolean
  custom: string
}

export const CUSTOM_MAX = 64

export const DEFAULT_OPTS: DiscordOpts = {
  showAs: 'causeway',
  mission: true,
  story: true,
  coop: false,
  elapsed: true,
  build: false,
  custom: '',
}

export interface Facts {
  mission: string
  /** null = unknown */
  percent: number | null
  /** co-op mode of the launcher */
  coop: 'alone' | 'host' | 'join'
  /** the co-op status line (only its "2 of 3" numbers are used) */
  coopLine: string | null
  /** unix seconds the game started, 0 = unknown */
  startedAt: number
  build: string
}

/** what the backend gets: the cleaned lines only */
export interface Activity {
  details: string
  state: string
  start: number
  smallText: string
}

/** any invite or friend code shape ("sixm-xxxx-...", "sixm" words) is cut out of free text */
export function scrubCodes(text: string): string {
  return text.replace(/\bsixm[-\w]*/gi, '').replace(/\s+/g, ' ').trim()
}

/** one line, no control characters, no codes, at most `max` characters */
export function cleanLine(text: string, max: number): string {
  // eslint-disable-next-line no-control-regex
  const flat = text.replace(/[\u0000-\u001f\u007f]/g, ' ').replace(/\s+/g, ' ')
  return scrubCodes(flat).slice(0, max).trim()
}

export function parseOpts(raw: string | null): DiscordOpts {
  const o = { ...DEFAULT_OPTS }
  if (!raw) return o
  try {
    const v = JSON.parse(raw) as Record<string, unknown>
    if (v.showAs === 'game' || v.showAs === 'causeway') o.showAs = v.showAs
    for (const k of ['mission', 'story', 'coop', 'elapsed', 'build'] as const) {
      if (typeof v[k] === 'boolean') o[k] = v[k] as boolean
    }
    if (typeof v.custom === 'string') o.custom = cleanLine(v.custom, CUSTOM_MAX)
  } catch {
    // keep the defaults
  }
  return o
}

/** "in co-op (2 of 2)", "hosting co-op" or '' */
export function coopText(mode: Facts['coop'], line: string | null): string {
  if (mode === 'alone') return ''
  const n = line?.match(/\b(\d{1,2})\s+of\s+(\d{1,2})\b/i)
  const count = n ? ` (${n[1]} of ${n[2]})` : ''
  if (mode === 'host') return n ? `hosting co-op${count}` : 'hosting co-op'
  return `in co-op${count}`
}

export function buildActivity(o: DiscordOpts, f: Facts): Activity {
  const mission = o.mission ? cleanLine(f.mission, CUSTOM_MAX) : ''
  const parts: string[] = []
  if (o.story && f.percent !== null && Number.isFinite(f.percent)) {
    parts.push(`${Math.max(0, Math.min(100, Math.round(f.percent)))}% of the story`)
  }
  if (o.coop) {
    const c = coopText(f.coop, f.coopLine)
    if (c) parts.push(c)
  }
  const custom = cleanLine(o.custom, CUSTOM_MAX)
  const state = custom || parts.join(' · ')
  return {
    details: mission || 'playing causeway',
    state: state.slice(0, CUSTOM_MAX),
    start: o.elapsed && f.startedAt > 0 ? Math.floor(f.startedAt) : 0,
    smallText: o.build && f.build ? cleanLine(`build ${f.build}`, CUSTOM_MAX) : '',
  }
}

/** a stable key: the activity is only sent again when this changes */
export function activityKey(a: Activity, showAs: ShowAs): string {
  return JSON.stringify([showAs, a.details, a.state, a.start, a.smallText])
}
