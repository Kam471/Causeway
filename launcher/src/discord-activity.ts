// The Discord status lines, built from the options. No dom and no tauri here, so `node --test`
// can check them (tests/discord.test.ts). Only the mission, chapter, story percent, achievements,
// a co-op count, the start time, the build and the player's own text go in. Never a friend code or
// an invite code, and the party id is a random per-session value, never the invite or session code.

export type ShowAs = 'causeway' | 'game'
export type Style = 'live' | 'simple' | 'story' | 'full' | 'custom'
export type PresetStyle = Exclude<Style, 'custom'>
export type LineSrc = 'none' | 'mission' | 'chapter' | 'story' | 'storyach' | 'achievements' | 'gamerscore' | 'coop' | 'build' | 'text' | 'livedetails' | 'livestate'
export type TimeMode = 'elapsed' | 'hidden'
export type MemberShows = 'name' | 'line1' | 'line2'
export type Badge = 'none' | 'console' | 'role' | 'live'

export interface DiscordOpts {
  showAs: ShowAs
  style: Style
  line1: LineSrc
  line2: LineSrc
  /** the player's own text, used by any line set to "text" */
  text: string
  time: TimeMode
  /** what the member list shows under the name */
  display: MemberShows
  badge: Badge
  /** party size in co-op */
  party: boolean
  /** "in the launcher" while the game is not running */
  launcher: boolean
  /** mission names become "chapter N" */
  spoilerFree: boolean
}

export const CUSTOM_MAX = 64

export const LINE_SOURCES: [LineSrc, string][] = [
  ['none', 'None'],
  ['mission', 'Mission'],
  ['chapter', 'Chapter'],
  ['story', 'Story %'],
  ['storyach', 'Story % and achievements'],
  ['achievements', 'Achievements'],
  ['gamerscore', 'Gamerscore'],
  ['coop', 'Story or co-op'],
  ['build', 'Build'],
  ['text', 'Your text'],
  ['livedetails', 'What you are doing (live)'],
  ['livestate', 'Rotating facts (live)'],
]

/** the fields a style fills in */
export interface Preset {
  line1: LineSrc
  line2: LineSrc
  time: TimeMode
  badge: Badge
  party: boolean
}

export const PRESETS: Record<PresetStyle, Preset> = {
  live: { line1: 'livedetails', line2: 'livestate', time: 'elapsed', badge: 'live', party: true },
  simple: { line1: 'coop', line2: 'none', time: 'elapsed', badge: 'none', party: false },
  story: { line1: 'mission', line2: 'story', time: 'elapsed', badge: 'none', party: false },
  full: { line1: 'mission', line2: 'storyach', time: 'elapsed', badge: 'console', party: true },
}

export const DEFAULT_OPTS: DiscordOpts = {
  showAs: 'causeway',
  style: 'live',
  ...PRESETS.live,
  text: '',
  display: 'name',
  launcher: false,
  // on by default: a new player does not show the mission name to everyone (ux review #5)
  spoilerFree: true,
}

export interface Facts {
  mission: string
  /** null = unknown */
  percent: number | null
  /** the chapter the player is in, null = unknown */
  chapter: number | null
  /** unlocked and total achievements, null = unknown */
  achDone: number | null
  achTotal: number
  gamerscore: number | null
  /** the console the game is told it is */
  console: 'x' | 's'
  /** co-op mode of the launcher */
  coop: 'alone' | 'host' | 'join'
  /** the co-op status line (only its "2 of 3" numbers are used) */
  coopLine: string | null
  /** unix seconds the game started, 0 = unknown */
  startedAt: number
  build: string
  /** random per launcher session; the only id a party ever gets */
  partyId: string
  /** the character the game says the player is, null = unknown */
  character: 'jason' | 'lucia' | null
  /** the co-op partner's friend nickname, null = unknown. Never a code. */
  partner: string | null
  /** total play time the launcher shows, in seconds, null = unknown */
  playSeconds: number | null
  /** the last achievement unlocked while the status ran */
  unlock: Unlock | null
  /** ms since epoch, for the rotation and the unlock window */
  now: number
}

export interface Unlock {
  name: string
  /** ms since epoch the launcher saw the count go up */
  at: number
}

/** how long a fresh unlock owns the state line */
export const UNLOCK_MS = 120_000
/** how long each rotating fact stays */
export const ROTATE_MS = 60_000

