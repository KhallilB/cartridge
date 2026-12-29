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

python3 - "$app" "$ios" <<'PYTHON'
import json, os, pathlib, plistlib, re, subprocess, sys
from xml.parsers.expat import ExpatError

app = pathlib.Path(sys.argv[1])

plist = app / "Info.plist"
try:
    info = plistlib.loads(plist.read_bytes())
except (OSError, ValueError, plistlib.InvalidFileException, ExpatError) as error:
    sys.exit(f"check-app: invalid Info.plist: {error}")
if plist.is_symlink() or not isinstance(info, dict):
    sys.exit("check-app: expected an Info.plist dictionary inside the app")

# Resolve local bundle ID overrides the same way Xcode does.
settings = json.loads(subprocess.check_output([
    "xcodebuild", "-showBuildSettings", "-project", f"{sys.argv[2]}/Cartridge.xcodeproj",
    "-target", "Cartridge", "-configuration", "Release", "-json",
]))[0]["buildSettings"]
expected = {
    "CFBundlePackageType": "APPL",
    "CFBundleIdentifier": settings["PRODUCT_BUNDLE_IDENTIFIER"],
    "CFBundleShortVersionString": settings["MARKETING_VERSION"],
    "CFBundleVersion": settings["CURRENT_PROJECT_VERSION"],
    "CFBundleExecutable": settings["EXECUTABLE_NAME"],
}
for key, value in expected.items():
    if not value or info.get(key) != value:
        sys.exit(f"check-app: expected {key} {value!r}, found {info.get(key)!r}")

exe = app / info["CFBundleExecutable"]
if (exe.parent != app or exe.is_symlink() or not exe.is_file()
        or not os.access(exe, os.X_OK) or not exe.stat().st_size):
    sys.exit(f"check-app: missing or invalid executable {exe.name}")
header = subprocess.run(["xcrun", "otool", "-hv", "-l", exe], capture_output=True, text=True)
if (header.returncode or not re.search(r"^MH_MAGIC_64 .*\bEXECUTE\b", header.stdout, re.M)
        or not re.search(r"^ +platform IOS(SIMULATOR)?$", header.stdout, re.M)):
    sys.exit(f"check-app: {exe.name} is not an iOS executable")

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
if exe not in files:
    sys.exit(f"check-app: could not scan {exe.name}")
checks = {"a game": holds_game, "the meter": lambda data: b"how-playing-feels.txt" in data or b"MeterCounts" in data,
          "the moment check": lambda data: b"MomentProbe" in data}
found = [f"check-app: {what} is in {file.relative_to(app)}"
         for what, is_in in checks.items() for file in files if is_in(file.read_bytes())]
if found:
    sys.exit("\n".join(found))
print(f"check-app: no game, meter or moment check in {len(files)} files")
PYTHON
