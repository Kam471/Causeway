// Data and words for the add-ons, the game file check and the self-update: no window, no tauri,
// so `tests/addons.test.ts` can read them. src/addons.ts draws them.

export type AddonStatus = 'installed' | 'missing' | 'update' | 'waiting-for-hash' | 'by-game' | 'different-build' | 'unverified'
  | 'disabled' | 'dxgi-in-use'

/** one row of `addons_list` (deps.rs DepView) */
export interface Addon {
  id: string
  name: string
  why: string
  size: number
  status: AddonStatus
  needed: boolean
  /** nothing ever requires it: shown in settings, never in the intro check (deps.rs `optional`) */
  optional?: boolean
  byGame: boolean
  /** it has a remove button: installed, and its own files are listed (deps.rs `uninstall`) */
  removable?: boolean
  package?: AddonPackage | null
}

/** The launcher build's catalog, independent of what was installed manually. */
export interface AddonPackage {
  source: string
  target: string
  signer: string | null
  sha256: string
  selected: string[]
  preserved: string[]
  removable: string[]
  settings: string[]
}

export function packageSource(p: AddonPackage): { title: string; asset: string; release: string } {
  try {
    const url = new URL(p.source)
    if (url.protocol === 'https:' && !url.username && !url.password && !url.port && !url.search && !url.hash) {
      const parts = url.pathname.split('/').slice(1)
      const asset = parts.at(-1) || ''
      if (['github.com', 'git.gtahub.st'].includes(url.hostname) && parts.length === 6 &&
        parts[2] === 'releases' && parts[3] === 'download' && parts.every(s => /^[a-z0-9_.+-]+$/i.test(s))) {
        const [owner, repo, , , tag] = parts
        return { title: owner + '/' + repo + ' · ' + tag, asset, release: url.origin + '/' + owner + '/' + repo + '/releases/tag/' + tag }
      }
      if (url.hostname === 'aka.ms' && p.signer) return { title: url.hostname, asset, release: '' }
    }
  } catch { /* optional metadata */ }
  return { title: 'Source unavailable', asset: '', release: '' }
}

/** Keep the order stable when an install finishes or a required setting changes. */
export function addonGroups(list: Addon[]): { label: string; rows: Addon[] }[] {
  const groups = [
    { label: 'Game and menus', rows: [] as Addon[] },
    { label: 'Optional graphics and input', rows: [] as Addon[] },
    { label: 'Multiplayer and weather', rows: [] as Addon[] },
  ]
  for (const row of list) {
    const group = row.byGame || row.id === 'sixm' || row.id === 'variable-weather'
      ? 2 : row.optional ? 1 : 0
    groups[group].rows.push(row)
  }
  return groups.filter(group => group.rows.length)
}

export function addonState(a: Addon): string {
  if (a.status === 'missing' && (a.optional || !a.needed)) return 'Available'
  if (a.status === 'update') return 'Update available'
  return STATUS_TEXT[a.status]
}

export function addonHint(a: Addon): string {
  if (a.status === 'dxgi-in-use') return 'Another DXGI file or loader is present. Causeway keeps it in place.'
  if (a.id === 'vi-ultrawide' && a.status === 'disabled') return 'Settings kept in uw-options.ini. Enable without downloading again.'
  if (a.id === 'vi-ultrawide' && a.status === 'installed') return 'Adjust safe zone limits, camera and artwork. Settings stay in uw-options.ini.'
  return a.why
}

export interface GuideContext {
  output?: import('./ultrawide-options').OutputHint
  menu: 'F6' | 'F10' | null
  pointer: boolean
  vise: boolean
}

export type SetupHint = { note: string; folder: string; warning?: string }

/** Describe the bundled layout. Missing, unknown and redirected files must
 *  not look like a working installation in the guide. */
