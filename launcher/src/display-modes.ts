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

// The script uses digits, F10 saves the multiplier as a label. Accept
// exactly those forms (including the typographic multiplication sign).
export function requestedFrames(raw: string, upscaler = '', generator = ''): string {
  if (['0', 'off'].includes(upscaler)) return ''
  const count = /^([234])(?:[x×])?$/i.exec(raw.trim())?.[1]
  if (!count) return ''
  return ['fsr', '2'].includes(generator) ? '2' : count
}

export function frameBudget(cap: string, multiplier: string, d: ScreenMode | null, upscaler = '', generator = '') {
  if (!['30', '40', '60'].includes(cap)) return 'Custom frame cap in options.ini'
  const rate = Number(cap)
  const ms = (1000 / rate).toFixed(1) + ' ms per base frame'
  const count = requestedFrames(multiplier, upscaler, generator)
  if (!count) return ms
  const target = rate * Number(count)
  const max = 'Up to ' + target + ' FPS at ' + count + '×'
  const monitor = d?.refresh && d.refresh > 1 && target > d.refresh + 1 ? ' · primary display ' + d.refresh + ' Hz' : ''
  return ms + ' · ' + max + monitor
}

/** Paired base cap + generation target. No silent change to upscaling,
 * picture settings or the frame-generation provider. */
export function framePairs(upscaler: string, generator: string) {
  if (['off', '0'].includes(upscaler)) return []
  // FSR as generator only inserts one frame. The upscaler is
  // independent. Keep the conservative pair list on automatic FSR.
  const twoOnly = ['fsr', '2'].includes(generator) ||
    (['fsr', '2'].includes(upscaler) && !['dlss', 'ngx', 'streamline', '1', '4'].includes(generator))
  return [30, 40, 60].flatMap(base =>
    (twoOnly ? [2] : [2, 3, 4]).map(mult => ({ base, mult, target: base * mult, id: base + 'x' + mult })),
  ).sort((a, b) => a.target - b.target || a.base - b.base)
}

// Numeric values work with older layers too. Named choices mirror F10,
// with two extra numeric stops for the speed and responsive profiles.
export const scaleModes = [
  { name: 'Native', value: '1' }, { name: 'Ultra quality', value: '0.77' },
  { name: 'Quality', value: '0.66666667' }, { name: 'Balanced', value: '0.58' },
  { name: 'Performance', value: '0.5' }, { name: '', value: '0.45' },
  { name: '', value: '0.4' }, { name: 'Ultra performance', value: '0.33333333' },
] as const

export function scaleNumber(raw: string, names = true) {
  const v = raw.trim().toLowerCase()
  const mode = names && v && scaleModes.find(s => s.name.toLowerCase() === v)
  if (mode) return Number(mode.value)
  if (!/^\+?(?:\d+(?:\.\d*)?|\.\d+)(?:e[+-]?\d+)?$/.test(v)) return null
  const value = Number(v)
  return value >= 0.33 && value <= 1 ? value : null
}

export function profilePicture(upscaler: string, value: number | null) {
  const name = upscaler === 'dlss' ? 'DLSS' : upscaler === 'dlss-rr' ? 'DLSS RR' : upscaler === 'fsr' ? 'FSR' : ''
  return name && value ? `${name} · ${Math.round(value * 1000) / 10}% scale` : name
}

export function consoleScale(value: number | null, seriesS: boolean) {
  if (value == null || value < .33 || value > 1 || !Number.isFinite(value)) return null
  // dlss::asked_scale applies the same f32 threshold for all upscalers.
  return seriesS && Math.fround(value) >= Math.fround(.98) ? 2 / 3 : value
}

// Match the GPU path's f32 scale, tile guard and 16-pixel grid. The
// desktop resolution can be a remote display and is never a fallback.
export function renderGrid(output: string, value: number | null, tiles = true) {
  const match = /^(\d{3,5})\s*[x×]\s*(\d{3,5})$/i.exec(output.trim())
  if (!match || value == null || !(value >= .33 && value <= 1)) return null
  const [w, h] = match.slice(1).map(Number)
  if (Math.min(w, h) < 100 || Math.max(w, h) > 16384) return null
  const ask = Math.fround(value)
  const scale = tiles ? Math.min(ask, 4096 / Math.max(w, h)) : ask
  const side = (n: number) => Math.max(1, Math.min(Math.floor(n / 16), Math.floor(n * scale / 16 + .5))) * 16
  const width = side(w)
  const height = side(h)
  return { width, height, limited: scale < ask, percent: Math.round(100 * width * height / (w * h)) }
}
