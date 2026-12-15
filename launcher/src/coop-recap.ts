// Co-op recap formatting: pure helpers over the backend's typed recap
// (src-tauri/src/coop_recap.rs), so node --test can check them (tests/coop-recap.test.ts).
// The recap carries booleans and counts only; the copy text still goes through wins.redact,
// so no invite code, friend name, user path or machine name can ride along.

import { formatWhen } from './recap.ts'
import { redact } from './wins.ts'

/** the backend's co-op recap, field for field (serde camelCase) */
export interface CoopRecap {
  exists: boolean
  mode: 'host' | 'join' | 'rejoin' | 'off' | string
  phase: 'ready' | 'waiting' | 'crashed' | 'blocked' | 'unknown' | 'none' | string
  outcome: 'ready' | 'waiting' | 'crashed' | 'blocked' | 'unknown' | 'none' | string
  when: string
  crashExitCode: number | null
  crashAgeSecs: number | null
  rejoinSecondsLeft: number | null
  hasInvite: boolean
  hasFriendCode: boolean
  statusKind: string
  statusBlocked: boolean
  firewallAllowed: boolean | null
  sdl3Found: boolean | null
  sixmReady: boolean
  buildChecked: boolean
  joins: number
  leaves: number
  playersMax: number
  serverWarns: number
  serverErrors: number
  serverLines: number
  serverListening: boolean
  sixmPinned: string
  sixmBuild: number
  /** live check of the installed sixm DLLs against the pinned hashes (backend enum) */
  sixmInstallStatus: 'pinned' | 'older-or-different' | 'missing' | 'unknown' | string
  /** Raw sixm (LARP_SIXM_UI=1): the script keeps the sixm files as they are */
  sixmUiRaw: boolean
}

export interface CoopRecapChip {
  tone: 'ok' | 'warn' | 'bad' | 'wait' | 'info'
  text: string
}

export interface CoopChecklistItem {
  tone: 'ok' | 'warn' | 'info'
  text: string
}

/** the pinned sixm build, when the backend did not say (its constant is p11.197) */
export const SIXM_PINNED_FALLBACK = 'p11.197'

function pinned(r: CoopRecap | null): string {
  return r?.sixmPinned?.trim() || SIXM_PINNED_FALLBACK
}

function buildSuffix(r: CoopRecap | null): string {
  return r && r.sixmBuild > 0 ? ` (build ${r.sixmBuild})` : ''
}

/** the installed-sixm line from the backend's live hash check. A missing/unrecognized
 * status (an older backend) falls back to the last ready check's sixmReady boolean. */
export function coopSixmInstallItem(r: CoopRecap | null): CoopChecklistItem {
  const p = pinned(r)
  const b = buildSuffix(r)
  switch (r?.sixmInstallStatus) {
    case 'pinned':
      return { tone: 'ok', text: `sixm ${p} pinned build installed${b}.` }
    case 'older-or-different':
      return r?.sixmUiRaw
        ? { tone: 'warn', text: `Older or different sixm files found — Raw sixm is on, so Causeway puts nothing back; turn it off to restore ${p}${b}.` }
        : { tone: 'warn', text: `Older or different sixm files found — next co-op start replaces them with ${p}${b}.` }
    case 'missing':
      return { tone: 'info', text: `sixm not downloaded yet — first co-op start downloads ${p}${b}.` }
    case 'unknown':
      return { tone: 'warn', text: `Could not check the installed sixm files against ${p}${b}.` }
    default:
      return r?.sixmReady
        ? { tone: 'ok', text: `sixm ${p} (pinned) was installed at the last start.` }
        : { tone: 'info', text: `Co-op runs sixm ${p}, pinned: everyone in a co-op game runs the same build.` }
  }
}

