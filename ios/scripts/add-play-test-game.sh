#!/bin/bash
# Run by Xcode. Puts the made-up game in debug and measuring builds of the app, and nothing in release builds.
set -euo pipefail

out="$TARGET_BUILD_DIR/$UNLOCALIZED_RESOURCES_FOLDER_PATH/play-test"
if [ "$CONFIGURATION" != Debug ] && [[ " ${SWIFT_ACTIVE_COMPILATION_CONDITIONS:-} " != *" METER "* ]]; then
  rm -f "$out"
  exit 0
fi
root=$(cd "$(dirname "$0")/../.." && pwd)
made=$(mktemp -d)
trap 'rm -rf "$made"' EXIT
cd "$root"
# The bundle step of cargo's build needs this folder.
mkdir -p dist
# A clean environment, since Xcode's settings for iPhone would break a build for this Mac.
extra=$([ -d /opt/homebrew/opt/rustup/bin ] && printf ':/opt/homebrew/opt/rustup/bin' || true)
env -i HOME="$HOME" PATH="$HOME/.cargo/bin${extra}:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin" \
  ${LIBCLANG_PATH:+LIBCLANG_PATH="$LIBCLANG_PATH"} \
  cargo run -q -p cartridge --example moment_probe --features made-up-games -- games "$made"
cp "$made/play-test" "$out"