/** the unlock memory after one more poll: a higher unlocked count than the poll before is a new unlock */
export function trackUnlock(prevDone: number | null, unlock: Unlock | null, done: number | null, name: string | null, now: number): Unlock | null {
  if (prevDone !== null && done !== null && done > prevDone && name) return { name, at: now }
  return unlock
}

/** what the backend gets: the cleaned lines only */
export interface Activity {
  details: string
  state: string
  start: number
  /** the hover text of the small badge */
  smallText: string
  /** a static art key: seriesx, seriess, host, guest, or '' */
  smallImage: string
  kind: 'playing' | 'watching'
  /** status_display_type: 0 name, 1 state, 2 details */
  display: 0 | 1 | 2
  partyId: string
  partySize: [number, number] | null
}

/** Free text with everything that looks like a code cut out: invite links and phrases, friend codes
 * (XXXX-XXXX and longer groups), "sixm" codes, uuids, long hex and base32 runs. */
export function scrubCodes(text: string): string {
  return text
    .replace(/\b(?:https?:\/\/|www\.)\S*/gi, '')
    .replace(/\b(?:discord(?:app)?\.(?:gg|com)|invite\.gg)\S*/gi, '')
    .replace(/\binvites?(?:\s+code)?\s*[:=#-]?\s*\S+/gi, '')
    .replace(/\b(?:join|friend|session|party|co-?op)\s*(?:code|id)\s*[:=#-]?\s*\S+/gi, '')
    .replace(/\bsixm[-\w]*/gi, '')
    .replace(/\b[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b/gi, '')
    .replace(/\b[a-z0-9]{4}(?:-[a-z0-9]{4})+\b/gi, '')
    .replace(/\b[0-9a-f]{12,}\b/gi, '')
    .replace(/\b[A-Z2-7]{16,}\b/g, '')
    .replace(/\b(?=[a-z0-9]*\d)[a-z0-9]{16,}\b/gi, '')
    .replace(/\b(?=[A-Z0-9]*\d)(?=[A-Z0-9]*[A-Z])[A-Z0-9]{8}\b/g, '')
    .replace(/\s+/g, ' ')
    .trim()
}

/** one line, no control characters, no codes, at most `max` characters */
export function cleanLine(text: string, max: number): string {
  // eslint-disable-next-line no-control-regex
  const flat = text.replace(/[\u0000-\u001f\u007f]/g, ' ').replace(/\s+/g, ' ')
  return scrubCodes(flat).slice(0, max).trim()
}

/** a random id for this launcher session's party: never derived from an invite or session code */
export function newPartyId(): string {
  const c = (globalThis as { crypto?: { randomUUID?: () => string } }).crypto
  if (c?.randomUUID) return c.randomUUID()
  const h = () => Math.floor(Math.random() * 0x10000).toString(16).padStart(4, '0')
  return `${h()}${h()}-${h()}-4${h().slice(1)}-a${h().slice(1)}-${h()}${h()}${h()}`
}

const LINES: LineSrc[] = LINE_SOURCES.map(([v]) => v)
const pick = <T extends string>(v: unknown, ok: readonly T[], d: T): T => (typeof v === 'string' && (ok as readonly string[]).includes(v) ? (v as T) : d)

/** the options with a style's fields filled in; `custom` changes nothing */
export function applyStyle(o: DiscordOpts, style: Style): DiscordOpts {
  if (style === 'custom') return { ...o, style }
  return { ...o, ...PRESETS[style], style }
}

/** a change in the advanced fold: the style becomes custom */
export function advance(o: DiscordOpts, patch: Partial<Omit<DiscordOpts, 'showAs' | 'style'>>): DiscordOpts {
  return { ...o, ...patch, style: 'custom' }
}

function presetOf(o: Pick<DiscordOpts, keyof Preset>): PresetStyle | null {
  for (const s of ['live', 'simple', 'story', 'full'] as const) {
    const p = PRESETS[s]
    if (p.line1 === o.line1 && p.line2 === o.line2 && p.time === o.time && p.badge === o.badge && p.party === o.party) return s
  }
  return null
}

/** the 1.1.3 shape: show mission / story / co-op / elapsed / build toggles and one custom text */
function migrate(v: Record<string, unknown>): DiscordOpts {
  const o: DiscordOpts = { ...DEFAULT_OPTS }
  const flag = (k: string, d: boolean) => (typeof v[k] === 'boolean' ? (v[k] as boolean) : d)
  const text = typeof v.custom === 'string' ? cleanLine(v.custom, CUSTOM_MAX) : ''
  o.line1 = flag('mission', true) ? 'mission' : 'none'
  o.line2 = text ? 'text' : flag('story', true) ? 'story' : flag('coop', false) ? 'coop' : flag('build', false) ? 'build' : 'none'
  o.text = text
  o.time = flag('elapsed', true) ? 'elapsed' : 'hidden'
  o.badge = 'none'
  o.party = false
  if (v.showAs === 'game') o.showAs = 'game'
  o.style = presetOf(o) ?? 'custom'
  return o
}

export function parseOpts(raw: string | null): DiscordOpts {
  const o = { ...DEFAULT_OPTS }
  if (!raw) return o
  try {
    const v = JSON.parse(raw) as Record<string, unknown>
    if (!v || typeof v !== 'object') return o
    const isNew = 'style' in v || 'line1' in v || 'line2' in v
    if (!isNew) return 'mission' in v || 'story' in v || 'coop' in v || 'elapsed' in v || 'build' in v || 'custom' in v || 'showAs' in v ? migrate(v) : o
    o.showAs = pick(v.showAs, ['causeway', 'game'], o.showAs)
    o.style = pick(v.style, ['live', 'simple', 'story', 'full', 'custom'], o.style)
    o.line1 = pick(v.line1, LINES, o.line1)
    o.line2 = pick(v.line2, LINES, o.line2)
    o.time = pick(v.time, ['elapsed', 'hidden'], o.time)
    o.display = pick(v.display, ['name', 'line1', 'line2'], o.display)
    o.badge = pick(v.badge, ['none', 'console', 'role', 'live'], o.badge)
    for (const k of ['party', 'launcher', 'spoilerFree'] as const) if (typeof v[k] === 'boolean') o[k] = v[k] as boolean
    if (typeof v.text === 'string') o.text = cleanLine(v.text, CUSTOM_MAX)
    // a stored preset name whose fields were edited by hand is really custom
    if (o.style !== 'custom' && presetOf(o) !== o.style) o.style = presetOf(o) ?? 'custom'
  } catch {
    // keep the defaults
  }
  return o
}

function parseParty(line: string | null): [number, number] | null {
  const n = line?.match(/\b(\d{1,2})\s+of\s+(\d{1,2})\b/i)
  if (!n) return null
  const a = Number(n[1])
  const b = Number(n[2])
  return a >= 1 && b >= a ? [a, b] : null
}

/** "in co-op (2 of 2)", "hosting co-op" or '' */
export function coopText(mode: Facts['coop'], line: string | null): string {
  if (mode === 'alone') return ''
  const n = line?.match(/\b(\d{1,2})\s+of\s+(\d{1,2})\b/i)
  const count = n ? ` (${n[1]} of ${n[2]})` : ''
  if (mode === 'host') return n ? `Hosting co-op${count}` : 'Hosting co-op'
  return `In co-op${count}`
}

function storyText(f: Facts): string {
  return f.percent !== null && Number.isFinite(f.percent) ? `Story ${Math.max(0, Math.min(100, Math.round(f.percent)))}%` : ''
}

function achText(f: Facts): string {
  return f.achDone !== null && f.achTotal > 0 ? `${f.achDone}/${f.achTotal} achievements` : ''
}

function chapterText(f: Facts): string {
  return f.chapter !== null && f.chapter > 0 ? `Chapter ${Math.floor(f.chapter)}` : ''
}

/** "lucia" is shown as "Lucia" */
const characterName = (c: string) => c.charAt(0).toUpperCase() + c.slice(1)

const missionOf = (f: Facts) => cleanLine(f.mission, CUSTOM_MAX)

/** the details line of the live style: it only changes when the situation does, never on a timer */
export function liveDetails(o: DiscordOpts, f: Facts): string {
  const partner = f.coop !== 'alone' && f.partner ? cleanLine(f.partner, 24) : ''
  if (f.character) return partner ? `Playing as ${characterName(f.character)}, with ${partner}` : `Playing as ${characterName(f.character)}`
  if (f.coop !== 'alone') return partner ? `In co-op with ${partner}` : f.coop === 'host' ? 'Hosting co-op' : 'In co-op'
  if (o.spoilerFree) return 'Story mission'
  return missionOf(f) || 'Playing Causeway'
}

/** the facts that are true now and not already on the details line, in rotation order */
export function liveItems(o: DiscordOpts, f: Facts): string[] {
  const out: string[] = []
  const missionOnDetails = !f.character && f.coop === 'alone'
  if (!o.spoilerFree && !missionOnDetails) {
    const m = missionOf(f)
    if (m) out.push(`Mission: ${m}`)
  }
  const progress = [o.spoilerFree ? '' : storyText(f), achText(f)].filter(Boolean).join(' · ')
  if (progress) out.push(progress)
  if (f.playSeconds !== null && Number.isFinite(f.playSeconds) && f.playSeconds >= 60) {
    const h = Math.floor(f.playSeconds / 3600)
    const m = Math.floor(f.playSeconds / 60)
    out.push(h >= 1 ? `${h} ${h === 1 ? 'hour' : 'hours'} played` : `${m} ${m === 1 ? 'minute' : 'minutes'} played`)
  }
  return out
}

/** the state line of the live style: a fresh unlock for two minutes, else one fact a minute */
export function liveState(o: DiscordOpts, f: Facts): string {
  if (f.unlock && f.now >= f.unlock.at && f.now - f.unlock.at < UNLOCK_MS) {
    return o.spoilerFree ? 'Achievement unlocked' : `Just unlocked: ${cleanLine(f.unlock.name, CUSTOM_MAX - 15)}`
  }
  const items = liveItems(o, f)
  if (!items.length) return ''
  const slot = Math.floor(Math.max(0, f.now - Math.max(0, f.startedAt) * 1000) / ROTATE_MS)
  return items[slot % items.length]
}

function lineText(src: LineSrc, o: DiscordOpts, f: Facts): string {
  switch (src) {
    case 'mission':
      if (o.spoilerFree) return chapterText(f) || 'In story mode'
      return cleanLine(f.mission, CUSTOM_MAX)
    case 'chapter':
      return chapterText(f)
    case 'story':
      return storyText(f)
    case 'storyach':
      return [storyText(f), achText(f)].filter(Boolean).join(' · ')
    case 'achievements':
      return achText(f)
    case 'gamerscore':
      return f.gamerscore !== null && f.gamerscore >= 0 ? `${Math.floor(f.gamerscore)} gamerscore` : ''
    case 'coop':
      return coopText(f.coop, f.coopLine) || 'In story mode'
    case 'build':
      return f.build ? `Build ${f.build}` : ''
    case 'text':
      return o.text
    case 'livedetails':
      return liveDetails(o, f)
    case 'livestate':
      return liveState(o, f)
    default:
      return ''
  }
}

function badgeOf(o: DiscordOpts, f: Facts): { image: string; text: string } {
  if (o.badge === 'console') return f.console === 's' ? { image: 'seriess', text: 'Series S' } : { image: 'seriesx', text: 'Series X' }
  if (o.badge === 'live') {
    if (f.character) return { image: f.character, text: characterName(f.character) }
    if (f.coop === 'host') return { image: 'host', text: 'Hosting co-op' }
    if (f.coop === 'join') return { image: 'guest', text: 'In co-op' }
    return { image: '', text: '' }
  }
  if (o.badge === 'role') {
    if (f.coop === 'host') return { image: 'host', text: 'Hosting co-op' }
    if (f.coop === 'join') return { image: 'guest', text: 'In co-op' }
  }
  return { image: '', text: '' }
}

export function buildActivity(o: DiscordOpts, f: Facts): Activity {
  const a = cleanLine(lineText(o.line1, o, f), CUSTOM_MAX)
  const b = cleanLine(lineText(o.line2, o, f), CUSTOM_MAX)
  const badge = badgeOf(o, f)
  const size = o.party && f.coop !== 'alone' && f.partyId ? parseParty(f.coopLine) : null
  const display = o.display === 'line1' && a ? 2 : o.display === 'line2' && b ? 1 : 0
  return {
    details: a || b ? a : 'Playing Causeway',
    state: b,
    start: o.time === 'elapsed' && f.startedAt > 0 ? Math.floor(f.startedAt) : 0,
    smallText: badge.text,
    smallImage: badge.image,
    kind: 'playing',
    display,
    partyId: size ? f.partyId : '',
    partySize: size,
  }
}

/** shown only when "in the launcher" is on and the game is not running */
export function buildLauncherActivity(o: DiscordOpts): Activity | null {
  if (!o.launcher) return null
  return { details: 'In the launcher', state: '', start: 0, smallText: '', smallImage: '', kind: 'watching', display: 0, partyId: '', partySize: null }
}

/** a stable key: the activity is only sent again when this changes */
export function activityKey(a: Activity, showAs: ShowAs): string {
  return JSON.stringify([showAs, a.kind, a.display, a.details, a.state, a.start, a.smallText, a.smallImage, a.partyId, a.partySize])
}
