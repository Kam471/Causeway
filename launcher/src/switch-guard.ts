// Live Pre-Launch Flight-Check & Switch Conflict/Synergy Guard.
// Pure, DOM-free rule engine inspecting active switches and optional GPU info
// to catch silent footguns (with 1-click fix ops) and highlight active synergies.

import type { Op } from './features.ts'
import type { SwitchView } from './types.ts'

export interface GuardHardware {
  gpuName?: string | null
  vramMb?: number | null
}

export type GuardSeverity = 'conflict' | 'warn' | 'info'

export interface GuardFinding {
  id: string
  severity: GuardSeverity
  title: string
  detail: string
  fix?: {
    label: string
    ops: Op[]
  }
}

export interface GuardSynergy {
  id: string
  label: string
  detail: string
}

export interface GuardReport {
  findings: GuardFinding[]
  synergies: GuardSynergy[]
  conflictCount: number
  warnCount: number
}

function unquote(v: string): string {
  return v.trim().replace(/^["']|["']$/g, '').toLowerCase()
}

function mapOf(switches: readonly SwitchView[]): Map<string, SwitchView> {
  const m = new Map<string, SwitchView>()
  for (const s of switches) m.set(s.name, s)
  return m
}

function activeVal(m: Map<string, SwitchView>, name: string): string | null {
  const s = m.get(name)
  if (!s || !s.eff.on) return null
  return unquote(s.eff.val)
}

function isEnabled(m: Map<string, SwitchView>, name: string, defaultOn = false): boolean {
  const s = m.get(name)
  if (!s) return false
  if (!s.eff.on) return defaultOn
  const v = unquote(s.eff.val)
  return v !== '0' && v !== 'off' && v !== 'false' && v !== 'none'
}

export function isRtx50Gpu(name: string | null | undefined): boolean {
  if (!name) return false
  return /\brtx\s*50\d{2}\b/i.test(name)
}

export function evaluateSwitchGuard(
  switches: readonly SwitchView[],
  hw?: GuardHardware | null,
): GuardReport {
  const m = mapOf(switches)
  const findings: GuardFinding[] = []
  const synergies: GuardSynergy[] = []

  const upscaler = activeVal(m, 'LARP_UPSCALER')
  const isDlssRr = upscaler === 'dlss-rr'
  const rrRaw = activeVal(m, 'LARP_RR_RAW')
  const rrRawOn = rrRaw === '1' || rrRaw === 'arm' || rrRaw === 'on' || rrRaw === 'true'
  const rtUltra = activeVal(m, 'LARP_RT_ULTRA')
  const rtUltraOn = rtUltra !== null && rtUltra !== 'off' && rtUltra !== '0' && rtUltra !== 'false' && rtUltra !== 'stock' && rtUltra !== 'keep'
  const dlssPreset = (activeVal(m, 'LARP_DLSS_PRESET') ?? 'm').toUpperCase()
  const dlssReactive = activeVal(m, 'LARP_DLSS_REACTIVE')
  const reactiveOn = dlssReactive === '1' || dlssReactive === 'on' || dlssReactive === 'force' || dlssReactive === 'all'
  const fg = activeVal(m, 'LARP_FRAME_GENERATION')
  const twinSkip = activeVal(m, 'LARP_TWIN_SKIP') === '1'
  const aliasShareOn = isEnabled(m, 'LARP_ALIAS_SHARE', true)
  const avx2CopyOff = activeVal(m, 'LARP_VODKA_AVX2_COPY') === '0'
  const safecopyNtOn = isEnabled(m, 'LARP_SAFECOPY_NT', true)
  const hdrOn = isEnabled(m, 'LARP_HDR', false)
  const hdrAutoOn = isEnabled(m, 'LARP_HDR_AUTO', true)
  const sharpenHdrSafeOn = isEnabled(m, 'LARP_SHARPEN_HDR_SAFE', true)
  const sharpenExplicit = activeVal(m, 'LARP_SHARPENING') ?? activeVal(m, 'LARP_SHARPEN')
  const sharpenStrengthOn = sharpenExplicit !== null && sharpenExplicit !== '0' && sharpenExplicit !== 'off'

  // --- Conflicts & Footguns ---

  if (rrRawOn && !isDlssRr) {
    findings.push({
      id: 'beer-rr-needs-dlss-rr',
      severity: 'conflict',
      title: 'Beer RR requires DLSS Ray Reconstruction',
      detail: 'LARP_RR_RAW=1 strips the stock reflection denoiser and needs LARP_UPSCALER=dlss-rr, otherwise reflections smear and lag during camera turns.',
      fix: {
        label: 'Enable DLSS-RR',
        ops: [{ name: 'LARP_UPSCALER', on: true, val: '"dlss-rr"' }],
      },
    })
  }

  if (rtUltraOn && (isDlssRr || rrRawOn)) {
    findings.push({
      id: 'rt-ultra-rr',
      severity: 'conflict',
      title: 'RT Ultra conflicts with DLSS Ray Reconstruction',
      detail: 'RT Ultra denoiser tuning overrides the stock lighting inputs expected by DLSS-RR / Beer RR.',
      fix: {
        label: 'Disable RT Ultra',
        ops: [{ name: 'LARP_RT_ULTRA', on: false }],
      },
    })
  }

  if (twinSkip && isDlssRr) {
    findings.push({
      id: 'twin-skip-rr',
      severity: 'conflict',
      title: 'Skip depth copies breaks DLSS-RR guides',
      detail: 'LARP_TWIN_SKIP=1 can flicker or invalidate depth guides when Ray Reconstruction is active.',
      fix: {
        label: 'Turn off Skip depth copies',
        ops: [{ name: 'LARP_TWIN_SKIP', on: false }],
      },
    })
  }

  if (aliasShareOn && rrRawOn) {
    findings.push({
      id: 'alias-share-rr-raw',
      severity: 'conflict',
      title: 'Beer RR requires unshared alias pool',
      detail: 'LARP_ALIAS_SHARE=1 overlaps textures that Beer RR raw reflections read concurrently.',
      fix: {
        label: 'Disable alias sharing',
        ops: [{ name: 'LARP_ALIAS_SHARE', on: true, val: '"0"' }],
      },
    })
  }

  if (reactiveOn && (dlssPreset === 'K' || dlssPreset === 'M' || isDlssRr)) {
    const why = isDlssRr
      ? 'DLSS-RR already binds its own reconstruction mask.'
      : `Preset ${dlssPreset} is a Transformer model; Preset F reactive masks are tuned for CNN presets.`
    findings.push({
      id: 'dlss-reactive-mismatch',
      severity: 'warn',
      title: 'DLSS SR reactive mask paired with ' + (isDlssRr ? 'Ray Reconstruction' : `Preset ${dlssPreset}`),
      detail: why,
      fix: {
        label: 'Turn off SR reactive mask',
        ops: [{ name: 'LARP_DLSS_REACTIVE', on: false }],
      },
    })
  }

  if (avx2CopyOff && safecopyNtOn) {
    findings.push({
      id: 'avx2-copy-disables-nt',
      severity: 'warn',
      title: 'AVX2 copies off disables streaming uploads',
      detail: 'LARP_VODKA_AVX2_COPY=0 silently turns off LARP_SAFECOPY_NT non-temporal streaming stores.',
      fix: {
        label: 'Enable AVX2 copies',
        ops: [{ name: 'LARP_VODKA_AVX2_COPY', on: false }],
      },
    })
  }

  if (fg === '4' && hw?.gpuName && !isRtx50Gpu(hw.gpuName)) {
    findings.push({
      id: 'mfg-4x-non-blackwell',
      severity: 'warn',
      title: '4× Frame Generation needs RTX 50 series',
      detail: `Detected ${hw.gpuName}. Hardware 4× MFG is designed for RTX 50xx GPUs; 2× or 3× avoids refusals.`,
      fix: {
        label: 'Switch to 2× FG',
        ops: [{ name: 'LARP_FRAME_GENERATION', on: true, val: '"2"' }],
      },
    })
  }

  if (hdrOn && sharpenHdrSafeOn && sharpenStrengthOn) {
    findings.push({
      id: 'sharpen-hdr-safe',
      severity: 'info',
      title: 'HDR sharpening guard is active',
      detail: 'Explicit sharpening is set while LARP_HDR=1 and LARP_SHARPEN_HDR_SAFE is on, so linear-HDR DLSS output stays unsharpened to avoid bloom halos.',
    })
  }

  if (activeVal(m, 'LARP_COPY_SLABS') === 'verify') {
    findings.push({
      id: 'copy-slabs-verify',
      severity: 'warn',
      title: 'Copy slabs set to verify mode',
      detail: 'LARP_COPY_SLABS="verify" adds sampled zero-check and double-read CPU overhead. Switch to "1" for normal play.',
      fix: {
        label: 'Switch to "1"',
        ops: [{ name: 'LARP_COPY_SLABS', on: true, val: '"1"' }],
      },
    })
  }

  // --- Positive Synergies ---

  if (rrRawOn && isDlssRr && !aliasShareOn) {
    synergies.push({
      id: 'beer-rr-dlss-rr',
      label: 'Beer RR + DLSS-RR',
      detail: 'Raw reflections paired with unshared alias pool and Ray Reconstruction.',
    })
  }

  if (hdrOn && hdrAutoOn && m.has('LARP_HDR_AUTO')) {
    synergies.push({
      id: 'hdr-auto',
      label: 'HDR10 + Auto HDR',
      detail: 'Windows HDR turns on automatically for the game monitor and restores on exit.',
    })
  }

  const fedDirectSwitch = m.get('LARP_FED_DIRECT')
  const fedDirect = activeVal(m, 'LARP_FED_DIRECT')
  const under16Gib = typeof hw?.vramMb === 'number' && hw.vramMb > 0 && hw.vramMb < 16384
  const fedDirectOn = !fedDirectSwitch?.eff.on || fedDirect === 'auto' || fedDirect === 'under16g'
    ? under16Gib
    : fedDirect === 'all' || fedDirect === '1'
  if (m.has('LARP_FED_DIRECT') && m.has('LARP_BUFFER_RADIX') && fedDirectOn && isEnabled(m, 'LARP_BUFFER_RADIX', true)) {
    synergies.push({
      id: 'rebar-radix',
      label: 'ReBAR + Buffer Radix',
      detail: 'Direct-slab uploads paired with lock-free 64 KiB buffer address lookups.',
    })
  }

  const btBufRaw = activeVal(m, 'LARP_DS_BT_BUFFER_MS')
  const btBuf = btBufRaw !== null ? Number(btBufRaw) : 64
  if (
    isEnabled(m, 'LARP_DS_HAPTICS', false) &&
    isEnabled(m, 'LARP_DS_BT_HAPTICS', true) &&
    Number.isFinite(btBuf) &&
    btBuf <= 64
  ) {
    synergies.push({
      id: 'ds-low-latency-bt',
      label: 'DualSense Haptics + Low-Latency BT',
      detail: `Audio haptics enabled with a ${btBuf} ms wireless Bluetooth buffer.`,
    })
  }

  const conflictCount = findings.filter(f => f.severity === 'conflict').length
  const warnCount = findings.filter(f => f.severity === 'warn').length
  return { findings, synergies, conflictCount, warnCount }
}
