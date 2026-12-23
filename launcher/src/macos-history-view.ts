import type { Run } from './macos-history-data.ts'

const fixed = (n: number | undefined | null, unit = '') => n == null ? '—' : n.toFixed(1) + unit
const onOff = (b: boolean | null) => b == null ? '—' : b ? 'On' : 'Off'
const size = (value?: string | null) => value?.replace('x', ' × ') ?? '—'
const ups = {
  game: 'Game', layer: 'Layer', fsrUltraPerformance: 'FSR Ultra Performance', fsrPerformance: 'FSR Performance',
  fsrBalanced: 'FSR Balanced', fsrQuality: 'FSR Quality', fsrUltraQuality: 'FSR Ultra Quality', fsrNative: 'FSR Native',
}

export function elapsed(seconds: number) {
  const minutes = Math.floor(seconds / 60)
  if (!minutes) return seconds + ' s'
  if (minutes < 60) return minutes + ' min ' + seconds % 60 + ' s'
  return Math.floor(minutes / 60) + ' h ' + minutes % 60 + ' min'
}

export function caption(run: Run) {
  const perf = run.sample ? fixed(run.sample.fps, ' FPS') : run.monitoring ? 'No intervals' : 'Monitor off'
  return [elapsed(run.seconds), perf, ...(!run.clean ? ['Check exit'] : [])].join(' · ')
}

export function stamp(run: Run) {
  return new Date(run.at).toLocaleString(undefined, {
    month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit', second: '2-digit',
  })
}

type Row = [string, (r: Run) => string]
export const rows: Row[] = [
  ['Chip', r => r.system.chip ?? '—'],
  ['macOS', r => r.system.os ?? '—'],
  ['Unified memory', r => r.system.memoryMib ? fixed(r.system.memoryMib / 1024, ' GiB') : '—'],
  ['Rendered FPS', r => fixed(r.sample?.fps)],
  ['1% low FPS', r => fixed(r.sample?.low)],
  ['P99 frame time', r => fixed(r.sample?.p99, ' ms')],
  ['Frames over 50 ms', r => r.sample ? r.sample.over50 + ' / ' + r.sample.count : '—'],
  ['Time in sampled frames', r => fixed(r.sample && r.sample.periodMs / 1000, ' s')],
  ['P95 between accepted presents', r => fixed(r.sample?.p95, ' ms')],
  ['Last foreground accepted / s', r => fixed(r.sample?.accepted)],
  ['Foreground readings', r => r.sample ? String(r.sample.reports) : '—'],
  ['Excluded monitor readings', r => r.sample ? String(r.sample.outside) : '—'],
  ['Last foreground output', r => size(r.sample?.output)],
  ['Last foreground window', r => size(r.sample?.window)],
  ['Frame generation target', r => r.sample ? r.sample.provider === 'Off' ? 'Off' : r.sample.provider + ' ' + r.sample.target + '×' : '—'],
  ['Last thermal state', r => r.thermal ?? '—'],
  ['Low Power Mode', r => onOff(r.lowPower)],
  ['Launcher version', r => r.version],
  ['Source revision', r => r.checkout ? r.checkout.slice(0, 12) + (r.modified ? ' · edited' : r.modified === null ? ' · status unknown' : '') : '—'],
  ['Started (local time)', r => new Date(r.at).toLocaleString()],
  ['Wine session length', r => elapsed(r.seconds)],
  ['Wine exit', r => r.clean ? 'Code 0' : 'Error or interrupted'],
  ['Launcher settings', r => r.trial ? 'One-time profile' : 'Current at launch'],
  ['Wine setup', r => r.crossover ? 'CrossOver' : 'Wine'],
  ['D3DMetal profile', r => onOff(r.d3dMetal)],
  ['Frame monitor', r => onOff(r.monitoring)],
  ['Console model', r => r.seriesS ? 'Series S' : 'Series X'],
  ['Frame cap', r => r.frameRate ? r.frameRate + ' FPS' : 'Game'],
  ['Requested resolution', r => r.resolution ? size(r.resolution) : 'Game'],
  ['Window style', r => r.borderless == null ? 'Game' : r.borderless ? 'Borderless' : 'Windowed'],
  ['Final image limit', r => r.d3dMetal && r.presentMax ? r.presentMax + 'p' : 'Off'],
  ['Upscaler', r => ups[r.upscaler]],
  ['Ray tracing', r => r.rayTracing ?? 'Game'],
  ['Ray traversal', r => r.rayWalks === 'requireDxr' ? 'Require DXR' : r.rayWalks === 'software' ? 'Software' : 'Auto'],
  ['Shared memory limits', r => onOff(r.sharedLimits)],
  ['Card budget', r => r.limits ? r.limits.cardMib + ' MiB' : 'Auto'],
  ['Streaming budget', r => r.limits?.streamMib ? r.limits.streamMib + ' MiB' : 'Auto'],
  ['Pipeline workers', r => r.limits ? String(r.limits.workers) : 'Auto'],
]

export function caution(a: Run | undefined, b: Run | undefined): string {
  if (!a) return 'Copy a summary from another Mac and paste it here to inspect it.'
  if (!a.sample || (b && !b.sample)) return 'No foreground intervals for one or both runs. Check the frame monitor in Wine settings.'
  const notes: string[] = []
  if (a.sample.count < 100 || (b?.sample && b.sample.count < 100)) notes.push('1% lows and P99 need 100 frames.')
  if (a.sample.reports < 10 || (b?.sample && b.sample.reports < 10)) notes.push('Fewer than 10 foreground readings.')
  if (b?.sample) {
    const ratio = a.sample.periodMs / b.sample.periodMs
    if (ratio < .8 || ratio > 1.25) notes.push('Sample lengths differ by more than 25%.')
    if (a.version !== b.version || !a.checkout || a.checkout !== b.checkout || a.modified !== false || b.modified !== false) {
      notes.push('Launcher builds differ or are unverified.')
    }
    const settings: (keyof Run)[] = ['frameRate', 'seriesS', 'sharedLimits', 'd3dMetal', 'resolution', 'borderless',
      'presentMax', 'upscaler', 'rayTracing', 'rayWalks', 'crossover']
    if (settings.some(k => a[k] !== b[k]) ||
        a.limits?.cardMib !== b.limits?.cardMib || a.limits?.streamMib !== b.limits?.streamMib ||
        a.limits?.workers !== b.limits?.workers || a.sample.output !== b.sample.output || a.sample.window !== b.sample.window ||
        a.sample.provider !== b.sample.provider || a.sample.target !== b.sample.target) {
      notes.push('Graphics settings or output differ.')
    }
    if (a.thermal !== b.thermal || a.lowPower !== b.lowPower) notes.push('Mac power or thermal readings differ.')
  }
  if (!a.clean || (b && !b.clean)) notes.push('Wine reported an error or interruption.')
  return notes.join(' ') || 'Use the same route and alternate runs with a warm cache. Each result covers only the sampled foreground frames.'
}
