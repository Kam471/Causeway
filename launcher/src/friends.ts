// The friends page: friend codes, presence, story % and achievements side by side, and joining a
// friend's co-op game. Off until the player turns it on here. The calls go through Rust
// (src-tauri/src/online.rs) to causeway-online, so the webview's CSP stays at ipc only.
// This file keeps its own state and clicks (data-fr); main.ts places friendsHtml() on the
// friends tab and calls initFriends() once.

import { invoke } from '@tauri-apps/api/core'

import { ACHIEVEMENTS } from './achievements'
import { OFFLINE_TEXT, STAYING_TEXT, STAY_OFFLINE_KEY, friendsMayConnect, isUnreachable } from './offline-data'
import {
  ACH_KEY,
  FEED_KEY,
  HEARTBEAT_MS,
  NOTIFY_KINDS,
  diffFriends,
  listFromHeartbeat,
  feedWhen,
  mergeFeed,
  readFeed,
  LIST_MS,
  SHARED_TEXT,
  achievementTotals,
  buildDiffers,
  canJoin,
  cleanCode,
  joinBlockText,
  cleanNick,
  compareRows,
  inboxLine,
  inviteToShare,
  plainOnlineError,
  presenceDot,
  presenceText,
  sendConfirmText,
  sentLine,
  showCode,
  usedText,
  normalizeFriendsList,
} from './friends-data'
import type { BuildPair, FeedItem, FriendCard, FriendsList, MeFields, OnlineView, SaveInbox, SavePreview, SaveUsed } from './friends-data'
import { icons } from './icons'
import { chime } from './sounds'
import { inviteLink, rollbackFor } from './wins.ts'
import type { RollbackLike } from './wins.ts'
import './friends.css'

export interface FriendsHooks {
  /** the game runs (the existing running() of main.ts) */
  running: () => boolean
  /** LARP_COOP is set to host */
  hosting: () => boolean
  /** sets LARP_COOP to a friend's invite code through the normal switch path; false when it could not */
  join: (invite: string) => Promise<boolean>
  /** the friends tab is the page shown */
  shown: () => boolean
  /** draws the multiplayer card again (its host mode has the share save shortcut) */
  redrawCoop?: () => void
  /** the play folder's rollbacks, for "switch to their build" */
  rollbacks?: () => RollbackLike[]
  /** the installed build, as "ab-1230" */
  build?: () => string
  /** starts the game the guarded way (main.ts launch: prepare + next_start + launch), after Join now set co-op */
  launch?: () => Promise<void>
}

/** "notify me about friends": windows notifications for invites, friends coming online and co-op hosts */
export const NOTIFY_KEY = 'causeway.notifyFriends'
/** the build before "switch to their build", for "back to mine" */
export const BUILD_BEFORE_KEY = 'causeway.buildBeforeSwitch'

export function notifyOn(): boolean {
  try {
    return localStorage.getItem(NOTIFY_KEY) !== '0'
  } catch {
    return true
  }
}

let feed: FeedItem[] = (() => {
  try {
    return readFeed(localStorage.getItem(FEED_KEY))
  } catch {
    return []
  }
})()

/** a new friends list: what changed goes to the feed, a notification and the chime */
function took(next: FriendsList): void {
  const items = diffFriends(list, next, Date.now())
  list = next
  announce(items)
}

function announce(items: FeedItem[]): void {
  if (!items.length) return
  feed = mergeFeed(feed, items)
  try {
    localStorage.setItem(FEED_KEY, JSON.stringify(feed))
  } catch {
    // the feed stays for this session only
  }
  if (items.some(x => x.kind === 'online')) chime('friend')
  if (!notifyOn()) return
  // the page tells it already when the launcher is in front
  if (!document.hidden && document.hasFocus()) return
  for (const x of items.filter(i => NOTIFY_KINDS.includes(i.kind)).slice(0, 3)) {
    void invoke('notify', { title: 'Causeway', body: x.text }).catch(() => {})
  }
}

/** a friend code from a causeway://add link: filled in, the owner presses add */
export function fillFriendCode(code: string): void {
  codeDraft = showCode(code)
  setNote(`Add ${showCode(code)} from a link? Press add to send the request.`)
  redraw()
}

/** friends with a co-op invite out now, for the home card */
export function hostingFriends(): FriendCard[] {
  return view?.enabled ? (list?.friends ?? []).filter(f => f.online && !!f.coop_invite && !joinBlockText(f, builds)) : []
}

