// Causeway 3.0.0 V3 — clean typed IPC layer over all Tauri commands

import { invoke } from '@tauri-apps/api/core'
import type { Op } from '../features'
import type { SessionRecap } from '../recap'
import type { PadStatus } from '../dualsense-deck'
import type { MenuChoice, MenuPick } from '../f10-choices'
import type {
  HardwarePresetPreview,
  LogChunk,
  Run,
  Snapshot,
  Startup,
  Status,
} from '../types'
import type {
  AddonView,
  CacheInfo,
  DetectedHardware,
  GpuAppRow,
  PcCheck,
  PrimaryScreen,
  SavesInfo,
  UpdateInfo,
  ViseShelf,
} from './types'

export const ipc = {
  startup: () => invoke<Startup>('startup'),
  load: () => invoke<Snapshot>('load'),
  status: () => invoke<Status>('status'),
  setSwitches: (ops: Op[], expected?: string) =>
    invoke<Snapshot>('set_switches', { ops, expected: expected ?? null }),
  resetSwitch: (name: string, expected?: string) =>
    invoke<Snapshot>('reset_switch', { name, expected: expected ?? null }),
  resetAll: (expected?: string) =>
    invoke<Snapshot>('reset_all', { expected: expected ?? null }),
  setStart: (seriesS?: boolean, intro?: boolean, expected?: string) =>
    invoke<Snapshot>('set_start', {
      seriesS: seriesS ?? null,
      intro: intro ?? null,
      expected: expected ?? null,
    }),
  setFrameRate: (fps: number, expected?: string) =>
    invoke<Snapshot>('set_frame_rate', { fps, expected: expected ?? null }),

  launch: () => invoke<void>('launch'),
  launchSafe: () => invoke<void>('launch_safe'),
  launchSolo: () => invoke<void>('launch_solo'),
  closeGame: () => invoke<void>('close_game'),

  precompileRun: (ifNeeded: boolean, usedOnly: boolean, translateOnly: boolean) =>
    invoke<void>('precompile_run', { ifNeeded, usedOnly, translateOnly }),
  precompileCancel: () => invoke<void>('precompile_cancel'),

  hardwarePresetPreview: (id: string, expected: string, expectedFrameRate: string, expectedIniStamp: string) =>
    invoke<HardwarePresetPreview>('hardware_preset_preview', { id, expected, expectedFrameRate, expectedIniStamp }),
  applyHardwarePreset: (id: string, expected: string, expectedFrameRate: string, expectedIniStamp: string) =>
    invoke<Snapshot>('apply_hardware_preset', { id, expected, expectedFrameRate, expectedIniStamp }),
  restoreHardwarePreset: (expected: string, expectedFrameRate: string, expectedIniStamp: string) =>
    invoke<Snapshot>('restore_hardware_preset', { expected, expectedFrameRate, expectedIniStamp }),

  saveProfile: (name: string, expected: string, revision?: string, frameRate?: string) =>
    invoke<Snapshot>('save_profile', { name, expected, revision: revision ?? null, frameRate: frameRate ?? null }),
  applyProfile: (name: string, expected: string, revision: string, expectedFrameRate: string) =>
    invoke<Snapshot>('apply_profile', { name, expected, revision, expectedFrameRate }),
  manageProfile: (name: string, expected: string, revision: string, action: unknown) =>
    invoke<Snapshot>('manage_profile', { name, expected, revision, action }),

  autosetDetect: () => invoke<DetectedHardware>('autoset_detect'),
  primaryScreen: () => invoke<PrimaryScreen>('primary_screen'),
  padStatus: () => invoke<PadStatus | null>('pad_status'),

  pcChecks: () => invoke<PcCheck[]>('pc_checks'),
  pcFix: (id: string) => invoke<string>('pc_fix', { id }),
  pcFixAll: (ids: string[]) => invoke<{ id: string; ok: boolean; text: string }[]>('pc_fix_all', { ids }),
  gpuApps: () => invoke<GpuAppRow[]>('gpu_apps'),

  runs: () => invoke<Run[]>('runs'),
  lastSession: (request: number) => invoke<SessionRecap>('last_session', { request }),
  sessionHistory: (request: number) => invoke<{ sessions: SessionRecap[]; scanned: number; skipped: number }>('session_history', { request }),
  readLog: (offset?: number, stamp?: string) =>
    invoke<LogChunk>('read_log', { offset: offset ?? null, stamp: stamp ?? null }),
  exportLogs: (pcText: string, secrets: string[]) =>
    invoke<string>('export_logs', { pcText, secrets }),

  cacheInfo: () => invoke<CacheInfo>('cache_info'),
  clearCache: () => invoke<number>('clear_cache'),
  cacheClearOld: () => invoke<number>('cache_clear_old'),
  driverCacheClear: () => invoke<number>('driver_cache_clear'),

  savesInfo: () => invoke<SavesInfo>('saves_info'),
  backupSaves: () => invoke<string>('backup_saves'),
  restoreSaves: (name: string) => invoke<string>('restore_saves', { name }),
  deleteBackup: (name: string) => invoke<string>('delete_backup', { name }),

  f10Rows: (stamp: string, expected: string, expectedFrameRate: string) =>
    invoke<MenuChoice[]>('f10_rows', { stamp, expected, expectedFrameRate }),
  resetIniRows: (stamp: string, expected: string, expectedFrameRate: string, change: { edits?: MenuPick[]; rows?: string[]; restore?: boolean }) =>
    invoke<Snapshot>('reset_ini_rows', { stamp, expected, expectedFrameRate, change }),

  addonsList: () => invoke<AddonView[]>('addons_list'),
  addonInstall: (id: string) => invoke<string>('addon_install', { id }),
  addonRemove: (id: string) => invoke<string>('addon_remove', { id }),
  viseMods: () => invoke<ViseShelf>('vise_mods'),
  viseToggle: (kind: string, name: string, enabled: boolean) =>
    invoke<ViseShelf>('vise_toggle', { kind, name, enabled }),
  mfgDownload: () => invoke<{ snapshot: Snapshot; message: string }>('mfg_download'),
  mfgRemove: () => invoke<{ snapshot: Snapshot; message: string }>('mfg_remove'),
  weatherState: () => invoke<{ installed?: boolean; enabled?: boolean; mode?: string }>('weather_state'),
  weatherSet: (on: boolean) => invoke<Snapshot>('weather_set', { on }),
  ultrawideRead: () => invoke<Record<string, unknown>>('ultrawide_read'),

  updateCheck: (tests?: boolean) => invoke<UpdateInfo>('update_check', { tests: tests ?? false }),
  updateDownload: () => invoke<string>('update_download'),
  updateInstall: () => invoke<void>('update_install'),
  rollback: (path: string) => invoke<void>('rollback', { path }),

  openFolder: (which: string) => invoke<void>('open_folder', { which }),
  setInstall: (path: string) => invoke<Snapshot>('set_install', { path }),
  installProbe: (path: string) => invoke<{ ok: boolean; detail?: string }>('install_probe', { path }),
  createShortcut: () => invoke<string>('create_desktop_shortcut'),
  removeShortcut: () => invoke<string>('remove_desktop_shortcut'),
  coopInvite: () => invoke<string>('coop_invite'),
  discordAvailable: () => invoke<boolean>('discord_available'),
  discordStatus: () => invoke<{ connected?: boolean; enabled?: boolean }>('discord_status'),
  payloadRepair: (allowRebuild = false) => invoke<string>('payload_repair', { allowRebuild }),
}
