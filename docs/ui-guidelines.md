# Launcher UI guidelines

Causeway is one game, not a store or a dashboard. Each page answers one question:

- **Play**: can I play, and what needs attention?
- **Updates & news**: what changed, and how do updates land?
- **PC setup**: will this PC run it, and what can I fix?
- **Settings / add-ons**: what optional thing can I install or change?

Keep the rail, but reflow content first. The real window is 1040x700, minimum 820x560.

## Rules

1. Real data only. No invented counts, versions, percentages or controls the backend does not have.
2. Design loading, empty, error, running/disabled and success states, not only the happy path.
3. One primary action per page; secondary actions are quiet buttons.
4. One accent with a job. Neutrals carry the rest; gradients only when they encode meaning.
5. Labels say the result ("Install Streamline (276 MB)", "Repair game files").
6. 4.5:1 body text contrast, 24 px minimum target, visible focus, no role="application".
7. Do not repeat the same version/status/update fact in several places.
8. Reuse the existing `quickRow`, `settingRow`, `adv-section`, status chip and sheet components.
9. No emoji icons, glassmorphism, purple/blue AI gradients or generic "Welcome back" heroes.
10. Every new backend call fails gracefully and says what to do next.

## Review

- Does the first screen make the next action obvious in under two seconds?
- Does it still work at 820x560 and with keyboard only?
- Does every number come from the snapshot/addon/update backend?
- Do `npm test`, `npm run build` and `cargo test --release` pass?
- Run a free-model adversarial review for visual work; keep findings that match the real backend.
