import { featureOf, GROUPS } from './features.ts'
import type { SwitchView } from './types.ts'

// The backend returns new objects on every edit. Let old entries disappear with
// their snapshot, including any script values used to build the search text.
function indexSwitch(s: SwitchView, added: boolean | undefined) {
  const f = featureOf(s, added)
  const groups = GROUPS.filter(g => g.id === f.group).map(g => g.label)
  const text = [f.label, f.hint, ...groups, f.isNew ? 'new' : '', s.name, s.note, ...s.lines.map(l => l.val)]
  return { s, f, added, text: text.join(' ').toLowerCase() }
}

type Row = ReturnType<typeof indexSwitch>
const entries = new WeakMap<SwitchView, Row>()

export function switchMatches(source: SwitchView[], query: string, changedOnly: boolean, newOnly: boolean, additions?: ReadonlySet<string>) {
  const words = query.toLowerCase().trim().split(/\s+/).filter(Boolean)
  const rows: Row[] = []
  for (const s of source) {
    if (changedOnly && !s.overridden) continue
    let entry = entries.get(s)
    const added = additions?.has(s.name)
    if (!entry || entry.added !== added) {
      entry = indexSwitch(s, added)
      entries.set(s, entry)
    }
    if (newOnly && !entry.f.isNew) continue
    const { text } = entry
    if (words.every(w => text.includes(w))) rows.push(entry)
  }
  return { rows, words, filtering: !!words.length || changedOnly || newOnly }
}

export type Matches = ReturnType<typeof switchMatches>

/** Reuse only on typing, never on a toggle or refresh. Empty states echo the
 * query and the first search opens closed groups even if every row matches. */
export function sameNonemptyResults(before: Matches | undefined, after: Matches): boolean {
  return !!before && after.rows.length > 0 && before.filtering === after.filtering
    && before.rows.length === after.rows.length && after.rows.every((r, i) => r === before.rows[i])
}
