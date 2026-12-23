#!/usr/bin/env bash
# Build once on Apple Silicon. The destination holds the ZIP, a checksum
# and a tested extraction. No user profile, Wine installation or title.
set -euo pipefail
usage() {
  echo 'Usage: bash tools/macos/make-kit.sh [--test] [--debug-guest] NEW_DIRECTORY'
  echo '  --test          Include the workspace, launcher and browser tests.'
  echo '  --debug-guest   Use a quicker debug guest with release Mac tools.'
}
fail() { echo "Causeway: $*" >&2; exit 1; }

tests=no
guest=release
while [[ $# -gt 0 ]]; do
  case "$1" in
    --test) tests=yes ;;
    --debug-guest) guest=debug ;;
    -h|--help) usage; exit 0 ;;
    -*) usage >&2; exit 2 ;;
    *) break ;;
  esac
  shift
done
if [[ $# != 1 || -z $1 ]]; then usage >&2; exit 2; fi
out=$1
[[ ! -e $out && ! -L $out ]] || fail "Choose a new output directory."
parent=$(cd -P "$(dirname "$out")" && pwd) || fail "Create the parent directory first."
out=$parent/$(basename "$out")
cd -P "$(dirname "$0")/../.."
case "$out/" in "$PWD/"*) fail "Choose a destination outside the checkout." ;; esac
[[ $(uname -s) == Darwin && $(uname -m) == arm64 ]] || fail "Build the kit on Apple Silicon."
command -v "${ZIG:-zig}" >/dev/null || fail "Install Zig 0.15.2 or set ZIG to its absolute path."
[[ $("${ZIG:-zig}" version) == 0.15.2 ]] || fail "Use Zig 0.15.2."

# Build the app and both tools from this source tree. Keep the kit
# independent of any personal Windows package or private data directory.
unset CARGO_TARGET_DIR CARGO_BUILD_TARGET LARP_TITLE_DATA LARP_SHADERS_DIR LARP_SHADERS_610_DIR
export MACOSX_DEPLOYMENT_TARGET=13.0
revision=$(git rev-parse --verify HEAD)
if [[ $tests == yes ]]; then
  bash tools/macos/build.sh --test --rosetta
else
  bash tools/macos/build.sh --rosetta
fi
compiler=$(rustup which rustc)
export PATH="$(dirname "$compiler"):$PATH"
cargo build --locked --release -p xtask
stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT
root="$stage/Causeway Mac"
mkdir -p "$root/Tools"
if [[ $guest == debug ]]; then
  bash tools/macos/build-guest.sh --debug "$root/Guest"
else
  bash tools/macos/build-guest.sh "$root/Guest"
fi
ditto launcher/src-tauri/target/release/bundle/macos/Causeway.app "$root/Causeway.app"
cp target/release/larp target/release/xtask target/macos/rosetta tools/macos/{kit,verify,compare,comparison}.mjs "$root/Tools/"
cp docs/macos-kit.md "$root/Read Me.md"
cp LICENSE COPYRIGHT-GIMZZY.txt CREDITS.md CREDITS-HOMIE.txt THIRD-PARTY-NOTICES.txt "$root/"
[[ $(git rev-parse --verify HEAD) == "$revision" ]] || fail "The checkout changed during the build. Rebuild the kit."
node tools/macos/kit.mjs create "$root" "$guest"

# Use a single archive to preserve bundles and UNIX execute bits. Validate
# what the other Mac will receive, including the copied signature.
mkdir "$out"
ditto -c -k --keepParent "$root" "$out/Causeway-Mac.zip"
ditto -x -k "$out/Causeway-Mac.zip" "$out"
copy="$out/Causeway Mac"
node tools/macos/kit.mjs check "$copy"
codesign --verify --deep --strict "$copy/Causeway.app"
exe="$copy/Causeway.app/Contents/MacOS/causeway"
for tool in "$exe" "$copy/Tools/larp" "$copy/Tools/xtask"; do
  [[ -x $tool ]] || fail "An extracted Mac tool lost its executable permission."
  lipo "$tool" -verify_arch arm64
done
file "$copy/Guest/play/bin/larp.exe" | grep -E 'PE32\+.*x86-64'
[[ -x "$copy/Tools/rosetta" ]] || fail "The extracted Rosetta tool is not executable."
lipo "$copy/Tools/rosetta" -verify_arch x86_64
codesign --verify --strict "$copy/Tools/rosetta"
cmp "$copy/Tools/rosetta" "$copy/Causeway.app/Contents/Helpers/causeway-rosetta"
mkdir "$stage/Profile"
(
  cd "$copy"
  unset CFFIXED_USER_HOME
  export HOME="$stage/Profile"
  "$exe" --dry-run
  Tools/larp metal-info
  Tools/xtask metal-csv --help >/dev/null
  node Tools/compare.mjs --help >/dev/null
)
(cd "$out" && shasum -a 256 Causeway-Mac.zip > Causeway-Mac.zip.sha256)
echo "Verified kit in $out"
echo "Keep the ZIP and checksum together. Start with Causeway Mac/Read Me.md."
