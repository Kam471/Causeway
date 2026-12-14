// Launcher density (Comfort / Compact): a local-only preference, applied as a data attribute
// on <html> and read by causeway.css. No DOM here except the tiny apply helper's store, so
// node --test can check the parsing (tests/recap.test.ts).

export type Density = 'comfort' | 'compact'

export const DENSITY_KEY = 'causeway.density'

/** the stored preference, defaulting to comfort for anything unrecognized */
export function densityFrom(raw: string | null | undefined): Density {
  return raw === 'compact' ? 'compact' : 'comfort'
}

/** the other stop of the toggle */
export function nextDensity(d: Density): Density {
  return d === 'compact' ? 'comfort' : 'compact'
}

/** set <html data-density> so the CSS density rules take hold */
export function applyDensity(d: Density): void {
  document.documentElement.dataset.density = d
}

/** read the stored density (localStorage can throw when storage is unavailable) */
export function storedDensity(): Density {
  try {
    return densityFrom(localStorage.getItem(DENSITY_KEY))
  } catch {
    return 'comfort'
  }
}

/** remember the density; failure just means the choice lasts for this session */
export function rememberDensity(d: Density): void {
  try {
    localStorage.setItem(DENSITY_KEY, d)
  } catch {
    // storage unavailable: the choice lasts for this session
  }
}