# shellcheck shell=bash
# Run by `build-core.sh --self-test`, which defines the functions used here.

here=$(mktemp -d)
trap 'rm -rf "$here"' EXIT
other=0000000000000000000000000000000000000000

expect_stop() { # words the message must hold, then the command
  local words=$1 said
  shift
  if said=$("$@" 2>&1); then stop "self-test: \"$*\" should have stopped"; fi
  [[ $said == *"$words"* ]] || stop "self-test: wanted \"$words\", but it said: $said"
  echo "stops: ${said//$here/<made up>}"
}

printf 'commit %s\nONE=1\nTWO=a=b' $other >"$here/good.txt"
read_settings "$here/good.txt"
[ "$commit ${flags[*]}" = "$other -DONE=1 -DTWO=a=b" ] || stop "self-test: read good settings as $commit ${flags[*]}"
printf 'commit %s\nONE=1\nTWO\n' $other >"$here/bad.txt"
expect_stop "line 3 of $here/bad.txt must be NAME=VALUE: TWO" read_settings "$here/bad.txt"
printf 'ONE=1\n' >"$here/no-commit.txt"
expect_stop "line 1 of $here/no-commit.txt must be" read_settings "$here/no-commit.txt"

expect_stop "$here/mgba is missing" check_mgba "$here/mgba" $other
git init -q "$here/mgba"
touch "$here/mgba/CMakeLists.txt"
git -C "$here/mgba" -c user.name=test -c user.email=test@localhost -c commit.gpgSign=false \
  -c core.hooksPath=/dev/null commit -q --allow-empty -m test
made=$(git -C "$here/mgba" rev-parse HEAD)
check_mgba "$here/mgba" "$made"
expect_stop "is at $made, but mgba-build.txt names $other" check_mgba "$here/mgba" $other

# From here on, `build` works in the made-up folder and its parts are stand-ins.
mkdir "$here/third_party"
printf 'commit %s\nONE=1\n' "$made" >"$here/third_party/mgba-build.txt"
root=$here mgba=$here/mgba work=$here/work product=$here/product built_from=$here/built-from.txt
build_part() {
  mkdir -p "$work/$1"
  echo half >"$work/$1/libCartridgeCore.a"
  [ "$1" != simulator ]
}
expect_stop "the simulator part failed" build
[ ! -e "$product" ] || stop "self-test: a half-written part was used"

build_part() {
  sleep 1000 &
  echo $! >"$here/$1.pid"
  wait
}
build &
building=$!
until [ -s "$here/iphone.pid" ] && [ -s "$here/simulator.pid" ] && [ -s "$here/mac.pid" ]; do sleep 0.1; done
kill "$building"
wait "$building" 2>/dev/null || true
compilers=$(cat "$here"/*.pid)
tries=0
# shellcheck disable=SC2086 # one process for each word
while ps -p "$(echo $compilers | tr ' ' ',')" >/dev/null; do
  tries=$((tries + 1))
  [ $tries -lt 300 ] || {
    kill $compilers || true
    stop "self-test: stopping the build left some of its parts running"
  }
  sleep 0.1
done
echo "stops: every part, when the build is stopped"
echo "build-core: self-test passed"
