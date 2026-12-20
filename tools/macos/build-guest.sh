#!/usr/bin/env bash
# Build the x64 guest with the repository's public stubs. Never install Wine,
# modify a bottle, or overwrite a Windows package or an existing user folder.
set -euo pipefail
usage() {
  echo 'Usage: bash tools/macos/build-guest.sh [--debug] NEW_FOLDER'
  echo 'Optional: CAUSEWAY_HELPER_DXC or CAUSEWAY_DXC_LIBRARY (trusted absolute path).'
}
fail() { echo "Causeway: $*" >&2; exit 1; }

profile=release
if [[ ${1:-} == --debug ]]; then profile=debug; shift; fi
if [[ ${1:-} == --help ]]; then usage; exit 0; fi
if [[ $# != 1 || -z $1 ]]; then usage >&2; exit 2; fi
out=$1
case "$out" in /*) ;; *) out=$PWD/$out ;; esac
[[ ! -e $out && ! -L $out ]] || fail "Choose a new folder, outside the repository."
parent=$(cd -P "$(dirname "$out")" && pwd) || fail "Create the parent directory first."
out=$parent/$(basename "$out")
cd -P "$(dirname "$0")/../.."
case "$out/" in "$PWD/"*) fail "Keep the guest package outside the source tree." ;; esac

target=x86_64-pc-windows-gnullvm
export ZIG="${ZIG:-zig}"
command -v "$ZIG" >/dev/null || fail "Install Zig 0.15.2 or set ZIG to its absolute path."
[[ $("$ZIG" version) == 0.15.2 ]] || fail "Use Zig 0.15.2 for the pinned MinGW headers and C++ runtime."
command -v rustup >/dev/null || fail "Install rustup first."
if [[ -n ${CAUSEWAY_HELPER_DXC:-} && -n ${CAUSEWAY_DXC_LIBRARY:-} ]]; then
  fail "Choose either a DXC executable or a DXC library."
fi
if [[ -n ${CAUSEWAY_HELPER_DXC:-} ]]; then
  [[ $CAUSEWAY_HELPER_DXC == /* && -f $CAUSEWAY_HELPER_DXC && -x $CAUSEWAY_HELPER_DXC ]] ||
    fail "Set CAUSEWAY_HELPER_DXC to a trusted executable's absolute path."
fi
if [[ -n ${CAUSEWAY_DXC_LIBRARY:-} ]]; then
  [[ $CAUSEWAY_DXC_LIBRARY == /* && -f $CAUSEWAY_DXC_LIBRARY ]] ||
    fail "Set CAUSEWAY_DXC_LIBRARY to a trusted library's absolute path."
fi
rustup toolchain install --no-self-update
compiler=$(rustup which rustc)
export PATH="$(dirname "$compiler"):$PATH"
rustup target add "$target"
unset LARP_TITLE_DATA LARP_SHADERS_DIR LARP_SHADERS_610_DIR RUSTFLAGS CARGO_ENCODED_RUSTFLAGS
export CARGO_TARGET_DIR="$PWD/target/guest"
export CAUSEWAY_LOADER_PROBE=1
bin=$CARGO_TARGET_DIR/bin
mkdir -p "$bin"
if [[ -n ${CAUSEWAY_DXC_LIBRARY:-} ]]; then
  # The compiler is a build-host tool, independent of the guest target.
  # Never scan app bundles or change the installed toolkit.
  export CAUSEWAY_HELPER_DXC="$bin/dxc-library"
  flags=(-std=c++17 -O2 -Wall -Wextra -Werror tools/macos/dxc-library.cpp -o "$CAUSEWAY_HELPER_DXC")
  if [[ $(uname -s) == Darwin ]]; then
    arch=arm64
    if ! lipo "$CAUSEWAY_DXC_LIBRARY" -verify_arch arm64 2>/dev/null; then
      lipo "$CAUSEWAY_DXC_LIBRARY" -verify_arch x86_64 ||
        fail "The DXC library needs an arm64 or x86_64 slice."
      arch=x86_64
      echo "The selected DXC library is Intel-only. The build tool will need Rosetta."
    fi
    xcrun clang++ -arch "$arch" "${flags[@]}"
  else
    c++ "${flags[@]}" -ldl
  fi
fi
if [[ -n ${CAUSEWAY_HELPER_DXC:-} ]]; then
  echo "Building both sizes of the layer's parallel argument clamp with the selected DXC."
fi
for name in zcc zcxx zar zlink llvm-dlltool x86_64-w64-mingw32-dlltool dlltool; do
  ln -sf "$PWD/tools/macos/zig-tool.sh" "$bin/$name"
done
export PATH="$bin:$PATH"
export CC_x86_64_pc_windows_gnullvm="$bin/zcc"
export CXX_x86_64_pc_windows_gnullvm="$bin/zcxx"
export CXXSTDLIB_x86_64_pc_windows_gnullvm=c++
export AR_x86_64_pc_windows_gnullvm="$bin/zar"
# mimalloc prints the build date in its release diagnostic. Give clang a
# reproducible timestamp and allow this one warning for target C code.
export SOURCE_DATE_EPOCH="${SOURCE_DATE_EPOCH:-$(git log -1 --format=%ct 2>/dev/null || echo 0)}"
export CFLAGS_x86_64_pc_windows_gnullvm="-Wno-error=date-time"
export CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER="$bin/zlink"
export CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_RUSTFLAGS='-C target-cpu=x86-64-v3'
if [[ $profile == release ]]; then
  cargo build --release --locked --target "$target" -p larp
else
  CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked --target "$target" -p larp --config 'profile.dev.package."*".opt-level=0'
fi
mkdir "$out"
mkdir -p "$out/play/bin"
cp "$CARGO_TARGET_DIR/$target/$profile/larp.exe" "$out/play/bin/"
cp layer-version.txt LICENSE COPYRIGHT-GIMZZY.txt CREDITS.md CREDITS-HOMIE.txt THIRD-PARTY-NOTICES.txt "$out/"
echo "Choose this Causeway folder in the Mac launcher: $out"
echo "Local guest build ($profile), without title data, replacement shaders or runtimes."
