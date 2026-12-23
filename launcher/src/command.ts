// Global command palette (Ctrl+K): the pure index, ranking and key rules. No DOM, no Tauri,
// so node --test can check the search (tests/command.test.ts). main.ts owns the overlay DOM and
// runs the picked item through the handlers the buttons already use.

export type CommandKind = 'switch' | 'page' | 'action'

/** the quick actions the palette can run; main.ts maps each id to the existing handler */
export type CommandActionId =
  | 'support'
  | 'settings-section'
  | 'game-section'
  | 'compare-runs'
  | 'f10-edit'
  | 'pad-test'
  | 'export-logs'
  | 'open-logs'
  | 'copy-support-report'
  | 'copy-diagnostics'
  | 'refresh-recap'
  | 'refresh-coop-recap'
  | 'toggle-density'
  | 'check-updates'
  | 'fg-ngx'
  | 'fg-streamline'
  | 'switches-tag'

export interface CommandItem {
  id: string
  kind: CommandKind
  title: string
  subtitle: string
  /** extra searchable words: the switch name, aliases, the hint, the current value */
  keywords: string
  /** page command: the tab to open */
  tab?: string
  /** switch command: the LARP_* name to jump to (highlighted, never toggled) */
  switchName?: string
  /** action command: which existing handler to run */
  action?: CommandActionId
  /** Optional exact search term with the same rank as an exact title. */
  alias?: string
  /** switches-tag action: 'new', 'changed', or a group label to filter the switches page by */
  tag?: string
}

/** a switch as the palette needs it; main.ts builds these from the snapshot and features.ts */
export interface SwitchCommandSource {
  name: string
  label: string
  hint: string
  section: string
  currentValue: string
}

/** a page as the palette needs it (the real nav tabs) */
export interface PageCommandSource {
  id: string
  label: string
  keywords?: string
}

export const settingsSections = {
  appearance: 'Appearance', addons: 'Add-ons', storage: 'Saves & files',
  controls: 'Controls', activity: 'Activity', about: 'About & builds',
}
export type SettingsSection = keyof typeof settingsSections
export const gameSections = {
  graphics: 'Graphics', input: 'Controls', world: 'Weather', multiplayer: 'Co-op', favorites: 'Favorites',
}
export type GameSection = keyof typeof gameSections

const settingsTerms: Record<SettingsSection, string> = {
  appearance: 'theme palette coast background colors size couch motion shortcut',
  addons: 'optional runtimes dlss streamline sdl3 vise game files downloads install mods plugins scripts packages toggle enable disable',
  storage: 'save backups restore import folders disk cache files',
  controls: 'controller test gamepad keyboard shortcuts keys DualSense Bluetooth haptics report USB',
  activity: 'notifications sounds discord presence',
  about: 'rollback roll back older versions update installed build',
}
const gameTerms: Record<GameSection, string> = {
  favorites: 'favorites favourites pinned stars my switches shortcuts',
  graphics: 'graphics picture render frame generation performance ray tracing hdr shaders',
  input: 'controller prompts input keyboard driving dualsense',
  world: 'weather rain wind storms variable',
  multiplayer: 'multiplayer invite host join co op friends sixm fastermp',
}

