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

export function switchMatches(
  source: SwitchView[],
  query: string,
  changedOnly: boolean,
  newOnly: boolean,
  additions?: ReadonlySet<string>,
  showDev = false,
) {
  const words = query.toLowerCase().trim().split(/\s+/).filter(Boolean)
  const rows: Row[] = []
  let devHidden = 0
  let playerTotal = 0
  let devTotal = 0
  for (const s of source) {
    let entry = entries.get(s)
    const added = additions?.has(s.name)
    if (!entry || entry.added !== added) {
      entry = indexSwitch(s, added)
      entries.set(s, entry)
    }
    if (entry.f.tier === 'dev') devTotal++
    else playerTotal++
    if (changedOnly && !s.overridden) continue
    if (newOnly && !entry.f.isNew) continue
    const forceShowDev = showDev || changedOnly || newOnly || words.length > 0 || s.overridden
    if (entry.f.tier === 'dev' && !forceShowDev) {
      devHidden++
      continue
    }
    const { text } = entry
    if (words.every(w => text.includes(w))) rows.push(entry)
  }
  return {
    rows,
    words,
    filtering: !!words.length || changedOnly || newOnly,
    devHidden,
    playerTotal,
    devTotal,
  }
}

export type Matches = ReturnType<typeof switchMatches>

/** Reuse only on typing, never on a toggle or refresh. Empty states echo the
 * query and the first search opens closed groups even if every row matches. */
export function sameNonemptyResults(before: Matches | undefined, after: Matches): boolean {
  return !!before && after.rows.length > 0 && before.filtering === after.filtering
    && before.rows.length === after.rows.length && after.rows.every((r, i) => r === before.rows[i])
}
