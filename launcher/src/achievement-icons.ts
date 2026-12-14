/* achievement badge glyphs, ported from vicestation's src/components/AchievementIcon.tsx
 * (nicknrss, https://github.com/Nicknrss/VIceStation, gpl-3.0). the drawings are vicestation's own simple
 * strokes, not the game's official art; the frame colour follows the tier. the react component is
 * rewritten below as a function that returns an svg string. when the real pictures are cached (see achicons.rs,
 * downloaded at run time from Sumo1433/larp-achievements-icons, never shipped) the badge shows the picture instead. */
import { invoke } from '@tauri-apps/api/core'
import { ACHIEVEMENTS, gameIdOfEntry } from './achievements'
import { STAY_OFFLINE_KEY, stayOffline } from './offline-data'

const c = (cx: number, cy: number, r: number) => `M${cx - r} ${cy}a${r} ${r} 0 1 0 ${2 * r} 0a${r} ${r} 0 1 0 ${-2 * r} 0`
const dot = (x: number, y: number) => `M${x} ${y}h.01`

/** the drawings (viewBox 24x24, stroke) */
const GLYPHS = {
  crown: 'M3 19h18M4 16 3 7l5 4 4-7 4 7 5-4-1 9z',
  fish: `M2 12c3-5 9-6 14 0-5 6-11 5-14 0zM16 12l5-4v8z${dot(7, 11)}`,
  finish: 'M5 21V4h14v9H5M5 4h3.5v3H12V4h3.5v3H19M8.5 7v3H5M12 7v3h3.5V7M15.5 10v3M8.5 10v3H12v-3',
  coffee: 'M4 9h12v6a4 4 0 0 1-4 4H8a4 4 0 0 1-4-4zM16 11h2a2 2 0 0 1 0 4h-2M8 3v3M12 3v3',
  bank: 'M3 10l9-6 9 6M5 10v8M9.7 10v8M14.3 10v8M19 10v8M3 20h18',
  family: `${c(8, 8, 3)}${c(16.5, 10, 2.3)}M3 20c0-3 2-5.5 5-5.5s5 2.5 5 5.5M13.5 20c0-2.5 1.3-4.5 3-4.5s3 2 3 4.5`,
  mic: 'M12 3a3 3 0 0 1 3 3v5a3 3 0 0 1-6 0V6a3 3 0 0 1 3-3zM6 11a6 6 0 0 0 12 0M12 17v4M9 21h6',
  plane: 'M3 13.5 21 8l-2.5 4.5-5.5 1.2-3 5.8H8l1.2-5-6.2-1z',
  snow: 'M12 2v20M3.3 7l17.4 10M20.7 7 3.3 17M9 4l3 2 3-2M9 20l3-2 3 2',
  road: 'M8 3 4 21M16 3l4 18M12 5v2.5M12 10.5v3M12 16.5v3',
  stunt: `M3 20h7l6-6${c(17, 7, 2.5)}M3 14c3-6 8-9 12-8`,
  grid: 'M4 4h7v7H4zM13 4h7v7h-7zM4 13h7v7H4zM13 13h7v7h-7z',
  target: `${c(12, 12, 9)}${c(12, 12, 5)}${dot(12, 12)}`,
  drone: 'M3 5h6M15 5h6M6 5v3M18 5v3M6 8h12v4H6zM10 12l-1.5 3.5M14 12l1.5 3.5',
  joystick: `${c(12, 5, 2)}M12 7v7M5 14h14v5H5z${dot(8.5, 16.5)}`,
  pulse: 'M3 12h4l2-5 3 10 2-5h7',
  boat: 'M3 15h18l-3 5H6zM6 15V9h8l3 6M11 9V4l4 2.5-4 2',
  moto: `${c(6, 17, 3)}${c(18, 17, 3)}M6 17l4-6h5l3 6M10 11 9 8H7M15 11l2-3h2`,
  question: `${c(12, 12, 9)}M9.5 9.5a2.5 2.5 0 1 1 3.5 2.3c-.7.4-1 .9-1 1.7${dot(12, 16.8)}`,
  box: 'M3 8l9-5 9 5v8l-9 5-9-5zM3 8l9 5 9-5M12 13v8M7.5 5.5l9 5',
  vinyl: `${c(12, 12, 9)}${c(12, 12, 2.5)}M12 5.5a6.5 6.5 0 0 1 6.5 6.5`,
  lotus: 'M12 20c-5 0-8-3-8-6 3 0 6 1.3 8 4 2-2.7 5-4 8-4 0 3-3 6-8 6zM12 18c-2.2-3.2-2.2-7.6 0-11.5 2.2 3.9 2.2 8.3 0 11.5z',
  antlers: 'M12 21v-6M12 15l-4-4V6M8 11 4.5 9M12 15l4-4V6M16 11l3.5-2M8 6 6 3.5M16 6l2-2.5',
  cards: 'M9 3h11v15H9zM6 6v15h11M12.5 7.5h4M12.5 10.5h4',
  camera: `M4 7h4l2-3h4l2 3h4v12H4z${c(12, 13, 3.3)}`,
  checklist: 'M3.5 6l1.3 1.3L7 5M3.5 12l1.3 1.3L7 11M3.5 18l1.3 1.3L7 17M10 6h10M10 12h10M10 18h10',
  flame: 'M12 21c-4 0-6.5-3-6.5-6.3 0-4 4-6 4-10.2 3 2 4.5 4.3 4.5 6.5 1-.8 1.5-2 1.5-3.2 2 2 3 4.3 3 6.9 0 3.3-2.5 6.3-6.5 6.3z',
  bag: 'M5 8h14l-1 13H6zM9 8V6.5a3 3 0 0 1 6 0V8',
  car: `M3 16v-4l2.2-5h13.6L21 12v4zM3 16v2.5h3V16M18 16v2.5h3V16M3 12h18${dot(7, 14)}${dot(17, 14)}`,
  crosshair: `${c(12, 12, 7.5)}M12 2v6M12 16v6M2 12h6M16 12h6`,
  takeoff: 'M3 21h18M4.5 16.5l3.5.5 10.5-6.5a1.8 1.8 0 0 0-1.8-3.1L12 10 6.5 8.5 5 9.4l3.5 3L6 14l-2-1-1 .7z',
  tank: 'M3 15h18v4H3zM6 15v-3h10v3M16 13.5h6M9 12V9h4v3',
  diamond: 'M6 4h12l4 5-10 12L2 9zM2 9h20M9 4l3 5 3-5M12 9v12',
  vault: `M3 4h18v16H3z${c(12, 12, 4)}M12 12l2.5-2.5M18.5 9v6`,
  truck: `M2 7h12v10H2zM14 10h5l3 3v4h-8${c(6, 17.5, 2)}${c(17.5, 17.5, 2)}`,
  map: 'M3 6l6-2 6 2 6-2v14l-6 2-6-2-6 2zM9 4v14M15 6v14',
  bug: 'M12 7.5a4 4 0 0 1 4 4V15a4 4 0 0 1-8 0v-3.5a4 4 0 0 1 4-4zM12 7.5V5M9 3.5l1.2 3M15 3.5l-1.2 3M8 12H4M20 12h-4M8 16l-3 2M16 16l3 2M12 11v8',
  cocktail: 'M5 4h14l-7 8zM12 12v8M8 20h8M15 4l3-2.5M8 7.5h8',
  shatter: 'M4 4h16v16H4zM12 4l-2 6 4 3-3 7M4 12l6-2M14 13l6 2',
  pin: 'M12 3a2 2 0 0 1 2 2c0 2-1 3-1 4 2 2 3 5 3 8a4 4 0 0 1-8 0c0-3 1-6 3-8 0-1-1-2-1-4a2 2 0 0 1 2-2zM10.6 8h2.8',
  ball: `${c(12, 12, 9)}${dot(10, 8.5)}${dot(13.5, 8)}${dot(12.5, 11)}`,
  heart: 'M12 20s-7.5-4.6-7.5-10.2A4 4 0 0 1 12 7.4a4 4 0 0 1 7.5 2.4C19.5 15.4 12 20 12 20z',
  fork: 'M12 21v-8M12 13 6 4M12 13l6-9M6 4H3M6 4v3M18 4h3M18 4v3',
  dice: `M4 4h16v16H4z${dot(8.5, 8.5)}${dot(15.5, 15.5)}${dot(12, 12)}${dot(15.5, 8.5)}${dot(8.5, 15.5)}`,
  ufo: 'M3 13.5c0-2 4-3.5 9-3.5s9 1.5 9 3.5-4 3.5-9 3.5-9-1.5-9-3.5zM7.5 10.5a4.5 4.5 0 0 1 9 0M6.5 20.5l1.5-3.5M17.5 20.5 16 17M12 21v-4',
  bill: `M3 7h18v10H3z${c(12, 12, 2.5)}M6 10v4M18 10v4`,
  card: 'M3 6h18v12H3zM3 10h18M7 14.5h4',
  garage: 'M3 10l9-6 9 6v10H3zM7 20v-7h10v7M7 15.5h10M7 18h10',
  scooter: `${c(5.5, 18, 2)}${c(18.5, 18, 2)}M5.5 18h10l3-10h2.5M14.5 8H19`,
  chapter: 'M6 3h12v18l-6-4-6 4z',
} as const
type Glyph = keyof typeof GLYPHS

