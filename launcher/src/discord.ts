// Opt-in Discord status: "show on discord" in settings, off by default. While the game runs the
// backend (src-tauri/src/discord.rs) tells the local Discord app what the options below allow;
// it clears when the game stops or the switch goes off. The lines come from discord-activity.ts.

import { invoke } from '@tauri-apps/api/core'

import { CUSTOM_MAX, DEFAULT_OPTS, activityKey, buildActivity, cleanLine, parseOpts } from './discord-activity.ts'
import type { DiscordOpts, Facts, ShowAs } from './discord-activity.ts'

export const DISCORD_KEY = 'causeway.discord'
export const DISCORD_OPTS_KEY = 'causeway.discord.opts'

/** what the launcher knows that the status can use */
export interface DiscordCtx {
  coop: Facts['coop']
  coopLine: string | null
  /** ms since epoch the launcher first saw the game running, 0 = not running */
  startedAtMs: number
  build: string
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
let running: () => boolean = () => false
let context: () => DiscordCtx = () => ({ coop: 'alone', coopLine: null, startedAtMs: 0, build: '' })

const esc = (s: string) => s.replace(/[&<>"']/g, c => `&#${c.charCodeAt(0)};`)

function facts(): Facts {
  const c = context()
  return { mission: story.mission, percent: story.percent, coop: c.coop, coopLine: c.coopLine, startedAt: Math.floor(c.startedAtMs / 1000), build: c.build }
}

function toggle(key: string, label: string, hint: string, checked: boolean): string {
  return `
    <div class="setting-row">
      <div class="setting-info">
        <div class="setting-label-row"><span class="setting-label">${label}</span></div>
        <p class="setting-desc">${hint}</p>
      </div>
      <div class="setting-control-cell">
        <label class="cw-update-toggle"><input type="checkbox" data-cw-discord-opt="${key}"${checked ? ' checked' : ''}> <span>${checked ? 'on' : 'off'}</span></label>
      </div>
    </div>`
}

/** the preview card: two lines and the elapsed time, as discord will show them */
function previewHtml(o: DiscordOpts): string {
  const sample = story.mission || story.percent !== null
  const f: Facts = sample
    ? facts()
    : { mission: 'Car Service', percent: 12, coop: 'host', coopLine: null, startedAt: 0, build: context().build || 'ab-1231' }
  const a = buildActivity(o, f)
  const name = o.showAs === 'game' ? 'Grand Theft Auto VI' : 'Causeway'
  const lines = [a.details, a.state].filter(Boolean).map(l => `<div>${esc(l)}</div>`).join('')
  const time = o.elapsed ? '<div class="setting-desc">00:12 elapsed</div>' : ''
  const small = a.smallText ? `<div class="setting-desc">${esc(a.smallText)}</div>` : ''
  return `
    <div class="cw-discord-preview" role="img" aria-label="preview of the discord status" style="border:1px solid var(--border,#444);border-radius:8px;padding:10px 12px;margin:4px 0 8px">
      <div class="setting-desc">playing ${esc(name)}</div>
      ${lines}${time}${small}
    </div>`
}

function rows(): string {
  const o = opts()
  const gameOk = available[1]
  const select = `
    <select class="input" data-cw-discord-opt="showAs" aria-label="show as">
      <option value="causeway"${o.showAs === 'causeway' ? ' selected' : ''}>causeway</option>
      <option value="game"${o.showAs === 'game' ? ' selected' : ''}${gameOk ? '' : ' disabled'}>grand theft auto vi${gameOk ? '' : ' (needs a second discord app)'}</option>
    </select>`
  return `
    ${previewHtml(o)}
    <div class="setting-row">
      <div class="setting-info">
        <div class="setting-label-row"><span class="setting-label">show as</span></div>
        <p class="setting-desc">${gameOk ? 'the name discord shows after "playing".' : 'needs a second discord app'}</p>
      </div>
      <div class="setting-control-cell">${select}</div>
    </div>
    ${toggle('mission', 'show mission', 'the current mission from your save', o.mission)}
    ${toggle('story', 'show story %', 'how far you are in the story', o.story)}
    ${toggle('coop', 'show co-op', 'hosting or in a co-op game, and how many play', o.coop)}
    ${toggle('elapsed', 'show elapsed time', 'time since the game started', o.elapsed)}
    ${toggle('build', 'show build', 'the build, in small text', o.build)}
    <div class="setting-row">
      <div class="setting-info">
        <div class="setting-label-row"><span class="setting-label">custom text</span></div>
        <p class="setting-desc">replaces the second line. up to ${CUSTOM_MAX} characters.</p>
      </div>
      <div class="setting-control-cell">
        <input type="text" class="input" data-cw-discord-opt="custom" maxlength="${CUSTOM_MAX}" value="${esc(o.custom)}" spellcheck="false" autocomplete="off" aria-label="custom text">
      </div>
    </div>`
}

function row(): string {
  const checked = on()
  const any = available[0] || available[1]
  const desc = any
    ? 'shows what you pick below on your discord profile while the game runs. only the discord app on this pc is told. off by default.'
    : 'not in this build yet. it needs a discord application id.'
  return `
    <div class="setting-row">
      <div class="setting-info">
        <div class="setting-label-row"><span class="setting-label">show on discord</span></div>
        <p class="setting-desc">${desc}</p>
      </div>
      <div class="setting-control-cell">
        <label class="cw-update-toggle"><input type="checkbox" data-cw-discord="toggle"${checked ? ' checked' : ''}${any ? '' : ' disabled'}> <span>${checked && any ? 'on' : 'off'}</span></label>
      </div>
    </div>
    ${any && checked ? `<div id="cw-discord-opts">${rows()}</div>` : ''}`
}

/** settings > about: the row and, while it is on, the options */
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
  shown = null
  await invoke('discord_status', { activity: null, showAs: as ?? 'causeway' }).catch(() => {})
}

async function sync(): Promise<void> {
  if (!available[0] && !available[1]) return
  const o = opts()
  const want = on() && running()
  // another app name (or off, or the game stopped): the old status goes first
  if (shown !== null && (!want || shownAs !== o.showAs)) await clear(shownAs)
  if (!want) return
  // discord was not running: wait 30 s between tries, without noise
  if (Date.now() - lastFail < 29_000) return
  try {
    const s = await invoke<{ mission: string; percent: number } | null>('online_story')
    story = { mission: s?.mission ?? '', percent: s ? s.percent : null }
  } catch {
    story = { mission: '', percent: null }
  }
  const a = buildActivity(o, facts())
  const key = activityKey(a, o.showAs)
  if (shown === key) return
  const ok = await invoke<boolean>('discord_status', { activity: a, showAs: o.showAs }).catch(() => false)
  shown = ok ? key : null
  shownAs = ok ? o.showAs : shownAs
  if (!ok) lastFail = Date.now()
  else lastFail = 0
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
    if (key === 'showAs') {
      if (t.value === 'game' && !available[1]) return
      o.showAs = t.value === 'game' ? 'game' : 'causeway'
    } else if (key === 'custom') {
      o.custom = cleanLine(t.value, CUSTOM_MAX)
    } else if (key === 'mission' || key === 'story' || key === 'coop' || key === 'elapsed' || key === 'build') {
      o[key] = (t as HTMLInputElement).checked
    }
    saveOpts(o)
    redraw()
    discordPoke()
  })
  // the preview follows the text while it is typed
  document.addEventListener('input', e => {
    const t = e.target as HTMLInputElement | null
    if (t?.dataset?.cwDiscordOpt !== 'custom') return
    const o = opts()
    o.custom = cleanLine(t.value, CUSTOM_MAX)
    saveOpts(o)
    redrawPreview()
  })
  void invoke<boolean[]>('discord_available')
    .then(v => {
      available = [!!v[0], !!v[1]]
      redraw()
      if (available[0] || available[1]) window.setInterval(() => void sync(), 15_000)
    })
    .catch(() => {})
}
