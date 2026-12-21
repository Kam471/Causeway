export interface ForeignFile {
  path: string
  kind: string
}

const ORDER = ['OptiScaler', 'ReShade', 'MFG Unlocker', 'Special K', 'Other']

function label(kind: string): string {
  return kind === 'Other' ? 'Other loaders' : kind
}

/** Group foreign files by tool in a stable order, each group's paths sorted. */
export function foreignGroups(files: ForeignFile[]): { kind: string; label: string; paths: string[] }[] {
  const groups = new Map<string, string[]>()
  for (const file of files) {
    if (!file?.path) continue
    const kind = file.kind || 'Other'
    const list = groups.get(kind) ?? []
    if (!list.includes(file.path)) list.push(file.path)
    groups.set(kind, list)
  }
  const rank = (kind: string) => {
    const i = ORDER.indexOf(kind)
    return i < 0 ? ORDER.length : i
  }
  return [...groups.entries()]
    .sort(([a], [b]) => rank(a) - rank(b) || a.localeCompare(b))
    .map(([kind, paths]) => ({ kind, label: label(kind), paths: paths.sort() }))
}

/** One readable summary for the prompt and PC setup row. */
export function foreignSummary(files: ForeignFile[]): string {
  return foreignGroups(files)
    .map(group => `${group.label}: ${group.paths.join(', ')}`)
    .join('; ')
}

/** Why these files matter; OptiScaler gets its specific warning. */
export function foreignWarning(optiscaler: boolean): string {
  return optiscaler
    ? 'OptiScaler can replace or hook game files and has caused graphics cards to stop responding on some cards. ReShade and other loaders can do the same.'
    : 'These files hook or replace game files and can cause crashes or graphics hangs.'
}

/** The plain-text body of the pre-launch prompt. */
export function foreignPromptText(files: ForeignFile[], optiscaler: boolean): string {
  return [
    'These files are not part of Causeway and are loaded into the game:',
    foreignSummary(files),
    '',
    foreignWarning(optiscaler),
    '',
    'Move them aside to play\\mods-off (recommended; you can move them back). Keep them to play with them; Causeway will not ask again for these exact files.',
  ].join('\n')
}