/** the same sixm state as a plain recap line (the lines the card and the copy start from) */
function sixmStatusLine(r: CoopRecap): string {
  const p = pinned(r)
  const b = buildSuffix(r)
  switch (r.sixmInstallStatus) {
    case 'pinned':
      return `sixm: ${p} pinned build installed${b}.`
    case 'older-or-different':
      return r.sixmUiRaw
        ? `sixm: older or different files found; Raw sixm is on, so the pinned build is not restored${b}.`
        : `sixm: older or different files found; next co-op start installs ${p}${b}.`
    case 'missing':
      return `sixm: not downloaded yet; first co-op start downloads ${p}${b}.`
    case 'unknown':
      return `sixm: installed files could not be checked against ${p}${b}.`
    default:
      // an unrecognized status: say what the checklist fallback says, no more
      return coopSixmInstallItem(r).text
  }
}

export function coopModeLabel(mode: string): string {
  switch (mode) {
    case 'host': return 'Hosting'
    case 'join': return 'Joining a friend'
    case 'rejoin': return 'Rejoining a friend'
    default: return 'Play alone'
  }
}

/** which of the co-op card's faces to show (pure, like historyCardState): a failed load
 * stays failed instead of reading "Reading co-op files..." forever */
export type CoopRecapCardState = 'loading' | 'failed' | 'ready'

export function coopRecapCardState(r: CoopRecap | null, failed: boolean): CoopRecapCardState {
  if (r) return 'ready'
  return failed ? 'failed' : 'loading'
}

/** the outcome chip: one word for the card head */
export function coopRecapChip(r: CoopRecap | null, failed = false): CoopRecapChip {
  if (!r) return failed
    ? { tone: 'bad', text: "Couldn't read co-op files" }
    : { tone: 'wait', text: 'Reading co-op files' }
  if (!r.exists) return { tone: 'info', text: 'No co-op session yet' }
  switch (r.outcome) {
    case 'crashed':
      return { tone: 'bad', text: r.crashExitCode != null ? `Crashed (exit ${r.crashExitCode})` : 'Crashed' }
    case 'blocked':
      return { tone: 'warn', text: 'Did not connect' }
    case 'ready':
      return { tone: 'ok', text: 'Was ready' }
    case 'waiting':
      return { tone: 'wait', text: r.statusKind === 'joining' ? 'Joining...' : 'Waiting to be ready' }
    default:
      return { tone: 'info', text: 'Recorded; outcome unclear' }
  }
}

/** the 15-minute crash-rejoin window as words, or null when there was no crash */
export function coopRejoinText(r: CoopRecap | null): string | null {
  if (!r || r.outcome !== 'crashed' || r.rejoinSecondsLeft == null) return null
  if (r.rejoinSecondsLeft <= 0) return 'The 15-minute rejoin window has ended.'
  const min = Math.ceil(r.rejoinSecondsLeft / 60)
  return `Rejoin window: about ${min} min left of 15 min.`
}

/**
 * The readiness checklist under the recap. The network and backup items are standing
 * advice (they are not in the co-op files); the firewall and SDL3 items read the last
 * ready check (coop-ready.txt) when there is one. `mode` is the card's co-op mode;
 * the recap's own mode fills in when the card has none.
 */
