/* the achievements page: local only, nothing goes online or to the xbox network.
 *
 * the unlock rules (a game id is learnt once and then unlocks its entry by itself, each reported event
 * counts once so an entry you unmark stays unmarked, the mythic entry follows the other 54) are ported
 * from vicestation's electron/achievements.ts, and the page layout (summary card, "seen" box, filter
 * row, list, toast) follows its src/dashboard/pages/AchievementsPage.tsx and
 * src/components/AchievementToast.tsx (nicknrss, https://github.com/Nicknrss/VIceStation, gpl-3.0).
 * the console-profile header, the rarity wording, the checklist view and its groups, the sort and the controller walk
 * take ideas from Sumo1433/SumoNoir-Achievements (gpl-3.0 as the owner treats it; see CREDITS.md), rewritten here.
 * vicestation keeps its state in a json file; here it lives in localStorage. */
import { invoke } from '@tauri-apps/api/core'
import { ACHIEVEMENTS, GAME_IDS, entryOfGameId, type Achievement } from './achievements'
import { achievementIcon, ensurePictures, picturesOn, setPicturesOn } from './achievement-icons'
import { chime } from './sounds'

/** what the `achievements` command returns: the game's numeric xbox id, its progress and when */
export interface SeenAchievement {
  id: number
  percent: number
  at: string
}

interface Unlock {
  at: string
  source: 'manual' | 'auto'
}

interface Doc {
  unlocked: Record<string, Unlock>
  /** game (xbox) id -> id of the entry in the list */
  links: Record<string, string>
  /** events already handled ("<at>|<game id>") */
  seen: string[]
  /** the known game ids were applied to the records read before they were known (done once) */
  mapped: boolean
}

type Filter = 'all' | 'unlocked' | 'locked'
type View = 'cards' | 'checklist'
type Sort = 'recent' | 'locked' | 'gamerscore'

const KEY = 'causeway.achievements'
const HIDDEN_KEY = 'causeway.achievements.showHidden'
const VIEW_KEY = 'causeway.achievements.view'
const SORT_KEY = 'causeway.achievements.sort'
const SEEN_LIMIT = 1000
const BY_ID = new Map(ACHIEVEMENTS.map(a => [a.id, a]))
const MYTHIC = ACHIEVEMENTS.find(a => a.mythic)
const TOTAL_G = ACHIEVEMENTS.reduce((n, a) => n + a.gamerscore, 0)

const validDate = (v: unknown): v is string => typeof v === 'string' && !Number.isNaN(Date.parse(v))

function load(): Doc {
  const doc: Doc = { unlocked: {}, links: {}, seen: [], mapped: false }
  let raw: unknown
  try {
    raw = JSON.parse(localStorage.getItem(KEY) ?? 'null')
  } catch {
    return doc
  }
  const r = raw && typeof raw === 'object' ? (raw as Record<string, unknown>) : {}
  if (r.unlocked && typeof r.unlocked === 'object') {
    for (const [id, v] of Object.entries(r.unlocked as Record<string, unknown>)) {
      if (!BY_ID.has(id) || !v || typeof v !== 'object') continue
      const { at, source } = v as Record<string, unknown>
      if (validDate(at)) doc.unlocked[id] = { at, source: source === 'auto' ? 'auto' : 'manual' }
    }
  }
  if (r.links && typeof r.links === 'object') {
    for (const [x, id] of Object.entries(r.links as Record<string, unknown>)) {
      if (/^\d{1,12}$/.test(x) && typeof id === 'string' && BY_ID.has(id)) doc.links[x] = id
    }
  }
  doc.mapped = r.mapped === true
  if (Array.isArray(r.seen)) doc.seen = r.seen.filter((s): s is string => typeof s === 'string').slice(-SEEN_LIMIT)
  return doc
}

function save(): void {
  try {
    localStorage.setItem(KEY, JSON.stringify({ version: 1, unlocked: doc.unlocked, links: doc.links, seen: doc.seen.slice(-SEEN_LIMIT), mapped: doc.mapped }))
  } catch {
    /* no storage: the page still works until the launcher closes */
  }
}

