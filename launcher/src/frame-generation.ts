// The Play row, quick fixes and command palette must agree about both
// script lines. Changing only the generator can leave the Streamline proxy
// on the NGX path. Keep the multiplier and other graphics choices intact.
import type { Op } from './features.ts'
import type { SwitchView } from './types.ts'

export type FramePath = 'streamline' | 'ngx'
export const frameLabels = { streamline: 'Streamline', ngx: 'NGX' } as const

// These are requests from the saved game settings. Only the live log can
// identify what the driver actually picked (a runtime may be missing).
export function savedGenerator(value: string): 'Streamline' | 'NGX' | 'FSR' | 'MVFG' | null {
  switch (value.trim().toLowerCase()) {
    case 'streamline': case '4': return 'Streamline'
    case 'dlss': case '1': return 'NGX'
    case 'fsr': case '2': return 'FSR'
    case 'mvfg': case '3': return 'MVFG'
    default: return null
  }
}

export function generatorNotice(current: FramePath | null, saved: string | undefined): string {
  if (!saved?.trim()) return ''
  const request = savedGenerator(saved)
  if (!request) return 'Check the generator saved in F10.'
  if (request === 'Streamline' && current === 'ngx') return 'F10 requests Streamline but the launcher skips its folder. The layer may fall back to NGX.'
  return `F10 requests ${request}. Your launcher choice is saved separately.`
}

export function warpSource(current: FramePath | null, configured: string, saved?: string): [FramePath | null, string] {
  const request = savedGenerator(saved ?? '')
  if (request === 'FSR' || request === 'MVFG') return [null, request.toLowerCase()]
  if (request === 'NGX') return ['ngx', 'dlss']
  if (request === 'Streamline' && current !== 'ngx') return ['streamline', 'streamline']
  return [current, configured]
}

const GEN = 'LARP_FRAME_GENERATOR'
const DIR = 'LARP_STREAMLINE_DIR'
const stock = /^Join-Path\s+\$bin\s+(['"])streamline\1$/i
const bypass = /^Join-Path\s+\$bin\s+(['"])no-streamline\1$/i

type PathState = {
  current: FramePath | null
  hint: string
  plans: Record<FramePath, Op[] | null>
  blocked: Record<FramePath, string>
}

export function framePaths(
  gen: SwitchView | undefined, dir: SwitchView | undefined, files: boolean | undefined,
): PathState {
  const value = gen?.eff.on ? gen.eff.val.trim().replace(/^(['"])(.*)\1$/, '$2').trim().toLowerCase() : ''
  const folder = dir?.eff.on ? dir.eff.val.trim() : ''
  const pair = !!gen && !!dir
  const line = (re: RegExp) => dir?.lines.find(l => re.test(l.val.trim()))?.val
  const standard = line(stock)
  const incomplete = 'This launch script needs both frame generation settings.'
  const missing = 'Install Streamline in Add-ons to use this path.'
  const blocked = {
    ngx: pair ? '' : incomplete,
    streamline: !pair ? incomplete : !standard ? 'Choose a Streamline folder in All switches.'
      : files === false ? missing : '',
  }
  const plans: PathState['plans'] = {
    streamline: blocked.streamline ? null : [
      { name: GEN, on: true, val: '"streamline"' },
      { name: DIR, on: true, val: standard },
    ],
    ngx: blocked.ngx ? null : [
      { name: GEN, on: false },
      { name: DIR, on: true, val: line(bypass) ?? "Join-Path $bin 'no-streamline'" },
    ],
  }
  let current: FramePath | null = null
  let hint: string
  if (!pair) {
    hint = incomplete
  } else if (value === 'fsr' || value === '2' || value === 'mvfg' || value === '3') {
    const name = value === '2' || value === 'fsr' ? 'FSR' : 'MVFG'
    hint = `${name} selected in All switches`
  } else if ((value === 'streamline' || value === '4') && stock.test(folder)) {
    if (blocked.streamline) hint = blocked.streamline
    else {
      current = 'streamline'
      hint = 'DLSS frame generation with NVIDIA flip metering'
    }
  } else if (['', 'dlss', '1'].includes(value) && bypass.test(folder)) {
    current = 'ngx'
    hint = 'Direct DLSS frame generation on supported RTX cards'
  } else if (!folder && !value) {
    hint = 'Automatic selection based on your GPU'
  } else {
    hint = 'Custom configuration in All switches'
  }
  return { current, hint, plans, blocked }
}

// A launch can leave generation to F10. Describe the condition without
// pretending the switch tells us what the game is doing right now.
export function warpHint(
  current: FramePath | null, gen: string, withFg: string, dll: boolean, on: boolean,
): string {
  const inactive = !dll && on ? 'Missing nvngx_latewarp.dll. ' : ''
  if (/^(0|off|false|no)$/i.test(withFg)) {
    return inactive + 'Configured to run only with frame generation off.'
  }
  const other = current === 'ngx' ? 'NGX' : /^(fsr|2)$/.test(gen) ? 'FSR' : /^(mvfg|3)$/.test(gen) ? 'MVFG' : ''
  if (other) return inactive + `Frame Warp pauses while ${other} generates frames.`
  if (!dll) return on ? 'Inactive. Install nvngx_latewarp.dll in Add-ons.' : 'Reduces camera latency. Requires nvngx_latewarp.dll.'
  return 'Reduces camera latency. Works with Streamline frame generation.'
}
