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
echo "build-core: self-test passed"