let doc = load()
let latest: SeenAchievement[] = []
let filter: Filter = 'all'
let showHidden = false
let view: View = 'cards'
let sort: Sort = 'recent'
/** the "more" menu stays open over the redraws its own controls cause */
let moreOpen = false
/** the card that holds the tab stop, and the control to focus after the next draw (set by what the user just did) */
let navId = ''
let wantFocus: string | null = null
try {
  showHidden = localStorage.getItem(HIDDEN_KEY) === '1'
  view = localStorage.getItem(VIEW_KEY) === 'checklist' ? 'checklist' : 'cards'
  const s = localStorage.getItem(SORT_KEY)
  sort = s === 'locked' || s === 'gamerscore' ? s : 'recent'
} catch {
  /* stays off */
}

function remember(): void {
  try {
    localStorage.setItem(VIEW_KEY, view)
    localStorage.setItem(SORT_KEY, sort)
  } catch {
    /* this session only */
  }
}

/** unlocks in the doc (and the mythic entry when its turn comes); returns the new ids, mythic last */
function unlockIn(id: string, source: Unlock['source'], at: string): string[] {
  const newly: string[] = []
  if (!doc.unlocked[id]) {
    doc.unlocked[id] = { at, source }
    newly.push(id)
  }
  if (MYTHIC && !doc.unlocked[MYTHIC.id] && ACHIEVEMENTS.every(a => a.mythic || doc.unlocked[a.id])) {
    doc.unlocked[MYTHIC.id] = { at, source }
    newly.push(MYTHIC.id)
  }
  return newly
}

/** undoes an unlock; the mythic entry locks again with it */
function lock(id: string): void {
  delete doc.unlocked[id]
  if (MYTHIC && id !== MYTHIC.id) delete doc.unlocked[MYTHIC.id]
}

/** the entry of a game id: the 54 known ids by themselves, any other one by the user's own link */
function linkOf(gameId: number | string): string | undefined {
  return entryOfGameId(gameId) ?? doc.links[String(gameId)]
}

/** applies what the game reported: 100% of a linked id unlocks, an unlinked one waits for the user.
 * each event counts once, so unmarking an entry is not undone by the next read of the same record. */
function applyDetected(events: SeenAchievement[]): { newly: string[]; unlinked: number[] } {
  const seen = new Set(doc.seen)
  const newly: string[] = []
  const unlinked: number[] = []
  // records read before the ids were known are taken once: an id that was waiting for a link unlocks now
  const backfill = !doc.mapped
  doc.mapped = true
  for (const e of events) {
    if (!Number.isFinite(e.id) || !validDate(e.at) || !(e.percent >= 100)) continue
    const key = `${e.at}|${e.id}`
    const known = seen.has(key)
    if (known && !(backfill && entryOfGameId(e.id))) continue
    if (!known) {
      seen.add(key)
      doc.seen.push(key)
    }
    const id = linkOf(e.id)
    if (id) newly.push(...unlockIn(id, 'auto', e.at))
    else if (!known) unlinked.push(e.id)
  }
  if (newly.length || unlinked.length || backfill) save()
  return { newly, unlinked }
}

/** the user says which entry a game id is: keeps the link, and unlocks when the id is at 100% */
function link(gameId: string, id: string): string | undefined {
  const a = BY_ID.get(id)
  if (!a) return 'That achievement is not in the list.'
  if (a.mythic) return 'This one unlocks by itself when all the others are unlocked.'
  if (entryOfGameId(gameId)) return `Game ID ${gameId} is already known.`
  const other = Object.entries(GAME_IDS).find(([, v]) => v === id) ?? Object.entries(doc.links).find(([x, v]) => v === id && x !== gameId)
  if (other) return `That achievement is already game ID ${other[0]}.`
  doc.links[gameId] = id
  const e = latest.find(s => String(s.id) === gameId)
  if (e && e.percent >= 100) unlockIn(id, 'auto', validDate(e.at) ? e.at : new Date().toISOString())
  save()
  return undefined
}

/* ---------- toast ---------- */

const esc = (v: unknown) =>
  String(v).replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c] as string)

const TOAST_MS = 5200

