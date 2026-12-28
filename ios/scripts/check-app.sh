#!/bin/bash
# Builds the app as it would be released, unsigned, and fails if any file in it holds a game, the meter or the moment check.
# Given an app, it checks that one and builds nothing.
set -euo pipefail

ios=$(cd "$(dirname "$0")/.." && pwd)
app=${1:-}
if [ -z "$app" ]; then
  xcodebuild build -quiet -project "$ios/Cartridge.xcodeproj" -scheme Cartridge -configuration Release \
    -destination 'generic/platform=iOS' -derivedDataPath "$ios/build/release" CODE_SIGNING_ALLOWED=NO
  app=$ios/build/release/Build/Products/Release-iphoneos/Cartridge.app
fi
[ -f "$app/Info.plist" ] || { echo "check-app: there is no app at $app" >&2 && exit 1; }

python3 - "$app" <<'PYTHON'
import pathlib, sys

app = pathlib.Path(sys.argv[1])

def holds_game(data):
    """Every game's header has 0x96 at 0xB2, seven zeros after 0xB5 and a checksum. It may sit inside another file."""
    at = data.find(0x96)
    while at >= 0:
        start = at - 0xB2
        header = data[start:start + 0xC0] if start >= 0 else b""
        if (len(header) == 0xC0 and header[3] == 0xEA and not any(header[0xB5:0xBC])
                and (sum(header[0xA0:0xBD]) + 0x19 + header[0xBD]) & 0xFF == 0):
            return True
        at = data.find(0x96, at + 1)
    return False

files = [file for file in app.rglob("*") if file.is_file()]
checks = {"a game": holds_game, "the meter": lambda data: b"how-playing-feels.txt" in data or b"MeterCounts" in data,
          "the moment check": lambda data: b"MomentProbe" in data}
found = [f"check-app: {what} is in {file.relative_to(app)}"
         for what, is_in in checks.items() for file in files if is_in(file.read_bytes())]
if found:
    sys.exit("\n".join(found))
print(f"check-app: no game, meter or moment check in {len(files)} files")
PYTHON
