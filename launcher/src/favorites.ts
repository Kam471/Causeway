/** A device-local ordered set of names. Values always come from the active launch script. */
export const FAVORITES_KEY = 'causeway.favorites'
const valid = (name: unknown): name is string => typeof name === 'string' && /^LARP_[A-Z0-9_]+$/.test(name)

export function readFavorites(saved: string | null): string[] {
  try {
    const raw: unknown = JSON.parse(saved ?? '[]')
    return Array.isArray(raw) ? [...new Set(raw.filter(valid))] : []
  } catch {
    return []
  }
}

export function toggleFavorite(names: string[], name: string): string[] {
  if (!valid(name)) return names
  return names.includes(name) ? names.filter(n => n !== name) : [...names, name]
}

/** A model refresh must never leave a favorite pointing to a stale switch or value. */
export function favoriteRows<T extends { name: string }>(names: string[], current: T[]): T[] {
  const lookup = new Map(current.map(row => [row.name, row]))
  return names.flatMap(name => lookup.has(name) ? [lookup.get(name)!] : [])
}
