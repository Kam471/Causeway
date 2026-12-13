// What's new: after the launcher or the installed build changes, a small sheet names the new build
// and the switches that came with it. The ideas follow Kira-Launcher's changelog window
// (realBritakee/Kira-Launcher, GPL-3.0) and VODKA 0.7's release notes (skuza-oss/vodka, GPL-3.0); written anew, and
// read only from this pc (the snapshot), never from the network.
// Pure functions only, so `tests/whatsnew.test.ts` can run them without a window.

export const SEEN_KEY = 'causeway.seen'

/** what the window saw last: the launcher version, the build and the names of the switches */
export interface Seen {
  version: string
  build: string
  names: string[]
}

export interface News {
  /** the build before, when it changed */
  oldBuild: string | null
  /** the launcher version before, when it changed */
  oldVersion: string | null
  /** switch names that were not there last time, in the order of the script */
  added: string[]
}

/** a stored record, or null when there is none or it is broken */
export function readSeen(raw: string | null): Seen | null {
  if (!raw) return null
  try {
    const j = JSON.parse(raw) as Partial<Seen>
    if (typeof j.version !== 'string' || typeof j.build !== 'string' || !Array.isArray(j.names)) return null
    return { version: j.version, build: j.build, names: j.names.filter(n => typeof n === 'string') }
  } catch {
    return null
  }
}

/** what changed since `prev`; null when nothing did, or on the first start (nothing to compare) */
export function newsSince(prev: Seen | null, now: Seen): News | null {
  if (!prev) return null
  const before = new Set(prev.names)
  const added = now.names.filter(n => !before.has(n))
  const oldBuild = prev.build !== now.build ? prev.build : null
  const oldVersion = prev.version !== now.version ? prev.version : null
  if (oldBuild === null && oldVersion === null) return null
  return { oldBuild, oldVersion, added }
}
