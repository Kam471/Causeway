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

// Read-only hints. A concrete launcher or F10 resolution wins over
// VI-Ultrawide's saved preference when the plug-in starts.
export type OutputPlan =
  | { mode: 'automatic' | 'layer' | 'unknown' }
  | { mode: 'manual'; width: number; height: number }
export type OutputHint = { resolution: string; desktop?: { width: number; height: number } | null }

export function widePreview(plan?: OutputPlan, hint?: OutputHint) {
  const setting = hint?.resolution.trim().toLowerCase() ?? ''
  const match = /^(\d{3,4})x(\d{3,4})$/.exec(setting)
  const explicit = setting !== '' && setting !== 'default'
  const layer = explicit || plan?.mode === 'layer'
  const from = match ? { width: Number(match[1]), height: Number(match[2]) }
    : explicit ? undefined : plan?.mode === 'manual' ? plan : hint?.desktop
  const valid = from && Number.isInteger(from.width) && Number.isInteger(from.height) &&
    from.width >= 640 && from.width <= 9999 && from.height >= 360 && from.height <= 9999
  const actual = valid && from.width > from.height && from.width / from.height <= 6
  const w = actual ? from.width : 32, h = actual ? from.height : 9
  const title = actual ? w + ' × ' + h + (match || plan?.mode === 'manual' ? ' preview' : ' desktop preview') : '32∶9 example'
  // An illustrative rectangle must never supply a value to Save.
  const known = !!actual && (!!match || plan?.mode === 'manual' || plan?.mode === 'automatic')
  const preset = (aspect: number) => {
    const ratio = aspect * h / (9 * w)
    return known && ratio >= 0.1 && ratio <= 0.93 ? String(Math.round(ratio * 10000) / 10000) : ''
  }
  const center = preset(16)
  const cinema = preset(21)
  const detail = layer
    ? 'Causeway sets resolution. HUD size stays saved but has no effect. Field of view and safe zone limits still apply.'
    : plan?.mode === 'automatic' ? 'VI-Ultrawide requests the monitor resolution. HUD size applies when it controls the output.'
    : plan?.mode === 'manual' && actual ? 'VI-Ultrawide requests this size. HUD size applies when it controls the output.'
    : 'Check the resolution in uw-options.ini. HUD size only applies when VI-Ultrawide controls the output.'
  return { w, h, title, center, cinema, layer, detail, known }
}

export function horizontalGuide(view: ReturnType<typeof widePreview>, data: Options) {
  const percent = percentage(data, 'safezone_min_x')
  if (!view.known) return 'Example only · choose an output size for width presets'
  const span = Math.round(view.w * percent / 100)
  return `${span} px wide at the lower limit · ${Math.round((view.w - span) / 2)} px per side`
}
