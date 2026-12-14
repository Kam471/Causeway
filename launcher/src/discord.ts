// Opt-in Discord status: "show on discord" in settings, off by default. While the game runs the
// backend (src-tauri/src/discord.rs) tells the local Discord app what the options below allow;
// it clears when the game stops or the switch goes off. The lines come from discord-activity.ts.

import { invoke } from '@tauri-apps/api/core'

import { CUSTOM_MAX, DEFAULT_OPTS, LINE_SOURCES, activityKey, advance, applyStyle, buildActivity, buildLauncherActivity, cleanLine, newPartyId, parseOpts, trackUnlock } from './discord-activity.ts'
import { STAY_OFFLINE_KEY, stayOffline } from './offline-data.ts'
import type { Activity, DiscordOpts, Facts, ShowAs, Style, Unlock } from './discord-activity.ts'

export const DISCORD_KEY = 'causeway.discord'
export const DISCORD_OPTS_KEY = 'causeway.discord.opts'

/** what the launcher knows that the status can use */
export interface DiscordCtx {
  coop: Facts['coop']
  coopLine: string | null
  /** ms since epoch the launcher first saw the game running, 0 = not running */
  startedAtMs: number
  build: string
  /** the chapter the player is in, null = unknown */
  chapter: number | null
  achDone: number | null
  achTotal: number
  gamerscore: number | null
  console: 'x' | 's'
  /** the co-op partner's friend nickname (friend data only), null = unknown */
  partner: string | null
  /** total play time in seconds, null = unknown */
  playSeconds: number | null
  /** the name of the achievement unlocked last, null = none */
  lastUnlocked: string | null
}

/** what the backend reads from the game's presence file */
export interface GamePresence {
  character: 'jason' | 'lucia' | null
  raw_id: string | null
  params: string[] | null
  time: number | null
}

/** the stored switch: off unless it says 1 */
export function discordOn(raw: string | null): boolean {
  return raw === '1'
}

function on(): boolean {
  try {
    return discordOn(localStorage.getItem(DISCORD_KEY))
  } catch {
    return false
  }
}

/** Stay offline stops Discord presence too */
function stayOfflineNow(): boolean {
  try {
    return stayOffline(localStorage.getItem(STAY_OFFLINE_KEY))
  } catch {
    return false
  }
}

function opts(): DiscordOpts {
  try {
    return parseOpts(localStorage.getItem(DISCORD_OPTS_KEY))
  } catch {
    return { ...DEFAULT_OPTS }
  }
}

function saveOpts(o: DiscordOpts): void {
  try {
    localStorage.setItem(DISCORD_OPTS_KEY, JSON.stringify(o))
  } catch {
    // not saved
  }
}

/** [causeway app exists, "grand theft auto vi" app exists] */
let available: [boolean, boolean] = [false, false]
/** what was last sent: null = nothing shown, else the key of the activity */
let shown: string | null = null
/** the app name the last send used, so a switch clears the old one */
let shownAs: ShowAs | null = null
let lastFail = 0
let story: { mission: string; percent: number | null } = { mission: '', percent: null }
let character: 'jason' | 'lucia' | null = null
/** the achievement count at the last poll and the last unlock the status saw */
let prevDone: number | null = null
let unlock: Unlock | null = null
let running: () => boolean = () => false
let context: () => DiscordCtx = () => ({ coop: 'alone', coopLine: null, startedAtMs: 0, build: '', chapter: null, achDone: null, achTotal: 0, gamerscore: null, console: 'x', partner: null, playSeconds: null, lastUnlocked: null })
/** the advanced fold stays as the player left it while the section is drawn again */
let advOpen = false
/** one random id per launcher session, used only as the co-op party id */
const PARTY_ID = newPartyId()

