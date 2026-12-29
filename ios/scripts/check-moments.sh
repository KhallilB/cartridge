#!/bin/bash
# Proves a running game moves between the desktop's emulator and the iPhone's.
# Every build here writes a moment of each made-up game, and every build plays 60 frames on from it.
# With CARTRIDGE_PROBE_BREAK=1 the Swift builds spoil one byte, and this must fail.
# With CARTRIDGE_PROBE_ALL=1 it also fails when a build can't run here.
set -euo pipefail

ios=$(cd "$(dirname "$0")/.." && pwd)
root=$(dirname "$ios")
here=$(mktemp -d)
simulator=
passed=
finish() {
  [ -z "$simulator" ] || xcrun simctl delete "$simulator" || true
  rm -rf "$here"
  [ -n "$passed" ] || exit 1
}
trap finish EXIT
export TZ=UTC SIMCTL_CHILD_TZ=UTC SIMCTL_CHILD_CARTRIDGE_PROBE_BREAK=${CARTRIDGE_PROBE_BREAK:-}

games=(homebrew battery flash play-test)
builds=(rust-arm64 rust-x86_64 swift-arm64 swift-x86_64 swift-simulator)

stop() {
  echo "check-moments: $*" >&2
  exit 1
}

# The type of an iPhone this Mac has a simulator for, on iOS 26 or later. CARTRIDGE_SIMULATOR names another type.
iphone() {
  [ -z "${CARTRIDGE_SIMULATOR:-}" ] || { echo "$CARTRIDGE_SIMULATOR" && return; }
  xcrun simctl list devices available -j >"$here/devices.json" || {
    echo "check-moments: simctl could not list devices" >&2
    return 1
  }
  python3 - "$here/devices.json" <<'PYTHON'
import json, re, sys

try:
    with open(sys.argv[1]) as inventory:
        devices = json.load(inventory)["devices"]
    for runtime, entries in sorted(devices.items()):
        # The two-screen iPhone has its own runtime with a nonnumeric suffix.
        version = re.search(r"\.SimRuntime\.iOS-(\d+)(?:-\d+)*$", runtime)
        if not version or int(version[1]) < 26:
            continue
        if not isinstance(entries, list):
            raise ValueError
        for device in entries:
            kind = device["deviceTypeIdentifier"]
            available = device.get("isAvailable", True)
            if not isinstance(kind, str) or not isinstance(available, bool):
                raise ValueError
            if ".iPhone-" in kind and available:
                print(kind)
                sys.exit(0)
except (ValueError, KeyError, AttributeError, TypeError):
    sys.exit("check-moments: invalid simctl device inventory")
sys.exit("check-moments: no available iPhone on iOS 26 or later")
PYTHON
}

on_mac() { [ "$(uname)" = Darwin ]; }

# Whether this machine can run the build at all. A build that then fails to compile stops the check.
can_run() {
  local arch=${1#*-}
  if [ "$1" = swift-simulator ]; then
    on_mac && [ "$(sysctl -n hw.optional.arm64 2>/dev/null)" = 1 ] || return 1
    if phone_type=$(iphone); then return 0; fi
    [ -z "${CARTRIDGE_PROBE_ALL:-}" ] || stop "swift-simulator is required"
    return 1
  fi
  if [ "$arch" != "$(uname -m)" ]; then
    on_mac && arch "-$arch" /usr/bin/true 2>/dev/null || return 1
  fi
  case $1 in
  rust-*) ! on_mac || (cd "$root" && rustup target list --installed) | grep -q "^$(rust_target "$arch")$" ;;
  swift-*) command -v swift >/dev/null ;;
  esac
}

rust_target() { echo "${1/arm64/aarch64}-apple-darwin"; }

swift_probe() { # options for swift build
  local options=(--package-path "$ios/CartridgeKit" -c release --product moment-probe "$@")
  swift build "${options[@]}" >&2 || return 1
  echo "$(swift build "${options[@]}" --show-bin-path)/moment-probe"
}

