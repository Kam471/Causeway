# Claude Code

Read and follow [AGENTS.md](AGENTS.md) before doing anything in this repository. The short version:

- **This is Causeway** (`https://github.com/Kam471/Causeway`), a merge of SandBar, Darner and jaxe. Push only
  here, to `main`, fast-forward. Never push, comment, or open issues or pull requests on SandBar, Darner or any
  other fork unless the owner asks in their own words.
- **Nothing from the game in git**, and no new shader or pipeline hashes or title addresses in code comments,
  commits or docs: name the pass instead. Values the code needs live in local files outside git.
- **Every port sits behind a switch** that restores the old behaviour, with a unit test where the logic is pure
  and a row in `docs/rig-launcher.md`. Credit the source commit in the commit message. No code from XCL
  (GPL-2.0-only).
- **Say what is measured and what is not.** One run is not evidence; no builds during a measured run; another
  fork's numbers are not ours.
- **Tests on the owner's PC put everything back**: saves, settings (CRLF, `VICTORY_MENU_DLSS=quality`), the
  launcher json. Start the game only when the PC is idle; end only test builds, by process id.
- The 30 fps cap with frame generation, ray tracing on and DualSense triggers on are the owner's choices. Keep
  them.

When reporting to the owner: answer first, short, plain words, no dashes as punctuation. Say what was measured,
what was not, and when something is the expensive route. Use subagents and cheaper models for bulk reading and
mechanical ports; check their claims against the tree before reporting them.
