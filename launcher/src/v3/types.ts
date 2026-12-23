// Causeway 3.0.0 V3 Launcher — shared frontend types

import type { HardwarePresetPreview, LogLine, Run, Snapshot } from '../types'
import type { SessionRecap } from '../recap'
import type { PadStatus } from '../dualsense-deck'
import type { MenuChoice } from '../f10-choices'

export type NavId = 'play' | 'graphics' | 'controller' | 'mods' | 'diagnostics' | 'settings'
export type GraphicsSub = 'display' | 'ingame' | 'switches'
export type ModsSub = 'addons' | 'multiplayer' | 'profiles'
export type DiagnosticsSub = 'sessions' | 'console' | 'setup'

export interface DetectedHardware {
  gpu: { name: string; vendor: string; vramMb: number; series: string }
  cores: number
  threads: number
  ramMb: number
  width: number
  height: number
  refresh: number
}

export interface PrimaryScreen {
  width: number
  height: number
  refresh: number
}

export interface PcCheck {
  id: string
  title: string
  tone: 'ok' | 'warn' | 'bad' | 'info'
  detail: string
  fix: string | null
  admin: boolean
  reboot: boolean
}

export interface GpuAppRow {
  name: string
  pid: number
  vramMb: number
}

export interface CacheInfo {
  shaderBytes?: number
  pipelineBytes?: number
  oldBytes?: number
  driverBytes?: number
  totalBytes?: number
  path?: string
}

export interface SaveBackup {
  name: string
  when?: string
  bytes?: number
}

export interface SavesInfo {
  path?: string
  backups?: SaveBackup[]
  keep?: number
  totalBytes?: number
}

export interface ViseItem {
  kind: 'plugin' | 'script' | 'package'
  name: string
  enabled: boolean
  conflict?: boolean
}

export interface ViseShelf {
  version?: string
  packages?: boolean
  customLayout?: boolean
  items: ViseItem[]
}

export interface AddonView {
  id: string
  name: string
  description?: string
  version?: string
  installed: boolean
  bytes?: number
  url?: string
  sha256?: string
}

export interface UpdateInfo {
  available?: boolean
  version?: string
  current?: string
  notes?: string
  url?: string
  layerVersion?: number | null
  error?: string | null
}

export interface PrepState {
  running: boolean
  phase: string
  done: number
  total: number
  eta: string
  summary: string
}

export interface AppState {
  nav: NavId
  graphicsSub: GraphicsSub
  modsSub: ModsSub
  diagnosticsSub: DiagnosticsSub
  railCollapsed: boolean
  uiScale: number

  snap: Snapshot | null
  error: string | null
  running: boolean
  preparing: boolean

  hw: DetectedHardware | null
  screen: PrimaryScreen | null
  pad: PadStatus | null
  runs: Run[]
  lastRecap: SessionRecap | null
  history: SessionRecap[]
  checks: PcCheck[] | null
  gpuApps: GpuAppRow[]
  cache: CacheInfo | null
  saves: SavesInfo | null
  vise: ViseShelf | null
  addons: AddonView[]
  update: UpdateInfo | null
  f10Rows: MenuChoice[] | null
  f10Output: { path: string; stamp: string; editable: boolean } | null

  // Console state
  logLines: LogLine[]
  logOffset: number
  logStamp: string
  logFilter: 'all' | 'info' | 'warn' | 'error'
  logQuery: string

  // Switches state
  switchQuery: string
  switchGroup: string
  switchChangedOnly: boolean
  switchShowDev: boolean
  switchHighlight: string | null

  // Preset review state
  presetPreview: HardwarePresetPreview | null

  // Dismissed banner id for this session
  dismissedBanner: string | null

  // Shader prep progress
  prep: PrepState
}