function toast(html: string, mythic = false): void {
  let host = document.getElementById('ach-toasts')
  if (!host) {
    host = document.createElement('div')
    host.id = 'ach-toasts'
    host.className = 'ach-toasts'
    host.setAttribute('role', 'status')
    host.setAttribute('aria-live', 'polite')
    document.body.append(host)
  }
  const item = document.createElement('div')
  item.className = 'ach-toast' + (mythic ? ' mythic' : '')
  item.innerHTML = html
  host.append(item)
  window.setTimeout(() => item.classList.add('is-leaving'), TOAST_MS)
  window.setTimeout(() => item.remove(), TOAST_MS + 600)
}

function toastUnlocked(a: Achievement): void {
  toast(
    `${achievementIcon(a.id)}<div class="ach-toast-text"><span class="ach-toast-title">Achievement unlocked</span><span class="ach-toast-name">${
      a.gamerscore > 0 ? `<b>${a.gamerscore} g</b> ` : ''
    }${esc(a.name)}</span></div>`,
    !!a.mythic,
  )
}

/* ---------- polling ---------- */

let polling = false

/** reads the game's records. returns true when the page should be drawn again.
 * `announce` shows toasts for what is new (the caller passes it while the game runs). */
export async function pollAchievements(announce: boolean): Promise<boolean> {
  if (polling) return false
  polling = true
  ensurePictures()
  try {
    const got = await invoke<SeenAchievement[]>('achievements')
    const next = Array.isArray(got) ? got.filter(s => s && Number.isFinite(s.id)) : []
    const changed = JSON.stringify(next) !== JSON.stringify(latest)
    latest = next
    const { newly, unlinked } = applyDetected(next)
    if (announce) {
      if (newly.length || unlinked.length) chime('unlock')
      for (const id of newly) {
        const a = BY_ID.get(id)
        if (a) toastUnlocked(a)
      }
      if (unlinked.length) {
        toast(
          `${achievementIcon('', { secret: true })}<div class="ach-toast-text"><span class="ach-toast-title">An achievement unlocked in game</span><span class="ach-toast-name">Link it on the achievements page</span></div>`,
        )
      }
    }
    return changed || newly.length > 0 || unlinked.length > 0
  } catch {
    // an older causeway.exe has no such command yet: the page still works by hand
    return false
  } finally {
    polling = false
  }
}

/* ---------- page ---------- */

function when(at: string): string {
  const d = new Date(at)
  return Number.isNaN(d.getTime()) ? '' : d.toLocaleDateString(undefined, { day: 'numeric', month: 'short', year: 'numeric' })
}

function whenFull(at: string): string {
  const d = new Date(at)
  if (Number.isNaN(d.getTime())) return ''
  return `${when(at)}, ${d.toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' })}`
}

/** the tier by its own name: there are no global stats, so no word here may sound like a rarity */
export const TIER_NAME: Record<Achievement['tier'], string> = { bronze: 'Bronze', silver: 'Silver', gold: 'Gold', platinum: 'Platinum' }

type Group = 'story' | 'activities' | 'collectibles' | 'other'
const GROUPS: Group[] = ['story', 'activities', 'collectibles', 'other']

/** the 100% checklist group, from keywords in the description (idea: the checklist tab of SumoNoir-Achievements) */
export function groupOf(a: Pick<Achievement, 'description'>): Group {
  const d = a.description
  if (/chapter \d|final mission|mission strand|^Complete (?!an? |all |the |\d)[A-Z]/.test(d)) return 'story'
  if (/collectible|card set|WAiNK|discover|meditate|every spot|explore all|purchase all|vehicles to/i.test(d)) return 'collectibles'
  if (/stunt|race|fishing|arcade|shooting range|drone|challenge|\brob\b|hunt|combat focus|wanted level|launder|enemies|spend|bowling|activity/i.test(d)) return 'activities'
  return 'other'
}

/** progress of a locked entry reported by the game, 0 when none (99 at most: 100 unlocks it) */
function progressOf(id: string): number {
  let best = 0
  for (const s of latest) if (linkOf(s.id) === id && s.percent > best) best = s.percent
  return Math.min(99, Math.floor(best))
}

