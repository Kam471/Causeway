// Keep setup separate from the once-per-major welcome. The original
// in-place PC checks were inspired by Kira-Launcher (GPL-3.0).
export const ONBOARD_KEY = 'causeway.onboarded'
export const WELCOME_KEY = 'causeway.welcome.v2'
export const STORY_SECONDS = 9
export type TourAction = 'check-pc' | 'open-setup' | 'open-settings'
export type TourLive = 'pc' | 'auto' | 'addons' | 'ready'
export type Scene = 'welcome' | 'play' | 'monitor' | 'updates' | TourLive

export interface TourStep {
  id: Scene
  title: string
  body: string
  live?: TourLive
  action?: { id: TourAction; label: string }
}

export const HIGHLIGHTS: readonly TourStep[] = [
  {
    id: 'welcome',
    title: 'Causeway 2',
    body: 'Pin your favorite settings, track frame times and get updates when you quit.',
  },
  {
    id: 'play',
    title: 'Your setup, one search away.',
    body: 'Press Ctrl+K to find a setting or open a page. Star any switch to keep it in Favorites on Play.',
  },
  {
    id: 'monitor',
    title: 'See where it stutters.',
    body: 'Open FPS monitor to freeze a spike and compare rendered frames with reported output. With layer v46, press F9 twice from Off to see the graph in game.',
  },
  {
    id: 'updates',
    title: 'Updates on your time.',
    body: 'With automatic updates on, Causeway verifies the download and installs it when you quit. The new version opens next time. Change this anytime in Updates.',
  },
]

const SETUP: readonly TourStep[] = [
  {
    id: 'pc', live: 'pc', title: 'Check your PC',
    body: 'These checks only read your setup. You choose which fixes to make.',
    action: { id: 'check-pc', label: 'Check again' },
  },
  {
    id: 'auto', live: 'auto', title: 'Pick your settings',
    body: 'Review suggestions for this graphics card and display. Only the rows you select will change.',
  },
  {
    id: 'addons', live: 'addons', title: 'Choose your add-ons',
    body: 'Install what you need here or come back later in Settings.',
  },
  {
    id: 'ready', live: 'ready', title: 'Ready to go',
    body: 'Return to Play to check your profile or start the game now. The first shader build may take a few minutes.',
  },
]
export const TOUR_STEPS: readonly TourStep[] = [...HIGHLIGHTS, ...SETUP]

export function tourFor(returning: boolean): readonly TourStep[] {
  return returning ? HIGHLIGHTS : TOUR_STEPS
}

export function tourStep(i: number, step: number, length = TOUR_STEPS.length): number {
  return Math.min(length - 1, Math.max(0, i + step))
}
