// These marks are local to the WebView profile. Never attach them to the
// backend's recaps, diagnostic reports, CSV files or shared setup codes.
import type { SessionRecap } from './recap.ts'

export interface SessionMark {
  id: string
  label: string
  hidden: boolean
}

export const SESSION_MARKS = 'causeway.sessionMarks.v1'
export const MARK_LENGTH = 48
const LIMIT = 96

// Timestamp pairs survive the switch from play.log to its archived name.
// A window with no timestamps cannot be distinguished from the next one.
export function markId(r: SessionRecap): string {
  if (!r.exists || !r.started || !r.ended || !Number.isFinite(Date.parse(r.started)) || !Number.isFinite(Date.parse(r.ended))) return ''
  return JSON.stringify([r.started, r.ended])
}

export function markLabel(text: string): string {
  return Array.from(text.replace(/[\u0000-\u001f\u007f\u202a-\u202e\u2066-\u2069]/gu, ' ').replace(/\s+/gu, ' ').trim())
    .slice(0, MARK_LENGTH).join('')
}

export function readMarks(data: string | null): SessionMark[] {
  if (!data || data.length > 100_000) return []
  try {
    const rows: unknown = JSON.parse(data)
    if (!Array.isArray(rows)) return []
    const out: SessionMark[] = []
    for (const r of rows.slice(0, LIMIT)) {
      if (typeof r?.id !== 'string' || !r.id || r.id.length > 160 || out.some(m => m.id === r.id)) continue
      const label = typeof r.label === 'string' ? markLabel(r.label) : ''
      const hidden = r.hidden === true
      if (label || hidden) out.push({ id: r.id, label, hidden })
    }
    return out
  } catch {
    return []
  }
}

export function changeMark(marks: SessionMark[], r: SessionRecap, patch: Partial<Pick<SessionMark, 'label' | 'hidden'>>): SessionMark[] {
  const id = markId(r)
  if (!id) return marks
  const current = marks.find(m => m.id === id)
  const label = markLabel(patch.label ?? current?.label ?? '')
  const hidden = patch.hidden ?? current?.hidden ?? false
  const rest = marks.filter(m => m.id !== id)
  return label || hidden ? [{ id, label, hidden }, ...rest].slice(0, LIMIT) : rest
}

export function restoreHidden(marks: SessionMark[]): SessionMark[] {
  return marks.filter(m => m.label).map(m => ({ ...m, hidden: false }))
}

export function isLiveLog(r: SessionRecap, running: boolean): boolean {
  return running && r.sourceName.trim().toLowerCase() === 'play.log'
}

export function sessionView(sessions: SessionRecap[], marks: SessionMark[], running: boolean) {
  const byId = new Map(marks.map(m => [m.id, m]))
  const mark = (r: SessionRecap) => isLiveLog(r, running) ? undefined : byId.get(markId(r))
  const visible = sessions.filter(r => !mark(r)?.hidden)
  return { visible, hidden: sessions.length - visible.length, label: (r: SessionRecap) => mark(r)?.label ?? '' }
}
