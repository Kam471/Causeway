import { searchCommands, switchCommand, type CommandItem } from './command.ts'

// The Mac profile provides controls, not a launch.ps1. This allowlist maps
// Windows names to those controls, including choices set by a single menu.
// Keep paths, console output, save slots and file contents out of the index.
export const macKeys: Record<string, string> = {
  backend: 'D3DMETAL', limits: 'PIPELINE_WORKERS', resolution: 'RESOLUTION', 'window-mode': 'FULLSCREEN',
  rays: 'RAY_TRACING', 'backup-before-play': 'APPLE_BACKUP', 'console-model': '', rate: 'FRAME_RATE',
  upscaler: 'UPSCALER UPSCALER_SCALE FSR_PATH', language: 'LANGUAGE', intro: '',
  'apple-pressure': 'APPLE_PRESSURE', 'apple-budget': 'APPLE_BUDGET', 'apple-pads': 'APPLE_PADS',
  'apple-rumble': 'APPLE_RUMBLE', 'stereo-mix': 'WINE_PCM', 'spatial-wait': 'WINE_SPATIAL_WAIT',
  'spatial-retry': 'WINE_SPATIAL_RETRY',
  'follow-output': 'WINE_PCM_FOLLOW', 'pcm-cushion': 'WINE_PCM_BUFFER',
  'controls-layout': 'CONTROLS KEYBOARD BUILTIN_BINDINGS KEYBOARD_DRIVING FLIGHT_KEYS',
  'rosetta-keys': 'ROSETTA_KEYS', 'menu-key': 'MENU_SHORTCUT', throttle: 'GAS_RISE_MS',
  'trigger-keys': 'TRIGGER_KEYS', 'flight-mouse': 'FLIGHT_MOUSE', 'rosetta-scroll': 'ROSETTA_SCROLL',
  'wheel-release': 'WHEEL_RELEASE', 'aim-speed': 'ADS_SENS', 'vehicle-look': 'MOUSE_SENS_VEHICLE',
  'map-wheel': 'MAP_MOUSE', 'fast-swipe': 'MOUSE_SWIPE', 'raw-thread': 'MOUSE_RAW_THREAD',
  'pad-poll': 'PAD_POLL_MS', 'pad-wake': 'PAD_WAKE', 'pad-deadzone': 'PAD_DEADZONE',
  'pad-hide': 'PAD_HIDES_CURSOR', 'pad-menu': 'MENU_PAD', 'pads-settings': 'PAD_TUNE PAD_VIBRATION PAD_FACE',
  'wine-memory': 'WINE_XMEM', 'wine-tls': 'WINE_TLS_UNLOAD', 'wine-shaders': 'WINE_HLSL',
  'wine-monitor': 'FPS_MONITOR', 'wine-reports': 'CRASH_RECORD', 'rosetta-stores': 'ROSETTA_STORES',
  'rosetta-zero': 'ROSETTA_ZERO', 'rosetta-clwb': 'ROSETTA_CLWB', 'rosetta-wide': 'ROSETTA_WIDE',
  'rosetta-focus': 'ROSETTA_FOCUS', 'rosetta-avx': 'ROSETTA_AVX', 'rosetta-translator': 'CROSSARCH_DETECT',
  'metal-mesh': 'METAL_MESH_GUARD', 'mesh-link': 'METAL_MESH_LINK', 'mesh-replay': 'METAL_MESH_REPLAY',
  'mesh-weights': 'METAL_MESH_WEIGHTS', 'triangle-weights': 'METAL_TRIANGLE_WEIGHTS',
  'ray-walks': 'METAL_AUTO_RT SOFT_RT', 'metal-views': 'METAL_VIEW_FILLS', 'metal-rgb32': 'METAL_RGB32',
  'metal-queue': 'METAL_QUEUE_RECOVERY', 'metal-split-unknown': 'METAL_SPLIT_UNKNOWN',
  'metal-tiles': 'METAL_TILES', 'present-max': 'METAL_PRESENT_MAX', 'metal-volume': 'METAL_VOLUME_READS',
  'metal-size': 'METAL_UAV_SIZE', 'metal-offsets': 'METAL_SAMPLE_OFFSETS', 'metal-gradients': 'METAL_GRADIENTS',
  'metal-gather': 'METAL_GATHER',
  'metal-light-copy': 'METAL_LIGHT_COPY', 'metal-atomics': 'METAL_ATOMIC_LOCKS',
  'metal-ballot': 'METAL_LOCK_BALLOT', 'metal-umax': 'METAL_ATOMIC_UMAX', 'metal-lock-recovery': 'METAL_LOCK_RECOVERY',
  'metal-index': 'METAL_SHADER_INDEX', 'metal-library': 'METAL_PIPELINE_LIBRARY',
}

const synonyms: Record<string, string> = {
  'console-model': 'xbox series s x', rate: 'cap fps frames per second 30 40 60',
  'pads-settings': 'calibrate calibration vibration remap buttons triggers sticks',
  'controls-layout': 'keyboard mouse controller gamepad input',
  resolution: 'display screen graphics retina size', 'window-mode': 'borderless fullscreen',
  backend: 'crossover dxvk vkd3d d3dmetal graphics', upscaler: 'fsr scale quality performance native',
  intro: 'skip startup movie', 'menu-key': 'f6 f10 settings shortcut',
  'stereo-mix': 'sound speakers channels', 'apple-pressure': 'ram unified',
}

export function macControls(id: string, title: string, section: string, currentValue: string): CommandItem[] {
  if (!Object.hasOwn(macKeys, id)) return []
  const keys = macKeys[id].split(' ')
  return keys.map(key => {
    const hint = synonyms[id] ?? ''
    const item = key
      ? switchCommand({ name: 'LARP_' + key, label: title, hint, section, currentValue })
      : { kind: 'switch' as const, title, subtitle: [section, currentValue].filter(Boolean).join(' · '), keywords: hint }
    return { ...item, id }
  })
}

export function macResults(index: CommandItem[], query: string, limit = 14) {
  const seen = new Set<string>()
  return searchCommands(index, query, index.length).filter(item => {
    if (seen.has(item.id)) return false
    seen.add(item.id)
    return true
  }).slice(0, Math.max(0, limit))
}
