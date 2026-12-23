#!/usr/bin/env bash
# Make a baseline x86 helper for Apple Silicon. Building it needs no Wine
# prefix and never invokes Rosetta or installs software from Apple.
set -euo pipefail
cd "$(dirname "$0")/../.."
if [[ $# != 0 || $(uname -s) != Darwin || $(uname -m) != arm64 ]]; then
  echo 'Run bash tools/macos/build-rosetta.sh on a Mac in an arm64 terminal.' >&2
  exit 2
fi
export MACOSX_DEPLOYMENT_TARGET=13.0
rustup toolchain install --no-self-update
rustup target add x86_64-apple-darwin
mkdir -p target/macos
exe=target/macos/rosetta
"$(rustup which rustc)" --edition 2024 --target x86_64-apple-darwin \
  -C target-cpu=x86-64 -O tools/macos/rosetta.rs -o "$exe"
lipo "$exe" -verify_arch x86_64
codesign --force --sign - "$exe"
codesign --verify --strict "$exe"
echo "Built $exe. To test an installed Rosetta, run ROSETTA_ADVERTISE_AVX=1 $exe"
