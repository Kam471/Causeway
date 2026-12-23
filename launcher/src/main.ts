// Causeway: a launcher for play\bin\launch-200-fix.ps1.
// A modified version of the VODKA launcher by skuza and contributors
// (https://github.com/skuza-oss/vodka), GPL-3.0-or-later. Modified 2026-12-09: the shell, chrome,
// themes, palette drawer, settings rows and console come from vodka; the pages and the backend
// were rewritten to drive the daily launch script. See CREDITS.md.
// Second pass (same day): easy and advanced modes, speed presets, profiles, the launch diff, run
// history and the last-session summary. Ideas borrowed from other launchers are listed in CREDITS.md.
// Fourth pass (2026-12-10): one chrome for easy and advanced after vodka's layout (rail, "ready to
// play" home of quick setting rows, status line, footer bar with the play button), and pc setup as
// its own page with a count badge and "apply all".
// Sixth pass (2026-12-13): a smoother intro with the pc checks in place and a last "you're set" card,
// the what's new sheet, press to bind for the key switches, fading notices. See CREDITS.md.
// Declutter pass (2026-12-13): one big play, three tiles and "adjust before you play" on the home,
// a nav-only rail with a folders menu, quieter switch rows and pills.

import { FileCount } from './file-count.ts'
import { foreignSummary, foreignWarning, type ForeignFile } from './foreign-files.ts'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { open as pickFolder, open as pickFile } from '@tauri-apps/plugin-dialog'
import { getCurrentWebview } from '@tauri-apps/api/webview'
import { getCurrentWindow } from '@tauri-apps/api/window'
import {
  boolOn,
  boolOp,
  choiceIndex,
  choiceOp,
  choicesOf,
  coopCrashLeft,
  coopHelpLines,
  coopJoinCheck,
  coopMode,
  coopReadyNote,
  coopStatusBlocked,
  coopStatusShown,
  easyShaderOptions,
  featureOf,
  GROUPS,
  lineText,
  numberOp,
  numberShown,
  quote,
  SHADER_SWITCH,
  shaderOptions,
  showVal,
  stateText,
  textOp,
  unq,
} from './features'
import type { Choice, Feature, Op, ShaderOpt } from './features'
import { inputChanges, inputMode, guideRows, settingsKey, promptChanges, promptMode, promptModes } from './input-guide'
import { ChoiceHistory, captureChoices, choiceRequest, validProfileCap, type Direction } from './choice-history.ts'
import { openControllerTest } from './controller-test'
import { openF10 } from './f10-editor'
import type { MenuChoice } from './f10-choices'
import { faceKey, readFace, readTune, tuneKey } from './controller-filter'
import { frameLabels, framePaths, generatorNotice, savedGenerator, warpHint, warpSource, type FramePath } from './frame-generation.ts'
import { icons } from './icons'
import { ONBOARD_KEY, WELCOME_KEY, HIGHLIGHTS, tourFor, tourStep } from './onboarding'
import { WelcomeClock, preview as welcomePreview } from './welcome'
import { shoreline } from './shoreline'
import { deferLayerPrompts } from './update'
// game files, add-ons and the self-update keep their own state and clicks (src/addons.ts, src/update.ts)
import { addonsSectionHtml, addonsTourHtml, gameMismatch, initAddons } from './addons'
import { mfgInstalled, mfgLabel, mfgStatus, mfgWarning } from './mfg.ts'
import { initVarWeather, refreshVarWeather, varWeatherHtml } from './varweather'
import { multiplayerOn } from './varweather-data'
import { initUpdate, layerBusyNow, onLayerInstalled, onUpdateInfo, promptLayerUpdate, quietUpdates, releaseNotesLine, resumeUpdates, setBundledPending, syncUpdatePrefs, updateAvailable, updateRowHtml } from './update'
import { STAY_OFFLINE_KEY, newsSub, stayOffline } from './offline-data'
import { discordPoke, discordRowHtml, initDiscord } from './discord'
import { encodeSettingsCode, parseSettingsCode, planSettingsCode, sharedOverrides } from './settings-code'
import { encodeSetup, readSetup, setupEntries } from './setupcode'
import type { SetupRead } from './setupcode'
import { isShortcutOutcome, shortcutErrorMessage, shortcutOutcomeMessage } from './shortcut-data'
import { SOUNDS_KEY, soundsOn } from './sounds'
import {
  EtaSmoother,
  PHASE_TEXT,
  PREP_MODE_KEY,
  PREP_READY_KEY,
  prepContext,
  prepStatus,
  countText,
  parseLink,
  prepFlags,
  prepProgress,
  prepSummary,
  readPrepMode,
  statusChip,
  supportReport,
  localStamp,
  redact,
  iniAuditLines,
  exportPcText,
  twoCrashes,
  pcCounts,
  pcFixState,
  fgLogIssue,
  fgNextIssue,
  frameWarning,
} from './wins.ts'
import type { PcCounts, PcFixResult, PrepProgress, ReportInput } from './wins.ts'
import { vramGb } from './autoset-pick'
import type { Detected } from './autoset-pick'
import { formatWhen, recapChips, recapFixes, recapHints, recapPrimaryIssue, recapStatsLine, recapSummaryText } from './recap.ts'
import { coopRecapCanCopy, coopRecapChip, coopRecapLines, coopRecapSummaryText, coopReadinessChecklist, coopSixmInstallItem } from './coop-recap.ts'
import type { CoopRecap } from './coop-recap.ts'
import type { RecapFix, SessionRecap } from './recap.ts'
import { memoryTrail } from './memory-trail.ts'
import { changeTimeline, currentHealth, healthCsv, memoryGauge, monitorHint, runHealth, scrubHealth, spanText } from './run-health.ts'
import { availableModes, consoleScale, frameBudget, framePairs, profilePicture, renderGrid, requestedFrames, scaleModes, scaleNumber, screenInfo, supportsWide1080, type ScreenMode } from './display-modes.ts'
import './run-health.css'
import { gpuAppsHtml, gpuCheck } from './gpu-apps'
import { canTry, copyName, isTrial, previewHtml, profileRequest, reviewHtml, stillCurrent, type Preview, type Review } from './profile-review.ts'
import './profile-review.css'
import { presetButtonsHtml, presetHint, presetPreviewHtml, presetRestoreButtonHtml, presetReviewButtonHtml, previewPickerHtml } from './hardware-presets.ts'
import type { HardwarePresetPreview } from './types.ts'
import { fileCurrent, freshName, graphicsHtml, MAX_FILE_BYTES, type FilePanel, type GraphicsFile, type GraphicsReview } from './graphics-file.ts'
import { HISTORY_COLLAPSED_KEY, historyCanCopy, historyCollapsedFrom, historyCardState, historyCopyText, historyDetailLines, historyRow, sparkline, visibleHistory } from './history.ts'
import type { SessionHistory } from './history.ts'
import { applyDensity, nextDensity, rememberDensity, storedDensity } from './density.ts'
import { buildCommandIndex, isPaletteShortcut, moveSelection, paletteCurrentValue, paletteMayOpen, searchCommands } from './command.ts'
import type { CommandItem, SwitchCommandSource } from './command.ts'
import type { Density } from './density.ts'
// auto settings: "recommended for your pc" on pc setup and in the intro (src/autoset.ts)
import { autosetSectionHtml, autosetTourHtml, checkReoffer, detectedGpu, initAutoset, reofferHtml } from './autoset'
import type { TourAction } from './onboarding'
import { isKeySwitch, isTypingTarget, keyValue, MODIFIER_KEYS, mouseValue, padIgnoredWhileTyping } from './keybind'
import { newsSince, readSeen, installedHighlights, recentHighlights, SEEN_KEY } from './whatsnew'
import { LAYER_RELEASES, layerBuildNumber, layerLabel, layerNewsFor, layerRelease, layerSummaryLines } from './layer-changelog'
import type { LayerRelease } from './layer-changelog'
// 1.3: crash advice, live frame time, the cache card's numbers (src/advice.ts)
import { crashAdvice, driverPage, fpsText, fromFps, prepStatsText } from './advice'
import type { CrashAdvice, LiveFrame, PrepStats } from './advice'
import type { News, Seen } from './whatsnew'
import { RISK_TEXT, explain, pictureTag, speedTag } from './impact'
import type { Grade, Impact } from './impact'
import { achievementProgress, achievementsChange, lastUnlockedName, achievementsClick, achievementsMeta, nextAchievement, pollAchievements, renderAchievements, unlocksBetween } from './achievements-page'
// friends, presence and co-op invites keep their own state and clicks (src/friends.ts)
import {
  BUILD_BEFORE_KEY,
  NOTIFY_KEY,
  coopSaveShareHint,
  coopSaveShareHtml,
  fillFriendCode,
  friendSecrets,
  friendsHtml,
  friendsIcon,
  friendsMeta,
  friendsShown,
  hostingFriends,
  initFriends,
  joinFriend,
  lastPartner,
  notifyOn,
} from './friends'
import {
  applyThemeToDocument,
  buildThemeForPreset,
  contrastInkForHex,
  CORE_TOKEN_KEYS,
  detectActivePreset,
  formatCssTokensSnippet,
  getPreset,
  hasCustomTokenOverrides,
  isValidHex,
  normalizeHex,
  PALETTE_PRESETS,
  resolveEffectiveTokens,
  THEME_TOKENS,
} from './palette'
import type {
  DiffLine,
  LogChunk,
  LogFilter,
  LogLine,
  Mode,
  PresetId,
  Run,
  Snapshot,
  Startup,
  Status,
  SwitchView,
  Tab,
  Theme,
} from './types'
import './theme.css'
import './style.css'
import './archivo.css'
import './shell.css'
import './causeway.css'
import './coast.css'
import './welcome.css'
import { coastArt } from './coast'
import './play-choices.css'
import './play-look.css'
import './glass-coast.css'
import { LOOK_KEY, playLook, lookPicker, shortcutIcon, artFor } from './play-look'
import { evaluateSwitchGuard } from './switch-guard'
import { estimateVramBudget } from './vram-budget'
import { diagnoseHitches } from './hitch-coach'
import { DUALSENSE_PRESETS, activePresetId, dsSwitchBool, dsSwitchInt, filterPresetOps, padConnectionBadge, type PadStatus } from './dualsense-deck'
import { sameNonemptyResults, switchMatches, type Matches } from './switch-search'
import { frameReport } from './frame-report.ts'
import { previewFrameReport } from './frame-report-image.ts'
import { comparisonCsv, comparisonHtml, comparisonRuns, resolvePair, sessionId, type Pair } from './compare'
import { SESSION_MARKS, MARK_LENGTH, readMarks, changeMark, restoreHidden, sessionView, markId, isLiveLog, type SessionMark } from './session-tools'
import { FAVORITES_KEY, favoriteRows, readFavorites, toggleFavorite } from './favorites'
import { settingsSections, gameSections, type SettingsSection, type GameSection } from './command'
import { appendLog, MAX_LOG_LINES } from './log-window.ts'
import { monitorHtml, readMonitor, refreshMonitor, wireMonitor } from './monitor'
import { basicPanelKeys, readLayout } from './panel-layout'
import { panelHtml, wirePanel } from './panel-editor'
import { isFresh } from './monitor-data'
import { padReport, padLabel, padDetails, motionReport, motionDetails, type MotionReport, type PadReport } from './controller-status'

const TABS: { id: Tab; label: string; icon: string }[] = [
  { id: 'play', label: 'Play', icon: icons.play },
  { id: 'updates', label: 'Updates', icon: icons.down },
  { id: 'achievements', label: 'Achievements', icon: icons.trophy },
  { id: 'friends', label: 'Friends', icon: friendsIcon },
  { id: 'setup', label: 'PC setup', icon: icons.wrench },
  { id: 'support', label: 'Support', icon: icons.shield },
  { id: 'settings', label: 'Settings', icon: icons.settings },
  { id: 'switches', label: 'Switches', icon: icons.toggles },
  { id: 'profiles', label: 'Profiles', icon: icons.stack },
  { id: 'console', label: 'Console', icon: icons.console },
  { id: 'monitor', label: 'FPS monitor', icon: icons.monitor },
]

/** the pages of easy mode. the rail shows every page in both modes, the others under "more";
 * opening one of those from easy is a visit to advanced */
const EASY_TABS: Tab[] = ['play', 'updates', 'achievements', 'friends', 'setup', 'support', 'settings']

/* the quick controls on the play page and the switches behind them */
const EXTRAS = [
  'LARP_BUFFER_AHEAD',
  'LARP_HEAP_AHEAD',
  'LARP_COPY_SLABS',
  'LARP_ONE_MAKER',
  'LARP_VIEW_SHAPES',
  'LARP_RECORD_SIDE',
  'LARP_RECORD_SIDE_PARTS',
  'LARP_VIEW_FINISH_GUARD',
]

interface QuickToggle {
  name: string
  label: string
  hint: string
}

const QUICK: Record<string, QuickToggle[]> = {
  world: [
    { name: 'LARP_WEATHER_FIX', label: 'Weather', hint: 'Weather and seasons move again' },
    { name: 'LARP_RAIN_FIX', label: 'Rain', hint: 'Rainy weather really rains' },
  ],
  picture: [
    { name: 'LARP_HDR', label: 'HDR', hint: 'For an HDR screen with HDR on in Windows' },
    { name: 'LARP_FIRST_PERSON', label: 'First person', hint: 'Play from the eyes, also in the F10 menu' },
    { name: 'LARP_ULTRAWIDE_HUD', label: 'Ultrawide HUD', hint: 'HUD in the screen corners. Off if it looks stretched' },
  ],
  qol: [
    { name: 'LARP_KEEP_AWAKE', label: 'Keep PC awake', hint: 'The PC and screen never sleep while the game runs' },
    { name: 'LARP_KEYBOARD_DRIVING', label: 'Keyboard driving', hint: 'WASD drives, space handbrake' },
    { name: 'LARP_FLIGHT_KEYS', label: 'Keyboard flying', hint: 'Keyboard controls in the pilot seat' },
    { name: 'LARP_FLIGHT_MOUSE', label: 'Mouse flying', hint: 'The mouse pitches and rolls planes and helis' },
    { name: 'LARP_LMB_MELEE', label: 'Click to punch', hint: 'Left click melees when unarmed' },
    { name: 'LARP_MOUSE_SWIPE', label: 'Fast swipes', hint: 'Quick mouse flicks are no longer dropped' },
    { name: 'LARP_KBM_RETURN', label: 'Mouse takes over', hint: 'Keyboard and mouse get control back when the pad rests' },
  ],
  pad: [
    { name: 'LARP_DS_HAPTICS', label: 'Haptics', hint: 'DualSense audio haptics on the actuators' },
    { name: 'LARP_DS_BT_HAPTICS', label: 'Bluetooth', hint: 'Play DualSense haptics over Bluetooth when Haptics and rumble are on. USB takes priority.' },
    { name: 'LARP_DS_TRIGGERS', label: 'Triggers', hint: "The game's DualSense trigger effects" },
    { name: 'LARP_PAD_HIDES_CURSOR', label: 'Hide pointer', hint: 'The mouse pointer hides while a pad is used' },
    { name: 'LARP_PERF_PAD', label: 'L3 + R3', hint: 'Hold both stick buttons for one second to cycle F9. The game also sees these presses.' },
  ],
}

const MAX_HISTORY_LINES = 80000
const MODE_KEY = 'causeway.mode'
const GROUPED_KEY = 'causeway.grouped'
const HOME_MORE_KEY = 'causeway.homeMore'
const THEME_KEY = 'causeway.theme'
const UI_SCALE_KEY = 'causeway.uiScale'
const RAIL_KEY = 'causeway.railCollapsed'
const BG_KEY = 'causeway.bg'
const BG_SCRIM_KEY = 'causeway.bgScrim'
const app = document.querySelector<HTMLDivElement>('#app')!

/* state */
let snap: Snapshot | undefined

/** the file name at the end of a Windows path */
function baseName(path: string | undefined, fallback: string): string {
  const name = (path ?? '').split(/[\\/]/).pop()
  return name || fallback
}

/** the daily script's name in this install: launch.ps1 (release) or launch-200-fix.ps1 (older rigs) */
function scriptName(): string {
  return baseName(snap?.paths.src, 'launch.ps1')
}

/** the game exe's name in this install: larp.exe or larp-200-fix.exe */
function exeName(): string {
  return baseName(snap?.paths.exe, 'larp.exe')
}
let tab: Tab = 'play'
let theme: Theme = loadTheme()
let busy = false
let starting = false
// Only the current launcher knows which trial it actually started. The
// selected saved profile still describes what a normal start will use.
let trialProfile: Review['request'] | undefined
let launchAttempt = 0
/** prepare shaders runs (status says so; its larp-200-fix.exe is not the game) */
let preparing = false
let notice: { text: string; error: boolean } | undefined
let paletteOpen = false
/** the switch shown in the details view; '' when it is closed */
let infoName = ''
let infoReturn: HTMLElement | null = null
let tokensOpen = false
let colorSaveTimer: number | undefined
let copyFeedbackTimer: number | undefined
let switchSearch = ''
let changedOnly = false
let showDev = false
let logLines: LogLine[] = []
let logFilter: LogFilter = 'all'
let logOffset: number | null = null
let logStamp: string | null = null
let logExists = false
let latestPad: PadReport = 'none'
let latestMotion: MotionReport = 'none'
let autoScroll = true
let mode: Mode = loadMode()
let runs: Run[] = []
let runsLoaded = false
let diffLines: DiffLine[] | undefined
let liveFps: LiveFrame | null = null
/** the latest run's live frame-generation failure seen in play.log (null: none) */
let fgIssue: ReturnType<typeof fgLogIssue> = null
let fgNotified = false
let grouped = loadFlag(GROUPED_KEY, true)
/** the home shows the most used rows; the rest sit behind "more settings" */
let homeMore = loadFlag(HOME_MORE_KEY, false)
let look = playLook(store(LOOK_KEY))
let sessionsVisible = false
/** the last session's recap for the play-page card (null until the backend answers) */
let recap: SessionRecap | null = null
let recapLoading = false
let recapFailed = false
let recapRequest = 0
let recapTask: Promise<void> | undefined
let historyRequest = 0
/** the recap's Details panel (full stats chips, secondary issues, summary actions): in-memory only, starts closed */
let recapDetailsOpen = false
const RECAP_DISMISS_KEY = 'causeway.recapDismissed'
/** recent sessions for the history card under the recap (null until the backend answers) */
let history: SessionHistory | null = null
/** the last history load failed (distinct from still loading, so the card does not spin forever) */
let historyFailed = false
let sessionsLoading = false
/** the history card starts expanded; the collapse choice is remembered on this PC only (localStorage) */
let historyCollapsed = historyCollapsedFrom(store(HISTORY_COLLAPSED_KEY))
/** which history rows are expanded: in-memory only, keyed like the recap dismiss key */
const historyOpen = new Set<string>()
let sessionMarks = readMarks(store(SESSION_MARKS))
const sessionDrafts = new Map<string, string>()
let historyFull = false
/** comfort/compact spacing, remembered on this PC only */
let density: Density = storedDensity()
/** the Ctrl+K command palette overlay (src/command.ts): open state, query, selection, focus return */
let commandOpen = false
let commandQuery = ''
let cachedCommands: CommandItem[] | null = null
let commandSel = 0
/** the results as last drawn: Enter and row clicks run exactly the highlighted drawn
 * item, never a list recomputed after the draw (a snapshot reload in between could
 * otherwise change which item a given index points at) */
let commandDrawn: CommandItem[] = []
let commandReturn: HTMLElement | null = null
let railCollapsed = loadFlag(RAIL_KEY, false)
let menuOpen = false
let menuSig = ''
const closedGroups = new Set<string>(['new'])
/** what the console shows: 'live' follows the running game, else the name of a run's log */
let logSource = 'live'
let historyLines: LogLine[] = []
let historyLoading = false
let logSearch = ''
let profileDraft = ''
let rememberCap = true
/** hardware preset review and one-click apply state */
let hwPreviewOpen = false
let hwPreviewId = ''
let hwPreview: HardwarePresetPreview | undefined
let hwPreviewError = ''
let hwBusyId = ''
/** share setup: the pasted code and what it would change, until confirmed or cancelled */
let setupDraft = ''
let setupPreview: SetupRead | null = null
/** Settings > Desktop shortcut: request in flight, and the last inline result */
let shortcutBusy = false
let shortcutStatus = ''
let shortcutStatusError = false
/** the intro card shown, -1 when the intro is closed */
let tourIndex = -1
let tourReturn: HTMLElement | null = null
/** the intro waits for the game to close; this stops it from opening twice in one session */
let tourDone = loadFlag(WELCOME_KEY, false)
let tourSteps = tourFor(loadFlag(ONBOARD_KEY, false))
const tourClock = new WelcomeClock()
/** which way the last card change went, for the slide: 1 on, -1 back, 0 none */
let tourDir = 0
/** the what's new sheet, while it is shown */
let news: News | null = null
/** the sheet's layer section lists every build, not only the installed one */
let layerAll = false
/** the game-file repair is running; disables its button until the backend answers */
let payloadRepairing = false
/** the switches page shows only the switches marked new */
let newOnly = false
/** the key switch waiting for a key press; '' when none */
let binding = ''
/** the damaged-file note already shown this session */
let stateNoteShown = ''
/** settings shows the latest three rollbacks; the rest open under "older builds" */
let rbOlderOpen = false
/** the folders menu of the rail */
let foldersOpen = false

/* ============================================================================
 * utilities
 * ============================================================================ */

function el<T extends HTMLElement = HTMLElement>(id: string): T | null {
  return document.getElementById(id) as T | null
}

function esc(value: unknown): string {
  return String(value ?? '').replace(/[&<>"']/g, ch => ({
    '&': '&amp;',
    '<': '&lt;',
    '>': '&gt;',
    '"': '&quot;',
    "'": '&#39;',
  })[ch]!)
}

function short(name: string): string {
  return name.replace(/^LARP_/, '').toLowerCase()
}

function sw(name: string): SwitchView | undefined {
  return snap?.switches.find(s => s.name === name)
}

function isOn(name: string): boolean {
  return !!sw(name)?.eff.on
}

function variant(name: string, test: (val: string) => boolean): string | undefined {
  return sw(name)?.lines.find(l => test(l.val))?.val
}

const isPack = (v: string) => /shader-packs/i.test(v)

function running(): boolean {
  return !!snap?.running
}

function overrides(): SwitchView[] {
  return snap?.switches.filter(s => s.overridden) ?? []
}

/** everything that makes this launch differ from the daily one */
function changeCount(): number {
  return overrides().length + (snap?.seriesS ? 1 : 0) + (snap?.intro ? 1 : 0)
}

/** each thing that differs from daily, in the words of its row: "shader set: forks" */
function changeNames(): string[] {
  const out: string[] = []
  if (snap?.seriesS) out.push('Console: Series S')
  if (snap?.intro) out.push('Intro video: On')
  for (const s of overrides()) {
    const f = featureOf(s)
    if (s.name === 'LARP_COOP_NAME' || s.name === 'LARP_COOP') {
      out.push(f.label + (s.eff.on ? ' (set)' : ' (off)'))
    } else if (s.name === SHADER_SWITCH) {
      const cur = shaderOpts().find(o => o.current)
      out.push(`Shader set: ${cur ? cur.label : 'Unset'}`)
    } else {
      out.push(`${f.label}: ${stateText(s, f, s.eff)}`)
    }
  }
  return out
}

/** "shader set: forks" for one change, "3 changes: a, b, c" for more, cut after `max` names */
function changeSummary(max = 3): string {
  const names = changeNames()
  if (!names.length) return ''
  if (names.length === 1) return names[0]
  const labels = names.map(n => n.split(':')[0])
  const more = labels.length - max
  return `${names.length} changes: ${labels.slice(0, max).join(', ')}${more > 0 ? ` +${more} more` : ''}`
}

function loadFlag(key: string, fallback: boolean): boolean {
  try {
    const v = localStorage.getItem(key)
    return v === null ? fallback : v === '1'
  } catch {
    return fallback
  }
}

function saveFlag(key: string, value: boolean): void {
  try {
    localStorage.setItem(key, value ? '1' : '0')
  } catch {
    // storage unavailable: the choice lasts for this session
  }
}

function loadMode(): Mode {
  try {
    return localStorage.getItem(MODE_KEY) === 'advanced' ? 'advanced' : 'easy'
  } catch {
    return 'easy'
  }
}

function plural(n: number, one: string, many = one + 's'): string {
  return `${n.toLocaleString()} ${n === 1 ? one : many}`
}

/* ============================================================================
 * runs: what the logs in play\logs say about each session
 * ============================================================================ */

function duration(sec: number): string {
  if (sec < 60) return `${sec} s`
  const m = Math.round(sec / 60)
  if (m < 60) return `${m} min`
  return `${Math.floor(m / 60)} h ${String(m % 60).padStart(2, '0')} min`
}

/** when a run ended, in local time: "today 17:18", "yesterday 20:21", "12-07 20:21" */
function runWhen(r: Run): string {
  const d = r.summary.ended ? new Date(r.summary.ended + 'Z') : null
  if (!d || Number.isNaN(d.getTime())) return r.latest ? 'Latest' : r.label
  const pad = (n: number) => String(n).padStart(2, '0')
  const hm = `${pad(d.getHours())}:${pad(d.getMinutes())}`
  const day = (x: Date) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime()
  const gap = Math.round((day(new Date()) - day(d)) / 86400000)
  if (gap === 0) return `Today ${hm}`
  if (gap === 1) return `Yesterday ${hm}`
  return `${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${hm}`
}

type Fact = { text: string; tone?: 'ok' | 'warn' | 'danger'; tip?: string }

/** a run in plain words; the exit code is not in the log, the way it ended is */
const CAUSE_TIPS: Record<string, string> = {
  'the graphics driver reset (a gpu crash)': 'Try a lower render scale or frame cap, or go back to usual. A fresh GPU driver can help too.',
  'it ran out of memory': 'Close other apps, or go back to usual: some experiments use more memory.',
  'the game layer stopped on an internal error (a panic)': 'Open the console on this run for the line. Going back to usual usually avoids it.',
  'the game crashed (access violation)': 'Go back to usual, or roll back the exe in settings if it keeps happening.',
  'the game crashed inside the title (unhandled Windows exception)': 'The layer logged an unhandled Windows exception from the game; the log has the code.',
}

function runFacts(r: Run): Fact[] {
  const s = r.summary
  if (!s.started) {
    return [{ text: 'Stopped before the game got going', tone: 'warn', tip: 'The log has only the start banner' }]
  }
  const facts: Fact[] = [{ text: duration(s.seconds) }]
  if (s.fps !== null) {
    facts.push({
      text: `About ${fpsText(fromFps(s.fps))}`,
      tip: `Typical game frames a second and the time of one frame, before frame generation${s.fpsLow !== null ? `. Slow stretches: ${Math.round(s.fpsLow)}` : ''}`,
    })
  }
  facts.push(
    s.freezes
      ? {
          text: plural(s.freezes, 'freeze'),
          tone: s.freezes > 20 ? 'warn' : undefined,
          tip: `5 second stretches with a frame of 250 ms or more. Longest: ${Math.round(s.longestMs)} ms`,
        }
      : { text: 'No freezes', tone: 'ok', tip: 'No frame took 250 ms or more' },
  )
  if (s.errors) facts.push({ text: plural(s.errors, 'error'), tone: 'danger', tip: s.firstError })
  if (s.cleanEnd) facts.push({ text: 'Closed normally', tone: 'ok' })
  else if (r.latest && running()) facts.push({ text: 'Still running', tone: 'ok' })
  else if (s.cause) facts.push({ text: `Crashed: ${s.cause}${s.fault ? ` (${s.fault})` : ''}`, tone: 'danger', tip: adviceFor(s.cause, s.fault)?.text ?? CAUSE_TIPS[s.cause] ?? 'From the first crash sign in the log' })
  else facts.push({ text: 'Did not close cleanly', tone: 'warn', tip: 'The log has no goodbye line: a crash, or the console window was closed' })
  return facts
}

/** the advice for a crash cause; an old driver (pc setup's driver row) comes first for a gpu reset */
function adviceFor(cause: string, fault = ''): CrashAdvice | null {
  return crashAdvice(cause, !!pcChecks?.some(c => c.id === 'driver' && c.tone === 'warn'), fault)
}

/** the button under crash advice: each one runs an existing action (see onAction) */
function adviceButtonHtml(a: CrashAdvice): string {
  const off = running() || starting || (a.action === 'prepare' && !!prep)
  return `<button type="button" class="btn sm" data-action="advice-${a.action}"${off ? ' disabled' : ''}>${esc(a.label)}</button>`
}

function factsHtml(facts: Fact[]): string {
  return facts
    .map(f => `<span class="cw-fact${f.tone ? ' is-' + f.tone : ''}"${f.tip ? ` title="${esc(f.tip)}"` : ''}>${esc(f.text)}</span>`)
    .join('<span class="cw-fact-sep" aria-hidden="true">·</span>')
}

// While playing in another window leave the live monitor and warnings
// running, but stop polling the pad and repainting unrelated controls.
const QUIET_GAME_KEY = 'causeway.quietGame'
let quietInGame = false
let syncPadTimer: (() => void) | undefined
let testingPad = false
let reviewingF10 = false
let guardPad = true

function gamepads(): Gamepad[] {
  try { return [...(navigator.getGamepads?.() ?? [])].filter((p): p is Gamepad => !!p && p.connected) }
  catch { return [] }
}

function syncGameFocus(focused = document.hasFocus()): void {
  const quiet = running() && (document.hidden || !focused) && store(QUIET_GAME_KEY) !== '0'
  if (quiet === quietInGame) return
  quietInGame = quiet
  document.documentElement.classList.toggle('quiet-game', quiet)
  syncPadTimer?.()
  if (quiet && padLoop) {
    window.clearTimeout(padLoop)
    padLoop = 0
  } else if (!quiet && tab === 'settings' && el('pad-check')) startPadCheck()
}

/* controller navigation (idea from vicestation by nicknrss, gpl-3.0): d-pad moves, a picks, b goes back,
 * lb/rb change page, y plays. only while this window has focus, never while the game runs. */
function startGamepad(): void {
  const held = new Set<number>()
  let slot = -1
  const buttons = [0, 1, 3, 4, 5, 12, 13, 14, 15]
  const release = () => { held.clear(); guardPad = true }
  window.addEventListener('blur', release)
  window.addEventListener('gamepaddisconnected', release)
  const focusables = (): HTMLElement[] =>
    [...(tourIndex >= 0 ? el('tour-drawer') ?? document : document).querySelectorAll<HTMLElement>('button:not([disabled]), select:not([disabled]), input:not([disabled]), [tabindex="0"]')].filter(
      e => e.offsetParent !== null,
    )
  const move = (step: number) => {
    const list = focusables()
    if (!list.length) return
    const i = list.indexOf(document.activeElement as HTMLElement)
    const next = list[(i + step + list.length) % list.length]
    next.focus()
    next.scrollIntoView({ block: 'nearest' })
  }
  const page = (step: number) => {
    const navs = [...document.querySelectorAll<HTMLButtonElement>('.nav-item[data-tab]')].filter(b => b.offsetParent !== null)
    if (!navs.length) return
    const i = navs.findIndex(b => b.dataset.tab === tab)
    navs[(i + step + navs.length) % navs.length].click()
  }
  const press = (b: number) => {
    if (tourIndex >= 0) {
      // the intro: a goes on (or presses its own button when that has focus), b goes back or skips
      const active = document.activeElement as HTMLElement | null
      if (b === 0 && active?.closest('#tour-drawer') && active.matches('button,input')) active.click()
      else if (b === 0) tourNext()
      else if (b === 1) tourBack()
      else if (b === 12 || b === 14 || b === 13 || b === 15) {
        tourClock.manual()
        move(b === 12 || b === 14 ? -1 : 1)
      }
      return
    }
    const active = document.activeElement as HTMLElement | null
    // a field has focus: a, y, lb and rb do nothing there; b and the d-pad still leave it
    if (isTypingTarget(active as HTMLInputElement | null) && padIgnoredWhileTyping(b)) return
    if (b === 0) active?.click()
    else if (b === 1) {
      const esc = new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })
      active?.dispatchEvent(esc)
      if (tab !== 'play') selectTab('play')
    } else if (b === 3) {
      // y only ever starts the game; closing it is in the play menu
      if (!running()) void launch()
    }
    else if (b === 4) page(-1)
    else if (b === 5) page(1)
    else if (b === 12 || b === 14) move(-1)
    else if (b === 13 || b === 15) move(1)
  }
  let timer = 0
  const read = () => {
    // A button held when entering or leaving the tester must never start
    // the game. Re-arm only after one neutral sample from the same slot.
    if (!document.hasFocus() || document.hidden || running() || reviewingF10 || testingPad) return release()
    for (const pad of gamepads()) {
      if (pad.mapping !== 'standard') continue
      if (slot !== pad.index) {
        release()
        slot = pad.index
      }
      if (guardPad) {
        guardPad = buttons.some(b => !!pad.buttons[b]?.pressed)
        return
      }
      for (const b of buttons) {
        const down = !!pad.buttons[b]?.pressed
        if (down && !held.has(b)) press(b)
        if (reviewingF10 || testingPad) return release()
        if (down) held.add(b)
        else held.delete(b)
      }
      return
    }
    release()
  }
  syncPadTimer = () => {
    if (quietInGame) {
      if (timer) window.clearInterval(timer)
      timer = 0
      release()
    } else if (!timer) timer = window.setInterval(read, 90)
  }
  syncPadTimer()
}

/** when this launcher first saw the game running (0 = not running) */
let runStartedAt = 0

function liveTimeText(): string {
  return runStartedAt ? `Playing for ${duration(Math.round((Date.now() - runStartedAt) / 1000))}` : ''
}

function lastRunHtml(): string {
  if (running()) {
    const fps = liveFps === null ? 'Waiting for the first frames' : `${fpsText(liveFps)} right now`
    return `<span class="cw-last-label">Now</span><button type="button" class="link-btn cw-fact is-ok" data-tab="monitor" id="live-fps" title="Open the FPS monitor for frame times and reported output">${esc(fps)}</button><span class="cw-fact" id="live-time">${esc(liveTimeText())}</span>`
  }
  if (!runsLoaded) return `<span class="cw-last-label">Last run:</span><span class="cw-fact">Reading the logs...</span>`
  const r = runs[0]
  if (!r) return `<span class="cw-last-label">Last run:</span><span class="cw-fact">None yet</span>`
  return runVerdictHtml(r)
}

/** the last session in one short line: "last run: 6 min, 26 fps, 1 error". the log link only after an error */
function runVerdictHtml(r: Run): string {
  const s = r.summary
  const log = `<button type="button" class="link-btn cw-see-run" data-action="see-run" title="Open this session's log in the console">See the log</button>`
  const label = `<span class="cw-last-label" title="${esc(`${runWhen(r)}\n${r.name}`)}">Last run:</span>`
  if (!s.started) {
    return `${label}<span class="cw-fact is-warn">Stopped before the game got going</span>${log}`
  }
  const parts: string[] = [esc(duration(s.seconds))]
  if (s.fps !== null) parts.push(esc(fpsText(fromFps(s.fps))))
  if (s.freezes > 20) parts.push(`<span class="cw-fact is-warn" title="${esc(`longest: ${Math.round(s.longestMs)} ms`)}">${plural(s.freezes, 'freeze')}</span>`)
  if (s.errors) parts.push(`<span class="cw-fact is-danger" title="${esc(s.firstError)}">${plural(s.errors, 'error')}</span>`)
  let next = ''
  let advice: CrashAdvice | null = null
  if (!s.cleanEnd && !(r.latest && running())) {
    if (s.cause) {
      parts.push(`<span class="cw-fact is-danger">Crashed</span>`)
      advice = adviceFor(s.cause, s.fault)
      next = advice?.text ?? CAUSE_TIPS[s.cause] ?? `${s.cause}. The log has the first crash sign.`
    } else {
      parts.push(`<span class="cw-fact is-warn" title="A crash, or the console window was closed">Did not close cleanly</span>`)
    }
  }
  const bad = s.errors > 0 || !!s.cause
  return `${label}<span class="cw-verdict">${parts.join(', ')}</span>${bad ? log : ''}${next ? `<span class="cw-next">${esc(next)}${advice ? ` ${adviceButtonHtml(advice)}` : ''}</span>` : ''}`
}

let runsLoading = false
async function loadRuns(): Promise<void> {
  if (runsLoading) return
  runsLoading = true
  try {
    runs = await invoke<Run[]>('runs')
    runsLoaded = true
    for (const host of document.querySelectorAll<HTMLElement>('[data-last-run]')) host.innerHTML = lastRunHtml()
    if (tab === 'console' && mode === 'advanced') drawRunPicker()
  } catch {
    // the logs folder may not exist yet
    runsLoaded = true
  } finally {
    runsLoading = false
    const gpu = el('pc-gpu')
    if (gpu) gpu.textContent = gpuText()
    drawFacts()
    drawPlayTime()
  }
}

async function loadDiff(): Promise<void> {
  try {
    diffLines = await invoke<DiffLine[]>('diff')
  } catch {
    diffLines = []
  }
  const host = el('diff-host')
  if (host) host.innerHTML = diffHtml()
  const count = el('diff-count')
  if (count) count.textContent = diffCountText()
}

/* ============================================================================
 * notices
 * ============================================================================ */

/** tauri and windows errors in plain words: no "Error:" prefixes, no os error codes, a capital first letter */
function friendly(text: unknown): string {
  return String(text)
    .replace(/^(error|uncaught \(in promise\)):\s*/i, '')
    .replace(/\s*\(os error \d+\)/gi, '')
    .replace(/access is denied\.?/i, 'Windows said no (access denied). Is the game or another window using it?')
    .trim()
    .replace(/^[a-z]/, c => c.toUpperCase())
}

let noticeTimer = 0
function setNotice(text?: unknown, error = false): void {
  window.clearTimeout(noticeTimer)
  notice = text === undefined || text === '' ? undefined : { text: error ? friendly(text) : String(text), error }
  // good news fades by itself; an error stays until it is dismissed
  if (notice && !error) {
    const shown = notice
    noticeTimer = window.setTimeout(() => {
      if (notice !== shown) return
      // fades out first; a notice set meanwhile wins
      el('notice')?.classList.add('is-leaving')
      noticeTimer = window.setTimeout(() => {
        if (notice === shown) setNotice()
      }, 240)
    }, 9000)
  }
  const host = el('notice')
  if (!host) return
  host.classList.remove('is-leaving')
  if (!notice) {
    host.hidden = true
    return
  }
  host.hidden = false
  host.classList.toggle('error', notice.error)
  host.innerHTML = `<span>${esc(notice.text)}</span>
    <button type="button" class="notice-close" data-action="dismiss-notice" aria-label="Dismiss">${icons.close}</button>`
  host.scrollIntoView({ block: 'nearest', behavior: 'smooth' })
}

/* ============================================================================
 * theme (kept in the webview's local storage, not in launcher.json)
 * ============================================================================ */

function loadTheme(): Theme {
  try {
    const raw = localStorage.getItem(THEME_KEY)
    if (raw) {
      const t = JSON.parse(raw) as Theme
      if (t && typeof t.preset === 'string' && t.colors && typeof t.colors === 'object') return t
    }
  } catch {
    // a broken entry falls back to Coast
  }
  return buildThemeForPreset('coast')
}

function saveTheme(): void {
  try {
    localStorage.setItem(THEME_KEY, JSON.stringify(theme))
  } catch {
    // storage unavailable: the theme lasts for this session
  }
}

function scheduleColorSave(): void {
  window.clearTimeout(colorSaveTimer)
  colorSaveTimer = window.setTimeout(saveTheme, 220)
}

/* ============================================================================
 * backend calls
 * ============================================================================ */

/** a saved choice that equals the daily value changes no line of the run copy: the diff shows
 * nothing for it, so it does not count as a change anywhere (rows, badges, counts). A name with
 * two active lines is the exception: there the choice does rewrite the script. */
function tidySnap(): void {
  cachedCommands = null
  choices.sync(captureChoices(snap))
  if (profileReview && !stillCurrent(snap, profileReview)) profileReview = null
  if (filesPanel && (!snap || !fileCurrent(snap, filesPanel))) filesPanel = null
  for (const s of snap?.switches ?? []) {
    s.configured ??= s.overridden
    if (!s.overridden) continue
    const same = s.eff.on === s.def.on && (!s.eff.on || s.eff.val.toLowerCase() === s.def.val.toLowerCase())
    if (same && s.lines.filter(l => !l.off).length <= 1) s.overridden = false
  }
}

let primaryScreen: ScreenMode | null = null
async function reload(): Promise<void> {
  const [state, screen] = await Promise.all([
    invoke<Snapshot>('load'), invoke<ScreenMode | null>('primary_screen').catch(() => null),
  ])
  snap = state
  primaryScreen = screen
  tidySnap()
  setBundledPending(snap?.layerPending ?? null, !!snap?.manualLayer)
  if (snap.error) setNotice(snap.error, true)
  else noteState()
}

/** a damaged launcher.json and the copy used instead: one line, once a session */
function noteState(): void {
  const note = snap?.stateNote
  if (!note || note === stateNoteShown) return
  stateNoteShown = note
  setNotice(note)
}

// writes run one after another: a click made while one is saving waits its turn, never dropped
let applyChain: Promise<void> = Promise.resolve()
// Keep changes in this window only. Each successful write provides the
// revision the next undo or redo must still find on disk.
const choices = new ChoiceHistory()
const UNDOABLE = new Set(['set_switches', 'reset_switch', 'reset_all', 'back_to_daily', 'apply_profile', 'set_start', 'set_frame_rate'])

function changeLabel(call: string, args: Record<string, unknown>): string {
  if (call === 'apply_profile') return 'Apply profile'
  if (call === 'set_frame_rate') return 'Frame cap'
  if (call === 'reset_all') return 'Reset switches'
  if (call === 'back_to_daily') return 'Back to usual'
  if (call === 'set_start') return args.intro != null ? 'Intro' : 'Console mode'
  if (args.frameCap != null) return 'Frame cap and switches'
  const ops = Array.isArray(args.ops) ? args.ops : []
  const name = ops.length === 1 ? ops[0]?.name : args.name
  const row = typeof name === 'string' ? sw(name) : undefined
  return row ? featureOf(row).label : ops.length ? plural(ops.length, 'switch', 'switches') : 'Launcher settings'
}

function changeButtons(lock: boolean): string {
  return (['undo', 'redo'] as const).map(direction => {
    const item = choices.next(direction)
    if (!item) return ''
    const undo = direction === 'undo'
    const count = choices.count(direction)
    const label = undo ? 'Undo' : 'Redo'
    const hint = `${label} ${item.change.label} (${undo ? 'Ctrl+Z' : 'Ctrl+Y'}). ${count} available in this session.`
    return `<button type="button" class="btn sm ghost cw-history-btn" data-action="${direction}-last"${lock ? ' disabled' : ''} aria-label="${esc(hint)}" title="${esc(hint)}">
      ${icons.revert}<span>${label}${count > 1 ? ` (${count})` : ''}</span></button>`
  }).join('')
}

function stepChoices(direction: Direction): Promise<void> {
  const run = async (): Promise<void> => {
    if (!snap || running() || starting || busy || prep || preparing || reviewingF10 || testingPad || layerBusyNow()) return
    const step = choices.next(direction)
    if (!step || !choices.sync(captureChoices(snap))) return
    busy = true
    try {
      const { cmd, args } = choiceRequest(step)
      const res = cmd === 'set_frame_rate'
        ? { snapshot: await invoke<Snapshot>(cmd, args), skipped: 0 }
        : await invoke<{ snapshot: Snapshot; skipped: number }>(cmd, args)
      snap = res.snapshot
      const exact = choices.confirm(step, captureChoices(snap), res.skipped)
      tidySnap()
      if (step.from.weather !== step.to.weather) void refreshVarWeather()
      if (res.skipped) setNotice('Restored available choices. Some switches are no longer available.')
      else if (!exact) setNotice('Settings restored. The choices on disk differ, so edit history was cleared.')
      else setNotice(`${direction === 'undo' ? 'Undid' : 'Redid'} ${step.change.label}.`)
      if (tab === 'profiles' && mode === 'advanced') void loadDiff()
    } catch (error) {
      // A failed write can be retried. Conflicting revisions must reload.
      await handleReviewError(error)
    } finally {
      busy = false
    }
    redrawPreservingFocus()
  }
  applyChain = applyChain.then(run, run)
  return applyChain
}

function apply(call: string, args: Record<string, unknown>, saved?: () => void): Promise<void> {
  const run = async (): Promise<void> => {
    busy = true
    const previous = UNDOABLE.has(call) ? captureChoices(snap) : null
    try {
      if (call === 'set_frame_rate' && args.expected == null && snap) args = { ...args, expected: snap.frameRate }
      if (previous && call !== 'set_frame_rate' && args.expected == null) args = { ...args, expected: previous.key }
      if (previous && call === 'back_to_daily') args = { ...args, expectedWeather: previous.weather }
      snap = await invoke<Snapshot>(call, args)
      if (previous) choices.record(previous, captureChoices(snap), call, changeLabel(call, args), args.frameCap != null)
      tidySnap()
      saved?.()
    } catch (error) {
      if (typeof args.expected === 'string') await handleReviewError(error)
      else setNotice(error, true)
    } finally {
      busy = false
    }
    redrawPreservingFocus()
    if (tab === 'profiles' && mode === 'advanced') void loadDiff()
    // "go back to daily" turns variable weather off too
    if (call === 'back_to_daily') void refreshVarWeather()
  }
  applyChain = applyChain.then(run, run)
  return applyChain
}

function setSwitches(ops: Op[], saved?: () => void): Promise<void> {
  // Automatic means leaving both guards intact. Picking the first literal
  // as an override would comment out the missing-folder fallback.
  if (ops.length === 1 && ops[0].name === SHADER_SWITCH && ops[0].on) {
    const s = sw(SHADER_SWITCH)
    if (s?.shaderAuto && ops[0].val === s.def.val) return apply('reset_switch', { name: SHADER_SWITCH }, saved)
  }
  return apply('set_switches', { ops: ops.map(o => ({ name: o.name, on: o.on, val: o.val ?? null })) }, saved)
}

let pendingRollback = ''
let pendingRestore = ''
let pendingDeleteBackup = ''
let pendingPrune = false
let pendingApplyAll = false
let pendingClear = false
/** the cache card's clear buttons (old caches, driver cache) and the save import, waiting for a second click */
let pendingSecond = ''
let armed: { button: HTMLButtonElement; html: string } | null = null
let armTimer = 0

/** puts back any button waiting for its second click */
function disarmAll(): void {
  window.clearTimeout(armTimer)
  if (armed?.button.isConnected) {
    armed.button.classList.remove('is-armed')
    armed.button.innerHTML = armed.html
  }
  armed = null
  pendingRollback = ''
  pendingRestore = ''
  pendingDeleteBackup = ''
  pendingPrune = false
  pendingApplyAll = false
  pendingClear = false
  pendingSecond = ''
}

let closing = false
let closeArmed = false
let closeArmTimer = 0

/** close game in the play menu while the game runs: first click arms, second click closes the clean way */
async function closeGame(): Promise<void> {
  if (!closeArmed) {
    closeArmed = true
    updateChrome()
    window.clearTimeout(closeArmTimer)
    closeArmTimer = window.setTimeout(() => {
      closeArmed = false
      updateChrome()
    }, 3500)
    return
  }
  closeArmed = false
  window.clearTimeout(closeArmTimer)
  closing = true
  updateChrome()
  try {
    await invoke('close_game')
    setNotice('Asked the game to close. It saves and shuts down in a few seconds.')
    window.setTimeout(() => {
      if (closing && running()) setNotice('Still closing. The game is saving, give it a moment.')
    }, 20000)
    window.setTimeout(() => {
      // never stuck: after a minute the menu item is a close item again
      closing = false
      updateChrome()
    }, 60000)
  } catch (error) {
    closing = false
    updateChrome()
    setNotice(`Could not close: ${friendly(error)}`, true)
  }
}

const TRAY_KEY = 'causeway.tray'
const MOTION_KEY = 'causeway.reduceMotion'
const COUCH_KEY = 'causeway.couch'

function applyMotion(): void {
  const on = store(MOTION_KEY) === '1'
  el('app-frame')?.classList.toggle('couch', store(COUCH_KEY) === '1')
  el('app-frame')?.classList.toggle('reduce-motion', on)
  document.documentElement.classList.toggle('reduce-motion-root', on)
}

function trayOn(): boolean {
  return store(TRAY_KEY) !== '0'
}

/** the first start that sends this window to the tray says so once, and how to bring it back */
const TRAY_TOLD_KEY = 'causeway.trayTold'
const TRAY_TOLD = 'This window went to the tray: click the Causeway icon by the clock and pick show to bring it back. It also comes back when the game ends.'

async function launch(mode: 'normal' | 'safe' | 'rejoin' | 'solo' = 'normal', trial?: Review['request']): Promise<void> {
  const safe = mode === 'safe', rejoin = mode === 'rejoin', solo = mode === 'solo'
  // never closes the game: that is close game in the play menu
  if (running() || prep || starting || layerBusyNow() || reviewingF10 || testingPad || sheetAnswer) return
  // Leaving the invite field can queue a write in the same click as Play.
  // A rejected edit must never fall back to the previous server.
  const saving = applyChain
  await saving
  if (running() || prep || starting || layerBusyNow() || reviewingF10 || testingPad || saving !== applyChain) return
  if (!rejoin && !solo && (coopBad || coopUncommitted || (coopJoinPicked && !hasSavedInvite()))) {
    setNotice(coopBadText || 'Finish saving the invite, choose No invite or switch off multiplayer before playing.', true)
    el('coop-code')?.focus()
    return
  }
  // Foreign loaders beside the game: name them and ask before starting.
  // Moving them aside is reversible (play\mods-off); keeping is remembered
  // for this exact set so the prompt stays off until the files change.
  let foreign: ForeignPrompt | null = null
  try {
    foreign = await invoke<ForeignPrompt | null>('foreign_check')
  } catch {
    foreign = null
  }
  if (foreign && foreign.files.length) {
    const choice = await foreignSheet(foreign)
    if (choice === 'cancel') return
    try {
      if (choice === 'move') setNotice(await invoke<string>('foreign_move'))
      else if (choice === 'keep') await invoke<string>('foreign_keep')
    } catch (error) {
      setNotice(`Could not move the files aside: ${friendly(error)}`, true)
      return
    }
  }
  if (running() || starting || sheetAnswer) return
  const attempt = ++launchAttempt
  starting = true
  updateChrome()
  // prepare shaders first (auto: only what is stale, answered in seconds when nothing is);
  // cancelled or failed, the game starts anyway and makes what is missing itself
  // the game's causeway tab can ask for a safe or a tested start: prepare with the same switches
  const start = trial ? null : solo ? 'solo' : safe ? 'safe' : await invoke<string | null>('next_start').catch(() => null)
  const prepared = await runPrepare('play', start, trial)
  if (prepared === 'failed') setNotice(prepNote, true)
  try {
    if (trial) await invoke('launch_profile', { trial })
    else await invoke(solo ? 'launch_solo' : safe ? 'launch_safe' : rejoin ? 'launch_rejoin' : 'launch')
    trialProfile = trial
    if (trial && (tab === 'profiles' || tab === 'play')) redrawPreservingFocus()
    if (!solo) coopCrash = null
    const tell = trayOn() && store(TRAY_TOLD_KEY) !== '1'
    if (tell) storeSet(TRAY_TOLD_KEY, '1')
    const said =
      trial
        ? 'Playing this profile once. The next normal start uses your saved choices.'
        : solo
        ? 'Playing solo this time. VISE, native mods, Variable Weather and co-op are off. Your graphics settings still apply.'
        : start === 'safe'
        ? 'Safe start: Series S, no frame generation, fast ray tracing, copy slabs off, this time only. Saves backed up.'
        : start === 'tested'
          ? 'Tested start: the usual script as it is, without your choices, this time only.'
        : prepared === 'cancelled'
          ? 'Started without finished shaders: expect stutter while the game makes what is missing.'
          : tell
            ? 'Saves backed up, game started.'
            : 'Saves backed up, game started. This window steps aside.'
    setNotice(tell ? `${said} ${TRAY_TOLD}` : said)
    savesInfo = undefined
    window.setTimeout(() => {
      if (trayOn()) void invoke('to_tray').catch(() => void getCurrentWindow().minimize())
      else void getCurrentWindow().minimize()
    }, 400)
  } catch (error) {
    starting = false
    updateChrome()
    setNotice(`Could not start: ${friendly(error)}`, true)
    return
  }
  window.setTimeout(() => {
    if (attempt !== launchAttempt || !starting) return
    starting = false
    if (!running() && trialProfile) {
      trialProfile = undefined
      redrawPreservingFocus()
    } else updateChrome()
  }, 6000)
}

let achPolledAt = 0
/** reads the achievement records and redraws the page if it is open and something changed */
async function refreshAchievements(announce: boolean): Promise<void> {
  achPolledAt = Date.now()
  if (!(await pollAchievements(announce)) || tab !== 'achievements') return
  // an open dropdown would close under a redraw
  if (document.activeElement?.tagName === 'SELECT') return
  drawAchievements()
}

function drawAchievements(): void {
  const pane = el('pane')
  if (!pane || tab !== 'achievements') return
  pane.innerHTML = renderAchievements()
  updateChrome()
}

async function pollStatus(): Promise<void> {
  if (!snap) return
  try {
    const st = await invoke<Status>('status')
    const changed = st.running !== snap.running || st.build !== snap.build
      || (st.streamlineFiles != null && st.streamlineFiles !== snap.streamlineFiles)
    if (st.streamlineFiles != null) snap.streamlineFiles = st.streamlineFiles
    const cacheChanged = st.running !== snap.running || st.build !== snap.build
      || !!st.preparing !== preparing || st.srcStamp !== snap.srcStamp
    preparing = !!st.preparing
    resumeUpdates(st.running || preparing || starting)
    const ended = snap.running && !st.running
    snap.running = st.running
    snap.build = st.build
    if (st.running) starting = false
    if (cacheChanged) {
      invalidateCounts()
      refreshCounts()
    }
    if (!st.running && !starting) trialProfile = undefined
    // the intro and the what's new sheet never sit over a running game; the intro comes back after it
    if (st.running && tourIndex >= 0) closeTour(false)
    if (st.running && news) closeNews(false)
    if (st.running && binding) stopBinding()
    const wasRunning = runStartedAt > 0
    if (st.running && !runStartedAt) runStartedAt = Date.now()
    if (!st.running) runStartedAt = 0
    if (wasRunning !== runStartedAt > 0) discordPoke()
    if (!st.running) liveFps = null
    // the game's achievement records: every 10 s while it runs, and once more when it ends
    if ((st.running && Date.now() - achPolledAt >= 10_000) || ended) void refreshAchievements(true)
    // the daily script joins the log a moment after the game ends
    if (ended) {
      if (closing) setNotice('The game closed cleanly.')
      closing = false
      window.setTimeout(() => {
        void loadRuns()
        // Invalidate stale replies as well as cached summaries. Avoid any
        // background history scan while both panels are closed.
        recapRequest++
        historyRequest++
        recapTask = undefined
        recapLoading = sessionsLoading = false
        recap = null
        history = null
        if (tab === 'play' && sessionsVisible) void loadHistory(true)
        else if (tab === 'play' && homeMore && gameSection === 'graphics') void loadRecap()
      }, 2500)
      // the game is gone: bring the launcher back with the last session's summary
      void invoke('from_tray').catch(() => undefined)
      window.setTimeout(() => void loadCoopCrash(), 3000)
      window.setTimeout(() => void loadCoopRecap(), 3200)
      const win = getCurrentWindow()
      void win.unminimize().then(() => win.setFocus()).catch(() => undefined)
      void loadSaves()
    }
    maybeStartTour()
    void refreshInvite()
    if (st.srcStamp === snap.srcStamp) maybeShowNews()
    else {
      // the daily script changed under us: read it again
      await reload()
      maybeShowNews()
      redrawPreservingFocus()
      return
    }
    if (changed) {
      // an open dropdown would close under a redraw: only the chrome changes then
      const picking = document.activeElement?.tagName === 'SELECT'
      if (!picking && (tab === 'play' || tab === 'settings' || tab === 'profiles' || tab === 'setup')) redrawPreservingFocus()
      else updateChrome()
    }
  } catch {
    // the next tick tries again
  }
}

/* ============================================================================
 * chrome: rail, title, footer
 * ============================================================================ */

function playTitleHtml(): string {
  if (running()) return 'GTA VI is <b>running</b>'
  if (starting) return 'Starting <b>GTA VI</b>'
  if (snap?.error) return 'Not <b>ready</b>'
  if (preparing) return 'Preparing <b>shaders</b>'
  if (gameMismatch()) return 'Check <b>game files</b>'
  return 'Ready to play'
}

function pageTitleHtml(): string {
  switch (tab) {
    case 'play':
      return playTitleHtml()
    case 'updates':
      return 'Updates and <b>news</b>'
    case 'achievements':
      return 'Achievements'
    case 'friends':
      return 'Friends'
    case 'switches':
      return 'Switches'
    case 'profiles':
      return 'Profiles'
    case 'setup':
      return 'PC <b>setup</b>'
    case 'support':
      return 'Support'
    case 'console':
      return 'Console'
    case 'monitor':
      return 'FPS <b>monitor</b>'
    case 'settings':
      return 'Settings'
  }
}

function pageMeta(): string {
  if (!snap) return ''
  switch (tab) {
    case 'updates':
      return 'Launcher and layer versions, what changed and how updates land.'
    case 'achievements':
      return achievementsMeta()
    case 'friends':
      return friendsMeta()
    case 'play':
      if (snap.error) return 'The usual launcher script was not found, so there is nothing to start yet.'
      if (running()) return 'Close the game to change these.'
      {
        const sec = playSeconds()
        return sec === null ? '' : `Play time ${duration(sec)}`
      }
    case 'switches':
      return `${snap.switches.length} switches. Star a control to use it in Play → Game settings → Favorites.`
    case 'profiles':
      return 'Open Details to compare a setup with your current settings before switching.'
    case 'console':
      return consoleMeta()
    case 'monitor':
      return 'Live while the game runs. The latest log stays available after you quit.'
    case 'setup':
      return 'Windows settings that help the game. Nothing changes until you click a fix.'
    case 'support':
      return 'Share a report or review a settings code.'
    case 'settings':
      return ''
  }
}

function refreshRailGpuBadge(): void {
  const gpuBadge = el('rail-gpu-badge')
  if (!gpuBadge) return
  const gpu = detectedGpu() ?? iniAuditDetected?.gpu ?? null
  if (gpu?.name) {
    const vram = gpu.vramMb >= 1024 ? ` · ${Math.round(gpu.vramMb / 1024)} GB` : ''
    const drvCheck = pcChecks?.find(c => c.id === 'driver')?.detail ?? ''
    const drvMatch = /\b\d{3}\.\d{2}\b/.exec(drvCheck)
    const driver = drvMatch ? ` · ${drvMatch[0]}` : ''
    gpuBadge.hidden = false
    const text = gpuBadge.querySelector<HTMLElement>('.gc-rail-gpu-text')
    if (text) text.textContent = gpu.name.replace(/^NVIDIA GeForce\s+/i, '').replace(/^AMD Radeon\s+/i, '') + vram + driver
    gpuBadge.title = `${gpu.name}${vram}${driver}`
  } else {
    gpuBadge.hidden = true
  }
}

function updateChrome(): void {
  syncGameFocus()
  for (const btn of document.querySelectorAll<HTMLButtonElement>('[data-tab]')) {
    if (!btn.classList.contains('nav-item')) continue
    const selected = btn.dataset.tab === tab
    // A delayed PC check can repaint the rail twice during play. Keep
    // navigation quiet without suppressing actual selection changes.
    const title = railCollapsed ? (btn.querySelector('.nav-label')?.textContent ?? '') : ''
    const index = selected ? 0 : -1
    if (quietInGame && btn.getAttribute('aria-selected') === String(selected)
      && btn.tabIndex === index && btn.title === title) continue
    btn.setAttribute('aria-selected', String(selected))
    btn.tabIndex = index
    btn.title = title
  }
  const collapse = el('rail-collapse')
  if (collapse) {
    collapse.setAttribute('aria-pressed', String(railCollapsed))
    collapse.title = railCollapsed ? 'Show the names again' : 'Shrink the menu to icons'
    collapse.setAttribute('aria-label', collapse.title)
  }
  drawPlayTime()
  drawChip()
  syncPlayMenu()
  const pill = el('nav-badge-switches')
  if (pill) {
    const n = overrides().length
    pill.hidden = n === 0
    pill.textContent = String(n)
    pill.title = `${plural(n, 'switch')} changed from usual`
  }
  const setupPill = el('nav-badge-setup')
  if (setupPill) {
    const n = pcTodo().length
    setupPill.hidden = n === 0
    setupPill.textContent = String(n)
    setupPill.title = `${plural(n, 'thing')} worth fixing`
  }
  const consoleDot = el('nav-dot-console')
  if (consoleDot) consoleDot.hidden = !running()

  const dot = el('rail-status-dot')
  const text = el('rail-status-text')
  if (dot && text) {
    const status = text.closest('button')
    if (status) status.title = running() ? 'Show the log' : 'Open Play'
    dot.className = 'dot'
    text.title = ''
    if (!snap) {
      dot.classList.add('warn')
      text.textContent = 'Reading the usual script...'
    } else if (snap.error) {
      dot.classList.add('danger')
      text.textContent = `${scriptName()} not found`
    } else if (closing) {
      dot.classList.add('warn')
      text.textContent = 'Closing. The game is saving...'
    } else if (running()) {
      dot.classList.add('live')
      text.textContent = liveRateText()
    } else if (starting) {
      dot.classList.add('live')
      text.textContent = 'Starting...'
    } else if (!preparing && gameMismatch()) {
      dot.classList.add('warn')
      text.textContent = 'Check game files'
      text.title = gameMismatch() ?? ''
      if (status) status.title = 'Open game files and add-ons'
    } else {
      dot.classList.add('ok')
      // the number of changes is said once, in the strip on the home
      text.textContent = preparing ? 'Preparing shaders...' : 'Ready to play'
      text.title = changeCount() ? `Differs from usual:\n${changeNames().join('\n')}` : ''
    }
  }

  const ver = el('rail-ver')
  if (ver && snap?.version) ver.textContent = `v${snap.version}`

  refreshRailGpuBadge()

  const title = el('topbar-title')
  const meta = el('topbar-meta')
  if (title) title.innerHTML = pageTitleHtml()
  if (meta) meta.textContent = pageMeta()

  const frame = el('app-frame')
  if (frame && frame.dataset.look !== look) {
    frame.dataset.look = look
    const img = frame.querySelector<HTMLImageElement>('.coast-art')
    if (img) {
      if (look === 'compact') img.removeAttribute('src')
      else img.src = artFor(look, coastArt)
    }
  }
  frame?.classList.toggle('mode-easy', mode === 'easy')
  frame?.classList.toggle('mode-advanced', mode === 'advanced')
  frame?.classList.toggle('is-home', tab === 'play')
  frame?.classList.toggle('is-live', running())
  frame?.classList.toggle('rail-collapsed', railCollapsed)
  for (const btn of document.querySelectorAll<HTMLButtonElement>('[data-mode]')) {
    btn.setAttribute('aria-pressed', String(btn.dataset.mode === mode))
  }

  // while the game runs the play button stays in place, off: close game is in the play menu
  const playLocked = !snap || !!snap.error || starting || closing || running()
  for (const btn of document.querySelectorAll<HTMLButtonElement>('[data-action="play"]')) {
    btn.disabled = playLocked
    const label = closing ? 'Closing...' : running() ? 'Running' : starting ? 'Starting...' : 'Play'
    const span = btn.querySelector('span')
    if (span) span.textContent = label
    btn.title = running()
      ? 'The game is running. Close game is in the menu next to Play.'
      : snap?.error ? `${scriptName()} not found` : 'Your saves are copied to backups first'
  }
  for (const btn of document.querySelectorAll<HTMLButtonElement>('[data-rollback], [data-action="backup-saves"]')) {
    btn.disabled = running()
  }
  updatePaletteTrigger()
}

function updatePaletteTrigger(): void {
  const active = detectActivePreset(theme)
  const custom = hasCustomTokenOverrides(theme)
  const preset = getPreset(active)
  const resolved = resolveEffectiveTokens(theme)
  const nameEl = el('palette-trigger-name')
  const swatchesEl = el('palette-trigger-swatches')
  if (nameEl) nameEl.textContent = custom ? `${preset.name} (custom)` : preset.name
  if (swatchesEl) {
    swatchesEl.innerHTML = [resolved.bg, resolved.surface, resolved.accent]
      .map(c => `<span class="swatch-dot" style="background:${c}"></span>`)
      .join('')
  }
  for (const btn of document.querySelectorAll<HTMLButtonElement>('.theme-chip[data-preset]')) {
    btn.setAttribute('aria-pressed', String(btn.dataset.preset === active && !custom))
  }
}

/* ============================================================================
 * shared controls
 * ============================================================================ */

function segmented(key: string, current: string, options: [string, string][], disabled = false): string {
  return `<div class="segmented" role="radiogroup" aria-label="${esc(key)}">${options
    .map(
      ([value, label]) =>
        `<button type="button" class="seg-btn" data-seg="${esc(key)}" data-val="${esc(value)}" aria-pressed="${current === value}"${disabled ? ' disabled' : ''}>${esc(label)}</button>`,
    )
    .join('')}</div>`
}

function toggle(attr: string, checked: boolean, disabled: boolean, id = ''): string {
  return `<label class="switch">
      <input type="checkbox"${id ? ` id="${esc(id)}"` : ''} ${attr}${checked ? ' checked' : ''}${disabled ? ' disabled' : ''}>
      <span class="switch-track"></span>
      <span class="switch-state" aria-hidden="true"></span>
    </label>`
}

/** a row of the home. `info` names a switch: its label then opens the details view */
function quickRow(label: string, hint: string, control: string, opts: { dim?: boolean; tip?: string; mod?: boolean; warn?: boolean; info?: string; review?: string; savedHint?: string } = {}): string {
  const key = opts.review ?? opts.info
  const priority = key && gameChoice(key)
  const link = priority ? `<button type="button" class="cw-ini-link" data-action="ini-focus" data-ini-focus="${esc(priority.row)}" aria-label="Review ${esc(label)} in in-game settings">Review</button>` : ''
  const message = priority
    ? opts.savedHint ?? (priority.var === 'LARP_FRAME_GENERATOR'
      ? generatorNotice(frameSetup().current, priority.iniValue)
      : `In-game uses ${priority.iniValue}.`)
    : hint
  const mod = `<span class="cw-mod" title="Changed from launch script default"></span>`
  const head = opts.info && sw(opts.info)
    ? `<button type="button" class="quick-label cw-label-btn" data-info="${esc(opts.info)}" title="What this does">${esc(label)}${mod}</button>`
    : `<span class="quick-label">${esc(label)}${mod}</span>`
  return `
    <div class="quick-item${opts.dim ? ' is-dimmed' : ''}${opts.mod ? ' is-mod' : ''}"${opts.tip ? ` title="${esc(opts.tip)}"` : ''}>
      <div class="quick-copy">
        ${head}
        <small class="quick-hint${opts.warn || priority ? ' cw-warn' : ''}">${esc(message)}${link}</small>
      </div>
      <div class="quick-pair">${control}</div>
    </div>`
}

const ABSENT = 'Not in the usual launcher right now'

/** a pill that turns one switch on or off; several pills of a row may be on at once */
/** the plain reading of a switch: the table, the script comment, or a "not measured" one */
function explainSw(name: string, note: string): Impact {
  const s = sw(name)
  return explain(name, note, s ? featureOf(s).hint : '')
}

/** "speed +16% · picture same · safe · on: cheaper ray tracing" for tooltips */
function impactText(name: string, note: string): string {
  const im = explainSw(name, note)
  return [speedTag(im), pictureTag(im), im.lag ? `Lag: ${im.lag}` : '', RISK_TEXT[im.risk], im.why].filter(Boolean).join(' · ')
}

/** a colored tag: a dot whose shape also tells the grade, plus its words */
function gradeTag(g: Grade, text: string): string {
  return `<span class="cw-tag is-${g}"><span class="cw-tag-dot" aria-hidden="true"></span>${esc(text)}</span>`
}

function impactTags(im: Impact): string {
  return gradeTag(im.speed, speedTag(im)) + gradeTag(im.picture, pictureTag(im))
}

/** what the script says of every switch it has no note for: said once on the page, not on each row */
const BOILERPLATE_WHY = ['As the usual script has it.', 'No note in the usual script.']

/** the tags as a line under a switch; shown when the row is changed, risky, hovered or focused */
function impactHtml(im: Impact): string {
  const why = BOILERPLATE_WHY.includes(im.why) ? '' : im.why
  return `<p class="cw-impact">
    ${impactTags(im)}
    ${im.lag ? `<span class="cw-impact-k">Lag</span> ${esc(im.lag)}` : ''}
    <span class="cw-impact-risk is-${im.risk}">${esc(RISK_TEXT[im.risk])}</span>
    ${why ? `<span class="cw-impact-why">${esc(why)}</span>` : ''}
  </p>`
}

function pillHtml(q: QuickToggle, plain: boolean): string {
  const s = sw(q.name)
  if (!s) {
    return `<button type="button" class="seg-btn cw-pill" aria-pressed="false" disabled title="${esc(short(q.name))}: ${ABSENT}">${esc(q.label)}</button>`
  }
  const imp = impactText(q.name, s.note)
  const more = '\nright-click for details'
  const tip = plain ? `${q.hint}\n${imp}${more}` : `${q.hint}\n${imp}\n${q.name}${s.note ? `\n${s.note}` : ''}${more}`
  // a pill shows the feature's on/off state: an inverted switch (line off = feature on) reads boolOn
  const ctl = featureOf(s).control
  const pressed = ctl.kind === 'bool' ? boolOn(ctl, s.eff) : s.eff.on
  return `<button type="button" class="seg-btn cw-pill${s.overridden ? ' is-mod' : ''}" data-pill="${esc(q.name)}" aria-pressed="${pressed}"${running() ? ' disabled' : ''} title="${esc(tip)}">${esc(q.label)}</button>`
}

function pillRow(label: string, hint: string, items: QuickToggle[], plain: boolean): string {
  const have = items.filter(q => sw(q.name))
  return quickRow(
    label,
    have.length ? hint : ABSENT,
    `<div class="segmented cw-pills" role="group" aria-label="${esc(label)}">${items.map(q => pillHtml(q, plain)).join('')}</div>`,
    { dim: !have.length, mod: have.some(q => sw(q.name)!.overridden) },
  )
}

/* ============================================================================
 * play page
 * ============================================================================ */

function gameChoice(name: string) {
  return snap?.iniShadows?.rows.find(row => row.var === name)
}

function frameSetup() {
  return framePaths(sw('LARP_FRAME_GENERATOR'), sw('LARP_STREAMLINE_DIR'), snap?.streamlineFiles)
}

async function chooseFramePath(path: FramePath): Promise<void> {
  const label = frameLabels[path]
  if (running()) {
    setNotice(`Close the game first, then switch frame generation to ${label}.`, true)
    return
  }
  const { plans, blocked, current } = frameSetup()
  const ops = plans[path]
  if (!ops) {
    setNotice(blocked[path], true)
    return
  }
  if (current === path) {
    const text = generatorNotice(current, gameChoice('LARP_FRAME_GENERATOR')?.iniValue)
    setNotice(text || `${label} is already selected.`, !!text)
    return
  }
  await setSwitches(ops, () => {
    const latest = frameSetup()
    const text = generatorNotice(latest.current, gameChoice('LARP_FRAME_GENERATOR')?.iniValue)
    if (latest.current === path) setNotice(text || `${label} selected for the next start.`, !!text)
    else setNotice(latest.blocked[path] || 'Check your frame generation settings in All switches.', true)
  })
}

function fgRowHtml(plain = false): string {
  const absent = !sw('LARP_FRAME_GENERATOR') && !sw('LARP_STREAMLINE_DIR')
  if (plain && absent) return ''
  const { current, hint, blocked } = frameSetup()
  const mod = !!sw('LARP_FRAME_GENERATOR')?.overridden || !!sw('LARP_STREAMLINE_DIR')?.overridden
  const button = (path: FramePath) => {
    const reason = running() ? 'Close the game first' : blocked[path]
    return `<button type="button" class="seg-btn" data-seg="fg" data-val="${path}" aria-pressed="${current === path}"${reason ? ` disabled title="${esc(reason)}"` : ''}>${frameLabels[path]}</button>`
  }
  return quickRow(
    'Frame generation',
    hint,
    `<div class="segmented" role="group" aria-label="Frame generation">${button('streamline')}${button('ngx')}</div>`,
    { mod, dim: absent, review: 'LARP_FRAME_GENERATOR', tip: plain ? '' : 'LARP_FRAME_GENERATOR + LARP_STREAMLINE_DIR' },
  )
}

/** a switch with a few measured values as pills; `unset` is the pill for "no line" (the game's own default) */
function valueRow(name: string, label: string, hint: string, pills: [string, string][], unset: [string, string]): string {
  const s = sw(name)
  if (!s) return ''
  const raw = isOn(name) ? String(s.eff.val ?? '').replace(/"/g, '').trim().toLowerCase() : unset[0]
  // Older custom scripts can use any of the layer's accepted boolean spellings.
  const cur = name !== 'LARP_REFLEX_SLEEP' || raw === 'depth' ? raw
    : ['0', 'off', 'false', 'no'].includes(raw) ? '0' : 'on'
  const lock = running()
  return quickRow(
    label,
    hint,
    `<div class="segmented" role="group" aria-label="${esc(label)}">${(name === 'LARP_REFLEX_SLEEP' ? [unset, ...pills] : [...pills, unset])
      .map(([v, l]) => `<button type="button" class="seg-btn" data-seg="val:${name}" data-val="${v}" aria-pressed="${cur === v.toLowerCase()}"${lock ? ' disabled' : ''}>${l}</button>`)
      .join('')}</div>`,
    { mod: !!s.overridden, tip: mode === 'easy' ? '' : name, info: name },
  )
}

/** Common graphics options. Results depend on GPU, resolution and scene. */
const VALUE_ROWS: { name: string; label: string; hint: string; pills: [string, string][]; unset: [string, string] }[] = [
  { name: 'LARP_FRAME_GENERATION', label: 'Frame multiplier', hint: 'Off forces base frames only. In game leaves control to native settings.', pills: [['0', 'Off'], ['2', '2x'], ['3', '3x'], ['4', '4x']], unset: ['in-game', 'In game'] },
  { name: 'LARP_ANISOTROPY', label: 'Texture filtering', hint: 'Minimum anisotropy for surfaces viewed at an angle', pills: [['2', '2x'], ['4', '4x'], ['8', '8x'], ['16', '16x']], unset: ['original', 'Original'] },
  { name: 'LARP_RT_PRESET', label: 'Ray tracing cost', hint: 'Fast trades some ray tracing detail for speed', pills: [['fast', 'Fast']], unset: ['normal', 'Full'] },
  { name: 'LARP_REFLEX_SLEEP', label: 'Reflex wait', hint: 'Adaptive waits with a frame queued. Skip can add input lag.', pills: [['depth', 'Adaptive'], ['0', 'Skip']], unset: ['on', 'On'] },
  { name: 'LARP_DLSS_PRESET', label: 'DLSS model', hint: 'Compare detail and frame rate on your GPU', pills: [['K', 'Model K']], unset: ['m', 'Model M'] },
  { name: 'LARP_DLSS_RR_PRESET', label: 'Ray Reconstruction model', hint: 'Used only with Ray Reconstruction. Keeps your regular DLSS model.', pills: [['D', 'D'], ['E', 'E'], ['F', 'F']], unset: ['auto', 'Auto'] },
]

/** Show the frame multiplier before the other graphics controls */
const VALUE_ROW_CORE = 'LARP_FRAME_GENERATION'

function valueRowsHtml(core: boolean): string {
  return VALUE_ROWS.filter(r => (r.name === VALUE_ROW_CORE) === core)
    .map(r => valueRow(r.name, r.label, r.hint, r.pills, r.unset))
    .join('')
}

/* the shader sets: one per distinct LARP_SHADER_REPLACE line of the daily script, plus the test
 * folders under play\shader-packs (safe-guess, grp-*) that have no line. Only one is ever active:
 * a pick without a line of its own goes onto the active line of the run copy. */
function shaderOpts(): ShaderOpt[] {
  const s = sw(SHADER_SWITCH)
  return s ? shaderOptions(s, snap?.shaderPacks ?? []) : []
}

function shaderOptText(o: ShaderOpt, plain: boolean): string {
  if (plain) return o.easyLabel
  return o.warn ? `${o.label} (${o.warn})` : o.label
}

function shaderRow(plain: boolean): string {
  const s = sw(SHADER_SWITCH)
  const all = shaderOpts()
  const opts = plain ? easyShaderOptions(all) : all
  const title = plain ? 'shaders' : 'Shader set'
  if (!s || opts.length < 2) {
    // easy mode: nothing to pick means no row at all
    if (plain) return ''
    return quickRow(title, 'Only one shader set to pick right now', '', { dim: true })
  }
  const lock = running()
  const cur = all.find(o => o.current)
  const tipOf = (o: ShaderOpt) => [o.warn ? `Known problem: ${o.warn}` : '', o.tip, plain ? '' : showVal(o.val)].filter(Boolean).join('\n')
  let control: string
  if (opts.length > 4) {
    // too many for a row of buttons
    control = `
      <div class="select-wrap cw-shader-select${cur?.warn ? ' is-warn' : ''}">
        <select class="select-native" data-shader-pick="1" aria-label="${title}"${lock ? ' disabled' : ''} title="${esc(cur ? tipOf(cur) : '')}">
          ${cur ? '' : '<option value="" selected disabled>Unset</option>'}
          ${opts.map(o => `<option value="${esc(o.val)}"${o.current ? ' selected' : ''} title="${esc(tipOf(o))}">${esc(shaderOptText(o, plain))}</option>`).join('')}
        </select>
        <span class="select-chevron">${icons.chevron}</span>
      </div>`
  } else {
    control = `<div class="segmented" role="radiogroup" aria-label="${title}">${opts
      .map(
        o =>
          `<button type="button" class="seg-btn${o.warn ? ' is-warn' : ''}" data-seg="shaders" data-val="${esc(o.val)}" aria-pressed="${o.current}" title="${esc(tipOf(o))}"${lock ? ' disabled' : ''}>${esc(shaderOptText(o, plain))}</button>`,
      )
      .join('')}</div>`
  }
  const hint = cur?.warn
    ? `${cur.label}: ${cur.warn}`
    : cur && s.shaderAuto
      ? cur.tip
      : cur?.experimental
        ? 'A test set. Compare the picture'
        : plain
          ? 'Can change the picture'
          : 'One set at a time'
  return quickRow(title, hint, control, {
    mod: !!s.overridden,
    warn: !!cur?.warn,
    tip: plain ? '' : `${SHADER_SWITCH}\n${all.map(o => `${shaderOptText(o, false)}: ${showVal(o.val)}`).join('\n')}`,
  })
}

/* ---------------------------------------------------------------------------
 * the home: "ready to play", quick settings as rows of pills, a feature card, the daily bar and
 * the status line. The layout follows vodka's play page (see CREDITS.md, fourth pass). Easy and
 * advanced share it: easy says it in plain words and leaves out the rows for tinkering.
 * ------------------------------------------------------------------------ */

function seriesRow(): string {
  return quickRow(
    'Console',
    'Which Xbox the game sees. Usual is Series X',
    segmented('series', snap?.seriesS ? 's' : 'x', [['s', 'Series S'], ['x', 'Series X']], running()),
    { mod: !!snap?.seriesS },
  )
}

function selectedValue(name: string) {
  const inGame = gameChoice(name)
  if (inGame) return inGame.iniValue.toLowerCase().trim()
  const s = sw(name)
  return s?.eff.on ? String(s.eff.val ?? '').replace(/"/g, '').trim().toLowerCase() : ''
}

function displayModes() {
  return availableModes(supportsWide1080(snap?.build, !!sw('LARP_CARD_COPY_INDEX')))
}

function displayRow() {
  const name = 'LARP_RESOLUTION'
  const s = sw(name)
  if (!s) return ''
  const chosen = s.eff.on ? String(s.eff.val ?? '').replace(/"/g, '').trim().toLowerCase() : ''
  const list = displayModes()
  const desktop = primaryScreen && primaryScreen.width + 'x' + primaryScreen.height
  const option = (v: string, label: string, readOnly = false) =>
    `<option value="${esc(v)}"${v === chosen ? ' selected' : ''}${readOnly ? ' disabled' : ''}>${esc(label)}</option>`
  const options = option('', 'In-game choice') +
    (chosen && !list.includes(chosen) ? option(chosen, 'Custom · ' + chosen, true) : '') +
    list.map(v => option(v, v.replace('x', ' × ') + (v === desktop ? ' · Desktop' : ''))).join('')
  const control = `<div class="select-wrap cw-val cw-wide"><select class="select-native" aria-label="Output size" data-display-mode${running() || starting ? ' disabled' : ''}>${options}</select><span class="select-chevron">${icons.chevron}</span></div>`
  const saved = selectedValue(name)
  return quickRow('Output size', screenInfo(primaryScreen, chosen), control, {
    info: name, mod: !!s.overridden,
    savedHint: list.includes(saved) ? `In-game · ${saved.replace('x', ' × ')} · ${screenInfo(primaryScreen, saved)}` : undefined,
  })
}

function scaleRow() {
  const name = 'LARP_UPSCALER_SCALE'
  const s = sw(name)
  if (!s) return ''
  const value = s.eff.on ? unq(s.eff.val) : ''
  const names = !!sw('LARP_SCALE_NAMES') && !['0', 'off'].includes(selectedValue('LARP_SCALE_NAMES'))
  const numeric = scaleNumber(value, names)
  const current = scaleModes.find(m => Math.fround(Number(m.value)) === Math.fround(numeric ?? 0))
  const tiles = !['0', 'off'].includes(selectedValue('LARP_LIT_TILES'))
  const saved = gameChoice(name)
  const asked = saved ? scaleNumber(saved.iniValue) : numeric
  const effective = consoleScale(asked, !!snap?.seriesS)
  const size = renderGrid(selectedValue('LARP_RESOLUTION'), effective, tiles)
  const source = effective !== asked ? 'Series S uses Quality' : 'DLSS / FSR'
  const hint = ['off', '0'].includes(selectedValue('LARP_UPSCALER')) ? 'Applies with DLSS or FSR. The game upscaler is selected.' :
    size ? `${source} · ${size.width} × ${size.height} · ${size.percent}% of output pixels${size.limited ? ' · 4096 px limit' : ''}` :
    effective !== asked ? source : 'Lower scales trade picture detail for speed with DLSS or FSR.'
  const options = scaleModes.map(m => {
    const percent = Math.round(Number(m.value) * 1000) / 10
    const label = m.name ? `${m.name} · ${percent}%` : `${percent}%`
    return `<option value="${m.value}"${m === current ? ' selected' : ''}>${esc(label)}</option>`
  }).join('')
  const custom = value && !current ? `<option selected disabled>Custom · ${esc(value)}</option>` : ''
  const control = `<div class="select-wrap cw-val cw-wide"><select class="select-native" aria-label="Render scale" data-render-scale${running() || starting ? ' disabled' : ''}>
    <option value=""${value ? '' : ' selected'}>In-game choice</option>${custom}${options}</select><span class="select-chevron">${icons.chevron}</span></div>`
  return quickRow('Render scale', hint, control, {
    info: name, mod: !!s.overridden,
    savedHint: saved && asked != null ? `In-game · ${saved.iniValue} · ${hint}` : undefined,
  })
}

function currentPairs() {
  if (!snap || !sw('LARP_FRAME_GENERATION') || !validProfileCap(snap.frameRate)) return []
  if (snap.iniShadows?.rows.some(r => r.var === 'LARP_FRAME_GENERATION' || r.var === 'LARP_FRAME_RATE')) return []
  return framePairs(selectedValue('LARP_UPSCALER'), selectedValue('LARP_FRAME_GENERATOR'))
}

function framePairRow() {
  const pairs = currentPairs()
  if (!pairs.length) return ''
  const key = snap?.frameRate + 'x' + selectedValue('LARP_FRAME_GENERATION')
  const options = pairs.map(p => `<option value="${p.id}"${p.id === key ? ' selected' : ''}>${p.base} × ${p.mult} → ${p.target} FPS</option>`).join('')
  const control = `<div class="select-wrap cw-val cw-wide"><select class="select-native" aria-label="Cap and multiplier" data-frame-pair${running() || starting ? ' disabled' : ''}><option value="" disabled${pairs.some(p => p.id === key) ? '' : ' selected'}>Choose a pair</option>${options}</select><span class="select-chevron">${icons.chevron}</span></div>`
  return quickRow('Cap and multiplier', 'Change both together. Targets depend on GPU support and scene load.', control)
}

function capRow(): string {
  const fps = snap?.frameRate ?? ''
  const saved = gameChoice('LARP_FRAME_RATE')?.iniValue.trim()
  const cap = saved ?? fps
  const budget = frameBudget(cap, selectedValue('LARP_FRAME_GENERATION'), primaryScreen,
    selectedValue('LARP_UPSCALER'), selectedValue('LARP_FRAME_GENERATOR'))
  return quickRow(
    'Frame cap',
    budget,
    segmented('fps', fps, [['30', '30'], ['40', '40'], ['60', '60']], running()),
    { review: 'LARP_FRAME_RATE', savedHint: saved && validProfileCap(saved) ? `In-game · ${saved} FPS · ${budget}` : undefined },
  )
}

function controlOn(name: string): boolean {
  const row = sw(name)
  const c = row && featureOf(row).control
  return !!row && c?.kind === 'bool' && boolOn(c, row.eff)
}

function keyGuide() {
  const read = (name: string) => {
    const row = sw(name)
    return row?.eff.on ? unq(row.eff.val).trim() : ''
  }
  const keyboard = controlOn('LARP_KEYBOARD')
  const mode = inputMode(keyboard, read('LARP_CONTROLS'))
  const builtin = mode === 'kbm' && keyboard && controlOn('LARP_BUILTIN_BINDINGS') && !read('LARP_MNK_BINDINGS')
  const rise = Number(read('LARP_GAS_RISE_MS'))
  return {
    menuKey: sw('LARP_MENU_SHORTCUT')
      ? settingsKey(read('LARP_MENU_SHORTCUT'), read('LARP_FIRST_PERSON_KEY'), read('LARP_PHOTO_KEY'))
      : settingsKey('legacy', '', ''),
    mode, builtin, menu: controlOn('LARP_MENU'), live: controlOn('LARP_LIVE_MOUSE'),
    quickHide: controlOn('LARP_F9_GUIDE'), walk: read('LARP_WALK_KEY'),
    meterPad: controlOn('LARP_PERF_PAD'), padMenu: controlOn('LARP_MENU_PAD'), reset: controlOn('LARP_MENU_KEYS'),
    driving: controlOn('LARP_KEYBOARD_DRIVING'), flying: controlOn('LARP_FLIGHT_KEYS'), drag: controlOn('LARP_STICK_DRAG'),
    triggerKeys: builtin && controlOn('LARP_TRIGGER_KEYS'),
    dpadKeys: builtin && controlOn('LARP_DPAD_KEYS'),
    throttle: Number.isInteger(rise) && rise >= 100 && rise <= 2000 ? String(rise) : '',
    shoulder: /^(1|on|true|yes|all)$/i.test(read('LARP_NATIVE_ACTIONS')) || read('LARP_NATIVE_ACTIONS').split(',').some(v => /^(camera|shoulder)$/i.test(v.trim())),
  }
}

function gameKeys(): string {
  const g = keyGuide()
  const open = document.querySelector<HTMLDetailsElement>('#game-keys')?.open
  const help = g.mode === 'pad' ? 'Mouse capture is off. Launcher and overlay shortcuts still work.' :
    g.builtin ? 'Default PC layout. A custom bindings file takes priority.' :
    'Standard layout. Your controls.ini can override these defaults.'
  return `<details class="cw-game-keys" id="game-keys"${open ? ' open' : ''}>
    <summary>In-game keys</summary>
    <p class="setting-desc">${help}</p>
    <div class="cw-keys">${guideRows(g).map(([key, action]) =>
      `<div class="cw-key"><kbd>${esc(key)}</kbd><span>${esc(action)}</span></div>`).join('')}</div>
  </details>`
}

function inputRow(): string {
  const kb = sw('LARP_KEYBOARD')
  const policy = sw('LARP_CONTROLS')
  const g = keyGuide()
  const choices: [string, string][] = policy
    ? [['auto', 'Auto'], ['kbm', 'Mouse + keys'], ['pad', 'Pad first']]
    : [['auto', 'Controller'], ['kbm', 'Mouse + keys']]
  const hint = g.builtin ? 'Direct mouse look and PC bindings. F2 frees the pointer.' :
    g.mode === 'kbm' ? 'Standard mouse controls. Custom controls.ini takes priority.' :
    g.mode === 'pad' ? 'Keep the mouse free while playing with a controller.' :
    'Use a controller or click in the game for standard mouse controls.'
  return quickRow(
    'Input',
    !kb ? ABSENT : hint,
    segmented('input', g.mode, choices, !kb || running()),
    { dim: !kb, mod: !!kb?.overridden || !!policy?.overridden },
  )
}

/* only when the daily script has its line */
function triggerKeysRow(): string {
  const g = keyGuide()
  const keys = sw('LARP_TRIGGER_KEYS')
  if (!g.builtin || !keys) return ''
  return quickRow('Adjustable trigger keys', 'Hold Z or X, then use − or + to adjust LT or RT.' + (g.shoulder ? ' Moves shoulder swap to B.' : ''),
    toggle('aria-label="Adjustable trigger keys" data-feat="LARP_TRIGGER_KEYS"', g.triggerKeys, running() || starting),
    { mod: !!keys.overridden, info: keys.name })
}

function dpadRow(): string {
  const g = keyGuide()
  const keys = sw('LARP_DPAD_KEYS')
  if (!keys || !g.builtin) return ''
  return quickRow('Left Alt + WASD', 'Hold left Alt to use the movement keys as the D-pad.',
    toggle('aria-label="Left Alt + WASD" data-feat="LARP_DPAD_KEYS"', !!g.dpadKeys, running() || starting),
    { mod: !!keys.overridden, info: keys.name })
}

function testButton(): string {
  return '<button type="button" class="btn sm" data-action="pad-test">Test and tune</button>'
}

function testController(button: HTMLElement): void {
  if (!snap || reviewingF10 || testingPad || starting || busy) return
  const expected = snap.reviewKey
  const raw = (key: string) => {
    const v = sw(key)?.eff
    return v?.on ? unq(v.val).trim() : ''
  }
  testingPad = guardPad = true
  const done = (saved: boolean) => {
    testingPad = false
    guardPad = true
    const focus = button.isConnected ? button : document.querySelector<HTMLButtonElement>('[data-action="pad-test"]')
    focus?.focus({ preventScroll: true })
    if (saved) setNotice('Controller settings saved for the next launch.')
  }
  try {
    openControllerTest({
      host: el('app-frame') ?? app,
      initial: { tune: readTune(raw(tuneKey)), face: readFace(raw(faceKey)) },
      legacy: effVal('LARP_PAD_DEADZONE'),
      canTune: !!sw(tuneKey), canSwap: !!sw(faceKey),
      running: () => running() || starting,
      save: async ops => {
        if (running() || starting || busy || snap?.reviewKey !== expected) return false
        let saved = false
        await apply('set_switches', { ops: ops.map(o => ({ ...o, val: o.val ?? null })), expected }, () => { saved = true })
        return saved
      },
      closed: done,
    })
  } catch {
    done(false)
    setNotice('Could not open the controller test.', true)
  }
}

function pollRow(): string {
  const pad = sw('LARP_PAD_POLL_MS')
  if (!pad) return ''
  return quickRow('Active controller polling', 'Shorter intervals take more CPU while you play. Mouse and keyboard keep their normal timing.',
    featureControl(pad, featureOf(pad), 'pad-poll-select', running() || starting),
    { mod: !!pad.overridden, info: pad.name })
}

function vibrationRow(): string {
  const pad = sw('LARP_PAD_VIBRATION')
  if (!pad) return ''
  return quickRow('Vibration strength', 'Both motors and DualSense audio haptics. Trigger effects stay separate.',
    featureControl(pad, featureOf(pad), 'vibration-select', running() || starting),
    { mod: !!pad.overridden, info: pad.name })
}

function menuShortcutRow(): string {
  const shortcut = sw('LARP_MENU_SHORTCUT')
  if (!shortcut || !controlOn('LARP_MENU')) return ''
  const key = keyGuide().menuKey
  const wantedF6 = shortcut.eff.on && unq(shortcut.eff.val).trim().toLowerCase() === 'f6'
  const hint = !key ? 'Your camera or photo key is using this shortcut. Change one binding to use the keyboard.'
    : key === 'F6' ? 'F6 opens quick settings. F10 stays available to other tools.'
    : wantedF6 ? 'F6 is already assigned to a camera or photo action. Quick settings will use F10.'
    : controlOn('LARP_VISE') ? 'The VISE Mods Hub can also use F10. Choose F6 if both open together.'
    : 'Change the key for the in-game settings menu.'
  return quickRow('Quick settings key', hint,
    featureControl(shortcut, featureOf(shortcut), 'menu-shortcut', running() || starting),
    { mod: !!shortcut.overridden, info: shortcut.name })
}

function gyroRow(): string {
  const motion = sw('LARP_GYRO_AIM')
  if (!motion) return ''
  return quickRow('Gyro aim', 'Hold L2 or LT on foot and tilt an SDL3 motion pad to aim.',
    featureControl(motion, featureOf(motion), 'gyro-select', running() || starting),
    { mod: !!motion.overridden, info: motion.name })
}

function throttleRow(): string {
  const g = keyGuide()
  const pedal = sw('LARP_GAS_RISE_MS')
  if (!g.builtin || !g.driving || !pedal) return ''
  return quickRow('Progressive throttle', 'Choose how long W takes to reach full gas. Release W or brake to cut it immediately.',
    featureControl(pedal, featureOf(pedal), 'throttle-select', running() || starting),
    { mod: !!pedal.overridden, info: pedal.name })
}

function promptsRow(): string {
  const pr = sw('LARP_PROMPTS')
  if (!pr) return ''
  const caps = sw('LARP_KEY_PROMPTS')
  const pad = sw('LARP_PROMPTS_PAD')
  const mode = promptMode(pr.eff.on ? pr.eff.val : '', controlOn('LARP_KEY_PROMPTS'), !pad || controlOn(pad.name))
  const options = Object.entries(promptModes)
    .filter(([key]) => key !== 'keyboard' || caps)
    .map(([key, [label]]) => `<option value="${key}"${key === mode ? ' selected' : ''}>${esc(label)}</option>`).join('')
  const picker = `<div class="select-wrap cw-val cw-wide"><select class="select-native" aria-label="Button prompts" data-prompt-mode="1"${running() || starting ? ' disabled' : ''}>${options}</select><span class="select-chevron">${icons.chevron}</span></div>`
  return quickRow(
    'Button prompts',
    promptModes[mode][1],
    picker,
    { mod: !!pr.overridden || !!caps?.overridden, info: pr.name, review: 'LARP_KEY_PROMPTS' },
  )
}

function profileRow(_plain: boolean): string {
  const list = snap?.profiles ?? []
  if (list.length < 2 && !trialProfile) return ''
  const active = list.find(p => p.active)
  const lock = running() || starting
  const label = trialProfile ? 'Next start' : 'Profile'
  const route = savedGenerator(selectedValue('LARP_FRAME_GENERATOR'))
  const upscaler = selectedValue('LARP_UPSCALER')
  const ratio = selectedValue('LARP_UPSCALER_SCALE')
  const named = !!gameChoice('LARP_UPSCALER_SCALE') ||
    (!!sw('LARP_SCALE_NAMES') && !['0', 'off'].includes(selectedValue('LARP_SCALE_NAMES')))
  const scale = consoleScale(scaleNumber(ratio, named), !!snap?.seriesS)
  const picture = profilePicture(upscaler, scale)
  const request = selectedValue('LARP_FRAME_GENERATION')
  const frames = requestedFrames(request, upscaler) ? route : ''
  const summary = [picture, frames].filter(Boolean).join(' · ')
  const desc = trialProfile ? `Playing ${trialProfile.name} once` :
    active ? (active.missing ? profileDesc(active) : summary || profileDesc(active)) : ''
  if (list.length > 3 || list.reduce((n, p) => n + p.name.length, 0) > 38) {
    const options = list.map(p => `<option value="${esc(p.name)}"${p === active ? ' selected' : ''}>${esc(p.name)}</option>`).join('')
    return quickRow(label, desc || 'Choose a saved set of choices',
      `<div class="select-wrap cw-val cw-wide"><select class="select-native" data-profile-picker aria-label="Profile"${lock ? ' disabled' : ''}>
        ${active ? '' : '<option value="" disabled selected>Custom settings</option>'}${options}</select><span class="select-chevron">${icons.chevron}</span></div>`)
  }
  return quickRow(
    label,
    desc || 'A saved set of choices, back with one click',
    `<div class="segmented cw-pills" role="radiogroup" aria-label="Profiles">${list
      .map(
        p =>
          `<button type="button" class="seg-btn" data-profile-apply="${esc(p.name)}" aria-pressed="${p.active}"${lock ? ' disabled' : ''} title="${esc(profileDesc(p))}">${esc(p.name)}</button>`,
      )
      .join('')}</div>`,
  )
}

function hardwareLock(): boolean {
  return running() || starting || busy || !!hwBusyId || !!prep || preparing || layerBusyNow()
}

function hardwarePayload() {
  return {
    expected: snap?.reviewKey ?? '',
    expectedFrameRate: snap?.frameRate ?? '',
    expectedIniStamp: snap?.iniShadows?.stamp ?? '',
  }
}

function hardwarePresetRow(): string {
  const presets = snap?.hardwarePresets ?? []
  if (!presets.length) return ''
  const lock = hardwareLock()
  const controls = `<div class="hw-preset-controls">${presetButtonsHtml(presets, esc, lock, hwBusyId)}${presetReviewButtonHtml(hwPreviewOpen, lock)}${snap?.presetRestore ? presetRestoreButtonHtml(snap.presetRestore, esc, lock) : ''}</div>`
  return quickRow('Graphics preset', presetHint(snap!), controls)
}

function hardwarePreviewPanel(): string {
  if (!hwPreviewOpen || !snap) return ''
  const presets = snap.hardwarePresets ?? []
  if (!presets.length) return ''
  const lock = hardwareLock()
  const body = hwPreviewError
    ? `<p class="profile-warn" role="alert">${esc(hwPreviewError)}</p>`
    : hwPreview
      ? presetPreviewHtml(snap, hwPreview, esc, lock, !!hwBusyId)
      : '<p role="status">Comparing with your current choices…</p>'
  return `<div class="hw-preview-wrap">${previewPickerHtml(presets, hwPreviewId, esc, lock)}${hwPreviewError ? `<section class="profile-review hw-review" id="hw-preview" aria-label="Hardware preset review">${body}<div class="profile-actions"><button type="button" class="btn sm ghost" data-action="hw-review">Close</button></div></section>` : body}</div>`
}

async function reviewHardwarePreset(id: string): Promise<void> {
  if (!snap || hardwareLock() || !snap.hardwarePresets?.some(p => p.id === id)) return
  hwPreviewOpen = true
  hwPreviewId = id
  hwPreview = undefined
  hwPreviewError = ''
  redrawPreservingFocus()
  try {
    hwPreview = await invoke<HardwarePresetPreview>('hardware_preset_preview', { id, ...hardwarePayload() })
  } catch (error) {
    hwPreviewError = String(error)
  }
  if (!snap || hwPreviewId !== id) return
  redrawPreservingFocus()
  if (hwPreview && !hwPreviewError) document.querySelector<HTMLElement>('#hw-preview [data-hw-apply]:not(:disabled), #hw-preview')?.focus({ preventScroll: true })
}

function toggleHardwareReview(): void {
  if (!snap) return
  if (hwPreviewOpen) {
    hwPreviewOpen = false
    hwPreview = undefined
    hwPreviewError = ''
    redrawPreservingFocus()
    return
  }
  const presets = snap.hardwarePresets ?? []
  const pick = presets.find(p => p.active) ?? presets[0]
  if (pick) void reviewHardwarePreset(pick.id)
}

async function applyHardwarePreset(id: string): Promise<void> {
  if (!snap || hardwareLock()) return
  const preset = snap.hardwarePresets?.find(p => p.id === id)
  if (!preset) return
  hwBusyId = id
  redrawPreservingFocus()
  try {
    await apply('apply_hardware_preset', { id, ...hardwarePayload() }, () => {
      hwPreviewOpen = false
      hwPreview = undefined
      hwPreviewError = ''
      hwPreviewId = ''
      setNotice(`${preset.label} preset applied. Restore previous puts your launcher choices and settings.ini back.`)
    })
  } finally {
    hwBusyId = ''
  }
  redrawPreservingFocus()
}

async function restoreHardwarePreset(): Promise<void> {
  if (!snap || hardwareLock() || !snap.presetRestore) return
  const label = snap.presetRestore
  hwBusyId = 'restore'
  redrawPreservingFocus()
  try {
    await apply('restore_hardware_preset', { ...hardwarePayload() }, () => {
      hwPreviewOpen = false
      hwPreview = undefined
      hwPreviewError = ''
      setNotice(`Previous settings restored (before ${label}).`)
    })
  } finally {
    hwBusyId = ''
  }
  redrawPreservingFocus()
}

function extrasRow(): string {
  const have = EXTRAS.filter(n => sw(n))
  const on = have.length > 0 && have.every(isOn)
  return quickRow(
    'Extras',
    have.length ? `${have.length} perf switches and the view guard` : ABSENT,
    toggle('data-pack="extras"', on, !have.length || running()),
    { dim: !have.length, mod: have.some(n => sw(n)!.overridden), tip: have.map(short).join(', ') },
  )
}

/** the feature card under the rows: weather and rain, with a status dot */
function weatherCardHtml(plain: boolean): string {
  const names = ['LARP_WEATHER_FIX', 'LARP_RAIN_FIX'].filter(n => sw(n))
  const on = names.filter(isOn).length
  const all = names.length > 0 && on === names.length
  const sub = !names.length
    ? ABSENT
    : all
      ? 'The weather changes, and rain really rains'
      : on
        ? 'Only one of the two fixes is on'
        : 'Both fixes are off'
  const control = plain
    ? toggle('data-easy="weather"', all, !names.length || running())
    : `<div class="segmented cw-pills" role="group" aria-label="Weather and rain">${QUICK.world.map(q => pillHtml(q, false)).join('')}</div>`
  const mod = names.some(n => sw(n)!.overridden)
  return `
    <div class="mfg-inline-bar cw-feature${mod ? ' is-mod' : ''}${names.length ? '' : ' is-dimmed'}">
      <div class="mfg-inline-info">
        <span class="dot ${all ? 'ok' : on ? 'warn' : 'hollow'}"></span>
        <span class="cw-feature-copy"><strong>Weather and rain</strong><span class="mfg-inline-sub">${sub}</span></span>
      </div>
      <div class="mfg-inline-actions">${control}</div>
    </div>`
}

/* ---- multiplayer: sixm, by the daily script's LARP_NATIVE_MODS and LARP_COOP lines ---- */

/** the invite code the co-op host start wrote to play\coop-invite.txt (null: none yet) */
let coopInvite: string | null = null
/** the saved friend code (play\coop-friend.txt): held only so reportSecrets() can scrub it
 * out of reports/exports; never shown. Refreshed best-effort with each co-op recap poll. */
let coopFriendCode: string | null = null
let invitePolledAt = 0
/** join was picked and no code is saved yet: the field shows, nothing is written */
let coopJoinPicked = false
/** the join field holds text that is no usable code, and why not */
let coopBad = false
let coopBadText = ''
let coopDraft = ''
let coopRevision = 0
let coopUncommitted = false
function hasSavedInvite(): boolean {
  const c = sw('LARP_COOP')
  return !!c && coopMode(c.eff) === 'join' && unq(c.eff.val).trim() === coopDraft.trim()
}

async function saveCoop(ops: Op[], commitMode?: () => void): Promise<boolean> {
  const revision = ++coopRevision
  // A mode pick is a request, whereas typing changes the visible draft.
  // Play waits for applyChain. Leave the confirmed mode intact on refusal.
  if (!commitMode) coopUncommitted = true
  let committed = false
  await setSwitches(ops, () => {
    if (revision !== coopRevision) return
    commitMode?.()
    coopUncommitted = false
    committed = true
  })
  return committed && revision === coopRevision
}
/** play\coop-ready.txt as the last poll read it (the start script's ready check) */
let coopReady: string | null = null
/** the "cannot connect" help under the multiplayer card is open (a blocked status opens it too) */
let coopHelpOpen = false
/** the line in play\coop-status.txt: "update first" when a friend runs another build (null: none) */
let coopStatus: string | null = null
/** the last co-op session's recap (coop_recap command): booleans and counts only, never codes or names */
let coopRecap: CoopRecap | null = null
let coopRecapLoading = false
/** the last co-op recap load failed (distinct from still loading, so the card shows a
 * failed face with a working Refresh instead of "Reading co-op files..." forever) */
let coopRecapFailed = false
const COOP_RECAP_COLLAPSED_KEY = 'causeway.coopRecapCollapsed'

/** the co-op warning of the home, outside the closed settings so it is seen */
const COOP_WARN_DISMISS_KEY = 'causeway.coopWarnDismissed'
const INI_WARN_DISMISS_KEY = 'causeway.iniWarnDismissed'
const INI_AUDIT_DISMISS_KEY = 'causeway.iniAuditDismissed'
const SAFE_DISMISS_KEY = 'causeway.safeDismissed'

/** cached autoset_detect for the ini audit's VRAM gate: one lazy read, only when the snapshot
 * has risky overrides; unknown/failed reads fail open (no risky line) */
let iniAuditDetected: Detected | null = null
let iniAuditDetectTried = false

function iniAuditLowVram(): boolean {
  return !!iniAuditDetected && iniAuditDetected.gpu.vramMb > 0 && vramGb(iniAuditDetected) <= 8
}

function kickIniAuditDetect(): void {
  if (iniAuditDetected || iniAuditDetectTried) return
  iniAuditDetectTried = true
  queueMicrotask(() => {
    void (async () => {
      try {
        iniAuditDetected = await invoke<Detected>('autoset_detect')
      } catch {
        iniAuditDetected = null
      }
      refreshRailGpuBadge()
      redrawPreservingFocus()
    })()
  })
}

function coopWarnHtml(): string {
  const on = !!sw('LARP_NATIVE_MODS') && boolOn({ kind: 'bool' }, sw('LARP_NATIVE_MODS')!.eff)
  const shown = coopStatus ? coopStatusShown(coopStatus) : null
  if (!on || !shown || store(COOP_WARN_DISMISS_KEY) === shown) return '<div id="cw-coop-warn" hidden></div>'
  return `<div class="cw-coop-warn" id="cw-coop-warn" role="status"><span class="dot warn" aria-hidden="true"></span><span><b>Co-op:</b> ${esc(shown)} <button type="button" class="btn sm ghost" data-action="coop-dismiss" title="Hide this notice until the co-op status changes">${icons.close}<span>Dismiss</span></button></span></div>`
}


// Compare in-game overrides before handing selected rows to the launcher.
// Treat the revision as opaque. A file change clears stale selections.
let iniReview = { stamp: '', open: false, picked: new Set<string>() }

function f10EditorEnabled(): boolean {
  return !!snap?.iniShadows?.editable && !!snap.iniShadows.stamp
}

function f10Row(): string {
  if (!f10EditorEnabled()) return ''
  const off = running() || starting || busy || !!prep || preparing || layerBusyNow()
  const label = off ? 'Close the game or wait for preparation to finish.' : 'Adjust the same choices shown in native in-game Settings. Review changes before saving.'
  const undo = snap?.iniShadows.canUndo ? `<button type="button" class="btn sm ghost" data-action="f10-revert"${off ? ' disabled' : ''}>Undo last edit</button>` : ''
  return quickRow('In-game settings', label, `${undo}<button type="button" class="btn sm" data-action="open-f10"${off ? ' disabled' : ''}>Edit in-game settings</button>`)
}

async function editF10(button: HTMLElement): Promise<void> {
  if (!snap || !f10EditorEnabled() || testingPad || reviewingF10 || starting || running() || prep || preparing || busy || layerBusyNow()) return
  const expected = snap.reviewKey
  const stamp = snap.iniShadows.stamp
  const expectedFrameRate = snap.frameRate
  const args = { stamp, expected, expectedFrameRate }
  const stillCurrent = () => !running() && !starting && !busy && !prep && !preparing && !layerBusyNow() &&
    snap?.reviewKey === expected && snap?.iniShadows.stamp === stamp && snap?.frameRate === expectedFrameRate
  reviewingF10 = guardPad = true
  const done = (saved: boolean) => {
    reviewingF10 = false
    guardPad = true
    const fallback = document.querySelector<HTMLButtonElement>('[data-action="open-f10"]') ?? el('play-btn')
    const target = button.isConnected && button.offsetParent ? button : fallback
    target?.focus({ preventScroll: true })
    if (saved) setNotice('In-game settings saved. A backup is beside settings.ini.')
  }
  try {
    const rows = await invoke<MenuChoice[]>('f10_rows', args)
    if (!stillCurrent()) { done(false); setNotice('Settings changed while opening the editor. Review them again.', true); return }
    const fromLauncher = (name: string) => {
      const setting = sw(name)?.eff
      return setting?.on ? unq(setting.val).trim().toLowerCase() : ''
    }
    openF10({
      host: el('app-frame') ?? app,
      rows,
      output: {
        cap: expectedFrameRate,
        multiplier: fromLauncher('LARP_FRAME_GENERATION'),
        upscaler: fromLauncher('LARP_UPSCALER'),
        generator: fromLauncher('LARP_FRAME_GENERATOR'),
        screen: primaryScreen,
      },
      fallback: name => {
        if (name === 'LARP_FRAME_RATE') return validProfileCap(expectedFrameRate) ? expectedFrameRate + ' FPS' : ''
        if (name === 'LARP_FRAME_GENERATOR') {
          const provider = frameSetup().current
          return provider == null ? '' : frameLabels[provider] ?? ''
        }
        const setting = sw(name)?.eff
        if (!setting?.on) return ''
        const text = showVal(setting.val).trim()
        if (name === 'LARP_FRAME_GENERATION' && /^[0234]$/.test(text)) return text === '0' ? 'Off' : text + '×'
        return text && text.length < 30 && !/[$\\/]/.test(text) ? text : 'Current choice'
      },
      save: async changes => {
        if (!stillCurrent()) return false
        let saved = false
        await apply('reset_ini_rows', { ...args, change: { op: 'set', changes } }, () => {
          saved = true
          storeSet(INI_WARN_DISMISS_KEY, null)
          iniReview = { stamp: snap?.iniShadows.stamp ?? '', open: false, picked: new Set() }
        })
        return saved
      },
      closed: done,
    })
  } catch (error) {
    done(false)
    await handleReviewError(error)
  }
}

function iniShadowHtml(): string {
  const s = snap?.iniShadows
  const empty = '<div id="cw-ini-shadow" hidden></div>'
  if (!s) return empty
  const audit = { unknownKeys: s.unknownKeys ?? [], riskyUntested: s.riskyUntested ?? [], untestedCount: s.untestedCount ?? 0 }
  if (audit.riskyUntested.length) kickIniAuditDetect()
  const auditLines = iniAuditLines(audit, iniAuditLowVram(), iniAuditDetected ? vramGb(iniAuditDetected) : 8)
  const stampKey = `${s.path}|${s.stamp}`
  const dismissed = store(INI_WARN_DISMISS_KEY) === stampKey
  const show = !!s.rows.length && !dismissed
  const showAudit = !!auditLines.length && store(INI_AUDIT_DISMISS_KEY) !== stampKey
  if (!show && !showAudit && (!s.canUndo || dismissed)) return empty
  if (iniReview.stamp !== s.stamp) iniReview = { stamp: s.stamp, open: false, picked: new Set() }
  const { open, picked } = iniReview
  const lock = running() || starting || busy
  const disable = lock ? ' disabled title="Close the game before changing these settings"' : ''
  const undo = s.canUndo ? `<button type="button" class="btn sm ghost" data-action="ini-undo"${disable}>${icons.revert}Undo</button>` : ''
  const count = s.rows.length
  const label = count === 1 ? '1 in-game setting takes priority' : count + ' in-game settings take priority'
  const dismiss = '<button type="button" class="btn sm ghost" data-action="ini-dismiss">Dismiss</button>'
  const header = show ? `<div class="ini-top"><strong>${label}</strong>
      <button type="button" class="btn sm" data-action="ini-toggle" aria-expanded="${open}" aria-controls="ini-options">${open ? 'Close' : 'Review'}</button>
      ${undo}${dismiss}</div>`
    : s.canUndo && !dismissed ? `<div class="ini-top"><strong>In-game settings updated</strong>${undo}${dismiss}</div>` : ''
  const rows = show && open ? s.rows.map(r => {
    const view = sw(r.var)
    const title = r.var === 'LARP_FRAME_RATE' ? 'Frame cap' : view ? featureOf(view).label : r.row.replaceAll('_', ' ').replace(/^./, c => c.toUpperCase())
    const path = r.var === 'LARP_FRAME_GENERATOR' ? frameSetup().current : null
    const active = r.var === 'LARP_FRAME_GENERATOR' ? savedGenerator(r.iniValue) ?? r.iniValue : r.iniValue
    const value = path ? frameLabels[path] : r.var === 'LARP_FRAME_RATE' && r.launcherVal?.includes('$opt') && snap?.frameRate
      ? snap.frameRate : r.launcherVal ? showVal(r.launcherVal) : 'Game default'
    return `<label class="ini-row"><input type="checkbox" data-ini-row="${esc(r.row)}"${picked.has(r.row) ? ' checked' : ''}${disable}>
      <span class="ini-key" title="${esc(r.var)}">${esc(title)}</span><span>${esc(active)}</span><span>${esc(value)}</span></label>`
  }).join('') : ''
  const options = show ? `<div id="ini-options"${open ? '' : ' hidden'}>
    <p>Choose which settings the launcher should control. Unchecked rows stay with in-game settings.</p>
    <div class="ini-row ini-header"><input type="checkbox" aria-label="Select all in-game overrides" data-ini-all${picked.size === count ? ' checked' : ''}${disable}>
      <span>Setting</span><span>In game</span><span>Launcher</span></div>
    ${rows}
    <div class="ini-end"><span>${lock ? 'Close the game first.' : 'Keeps a backup beside settings.ini.'}</span>
      <button class="btn sm primary" type="button" data-action="ini-reset"${lock || !picked.size ? ' disabled' : ''}>Use launcher for ${picked.size} selected</button>
    </div></div>` : ''
  const full = [...audit.unknownKeys, ...audit.riskyUntested].join(', ')
  const notes = showAudit ? `<div class="cw-coop-warn" role="status"><span class="dot warn" aria-hidden="true"></span>
    <span title="${esc(full)}">${auditLines.map(l => esc(l)).join('<br>')} <button type="button" class="btn sm ghost" data-action="ini-audit-dismiss">Dismiss</button></span></div>` : ''
  return `<section id="cw-ini-shadow" aria-label="In-game settings">${header ? `<div class="ini-review">${header}${options}</div>` : ''}${notes}</section>`
}

function selectIniRows(t: HTMLInputElement) {
  const host = t.closest('#ini-options')
  if (!host || running() || starting || busy) return
  const all = host.querySelector<HTMLInputElement>('[data-ini-all]')!
  const inputs = Array.from(host.querySelectorAll<HTMLInputElement>('[data-ini-row]'))
  if (t === all) inputs.forEach(el => { el.checked = t.checked })
  const selected = inputs.filter(el => el.checked)
  iniReview.picked = new Set(selected.map(el => el.dataset.iniRow!))
  all.checked = selected.length === inputs.length
  all.indeterminate = !!selected.length && !all.checked
  const button = host.querySelector<HTMLButtonElement>('[data-action="ini-reset"]')!
  button.disabled = !selected.length
  button.textContent = 'Use launcher for ' + selected.length + ' selected'
}

/** the last-co-op-session recap under the multiplayer rows: outcome chip, counts, the
 * readiness checklist and a scrubbed copy. Collapsed state is remembered on this PC. */
function coopRecapHtml(mode: string): string {
  const collapsed = store(COOP_RECAP_COLLAPSED_KEY) === '1'
  const chip = coopRecapChip(coopRecap, coopRecapFailed)
  const tools =
    `<span class="cw-coop-recap-tools">` +
    `<button type="button" class="btn sm ghost" data-action="coop-recap-refresh" title="Read the co-op files again"${coopRecapLoading ? ' disabled' : ''}>${coopRecapLoading ? 'Reading...' : 'Refresh'}</button>` +
    `<button type="button" class="btn sm ghost" data-action="coop-recap-copy" title="Copy only scrubbed aggregates: no codes, names or paths"${coopRecapCanCopy(coopRecap) ? '' : ' disabled'}>Copy co-op summary</button>` +
    `<button type="button" class="btn sm ghost" data-action="coop-recap-toggle" aria-expanded="${!collapsed}" title="Remembered on this PC">${collapsed ? 'Expand' : 'Collapse'}</button></span>`
  const head = `<div class="cw-coop-recap-head"><span class="cw-coop-recap-title">Last co-op session</span><span class="cw-coop-chip is-${chip.tone}">${esc(chip.text)}</span>${tools}</div>`
  if (collapsed) return `<div class="cw-coop-recap" id="cw-coop-recap">${head}</div>`
  const lines = coopRecapLines(coopRecap, coopRecapFailed).map(l => `<small class="quick-hint">${esc(l)}</small>`).join('')
  // no session yet: still show the live sixm install state on its own (the rest of the
  // checklist belongs to a recorded session)
  const items = coopRecap?.exists ? coopReadinessChecklist(coopRecap, mode) : coopRecap ? [coopSixmInstallItem(coopRecap)] : []
  const checklist = items.length ? `<ul class="cw-coop-checklist">${items.map(i => `<li class="is-${i.tone}">${esc(i.text)}</li>`).join('')}</ul>` : ''
  return `<div class="cw-coop-recap" id="cw-coop-recap">${head}${lines}${checklist}</div>`
}

/** the multiplayer card; nothing when the daily script has no LARP_NATIVE_MODS line */
function multiplayerCardHtml(): string {
  const mods = sw('LARP_NATIVE_MODS')
  if (!mods) return ''
  const coop = sw('LARP_COOP')
  const lock = running()
  const on = boolOn({ kind: 'bool' }, mods.eff)
  const saved = coop ? coopMode(coop.eff) : 'alone'
  const shown = saved === 'alone' && coopJoinPicked ? 'join' : saved
  const rows = [
    quickRow(
      'Experimental multiplayer',
      on ? 'Turn off for solo play' : 'Enable to host or join a friend',
      toggle('data-mp="on"', on, lock),
      { mod: mods.overridden, info: 'LARP_NATIVE_MODS' },
    ),
  ]
  if (on) {
    rows.push(
      quickRow(
        'Play',
        !coop ? 'Co-op requires an updated play script' : shown === 'alone' ? 'sixm can still rejoin its last server' : shown === 'host' ? 'Share your code privately' : 'Join a friend who hosts',
        segmented('coop', shown, [['alone', 'No invite'], ['host', 'Host'], ['join', 'Join']], lock || !coop),
        { mod: !!coop?.overridden, dim: !coop },
      ),
    )
    if (coop && shown === 'host') {
      rows.push(
        quickRow(
          'Invite code',
          coopInvite ? 'Send it to your friends' : 'Your friends get a code when the game starts',
          coopInvite
            ? `<code class="cw-mono cw-invite">${esc(coopInvite)}</code><button type="button" class="btn sm" data-action="copy-invite">${icons.copy}<span>Copy</span></button><button type="button" class="btn sm" data-action="copy-invite-link" title="Send this and a friend with Causeway gets the join prompt">${icons.copy}<span>Copy join link</span></button>`
            : '',
        ),
      )
      // friends on: send the story save, so host and friend start from the same point
      const share = coopSaveShareHtml()
      if (share) rows.push(quickRow('Share my story save', coopSaveShareHint(), `<div class="cw-coop-share">${share}</div>`))
    } else if (coop && shown === 'join') {
      const val = saved === 'join' && !coopBad && !coopUncommitted ? unq(coop.eff.val) : coopDraft
      rows.push(
        quickRow(
          'Invite code',
          coopBad ? coopBadText || 'One word, no spaces or quotes, up to 200 characters' : 'Paste the code your friend sent',
          `<input type="text" class="input cw-val cw-mono" id="coop-code" maxlength="200" value="${esc(val)}" placeholder="sixm-xxxx-xxxx-xxxx" spellcheck="false" autocomplete="off"${coopBad ? ' aria-invalid="true"' : ''}${lock ? ' disabled' : ''}>`,
          { warn: coopBad },
        ),
      )
    }
  }
  const blocked = coopStatusBlocked(coopStatus)
  const helpOpen = on && shown !== 'alone' && (coopHelpOpen || blocked)
  const helpLines = helpOpen ? coopHelpLines(shown) : []
  const readyNote = on && shown !== 'alone' ? coopReadyNote(coopReady, shown === 'host') : null
  return `
    <section class="quick-card cw-mp" id="cw-mp" aria-label="Multiplayer">
      <div class="section-head">
        <h2 class="section-title">Multiplayer</h2>
      </div>
      <div class="quick-grid">${rows.join('')}</div>
      ${readyNote ? `<small class="quick-hint cw-mp-note cw-warn">${esc(readyNote)}</small>` : ''}
      ${on && shown !== 'alone' ? `<small class="quick-hint cw-mp-note">Cannot connect? <button type="button" class="btn sm ghost" data-action="coop-help">${helpOpen ? 'Hide help' : 'Show help'}</button></small>` : ''}
      ${helpLines.length ? `<div class="cw-coop-help">${helpLines.map(l => `<small class="quick-hint cw-mp-note">${esc(l)}</small>`).join('')}</div>` : ''}
      ${coopRecapHtml(shown)}
      <small class="quick-hint cw-mp-note">Experimental. In game, Insert opens the server browser and End the console.</small>
    </section>`
}

/** puts the card in again, unless the join field is being typed in, and the warning above it */
function drawMultiplayer(): void {
  const warn = el('cw-coop-warn')
  if (warn) warn.outerHTML = coopWarnHtml()
  const card = el('cw-mp')
  if (!card || card.contains(document.activeElement)) return
  card.outerHTML = multiplayerCardHtml()
}

/** reads the co-op recap (the coop-*.txt files + the server log) through Rust: read-only and
 * bounded, so it is safe to poll with the invite check; a changed recap redraws the card */
async function loadCoopRecap(): Promise<void> {
  if (coopRecapLoading) return
  coopRecapLoading = true
  const wasFailed = coopRecapFailed
  coopRecapFailed = false
  try {
    // the backend hashes the mods folder the snapshot names (LARP_MODS) and words an
    // older build differently under Raw sixm; neither value is ever shown
    const modsSw = sw('LARP_MODS')
    const modsDir = modsSw ? (modsSw.eff.on ? unq(modsSw.eff.val).trim() : '') : null
    const next = (await invoke<CoopRecap | null>('coop_recap', { modsDir, sixmUi: isOn('LARP_SIXM_UI') })) ?? null
    coopRecapLoading = false
    // best-effort: keep the saved friend code current for reportSecrets(); never shown,
    // and a failure here must not fail the recap itself
    try {
      coopFriendCode = (await invoke<string | null>('coop_friend')) ?? null
    } catch {
      // keep the last known code (or none); the shape patterns still scrub codes
    }
    if (JSON.stringify(next) !== JSON.stringify(coopRecap) || wasFailed) {
      coopRecap = next
      drawMultiplayer()
    }
  } catch {
    // the card keeps the last recap; with none yet it shows the failed face (Refresh
    // retries), and the next poll tries again either way
    coopRecapLoading = false
    coopRecapFailed = true
    drawMultiplayer()
  }
}

/** reads play\coop-status.txt while multiplayer is on, and play\coop-invite.txt while hosting is
 * picked: on the play page, at most every 4 s */
async function refreshInvite(force = false): Promise<void> {
  const mods = sw('LARP_NATIVE_MODS')
  if (!mods) return
  if (!force && (tab !== 'play' || Date.now() - invitePolledAt < 4000)) return
  invitePolledAt = Date.now()
  void loadCoopRecap()
  const coop = sw('LARP_COOP')
  const mode = coop ? coopMode(coop.eff) : 'alone'
  const hosting = mode === 'host'
  let code: string | null = null
  let status: string | null = null
  let ready = coopReady
  try {
    status = boolOn({ kind: 'bool', zeroOff: true }, mods.eff) ? await invoke<string | null>('coop_status') : null
    if (hosting) code = await invoke<string | null>('coop_invite')
  } catch {
    return
  }
  if (mode !== 'alone') {
    try {
      ready = await invoke<string | null>('coop_ready')
    } catch {
      // the ready check is a hint: a missed read keeps the last one
    }
  } else ready = null
  if (code === coopInvite && status === coopStatus && ready === coopReady) return
  coopInvite = code
  coopStatus = status
  coopReady = ready
  drawMultiplayer()
}

function confirmCoopMode(mode: string): void {
  coopBad = false
  coopBadText = ''
  coopJoinPicked = mode === 'join'
  const current = sw('LARP_COOP')
  coopDraft = coopJoinPicked && current && coopMode(current.eff) === 'join' ? unq(current.eff.val) : ''
  if (mode !== 'host') {
    coopInvite = null
    coopStatus = null
    coopReady = null
    coopHelpOpen = false
    invitePolledAt = 0
  }
}

/** multiplayer off also ends co-op: LARP_COOP alone turns sixm on again */
async function setMultiplayer(on: boolean): Promise<void> {
  const ops: Op[] = [boolOp('LARP_NATIVE_MODS', { kind: 'bool', zeroOff: true }, on)]
  // Explicit off for both to avoid falling through to a game Settings row.
  if (!on && sw('LARP_COOP')) ops.push({ name: 'LARP_COOP', on: true, val: '"off"' })
  await saveCoop(ops, () => { if (!on) confirmCoopMode('alone') })
}

async function setCoop(mode: string): Promise<void> {
  if (!sw('LARP_COOP') || running()) return
  const was = coopMode(sw('LARP_COOP')!.eff)
  const commit = () => confirmCoopMode(mode)
  if (mode === 'host') {
    if (await saveCoop([{ name: 'LARP_COOP', on: true, val: '"host"' }], commit)) void refreshInvite(true)
  } else if (mode === 'alone' || was === 'host') {
    // join starts with an empty field: hosting stops until a code is in, and the
    // explicit off keeps a game Settings coop row from hosting instead
    await saveCoop([{ name: 'LARP_COOP', on: true, val: '"off"' }], commit)
  } else {
    ++coopRevision
    commit()
    coopUncommitted = false
    redrawPreservingFocus()
  }
}

/** the join field, when it is left or enter is pressed: a usable code is saved, else it is marked */
async function setCoopCode(text: string, fromField = false): Promise<boolean> {
  if (!sw('LARP_COOP') || running() || starting) return false
  // A malformed deep link or friend entry must not disturb a valid draft.
  if (!fromField && !coopJoinCheck(text).ok) return false
  coopDraft = text
  ++coopRevision
  if (!text.trim()) {
    coopJoinPicked = true
    coopBad = false
    coopBadText = ''
    coopInvite = null
    coopStatus = null
    coopReady = null
    coopHelpOpen = false
    invitePolledAt = 0
    await saveCoop([{ name: 'LARP_COOP', on: true, val: '"off"' }])
    return false
  }
  const check = coopJoinCheck(text)
  if (!check.ok) {
    coopBad = true
    coopBadText = check.hint
    redrawPreservingFocus()
    return false
  }
  coopBad = false
  coopBadText = ''
  const code = text.trim()
  const op = textOp('LARP_COOP', { kind: 'text', unset: 'Off' }, code)
  if (!op) return false
  const ops = [op]
  if (sw('LARP_NATIVE_MODS')) ops.push(boolOp('LARP_NATIVE_MODS', { kind: 'bool', zeroOff: true }, true))
  const saved = await saveCoop(ops)
  if (saved && hasSavedInvite()) {
    coopJoinPicked = false
    return true
  }
  return false
}

/** what differs from the tested daily setup, and the one click back */
function dailyBarHtml(plain: boolean): string {
  const n = changeCount()
  const live = running()
  const summary = n
    ? `<details class="daily-summary"><summary>${n} ${n === 1 ? 'change' : 'changes'} from default</summary>
         <div class="cw-changes-list">${changeNames().map(t => `<code>${esc(t)}</code>`).join('')}</div>
       </details>`
    : '<span class="cw-daily-text">Default settings</span>'
  return `
      <section class="cw-daily${n ? ' has-changes' : ''}" aria-label="Current changes">
        <div class="cw-daily-copy">${summary}</div>
      <div class="cw-daily-actions">
        ${plain || !n ? '' : `<button type="button" class="link-btn" data-tab="profiles" title="The exact lines your launch changes">See the diff</button>`}
        ${changeButtons(live)}
        <button type="button" class="btn sm cw-daily-btn" data-action="back-to-daily"${n && !live ? '' : ' disabled'} title="${live ? 'Close the game first' : 'Puts every choice back'}">${icons.revert}<span>Back to usual</span></button>
      </div>
    </section>`
}

function gpuShort(gpu: string): string {
  return gpu.replace(/\b(nvidia|geforce|amd|radeon|intel\(r\)|intel|\(tm\)|\(r\)|graphics)\b/gi, '').replace(/\s+/g, ' ').trim() || gpu
}

/** the quiet line at the end of the home: gpu and installed build */
function factsBarHtml(): string {
  if (!snap) return ''
  const gpu = runs.map(r => r.summary.gpu).find(Boolean)
  const gpuLine = gpu ? gpuShort(gpu) : runsLoaded ? 'GPU shows after the first start' : 'Reading the logs...'
  return `
    <span class="fact-item" title="${esc(gpu ? `${gpu}\nFrom the latest log` : 'The graphics card is read from the log of a session')}">
      <span>${esc(gpuLine)}</span>
    </span>
    <button type="button" class="fact-item clickable" data-action="older-builds" title="The installed build of ${esc(exeName())}. Older builds are in settings">
      <span>Build ${esc(snap.build)}</span>
    </button>`
}

/** the cards of the home: the last session, a friend to join and what's new */
function tilesHtml(): string {
  const card = (attrs: string, icon: string, title: string, sub: string, tone = '', time = '') =>
    `<button type="button" class="cw-tile${tone ? ' is-' + tone : ''}" ${attrs}>
      <span class="cw-tile-icon" aria-hidden="true">${icon}</span>
      <span class="cw-tile-title">${esc(title)}</span>
      <span class="cw-tile-sub">${time ? `<span class="cw-last-time">${esc(time)}</span>` : ''}${esc(sub)}</span>
    </button>`
  // the last session
  let last: string
  const r = runs[0]
  if (running()) last = card('data-action="see-run"', icons.console, 'Playing now', liveFps === null ? liveTimeText() || 'Waiting for the first frames' : `${fpsText(liveFps)} · ${liveTimeText()}`)
  else if (!runsLoaded) last = card('data-action="see-run"', icons.console, 'Last session', 'Reading the logs...')
  else if (!r) last = card('data-action="see-run"', icons.console, 'Last session', 'None yet. Press play.')
  else {
    const sm = r.summary
    const parts: string[] = sm.started ? [] : ['Stopped before the game started']
    if (sm.fps !== null) parts.push(fpsText(fromFps(sm.fps)))
    const got = sm.started ? unlocksBetween(sm.started, sm.ended) : 0
    if (got) parts.push(plural(got, 'unlock'))
    const crash = sm.started && !sm.cleanEnd
    if (crash) parts.push(sm.cause ? 'crashed' : 'Did not close cleanly')
    const time = sm.started ? `${runWhen(r)} · ${duration(sm.seconds)}` : runWhen(r)
    last = card('data-action="see-run"', icons.console, 'Last session', parts.join(' · '), crash ? 'warn' : '', time)
  }
  // a friend to join
  const host = hostingFriends()[0]
  const partner = lastPartner()
  const hosting = !!sw('LARP_COOP') && coopMode(sw('LARP_COOP')!.eff) === 'host'
  const friend = host
    ? card(`data-action="join-friend" data-code="${esc(host.code)}"`, friendsIcon, `Join ${host.nick}`, running() ? 'Close the game to join' : 'Hosting co-op now. One click sets join.', 'accent')
    : partner && hosting && coopInvite
      ? card('data-action="invite-partner"', friendsIcon, `Invite ${partner.nick}`, 'Copies a join link for your last co-op partner')
      : card('data-tab="friends"', friendsIcon, 'Friends', friendsMeta())
  // what's new
  // only when there is news: a new build since the last one, or notes of a new causeway
  const ln = lastNews()
  const newBuild = !!(ln && ln.build === snap?.build && ln.oldBuild)
  const buildSub = ln && newBuild
    ? `Build ${ln.build}, was ${ln.oldBuild}${ln.added ? ` · ${plural(ln.added, 'new switch', 'new switches')}` : ''}`
    : `Build ${snap?.build ?? ''} · Causeway ${snap?.version ?? ''}`
  const notes = releaseNotesLine()
  const hasLayer = layerRelease(layerBuildNumber(snap?.build)) !== undefined
  const whatsNew = newBuild || notes.trim() || hasLayer ? card('data-action="news-reopen"', icons.chip, "What's new", newsSub(buildSub, notes)) : ''
  const next = nextAchievement()
  const ach = next ? card('data-tab="achievements"', icons.trophy, 'Next achievement', `${next.name} · ${next.percent}%`) : ''
  return [last, friend, ach, whatsNew].join('')
}

/* ---- the status chip: pc checks, game files and the update in one line; and "rebuild shaders" ---- */

function chipHtml(): string {
  const c = statusChip({
    checks: pcChecks?.filter(x => x.id !== 'err').map(x => ({ tone: x.tone, title: x.title })) ?? null,
    gameMismatch: gameMismatch(),
    update: updateAvailable(),
  })
  const dot = { ok: 'ok', warn: 'warn', bad: 'danger', wait: 'hollow' }[c.tone]
  const chip = `<button type="button" class="cw-status-chip is-${c.tone}" data-tab="setup" title="${esc(c.detail)}"><span class="dot ${dot}" aria-hidden="true"></span><span>${esc(c.text)}</span></button>`
  const rebuild = needsRebuild()
    ? `<button type="button" class="cw-status-chip is-warn" data-action="prep-now" title="${esc(needsRebuild())}"${running() || preparing ? ' disabled' : ''}>${icons.refresh}<span>Rebuild shaders</span></button>`
    : ''
  const cont = continueText()
  return `${chip}${rebuild}${cont ? `<span class="cw-continue" title="The newest story save">${esc(cont)}</span>` : ''}`
}

let chipSig = ''
function drawChip(): void {
  const host = el('home-chip')
  if (!host) return
  const html = chipHtml()
  if (html === chipSig && host.innerHTML) return
  if (host.contains(document.activeElement) && html.replace(/ disabled/g, '') === chipSig.replace(/ disabled/g, '')) return
  chipSig = html
  host.innerHTML = html
}

/** "continue: <mission>" from the newest save, read with the saves */
function continueText(): string {
  const slots = savesInfo?.current ?? []
  const best = [...slots].sort((a, b) => b.percent - a.percent)[0]
  return best?.mission ? `Continue: ${best.mission}` : ''
}

const PREP_DRIVER_KEY = 'causeway.prepDriver'

function driverNow(): string {
  const gpu = runs.map(r => r.summary.gpu).find(Boolean) ?? ''
  return /driver ([\d.]+)/i.exec(gpu)?.[1] ?? ''
}

/** why the shaders want a rebuild: another build or driver since the last whole prepare; '' when not */
function needsRebuild(): string {
  if (!snap || readPrepMode(store(PREP_MODE_KEY)) === 'off') return ''
  const ready = store(PREP_READY_KEY)
  if (ready && ready !== snap.build) return `The shaders were prepared for ${ready}. This is ${snap.build}.`
  if (!ready) return ''
  const drv = store(PREP_DRIVER_KEY)
  const now = driverNow()
  if (drv && now && drv !== now) return `The graphics driver changed (${drv} to ${now}).`
  return ''
}

function store(key: string): string | null {
  try {
    return localStorage.getItem(key)
  } catch {
    return null
  }
}

function storeSet(key: string, value: string | null): void {
  try {
    if (value === null) localStorage.removeItem(key)
    else localStorage.setItem(key, value)
  } catch {
    // kept for this session only
  }
}

/* ---- controller check: the buttons and sticks the pad reports, live, while settings is open ---- */

const PAD_NAMES = ['A', 'B', 'X', 'Y', 'LB', 'RB', 'LT', 'RT', 'View', 'Menu', 'Left stick', 'Right stick', 'Up', 'Down', 'Left', 'Right', 'Home']
let padLoop = 0

function padCheckText(): string {
  const pads = gamepads()
  if (!pads.length) return 'No controller seen yet. Press any button on it.'
  return pads
    .map(p => {
      const pressed = p.buttons.map((b, i) => (b.pressed || b.value > 0.5 ? PAD_NAMES[i] ?? `Button ${i}` : '')).filter(Boolean)
      const sticks = [0, 2].map(i => [p.axes[i] ?? 0, p.axes[i + 1] ?? 0]).map(([x, y]) => (Math.hypot(x, y) > 0.25 ? `${x.toFixed(1)}, ${y.toFixed(1)}` : ''))
      const st = sticks.map((v, i) => (v ? `${i ? 'Right' : 'Left'} stick ${v}` : '')).filter(Boolean)
      const name = p.id.replace(/\(.*\)/, '').trim() || 'Controller'
      return `${name}: ${[...pressed, ...st].join(', ') || 'Nothing pressed'}`
    })
    .join(' · ')
}

function startPadCheck(): void {
  if (padLoop || quietInGame) return
  const step = () => {
    const host = el('pad-check')
    if (!host || tab !== 'settings') {
      padLoop = 0
      return
    }
    // Keep the read-only "Pressed now" row working when a player focuses
    // Settings during a run. Gamepad navigation remains off while playing.
    const visible = !reviewingF10 && !testingPad && !document.hidden && document.hasFocus()
    const t = visible ? padCheckText() : 'Preview paused.'
    if (host.textContent !== t) host.textContent = t
    padLoop = window.setTimeout(step, visible ? 66 : 350)
  }
  padLoop = window.setTimeout(step, 0)
}

/* ---- safe start, offered after two crashes in a row ---- */

/** play\coop-crash.txt under 15 minutes old: a co-op game ended with an error */
let coopCrash: { minutes: number; line: string } | null = null

async function loadCoopCrash(): Promise<void> {
  try {
    coopCrash = await invoke<{ minutes: number; line: string } | null>('coop_crash')
  } catch {
    coopCrash = null
  }
  drawFacts()
}

function safeOfferHtml(): string {
  if (coopCrash && !running() && !starting) {
    return `
    <section class="cw-safe-offer" aria-label="Rejoin">
      <span class="dot warn" aria-hidden="true"></span>
      <span class="cw-safe-text">Your co-op game crashed${coopCrash.minutes ? ` ${plural(coopCrash.minutes, 'minute')} ago` : ' just now'}. Rejoin is offered for 15 minutes after a crash (about ${plural(coopCrashLeft(coopCrash.minutes), 'minute')} left). Rejoin with the same co-op choice?</span>
      <button type="button" class="btn sm primary" data-action="rejoin">${icons.play}<span>Rejoin</span></button>
    </section>`
  }
  if (!runsLoaded || running() || starting || !twoCrashes(runs)) return ''
  const crashKey = `${runs[0].summary.started}|${runs[1].summary.started}`
  if (store(SAFE_DISMISS_KEY) === crashKey) return ''
  return `
    <section class="cw-safe-offer" aria-label="Safe start">
      <span class="dot warn" aria-hidden="true"></span>
      <span class="cw-safe-text">Two crashes in a row. Try safer settings for one session. Your profile stays unchanged.</span>
      <div class="cw-safe-actions">
        <button type="button" class="btn sm primary" data-action="safe-start">${icons.play}<span>Safe start</span></button>
        <button type="button" class="btn sm ghost" data-action="report">${icons.copy}<span>Support report</span></button>
        <button type="button" class="btn sm ghost" data-action="safe-dismiss">Dismiss</button>
      </div>
    </section>`
}

function drawFacts(): void {
  const host = el('play-facts')
  if (host) host.innerHTML = factsBarHtml()
  const tiles = el('play-tiles')
  if (tiles && !tiles.contains(document.activeElement)) tiles.innerHTML = tilesHtml()
  const safe = el('home-safe')
  if (safe && !safe.contains(document.activeElement)) safe.innerHTML = safeOfferHtml()
}

function effVal(name: string): string {
  const s = sw(name)
  return s && s.eff.on ? unq(s.eff.val).trim().toLowerCase() : ''
}

/** a prominent warning when the live log says frame generation is not producing frames */
function fgWarnHtml(): string {
  if (!fgIssue) return '<div id="cw-fg-warn" hidden></div>'
  const action = `<button type="button" class="btn sm" data-action="fg-fix-ngx"${running() ? ' disabled title="Close the game first"' : ''}>Use NGX</button>`
  return `<div class="cw-coop-warn cw-fg-warn" id="cw-fg-warn" role="alert"><span class="dot warn" aria-hidden="true"></span><span><b>Check frame generation.</b> ${esc(frameWarning(fgIssue))} ${action}</span></div>`
}

function frameWarpOn(): boolean {
  const v = effVal('LARP_FRAME_WARP')
  return /^(on|1|true|yes|enabled|auto|reflex2|latewarp|ngx)$/i.test(v)
}

function frameWarpRowHtml(): string {
  const s = sw('LARP_FRAME_WARP')
  if (!s) return ''
  const on = frameWarpOn()
  const dll = !!snap?.latewarpDll
  const source = warpSource(frameSetup().current, effVal('LARP_FRAME_GENERATOR'), gameChoice('LARP_FRAME_GENERATOR')?.iniValue)
  const hint = warpHint(...source, effVal('LARP_FRAME_WARP_WITH_FG'), dll, on)
  const lock = running()
  return quickRow(
    'Reflex 2 Frame Warp',
    hint,
    `<div class="segmented" role="radiogroup" aria-label="Reflex 2 Frame Warp">
      <button type="button" class="seg-btn" data-seg="val:LARP_FRAME_WARP" data-val="on" aria-pressed="${on}"${lock ? ' disabled' : ''}>On</button>
      <button type="button" class="seg-btn" data-seg="val:LARP_FRAME_WARP" data-val="off" aria-pressed="${!on}"${lock ? ' disabled' : ''}>Off</button>
    </div>`,
    { mod: !!s.overridden, warn: on && !dll, tip: 'LARP_FRAME_WARP - NVIDIA Reflex 2 Frame Warp (experimental). Works alongside Streamline frame generation by default (LARP_FRAME_WARP_WITH_FG=0 rolls back to FG-off only); the layer\'s own NGX/FSR/MVFG generators do not warp. Needs nvngx_latewarp.dll to be found (you supply it; not bundled). Camera look latency only, not FPS.' },
  )
}

/* ---- last session recap card (Play tab): the newest session log, read by the backend ---- */

function recapKeyOf(r: SessionRecap): string {
  return `${r.sourceName}|${r.started}|${r.ended}`
}

function recapShown(): SessionRecap | null {
  if (!recap) return null
  // while the game runs, the newest log is the session in progress, not a finished one
  return running() ? { ...recap, outcome: 'in-progress' } : recap
}

function graphicsMemory(): string {
  if (!recap?.exists || running() || starting || !recap.perf ||
      store(RECAP_DISMISS_KEY) === recapKeyOf(recap) ||
      !sessionView([recap], sessionMarks, false).visible.length) return ''
  const info = [formatWhen(recap.started), recap.resolution,
    recap.upscaler, recap.partial ? 'Partial log' : ''].filter(Boolean).join(' · ')
  return memoryGauge(recap.perf, info || 'High-load readings from your last run')
}

function loadRecap(force = false): Promise<void> {
  if (recapTask) return recapTask
  if (recap && !force) return Promise.resolve()
  const request = ++recapRequest
  recapTask = readRecap(request).finally(() => {
    if (request === recapRequest) recapTask = undefined
  })
  return recapTask
}

async function readRecap(request: number): Promise<void> {
  recapLoading = true
  recapFailed = false
  try {
    const result = await invoke<SessionRecap>('last_session', { request })
    if (request !== recapRequest) return
    recap = result
    recapFailed = false
  } catch {
    if (request !== recapRequest) return
    recap = null
    recapFailed = true
  } finally {
    if (request === recapRequest) recapLoading = false
  }
  const host = document.querySelector<HTMLElement>('[data-recap]')
  if (host) host.innerHTML = recapCardHtml()
  const budget = document.querySelector<HTMLElement>('[data-graphics-memory]')
  if (budget) budget.innerHTML = graphicsMemory()
}

async function loadHistory(force = false): Promise<void> {
  if (sessionsLoading || (history && !force)) return
  sessionsLoading = true
  historyFailed = false
  const id = ++historyRequest
  try {
    await loadRecap(force)
    if (id !== historyRequest) return
    const result = await invoke<SessionHistory>('session_history', { request: recap ? recapRequest : null })
    if (id !== historyRequest) return
    history = result
    historyFailed = false
  } catch {
    if (id !== historyRequest) return
    history = null
    historyFailed = true
  } finally {
    if (id === historyRequest) sessionsLoading = false
  }
  const host = document.querySelector<HTMLElement>('[data-history]')
  if (host) host.innerHTML = historyCardHtml()
  if (jumpToComparison) focusComparison()
}

function historyKeyOf(r: SessionRecap): string {
  return `${r.sourceName}|${r.started}|${r.ended}`
}

let pickedRuns: Pair | undefined

function keptHistory() {
  return sessionView(history?.sessions ?? [], sessionMarks, running())
}

function saveMarks(marks: SessionMark[], message: string): void {
  const value = marks.length ? JSON.stringify(marks) : null
  storeSet(SESSION_MARKS, value)
  sessionMarks = marks
  redrawPreservingFocus()
  if (store(SESSION_MARKS) !== value) setNotice('This change will last until you close Causeway. Local storage is unavailable.', true)
  else setNotice(message)
}

function editSessionHtml(r: SessionRecap, label: string) {
  const id = markId(r)
  if (!id || isLiveLog(r, running())) return ''
  return `<div class="cw-session-edit" data-session-id="${esc(id)}">
    <label>Local label <input class="input" type="text" data-session-label autocomplete="off" placeholder="e.g. City · 30 × 4"
      maxlength="${MARK_LENGTH}" value="${esc(sessionDrafts.get(id) ?? label)}"></label>
    <button type="button" class="btn sm" data-action="session-label">Save label</button>
    <button type="button" class="btn sm ghost" data-action="session-hide">Hide run</button>
    <span>Labels stay on this PC. Hiding a run keeps its log and removes it from trends, comparisons and copied history.</span>
  </div>`
}

let expandedComparison = false
function renderRunComparison(): string {
  const view = keptHistory()
  return comparisonHtml(view.visible, running(), pickedRuns, esc, view.label, expandedComparison)
}

function changeComparison(side: keyof Pair | 'swap', value = ''): void {
  const runs = comparisonRuns(keptHistory().visible, running())
  const pair = resolvePair(runs, pickedRuns)
  const host = el('run-comparison')
  if (!pair || !host) return
  const baseline = sessionId(pair.a)
  const candidate = sessionId(pair.b)
  pickedRuns = side === 'swap' ? { baseline: candidate, candidate: baseline } : { baseline, candidate, [side]: value }
  host.innerHTML = renderRunComparison()
  const focus = side === 'swap' ? host.querySelector<HTMLButtonElement>('[data-action="swap-runs"]') : el('compare-' + side)
  focus?.focus({ preventScroll: true })
}

function lookupHealth(index: number) {
  return index === -1 ? recap?.perf : history?.sessions[index]?.perf
}

function historyCardHtml(): string {
  const kept = keptHistory()
  const tools =
    `<span class="cw-recap-tools">` +
    (kept.hidden ? `<button type="button" class="btn sm ghost" data-action="history-restore">Restore hidden (${kept.hidden})</button>` : '') +
    `<button type="button" class="btn sm ghost" data-action="history-refresh" title="Read the recent session logs again"${sessionsLoading ? ' disabled' : ''}>${sessionsLoading ? 'Reading...' : 'Refresh'}</button>` +
    `<button type="button" class="btn sm ghost" data-action="history-copy" title="Copy recent sessions without hidden runs or private labels"${kept.visible.length ? '' : ' disabled'}>Copy history</button>` +
    `<button type="button" class="btn sm ghost" data-action="history-collapse" aria-expanded="${!historyCollapsed}" title="Remembered on this PC">${historyCollapsed ? 'Expand' : 'Collapse'}</button></span>`
  if (!history) {
    const note = historyCardState(history, historyFailed) === 'failed'
      ? "Couldn't read the session logs. Refresh to try again."
      : 'Reading the recent session logs...'
    return `<section class="cw-history" aria-label="Recent sessions"><span class="cw-recap-title">Recent sessions</span><span class="cw-recap-note">${note}</span>${tools}</section>`
  }
  const sessions = historyFull ? kept.visible : visibleHistory(kept.visible)
  const more = kept.visible.length > visibleHistory(kept.visible).length
    ? `<button type="button" class="btn sm ghost" data-action="history-full" aria-expanded="${historyFull}">${historyFull ? 'Show fewer' : 'Show all ' + kept.visible.length}</button>` : ''
  // the sparkline plots the same window the rows show (the newest HISTORY_ROWS_SHOWN),
  // not every session the backend returned
  const spark = sparkline(sessions)
  // while the game runs, the newest log (play.log, still being written) is the session
  // in progress, not an interrupted one — same override as the recap card
  const liveFirst = running() && kept.visible[0]?.sourceName === 'play.log'
  const sparkHtml = spark
    ? `<div class="cw-history-sparkwrap"><svg class="cw-history-spark" viewBox="0 0 ${spark.width} ${spark.height}" role="img" aria-label="Base fps trend, ${Math.round(spark.min)} to ${Math.round(spark.max)}" preserveAspectRatio="none"><polyline points="${esc(spark.points)}" /></svg><span class="cw-history-sparknote">base fps trend</span></div>`
    : ''
  const rows = sessions.map((r, i) => {
    const label = kept.label(r)
    const source = history!.sessions.indexOf(r)
    const row = historyRow(r, liveFirst && i === 0)
    const key = historyKeyOf(r)
    const open = historyOpen.has(key)
    const bits = [
      `<span class="cw-history-when">${esc(row.when)}</span>`,
      label ? `<strong class="cw-session-name">${esc(label)}</strong>` : '',
      `<span>${esc(row.duration)}</span>`,
      `<span class="cw-history-outcome is-${row.outcomeTone}">${esc(row.outcomeLabel)}</span>`,
      `<span>${esc(row.fpsText)}</span>`,
      `<span>${esc(row.fgText)}</span>`,
      r.perf && r.perf.singleMs >= 5000 ? `<span class="rh-warning">${spanText(r.perf.singleMs)} at 1×</span>` : '',
      row.result39 > 0 ? `<span>R39 ×${row.result39}</span>` : '',
      row.rrFallbacks > 0 ? `<span>RR fallback ×${row.rrFallbacks}</span>` : '',
      row.hitches > 0 ? `<span>${row.hitches} hitch${row.hitches === 1 ? '' : 'es'}</span>` : '',
    ].join('')
    const detail = open
      ? `<div class="cw-history-detail">${editSessionHtml(r, label)}${runHealth(r.perf, source, r.frameCap)}${monitorHint(r)}${memoryTrail(r.memoryTrail)}${historyDetailLines(r, liveFirst && i === 0).map(l => `<p>${esc(l)}</p>`).join('')}</div>`
      : ''
    return `<div class="cw-history-rowwrap"><button type="button" class="cw-history-row" data-action="history-toggle" data-history-key="${esc(key)}" aria-expanded="${open}" title="${open ? 'Hide detail' : 'Show detail'}">${bits}</button>${detail}</div>`
  }).join('')
  const note = history.skipped > 0
    ? `<p class="cw-recap-note">${history.scanned} newest log${history.scanned === 1 ? '' : 's'} checked · ${history.skipped} not shown (empty, unreadable, or past the newest shown)</p>`
    : ''
  const body = historyCollapsed
    ? ''
    : sessions.length
      ? `<div class="coast-comparison"><h3>Compare sessions</h3><div id="run-comparison">${renderRunComparison()}</div></div>${sparkHtml}<div class="cw-history-rows">${rows}</div>${more}${note}`
      : kept.hidden ? '<p class="cw-recap-note">All recent runs are hidden. Restore them above to see them again.</p>'
      : `<p class="cw-recap-note">No readable session logs yet. Play once and recent sessions show up here.</p>`
  return `<section class="cw-history" aria-label="Recent sessions">
    <div class="cw-recap-head"><span class="cw-recap-title">Recent sessions</span>${sessions.length && !historyCollapsed ? `<span class="cw-recap-note">newest first</span>` : ''}${tools}</div>
    ${body}
  </section>`
}

function densityToggleHtml(): string {
  const seg = (val: Density, label: string) =>
    `<button type="button" class="seg-btn" data-action="density" data-density="${val}" aria-pressed="${density === val}" title="Launcher spacing, remembered on this PC">${label}</button>`
  return `<div class="segmented cw-recap-density" role="group" aria-label="Launcher density">${seg('comfort', 'Comfort')}${seg('compact', 'Compact')}</div>`
}

function recapFixButtonHtml(f: RecapFix): string {
  const tip = f.kind === 'fg-ngx' && running() ? 'Close the game first' : (f.note ?? '')
  return `<button type="button" class="btn sm" data-action="recap-fix" data-fix-id="${esc(f.id)}" title="${esc(tip)}"${f.kind === 'fg-ngx' && running() ? ' disabled' : ''}>${esc(f.label)}</button>`
}

function recapDetailsToggleHtml(): string {
  return `<button type="button" class="btn sm ghost cw-recap-details-btn" data-action="recap-details-toggle" aria-expanded="${recapDetailsOpen}" aria-controls="cw-recap-details" title="Full stats, every issue, and the summary actions"><span>Details</span>${icons.chevron}</button>`
}

function recapToolsHtml(withSummary = true): string {
  return `<span class="cw-recap-tools">${densityToggleHtml()}<button type="button" class="btn sm ghost" data-action="recap-refresh" title="Read the newest session log again"${recapLoading ? ' disabled' : ''}>${recapLoading ? 'Reading...' : 'Refresh'}</button>${withSummary ? '<button type="button" class="btn sm ghost" data-action="recap-copy" title="Copy a plain summary (paths and codes scrubbed)">Copy summary</button><button type="button" class="btn sm ghost" data-action="recap-export" title="Download the summary as a text file">Export</button>' : ''}</span>`
}

/* ---- Glass Coast live helpers: Flight-Check, VRAM bar, Hitch Coach, DualSense Deck ---- */

let livePadStatus: PadStatus | null = null
let padStatusBusy = false

async function refreshPadStatus(): Promise<void> {
  if (padStatusBusy) return
  padStatusBusy = true
  try {
    const next = await invoke<PadStatus | null>('pad_status')
    livePadStatus = next ?? null
  } catch {
    livePadStatus = null
  } finally {
    padStatusBusy = false
  }
  const host = el('gc-ds-deck')
  if (host && snap) host.outerHTML = dualSenseDeckHtml()
}

function gpuInfoNow(): { name?: string | null; vramMb?: number | null } | null {
  const g = detectedGpu() ?? iniAuditDetected?.gpu ?? null
  return g ? { name: g.name, vramMb: g.vramMb } : null
}

function vramBudgetHtml(): string {
  if (!snap) return ''
  const gpu = gpuInfoNow()
  const b = estimateVramBudget(snap.switches, gpu?.vramMb ?? null, primaryScreen)
  const label = b.status === 'over' ? 'Over budget' : b.status === 'tight' ? 'Tight' : 'Headroom OK'
  const capNote = b.detected ? `${b.budgetGb.toFixed(1)} GB usable` : `~${b.budgetGb.toFixed(0)} GB est.`
  const colors: Record<string, string> = {
    base: '#60a5fa',
    rtRr: '#a78bfa',
    fg: '#34d399',
    keptMips: b.status === 'over' ? 'var(--danger)' : '#fbbf24',
    free: 'color-mix(in srgb, var(--fg) 10%, transparent)',
  }
  return `<div class="gc-vram is-${b.status}" data-vram-bar>
    <div class="gc-vram-head">
      <span class="gc-vram-title">Estimated VRAM headroom · ${label}</span>
      <span class="gc-vram-stats">${b.usedGb.toFixed(1)} / ${capNote}</span>
    </div>
    <div class="gc-vram-track" role="img" aria-label="Estimated VRAM ${b.usedGb.toFixed(1)} of ${b.budgetGb.toFixed(1)} GB">
      ${b.segments.map(seg => seg.pct > 0 ? `<span class="gc-vram-seg seg-${seg.id}" style="width:${seg.pct}%" title="${esc(seg.label)}: ${seg.gb.toFixed(2)} GB"></span>` : '').join('')}
    </div>
    <div class="gc-vram-legend">
      ${b.segments.map(seg => `<span class="gc-vram-key"><span class="gc-vram-swatch" style="background:${colors[seg.id]}"></span>${esc(seg.label)} ${seg.gb.toFixed(1)} GB</span>`).join('')}
    </div>
  </div>`
}

function flightCheckHtml(): string {
  if (!snap) return ''
  const gpu = gpuInfoNow()
  const report = evaluateSwitchGuard(snap.switches, { gpuName: gpu?.name ?? null, vramMb: gpu?.vramMb ?? null })
  const vram = estimateVramBudget(snap.switches, gpu?.vramMb ?? null, primaryScreen)
  const vramTone = vram.status === 'over' ? 'is-conflict' : vram.status === 'tight' ? 'is-warn' : 'is-ok'
  const vramLabel = `VRAM ${vram.usedGb.toFixed(1)}/${vram.budgetGb.toFixed(0)} GB`
  const vramTitle = `Estimated VRAM footprint (${vram.detected ? 'detected GPU' : '16 GB estimate'})`
  const lock = running() || starting
  const actionable = report.findings.filter(f => f.severity === 'conflict' || f.severity === 'warn')
  const synergyTip = report.synergies.length
    ? `\nActive: ${report.synergies.map(s => s.label).join(' · ')}`
    : ''
  const infoTip = report.findings.filter(f => f.severity === 'info').length
    ? `\nNotes: ${report.findings.filter(f => f.severity === 'info').map(n => n.title).join(' · ')}`
    : ''
  if (!actionable.length) {
    return `<div class="gc-flight is-clear" id="gc-flight" aria-label="Pre-launch check" title="${esc(vramTitle + synergyTip + infoTip)}">
      <span class="gc-flight-dot is-ok" aria-hidden="true"></span>
      <span>Flight check clear</span>
      <span class="gc-flight-sep" aria-hidden="true">·</span>
      <span class="gc-num ${vramTone}">${vramLabel}</span>
    </div>`
  }
  const cls = report.conflictCount > 0 ? 'has-conflict' : 'has-warn'
  const rows = actionable.map(f => `<div class="gc-flight-row is-${f.severity}">
    <div class="gc-flight-copy">
      <span class="gc-flight-title">${esc(f.title)}</span>
      <span class="gc-flight-detail">${esc(f.detail)}</span>
    </div>
    ${f.fix ? `<button type="button" class="btn sm gc-flight-fix" data-action="guard-fix" data-guard-id="${esc(f.id)}"${lock ? ' disabled' : ''}>${esc(f.fix.label)}</button>` : ''}
  </div>`).join('')
  return `<div class="gc-flight ${cls}" id="gc-flight" aria-label="Pre-launch check" title="${esc(vramTitle + synergyTip)}">
    <div class="gc-flight-head">
      <span class="gc-flight-dot ${report.conflictCount > 0 ? 'is-conflict' : 'is-warn'}" aria-hidden="true"></span>
      <span>${report.conflictCount ? `${report.conflictCount} conflict${report.conflictCount === 1 ? '' : 's'}` : `${report.warnCount} warning${report.warnCount === 1 ? '' : 's'}`}</span>
      <span class="gc-flight-sep" aria-hidden="true">·</span>
      <span class="gc-num ${vramTone}">${vramLabel}</span>
    </div>
    <div class="gc-flight-rows">${rows}</div>
  </div>`
}

function hitchCoachHtml(r: SessionRecap): string {
  const copySlabs = sw('LARP_COPY_SLABS')
  const copySlabsVerify = !!copySlabs?.eff.on && unq(copySlabs.eff.val).trim().toLowerCase() === 'verify'
  const cards = diagnoseHitches({ recap: r, pad: latestPad, copySlabsVerify })
  if (!cards.length) return ''
  return `<div class="gc-coach" aria-label="Why did it hitch">
    <span class="gc-coach-head">Why did it hitch?</span>
    ${cards.map(c => `<div class="gc-coach-card is-${c.confidence.toLowerCase()}">
      <div class="gc-coach-copy">
        <span class="gc-coach-title"><span class="gc-coach-badge">${esc(c.confidence)}</span>${esc(c.title)}</span>
        <span class="gc-coach-detail">${esc(c.detail)}</span>
      </div>
      ${c.action ? `<button type="button" class="btn sm" data-action="coach-action" data-coach-kind="${esc(c.action.kind)}" data-coach-target="${esc(c.action.target)}">${esc(c.action.label)}</button>` : ''}
    </div>`).join('')}
  </div>`
}

function dualSenseDeckHtml(): string {
  if (!snap) return ''
  const lock = running() || starting
  const badge = padConnectionBadge(livePadStatus)
  const active = activePresetId(snap.switches)
  const hasAny = (names: string[]) => names.some(n => !!sw(n))
  const btBuf = dsSwitchInt(snap.switches, 'LARP_DS_BT_BUFFER_MS', 64)
  const rumbleSynth = dsSwitchBool(snap.switches, 'LARP_DS_RUMBLE_SYNTH', false)
  const idleMin = dsSwitchInt(snap.switches, 'LARP_DS_IDLE_MINUTES', 0)
  const lowPulse = dsSwitchBool(snap.switches, 'LARP_DS_LOW_BATTERY_PULSE', true)
  const hasV72Controls = hasAny(['LARP_DS_BT_BUFFER_MS', 'LARP_DS_RUMBLE_SYNTH', 'LARP_DS_IDLE_MINUTES', 'LARP_DS_LOW_BATTERY_PULSE'])
  return `<section class="gc-ds-deck" id="gc-ds-deck" aria-label="DualSense Live Deck">
    <div class="gc-ds-top">
      <span class="gc-ds-title">DualSense Live Deck</span>
      <div class="gc-ds-meta">
        <span class="gc-pill is-${badge.tone === 'muted' ? 'info' : badge.tone === 'warn' ? 'warn' : badge.tone === 'ok' ? 'ok' : 'synergy'}"><span class="gc-pill-dot"></span>${esc(badge.label)}</span>
        <span>Battery ${esc(badge.batteryText)}</span>
        <span>· ${esc(badge.rateText)}</span>
      </div>
    </div>
    <div class="gc-ds-presets">
      ${DUALSENSE_PRESETS.map(p => `<button type="button" class="gc-ds-preset" data-action="ds-preset" data-ds-preset="${esc(p.id)}" aria-pressed="${active === p.id}"${lock ? ' disabled' : ''}>
        <span class="gc-ds-preset-label">${esc(p.label)}</span>
        <span class="gc-ds-preset-sub">${esc(p.tagline)}</span>
      </button>`).join('')}
    </div>
    ${hasV72Controls ? `<div class="gc-ds-controls">
      ${sw('LARP_DS_BT_BUFFER_MS') ? `<div class="gc-ds-ctl"><label for="gc-ds-bt-buf">BT buffer (ms)</label><input id="gc-ds-bt-buf" class="input" type="number" min="8" max="255" step="4" value="${btBuf}" data-ds-num="LARP_DS_BT_BUFFER_MS"${lock ? ' disabled' : ''}></div>` : ''}
      ${sw('LARP_DS_IDLE_MINUTES') ? `<div class="gc-ds-ctl"><label for="gc-ds-idle">Idle off (min)</label><input id="gc-ds-idle" class="input" type="number" min="0" max="240" step="5" value="${idleMin}" data-ds-num="LARP_DS_IDLE_MINUTES"${lock ? ' disabled' : ''}></div>` : ''}
      ${sw('LARP_DS_RUMBLE_SYNTH') ? `<div class="gc-ds-ctl"><label for="gc-ds-synth">Ducked rumble synth</label>${toggle('id="gc-ds-synth" data-ds-bool="LARP_DS_RUMBLE_SYNTH"', rumbleSynth, lock)}</div>` : ''}
      ${sw('LARP_DS_LOW_BATTERY_PULSE') ? `<div class="gc-ds-ctl"><label for="gc-ds-pulse">Low-battery pulse</label>${toggle('id="gc-ds-pulse" data-ds-bool="LARP_DS_LOW_BATTERY_PULSE" data-ds-inv="1"', lowPulse, lock)}</div>` : ''}
    </div>` : ''}
  </section>`
}

function recapCardHtml(): string {
  const r = recapShown()
  if (!r) {
    const note = recapFailed ? "Couldn't read the last session log. Open Details to try again." : 'Reading the last session log...'
    return `<section class="cw-recap" aria-label="Last session">
      <div class="cw-recap-head"><span class="cw-recap-title">Last session</span><span class="cw-recap-note">${note}</span><span class="cw-recap-tools">${recapDetailsToggleHtml()}</span></div>
      ${recapDetailsOpen ? `<div class="cw-recap-panel" id="cw-recap-details">${recapToolsHtml(false)}</div>` : ''}
    </section>`
  }
  if (store(RECAP_DISMISS_KEY) === recapKeyOf(recap!)) return ''
  const verdict =
    r.partial ? ['Partial log', 'is-warn']
    : r.outcome === 'clean' ? ['Closed cleanly', 'is-ok']
    : r.outcome === 'error' ? ['Ended with an error', 'is-bad']
    : r.outcome === 'in-progress' ? ['This session so far', 'is-warn']
    : r.outcome === 'interrupted' ? ['Did not close cleanly', 'is-warn']
    : ['No session yet', '']
  const hints = recapHints(r)
  const primary = recapPrimaryIssue(r)
  const primaryIndex = primary ? hints.findIndex(h => h.tone === 'bad' || h.tone === 'warn') : -1
  const primaryFixIds = new Set(primary?.fixes.map(f => f.id) ?? [])
  const primaryHtml = primary
    ? `<p class="cw-recap-hint is-${primary.tone}">${esc(primary.text)}</p>${primary.fixes.length ? `<div class="cw-recap-fixes">${primary.fixes.map(recapFixButtonHtml).join('')}</div>` : ''}`
    : ''
  const stats = recapStatsLine(r)
  const chips = recapChips(r).map(c => `<span class="cw-recap-chip">${esc(c)}</span>`).join('')
  const detailHints = hints.filter((_, i) => i !== primaryIndex).map(h => `<p class="cw-recap-hint is-${h.tone}">${esc(h.text)}</p>`).join('')
  const detailFixes = recapFixes(r).filter(f => !primaryFixIds.has(f.id))
  const detailFixesHtml = detailFixes.length ? `<div class="cw-recap-fixes">${detailFixes.map(recapFixButtonHtml).join('')}</div>` : ''
  const panel = recapDetailsOpen
    ? `<div class="cw-recap-panel" id="cw-recap-details">${chips ? `<div class="cw-recap-chips">${chips}</div>` : ''}${detailHints}${detailFixesHtml}${recapToolsHtml()}</div>`
    : ''
  const when = r.exists && r.started ? formatWhen(r.started) : ''
  return `<section class="cw-recap" aria-label="Last session">
    <div class="cw-recap-head">
      <span class="cw-recap-title">Last session${when ? ` <span class="cw-recap-when">${esc(when)}</span>` : ''}</span>
      <span class="cw-fact ${verdict[1]}">${esc(verdict[0])}</span>
      <span class="cw-recap-tools">${recapDetailsToggleHtml()}<button type="button" class="btn sm ghost icon-only cw-recap-dismiss" data-action="recap-dismiss" aria-label="Dismiss this session's recap, until a newer session ends" title="Dismiss until a newer session ends">${icons.close}</button></span>
    </div>
    ${stats ? `<p class="cw-recap-stats">${esc(stats)}</p>` : ''}
    ${runHealth(r.perf, -1, r.frameCap)}
    ${monitorHint(r)}
    ${memoryTrail(r.memoryTrail)}
    ${hitchCoachHtml(r)}
    ${primaryHtml}
    ${panel}
  </section>`
}

/* ---- global command palette (Ctrl+K): overlay in mountShell, search in src/command.ts ---- */

const PAGE_ALIASES: Record<string, string> = {
  play: 'home start game',
  updates: 'update news changelog release notes version',
  achievements: 'trophy unlocks gamerscore progress',
  friends: 'co-op multiplayer invite join host friends',
  setup: 'pc setup checks driver pagefile auto recommended fix GPU VRAM memory other apps usage',
  settings: 'about updates theme offline density palette studio',
  switches: 'all switches toggles search find',
  profiles: 'profiles setups share code diff compare graphics file import export json',
  support: 'support help paste settings code export zip logs report diagnostics',
  console: 'log console errors live log runs',
  monitor: 'performance frame timing frametime graph chart displayed generated FPS lows GPU VRAM F9',
}

function commandIndexItems(): CommandItem[] {
  if (cachedCommands) return cachedCommands
  const switches: SwitchCommandSource[] = (snap?.switches ?? []).map(s => {
    const f = featureOf(s)
    const group = GROUPS.find(g => g.id === f.group)?.label ?? s.section
    return { name: s.name, label: f.label, hint: f.hint, section: group, currentValue: paletteCurrentValue(s.name, stateText(s, f, s.eff), s.eff.on) }
  })
  return cachedCommands = buildCommandIndex(switches, TABS.map(t => ({ id: t.id, label: t.label, keywords: PAGE_ALIASES[t.id] ?? '' })))
}

function commandResultsNow(): CommandItem[] {
  return searchCommands(commandIndexItems(), commandQuery, 14)
}

function drawCommandResults(): void {
  const host = el('command-results')
  if (!host) return
  const items = commandResultsNow()
  commandDrawn = items
  if (commandSel >= items.length) commandSel = Math.max(0, items.length - 1)
  if (commandSel < 0 && items.length) commandSel = 0
  const kindLabel = (k: CommandItem['kind']) => (k === 'switch' ? 'Switch' : k === 'page' ? 'Page' : 'Action')
  const technical = /^larp[\s_-]/i.test(commandQuery.trim())
  const subtitle = (item: CommandItem) => technical && item.switchName ? item.switchName + ' · ' + item.subtitle : item.subtitle
  host.innerHTML = items.length
    ? items.map((item, i) => `<button type="button" class="cw-command-row${i === commandSel ? ' is-selected' : ''}" role="option" id="command-opt-${i}" aria-selected="${i === commandSel}" data-command-index="${i}"><span class="cw-command-kind">${kindLabel(item.kind)}</span><span class="cw-command-main"><span class="cw-command-title">${esc(item.title)}</span><span class="cw-command-sub">${esc(subtitle(item))}</span></span></button>`).join('')
    : `<div class="cw-command-empty">No match. Try a word from a switch name, a page, or an action.</div>`
  const input = el('command-input')
  if (input) input.setAttribute('aria-activedescendant', items.length ? 'command-opt-' + commandSel : '')
  const sel = host.querySelector('.cw-command-row.is-selected')
  sel?.scrollIntoView?.({ block: 'nearest' })
}

/** Keep the highlight on the list the player can see while a snapshot reloads. */
function selectCommand(index: number, scroll: boolean): void {
  if (index === commandSel || !commandDrawn[index]) return
  const row = el('command-opt-' + index)
  if (!row) return
  const current = el('command-opt-' + commandSel)
  current?.classList.remove('is-selected')
  current?.setAttribute('aria-selected', 'false')
  commandSel = index
  row.classList.add('is-selected')
  row.setAttribute('aria-selected', 'true')
  el('command-input')?.setAttribute('aria-activedescendant', row.id)
  if (scroll) row.scrollIntoView({ block: 'nearest' })
}

function paletteBlockedNow(): boolean {
  return !paletteMayOpen({
    sheetOpen: el('cw-sheet')?.hidden === false,
    newsOpen: false, // Ctrl+K closes the small What's new sheet instead of being blocked by it
    prepOpen: el('prep-sheet')?.hidden === false,
    tourOpen: tourIndex >= 0,
  })
}

function openCommand(): void {
  if (commandOpen || binding || paletteBlockedNow()) return
  if (news) closeNews(true)
  if (menuOpen) setPlayMenu(false)
  commandReturn = document.activeElement as HTMLElement | null
  commandOpen = true
  commandQuery = ''
  commandSel = 0
  const host = el('command-backdrop')
  if (host) host.hidden = false
  const input = el<HTMLInputElement>('command-input')
  if (input) {
    input.value = ''
    drawCommandResults()
    input.focus()
    input.select()
  } else {
    drawCommandResults()
  }
}

function closeCommand(restore = true): void {
  cachedCommands = null
  if (!commandOpen) return
  commandOpen = false
  const host = el('command-backdrop')
  if (host) host.hidden = true
  if (!restore && host?.contains(document.activeElement)) (document.activeElement as HTMLElement)?.blur?.()
  if (restore && commandReturn?.isConnected) commandReturn.focus({ preventScroll: true })
  commandReturn = null
}

function flashSwitchRow(name: string): void {
  const row = document.querySelector<HTMLElement>('[data-row-key="' + CSS.escape(name) + '"]')
  if (!row) return
  row.scrollIntoView?.({ block: 'center' })
  row.classList.add('cw-command-flash')
  window.setTimeout(() => row.classList.remove('cw-command-flash'), 2200)
}

// Switching tabs already draws the list. An in-page jump also needs fresh filter
// buttons and a cleared search field, even when no tab change takes place.
function showSwitchResults(focus = false): void {
  if (tab === 'switches' && mode === 'advanced') renderPane()
  selectTab('switches', focus)
}

/** jump to one switch: open its group, show it unfiltered, scroll to it and flash it (never toggles) */
function jumpToSwitch(name: string): void {
  const s = sw(name)
  if (!s) {
    setNotice('That switch is not in this script: ' + name, true)
    return
  }
  const feat = featureOf(s)
  closedGroups.delete(feat.group)
  if (feat.tier === 'dev') showDev = true
  newOnly = false
  changedOnly = false
  switchSearch = ''
  showSwitchResults()
  window.setTimeout(() => flashSwitchRow(name), 40)
}

/** open the switches page pre-filtered, flashing the first row, for the recap quick fixes */
function openSwitchesSearch(search: string): void {
  newOnly = false
  changedOnly = false
  switchSearch = search
  showSwitchResults()
  window.setTimeout(() => {
    const row = document.querySelector<HTMLElement>('[data-row-key]')
    if (row) flashSwitchRow(row.dataset.rowKey ?? '')
  }, 40)
}

function openSwitchTag(tag: string): void {
  if (tag === 'new') {
    showNewSwitches()
    return
  }
  if (tag === 'changed') {
    changedOnly = true
    newOnly = false
    switchSearch = ''
  } else {
    changedOnly = false
    newOnly = false
    switchSearch = tag
  }
  showSwitchResults()
}

/** run one picked item through the handlers the buttons already use */
async function runCommandItem(item: CommandItem): Promise<void> {
  const ret = commandReturn
  closeCommand(false)
  // the support sheet takes its focus-return from the active element, so give it the pre-palette one
  if (item.action === 'copy-support-report' && ret?.isConnected) ret.focus({ preventScroll: true })
  const dummy = document.createElement('button')
  dummy.type = 'button'
  try {
    if (item.kind === 'page' && item.tab) {
      selectTab(item.tab as Tab)
    } else if (item.kind === 'switch' && item.switchName) {
      jumpToSwitch(item.switchName)
    } else if (item.action === 'export-logs') {
      await runAction('export-logs', dummy)
    } else if (item.action === 'open-logs') {
      await runAction('open-logs', dummy)
    } else if (item.action === 'settings-section' && item.tag) {
      showSettings(item.tag as SettingsSection)
    } else if (item.action === 'game-section' && item.tag) {
      showGameSection(item.tag as GameSection)
    } else if (item.action === 'f10-edit') {
      if (!f10EditorEnabled()) {
        setNotice('In-game settings editing needs a settings file, layer v56 or later, and a supported launch script with in-game choices enabled.')
      } else if (running() || starting || prep || busy || layerBusyNow()) {
        setNotice('Close the game and wait for preparation or updates to finish before editing in-game settings.')
      } else {
        await editF10(ret ?? dummy)
      }
    } else if (item.action === 'pad-test') {
      testController(ret ?? dummy)
    } else if (item.action === 'compare-runs') {
      historyCollapsed = false
      showSessions()
      jumpToComparison = !history && !historyFailed
      if (!jumpToComparison) focusComparison()
    } else if (item.action === 'support') {
      selectTab('support', true)
    } else if (item.action === 'copy-support-report') {
      await runAction('report', dummy)
    } else if (item.action === 'copy-diagnostics') {
      await copyFullDiagnostics()
    } else if (item.action === 'refresh-recap') {
      showSessions()
      await runAction('recap-refresh', dummy)
    } else if (item.action === 'refresh-coop-recap') {
      showGameSection('multiplayer')
      await loadCoopRecap()
      { const card = el('cw-mp'); if (card && card.isConnected) card.outerHTML = multiplayerCardHtml() }
    } else if (item.action === 'toggle-density') {
      dummy.dataset.density = nextDensity(density)
      await runAction('density', dummy)
    } else if (item.action === 'check-updates') {
      selectTab('updates')
      const check = document.querySelector<HTMLButtonElement>('[data-cw-update="check"]')
      if (check) check.click()
      else setNotice('Open Updates to check for a new launcher.')
    } else if (item.action === 'fg-ngx' || item.action === 'fg-streamline') {
      await chooseFramePath(item.action === 'fg-streamline' ? 'streamline' : 'ngx')
    } else if (item.action === 'switches-tag') {
      openSwitchTag(item.tag ?? '')
    }
  } catch (error) {
    setNotice(error, true)
  }
}

function runSelectedCommand(): void {
  const item = commandDrawn[commandSel]
  if (item) void runCommandItem(item)
}

let favorites = readFavorites(store(FAVORITES_KEY))
let gameSection: GameSection = favorites.length ? 'favorites' : 'graphics'

function favoritePanel(rows: SwitchView[]): string {
  const items = favoriteRows(favorites, rows)
  const intro = items.length
    ? 'These controls follow the active profile. Stars stay on this PC.'
    : 'Star a switch to put its control here. Your choices stay on this PC.'
  const count = favorites.length - items.length
  const missing = count > 0 ? '<p class="cw-ro">' + count + ' unavailable in this build. Stars are kept for later.</p>' : ''
  return `<div class="favorite-panel">
    <div class="favorite-head"><span>${intro}</span>
      <button class="btn sm" type="button" data-action="favorite-browse">Browse switches</button>
    </div>
    <div class="flat-rows">${items.map(s => switchRowHtml(s)).join('')}</div>
    ${missing}
  </div>`
}

function showGameSection(next: GameSection): void {
  if (!Object.hasOwn(gameSections, next)) return
  homeMore = true
  gameSection = next
  if (tab !== 'play') selectTab('play')
  else redrawPreservingFocus()
  el('game-' + next)?.focus({ preventScroll: true })
  if (next === 'graphics' && !running() && !starting) void loadRecap()
  if (next === 'input') void refreshPadStatus()
  document.querySelector('[data-action="home-more"]')?.scrollIntoView({ block: 'start' })
}

let jumpToComparison = false

function focusComparison(): void {
  jumpToComparison = false
  if (tab !== 'play' || !sessionsVisible) return
  el('compare-baseline')?.focus({ preventScroll: true })
  document.querySelector('.coast-comparison')?.scrollIntoView({ block: 'start' })
}

function showSessions(): void {
  sessionsVisible = true
  if (tab !== 'play') selectTab('play')
  else redrawPreservingFocus()
  const target = document.querySelector<HTMLButtonElement>('[data-action="sessions"]')
  target?.focus({ preventScroll: true })
  target?.scrollIntoView({ block: 'start' })
}

function renderAdjustments(plain: boolean): string {
  if (!snap) return ''
  const current = snap
  const content = () => {
    switch (gameSection) {
      case 'favorites': return favoritePanel(current.switches)
      case 'graphics': {
        const picture = plain ? QUICK.picture.filter(q => q.name !== 'LARP_RAY_TRACING') : QUICK.picture
        return [
          seriesRow(), displayRow(), scaleRow(), fgRowHtml(plain), valueRowsHtml(true), plain ? '' : framePairRow(), frameWarpRowHtml(),
          '<div data-graphics-memory>' + graphicsMemory() + '</div>',
          vramBudgetHtml(),
          pillRow('Picture', 'Right-click an option for details', picture, plain),
          valueRowsHtml(false), shaderRow(plain),
          f10Row(),
          plain ? '' : extrasRow(),
        ].join('')
      }
      case 'input':
        return [
          dualSenseDeckHtml(),
          inputRow(),
          quickRow('Controller test', 'Check both sticks, triggers and face buttons before playing.', testButton()),
          dpadRow(), triggerKeysRow(), throttleRow(), gameKeys(), promptsRow(),
          pillRow('Gameplay', 'Right-click an option for details', QUICK.qol, plain),
          plain ? '' : pillRow('Controller', padLabel(sw('LARP_DS_BT_HAPTICS') ? latestPad : 'none'), QUICK.pad, false),
          menuShortcutRow(),
          plain ? '' : gyroRow(),
          pollRow(), vibrationRow(),
          plain ? '' : quickRow('Intro video', 'Off skips to the title screen', toggle('data-start="intro"', current.intro, running()), { mod: current.intro }),
        ].join('')
      case 'world':
        return weatherCardHtml(plain) + varWeatherHtml({
          coop: multiplayerOn(sw('LARP_NATIVE_MODS')?.eff ?? null, sw('LARP_COOP')?.eff ?? null),
          locked: running(),
        })
      case 'multiplayer':
        return multiplayerCardHtml() || '<p class="cw-ro">Your current launch script does not include multiplayer.</p>'
    }
  }
  return `<nav class="coast-sections" aria-label="Game settings">
    ${Object.entries(gameSections).map(([key, label]) =>
      `<button type="button" class="btn sm ghost" id="game-${key}" data-action="game-section" data-section="${key}" aria-pressed="${gameSection === key}">${esc(label)}</button>`).join('')}
    </nav><div class="quick-grid">${content()}</div>`
}

function renderPlay(): string {
  if (!snap) return `<div class="empty-state">Reading ${esc(scriptName())}...</div>`
  if (snap.error) {
    return `
      <div class="play-stack cw-home">
        <section class="cw-daily is-broken" aria-label="Not ready">
          <div class="cw-daily-copy"><span class="cw-daily-text">Looked for it here</span><span class="cw-changes-list"><code>${esc(snap.paths.src)}</code></span></div>
          <div class="cw-daily-actions">
            <button type="button" class="btn sm" data-open="play">${icons.folder}<span>Open the play folder</span></button>
          </div>
        </section>
      </div>`
  }
  const plain = mode === 'easy'
  const everyday = [profileRow(plain), hardwarePresetRow(), capRow()].join('')
  const adjustments = homeMore ? renderAdjustments(plain) : ''
  const shortcuts = !homeMore && look !== 'classic'
    ? `<nav class="play-shortcuts" aria-label="Open game settings">
        ${Object.entries(gameSections).map(([key, label]) =>
          `<button type="button" data-action="game-section" data-section="${key}">${shortcutIcon(key as GameSection)}<span>${esc(label)}</span></button>`).join('')}
      </nav>`
    : ''
  const adjust = `
    <button type="button" class="cw-more" data-action="home-more" aria-expanded="${homeMore}" aria-controls="cw-adjust-body">
      <span class="cw-more-chevron">${icons.chevron}</span>
      <span class="cw-more-label">Game settings</span>
      ${homeMore || shortcuts ? '' : '<span class="cw-more-hint">Graphics, controls, weather and co-op</span>'}
    </button>`
  return `
    <div class="play-stack cw-home">
      <div class="coast-status">
        <div class="cw-home-top" id="home-chip">${chipHtml()}</div>
      </div>
      ${snap.payloadNote ? `<div class="cw-last cw-home-last"><span class="cw-ro">${esc(snap.payloadNote)}</span></div>` : ''}
      ${running() ? `<div class="cw-last cw-home-last" data-last-run>${lastRunHtml()}</div>` : ''}
      <div id="home-safe">${safeOfferHtml()}</div>
      <div id="home-reoffer">${reofferHtml()}</div>
      ${fgWarnHtml()}
      ${coopWarnHtml()}
      ${iniShadowHtml()}
      ${flightCheckHtml()}
      <div class="quick-grid play-basics">${everyday}</div>
      ${hardwarePreviewPanel()}
      <section class="cw-adjust${homeMore ? ' is-open' : ''}" aria-label="Game settings">
        ${shortcuts ? `<div class="play-jump">${adjust}${shortcuts}</div>` : adjust}
        ${homeMore ? `<div class="cw-adjust-body" id="cw-adjust-body">${adjustments}</div>` : '<div id="cw-adjust-body" hidden></div>'}
      </section>
      <section class="cw-adjust coast-sessions${sessionsVisible ? ' is-open' : ''}">
        <button type="button" class="cw-more" data-action="sessions" aria-expanded="${sessionsVisible}">
          <span class="cw-more-chevron">${icons.chevron}</span>
          <span class="cw-more-label">Session history</span>
          <span class="cw-more-hint">Compare runs and review logs</span>
        </button>
        ${sessionsVisible ? `<div data-recap>${recapCardHtml()}</div><div data-history>${historyCardHtml()}</div>` : ''}
      </section>
      ${changeCount() || choices.next('undo') || choices.next('redo') ? dailyBarHtml(plain) : ''}
      <nav class="cw-tiles" id="play-tiles" aria-label="More places">${tilesHtml()}</nav>
      <footer class="facts-bar" id="play-facts">${factsBarHtml()}</footer>
    </div>`
}

/* ============================================================================
 * all switches page
 * ============================================================================ */

/* Each row is a FEATURE in plain words, not a script line: the toggle means "this is on", also
 * for the switches whose line turns something off (see features.ts). The line itself stays
 * visible, small, under the row. */

/** the picks of an enum row; the shader set also offers the folders without a line */
function rowChoices(s: SwitchView, f: Feature): Choice[] {
  if (s.name !== SHADER_SWITCH) return choicesOf(s, f.control)
  const choices: Choice[] = shaderOpts().map(o => ({
    label: o.warn ? `${o.label} (${o.warn})` : o.label,
    on: true,
    raw: o.val,
    warn: o.warn || undefined,
  }))
  choices.push({ label: 'Unset', on: false })
  return choicesOf(s, { kind: 'enum', choices })
}

/** the old row: the line's own on/off and value, for a switch this launcher does not know */
function rawControl(s: SwitchView, id: string, lock: boolean): string {
  const uniq: string[] = []
  for (const l of s.lines) if (!uniq.some(v => v.toLowerCase() === l.val.toLowerCase())) uniq.push(l.val)
  let value = ''
  if (uniq.length > 1) {
    const opts = [...uniq]
    if (!opts.some(v => v.toLowerCase() === s.eff.val.toLowerCase())) opts.push(s.eff.val)
    value = `
      <div class="select-wrap cw-val">
        <select class="select-native cw-mono" data-variant="${esc(s.name)}"${lock ? ' disabled' : ''} title="${esc(s.eff.val)}">
          ${opts.map(v => `<option value="${esc(v)}"${v.toLowerCase() === s.eff.val.toLowerCase() ? ' selected' : ''}>${esc(showVal(v))}</option>`).join('')}
        </select>
        <span class="select-chevron">${icons.chevron}</span>
      </div>`
  } else if (/^"[^"]*"$/.test(s.eff.val)) {
    value = `<input type="text" class="input cw-val cw-mono" data-value="${esc(s.name)}" value="${esc(showVal(s.eff.val))}" spellcheck="false" autocomplete="off"${lock ? ' disabled' : ''} title="${esc(s.eff.val)}">`
  } else {
    value = `<span class="cw-ro cw-mono" title="${esc(s.eff.val)}">${esc(showVal(s.eff.val))}</span>`
  }
  return `${value}<span class="cw-unit" title="Turns the script line itself on or off">Line</span>${toggle(`data-sw="${esc(s.name)}"`, s.eff.on, lock, id)}`
}

function featureControl(s: SwitchView, f: Feature, id: string, lock: boolean): string {
  const c = f.control
  const name = esc(s.name)
  const dis = lock ? ' disabled' : ''
  switch (c.kind) {
    case 'bool':
      return toggle(`data-feat="${name}"`, boolOn(c, s.eff), lock, id)
    case 'enum':
    case 'variants': {
      const all = rowChoices(s, f)
      const cur = choiceIndex(all, s.eff)
      if (all.length <= 4 && all.every(ch => ch.label.length <= 14)) {
        return `<div class="segmented cw-pick" role="radiogroup" aria-label="${esc(f.label)}">${all
          .map(
            (ch, i) =>
              `<button type="button" class="seg-btn${ch.warn ? ' is-warn' : ''}" data-feat-pick="${name}" data-val="${i}" aria-pressed="${i === cur}"${dis}>${esc(ch.label)}</button>`,
          )
          .join('')}</div>`
      }
      return `
        <div class="select-wrap cw-val cw-wide${all[cur]?.warn ? ' is-warn' : ''}">
          <select class="select-native" id="${esc(id)}" data-feat-select="${name}"${dis}>
            ${all.map((ch, i) => `<option value="${i}"${i === cur ? ' selected' : ''}>${esc(ch.label)}</option>`).join('')}
          </select>
          <span class="select-chevron">${icons.chevron}</span>
        </div>`
    }
    case 'number': {
      const shown = numberShown(c, s.eff)
      if (c.slider && c.min !== undefined && c.max !== undefined) {
        return `
          <div class="cw-slider">
            <input type="range" id="${esc(id)}" aria-label="${esc(f.label)}" data-feat-num="${name}" min="${c.min}" max="${c.max}" step="${c.step ?? 1}" value="${esc(shown)}"${dis}>
            <output class="cw-num-out cw-mono" data-out="${name}" data-unit="${esc(c.unit)}">${esc(shown)} ${esc(c.unit)}</output>
          </div>`
      }
      return `
        <div class="cw-num">
          <input type="text" inputmode="decimal" class="input cw-val cw-mono" id="${esc(id)}" data-feat-num="${name}" value="${esc(s.eff.on ? unq(s.eff.val) : '')}"
            placeholder="${esc(c.unset ?? '')}" spellcheck="false" autocomplete="off"${dis}>
          <span class="cw-unit">${esc(c.unit)}</span>
        </div>`
    }
    case 'text': {
      const field = `<input type="text" class="input cw-val cw-wide cw-mono" id="${esc(id)}" data-feat-text="${name}" value="${esc(s.eff.on ? unq(s.eff.val) : '')}"
        placeholder="${esc(c.unset ?? '')}" spellcheck="false" autocomplete="off"${dis}>`
      if (!isKeySwitch(s.name, c.kind)) return field
      const on = binding === s.name
      return `${field}<button type="button" class="btn sm cw-bind${on ? ' is-armed' : ''}" id="bind-${name}" data-action="bind-key" data-name="${name}" aria-pressed="${on}"
        title="Press a key, or the middle or a side mouse button. Esc cancels"${dis}>${on ? 'Press a key...' : 'Press a key'}</button>`
    }
    case 'path':
      return `<span class="cw-ro cw-mono" title="${esc(s.eff.val)}\nset by the script, not changed here">${esc(s.eff.on ? showVal(s.eff.val) : 'Not set')}</span>`
    default:
      return rawControl(s, id, lock)
  }
}

/** the daily state in the row's own words (the shader set by the names of its picker) */
function dailyText(s: SwitchView, f: Feature): string {
  if (f.control.kind === 'enum' || f.control.kind === 'variants') {
    const all = rowChoices(s, f)
    const at = choiceIndex(all, s.def)
    if (at >= 0) return all[at].label
  }
  return stateText(s, f, s.def)
}

/** switch rows opened with "more": their tags and script line show */
const openRows = new Set<string>()

function switchRowHtml(s: SwitchView, f = featureOf(s)): string {
  const c = f.control
  const padLegacy = s.name === 'LARP_PAD_DEADZONE'
  const tuneLink = padLegacy || s.name === tuneKey || s.name === faceKey
  const tune = padLegacy && sw(tuneKey)?.eff
  const overridden = tune && tune.on && readTune(unq(tune.val)) !== null
  const id = 'sw-' + s.name
  const lock = running()
  const off = c.kind === 'bool' ? !boolOn(c, s.eff) : c.kind === 'raw' ? !s.eff.on : false
  const chips = f.isNew ? '<span class="cw-chip is-new" title="Added with this update">New</span>' : ''
  const tip = `${s.name}${s.note ? `\n${s.note}` : ''}`
  const im = explainSw(s.name, s.note)
  const favorite = favorites.includes(s.name)
  const pinLabel = favorite ? 'Remove from Favorites' : 'Add to Favorites on Play'
  // name, description and control by default; the tags and the script line come in when the row
  // is changed, risky, hovered or focused (causeway.css)
  return `
    <div class="setting-row cw-sw ${s.overridden ? 'is-modified' : ''} ${off ? 'is-off' : ''}${im.risk === 'risky' ? ' is-risky' : ''}${openRows.has(s.name) ? ' is-open' : ''}" data-row-key="${esc(s.name)}">
      <button type="button" class="star-control" data-action="favorite" data-name="${esc(s.name)}"
        aria-pressed="${favorite}" aria-label="Favorite ${esc(f.label)}" title="${pinLabel}">
        <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round" aria-hidden="true">
          <path d="m12 2 3.09 6.26 6.91 1-5 4.88 1.18 6.86L12 17.75 5.82 21 7 14.14 2 9.26l6.91-1Z"/>
        </svg>
      </button>
      <div class="setting-info" title="${esc(tip)}">
        <div class="setting-label-row">
          <label class="setting-label" for="${esc(id)}">${esc(f.label)}</label>
          ${chips}
          <span class="mod-dot" title="Changed from launch script default"></span>
          ${s.overridden ? `<span class="cw-was">Script default: ${esc(dailyText(s, f))}</span>` : ''}
          <button type="button" class="cw-info-link" data-info="${esc(s.name)}">Details</button>
        </div>
        <p class="setting-desc">${overridden ? 'Controller dead zones take priority. Choose Use Pad dead zone there to use this value.' : esc(f.hint)}${tuneLink ? ' <button type="button" class="cw-info-link" data-action="pad-test">Test and tune</button>' : ''}</p>
        <div class="cw-sw-more">
          ${impactHtml(im)}
          <p class="cw-line cw-mono">${esc(lineText(s.name, s.eff))}</p>
        </div>
      </div>
      <div class="setting-control-cell">
        <button type="button" class="btn sm icon-only ghost revert-btn" data-reset="${esc(s.name)}"
          title="Back to usual" aria-label="Reset ${esc(f.label)}"${lock ? ' disabled' : ''}>${icons.revert}</button>
        ${featureControl(s, f, id, lock)}
      </div>
    </div>`
}

/** the line state a control asks for; null when what was typed is not usable */
function featureOp(name: string, input: { checked?: boolean; pick?: number; text?: string }): Op | null {
  const s = sw(name)
  if (!s) return null
  const f = featureOf(s)
  const c = f.control
  if (c.kind === 'bool' && input.checked !== undefined) return boolOp(name, c, input.checked)
  if ((c.kind === 'enum' || c.kind === 'variants') && input.pick !== undefined) {
    const ch = rowChoices(s, f)[input.pick]
    return ch ? choiceOp(name, ch) : null
  }
  if (c.kind === 'number' && input.text !== undefined) return numberOp(name, c, input.text)
  // clearing co-op means explicit off, not unset: unset would fall through to the
  // game's Settings coop row (multiplayer.ps1:48-53)
  if (name === 'LARP_COOP' && input.text !== undefined && !input.text.trim()) return { name, on: true, val: '"off"' }
  if (c.kind === 'text' && input.text !== undefined) return textOp(name, c, input.text)
  return null
}

async function setFeature(name: string, input: { checked?: boolean; pick?: number; text?: string }): Promise<void> {
  const op = featureOp(name, input)
  if (op) await setSwitches([op])
  // what was typed is refused, or the redraw was held back because another field is being typed
  // in (tab from one field to the next): draw the list now and give that field its focus back
  const active = document.activeElement
  const typing = active instanceof HTMLInputElement && active.type === 'text' && active.id.startsWith('sw-')
  if (!op || typing) {
    drawSwitchList()
    if (typing) el(active.id)?.focus({ preventScroll: true })
  }
}

/* press to bind: the key switches record the next key or mouse button. the idea and the swallowing of
 * the mouse events after a recorded press come from kira-launcher's ui/keys.js (realbritakee, gpl-3.0);
 * rewritten here, see src/keybind.ts */
const AFTER_PRESS = ['mouseup', 'click', 'auxclick', 'contextmenu']

function swallow(e: Event): void {
  e.preventDefault()
  e.stopImmediatePropagation()
}

function startBinding(name: string): void {
  if (!name || running()) return
  stopBinding()
  binding = name
  window.addEventListener('keydown', onBindKey, true)
  window.addEventListener('mousedown', onBindMouse, true)
  drawBindButton(name)
}

function stopBinding(): void {
  if (!binding) return
  const name = binding
  binding = ''
  window.removeEventListener('keydown', onBindKey, true)
  window.removeEventListener('mousedown', onBindMouse, true)
  drawBindButton(name)
}

function drawBindButton(name: string): void {
  const b = el<HTMLButtonElement>(`bind-${name}`)
  if (!b) return
  const on = binding === name
  b.classList.toggle('is-armed', on)
  b.setAttribute('aria-pressed', String(on))
  b.textContent = on ? 'Press a key...' : 'Press a key'
}

function takeBinding(value: string): void {
  const name = binding
  stopBinding()
  const s = sw(name)
  if (!s) return
  setNotice(`${featureOf(s).label}: ${value}`)
  void setFeature(name, { text: value })
}

function onBindKey(e: KeyboardEvent): void {
  swallow(e)
  // shift, ctrl and alt wait for the real key
  if (e.repeat || MODIFIER_KEYS.includes(e.key)) return
  if (e.key === 'Escape') {
    stopBinding()
    return
  }
  const v = keyValue(e)
  if (v) takeBinding(v)
  else {
    stopBinding()
    setNotice('That key has no name here. Type it in the field instead.')
  }
}

function onBindMouse(e: MouseEvent): void {
  swallow(e)
  // the release and click of this press stay here too: a side button would also go back a page.
  // registered before `swallow`, which would stop it from being called
  window.addEventListener(
    'mouseup',
    () =>
      window.setTimeout(() => {
        for (const t of AFTER_PRESS) window.removeEventListener(t, swallow, true)
      }, 0),
    { capture: true, once: true },
  )
  for (const t of AFTER_PRESS) window.addEventListener(t, swallow, true)
  const v = mouseValue(e.button)
  // left or right click cancels
  if (v) takeBinding(v)
  else stopBinding()
}

const drawnMatches = new WeakMap<HTMLElement, Matches>()

function currentMatches(): Matches {
  // Prefer the difference between this PC's two builds. Old script comments
  // date entire sections, which used to hide ordinary controls under New.
  const last = lastNews()
  const names = last && last.build === snap?.build
    ? last.names : layerRelease(layerBuildNumber(snap?.build))?.addedSwitches
  return switchMatches(snap?.switches ?? [], switchSearch, changedOnly, newOnly, names && new Set(names), showDev)
}

function switchSummaryText(m: Matches): string {
  const devPart = m.devHidden > 0
    ? `${m.devHidden} developer switch${m.devHidden === 1 ? '' : 'es'} hidden`
    : m.devTotal > 0
      ? `${m.devTotal} developer switch${m.devTotal === 1 ? '' : 'es'} shown`
      : ''
  return [`${m.playerTotal} setting${m.playerTotal === 1 ? '' : 's'}`, devPart].filter(Boolean).join(' · ')
}

function switchListHtml({ rows, words, filtering }: Matches = currentMatches()): string {
  if (!snap) return ''
  if (!rows.length) {
    return `<div class="empty-state">${
      newOnly && !words.length && !changedOnly
        ? 'No new switches in this update.'
        : changedOnly && !words.length
        ? 'Nothing changed from usual. Every switch is as the script has it.'
        : `No switch matches "${esc(switchSearch.trim())}". Try a word from its name or its description.`
    }</div>`
  }
  if (!grouped) return `<div class="flat-rows">${rows.map(r => switchRowHtml(r.s, r.f)).join('')}</div>`
  return GROUPS.map(g => {
    const mine = rows.filter(r => r.f.group === g.id)
    if (!mine.length) return ''
    const changed = mine.filter(r => r.s.overridden).length
    const open = filtering || !closedGroups.has(g.id)
    return `
      <section class="cw-group${open ? ' is-open' : ''}">
        <button type="button" class="cw-group-head" data-group="${g.id}" aria-expanded="${open}"${filtering ? ' disabled' : ''}>
          <span class="cw-group-chevron">${icons.chevron}</span>
          <span class="cw-group-title">${g.label}</span>
          <span class="cw-group-hint">${g.hint}</span>
          ${changed ? `<span class="nav-pill" title="Changed from usual">${changed}</span>` : ''}
          <span class="cw-group-count">${mine.length}</span>
        </button>
        ${open ? `<div class="flat-rows">${mine.map(r => switchRowHtml(r.s, r.f)).join('')}</div>` : ''}
      </section>`
  }).join('')
}

function renderSwitches(): string {
  if (!snap) return `<div class="empty-state">Reading ${esc(scriptName())}...</div>`
  const n = overrides().length
  const m = currentMatches()
  return `
    <div class="settings-shell">
      <div class="adv-search-row cw-sticky-tools">
        <div class="search-wrap">
          <span class="search-icon">${icons.search}</span>
          <input type="text" class="input" id="switch-search" value="${esc(switchSearch)}"
            placeholder="Find a switch... (Ctrl+K searches everything)" autocomplete="off" spellcheck="false" aria-label="Filter switches">
          <button type="button" class="search-clear" data-action="clear-search" aria-label="Clear"${switchSearch ? '' : ' hidden'}>${icons.close}</button>
        </div>
        <div class="cw-tools">
          <button type="button" class="filter-pill" data-action="changed-only" aria-pressed="${changedOnly}">
            <span>Changed</span><span class="filter-pill-count" id="changed-count">${n}</span>
          </button>
          <button type="button" class="filter-pill" data-action="new-only" aria-pressed="${newOnly}" title="Switches added with the latest update"><span>New</span></button>
          <button type="button" class="filter-pill" data-action="show-dev" aria-pressed="${showDev}" title="Show internal rollback, diagnostic and engineering switches">
            <span>Developer</span><span class="filter-pill-count" id="dev-count">${m.devTotal}</span>
          </button>
          <button type="button" class="filter-pill" data-action="toggle-grouped" aria-pressed="${grouped}" title="Group the switches by what they are for"><span>Grouped</span></button>
          <button type="button" class="btn sm ghost" id="switches-reset" data-action="reset-all"${n && !running() ? '' : ' disabled'}>${icons.revert}<span>Back to usual</span></button>
        </div>
      </div>
      <p class="cw-ro cw-switches-summary" id="switches-summary">${esc(switchSummaryText(m))}</p>
      <div id="switch-list">${switchListHtml(m)}</div>
    </div>`
}

function drawSwitchList(typing = false): void {
  const host = el('switch-list')
  const next = currentMatches()
  if (host) {
    if (typing && sameNonemptyResults(drawnMatches.get(host), next)) return
    host.innerHTML = switchListHtml(next)
    drawnMatches.set(host, next)
  }
  const summary = el('switches-summary')
  if (summary) summary.textContent = switchSummaryText(next)
  const devCount = el('dev-count')
  if (devCount) devCount.textContent = String(next.devTotal)
  const count = el('changed-count')
  if (count) count.textContent = String(overrides().length)
  const reset = el<HTMLButtonElement>('switches-reset')
  if (reset) reset.disabled = !overrides().length || running()
}

/* ============================================================================
 * profiles and diff page
 * ============================================================================ */

let filesPanel: FilePanel | null = null
function changeFiles(panel: FilePanel | null): void {
  filesPanel = panel
  if (panel) profileReview = null
  redrawPreservingFocus()
  const input = el<HTMLInputElement>('graphics-name')
  const next = input ?? el('graphics-source') ?? document.querySelector<HTMLElement>('[data-action="graphics-download"]') ??
    document.querySelector<HTMLElement>('[data-action="graphics-toggle"]')
  next?.focus({ preventScroll: true })
  input?.select()
  el('profile-files')?.scrollIntoView({ block: 'nearest' })
}

async function reviewGraphics(file?: File): Promise<void> {
  const panel = filesPanel
  if (!snap || !panel || panel.request) return
  if (file && (!file.size || file.size > MAX_FILE_BYTES)) {
    setNotice('Choose a nonempty Causeway graphics JSON file up to 16 KiB.', true)
    return
  }
  const profile = snap.profiles.find(p => p.name === panel.source)
  if (!file && panel.source && !profile) return
  const request: NonNullable<FilePanel['request']> = {
    expected: snap.reviewKey, cap: snap.frameRate, mode: file ? 'in' : 'out',
    from: profile && !file ? { name: profile.name, revision: profile.revision } : undefined,
  }
  panel.request = request
  redrawPreservingFocus()
  const current = () => filesPanel === panel && panel.request === request && !!snap && fileCurrent(snap, panel)
  try {
    let data: GraphicsReview
    if (file) {
      const text = await file.text()
      if (!current()) return
      data = await invoke<GraphicsReview>('review_graphics_file', { expected: request.expected, text })
    } else {
      const graphics = await invoke<GraphicsFile>('export_graphics_file', {
        expected: request.expected, source: request.from ?? null, expectedFrameRate: request.cap,
      })
      data = { graphics, skipped: 0 }
    }
    if (!current() || !snap) return
    request.review = data
    if (file) panel.name = freshName(snap)
    changeFiles(panel)
  } catch (e) {
    if (!current()) return
    panel.request = undefined
    changeFiles(panel)
    await handleReviewError(e)
  }
}

// Leave time for WebView to acquire the data even on a slow save dialog.
function downloadText(name: string, text: string, type: string): void {
  const url = URL.createObjectURL(new Blob([text], { type: type + ';charset=utf-8' }))
  const link = document.createElement('a')
  link.href = url
  link.download = name
  try {
    link.click()
  } finally {
    window.setTimeout(() => URL.revokeObjectURL(url), 30000)
  }
}

async function saveGraphics(download: boolean): Promise<void> {
  const panel = filesPanel
  const r = panel?.request
  if (!panel || !snap || !r?.review || !fileCurrent(snap, panel) || download !== (r.mode === 'out')) return
  const text = JSON.stringify(r.review.graphics, null, 2) + '\n'
  if (download) {
    downloadText('causeway-graphics.json', text, 'application/json')
    return
  }
  const name = panel.name.trim().replace(/\s+/g, ' ')
  if (!name || snap.profiles.some(p => p.name.toLowerCase() === name.toLowerCase())) {
    setNotice('Choose a new profile name. Existing profiles stay unchanged.', true)
    el('graphics-name')?.focus()
    return
  }
  let saved = false
  await apply('import_graphics_file', { expected: r.expected, name, text }, () => {
    if (filesPanel !== panel || panel.request !== r) return
    saved = true
    filesPanel = null
    setNotice('Saved ' + name + '. Your current settings are unchanged.')
  })
  if (saved) document.querySelector<HTMLElement>('[data-profile-details="' + CSS.escape(name) + '"]')?.focus()
}

const PROFILE_IDEAS = ['Daily', 'Performance', 'Photo']
// Keep the reviewed version and draft together. A late preview may only
// replace its own table and can never overwrite a name being edited.
let profileReview: Review | null = null
async function showProfile(name: string): Promise<void> {
  const p = snap?.profiles.find(p => p.name === name)
  if (!p || !snap) return
  if (profileReview?.request.name === name) {
    profileReview = null
    redrawPreservingFocus()
    return
  }
  filesPanel = null
  const r: Review = { request: profileRequest(snap, p) }
  profileReview = r
  redrawPreservingFocus()
  try {
    r.preview = await invoke<Preview>('profile_preview', r.request)
  } catch (e) {
    if (profileReview !== r || !stillCurrent(snap, r)) return
    r.error = String(e)
    if (/Settings changed on disk/i.test(r.error)) {
      profileReview = null
      await handleReviewError(e)
      redrawPreservingFocus()
      return
    }
  }
  const host = el('profile-diff')
  if (host && profileReview === r && snap && stillCurrent(snap, r)) {
    host.innerHTML = previewHtml(snap, p, r, esc, running() || starting, trialProfile)
  }
}

function editProfile(name: string, action?: 'rename' | 'duplicate'): void {
  const r = profileReview
  if (!r || !snap || r.request.name !== name || !stillCurrent(snap, r)) return
  const draft = action === 'duplicate' ? copyName(name, snap.profiles) : name
  const previous = r.edit?.action
  r.edit = action && { action, draft }
  redrawPreservingFocus()
  if (action) {
    const input = el<HTMLInputElement>('profile-edit')
    input?.focus()
    input?.select()
  } else if (previous) document.querySelector<HTMLElement>(`[data-profile-${previous}="${CSS.escape(name)}"]`)?.focus()
}

async function manageProfile(name: string, remove = false): Promise<void> {
  const r = profileReview
  if (!r || !snap || !stillCurrent(snap, r) || r.request.name !== name || (!r.edit && !remove)) return
  const { expected, revision } = r.request
  const next = r.edit?.draft.trim().replace(/\s+/g, ' ') ?? ''
  if (!remove && !next) {
    setNotice('Give the profile a name.', true)
    el('profile-edit')?.focus()
    return
  }
  const action = remove ? 'delete' : { [r.edit!.action]: next }
  await apply('manage_profile', { name, expected, revision, action }, () => {
    profileReview = null
    setNotice(remove ? `Deleted ${name}. Current settings unchanged.` :
      r.edit?.action === 'duplicate' ? `Saved a copy as ${next}.` : `Renamed ${name} to ${next}.`)
  })
  if (!profileReview && tab === 'profiles') {
    const target = document.querySelector<HTMLElement>(`[data-profile-details="${CSS.escape(next)}"]`)
    ;(target ?? el('profile-name'))?.focus({ preventScroll: remove })
  }
}

function profileGuard(button: HTMLButtonElement, intent: string, confirm: string): boolean {
  if (pendingSecond === intent && armed?.button === button) {
    disarmAll()
    return true
  }
  disarmAll()
  pendingSecond = intent
  armed = { button, html: button.innerHTML }
  button.classList.add('is-armed')
  button.textContent = confirm
  armTimer = window.setTimeout(disarmAll, 3500)
  return false
}

async function useProfile(name: string): Promise<void> {
  const profile = snap?.profiles.find(p => p.name === name)
  if (profile && snap && !profile.active && !running() && !starting && !busy) {
    await apply('apply_profile', profileRequest(snap, profile),
      () => setNotice(profile.frameRate ? 'Using ' + profile.name + ' · ' + profile.frameRate + ' FPS cap.' : 'Using ' + profile.name + '. Frame cap unchanged.'))
  }
}

function profileDesc(p: { count: number; missing: number; seriesS: boolean; intro: boolean; frameRate?: number | null }): string {
  const parts = [p.count ? `${plural(p.count, 'switch', 'switches')} changed` : 'Default switches']
  if (p.frameRate) parts.push(`${p.frameRate} FPS cap`)
  if (p.seriesS) parts.push('Series S')
  if (p.intro) parts.push('Show intro')
  if (p.missing) parts.push(`${p.missing} not in the script now, left out`)
  return parts.join(' · ')
}

function diffHtml(): string {
  if (!snap) return ''
  if (!diffLines) return `<div class="empty-state">Comparing with the usual script...</div>`
  const flags: [string, string][] = []
  if (snap.seriesS) flags.push(['-SeriesS', 'The game sees an Xbox Series S'])
  if (snap.intro) flags.push(['-Intro', 'Keeps the intro video'])
  if (!diffLines.length && !flags.length) {
    return `<div class="empty-state cw-same">${icons.check}<span>${trialProfile ? 'Your next start uses' : 'Your launch is'} the usual script, line for line.</span></div>`
  }
  const rows = diffLines
    .map(
      d => `
      <div class="cw-diff-row">
        <span class="cw-diff-no" title="Line ${d.line} of your launch (the run copy)">${d.line}</span>
        <div class="cw-diff-lines">
          <div class="cw-diff-del" title="${esc(d.before)}">${esc(d.before)}</div>
          <div class="cw-diff-add" title="${esc(d.after)}">${esc(d.after)}</div>
        </div>
      </div>`,
    )
    .join('')
  const args = flags
    .map(
      ([flag, why]) => `
      <div class="cw-diff-row">
        <span class="cw-diff-no" title="Passed to the script">Args</span>
        <div class="cw-diff-lines"><div class="cw-diff-add">${esc(flag)}<span class="cw-diff-why">${esc(why)}</span></div></div>
      </div>`,
    )
    .join('')
  return `<div class="cw-diff" role="table" aria-label="Lines that differ">${rows}${args}</div>`
}

function diffCountText(): string {
  if (!diffLines || !snap) return ''
  const n = diffLines.length + (snap.seriesS ? 1 : 0) + (snap.intro ? 1 : 0)
  return n ? plural(n, 'difference') : 'No difference'
}

function diffText(): string {
  const out: string[] = [`--- ${scriptName()} (usual)`, '+++ _launcher-run.ps1 (your launch)']
  for (const d of diffLines ?? []) out.push(`@@ line ${d.line} @@`, `- ${d.before}`, `+ ${d.after}`)
  if (snap?.seriesS) out.push('+ args: -SeriesS')
  if (snap?.intro) out.push('+ args: -Intro')
  return out.join('\n') + '\n'
}

/** share a setup: copy the code of this launcher's changed switches, or paste one, look, then apply */
function setupShareHtml(lock: boolean): string {
  let preview = ''
  const r = setupPreview
  if (r && !r.ok) {
    preview = `<p class="cw-note cw-warn">${esc(r.error)}</p>`
  } else if (r) {
    const lines = r.changes.map(
      c => `<li><span class="cw-setup-name">${esc(c.label)}</span> <span class="cw-ro">Was ${esc(c.from)}, now ${esc(c.to)}</span></li>`,
    )
    const extra = [
      r.same ? `${r.same} already the same` : '',
      r.missing.length ? `Not in your script, skipped: ${esc(r.missing.join(', '))}` : '',
    ].filter(Boolean)
    preview = `
      <div class="cw-setup-preview">
        ${r.changes.length ? `<ul class="cw-setup-list">${lines.join('')}</ul>` : '<p class="cw-note">Nothing to change. You already have these.</p>'}
        ${extra.length ? `<p class="cw-note">${extra.join(' · ')}</p>` : ''}
        <div class="cw-section-row">
          <button type="button" class="btn sm primary" data-action="apply-setup"${r.changes.length && !lock ? '' : ' disabled'} title="${lock ? 'Close the game first' : 'Make these changes'}">Apply ${r.changes.length ? plural(r.changes.length, 'change') : ''}</button>
          <button type="button" class="btn sm ghost" data-action="cancel-setup">Cancel</button>
        </div>
      </div>`
  }
  return `
      <div class="adv-section">
        <h3 class="adv-section-title">Share switches by text</h3>
        <div class="flat-rows">
          ${settingRow('Copy setup code', 'Your changed switches as one short code. No paths and no friend data. A friend pastes it to see what it changes.', `<button type="button" class="btn sm" data-action="copy-setup"${overrides().length ? '' : ' disabled'}>${icons.copy}<span>Copy setup code</span></button>`)}
          ${settingRow(
            'Paste setup code',
            'You see every change first. Nothing is applied until you confirm.',
            `<input type="text" class="input" id="setup-code" value="${esc(setupDraft)}" placeholder="cw1.…" autocomplete="off" spellcheck="false" aria-label="Setup code">
             <button type="button" class="btn sm" data-action="read-setup">Preview</button>`,
          )}
        </div>
        ${preview}
      </div>`
}

function renderProfiles(): string {
  if (!snap) return `<div class="empty-state">Reading ${esc(scriptName())}...</div>`
  const lock = running() || starting
  const validCap = validProfileCap(snap.frameRate)
  const saveCap = validCap && rememberCap ? Number(snap.frameRate) : null
  const list = snap.profiles
  const ideas = list.length ? [] : PROFILE_IDEAS
  const rows = list.length
    ? list
        .map(
          p => `
        <div class="setting-row cw-profile${p.active ? ' is-active' : ''}${isTrial(p, trialProfile) ? ' is-trial' : ''}">
          <div class="setting-info">
            <div class="setting-label-row">
              <span class="setting-label">${esc(p.name)}</span>
              ${isTrial(p, trialProfile) ? '<span class="cw-tag">This run</span>' : ''}
              ${p.active ? `<span class="cw-tag">${trialProfile ? 'Next start' : 'In use'}</span>` : ''}
            </div>
            <p class="setting-desc" title="${esc(p.names.map(short).join(', '))}">${esc(profileDesc(p))}</p>
          </div>
          <div class="setting-control-cell">
            <button type="button" class="btn sm${p.active ? '' : ' primary'}" data-profile-apply="${esc(p.name)}"${lock || p.active ? ' disabled' : ''} title="${lock ? 'Close the game first' : 'Make these the choices for the next start'}">Use</button>
            <button type="button" class="btn sm ghost" data-profile-details="${esc(p.name)}" aria-expanded="${profileReview?.request.name === p.name}"${profileReview?.request.name === p.name ? ' aria-controls="profile-review"' : ''}>Details</button>
          </div>
        </div>${profileReview?.request.name === p.name ? reviewHtml(snap!, p, profileReview, saveCap, validCap, esc, icons.trash, lock, trialProfile) : ''}`,
        )
        .join('')
    : `<div class="empty-state cw-empty-left">No profile yet. Set the switches the way you like, give that a name here, and get it back with one click later.</div>`
  const any = changeCount() > 0
  return `
    <div class="settings-shell">
      <div class="adv-section cw-first">
        <div class="cw-profile-heading">
          <h3 class="adv-section-title">${filesPanel ? 'Graphics files' : 'Save current settings'}</h3>
          <button type="button" class="btn sm ghost" data-action="graphics-toggle" aria-expanded="${!!filesPanel}"${filesPanel ? ' aria-controls="profile-files"' : ''}>${filesPanel ? 'Done' : 'Share graphics'}</button>
          ${changeButtons(lock)}
        </div>
        ${filesPanel ? graphicsHtml(snap, filesPanel, esc) : `<div class="cw-profile-new">
          <input type="text" class="input" id="profile-name" value="${esc(profileDraft)}" maxlength="32"
            placeholder="New profile name" autocomplete="off" spellcheck="false" aria-label="Profile name">
          <button type="button" class="btn primary" data-action="save-profile">${icons.plus}<span>Save as profile</span></button>
          ${ideas.map(i => `<button type="button" class="filter-pill" data-profile-idea="${i}" title="Use this name">${i}</button>`).join('')}
        </div>
        <label class="cw-remember-cap">
          <input type="checkbox" id="remember-profile-cap"${saveCap ? ' checked' : ''}${validCap ? '' : ' disabled'}>
          ${validCap ? 'Include the ' + esc(snap.frameRate) + ' FPS cap when saving or updating' : 'Custom frame cap · profiles leave it alone'}
        </label>`}
        <div class="flat-rows cw-saved-profiles">${rows}</div>
      </div>
      <div class="adv-section">
        <div class="cw-section-row">
          <h3 class="adv-section-title">${trialProfile ? 'Next start' : 'Your launch'} vs the usual script</h3>
          <span class="cw-ro" id="diff-count">${diffCountText()}</span>
          <button type="button" class="btn sm ghost" data-action="copy-diff"${any ? '' : ' disabled'}>${icons.copy}<span>Copy</span></button>
          <button type="button" class="btn sm ghost" data-action="back-to-daily"${any && !lock ? '' : ' disabled'}>${icons.revert}<span>Back to usual</span></button>
        </div>
        <div id="diff-host">${diffHtml()}</div>
      </div>
      ${filesPanel ? '' : setupShareHtml(lock)}
      <div class="adv-section">
        <h3 class="adv-section-title">Compare two setups</h3>
        <p class="cw-note">Save each setup as a profile. Play the same stretch for a few minutes with one, close the game, then with the other.
          In Console, pick the two runs to compare FPS, slow frames and freezes. Causeway never starts a benchmark by itself.</p>
      </div>
    </div>`
}

/* ============================================================================
 * console page: the live log, or one of the runs kept in play\logs
 * ============================================================================ */

const TRACE_RX = /^(\d{4}-\d\d-\d\dT[\d:.]+Z?)\s+(TRACE|DEBUG|INFO|WARN|ERROR)\s+(?:([\w:]+):\s)?(.*)$/

function parseLog(raw: string): LogLine {
  const m = TRACE_RX.exec(raw)
  if (!m) return { time: '', level: 'out', target: '', text: raw }
  const d = new Date(m[1])
  const pad = (n: number) => String(n).padStart(2, '0')
  const time = Number.isNaN(d.getTime())
    ? m[1].slice(11, 19)
    : `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`
  const lv = m[2]
  const level = lv === 'ERROR' ? 'error' : lv === 'WARN' ? 'warn' : lv === 'INFO' ? 'info' : 'debug'
  return { time, level, target: m[3] ?? '', text: m[4] }
}

function shownLines(): LogLine[] {
  return logSource === 'live' ? logLines : historyLines
}

function searchNeedle(): string {
  return logSearch.trim().toLowerCase()
}

function inSearch(l: LogLine, q: string): boolean {
  return !q || l.text.toLowerCase().includes(q) || l.target.toLowerCase().includes(q)
}

function inLevel(l: LogLine): boolean {
  if (logFilter === 'all') return true
  if (logFilter === 'info') return l.level === 'info' || l.level === 'debug' || l.level === 'out'
  return l.level === logFilter
}

function inFilter(l: LogLine): boolean {
  return inLevel(l) && inSearch(l, searchNeedle())
}

/** counts per level among the lines the search keeps */
function logCounts(): Record<LogFilter, number> {
  const q = searchNeedle()
  const c = { all: 0, info: 0, warn: 0, error: 0 }
  for (const l of shownLines()) {
    if (!inSearch(l, q)) continue
    c.all++
    if (l.level === 'warn') c.warn++
    else if (l.level === 'error') c.error++
    else c.info++
  }
  return c
}

function appendMarked(parent: HTMLElement, text: string, q: string): void {
  if (!q) {
    parent.append(document.createTextNode(text))
    return
  }
  const low = text.toLowerCase()
  let from = 0
  for (let hits = 0; hits < 20; hits++) {
    const at = low.indexOf(q, from)
    if (at < 0) break
    if (at > from) parent.append(document.createTextNode(text.slice(from, at)))
    const mark = document.createElement('mark')
    mark.textContent = text.slice(at, at + q.length)
    parent.append(mark)
    from = at + q.length
  }
  if (from < text.length) parent.append(document.createTextNode(text.slice(from)))
}

function logRow(line: LogLine, q: string): HTMLDivElement {
  const row = document.createElement('div')
  row.className = 'log-row'
  row.dataset.level = line.level
  const time = document.createElement('span')
  time.className = 'log-time'
  time.textContent = line.time
  const src = document.createElement('span')
  src.className = 'log-src'
  src.textContent = line.level === 'error' ? 'err' : line.level === 'debug' ? 'dbg' : line.level
  const msg = document.createElement('span')
  msg.className = 'log-msg'
  if (line.target) {
    const t = document.createElement('span')
    t.className = 'log-target'
    appendMarked(t, line.target.replace(/^larp_/, '').replace(/::/g, ' ') + '  ', q)
    msg.append(t)
  }
  appendMarked(msg, line.text, q)
  row.append(time, src, msg)
  return row
}

function consoleMeta(): string {
  const n = shownLines().length.toLocaleString()
  if (logSource !== 'live') {
    if (historyLoading) return `Reading ${logSource}...`
    return `play\\logs\\${logSource} · ${n} lines${shownLines().length >= MAX_HISTORY_LINES ? ' (the last ones)' : ''}`
  }
  return logExists ? `Live · play\\logs\\play.log · ${n} lines` : 'No play.log yet. It appears once the game starts.'
}

function selectedRun(): Run | undefined {
  return logSource === 'live' ? runs.find(r => r.latest) : runs.find(r => r.name === logSource)
}

function runOptionsHtml(): string {
  const opt = (value: string, label: string) =>
    `<option value="${esc(value)}"${value === logSource ? ' selected' : ''}>${esc(label)}</option>`
  return (
    opt('live', 'Live · follows the game') +
    runs
      .map(r => {
        const s = r.summary
        const bits = [r.latest ? `Latest run · ${runWhen(r)}` : runWhen(r)]
        if (s.started) bits.push(duration(s.seconds))
        else bits.push('No start')
        if (s.fps !== null) bits.push(fpsText(fromFps(s.fps)))
        if (s.errors) bits.push(plural(s.errors, 'error'))
        return opt(r.name, bits.join(' · '))
      })
      .join('')
  )
}

function runStripHtml(): string {
  const r = selectedRun()
  if (!r) return `<span class="cw-fact">${runsLoaded ? 'No run in play\\logs yet.' : 'Reading the logs...'}</span>`
  const s = r.summary
  const more: Fact[] = []
  if (s.fpsLow !== null) more.push({ text: `Slow stretches ${Math.round(s.fpsLow)} FPS`, tip: 'The 10th percentile of the FPS lines' })
  if (s.warns) more.push({ text: plural(s.warns, 'warning'), tone: 'warn' })
  return `<span class="cw-last-label" title="${esc(r.name)}">${esc(r.latest ? 'Latest run' : runWhen(r))}</span>${factsHtml([...runFacts(r), ...more])}`
}

function drawRunPicker(): void {
  const pick = el<HTMLSelectElement>('run-pick')
  if (pick && document.activeElement !== pick) pick.innerHTML = runOptionsHtml()
  const strip = el('run-strip')
  if (strip) strip.innerHTML = runStripHtml()
}

let supportDraft = ''
let reviewedPlan = ''

function renderSupport(): string {
  reviewedPlan = ''
  return `
    <div class="settings-shell">
      <div class="adv-section">
        <h3 class="adv-section-title">Troubleshooting</h3>
        <div class="flat-rows">
          ${settingRow('Support zip', 'Includes the report, selected run log, settings.ini and pc.txt. Review the files before sharing.', `<button type="button" class="btn sm primary" data-action="export-logs">${icons.down}<span>Export support zip</span></button>`)}
          ${settingRow('Short report', 'Preview your build, GPU, checks and last session before copying.', `<button type="button" class="btn sm" data-action="report">${icons.copy}<span>Copy support report</span></button>`)}
        </div>
        <details class="coast-diagnostics">
          <summary>Full diagnostics and logs</summary>
          ${settingRow('Full diagnostics', 'Includes the complete selected run log.', `<button type="button" class="btn sm" data-action="copy-diagnostics">${icons.copy}<span>Copy full diagnostics</span></button>`)}
          ${settingRow('Logs folder', 'Find exported zip files and previous runs.', `<button type="button" class="btn sm" data-action="open-logs">${icons.folder}<span>Open logs folder</span></button>`)}
        </details>
      </div>
      <div class="adv-section">
        <h3 class="adv-section-title">Settings code</h3>
        <div class="flat-rows">
          ${settingRow('Paste a settings code', 'A CAUSEWAY1: code replaces shared choices. JSON and LARP_NAME="value" lines change only the switches listed. Co-op names, invites and local paths stay on this PC.', `<button type="button" class="btn sm" data-action="copy-settings-code">${icons.copy}<span>Copy my settings code</span></button>`)}
        </div>
        <div class="cw-code-wrap">
          <textarea id="settings-code" class="input cw-code" rows="4" spellcheck="false" autocomplete="off" placeholder="CAUSEWAY1:... or LARP_HDR=&quot;1&quot;" aria-label="Settings code">${esc(supportDraft)}</textarea>
          <pre class="cw-code-preview" id="settings-preview" aria-live="polite" hidden></pre>
          <div class="cw-code-actions">
            <button type="button" class="btn sm primary" data-action="apply-settings-code">${icons.check}<span id="settings-code-action">Review changes</span></button>
            <button type="button" class="btn sm ghost" data-action="clear-settings-code">Clear</button>
            ${changeButtons(running())}
            <span class="cw-ro">Saves and settings.ini stay untouched.</span>
          </div>
        </div>
      </div>
      <div class="adv-section">
        <h3 class="adv-section-title">Still stuck?</h3>
        <div class="flat-rows">
          ${settingRow('Optional runtimes and add-ons', 'DLSS, Streamline, Frame Warp and SDL3 live in one list in Settings.', `<button type="button" class="btn sm" data-action="open-addons">${icons.down}<span>Open add-ons</span></button>`)}
          ${settingRow('PC checks and Safe start', 'Check drivers and Windows settings, or start once with Safe start.', `<button type="button" class="btn sm" data-tab="setup">${icons.wrench}<span>Open PC setup</span></button>`)}
        </div>
      </div>
    </div>`
}

async function copySettingsCode(): Promise<void> {
  if (!snap) return
  const { overrides, omitted } = sharedOverrides(snap.switches)
  const code = encodeSettingsCode({ overrides, seriesS: snap.seriesS, intro: snap.intro })
  if (code.length > 65536) {
    setNotice('This settings code is too long to share.', true)
    return
  }
  try {
    await navigator.clipboard.writeText(code)
    setNotice('Settings code copied.' + (omitted ? ' Left out ' + omitted + ' local or private choices.' : ''))
  } catch {
    setNotice('Could not copy the settings code. Check the clipboard permission and try again.', true)
  }
}

function resetSettingsReview(): void {
  reviewedPlan = ''
  const preview = el('settings-preview')
  const action = el('settings-code-action')
  if (preview) {
    preview.hidden = true
    preview.textContent = ''
  }
  if (action) action.textContent = 'Review changes'
}

async function handleReviewError(error: unknown): Promise<void> {
  if (/Settings changed on disk|settings\.ini changed since|frame cap changed/i.test(String(error))) {
    choices.clear()
    resetSettingsReview()
    try { await reload() } catch (readError) {
      setNotice(readError, true)
      return
    }
  }
  setNotice(error, true)
}

async function applySettingsCode(): Promise<void> {
  if (!snap || busy) return
  if (running()) {
    setNotice('Close the game first, then apply a settings code.', true)
    return
  }
  const input = el<HTMLTextAreaElement>('settings-code')
  const preview = el('settings-preview')
  const action = el('settings-code-action')
  if (!input || !preview || !action) return
  let plan
  try {
    plan = planSettingsCode(parseSettingsCode(input.value), snap.switches, snap.seriesS, snap.intro)
  } catch (error) {
    resetSettingsReview()
    setNotice(friendly(error), true)
    return
  }
  const key = JSON.stringify([snap.reviewKey, plan])
  if (key !== reviewedPlan || !plan.changes.length) {
    const summary = plan.changes.length ? plan.changes.length + (plan.changes.length === 1 ? ' change to review' : ' changes to review') : 'Your settings already match.'
    preview.textContent = [summary, ...(plan.skipped ? [plan.skipped + ' skipped (private or unavailable)'] : []), ...plan.changes].join('\n')
    preview.hidden = false
    action.textContent = plan.changes.length ? 'Apply changes' : 'Review changes'
    reviewedPlan = key
    action.scrollIntoView({ block: 'nearest' })
    setNotice()
    return
  }
  const previous = captureChoices(snap)
  busy = true
  try {
    const res = await invoke<{ snapshot: Snapshot; kept: number; skipped: number }>('apply_settings_code', {
      expected: snap.reviewKey,
      switches: plan.switches,
      seriesS: plan.seriesS,
      intro: plan.intro,
    })
    if (previous) choices.record(previous, captureChoices(res.snapshot), 'apply_settings_code', 'Settings code')
    snap = res.snapshot
    tidySnap()
    const skipped = plan.skipped + res.skipped
    setNotice('Settings code applied.' + (skipped ? ' Skipped ' + skipped + ' unavailable or private switches.' : ''))
    supportDraft = ''
  } catch (error) {
    await handleReviewError(error)
  } finally {
    busy = false
  }
  redrawPreservingFocus()
}

function openAddonsSection(): void {
  showSettings('addons')
  const section = el('cw-addons-section')
  if (section) {
    section.scrollIntoView({ block: 'start', behavior: 'smooth' })
    section.querySelector<HTMLElement>('.adv-section-title')?.focus({ preventScroll: true })
  }
}

function renderConsole(): string {
  const c = logCounts()
  const pill = (id: LogFilter, label: string) =>
    `<button type="button" class="filter-pill" data-log-filter="${id}" aria-pressed="${logFilter === id}">
      <span>${label}</span><span class="filter-pill-count" id="log-count-${id}">${c[id]}</span>
    </button>`
  return `
    <div class="console-shell">
      <div class="console-toolbar cw-console-top">
        <div class="select-wrap cw-run-pick" title="The live log, or a run kept in play\\logs">
          <select class="select-native" id="run-pick" aria-label="Which run">${runOptionsHtml()}</select>
          <span class="select-chevron">${icons.chevron}</span>
        </div>
        <div class="search-wrap cw-log-search">
          <span class="search-icon">${icons.search}</span>
          <input type="text" class="input" id="log-search" value="${esc(logSearch)}" placeholder="Search this log (Ctrl+f)"
            autocomplete="off" spellcheck="false" aria-label="Search the log">
          <button type="button" class="search-clear" data-action="clear-log-search" aria-label="Clear"${logSearch ? '' : ' hidden'}>${icons.close}</button>
        </div>
        <div class="console-actions">
          <button type="button" class="btn sm icon-only" data-action="prev-error" title="Previous error (shift+F8)" aria-label="Previous error">${icons.up}</button>
          <button type="button" class="btn sm" data-action="next-error" title="Next error, or warning when there is no error (F8)">${icons.down}<span>Errors</span></button>
        </div>
      </div>
      <div class="console-toolbar">
        <div class="pill-bar" role="group" aria-label="Log filter">
          ${pill('all', 'All')}${pill('info', 'Info')}${pill('warn', 'Warnings')}${pill('error', 'Errors')}
        </div>
        <div class="console-actions">
          <button type="button" class="filter-pill" id="toggle-autoscroll" data-action="toggle-autoscroll" aria-pressed="${autoScroll}" title="Stay at the newest line"><span>Follow</span></button>
          <button type="button" class="btn sm" data-action="copy-logs" title="Copy the lines shown">${icons.copy}<span>Copy</span></button>
          <button type="button" class="btn sm" data-action="copy-diagnostics" title="One text to paste: support report plus the whole selected run log, names and codes removed">Copy all</button>
          <button type="button" class="btn sm" data-action="open-logs" title="Open play\\logs">${icons.folder}<span>Logs</span></button>
          <button type="button" class="btn sm" data-action="export-logs" title="One zip to send: the support report, this run's log, settings.ini and pc.txt. User names and codes are removed.">Export zip</button>
        </div>
      </div>
      <div class="cw-run-strip cw-last" id="run-strip">${runStripHtml()}</div>
      <div class="console-surface">
        <div class="console-output" id="log-console" role="log" aria-label="Log" tabindex="0"></div>
        <button type="button" class="btn sm primary jump-latest" id="jump-latest" data-action="jump-latest" hidden>Jump to latest</button>
      </div>
    </div>`
}

function appendConsole(lines: LogLine[], reset = false): void {
  const output = el('log-console')
  if (!output) return
  const q = searchNeedle()
  let matching = lines.filter(inFilter)
  if (matching.length > MAX_LOG_LINES) matching = matching.slice(matching.length - MAX_LOG_LINES)
  if (reset) {
    output.replaceChildren()
    if (!matching.length) {
      const why = historyLoading
        ? 'Reading the log...'
        : shownLines().length
          ? q
            ? `Nothing matches "${logSearch.trim()}" here.`
            : 'Nothing here for this filter.'
          : logSource === 'live'
            ? logExists
              ? 'The log is empty so far.'
              : 'No play.log yet. It fills while the game runs.'
            : 'This log is empty.'
      const empty = document.createElement('div')
      empty.className = 'console-empty'
      empty.textContent = why
      output.append(empty)
      return
    }
  } else {
    if (!matching.length) return
    output.querySelector('.console-empty')?.remove()
  }
  const frag = document.createDocumentFragment()
  for (const l of matching) frag.append(logRow(l, q))
  output.append(frag)
  while (output.childElementCount > MAX_LOG_LINES) output.firstElementChild?.remove()
  if (autoScroll) {
    output.scrollTop = output.scrollHeight
    const jump = el('jump-latest')
    if (jump) jump.hidden = true
  }
}

function redrawConsole(): void {
  appendConsole(shownLines(), true)
  updateConsoleCounts()
}

function updateConsoleCounts(): void {
  const c = logCounts()
  for (const k of Object.keys(c) as LogFilter[]) {
    const n = el('log-count-' + k)
    if (n) n.textContent = String(c[k])
  }
  if (tab === 'console' && mode === 'advanced') {
    const meta = el('topbar-meta')
    if (meta) meta.textContent = pageMeta()
  }
}

async function selectRun(name: string): Promise<void> {
  logSource = name
  historyLines = []
  if (name === 'live') {
    historyLoading = false
    autoScroll = true
    el('toggle-autoscroll')?.setAttribute('aria-pressed', 'true')
    drawRunPicker()
    redrawConsole()
    return
  }
  historyLoading = true
  autoScroll = false
  el('toggle-autoscroll')?.setAttribute('aria-pressed', 'false')
  drawRunPicker()
  redrawConsole()
  try {
    const raw = await invoke<string[]>('read_run', { name })
    if (logSource !== name) return
    historyLines = raw.slice(-MAX_HISTORY_LINES).map(parseLog)
  } catch (error) {
    setNotice(error, true)
  } finally {
    if (logSource === name) historyLoading = false
  }
  if (logSource !== name) return
  redrawConsole()
  // a past run opens at its end: that is where it says how it went
  const out = el('log-console')
  if (out) out.scrollTop = out.scrollHeight
}

/** scrolls to the next (or previous) error; when the lines shown have no error, to warnings */
function jumpError(dir: 1 | -1): void {
  const out = el('log-console')
  if (!out) return
  let rows = [...out.querySelectorAll<HTMLElement>('.log-row[data-level="error"]')]
  if (!rows.length) rows = [...out.querySelectorAll<HTMLElement>('.log-row[data-level="warn"]')]
  if (!rows.length) {
    setNotice('No error or warning among the lines shown.')
    return
  }
  const top = out.scrollTop + 24
  const next =
    dir === 1
      ? (rows.find(r => r.offsetTop > top + 2) ?? rows[0])
      : ([...rows].reverse().find(r => r.offsetTop < top - 2) ?? rows[rows.length - 1])
  autoScroll = false
  el('toggle-autoscroll')?.setAttribute('aria-pressed', 'false')
  out.scrollTop = Math.max(0, next.offsetTop - 24)
  out.querySelector('.is-jumped')?.classList.remove('is-jumped')
  next.classList.add('is-jumped')
}


let logPolling = false
function panelLocked(): boolean {
  return !snap || running() || starting || busy
}

function renderMonitor(): string {
  const startingView = sw('LARP_PERF_OVERLAY')
  const control = startingView ? featureControl(startingView, featureOf(startingView), 'monitor-start', running() || starting) : ''
  const enabled = sw('LARP_FPS_MONITOR')
  const setting = enabled && featureOf(enabled).control
  const guide = sw('LARP_F9_GUIDE')
  const guideControl = guide && featureOf(guide).control
  const quick = guide && guideControl?.kind === 'bool' && boolOn(guideControl, guide.eff)
  const pad = !sw('LARP_PERF_PAD') || controlOn('LARP_PERF_PAD')
  const cycle = pad ? 'F9 or holding both sticks cycles views.' : 'F9 cycles views.'
  const latency = sw('LARP_LATENCY_REPORT')
  const timing = latency ? '<div><label for="monitor-reflex">Reflex PC latency</label>' +
    '<p>Measure simulation start to GPU completion every five seconds on supported NVIDIA cards. ' +
    'View results here and in session comparisons. Takes effect next launch.</p></div>' +
    featureControl(latency, featureOf(latency), 'monitor-reflex', running() || starting) : ''
  const message = !startingView ? 'Press F9 to cycle through the views your layer supports.' :
    enabled && setting?.kind === 'bool' && !boolOn(setting, enabled.eff)
      ? 'FPS monitor is off in Switches. The compact and full views are still available.'
      : quick ? cycle + ' Shift+F9 hides or restores. Ctrl+F9 resets the graph and lows. P95 covers up to 120 frames. Lows cover up to a minute.'
      : cycle + ' Lows cover up to a minute. Cycle through Off to reset them after loading.'
  const layout = basicPanelKeys.every(key => sw(key)) ? panelHtml(
    readLayout(key => {
      const row = sw(key)
      return row?.eff.on ? row.eff.val.replace(/"/g, '') : ''
    }), selectedValue('LARP_PERF_OVERLAY'), !!quick, controlOn('LARP_LATENCY_REPORT'),
    !enabled || controlOn('LARP_FPS_MONITOR'), panelLocked(), !!choices.next('undo'), !!sw('LARP_PANEL_PACING'), !!sw('LARP_PANEL_SENSORS'),
    !!sw('LARP_PANEL_SECONDS'),
  ) : ''
  return monitorHtml(`<div>${control ? '<label for="monitor-start">View on launch</label>' : ''}<p>${esc(message)}</p></div>${control}`, timing, layout)
}

function liveRateText(): string {
  return liveFps === null ? 'GTA VI is running' : `Running · ${fpsText(liveFps)}`
}

async function pollLog(): Promise<void> {
  if (logPolling) return
  logPolling = true
  try {
    const chunk = await invoke<LogChunk>('read_log', { offset: logOffset, stamp: logStamp })
    logExists = chunk.exists
    logOffset = chunk.exists ? chunk.offset : null
    logStamp = chunk.exists ? chunk.stamp : null
    const parsed = chunk.lines.map(parseLog)
    const reading = readMonitor(chunk.lines, parsed, chunk.reset)
    const pad = padReport(latestPad, parsed, chunk.reset || !chunk.exists)
    const motion = motionReport(latestMotion, parsed, chunk.reset || !chunk.exists)
    if (motion !== latestMotion) {
      latestMotion = motion
      const status = el('motion-output')
      if (status) status.textContent = motionDetails(motion)
    }
    if (pad !== latestPad) {
      latestPad = pad
      const hint = document.querySelector('[data-pill="LARP_DS_BT_HAPTICS"]')?.closest('.quick-item')?.querySelector('.quick-hint')
      if (hint) hint.textContent = padLabel(pad)
      const detail = el('pad-output')
      if (detail) detail.textContent = padDetails(pad)
    }
    if (chunk.reset) {
      fgIssue = null
      fgNotified = false
    }
    const fgBefore = fgIssue
    for (const p of parsed) fgIssue = fgNextIssue(fgIssue, p.text)
    if (fgBefore && !fgIssue) {
      // generation recovered (a running presented_each>=2 line): un-stick the banner and re-arm the notice
      fgNotified = false
      if (tab === 'play') redrawPreservingFocus()
    }
    if (running() && fgIssue && !fgNotified) {
      fgNotified = true
      void invoke('notify', { title: 'Causeway · Check frame generation', body: frameWarning(fgIssue) }).catch(() => undefined)
      if (tab === 'play') redrawPreservingFocus()
    }
    const { replace, expired, added } = appendLog(logLines, parsed, chunk.reset)
    if (running()) {
      // The newest local sample, falling back to the legacy meter on earlier layers.
      const next = reading && isFresh(reading, Date.now()) ? reading : null
      if (next !== liveFps || chunk.reset) {
        liveFps = next
        for (const host of document.querySelectorAll<HTMLElement>('[data-last-run]')) {
          const current = host.querySelector<HTMLElement>('#live-fps')
          if (current) {
            const value = next ? `${fpsText(next)} right now` : 'Waiting for frames'
            if (current.textContent !== value) current.textContent = value
          } else host.innerHTML = lastRunHtml()
        }
        if (quietInGame) {
          const rate = el('rail-status-text')
          if (rate && !closing && !snap?.error && rate.textContent !== liveRateText()) rate.textContent = liveRateText()
        } else updateChrome()
      }
    }
    if (tab === 'monitor') refreshMonitor(running())
    if ((chunk.reset || parsed.length) && logSource === 'live') {
      updateConsoleCounts()
      if (tab === 'console' && mode === 'advanced') {
        // A filter can hide an entire new batch. Retire any matches
        // which just left the history even if there are no new ones.
        const output = el('log-console')
        if (!replace && output) {
          for (const line of expired) if (inFilter(line)) output.firstElementChild?.remove()
        }
        const redraw = replace || !output?.childElementCount
        appendConsole(redraw ? logLines : added, redraw)
      }
    }
  } catch {
    // the next tick tries again
  } finally {
    logPolling = false
  }
}

function wireConsoleScroll(): void {
  const output = el('log-console')
  if (!output) return
  output.addEventListener('scroll', () => {
    const atBottom = output.scrollHeight - output.scrollTop - output.clientHeight < 36
    const jump = el('jump-latest')
    if (!atBottom && autoScroll) {
      autoScroll = false
      el('toggle-autoscroll')?.setAttribute('aria-pressed', 'false')
      if (jump) jump.hidden = logSource !== 'live'
    } else if (atBottom && jump) {
      jump.hidden = true
    }
  })
}

/* ============================================================================
 * settings page
 * ============================================================================ */

const UI_SCALE_CHOICES: [string, string][] = [
  ['auto', 'Auto'],
  ['0.9', '90%'],
  ['1', '100%'],
  ['1.15', '115%'],
  ['1.3', '130%'],
]
let appliedZoom = 0

function readUiScale(): string {
  try {
    const v = localStorage.getItem(UI_SCALE_KEY)
    return v && UI_SCALE_CHOICES.some(([c]) => c === v) ? v : 'auto'
  } catch {
    return 'auto'
  }
}

function writeUiScale(value: string): void {
  try {
    localStorage.setItem(UI_SCALE_KEY, value)
  } catch {
    // storage unavailable: the choice lasts for this session
  }
}

async function autoUiZoom(): Promise<number> {
  try {
    const win = getCurrentWindow()
    const [size, factor] = await Promise.all([win.innerSize(), win.scaleFactor()])
    const fit = Math.min(size.width / factor / 1040, size.height / factor / 700)
    return Math.min(1.5, Math.max(0.85, Math.round(fit * 20) / 20))
  } catch {
    return 1
  }
}

async function applyUiScale(): Promise<void> {
  const pref = readUiScale()
  const zoom = pref === 'auto' ? await autoUiZoom() : Number(pref)
  if (!Number.isFinite(zoom) || Math.abs(zoom - appliedZoom) < 0.001) return
  appliedZoom = zoom
  try {
    await getCurrentWebview().setZoom(zoom)
  } catch {
    document.documentElement.style.zoom = String(zoom)
  }
}

function settingRow(label: string, desc: string, control: string, extraClass = ''): string {
  return `
    <div class="setting-row ${extraClass}">
      <div class="setting-info">
        <div class="setting-label-row"><span class="setting-label">${label}</span></div>
        <p class="setting-desc">${desc}</p>
      </div>
      <div class="setting-control-cell">${control}</div>
    </div>`
}

const KEYS: [string, string][] = [
  ['Controller', 'D-pad moves, A picks, B back, LB / RB pages, Y plays'],
  ['Ctrl + M', 'Easy or advanced'],
  ['Ctrl + 1 to 6', 'The first six pages'],
  ['Ctrl + K', 'Search switches, pages and actions'],
  ['Ctrl + F', 'Search the log'],
  ['F8 / Shift + F8', 'Next or previous error in the log'],
  ['F5', 'Read the usual script and the logs again'],
  ['Esc', 'Clear a search, close a drawer'],
]

interface CacheInfo {
  path: string
  exists: boolean
  files: number
  bytes: number
}
// Counts are useful only on PC setup and in Storage. Keep native
// directory walks out of gameplay and shader preparation.
function cacheBusy(): boolean {
  return running() || !!prep || preparing || starting
}

function countHere(): boolean {
  return !document.hidden && !cacheBusy()
}

const counts = new FileCount(
  () => invoke<CacheInfo>('cache_info'),
  () => countHere() && !!(el('pc-cache') || el('set-cache')),
  paintCount,
)

function paintCount(): void {
  for (const id of ['pc-cache', 'set-cache']) {
    const host = el(id)
    if (host) host.textContent = cacheText()
  }
}

function invalidateCounts(): void {
  counts.invalidate()
  cacheDetails.invalidate()
  paintCount()
  paintCacheDetails()
}

function refreshCounts(): void {
  if (!countHere()) return
  void loadCache()
  void loadCacheCard()
}

function bytesText(n: number): string {
  if (n >= 1024 ** 3) return `${(n / 1024 ** 3).toFixed(1)} GB`
  if (n >= 1024 ** 2) return `${Math.round(n / 1024 ** 2)} MB`
  return `${Math.round(n / 1024)} KB`
}

function cacheText(): string {
  if (cacheBusy()) return 'Counts resume after play or preparation.'
  const cacheInfo = counts.value
  if (!cacheInfo) return counts.hint
  if (!cacheInfo.path) return 'The usual script names no cache folder.'
  if (!cacheInfo.exists) return `${cacheInfo.path} is not there yet. The first start makes it.`
  return `${cacheInfo.path} · ${cacheInfo.files.toLocaleString()} files · ${bytesText(cacheInfo.bytes)}. Read only here.`
}

function gpuText(): string {
  const gpu = runs.map(r => r.summary.gpu).find(Boolean)
  return gpu ? `${gpu} (from the latest log)` : runsLoaded ? 'Not in the logs yet. It shows after the first start.' : 'Reading the logs...'
}

interface PcCheck {
  id: string
  title: string
  tone: 'ok' | 'warn' | 'bad' | 'info'
  detail: string
  fix: string | null
  admin: boolean
  reboot: boolean
  /** a page to open instead of a fix (the driver row) */
  link?: string | null
}
interface ForeignPrompt {
  files: ForeignFile[]
  optiscaler: boolean
}
let pcChecks: PcCheck[] | undefined
let pcLoading = false
let pcFixing = ''

const TONE_WORD: Record<PcCheck['tone'], string> = { ok: 'Fine', warn: 'Worth fixing', bad: 'Fix this', info: 'Optional' }

const TONE_DOT: Record<PcCheck['tone'], string> = { ok: 'ok', warn: 'warn', bad: 'danger', info: 'hollow' }

/** the checks worth fixing: the count of the rail badge and of the status line */
/** the result of each fix since the last check again, shown with a tick on its row */
const pcFixed = new Map<string, PcFixResult>()

function pcNow(): PcCounts<PcCheck> {
  return pcCounts(pcChecks ?? [], pcFixed, c => c.id === 'nvprofile' && running())
}

/** worth fixing or fix this, less what waits for a restart of windows */
function pcTodo(): PcCheck[] {
  return pcNow().todo
}

/** what "fix recommended" runs: the recommended one-click fixes, through one administrator prompt */
function pcApplyList(): PcCheck[] {
  return pcNow().recommended
}

function pcChecksHtml(): string {
  if (pcLoading && !pcChecks) return `<p class="setting-desc cw-pc-wait">Checking this PC...</p>`
  if (!pcChecks) return `<p class="setting-desc cw-pc-wait">Not checked yet.</p>`
  const passed = pcChecks.filter(c => c.tone === 'ok' && !c.fix && !pcFixed.has(c.id))
  const listLibraries = !sw('LARP_PROXY_REPORT') || controlOn('LARP_PROXY_REPORT')
  const visible = pcChecks.filter(c => !passed.includes(c) && (c.id !== 'proxy-libraries' || listLibraries))
  const row = (c: PcCheck) => {
      // every check says where it stands; a note with nothing to do says "note"
      const chips = c.fix
        ? `${c.admin ? '<span class="cw-chip" title="Windows asks for administrator rights">Administrator</span>' : ''}${
            c.reboot ? '<span class="cw-chip" title="Needs a restart of Windows">Restart</span>' : ''
          }`
        : ''
      const done = pcFixed.get(c.id)
      const state = pcFixState(c, done)
      // a fixed informational row (Defender exclusion) is done even though the check has no way to read it back
      const shownTone = state === 'fixed' ? 'ok' : c.tone
      const badge = ` <span class="cw-fact is-${shownTone === 'bad' ? 'danger' : shownTone}">${shownTone === 'info' && !c.fix ? 'Note' : TONE_WORD[shownTone]}</span>`
      const btn = c.fix && state !== 'restart' && state !== 'fixed'
        ? `<button type="button" class="btn sm${c.tone === 'info' ? '' : ' primary'}" data-pc-fix="${esc(c.id)}"${pcFixing || (c.id === 'nvprofile' && running()) ? ' disabled' : ''}>${pcFixing === c.id ? 'Working...' : esc(c.fix)}</button>`
        : ''
      const link = !c.fix && c.link && c.tone !== 'ok' ? `<button type="button" class="btn sm${c.tone === 'warn' || c.tone === 'bad' ? ' primary' : ''}" data-action="driver-page" data-key="${esc(c.link)}" title="Opens the vendor's driver page in your browser">Update your driver</button>` : ''
      const said = done?.text ? `: ${done.text}` : '.'
      const tick =
        state === 'failed'
          ? `<span class="cw-fix-tick is-bad">${icons.close}<span>${esc(`Not fixed${said}`)}</span></span>`
          : state === 'fixed'
            ? `<span class="cw-fix-tick">${icons.check}<span>${esc(`Fixed${said}`)}</span></span>`
            : state === 'restart'
              ? `<span class="cw-fix-tick">${icons.check}<span>Fixed. Restart Windows, then check again.</span></span>`
              : ''
      return settingRow(`<span class="dot ${TONE_DOT[shownTone]}"></span>${esc(c.title)}${badge}${chips}`, esc(c.detail) + tick, btn + link, 'cw-pc-row')
  }
  const expanded = document.querySelector<HTMLDetailsElement>('#pc-passed')?.open
  const ok = passed.length
    ? `<details class="coast-expand" id="pc-passed"${expanded ? ' open' : ''}>
        <summary>${passed.length} ${passed.length === 1 ? 'check' : 'checks'} passed</summary>
        ${passed.map(row).join('')}
      </details>` : ''
  return visible.map(row).join('') + ok
}

/** the head of the pc setup page: one line and one button (fix all); check again stays small */
function pcHeadHtml(): string {
  const now = pcNow()
  const todo = now.todo.length
  const list = now.recommended
  const opt = now.optional.length
  const reboot = list.some(c => c.reboot)
  const optText = opt ? `, ${opt} optional` : ''
  const restartText = now.restart.length ? `. ${plural(now.restart.length, 'fix', 'fixes')} wait for a restart of Windows` : ''
  const line = !pcChecks
    ? `<span class="cw-badge"><span class="dot hollow"></span>${pcLoading ? 'Checking this PC...' : 'Not checked yet'}</span>`
    : todo
      ? `<span class="cw-badge is-warn"><span class="dot warn"></span>${todo} recommended${optText}${reboot ? ' (then restart Windows)' : ''}${restartText}</span>`
      : `<span class="cw-badge is-ok"><span class="dot ok"></span>All fine${optText}${restartText}</span>`
  const tip = list.length ? `One administrator prompt, then in order:\n${list.map(c => `${c.title}: ${c.fix}`).join('\n')}` : 'Nothing recommended to fix with one click'
  return `
    <div class="cw-setup-status">${line}</div>
    <div class="cw-setup-actions">
      <button type="button" class="btn sm ghost icon-only" data-action="pc-recheck" title="Check again" aria-label="Check again"${pcLoading || pcFixing ? ' disabled' : ''}>${icons.refresh}</button>
      <button type="button" class="btn sm primary" id="pc-apply-all" data-action="pc-apply-all" title="${esc(tip)}"${list.length && !pcFixing && !pcLoading ? '' : ' disabled'}>${icons.shield}<span>${
        pcFixing && pcApplyingAll ? 'Working...' : list.length ? `Fix recommended (${list.length})` : 'Fix recommended'
      }</span></button>
    </div>`
}

function drawPcChecks(): void {
  const host = el('pc-setup')
  if (host) host.innerHTML = pcChecksHtml()
  drawTourPc()
  const head = el('pc-head')
  if (head) {
    // the head is redrawn: a button waiting for its second click there is gone
    if (armed && head.contains(armed.button)) disarmAll()
    head.innerHTML = pcHeadHtml()
  }
  drawFacts()
  updateChrome()
}

let pcApplyingAll = false

/** every fix of pcApplyList in order, through one elevated script (one administrator prompt) */
async function pcApplyAll(): Promise<void> {
  const list = pcApplyList()
  if (pcFixing || !list.length) return
  pcApplyingAll = true
  pcFixing = list[0].id
  drawPcChecks()
  for (const c of list) pcFixed.delete(c.id)
  try {
    const results = await invoke<{ id: string; ok: boolean; text: string }[]>('pc_fix_all', { ids: list.map(c => c.id) })
    for (const r of results) pcFixed.set(r.id, { ok: r.ok, text: r.text })
    const bad = results.filter(r => !r.ok).length
    const reboot = list.some(c => c.reboot && pcFixed.get(c.id)?.ok)
    setNotice(
      `${results.length - bad} of ${results.length} fixed.${bad ? ` ${bad} not: see the rows.` : ''}${reboot ? ' Restart Windows to use them.' : ''}`,
      bad > 0,
    )
  } catch (error) {
    setNotice(`Not fixed: ${friendly(error)}`, true)
  } finally {
    pcFixing = ''
    pcApplyingAll = false
  }
  await loadPcChecks(true)
}

/* crash help: an exit code in, what it means and what to try out. the list of codes and their
 * meanings follows ignition's CrashHelp.cs (zro-zro-zro-zro/Ignition, MIT); the fixes are written for this pc. */
const CRASH_CODES: { codes: number[]; what: string; fix: string }[] = [
  { codes: [0x887a0005, 0x887a0006, 0x887a0007], what: 'The graphics card stopped responding (a GPU reset).', fix: 'Raise the NVIDIA shader heap above, go back to usual, or lower the frame cap.' },
  { codes: [0xc0000005], what: 'Access violation: the game or a driver read memory it may not.', fix: 'Go back to usual. If it keeps happening, roll back the exe in settings.' },
  { codes: [0xc0000409], what: 'The game stopped itself (a safety check or an abort).', fix: 'Go back to usual and send the log to the rig side.' },
  { codes: [0x80000003], what: 'An assertion in the game.', fix: 'Go back to usual. The log has the line.' },
  { codes: [0xc000001d], what: 'The processor lacks an instruction the game layer needs.', fix: 'It needs a CPU with AVX2.' },
  { codes: [0xc0000135, 0xc0000142], what: 'A DLL is missing or failed to start.', fix: 'Previous builds, or install the latest Visual C++ Redistributable (x64) and restart Windows.' },
  { codes: [0xc0000017, 0x8007000e, 0xc000012d], what: 'Out of memory.', fix: 'Keep the pagefile system managed, close browsers, or play as a Series S.' },
  { codes: [0xc00000fd, 0xc0000374], what: 'Stack overflow or heap damage inside the game.', fix: 'Go back to usual. Some experiments cause it.' },
  { codes: [0xe06d7363], what: 'An unhandled C++ error, usually in the graphics driver.', fix: 'Update the graphics driver, then let the shader cache rebuild once.' },
  { codes: [0xffffffff, 0x40010004, 0xc000013a], what: 'The game was ended from outside (Task Manager or its console closed).', fix: 'Not a crash. Close it with Close game next time, so its shaders are kept.' },
  { codes: [0x887a0001, 0x887a0004, 0x80070057], what: 'Direct3D refused a call.', fix: 'Update the graphics driver and go back to usual.' },
]

/** seconds played over the kept runs, or null while there is nothing to show */
function playSeconds(): number | null {
  if (!runsLoaded) return null
  const kept = runs.filter(r => r.summary.started)
  return kept.length ? kept.reduce((a, r) => a + r.summary.seconds, 0) : null
}

function drawPlayTime(): void {
  const host = el('home-playtime')
  const num = el('home-playtime-num')
  if (!host || !num) return
  const sec = playSeconds()
  host.hidden = sec === null
  if (sec === null) return
  num.textContent = duration(sec)
  host.title = playTimeText()
}

function playTimeText(): string {
  if (!runsLoaded) return 'Reading the logs...'
  const kept = runs.filter(r => r.summary.started)
  if (!kept.length) return 'No sessions in the kept logs yet.'
  const total = kept.reduce((a, r) => a + r.summary.seconds, 0)
  return `${duration(total)} over the ${plural(kept.length, 'session')} in the kept logs.`
}

function crashLookup(text: string): string {
  const t = text.trim()
  if (!t) return 'Type the code the game closed with, like 0xC0000005 or -1073741819.'
  let code: number | undefined
  const hex = /0x([0-9a-f]{1,8})/i.exec(t)
  if (hex) code = parseInt(hex[1], 16)
  else if (/^-?\d+$/.test(t)) code = Number(t) >>> 0
  if (code === undefined || Number.isNaN(code)) return 'That is not a code. It looks like 0x887A0005 or -1073741819.'
  const e = CRASH_CODES.find(c => c.codes.includes(code!))
  const shown = `0x${code.toString(16).toUpperCase().padStart(8, '0')}`
  return e ? `${shown}: ${e.what} try: ${e.fix}` : `${shown} is not a known crash code. The log usually says more.`
}

function renderUpdates(): string {
  if (!snap) return '<div class="empty-state">Reading the launcher and layer versions...</div>'
  if (snap.error) return `<div class="empty-state">${esc(snap.error)}<br><button type="button" class="btn sm" data-action="reload">Try again</button></div>`
  const layer = layerNewsFor(snap.build, 8)
  const known = layerRelease(layerBuildNumber(snap.build))
  const releases = layer.current ? [layer.current, ...layer.previous] : []
  return `
    <div class="settings-shell">
      <div class="adv-section">
        <div class="installed-summary">
          <div><span>Launcher</span><strong>v${esc(snap.version)}</strong></div>
          <div><span>Game layer</span><strong>${esc(snap.build || 'Unknown')}</strong></div>
          <button type="button" class="btn sm" data-action="news-reopen">${icons.chip}<span>What's new</span></button>
        </div>
        <div class="flat-rows">${updateRowHtml()}</div>
      </div>
      <div class="adv-section">
        <h3 class="adv-section-title">Maintenance</h3>
        <div class="flat-rows">
          ${settingRow('Bundled game files', 'Find the play scripts, logs and installed layer.', `<button type="button" class="btn sm" data-open="play">${icons.folder}<span>Open play folder</span></button>`)}
          ${settingRow('Repair game files', 'Restore missing or older launcher files. Keep saves, settings and cache.', `<button type="button" class="btn sm" data-action="payload-repair"${running() || payloadRepairing ? ' disabled' : ''}>${icons.refresh}<span>${payloadRepairing ? 'Repairing...' : 'Repair'}</span></button>`)}
          ${known ? '' : settingRow('Layer notes', 'This build is newer than the launcher\'s changelog; the raw release notes are in docs/port-notes.md.', '')}
        </div>
      </div>
      <div class="adv-section">
        <h3 class="adv-section-title">Release notes</h3>
        <div class="cw-layer-news">
          ${launcherNotes(snap.version)}
          ${releases.length ? releases.map(r => layerReleaseHtml(r, known?.version === r.version)).join('') : '<p class="cw-ro">No local notes for this game layer. See docs/port-notes.md.</p>'}
        </div>
      </div>
    </div>`
}
function renderSetup(): string {
  if (!snap) return ''
  return `
    <div class="settings-shell">
      <div class="cw-setup-head" id="pc-head">${pcHeadHtml()}</div>
      <div class="flat-rows" id="pc-setup">${pcChecksHtml()}</div>
      ${gpuAppsHtml()}
      ${autosetSectionHtml()}
      <div class="adv-section">
        <h3 class="adv-section-title">Supported hardware</h3>
        <div class="flat-rows">
          ${settingRow('Live checks first', 'The checks above read this PC and are authoritative. The lines below are general guidance for cards like yours.', '')}
          ${settingRow('Game layer', `<span>${esc(snap.build)}</span>`, `<button type="button" class="btn sm" data-action="news-reopen">${icons.chip}<span>What's new</span></button>`)}
          ${settingRow('Windows', 'Windows 10 and 11, 64-bit. Linux and macOS are not supported; Wine/CrossOver may work but is not tested here.', '')}
          ${settingRow('Graphics cards', 'NVIDIA RTX 20/30: DLSS, Reflex and Ray Reconstruction. RTX 40/50 add DLSS frame generation (2x/4x). AMD RX 6000/7000/9000 and Intel Arc: FSR and the layer’s own frame generation; some driver paths are less tested.', '')}
          ${settingRow('Memory', '16 GB system RAM and 8 GB VRAM recommended. Ray Reconstruction and 4K benefit from 12 GB or more VRAM.', '')}
          ${settingRow('Game build', 'Your own Xbox Series build 1.0.2.1. No game files come with Causeway.', '')}
          ${settingRow('Optional runtimes', 'Streamline + DLSS, Reflex 2 Frame Warp and SDL3 install from one list with verified hashes; no SDK hunting.', `<button type="button" class="btn sm" data-action="open-addons">${icons.down}<span>Open add-ons</span></button>`)}
        </div>
      </div>
      <div class="adv-section">
        <h3 class="adv-section-title">Crash help</h3>
        <div class="flat-rows">
          ${settingRow(
            'What does this code mean',
            `<span id="crash-answer">${esc(crashLookup(''))}</span>`,
            `<input type="text" class="cw-crash-input" id="crash-code" placeholder="0xC0000005" spellcheck="false" autocomplete="off" aria-label="Crash code" />`,
          )}
          ${settingRow(
            'Safe start',
            'Plays once as a Series S, without frame generation and with fast ray tracing. Your choices stay as they are.',
            `<button type="button" class="btn sm" data-action="safe-start"${running() || starting ? ' disabled' : ''}>${icons.shield}<span>Safe start</span></button>`,
          )}
          ${settingRow(
            'Ask for help',
            'A short report to paste where you ask, or the report plus the whole selected run log in one text.',
            `<button type="button" class="btn sm" data-action="report">${icons.copy}<span>Copy support report</span></button> <button type="button" class="btn sm" data-action="copy-diagnostics" title="Support report plus the whole selected run log, redacted">Copy full diagnostics</button>`,
          )}
        </div>
      </div>
      <div class="adv-section">
        <h3 class="adv-section-title">This PC</h3>
        <div class="flat-rows">
          ${settingRow('Graphics card', `<span id="pc-gpu">${esc(gpuText())}</span>`, '')}
          ${settingRow('Play time', `<span>${esc(playTimeText())}</span>`, '')}
          ${settingRow(
            'Shader cache',
            `<span id="pc-cache">${esc(cacheText())}</span>`,
            `<button type="button" class="btn sm ghost" data-action="measure-cache" title="Count the files again">${icons.refresh}<span>Measure</span></button>
             <button type="button" class="btn sm" data-open="cache">${icons.folder}<span>Open</span></button>
             <button type="button" class="btn sm cw-del" data-action="clear-cache" title="Deletes the cached shaders. The next play or prepare makes them again, which takes a while."${running() || prep ? ' disabled' : ''}>Clear</button>`,
          )}
        </div>
      </div>
    </div>`
}

/** a driver download page (pcsetup.rs PAGES), in the browser */
async function openPage(key: string): Promise<void> {
  try {
    await invoke('open_page', { key })
    setNotice('Opened the driver page in your browser.')
  } catch (error) {
    setNotice(`Could not open the page: ${friendly(error)}`, true)
  }
}

async function loadPcChecks(force = false): Promise<void> {
  if (pcLoading || (pcChecks && !force)) return
  pcLoading = true
  drawPcChecks()
  try {
    pcChecks = await invoke<PcCheck[]>('pc_checks')
  } catch (error) {
    pcChecks = [{ id: 'err', title: 'This PC', tone: 'info', detail: `Could not check: ${friendly(error)}. Try check again.`, fix: null, admin: false, reboot: false }]
  } finally {
    pcLoading = false
  }
  drawPcChecks()
  refreshRailGpuBadge()
}

async function pcFix(id: string): Promise<void> {
  if (pcFixing) return
  pcFixing = id
  drawPcChecks()
  try {
    setNotice(await invoke<string>('pc_fix', { id }))
    pcFixed.set(id, { ok: true, text: '' })
  } catch (error) {
    pcFixed.set(id, { ok: false, text: '' })
    setNotice(`Not fixed: ${error}`, true)
  } finally {
    pcFixing = ''
  }
  await loadPcChecks(true)
}

interface SavesInfo {
  path: string
  count: number
  bytes: number
  newest?: string | null
  list?: string[]
  slots?: SaveSlot[][]
  current?: SaveSlot[]
  autoCount?: number
  autoBytes?: number
  pruneableCount?: number
  pruneableBytes?: number
  /** 0 = keep all automatic backups */
  keepAuto?: number
}

interface SaveSlot {
  slot: string
  mission: string
  percent: number
  autosave: boolean
}

/** mission pictures (fetched once, then cached by the backend), keyed by mission name */
const thumbs = new Map<string, string | null>()

function thumbHtml(slots: SaveSlot[] | undefined): string {
  const m = slots?.find(sl => thumbs.get(sl.mission))?.mission
  const url = m ? thumbs.get(m) : null
  return url ? `<img class="cw-save-thumb" src="${url}" alt="" />` : ''
}

function stayOfflineNow(): boolean {
  try {
    return stayOffline(localStorage.getItem(STAY_OFFLINE_KEY))
  } catch {
    return false
  }
}

async function loadThumbs(): Promise<void> {
  if (stayOfflineNow()) return
  const all = [...(savesInfo?.current ?? []), ...(savesInfo?.slots ?? []).flat()]
  const todo = [...new Set(all.map(sl => sl.mission))].filter(m => !thumbs.has(m))
  if (!todo.length) return
  for (const m of todo) {
    try {
      thumbs.set(m, (await invoke<string | null>('save_thumb', { mission: m })) ?? null)
    } catch {
      thumbs.set(m, null)
    }
  }
  const list = el('save-list')
  if (list) list.innerHTML = saveListHtml()
}

/** "car service, 28% · autosave: car service, 28%" */
function slotsText(slots: SaveSlot[] | undefined): string {
  if (!slots?.length) return 'No story save read'
  return slots.map(sl => `${sl.autosave ? 'Autosave: ' : ''}${sl.mission}, ${sl.percent}%`).join(' · ')
}
let savesInfo: SavesInfo | undefined

function backupWhen(name: string): string {
  const m = /^(auto|manual|before-restore|before-import|before-friend-save)-(\d{4})(\d{2})(\d{2})-(\d{2})(\d{2})/.exec(name)
  if (!m) return name
  const why: Record<string, string> = { auto: ' (before a start)', 'before-restore': ' (before a put back)', 'before-import': ' (before an import)', 'before-friend-save': " (before a friend's save)" }
  return `${m[3]}-${m[4]} ${m[5]}:${m[6]}${why[m[1]] ?? ''}`
}

function savesText(): string {
  if (!savesInfo) return 'The play\\data folder is copied to backups before every start. Reading...'
  if (!savesInfo.count) return 'The play\\data folder is copied to backups before every start. No copy yet.'
  const base = `Copied before every start. ${plural(savesInfo.count, 'copy', 'copies')}, ${bytesText(savesInfo.bytes)}. Newest ${backupWhen(savesInfo.newest ?? '')}. Nothing is ever put back by itself.`
  const keep = savesInfo.keepAuto ?? 0
  if (keep === 0) return `${base} Automatic copies are all kept; manual and before-* copies are never removed automatically.`
  const extra = (savesInfo.pruneableCount ?? 0) > 0
    ? ` ${savesInfo.pruneableCount} older automatic ${plural(savesInfo.pruneableCount ?? 0, 'copy', 'copies')} (${bytesText(savesInfo.pruneableBytes ?? 0)}) can be cleaned.`
    : ''
  return `${base} ${savesInfo.autoCount ?? 0} automatic ${plural(savesInfo.autoCount ?? 0, 'copy', 'copies')} (${bytesText(savesInfo.autoBytes ?? 0)}) are kept to the newest ${keep}; manual and before-* copies are never removed automatically.${extra}`
}

/** how many automatic backups are kept: 5, 10, 20, 50 or keep all (0); a custom saved count stays listed */
function backupKeepSelectHtml(): string {
  const now = savesInfo?.keepAuto ?? 10
  const presets = [5, 10, 20, 50]
  const values = now === 0 || presets.includes(now) ? presets : [...presets, now].sort((a, b) => a - b)
  const options = values.map(v => `<option value="${v}"${v === now ? ' selected' : ''}>Keep newest ${v}</option>`).join('')
  return `<select class="select-native" data-action="set-backup-keep" aria-label="Automatic backups kept" title="How many automatic backups (before each start) are kept. Manual and before-* copies are never removed automatically.">${options}<option value="0"${now === 0 ? ' selected' : ''}>Keep all</option></select>`
}

function pruneBackupsButtonHtml(): string {
  const n = savesInfo?.pruneableCount ?? 0
  const bytes = savesInfo?.pruneableBytes ?? 0
  const off = running() || n === 0
  return `<button type="button" class="btn sm cw-del" data-action="prune-backups"${off ? ' disabled' : ''} title="Deletes only the oldest automatic backups beyond the keep count. Manual and before-* copies stay.">${icons.trash}<span>Clean old automatic (${n}, ${bytesText(bytes)})</span></button>`
}

async function setBackupKeep(keep: number): Promise<void> {
  try {
    await invoke<number>('set_backup_keep', { keep })
    setNotice(keep === 0 ? 'All automatic backups are kept now; nothing is removed automatically.' : `Automatic backups are kept to the newest ${keep}.`)
  } catch (error) {
    setNotice(`Could not change how many backups are kept: ${friendly(error)}`, true)
  }
  await loadSaves()
}

async function loadSaves(): Promise<void> {
  // the list is redrawn below; an armed second click on a replaced button must never carry over
  disarmAll()
  try {
    savesInfo = await invoke<SavesInfo>('saves_info')
  } catch {
    savesInfo = undefined
  }
  const host = el('pc-saves')
  if (host) host.textContent = savesText()
  const list = el('save-list')
  if (list) list.innerHTML = saveListHtml()
  const pruneHost = el('save-prune-host')
  if (pruneHost) pruneHost.innerHTML = pruneBackupsButtonHtml()
  const keepHost = el('save-keep-host')
  if (keepHost && !keepHost.contains(document.activeElement)) keepHost.innerHTML = backupKeepSelectHtml()
  void loadThumbs()
}

/** the newest backups, each with "put back": two clicks, refused while the game runs.
 * putting one back first moves the saves there now into the backups (before-restore-*). */
function saveListHtml(): string {
  const list = savesInfo?.list ?? []
  const now = settingRow('Your saves now', esc(slotsText(savesInfo?.current)), thumbHtml(savesInfo?.current))
  if (!list.length) return now
  return now + list
    .map(
      (n, i) =>
        settingRow(
          `${esc(backupWhen(n))}${i === 0 ? ' <span class="cw-fact is-ok">Newest</span>' : ''}`,
          `${esc(slotsText(savesInfo?.slots?.[i]))} <code class="cw-ro">${esc(n)}</code>`,
          `${thumbHtml(savesInfo?.slots?.[i])}<button type="button" class="btn sm" data-restore="${esc(n)}"${running() ? ' disabled' : ''} title="Your saves now are kept as a backup first">${icons.revert}<span>Put back</span></button><button type="button" class="btn sm cw-del icon-only" data-delete-backup="${esc(n)}"${running() ? ' disabled' : ''} aria-label="Delete backup ${esc(n)}" title="${/^auto-/.test(n) ? 'Delete this automatic backup copy' : 'Automatic cleanup never removes this; delete removes only this copy'}">${icons.trash}</button>`,
        ),
    )
    .join('')
}

/* ---- save import from another install (saveimport.rs): pick a folder, see its slots, take one ---- */

interface ImportSlot {
  selection: string
  source: string
  slot: string
  mission: string
  percent: number
  autosave: boolean
  when: string
  local?: { when: string; mission: string; percent: number; older: boolean; count: number } | null
}
let importDir = ''
let importSlots: ImportSlot[] | null = null
let importBusy = false

function replacementNote(sl: ImportSlot): string {
  const local = sl.local
  if (!local) return 'No matching story save on this PC.'
  const copies = local.count > 1 ? `Backs up and replaces ${local.count} copies. Newest here` : 'Backs up and replaces'
  const warning = local.older ? '<strong class="cw-warn">Older than your local save.</strong> ' : ''
  return `${warning}${copies} ${esc(local.mission)}, ${local.percent}% · ${esc(local.when)}`
}

function saveImportHtml(): string {
  const lock = running() ? ' disabled title="Close the game first"' : ''
  const head = settingRow(
    'Import from another install',
    importDir
      ? `<code class="cw-ro">${esc(importDir)}</code> ${importBusy ? 'Working...' : importSlots && !importSlots.length ? 'No story saves found there.' : ''}`
      : 'Pick another install’s play, data or saves folder. Compare your progress first. Causeway backs up your saves before importing one slot.',
    `<button type="button" class="btn sm" data-action="import-pick"${importBusy ? ' disabled' : ''}>${icons.folder}<span>Pick a folder</span></button>`,
  )
  const rows = (importSlots ?? []).map(sl =>
    settingRow(
      `${sl.autosave ? 'Autosave: ' : ''}${esc(sl.mission)}, ${sl.percent}%`,
      `${esc(sl.slot)} · ${esc(sl.when)}<br>${replacementNote(sl)}` +
        (sl.source && importSlots?.some(other => other !== sl && other.slot === sl.slot)
          ? `<br><code class="cw-ro">${esc(sl.source)}</code>` : ''),
      `<button type="button" class="btn sm" data-import="${esc(sl.selection)}"${lock}${importBusy ? ' disabled' : ''}>${icons.copy}<span>${sl.local?.older ? 'Import older save' : 'Import'}</span></button>`,
    ),
  )
  return head + rows.join('')
}

function drawSaveImport(): void {
  const host = el('save-import')
  if (host) host.innerHTML = saveImportHtml()
}

async function importPick(): Promise<void> {
  const dir = await pickFolder({ directory: true, multiple: false, title: 'Pick the other install or its saves' })
  if (typeof dir !== 'string') return
  importDir = dir
  importSlots = null
  importBusy = true
  drawSaveImport()
  try {
    importSlots = await invoke<ImportSlot[]>('save_import_scan', { dir })
  } catch (error) {
    importSlots = []
    setNotice(`Could not read that folder: ${friendly(error)}`, true)
  } finally {
    importBusy = false
  }
  drawSaveImport()
}

async function importSlot(selection: string): Promise<void> {
  if (importBusy || !importDir) return
  importBusy = true
  drawSaveImport()
  try {
    const r = await invoke<{ backup: string; mission: string; percent: number; replaced: boolean }>('save_import', { dir: importDir, selection })
    setNotice(`Imported ${r.mission}, ${r.percent}%. Your saves from before are in the backup ${r.backup}.`)
    importSlots = await invoke<ImportSlot[]>('save_import_scan', { dir: importDir }).catch(() => null)
    if (!importSlots) importDir = ''
  } catch (error) {
    importSlots = null
    importDir = ''
    setNotice(`Not imported: ${friendly(error)}`, true)
  } finally {
    importBusy = false
  }
  drawSaveImport()
  await loadSaves()
}

function loadCache(force = false): Promise<void> {
  return counts.read(force)
}

/* ---- the shader cache card in settings: old caches, the last prepare, the driver's cache ---- */

interface CacheCard {
  old: { name: string; bytes: number }[]
  prep: PrepStats | null
  driver: { files: number; bytes: number } | null
}
const cacheDetails = new FileCount(
  () => invoke<CacheCard>('cache_card'),
  () => countHere() && !!el('cache-card'),
  paintCacheDetails,
)

function loadCacheCard(force = false): Promise<void> {
  return cacheDetails.read(force)
}

function paintCacheDetails(): void {
  const host = el('cache-card')
  if (!host) return
  const focused = document.activeElement
  // Don't replace an armed delete button between confirmation clicks.
  if (host.querySelector('.is-armed')) return
  const button = focused instanceof HTMLButtonElement && host.contains(focused) ? focused : null
  host.innerHTML = cacheCardRowsHtml()
  if (button) {
    const next = Array.from(host.querySelectorAll('button')).find(b =>
      b.dataset.action === button.dataset.action && b.dataset.open === button.dataset.open)
    const focus = next && !next.disabled ? next : host.querySelector<HTMLButtonElement>('[data-action="measure-cache"]')
    focus?.focus({ preventScroll: true })
  }
}

function cacheCardRowsHtml(): string {
  const busy = cacheBusy()
  const cacheCard = cacheDetails.value
  const state = busy ? 'Counts resume after play or preparation.' : cacheDetails.hint
  const lock = busy ? ' disabled title="Close the game first"' : ''
  const old = cacheCard?.old ?? []
  const oldText = !cacheCard
    ? state
    : old.length
      ? `${old.map(o => `${o.name}: ${bytesText(o.bytes)}`).join(', ')}. Caches of other builds: the installed build never reads them.`
      : 'None. Only the installed build has a cache.'
  const drv = cacheCard?.driver
  const drvText = !cacheCard
    ? state
    : drv
      ? `${bytesText(drv.bytes)} in ${drv.files.toLocaleString('en')} files. Your graphics driver keeps its own copy of compiled shaders; clearing it can fix freezes after a driver update. It builds again by itself.`
      : 'No driver shader cache on this PC.'
  return [
    settingRow(
      'Size',
      `<span id="set-cache">${esc(cacheText())}</span>`,
      `<button type="button" class="btn sm ghost" data-action="measure-cache" title="Count the files again">${icons.refresh}<span>Measure</span></button>
       <button type="button" class="btn sm" data-open="cache">${icons.folder}<span>Open</span></button>
       <button type="button" class="btn sm cw-del" data-action="clear-cache" title="Deletes the cached shaders. The next play or prepare makes them again, which takes a while."${busy ? ' disabled' : ''}>Clear</button>`,
    ),
    settingRow('Old caches', esc(oldText), old.length ? `<button type="button" class="btn sm cw-del" data-action="clear-old-caches"${lock}>Delete old</button>` : ''),
    settingRow('Last prepare', esc(prepStatsText(cacheCard?.prep)), ''),
    settingRow('Driver cache', esc(drvText), drv ? `<button type="button" class="btn sm cw-del" data-action="clear-driver-cache"${lock}>Clear driver cache</button>` : ''),
  ].join('')
}

function cacheCardHtml(): string {
  return `
      <div class="adv-section">
        <h3 class="adv-section-title">Shader cache</h3>
        <div class="flat-rows" id="cache-card">${cacheCardRowsHtml()}</div>
      </div>`
}

/* ============================================================================
 * background picture: the user's own, kept in local storage. nothing ships with causeway.
 * it is drawn into a canvas, so the page needs no data: image source
 * ============================================================================ */

let bgData = readBg()
let bgScrim = readBgScrim()

function readBg(): string {
  try {
    return localStorage.getItem(BG_KEY) ?? ''
  } catch {
    return ''
  }
}

function readBgScrim(): number {
  try {
    const n = Number(localStorage.getItem(BG_SCRIM_KEY))
    return n >= 40 && n <= 95 ? n : 78
  } catch {
    return 78
  }
}

function applyBgScrim(): void {
  const frame = el('app-frame')
  if (!frame) return
  frame.style.setProperty('--cw-scrim-top', `${Math.max(bgScrim - 24, 20)}%`)
  frame.style.setProperty('--cw-scrim', `${bgScrim}%`)
  frame.style.setProperty('--cw-scrim-end', `${Math.min(bgScrim + 10, 97)}%`)
}

function dataUrlBlob(url: string): Blob {
  const bin = atob(url.slice(url.indexOf(',') + 1))
  const bytes = new Uint8Array(bin.length)
  for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i)
  return new Blob([bytes], { type: 'image/jpeg' })
}

async function drawBg(): Promise<void> {
  const frame = el('app-frame')
  const cv = el<HTMLCanvasElement>('cw-bg')
  if (!frame || !cv) return
  applyBgScrim()
  if (bgData) {
    try {
      const bmp = await createImageBitmap(dataUrlBlob(bgData))
      cv.width = bmp.width
      cv.height = bmp.height
      cv.getContext('2d')?.drawImage(bmp, 0, 0)
      bmp.close()
      frame.classList.add('has-bg')
      return
    } catch {
      // a broken stored picture: show none
    }
  }
  frame.classList.remove('has-bg')
  cv.width = 0
  cv.height = 0
}

async function pickBg(file: File): Promise<void> {
  let bmp: ImageBitmap
  try {
    if (!file.type.startsWith('image/')) throw new Error('not a picture')
    bmp = await createImageBitmap(file)
  } catch {
    setNotice('Could not read that file as a picture.', true)
    return
  }
  const scale = Math.min(1, 1920 / bmp.width)
  const c = document.createElement('canvas')
  c.width = Math.max(1, Math.round(bmp.width * scale))
  c.height = Math.max(1, Math.round(bmp.height * scale))
  c.getContext('2d')?.drawImage(bmp, 0, 0, c.width, c.height)
  bmp.close()
  const url = c.toDataURL('image/jpeg', 0.82)
  try {
    localStorage.setItem(BG_KEY, url)
  } catch {
    setNotice('That picture is too big to keep. Try a smaller one.', true)
    return
  }
  bgData = url
  await drawBg()
  if (tab === 'settings') redrawPreservingFocus()
  setNotice('Background picture set. It stays on this PC.')
}

function removeBg(): void {
  try {
    localStorage.removeItem(BG_KEY)
  } catch {
    // nothing kept
  }
  bgData = ''
  void drawBg()
  if (tab === 'settings') redrawPreservingFocus()
}

/* ============================================================================
 * prepare shaders: `larp-200-fix.exe precompile` with the game's switches, before every play
 * (auto: --if-needed answers in seconds when nothing changed). the window shows only after 4 s or
 * on the first real progress line. the flow and the words follow the rig's notes on DILIH 1.4.1.
 * ============================================================================ */

interface PrepDone {
  code: number | null
  cancelled: boolean
  summary: string
  log: string
}

let prep: { kind: 'play' | 'button'; progress: PrepProgress | null; shown: boolean; eta: EtaSmoother; cancelled: boolean; compact: boolean } | null = null
/** the status line after a prepare: ready, cancelled or the failure code */
let prepNote = ''
let prepOrigin = ''
function currentPrep(): string {
  return snap ? prepContext(snap, readPrepMode(store(PREP_MODE_KEY)), driverNow()) : ''
}
let prepTicker = 0

async function runPrepare(kind: 'play' | 'button', start: string | null, trial?: Review['request']): Promise<'ok' | 'cancelled' | 'failed' | 'skipped'> {
  if (!snap || prep) return 'skipped'
  const flags = kind === 'button' ? { ifNeeded: false, usedOnly: false, translateOnly: false } : prepFlags(readPrepMode(store(PREP_MODE_KEY)), snap.build, store(PREP_READY_KEY))
  if (!flags) return 'skipped'
  const origin = !start && !trial ? currentPrep() : ''
  const build = snap.build
  prepOrigin = origin
  prep = { kind, progress: null, shown: kind === 'button', eta: new EtaSmoother(), cancelled: false, compact: true }
  invalidateCounts()
  drawPrep()
  const show = window.setTimeout(() => {
    if (prep && !prep.shown) {
      prep.shown = true
      drawPrep()
    }
  }, 4000)
  prepTicker = window.setInterval(drawPrep, 1000)
  try {
    const done = await invoke<PrepDone>('precompile_run', { ifNeeded: flags.ifNeeded, usedOnly: flags.usedOnly, translateOnly: flags.translateOnly, start, ...(trial ? { trial } : {}) })
    if (done.cancelled || prep?.cancelled) {
      prepNote = kind === 'play' ? 'Shaders: cancelled. The game makes what is missing while you play.' : 'Shaders: cancelled. The next play goes on where this stopped.'
      return 'cancelled'
    }
    if (done.code === 0) {
      // a whole run for this build: the next auto prepare is not --used-only. translate-only makes no
      // pipelines and leaves the pipeline stamp alone, so it does not count as a whole prepare.
      if (!flags.translateOnly && origin && origin === currentPrep()) {
        storeSet(PREP_READY_KEY, build)
        storeSet(PREP_DRIVER_KEY, driverNow() || null)
      }
      prepNote = done.summary ? prepSummary(done.summary) : 'Shaders are ready.'
      return 'ok'
    }
    prepNote = `Prepare shaders stopped with code ${done.code ?? 'none'}. The game makes what is missing itself. Log: ${done.log}`
    return 'failed'
  } catch (error) {
    prepNote = `Prepare shaders did not run: ${friendly(error)}`
    return 'failed'
  } finally {
    window.clearTimeout(show)
    window.clearInterval(prepTicker)
    prep = null
    invalidateCounts()
    refreshCounts()
    drawPrep()
    updateChrome()
  }
}

function onPrepLine(line: string): void {
  if (!prep) return
  const p = prepProgress(line)
  if (!p) return
  prep.progress = p
  prep.eta.push(p.secs, Date.now())
  if (p.phase !== 'list' && !prep.shown) prep.shown = true
  drawPrep()
}

/** auto prepare runs only when needed: again after a game build or graphics driver change (needsRebuild) */
const PREP_ONCE = 'This is mostly a one-time wait. It comes back after a game or driver update.'

function drawPrep(): void {
  const host = el('prep-sheet')
  if (!host) return
  if (!prep || !prep.shown) {
    if (!host.hidden) {
      const had = host.contains(document.activeElement)
      host.hidden = true
      host.innerHTML = ''
      if (had) document.querySelector<HTMLElement>('.cw-hero-play')?.focus({ preventScroll: true })
    }
    return
  }
  const p = prep.progress
  // shader translation finished, pipelines about to start: do not show a full bar next to a whole-run ETA
  const shadersDone = p?.phase === 'shaders' && p.total > 0 && p.done >= p.total
  const pct = p && p.total && !shadersDone ? Math.min(100, (p.done / p.total) * 100) : null
  const phase = prep.cancelled ? 'Stopping...' : p ? (shadersDone ? 'Shaders translated - making pipelines next' : (PHASE_TEXT[p.phase] ?? 'Working')) : 'Starting'
  const count = p ? (shadersDone ? `${p.done.toLocaleString('en')} of ${p.total.toLocaleString('en')} shaders done` : countText(p)) : ''
  const eta = prep.eta.text(Date.now(), !shadersDone && (!p || p.done < p.total))
  const summary = [count, eta].filter(Boolean).join(' \u00b7 ')
  const bucket = pct === null ? 'Working' : `${Math.round(pct)}%`
  const bar = `<div class="cw-prep-bar${pct === null ? ' is-unknown' : ''}" role="progressbar" aria-labelledby="prep-title"${pct === null ? '' : ` aria-valuemin="0" aria-valuemax="100" aria-valuenow="${Math.round(pct)}"`}><span style="width:${pct ?? 100}%"></span></div>`
  // the dock redraws every second: keep the focus on the same button, never steal it on first show
  const had = host.contains(document.activeElement) ? (document.activeElement as HTMLElement).dataset.action : undefined
  if (prep.compact) {
    host.innerHTML = `
      <div class="cw-prep-box is-compact">
        <div class="cw-prep-head">
          <h2 class="cw-prep-title" id="prep-title">Preparing shaders</h2>
          <span class="cw-prep-pct">${esc(bucket)}</span>
        </div>
        <p class="cw-prep-phase">${esc(phase)}</p>
        ${bar}
        <div class="cw-prep-compact-foot">
          <span class="cw-prep-count">${esc(summary)}</span>
          <span class="cw-prep-actions">
            <button type="button" class="btn sm ghost" data-action="prep-expand" title="Show details and notes">Details</button>
            <button type="button" class="btn sm" data-action="prep-cancel"${prep.cancelled ? ' disabled' : ''}>${prep.kind === 'play' ? 'Cancel and play' : 'Cancel'}</button>
          </span>
        </div>
      </div>`
  } else {
    const note =
      prep.kind === 'play'
        ? 'Cancel starts the game now. It then stutters while the game makes what is missing.'
        : 'Cancel stops here. The next play goes on where this stopped.'
    host.innerHTML = `
      <div class="cw-prep-box">
        <div class="cw-prep-head">
          <h2 class="cw-prep-title" id="prep-title">Preparing shaders</h2>
          <span class="cw-prep-pct">${esc(bucket)}</span>
        </div>
        <p class="cw-prep-phase">${esc(phase)}</p>
        ${bar}
        <p class="cw-prep-count">${esc(summary)}</p>
        <p class="cw-prep-note">${esc(note)}</p>
        <p class="cw-prep-note">${esc(PREP_ONCE)}</p>
        <div class="cw-prep-foot">
          <button type="button" class="btn sm ghost" data-action="prep-cancel"${prep.cancelled ? ' disabled' : ''}>${prep.kind === 'play' ? 'Cancel and play' : 'Cancel'}</button>
          <button type="button" class="btn primary" data-action="prep-minimize">Minimize</button>
        </div>
      </div>`
  }
  host.hidden = false
  if (had) {
    // Details expands into Minimize and back: keep focus on the matching button
    const target = had === 'prep-expand' ? 'prep-minimize' : had === 'prep-minimize' ? 'prep-expand' : had
    host.querySelector<HTMLButtonElement>(`[data-action="${target}"]`)?.focus({ preventScroll: true })
  }
}

function prepSectionHtml(): string {
  const mode = readPrepMode(store(PREP_MODE_KEY))
  const ready = store(PREP_READY_KEY)
  const state = prep ? 'Preparing now...' : prepStatus(prepNote, prepOrigin, currentPrep(), ready)
  return `
      <div class="adv-section">
        <h3 class="adv-section-title">Shaders</h3>
        <div class="flat-rows">
          ${settingRow(
            'Prepare shaders before play',
            'Auto makes only what is stale and answers in seconds when nothing changed. Fast translates shaders only and makes no pipelines, so the game makes them the first time it needs them. Balanced makes the used and compute pipelines. Full makes all listed pipelines. Off skips preparing. The game is closed while it runs.',
            segmented('prep', mode, [['auto', 'Auto'], ['fast', 'Fast'], ['balanced', 'Balanced'], ['full', 'Full'], ['off', 'Off']]),
          )}
          ${settingRow(
            'Prepare shaders now',
            `<span id="prep-state">${esc(state)}</span>`,
            `<button type="button" class="btn sm" data-action="prep-now"${running() || prep ? ' disabled' : ''}>${icons.refresh}<span>Prepare shaders now</span></button>`,
          )}
        </div>
      </div>`
}

/* ============================================================================
 * the sheet: the support report preview and the causeway:// join prompt
 * ============================================================================ */

let sheetAnswer: ((choice: string) => void) | null = null
let sheetReturn: HTMLElement | null = null

function openSheet(title: string, body: string, foot: string): void {
  const host = el('cw-sheet')
  if (!host) return
  closeSheet()
  sheetReturn = document.activeElement as HTMLElement | null
  host.innerHTML = `
    <div class="cw-news-head">
      <h2 class="cw-news-title" id="sheet-title">${esc(title)}</h2>
      <button type="button" class="btn sm icon-only ghost" data-action="sheet-close" aria-label="Close">${icons.close}</button>
    </div>
    ${body}
    <div class="cw-news-foot">${foot}</div>`
  host.hidden = false
  host.querySelector<HTMLButtonElement>('.cw-news-foot .btn.primary, .cw-news-foot .btn')?.focus()
}

function closeSheet(choice = 'close'): void {
  const host = el('cw-sheet')
  if (host && !host.hidden) {
    host.hidden = true
    host.innerHTML = ''
    sheetReturn?.focus?.({ preventScroll: true })
  }
  const answer = sheetAnswer
  sheetAnswer = null
  answer?.(choice)
}

function askSheet(title: string, text: string, okLabel: string): Promise<boolean> {
  openSheet(
    title,
    `<p class="cw-news-sub">${esc(text)}</p>`,
    `<button type="button" class="btn sm" data-action="sheet-close">Not now</button><button type="button" class="btn sm primary" data-action="sheet-ok">${esc(okLabel)}</button>`,
  )
  return new Promise(resolve => (sheetAnswer = choice => resolve(choice === 'ok')))
}

/** The pre-launch prompt for files beside the game that are not Causeway's. */
function foreignSheet(prompt: ForeignPrompt): Promise<'move' | 'keep' | 'cancel'> {
  const body =
    `<p class="cw-news-sub">These files are not part of Causeway and are loaded into the game:</p>` +
    `<p class="cw-news-sub cw-foreign-list">${esc(foreignSummary(prompt.files))}</p>` +
    `<p class="cw-news-sub">${esc(foreignWarning(prompt.optiscaler))}</p>` +
    `<p class="cw-news-sub">Move them aside to play\\mods-off (recommended; you can move them back). Keep them to play with them: Causeway will not ask again for these exact files.</p>`
  openSheet(
    'Files that are not part of Causeway',
    body,
    `<button type="button" class="btn sm" data-action="sheet-close">Cancel</button><button type="button" class="btn sm" data-action="foreign-keep">Keep them and play</button><button type="button" class="btn sm primary" data-action="foreign-move">Move aside and play</button>`,
  )
  return new Promise(resolve => (sheetAnswer = choice => resolve(choice === 'foreign-move' ? 'move' : choice === 'foreign-keep' ? 'keep' : 'cancel')))
}

let ramMb: number | null = null


/** the secrets the report and the export zip leave out (names, friend codes, invite codes) */
function reportSecrets(): string[] {
  const coopName = sw('LARP_COOP_NAME')
  return [
    ...friendSecrets(),
    ...(coopInvite ? [coopInvite] : []),
    ...(coopFriendCode ? [coopFriendCode] : []),
    ...(sw('LARP_COOP') ? [unq(sw('LARP_COOP')!.eff.val)].filter(v => v && v.toLowerCase() !== 'host') : []),
    // the saved name counts whether the switch is on now or not: a report can carry
    // lines from a session run under an earlier name or setting (the scrubbers also
    // mask LARP_COOP_NAME= assignments by shape, for names since changed)
    ...(coopName ? [unq(coopName.eff.val)] : []),
  ]
}

/** this PC from autoset_detect, cached (also feeds the ini audit's VRAM gate); null when unread */
async function gatherDetected(): Promise<Detected | null> {
  if (iniAuditDetected) {
    if (ramMb === null) ramMb = iniAuditDetected.ramMb
    return iniAuditDetected
  }
  try {
    const d = await invoke<Detected>('autoset_detect')
    iniAuditDetected = d
    if (ramMb === null) ramMb = d.ramMb
    refreshRailGpuBadge()
    return d
  } catch {
    return null
  }
}

/** the support report's input, shared by the sheet and the export zip so they never drift */
async function gatherReportInput(log: string[]): Promise<ReportInput> {
  if (!runsLoaded) await loadRuns()
  if (ramMb === null) {
    await gatherDetected()
    if (ramMb === null) ramMb = 0
  }
  const r = runs[0]
  return {
    version: snap?.version ?? '',
    build: snap?.build ?? '',
    gpu: runs.map(x => x.summary.gpu).find(Boolean) ?? '',
    ramMb,
    lastRun: r ? { label: runWhen(r), cleanEnd: r.summary.cleanEnd, cause: r.summary.cause, firstError: r.summary.firstError } : null,
    checks: pcChecks?.map(c => ({ title: c.title, tone: c.tone, detail: c.detail })) ?? null,
    log,
    now: localStamp(),
    secrets: [...reportSecrets(), ...(coopDraft.trim() ? [coopDraft.trim()] : []), ...(coopStatus ? [coopStatusShown(coopStatus)] : [])],
  }
}

/** the support report, shown first; copy puts it on the clipboard */
async function openReport(): Promise<void> {
  let log: string[] = []
  try {
    log = (await invoke<string[]>('read_run', { name: 'play.log' })).slice(-20)
  } catch {
    log = []
  }
  const text = supportReport(await gatherReportInput(log))
  openSheet(
    'Support report',
    `<p class="cw-news-sub">This is all it holds. Your user name, nickname, friend codes and invite codes are taken out. Nothing is sent: you paste it yourself.</p>
     <pre class="cw-report" id="report-text" tabindex="0">${esc(text)}</pre>`,
    `<button type="button" class="btn sm" data-action="sheet-close">Close</button><button type="button" class="btn sm primary" data-action="report-copy">${icons.copy}<span>Copy</span></button>`,
  )
}

/** one redacted zip in play\logs: the support report, the chosen run's log, settings.ini and
 * pc.txt (the Rust side owns the file writes and scrubs again). No preview sheet in v1: the
 * button's title and the notice name exactly what is inside. */
async function exportLogsZip(): Promise<void> {
  if (!runsLoaded) await loadRuns()
  const run = selectedRun() ?? runs[0]
  const runName = run?.name ?? 'play.log'
  let logLines: string[]
  try {
    logLines = await invoke<string[]>('read_run', { name: runName })
  } catch (e) {
    setNotice(e, true)
    return
  }
  let reportLog: string[] = []
  try {
    reportLog = (await invoke<string[]>('read_run', { name: 'play.log' })).slice(-20)
  } catch {
    reportLog = []
  }
  const input = await gatherReportInput(reportLog)
  const detected = await gatherDetected()
  const s = snap?.iniShadows
  const pcText = exportPcText({
    now: input.now,
    version: input.version,
    build: input.build,
    gpu: input.gpu,
    detected,
    checks: input.checks,
    lastRun: run
      ? {
          label: runWhen(run),
          cleanEnd: run.summary.cleanEnd,
          cause: run.summary.cause,
          firstError: run.summary.firstError,
          warns: run.summary.warns,
          errors: run.summary.errors,
          freezes: run.summary.freezes,
          fps: run.summary.fps,
        }
      : null,
    iniAudit: { unknown: s?.unknownKeys?.length ?? 0, risky: s?.riskyUntested?.length ?? 0, untested: s?.untestedCount ?? 0 },
    secrets: input.secrets ?? [],
  })
  try {
    const file = await invoke<string>('export_logs', {
      runName,
      supportText: supportReport(input),
      pcText,
      logText: logLines.join('\n'),
      secrets: input.secrets ?? [],
    })
    setNotice(`Export zip made in play\\logs: ${file} — send that one file`)
  } catch (e) {
    setNotice(e, true)
  }
}

/** one text for troubleshooting: the redacted support report plus the whole selected run log */
async function copyFullDiagnostics(): Promise<void> {
  if (!runsLoaded) await loadRuns()
  const run = selectedRun() ?? runs[0]
  const runName = run?.name ?? 'play.log'
  let logLines: string[]
  try {
    logLines = await invoke<string[]>('read_run', { name: runName })
  } catch (e) {
    setNotice(e, true)
    return
  }
  let reportLog: string[] = []
  try {
    reportLog = (await invoke<string[]>('read_run', { name: 'play.log' })).slice(-20)
  } catch {
    reportLog = []
  }
  const input = await gatherReportInput(reportLog)
  const fullLog = redact(logLines.join('\n'), input.secrets ?? [], input.profile ?? '')
  const text = `${supportReport(input)}\n\n===== FULL LOG: ${runName} (${logLines.length} lines) =====\n${fullLog}\n`
  try {
    await navigator.clipboard.writeText(text)
    setNotice(`Copied full diagnostics: support report + full ${runName} (${logLines.length} lines). Paste it where you ask for help.`)
  } catch {
    setNotice('Could not copy the full diagnostics. Use Export zip instead.', true)
  }
}

/* ---- causeway:// links: add a friend, or join a friend's co-op ---- */

async function handleLink(url: string): Promise<void> {
  if (tourIndex >= 0) closeTour(false)
  const link = parseLink(url)
  if (!link) {
    setNotice('That Causeway link is not one Causeway knows.', true)
    return
  }
  if (link.kind === 'add') {
    selectTab('friends')
    // the page reads its state first; the code goes in after
    window.setTimeout(() => fillFriendCode(link.code), 300)
    return
  }
  if (!sw('LARP_COOP')) {
    setNotice('Co-op is not in the usual launcher yet, so a join link can not be used.', true)
    return
  }
  if (running()) {
    setNotice('Close the game first, then open the link again.', true)
    return
  }
  selectTab('play')
  const ok = await askSheet('Join a friend', `Set co-op to join with the invite from this link? Nothing starts until you press play.`, 'Set join')
  if (!ok) return
  if (await setCoopCode(link.invite)) setNotice('Set to join your friend. Press play.')
  else setNotice('Could not set co-op from the link.', true)
}

/* ============================================================================
 * the menu next to the big play button
 * ============================================================================ */

function playMenuHtml(): string {
  const lock = running() || !snap || !!snap.error || starting || closing
  const item = (action: string, icon: string, label: string, off: boolean) =>
    `<button type="button" class="cw-menu-item" role="menuitem" tabindex="-1" data-action="${action}"${off ? ' disabled' : ''}>${icon}<span>${label}</span></button>`
  return [
    item('menu-series', icons.chip, snap?.seriesS ? 'Play as Series X' : 'Play as Series S', lock),
    item('menu-intro', icons.play, snap?.intro ? 'Play without the intro' : 'Play with the intro', lock),
    item('menu-safe', icons.shield, 'Safe start (this time only)', lock || !!prep),
    item('menu-solo', icons.play, 'Play once without VISE or native mods', lock || !!prep),
    '<div class="cw-menu-sep" role="separator"></div>',
    f10EditorEnabled() ? item('open-f10', icons.settings, 'Edit in-game settings', lock || !!prep) : '',
    item('menu-backup', icons.copy, 'Back up saves now', lock),
    item('menu-log', icons.console, 'Open the log', false),
    // only while the game runs, apart and in red; the first click arms, the second closes
    ...(running() || closing
      ? [
          '<div class="cw-menu-sep" role="separator"></div>',
          item('menu-close', icons.close, closing ? 'Closing...' : closeArmed ? 'Sure? Click again' : 'Close game', closing).replace(
            'class="cw-menu-item"',
            `class="cw-menu-item is-danger${closeArmed ? ' is-armed' : ''}"`,
          ),
        ]
      : []),
  ].join('')
}

function menuItems(): HTMLButtonElement[] {
  return [...document.querySelectorAll<HTMLButtonElement>('#play-menu .cw-menu-item:not(:disabled)')]
}

function setPlayMenu(open: boolean, focusBack = false): void {
  const menu = el('play-menu')
  const btn = el<HTMLButtonElement>('play-more')
  if (!menu || !btn) return
  menuOpen = open
  btn.setAttribute('aria-expanded', String(open))
  menu.hidden = !open
  if (!open) {
    if (focusBack) btn.focus()
    return
  }
  menuSig = playMenuHtml()
  menu.innerHTML = menuSig
  const r = btn.getBoundingClientRect()
  menu.style.top = `${Math.round(r.bottom + 6)}px`
  menu.style.right = `${Math.max(8, Math.round(document.documentElement.clientWidth - r.right))}px`
  menuItems()[0]?.focus()
}

/** keeps an open menu true to the game's state (it locks when the game starts) */
function syncPlayMenu(): void {
  if (!menuOpen) return
  if (tab !== 'play') {
    setPlayMenu(false)
    return
  }
  const menu = el('play-menu')
  const html = playMenuHtml()
  if (!menu || html === menuSig) return
  const at = document.activeElement instanceof HTMLElement && menu.contains(document.activeElement) ? document.activeElement.dataset.action : ''
  menuSig = html
  menu.innerHTML = html
  if (at) (menu.querySelector<HTMLButtonElement>(`[data-action="${at}"]:not(:disabled)`) ?? menuItems()[0])?.focus()
}

let settingsSection: SettingsSection = 'appearance'
let mfgBusy: '' | 'download' | 'pick' | 'remove' = ''

function mfgSectionHtml(): string {
  if (!snap) return ''
  const info = snap.mfgUnlocker
  const installed = mfgInstalled(info)
  const warning = mfgWarning(installed)
  const lock = running() || !!prep || preparing || starting || busy || mfgBusy !== '' || layerBusyNow()
  const buttons = installed.length
    ? `<button type="button" class="btn sm cw-del" data-action="mfg-remove"${lock ? ' disabled' : ''}>${mfgBusy === 'remove' ? 'Removing...' : 'Remove'}</button>
       <button type="button" class="btn sm" data-action="mfg-pick"${lock ? ' disabled' : ''}>${mfgBusy === 'pick' ? 'Installing...' : 'Locate DLL or ZIP...'}</button>`
    : `<button type="button" class="btn sm primary" data-action="mfg-download"${lock ? ' disabled' : ''}>${mfgBusy === 'download' ? 'Downloading...' : esc(mfgLabel(info))}</button>
       <button type="button" class="btn sm" data-action="mfg-pick"${lock ? ' disabled' : ''}>${mfgBusy === 'pick' ? 'Installing...' : 'Locate DLL or ZIP...'}</button>`
  return `
    <div class="adv-section" id="cw-mfg-section">
      <h3 class="adv-section-title">MFG Unlocker DLL</h3>
      <div class="flat-rows">
        ${settingRow(
          'External MFG Unlocker',
          `Layer v64+ includes built-in MFG, so you do not need an external DLL unless overriding. Optional third-party DLL for multi-frame generation on supported RTX cards (not bundled). The F10 MFG Unlocker setting still controls whether the layer allows it.${warning ? ` <strong class="cw-warn">${esc(warning)}</strong>` : ''}<br><code class="cw-ro">${esc(mfgStatus(installed))}</code>`,
          buttons,
        )}
      </div>
    </div>`
}

async function mfgAction(kind: 'download' | 'pick' | 'remove'): Promise<void> {
  if (!snap || mfgBusy || running() || starting || busy || prep || preparing || layerBusyNow()) return
  let args: Record<string, unknown> = {}
  if (kind === 'pick') {
    let picked: string | string[] | null
    try {
      picked = await pickFile({
        multiple: false,
        directory: false,
        title: 'Select MFG Unlocker DLL or ZIP',
        filters: [
          { name: 'MFG Unlocker DLL or ZIP', extensions: ['dll', 'zip'] },
          { name: 'DLL files', extensions: ['dll'] },
          { name: 'ZIP archives', extensions: ['zip'] },
        ],
      })
    } catch (error) {
      setNotice(`Could not open the file picker: ${friendly(error)}`, true)
      return
    }
    if (typeof picked !== 'string') return
    args = { path: picked }
  }
  mfgBusy = kind
  redrawPreservingFocus()
  try {
    const call = kind === 'download' ? 'mfg_download' : kind === 'pick' ? 'mfg_install' : 'mfg_remove'
    const res = await invoke<{ snapshot: Snapshot; message: string }>(call, args)
    snap = res.snapshot
    tidySnap()
    setNotice(res.message)
  } catch (error) {
    setNotice(`MFG Unlocker: ${friendly(error)}`, true)
  } finally {
    mfgBusy = ''
  }
  redrawPreservingFocus()
}

function showSettings(section: SettingsSection): void {
  if (!Object.hasOwn(settingsSections, section)) return
  settingsSection = section
  if (tab !== 'settings') selectTab('settings')
  else {
    renderPane()
    const canvas = el('canvas')
    if (canvas) canvas.scrollTop = 0
  }
  el('section-' + section)?.focus({ preventScroll: true })
}

function renderSettings(): string {
  if (!snap) return ''
  const current = snap
  const active = detectActivePreset(theme)
  const custom = hasCustomTokenOverrides(theme)
  const preset = getPreset(active)
  const resolved = resolveEffectiveTokens(theme)
  const chips = PALETTE_PRESETS.map(p => {
    const pressed = p.id === active && !custom
    return `<button type="button" class="theme-chip" data-preset="${p.id}" aria-pressed="${pressed}" title="${esc(p.tagline)}">
      <span class="theme-chip-dots" aria-hidden="true">
        <span style="background:${p.tokens.bg}"></span>
        <span style="background:${p.tokens.surface}"></span>
        <span style="background:${p.tokens.accent}"></span>
      </span>
      <span>${esc(p.name)}</span>
    </button>`
  }).join('')
  const scale = readUiScale()
  const scaleCtl = `<div class="segmented" role="radiogroup" aria-label="Interface size">${UI_SCALE_CHOICES.map(
    ([v, l]) => `<button type="button" class="seg-btn" data-ui-scale="${v}" aria-pressed="${v === scale}">${l}</button>`,
  ).join('')}</div>`

  // dated rows, newest first (the order the backend gives): the latest three, the rest behind
  // "older builds". the date is read from the file's own first line, the only place the snapshot has one
  const rbRow = (r: Snapshot['rollbacks'][number]) => {
    const when = /\b\d\d-\d\d(?: \d\d:\d\d)?/.exec(r.tip)?.[0] ?? r.when ?? ''
    return `
          <div class="cw-rb-row" title="${esc(r.tip)}">
            <span class="cw-rb-name">${esc(r.name.toLowerCase())}</span>
            <span class="cw-rb-date">${esc(when || 'No date')}</span>
            <button type="button" class="btn sm" data-rollback="${esc(r.path)}" title="${esc(r.tip)}"${running() ? ' disabled' : ''}>${icons.revert}<span>Roll back</span></button>
          </div>`
  }
  const older = snap.rollbacks.slice(3)
  const rollbacks = snap.rollbacks.length
    ? snap.rollbacks.slice(0, 3).map(rbRow).join('') +
      (older.length
        ? `<button type="button" class="cw-more cw-rb-more" data-action="older-rollbacks" aria-expanded="${rbOlderOpen}">
            <span class="cw-more-chevron">${icons.chevron}</span>
            <span class="cw-more-label">Older builds</span>
            <span class="cw-more-count">${older.length}</span>
          </button>${rbOlderOpen ? older.map(rbRow).join('') : ''}`
        : '')
    : `<span class="cw-ro">No rollback-to-*.cmd in the play folder</span>`

  const p = snap.paths
  const pathRow = (label: string, path: string, which?: string) =>
    settingRow(
      label,
      `<code>${esc(path)}</code>`,
      which ? `<button type="button" class="btn sm" data-open="${which}">${icons.folder}<span>Open</span></button>` : '',
    )

  const pages: Record<SettingsSection, () => string> = {
    appearance: () => `
      <div class="adv-section">
        <h3 class="adv-section-title">Appearance</h3>
        <div class="flat-rows">
          ${settingRow(
            'Mode',
            'Easy: the basics. Advanced: every switch and the console. Ctrl + M.',
            `<div class="segmented" role="radiogroup" aria-label="Mode">
              <button type="button" class="seg-btn" data-mode="easy" aria-pressed="${mode === 'easy'}">Easy</button>
              <button type="button" class="seg-btn" data-mode="advanced" aria-pressed="${mode === 'advanced'}">Advanced</button>
            </div>`,
          )}
          ${settingRow('Play screen', 'Lagoon adds a painted skyline. Classic keeps the original view. Compact leaves more room for settings.', lookPicker(look, coastArt), 'cw-row-wrap')}
          ${settingRow('Theme', 'Choose a palette or customize individual colors.', `<div class="theme-presets-inline">${chips}</div>`, 'cw-row-wrap')}
          ${settingRow(
            'Palette studio',
            'Fine tune each colour of the theme.',
            `<button type="button" class="palette-trigger" id="palette-trigger" data-action="open-palette" aria-haspopup="dialog" aria-expanded="${paletteOpen}" aria-controls="palette-drawer">
              <span class="swatch-trio" id="palette-trigger-swatches" aria-hidden="true">
                ${[resolved.bg, resolved.surface, resolved.accent].map(c => `<span class="swatch-dot" style="background:${c}"></span>`).join('')}
              </span>
              <span id="palette-trigger-name">${esc(custom ? `${preset.name} (custom)` : preset.name)}</span>
            </button>`,
          )}
          ${settingRow('Interface size', 'Auto grows the launcher with its window. Bigger makes the text bigger.', scaleCtl)}
          ${settingRow('Couch mode', 'For a TV and a controller: bigger text, buttons and focus ring.', toggle('data-pref="couch"', store(COUCH_KEY) === '1', false))}
          ${settingRow('Reduce motion', 'No sliding, fading or moving stripes.', toggle('data-pref="motion"', store(MOTION_KEY) === '1', false))}
          ${settingRow(
            'Welcome to Causeway 2',
            'Replay the highlights or revisit the guided setup.',
            `<button type="button" class="btn sm" data-action="tour-again"${running() ? ' disabled' : ''}>${icons.play}<span>Replay</span></button>
             <button type="button" class="btn sm" data-action="tour-setup"${running() ? ' disabled' : ''}>Setup</button>`,
          )}
          ${settingRow(
            'Desktop shortcut',
            'Adds Causeway Quick Play to your desktop: starts the game without opening the launcher.',
            `<div class="cw-shortcut-actions">
              <div class="cw-shortcut-buttons">
                <button type="button" class="btn sm" id="shortcut-create" data-action="shortcut-create"${shortcutBusy ? ' disabled' : ''}>${icons.plus}<span>Create shortcut</span></button>
                <button type="button" class="btn sm ghost" id="shortcut-remove" data-action="shortcut-remove"${shortcutBusy ? ' disabled' : ''}>${icons.trash}<span>Remove shortcut</span></button>
              </div>
              <span id="shortcut-status" class="cw-shortcut-status${shortcutStatusError ? ' is-error' : ''}" role="status"${shortcutStatus ? '' : ' hidden'}>${esc(shortcutStatus)}</span>
            </div>`,
            'cw-shortcut-row',
          )}
          ${settingRow(
            'Background picture',
            bgData ? 'Your own picture sits behind the pages. Kept on this PC only.' : 'Pick your own picture to sit behind the pages. Kept on this PC only.',
            `<input type="file" id="bg-file" accept="image/*" hidden>
             <button type="button" class="btn sm" data-action="pick-bg">${icons.image}<span>Pick a picture</span></button>
             <button type="button" class="btn sm ghost" data-action="remove-bg"${bgData ? '' : ' disabled'}>Remove</button>`,
          )}
          ${settingRow(
            'Picture dimming',
            bgData ? 'How dark the layer over the picture is.' : 'Pick a picture first.',
            `<input type="range" class="cw-bg-range" id="bg-scrim" min="40" max="95" step="1" value="${bgScrim}" aria-label="Picture dimming"${bgData ? '' : ' disabled'}>
             <span class="cw-ro" id="bg-scrim-out">${bgScrim}%</span>`,
          )}
        </div>
      </div>`,
    addons: () => `
      ${addonsSectionHtml()}
      ${mfgSectionHtml()}`,
    storage: () => `
      <div class="adv-section">
        <h3 class="adv-section-title">Saves</h3>
        <div class="flat-rows">
          ${settingRow(
            'Save backups',
            `<span id="pc-saves">${esc(savesText())}</span>`,
            `<button type="button" class="btn sm" data-action="backup-saves"${running() ? ' disabled title="Close the game first"' : ''}>${icons.copy}<span>Back up now</span></button>
             <button type="button" class="btn sm" data-action="copy-backup-to" title="Copies the newest backup into a folder you pick">${icons.copy}<span>Copy a backup to...</span></button>
             <button type="button" class="btn sm" data-open="backups">${icons.folder}<span>Open</span></button>
             <span id="save-keep-host">${backupKeepSelectHtml()}</span>
             <span id="save-prune-host">${pruneBackupsButtonHtml()}</span>`,
          )}
          <div id="save-list">${saveListHtml()}</div>
          <div id="save-import">${saveImportHtml()}</div>
        </div>
      </div>
      ${cacheCardHtml()}
      ${prepSectionHtml()}
      <div class="adv-section">
        <h3 class="adv-section-title">Folders</h3>
        <div class="flat-rows">
          ${pathRow('Play folder', p.play, 'play')}
          ${pathRow('Log', p.log, 'logs')}
          ${pathRow('Usual script', p.src)}
          ${pathRow('Run copy', `${p.run}, written at each start`)}
          ${pathRow('Choices', p.state)}
        </div>
      </div>`,
    controls: () => `
      <div class="adv-section">
        ${gameKeys()}
        <h3 class="adv-section-title">Launcher keys</h3>
        <div class="cw-keys">
          ${KEYS.map(([k, what]) => `<div class="cw-key"><kbd>${k}</kbd><span>${what}</span></div>`).join('')}
        </div>
      </div>
      <div class="adv-section">
        ${dualSenseDeckHtml()}
      </div>
      <div class="adv-section">
        <h3 class="adv-section-title">Controller check</h3>
        <div class="flat-rows">
          ${settingRow('Pressed now', '<span id="pad-check">Press any button on the controller.</span>', testButton())}
          ${sw('LARP_DS_BT_HAPTICS') ? settingRow('DualSense · Game log', `<span id="pad-output">${esc(padDetails(latestPad))}</span>`, '') : ''}
          ${sw('LARP_GYRO_AIM') ? settingRow('Gyro aim · Game log', `<span id="motion-output">${esc(motionDetails(latestMotion))}</span>`, '') : ''}
        </div>
      </div>`,
    activity: () => `
      <div class="adv-section">
        <h3 class="adv-section-title">Notifications and sounds</h3>
        <div class="flat-rows">
          ${settingRow('Notify me about friends', 'A Windows notification when a friend sends a request, comes online or hosts co-op, while Causeway is in the back.', toggle('data-pref="notify"', notifyOn(), false))}
          ${settingRow('Sounds', 'A short chime on an achievement and when a friend comes online.', toggle('data-pref="sounds"', soundsOn(), false))}
          ${settingRow('Tray while playing', 'Causeway waits in the tray while the game runs, and comes back when it ends.', toggle('data-pref="tray"', trayOn(), false))}
          ${settingRow('Quiet while playing', 'Pause controller checks and the status pulse in the background. Live FPS, notifications and the monitor keep working.', toggle('data-pref="quietGame"', store(QUIET_GAME_KEY) !== '0', false))}
        </div>
      </div>
      <div class="adv-section">
        <h3 class="adv-section-title">Discord</h3>
        <div class="flat-rows">
          ${discordRowHtml()}
        </div>
      </div>`,
    about: () => `
      <div class="adv-section">
        <h3 class="adv-section-title">About</h3>
        <div class="flat-rows">
          ${settingRow(
            `Causeway <span class="cw-ro">v${esc(current.version)}</span>`,
            'Based on Vodka launcher (GPL-3.0). A modified version of the Vodka launcher by Skuza and contributors, GPL-3.0-or-later: its shell, themes and palette studio are theirs. Ideas from OceanDrive, thanos LARP, ignition, vicestation, kira and the LARP bat launchers. See LICENSE and CREDITS.md in the source folder. Network calls: the update check on GitHub, add-on downloads you start, achievement pictures and save thumbnails (cached once), and the friends server only if you turn friends on. Discord status is shown only if you turn it on in Settings, through your own Discord app. Stay offline stops all of these except add-on downloads you start.',
            '',
          )}
          ${settingRow('Updates', 'Check versions, choose update preferences or reinstall a previous release.', `<button type="button" class="btn sm" data-tab="updates">Open updates</button>`)}
          ${settingRow('Support report', 'Launcher, build, graphics card, the last session, the PC checks and the end of the log. You see it before you copy it.', `<button type="button" class="btn sm" data-action="report">${icons.copy}<span>Copy support report</span></button>`)}
        </div>
      </div>
      <div class="adv-section cw-first">
        <h3 class="adv-section-title">Previous builds</h3>
        <div class="flat-rows">
          <div class="setting-row cw-rollback">
            <div class="setting-info">
              <div class="setting-label-row"><span class="setting-label">Installed: <b class="cw-accent">${esc(current.build)}</b></span></div>
              <p class="setting-desc">${running() ? 'Close the game first.' : 'Roll back puts an older build in place of the installed one. Saves stay. Click twice.'}</p>
            </div>
            <div class="cw-rollbacks">${rollbacks}</div>
          </div>
        </div>
      </div>`,
  }
  return `
    <div class="settings-shell">
      <nav class="coast-sections" aria-label="Settings sections">
        ${Object.entries(settingsSections).map(([id, label]) =>
          `<button type="button" class="btn sm ghost" id="section-${id}" data-action="settings-section" data-section="${id}" aria-pressed="${id === settingsSection}">${esc(label)}</button>`).join('')}
      </nav>
      ${pages[settingsSection]()}
    </div>`
}

// Each local launcher profile sees the V2 highlights once. A player with
// setup already done skips the four setup steps. Deep links and shortcuts
// take priority without consuming the welcome on a future normal launch.
function maybeStartTour(): void {
  if (tourDone || tourIndex >= 0 || !snap || needsInstall() || running() || starting || preparing || infoName || paletteOpen || menuOpen) return
  if (startRun || startLink || commandOpen || sheetAnswer || document.querySelector('.cw-layer-dialog')) return
  openTour(null)
}

function openTour(from: HTMLElement | null, mode: 'auto' | 'replay' | 'setup' = 'auto'): void {
  if (running() || starting || preparing || tourIndex >= 0) return
  if (infoName) setInfoOpen('')
  if (paletteOpen) setPaletteOpen(false)
  if (menuOpen) setPlayMenu(false)
  if (news) closeNews(false)
  stopBinding()
  tourSteps = tourFor(mode === 'replay' || (mode === 'auto' && loadFlag(ONBOARD_KEY, false)))
  tourReturn = from
  tourIndex = mode === 'setup' ? HIGHLIGHTS.length : 0
  tourDir = 0
  deferLayerPrompts(true)
  for (const e of document.querySelectorAll<HTMLElement>('#app-frame > .shell, #app-frame > .actionbar')) e.inert = true
  const drawer = el('tour-drawer')
  const bay = el('tour-bay')
  if (bay) bay.innerHTML = shoreline()
  if (drawer) drawer.hidden = false
  tourClock.start()
  if (mode === 'setup') tourClock.manual()
  drawTour()
}

function closeTour(remember = true): void {
  if (tourIndex < 0) return
  tourClock.stop()
  tourIndex = -1
  if (remember) {
    tourDone = true
    saveFlag(ONBOARD_KEY, true)
    saveFlag(WELCOME_KEY, true)
  }
  const drawer = el('tour-drawer')
  if (drawer) drawer.hidden = true
  for (const id of ['tour-body', 'tour-foot', 'tour-bay']) el(id)?.replaceChildren()
  for (const e of document.querySelectorAll<HTMLElement>('#app-frame > .shell, #app-frame > .actionbar')) e.inert = false
  const back = tourReturn?.isConnected ? tourReturn : document.querySelector<HTMLElement>('.cw-hero-play, #launch')
  tourReturn = null
  back?.focus({ preventScroll: true })
  deferLayerPrompts(false)
}

function tourGo(i: number, automatic = false): void {
  if (tourIndex < 0) return
  if (!automatic) tourClock.manual()
  const next = tourStep(0, i, tourSteps.length)
  if (next === tourIndex) return
  tourDir = next > tourIndex ? 1 : -1
  tourIndex = next
  drawTour()
}

function tourNext(): void {
  if (tourIndex >= tourSteps.length - 1) closeTour()
  else tourGo(tourIndex + 1)
}

function tourBack(): void {
  if (tourIndex <= 0) closeTour()
  else tourGo(tourIndex - 1)
}

/** Only an explicit click on the setup card can start the game. */
function tourPlay(): void {
  if (tourSteps[tourIndex]?.id !== 'ready') return
  closeTour()
  if (!running() && !starting && !preparing) void launch()
}

function tourAction(id: TourAction): void {
  if (id === 'check-pc') {
    // the answer shows in the card itself
    void loadPcChecks(true)
  } else if (id === 'open-setup') {
    closeTour()
    selectTab('setup', true)
  } else {
    closeTour()
    selectTab('settings', true)
  }
}

function tourClick(what: string, step: number): void {
  if (what === 'pause') tourClock.toggle()
  else if (what === 'next') tourNext()
  else if (what === 'back') tourGo(tourStep(tourIndex, -1))
  else if (what === 'skip' || what === 'done') closeTour()
  else if (what === 'play') tourPlay()
  else if (what === 'dot') tourGo(tourStep(0, step))
  else tourAction(what as TourAction)
}

/** keys while the intro is open: esc skips, arrows move, tab stays inside. true when used */
function tourKey(event: KeyboardEvent): boolean {
  const drawer = el('tour-drawer')
  if (event.key === 'Escape') {
    event.preventDefault()
    event.stopPropagation()
    closeTour()
    return true
  }
  if (event.ctrlKey || event.metaKey || event.altKey) {
    // page and mode shortcuts would change what sits behind the card
    if (/^[1-6mkf]$/i.test(event.key)) event.preventDefault()
    return true
  }
  if (event.key === 'ArrowRight' || event.key === 'ArrowLeft') {
    event.preventDefault()
    tourGo(tourStep(tourIndex, event.key === 'ArrowRight' ? 1 : -1))
    return true
  }
  if (event.key === 'Tab' && drawer) {
    tourClock.manual()
    const list = [...drawer.querySelectorAll<HTMLElement>('button:not(:disabled),input:not(:disabled),select:not(:disabled),[tabindex="0"]')]
      .filter(e => e.getClientRects().length > 0 && e.tabIndex >= 0)
    if (!list.length) return true
    const i = list.indexOf(document.activeElement as HTMLElement)
    const n = i < 0 ? 0 : (i + (event.shiftKey ? -1 : 1) + list.length) % list.length
    event.preventDefault()
    list[n].focus()
    return true
  }
  // Default browser actions still activate the focused button or checkbox.
  return true
}

/** the pc checks inside the pc card: one row each, green, yellow or red, with its word */
function tourPcHtml(): string {
  if (!pcChecks) {
    return `<p class="cw-tour-pc-wait"><span class="dot hollow"></span>${pcLoading ? 'Checking this PC...' : 'Not checked yet.'}</p>`
  }
  const todo = pcTodo().length
  const rows = pcChecks
    .map(c => {
      const word = c.tone === 'info' && !c.fix ? 'Note' : TONE_WORD[c.tone]
      return `<li class="cw-tour-pc-row is-${c.tone}" title="${esc(c.detail)}"><span class="dot ${TONE_DOT[c.tone]}"></span><span class="cw-tour-pc-name">${esc(c.title)}</span><span class="cw-tour-pc-word">${esc(word)}</span></li>`
    })
    .join('')
  const sum = todo ? `${plural(todo, 'thing')} worth fixing. PC setup has a button for each.` : 'All fine. Nothing to fix.'
  return `<p class="cw-tour-pc-sum">${esc(sum)}</p><ul class="cw-tour-pc-list">${rows}</ul>`
}

/** redraws only the pc rows of the open card, so focus and the slide stay put */
function drawTourPc(): void {
  const host = el('tour-pc')
  if (host) host.innerHTML = tourPcHtml()
}

/** the last card: the build that starts and the graphics card it starts on */
function tourReadyHtml(): string {
  if (!snap) return ''
  const gpu = runs.map(r => r.summary.gpu).find(Boolean)
  const n = changeCount()
  const rows: [string, string, string][] = [
    [icons.chip, 'Build', snap.build],
    [icons.bolt, 'Graphics card', gpu ? gpuShort(gpu) : 'Shows after the first start'],
    [icons.toggles, 'Setup', n ? plural(n, 'change') + ' from usual' : 'Usual, as tested'],
  ]
  return `<dl class="cw-tour-ready">${rows
    .map(([icon, k, v]) => `<div class="cw-tour-ready-row"><dt>${icon}<span>${esc(k)}</span></dt><dd>${esc(v)}</dd></div>`)
    .join('')}</dl>`
}

function drawTour(): void {
  const s = tourSteps[tourIndex]
  const drawer = el('tour-drawer')
  const body = el('tour-body')
  const foot = el('tour-foot')
  if (!s || !body || !foot || !drawer) return
  const last = tourIndex === tourSteps.length - 1
  const dotFocus = document.activeElement?.classList.contains('welcome-dot')
  const count = el('tour-count')
  if (count) count.textContent = `${s.live ? 'Setup' : 'What’s new'}   /   ${tourIndex + 1} of ${tourSteps.length}`
  drawer.dataset.scene = s.id
  drawer.classList.toggle('welcome-setup', !!s.live)
  const live = s.live === 'pc' ? `<div class="cw-tour-pc" id="tour-pc" aria-live="polite">${tourPcHtml()}</div>` : s.live === 'ready' ? tourReadyHtml() : s.live === 'addons' ? addonsTourHtml() : s.live === 'auto' ? autosetTourHtml() : ''
  const buttons = s.action
    ? `<div class="cw-tour-actions">
         <button type="button" class="btn sm" data-tour="${s.action.id}">${icons.refresh}<span>${esc(s.action.label)}</span></button>
         <button type="button" class="btn sm ghost" data-tour="open-setup">${icons.wrench}<span>Open PC setup</span></button>
       </div>`
    : ''
  body.innerHTML = `<div class="welcome-card${tourDir < 0 ? ' from-left' : ''}">
    <div class="welcome-copy" aria-live="polite" aria-atomic="true">
      <h2 id="tour-title">${esc(s.title)}</h2>
      <p>${esc(s.body)}</p>
    </div>
    ${s.live ? `<div class="welcome-live" tabindex="0" role="region" aria-label="${esc(s.title)}">${live}${buttons}</div>` : welcomePreview(s.id)}
  </div>`
  const dots = tourSteps.map((t, i) =>
    `<button type="button" class="welcome-dot" data-tour="dot" data-step="${i}" aria-label="${i + 1}. ${esc(t.title)}" aria-current="${i === tourIndex ? 'step' : 'false'}"${i < tourIndex ? ' data-past' : ''}><i></i></button>`,
  ).join('')
  const next = last ? (tourReturn ? 'Done' : 'Go to Play') : s.id === 'updates' ? 'Set up my PC' : 'Next'
  foot.innerHTML = `
    <div class="welcome-progress" role="group" aria-label="Introduction pages">${dots}</div>
    <button type="button" data-tour="back"${tourIndex === 0 ? ' disabled' : ''}>Back</button>
    ${s.live === 'ready' ? `<button type="button" data-tour="play">${icons.play} Play now</button>` : ''}
    <button type="button" class="welcome-primary" data-tour="${last ? 'done' : 'next'}">${next} ${icons.arrowRight}</button>`
  body.scrollTop = 0
  tourClock.page(tourIndex, () => tourGo(tourIndex + 1, true))
  if (s.live === 'pc') void loadPcChecks()
  const target = dotFocus ? `[data-step="${tourIndex}"]` : '.welcome-primary'
  foot.querySelector<HTMLElement>(target)?.focus({ preventScroll: true })
}

/* ============================================================================
 * what's new: after the launcher or the installed build changes, a small sheet with the new build and
 * the switches that came since. ideas from kira-launcher's changelog window (gpl-3.0) and vodka 0.7's
 * notes (gpl-3.0); written anew, read only from the snapshot (src/whatsnew.ts)
 * ============================================================================ */

/** what the window sees now, or null while there is nothing trustworthy to compare */
function seenNow(): Seen | null {
  if (!snap || snap.error || !snap.build || /^(no exe|exe not readable)$/.test(snap.build) || !snap.switches.length) return null
  return { version: snap.version, build: snap.build, names: snap.switches.map(s => s.name) }
}

function saveSeen(seen: Seen): void {
  try {
    localStorage.setItem(SEEN_KEY, JSON.stringify(seen))
  } catch {
    // storage unavailable: the sheet may show again next start
  }
}

function loadSeen(): Seen | null {
  try {
    return readSeen(localStorage.getItem(SEEN_KEY))
  } catch {
    return null
  }
}

const LAST_NEWS_KEY = 'causeway.lastNews'

interface LastNews {
  build: string
  oldBuild: string | null
  oldVersion: string | null
  names: string[]
  added: number
}

function lastNews(): LastNews | null {
  try {
    const v = JSON.parse(store(LAST_NEWS_KEY) ?? 'null')
    return v && typeof v.build === 'string' && Array.isArray(v.names) ? v : null
  } catch {
    return null
  }
}

/** shows the sheet when something changed; on the first start it only remembers what is here */
function maybeShowNews(): void {
  if (news || tourIndex >= 0 || running() || starting) return
  const now = seenNow()
  if (!now) return
  const prev = loadSeen()
  // the first start (the intro shows instead), or from before the sheet existed
  if (!prev || !tourDone) {
    if (!prev) saveSeen(now)
    return
  }
  const found = newsSince(prev, now)
  if (!found) return
  // Do not cover Play with a sheet on startup. Remember the change so What's new opens on
  // demand from the Play band or Updates page, and say it in one quiet line instead.
  saveSeen(now)
  storeSet(LAST_NEWS_KEY, JSON.stringify({ build: now.build, oldBuild: found.oldBuild, oldVersion: found.oldVersion, names: found.added, added: found.added.length }))
  if (quietUpdates()) return
  const parts: string[] = []
  if (found.oldVersion) parts.push(`Causeway ${now.version}`)
  if (found.oldBuild) parts.push(`layer ${now.build}`)
  setNotice(`${parts.length ? parts.join(' and ') + ' ' : 'Update '}installed. What's new is on Play and Updates.`)
}

/** closes the sheet; `remember` false: the game started, so it shows again afterwards */
function closeNews(remember: boolean): void {
  if (!news) return
  const gone = news
  news = null
  const host = el('news-sheet')
  const hadFocus = !!host?.contains(document.activeElement)
  if (host) {
    host.hidden = true
    host.innerHTML = ''
    host.classList.remove('is-expanded')
  }
  if (remember) {
    const now = seenNow()
    if (now) saveSeen(now)
    if (snap) storeSet(LAST_NEWS_KEY, JSON.stringify({ build: snap.build, oldBuild: gone.oldBuild, oldVersion: gone.oldVersion, names: gone.added, added: gone.added.length }))
  }
  // focus only comes back to play when it was inside the sheet: the sheet never takes it
  if (hadFocus) document.querySelector<HTMLElement>('.cw-hero-play')?.focus({ preventScroll: true })
}

/** one release's notes, grouped by area, in the sheet's list style */
function launcherNotes(version: string): string {
  const highlights = installedHighlights(version)
  if (!highlights.length) return ''
  return `<section class="cw-layer-release"><p class="cw-layer-title">Launcher ${esc(version)}</p>
    <ul class="cw-news-list">${highlights.map(b => `<li class="cw-news-row">${esc(b)}</li>`).join('')}</ul></section>`
}

function layerReleaseHtml(r: LayerRelease, current: boolean): string {
  const groups = r.groups
    .map(g => '<p class="cw-layer-group">' + esc(g.title) + '</p><ul class="cw-news-list">' + g.items.map(i => '<li class="cw-news-row">' + esc(i) + '</li>').join('') + '</ul>')
    .join('')
  if (!current) return `<details class="coast-expand cw-older-layer"><summary>${esc(layerLabel(r))}</summary>
    <p class="cw-layer-sum">${esc(r.summary)}</p>${groups}</details>`
  return '<section class="cw-layer-release is-current">' +
    '<p class="cw-layer-title">' + esc(layerLabel(r)) + (current ? ' <span class="cw-layer-now">installed</span>' : '') + '</p>' +
    '<p class="cw-layer-sum">' + esc(r.summary) + '</p>' + groups + '</section>'
}

function drawNews(): void {
  const host = el('news-sheet')
  if (!host || !news || !snap) return
  const addedCount = news.added.filter(n => !!sw(n)).length
  const versionParts = [
    snap.version ? `Causeway ${esc(snap.version)}${news.oldVersion !== null ? `, was ${esc(news.oldVersion)}` : ''}` : '',
    snap.build ? `Build ${esc(snap.build)}${news.oldBuild !== null ? `, was ${esc(news.oldBuild)}` : ''}` : '',
  ].filter(Boolean)
  const versionLine = versionParts.length ? `<p class="cw-news-line">${versionParts.join(' · ')}</p>` : ''
  const layer = layerNewsFor(snap.build, 2)
  const highlights = installedHighlights(snap.version)
  const hasNotes = !!layer.current || highlights.length > 0
  const expanded = layerAll && hasNotes
  const bullets = layer.current
    ? [...(news.oldVersion !== null ? highlights.slice(0, 1) : []), ...layerSummaryLines(layer.current, 2)]
    : (news.oldVersion !== null ? recentHighlights(snap.version).slice(0, 3) : highlights.slice(0, 2))
  const bulletsHtml = bullets.length
    ? `<ul class="cw-news-list cw-news-bullets">${bullets.map(b => `<li class="cw-news-row">${esc(b)}</li>`).join('')}</ul>`
    : ''
  const launcherHtml = launcherNotes(snap.version)
  const layerHtml = expanded
    ? '<div class="cw-layer-news">' + launcherHtml + (layer.current ? layerReleaseHtml(layer.current, true) : '') +
        layer.previous.map(r => layerReleaseHtml(r, false)).join('') + '</div>'
    : bulletsHtml
  const switchLine = addedCount
    ? `<button type="button" class="btn sm ghost cw-news-switches" data-action="news-show">${icons.toggles}<span>Review ${plural(addedCount, 'new switch', 'new switches')} from this update</span></button>`
    : ''
  const fullButton = hasNotes && !expanded
    ? '<button type="button" class="btn sm" data-action="layer-all">Full release notes</button>'
    : ''
  const expandedButtons = expanded
    ? '<button type="button" class="btn sm" data-action="layer-all">Compact view</button><button type="button" class="btn sm" data-action="news-updates">Updates &amp; news</button>'
    : ''
  host.classList.toggle('is-expanded', expanded)
  host.innerHTML = `
    <div class="cw-news-head">
      <h2 class="cw-news-title" id="news-title">What's new</h2>
      <button type="button" class="btn sm icon-only ghost" data-action="news-close" aria-label="Close">${icons.close}</button>
    </div>
    ${versionLine}
    ${layerHtml || (!addedCount ? '<p class="cw-news-sub">No new switches came with it.</p>' : '')}
    ${switchLine}
    <div class="cw-news-foot">
      ${fullButton}
      ${expandedButtons}
      <button type="button" class="btn sm primary" data-action="news-close">Got it</button>
    </div>`
  host.hidden = false
  host.querySelector<HTMLElement>('button')?.focus({ preventScroll: true })
}

/** the switches page with only the new switches */
function showNewSwitches(): void {
  newOnly = true
  changedOnly = false
  switchSearch = ''
  showSwitchResults(true)
}

/* ============================================================================
 * palette studio (vodka's slide-over drawer)
 * ============================================================================ */

/** the details view of one switch: plain words, the tags, the numbers and its script line */
function setInfoOpen(name: string): void {
  infoName = name
  const open = !!name
  const drawer = el('info-drawer')
  el('drawer-backdrop')?.classList.toggle('open', open || paletteOpen)
  if (drawer) {
    drawer.classList.toggle('open', open)
    drawer.setAttribute('aria-hidden', String(!open))
  }
  if (open) {
    drawInfoDrawer()
    window.setTimeout(() => drawer?.querySelector<HTMLElement>('[data-action="close-info"]')?.focus(), 50)
  } else {
    if (infoReturn?.isConnected) infoReturn.focus()
    infoReturn = null
  }
}

/** the script line as it reads in the daily launcher */
function scriptLine(s: SwitchView): string {
  const l = [...s.lines].reverse().find(x => !x.off) ?? s.lines[0]
  if (!l) return s.name
  return `${l.off ? '# ' : ''}$env:${s.name} = ${l.val}${l.note ? `  # ${l.note}` : ''}`
}

function drawInfoDrawer(): void {
  const body = el('info-drawer-body')
  const s = sw(infoName)
  if (!body) return
  if (!s) {
    body.innerHTML = `<p class="cw-info-simple">${ABSENT}</p>`
    return
  }
  const f = featureOf(s)
  const im = explain(s.name, s.note, f.hint)
  const title = el('info-title')
  if (title) title.textContent = f.label
  body.innerHTML = `
    <div class="cw-info">
      <h2 class="cw-info-label">${esc(f.label)}</h2>
      <p class="cw-info-simple">${esc(im.simple)}</p>
      <div class="cw-info-tags">
        ${impactTags(im)}
        ${im.lag ? `<span class="cw-info-fact"><span class="cw-impact-k">Lag</span> ${esc(im.lag)}</span>` : ''}
        <span class="cw-impact-risk is-${im.risk}">${esc(RISK_TEXT[im.risk])}</span>
      </div>
      <p class="cw-info-why">${esc(im.why)}</p>
      <h3 class="cw-info-h">In detail</h3>
      <p class="cw-info-detail">${esc(im.detail)}</p>
      <dl class="cw-info-state">
        <dt>Usual</dt><dd>${esc(dailyText(s, f))}</dd>
        <dt>Now</dt><dd>${esc(stateText(s, f, s.eff))}${s.overridden ? ' <span class="cw-was">Changed</span>' : ''}</dd>
      </dl>
      <h3 class="cw-info-h">For the curious</h3>
      <p class="cw-info-line cw-mono">${esc(scriptLine(s))}</p>
    </div>`
}

function setPaletteOpen(next: boolean): void {
  paletteOpen = next
  const drawer = el('palette-drawer')
  el('drawer-backdrop')?.classList.toggle('open', next)
  if (drawer) {
    drawer.classList.toggle('open', next)
    drawer.setAttribute('aria-hidden', String(!next))
  }
  el('palette-trigger')?.setAttribute('aria-expanded', String(next))
  if (next) {
    drawPaletteDrawer()
    window.setTimeout(() => drawer?.querySelector<HTMLElement>('button, input')?.focus(), 50)
  } else {
    el('palette-trigger')?.focus()
  }
}

function drawPaletteDrawer(): void {
  const body = el('palette-drawer-body')
  if (!body) return
  const activePreset = detectActivePreset(theme)
  const custom = hasCustomTokenOverrides(theme)
  const resolved = resolveEffectiveTokens(theme)
  const presetsHtml = PALETTE_PRESETS.map(p => `
      <button type="button" class="preset-card" data-preset="${p.id}" aria-pressed="${p.id === activePreset && !custom}">
        <span class="preset-card-left">
          <span class="preset-chip" aria-hidden="true">
            <span style="background:${p.tokens.bg}"></span>
            <span style="background:${p.tokens.surface}"></span>
            <span style="background:${p.tokens.accent}"></span>
          </span>
          <span>
            <span class="preset-name">${esc(p.name)}</span><br>
            <span class="preset-tagline">${esc(p.tagline)}</span>
          </span>
        </span>
        <span class="preset-check">${icons.check}</span>
      </button>`).join('')
  const coreHtml = CORE_TOKEN_KEYS.map(key => {
    const meta = THEME_TOKENS.find(t => t.key === key)!
    const val = resolved[key]
    return `
      <div class="swatch-field">
        <span class="swatch-field-label">${esc(meta.label)}</span>
        <div class="swatch-input-row">
          <input type="color" class="swatch-picker" data-swatch-picker="${key}" value="${val}" aria-label="${esc(meta.label)}">
          <input type="text" class="swatch-hex" data-swatch-hex="${key}" value="${val}" maxlength="7" spellcheck="false" aria-label="${esc(meta.label)} hex">
        </div>
      </div>`
  }).join('')
  const allHtml = THEME_TOKENS.map(meta => {
    const val = resolved[meta.key]
    return `
      <div class="token-row">
        <span class="token-row-label" title="--${meta.key}">${esc(meta.label)}</span>
        <input type="color" class="swatch-picker" data-swatch-picker="${meta.key}" value="${val}" aria-label="${esc(meta.label)}">
        <input type="text" class="swatch-hex" data-swatch-hex="${meta.key}" value="${val}" maxlength="7" spellcheck="false" aria-label="${esc(meta.label)} hex">
      </div>`
  }).join('')
  body.innerHTML = `
    <div>
      <div class="drawer-section-label">Presets</div>
      <div class="preset-list">${presetsHtml}</div>
    </div>
    <div>
      <div class="drawer-section-label">Quick swatches</div>
      <div class="swatch-grid">${coreHtml}</div>
    </div>
    <details class="tokens-disclosure" id="palette-tokens-disclosure"${tokensOpen ? ' open' : ''}>
      <summary><span>All 14 tokens</span><span class="chevron">${icons.chevron}</span></summary>
      <div class="token-list">${allHtml}</div>
    </details>`
  updatePaletteReset()
}

function updatePaletteReset(): void {
  const btn = el<HTMLButtonElement>('palette-reset-btn')
  if (!btn) return
  const custom = hasCustomTokenOverrides(theme)
  btn.textContent = custom ? 'Reset overrides' : 'Reset to Coast'
  btn.disabled = !custom && detectActivePreset(theme) === 'coast'
}

function applyTokenColorChange(tokenKey: string, hexValue: string, fromCoreAccent = false): void {
  const normalized = normalizeHex(hexValue)
  if (!isValidHex(normalized)) return
  if (detectActivePreset(theme) === 'ink') theme.colors = { ...getPreset('ink').tokens, ...theme.colors }
  theme.colors[tokenKey] = normalized
  if (fromCoreAccent && tokenKey === 'accent') {
    const ink = contrastInkForHex(normalized)
    theme.colors['accent-fg'] = ink
    for (const input of document.querySelectorAll<HTMLInputElement>('[data-swatch-picker="accent-fg"], [data-swatch-hex="accent-fg"]')) {
      input.value = ink
    }
  }
  for (const input of document.querySelectorAll<HTMLInputElement>(
    `[data-swatch-picker="${CSS.escape(tokenKey)}"], [data-swatch-hex="${CSS.escape(tokenKey)}"]`,
  )) {
    if (document.activeElement !== input) input.value = normalized
    input.removeAttribute('aria-invalid')
  }
  applyThemeToDocument(theme)
  updatePaletteTrigger()
  const active = detectActivePreset(theme)
  const custom = hasCustomTokenOverrides(theme)
  for (const btn of document.querySelectorAll<HTMLButtonElement>('.preset-card[data-preset]')) {
    btn.setAttribute('aria-pressed', String(btn.dataset.preset === active && !custom))
  }
  updatePaletteReset()
  scheduleColorSave()
}

function setPreset(id: PresetId): void {
  theme = buildThemeForPreset(id)
  applyThemeToDocument(theme)
  saveTheme()
  drawPaletteDrawer()
  updatePaletteTrigger()
}

/* ============================================================================
 * pages
 * ============================================================================ */

/* ---- first start: no Causeway folder was found, so the player picks it and the game folder ---- */

interface InstallProbe {
  rootOk: boolean
  gameDir: string | null
  gameOk: boolean
}

let pickRoot = ''
let pickGame = ''
let pickProbe: InstallProbe | null = null
let pickError = ''

/** no Causeway folder was found beside the launcher or in root.txt: nothing works until one is picked */
function needsInstall(): boolean {
  return !!snap && snap.paths.found === false
}

function renderInstallPicker(): string {
  const p = pickProbe
  const rootText = !pickRoot
    ? 'A new empty folder for the play files, or the folder that came in the Causeway zip.'
    : p?.rootOk
      ? pickRoot
      : `${pickRoot}: no play\\bin with launch.ps1 in it. Pick the folder that holds play.`
  const gameText = !p?.gameDir
    ? 'The folder with your copy of the game. It holds MicrosoftGame.Config.'
    : p.gameOk
      ? p.gameDir
      : `${p.gameDir}: no MicrosoftGame.Config in it. Pick the game folder.`
  const ready = !!p?.rootOk && !!p.gameOk
  return `
    <div class="settings-shell">
      <div class="adv-section cw-first">
        <h3 class="adv-section-title">Where is Causeway?</h3>
        <div class="flat-rows">
          ${settingRow(
            `${p?.rootOk ? '<span class="dot ok" aria-hidden="true"></span> ' : ''}Causeway folder`,
            esc(rootText),
            `<button type="button" class="btn sm" data-action="install-root">${icons.folder}<span>Pick...</span></button>`,
          )}
          ${settingRow(
            `${p?.gameOk ? '<span class="dot ok" aria-hidden="true"></span> ' : ''}Game folder`,
            esc(gameText),
            `<button type="button" class="btn sm" data-action="install-game"${p?.rootOk ? '' : ' disabled'}>${icons.folder}<span>Pick...</span></button>`,
          )}
          ${settingRow(
            'Done',
            pickError ? `<span style="color: var(--danger)">${esc(pickError)}</span>` : 'Causeway starts again on these folders. The game files are copied into the play folder; saves and settings are never overwritten.',
            `<button type="button" class="btn sm primary" data-action="install-save"${ready ? '' : ' disabled'}><span>Use these folders</span></button>`,
          )}
        </div>
      </div>
    </div>`
}

async function probeInstall(): Promise<void> {
  try {
    pickProbe = await invoke<InstallProbe>('install_probe', { root: pickRoot, game: pickGame || null })
  } catch (error) {
    pickProbe = null
    pickError = String(error)
  }
  redrawPreservingFocus()
}

function renderPane(): void {
  const canvas = el('canvas')
  const pane = el('pane')
  if (!canvas || !pane) return
  canvas.classList.toggle('is-console', tab === 'console')
  // the page is drawn anew: nothing on it waits for a second click any more
  disarmAll()
  if (tab !== 'profiles' || mode !== 'advanced' || needsInstall()) {
    profileReview = null
    filesPanel = null
  }
  if (tab !== 'play') {
    hwPreviewOpen = false
    hwPreview = undefined
    hwPreviewError = ''
    hwPreviewId = ''
  }
  if (needsInstall()) {
    pane.innerHTML = renderInstallPicker()
    updateChrome()
    return
  }
  pane.setAttribute('aria-labelledby', 'tab-' + tab)
  switch (tab) {
    case 'play':
      pane.innerHTML = renderPlay()
      if (iniReview.picked.size) {
        const all = pane.querySelector<HTMLInputElement>('[data-ini-all]')
        if (all) all.indeterminate = !all.checked
      }
      if (sessionsVisible) {
        void loadHistory()
      }
      break
    case 'updates':
      pane.innerHTML = renderUpdates()
      break
    case 'achievements':
      pane.innerHTML = renderAchievements()
      void refreshAchievements(false)
      break
    case 'friends':
      pane.innerHTML = friendsHtml()
      friendsShown()
      break
    case 'switches':
      pane.innerHTML = renderSwitches()
      break
    case 'profiles':
      pane.innerHTML = renderProfiles()
      void loadDiff()
      break
    case 'console':
      pane.innerHTML = renderConsole()
      appendConsole(shownLines(), true)
      wireConsoleScroll()
      break
    case 'monitor':
      pane.innerHTML = renderMonitor()
      wireMonitor(running, setNotice)
      wirePanel(panelLocked, async ops => {
        if (!snap || panelLocked()) return
        await apply('set_switches', { ops, expected: snap.reviewKey }, () => setNotice('F9 layout saved for your next run.'))
      })
      break
    case 'setup':
      pane.innerHTML = renderSetup()
      void loadCache()
      void loadPcChecks()
      break
    case 'support':
      pane.innerHTML = renderSupport()
      void loadRuns()
      break
    case 'settings':
      pane.innerHTML = renderSettings()
      if (settingsSection === 'storage') {
        void loadSaves()
        void loadCache()
        void loadCacheCard()
      }
      if (settingsSection === 'controls') {
        startPadCheck()
        void refreshPadStatus()
      }
      break
  }
  updateChrome()
}

let enterTimer: number | undefined
/** lets the page come in once (see #pane.is-entering in causeway.css) */
function playEnter(): void {
  const pane = el('pane')
  if (!pane) return
  pane.classList.remove('is-entering')
  void pane.offsetWidth
  pane.classList.add('is-entering')
  window.clearTimeout(enterTimer)
  enterTimer = window.setTimeout(() => pane.classList.remove('is-entering'), 800)
}

function setMode(next: Mode, remember = true): void {
  if (mode === next) return
  mode = next
  // easy has a short rail: a page it does not keep goes back to play
  if (next === 'easy' && !EASY_TABS.includes(tab)) tab = 'play'
  if (remember) {
    try {
      localStorage.setItem(MODE_KEY, next)
    } catch {
      // storage unavailable: the choice lasts for this session
    }
  }
  if (notice && !notice.error) setNotice()
  renderPane()
  playEnter()
  const canvas = el('canvas')
  if (canvas) canvas.scrollTop = 0
}

/** redraws the page after a change, keeping the scroll position and the focused control */
function redrawPreservingFocus(): void {
  if (mode === 'advanced' && tab === 'console') {
    updateChrome()
    drawRunPicker()
    return
  }
  const active = document.activeElement as HTMLElement | null
  if (active instanceof HTMLInputElement && active.type === 'text' && (active.dataset.value || active.dataset.featNum || active.dataset.featText || active.id === 'switch-search')) {
    // typing: leave the field alone, only the rest follows
    if (mode === 'advanced' && tab === 'switches') {
      const count = el('changed-count')
      if (count) count.textContent = String(overrides().length)
      // the search box sits outside the list: the rows can follow (a reset while it has focus)
      if (active.id === 'switch-search' && el('switch-list')) drawSwitchList()
    }
    updateChrome()
    return
  }
  let selector = ''
  if (active && active !== document.body) {
    if (active.id) selector = '#' + CSS.escape(active.id)
    else
      selector = Object.entries(active.dataset)
        .map(([k, v]) => `[data-${k.replace(/[A-Z]/g, c => '-' + c.toLowerCase())}="${CSS.escape(v ?? '')}"]`)
        .join('')
  }
  const canvas = el('canvas')
  const top = canvas?.scrollTop ?? 0
  if (mode === 'advanced' && tab === 'switches' && el('switch-list')) {
    drawSwitchList()
    updateChrome()
  } else {
    renderPane()
  }
  if (canvas) canvas.scrollTop = top
  if (selector) document.querySelector<HTMLElement>(selector)?.focus({ preventScroll: true })
}

function selectTab(next: Tab, focus = false): void {
  if (mode === 'easy' && !EASY_TABS.includes(next)) {
    tab = next
    // a shortcut or link from easy mode visits advanced; it does not become the saved mode
    setMode('advanced', false)
  } else if (tab !== next) {
    tab = next
    if (notice && !notice.error) setNotice()
    renderPane()
    playEnter()
    const canvas = el('canvas')
    if (canvas) canvas.scrollTop = 0
  }
  if (focus) el('tab-' + next)?.focus()
}

/* ============================================================================
 * events
 * ============================================================================ */

async function runAction(name: string, btn: HTMLButtonElement): Promise<void> {
  switch (name) {
    case 'dismiss-notice':
      setNotice()
      break
    case 'play':
      await launch()
      break
    case 'see-run':
      selectTab('console')
      break
    case 'gpu-now':
      selectTab('setup')
      document.querySelector('.gpu-apps')?.scrollIntoView({ block: 'center' })
      await gpuCheck()
      break
    case 'gpu-check':
    case 'gpu-hide':
      await gpuCheck(name === 'gpu-hide')
      break
    case 'memory-history': {
      showSessions()
      const card = document.querySelector<HTMLElement>('[data-recap] .run-health')
      card?.querySelector<HTMLButtonElement>('.rh-memory button')?.focus({ preventScroll: true })
      card?.scrollIntoView({ block: 'center' })
      break
    }
    case 'sessions':
      if (sessionsVisible) {
        sessionsVisible = false
        redrawPreservingFocus()
      } else showSessions()
      break
    case 'game-section':
      showGameSection(btn.dataset.section as GameSection)
      break
    case 'play-look':
      look = playLook(btn.dataset.lookChoice ?? null)
      storeSet(LOOK_KEY, look)
      redrawPreservingFocus()
      break
    case 'home-more':
      homeMore = !homeMore
      saveFlag(HOME_MORE_KEY, homeMore)
      if (homeMore) showGameSection(gameSection)
      else redrawPreservingFocus()
      break
    case 'recap-refresh':
      await loadHistory(true)
      break
    case 'swap-runs':
      changeComparison('swap')
      break
    case 'history-refresh':
      await loadHistory(true)
      break
    case 'history-full':
      historyFull = !historyFull
      redrawPreservingFocus()
      break
    case 'history-restore':
      saveMarks(restoreHidden(sessionMarks), 'Hidden runs restored.')
      break
    case 'session-label':
    case 'session-hide': {
      const row = btn.closest<HTMLElement>('[data-session-id]')
      const id = row?.dataset.sessionId
      const session = id && history?.sessions.find(r => !isLiveLog(r, running()) && markId(r) === id)
      if (!session) break
      const label = row?.querySelector<HTMLInputElement>('[data-session-label]')?.value ?? ''
      const hiding = btn.dataset.action === 'session-hide'
      if (!hiding) sessionDrafts.delete(id)
      const marks = changeMark(sessionMarks, session, hiding ? { hidden: true } : { label })
      saveMarks(marks, hiding ? 'Run hidden. Use Restore hidden to bring it back.' : label.trim() ? 'Label saved on this PC.' : 'Label removed.')
      break
    }
    case 'history-collapse':
      historyCollapsed = !historyCollapsed
      saveFlag(HISTORY_COLLAPSED_KEY, historyCollapsed)
      redrawPreservingFocus()
      break
    case 'history-toggle': {
      const key = btn.dataset.historyKey ?? ''
      if (historyOpen.has(key)) historyOpen.delete(key)
      else historyOpen.add(key)
      redrawPreservingFocus()
      break
    }
    case 'history-copy':
      if (!historyCanCopy(history) || !keptHistory().visible.length) {
        setNotice(historyFailed ? 'The session logs could not be read. Refresh, then copy.' : 'No recent sessions to copy yet.', true)
      } else {
        try {
          const runs = keptHistory().visible
          await navigator.clipboard.writeText(historyCopyText(runs, reportSecrets(), running() && runs[0]?.sourceName === 'play.log'))
          setNotice('Recent-session history copied. Paths and codes are scrubbed.')
        } catch {
          setNotice('Copying was refused by the webview.', true)
        }
      }
      break
    case 'recap-dismiss':
      recapDetailsOpen = false
      if (recap) storeSet(RECAP_DISMISS_KEY, recapKeyOf(recap))
      redrawPreservingFocus()
      break
    case 'recap-details-toggle':
      recapDetailsOpen = !recapDetailsOpen
      redrawPreservingFocus()
      break
    case 'recap-copy':
      if (recap) {
        try {
          await navigator.clipboard.writeText(recapSummaryText(recapShown() ?? recap, reportSecrets()))
          setNotice('Last-session summary copied. Paths and codes are scrubbed.')
        } catch {
          setNotice('Copying was refused by the webview. Use Export instead.', true)
        }
      }
      break
    case 'compare-details': {
      const extra = el('compare-extra')
      if (!extra) break
      expandedComparison = extra.hidden
      extra.hidden = !expandedComparison
      btn.setAttribute('aria-expanded', String(expandedComparison))
      btn.textContent = expandedComparison ? 'Show highlights' : 'Show ' + btn.dataset.count + ' more metrics'
      break
    }
    case 'compare-image':
    case 'compare-export': {
      const runs = comparisonRuns(keptHistory().visible, running())
      const selected = (id: string) => {
        const picker = document.querySelector<HTMLSelectElement>('#compare-' + id)
        return runs.find(r => sessionId(r) === picker?.value)
      }
      const a = selected('baseline'), b = selected('candidate')
      if (!a || !b || a === b) {
        setNotice('History changed. Select two sessions again.', true)
        break
      }
      if (name === 'compare-image') {
        const baseline = frameReport(a.perf, a.frameCap)
        const candidate = frameReport(b.perf, b.frameCap)
        if (!baseline || !candidate) {
          setNotice('Choose two runs with high-load readings for a session image.', true)
          break
        }
        previewFrameReport([baseline, candidate], btn)
      } else downloadText('causeway-comparison.csv', comparisonCsv(a, b), 'text/csv')
      break
    }
    case 'health-image': {
      const host = btn.closest<HTMLElement>('[data-summary]')
      const metric = host?.querySelector<HTMLElement>('[data-health-metric]')?.dataset.healthMetric
      const report = host && frameReport(currentHealth(host, lookupHealth), Number(host.dataset.startCap), metric)
      if (!report) setNotice('This session has no usable high-load readings.', true)
      else previewFrameReport([report], btn)
      break
    }
    case 'health-export': {
      const host = btn.closest<HTMLElement>('[data-summary]')
      const s = host && currentHealth(host, lookupHealth)
      if (!s) break
      downloadText('causeway-timeline.csv', healthCsv(s), 'text/csv')
      break
    }
    case 'recap-export':
      if (recap) {
        downloadText('causeway-last-session.txt', recapSummaryText(recapShown() ?? recap, reportSecrets()), 'text/plain')
        setNotice('Last-session summary downloaded.')
      }
      break
    case 'open-command':
      openCommand()
      break
    case 'command-close':
      closeCommand()
      break
    case 'recap-fix': {
      const fix = recap ? recapFixes(recapShown() ?? recap).find(f => f.id === btn.dataset.fixId) : undefined
      if (!fix) break
      if (fix.kind === 'fg-ngx') {
        if (!running()) await runAction('fg-fix-ngx', btn)
      } else if (fix.kind === 'open-switches') {
        openSwitchesSearch(fix.search ?? '')
      } else if (fix.kind === 'open-tab' && fix.tab) {
        selectTab(fix.tab as Tab)
        if (fix.id === 'hitches-frame-cap') {
          const cap = document.querySelector<HTMLButtonElement>('[data-seg="fps"][aria-pressed="true"]')
            ?? document.querySelector<HTMLButtonElement>('[data-seg="fps"]')
          cap?.scrollIntoView({ block: 'center' })
          cap?.focus({ preventScroll: true })
        }
      }
      break
    }
    case 'density': {
      density = btn.dataset.density === 'compact' ? 'compact' : 'comfort'
      rememberDensity(density)
      applyDensity(density)
      redrawPreservingFocus()
      break
    }
    case 'settings-section':
      showSettings(btn.dataset.section as SettingsSection)
      break
    case 'older-builds':
      showSettings('about')
      break
    case 'older-rollbacks':
      rbOlderOpen = !rbOlderOpen
      redrawPreservingFocus()
      break
    case 'rail-status':
      if (snap && !snap.error && !running() && !starting && !closing && !preparing && gameMismatch()) openAddonsSection()
      else selectTab(running() ? 'console' : 'play')
      break
    case 'reset-all':
      await apply('reset_all', {})
      break
    case 'hw-review':
      toggleHardwareReview()
      break
    case 'hw-restore':
      await restoreHardwarePreset()
      break
    case 'fg-fix-ngx':
      await chooseFramePath('ngx')
      break
    case 'open-f10':
      setPlayMenu(false)
      await editF10(btn)
      break
    case 'pad-test':
      testController(btn)
      break
    case 'guard-fix': {
      if (!snap || running() || starting) break
      const gpu = gpuInfoNow()
      const finding = evaluateSwitchGuard(snap.switches, { gpuName: gpu?.name ?? null, vramMb: gpu?.vramMb ?? null }).findings.find(f => f.id === btn.dataset.guardId)
      if (!finding?.fix?.ops.length) break
      await setSwitches(finding.fix.ops, () => setNotice(`Fixed: ${finding.fix!.label}`))
      break
    }
    case 'coach-action': {
      const kind = btn.dataset.coachKind
      const target = btn.dataset.coachTarget ?? ''
      if (kind === 'prepare-shaders') {
        showSettings('storage')
      } else if (kind === 'check-gpu-apps') {
        selectTab('setup', true)
      } else if (kind === 'open-controls') {
        showGameSection('input')
        void refreshPadStatus()
      } else if (kind === 'switch-search' && target) {
        openSwitchesSearch(target)
      }
      break
    }
    case 'ds-preset': {
      if (!snap || running() || starting) break
      const preset = DUALSENSE_PRESETS.find(p => p.id === btn.dataset.dsPreset)
      if (!preset) break
      const ops = filterPresetOps(preset, snap.switches)
      if (!ops.length) {
        setNotice('Those DualSense switches are not in this script.')
        break
      }
      await setSwitches(ops, () => setNotice(`Applied DualSense feel: ${preset.label}`))
      break
    }
    case 'ini-focus': {
      const s = snap?.iniShadows
      const row = s?.rows.find(r => r.row === btn.dataset.iniFocus)
      if (!s || !row) return
      storeSet(INI_WARN_DISMISS_KEY, null)
      iniReview = { stamp: s.stamp, open: true, picked: new Set([row.row]) }
      redrawPreservingFocus()
      const target = document.querySelector<HTMLInputElement>('[data-ini-row]:checked')
      target?.closest('.ini-review')?.scrollIntoView({ block: 'nearest' })
      const focus = target && !target.disabled ? target : document.querySelector<HTMLButtonElement>('[data-action="ini-toggle"]')
      focus?.focus({ preventScroll: true })
      break
    }
    case 'ini-toggle':
      iniReview.open = !iniReview.open
      redrawPreservingFocus()
      document.querySelector<HTMLButtonElement>('[data-action="ini-toggle"]')?.focus({ preventScroll: true })
      break
    case 'ini-reset':
    case 'f10-revert':
    case 'ini-undo': {
      if (!snap || starting || running() || busy || prep || preparing || layerBusyNow()) return
      const s = snap.iniShadows
      const undo = name === 'ini-undo' || name === 'f10-revert'
      const rows = [...iniReview.picked]
      if (s.stamp !== iniReview.stamp || (undo ? !s.canUndo : !rows.length)) return
      await apply('reset_ini_rows', {
        stamp: s.stamp, expected: snap.reviewKey, expectedFrameRate: snap.frameRate,
        change: undo ? { op: 'undo' } : { op: 'reset', rows },
      }, () => {
        iniReview = { stamp: snap?.iniShadows.stamp ?? '', open: !undo && !!snap?.iniShadows.rows.length, picked: new Set() }
        setNotice(undo ? 'Restored your previous in-game settings.' : 'Launcher choices applied. A backup is next to settings.ini.')
      })
      break
    }
    case 'ini-dismiss': {
      const s = snap?.iniShadows
      if (s) storeSet(INI_WARN_DISMISS_KEY, `${s.path}|${s.stamp}`)
      redrawPreservingFocus()
      break
    }
    case 'ini-audit-dismiss': {
      const s = snap?.iniShadows
      if (s) storeSet(INI_AUDIT_DISMISS_KEY, `${s.path}|${s.stamp}`)
      redrawPreservingFocus()
      break
    }
    case 'coop-help':
      coopHelpOpen = !coopHelpOpen
      // drawMultiplayer() skips while the card holds focus (the button just clicked), so put the card in again here
      { const card = el('cw-mp'); if (card) card.outerHTML = multiplayerCardHtml() }
      break
    case 'coop-recap-refresh':
      await loadCoopRecap()
      // drawMultiplayer() skips while the card holds focus (the button just clicked), so put the card in again here
      { const card = el('cw-mp'); if (card) card.outerHTML = multiplayerCardHtml() }
      break
    case 'coop-recap-toggle': {
      storeSet(COOP_RECAP_COLLAPSED_KEY, store(COOP_RECAP_COLLAPSED_KEY) === '1' ? '0' : '1')
      const card = el('cw-mp'); if (card) card.outerHTML = multiplayerCardHtml()
      break
    }
    case 'coop-recap-copy': {
      if (!coopRecapCanCopy(coopRecap)) {
        setNotice(coopRecapFailed && !coopRecap ? "The co-op files could not be read. Refresh, then copy." : 'No co-op session to copy yet.', true)
        break
      }
      try {
        await navigator.clipboard.writeText(coopRecapSummaryText(coopRecap, reportSecrets()))
        setNotice('Co-op summary copied. No codes, names or paths.')
        const prev = btn.innerHTML
        btn.innerHTML = `${icons.check}<span>Copied</span>`
        window.setTimeout(() => (btn.innerHTML = prev), 1400)
      } catch {
        setNotice('Could not copy the co-op summary.', true)
      }
      break
    }
    case 'coop-dismiss': {
      if (coopStatus) storeSet(COOP_WARN_DISMISS_KEY, coopStatusShown(coopStatus))
      redrawPreservingFocus()
      break
    }
    case 'back-to-daily':
      await apply('back_to_daily', {})
      if (!changeCount()) setNotice('Back on the usual setup. Nothing is changed now.')
      break
    case 'graphics-toggle':
      changeFiles(filesPanel ? null : { source: '', name: '' })
      break
    case 'graphics-back':
      changeFiles(filesPanel?.request ? { source: filesPanel.source, name: '' } : null)
      break
    case 'graphics-open':
      el('graphics-open')?.click()
      break
    case 'graphics-export':
      await reviewGraphics()
      break
    case 'graphics-save':
    case 'graphics-download':
      await saveGraphics(name === 'graphics-download')
      break
    case 'save-profile': {
      const name = (el<HTMLInputElement>('profile-name')?.value ?? profileDraft).trim()
      if (!name) {
        setNotice('Give the profile a name first.')
        el('profile-name')?.focus()
        break
      }
      if (!snap) break
      await apply('save_profile', { name, expected: snap.reviewKey, revision: null,
        frameRate: rememberCap && validProfileCap(snap.frameRate) ? snap.frameRate : null }, () => {
        if (profileDraft.trim() === name) profileDraft = ''
      })
      break
    }
    case 'copy-invite': {
      if (!coopInvite) break
      await navigator.clipboard.writeText(coopInvite)
      const prev = btn.innerHTML
      btn.innerHTML = `${icons.check}<span>Copied</span>`
      window.setTimeout(() => (btn.innerHTML = prev), 1400)
      break
    }
    case 'copy-invite-link': {
      if (!coopInvite) break
      await navigator.clipboard.writeText(`causeway://join/${encodeURIComponent(coopInvite)}`)
      const prev = btn.innerHTML
      btn.innerHTML = `${icons.check}<span>Copied</span>`
      window.setTimeout(() => (btn.innerHTML = prev), 1400)
      break
    }
    case 'copy-setup': {
      if (!snap) break
      const { entries, left } = setupEntries(snap.switches)
      await navigator.clipboard.writeText(encodeSetup(entries))
      const prev = btn.innerHTML
      btn.innerHTML = `${icons.check}<span>Copied</span>`
      window.setTimeout(() => (btn.innerHTML = prev), 1400)
      setNotice(left ? `Copied ${plural(Object.keys(entries).length, 'switch', 'switches')}. ${left} left out (folders and friend data are never shared).` : `Copied ${plural(Object.keys(entries).length, 'switch', 'switches')}.`)
      break
    }
    case 'read-setup': {
      const text = el<HTMLInputElement>('setup-code')?.value ?? setupDraft
      setupDraft = text
      setupPreview = snap ? readSetup(text, snap.switches) : null
      redrawPreservingFocus()
      break
    }
    case 'cancel-setup':
      setupDraft = ''
      setupPreview = null
      redrawPreservingFocus()
      break
    case 'apply-setup': {
      if (!snap || running() || busy || !setupPreview?.ok) break
      // read again against the switches as they are now, then apply only what it still changes
      const submitted = setupDraft
      const again = readSetup(submitted, snap.switches)
      if (!again.ok || !again.changes.length) {
        setupPreview = again
        setNotice(again.ok ? 'These settings already match.' : again.error, !again.ok)
        redrawPreservingFocus()
        break
      }
      await setSwitches(again.changes.map(c => c.op), () => {
        if (setupDraft === submitted) {
          setupDraft = ''
          setupPreview = null
        }
        setNotice(`Applied ${plural(again.changes.length, 'change')}.`)
      })
      break
    }
    case 'copy-diff': {
      await navigator.clipboard.writeText(diffText())
      const prev = btn.innerHTML
      btn.innerHTML = `${icons.check}<span>Copied</span>`
      window.setTimeout(() => (btn.innerHTML = prev), 1400)
      break
    }
    case 'toggle-grouped':
      grouped = !grouped
      saveFlag(GROUPED_KEY, grouped)
      btn.setAttribute('aria-pressed', String(grouped))
      drawSwitchList()
      break
    case 'clear-log-search': {
      logSearch = ''
      const inp = el<HTMLInputElement>('log-search')
      if (inp) {
        inp.value = ''
        inp.focus()
      }
      btn.hidden = true
      redrawConsole()
      break
    }
    case 'prev-error':
      jumpError(-1)
      break
    case 'next-error':
      jumpError(1)
      break
    case 'measure-cache':
      await Promise.all([loadCache(true), loadCacheCard(true)])
      break
    case 'pc-recheck':
      // a check asked for: what it finds now is the truth, the ticks of earlier fixes go
      pcFixed.clear()
      await loadPcChecks(true)
      break
    case 'tour-again':
      openTour(btn, 'replay')
      break
    case 'tour-setup':
      openTour(btn, 'setup')
      break
    case 'shortcut-create':
    case 'shortcut-remove': {
      if (shortcutBusy) break
      shortcutBusy = true
      shortcutStatus = ''
      shortcutStatusError = false
      // The row can be redrawn while the request runs (saves/cache load): update whatever is on screen now.
      const refreshShortcutRow = (): void => {
        for (const b of document.querySelectorAll<HTMLButtonElement>('[data-action="shortcut-create"], [data-action="shortcut-remove"]')) {
          b.disabled = shortcutBusy
        }
        const status = el('shortcut-status')
        if (!status) return
        status.textContent = shortcutStatus
        status.hidden = !shortcutStatus
        status.classList.toggle('is-error', shortcutStatusError)
      }
      refreshShortcutRow()
      try {
        const raw = await invoke<unknown>(name === 'shortcut-create' ? 'create_desktop_shortcut' : 'remove_desktop_shortcut')
        if (!isShortcutOutcome(raw)) throw new Error(`Unexpected answer from the launcher: ${String(raw)}`)
        shortcutStatus = shortcutOutcomeMessage(raw)
        setNotice(shortcutStatus)
      } catch (error) {
        const message = shortcutErrorMessage(error)
        setNotice(message, true)
        shortcutStatus = notice?.text ?? message
        shortcutStatusError = true
      } finally {
        shortcutBusy = false
        refreshShortcutRow()
        if (document.activeElement === document.body) {
          el(name === 'shortcut-create' ? 'shortcut-create' : 'shortcut-remove')?.focus({ preventScroll: true })
        }
      }
      break
    }
    case 'pc-apply-all':
      if (!pendingApplyAll) {
        // the first click arms the button, the second runs the fixes
        disarmAll()
        pendingApplyAll = true
        armed = { button: btn, html: btn.innerHTML }
        btn.classList.add('is-armed')
        btn.innerHTML = `${icons.shield}<span>Sure? One prompt, click again</span>`
        armTimer = window.setTimeout(disarmAll, 3500)
        break
      }
      disarmAll()
      await pcApplyAll()
      break
    case 'all-settings':
      selectTab('switches')
      break
    case 'backup-saves': {
      // the game writes its saves while it runs: back up before or after, like put back
      if (running()) break
      btn.disabled = true
      try {
        const name = await invoke<string>('backup_saves')
        setNotice(`Saves copied to backups\\causeway-saves\\${name}`)
      } catch (error) {
        setNotice(`Could not back up: ${error}`, true)
      } finally {
        btn.disabled = running()
      }
      await loadSaves()
      break
    }
    case 'install-root':
    case 'install-game': {
      btn.disabled = true
      try {
        const picked = await pickFolder({
          directory: true,
          multiple: false,
          title: name === 'install-root' ? 'The Causeway folder (the one that holds play)' : 'The game folder',
        })
        if (typeof picked === 'string') {
          if (name === 'install-root') pickRoot = picked
          else pickGame = picked
          pickError = ''
          await probeInstall()
        }
      } finally {
        btn.disabled = false
      }
      break
    }
    case 'install-save': {
      btn.disabled = true
      try {
        // checked again in Rust; on success the launcher starts again on the picked folder
        await invoke('set_install', { root: pickRoot, game: pickGame || null })
      } catch (error) {
        pickError = String(error)
        redrawPreservingFocus()
      } finally {
        btn.disabled = false
      }
      break
    }
    case 'import-pick':
      await importPick()
      break
    case 'prune-backups': {
      if (running() || !savesInfo?.pruneableCount) break
      if (!pendingPrune) {
        disarmAll()
        pendingPrune = true
        armed = { button: btn, html: btn.innerHTML }
        btn.classList.add('is-armed')
        btn.innerHTML = `<span>Delete ${savesInfo.pruneableCount} old automatic ${plural(savesInfo.pruneableCount, 'backup', 'backups')}? Click again</span>`
        armTimer = window.setTimeout(disarmAll, 3500)
        break
      }
      disarmAll()
      btn.disabled = true
      try {
        const r = await invoke<{ deleted: string[]; freed: number; keptAuto: number }>('prune_backups')
        setNotice(
          r.deleted.length
            ? `Deleted ${plural(r.deleted.length, 'old automatic backup', 'old automatic backups')}, freed ${bytesText(r.freed)}. ${plural(r.keptAuto, 'automatic backup', 'automatic backups')} kept.`
            : 'No old automatic backups to clean.',
        )
      } catch (error) {
        setNotice(`Not cleaned: ${friendly(error)}`, true)
      }
      await loadSaves()
      break
    }
    case 'copy-backup-to': {
      btn.disabled = true
      try {
        const dest = await pickFolder({ directory: true, multiple: false, title: 'Copy the newest backup to' })
        if (typeof dest === 'string') {
          const name = await invoke<string>('copy_backup_to', { dest })
          setNotice(`Backup ${name} copied to ${dest}`)
        }
      } catch (error) {
        setNotice(`Could not copy the backup: ${error}`, true)
      } finally {
        btn.disabled = false
      }
      break
    }
    case 'changed-only':
      changedOnly = !changedOnly
      btn.setAttribute('aria-pressed', String(changedOnly))
      drawSwitchList()
      break
    case 'new-only':
      newOnly = !newOnly
      btn.setAttribute('aria-pressed', String(newOnly))
      drawSwitchList()
      break
    case 'show-dev':
      showDev = !showDev
      btn.setAttribute('aria-pressed', String(showDev))
      drawSwitchList()
      break
    case 'news-close':
      closeNews(true)
      break
    case 'news-show':
      closeNews(true)
      showNewSwitches()
      break
    case 'layer-all':
      layerAll = !layerAll
      drawNews()
      break
    case 'news-updates':
      closeNews(true)
      selectTab('updates', true)
      break
    case 'bind-key':
      if (binding === btn.dataset.name) stopBinding()
      else startBinding(btn.dataset.name ?? '')
      break
    case 'clear-search': {
      switchSearch = ''
      const inp = el<HTMLInputElement>('switch-search')
      if (inp) {
        inp.value = ''
        inp.focus()
      }
      btn.hidden = true
      drawSwitchList()
      break
    }
    case 'open-palette':
      setPaletteOpen(!paletteOpen)
      break
    case 'close-palette':
      setPaletteOpen(false)
      break
    case 'close-info':
      setInfoOpen('')
      break
    case 'palette-reset':
      setPreset(hasCustomTokenOverrides(theme) ? detectActivePreset(theme) : 'coast')
      break
    case 'palette-copy': {
      await navigator.clipboard.writeText(formatCssTokensSnippet(theme))
      const prev = btn.innerHTML
      btn.innerHTML = `${icons.check}<span>Copied</span>`
      window.clearTimeout(copyFeedbackTimer)
      copyFeedbackTimer = window.setTimeout(() => (btn.innerHTML = prev), 1600)
      break
    }
    case 'win-min':
      await getCurrentWindow().minimize()
      break
    case 'win-max':
      await getCurrentWindow().toggleMaximize()
      await syncWindowMaxState()
      break
    case 'win-close':
      await getCurrentWindow().close()
      break
    case 'toggle-autoscroll':
      autoScroll = !autoScroll
      btn.setAttribute('aria-pressed', String(autoScroll))
      if (autoScroll) {
        const out = el('log-console')
        if (out) out.scrollTop = out.scrollHeight
        const jump = el('jump-latest')
        if (jump) jump.hidden = true
      }
      break
    case 'jump-latest': {
      autoScroll = true
      el('toggle-autoscroll')?.setAttribute('aria-pressed', 'true')
      const out = el('log-console')
      if (out) out.scrollTop = out.scrollHeight
      btn.hidden = true
      break
    }
    case 'copy-logs': {
      const visible = shownLines().filter(inFilter)
      if (!visible.length) break
      await navigator.clipboard.writeText(
        visible
          .map(l => `${l.time ? l.time + ' ' : ''}${l.level === 'out' ? '' : l.level + ' '}${l.target ? l.target + ': ' : ''}${l.text}\n`)
          .join(''),
      )
      const prev = btn.innerHTML
      btn.innerHTML = `${icons.check}<span>Copied</span>`
      window.setTimeout(() => (btn.innerHTML = prev), 1400)
      break
    }
    case 'open-logs':
      await invoke('open_folder', { which: 'logs' })
      break
    case 'export-logs':
      await exportLogsZip()
      break
    case 'copy-diagnostics':
      await copyFullDiagnostics()
      break
    case 'clear-settings-code': {
      const field = el<HTMLTextAreaElement>('settings-code')
      supportDraft = ''
      resetSettingsReview()
      if (field) {
        field.value = ''
        field.focus()
      }
      break
    }
    case 'apply-settings-code':
      await applySettingsCode()
      break
    case 'copy-settings-code':
      await copySettingsCode()
      break
    case 'open-addons':
      openAddonsSection()
      break
    case 'mfg-download':
      await mfgAction('download')
      break
    case 'mfg-pick':
      await mfgAction('pick')
      break
    case 'mfg-remove':
      await mfgAction('remove')
      break
    case 'folders':
      foldersOpen = !foldersOpen
      drawFolders()
      break
    case 'rail-collapse':
      railCollapsed = !railCollapsed
      saveFlag(RAIL_KEY, railCollapsed)
      updateChrome()
      break
    case 'pick-bg':
      el<HTMLInputElement>('bg-file')?.click()
      break
    case 'remove-bg':
      removeBg()
      break
    case 'play-menu':
      setPlayMenu(!menuOpen)
      break
    case 'menu-series':
    case 'menu-intro': {
      setPlayMenu(false)
      if (running() || !snap || snap.error || starting || closing) break
      // the same start option as its row on the home: flipped, kept, then play
      if (name === 'menu-series') {
        const want = !snap.seriesS
        await apply('set_start', { seriesS: want })
        if (snap?.seriesS !== want) break
      } else {
        const want = !snap.intro
        await apply('set_start', { intro: want })
        if (snap?.intro !== want) break
      }
      await launch()
      break
    }
    case 'payload-repair': {
      if (payloadRepairing) break
      payloadRepairing = true
      redrawPreservingFocus()
      try {
        const line = await invoke<string>('payload_repair', { allowRebuild: false })
        setNotice(line)
        await reload()
      } catch (error) {
        const text = friendly(error)
        if (/pipelines have to be rebuilt/i.test(text)) promptLayerUpdate()
        else setNotice(text, true)
      } finally {
        payloadRepairing = false
        redrawPreservingFocus()
      }
      break
    }
    case 'clear-cache':
      if (!pendingClear) {
        disarmAll()
        pendingClear = true
        armed = { button: btn, html: btn.innerHTML }
        btn.classList.add('is-armed')
        btn.innerHTML = '<span>Delete the cache? Click again</span>'
        armTimer = window.setTimeout(disarmAll, 3500)
        break
      }
      disarmAll()
      try {
        const freed = await invoke<number>('clear_cache')
        storeSet(PREP_READY_KEY, null)
        storeSet(PREP_DRIVER_KEY, null)
        prepNote = prepOrigin = ''
        invalidateCounts()
        redrawPreservingFocus()
        setNotice(`Shader cache cleared (${bytesText(freed)}). The next play makes it again.`)
      } catch (error) {
        setNotice(`Not cleared: ${friendly(error)}`, true)
      }
      await loadCache(true)
      break
    case 'clear-old-caches':
    case 'clear-driver-cache': {
      const what = name
      if (pendingSecond !== what) {
        disarmAll()
        pendingSecond = what
        armed = { button: btn, html: btn.innerHTML }
        btn.classList.add('is-armed')
        btn.innerHTML = `<span>${what === 'clear-old-caches' ? 'Delete them? Click again' : 'Clear it? Click again'}</span>`
        armTimer = window.setTimeout(disarmAll, 3500)
        break
      }
      disarmAll()
      try {
        if (what === 'clear-old-caches') {
          const freed = await invoke<number>('cache_clear_old')
          setNotice(`Old caches deleted (${bytesText(freed)}).`)
        } else {
          const r = await invoke<{ bytes: number; left: number }>('driver_cache_clear')
          setNotice(`Driver cache cleared (${bytesText(r.bytes)}).${r.left ? ` ${plural(r.left, 'file')} in use stayed.` : ''}`)
        }
      } catch (error) {
        setNotice(`Not cleared: ${friendly(error)}`, true)
      }
      await loadCacheCard(true)
      break
    }
    case 'favorite-browse':
      openSwitchesSearch('')
      el('switch-search')?.focus()
      break
    case 'favorite': {
      const name = btn.dataset.name ?? ''
      if (!sw(name)) break
      favorites = toggleFavorite(favorites, name)
      storeSet(FAVORITES_KEY, JSON.stringify(favorites))
      const pinned = favorites.includes(name)
      if (tab === 'play') {
        redrawPreservingFocus()
        el('game-favorites')?.focus({ preventScroll: true })
      } else {
        btn.setAttribute('aria-pressed', String(pinned))
        btn.title = pinned ? 'Remove from Favorites' : 'Add to Favorites on Play'
        if (pinned && favorites.length === 1) gameSection = 'favorites'
      }
      break
    }
    case 'sw-open': {
      const name = btn.dataset.name ?? ''
      const open = !openRows.has(name)
      if (open) openRows.add(name)
      else openRows.delete(name)
      btn.closest('.cw-sw')?.classList.toggle('is-open', open)
      btn.setAttribute('aria-expanded', String(open))
      btn.textContent = open ? 'Less' : 'More'
      break
    }
    case 'redo-last':
    case 'undo-last':
      await stepChoices(btn.dataset.action === 'redo-last' ? 'redo' : 'undo')
      break
    case 'menu-safe':
      setPlayMenu(false)
      if (!running()) await launch('safe')
      break
    case 'menu-solo':
      setPlayMenu(false)
      if (!running()) await launch('solo')
      break
    case 'rejoin':
      if (!running()) await launch('rejoin')
      break
    case 'safe-start':
      if (!running()) await launch('safe')
      break
    case 'safe-dismiss':
      if (runs.length >= 2) storeSet(SAFE_DISMISS_KEY, `${runs[0].summary.started}|${runs[1].summary.started}`)
      drawFacts()
      break
    case 'report':
      await openReport()
      break
    case 'report-copy': {
      const text = el('report-text')?.textContent ?? ''
      try {
        await navigator.clipboard.writeText(text)
        btn.innerHTML = `${icons.check}<span>Copied</span>`
        setNotice('Support report copied. Paste it where you ask for help.')
      } catch {
        setNotice('Could not copy. Select the text and copy it instead.', true)
      }
      break
    }
    case 'sheet-close':
      closeSheet()
      break
    case 'sheet-ok':
      closeSheet('ok')
      break
    case 'foreign-keep':
      closeSheet('foreign-keep')
      break
    case 'foreign-move':
      closeSheet('foreign-move')
      break
    case 'prep-now':
      if (!running() && !prep && !layerBusyNow()) {
        const r = await runPrepare('button', null)
        setNotice(prepNote, r === 'failed')
        redrawPreservingFocus()
      }
      break
    case 'prep-minimize':
      if (prep) {
        prep.compact = true
        drawPrep()
      }
      break
    case 'prep-expand':
      if (prep) {
        prep.compact = false
        drawPrep()
      }
      break
    case 'prep-keep':
      // the safe choice: the dock stays and the prepare goes on
      break
    // crash advice (src/advice.ts): each button runs what its own page would
    case 'advice-safe-start':
      if (!running()) await launch('safe')
      break
    case 'advice-open-setup':
      selectTab('setup', true)
      break
    case 'advice-prepare':
      if (!running() && !prep && !layerBusyNow()) {
        const r = await runPrepare('button', null)
        setNotice(prepNote, r === 'failed')
        redrawPreservingFocus()
      }
      break
    case 'advice-driver': {
      const key = pcChecks?.find(c => c.id === 'driver')?.link ?? driverPage(runs.map(r => r.summary.gpu).find(Boolean) ?? '')
      if (key) await openPage(key)
      else selectTab('setup', true)
      break
    }
    case 'driver-page':
      await openPage(btn.dataset.key ?? '')
      break
    case 'prep-cancel':
      if (prep) {
        prep.cancelled = true
        drawPrep()
        await invoke('precompile_cancel').catch(() => undefined)
      }
      break
    case 'news-reopen': {
      // The full changelog lives on its own page; do not cover Play with an overlay.
      selectTab('updates')
      break
    }
    case 'invite-partner': {
      const p = lastPartner()
      if (!p || !coopInvite) break
      try {
        await navigator.clipboard.writeText(`causeway://join/${encodeURIComponent(coopInvite)}`)
        setNotice(`Join link copied. Send it to ${p.nick}: it opens Causeway and sets join.`)
      } catch {
        setNotice('Could not copy the link.', true)
      }
      break
    }
    case 'join-friend': {
      const r = await joinFriend(btn.dataset.code ?? '')
      setNotice(r.text, !r.ok)
      break
    }
    case 'menu-backup':
      setPlayMenu(false)
      if (!running()) await runAction('backup-saves', btn)
      break
    case 'menu-log':
      setPlayMenu(false)
      selectTab('console')
      break
    case 'menu-close':
      if (running() && !closing) {
        // the second click closes: the menu goes away with it
        if (closeArmed) setPlayMenu(false, true)
        await closeGame()
      }
      break
    case 'open-play':
      await invoke('open_folder', { which: 'play' })
      break
  }
}

async function onSegment(key: string, val: string): Promise<void> {
  if (key === 'fps') {
    await apply('set_frame_rate', { fps: Number(val) })
  } else if (key === 'series') {
    await apply('set_start', { seriesS: val === 's' })
  } else if (key === 'shaders') {
    // only a set the picker offers: a line of the script or a folder the backend found
    if (shaderOpts().some(o => o.val === val)) {
      await setSwitches([{ name: SHADER_SWITCH, on: true, val }])
    }
  } else if (key === 'input') {
    const changes = inputChanges(val, !!sw('LARP_CONTROLS'))
    if (changes.length) await setSwitches(changes)
  } else if (key === 'coop') {
    await setCoop(val)
  } else if (key === 'prep') {
    storeSet(PREP_MODE_KEY, readPrepMode(val))
    redrawPreservingFocus()
  } else if (key === 'val:LARP_FRAME_WARP') {
    await setSwitches([val === 'on' ? { name: 'LARP_FRAME_WARP', on: true, val: '"on"' } : { name: 'LARP_FRAME_WARP', on: false }])
  } else if (key.startsWith('val:')) {
    const row = VALUE_ROWS.find(r => `val:${r.name}` === key)
    if (!row) return
    if (row.pills.some(([v]) => v === val)) await setSwitches([{ name: row.name, on: true, val: `"${val}"` }])
    else if (row.unset[0] === val) await setSwitches([{ name: row.name, on: false }])
  } else if (key === 'fg' && (val === 'streamline' || val === 'ngx')) {
    await chooseFramePath(val)
  }
}

async function onPack(which: string, on: boolean): Promise<void> {
  if (which === 'extras') {
    await setSwitches(EXTRAS.filter(n => sw(n)).map(name => ({ name, on })))
    return
  }
  const pack = variant('LARP_SHADER_REPLACE', isPack)
  if (!pack) return
  if (on) {
    await setSwitches([{ name: 'LARP_SHADER_REPLACE', on: true, val: pack }])
  } else {
    const other = sw('LARP_SHADER_REPLACE')?.lines.find(l => !isPack(l.val))
    await setSwitches([other ? { name: 'LARP_SHADER_REPLACE', on: true, val: other.val } : { name: 'LARP_SHADER_REPLACE', on: false }])
  }
}

let logSearchTimer: number | undefined

async function refreshAll(): Promise<void> {
  try {
    await reload()
  } catch (error) {
    setNotice(error, true)
  }
  redrawPreservingFocus()
  void loadRuns()
  if (mode === 'advanced' && tab === 'profiles') void loadDiff()
}

function wireEvents(): void {
  const backdrop = el('command-backdrop')
  backdrop?.addEventListener('click', event => {
    if (event.target === backdrop) closeCommand()
  })
  const results = el('command-results')
  results?.addEventListener('click', event => {
    const b = (event.target as HTMLElement).closest<HTMLButtonElement>('[data-command-index]')
    if (!b) return
    event.stopPropagation()
    commandSel = Number(b.dataset.commandIndex)
    runSelectedCommand()
  })
  results?.addEventListener('mousemove', event => {
    const b = (event.target as HTMLElement).closest<HTMLButtonElement>('[data-command-index]')
    if (!b) return
    selectCommand(Number(b.dataset.commandIndex), false)
  })
  app.addEventListener('click', async event => {
    const target = event.target as HTMLElement
    if (target.closest('.controller-test, .f10-editor')) return
    const chart = target.closest<HTMLElement>('button[data-health-view]')
    if (chart) {
      changeTimeline(chart, chart.dataset.healthView ?? '', lookupHealth)
      return
    }
    const jump = target.closest<HTMLElement>('[data-health-jump]')
    if (jump) {
      const range = jump.closest('[data-summary]')?.querySelector<HTMLInputElement>('[data-health-range]')
      if (range) {
        range.value = jump.dataset.healthJump ?? '0'
        if (jump.dataset.jumpView) changeTimeline(jump, jump.dataset.jumpView, lookupHealth)
        scrubHealth(range, lookupHealth)
        range.focus({ preventScroll: true })
      }
      return
    }
    if (target.id === 'drawer-backdrop') {
      if (infoName) setInfoOpen('')
      if (paletteOpen) setPaletteOpen(false)
      return
    }
    const button = target.closest<HTMLButtonElement>('button')
    if (!button || button.disabled) return
    const d = button.dataset
    if (d.tour) {
      tourClick(d.tour, Number(d.step))
      return
    }
    try {
      if (achievementsClick(button)) {
        drawAchievements()
      } else if (d.info) {
        infoReturn = button
        setInfoOpen(d.info)
      } else if (d.uiScale) {
        writeUiScale(d.uiScale)
        for (const b of document.querySelectorAll<HTMLButtonElement>('[data-ui-scale]')) {
          b.setAttribute('aria-pressed', String(b.dataset.uiScale === d.uiScale))
        }
        await applyUiScale()
      } else if (d.tab) {
        selectTab(d.tab as Tab)
      } else if (d.mode) {
        setMode(d.mode as Mode)
      } else if (d.pill) {
        const s = sw(d.pill)
        const ctl = s ? featureOf(s).control : undefined
        const want = button.getAttribute('aria-pressed') !== 'true'
        if (ctl?.kind === 'bool') await setSwitches([boolOp(d.pill, ctl, want)])
        else await setSwitches([{ name: d.pill, on: want }])
      } else if (d.hwPreset) {
        await applyHardwarePreset(d.hwPreset)
      } else if (d.hwPick) {
        await reviewHardwarePreset(d.hwPick)
      } else if (d.hwApply) {
        await applyHardwarePreset(d.hwApply)
      } else if (d.profileApply) {
        await useProfile(d.profileApply)
      } else if (d.profileOnce) {
        const r = profileReview
        if (!r || r.request.name !== d.profileOnce || !canTry(snap, r, running() || starting || busy)) {
          setNotice('Review the current profile again before playing.', true)
        } else {
          await launch('normal', r.request)
        }
      } else if (d.profileDetails) {
        await showProfile(d.profileDetails)
      } else if (d.profileRename) {
        editProfile(d.profileRename, 'rename')
      } else if (d.profileDuplicate) {
        editProfile(d.profileDuplicate, 'duplicate')
      } else if (d.profileCancel) {
        editProfile(d.profileCancel)
      } else if (d.profileConfirm) {
        await manageProfile(d.profileConfirm)
      } else if (d.profileSave) {
        const r = profileReview
        if (snap && r?.request.name === d.profileSave && stillCurrent(snap, r) &&
            profileGuard(button, 'update:' + d.profileSave, 'Replace profile?')) {
          await apply('save_profile', {
            name: r.request.name, expected: r.request.expected, revision: r.request.revision,
            frameRate: rememberCap && validProfileCap(snap.frameRate) ? snap.frameRate : null,
          }, () => setNotice('Updated ' + r.request.name + '.'))
        }
      } else if (d.profileDelete) {
        if (profileGuard(button, 'delete:' + d.profileDelete, 'Delete?')) await manageProfile(d.profileDelete, true)
      } else if (d.profileIdea) {
        profileDraft = d.profileIdea
        const input = el<HTMLInputElement>('profile-name')
        if (input) {
          input.value = profileDraft
          input.focus()
        }
      } else if (d.group) {
        if (closedGroups.has(d.group)) closedGroups.delete(d.group)
        else closedGroups.add(d.group)
        drawSwitchList()
      } else if (d.action) {
        await runAction(d.action, button)
      } else if (d.featPick && d.val !== undefined) {
        if (button.getAttribute('aria-pressed') !== 'true') await setFeature(d.featPick, { pick: Number(d.val) })
      } else if (d.seg && d.val !== undefined) {
        if (button.getAttribute('aria-pressed') !== 'true') await onSegment(d.seg, d.val)
      } else if (d.reset) {
        await apply('reset_switch', { name: d.reset })
      } else if (d.import) {
        if (pendingSecond !== `import:${d.import}`) {
          disarmAll()
          pendingSecond = `import:${d.import}`
          armed = { button, html: button.innerHTML }
          button.classList.add('is-armed')
          const older = importSlots?.find(sl => sl.selection === d.import)?.local?.older
          button.innerHTML = `${icons.copy}<span>${older ? 'Back up and replace newer save?' : 'Back up mine and import?'} Click again</span>`
          armTimer = window.setTimeout(disarmAll, 3500)
          return
        }
        const selection = d.import
        disarmAll()
        await importSlot(selection)
      } else if (d.deleteBackup) {
        if (pendingDeleteBackup !== d.deleteBackup) {
          disarmAll()
          pendingDeleteBackup = d.deleteBackup
          armed = { button, html: button.innerHTML }
          button.classList.add('is-armed')
          button.innerHTML = '<span>Sure?</span>'
          armTimer = window.setTimeout(disarmAll, 3500)
          return
        }
        const name = d.deleteBackup
        disarmAll()
        try {
          const freed = await invoke<number>('delete_backup', { name })
          setNotice(`Deleted ${backupWhen(name)} (${bytesText(freed)} freed).`)
        } catch (error) {
          setNotice(`Not deleted: ${friendly(error)}`, true)
        }
        await loadSaves()
      } else if (d.restore) {
        if (pendingRestore !== d.restore) {
          disarmAll()
          pendingRestore = d.restore
          armed = { button, html: button.innerHTML }
          button.classList.add('is-armed')
          button.innerHTML = `${icons.revert}<span>Sure? Click again</span>`
          armTimer = window.setTimeout(disarmAll, 3500)
          return
        }
        const name = d.restore
        disarmAll()
        try {
          const kept = await invoke<string>('restore_saves', { name })
          setNotice(`Saves put back from ${backupWhen(name)}. The ones you had are kept as ${kept}.`)
        } catch (error) {
          setNotice(`Not put back: ${friendly(error)}`, true)
        }
        await loadSaves()
      } else if (d.rollback) {
        if (pendingRollback !== d.rollback) {
          disarmAll()
          pendingRollback = d.rollback
          armed = { button, html: button.innerHTML }
          button.classList.add('is-armed')
          button.innerHTML = `${icons.revert}<span>Sure? Click again</span>`
          armTimer = window.setTimeout(disarmAll, 3500)
          return
        }
        disarmAll()
        await invoke('rollback', { path: d.rollback })
        if (d.prevBuild) storeSet(BUILD_BEFORE_KEY, d.prevBuild)
        if (d.backMine) storeSet(BUILD_BEFORE_KEY, null)
        setNotice('Rollback started in its own window. The build name follows when it is done.')
      } else if (d.open) {
        await invoke('open_folder', { which: d.open })
      } else if (d.pcFix) {
        await pcFix(d.pcFix)
      } else if (d.logFilter) {
        logFilter = d.logFilter as LogFilter
        for (const b of document.querySelectorAll<HTMLButtonElement>('[data-log-filter]')) {
          b.setAttribute('aria-pressed', String(b.dataset.logFilter === logFilter))
        }
        appendConsole(shownLines(), true)
      } else if (d.preset) {
        setPreset(d.preset as PresetId)
      }
    } catch (error) {
      setNotice(error, true)
    }
  })

  // the play menu closes on a click anywhere else, and when the window changes size
  document.addEventListener(
    'pointerdown',
    event => {
      if (menuOpen && !(event.target instanceof Element && event.target.closest('#play-menu, #play-more'))) setPlayMenu(false)
    },
    true,
  )
  window.addEventListener('resize', () => {
    if (menuOpen) setPlayMenu(false)
  })

  app.addEventListener('change', event => {
    const t = event.target as HTMLInputElement | HTMLSelectElement
    const d = t.dataset
    const checked = (t as HTMLInputElement).checked
    if (t.id === 'graphics-source' && filesPanel) {
      filesPanel.source = t.value
      const exportBtn = document.querySelector<HTMLButtonElement>('[data-action="graphics-export"]')
      if (exportBtn) exportBtn.disabled = false
      return
    }
    if (t.id === 'graphics-open' && t instanceof HTMLInputElement) {
      const file = t.files?.[0]
      t.value = ''
      if (file && !busy) void reviewGraphics(file)
      return
    }
    if (t.hasAttribute('data-profile-picker')) {
      const name = t.value
      t.value = snap?.profiles.find(p => p.active)?.name ?? ''
      if (!busy && !starting) void useProfile(name)
      return
    }
    if (t.hasAttribute('data-ini-row') || t.hasAttribute('data-ini-all')) return selectIniRows(t as HTMLInputElement)
    if (t.hasAttribute('data-frame-pair')) {
      const pair = currentPairs().find(p => p.id === t.value)
      if (!snap || !pair || running() || starting || busy) return
      void apply('set_switches', {
        expected: snap.reviewKey, frameCap: { expected: snap.frameRate, fps: pair.base },
        ops: [{ name: 'LARP_FRAME_GENERATION', on: true, val: '"' + pair.mult + '"' }],
      }, () => setNotice(`Set a ${pair.base} FPS base cap and ${pair.mult}× generation for the next run. Undo restores both.`))
      return
    }
    if (t.hasAttribute('data-ds-num')) {
      const name = t.dataset.dsNum!
      if (!sw(name) || running() || starting || busy) return
      const min = Number((t as HTMLInputElement).min || '0')
      const max = Number((t as HTMLInputElement).max || '255')
      const val = Math.round(Math.min(max, Math.max(min, Number(t.value) || 0)))
      void setSwitches([{ name, on: true, val: quote(String(val)) }])
      return
    }
    if (t.hasAttribute('data-ds-bool')) {
      const name = t.dataset.dsBool!
      if (!sw(name) || running() || starting || busy) return
      const inv = t.dataset.dsInv === '1'
      const op = inv
        ? (checked ? { name, on: false } : { name, on: true, val: '"0"' })
        : (checked ? { name, on: true, val: '"1"' } : { name, on: false })
      void setSwitches([op])
      return
    }
    if (t.hasAttribute('data-render-scale')) {
      const v = t.value
      if (!sw('LARP_UPSCALER_SCALE') || running() || starting || busy || (v && !scaleModes.some(m => m.value === v))) return
      void setSwitches([{ name: 'LARP_UPSCALER_SCALE', on: !!v, val: v ? quote(v) : undefined }])
      return
    }
    if (t.hasAttribute('data-display-mode')) {
      const val = t.value
      if (!sw('LARP_RESOLUTION') || running() || starting || (val && !displayModes().includes(val))) return
      void setSwitches([val ? { name: 'LARP_RESOLUTION', on: true, val: '"' + val + '"' } : { name: 'LARP_RESOLUTION', on: false }])
      return
    }
    if (d.compare === 'baseline' || d.compare === 'candidate') {
      changeComparison(d.compare, t.value)
      return
    }
    const ach = achievementsChange(t)
    if (ach.handled) {
      if (ach.error) setNotice(ach.error, true)
      drawAchievements()
      return
    }
    if (d.pref) {
      const key = { notify: NOTIFY_KEY, sounds: SOUNDS_KEY, tray: TRAY_KEY, motion: MOTION_KEY, couch: COUCH_KEY, quietGame: QUIET_GAME_KEY }[d.pref]
      if (key) storeSet(key, checked ? '1' : '0')
      if (d.pref === 'quietGame') syncGameFocus()
      if (d.pref === 'motion' || d.pref === 'couch') applyMotion()
      return
    }
    if (t.id === 'bg-file') {
      const file = (t as HTMLInputElement).files?.[0]
      t.value = ''
      if (file) void pickBg(file)
    } else if (t.id === 'bg-scrim') {
      try {
        localStorage.setItem(BG_SCRIM_KEY, String(bgScrim))
      } catch {
        // the choice lasts for this session
      }
    } else if (t.id === 'run-pick') {
      void selectRun(t.value)
    } else if (d.mp === 'on') {
      if (!running()) void setMultiplayer(checked)
    } else if (t.id === 'coop-code') {
      void setCoopCode(t.value, true)
    } else if (d.easy === 'weather') {
      void setSwitches(['LARP_WEATHER_FIX', 'LARP_RAIN_FIX'].filter(n => sw(n)).map(name => ({ name, on: checked })))
    } else if (d.action === 'set-backup-keep') {
      void setBackupKeep(Number(t.value))
    } else if (t.id === 'remember-profile-cap') {
      rememberCap = checked
      redrawPreservingFocus()
    } else if (d.feat) {
      void setFeature(d.feat, { checked })
    } else if (d.featSelect) {
      void setFeature(d.featSelect, { pick: Number(t.value) })
    } else if (d.featNum || d.featText) {
      void setFeature((d.featNum ?? d.featText)!, { text: t.value })
    } else if (d.promptMode) {
      const ops = promptChanges(t.value, !!sw('LARP_KEY_PROMPTS'))
      if (ops.length && sw('LARP_PROMPTS') && !running() && !starting) void setSwitches(ops)
    } else if (d.shaderPick) {
      void onSegment('shaders', t.value)
    } else if (d.quick || d.sw) {
      void setSwitches([{ name: (d.quick ?? d.sw)!, on: checked }])
    } else if (d.pack) {
      void onPack(d.pack, checked)
    } else if (d.start) {
      void apply('set_start', d.start === 'seriesS' ? { seriesS: checked } : { intro: checked })
    } else if (d.variant) {
      void setSwitches([{ name: d.variant, on: true, val: t.value }])
    } else if (d.value) {
      const v = quote(t.value)
      void setSwitches([{ name: d.value, on: true, val: v }]).then(() => drawSwitchList())
    } else if (d.swatchHex && !isValidHex(t.value)) {
      t.value = resolveEffectiveTokens(theme)[d.swatchHex]
      t.removeAttribute('aria-invalid')
    }
  })

  app.addEventListener('contextmenu', event => {
    const b = (event.target as HTMLElement).closest<HTMLElement>('[data-pill], [data-seg^="val:"]')
    const name = b?.dataset.pill ?? b?.dataset.seg?.slice(4)
    if (!b || !name || !sw(name)) return
    event.preventDefault()
    infoReturn = b
    setInfoOpen(name)
  })

  app.addEventListener('keydown', event => {
    if (reviewingF10 || testingPad) return
    const t = event.target as HTMLInputElement
    if (event.key === 'Enter' && !event.isComposing && t.hasAttribute('data-session-label')) {
      event.preventDefault()
      t.closest('[data-session-id]')?.querySelector<HTMLButtonElement>('[data-action="session-label"]')?.click()
      return
    }
    if (event.key === 'Enter' && t.type === 'text' && (t.dataset?.value || t.dataset?.featNum || t.dataset?.featText)) t.blur()
    if (t.id === 'graphics-name' && !event.isComposing && ['Enter', 'Escape'].includes(event.key)) {
      event.preventDefault()
      event.stopPropagation()
      const what = event.key === 'Enter' ? 'graphics-save' : 'graphics-back'
      document.querySelector<HTMLButtonElement>('[data-action="' + what + '"]')?.click()
      return
    }
    if (t.id === 'profile-edit' && !event.isComposing && ['Escape', 'Enter'].includes(event.key)) {
      event.preventDefault()
      event.stopPropagation()
      const selector = event.key === 'Enter' ? '[data-profile-confirm]' : '[data-profile-cancel]'
      el('profile-review')?.querySelector<HTMLButtonElement>(selector)?.click()
      return
    }
    if (event.key === 'Enter' && !event.isComposing && t.id === 'profile-name') {
      const save = document.querySelector<HTMLButtonElement>('[data-action="save-profile"]')
      if (save) void runAction('save-profile', save)
    }
  })

  app.addEventListener('input', event => {
    const t = event.target as HTMLInputElement
    if (t.hasAttribute('data-session-label')) {
      const id = t.closest<HTMLElement>('[data-session-id]')?.dataset.sessionId
      if (id) sessionDrafts.set(id, t.value)
      return
    }
    if (t.hasAttribute('data-health-range')) {
      scrubHealth(t, lookupHealth)
      return
    }
    if (t.id === 'command-input') {
      commandQuery = t.value
      commandSel = 0
      drawCommandResults()
    } else if (t.id === 'switch-search') {
      switchSearch = t.value
      const clear = document.querySelector<HTMLButtonElement>('.search-clear')
      if (clear) clear.hidden = !switchSearch
      drawSwitchList(true)
    } else if (t.id === 'log-search') {
      logSearch = t.value
      const clear = document.querySelector<HTMLButtonElement>('[data-action="clear-log-search"]')
      if (clear) clear.hidden = !logSearch
      window.clearTimeout(logSearchTimer)
      logSearchTimer = window.setTimeout(redrawConsole, 140)
    } else if (t.id === 'bg-scrim') {
      bgScrim = Number(t.value)
      applyBgScrim()
      const out = el('bg-scrim-out')
      if (out) out.textContent = `${bgScrim}%`
    } else if (t.id === 'crash-code') {
      const out = el('crash-answer')
      if (out) out.textContent = crashLookup(t.value)
    } else if (t.id === 'profile-name') {
      profileDraft = t.value
    } else if (t.id === 'graphics-name' && filesPanel) {
      filesPanel.name = t.value
    } else if (t.id === 'profile-edit' && profileReview?.edit) {
      profileReview.edit.draft = t.value
    } else if (t.id === 'settings-code') {
      supportDraft = t.value
      resetSettingsReview()
    } else if (t.id === 'setup-code') {
      setupDraft = t.value
      // Never let a different, unreviewed code inherit the Apply button.
      if (setupPreview) {
        setupPreview = null
        redrawPreservingFocus()
      }
    } else if (t.id === 'coop-code') {
      coopDraft = t.value
      ++coopRevision
      coopUncommitted = !hasSavedInvite()
      if (t.value.trim() && !coopJoinCheck(t.value).ok) t.setAttribute('aria-invalid', 'true')
      else t.removeAttribute('aria-invalid')
    } else if (t.type === 'range' && t.dataset.featNum) {
      // the readout follows the slider; the choice is stored when it is let go
      const out = document.querySelector<HTMLElement>(`[data-out="${CSS.escape(t.dataset.featNum)}"]`)
      if (out) out.textContent = `${t.value} ${out.dataset.unit ?? ''}`
    } else if (t.dataset.swatchPicker) {
      const key = t.dataset.swatchPicker
      applyTokenColorChange(key, t.value, (CORE_TOKEN_KEYS as readonly string[]).includes(key))
    } else if (t.dataset.swatchHex) {
      const key = t.dataset.swatchHex
      if (isValidHex(t.value)) applyTokenColorChange(key, t.value, (CORE_TOKEN_KEYS as readonly string[]).includes(key))
      else t.setAttribute('aria-invalid', 'true')
    }
  })

  app.addEventListener(
    'toggle',
    event => {
      const t = event.target as HTMLElement
      if (t.id === 'palette-tokens-disclosure') tokensOpen = (t as HTMLDetailsElement).open
    },
    true,
  )

  document.addEventListener(
    'keydown',
    event => {
      if (reviewingF10 || testingPad) return
      if (tourIndex >= 0 && tourKey(event)) return
      if (commandOpen) {
        if (event.isComposing) return
        if (event.key === 'Escape') {
          event.preventDefault()
          closeCommand()
          return
        }
        if (isPaletteShortcut(event)) {
          event.preventDefault()
          closeCommand()
          return
        }
        if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
          event.preventDefault()
          selectCommand(moveSelection(commandSel, event.key === 'ArrowDown' ? 1 : -1, commandDrawn.length), true)
          return
        }
        if (event.key === 'Home' || event.key === 'End') {
          event.preventDefault()
          selectCommand(event.key === 'Home' ? 0 : commandDrawn.length - 1, true)
          return
        }
        if (event.key === 'Tab') {
          event.preventDefault()
          const closeBtn = document.querySelector<HTMLButtonElement>('[data-action="command-close"]')
          const input = el('command-input')
          if (document.activeElement === closeBtn) input?.focus()
          else closeBtn?.focus()
          return
        }
        if (event.key === 'Enter' && (event.target as HTMLElement).id === 'command-input') {
          event.preventDefault()
          runSelectedCommand()
          return
        }
        // Leave native editing shortcuts available in the search field, including paste.
        const edit = (event.target as HTMLElement).id === 'command-input'
          && ['a', 'c', 'v', 'x', 'y', 'z', 'arrowleft', 'arrowright', 'backspace', 'delete'].includes(event.key.toLowerCase())
        if (event.key === 'F5' || ((event.ctrlKey || event.metaKey) && !edit)) event.preventDefault()
        return
      }
      if (menuOpen) {
        if (event.key === 'Escape') {
          event.preventDefault()
          event.stopPropagation()
          setPlayMenu(false, true)
          return
        }
        if (event.key === 'Tab') {
          setPlayMenu(false)
        } else if (['ArrowDown', 'ArrowUp', 'Home', 'End'].includes(event.key)) {
          event.preventDefault()
          const items = menuItems()
          const i = items.indexOf(document.activeElement as HTMLButtonElement)
          const down = event.key === 'ArrowDown'
          const n = event.key === 'Home' ? 0
            : event.key === 'End' ? items.length - 1
            : i < 0 ? (down ? 0 : items.length - 1)
            : (i + (down ? 1 : -1) + items.length) % items.length
          items[n]?.focus()
          return
        }
      } else if (event.key === 'ArrowDown' && (event.target as HTMLElement).id === 'play-more') {
        event.preventDefault()
        setPlayMenu(true)
        return
      }
      if (event.key === 'Escape' && !el('cw-sheet')?.hidden) {
        event.preventDefault()
        closeSheet()
        return
      }
      if (event.key === 'Escape' && news && el('news-sheet')?.contains(document.activeElement)) {
        event.preventDefault()
        closeNews(true)
        return
      }
      if (event.key === 'Escape' && infoName) {
        event.preventDefault()
        setInfoOpen('')
        return
      }
      if (event.key === 'Escape' && paletteOpen) {
        event.preventDefault()
        setPaletteOpen(false)
        return
      }
      if (event.key === 'Escape' && news) {
        event.preventDefault()
        closeNews(true)
        return
      }
      const ctrl = event.ctrlKey || event.metaKey
      const key = event.key.toLowerCase()
      if (ctrl && !event.altKey && !event.isComposing && !event.defaultPrevented && (key === 'z' || key === 'y')
        && !paletteOpen && !sheetAnswer && !news && !commandOpen && !menuOpen && !infoName
        && !binding && tourIndex < 0 && !testingPad && !document.querySelector('dialog[open]')
        && !isTypingTarget(event.target as HTMLInputElement)
        && !running() && !starting && !prep && !preparing && !busy) {
        const direction = key === 'y' || event.shiftKey ? 'redo' : 'undo'
        if (choices.next(direction)) {
          event.preventDefault()
          if (!event.repeat) void stepChoices(direction)
          return
        }
      }
      if (event.key === 'Escape') {
        const t = event.target as HTMLInputElement
        if (t.id === 'switch-search' && switchSearch) {
          document.querySelector<HTMLButtonElement>('[data-action="clear-search"]')?.click()
          event.preventDefault()
        } else if (t.id === 'log-search' && logSearch) {
          document.querySelector<HTMLButtonElement>('[data-action="clear-log-search"]')?.click()
          event.preventDefault()
        }
        return
      }
      if (isPaletteShortcut(event)) {
        event.preventDefault()
        openCommand()
        return
      }
      if (ctrl && key === 'f') {
        event.preventDefault()
        if (mode !== 'advanced' || tab !== 'console') selectTab('console')
        el<HTMLInputElement>('log-search')?.focus()
        return
      }
      if (ctrl && key === 'm') {
        event.preventDefault()
        setMode(mode === 'easy' ? 'advanced' : 'easy')
        return
      }
      if (ctrl && /^[1-6]$/.test(event.key)) {
        event.preventDefault()
        selectTab(TABS[Number(event.key) - 1].id)
        return
      }
      if (event.key === 'F5') {
        event.preventDefault()
        void refreshAll()
        return
      }
      if (event.key === 'F8' && mode === 'advanced' && tab === 'console') {
        event.preventDefault()
        jumpError(event.shiftKey ? -1 : 1)
        return
      }
      if (!(event.target instanceof HTMLElement) || !event.target.closest('.rail-nav[role="tablist"]')) return
      const ids = TABS.map(t => t.id)
      const i = ids.indexOf(tab)
      switch (event.key) {
        case 'ArrowUp':
        case 'ArrowLeft':
          selectTab(ids[(i + ids.length - 1) % ids.length], true)
          break
        case 'ArrowDown':
        case 'ArrowRight':
          selectTab(ids[(i + 1) % ids.length], true)
          break
        case 'Home':
          selectTab(ids[0], true)
          break
        case 'End':
          selectTab(ids[ids.length - 1], true)
          break
        default:
          return
      }
      event.preventDefault()
    },
    true,
  )

  document.addEventListener('visibilitychange', () => {
    syncGameFocus()
    refreshCounts()
  })
  window.addEventListener('blur', () => syncGameFocus(false))
  window.addEventListener('focus', () => {
    syncGameFocus(true)
    void reload()
      .then(() => redrawPreservingFocus())
      .catch(error => setNotice(error, true))
    void loadRuns()
  })
  window.setInterval(() => void pollStatus(), 2000)
  window.setInterval(() => {
    const t = el('live-time')
    if (t) t.textContent = liveTimeText()
  }, 15000)
  startGamepad()
  window.setInterval(() => void pollLog(), 1000)
}

/* ============================================================================
 * shell
 * ============================================================================ */

async function syncWindowMaxState(): Promise<void> {
  try {
    const maximized = await getCurrentWindow().isMaximized()
    el('app-frame')?.classList.toggle('is-maximized', maximized)
    const btn = el<HTMLButtonElement>('win-max-btn')
    if (btn) {
      btn.innerHTML = maximized ? icons.winRestore : icons.winMax
      btn.setAttribute('aria-label', maximized ? 'Restore window' : 'Maximize window')
      btn.title = maximized ? 'Restore' : 'Maximize'
    }
  } catch {
    // outside a tauri window
  }
}

/** the folders menu of the rail: [open_folder which, label, tooltip, icon] */
const FOLDERS: [string, string, string, string][] = [
  ['play', 'Play folder', 'Open the play folder', icons.folder],
  ['logs', 'Logs', 'Open play\\logs', icons.console],
  ['backups', 'Save backups', 'Open the folder with the save copies', icons.copy],
  ['cache', 'Shader cache', 'Open the shader cache folder', icons.stack],
]

function navItemHtml(t: { id: Tab; label: string; icon: string }): string {
  return `
              <button type="button" class="nav-item" id="tab-${t.id}" aria-label="${esc(t.label)}" title="${esc(t.label)}" role="tab" data-tab="${t.id}" aria-controls="pane" aria-selected="${t.id === tab}">
                ${t.icon}
                <span class="nav-label">${t.label}</span>
                <span class="nav-meta">
                  ${t.id === 'switches' ? '<span class="nav-pill" id="nav-badge-switches" title="Changed from usual" hidden>0</span>' : ''}
                  ${t.id === 'setup' ? '<span class="nav-pill" id="nav-badge-setup" hidden>0</span>' : ''}
                  ${t.id === 'console' ? '<span class="dot live" id="nav-dot-console" hidden></span>' : ''}
                </span>
              </button>`
}

function drawFolders(): void {
  const btn = el('folders-btn')
  const list = el('folders-list')
  if (btn) btn.setAttribute('aria-expanded', String(foldersOpen))
  if (list) list.hidden = !foldersOpen
}

/** the footer play shows only while the big one is out of view: scrolled away, or on another page */
function watchHeroPlay(): void {
  const hero = document.querySelector('.cw-hero-play')
  const frame = el('app-frame')
  if (!hero || !frame || typeof IntersectionObserver === 'undefined') return
  new IntersectionObserver(entries => {
    for (const e of entries) frame.classList.toggle('hero-visible', e.isIntersecting)
  }, { root: el('canvas'), threshold: 0.6 }).observe(hero)
}

function mountShell(): void {
  app.innerHTML = `
    <div class="app-frame mode-${mode}${railCollapsed ? ' rail-collapsed' : ''}" id="app-frame">
      <div class="titlebar" data-tauri-drag-region>
        <div class="win-controls" aria-label="Window controls">
          <button type="button" class="win-btn" data-action="win-min" title="Minimize" aria-label="Minimize window">${icons.winMin}</button>
          <button type="button" class="win-btn" id="win-max-btn" data-action="win-max" title="Maximize" aria-label="Maximize window">${icons.winMax}</button>
          <button type="button" class="win-btn close" data-action="win-close" title="Close" aria-label="Close window">${icons.winClose}</button>
        </div>
      </div>

      <div class="shell">
        <canvas class="cw-bg" id="cw-bg" aria-hidden="true"></canvas>
        <aside class="rail" aria-label="Navigation">
          <div class="wordmark" data-tauri-drag-region aria-label="Causeway">
            <span class="wordmark-name" data-tauri-drag-region>Causeway</span>
            ${icons.causeway}
          </div>
          <nav class="rail-nav" role="tablist" aria-orientation="vertical" aria-label="Pages">
            ${TABS.filter(t => EASY_TABS.includes(t.id)).map(navItemHtml).join('')}
            <div class="cw-nav-sep" role="presentation"><span>More</span></div>
            ${TABS.filter(t => !EASY_TABS.includes(t.id)).map(navItemHtml).join('')}
          </nav>
          <div class="cw-folders">
            <button type="button" class="nav-item cw-folders-btn" id="folders-btn" data-action="folders" aria-expanded="${foldersOpen}" aria-controls="folders-list" title="Open a folder">
              ${icons.folder}
              <span class="nav-label">Folders</span>
              <span class="nav-meta cw-folders-chevron">${icons.chevron}</span>
            </button>
            <div class="cw-folders-list" id="folders-list" role="group" aria-label="Folders"${foldersOpen ? '' : ' hidden'}>
              ${FOLDERS.map(
                ([which, label, tip, icon]) =>
                  `<button type="button" class="cw-shortcut" data-open="${which}" title="${tip}" aria-label="${label}">${icon}<span>${label}</span></button>`,
              ).join('')}
            </div>
          </div>
          <div class="gc-rail-gpu" id="rail-gpu-badge" hidden><span class="gc-rail-gpu-dot" aria-hidden="true"></span><span class="gc-rail-gpu-text"></span></div>
          <div class="rail-footer cw-rail-foot">
            <button type="button" class="cw-foot-link" data-action="older-builds" title="About Causeway, in settings"><span id="rail-ver">Causeway</span> · About</button>
            <button type="button" class="cw-foot-link cw-collapse" id="rail-collapse" data-action="rail-collapse" aria-pressed="${railCollapsed}">${icons.collapse}<span>Collapse</span></button>
          </div>
        </aside>

        <div class="workspace">
          <main class="canvas" id="canvas">
            <div class="canvas-inner">
              <header class="page-head">
                <img class="coast-art" alt="" draggable="false" decoding="async">
                <div class="page-head-copy">
                  <span class="coast-game">GTA VI</span>
                  <h1 class="page-title" id="topbar-title">Play</h1>
                  <p class="page-meta" id="topbar-meta"></p>
                </div>
                <button type="button" class="btn sm ghost cw-command-btn" data-action="open-command" title="Search switches, pages and actions (Ctrl+K)">${icons.search}<span>Search</span><kbd>Ctrl K</kbd></button>
                <div class="cw-playtime" id="home-playtime" hidden>
                  <span class="cw-playtime-label">Play time</span>
                  <span class="cw-playtime-num" id="home-playtime-num"></span>
                </div>
                <div class="cw-play-group">
                  <button type="button" class="btn btn-launch cw-hero-play" data-action="play" data-icon="play">${icons.play}<span>Play</span></button>
                  <button type="button" class="cw-play-more" id="play-more" data-action="play-menu" aria-haspopup="menu" aria-expanded="false" aria-controls="play-menu" aria-label="More ways to play" title="More ways to play">${icons.kebab}</button>
                </div>
              </header>
              <div class="notice" id="notice" role="status" hidden></div>
              <div id="pane" role="tabpanel"></div>
            </div>
          </main>
        </div>
      </div>

      <footer class="actionbar">
        <button type="button" class="foot-status" data-action="rail-status" title="Show the log">
          <span class="dot" id="rail-status-dot"></span>
          <span class="rail-status-text" id="rail-status-text" aria-live="polite">Starting...</span>
        </button>
        <button type="button" class="btn primary btn-launch cw-mini-play" data-action="play" data-icon="play">${icons.play}<span>Play</span></button>
      </footer>
    </div>

    <div class="cw-menu" id="play-menu" role="menu" aria-label="More ways to play" hidden></div>
    <section class="cw-news" id="news-sheet" role="dialog" aria-labelledby="news-title" hidden></section>
    <section class="cw-news cw-sheet" id="cw-sheet" role="dialog" aria-modal="true" aria-labelledby="sheet-title" hidden></section>
    <section class="cw-prep" id="prep-sheet" role="region" aria-label="Shader preparation" hidden></section>
    <div class="cw-command-backdrop" id="command-backdrop" hidden>
      <section class="cw-command" role="dialog" aria-modal="true" aria-label="Search everything">
        <div class="cw-command-box">
          <span class="cw-command-icon">${icons.search}</span>
          <input type="text" class="cw-command-input" id="command-input" placeholder="Search switches, pages and actions..." autocomplete="off" spellcheck="false" aria-label="Search switches, pages and actions" role="combobox" aria-expanded="true" aria-controls="command-results" aria-haspopup="listbox">
          <button type="button" class="btn sm icon-only ghost" data-action="command-close" aria-label="Close search">${icons.close}</button>
        </div>
        <div class="cw-command-results" id="command-results" role="listbox" aria-label="Results"></div>
        <div class="cw-command-foot"><span>\u2191\u2193 move</span><span>Enter open</span><span>Esc close</span></div>
      </section>
    </div>

    <div class="drawer-backdrop" id="drawer-backdrop"></div>
    <aside class="palette-drawer cw-info-drawer" id="info-drawer" role="dialog" aria-modal="true" aria-labelledby="info-title" aria-hidden="true">
      <div class="drawer-head">
        <span class="drawer-head-title" id="info-title">What it does</span>
        <button type="button" class="btn sm icon-only ghost" data-action="close-info" aria-label="Close">${icons.close}</button>
      </div>
      <div class="drawer-body" id="info-drawer-body"></div>
    </aside>
    <aside class="cw-welcome" id="tour-drawer" role="dialog" aria-modal="true" aria-labelledby="tour-title" hidden>
      <div id="tour-bay" aria-hidden="true"></div>
      <header class="welcome-head">
        <div id="tour-count"></div>
        <button type="button" data-tour="pause" hidden>Pause</button>
        <button type="button" data-tour="skip" title="Skip introduction (Esc)">Skip</button>
      </header>
      <div id="tour-body"></div>
      <footer class="welcome-foot" id="tour-foot"></footer>
    </aside>
    <aside class="palette-drawer" id="palette-drawer" role="dialog" aria-label="Palette studio" aria-hidden="true">
      <div class="drawer-head">
        <span class="drawer-head-title">${icons.palette}<span>Palette studio</span></span>
        <button type="button" class="btn sm icon-only ghost" data-action="close-palette" aria-label="Close">${icons.close}</button>
      </div>
      <div class="drawer-body" id="palette-drawer-body"></div>
      <div class="drawer-foot">
        <button type="button" class="btn sm" id="palette-reset-btn" data-action="palette-reset">Reset</button>
        <button type="button" class="btn sm primary" data-action="palette-copy">${icons.copy}<span>Copy css tokens</span></button>
      </div>
    </aside>`
}

let startRun = ''
let startLink = ''

async function main(): Promise<void> {
  applyThemeToDocument(theme)
  applyDensity(density)
  // `causeway.exe --mode=advanced --tab=console` opens there once; the remembered mode is not changed
  try {
    const start = await invoke<Startup>('startup')
    if (start.mode === 'easy' || start.mode === 'advanced') mode = start.mode
    if (start.tab && TABS.some(t => t.id === start.tab)) {
      tab = start.tab as Tab
      if (!EASY_TABS.includes(tab)) mode = 'advanced'
    }
    if (start.run) startRun = start.run
    if (start.link) startLink = start.link
  } catch {
    // outside a tauri window
  }
  mountShell()
  applyMotion()
  // Animate the mark in its final place. Nothing waits for this animation.
  const mark = document.querySelector('.wordmark .coast-mark')
  if (mark && !el('app-frame')?.classList.contains('reduce-motion')
    && matchMedia('(prefers-reduced-motion: no-preference)').matches) {
    mark.classList.add('mark-arrive')
    window.setTimeout(() => mark.classList.remove('mark-arrive'), 550)
  }
  watchHeroPlay()
  void drawBg()
  wireEvents()
  void syncWindowMaxState()
  void applyUiScale()
  window.addEventListener('resize', () => {
    void syncWindowMaxState()
    void applyUiScale()
  })
  await syncUpdatePrefs()
  try {
    await reload()
  } catch (error) {
    setNotice(error, true)
  }
  renderPane()
  playEnter()
  void gatherDetected().then(d => {
    if (!d) return
    refreshRailGpuBadge()
    if (tab === 'play') redrawPreservingFocus()
  })
  void pollLog()
  void loadRuns()
  // the pc checks feed the rail badge and the status line; they only read
  window.setTimeout(() => void loadPcChecks(), 1200)
  if (startRun) void selectRun(startRun)
  maybeStartTour()
  maybeShowNews()
  window.addEventListener('cw-file-check', updateChrome)
  initAddons(() => {
    const guide = keyGuide()
    return {
      menu: guide.menu ? guide.menuKey : null, pointer: guide.builtin, vise: controlOn('LARP_VISE'),
      output: { resolution: selectedValue('LARP_RESOLUTION'), desktop: primaryScreen },
    }
  })
  window.addEventListener('cw-weather-chosen', e => {
    if (snap) snap.weatherOn = (e as CustomEvent<boolean>).detail
  })
  initVarWeather()
  onLayerInstalled(rebuild => {
    void (async () => {
      try {
        await reload()
      } catch (error) {
        setNotice(friendly(error), true)
      }
      renderPane()
      updateChrome()
      if (rebuild) {
        const r = await runPrepare('button', null)
        if (r === 'ok') setNotice('Game layer updated and pipelines rebuilt.')
        else if (r === 'failed') setNotice(prepNote, true)
        else if (r === 'cancelled') setNotice('Layer updated. Pipelines were not rebuilt; the next play can rebuild them.')
      } else setNotice('Game layer updated.')
      redrawPreservingFocus()
    })()
  })
  initUpdate()
  initDiscord(running, () => {
    const c = sw('LARP_COOP')
    const ap = achievementProgress()
    return {
      coop: c ? coopMode(c.eff) : 'alone',
      coopLine: coopStatus ? coopStatusShown(coopStatus) : null,
      startedAtMs: runStartedAt,
      build: snap?.build ?? '',
      chapter: ap.chapter,
      achDone: ap.done,
      achTotal: ap.total,
      gamerscore: ap.score,
      console: snap?.seriesS ? 's' : 'x',
      // only the friend whose invite code this join is actually using; never a stale last-clicked name while hosting or waiting
      partner: (() => {
        if (!c || coopMode(c.eff) !== 'join') return null
        const lp = lastPartner()
        return lp && unq(c.eff.val).trim() === lp.code ? lp.nick : null
      })(),
      playSeconds: playSeconds(),
      lastUnlocked: lastUnlockedName(),
    }
  })
  onUpdateInfo(() => {
    if (tab === 'play' && !busy) redrawPreservingFocus()
  })
  void loadSaves()
  void loadCoopCrash()
  void loadCoopRecap()
  void listen<{ line: string }>('precompile-line', e => onPrepLine(e.payload.line)).catch(() => {})
  // a causeway:// link clicked while causeway runs comes from the second causeway.exe
  void listen<string>('deep-link', e => void handleLink(e.payload)).catch(() => {})
  if (startLink) window.setTimeout(() => void handleLink(startLink), 800)
  initFriends({
    rollbacks: () => snap?.rollbacks ?? [],
    build: () => snap?.build ?? '',
    running,
    hosting: () => !!sw('LARP_COOP') && coopMode(sw('LARP_COOP')!.eff) === 'host',
    join: setCoopCode,
    launch: () => launch(),
    shown: () => tab === 'friends',
    redrawCoop: () => {
      // the share save buttons keep their focus (a pad or keyboard press arms, the next one sends)
      const card = el('cw-mp')
      const a = document.activeElement as HTMLElement | null
      if (!card || !a || !card.contains(a)) return drawMultiplayer()
      if (!a.dataset.fr) return
      const key = `[data-fr="${a.dataset.fr}"][data-code="${a.dataset.code ?? ''}"]`
      card.outerHTML = multiplayerCardHtml()
      el('cw-mp')?.querySelector<HTMLElement>(key)?.focus()
    },
  })
  initAutoset({
    build: () => snap?.build,
    switches: () => snap?.switches ?? [],
    running: () => running() || starting || busy,
    frameRate: () => snap?.frameRate ?? '',
    reviewKey: () => snap?.reviewKey ?? '',
    openReview: () => selectTab('setup'),
    setSwitches: async (ops, expected, frameCap) => {
      let saved = false
      await apply('set_switches', { ops: ops.map(o => ({ ...o, val: o.val ?? null })), expected, frameCap }, () => { saved = true })
      return saved
    },
    setFrameRate: async (fps, expected) => {
      let saved = false
      await apply('set_frame_rate', { fps, expected }, () => { saved = true })
      return saved
    },
  })
  // after an update: new recommended settings, when the pick changed (src/autoset.ts)
  if (snap && !snap.error) window.setTimeout(() => void checkReoffer(snap?.version ?? '', snap?.build ?? ''), 2500)
}

void main()
