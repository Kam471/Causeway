export type Values = Record<string, string>
export type Tab = 'play' | 'updates' | 'achievements' | 'friends' | 'switches' | 'profiles' | 'setup' | 'support' | 'settings' | 'console' | 'monitor'
export type Mode = 'easy' | 'advanced'
export type LogFilter = 'all' | 'info' | 'warn' | 'error'
export type PresetId = 'coast' | 'ember' | 'obsidian' | 'paper' | 'zinc' | 'chalk' | 'ink'
export type BackendPresetId = 'coast' | 'ember' | 'obsidian' | 'paper' | 'zinc' | 'chalk'

export interface Theme {
  preset: string
  colors: Values
}

export interface SwitchValue {
  on: boolean
  val: string
}

export interface SwitchLine {
  index: number
  off: boolean
  val: string
  note: string
}

export interface SwitchView {
  name: string
  note: string
  /** the `# --- ... ---` header of the script the switch sits under ("" if none) */
  section: string
  lines: SwitchLine[]
  /** The stock shader folder and its missing-folder fallback form one automatic choice. */
  shaderAuto?: boolean
  def: SwitchValue
  eff: SwitchValue
  overridden: boolean
  /** Whether launcher.json explicitly includes this choice, even if identical to the default. */
  configured?: boolean
}

/** a folder under play\shader-packs offered without a line of its own in the script */
export interface ShaderPack {
  dir: string
  val: string
  about: string
}

export interface Rollback {
  name: string
  path: string
  tip: string
  when?: string
}

export interface Paths {
  root: string
  play: string
  bin: string
  src: string
  run: string
  options: string
  state: string
  exe: string
  log: string
  logs: string
  /** a Causeway folder was found; false: the first-start picker asks for it */
  found?: boolean
}

export interface IniShadow {
  /** the row name as launch.ps1's table has it (lowercase) */
  row: string
  /** the launch script environment variable the row drops */
  var: string
  /** the value in settings.ini, without surrounding quotes or a trailing comment */
  iniValue: string
  /** what the launcher's choices give this run; null: the launcher sets nothing */
  launcherVal: string | null
}

export interface IniShadows {
  /** the settings.ini file name only */
  path: string
  /** Local revision covering the file location and its exact contents. */
  stamp: string
  canUndo?: boolean
  editable?: boolean
  rows: IniShadow[]
  /** keys this launcher does not know (read-only audit; may be absent from older snapshots) */
  unknownKeys?: string[]
  /** non-default risky [untested] texture/VRAM keys, canonical spelling */
  riskyUntested?: string[]
  /** recognised non-Picture keys set to a non-default value */
  untestedCount?: number
}

export interface Snapshot {
  reviewKey: string
  weatherOn?: boolean
  paths: Paths
  error: string | null
  /** one line when launcher.json was damaged and a fallback copy (or no choices) was used */
  stateNote: string | null
  switches: SwitchView[]
  seriesS: boolean
  intro: boolean
  profiles: ProfileView[]
  /** One-click hardware presets with their active state (absent on older backends). */
  hardwarePresets?: HardwarePresetView[]
  /** Orthogonal Beer RR (Crisp Reflections) toggle state. */
  beerRrActive?: boolean
  /** Preset label whose previous launcher choices and settings.ini can be restored. */
  presetRestore?: string | null
  frameRate: string
  rollbacks: Rollback[]
  shaderPacks: ShaderPack[]
  srcStamp: string
  running: boolean
  build: string
  version: string
  /** settings.ini rows that override the launcher's switches */
  iniShadows: IniShadows
  /** nvngx_latewarp.dll was found for Reflex 2 Frame Warp */
  latewarpDll: boolean
  /** Frame generation files present in the standard Streamline folder. */
  streamlineFiles?: boolean
  /** one line when the bundled game files were just installed or updated; absent on older backends */
  payloadNote?: string | null
  /** Custom layout. Release archives must leave this game layer alone. */
  manualLayer?: boolean
  /** installed/updated/current/payload-older/deferred-game-running of the last payload check */
  payloadStatus?: string | null
  /** a bundled layer update waiting for a Yes/No choice (pipelines) or a manual click */
  layerPending?: { version: number | null; build: string | null; rebuild: boolean } | null
  /** external MFG Unlocker DLL names present in play\bin\mfg */
  mfgUnlocker?: { installed: string[]; downloadLabel?: string }
}

export interface Status {
  running: boolean
  streamlineFiles?: boolean | null
  build: string
  srcStamp: string
  /** prepare shaders runs (an older causeway.exe leaves it out) */
  preparing?: boolean
}

export interface LogChunk {
  reset: boolean
  offset: number
  stamp: string
  exists: boolean
  lines: string[]
}

export interface LogLine {
  time: string
  level: 'info' | 'warn' | 'error' | 'debug' | 'out'
  target: string
  text: string
}

export interface ProfileView {
  name: string
  frameRate: number | null
  revision: string
  count: number
  missing: number
  seriesS: boolean
  intro: boolean
  active: boolean
  names: string[]
}

export interface HardwarePresetView {
  id: string
  label: string
  tag: string
  summary: string
  active: boolean
}

export interface HardwarePresetSwitchChange {
  name: string
  before: SwitchValue | null
  after: SwitchValue | null
  pinned: boolean
}

export interface HardwarePresetSettingChange {
  key: string
  label: string
  before: string | null
  after: string | null
}

export interface HardwarePresetPreview {
  id: string
  label: string
  tag: string
  summary: string
  switches: HardwarePresetSwitchChange[]
  settings: HardwarePresetSettingChange[]
  skipped: number
  seriesSBefore: boolean
  seriesSAfter: boolean
  capBefore: string
  capAfter: string
  settingsAvailable: boolean
  settingsNote: string | null
  iniStamp: string
  blocked: string | null
  active: boolean
}

export interface DiffLine {
  line: number
  name: string
  before: string
  after: string
}

export interface RunSummary {
  started: string
  ended: string
  seconds: number
  fps: number | null
  fpsLow: number | null
  freezes: number
  longestMs: number
  warns: number
  errors: number
  cleanEnd: boolean
  firstError: string
  lines: number
  gpu: string
  cause: string
  fault: string
}

export interface Run {
  name: string
  label: string
  latest: boolean
  bytes: number
  summary: RunSummary
}

export interface Startup {
  mode: string | null
  tab: string | null
  run: string | null
  /** a causeway:// link the launcher was started with */
  link?: string | null
}
