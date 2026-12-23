#!/usr/bin/env bash
# Build an Apple Silicon developer preview from this checkout. Works in the
# macOS system Bash (3.2). No title, Wine, SDK downloads or profile required.
set -euo pipefail
cd "$(dirname "$0")/../.."

usage() {
  echo "Usage: bash tools/macos/build.sh [--test] [--hardware] [--rosetta]"
  echo "  --test      Also run the portable suites and Chromium UI tests."
  echo "  --hardware  Also exercise Metal on this Mac after the build finishes."
  echo "  --rosetta   Include the Intel CPU test. Does not run or install Rosetta."
}
tests=no
hardware=no
rosetta=no
for arg in "$@"; do
  case "$arg" in
    --test) tests=yes ;;
    --hardware) hardware=yes ;;
    --rosetta) rosetta=yes ;;
    -h|--help) usage; exit 0 ;;
    *) usage >&2; exit 2 ;;
  esac
done
fail() { echo "Causeway: $*" >&2; exit 1; }

[[ $(uname -s) == Darwin ]] || fail "Build the app on macOS. See docs/macos.md for Linux checks."
[[ $(uname -m) == arm64 ]] || fail "Use a native Apple Silicon terminal. Turn off Open using Rosetta for Terminal."
xcode-select -p >/dev/null || fail "Install the Xcode Command Line Tools with xcode-select --install."
for tool in rustup cargo node npm; do
  command -v "$tool" >/dev/null || fail "Missing $tool. See docs/macos.md."
done
node -e 'const [major, minor] = process.versions.node.split(".").map(Number)
  process.exit(major > 22 || (major === 22 && minor >= 18) ? 0 : 1)' ||
  fail "Install Node 22.18 or newer."
# Keep build and staging paths predictable even in a cross-compilation shell.
unset CARGO_TARGET_DIR CARGO_BUILD_TARGET LARP_TITLE_DATA LARP_SHADERS_DIR LARP_SHADERS_610_DIR
export MACOSX_DEPLOYMENT_TARGET=13.0
rustup toolchain install --no-self-update
# A package-manager rustc may precede rustup. Use the pinned binaries for
# both workspaces, including Cargo launched by the Tauri CLI.
compiler=$(rustup which rustc)
export PATH="$(dirname "$compiler"):$PATH"
host=$(rustc --print host-tuple)
echo "Building with $(rustc --version) on $host"
[[ $host == aarch64-apple-darwin ]] || fail "Use the arm64 Apple rustup toolchain."
cargo xtask policy
# Only source information enters the local comparison. A source archive
# or an unidentifiable tree stays unknown. Never embed a checkout path.
unset CAUSEWAY_MAC_REVISION CAUSEWAY_MAC_MODIFIED
if [[ $(git rev-parse --show-toplevel 2>/dev/null) == "$(pwd -P)" ]] &&
   revision=$(git rev-parse --verify HEAD 2>/dev/null) && [[ $revision =~ ^[a-f0-9]{40}$ ]]; then
  export CAUSEWAY_MAC_REVISION=$revision
  if changes=$(git status --porcelain --untracked-files=normal 2>/dev/null); then
    if [[ -z $changes ]]; then export CAUSEWAY_MAC_MODIFIED=0; else export CAUSEWAY_MAC_MODIFIED=1; fi
  fi
fi
if [[ $tests == yes ]]; then
  node --test tools/macos/verify.test.mjs
  # The command-line tools alone may lack Apple's offline Metal compiler.
  # Where available, check the same MSL we embed even on headless builders.
  if xcrun --sdk macosx metal --version >/dev/null 2>&1; then
    mkdir -p target/metal-check
    for source in crates/larp-metal/src/*.metal crates/larp-metal/src/texture/*.metal; do
      xcrun --sdk macosx metal -std=metal3.0 -mmacosx-version-min=13.0 -c "$source" \
        -o "target/metal-check/$(basename "$source" .metal).air"
    done
  else
    echo "Offline Metal compiler unavailable. Hardware checks use the runtime compiler."
  fi
  cargo clippy --workspace --all-targets --locked
  cargo test --workspace --locked --no-fail-fast
fi
cargo build --release --locked -p larp
target/release/larp --help >/dev/null
target/release/larp config
target/release/larp shader-check
target/release/larp metal-info
(
  cd launcher
  npm ci --no-audit --no-fund
  if [[ $tests == yes ]]; then
    npm run build:macos
    npm test
    npm run test:ui:macos
    (cd src-tauri && cargo test --locked)
  fi
  # The macOS Tauri overlay builds the page before packaging.
  npm run tauri build -- --bundles app
)
app=launcher/src-tauri/target/release/bundle/macos/Causeway.app
exe="$app/Contents/MacOS/causeway"
[[ -x $exe ]] || fail "Missing launcher in $app."
lipo "$exe" -verify_arch arm64
if [[ $rosetta == yes ]]; then
  bash tools/macos/build-rosetta.sh
  mkdir -p "$app/Contents/Helpers"
  cp target/macos/rosetta "$app/Contents/Helpers/causeway-rosetta"
  # The nested helper is already signed. Seal this ad hoc development
  # app again after adding the helper, then verify the entire bundle.
  codesign --force --sign - "$app"
fi
codesign --verify --deep --strict "$app"
# Don't parse a user's existing settings in a build check.
temp_home=$(mktemp -d)
trap 'rmdir "$temp_home" 2>/dev/null || true' EXIT
HOME="$temp_home" "$exe" --dry-run
"$exe" --metal-info
if [[ $hardware == yes ]]; then
  cargo test --locked -p larp-metal gpu_matches_reference -- --ignored --nocapture
  cargo test --locked -p larp-metal gpu_mip_arrays_and_volumes -- --ignored --nocapture
  cargo test --locked -p larp-gpu gpu_draw_checks_both_triangles -- --ignored --nocapture
  cargo test --locked -p larp-metal gpu_indexed_rendering -- --ignored --nocapture
  node tools/macos/verify.mjs
fi
printf '\nVerified local app. Open it with\n  open "%s"\n' "$app"
