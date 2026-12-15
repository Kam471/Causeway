# releasing causeway

For the rig thread. One GitHub release on `Kam471/Causeway` carries three assets:

- the launcher setup: `Causeway_<version>_x64-setup.exe` (per-machine, Program Files, start menu shortcut)
- the game build zip: `Causeway-<build>.zip`
- `SHA256SUMS`: one `<sha256>  <file name>` line per asset

The launcher reads `releases/latest`, takes the asset whose name has `setup` and ends in `.exe`, reads its
version from the file name (`Causeway_0.2.0_x64-setup.exe` gives 0.2.0; the tag is the fallback), and
installs it only when `SHA256SUMS` lists that file with a matching hash. So:

- the setup must be in the release marked **latest**. A release without a setup (title data, a build
  only) makes the launcher say "the latest release has no launcher setup" and offer nothing.
  Mark those as pre-releases, or attach the setup to every release.
- `SHA256SUMS` must be named exactly that (any name starting with `SHA256SUMS` works) and list the
  setup by its exact file name.

## 1. bump the version

The same version in all three:

- `src-tauri/tauri.conf.json` (`version`)
- `src-tauri/Cargo.toml` (`version`)
- `package.json` (`version`)

## 2. check

```powershell
cd C:\GTA6\src\causeway-launcher
tasklist | findstr larp-200          # must print nothing: no builds while the game runs
npx tsc --noEmit
npm test
cd src-tauri; cargo test; cd ..
```

## 3. build the setup

```powershell
npm run tauri build -- --bundles nsis
```

Output: `src-tauri\target\release\bundle\nsis\Causeway_<version>_x64-setup.exe`.

## 4. hashes

```powershell
$v = '0.2.0'                         # the version from step 1
$build = 'Causeway-v1.0.1.zip'       # the game build zip, already made
$out = 'C:\GTA6\release'
New-Item -ItemType Directory -Force $out | Out-Null
Copy-Item "src-tauri\target\release\bundle\nsis\Causeway_${v}_x64-setup.exe" $out
Copy-Item "C:\path\to\$build" $out
Push-Location $out
Get-ChildItem -File | Where-Object Name -ne 'SHA256SUMS' | ForEach-Object {
  '{0}  {1}' -f (Get-FileHash $_.FullName -Algorithm SHA256).Hash.ToLower(), $_.Name
} | Set-Content -Encoding ascii SHA256SUMS
Get-Content SHA256SUMS
Pop-Location
```

## 5. publish

```powershell
cd C:\GTA6\release
gh release create "launcher-v$v" `
  "Causeway_${v}_x64-setup.exe" $build SHA256SUMS `
  -R Kam471/Causeway --title "Causeway $v" --notes "launcher $v and game build $build" --latest
```

Afterwards, from another pc or a fresh install: settings > about > check now should offer `$v`.

## add-on hashes (deps.rs)

An add-on is installed only when it is pinned, by the zip's `sha256` or by `files` (the sha256 of
files inside the zip, checked after unpacking and before anything is copied). Unpinned, the launcher
shows "waiting for a verified hash". Pinned now: VISE (`vise_core.dll`) and native settings
(`NativeSettings.asi`), from the rig's own source builds; VC++ is not. To pin a zip: download the exact `url` from `src-tauri/src/deps.rs`, check it
(the upstream SHA256SUMS or GitHub's asset digest, and a look inside the zip), then put its
`Get-FileHash -Algorithm SHA256` (lowercase) in `sha256` and the byte count in `size`, and release.

- VC++: `aka.ms/vs/17/release/vc_redist.x64.exe` moves to each new Microsoft build, so a pinned hash
  goes stale and the row then fails with "does not match its hash". Re-pin with each launcher release.
- VISE and native settings: the zip's layout decides what lands in `play\bin\vise\`; a single top folder is
  dropped (VISE 0.6.0 names its bundle folder as an explicit prefix, and only entries under it land).
  Check that `vise_core.dll` ends up directly in `bin\vise\` and `NativeSettings.asi` in
  `bin\vise\plugins\`. Updating VISE never empties plugins: NativeSettings and the player's
  vise.ini / menu settings / locales stay (the keep list in deps.rs).
- sixm is not downloaded by the launcher: `multiplayer.ps1` fetches and checks it on the first start
  (its zip pin in deps.rs is for reference). Settings has two sixm switches: "keep sixm up to date"
  (off writes `%LOCALAPPDATA%\larp\mods-data\sixm\no-update.txt`) and "rejoin the last server"
  (off writes `no-autojoin.txt` there).