/** the ids the game reported that no entry is linked to yet, highest progress kept per id */
function pending(): SeenAchievement[] {
  const best = new Map<number, SeenAchievement>()
  for (const s of latest) {
    if (linkOf(s.id)) continue
    const cur = best.get(s.id)
    if (!cur || s.percent > cur.percent) best.set(s.id, s)
  }
  return [...best.values()].sort((a, b) => a.id - b.id)
}

function pendingBox(): string {
  const list = pending()
  if (!list.length) return ''
  const taken = new Set([...Object.values(doc.links), ...Object.values(GAME_IDS)])
  const options = ACHIEVEMENTS.filter(a => !a.mythic && !taken.has(a.id))
    .map(a => `<option value="${esc(a.id)}">${esc(a.name)}</option>`)
    .join('')
  return `
    <section class="ach-card ach-pending">
      <h2 class="ach-card-title">Seen in the game</h2>
      <p class="ach-note">This game ID is not one Causeway knows. Tell it once which achievement it is.</p>
      ${list
        .map(
          s => `
        <div class="ach-pending-row">
          <span class="ach-pending-id">Game ID ${esc(s.id)}, ${esc(Math.round(s.percent))}%</span>
          <select class="select-native" data-ach-link="${esc(s.id)}" aria-label="Which achievement is game ID ${esc(s.id)}">
            <option value="">Which one is this?</option>${options}
          </select>
        </div>`,
        )
        .join('')}
    </section>`
}

/** roving tab stop: one card is in the tab order (all of them while a controller is connected, so its d-pad can step through) */
let padPresent = false
function tabStop(a: Achievement, first: string): string {
  return padPresent || a.id === first ? '0' : '-1'
}

/** true when the game reports this entry: one of the known game ids, or an id the user linked to it */
function gameLinked(id: string): boolean {
  return Object.values(GAME_IDS).includes(id) || Object.values(doc.links).includes(id)
}

function markSwitch(a: Achievement, u: Unlock | undefined): string {
  if (a.mythic) return ''
  // an unlock read from the game is the game's word: no switch to undo it by hand
  if (u && u.source === 'auto' && gameLinked(a.id)) return ''
  return `<label class="ach-mark" title="${u ? 'Unmark it' : 'Mark it unlocked yourself'}"><span>Mark</span><span class="switch"><input type="checkbox" tabindex="-1" data-ach-mark="${esc(a.id)}"${u ? ' checked' : ''}><span class="switch-track"></span></span></label>`
}

function card(a: Achievement, first: string): string {
  const u = doc.unlocked[a.id]
  const secret = a.hidden && !u && !showHidden
  const pct = u ? 0 : progressOf(a.id)
  const note = u
    ? `<span class="ach-date">Unlocked ${esc(when(u.at))}${u.source === 'auto' ? ' <span class="ach-tag">In game</span>' : ''}</span>`
    : a.mythic
      ? '<span class="ach-date">Unlocks by itself with the others</span>'
      : pct > 0
        ? `<span class="ach-date">${pct}%</span>`
        : '<span class="ach-date">Locked</span>'
  return `
    <li class="ach-item ach-nav tier-${a.tier}${u ? ' unlocked' : ''}${a.mythic ? ' mythic' : ''}" tabindex="${tabStop(a, first)}" data-ach-id="${esc(a.id)}">
      ${achievementIcon(a.id, { locked: !u, secret })}
      <div class="ach-body">
        <div class="ach-name">${secret ? 'Hidden achievement' : esc(a.name)}${a.hidden && !secret && !u ? ' <span class="ach-tag">Hidden</span>' : ''}</div>
        <div class="ach-desc">${secret ? 'Turn on show hidden to see what it is.' : esc(a.description)}</div>
        <div class="ach-meta"><span class="ach-rarity">${TIER_NAME[a.tier]}</span>${note}</div>
        ${pct > 0 ? `<div class="ach-prog" role="progressbar" aria-valuemin="0" aria-valuemax="100" aria-valuenow="${pct}" aria-label="Progress"><span style="width:${pct}%"></span></div>` : ''}
      </div>
      <div class="ach-side">
        ${a.gamerscore > 0 ? `<span class="ach-g">${a.gamerscore} g</span>` : ''}
        ${markSwitch(a, u)}
      </div>
    </li>`
}

