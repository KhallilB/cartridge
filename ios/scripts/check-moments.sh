#!/bin/bash
# Proves a running game moves between the desktop's emulator and the iPhone's.
# Every build here writes a moment of each made-up game, and every build plays 60 frames on from it.
# With CARTRIDGE_PROBE_BREAK=1 the Swift builds spoil one byte, and this must fail.
set -euo pipefail

ios=$(cd "$(dirname "$0")/.." && pwd)
root=$(dirname "$ios")
here=$(mktemp -d)
simulator=
trap '[ -z "$simulator" ] || xcrun simctl delete "$simulator"; rm -rf "$here"' EXIT
export TZ=UTC SIMCTL_CHILD_TZ=UTC SIMCTL_CHILD_CARTRIDGE_PROBE_BREAK=${CARTRIDGE_PROBE_BREAK:-}

games=(homebrew battery flash play-test)
builds=(rust-arm64 rust-x86_64 swift-arm64 swift-x86_64 swift-simulator)

stop() {
  echo "check-moments: $*" >&2
  exit 1
}

# Whether this machine can run the build at all. A build that then fails to compile stops the check.
can_run() {
  local arch=${1#*-}
  if [ "$1" = swift-simulator ]; then
    xcrun --sdk iphonesimulator --show-sdk-path >/dev/null 2>&1
    return
  fi
  if [ "$arch" != "$(uname -m)" ]; then
    arch "-$arch" /usr/bin/true 2>/dev/null || return 1
    [[ $1 != rust-* ]] || rustup target list --installed | grep -q "^$arch-apple-darwin$" || return 1
  fi
  [[ $1 != swift-* ]] || command -v swift >/dev/null
}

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
    [ "$arch" = "$(uname -m)" ] || target=(--target "$arch-apple-darwin")
    (cd "$root" && cargo build -p cartridge --example moment_probe --features made-up-games \
      --message-format json-render-diagnostics ${target[@]+"${target[@]}"}) |
      sed -n 's/.*"name":"moment_probe".*"executable":"\([^"]*\)".*/\1/p'
    ;;
  swift-simulator)
    swift_probe --triple arm64-apple-ios26.0-simulator --sdk "$(xcrun --sdk iphonesimulator --show-sdk-path)"
    ;;
  swift-*)
    [ "$arch" = "$(uname -m)" ] || target=(--arch "$arch")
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

ready=()
for build in "${builds[@]}"; do
  can_run "$build" || continue
  build_probe "$build" >"$here/$build.path" || stop "$build doesn't build"
  [ -x "$(cat "$here/$build.path")" ] || stop "$build made no probe"
  ready+=("$build")
done
[[ " ${ready[*]-} " == *" rust-"* && " ${ready[*]-} " == *" swift-"* ]] ||
  stop "needs a desktop build and an iPhone build, but this machine runs: ${ready[*]-none}"
if [[ " ${ready[*]} " == *" swift-simulator "* ]]; then
  kind=$(xcrun simctl list devicetypes | sed -n 's/^iPhone.*(\(com\.apple[^)]*\))$/\1/p' | tail -1)
  simulator=$(xcrun simctl create cartridge-moments "$kind")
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
echo "check-moments: a running game moves between: ${ready[*]}"
