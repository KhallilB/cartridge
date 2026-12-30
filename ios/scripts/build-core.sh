#!/bin/bash
# Builds the desktop's emulator for iPhone, the simulator and this Mac, from third_party/mgba-build.txt.
# With --self-test, checks what it refuses and builds nothing.
set -euo pipefail

ios=$(cd "$(dirname "$0")/.." && pwd)
root=$(dirname "$ios")
mgba=$root/third_party/mgba
work=$ios/build/work
product=$ios/build/CartridgeCore.xcframework
built_from=$ios/build/built-from.txt

stop() {
  echo "build-core: $*" >&2
  exit 1
}

# Sets commit and flags.
read_settings() {
  local line number=1
  commit='' flags=()
  while IFS= read -r line || [ -n "$line" ]; do
    if [ $number = 1 ]; then
      [[ $line =~ ^commit\ [0-9a-f]{40}$ ]] || stop "line 1 of $1 must be \"commit\" and its 40 digits: $line"
      commit=${line#commit }
    else
      [[ $line == ?*=* ]] || stop "line $number of $1 must be NAME=VALUE: $line"
      flags+=("-D$line")
    fi
    number=$((number + 1))
  done <"$1"
  [ ${#flags[@]} -gt 0 ] || stop "$1 has no settings"
}

check_mgba() { # folder, commit
  local fix="Run: git submodule update --init --recursive" found
  # Without the submodule, git would answer with this repository's own commit.
  [ -f "$1/CMakeLists.txt" ] || stop "$1 is missing. $fix"
  found=$(git -C "$1" rev-parse HEAD)
  [ "$found" = "$2" ] || stop "$1 is at $found, but mgba-build.txt names $2. $fix"
}

build_part() { # iphone, simulator or mac
  local out=$work/$1 sdk oldest arch=(-arch arm64) cmake=(-DCMAKE_OSX_ARCHITECTURES=arm64 -DCMAKE_SYSTEM_NAME=iOS)
  case $1 in
  iphone) sdk=iphoneos oldest=ios26.0 ;;
  simulator) sdk=iphonesimulator oldest=ios26.0-simulator ;;
  mac)
    sdk=macosx oldest=macos14.0
    arch+=(-arch x86_64)
    cmake=("-DCMAKE_OSX_ARCHITECTURES=arm64;x86_64")
    ;;
  esac
  mkdir -p "$out"
  local version=${oldest//[^0-9.]/}
  cmake --fresh -S "$mgba" -B "$out/mgba" -G "Unix Makefiles" -DCMAKE_BUILD_TYPE=Release "${flags[@]}" \
    "-DCMAKE_OSX_SYSROOT=$sdk" "-DCMAKE_OSX_DEPLOYMENT_TARGET=$version" "${cmake[@]}"
  cmake --build "$out/mgba" --target mgba -j3
  xcrun --sdk "$sdk" clang "${arch[@]}" "-mtargetos=$oldest" -std=c11 -O2 -Wall -Wextra -Werror \
    "-DCC_COMMIT=\"$commit\"" -isystem "$mgba/include" -isystem "$out/mgba/include" \
    -c "$ios/CoreShim/cartridge_core.c" -o "$out/cartridge_core.o"
  xcrun libtool -static -o "$out/libCartridgeCore.a" "$out/cartridge_core.o" "$out/mgba/libmgba.a"
}

complete_product() {
  local part slice file
  [ -f "$product/Info.plist" ] && [ -s "$product/Info.plist" ] || return 1
  for part in "$@"; do
    case $part in
    iphone) slice=ios-arm64 ;;
    simulator) slice=ios-arm64-simulator ;;
    mac) slice=macos-arm64_x86_64 ;;
    *) return 1 ;;
    esac
    for file in "$product/$slice"/{libCartridgeCore.a,Headers/cartridge_core.h,Headers/module.modulemap}; do
      [ -f "$file" ] && [ -s "$file" ] || return 1
    done
  done
}

build() {
  local settings=$root/third_party/mgba-build.txt inputs part parts=(iphone simulator mac) started=() libraries=()
  read_settings "$settings"
  check_mgba "$mgba" "$commit"
  inputs=$(cat "$settings" "$ios"/CoreShim/* "$0" | shasum -a 256)
  if [ "$(cat "$built_from" 2>/dev/null)" = "$inputs" ] && complete_product "${parts[@]}"; then
    echo "build-core: nothing changed"
    return
  fi

  mkdir -p "$work/headers"
  cp "$ios"/CoreShim/{cartridge_core.h,module.modulemap} "$work/headers/"
  # With its own process group, a part can be stopped along with its compilers.
  set -m
  trap 'for job in $(jobs -rp); do kill -- "-$job" || true; done' EXIT
  for part in "${parts[@]}"; do
    build_part "$part" >"$work/$part.log" 2>&1 &
    started+=($!)
    libraries+=(-library "$work/$part/libCartridgeCore.a" -headers "$work/headers")
  done
  set +m
  for part in 0 1 2; do
    wait "${started[$part]}" || {
      tail -40 "$work/${parts[$part]}.log" >&2
      stop "the ${parts[$part]} part failed. Full log: $work/${parts[$part]}.log"
    }
  done

  rm -rf "$built_from" "$product"
  xcodebuild -create-xcframework "${libraries[@]}" -output "$product"
  complete_product "${parts[@]}" || stop "incomplete XCFramework at $product"
  echo "$inputs" >"$built_from"
}

case ${1:-} in
'') build ;;
--self-test) . "$ios/scripts/build-core-tests.sh" ;;
*) stop "usage: build-core.sh [--self-test]" ;;
esac