function checkRow(a: Achievement, first: string): string {
  const u = doc.unlocked[a.id]
  const secret = a.hidden && !u && !showHidden
  const pct = u ? 0 : progressOf(a.id)
  const state = u ? esc(when(u.at)) : pct > 0 ? `${pct}%` : ''
  return `
    <li class="ach-row ach-nav tier-${a.tier}${u ? ' unlocked' : ''}" tabindex="${tabStop(a, first)}" data-ach-id="${esc(a.id)}">
      <span class="ach-tick" aria-hidden="true">${u ? '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="round" stroke-linejoin="round"><path d="M5 12.5l4.5 4.5L19 7.5"/></svg>' : ''}</span>
      <span class="ach-row-name">${secret ? 'Hidden achievement' : esc(a.name)}<span class="sr-only">${u ? ', unlocked' : ', locked'}</span></span>
      <span class="ach-row-desc">${secret ? 'Show hidden to see it' : esc(a.description)}</span>
      <span class="ach-rarity">${TIER_NAME[a.tier]}</span>
      <span class="ach-row-state">${state}</span>
      <span class="ach-g">${a.gamerscore > 0 ? `${a.gamerscore} g` : ''}</span>
      ${markSwitch(a, u)}
    </li>`
}

function sorted(list: Achievement[]): Achievement[] {
  const order = new Map(ACHIEVEMENTS.map((a, i) => [a.id, i]))
  const idx = (a: Achievement) => order.get(a.id) ?? 0
  const at = (a: Achievement) => Date.parse(doc.unlocked[a.id]?.at ?? '') || 0
  const out = [...list]
  if (sort === 'recent') out.sort((a, b) => Number(!!doc.unlocked[b.id]) - Number(!!doc.unlocked[a.id]) || at(b) - at(a) || idx(a) - idx(b))
  else if (sort === 'locked') out.sort((a, b) => Number(!!doc.unlocked[a.id]) - Number(!!doc.unlocked[b.id]) || idx(a) - idx(b))
  else out.sort((a, b) => b.gamerscore - a.gamerscore || idx(a) - idx(b))
  return out
}

function header(done: Achievement[]): string {
  const score = done.reduce((n, a) => n + a.gamerscore, 0)
  const pct = Math.round((done.length / ACHIEVEMENTS.length) * 100)
  let last: { a: Achievement; at: string } | undefined
  for (const a of done) {
    const at = doc.unlocked[a.id].at
    if (!last || Date.parse(at) > Date.parse(last.at)) last = { a, at }
  }
  const lastHtml = last
    ? `<div class="ach-last">${achievementIcon(last.a.id)}<div class="ach-last-text"><span class="ach-last-label">Last unlocked</span><b>${esc(last.a.name)}</b><span>${esc(whenFull(last.at))}</span></div></div>`
    : '<div class="ach-last ach-last-none"><div class="ach-last-text"><span class="ach-last-label">Last unlocked</span><span>Nothing unlocked yet</span></div></div>'
  return `
      <section class="ach-card ach-summary ach-profile">
        <div class="ach-ring" role="progressbar" aria-valuemin="0" aria-valuemax="100" aria-valuenow="${pct}" aria-label="Achievements unlocked">
          <svg viewBox="0 0 120 120" aria-hidden="true"><circle class="ach-ring-track" cx="60" cy="60" r="52" pathLength="100"/><circle class="ach-ring-fill" cx="60" cy="60" r="52" pathLength="100" stroke-dasharray="${pct} 100" transform="rotate(-90 60 60)"/></svg>
          <div class="ach-ring-text"><b>${pct}%</b><span>${done.length} of ${ACHIEVEMENTS.length}</span></div>
        </div>
        <div class="ach-profile-main">
          <div class="ach-score"><b>${score}</b><span>/ ${TOTAL_G} gamerscore</span></div>
          <div class="ach-bar" aria-hidden="true"><span style="width:${Math.round((score / TOTAL_G) * 100)}%"></span></div>
          ${lastHtml}
        </div>
      </section>`
}

