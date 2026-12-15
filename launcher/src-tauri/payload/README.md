# Installer payload (build input, not committed)

The release workflow fills this folder before building the NSIS setup
(`.github/workflows/release.yml`); `tauri.conf.json` bundles `payload/**/*` into the
setup as resources. Nothing here except this readme is tracked in git.

Layout the launcher provisions from (see `src/payload.rs`):

- `payload/play/**` — copied from `package/play` (the play scripts)
- `payload/Causeway.cmd` — copied from `package/Causeway.cmd`
- `payload/play/bin/larp.exe` — the built layer, from the release `layer` artifact

On first use the launcher copies this tree into the chosen play folder without
overwriting saves, settings or `launcher.json`, and writes `play\bin\payload.json`
(launcher version + layer sha-256) as the marker it refreshes from.
