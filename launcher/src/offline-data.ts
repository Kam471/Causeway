// "stay offline": one switch that stops all friends traffic and the update check. Pure functions,
// so `tests/offline.test.ts` can read them without a window.

export const STAY_OFFLINE_KEY = 'causeway.stayOffline'
export const OFFLINE_TEXT = "Offline. Friends come back when you're online"
export const STAYING_TEXT = 'Stay offline is on, so friends are paused. Turn it off in settings.'

/** the stored switch: off unless it says 1 */
export function stayOffline(raw: string | null): boolean {
  return raw === '1'
}

/** friends traffic (heartbeat, list, actions) goes out only when stay offline is off */
export function friendsMayConnect(raw: string | null): boolean {
  return !stayOffline(raw)
}

/** an error from the friends backend that only means "no network / no server" */
export function isUnreachable(e: unknown): boolean {
  const t = String((e as { message?: unknown })?.message ?? e ?? '').toLowerCase()
  return t.includes('no connection to the friends server')
}

/** the line under what's new: the release notes' first line when there is one, else the build text */
export function newsSub(build: string, notesLine: string | null | undefined): string {
  const t = (notesLine ?? '').replace(/\s+/g, ' ').trim()
  if (!t) return build
  return t.length > 90 ? t.slice(0, 87).trimEnd() + '...' : t
}
