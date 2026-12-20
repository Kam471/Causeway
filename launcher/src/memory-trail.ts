// Raw, periodic DXGI accounts. Keep them distinct from the monitor's
// per-second foreground data. Nothing here infers a cause for a change.
interface Account {
  used: number
  budget: number
  tracked: number
  free: number
  kept: number
  shared: number
  sharedBudget: number
}
export interface MemoryTrail {
  reports: number
  firstUsed: number
  lastUsed: number
  tightest: Account
}

function valid(v: number): boolean {
  return Number.isSafeInteger(v) && v >= 0 && v <= 4194304
}

export function memoryFacts(t?: MemoryTrail) {
  const c = t?.tightest
  if (!t || !c || !Number.isSafeInteger(t.reports) || t.reports < 1 || t.reports > 4294967295 ||
      ![t.firstUsed, t.lastUsed, c.used, c.budget, c.tracked, c.free, c.kept, c.shared, c.sharedBudget].every(valid) ||
      !c.budget || c.tracked < c.free || (t.reports === 1 && (t.firstUsed !== c.used || t.lastUsed !== c.used))) return null
  const margin = c.budget - c.used
  // The tracked total includes the unused part of layer heaps, and
  // cached texture levels already appear in layer totals.
  return {
    ...c, reports: t.reports, first: t.firstUsed, last: t.lastUsed, margin,
    residual: c.used < c.tracked ? null : c.used - c.tracked,
    change: t.reports > 1 ? t.lastUsed - t.firstUsed : null,
  }
}

const number = (v: number) => v.toLocaleString('en-US')
const mib = (v: number) => number(v) + ' MiB'
const room = (n: number) => n === 0 ? 'At budget' :
  mib(Math.abs(n)) + (n < 0 ? ' over budget' : ' below budget')

export function memoryTrailLine(t?: MemoryTrail): string {
  const c = memoryFacts(t)
  if (!c) return ''
  return `${c.reports} VRAM snapshot${c.reports === 1 ? '' : 's'} · tightest ${number(c.used)} / ${mib(c.budget)} · ${room(c.margin)}` +
    (c.change == null ? '' : ` · first to last ${number(c.first)} → ${mib(c.last)}`)
}

export function memoryTrail(t?: MemoryTrail): string {
  const c = memoryFacts(t)
  if (!c) return ''
  const delta = c.change == null ? '' : (c.change > 0 ? '+' : '') + mib(c.change)
  const row = (label: string, value: string) => `<div><dt>${label}</dt><dd>${value}</dd></div>`
  const shared = c.sharedBudget > 0 ? number(c.shared) + ' / ' + mib(c.sharedBudget) : mib(c.shared)
  const trend = delta ? `<p>First to last · ${number(c.first)} → ${mib(c.last)} (${delta})</p>` : ''
  return `<details class="cw-memory-trail">
    <summary>${c.reports} VRAM snapshot${c.reports === 1 ? '' : 's'} <strong${c.margin < 0 ? ' class="over"' : ''}>${room(c.margin)} at the tightest point</strong></summary>
    ${trend}
    <dl>
      ${row('Local use / Windows budget', number(c.used) + ' / ' + mib(c.budget))}
      ${row('Shared use / budget', shared)}
      ${row('Layer allocations', mib(c.tracked))}
      ${row('Free inside layer heaps', mib(c.free))}
      ${row('Cached texture levels', mib(c.kept))}
      ${row('Outside layer totals', c.residual == null ? 'Unavailable' : '≈ ' + mib(c.residual))}
    </dl>
    <p>Figures are from the snapshot with the least room in the Windows budget. Layer totals include free heap space and cached levels. The difference can include driver allocations.</p>
    <p>Snapshots include loading and background time. They arrive roughly every 30 seconds and on crossing the budget. A rise alone does not establish a leak.</p>
  </details>`
}
