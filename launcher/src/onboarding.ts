// The first-run intro: eight short cards shown once (`causeway.onboarded` in local storage).
// Data only, so `tests/onboarding.test.ts` can read it without a window. main.ts draws it in
// the slide-over drawer and rings the rail item named by `nav`.
// Sixth pass (2026-12-13): the flow follows Kira-Launcher's first-start setup (realBritakee/Kira-Launcher,
// GPL-3.0, ui/setup.html and ui/setup.js): the pc checks answer inside their card, and a last
// "you're set" card ends on play. Written anew; no code copied.

import type { icons } from './icons'
import type { Tab } from './types'

export const ONBOARD_KEY = 'causeway.onboarded'

/** a button on a card; main.ts runs it */
export type TourAction = 'check-pc' | 'open-setup' | 'open-settings'

/** what main.ts draws live inside a card: the pc check rows, the auto settings (src/autoset.ts), the missing add-ons (src/addons.ts), or the build and gpu of the last card */
export type TourLive = 'pc' | 'auto' | 'addons' | 'ready'

export interface TourStep {
  id: string
  title: string
  /** one to three short sentences */
  body: string[]
  /** the small picture: icons from icons.ts, drawn in a row */
  art: (keyof typeof icons)[]
  /** the rail item ringed while this card is shown */
  nav: Tab
  action?: { id: TourAction; label: string }
  live?: TourLive
}

export const TOUR_STEPS: TourStep[] = [
  {
    id: 'welcome',
    title: 'welcome to causeway',
    body: [
      'causeway starts the game with your choices.',
      'your choices go into a copy of the usual script, so the usual setup is never changed.',
      'back to usual undoes everything.',
    ],
    art: ['play', 'copy', 'revert'],
    nav: 'play',
  },
  {
    id: 'play',
    title: 'play and quick settings',
    body: [
      'the big play button starts the game.',
      'home keeps the few settings most people change. the rest wait under adjust before you play.',
      'easy shows the basics, advanced shows every switch. ctrl + m swaps them.',
    ],
    art: ['play', 'toggles', 'stack'],
    nav: 'play',
  },
  {
    id: 'pc',
    title: 'pc setup',
    body: [
      'one-click fixes for windows and the graphics driver.',
      'the checks only read. a fix asks windows for permission first.',
    ],
    art: ['wrench', 'shield', 'check'],
    nav: 'setup',
    action: { id: 'check-pc', label: 'check again' },
    live: 'pc',
  },
  {
    id: 'auto',
    title: 'recommended for your pc',
    body: [
      'causeway looked at your graphics card and screen and proposes a few settings.',
      'apply changes only the run copy. back to usual undoes it.',
    ],
    art: ['chip', 'bolt', 'check'],
    nav: 'setup',
    live: 'auto',
  },
  {
    id: 'addons',
    title: 'add-ons',
    body: [
      'the in-game menu and multiplayer need a few extra files.',
      'causeway downloads them from their own release pages and checks each one before it is used.',
    ],
    art: ['stack', 'shield', 'check'],
    nav: 'settings',
    live: 'addons',
  },
  {
    id: 'switches',
    title: 'switches and what they cost',
    body: [
      'each switch has a speed tag and a picture tag: green is cheap, yellow costs a bit, red costs a lot.',
      'right-click a pill to open its details page.',
      'a profile saves a set of switches.',
    ],
    art: ['toggles', 'bolt', 'gem'],
    nav: 'switches',
  },
  {
    id: 'help',
    title: 'if something breaks',
    body: [
      'roll back in settings puts an older build back, and your saves are backed up before every start.',
      'crash help on pc setup explains error codes.',
      'the logs are in the folders menu on the left.',
    ],
    art: ['revert', 'copy', 'console'],
    nav: 'settings',
    action: { id: 'open-settings', label: 'open settings' },
  },
  {
    id: 'ready',
    title: "you're set",
    body: ['this is what starts when you press play.'],
    art: ['check', 'chip', 'play'],
    nav: 'play',
    live: 'ready',
  },
]

/** the card shown after `i` for a key or button press; clamped to the list */
export function tourStep(i: number, step: number): number {
  return Math.max(0, Math.min(TOUR_STEPS.length - 1, i + step))
}
