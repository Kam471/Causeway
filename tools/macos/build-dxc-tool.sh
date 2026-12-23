#!/usr/bin/env bash
# Compile a local, build-host DXC adapter. No Wine, Zig or Windows SDK.
set -euo pipefail
cd -P "$(dirname "$0")/../.."
fail() { echo "Causeway: $*" >&2; exit 1; }
if [[ ${1:-} == --help ]]; then
  echo 'Usage: CAUSEWAY_DXC_LIBRARY=/absolute/path/to/library bash tools/macos/build-dxc-tool.sh'
  exit 0
fi
[[ $# == 0 ]] || fail "Use --help for usage."
[[ ${CAUSEWAY_DXC_LIBRARY:-} == /* && -f ${CAUSEWAY_DXC_LIBRARY:-} ]] ||
  fail "Set CAUSEWAY_DXC_LIBRARY to a trusted library's absolute path."
out="$PWD/target/guest/bin/dxc-library"
mkdir -p "$(dirname "$out")"
flags=(-std=c++17 -O2 -Wall -Wextra -Werror tools/macos/dxc-library.cpp -o "$out")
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