/** the quick actions, in the order an empty palette shows them */
export const QUICK_ACTIONS: Omit<CommandItem, 'kind'>[] = [
  { id: 'action:open-support', title: 'Open Support tab', subtitle: 'Support zip, logs and settings code', keywords: 'support help paste settings code export zip logs', action: 'support' },
  { id: 'action:export-logs', title: 'Export logs zip', subtitle: 'One redacted zip in play\\logs to send', keywords: 'export logs zip support bundle download', action: 'export-logs' },
  { id: 'action:open-logs', title: 'Open logs folder', subtitle: 'play\\logs in Explorer', keywords: 'open logs folder explorer play.log', action: 'open-logs' },
  { id: 'action:copy-support-report', title: 'Copy support report', subtitle: 'Preview first, then copy; nothing is sent', keywords: 'support report copy help paste', action: 'copy-support-report' },
  { id: 'action:copy-diagnostics', title: 'Copy full diagnostics', subtitle: 'Support report + the whole selected run log in one text', keywords: 'copy all logs diagnostics console full report text help', action: 'copy-diagnostics' },
  { id: 'action:refresh-recap', title: 'Refresh last-session recap', subtitle: 'Read the newest session log again', keywords: 'refresh recap last session summary play log', action: 'refresh-recap' },
  { id: 'action:refresh-coop-recap', title: 'Refresh co-op recap', subtitle: 'Read the last co-op session files again', keywords: 'coop sixm recap refresh invite crash rejoin multiplayer', action: 'refresh-coop-recap' },
  { id: 'action:toggle-density', title: 'Toggle comfort / compact density', subtitle: 'Launcher spacing, remembered on this PC', keywords: 'density comfort compact spacing toggle ui size', action: 'toggle-density' },
  { id: 'action:check-updates', title: 'Check for updates', subtitle: 'Open Updates & news and run the launcher update check', keywords: 'check updates update new version launcher', action: 'check-updates' },
  { id: 'action:fg-streamline', title: 'Switch frame generation to Streamline', subtitle: 'Use NVIDIA flip metering on the next start', keywords: 'frame generation fg streamline dlss flip pacing next start', action: 'fg-streamline', alias: 'streamline' },
  { id: 'action:fg-ngx', title: 'Switch frame generation to NGX', subtitle: 'Use direct DLSS on the next start', keywords: 'frame generation fg ngx result 39 dlss next start', action: 'fg-ngx', alias: 'ngx' },
  { id: 'action:switches-new', title: 'Open switches: new only', subtitle: 'Switches added to the script lately', keywords: 'switches new tag filter latest added', action: 'switches-tag', tag: 'new' },
  { id: 'action:switches-changed', title: 'Open switches: changed only', subtitle: 'Switches changed from usual', keywords: 'switches changed tag filter overridden usual', action: 'switches-tag', tag: 'changed' },
  { id: 'action:switches-picture', title: 'Open switches: Picture', subtitle: 'HDR, ray tracing, upscaling, camera', keywords: 'switches picture tag filter hdr ray tracing upscaler', action: 'switches-tag', tag: 'Picture' },
  { id: 'action:switches-frames', title: 'Open switches: Frame generation and shaders', subtitle: 'Streamline, DLSS, shader sets', keywords: 'switches frames tag filter frame generation shaders streamline dlss', action: 'switches-tag', tag: 'Frame generation and shaders' },
  { id: 'action:switches-performance', title: 'Open switches: Performance', subtitle: 'Speed, memory and stutter', keywords: 'switches performance tag filter speed memory stutter', action: 'switches-tag', tag: 'Performance' },
  { id: 'action:switches-diagnostics', title: 'Open switches: Diagnostics and folders', subtitle: 'Logging, reports, where files go', keywords: 'switches diagnostics tag filter logging reports folders', action: 'switches-tag', tag: 'Diagnostics and folders' },
  { id: 'action:f10', title: 'In-game settings', subtitle: 'Review native in-game settings before launch', keywords: 'f10 edit in game native override settings.ini picture display menu', action: 'f10-edit' },
  { id: 'action:pad-test', title: 'Test and tune controller', subtitle: 'Preview sticks, drift and triggers', keywords: 'controller calibration pad gamepad test dead zone deadzone drift', action: 'pad-test' },
  { id: 'action:compare', title: 'Compare sessions', subtitle: 'Check FPS, frame hitches and graphics settings', keywords: 'session history comparison compare performance runs benchmark low fps', action: 'compare-runs' },
  ...Object.entries(settingsSections).map(([tag, label]) => ({
    id: 'settings:' + tag, title: label, subtitle: 'Settings', keywords: settingsTerms[tag as SettingsSection],
    action: 'settings-section' as const, tag,
  })),
  ...Object.entries(gameSections).map(([tag, label]) => ({
    id: 'game:' + tag, title: 'Game settings · ' + label, subtitle: 'Play', keywords: gameTerms[tag as GameSection],
    action: 'game-section' as const, tag,
  })),
]