export function renderAchievements(): string {
  ensurePictures()
  padPresent = !!navigator.getGamepads && [...navigator.getGamepads()].some(p => p && p.mapping === 'standard')
  const done = ACHIEVEMENTS.filter(a => doc.unlocked[a.id])
  const pick = (a: Achievement) => (filter === 'all' ? true : filter === 'unlocked' ? !!doc.unlocked[a.id] : !doc.unlocked[a.id])
  const shown = sorted(ACHIEVEMENTS.filter(pick))
  const first = (shown.find(a => a.id === navId) ?? shown[0])?.id ?? ''
  const pill = (attr: string, v: string) => `<button type="button" class="seg-btn" data-ach-${attr}="${v}" aria-pressed="${(attr === 'filter' ? filter : attr === 'view' ? view : sort === 'locked' ? 'locked first' : sort) === v}">${v.charAt(0).toUpperCase() + v.slice(1)}</button>`
  let body: string
  if (!shown.length) {
    body = `<p class="ach-note ach-empty">${filter === 'unlocked' ? 'Nothing unlocked yet.' : 'Nothing left to unlock.'}</p>`
  } else if (view === 'cards') {
    body = `<ul class="ach-grid" aria-label="Achievements">${shown.map(a => card(a, first)).join('')}</ul>`
  } else {
    body = GROUPS.map(g => {
      const all = ACHIEVEMENTS.filter(a => groupOf(a) === g)
      const inGroup = shown.filter(a => groupOf(a) === g)
      if (!inGroup.length) return ''
      return `<section class="ach-group"><h3 class="ach-group-title">${g.charAt(0).toUpperCase() + g.slice(1)}<span>${all.filter(a => doc.unlocked[a.id]).length} / ${all.length}</span></h3><ul class="ach-check" aria-label="${g.charAt(0).toUpperCase() + g.slice(1)}">${inGroup.map(a => checkRow(a, first)).join('')}</ul></section>`
    }).join('')
  }
  const out = `
    <div class="ach-page">
      ${header(done)}
      ${pendingBox()}
      <div class="ach-toolbar">
        <div class="segmented" role="group" aria-label="View">${pill('view', 'cards')}${pill('view', 'checklist')}</div>
        <div class="segmented" role="group" aria-label="Filter">${pill('filter', 'all')}${pill('filter', 'unlocked')}${pill('filter', 'locked')}</div>
        <div class="segmented" role="group" aria-label="Sort">${pill('sort', 'recent')}${pill('sort', 'locked first')}${pill('sort', 'gamerscore')}</div>
        <label class="ach-mark"><span>Show hidden</span><span class="switch"><input type="checkbox" data-ach-hidden="1"${showHidden ? ' checked' : ''}><span class="switch-track"></span></span></label>
        <details class="ach-more" data-ach-more="1"${moreOpen ? ' open' : ''}>
          <summary class="btn sm ghost">More</summary>
          <div class="ach-more-menu">
            <label class="ach-mark"><span>Pictures</span><span class="switch"><input type="checkbox" data-ach-pictures="1"${picturesOn() ? ' checked' : ''}><span class="switch-track"></span></span></label>
          </div>
        </details>
      </div>
      ${body}
    </div>`
  if (wantFocus) {
    const sel = wantFocus
    wantFocus = null
    queueMicrotask(() => document.querySelector<HTMLElement>(sel)?.focus({ preventScroll: true }))
  }
  return out
}

/** one line under the page title */
export function achievementsMeta(): string {
  return `${ACHIEVEMENTS.filter(a => doc.unlocked[a.id]).length} of ${ACHIEVEMENTS.length} unlocked`
}

/** what the discord status can say: unlocked of total, the gamerscore, and the chapter (one after the last "Complete Chapter n" unlocked) */
export function achievementProgress(): { done: number; total: number; score: number; chapter: number | null } {
  let done = 0
  let score = 0
  let last = 0
  for (const a of ACHIEVEMENTS) {
    if (!doc.unlocked[a.id]) continue
    done++
    score += a.gamerscore
    const m = /^Complete Chapter (\d+)\.?$/.exec(a.description)
    if (m) last = Math.max(last, Number(m[1]))
  }
  return { done, total: ACHIEVEMENTS.length, score, chapter: last + 1 }
}

