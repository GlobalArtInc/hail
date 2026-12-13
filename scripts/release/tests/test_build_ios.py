import os
import plistlib
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

RELEASE = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(RELEASE))

import artifacts

FAKE_XCODEBUILD = """#!/usr/bin/env python3
import os, plistlib, sys
arguments = sys.argv[1:]
with open(os.environ["FAKE"] + "/xcodebuild.log", "a") as log:
    log.write(" ".join(arguments) + "\\n")
settings = dict(item.split("=", 1) for item in arguments if "=" in item and not item.startswith("-"))
derived = arguments[arguments.index("-derivedDataPath") + 1]
app = os.path.join(derived, "Build", "Products", "Release-iphoneos", "Hail.app")
os.makedirs(app)
version = os.environ.get("FAKE_VERSION", settings.get("MARKETING_VERSION"))
with open(os.path.join(app, "Info.plist"), "wb") as handle:
    plistlib.dump({"CFBundleShortVersionString": version, "CFBundleVersion": settings["CURRENT_PROJECT_VERSION"]}, handle)
"""
FAKE_STEP = """#!/usr/bin/env bash
set -euo pipefail
echo "$(basename "$0") $PWD $*" >> "$FAKE/steps.log"
"""
FAKE_DITTO = """#!/usr/bin/env bash
set -euo pipefail
cp -R "$1" "$2"
"""
FAKE_PLUTIL = """#!/usr/bin/env python3
import plistlib, sys
if sys.argv[1:2] != ["-extract"] or sys.argv[3:4] != ["raw"]:
    sys.exit("unexpected plutil call")
with open(sys.argv[4], "rb") as handle:
    print(plistlib.load(handle)[sys.argv[2]])
"""


class BuildIosTest(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp(prefix="hail-build-ios-test."))
        self.root = self.tmp / "repo"
        self.fake = self.tmp / "fake"
        release = self.root / "scripts" / "release"
        for directory in (release, self.root / ".tools" / "bin", self.root / "apps" / "ios", self.fake, self.tmp / "bin"):
            directory.mkdir(parents=True)
        for path in RELEASE.glob("*.py"):
            (release / path.name).symlink_to(path)
        shutil.copy(RELEASE / "build-ios.sh", release / "build-ios.sh")
        for path, body in (
            (self.root / "scripts" / "ios-tools.sh", FAKE_STEP),
            (self.root / ".tools" / "bin" / "xcodegen", FAKE_STEP),
            (self.tmp / "bin" / "xcodebuild", FAKE_XCODEBUILD),
            (self.tmp / "bin" / "ditto", FAKE_DITTO),
            (self.tmp / "bin" / "plutil", FAKE_PLUTIL),
        ):
            path.write_text(body)
            path.chmod(0o755)
        core = self.root / "apps" / "ios" / "Packages" / "HailCore"
        (core / "Frameworks" / "HailCoreFFI.xcframework").mkdir(parents=True)
        (core / "Frameworks" / "HailCoreFFI.xcframework" / "Info.plist").write_text("plist")
        (core / "Sources" / "HailCoreFFI").mkdir(parents=True)
        (core / "Sources" / "HailCoreFFI" / "hail_ffi.swift").write_text("bindings")
        self.out = self.tmp / "out"

    def tearDown(self):
        shutil.rmtree(self.tmp)

    def build(self, number="42", **extra):
        env = dict(os.environ, PATH=f"{self.tmp / 'bin'}:{os.environ['PATH']}", FAKE=str(self.fake), **extra)
        script = self.root / "scripts" / "release" / "build-ios.sh"
        return subprocess.run([str(script), str(self.out), number], capture_output=True, text=True, env=env)

    def log(self, name):
        path = self.fake / f"{name}.log"
        return path.read_text().splitlines() if path.exists() else []

    def test_an_unsigned_release_device_build_carries_the_version_and_the_build_number(self):
        result = self.build()
        self.assertEqual(result.returncode, 0, result.stderr)
        with open(self.out / "Hail.app" / "Info.plist", "rb") as handle:
            info = plistlib.load(handle)
        self.assertEqual(info, {"CFBundleShortVersionString": artifacts.app_version(), "CFBundleVersion": "42"})
        steps = self.log("steps")
        self.assertEqual([step.split()[0] for step in steps], ["ios-tools.sh", "xcodegen"])
        self.assertEqual(steps[1], f"xcodegen {self.root / 'apps' / 'ios'} generate")
        self.assertEqual(
            self.log("xcodebuild"),
            [
                f"build -project {self.root}/apps/ios/Hail.xcodeproj -scheme Hail -configuration Release "
                f"-destination generic/platform=iOS -derivedDataPath {self.out}/derived CODE_SIGNING_ALLOWED=NO "
                f"MARKETING_VERSION={artifacts.app_version()} CURRENT_PROJECT_VERSION=42"
            ],
        )

    def test_a_malformed_build_number_or_a_missing_core_builds_nothing(self):
        for label, number in (("leading zero", "042"), ("not a number", "4.2")):
            with self.subTest(label=label):
                result = self.build(number)
                self.assertIn("positive whole number", result.stderr)
        shutil.rmtree(self.root / "apps" / "ios" / "Packages" / "HailCore" / "Frameworks")
        result = self.build()
        self.assertIn("run scripts/ios-core.sh first", result.stderr)
        self.assertEqual(self.log("xcodebuild"), [])
        self.assertFalse(self.out.exists())

    def test_a_bundle_without_the_requested_version_is_refused(self):
        result = self.build(FAKE_VERSION="9.9.9")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("does not hold version", result.stderr)


if __name__ == "__main__":
    unittest.main()
