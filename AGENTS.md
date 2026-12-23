# Repository Guidelines

For coding agents and people working on this repository. Read it before changing anything.

## What this is

Causeway is two things in one repository:

- **The layer** (repository root: `apps/`, `crates/`, `xtask/`, `locales/`): a fork of the GIMZZY
  build of larp, itself a fork of [VIctory](https://github.com/Marvisak/VIctory), which runs the
  Xbox Series build of a title natively on Windows through Direct3D 12. On top of it sit ports
  from VODKA, DILIH, Delusion, OceanDrive, thanos-larp, SomeRandomGame, bandaid and others, each
  behind its own `LARP_*` switch ([CREDITS.md](CREDITS.md), [docs/switches.md](docs/switches.md)).
- **The launcher** (`launcher/`): a Tauri 2 app built on the VODKA launcher. It reads the
  `$env:LARP_*` lines of `play\bin\launch.ps1`, shows them as switches, and starts the game.

`package/` is what the release zip holds besides the two exes. `.github/workflows/release.yml`
builds the zip.

The earlier Causeway (a merge of SandBar, Darner and jaxe, `victory.exe`) is in this
repository's history before the 2026-12-10 restructure.

## Rule 1: nothing from the game, no title data

- **Nothing from the game is ever committed**: no assets, no executable bytes, no disassembly, no
  shader dumps, no screenshots. Enforced by `cargo xtask policy` (pre-commit hook and CI).
- **No title data in git**: no addresses in the title's executable, no byte signatures of its
  code, no build hashes of it, no shader or pipeline hashes, no store IDs or keys. Not in code,
  comments, commit messages, docs or anything posted online. Name the pass or function in words.
  Values the code needs go in a data file under `crates/larp-title` with a neutral stub
  ([docs/asset-policy.md](docs/asset-policy.md)); the real file lives in the local
  `LARP_TITLE_DATA` folder.
- No code from XCL (GPL-2.0-only). Reading it for how the title behaves is fine.

## Where work goes

- **Push only to `Kam471/Causeway`.** `main` moves fast-forward only, never by force-push. Work
  on a branch and open a pull request.
- **Never push, comment, or open issues or pull requests on another fork** unless the owner asks
  in their own words. Read other repositories freely.
- Never put the owner's name, username or email in a web search, an issue, a request header or
  any outside service. No personal paths, user names or machine names in the tree.
- Commit messages say what changed and why, with the measurement if there is one, and credit a
  port: `(from vodka efcd2ae)`, `(from DILIH pull request 209)`.

## Porting rules

Every change that alters behaviour, ported or new:

1. **Sits behind a switch that restores the old behaviour.** Ship it on unless it was measured
   worse, breaks something, or is a matter of taste; say which.
2. **Has a unit test where the logic is pure.**
3. **Has a row in `launcher/src/features.ts` and a line in `package/play/bin/launch.ps1`**, so
   the launcher shows it, and an entry in [docs/switches.md](docs/switches.md). Mark internal
   rollback/engineering switches `tier: 'dev'` so they stay hidden by default in the launcher UI.
4. Credits the source in the commit and, for a new project, in [CREDITS.md](CREDITS.md).
5. If it changes the shader cache key, every player rebuilds every shader: say so in the commit.

## Measuring

- **Say what is measured and what is not.** A number from another fork or another PC is not a
  measurement here. Rendered fps means before frame generation.
- **One run is not evidence.** Alternate A, B, A, B with a warm shader cache.
- **No builds while a measured run is going.**
- Never claim a bottleneck (CPU, GPU, pacing) without a capture that shows it.

## Testing on the owner's PC

- The owner's own install and files stay as they are: change them only when asked.
- Start the game only when the PC is idle. End only test builds, by process id.
- **Put everything back after a test**: saves, settings, `launcher.json`.

## Building

- Layer: `cargo build --release -p larp` (x86-64-v3). The owner's build adds
  `--config .cargo/rig.toml` (Raptor Lake) and sets `LARP_TITLE_DATA`.
- Launcher: `cd launcher && npm ci && npm run tauri build -- --no-bundle`.
- Checks: `cargo xtask policy`, `cargo clippy --workspace --all-targets --locked`,
  `cargo test --workspace --locked`, and `npm test` in `launcher/`.
- Windows-only in practice. From Linux, type-check with the target `x86_64-pc-windows-msvc` and a
  stub `clang-cl` for the C/C++ build scripts; tests need Windows (CI).
- `*.ps1` and `*.cmd` are CRLF, everything else LF (`.gitattributes`).
