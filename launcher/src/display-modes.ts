import { layerBuildNumber } from './layer-changelog.ts'

// The layer has a fixed table. Unsupported desktop modes (including remote
// connections) must not overwrite a working resolution or HUD selection.
export const modes = [
  '3840x2400', '3840x2160', '7680x2160', '5120x2160', '5120x1440', '3840x1080', '3440x1440',
  '2560x1080', '2880x1800', '2560x1600', '2560x1440', '1920x1080', '1664x936', '1280x720',
]
export interface ScreenMode { width: number; height: number; refresh: number }

// Managed releases have a layer number. Only fall back to the v52 script
// marker for private builds that still carry a non-numeric label.
export function supportsWide1080(build: string | undefined, script52: boolean) {
  const layer = layerBuildNumber(build)
  return layer === null ? script52 : layer >= 52
}

export function availableModes(wide1080: boolean) {
  return modes.filter(s => wide1080 || (s !== '3840x1080' && s !== '2560x1080'))
}

export function screenInfo(d: ScreenMode | null, chosen: string): string {
  if (!d?.width || !d.height) return 'Output size on your next start. Leave unset for the game or F10.'
  const size = d.width + '×' + d.height
  const label = 'Primary display ' + size + (d.refresh > 1 ? ' at ' + d.refresh + ' Hz' : '')
  if (!chosen) return label + '. Using the game or F10 setting.'
  const [w, h] = chosen.split('x').map(Number)
  if (!w || !h || !modes.includes(chosen)) return label + '. Check the custom size in Switches.'
  if (Math.abs(w * d.height / (h * d.width) - 1) > 0.035) return label + '. The shapes differ. A remote desktop can change this reading.'
  if (w !== d.width || h !== d.height) return label + '. The output has ' + Math.round(100 * w * h / (d.height * d.width)) + '% of its pixel count.'
  return label + '. The output matches.'
}

export function frameBudget(cap: string, multiplier: string, d: ScreenMode | null) {
  if (!['30', '40', '60'].includes(cap)) return 'Custom frame cap in options.ini'
  const rate = Number(cap)
  const ms = (1000 / rate).toFixed(1) + ' ms per base frame'
  if (!['2', '3', '4'].includes(multiplier)) return ms
  const target = rate * Number(multiplier)
  const max = 'Up to ' + target + ' FPS at ' + multiplier + '×'
  const monitor = d?.refresh && d.refresh > 1 && target > d.refresh + 1 ? ' · primary display ' + d.refresh + ' Hz' : ''
  return ms + ' · ' + max + monitor
}

/** Paired base cap + generation target. No silent change to upscaling,
 * picture settings or the frame-generation provider. */
export function framePairs(upscaler: string, generator: string) {
  if (upscaler === 'off') return []
  const twoOnly = upscaler === 'fsr' || generator === 'fsr'
  return [30, 40, 60].flatMap(base =>
    (twoOnly ? [2] : [2, 3, 4]).map(mult => ({ base, mult, target: base * mult, id: base + 'x' + mult })),
  ).sort((a, b) => a.target - b.target || a.base - b.base)
}
