import os
import plistlib
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

BUILD = Path(__file__).resolve().parents[1] / "build-mas.sh"
FAKE_PNPM = """#!/usr/bin/env bash
set -euo pipefail
echo pnpm >> "$FAKE/calls.log"
app="$FAKE/target/universal-apple-darwin/release/bundle/macos/Hail.app"
mkdir -p "$app/Contents/MacOS"
cp "$FAKE/Info.plist" "$app/Contents/Info.plist"
"""
FAKE_CARGO = """#!/usr/bin/env bash
set -euo pipefail
printf '{"target_directory": "%s"}\\n' "$FAKE/target"
"""
FAKE_DITTO = """#!/usr/bin/env bash
set -euo pipefail
cp -R "$1" "$2"
"""
FAKE_PLUTIL = """#!/usr/bin/env python3
import os
import plistlib
import sys

mode, key = sys.argv[1], sys.argv[2]
path = sys.argv[-1]
app = os.path.dirname(os.path.dirname(path))
with open(os.environ["FAKE"] + "/calls.log", "a") as log:
    log.write(" ".join(["plutil"] + sys.argv[1:-1] + [os.path.relpath(path, os.environ["OUT"])]) + "\\n")
    log.write("sealed" if os.path.exists(app + "/Contents/_CodeSignature") else "unsealed")
    log.write("\\n")
with open(path, "rb") as handle:
    data = plistlib.load(handle)
if mode == "-insert":
    if key in data:
        sys.exit("key exists")
    if sys.argv[3:5] != ["-bool", "NO"]:
        sys.exit("unexpected value")
    data[key] = os.environ.get("FAKE_PLUTIL_VALUE") == "YES"
    with open(path, "wb") as handle:
        plistlib.dump(data, handle)
else:
    print("true" if data[key] else "false")
"""


class BuildMasTest(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp(prefix="hail-build-mas-test."))
        self.fake = self.tmp / "fake"
        self.bin = self.tmp / "bin"
        self.out = self.tmp / "out"
        for directory in (self.fake, self.bin):
            directory.mkdir()
        for name, body in (
            ("pnpm", FAKE_PNPM),
            ("cargo", FAKE_CARGO),
            ("ditto", FAKE_DITTO),
            ("plutil", FAKE_PLUTIL),
        ):
            (self.bin / name).write_text(body)
            (self.bin / name).chmod(0o755)
        with open(self.fake / "Info.plist", "wb") as handle:
            plistlib.dump({"CFBundleIdentifier": "dev.globalart.hail"}, handle)

    def tearDown(self):
        shutil.rmtree(self.tmp)

    def build(self, **extra):
        env = dict(os.environ, PATH=f"{self.bin}:{os.environ['PATH']}", FAKE=str(self.fake), OUT=str(self.out), **extra)
        return subprocess.run([str(BUILD), str(self.out), "42"], capture_output=True, text=True, env=env)

    def info(self):
        with open(self.out / "Hail.app" / "Contents" / "Info.plist", "rb") as handle:
            return plistlib.load(handle)

    def test_the_unsigned_bundle_declares_exempt_encryption(self):
        result = self.build()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIs(self.info()["ITSAppUsesNonExemptEncryption"], False)
        self.assertEqual(self.info()["CFBundleIdentifier"], "dev.globalart.hail")
        self.assertEqual(
            (self.fake / "calls.log").read_text().splitlines(),
            [
                "pnpm",
                "plutil -insert ITSAppUsesNonExemptEncryption -bool NO Hail.app/Contents/Info.plist",
                "unsealed",
                "plutil -extract ITSAppUsesNonExemptEncryption raw Hail.app/Contents/Info.plist",
                "unsealed",
            ],
        )

    def test_a_declaration_that_is_not_false_fails_the_build(self):
        result = self.build(FAKE_PLUTIL_VALUE="YES")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("does not hold ITSAppUsesNonExemptEncryption false", result.stderr)


if __name__ == "__main__":
    unittest.main()
