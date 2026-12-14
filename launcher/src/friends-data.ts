// Friends page words and rules, kept free of the dom and tauri so `node --test` can check them.
// The server is causeway-online (a Cloudflare worker); the calls go through src-tauri/src/online.rs.

export type Presence = 'offline' | 'launcher' | 'playing'

/** a friend as GET /v1/friends gives it */
export interface FriendCard {
  code: string
  nick: string
  online: boolean
  status: Presence
  story_percent: number
  mission: string
  achievements_unlocked: number
  gamerscore: number
  causeway_build: string
  game_build: string
  coop_invite: string
}

export interface Pending {
  code: string
  nick: string
}

export interface FriendsList {
  friends: FriendCard[]
  incoming: Pending[]
  outgoing: Pending[]
}

/** what online.rs keeps about this pc (never the id or secret) */
export interface OnlineView {
  enabled: boolean
  nick: string
  code: string
  configured: boolean
}

/** the heartbeat: online.rs passes only these fields on */
export interface MeFields {
  status: Presence
  story_percent?: number
  mission?: string
  achievements_unlocked: number
  gamerscore: number
  causeway_build?: string
  game_build?: string
  coop_invite: string
}

export const HEARTBEAT_MS = 60_000
/** the friends list is read again this often while the page is open */
export const LIST_MS = 30_000

/** the one line the opt-in shows */
export const SHARED_TEXT =
  'Friends you add see your nickname, if you are online or playing, story % and mission, achievements, gamerscore and builds. No account, nothing else.'

/** "ab cd" -> "ABCD" and so on: what a typed friend code becomes, or null when it can not be one */
export function cleanCode(text: string): string | null {
  const c = text.replace(/[\s-]/g, '').toUpperCase()
  return /^[2-9A-HJ-NP-Z]{8}$/.test(c) ? c : null
}

/** a code shown in two halves, easier to read out: "ABCD-EFGH" */
export function showCode(code: string): string {
  return code.length === 8 ? `${code.slice(0, 4)}-${code.slice(4)}` : code
}