export function addonGuide(a: Addon, state: GuideContext): SetupHint | null {
  if (a.status === 'by-game' && a.id === 'sixm') {
    return { folder:'', note:'Co-op checks the multiplayer build on launch. Hosts and guests need the same build.' }
  }
  if (a.status !== 'installed' && a.status !== 'update' &&
      !(a.id === 'vi-ultrawide' && a.status === 'disabled')) return null
  switch (a.id) {
    case 'vise': {
      const caution: string[] = []
      if (state.vise && state.menu === 'F10') caution.push('If the legacy F10 overlay is enabled and opens with the VISE Mods Hub, choose F6 for Quick settings key in Controls.')
      if (state.vise && state.pointer) caution.push('With the VISE mouse plugin on, F2 can control both mouse modes. Use a single mouse plugin if the cursor jumps.')
      return {
        folder:'bin/vise',
        note:state.vise
          ? 'The optional VISE Menu uses Insert on new installs or F4 on some upgrades. Check VISE mods to see which plugins and scripts are enabled.'
          : 'VISE is turned off. Enable Plugin host in Switches to load its plugins and scripts.',
        warning:caution.join(' '),
      }
    }
    case 'native-settings': return { folder:'bin/vise/plugins', note:state.vise
      ? 'Look in the pause menu after starting with VISE. NativeSettings and Causeway quick settings are separate menus.'
      : 'NativeSettings uses the VISE host. It will stay inactive while VISE is off.' }
    case 'vi-ultrawide': return { folder:'bin', note:a.status === 'disabled'
      ? 'Your options are saved. Enable the add-on before adjusting camera and safe zone limits.'
      : 'Change the camera or safe zone from this page while the game is closed. Options are in uw-options.ini.' }
    case 'streamline': return { folder:'bin/streamline', note:'Choose Streamline in Graphics, then set a supported multiplier. Check reported output in FPS monitor after loading.' }
    case 'frame-warp-runtime': return { folder:'bin/dlss', note:'Frame Warp also requires a supported GPU and compatible graphics choices. This folder contains the runtime.' }
    case 'sdl3': return { folder:'bin', note:'Connect your controller before opening Test and tune in Controls. Vibration and trigger resistance are separate.' }
    case 'sixm': return { folder:'bin/mods', note:'Host and guest builds must match. Use Co-op to host or join. F8 opens the server browser when using the standard FasterMP interface.' }
    case 'variable-weather': return { folder:'mods-weather', note:'Turn on Variable weather under World for solo play. A launch without mods temporarily skips it.' }
    default: return null
  }
}

/** gamefiles.rs Report */
export interface GameReport {
  build: string
  gameDir: string
  full: boolean
  checked: number
  ok: boolean
  differ: { path: string; why: string }[]
  message: string
}

/** what the release's layer.json offers (update.rs LayerInfo) */
export interface LayerInfo {
  available: boolean
  current: string
  version: number | null
  build: string | null
  /** the pipelines were prepared on this PC: a layer change needs a rebuild first */
  rebuild: boolean
  zipName: string
  zipUrl: string
  zipSize: number
  note: string | null
}

/** a bundled layer update waiting for a choice (main.rs PendingLayer) */
export interface PendingLayer {
  version: number | null
  build: string | null
  rebuild: boolean
}

/** update.rs UpdateInfo */
export interface UpdateInfo {
  current: string
  latest: string | null
  available: boolean
  tag: string
  setupName: string
  setupSize: number
  note: string | null
  /** the first line of the release notes, when the release has some */
  notesLine?: string | null
  /** the release's portable zip */
  zipName?: string
  zipSize?: number
  /** the game layer offered by this release */
  layer?: LayerInfo
}

export const UPDATE_AUTO_KEY = 'causeway.update.auto'
export const UPDATE_LAST_KEY = 'causeway.update.last'
/** automatic launcher update every launch (default on: only '0' turns it off) */
export const AUTO_LAUNCHER_KEY = 'causeway.update.autoInstall'
/** automatic layer update (default on: only '0' turns it off) */
export const AUTO_LAYER_KEY = 'causeway.layer.auto'
const DAY_MS = 24 * 60 * 60 * 1000

