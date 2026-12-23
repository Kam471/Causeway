import type { GameSection } from './command'

export const LOOK_KEY = 'causeway.playLook'
const names = { lagoon: 'Lagoon', classic: 'Classic', compact: 'Compact' } as const
type Look = keyof typeof names
const lagoon = new URL('./lagoon.webp', import.meta.url).href

export function playLook(raw: string | null): Look {
  return raw === 'classic' || raw === 'compact' ? raw : 'lagoon'
}

export function artFor(look: Look, coastArt: string): string {
  return look === 'lagoon' ? lagoon : look === 'classic' ? coastArt : ''
}

export function lookPicker(look: Look, coastArt: string): string {
  return `<div class="look-picker" role="group" aria-label="Play screen">
    ${(Object.keys(names) as Look[]).map(key => {
      const art = artFor(key, coastArt)
      return `<button type="button" data-action="play-look" data-look-choice="${key}" aria-pressed="${look === key}">
        ${art ? `<img alt="" draggable="false" decoding="async" src="${art}">` : '<span class="look-lines" aria-hidden="true"></span>'}
        <span>${names[key]}</span>
      </button>`
    }).join('')}
  </div>`
}

const sections: Record<GameSection, string> = {
  graphics: '<rect x="2" y="4" width="20" height="13" rx="2"/><path d="M8 21h8m-4-4v4M5 14l4-5 3 3 2-2 4 4"/>',
  input: '<path d="M8 6h8c3 0 4.2 1.4 5 5l1 5c.6 3.1-2.2 4.3-4.3 2.1L15.5 16h-7l-2.2 2.1C4.2 20.3 1.4 19.1 2 16l1-5c.8-3.6 2-5 5-5Z"/><path d="M6 11h4M8 9v4m7-2h.3m2.2-1.8h.3"/>',
  world: '<path d="M2 16h20M5 20h14M3.5 7.5 5 9m14 0 1.5-1.5M12 3v2"/><path d="M6 16a6 6 0 0 1 12 0"/>',
  multiplayer: '<circle cx="9" cy="8" r="4"/><path d="M2 20v-1c0-3 3-5 7-5s7 2 7 5v1m0-16c4.4.5 4.4 7.5 0 8m2.5 3c2 1 3.5 2.2 3.5 5"/>',
  favorites: '<path d="m12 2 3 6.7 7 .9-5.1 5 1.2 7L12 18l-6.1 3.6 1.2-7-5.1-5 7-.9z"/>',
}

export function shortcutIcon(key: GameSection): string {
  return `<svg viewBox="0 0 24 24" width="18" height="18" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.7" fill="none" aria-hidden="true">${sections[key]}</svg>`
}
