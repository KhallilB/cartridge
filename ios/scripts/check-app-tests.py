"""Run with python3 ios/scripts/check-app-tests.py. No native build required."""
import json
import os
from pathlib import Path
import plistlib
import subprocess
import tempfile

script = Path(__file__).with_name("check-app.sh").resolve()
settings = dict(PRODUCT_BUNDLE_IDENTIFIER="local.test", EXECUTABLE_NAME="Fixture",
                MARKETING_VERSION="2.3", CURRENT_PROJECT_VERSION="42")
metadata = dict(CFBundleIdentifier="local.test", CFBundleExecutable="Fixture",
                CFBundleShortVersionString="2.3", CFBundleVersion="42", CFBundlePackageType="APPL")


def rejects(reason):
    run = subprocess.run([script, app], capture_output=True, text=True)
    if run.returncode == 0 or reason not in run.stderr:
        raise SystemExit(f"expected rejection for {reason}, got {run.stdout}{run.stderr}")


with tempfile.TemporaryDirectory() as tmp:
    app = Path(tmp) / "Fixture.app"
    app.mkdir()
    stub = Path(tmp) / "xcodebuild"
    stub.write_text("#!/bin/sh\necho '" + json.dumps([{"buildSettings": settings}]) + "'\n")
    stub.chmod(0o755)
    os.environ["PATH"] = tmp + os.pathsep + os.environ["PATH"]

    plist = app / "Info.plist"
    rejects("no app")
    plist.touch()
    rejects("Info.plist")
    for field in metadata:
        plist.write_bytes(plistlib.dumps({**metadata, field: "wrong"}))
        rejects(field)
    plist.write_bytes(plistlib.dumps(metadata))
    exe = app / "Fixture"
    rejects("Fixture")
    exe.touch(mode=0o755)
    rejects("Fixture")
    exe.write_bytes(b"#!/bin/sh\nexit 0\n")
    rejects("Fixture")
    exe.unlink()
    exe.symlink_to(stub)
    rejects("Fixture")