# Prints where the built probe is.
build_probe() {
  local arch=${1#*-} target=()
  case $1 in
  rust-*)
    # Always named on a Mac, where cargo itself may be the Intel one.
    ! on_mac || target=(--target "$(rust_target "$arch")")
    (cd "$root" && cargo build -p cartridge --example moment_probe --features made-up-games \
      --message-format json-render-diagnostics ${target[@]+"${target[@]}"}) |
      sed -n 's/.*"name":"moment_probe".*"executable":"\([^"]*\)".*/\1/p'
    ;;
  swift-simulator)
    swift_probe --triple arm64-apple-ios26.0-simulator --sdk "$(xcrun --sdk iphonesimulator --show-sdk-path)"
    ;;
  swift-*)
    ! on_mac || target=(--arch "$arch")
    swift_probe ${target[@]+"${target[@]}"}
    ;;
  esac
}

probe() { # build, then what to ask it
  local build=$1
  shift
  if [ "$build" = swift-simulator ]; then
    xcrun simctl spawn "$simulator" "$(cat "$here/$build.path")" "$@"
  else
    "$(cat "$here/$build.path")" "$@"
  fi
}

if [ "${1:-}" = --self-test ]; then
  . "$ios/scripts/check-moments-tests.sh"
  passed=1
  exit 0
fi

# Swift links the core as it was last built, so bring it up to date.
! on_mac || "$ios/scripts/build-core.sh" >&2 || stop "the emulator doesn't build"
mkdir -p "$root/dist"

ready=()
for build in "${builds[@]}"; do
  can_run "$build" || continue
  build_probe "$build" >"$here/$build.path" || stop "$build doesn't build"
  [ -x "$(cat "$here/$build.path")" ] || stop "$build made no probe"
  arch=${build#*-}
  ! on_mac || [ "$(lipo -archs "$(cat "$here/$build.path")")" = "${arch/simulator/arm64}" ] ||
    stop "$build was built for another processor"
  ready+=("$build")
done
[[ " ${ready[*]-} " == *" rust-"* && " ${ready[*]-} " == *" swift-"* ]] ||
  stop "needs a desktop build and an iPhone build, but this machine runs: ${ready[*]-none}"
if [[ " ${ready[*]} " == *" swift-simulator "* ]]; then
  simulator=$(xcrun simctl create cartridge-moments "$phone_type")
  xcrun simctl bootstatus "$simulator" -b >/dev/null
fi

for build in "${ready[@]}"; do
  [[ $build != rust-* ]] || { probe "$build" games "$here" && break; }
done
for game in "${games[@]}"; do
  for writer in "${ready[@]}"; do
    probe "$writer" write "$here/$game" "$here/$game.$writer" || stop "$writer can't write a moment of $game"
  done
done

wrong=0
printf '| Written by | Played by |'
printf ' %s |' "${games[@]}"
printf '\n| --- | --- |'
printf ' --- |%.0s' "${games[@]}"
echo
for writer in "${builds[@]}"; do
  for player in "${builds[@]}"; do
    printf '| %s | %s |' "$writer" "$player"
    for game in "${games[@]}"; do
      result='not run'
      if [[ " ${ready[*]} " == *" $writer "* && " ${ready[*]} " == *" $player "* ]]; then
        result=same
        played=$here/played
        if ! probe "$player" play "$here/$game" "$here/$game.$writer" >"$played" 2>"$here/said"; then
          result=FAILED
          cat "$here/said" >&2
        elif [ "$(grep -cE '^(pictures|state|save|sound) [0-9a-f]{64}$' "$played")" != 4 ]; then
          result=FAILED
        elif [ ! -e "$here/$game.first" ]; then
          cp "$played" "$here/$game.first"
        elif ! cmp -s "$played" "$here/$game.first"; then
          result=DIFFERS
          diff "$here/$game.first" "$played" >&2 || true
        fi
        [ "$result" = same ] || wrong=1
      fi
      printf ' %s |' "$result"
    done
    echo
  done
done
[ $wrong = 0 ] || stop "a running game doesn't move between these builds"
[ -z "${CARTRIDGE_PROBE_ALL:-}" ] || [ ${#ready[@]} = ${#builds[@]} ] || stop "not every build ran"
passed=1
echo "check-moments: a running game moves between: ${ready[*]}"