let hooks: FriendsHooks | null = null
let view: OnlineView | null = null
let viewError = ''
let list: FriendsList | null = null
let listError = ''
let note: { text: string; error: boolean } | null = null
let busy = false
let compareCode = ''
/** a button that waits for its second click (remove, erase) */
let armed = ''
let nickDraft = ''
let codeDraft = ''
let builds: { causeway_build: string; game_build: string } | null = null
let lastMe: MeFields | null = null
let lastRunning: boolean | null = null
let lastBeat = 0
let lastList = 0
/** the last heartbeat summary, the base for the notifications while the page is not shown */
let quiet: FriendsList | null = null
let started = false
/** the server did not answer (no network): the page says so once, calmly, and tries again */
let unreachable = false

/** stay offline (settings): no friends traffic at all */
function offlineMode(): boolean {
  try {
    return !friendsMayConnect(localStorage.getItem(STAY_OFFLINE_KEY))
  } catch {
    return false
  }
}
/** saves friends sent here and the ones sent from here */
let saves: SaveInbox | null = null
/** what "send my save" sends, read when the button is first pressed */
let sendPreview: SavePreview | null = null
/** the backup "put back my old save" restores, kept over restarts */
const UNDO_KEY = 'causeway.friendSaveUndo'
let undo: { backup: string; nick: string } | null = readUndo()

function readUndo(): { backup: string; nick: string } | null {
  try {
    const v = JSON.parse(localStorage.getItem(UNDO_KEY) ?? 'null')
    return v && typeof v.backup === 'string' && typeof v.nick === 'string' ? v : null
  } catch {
    return null
  }
}

function setUndo(v: { backup: string; nick: string } | null): void {
  undo = v
  try {
    if (v) localStorage.setItem(UNDO_KEY, JSON.stringify(v))
    else localStorage.removeItem(UNDO_KEY)
  } catch {
    // only the shortcut is lost; the backup stays in the saves page
  }
}

const ICON_FRIENDS =
  '<svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="9" cy="8" r="3.2"/><path d="M3 19c.6-3.2 3-5 6-5s5.4 1.8 6 5"/><circle cx="17" cy="9" r="2.4"/><path d="M16 14.2c2.6.1 4.4 1.7 5 4.3"/></svg>'

/** the rail icon of the friends tab */
export const friendsIcon = ICON_FRIENDS