const ICONS: Record<string, Glyph> = {
  'vice-got-a-price': 'crown',
  'just-like-paradise': 'fish',
  'paradise-lost': 'chapter',
  't-s-ass-drug-money': 'chapter',
  'vice-city-baby': 'chapter',
  'top-of-the-world-ma': 'chapter',
  'you-gotta-know-when-to-get-off': 'finish',
  trust: 'coffee',
  'break-the-bank': 'bank',
  'family-matters': 'family',
  dwnfall: 'mic',
  'hi-jacked': 'plane',
  'snow-storm': 'snow',
  'a-long-road': 'road',
  'cunning-stunts': 'stunt',
  'master-of-none': 'grid',
  'the-shootist': 'target',
  'top-fun': 'drone',
  'earn-cash-not-kudos': 'finish',
  'baited-my-tackle': 'fish',
  'stick-fiddler': 'joystick',
  'road-to-rehabilitation': 'pulse',
  'this-was-no-boat-accident': 'boat',
  'the-lone-rider': 'moto',
  'strangers-freaks': 'question',
  'supply-demand': 'box',
  'spin-on-this': 'vinyl',
  'positive-mental-attitude': 'lotus',
  'fair-game': 'antlers',
  'dont-touch-my-deck': 'cards',
  'you-wainker': 'camera',
  'one-last-thing': 'checklist',
  'hot-together': 'flame',
  'retail-therapy': 'bag',
  'whip-it-good': 'car',
  gunslinger: 'crosshair',
  'catch-me-if-you-can': 'takeoff',
  'challenging-tank': 'tank',
  sneakthief: 'diamond',
  'maximum-withdrawal': 'vault',
  'a-classic-blitz-play': 'truck',
  'the-goodtime-state': 'map',
  'pest-control': 'bug',
  'in-the-beginning': 'cocktail',
  'capital-offense': 'shatter',
  'lets-go-bowling': 'pin',
  'personal-best': 'heart',
  'actions-speak-louder': 'fork',
  'bad-luck-i-guess': 'dice',
  'the-truth-is-out-there': 'ufo',
  'ten-pin': 'ball',
  'dime-on-the-dollar': 'bill',
  'treat-yo-self': 'card',
  'little-boxes': 'garage',
  'on-the-spot': 'scooter',
}