/** a click on the page. returns true when it was ours and the page should be drawn again */
export function achievementsClick(button: HTMLButtonElement): boolean {
  const d = button.dataset
  if (d.achFilter) filter = d.achFilter as Filter
  else if (d.achView) view = d.achView === 'checklist' ? 'checklist' : 'cards'
  else if (d.achSort) sort = d.achSort === 'gamerscore' ? 'gamerscore' : d.achSort === 'locked first' ? 'locked' : 'recent'
  else return false
  remember()
  const key = d.achFilter ? 'achFilter' : d.achView ? 'achView' : 'achSort'
  const attr = key.replace(/[A-Z]/g, c => '-' + c.toLowerCase())
  wantFocus = `[data-${attr}="${d[key]}"]`
  return true
}

/** a change on the page. `handled` says it was ours; `error` is a line for the notice */
export function achievementsChange(t: HTMLInputElement | HTMLSelectElement): { handled: boolean; error?: string } {
  const d = t.dataset
  if (d.achMark) {
    const a = BY_ID.get(d.achMark)
    if (!a || a.mythic) return { handled: true, error: 'This one unlocks by itself when all the others are unlocked.' }
    if ((t as HTMLInputElement).checked) unlockIn(a.id, 'manual', new Date().toISOString())
    else lock(a.id)
    save()
    navId = a.id
    wantFocus = `[data-ach-id="${a.id}"]`
    return { handled: true }
  }
  if (d.achHidden) {
    showHidden = (t as HTMLInputElement).checked
    try {
      localStorage.setItem(HIDDEN_KEY, showHidden ? '1' : '0')
    } catch {
      /* this session only */
    }
    wantFocus = '[data-ach-hidden]'
    return { handled: true }
  }
  if (d.achPictures) {
    setPicturesOn((t as HTMLInputElement).checked)
    wantFocus = '[data-ach-pictures]'
    return { handled: true }
  }
  if (d.achLink) {
    if (!t.value) return { handled: true }
    return { handled: true, error: link(d.achLink, t.value) }
  }
  return { handled: false }
}

/* ---------- keyboard and controller ---------- */

type Dir = 'left' | 'right' | 'up' | 'down' | 'home' | 'end'
const KEYS: Record<string, Dir> = { ArrowLeft: 'left', ArrowRight: 'right', ArrowUp: 'up', ArrowDown: 'down', Home: 'home', End: 'end' }

const navItems = (): HTMLElement[] => [...document.querySelectorAll<HTMLElement>('.ach-page .ach-nav')]

/** the neighbour of `from` in a direction: left and right step through the order, up and down pick the
 * closest card in the next row, so the same code walks the card grid and the checklist */
function neighbour(items: HTMLElement[], from: HTMLElement, dir: Dir): HTMLElement | undefined {
  const i = items.indexOf(from)
  if (i < 0) return items[0]
  if (dir === 'home') return items[0]
  if (dir === 'end') return items[items.length - 1]
  if (dir === 'left') return items[Math.max(0, i - 1)]
  if (dir === 'right') return items[Math.min(items.length - 1, i + 1)]
  const r = from.getBoundingClientRect()
  const rects = items.map(e => e.getBoundingClientRect())
  const sign = dir === 'down' ? 1 : -1
  let rowTop: number | undefined
  for (const q of rects) {
    if ((q.top - r.top) * sign > 4 && (rowTop === undefined || (q.top - r.top) * sign < (rowTop - r.top) * sign)) rowTop = q.top
  }
  if (rowTop === undefined) return from
  let best = -1
  rects.forEach((q, k) => {
    if (Math.abs(q.top - rowTop!) > 4) return
    if (best < 0 || Math.abs(q.left - r.left) < Math.abs(rects[best].left - r.left)) best = k
  })
  return items[best]
}

function focusItem(next: HTMLElement | undefined): void {
  if (!next) return
  for (const e of navItems()) if (!padPresent) e.tabIndex = e === next ? 0 : -1
  navId = next.dataset.achId ?? navId
  next.focus()
  next.scrollIntoView({ block: 'nearest' })
}

/** enter, space or a controller's a on a card never marks it: it only moves to the card's mark switch,
 * where the next press flips it (escape goes back to the card) */
