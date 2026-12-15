// Data and words for the add-ons, the game file check and the self-update: no window, no tauri,
// so `tests/addons.test.ts` can read them. src/addons.ts draws them.

export type AddonStatus = 'installed' | 'missing' | 'update' | 'waiting-for-hash' | 'by-game'

/** one row of `addons_list` (deps.rs DepView) */
export interface Addon {
  id: string
  name: string
  why: string
  size: number
  status: AddonStatus
  needed: boolean
  /** nothing ever requires it: shown in settings, never in the intro check (deps.rs `optional`) */
  optional?: boolean
  byGame: boolean
  /** it has a remove button: installed, and its own files are listed (deps.rs `uninstall`) */
  removable?: boolean
}

/** gamefiles.rs Report */
export interface GameReport {
  build: string
  gameDir: string
  full: boolean
  checked: number
  ok: boolean
  differ: { path: string; why: string }[]
  message: string
}

/** update.rs UpdateInfo */
export interface UpdateInfo {
  current: string
  latest: string | null
  available: boolean
  tag: string
  setupName: string
  setupSize: number
  note: string | null
  /** the first line of the release notes, when the release has some */
  notesLine?: string | null
}

export const UPDATE_AUTO_KEY = 'causeway.update.auto'
export const UPDATE_LAST_KEY = 'causeway.update.last'
const DAY_MS = 24 * 60 * 60 * 1000

export const STATUS_TEXT: Record<AddonStatus, string> = {
  installed: 'Installed',
  missing: 'Missing',
  update: 'Update',
  'waiting-for-hash': 'Waiting for a verified hash',
  'by-game': 'Fetched by the game',
}

/** 3768827 -> "3.6 MB" */
export function formatSize(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return ''
  if (bytes < 1024 * 1024) return `${Math.max(1, Math.round(bytes / 1024))} KB`
  const mb = bytes / (1024 * 1024)
  if (mb < 1024) return `${mb < 10 ? mb.toFixed(1) : Math.round(mb)} MB`
  return `${(mb / 1024).toFixed(1)} GB`
}

/** 0 to 100, or null while the size is not known */
export function percent(done: number, total: number): number | null {
  if (!total || total <= 0) return null
  return Math.max(0, Math.min(100, Math.round((done / total) * 100)))
}

/** a row gets a download button: missing or update, with a verified hash, not the game's own */
export function canInstall(a: Addon): boolean {
  return !a.byGame && (a.status === 'missing' || a.status === 'update')
}

/** a row gets a remove button: installed (or an update waits) and its files are listed */
export function canRemove(a: Addon): boolean {
  return !!a.removable && !a.byGame && (a.status === 'installed' || a.status === 'update')
}

/** what the one onboarding button installs, in manifest order (vise before native settings) */
export function missingNeeded(list: Addon[]): Addon[] {
  return list.filter(a => a.needed && canInstall(a))
}

/** the automatic check: on unless turned off or stay offline is on, at most once a day */
export function shouldAutoCheck(auto: string | null, last: string | null, now: number, offline: string | null = null): boolean {
  if (offline === '1' || auto === '0') return false
  const at = Number(last)
  if (!last || !Number.isFinite(at)) return true
  return now - at >= DAY_MS || at > now
}

/** errors from the backend, as one short line that starts with a capital */
export function plainError(error: unknown): string {
  const text = String(error instanceof Error ? error.message : error ?? 'Something went wrong')
  const line = text.split('\n')[0].replace(/\s*[–—]\s*/g, ', ').trim()
  const short = (line || 'Something went wrong').slice(0, 160)
  return short.charAt(0).toUpperCase() + short.slice(1)
}
