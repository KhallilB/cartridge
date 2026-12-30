# shellcheck shell=bash
# Run by check-moments.sh --self-test.
on_mac() { return 0; }
sysctl() { echo 1; }
xcrun() {
  [ "$inventory" != failed ] || return 1
  printf '%s\n' "$inventory"
}
unset CARTRIDGE_SIMULATOR CARTRIDGE_PROBE_ALL
phone=com.apple.CoreSimulator.SimDeviceType.iPhone-Test
runtime=com.apple.CoreSimulator.SimRuntime.iOS
inventory='{"devices":{"'$runtime'-27-1":[{"deviceTypeIdentifier":"test.iPhone-another"}],
  "'$runtime'-25-0":[{"deviceTypeIdentifier":"test.iPhone-old"}],
  "'$runtime'-27-0-iPhone":[{"deviceTypeIdentifier":"test.iPhone-special"}],
  "'$runtime'-26-1":[{"deviceTypeIdentifier":"test.iPad-skip"},
    {"deviceTypeIdentifier":"test.iPhone-off","isAvailable":false},
    {"isAvailable":true,"deviceTypeIdentifier":"'$phone'"}]}}'
inventory=$(echo "$inventory" | tr -d '\n')
[ "$(iphone)" = "$phone" ] || stop "compact inventory missed the eligible iPhone"
inventory=$(echo "$inventory" | python3 -m json.tool --sort-keys)
[ "$(iphone)" = "$phone" ] || stop "reordered inventory changed selection"
inventory=failed
[ "$(CARTRIDGE_SIMULATOR=custom iphone)" = custom ] || stop "lost simulator override"

expect_skip() {
  local inventory=$1 reason=$2 said
  if can_run swift-simulator 2>"$here/error"; then stop "accepted $inventory"; fi
  grep -q "$reason" "$here/error" || stop "missing diagnostic for $inventory"
  if said=$(CARTRIDGE_PROBE_ALL=1 can_run swift-simulator 2>&1 && echo ran || echo skipped); then
    stop "strict mode continued: $said"
  fi
  [[ $said == *"$reason"* ]] || stop "missing strict diagnostic for $inventory"
}
expect_skip '{"devices":{}}' 'no available iPhone'
expect_skip '{"devices":{"com.apple.CoreSimulator.SimRuntime.iOS-26-0":[{"deviceTypeIdentifier":"test.iPhone-off","isAvailable":false}]}}' 'no available iPhone'
expect_skip '{' 'invalid'
expect_skip '{"devices":[]}' 'invalid'
expect_skip failed 'simctl'
echo "check-moments: self-test passed"
