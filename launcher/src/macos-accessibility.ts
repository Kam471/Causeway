// Stored interface preferences are presentation only. Unknown or older saved
// values fall back to the standard look instead of breaking the window.
export const UI_SCALES = ['default', 'large', 'larger'] as const
export type UiScale = typeof UI_SCALES[number]
export const UI_DENSITIES = ['comfortable', 'compact'] as const
export type UiDensity = typeof UI_DENSITIES[number]
export const UI_MOTIONS = ['system', 'reduce'] as const
export type UiMotion = typeof UI_MOTIONS[number]

function known<T extends string>(values: readonly T[], raw: string | null, fallback: T): T {
  return values.includes(raw as T) ? raw as T : fallback
}

export function uiScale(raw: string | null): UiScale {
  return known(UI_SCALES, raw, 'default')
}

export function uiDensity(raw: string | null): UiDensity {
  return known(UI_DENSITIES, raw, 'comfortable')
}

export function uiMotion(raw: string | null): UiMotion {
  return known(UI_MOTIONS, raw, 'system')
}