export const STATUS_TEXT: Record<AddonStatus, string> = {
  installed: 'Installed',
  missing: 'Missing',
  update: 'Update',
  'waiting-for-hash': 'Waiting for a verified hash',
  'by-game': 'Installs at co-op launch',
  'different-build': 'Different build',
  unverified: 'Could not verify',
  disabled: 'Disabled',
  'dxgi-in-use': 'DXGI in use',
}

/** 3768827 -> "3.6 MB" */
export function formatSize(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return ''
  if (bytes < 1024 * 1024) return `${Math.max(1, Math.round(bytes / 1024))} KB`
  const mb = bytes / (1024 * 1024)
  if (mb < 1024) return `${mb < 10 ? mb.toFixed(1) : Math.round(mb)} MB`
  return `${(mb / 1024).toFixed(1)} GB`
}

/** 0 to 100, or null while the size is not known */
export function percent(done: number, total: number): number | null {
  if (!total || total <= 0) return null
  return Math.max(0, Math.min(100, Math.round((done / total) * 100)))
}

/** a row gets a download button: missing or update, with a verified hash, not the game's own */
export function canInstall(a: Addon): boolean {
  return !a.byGame && (a.status === 'missing' || a.status === 'update' || (a.id === 'vi-ultrawide' && a.status === 'disabled'))
}

/** a row gets a remove button: installed (or an update waits) and its files are listed */
export function canRemove(a: Addon): boolean {
  return !!a.removable && !a.byGame && (a.status === 'installed' || a.status === 'update')
}

/** what the one onboarding button installs, in manifest order (vise before native settings) */
export function missingNeeded(list: Addon[]): Addon[] {
  return list.filter(a => a.needed && !a.optional && a.status !== 'disabled' && canInstall(a))
}

/** the automatic check: on unless turned off or stay offline is on, at most once a day */
export function shouldAutoCheck(auto: string | null, last: string | null, now: number, offline: string | null = null): boolean {
  if (offline === '1' || auto === '0') return false
  const at = Number(last)
  if (!last || !Number.isFinite(at)) return true
  return now - at >= DAY_MS || at > now
}

/**
 * Automatic launcher updates are on unless the switch was turned off. When the new switch has
 * never been saved, an old "Check by itself: Off" choice keeps automatic installs manual.
 */
export function autoLauncherOn(raw: string | null, legacyAutoRaw: string | null = null): boolean {
  if (raw === null) return legacyAutoRaw !== '0'
  return raw !== '0'
}

/** automatic layer updates are on unless the switch was turned off */
export function autoLayerOn(raw: string | null): boolean {
  return raw !== '0'
}

/**
 * Whether installing candidateBuild needs a pipeline rebuild first: the backend found a prepared
 * pipeline cache, or the last whole prepare finished for another layer build (and preparing is on).
 */
export function layerNeedsRebuild(
  readyFor: string | null,
  candidateBuild: string | null | undefined,
  backendRebuild: boolean,
  prepModeRaw: string | null,
): boolean {
  if (backendRebuild) return true
  if (prepModeRaw === 'off') return false
  const ready = (readyFor ?? '').trim()
  const candidate = (candidateBuild ?? '').trim()
  return ready.length > 0 && candidate.length > 0 && ready !== candidate
}

/** plain label for a layer offer: "Layer v38" or the build label */
export function layerOfferName(version: number | null | undefined, build: string | null | undefined): string {
  if (version && version > 0) return `Layer v${version}`
  const b = (build ?? '').trim()
  return b ? `Layer ${b}` : 'A new game layer'
}

/** errors from the backend, as one short line that starts with a capital */
export function plainError(error: unknown): string {
  const text = String(error instanceof Error ? error.message : error ?? 'Something went wrong')
  const line = text.split('\n')[0].replace(/\s*[–—]\s*/g, ', ').trim()
  const short = (line || 'Something went wrong').slice(0, 160)
  return short.charAt(0).toUpperCase() + short.slice(1)
}
