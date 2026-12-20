// A session-only settings history. No localStorage, file paths or profile names.
// The launcher may have private switches. Only the settings bridge sees values.
import type { Snapshot, SwitchValue } from './types.ts'

export interface Choices {
  key: string
  pins: Record<string, SwitchValue>
  seriesS: boolean
  intro: boolean
  cap: string
  weather: boolean
}

export type Direction = 'undo' | 'redo'
type Change = { before: Choices; after: Choices; label: string; capOnly: boolean }
type Step = { change: Change; direction: Direction; from: Choices; to: Choices }

export function captureChoices(s?: Snapshot): Choices | null {
  if (!s || s.error || !s.reviewKey) return null
  const pins: Record<string, SwitchValue> = {}
  for (const row of s.switches) {
    if (row.configured ?? row.overridden) pins[row.name] = { on: row.eff.on, val: row.eff.val }
  }
  return { key: s.reviewKey, pins, seriesS: s.seriesS, intro: s.intro, cap: s.frameRate, weather: !!s.weatherOn }
}

export function validProfileCap(fps: string): boolean {
  return ['30', '40', '60'].includes(fps)
}

// A key covers the script, layer, pins and start options. The cap lives in
// options.ini, so compare it too. Only Back to usual can restore weather.
function same(a: Choices, b: Choices): boolean {
  return a.key === b.key && a.cap === b.cap
}

export class ChoiceHistory {
  private past: Change[] = []
  private future: Change[] = []

  clear(): void {
    this.past = []
    this.future = []
  }

  count(direction: Direction): number {
    return direction === 'undo' ? this.past.length : this.future.length
  }

  next(direction: Direction): Step | undefined {
    const redo = direction === 'redo'
    const change = (redo ? this.future : this.past).at(-1)
    if (!change) return
    const { before, after } = change
    return { change, direction, from: redo ? before : after, to: redo ? after : before }
  }

  sync(current: Choices | null): boolean {
    const expected = this.next('undo')?.from ?? this.next('redo')?.from
    if (!current || (expected && !same(expected, current))) {
      this.clear()
      return false
    }
    return true
  }

  record(before: Choices, after: Choices | null, call: string, label: string, paired = false): void {
    this.sync(before)
    if (!after) return this.clear()
    const capOnly = call === 'set_frame_rate'
    if (capOnly && after.key !== before.key) return this.clear()
    if (before.cap !== after.cap && ((!capOnly && !paired && call !== 'apply_profile')
      || !validProfileCap(before.cap) || !validProfileCap(after.cap))) return this.clear()
    // Other operations can race an independent weather toggle. Never make
    // a settings undo also undo that unrelated edit.
    if (call !== 'back_to_daily') before = { ...before, weather: after.weather }
    if (before.weather === after.weather && same(before, after)
      && before.intro === after.intro && before.seriesS === after.seriesS
      && JSON.stringify(before.pins) === JSON.stringify(after.pins)) return
    this.past.push({ before, after, label, capOnly })
    if (this.past.length > 20) this.past.shift()
    this.future = []
  }

  // Advance only on a confirmed write. A partial restore, a replaced
  // profile or an intervening disk change cannot anchor another step.
  confirm(step: Step, actual: Choices | null, skipped: number): boolean {
    const { direction, change, from, to } = step
    if (skipped || !actual || !same(to, actual) || (from.weather !== to.weather && to.weather !== actual.weather)
      || this.next(direction)?.change !== change) {
      this.clear()
      return false
    }
    if (direction === 'redo') {
      this.future.pop()
      this.past.push(change)
    } else {
      this.past.pop()
      this.future.push(change)
    }
    return true
  }
}

export function choiceRequest({ change, from, to }: Step) {
  if (change.capOnly) {
    return { cmd: 'set_frame_rate' as const, args: { expected: from.cap, fps: Number(to.cap) } }
  }
  return {
    cmd: 'apply_settings_code' as const,
    args: {
      expected: from.key, switches: to.pins, seriesS: to.seriesS, intro: to.intro,
      restore: {
        ...(from.cap !== to.cap ? { cap: { expected: from.cap, fps: Number(to.cap) } } : {}),
        ...(from.weather !== to.weather ? { weather: { expected: from.weather, on: to.weather } } : {}),
      },
    },
  }
}