/** switches whose current value is a secret (a join invite, the co-op name): the
 * jump-only palette shows "set" instead of the value, unlike the Switches page edit
 * fields where the user put it there on purpose */
export const PALETTE_MASKED_SWITCHES = new Set(['LARP_COOP', 'LARP_COOP_NAME'])

/** the current value as the palette may show it: masked for sensitive switches when set */
export function paletteCurrentValue(name: string, value: string, on: boolean): string {
  return on && PALETTE_MASKED_SWITCHES.has(name) ? 'set' : value
}

/** "LARP_FRAME_WARP" -> "frame warp"; the short name people actually type */
export function shortSwitchName(name: string): string {
  return name.replace(/^LARP_/i, '').toLowerCase().replace(/_/g, ' ')
}

/** one palette entry per switch: label first, then the name, hint, section and current value */
export function switchCommand(s: SwitchCommandSource): CommandItem {
  const parts = [s.name, shortSwitchName(s.name), s.hint, s.section, s.currentValue, 'switch'].filter(Boolean)
  return {
    id: 'switch:' + s.name,
    kind: 'switch',
    title: s.label || shortSwitchName(s.name),
    subtitle: [s.section, s.currentValue].filter(Boolean).join(' · ') || s.name,
    keywords: parts.join(' '),
    switchName: s.name,
  }
}

/** the whole index: actions first (an empty palette shows them), then pages, then switches */
export function buildCommandIndex(switches: SwitchCommandSource[], pages: PageCommandSource[]): CommandItem[] {
  const actions: CommandItem[] = QUICK_ACTIONS.map(a => ({ ...a, kind: 'action' }))
  const pageItems: CommandItem[] = pages.map(p => ({
    id: 'page:' + p.id,
    kind: 'page',
    title: p.label,
    subtitle: 'Page',
    keywords: [p.label, p.id, p.keywords ?? '', 'page go to open'].join(' '),
    tab: p.id,
  }))
  return [...actions, ...pageItems, ...switches.map(switchCommand)]
}

/** words of a query or a title, lowercased: "Frame-Warp_FG!" -> [frame, warp, fg] */
export function commandWords(text: string): string[] {
  return text.toLowerCase().split(/[^a-z0-9]+/).filter(Boolean)
}

function isSubsequence(needle: string, haystack: string): boolean {
  let i = 0
  for (const ch of haystack) {
    if (ch === needle[i]) i++
    if (i === needle.length) return true
  }
  return needle.length === 0
}

// A palette lives for one snapshot. Reuse its tokenized fields across keystrokes
// without retaining old snapshots or relying on a switch name to identify a value.
function field(text: string) {
  const words = commandWords(text)
  return { text, lower: text.toLowerCase(), words, joined: words.join('') }
}

type Field = ReturnType<typeof field>

interface SearchFields {
  title: Field
  keywords: Field
  subtitle: Field
  switchName?: string
  short: Field
}

const prepared = new WeakMap<CommandItem, SearchFields>()

function searchFields(item: CommandItem): SearchFields {
  const saved = prepared.get(item)
  if (saved && saved.title.text === item.title && saved.keywords.text === item.keywords
    && saved.subtitle.text === item.subtitle && saved.switchName === item.switchName) return saved
  const fields = {
    title: field(item.title), keywords: field(item.keywords), subtitle: field(item.subtitle),
    switchName: item.switchName, short: field(shortSwitchName(item.switchName ?? '')),
  }
  prepared.set(item, fields)
  return fields
}

