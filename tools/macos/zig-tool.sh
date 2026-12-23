#!/usr/bin/env bash
# Cargo, rustc, and cc-rs find this adapter under the tool names installed
# in target/guest/bin. Zig supplies MinGW headers, import libs, libc++ and
# a matching UCRT. Mixing rustc's default MSVCRT flags into that link fails.
set -eu
case "${0##*/}" in
  *dlltool) exec "$ZIG" dlltool "$@" ;;
  zar) exec "$ZIG" ar "$@" ;;
  zcc) tool=cc ;;
  zcxx|zlink) tool=c++ ;;
  *) echo "Run build-guest.sh instead." >&2; exit 2 ;;
esac
args=()
for arg in "$@"; do
  case "$arg" in
    --target=*windows*|-nolibc|--unwindlib=none|-lmsvcrt|-lmingw32|-lmingwex|-lunwind|-lc++) ;;
    *) args+=("$arg") ;;
  esac
done
exec "$ZIG" "$tool" -target x86_64-windows-gnu "${args[@]}"