function esc(value: unknown): string {
  return String(value ?? '').replace(/[&<>"']/g, ch => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[ch]!)
}

function setNote(text: string, error = false): void {
  note = text ? { text, error } : null
}

/* ---- the heartbeat ---- */

async function loadBuilds(): Promise<void> {
  if (builds) return
  try {
    builds = await invoke<{ causeway_build: string; game_build: string }>('build_id')
  } catch {
    builds = null
  }
}

async function meNow(): Promise<MeFields> {
  const playing = !!hooks?.running()
  const ach = achievementTotals(localStorage.getItem(ACH_KEY), ACHIEVEMENTS)
  let story: { percent: number; mission: string } | null = null
  try {
    story = await invoke<{ percent: number; mission: string } | null>('online_story')
  } catch {
    story = null
  }
  let invite = ''
  if (playing && hooks?.hosting()) {
    try {
      invite = inviteToShare(true, true, await invoke<string | null>('coop_invite'))
    } catch {
      invite = ''
    }
  }
  await loadBuilds()
  const me: MeFields = {
    status: playing ? 'playing' : 'launcher',
    achievements_unlocked: ach.unlocked,
    gamerscore: ach.gamerscore,
    coop_invite: invite,
  }
  if (story) {
    me.story_percent = Math.max(0, Math.min(100, Math.round(story.percent)))
    me.mission = story.mission.slice(0, 64)
  }
  if (builds) {
    me.causeway_build = builds.causeway_build.slice(0, 64)
    me.game_build = builds.game_build.slice(0, 64)
  }
  return me
}

async function beat(): Promise<void> {
  if (!view?.enabled || !view.configured || offlineMode()) return
  lastBeat = Date.now()
  try {
    const me = await meNow()
    const reply = await invoke<unknown>('online_heartbeat', { me })
    lastMe = me
    unreachable = false
    heard(reply)
  } catch (e) {
    // a missed heartbeat only shows as offline after 3 minutes; the next one tries again
    if (isUnreachable(e)) unreachable = true
  }
}

/** the heartbeat's reply feeds the notifications; no summary (an old worker) means none */
function heard(reply: unknown): void {
  if (!notifyOn() || hooks?.shown()) {
    quiet = null
    return
  }
  const next = listFromHeartbeat(reply)
  if (!next) return
  const items = diffFriends(quiet, next, Date.now())
  quiet = next
  announce(items)
}

/** every 5 s: a heartbeat when the game starts or stops, every 60 s otherwise (its reply feeds the notifications), and the list while shown */
function tick(): void {
  if (!hooks || !view?.enabled || offlineMode()) return
  const running = hooks.running()
  const changed = lastRunning !== null && running !== lastRunning
  lastRunning = running
  if (changed || Date.now() - lastBeat >= HEARTBEAT_MS) void beat()
  if (hooks.shown() && Date.now() - lastList >= LIST_MS && !busy) void loadList()
}

/* ---- server calls ---- */

async function loadView(): Promise<void> {
  try {
    view = await invoke<OnlineView>('online_state')
    viewError = ''
    if (!nickDraft) nickDraft = view.nick
  } catch (e) {
    viewError = plainOnlineError(e)
  }
}

async function loadList(): Promise<void> {
  if (!view?.enabled || !view.configured || offlineMode()) return
  lastList = Date.now()
  try {
    took(normalizeFriendsList(await invoke<unknown>('online_friends')))
    listError = ''
    unreachable = false
    if (compareCode && !list?.friends.some(f => f.code === compareCode)) compareCode = ''
  } catch (e) {
    if (isUnreachable(e)) {
      unreachable = true
      listError = ''
    } else listError = plainOnlineError(e)
  }
  try {
    saves = await invoke<SaveInbox>('online_save_inbox')
  } catch {
    // an older server without saves: the inbox just stays empty
    saves = null
  }
  redraw()
}

/** runs one action with the page marked busy, then reads the list again */
async function act(fn: () => Promise<void>): Promise<void> {
  if (busy || offlineMode()) return
  busy = true
  setNote('')
  redraw()
  try {
    await fn()
  } catch (e) {
    if (isUnreachable(e)) unreachable = true
    else setNote(plainOnlineError(e), true)
  }
  busy = false
  await loadList()
  redraw()
}

async function turnOn(): Promise<void> {
  const nick = cleanNick(nickDraft)
  if (!nick) {
    setNote('Pick a nickname: 1 to 24 letters, digits or spaces', true)
    redraw()
    return
  }
  await act(async () => {
    view = await invoke<OnlineView>('online_enable', { nick })
    nickDraft = view.nick
    lastRunning = hooks?.running() ?? false
    await beat()
    setNote('Friends are on. Send your code to a friend.')
  })
}

async function friendAction(action: 'request' | 'accept' | 'remove', code: string, done: string): Promise<void> {
  await act(async () => {
    const r = await invoke<{ state?: string } | null>('online_friend', { action, code })
    setNote(r?.state === 'friends' && action === 'request' ? 'You are friends now' : done)
  })
}

/* ---- html ---- */

function row(label: string, desc: string, control: string, extra = ''): string {
  return `
    <div class="setting-row cw-fr-row ${extra}">
      <div class="setting-info">
        <div class="setting-label-row"><span class="setting-label">${label}</span></div>
        <p class="setting-desc">${desc}</p>
      </div>
      <div class="setting-control-cell">${control}</div>
    </div>`
}

function section(title: string, body: string, extra = ''): string {
  return `
      <div class="adv-section ${extra}">
        <h3 class="adv-section-title">${title}</h3>
        <div class="flat-rows">${body}</div>
      </div>`
}

function nickInput(): string {
  return `<input type="text" class="input cw-fr-input" id="fr-nick" data-fr-input="nick" maxlength="24" value="${esc(nickDraft)}" placeholder="Nickname" spellcheck="false" autocomplete="off"${busy ? ' disabled' : ''}>`
}

function offHtml(): string {
  const v = view!
  const ready = v.configured
  return section(
    'friends',
    row(
      'Turn on friends',
      esc(ready ? SHARED_TEXT : 'The friends server is not set up in this build yet.'),
      `${nickInput()}<button type="button" class="btn sm primary" data-fr="on"${busy || !ready ? ' disabled' : ''}>${ICON_FRIENDS}<span>Turn on</span></button>`,
      'cw-first',
    ),
    'cw-first',
  )
}

function cardHtml(f: FriendCard): string {
  const running = !!hooks?.running()
  const mine: BuildPair = builds ?? { causeway_build: hooks?.build?.() ?? '', game_build: '' }
  const differs = buildDiffers(mine.causeway_build, f.causeway_build)
  const block = joinBlockText(f, mine)
  const removeKey = `remove:${f.code}`
  const switchBtn = buildSwitchHtml(f, differs, running)
  const join = canJoin(f, running, mine)
    ? `<button type="button" class="btn sm primary" data-fr="join" data-code="${esc(f.code)}"${busy ? ' disabled' : ''}>${icons.play}<span>Join now</span></button>`
    : block && f.status === 'playing' && !!f.coop_invite && !running
      ? `<button type="button" class="btn sm primary" data-fr="join" data-code="${esc(f.code)}" disabled title="${esc(block)}">${icons.play}<span>Join</span></button>`
      : ''
  return `
    <li class="cw-fr-card is-${esc(f.status)}" data-code="${esc(f.code)}">
      <div class="cw-fr-head">
        <span class="dot ${presenceDot(f.status)}" aria-hidden="true"></span>
        <span class="cw-fr-nick">${esc(f.nick)}</span>
        <code class="cw-fr-code">${esc(showCode(f.code))}</code>
      </div>
      <p class="cw-fr-status">${esc(presenceText(f))}</p>
      <div class="cw-fr-stats">
        <span title="Story progress"><b>${esc(f.story_percent)}%</b> story</span>
        <span title="Achievements"><b>${esc(f.achievements_unlocked)}/${ACHIEVEMENTS.length}</b> achievements</span>
        <span title="Gamerscore"><b>${esc(f.gamerscore)}</b> g</span>
      </div>
      <div class="cw-fr-bar" role="progressbar" aria-label="Story" aria-valuemin="0" aria-valuemax="100" aria-valuenow="${esc(f.story_percent)}"><span style="width:${Math.max(0, Math.min(100, Number(f.story_percent) || 0))}%"></span></div>
      <p class="cw-fr-build" title="Game ${esc(f.game_build || 'unknown')}">Build ${esc((f.causeway_build || 'unknown').toLowerCase())}${
        block || differs ? ` <span class="cw-fr-warn"><span class="dot warn" aria-hidden="true"></span>${esc(block ?? 'Build differs')}</span>` : ''
      }</p>
      <div class="cw-fr-actions">
        ${join}
        ${switchBtn}
        ${sendSaveButton(f)}
        <button type="button" class="btn sm" data-fr="compare" data-code="${esc(f.code)}" aria-pressed="${compareCode === f.code}">Compare</button>
        <button type="button" class="btn sm cw-del${armed === removeKey ? ' is-armed' : ''}" data-fr="remove" data-code="${esc(f.code)}"${busy ? ' disabled' : ''}>${
          armed === removeKey ? 'Click again' : 'remove'
        }</button>
      </div>
      ${armed === `send:${f.code}` ? `<p class="cw-fr-confirm" role="status">${esc(sendConfirmText(sendPreview, f.nick))}</p>` : ''}
    </li>`
}

/** "switch to their build" when a rollback to it is in the play folder, and "back to mine" after.
 * The buttons use the settings' two-click rollback (data-rollback, handled by main.ts). */
function buildSwitchHtml(f: FriendCard, differs: boolean, running: boolean): string {
  const mine = hooks?.build?.() ?? ''
  const rbs = hooks?.rollbacks?.() ?? []
  const off = running || busy ? ' disabled' : ''
  if (differs) {
    const rb = rollbackFor(f.causeway_build, rbs)
    if (!rb) return ''
    return `<button type="button" class="btn sm" data-rollback="${esc(rb.path)}" data-prev-build="${esc(mine)}" title="Installs ${esc(rb.name)} in place of ${esc(mine)}. Saves stay, a copy is made at the next play. Click twice."${off}>${icons.revert}<span>Switch to their build</span></button>`
  }
  let before = ''
  try {
    before = localStorage.getItem(BUILD_BEFORE_KEY) ?? ''
  } catch {
    before = ''
  }
  if (!before || before.toLowerCase() === mine.toLowerCase()) return ''
  const back = rollbackFor(before, rbs)
  if (!back) return ''
  return `<button type="button" class="btn sm" data-rollback="${esc(back.path)}" data-back-mine="1" title="Puts ${esc(back.name)} back. Click twice."${off}>${icons.revert}<span>Back to mine</span></button>`
}

/** "send my save": the first press shows what goes (mission, %), the second sends it */
function sendSaveButton(f: FriendCard, where = 'send-save'): string {
  const on = armed === `send:${f.code}`
  return `<button type="button" class="btn sm${on ? ' primary is-armed' : ''}" data-fr="${where}" data-code="${esc(f.code)}"${busy || hooks?.running() ? ' disabled' : ''}>${
    on ? 'Yes, send it' : where === 'coop-send' ? `Share with ${esc(f.nick)}` : 'Send my save'
  }</button>`
}

/** the saves section: what friends sent, the way back, and what waits on their side */
function savesHtml(): string {
  const now = Date.now()
  const running = !!hooks?.running()
  const rows: string[] = []
  if (undo) {
    rows.push(
      row(
        'Put back my old save',
        esc(running ? 'Close the game first.' : `Your saves as they were before ${undo.nick}'s save.`),
        `<button type="button" class="btn sm${armed === 'undo-save' ? ' is-armed' : ''}" data-fr="undo-save"${busy || running ? ' disabled' : ''}>${
          armed === 'undo-save' ? 'Click again' : 'Put back'
        }</button><button type="button" class="btn sm" data-fr="keep-save"${busy ? ' disabled' : ''}>Keep this one</button>`,
      ),
    )
  }
  for (const s of saves?.inbox ?? []) {
    rows.push(
      row(
        esc(s.nick),
        esc(inboxLine(s, now) + (running ? '. Close the game to use it.' : '. Your saves are backed up first.')),
        `<button type="button" class="btn sm primary" data-fr="use-save" data-code="${esc(s.id)}"${busy || running ? ' disabled' : ''}>Use this save</button><button type="button" class="btn sm" data-fr="decline-save" data-code="${esc(s.id)}"${busy ? ' disabled' : ''}>Decline</button>`,
      ),
    )
  }
  for (const s of saves?.sent ?? []) {
    rows.push(row(esc(s.nick), esc(sentLine(s, now)), `<button type="button" class="btn sm" data-fr="unsend-save" data-code="${esc(s.id)}"${busy ? ' disabled' : ''}>Take back</button>`))
  }
  return rows.length ? section('saves', rows.join('')) : ''
}

/** for the multiplayer card in host mode: "share my story save with <friend>", so both start
 * from the same point. Nothing when friends are off or there are none. */
export function coopSaveShareHtml(): string {
  if (!view?.enabled || !list?.friends.length) return ''
  const armedFriend = list.friends.find(f => armed === `send:${f.code}`)
  const shown = list.friends.slice(0, 4)
  if (armedFriend && !shown.includes(armedFriend)) shown.push(armedFriend)
  return shown.map(f => sendSaveButton(f, 'coop-send')).join('')
}

/** the hint under the co-op shortcut: the confirm while one is armed */
export function coopSaveShareHint(): string {
  const f = list?.friends.find(x => armed === `send:${x.code}`)
  if (f) return sendConfirmText(sendPreview, f.nick)
  return note && coopNote ? note.text : 'So you both start from the same point'
}

/** the note came from the co-op shortcut (shown there, too) */
let coopNote = false

function compareHtml(): string {
  const them = list?.friends.find(f => f.code === compareCode)
  if (!them) return ''
  const me = lastMe ?? { achievements_unlocked: 0, gamerscore: 0 }
  const rows = compareRows(me, them, ACHIEVEMENTS.length)
  const cell = (text: string, win: boolean) => `<td class="${win ? 'is-lead' : ''}">${esc(text)}</td>`
  return section(
    'compare',
    `<table class="cw-fr-compare">
      <thead><tr><th></th><th>You</th><th>${esc(them.nick)}</th></tr></thead>
      <tbody>${rows.map(r => `<tr><th scope="row">${esc(r.label)}</th>${cell(r.mine, r.lead < 0)}${cell(r.theirs, r.lead > 0)}</tr>`).join('')}</tbody>
    </table>`,
  )
}

/** the activity feed: the last 50 things friends did, kept on this pc */
function feedHtml(): string {
  if (!feed.length) return ''
  const now = Date.now()
  const items = feed
    .slice(0, 12)
    .map(x => `<li class="cw-fr-feed-item is-${x.kind}"><span class="cw-fr-feed-text">${esc(x.text)}</span><span class="cw-fr-feed-when">${esc(feedWhen(x.at, now))}</span></li>`)
    .join('')
  const more = feed.length > 12 ? `<p class="cw-fr-empty">${feed.length - 12} older kept on this PC.</p>` : ''
  return section('activity', `<ul class="cw-fr-feed">${items}</ul>${more}`)
}

function onHtml(): string {
  const v = view!
  const code = v.code
  const you = section(
    'you',
    row(
      'Your friend code',
      'Send it to a friend. They add it here.',
      `<code class="cw-fr-mycode">${esc(showCode(code))}</code><button type="button" class="btn sm" data-fr="copy"${code ? '' : ' disabled'}>${icons.copy}<span>Copy</span></button><button type="button" class="btn sm" data-fr="copy-link"${code ? '' : ' disabled'} title="${esc(code ? inviteLink(code) : '')}">${icons.copy}<span>Copy invite link</span></button>`,
    ) +
      row(
        'nickname',
        'What your friends see.',
        `${nickInput()}<button type="button" class="btn sm" data-fr="nick"${busy ? ' disabled' : ''}>Save</button>`,
      ),
  )
  const add = section(
    'Add a friend',
    row(
      'Friend code',
      'The 8 letters and digits your friend sent.',
      `<input type="text" class="input cw-fr-input cw-mono" id="fr-code" data-fr-input="code" maxlength="12" value="${esc(codeDraft)}" placeholder="xxxx-xxxx" spellcheck="false" autocomplete="off"${busy ? ' disabled' : ''}><button type="button" class="btn sm primary" data-fr="add"${busy ? ' disabled' : ''}>Add</button>`,
    ),
  )
  const inc = list?.incoming ?? []
  const out = list?.outgoing ?? []
  const requests =
    inc.length || out.length
      ? section(
          'requests',
          inc
            .map(p =>
              row(
                esc(p.nick),
                `Wants to be friends · ${esc(showCode(p.code))}`,
                `<button type="button" class="btn sm primary" data-fr="accept" data-code="${esc(p.code)}"${busy ? ' disabled' : ''}>Accept</button><button type="button" class="btn sm" data-fr="decline" data-code="${esc(p.code)}"${busy ? ' disabled' : ''}>Decline</button>`,
              ),
            )
            .join('') +
            out
              .map(p =>
                row(
                  esc(p.nick),
                  `Waiting for them to accept · ${esc(showCode(p.code))}`,
                  `<button type="button" class="btn sm" data-fr="cancel" data-code="${esc(p.code)}"${busy ? ' disabled' : ''}>Cancel</button>`,
                ),
              )
              .join(''),
        )
      : ''
  const friends = list?.friends ?? []
  const cards = listError
    ? `<p class="cw-fr-empty cw-fr-err">${esc(listError)}</p>`
    : !list
      ? '<p class="cw-fr-empty">Reading...</p>'
      : friends.length
        ? `<ul class="cw-fr-grid">${friends.map(cardHtml).join('')}</ul>`
        : '<p class="cw-fr-empty">No friends yet. Add one with their code.</p>'
  const online = friends.filter(f => f.online).length
  const off = section(
    'Friends online',
    row(
      'Turn off friends',
      'You show as offline. Erase also deletes your code and everything the server has.',
      `<button type="button" class="btn sm" data-fr="off"${busy ? ' disabled' : ''}>Turn off</button><button type="button" class="btn sm cw-del${armed === 'erase' ? ' is-armed' : ''}" data-fr="erase"${busy ? ' disabled' : ''}>${armed === 'erase' ? 'Click again' : 'Turn off and erase'}</button>`,
    ),
  )
  // the friends come first; your code and adding a friend are below them
  return (
    requests +
    section(`friends${friends.length ? ` · ${online} online` : ''}`, cards, 'cw-first') +
    feedHtml() +
    compareHtml() +
    savesHtml() +
    you +
    add +
    off
  )
}

/** the friends page */
export function friendsHtml(): string {
  const n = note ? `<p class="cw-fr-note${note.error ? ' is-error' : ''}" role="status">${esc(note.text)}</p>` : ''
  let body: string
  if (offlineMode() && view?.enabled) body = `<p class="cw-fr-empty">${esc(STAYING_TEXT)}</p>`
  else if (unreachable && view?.enabled) body = `<p class="cw-fr-empty">${esc(OFFLINE_TEXT)}</p>`
  else if (viewError) body = `<p class="cw-fr-empty cw-fr-err">${esc(viewError)}</p>`
  else if (!view) body = '<p class="cw-fr-empty">Reading...</p>'
  else body = view.enabled ? onHtml() : offHtml()
  return `<div class="settings-shell cw-friends" id="cw-friends">${n}${body}</div>`
}

export function friendsMeta(): string {
  if (!view?.enabled) return 'See what your friends play, compare progress and join their co-op.'
  if (offlineMode()) return 'Paused. Stay offline is on.'
  if (unreachable) return OFFLINE_TEXT
  const friends = list?.friends ?? []
  const playing = friends.filter(f => f.status === 'playing').length
  const inc = list?.incoming.length ?? 0
  const gifts = saves?.inbox.length ?? 0
  const parts = [`${friends.length} ${friends.length === 1 ? 'friend' : 'friends'}`]
  if (playing) parts.push(`${playing} playing`)
  if (inc) parts.push(`${inc} ${inc === 1 ? 'request' : 'requests'}`)
  if (gifts) parts.push(`${gifts} ${gifts === 1 ? 'save' : 'saves'} sent to you`)
  return parts.join(' · ')
}

/** draws the page again, keeping the focused field and its caret */
function redraw(): void {
  hooks?.redrawCoop?.()
  const host = document.getElementById('cw-friends')
  if (!host) return
  const active = document.activeElement as HTMLElement | null
  const focusId = active && host.contains(active) ? active.id || active.dataset.fr + ':' + (active.dataset.code ?? '') : ''
  host.outerHTML = friendsHtml()
  if (!focusId) return
  const fresh = document.getElementById('cw-friends')
  const [fr, code] = focusId.split(':')
  const target =
    (focusId.includes(':') ? fresh?.querySelector<HTMLElement>(`[data-fr="${fr}"]${code ? `[data-code="${code}"]` : ''}`) : document.getElementById(focusId)) ?? null
  if (target && !(target as HTMLButtonElement).disabled) {
    target.focus()
    if (target instanceof HTMLInputElement) target.setSelectionRange(target.value.length, target.value.length)
  }
}

/** called when the friends tab is drawn */
export function friendsShown(): void {
  void (async () => {
    if (!view) await loadView()
    redraw()
    await loadBuilds()
    if (view?.enabled) {
      await loadList()
      if (!lastMe) void beat()
    }
    redraw()
  })()
}

/* ---- clicks ---- */

async function onClick(event: MouseEvent): Promise<void> {
  const button = (event.target as HTMLElement).closest<HTMLButtonElement>('button[data-fr]')
  if (!button || button.disabled || !button.closest('#cw-friends, #cw-mp')) return
  if (offlineMode()) {
    redraw()
    return
  }
  const what = button.dataset.fr!
  const code = button.dataset.code ?? ''
  const key = what === 'remove' ? `remove:${code}` : what === 'send-save' || what === 'coop-send' ? `send:${code}` : what
  coopNote = what === 'coop-send'
  if (what === 'remove' || what === 'erase' || what === 'undo-save') {
    if (armed !== key) {
      armed = key
      redraw()
      return
    }
  }
  if (what === 'send-save' || what === 'coop-send') {
    if (armed !== key) {
      // the first press: read what would go and show it
      try {
        sendPreview = await invoke<SavePreview | null>('online_save_preview')
      } catch {
        sendPreview = null
      }
      if (!sendPreview) {
        armed = ''
        setNote('No story save to send yet', true)
      } else {
        armed = key
        setNote('')
      }
      redraw()
      return
    }
  }
  armed = ''
  switch (what) {
    case 'on':
      await turnOn()
      break
    case 'copy':
      if (view?.code) {
        try {
          await navigator.clipboard.writeText(showCode(view.code))
          setNote('Code copied')
        } catch {
          setNote('Could not copy, select the code instead', true)
        }
      }
      redraw()
      break
    case 'copy-link':
      if (view?.code) {
        try {
          await navigator.clipboard.writeText(inviteLink(view.code))
          setNote('Invite link copied. A friend with Causeway opens it to add you.')
        } catch {
          setNote('Could not copy the link', true)
        }
      }
      redraw()
      break
    case 'nick': {
      const nick = cleanNick(nickDraft)
      if (!nick) {
        setNote('Nickname: 1 to 24 letters, digits or spaces', true)
        redraw()
        break
      }
      await act(async () => {
        view = await invoke<OnlineView>('online_set_nick', { nick })
        setNote('Nickname saved')
      })
      break
    }
    case 'add': {
      const c = cleanCode(codeDraft)
      if (!c) {
        setNote('A friend code is 8 letters and digits', true)
        redraw()
        break
      }
      if (c === view?.code) {
        setNote('That is your own code', true)
        redraw()
        break
      }
      codeDraft = ''
      await friendAction('request', c, 'Request sent')
      break
    }
    case 'accept':
      await friendAction('accept', code, 'You are friends now')
      break
    case 'decline':
      await friendAction('remove', code, 'Declined')
      break
    case 'cancel':
      await friendAction('remove', code, 'Request cancelled')
      break
    case 'remove':
      await friendAction('remove', code, 'Removed')
      break
    case 'compare':
      compareCode = compareCode === code ? '' : code
      if (compareCode && !lastMe) lastMe = await meNow().catch(() => null)
      redraw()
      break
    case 'join': {
      const f = list?.friends.find(x => x.code === code)
      if (!f || !hooks) break
      if (hooks.running()) {
        setNote('Close the game first', true)
      } else {
        // defence in depth: the list may have refreshed since the card was drawn
        await loadBuilds()
        const block = joinBlockText(f, builds)
        if (block) {
          setNote(block, true)
        } else if (await hooks.join(f.coop_invite)) {
          rememberPartner(f)
          if (hooks.launch) {
            busy = true
            redraw()
            try {
              await hooks.launch()
            } finally {
              busy = false
            }
            setNote(`Set to join ${f.nick}.`)
          } else {
            setNote(`Set to join ${f.nick}. Press play.`)
          }
        } else {
          setNote('Could not set co-op. Is it in the usual launcher?', true)
        }
      }
      redraw()
      break
    }
    case 'send-save':
    case 'coop-send': {
      const f = list?.friends.find(x => x.code === code)
      if (!f) break
      if (hooks?.running()) {
        setNote('Close the game first', true)
        redraw()
        break
      }
      await act(async () => {
        await invoke('online_save_send', { code })
        setNote(`Save sent to ${f.nick}. It waits for them 7 days.`)
      })
      break
    }
    case 'use-save': {
      const s = saves?.inbox.find(x => x.id === code)
      if (!s) break
      if (hooks?.running()) {
        setNote('Close the game first', true)
        redraw()
        break
      }
      await act(async () => {
        const used = await invoke<SaveUsed>('online_save_use', { id: code })
        setUndo({ backup: used.backup, nick: s.nick })
        setNote(usedText(used, s.nick))
      })
      break
    }
    case 'decline-save':
      await act(async () => {
        await invoke('online_save_delete', { id: code })
        setNote('Declined')
      })
      break
    case 'unsend-save':
      await act(async () => {
        await invoke('online_save_delete', { id: code })
        setNote('Taken back')
      })
      break
    case 'undo-save': {
      const u = undo
      if (!u) break
      await act(async () => {
        await invoke<string>('restore_saves', { name: u.backup })
        setUndo(null)
        setNote('Your old saves are back. The ones from before are kept in the backups.')
      })
      break
    }
    case 'keep-save':
      setUndo(null)
      setNote('Kept. The old saves stay in the backups.')
      redraw()
      break
    case 'off':
      await act(async () => {
        view = await invoke<OnlineView>('online_disable', { erase: false })
        list = null
        lastMe = null
        setNote('Friends are off')
      })
      break
    case 'erase':
      await act(async () => {
        view = await invoke<OnlineView>('online_disable', { erase: true })
        list = null
        lastMe = null
        nickDraft = ''
        setNote('Erased. Your code and data are gone from the server.')
      })
      break
  }
}

function onInput(event: Event): void {
  const t = event.target as HTMLInputElement
  if (t.dataset.frInput === 'nick') nickDraft = t.value
  else if (t.dataset.frInput === 'code') codeDraft = t.value
}

function onKey(event: KeyboardEvent): void {
  const t = event.target as HTMLInputElement
  if (event.key !== 'Enter' || !t.dataset?.frInput) return
  event.preventDefault()
  const which = t.dataset.frInput === 'code' ? 'add' : view?.enabled ? 'nick' : 'on'
  document.querySelector<HTMLButtonElement>(`#cw-friends button[data-fr="${which}"]`)?.click()
}

/** once, from main(): reads the stored state and starts the heartbeat if friends are on */
export function initFriends(h: FriendsHooks): void {
  if (started) return
  started = true
  hooks = h
  document.addEventListener('click', e => void onClick(e))
  document.addEventListener('input', onInput)
  document.addEventListener('keydown', onKey)
  window.addEventListener('causeway-offline', () => {
    unreachable = false
    if (!offlineMode() && view?.enabled) {
      void beat()
      void loadList()
    }
    redraw()
  })
  void (async () => {
    await loadView()
    lastRunning = h.running()
    if (view?.enabled) {
      void beat()
      void loadList()
    }
    redraw()
  })()
  window.setInterval(tick, 5000)
}

/** "join" from the home's friend card: the same path as the friend card's join button */
export async function joinFriend(code: string): Promise<{ ok: boolean; text: string }> {
  const f = list?.friends.find(x => x.code === code)
  if (!f || !hooks || !f.coop_invite) return { ok: false, text: 'That friend is not hosting now' }
  if (hooks.running()) return { ok: false, text: 'Close the game first' }
  // defence in depth: the list may have refreshed since the card was drawn
  await loadBuilds()
  const block = joinBlockText(f, builds)
  if (block) return { ok: false, text: block }
  if (!(await hooks.join(f.coop_invite))) return { ok: false, text: 'Could not set co-op. Is it in the usual launcher?' }
  rememberPartner(f)
  if (hooks.launch) {
    busy = true
    redraw()
    try {
      await hooks.launch()
    } finally {
      busy = false
    }
    redraw()
    return { ok: true, text: `Set to join ${f.nick}.` }
  }
  return { ok: true, text: `Set to join ${f.nick}. Press play.` }
}

/** what the support report leaves out: your nickname and code, friends' nicknames, codes and invites */
export function friendSecrets(): string[] {
  const out: string[] = []
  if (view) out.push(view.nick, view.code, showCode(view.code))
  for (const f of list?.friends ?? []) out.push(f.nick, f.code, showCode(f.code), f.coop_invite)
  for (const p of [...(list?.incoming ?? []), ...(list?.outgoing ?? [])]) out.push(p.nick, p.code, showCode(p.code))
  return out.filter(Boolean)
}

const PARTNER_KEY = 'causeway.lastPartner'

function rememberPartner(f: FriendCard): void {
  try {
    localStorage.setItem(PARTNER_KEY, JSON.stringify({ code: f.code, nick: f.nick }))
  } catch {
    // only the shortcut is lost
  }
}

/** the friend you last played co-op with, when still a friend */
export function lastPartner(): FriendCard | null {
  try {
    const v = JSON.parse(localStorage.getItem(PARTNER_KEY) ?? 'null')
    return list?.friends.find(f => f.code === v?.code) ?? null
  } catch {
    return null
  }
}