/** score one query word against one field; 0 is no match at all */
function fieldScore(word: string, f: Field, exact: number, prefix: number, wordPrefix: number, inside: number): number {
  if (!f.text) return 0
  if (f.lower === word) return exact
  if (f.lower.startsWith(word)) return prefix
  if (f.words.some(w => w.startsWith(word))) return wordPrefix
  if (f.lower.includes(word)) return inside
  // fuzzy: the letters in order, skipping through the field (fw -> Frame Warp)
  if (word.length >= 2 && isSubsequence(word, f.joined)) return Math.max(4, Math.round(inside / 3))
  return 0
}

function parseQuery(query: string) {
  const words = commandWords(query)
  const phrase = query.trim().toLowerCase()
  // A pasted key should never select an action just because the script lacks it.
  const key = /^larp[\s_-]/.test(phrase) ? words.join('_').toUpperCase() : ''
  return { words, key, normalized: words.join(' '), phrase }
}

function rank(item: CommandItem, { words, key, normalized, phrase }: ReturnType<typeof parseQuery>): number | null {
  if (!words.length) return 0
  if (key) {
    const name = item.switchName?.toUpperCase()
    if (!name?.startsWith(key)) return null
    return name === key ? 2 : 1
  }
  const f = searchFields(item)
  // A short switch name must outrank even a perfect title match (100 per
  // word plus at most 40). Hints can mention neighboring switches.
  if (item.switchName && normalized === f.short.lower) return words.length * 100 + 50
  if (item.alias === phrase) return words.length * 100 + 40
  let score = 0
  for (const word of words) {
    const best = Math.max(
      fieldScore(word, f.title, 100, 80, 70, 60),
      fieldScore(word, f.short, 95, 75, 70, 55),
      fieldScore(word, f.keywords, 60, 45, 40, 30),
      fieldScore(word, f.subtitle, 50, 35, 30, 20),
    )
    if (best === 0) return null
    score += best
  }
  if (f.title.lower.includes(phrase)) score += 15
  if (f.title.lower === phrase) score += 25
  return score
}

/** score one item for the whole query; null when any word matches nothing (AND semantics) */
export function scoreCommand(item: CommandItem, query: string): number | null {
  return rank(item, parseQuery(query))
}

/**
 * Ranked results for a query. Empty query: actions, then pages, then switches, in index order.
 * Ties keep the index order, so an action beats a page beats a switch at the same score.
 */
export function searchCommands(items: CommandItem[], query: string, limit = 14): CommandItem[] {
  const parsed = parseQuery(query)
  if (!parsed.words.length) {
    // actions first, then the first switches, then pages: the useful order on an empty palette
    const ordered = [
      ...items.filter(i => i.kind === 'action'),
      ...items.filter(i => i.kind === 'switch'),
      ...items.filter(i => i.kind === 'page'),
    ]
    return ordered.slice(0, Math.max(0, limit))
  }
  const scored: { item: CommandItem; score: number; order: number }[] = []
  items.forEach((item, order) => {
    const score = rank(item, parsed)
    if (score !== null) scored.push({ item, score, order })
  })
  scored.sort((a, b) => b.score - a.score || a.order - b.order)
  return scored.slice(0, Math.max(0, limit)).map(s => s.item)
}

/** the selection after a move: wraps at both ends, -1 when there is nothing to select */
export function moveSelection(current: number, delta: number, count: number): number {
  if (count <= 0) return -1
  const from = current < 0 ? 0 : current
  return ((from + delta) % count + count) % count
}

/** Ctrl+K / Cmd+K only: never with alt, and a plain K while typing stays typing */
export function isPaletteShortcut(e: { key: string; ctrlKey?: boolean; metaKey?: boolean; altKey?: boolean }): boolean {
  return !e.altKey && !!(e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k'
}

/** the modals the palette must not open over: a confirm/report sheet, the news sheet, the prep sheet, the intro tour */
export interface PaletteBlockers {
  sheetOpen?: boolean
  newsOpen?: boolean
  prepOpen?: boolean
  tourOpen?: boolean
}

export function paletteMayOpen(blockers: PaletteBlockers): boolean {
  return !blockers.sheetOpen && !blockers.newsOpen && !blockers.prepOpen && !blockers.tourOpen
}
