#!/usr/bin/env bash
# Integration test on a disposable GitHub-hosted macOS runner. Leave Wine,
# HOME, prefix, profile and logs outside the kit, build caches and checkout.
set -euo pipefail
if [[ ${GITHUB_ACTIONS:-} != true || ${RUNNER_ENVIRONMENT:-} != github-hosted ||
      ${RUNNER_OS:-} != macOS || $(uname -m) != arm64 || -z ${RUNNER_TEMP:-} || $# != 1 ]]; then
  echo 'Only for hosted Apple Silicon CI. For a Mac see docs/macos-testing.md.' >&2
  exit 2
fi
checkout=$(cd "$(dirname "$0")/../.." && pwd -P)
tool_home=$HOME
kit=$(cd "$1" && pwd -P)
app="$kit/Causeway.app/Contents/MacOS/causeway"
[[ -x $app && -f "$kit/Guest/play/bin/larp.exe" ]]
umask 077
work=$(mktemp -d "$RUNNER_TEMP/guest-integration.XXXXXX")
cd "$work"

# Wine Stable 11.0_1 for x64, verified against the upstream release digest
# and Homebrew's wine-stable cask. Only the runner uses this distribution.
# These checks do not use GStreamer, Mono, Gecko or a D3DMetal runtime.
url=https://github.com/Gcenx/macOS_Wine_builds/releases/download/11.0_1/wine-stable-11.0_1-macos-x64.tar.xz
curl --fail --silent --show-error --location --proto '=https' --retry 2 \
  --max-time 180 --max-filesize 185303032 "$url" --output wine.tar.xz
echo 'b50dc50ec7f41d58b115a6b685d4d1315ba3c797bd3aa0f49213f2703cb82388  wine.tar.xz' | shasum -a 256 -c -
tar -xf wine.tar.xz
bin="$work/Wine Stable.app/Contents/Resources/wine/bin"
wine="$bin/wine"
lipo "$wine" -verify_arch x86_64
export HOME="$work/Empty home" WINEPREFIX="$work/Private prefix"
export ROSETTA_ADVERTISE_AVX=1 WINEDEBUG=-all
export WINEDLLOVERRIDES='mscoree,mshtml,winemenubuilder.exe,winegstreamer,winedbg='
mkdir -p "$HOME/Library/Application Support/Causeway"
"$wine" --version
# Only choose a guest and Wine executable. Have the extracted launcher's
# own setup path initialize a new prefix and verify the 64-bit registry.
node - "$kit/Guest" "$wine" <<'NODE'
const { writeFileSync } = require('node:fs')
const [pkg, wine] = process.argv.slice(2)
writeFileSync(process.env.HOME + '/Library/Application Support/Causeway/macos.json',
  JSON.stringify({ package: pkg, wine }), { flag: 'wx', mode: 0o600 })
NODE
if ! "$app" --create-prefix >setup.log 2>&1; then
  echo 'The packaged launcher could not create its own Wine prefix.' >&2
  for item in '64-bit Wine registry' 'x64 command interpreter' 'Wine drive C' \
    'Cannot map the Mac' 'Wine could not initialize' 'timed out' 'Cannot start the selected Wine'; do
    if grep -qF "$item" setup.log; then echo "Observed $item"; fi
  done
  exit 1
fi
grep -qF 'Selected a new 64-bit Wine prefix.' setup.log
test ! -e "$WINEPREFIX"
profile="$HOME/Library/Application Support/Causeway/macos.json"
WINEPREFIX=$(node -p 'require(process.argv[1]).prefix' "$profile")
[[ "$WINEPREFIX" == "$HOME/Library/Application Support/Causeway/Prefixes/Wine-"* ]]
test -f "$WINEPREFIX/system.reg"
if "$app" --create-prefix >repeat.log 2>&1; then
  echo 'A second setup attempt replaced an existing selection.' >&2
  exit 1
fi
grep -qF 'already selected' repeat.log
echo 'The app initialized a new x64 prefix and refused to replace it.'
# A failing assignment under set -e would discard even the allowlisted
# facts. Show those for every comparison run, keeping its full log local.
check_variant() {
  local result
  if ! result=$("$app" --test-layer "$1"); then
    printf '%s\n' "$result" >&2
    return 1
  fi
  printf '%s\n' "$result"
}
# Share only the synthetic instruction number, offset and failure kind.
# Check both the individual launcher action and the full batch below.
memory_failures() {
  local file item
  for file in "$HOME"/Library/Logs/Causeway/memory-*.log; do
    [[ -f $file ]] || continue
    for item in 'XMemVirtualAlloc failed' 'Map physical page failed' 'Physical aliases did not share' \
      'GetWriteWatch failed' 'Write-watch missed' 'partial commit changed' 'Replace a placeholder' \
      'Commit across private' 'Unexpected Mac memory pressure transition' 'Timed out reading the Mac input test' \
      'Cannot query vector' 'Vector checks require' 'wrong lanes' 'changed registers' \
      'Vector test setup missed a watched page' 'Cannot allocate vector' 'Unexpected instruction test layout' \
      'Cannot translate test instruction' 'Cannot protect vector' 'Cannot synchronize vector' \
      'Cache-line clear' 'Cache write-back' 'Unhandled exception'; do
      if grep -qF "$item" "$file"; then echo "Observed $item"; fi
    done
    grep -Eo 'Split store [0-2] offset ([0-9]|[12][0-9]|3[0-2]) (wrong page \((true|false), (true|false)\)|changed (bytes|flags( \(difference 0x[0-9a-f]{1,8}\))?|registers|vectors))' "$file" || true
  done
}
endpoint=no
for test in paths runtime loader files memory devices gamepads audio spatial; do
  if [[ ( $test == audio || $test == spatial ) && $endpoint != yes ]]; then
    echo 'No default playback endpoint reported. Silent playback still needs testing on a Mac.'
    continue
  fi
  echo "Testing the packaged launcher under Rosetta and Wine ($test)"
  if ! summary=$("$app" --test-layer "$test"); then
    printf '%s\n' "$summary"
    if [[ $test == memory ]]; then memory_failures; fi
    # Only fixed diagnostic strings can leave the disposable home.
    logs="$HOME/Library/Logs/Causeway"
    if [[ -d $logs ]]; then
      for item in 'x86-64-v3 features missing' 'isolated vector check did not pass' \
        'isolated vector check passed' 'arithmetic matched' 'Threads:' 'Exceptions:' \
        'Loader: mapped image' 'Worker TLS' 'Files: two Unicode paths' 'case-insensitive Unicode lookup' \
        'mapped write and flush' 'overlapped tail read' 'Memory: dirty pages' 'Memory: 64 KiB aliases' 'Memory: partial commit' \
        '34 write-watch cases' '99 write-watch cases' '12 write-watch cases' 'write-back loops matched all 20 cases' 'WASAPI:' 'Spatial audio:' 'Raw Input:' 'XInput:'; do
        if grep -qF "$item" "$logs"/*.log; then echo "Observed $item"; fi
      done
    fi
    exit 1
  fi
  printf '%s\n' "$summary"
  if [[ $test == files && ( $summary != *'"hostVerified":true'* || $summary != *'"bytesPerFile":131109'* ) ]]; then
    echo 'Missing native data and cache readback.' >&2
    exit 1
  fi
  if [[ $test == memory && ( $summary != *'"writeBacks":20'* || $summary != *'"wideStores":99'* ||
        $summary != *'"pressureChecks":8'* ) ]]; then
    echo 'Missing translated memory or simulated pressure results.' >&2
    exit 1
  fi
  if [[ $test == memory ]]; then
    # Multiple fresh Windows processes in the same private Wine prefix.
    for attempt in 2 3 4; do
      if ! checked=$(check_variant memory); then
        memory_failures
        exit 1
      fi
      [[ $checked == *'"wideStores":99'* && $checked == *'"pressureChecks":8'* ]]
    done
    echo 'Four memory checks passed with watched pages and simulated pressure.'
  fi
  if [[ $test == spatial && ( $summary != *'"updates":48'* || $summary != *'"objects":2'* ) ]]; then
    echo 'Missing silent spatial object updates.' >&2
    exit 1
  fi
  if [[ $test == spatial ]]; then
    [[ $summary == *'"stereoMix":false'* && $summary == *'"outputRecovery":false'* ]]
    # A fresh process on each pass uses the exact Play import resolver.
    for settings in true:false:false:true false:false:false:true true:false:true:false false:false:false:false \
        true:true:false:true false:false:false:true true:true:true:false false:true:true:false; do
      IFS=: read -r mix pinned cushion retry <<<"$settings"
      node - "$profile" "$mix" "$pinned" "$cushion" "$retry" <<'NODE'
const { readFileSync, writeFileSync } = require('node:fs')
const [file, value, pinned, cushion, retry] = process.argv.slice(2)
const profile = JSON.parse(readFileSync(file, 'utf8'))
profile.options.stereoMix = value === 'true'
profile.options.legacyOutput = pinned === 'true'
profile.options.cushion = cushion === 'true'
profile.options.spatialRetry = retry === 'true'
writeFileSync(file, JSON.stringify(profile))
NODE
      spatial=$(check_variant spatial)
      printf '%s\n' "$spatial"
      recovered=false
      restarted=false
      if [[ $mix == true && $pinned == false ]]; then recovered=true; fi
      if [[ $mix == true && $cushion == true ]]; then restarted=true; fi
      [[ $spatial == *'"bufferRestart":'"$restarted"* ]]
      [[ $spatial == *'"updates":48'* && $spatial == *'"objects":2'* ]]
      [[ $spatial == *'"fullBufferEvents":'* && $spatial == *'"longestDeferralRun":'* ]]
      [[ $spatial == *'"stereoMix":'"$mix"* && $spatial == *'"outputRecovery":'"$recovered"* ]]
      if [[ $mix == false && $retry == true ]]; then
        [[ $spatial == *'"retryAttempts":'* && $spatial == *'"retrySuccesses":'* ]]
      else
        [[ $spatial != *'"retryAttempts":'* && $spatial != *'"retrySuccesses":'* ]]
      fi
      if [[ $mix == true ]]; then
        [[ $spatial == *'"written":12288'* && $spatial == *'"maxFrames":256'* ]]
      fi
    done
  fi
  if [[ $test == gamepads && ( $summary != *'"packets":32'* || $summary != *'"slots":4'* ||
            $summary != *'"snapshot":true'* || $summary != *'"nativePads":'* ||
            $summary != *'"motorReplies":32'* || $summary != *'"hostVerified":true'* ||
            $summary != *'"hapticPads":'* ) ]]; then
    echo 'Missing native snapshot, controller packets or verified motor replies.' >&2
    exit 1
  fi
  if [[ $test == devices ]]; then
    if [[ $summary == *'"audioOutput":true'* ]]; then endpoint=yes; fi
    if [[ $summary != *'"inputMasks":16384'* || $summary != *'"rosettaFocus":true'* ||
          $summary != *'"wheelCases":240'* || $summary != *'"rosettaScroll":true'* ||
          $summary != *'"shortcutCases":30'* || $summary != *'"rosettaKeys":true'* ]]; then
      echo 'Missing synthetic input or Rosetta focus protection.' >&2
      exit 1
    fi
    # Simulate the app switch setting on the disposable CI profile. These
    # are generated events, with no physical key reads or controller writes.
    for legacy in true false true false; do
      node - "$profile" "$legacy" <<'NODE'
const { readFileSync, writeFileSync } = require('node:fs')
const [file, value] = process.argv.slice(2)
const profile = JSON.parse(readFileSync(file, 'utf8'))
profile.options.legacyFocus = value === 'true'
profile.options.legacyKeys = value === 'true'
profile.options.legacyScroll = value === 'true'
writeFileSync(file, JSON.stringify(profile))
NODE
      expected=true
      if [[ $legacy == true ]]; then expected=false; fi
      checked=$(check_variant devices)
      [[ $checked == *'"inputMasks":16384'* && $checked == *"\"rosettaFocus\":$expected"* ]]
      [[ $checked == *'"shortcutCases":30'* && $checked == *"\"rosettaKeys\":$expected"* ]]
      [[ $checked == *'"wheelCases":240'* && $checked == *"\"rosettaScroll\":$expected"* ]]
      echo "Simulated input passed with Rosetta focus, scrolling and keyboard shortcuts $expected."
    done
  fi
done
# Run the same sequence the Checks page starts, including real Metal,
# Rosetta and the fresh Wine prefix. The hosted VM lacks a D3D12 bridge.
info=$("$kit/Tools/larp" metal-info)
if [[ "$info" != *"No default Metal device."* ]]; then
  failed=0
  for attempt in 1 2; do
    if ! "$app" --checks --rosetta --wine --loader >checks.log 2>&1; then
      failed=1
      grep '^FAIL  ' checks.log || true
    fi
  done
  reports=("$HOME"/Library/Logs/Causeway/Checks-*/summary.json)
  if [[ $failed != 0 ]]; then
    # Only publish fixed labels from the two disposable runs. Never copy
    # any guest log text, file name, command line or bundle path into CI.
    node - "${reports[@]}" <<'NODE'
const { existsSync, readFileSync } = require('node:fs')
for (const file of process.argv.slice(2).sort()) {
  if (!existsSync(file)) continue
  const report = JSON.parse(readFileSync(file, 'utf8'))
  const keys = ['pageBytes', 'aliases', 'partialCommit', 'stores', 'wideStores', 'clears', 'writeBacks', 'pressureChecks']
  const memory = report.guest?.memory || {}
  console.log('Memory receipts present:', keys.filter(k => Object.hasOwn(memory, k)).join(', ') || 'none')
}
NODE
    memory_failures
    echo 'The packaged launcher did not complete its checks.' >&2
    exit 1
  fi
  [[ ${#reports[@]} == 2 && -f ${reports[0]} && -f ${reports[1]} ]]
  node - "$(git -C "$checkout" rev-parse HEAD)" "${reports[@]}" <<'NODE'
const { readFileSync, statSync } = require('node:fs')
const [revision, ...files] = process.argv.slice(2)
for (const file of files) {
  const raw = readFileSync(file, 'utf8')
  const report = JSON.parse(raw)
  const valid = report.source === 'launcher' && report.ok && report.cancelled === false &&
    report.checkout === revision && report.graphicsRequested === false &&
    report.compositedPixels === 20992 && report.steps['UI composition'] === 'pass' &&
    report.sampleValues === 416 && report.gradientValues === 384 && report.steps['Sample offsets'] === 'pass' &&
    Object.keys(report.steps).length === 18 && Object.values(report.steps).every(x => x === 'pass') &&
    report.guest.runtime.wineVersion === '11.0' && report.guest.runtime.wineHost === 'Darwin' &&
    report.guest.runtime.translationHint === 'VirtualApple' && report.guest.runtime.rosettaPath === true &&
    report.guest.memory.pressureChecks === 8 && report.guest.devices.shortcutCases === 30 &&
    report.guest.devices.wheelCases === 240 && report.guest.files.hostVerified === true &&
    report.guest.gamepads.hostVerified === true && report.guest.loader.reportPairs === 256 &&
    report.indexedCases > 0 && report.indexedCases === report.generatedCases &&
    !raw.includes(process.env.HOME) && !raw.includes('play/bin') && (statSync(file).mode & 0o777) === 0o600
  if (!valid) throw new Error('The launcher report was incomplete or exposed a private path.')
}
NODE
  node "$kit/Tools/compare.mjs" "${reports[0]}" "${reports[1]}" >comparison.md
  grep -q '^# Causeway Mac comparison' comparison.md
  grep -q 'Wine host | Darwin | Darwin |' comparison.md
  echo 'Packaged launcher checks and summary comparison passed.'
fi
# Exercise the manual import check with the synthetic loader program
# from this build. No game selection in the saved kit profile.
fixtures=("$checkout"/target/guest/x86_64-pc-windows-gnullvm/debug/build/larp-loader-*/out/threads.exe)
[[ -f ${fixtures[0]} ]]
(
  cd "$checkout/launcher/src-tauri"
  HOME="$tool_home" CAUSEWAY_TEST_PACKAGE="$kit/Guest" CAUSEWAY_TEST_WINE="$wine" \
    CAUSEWAY_TEST_PREFIX="$WINEPREFIX" CAUSEWAY_TEST_FIXTURE="${fixtures[0]}" \
    cargo test --locked --offline synthetic_install_maps_into_disposable_directories_without_execution -- --ignored
) >imports.log 2>&1 || { echo 'The manual import test failed with the synthetic program.' >&2; exit 1; }
grep -qF 'test result: ok. 1 passed; 0 failed;' imports.log
echo 'The synthetic install mapped, reported a missing import and stopped without execution.'
"$bin/wineserver" -w
echo 'The packaged app, prefix mapping and translated x64 guest passed.'
