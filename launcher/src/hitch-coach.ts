// Smart Post-Session "Why Did It Hitch?" Coach.
// Pure TS correlator over SessionRecap, MemoryTrail, SessionPerf and PadReport.
// Ranks the top 1-2 likely culprits with plain-English advice and 1-click hooks.

import type { PadReport } from './controller-status.ts'
import type { SessionRecap } from './recap.ts'

export type CoachConfidence = 'Confirmed' | 'Likely' | 'Watch'

export type CoachActionKind = 'prepare-shaders' | 'check-gpu-apps' | 'open-controls' | 'switch-search'

export interface CoachAction {
  label: string
  kind: CoachActionKind
  target: string
}

export interface CoachCard {
  id: string
  confidence: CoachConfidence
  score: number
  title: string
  detail: string
  action?: CoachAction
}

export interface CoachInput {
  recap: SessionRecap
  pad?: PadReport
  otherVramApps?: number
  copySlabsVerify?: boolean
}

export function diagnoseHitches(input: CoachInput): CoachCard[] {
  const { recap, pad = 'none', otherVramApps = 0, copySlabsVerify = false } = input
  if (!recap.exists) return []

  const cards: CoachCard[] = []
  const tight = recap.memoryTrail?.tightest
  const margin = recap.perf?.lowestMarginMib ?? (tight ? tight.budget - tight.used : null)
  const overBudget = margin !== null && margin < 0
  const nearBudget = margin !== null && margin >= 0 && margin < 512
  const fgRefusals = recap.fgResult39Lines >= 2 || recap.fgResult39Episodes >= 1
  const hitchRate = recap.hitches / Math.max(1, recap.seconds / 300)

  // 1. Confirmed VRAM exhaustion / FG step-down
  if (overBudget || fgRefusals) {
    const overMb = margin !== null && margin < 0 ? Math.abs(Math.round(margin)) : null
    const bits: string[] = []
    if (overMb !== null) bits.push(`VRAM went ${overMb} MiB over the Windows budget`)
    if (recap.fgResult39Episodes > 0) bits.push(`frame generation paused ${recap.fgResult39Episodes}×`)
    else if (recap.fgResult39Lines >= 2) bits.push(`${recap.fgResult39Lines} frame-gen memory refusals logged`)
    cards.push({
      id: 'vram-pressure',
      confidence: 'Confirmed',
      score: 100 + (overMb ? Math.min(30, overMb / 50) : 0),
      title: 'Video memory hit the ceiling',
      detail: `${bits.join(' and ')}. Lower kept mips, try 3× FG, or close GPU-heavy background apps.`,
      action: otherVramApps > 0
        ? { label: 'Check GPU apps', kind: 'check-gpu-apps', target: 'setup' }
        : { label: 'Enable pressure relief', kind: 'switch-search', target: 'LARP_PRESSURE_RELIEF' },
    })
  } else if (nearBudget) {
    cards.push({
      id: 'vram-tight',
      confidence: 'Watch',
      score: 52,
      title: 'VRAM headroom ran thin',
      detail: `Only ${Math.round(margin!)} MiB remained at the tightest point. Spikes during fast driving can cause paging hitches.`,
      action: { label: 'Check GPU apps', kind: 'check-gpu-apps', target: 'setup' },
    })
  }

  // 2. DualSense Bluetooth write failures / stalls
  if (pad === 'retry' || pad === 'lost') {
    cards.push({
      id: 'pad-bt-hitch',
      confidence: pad === 'retry' ? 'Likely' : 'Watch',
      score: pad === 'retry' ? 82 : 48,
      title: pad === 'retry' ? 'Bluetooth DualSense writes stalled' : 'Controller audio output dropped',
      detail: pad === 'retry'
        ? 'Failed wireless actuator reports trigger retry pauses. Raise BT buffer ms or switch to USB.'
        : 'USB audio haptics disconnected mid-session and restarted device probing.',
      action: { label: 'Open DualSense controls', kind: 'open-controls', target: 'input' },
    })
  }

  // 3. Window scaled down / display mismatch causing wasted fillrate
  const win = recap.monitorCoverage?.window
  if (win && win.samples >= 10 && win.scaledDown / win.samples >= 0.5) {
    cards.push({
      id: 'window-scaled-down',
      confidence: 'Likely',
      score: 76,
      title: 'Game rendered larger than its window',
      detail: `In ${win.scaledDown} of ${win.samples} samples the window (${win.last[2]}×${win.last[3]}) was smaller than output (${win.last[0]}×${win.last[1]}).`,
      action: { label: 'Review display settings', kind: 'switch-search', target: 'LARP_RESOLUTION' },
    })
  }

  // 4. Ray Reconstruction fallbacks
  if (recap.rrFallbacks >= 3) {
    cards.push({
      id: 'rr-fallbacks',
      confidence: 'Likely',
      score: 74,
      title: 'Ray Reconstruction fell back repeatedly',
      detail: `${recap.rrFallbacks} fallback switches logged. Holding valid G-buffer guides or disabling Skip depth copies helps.`,
      action: { label: 'Inspect RR switches', kind: 'switch-search', target: 'LARP_RR_' },
    })
  }

  // 5. Severe hitch burst with clean VRAM -> shader compile / cold cache suspect
  if ((recap.longestHitchMs ?? 0) >= 250 && hitchRate >= 2 && !overBudget) {
    cards.push({
      id: 'shader-compile-spike',
      confidence: 'Likely',
      score: 68,
      title: 'Cold shader or pipeline stalls',
      detail: `Longest hitch reached ${Math.round(recap.longestHitchMs!)} ms (${recap.hitches} total) while VRAM stayed within budget.`,
      action: { label: 'Prepare shaders', kind: 'prepare-shaders', target: 'storage' },
    })
  }

  // 6. Single-frame FG stalls in long bursts
  const singleMs = recap.perf?.longestSingleMs ?? 0
  if (singleMs >= 2000 && !fgRefusals) {
    cards.push({
      id: 'fg-single-stall',
      confidence: 'Watch',
      score: 56,
      title: 'Frame generation paused to 1×',
      detail: `Stayed at 1× for up to ${(singleMs / 1000).toFixed(1)} s during play. Try 3× FG or check background overlays.`,
      action: { label: 'Try 3× FG / check FG', kind: 'switch-search', target: 'LARP_FRAME_GENERATION' },
    })
  }

  // 7. Copy slabs verify overhead
  if (copySlabsVerify) {
    cards.push({
      id: 'copy-slabs-verify',
      confidence: 'Watch',
      score: 58,
      title: 'Copy slab verification overhead is on',
      detail: 'LARP_COPY_SLABS="verify" runs sampled zero-check and double-read verification on the CPU. Switching to "1" removes that overhead.',
      action: { label: 'Review copy slabs', kind: 'switch-search', target: 'LARP_COPY_SLABS' },
    })
  }

  // 8. Frequent Streamline continuity / >100 ms gap resets
  const resumeResets = recap.fgResumeResets ?? 0
  const gapResets = recap.fgGapResets ?? 0
  if (resumeResets >= 10 || gapResets >= 5) {
    const counts: string[] = []
    if (resumeResets > 0) counts.push(`${resumeResets} resume reset${resumeResets === 1 ? '' : 's'}`)
    if (gapResets > 0) counts.push(`${gapResets} >100 ms gap reset${gapResets === 1 ? '' : 's'}`)
    cards.push({
      id: 'fg-continuity-resets',
      confidence: 'Watch',
      score: 62,
      title: 'Frequent frame-gen continuity resets',
      detail: `Streamline logged ${counts.join(' and ')} this session. Repeated pauses or frame gaps interrupt generated-frame pacing.`,
      action: { label: 'Check FG switches', kind: 'switch-search', target: 'LARP_SL_RESUME_RESET' },
    })
  }

  // 9. Generic background GPU apps
  if (otherVramApps > 0 && !cards.some(c => c.id === 'vram-pressure' || c.id === 'vram-tight')) {
    cards.push({
      id: 'gpu-apps-present',
      confidence: 'Watch',
      score: 45,
      title: 'Other apps are using video memory',
      detail: `${otherVramApps} background app${otherVramApps === 1 ? ' is' : 's are'} using significant VRAM right now.`,
      action: { label: 'Check GPU apps', kind: 'check-gpu-apps', target: 'setup' },
    })
  }

  return cards.sort((a, b) => b.score - a.score).slice(0, 2)
}