/** the chapter number, drawn inside the marker */
const CHAPTER: Record<string, string> = { 'paradise-lost': '1', 't-s-ass-drug-money': '2', 'vice-city-baby': '3', 'top-of-the-world-ma': '4' }
const TIER = new Map(ACHIEVEMENTS.map(a => [a.id, a.tier]))
const TROPHY = 'M8 4h8v5a4 4 0 0 1-8 0V4ZM8 6H5a3 3 0 0 0 3 4M16 6h3a3 3 0 0 1-3 4M12 13v4M9 20h6'

/* ---------- the real pictures (data: urls from the `achievement_icons` command) ---------- */

const PICS_KEY = 'causeway.achievements.pictures'
const pictures = new Map<number, string>()
let loading = false
let lastTry = 0

/** the "achievement pictures" setting: on unless the user turned it off */
export function picturesOn(): boolean {
  try {
    return localStorage.getItem(PICS_KEY) !== '0'
  } catch {
    return true
  }
}

export function setPicturesOn(on: boolean): void {
  lastTry = 0
  try {
    localStorage.setItem(PICS_KEY, on ? '1' : '0')
  } catch {
    /* this session only */
  }
}

/** the picture of an entry, or undefined when the setting is off or it is not cached */
function pictureOf(id: string): string | undefined {
  if (!picturesOn()) return undefined
  const n = gameIdOfEntry(id)
  return n === undefined ? undefined : pictures.get(n)
}