export function cleanNick(text: string): string | null {
  const n = text.trim()
  return /^[\p{L}\p{N}_.\-' ]{1,24}$/u.test(n) ? n : null
}

/** the achievements page keeps its marks in localStorage under this key */
export const ACH_KEY = 'causeway.achievements'

/** unlocked count and gamerscore from the achievements page's stored doc (any shape is survived).
 * `list` is ACHIEVEMENTS (passed in so this file needs no runtime import) */
export function achievementTotals(raw: string | null, list: { id: string; gamerscore: number }[]): { unlocked: number; gamerscore: number } {
  let ids: string[] = []
  try {
    const doc = raw ? JSON.parse(raw) : null
    if (doc && typeof doc === 'object' && doc.unlocked && typeof doc.unlocked === 'object') ids = Object.keys(doc.unlocked)
  } catch {
    ids = []
  }
  const known = list.filter(a => ids.includes(a.id))
  return { unlocked: known.length, gamerscore: known.reduce((n, a) => n + a.gamerscore, 0) }
}

/** the save with the most progress: what the heartbeat calls story % and mission */
export function bestSlot(slots: { mission: string; percent: number }[] | null | undefined): { percent: number; mission: string } | null {
  if (!slots?.length) return null
  const best = slots.reduce((a, b) => (b.percent > a.percent ? b : a))
  return { percent: Math.max(0, Math.min(100, Math.round(best.percent))), mission: best.mission.slice(0, 64) }
}

/** the invite code to share: only while playing and hosting, and only a usable one */
export function inviteToShare(playing: boolean, hosting: boolean, invite: string | null | undefined): string {
  if (!playing || !hosting || !invite) return ''
  const t = invite.trim()
  return t.length <= 200 && /^[!#-&(-;=?-[\]-_a-~]+$/.test(t) ? t : ''
}

export function presenceText(f: Pick<FriendCard, 'status' | 'mission'>): string {
  if (f.status === 'playing') return f.mission ? `Playing · ${f.mission}` : 'Playing'
  if (f.status === 'launcher') return 'In the launcher'
  return 'Offline'
}

/** the dot class of style.css: ok for playing, warn for in the launcher */
export function presenceDot(status: Presence): string {
  return status === 'playing' ? 'ok' : status === 'launcher' ? 'warn' : 'hollow'
}

/** a build id as compared: trimmed, lowercase, undefined when absent, empty or "unknown" */
const normBuild = (v?: string): string | undefined => {
  const t = v?.trim().toLowerCase()
  return !t || t === 'unknown' ? undefined : t
}

/** "build differs" only when both sides know their build (missing, empty or "unknown" fails open) */
export function buildDiffers(mine: string | undefined, theirs: string): boolean {
  const a = normBuild(mine)
  const b = normBuild(theirs)
  return !!a && !!b && a !== b
}

export interface BuildPair {
  causeway_build?: string
  game_build?: string
}

/** why join is blocked by a build mismatch, or null when the friend's build matches ours (or is unknown) */
export function joinBlockText(
  f: Pick<FriendCard, 'nick' | 'causeway_build' | 'game_build'>,
  mine: BuildPair | null | undefined,
): string | null {
  if (buildDiffers(mine?.causeway_build, f.causeway_build)) {
    return `Different Causeway build (${f.causeway_build}). Switch to ${f.nick}'s build first.`
  }
  if (buildDiffers(mine?.game_build, f.game_build)) {
    return `Different game build (${f.game_build}).`
  }
  return null
}

/** the join button: they host a game, ours is not running, and the builds match (or are unknown) */
export function canJoin(f: FriendCard, running: boolean, mine?: BuildPair | null): boolean {
  return f.status === 'playing' && !!f.coop_invite && !running && !joinBlockText(f, mine)
}

export interface CompareRow {
  label: string
  mine: string
  theirs: string
  /** -1 we are ahead, 1 they are, 0 even */
  lead: -1 | 0 | 1
}

export function compareRows(
  me: { story_percent?: number; mission?: string; achievements_unlocked: number; gamerscore: number },
  them: FriendCard,
  total: number,
): CompareRow[] {
  const lead = (a: number, b: number): -1 | 0 | 1 => (a > b ? -1 : a < b ? 1 : 0)
  const story = me.story_percent ?? 0
  return [
    { label: 'Story', mine: `${story}%`, theirs: `${them.story_percent}%`, lead: lead(story, them.story_percent) },
    { label: 'Mission', mine: me.mission || 'No save read', theirs: them.mission || 'None yet', lead: 0 },
    {
      label: 'Achievements',
      mine: `${me.achievements_unlocked}/${total}`,
      theirs: `${them.achievements_unlocked}/${total}`,
      lead: lead(me.achievements_unlocked, them.achievements_unlocked),
    },
    { label: 'Gamerscore', mine: `${me.gamerscore}`, theirs: `${them.gamerscore}`, lead: lead(me.gamerscore, them.gamerscore) },
  ]
}

/** the server's and online.rs's error words, made short for a notice */
export function plainOnlineError(e: unknown): string {
  const t = String((e as { message?: unknown })?.message ?? e ?? '').trim()
  if (!t) return 'Something went wrong'
  const out = t.replace(/[–—]/g, ',').slice(0, 140)
  return out.charAt(0).toUpperCase() + out.slice(1)
}

/* ---- story saves sent between friends ---- */

/** one line of GET /v1/saves/inbox: `code` and `nick` are the sender (inbox) or the receiver (sent) */
export interface SaveItem {
  id: string
  code: string
  nick: string
  size: number
  sha256: string
  mission: string
  percent: number
  slot: string
  created: number
  expires: number
}

export interface SaveInbox {
  inbox: SaveItem[]
  sent: SaveItem[]
}

/** what online_save_preview gives: the story slot "send my save" sends */
export interface SavePreview {
  slot: string
  mission: string
  percent: number
}

/** what online_save_use gives: `backup` is the name "put back my old save" restores */
export interface SaveUsed {
  backup: string
  folder: string
  mission: string
  percent: number
  replaced: boolean
}

const DAY_MS = 24 * 60 * 60 * 1000

/** whole days left, at least 1 while it has not expired */
export function daysLeft(expires: number, now: number): number {
  const left = expires - now
  return left <= 0 ? 0 : Math.max(1, Math.ceil(left / DAY_MS))
}

function expiresText(expires: number, now: number): string {
  const d = daysLeft(expires, now)
  return d === 0 ? 'expired' : `expires in ${d} ${d === 1 ? 'day' : 'days'}`
}

function savePoint(mission: string, percent: number): string {
  const m = mission || 'a story save'
  return `${m}, ${Math.max(0, Math.min(100, Math.round(percent)))}%`
}

/** "bob sent you a save: car service, 42%, expires in 7 days" */
export function inboxLine(s: SaveItem, now: number): string {
  return `${s.nick} sent you a save: ${savePoint(s.mission, s.percent)}, ${expiresText(s.expires, now)}`
}

/** "sent to bob: car service, 42%, expires in 7 days" */
export function sentLine(s: SaveItem, now: number): string {
  return `Sent to ${s.nick}: ${savePoint(s.mission, s.percent)}, ${expiresText(s.expires, now)}`
}

/** the confirm before sending */
export function sendConfirmText(p: SavePreview | null, nick: string): string {
  if (!p) return 'No story save to send yet'
  return `Send ${savePoint(p.mission, p.percent)} to ${nick}?`
}

/** after "use this save" */
export function usedText(u: SaveUsed, nick: string): string {
  const what = `${nick}'s save is in: ${savePoint(u.mission, u.percent)}.`
  return u.replaced ? `${what} it took the place of your ${u.folder.split('~')[0].toLowerCase()}, which is in the backup.` : `${what} your other saves are as they were.`
}

/* ---- the activity feed and the notifications: what changed between two friends list replies ---- */

export type FeedKind = 'online' | 'story' | 'ach' | 'host' | 'request'

export interface FeedItem {
  at: number
  code: string
  nick: string
  kind: FeedKind
  text: string
}

/** the feed is kept in localStorage under this key, newest first, at most FEED_MAX */
export const FEED_KEY = 'causeway.friendFeed'
export const FEED_MAX = 50
/** the kinds the feed shows; the others only notify */
export const FEED_KINDS: FeedKind[] = ['story', 'ach', 'host']
/** the kinds that make a windows notification */
export const NOTIFY_KINDS: FeedKind[] = ['request', 'online', 'host']

/** what happened between `prev` and `next` (nothing on the first reply: no "everyone came online") */
export function diffFriends(prev: FriendsList | null, next: FriendsList, now: number): FeedItem[] {
  if (!prev) return []
  const out: FeedItem[] = []
  const add = (f: { code: string; nick: string }, kind: FeedKind, text: string) => out.push({ at: now, code: f.code, nick: f.nick, kind, text })
  for (const f of next.friends) {
    const p = prev.friends.find(x => x.code === f.code)
    if (!p) continue
    if (p.status === 'offline' && f.status !== 'offline') add(f, 'online', `${f.nick} is online`)
    if (f.story_percent > p.story_percent) add(f, 'story', `${f.nick} reached ${f.story_percent}% story`)
    const d = f.achievements_unlocked - p.achievements_unlocked
    if (d > 0) add(f, 'ach', `${f.nick} unlocked ${d === 1 ? 'an achievement' : `${d} achievements`}`)
    if (!p.coop_invite && f.coop_invite) add(f, 'host', `${f.nick} is hosting co-op`)
  }
  for (const r of next.incoming) {
    if (!prev.incoming.some(x => x.code === r.code)) add(r, 'request', `${r.nick} wants to be friends`)
  }
  return out
}

/** what the heartbeat reply (PUT /v1/me) may carry: a compact friends summary. An older worker sends only {ok} */
export interface HeartbeatReply {
  friends?: { code: string; nick: string; status: Presence; hosting: boolean; story: number; achievements: number }[]
  requests?: Pending[]
}

function str(v: unknown, max = 200): string {
  return typeof v === 'string' ? v.slice(0, max) : ''
}

function count(v: unknown, max: number): number {
  const n = Math.round(Number(v))
  return Number.isFinite(n) ? Math.max(0, Math.min(max, n)) : 0
}

function pendingOf(v: unknown): Pending[] {
  if (!Array.isArray(v)) return []
  return v
    .filter(x => x && typeof x.code === 'string' && typeof x.nick === 'string')
    .map(x => ({ code: str(x.code, 64), nick: str(x.nick, 64) }))
}

/** GET /v1/friends as the page may use it: every field its own type, whatever the server sent.
 * TypeScript types are erased at runtime, so the network reply is checked here before any of it reaches markup. */
export function normalizeFriendsList(raw: unknown): FriendsList {
  const r = (raw && typeof raw === 'object' ? raw : {}) as Record<string, unknown>
  const friends: FriendCard[] = (Array.isArray(r.friends) ? r.friends : [])
    .filter(f => f && typeof f === 'object' && typeof f.code === 'string' && typeof f.nick === 'string')
    .map(f => {
      const status: Presence = f.status === 'launcher' || f.status === 'playing' ? f.status : 'offline'
      return {
        code: str(f.code, 64),
        nick: str(f.nick, 64),
        online: status !== 'offline',
        status,
        story_percent: count(f.story_percent, 100),
        mission: str(f.mission),
        achievements_unlocked: count(f.achievements_unlocked, 100000),
        gamerscore: count(f.gamerscore, 10000000),
        causeway_build: str(f.causeway_build, 64),
        game_build: str(f.game_build, 64),
        coop_invite: str(f.coop_invite, 400),
      }
    })
  return { friends, incoming: pendingOf(r.incoming), outgoing: pendingOf(r.outgoing) }
}

/** the heartbeat reply as a friends list for diffFriends, or null when it has no summary (old worker: no notifications) */
export function listFromHeartbeat(reply: unknown): FriendsList | null {
  const r = reply as HeartbeatReply | null
  if (!r || typeof r !== 'object' || !Array.isArray(r.friends)) return null
  const friends: FriendCard[] = r.friends
    .filter(f => f && typeof f.code === 'string' && typeof f.nick === 'string')
    .map(f => ({
      code: f.code,
      nick: f.nick,
      online: f.status !== 'offline',
      status: f.status === 'launcher' || f.status === 'playing' ? f.status : 'offline',
      story_percent: Number(f.story) || 0,
      mission: '',
      achievements_unlocked: Number(f.achievements) || 0,
      gamerscore: 0,
      causeway_build: '',
      game_build: '',
      coop_invite: f.hosting ? '1' : '',
    }))
  const incoming = Array.isArray(r.requests) ? r.requests.filter(x => x && typeof x.code === 'string' && typeof x.nick === 'string') : []
  return { friends, incoming, outgoing: [] }
}

/** the stored feed, whatever was stored */
export function readFeed(raw: string | null): FeedItem[] {
  try {
    const v = JSON.parse(raw ?? '[]')
    if (!Array.isArray(v)) return []
    return v
      .filter(x => x && typeof x.text === 'string' && typeof x.at === 'number' && FEED_KINDS.includes(x.kind))
      .slice(0, FEED_MAX)
  } catch {
    return []
  }
}

/** new items in front, only the feed's kinds, at most FEED_MAX */
export function mergeFeed(old: FeedItem[], add: FeedItem[]): FeedItem[] {
  const fresh = add.filter(x => FEED_KINDS.includes(x.kind)).sort((a, b) => b.at - a.at)
  return [...fresh, ...old].slice(0, FEED_MAX)
}

/** "2 min ago", "3 h ago", "12-09" */
export function feedWhen(at: number, now: number): string {
  const s = Math.max(0, Math.round((now - at) / 1000))
  if (s < 60) return 'Just now'
  if (s < 3600) return `${Math.round(s / 60)} min ago`
  if (s < 86400) return `${Math.round(s / 3600)} h ago`
  const d = new Date(at)
  return `${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`
}