function focusMark(item: HTMLElement): void {
  item.querySelector<HTMLInputElement>('input[data-ach-mark]')?.focus()
}

if (typeof document !== 'undefined') {
  // toggle does not bubble: listen in the capture phase
  document.addEventListener(
    'toggle',
    e => {
      if (e.target instanceof HTMLDetailsElement && e.target.dataset.achMore) moreOpen = e.target.open
    },
    true,
  )
  document.addEventListener('keydown', e => {
    if (!(e.target instanceof HTMLElement) || e.altKey || e.ctrlKey || e.metaKey) return
    // on a card's mark switch: the arrows walk on from its card, escape goes back to the card
    const mark = e.target.matches('input[data-ach-mark]') ? e.target.closest<HTMLElement>('.ach-nav') : null
    const item = e.target.classList.contains('ach-nav') ? e.target : mark
    if (!item) return
    const dir = KEYS[e.key]
    if (dir) {
      e.preventDefault()
      focusItem(neighbour(navItems(), item, dir))
    } else if (mark && e.key === 'Enter') {
      // on the switch itself the press is meant: enter flips it like space does
      e.preventDefault()
      ;(e.target as HTMLInputElement).click()
    } else if (mark && e.key === 'Escape') {
      e.preventDefault()
      e.stopPropagation()
      focusItem(item)
    } else if (!mark && (e.key === 'Enter' || e.key === ' ')) {
      e.preventDefault()
      focusMark(item)
    }
  })
  // a controller's a button is a plain click on the focused card (detail 0): it goes to the mark switch;
  // a mouse click on the card does nothing, the switch itself still takes a click
  document.addEventListener('click', e => {
    if (e.target instanceof HTMLElement && e.target.classList.contains('ach-nav') && e.detail === 0) focusMark(e.target)
  })
  // the left stick walks the grid; the d-pad is the launcher's own linear step through the focusable cards
  let held: Dir | null = null
  window.setInterval(() => {
    const active = document.activeElement
    if (!document.hasFocus() || !(active instanceof HTMLElement) || !active.classList.contains('ach-nav')) {
      held = null
      return
    }
    const pad = [...(navigator.getGamepads?.() ?? [])].find(p => p && p.mapping === 'standard')
    if (!pad) return
    const x = pad.axes[0] ?? 0
    const y = pad.axes[1] ?? 0
    const dir: Dir | null = Math.abs(x) < 0.6 && Math.abs(y) < 0.6 ? null : Math.abs(x) > Math.abs(y) ? (x < 0 ? 'left' : 'right') : y < 0 ? 'up' : 'down'
    if (dir && dir !== held) focusItem(neighbour(navItems(), active, dir))
    held = dir
  }, 110)
}

/** for the home: the locked entry the game reports closest to done (hidden ones only when shown), or null */
export function nextAchievement(): { name: string; percent: number } | null {
  const doc = load()
  let best: { name: string; percent: number } | null = null
  for (const a of ACHIEVEMENTS) {
    if (doc.unlocked[a.id] || a.mythic) continue
    const p = progressOf(a.id)
    if (p > 0 && (!best || p > best.percent)) best = { name: a.hidden ? 'A secret achievement' : a.name, percent: p }
  }
  return best
}

/** the name of the achievement unlocked last, for the discord status */
export function lastUnlockedName(): string | null {
  let last: { name: string; at: number } | null = null
  for (const a of ACHIEVEMENTS) {
    const u = doc.unlocked[a.id]
    const at = u ? Date.parse(u.at) || 0 : -1
    if (u && (!last || at >= last.at)) last = { name: a.name, at }
  }
  return last?.name ?? null
}

/** for the session card: how many entries unlocked between two log times (UTC, as the log writes them) */
export function unlocksBetween(started: string, ended: string): number {
  const from = Date.parse(started.endsWith('Z') ? started : `${started}Z`)
  const to = Date.parse(ended.endsWith('Z') ? ended : `${ended}Z`)
  if (Number.isNaN(from) || Number.isNaN(to)) return 0
  return Object.values(load().unlocked).filter(u => {
    const t = Date.parse(u.at)
    return t >= from && t <= to + 60_000
  }).length
}