const IMG_STYLE = 'width:100%;height:100%;border-radius:50%;object-fit:cover;display:block'

/** swaps the badge of every drawn entry for its picture, in place (no page redraw needed) */
function applyPictures(): void {
  if (typeof document === 'undefined') return
  for (const el of document.querySelectorAll<HTMLElement>('.ach-glyph[data-ach-slug]')) {
    const src = pictureOf(el.dataset.achSlug ?? '')
    if (!src || el.querySelector('img')) continue
    el.classList.add('ach-pic')
    el.querySelector('svg')?.replaceWith(pictureEl(src, el.classList.contains('locked')))
  }
}

function pictureEl(src: string, locked: boolean): HTMLImageElement {
  const img = document.createElement('img')
  img.alt = ''
  img.draggable = false
  img.src = src
  img.style.cssText = IMG_STYLE + (locked ? ';filter:grayscale(1) brightness(.6)' : '')
  return img
}

/** loads the cached pictures, and downloads the missing ones when the setting is on. never throws, never waits:
 * the badges are swapped in place when it is done. an older causeway.exe has no such command: drawn badges stay. */
function offlineNow(): boolean {
  try {
    return stayOffline(localStorage.getItem(STAY_OFFLINE_KEY))
  } catch {
    return false
  }
}

export function ensurePictures(): void {
  if (loading || !picturesOn() || pictures.size >= 54 || Date.now() - lastTry < 60_000) return
  loading = true
  lastTry = Date.now()
  // stay offline: cached pictures are still shown, only the download of missing ones is skipped
  invoke<Record<string, string>>('achievement_icons', { download: !offlineNow() })
    .then(got => {
      for (const [k, v] of Object.entries(got ?? {})) if (/^\d{1,3}$/.test(k) && typeof v === 'string' && v.startsWith('data:image/png;base64,')) pictures.set(Number(k), v)
      applyPictures()
    })
    .catch(() => {})
    .finally(() => {
      loading = false
    })
}

/** the badge of one achievement; `secret` draws a question mark so a hidden entry gives nothing away */
export function achievementIcon(id: string, opts: { locked?: boolean; secret?: boolean } = {}): string {
  const glyph: Glyph | undefined = opts.secret ? 'question' : ICONS[id]
  const tier = TIER.get(id) ?? 'bronze'
  const chapter = !opts.secret && CHAPTER[id]
  const pic = opts.secret ? undefined : pictureOf(id)
  if (pic) {
    return `<span class="ach-glyph ach-pic tier-${tier}${opts.locked ? ' locked' : ''}" data-ach-slug="${id}" aria-hidden="true"><img src="${pic}" alt="" draggable="false" style="${IMG_STYLE}${opts.locked ? ';filter:grayscale(1) brightness(.6)' : ''}"></span>`
  }
  return `<span class="ach-glyph tier-${tier}${opts.locked ? ' locked' : ''}"${opts.secret ? '' : ` data-ach-slug="${id}"`} aria-hidden="true"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="${glyph ? GLYPHS[glyph] : TROPHY}"/>${
    chapter ? `<text x="12" y="13.2" text-anchor="middle" font-size="8" font-weight="700" fill="currentColor" stroke="none">${chapter}</text>` : ''
  }</svg></span>`
}
