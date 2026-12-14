// Desktop Quick Play shortcut: outcomes returned by shortcut.rs and their plain-language messages.

export type ShortcutOutcome = 'created' | 'updated' | 'removed' | 'absent'

export const SHORTCUT_OUTCOMES: readonly ShortcutOutcome[] = ['created', 'updated', 'removed', 'absent']

export function isShortcutOutcome(value: unknown): value is ShortcutOutcome {
  return typeof value === 'string' && (SHORTCUT_OUTCOMES as readonly string[]).includes(value)
}

/** One sentence for the notice and the inline row status after create or remove. */
export function shortcutOutcomeMessage(outcome: ShortcutOutcome): string {
  switch (outcome) {
    case 'created':
      return 'Causeway Quick Play added to your desktop.'
    case 'updated':
      return 'Causeway Quick Play is already on your desktop and up to date.'
    case 'removed':
      return 'Causeway Quick Play removed from your desktop.'
    case 'absent':
      return 'No Causeway Quick Play shortcut was on your desktop.'
  }
}

/** Plain sentence for a failed create or remove, before the launcher's friendly() cleanup. */
export function shortcutErrorMessage(error: unknown): string {
  const raw = String(error ?? '')
    .replace(/^(error|uncaught \(in promise\)):\s*/i, '')
    .trim()
  return raw ? `Could not change the desktop shortcut: ${raw}` : 'Could not change the desktop shortcut.'
}