const esc = (s: string) => s.replace(/[&<>"']/g, c => `&#${c.charCodeAt(0)};`)

function facts(): Facts {
  const c = context()
  return {
    mission: story.mission,
    percent: story.percent,
    chapter: c.chapter,
    achDone: c.achDone,
    achTotal: c.achTotal,
    gamerscore: c.gamerscore,
    console: c.console,
    coop: c.coop,
    coopLine: c.coopLine,
    startedAt: Math.floor(c.startedAtMs / 1000),
    build: c.build,
    partyId: PARTY_ID,
    character,
    partner: c.partner,
    playSeconds: c.playSeconds,
    unlock,
    now: Date.now(),
  }
}

const sel = (key: string, value: string, options: [string, string][], label: string, disabled = false) =>
  `<select class="input" data-cw-discord-opt="${key}" aria-label="${esc(label)}"${disabled ? ' disabled' : ''}>${options
    .map(([v, l]) => `<option value="${esc(v)}"${v === value ? ' selected' : ''}>${esc(l)}</option>`)
    .join('')}</select>`

function srow(label: string, hint: string, control: string): string {
  return `
    <div class="setting-row">
      <div class="setting-info">
        <div class="setting-label-row"><span class="setting-label">${label}</span></div>
        <p class="setting-desc">${hint}</p>
      </div>
      <div class="setting-control-cell">${control}</div>
    </div>`
}

const STYLES: [Style, string][] = [['live', 'Live'], ['simple', 'Simple'], ['story', 'Story'], ['full', 'Full'], ['custom', 'Custom']]
const STYLE_HINT: Record<Style, string> = {
  live: 'The top line follows what you do. The line under it rotates every minute.',
  simple: 'Only "In story mode" or "In co-op". No mission.',
  story: 'The mission and your story %.',
  full: 'Mission, story %, achievements, a console badge and the party in co-op.',
  custom: 'Your own mix, set in advanced.',
}

/** the preview card, close to how discord draws a status: name, two lines, elapsed time, small badge */
function previewHtml(o: DiscordOpts): string {
  const known = story.mission || story.percent !== null
  const c = context()
  const f: Facts = known
    ? facts()
    : { ...facts(), mission: 'Car Service', percent: 42, chapter: 2, achDone: 18, achTotal: 55, gamerscore: 340, coop: 'host', coopLine: '2 of 3', startedAt: 0, character: 'lucia', partner: 'sam', playSeconds: 367200, unlock: null, now: Date.now() }
  const a = buildActivity(o, f)
  const name = o.showAs === 'game' ? 'Grand Theft Auto VI' : 'Causeway'
  const party = a.partySize ? ` (${a.partySize[0]} of ${a.partySize[1]})` : ''
  const line = (t: string, strong = false) => (t ? `<div style="font-size:13px;line-height:1.35;${strong ? 'font-weight:600;' : 'color:var(--fg-muted,#aaa);'}white-space:nowrap;overflow:hidden;text-overflow:ellipsis">${esc(t)}</div>` : '')
  const badge = a.smallImage
    ? `<span title="${esc(a.smallText)}" style="position:absolute;right:-4px;bottom:-4px;width:20px;height:20px;border-radius:50%;background:var(--accent,#5865f2);border:2px solid var(--bg-elevated,#2b2d31);box-sizing:border-box"></span>`
    : ''
  const time = a.start > 0 || (!known && o.time === 'elapsed') ? '<div style="font-size:12px;color:var(--fg-muted,#aaa)">00:12 elapsed</div>' : ''
  void c
  return `
    <div class="cw-discord-preview" role="img" aria-label="${known ? 'Preview of the Discord status' : 'Example of the Discord status, with made-up facts until you play'}" style="border:1px solid var(--border,#444);border-radius:8px;padding:10px 12px;margin:4px 0 8px;max-width:340px">
      <div style="font-size:11px;font-weight:700;text-transform:uppercase;letter-spacing:.04em;color:var(--fg-muted,#aaa);margin-bottom:6px">Playing a game${known ? '' : ' · Example'}</div>
      <div style="display:flex;gap:10px;align-items:center">
        <div style="position:relative;flex:none;width:56px;height:56px;border-radius:8px;background:var(--well,#1e1f22);display:flex;align-items:center;justify-content:center;font-weight:700;color:var(--fg-muted,#aaa)">Cw${badge}</div>
        <div style="min-width:0">
          ${line(name, true)}${line(a.details)}${line(a.state + party)}${time}
        </div>
      </div>
      ${o.style === 'live' ? '<div style="font-size:11px;color:var(--fg-muted,#aaa);margin-top:6px">Rotates every minute</div>' : ''}
    </div>`
}

function rows(): string {
  const o = opts()
  const gameOk = available[1]
  const seg = STYLES.map(
    ([v, l]) => `<button type="button" class="seg-btn" data-cw-discord-style="${v}" aria-pressed="${o.style === v}">${l}</button>`,
  ).join('')
  const showAs = sel(
    'showAs',
    o.showAs,
    [['causeway', 'Causeway'], ['game', `Grand Theft Auto VI${gameOk ? '' : ' (needs a second Discord app)'}`]],
    'Show as',
  )
  const lines = LINE_SOURCES as [string, string][]
  const needText = o.line1 === 'text' || o.line2 === 'text'
  const advanced = `
    <details class="cw-discord-adv" id="cw-discord-adv"${advOpen ? ' open' : ''}>
      <summary class="setting-label" style="cursor:pointer;padding:8px 0">Advanced</summary>
      ${srow('Line 1', 'The top line', sel('line1', o.line1, lines, 'Line 1'))}
      ${srow('Line 2', 'The line under it', sel('line2', o.line2, lines, 'Line 2'))}
      ${needText ? srow('Your text', `Up to ${CUSTOM_MAX} characters. Codes are cut out.`, `<input type="text" class="input" data-cw-discord-opt="text" maxlength="${CUSTOM_MAX}" value="${esc(o.text)}" spellcheck="false" autocomplete="off" aria-label="Your text">`) : ''}
      ${srow('Time', 'Since the game started', sel('time', o.time, [['elapsed', 'Elapsed'], ['hidden', 'Hidden']], 'Time'))}
      ${srow('Member list shows', 'Under your name in the member list', sel('display', o.display, [['name', 'Game name'], ['line1', 'Line 1'], ['line2', 'Line 2']], 'Member list shows'))}
      ${srow('Small badge', 'A small circle on the picture', sel('badge', o.badge, [['none', 'None'], ['console', 'Console'], ['role', 'Co-op role'], ['live', 'Character or role']], 'Small badge'))}
      ${srow('Co-op party size', 'How many play. The party ID is random, never your invite.', sel('party', o.party ? 'on' : 'off', [['off', 'Off'], ['on', 'On']], 'Co-op party size'))}
      ${srow('While in the launcher', 'Shown as watching Causeway', sel('launcher', o.launcher ? 'on' : 'off', [['off', 'Hidden'], ['on', 'In the launcher']], 'While in the launcher'))}
      ${srow('Spoiler-free', 'Mission names become "Chapter n"', sel('spoilerFree', o.spoilerFree ? 'on' : 'off', [['off', 'Off'], ['on', 'On']], 'Spoiler-free'))}
    </details>`
  return `
    ${srow('Show as', gameOk ? 'The name Discord shows after "playing".' : 'Needs a second Discord app', showAs)}
    ${srow('Style', STYLE_HINT[o.style], `<div class="segmented" role="radiogroup" aria-label="Style">${seg}</div>`)}
    ${previewHtml(o)}
    ${advanced}`
}

function row(): string {
  const checked = on()
  const any = available[0] || available[1]
  const desc = any
    ? 'Shows what you pick below on your Discord profile while the game runs. Only the Discord app on this PC is told. Off by default.'
    : 'Not in this build yet. It needs a Discord application ID.'
  return `
    <div class="setting-row">
      <div class="setting-info">
        <div class="setting-label-row"><span class="setting-label">Show on Discord</span></div>
        <p class="setting-desc">${desc}</p>
      </div>
      <div class="setting-control-cell">
        <label class="cw-update-toggle"><input type="checkbox" data-cw-discord="toggle"${checked ? ' checked' : ''}${any ? '' : ' disabled'}> <span>${checked && any ? 'On' : 'Off'}</span></label>
      </div>
    </div>
    ${any && checked ? `<div id="cw-discord-opts">${rows()}</div>` : ''}`
}

/** settings > discord: the row and, while it is on, the options */
export function discordRowHtml(): string {
  return `<div id="cw-discord-row">${row()}</div>`
}

function redraw(): void {
  const host = document.getElementById('cw-discord-row')
  if (host) host.innerHTML = row()
}

/** only the preview card, so typing in the custom text keeps focus */
function redrawPreview(): void {
  const card = document.querySelector('#cw-discord-opts .cw-discord-preview')
  if (card) card.outerHTML = previewHtml(opts())
}

async function clear(as: ShowAs | null): Promise<void> {
  const ok = await invoke<boolean>('discord_status', { activity: null, showAs: as ?? 'causeway' }).catch(() => false)
  if (ok) {
    shown = null
    shownAs = null
  } else {
    // keep what was shown so the next tick tries the clear again (Discord may be down)
    lastFail = Date.now()
  }
}

let syncing = false
let syncAgain = false

async function sync(): Promise<void> {
  // one sync at a time: the 15 s tick and a launcher poke must not send or clear out of order
  if (syncing) {
    syncAgain = true
    return
  }
  if (!available[0] && !available[1]) return
  syncing = true
  try {
    await syncOnce()
  } finally {
    syncing = false
    if (syncAgain) {
      syncAgain = false
      void sync()
    }
  }
}

async function syncOnce(): Promise<void> {
  if (!available[0] && !available[1]) return
  const o = opts()
  const game = running()
  const want = on() && !stayOfflineNow() && (game || o.launcher)
  // discord was not running: wait 30 s between tries, without noise
  if (Date.now() - lastFail < 29_000) return
  // another app name (or off, or nothing to show): the old status goes first
  if (shown !== null && (!want || shownAs !== o.showAs)) {
    await clear(shownAs)
    if (shown !== null) return
  }
  if (!want) return
  let a: Activity | null
  if (game) {
    try {
      const s = await invoke<{ mission: string; percent: number } | null>('online_story')
      story = { mission: s?.mission ?? '', percent: s ? s.percent : null }
    } catch {
      story = { mission: '', percent: null }
    }
    try {
      const g = await invoke<GamePresence | null>('game_presence')
      character = g?.character === 'jason' || g?.character === 'lucia' ? g.character : null
    } catch {
      character = null
    }
    const c = context()
    unlock = trackUnlock(prevDone, unlock, c.achDone, c.lastUnlocked, Date.now())
    prevDone = c.achDone
    a = buildActivity(o, facts())
  } else {
    character = null
    unlock = null
    prevDone = null
    a = buildLauncherActivity(o)
  }
  if (!a) return
  // a game stop, toggle off or Stay offline flip while the awaits above ran must not be overwritten by this stale send
  const now = opts()
  if (!on() || stayOfflineNow() || running() !== game || now.showAs !== o.showAs || (!game && !now.launcher)) return
  const key = activityKey(a, o.showAs)
  if (shown === key && shownAs === o.showAs) return
  const ok = await invoke<boolean>('discord_status', { activity: a, showAs: o.showAs }).catch(() => false)
  if (ok) {
    shown = key
    shownAs = o.showAs
    lastFail = 0
  } else {
    lastFail = Date.now()
  }
}

/** the game started or stopped: update now instead of at the next tick */
export function discordPoke(): void {
  lastFail = 0
  void sync()
}

/** once, from main(): `isRunning` says whether the game runs, `ctx` the co-op, start time and build */
export function initDiscord(isRunning: () => boolean, ctx: () => DiscordCtx): void {
  running = isRunning
  context = ctx
  document.addEventListener('toggle', e => {
    const t = e.target as HTMLElement | null
    if (t?.id === 'cw-discord-adv') advOpen = (t as HTMLDetailsElement).open
  }, true)
  document.addEventListener('click', e => {
    const b = (e.target as HTMLElement | null)?.closest<HTMLElement>('[data-cw-discord-style]')
    if (!b) return
    saveOpts(applyStyle(opts(), (b.dataset.cwDiscordStyle ?? 'story') as Style))
    redraw()
    discordPoke()
  })
  document.addEventListener('change', e => {
    const t = e.target as HTMLInputElement | HTMLSelectElement | null
    if (t?.dataset?.cwDiscord === 'toggle') {
      localStorage.setItem(DISCORD_KEY, (t as HTMLInputElement).checked ? '1' : '0')
      redraw()
      discordPoke()
      return
    }
    const key = t?.dataset?.cwDiscordOpt
    if (!key) return
    const o = opts()
    const v = t.value
    let next: DiscordOpts = o
    if (key === 'showAs') {
      if (v === 'game' && !available[1]) return
      next = { ...o, showAs: v === 'game' ? 'game' : 'causeway' }
    } else if (key === 'text') {
      next = advance(o, { text: cleanLine(v, CUSTOM_MAX) })
    } else if (key === 'line1' || key === 'line2' || key === 'time' || key === 'display' || key === 'badge') {
      next = advance(o, { [key]: v })
    } else if (key === 'party' || key === 'launcher' || key === 'spoilerFree') {
      next = advance(o, { [key]: v === 'on' })
    }
    saveOpts(next)
    redraw()
    discordPoke()
  })
  // the preview follows the text while it is typed
  document.addEventListener('input', e => {
    const t = e.target as HTMLInputElement | null
    if (t?.dataset?.cwDiscordOpt !== 'text') return
    saveOpts(advance(opts(), { text: cleanLine(t.value, CUSTOM_MAX) }))
    redrawPreview()
  })
  window.addEventListener('causeway-offline', () => discordPoke())
  void invoke<boolean[]>('discord_available')
    .then(v => {
      available = [!!v[0], !!v[1]]
      redraw()
      if (available[0] || available[1]) window.setInterval(() => void sync(), 15_000)
    })
    .catch(() => {})
}
