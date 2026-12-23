// Live Stacked VRAM Headroom estimator.
// Pure TS model over detected GPU VRAM + active switches so players immediately
// see how resolution, upscaler scale, RT/Beer RR, Frame Generation and kept mips
// fit into the card's budget before launching.

import type { SwitchView } from './types.ts'

export type VramStatus = 'ok' | 'tight' | 'over'

export interface VramSegment {
  id: 'base' | 'rtRr' | 'fg' | 'keptMips' | 'free'
  label: string
  gb: number
  pct: number
}

export interface VramBudgetHw {
  width?: number | null
  height?: number | null
}

export interface VramBudget {
  budgetGb: number
  detected: boolean
  baseGb: number
  rtRrGb: number
  fgGb: number
  keptMipsGb: number
  copySlabsMb: number
  directSlabMb: number
  usedGb: number
  freeGb: number
  status: VramStatus
  segments: VramSegment[]
}

function unquote(v: string): string {
  return v.trim().replace(/^["']|["']$/g, '').toLowerCase()
}

function switchMap(switches: readonly SwitchView[]): Map<string, SwitchView> {
  const m = new Map<string, SwitchView>()
  for (const s of switches) m.set(s.name, s)
  return m
}

function effVal(m: Map<string, SwitchView>, name: string): string | null {
  const s = m.get(name)
  if (!s || !s.eff.on) return null
  return unquote(s.eff.val)
}

function validRes(w: number | null | undefined, h: number | null | undefined): { w: number; h: number } | null {
  if (typeof w !== 'number' || typeof h !== 'number') return null
  if (!Number.isFinite(w) || !Number.isFinite(h) || w < 640 || h < 360) return null
  return { w, h }
}

function parseResolution(raw: string | null, fallback?: VramBudgetHw | null): { w: number; h: number } {
  const fb = validRes(fallback?.width, fallback?.height) ?? { w: 2560, h: 1440 }
  if (!raw) return fb
  const match = /^(\d{3,5})\s*[x×]\s*(\d{3,5})$/.exec(raw)
  if (!match) return fb
  return validRes(Number(match[1]), Number(match[2])) ?? fb
}

function round2(n: number): number {
  return Math.round(n * 100) / 100
}

export function estimateVramBudget(
  switches: readonly SwitchView[],
  vramMb?: number | null,
  hw?: VramBudgetHw | null,
): VramBudget {
  const detected = typeof vramMb === 'number' && Number.isFinite(vramMb) && vramMb >= 1024
  // Conservative usable Windows DXGI local budget (~92% of physical VRAM)
  const rawGb = detected ? vramMb! / 1024 : 16
  const budgetGb = round2(Math.max(4, rawGb * 0.92))

  const m = switchMap(switches)
  const { w, h } = parseResolution(effVal(m, 'LARP_RESOLUTION'), hw)
  const outputMp = (w * h) / (1920 * 1080) // relative to 1080p

  const scaleRaw = Number(effVal(m, 'LARP_UPSCALER_SCALE') ?? '0.67')
  const scale = Number.isFinite(scaleRaw) ? Math.min(1.5, Math.max(0.33, scaleRaw)) : 0.67
  const internalMp = outputMp * scale * scale

  // Card copy-slab pool (default 1024 MiB) + directslab uploads (64 MiB when active under 16 GiB)
  const copySlabsMode = effVal(m, 'LARP_COPY_SLABS')
  const copySlabsOff = copySlabsMode === '0' || copySlabsMode === 'off'
  const copySlabsCardRaw = effVal(m, 'LARP_COPY_SLABS_CARD_MB')
  const copySlabsCardParsed = copySlabsCardRaw !== null ? Number(copySlabsCardRaw) : NaN
  const copySlabsMb = copySlabsOff
    ? 0
    : Number.isFinite(copySlabsCardParsed) && copySlabsCardParsed >= 0
      ? Math.min(8192, copySlabsCardParsed)
      : 1024
  const fedDirectSwitch = m.get('LARP_FED_DIRECT')
  const fedDirectVal = effVal(m, 'LARP_FED_DIRECT')
  const under16Gib = detected ? vramMb! < 16384 : false
  const directSlabActive = !fedDirectSwitch?.eff.on || fedDirectVal === 'auto' || fedDirectVal === 'under16g'
    ? under16Gib
    : fedDirectVal === 'all' || fedDirectVal === '1'
  const directSlabMb = directSlabActive ? 64 : 0
  const slabsGb = (copySlabsMb + directSlabMb) / 1024

  const aliasShareOff = effVal(m, 'LARP_ALIAS_SHARE') === '0'
  // Base game + textures + render targets + copy/direct slabs
  const baseGb = round2(4.4 + outputMp * 0.75 + internalMp * 1.15 + (aliasShareOff ? 0.55 : 0) + slabsGb)

  // Ray tracing + Beer RR / DLSS-RR buffers
  const rtMode = effVal(m, 'LARP_RAY_TRACING')
  const rtPreset = effVal(m, 'LARP_RT_PRESET')
  const upscaler = effVal(m, 'LARP_UPSCALER')
  const rrRaw = effVal(m, 'LARP_RR_RAW')
  const rrRawOn = rrRaw === '1' || rrRaw === 'arm' || rrRaw === 'on' || rrRaw === 'true'
  const rtOff = rtMode === 'off' || rtMode === '0' || rtMode === 'none'
  let rtRrGb = rtOff ? 0.25 : 1.05
  if (!rtOff && (rtMode === 'full' || rtPreset === 'high' || rtPreset === 'ultra')) rtRrGb += 0.55
  if (!rtOff && rtPreset === 'ultra') rtRrGb += 0.35
  if (upscaler === 'dlss-rr') rtRrGb += 0.6 + outputMp * 0.12
  if (rrRawOn) rtRrGb += 0.45
  rtRrGb = round2(rtRrGb)

  // Frame Generation swapchain/optical-flow/history buffers
  const fgRaw = Number(effVal(m, 'LARP_FRAME_GENERATION') ?? '0')
  const fgMult = Number.isFinite(fgRaw) ? Math.max(0, Math.min(6, Math.round(fgRaw))) : 0
  const fgGb = fgMult >= 2
    ? round2(0.55 + (fgMult - 2) * 0.22 + outputMp * 0.22)
    : 0

  // Kept texture mips pool
  const keptRaw = m.get('LARP_KEPT_MIPS_MB')
  let keptMipsMb = 0
  if (keptRaw?.eff.on) {
    const parsed = Number(unquote(keptRaw.eff.val))
    if (Number.isFinite(parsed) && parsed > 0) keptMipsMb = parsed
  } else if (keptRaw) {
    // Unset default caps gently based on card size
    keptMipsMb = rawGb >= 20 ? 1024 : rawGb >= 14 ? 512 : 256
  }
  const keptMipsGb = round2(Math.min(8192, keptMipsMb) / 1024)

  const usedGb = round2(baseGb + rtRrGb + fgGb + keptMipsGb)
  const freeGb = round2(Math.max(0, budgetGb - usedGb))
  const ratio = usedGb / budgetGb
  const status: VramStatus = ratio > 1.0 ? 'over' : ratio >= 0.85 ? 'tight' : 'ok'

  const denom = Math.max(budgetGb, usedGb)
  const pct = (gb: number) => Math.round((gb / denom) * 1000) / 10

  const segments: VramSegment[] = [
    { id: 'base', label: 'Base & targets', gb: baseGb, pct: pct(baseGb) },
    { id: 'rtRr', label: 'RT & RR', gb: rtRrGb, pct: pct(rtRrGb) },
    { id: 'fg', label: 'Frame Gen', gb: fgGb, pct: pct(fgGb) },
    { id: 'keptMips', label: 'Kept mips', gb: keptMipsGb, pct: pct(keptMipsGb) },
    { id: 'free', label: 'Headroom', gb: freeGb, pct: pct(freeGb) },
  ]

  return {
    budgetGb,
    detected,
    baseGb,
    rtRrGb,
    fgGb,
    keptMipsGb,
    copySlabsMb,
    directSlabMb,
    usedGb,
    freeGb,
    status,
    segments,
  }
}