export function coopReadinessChecklist(r: CoopRecap | null, mode = ''): CoopChecklistItem[] {
  const m = mode || r?.mode || 'off'
  const items: CoopChecklistItem[] = []
  items.push(coopSixmInstallItem(r))
  if (m === 'host' || m === 'rejoin') {
    items.push({ tone: 'info', text: 'Hosting needs UDP 30120 reachable: UPnP in the router, forwarding UDP 30120 (not TCP) to this PC, or a UDP tunnel to localhost:30120. See "Cannot connect?" above.' })
  } else if (m === 'join') {
    items.push({ tone: 'info', text: 'Your friend\'s network needs UDP 30120 reachable (UPnP, forwarding, or a UDP tunnel on their side). See "Cannot connect?" above.' })
  } else {
    items.push({ tone: 'info', text: 'Hosting needs UDP 30120 reachable: UPnP, forwarding UDP 30120 (not TCP), or a UDP tunnel to localhost:30120. See "Cannot connect?" in Host or Join.' })
  }
  if (m === 'host') {
    if (r?.firewallAllowed === true) items.push({ tone: 'ok', text: 'Firewall: sixm-server was allowed at the last start.' })
    else if (r?.firewallAllowed === false) items.push({ tone: 'warn', text: 'Firewall: sixm-server was not allowed. Settings, PC checks, "Co-op hosting through the Windows firewall" adds the rule.' })
    else items.push({ tone: 'info', text: 'Firewall: not checked yet for hosting. If Windows asks about sixm-server at the first start, allow it.' })
  }
  if (r?.sdl3Found === true) items.push({ tone: 'ok', text: 'DualSense: SDL3.dll was found, so sixm can read that pad.' })
  else if (r?.sdl3Found === false) items.push({ tone: 'warn', text: 'DualSense: no SDL3.dll in bin at the last start, so sixm could not read that pad. Keep SDL3.dll in bin for co-op on a DualSense.' })
  else items.push({ tone: 'info', text: 'DualSense: keep SDL3.dll in bin, so sixm can read that pad (other pads and the keyboard work without it).' })
  items.push({ tone: 'info', text: 'Back up data\\ saves before switching sixm modes: sixm can reload your last save.' })
  return items
}

/** Copy co-op summary is only enabled once a real recap is in hand: the loading and
 * failed faces have nothing to copy (and must not copy a "Reading..." line) */
export function coopRecapCanCopy(r: CoopRecap | null): boolean {
  return !!r?.exists
}

/** the plain lines the card shows (and the copy text starts from) */
export function coopRecapLines(r: CoopRecap | null, failed = false): string[] {
  if (!r) return [failed ? "Couldn't read the co-op files. Refresh to try again." : 'Reading the co-op files...']
  if (!r.exists) return ['No co-op session recorded yet. Host or join once and the last session shows up here.']
  const out: string[] = [`Mode: ${coopModeLabel(r.mode)}`]
  const chip = coopRecapChip(r)
  out.push(`Outcome: ${chip.text}${r.outcome === 'ready' ? ' (last recorded status)' : ''}`)
  if (r.when) out.push(`When: ${formatWhen(r.when)}`)
  const rejoin = coopRejoinText(r)
  if (rejoin) out.push(rejoin)
  if (r.serverLines > 0) {
    const bits = [`${r.joins} join${r.joins === 1 ? '' : 's'}`, `${r.leaves} leave${r.leaves === 1 ? '' : 's'}`]
    if (r.playersMax > 0) bits.push(`up to ${r.playersMax} playing`)
    out.push(`Server log: ${bits.join(', ')}.`)
    if (r.serverWarns > 0 || r.serverErrors > 0)
      out.push(`Server log: ${r.serverWarns} warning${r.serverWarns === 1 ? '' : 's'}, ${r.serverErrors} error${r.serverErrors === 1 ? '' : 's'} (counts only).`)
  }
  if (r.hasInvite) out.push('Invite code: on file (not shown here).')
  else if (r.mode === 'host') out.push('Invite code: none on file.')
  if (r.hasFriendCode) out.push('Saved friend code for rejoin: yes (not shown).')
  out.push(sixmStatusLine(r))
  return out
}

/**
 * "Copy co-op summary": only scrubbed aggregates — mode, outcome, counts and the
 * checklist. Built from enums, numbers and booleans, then run through wins.redact
 * anyway, so a stray code, name or path in any field still cannot leave.
 */
export function coopRecapSummaryText(r: CoopRecap | null, secrets: string[] = [], failed = false): string {
  const lines = ['Last co-op session', ...coopRecapLines(r, failed)]
  if (r?.exists) {
    lines.push('', 'Readiness:')
    for (const i of coopReadinessChecklist(r)) lines.push(`- ${i.text}`)
  }
  return redact(lines.join('\n'), secrets).replace(/[\u0000-\u0008\u000b-\u001f\u007f]/g, '') + '\n'
}