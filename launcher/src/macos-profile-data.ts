import type { Options } from './macos.ts'

// Keep review exhaustive. Adding a setting must also put it on the review
// screen, or deliberately exclude it here and in the native snapshot.
type Launch = Omit<Options, 'backupBeforePlay' | 'upscaler' | 'controls'>
type Controls = Options['controls']

const launchIds = {
  seriesS: 'console-model',
  frameRate: 'rate',
  language: 'language',
  intro: 'intro',
  d3dMetal: 'backend',
  sharedLimits: 'limits',
  legacyMemory: 'wine-memory',
  legacyShaders: 'wine-shaders',
  legacyMesh: 'metal-mesh',
  legacyLink: 'mesh-link',
  legacyReplay: 'mesh-replay',
  legacyWeights: 'mesh-weights',
  legacyTriangle: 'triangle-weights',
  legacyViews: 'metal-views',
  legacyRgb32: 'metal-rgb32',
  legacyQueue: 'metal-queue',
  legacyIndex: 'metal-index',
  library: 'metal-library',
  legacySplitUnknown: 'metal-split-unknown',
  tiles: 'metal-tiles',
  legacyLockRecovery: 'metal-lock-recovery',
  legacyVolume: 'metal-volume',
  legacySize: 'metal-size',
  legacyOffsets: 'metal-offsets',
  legacyGradients: 'metal-gradients',
  legacyGather: 'metal-gather',
  lightCopy: 'metal-light-copy',
  legacyAtomics: 'metal-atomics',
  legacyBallot: 'metal-ballot',
  umax: 'metal-umax',
  legacyStores: 'rosetta-stores',
  applePads: 'apple-pads',
  appleRumble: 'apple-rumble',
  legacyReports: 'wine-reports',
  legacyMonitor: 'wine-monitor',
  stereoMix: 'stereo-mix',
  legacyTls: 'wine-tls',
  legacyZero: 'rosetta-zero',
  legacyClwb: 'rosetta-clwb',
  splitWide: 'rosetta-wide',
  legacyFocus: 'rosetta-focus',
  legacyKeys: 'rosetta-keys',
  legacyScroll: 'rosetta-scroll',
  legacyPressure: 'apple-pressure',
  legacyBudget: 'apple-budget',
  legacyOutput: 'follow-output',
  legacySpatialWait: 'spatial-wait',
  spatialRetry: 'spatial-retry',
  cushion: 'pcm-cushion',
  legacyAvx: 'rosetta-avx',
  legacyTranslator: 'rosetta-translator',
  resolution: 'resolution',
  borderless: 'window-mode',
  rayTracing: 'rays',
  presentMax: 'present-max',
  rayWalks: 'ray-walks',
} satisfies Record<keyof Launch, string>

const controlsIds = {
  layout: 'controls-layout',
  throttle: 'throttle',
  aimSpeed: 'aim-speed',
  vehicleLook: 'vehicle-look',
  mapWheel: 'map-wheel',
  fastSwipe: 'fast-swipe',
  rawThread: 'raw-thread',
  triggerKeys: 'trigger-keys',
  flightMouse: 'flight-mouse',
  menuF6: 'menu-key',
  legacyWheel: 'wheel-release',
  padPoll: 'pad-poll',
  padWake: 'pad-wake',
  deadzone: 'pad-deadzone',
  hidePointer: 'pad-hide',
  padMenu: 'pad-menu',
  tune: 'tune',
  face: 'tune-face',
  vibration: 'tune-vibration',
} satisfies Record<keyof Controls, string>

export type Change = { id: string; before: string; after: string }

function choice(key: string, value: unknown) {
  if (value == null) return ''
  if (key === 'tune') {
    const { left, right, trigger, smooth } = value as NonNullable<Controls['tune']>
    return [left + '% left', right + '% right', trigger + '% triggers',
      smooth ? 'Smooth' : 'Linear'].join(' · ')
  }
  switch (key) {
    case 'seriesS': return value ? 's' : 'x'
    case 'd3dMetal': return value ? 'metal' : 'configured'
    case 'borderless': return value ? 'borderless' : 'window'
    case 'menuF6': return value ? 'f6' : 'f10'
    case 'vibration': return value + '%'
  }
  if (typeof value === 'boolean') return (key.startsWith('legacy') ? !value : value) ? 'On' : 'Off'
  return String(value)
}

export function macChanges(current: Options, saved: Options): Change[] {
  const changes: Change[] = []
  function compare<T extends Launch | Controls>(ids: Record<keyof T, string>, a: T, b: T) {
    for (const key of Object.keys(ids) as (keyof T & string)[]) {
      const before = choice(key, a[key])
      const after = choice(key, b[key])
      if (before !== after) changes.push({ id: ids[key], before, after })
    }
  }
  compare<Launch>(launchIds, current, saved)
  compare<Controls>(controlsIds, current.controls, saved.controls)
  return changes
}
