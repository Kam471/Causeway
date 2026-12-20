// The plugin interprets these as ratios, the controls show percentages.
// Preserve the exact text of keys the player didn't touch.
export const uwSliders = {
  safezone_min_x: ['Horizontal limit', 10, 93, 93],
  safezone_min_y: ['Vertical limit', 10, 93, 93],
  fov_scale: ['Field of view', 50, 200, 100],
  hud_scale: ['HUD and menu size', 80, 200, 100],
} as const
export type SliderName = keyof typeof uwSliders
export type Options = Partial<Record<SliderName | 'loading_art', string>>
export function percentage(fields: Options, key: SliderName) {
  const [, lo, hi, standard] = uwSliders[key]
  const n = Number(fields[key]) * 100
  return Number.isFinite(n) && n >= lo && n <= hi ? Math.round(n * 100) / 100 : standard
}
export function adjustments(base: Options, draft: Options): Options {
  const changed: Options = {}
  for (const key of Object.keys(uwSliders) as SliderName[]) {
    // A stored 0.5625 must survive a change to the vertical limit.
    if (draft[key] !== undefined && draft[key] !== (base[key] ?? '')) changed[key] = draft[key]
  }
  if (draft.loading_art && draft.loading_art !== (base.loading_art || 'fit')) changed.loading_art = draft.loading_art
  return changed
}
