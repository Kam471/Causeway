# Claude Code

Read and follow [AGENTS.md](AGENTS.md) before doing anything in this repository. The short version:

- **This is Causeway** (`https://github.com/Kam471/Causeway`): the layer (a GIMZZY larp fork) at
  the root and the launcher in `launcher/`. Push only here; `main` moves fast-forward, by pull
  request. Never push, comment, or open issues or pull requests on any other fork unless the owner
  asks in their own words.
- **Nothing from the game in git, and no title data**: no addresses, code bytes, build hashes,
  shader or pipeline hashes, in code, comments, commits or docs. Values the code needs go through
  `crates/larp-title` (a stub in git, the real file in the local `LARP_TITLE_DATA` folder).
- **No personal details in the tree**: no user names, machine names or personal paths.
- **Every port sits behind a switch** that restores the old behaviour, with a unit test where the
  logic is pure, a row in `launcher/src/features.ts` and `docs/switches.md`, and credit in the
  commit message. No code from XCL (GPL-2.0-only).
- **Say what is measured and what is not.** One run is not evidence; no builds during a measured
  run; another fork's numbers are not ours.
- **The owner's own install stays unchanged** unless they ask. Tests on their PC put everything
  back (saves, settings, `launcher.json`). Start the game only when the PC is idle; end only test
  builds, by process id.

When reporting to the owner: answer first, short, plain words, no dashes as punctuation. Say what
was measured, what was not, and when something is the expensive route. Use subagents and cheaper
models for bulk reading and mechanical ports; check their claims against the tree before
reporting them.
