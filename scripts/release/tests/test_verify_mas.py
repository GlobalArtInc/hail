import datetime
import os
import plistlib
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

VERIFY = Path(__file__).resolve().parents[1] / "verify-mas.sh"
TEAM = "ABCDE12345"
FAKE_CODESIGN = """#!/usr/bin/env bash
set -euo pipefail
if [ "$1" = --verify ]; then
  exit 0
fi
target="${*: -1}"
if [ "$2" = --entitlements ]; then
  case "$target" in
    *.app) cat "$FAKE/app.entitlements" ;;
    *) cat "$FAKE/helper.entitlements" ;;
  esac
else
  cat "$FAKE/details.txt" >&2
fi
"""
FAKE_SECURITY = """#!/usr/bin/env bash
set -euo pipefail
cp "$4" "$6"
"""
FAKE_LIPO = """#!/usr/bin/env bash
set -euo pipefail
cat "$FAKE/archs"
"""
FAKE_PKGUTIL = """#!/usr/bin/env bash
set -euo pipefail
if [ "$1" = --check-signature ]; then
  cat "$FAKE/pkg-signature"
else
  mkdir -p "$3/Hail.pkg"
  cp "$FAKE/PackageInfo" "$3/Hail.pkg/PackageInfo"
fi
"""


def store_entitlements(team=TEAM):
    return {
        "com.apple.application-identifier": f"{team}.dev.globalart.hail",
        "com.apple.developer.team-identifier": team,
        "com.apple.security.app-sandbox": True,
        "com.apple.security.device.audio-input": True,
        "com.apple.security.files.user-selected.read-write": True,
        "com.apple.security.network.client": True,
        "com.apple.security.network.server": True,
        "keychain-access-groups": [f"{team}.dev.globalart.hail"],
    }


def store_profile(team=TEAM):
    return {
        "TeamIdentifier": [team],
        "ApplicationIdentifierPrefix": [team],
        "Platform": ["OSX"],
        "ExpirationDate": datetime.datetime(2099, 1, 1),
        "Entitlements": {
            "com.apple.application-identifier": f"{team}.dev.globalart.hail",
            "com.apple.developer.team-identifier": team,
            "keychain-access-groups": [f"{team}.*"],
        },
    }


def info():
    return {
        "CFBundleIdentifier": "dev.globalart.hail",
        "CFBundleShortVersionString": "0.1.0",
        "CFBundleVersion": "42",
        "LSMinimumSystemVersion": "14.0",
        "LSApplicationCategoryType": "public.app-category.business",
        "NSMicrophoneUsageDescription": "Hail uses the microphone during calls.",
        "ITSAppUsesNonExemptEncryption": False,
    }


class VerifyMasTest(unittest.TestCase):
    def setUp(self):
        self.umask = os.umask(0o022)
        self.tmp = Path(tempfile.mkdtemp(prefix="hail-verify-mas-test."))
        self.fake = self.tmp / "fake"
        self.bin = self.tmp / "bin"
        self.app = self.tmp / "Hail.app"
        for directory in (self.fake, self.bin, self.app / "Contents" / "MacOS"):
            directory.mkdir(parents=True)
        for name, body in (
            ("codesign", FAKE_CODESIGN),
            ("security", FAKE_SECURITY),
            ("lipo", FAKE_LIPO),
            ("pkgutil", FAKE_PKGUTIL),
        ):
            (self.bin / name).write_text(body)
            (self.bin / name).chmod(0o755)
        self.write_plist(self.fake / "app.entitlements", store_entitlements())
        self.write_plist(self.app / "Contents" / "Info.plist", info())
        self.write_plist(self.app / "Contents" / "embedded.provisionprofile", store_profile())
        self.binary(b"hail-desktop")
        (self.fake / "details.txt").write_text(
            f"Executable=x\nAuthority=Apple Distribution: Nobody ({TEAM})\nTeamIdentifier={TEAM}\n"
        )
        (self.fake / "archs").write_text("x86_64 arm64\n")
        (self.fake / "pkg-signature").write_text(
            f"Status: signed\n   1. 3rd Party Mac Developer Installer: Nobody ({TEAM})\n"
        )
        (self.fake / "PackageInfo").write_text(
            '<pkg-info identifier="dev.globalart.hail" install-location="/Applications"/>\n'
        )
        (self.tmp / "Hail.pkg").write_bytes(b"pkg")

    def tearDown(self):
        shutil.rmtree(self.tmp)
        os.umask(self.umask)

    def write_plist(self, path, data):
        with open(path, "wb") as handle:
            plistlib.dump(data, handle)

    def binary(self, content):
        path = self.app / "Contents" / "MacOS" / "hail-desktop"
        path.write_bytes(content)
        path.chmod(0o755)

    def verify(self):
        env = dict(os.environ, PATH=f"{self.bin}:{os.environ['PATH']}", FAKE=str(self.fake), APPLE_TEAM_ID=TEAM)
        return subprocess.run(
            [str(VERIFY), str(self.app), str(self.tmp / "Hail.pkg"), "0.1.0", "42"],
            capture_output=True,
            text=True,
            env=env,
        )

    def assert_refused(self, message):
        result = self.verify()
        self.assertNotEqual(result.returncode, 0, result.stdout)
        self.assertIn(message, result.stderr)

    def test_a_complete_store_build_passes(self):
        result = self.verify()
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_a_build_without_the_sandbox_is_refused(self):
        entitlements = store_entitlements()
        del entitlements["com.apple.security.app-sandbox"]
        self.write_plist(self.fake / "app.entitlements", entitlements)
        self.assert_refused("missing key com.apple.security.app-sandbox")

    def test_an_extra_entitlement_is_refused(self):
        for key in ("com.apple.security.get-task-allow", "com.apple.security.cs.allow-jit"):
            entitlements = store_entitlements()
            entitlements[key] = True
            self.write_plist(self.fake / "app.entitlements", entitlements)
            self.assert_refused(f"unexpected key {key}")

    def test_a_helper_without_inherited_sandbox_is_refused(self):
        helper = self.app / "Contents" / "MacOS" / "helper"
        helper.write_bytes(b"helper")
        helper.chmod(0o755)
        self.write_plist(self.fake / "helper.entitlements", {"com.apple.security.app-sandbox": True})
        self.assert_refused("missing key com.apple.security.inherit")

    def test_the_updater_is_refused(self):
        for marker in (
            "tauri-plugin-updater",
            "tauri_plugin_updater",
            "plugin:updater",
            "updaterpubkey",
            "latest.json",
            "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk",
        ):
            with self.subTest(marker=marker):
                self.binary(b"prefix " + marker.encode() + b" suffix")
                self.assert_refused(f"updater marker '{marker}'")

    def test_an_updater_key_in_the_bundle_is_refused(self):
        for key, message in (
            ("SUFeedURL", "SUFeedURL must not be set"),
            ("SUPublicEDKey", "SUPublicEDKey must not be set"),
            ("SUPublicDSAKeyFile", "SUPublicDSAKeyFile must not be set"),
            ("ITSEncryptionExportComplianceCode", "ITSEncryptionExportComplianceCode must not be set"),
            ("HailUpdaterEndpoint", "HailUpdaterEndpoint configures an updater"),
        ):
            with self.subTest(key=key):
                data = info()
                data[key] = "x"
                self.write_plist(self.app / "Contents" / "Info.plist", data)
                self.assert_refused(message)

    def test_a_bundle_without_the_microphone_text_or_the_category_is_refused(self):
        data = info()
        del data["NSMicrophoneUsageDescription"]
        self.write_plist(self.app / "Contents" / "Info.plist", data)
        self.assert_refused("NSMicrophoneUsageDescription is missing")
        data = info()
        data["LSApplicationCategoryType"] = "public.app-category.games"
        self.write_plist(self.app / "Contents" / "Info.plist", data)
        self.assert_refused("LSApplicationCategoryType must be")

    def test_a_file_or_folder_that_others_cannot_read_is_refused(self):
        contents = self.app / "Contents"
        for path, mode, restore in (
            (contents / "embedded.provisionprofile", 0o600, 0o644),
            (contents / "MacOS", 0o700, 0o755),
            (contents / "MacOS" / "hail-desktop", 0o744, 0o755),
        ):
            with self.subTest(path=path.name):
                path.chmod(mode)
                try:
                    self.assert_refused(f"{path} has mode")
                finally:
                    path.chmod(restore)

    def test_the_encryption_declaration_must_be_the_boolean_false(self):
        for label, change, message in (
            ("missing", lambda data: data.pop("ITSAppUsesNonExemptEncryption"), "ITSAppUsesNonExemptEncryption is missing"),
            ("true", lambda data: data.update(ITSAppUsesNonExemptEncryption=True), "must be the boolean false, found True"),
            ("string", lambda data: data.update(ITSAppUsesNonExemptEncryption="NO"), "must be the boolean false, found 'NO'"),
            ("zero", lambda data: data.update(ITSAppUsesNonExemptEncryption=0), "must be the boolean false, found 0"),
        ):
            with self.subTest(label=label):
                data = info()
                change(data)
                self.write_plist(self.app / "Contents" / "Info.plist", data)
                self.assert_refused(message)

    def test_a_build_without_the_profile_is_refused(self):
        (self.app / "Contents" / "embedded.provisionprofile").unlink()
        self.assert_refused("embedded.provisionprofile is missing")

    def test_a_profile_of_another_team_is_refused(self):
        self.write_plist(self.app / "Contents" / "embedded.provisionprofile", store_profile("ZZZZZ99999"))
        self.assert_refused("differs from the signature team")

    def test_a_signature_of_another_team_is_refused(self):
        (self.fake / "details.txt").write_text("Authority=Apple Distribution: Other (ZZZZZ99999)\nTeamIdentifier=ZZZZZ99999\n")
        self.assert_refused(f"the team is not {TEAM}")

    def test_a_stale_build_number_and_a_single_architecture_are_refused(self):
        data = info()
        data["CFBundleVersion"] = "1"
        self.write_plist(self.app / "Contents" / "Info.plist", data)
        (self.fake / "archs").write_text("arm64\n")
        result = self.verify()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("CFBundleVersion must be '42'", result.stderr)
        self.assertIn("architectures ['arm64']", result.stderr)

    def test_a_signature_not_from_apple_distribution_is_refused(self):
        (self.fake / "details.txt").write_text(
            f"Authority=Developer ID Application: Nobody ({TEAM})\nTeamIdentifier={TEAM}\n"
        )
        self.assert_refused("not signed by an Apple Distribution certificate")
        (self.fake / "details.txt").write_text(
            f"Signature=adhoc\nAuthority=Apple Distribution: Nobody ({TEAM})\nTeamIdentifier={TEAM}\n"
        )
        self.assert_refused("signature: ad-hoc")

    def test_another_bundle_id_version_or_minimum_system_is_refused(self):
        for key, value in (
            ("CFBundleIdentifier", "dev.globalart.other"),
            ("CFBundleShortVersionString", "0.2.0"),
            ("LSMinimumSystemVersion", "13.0"),
        ):
            with self.subTest(key=key):
                data = info()
                data[key] = value
                self.write_plist(self.app / "Contents" / "Info.plist", data)
                self.assert_refused(f"{key} must be")

    def test_a_package_with_another_component_is_refused(self):
        for package_info in (
            '<pkg-info identifier="dev.globalart.other" install-location="/Applications"/>',
            '<pkg-info identifier="devXglobalart.hail" install-location="/Applications"/>',
            '<pkg-info identifier="dev.globalart.hail" install-location="/Users/Shared"/>',
        ):
            with self.subTest(package_info=package_info):
                (self.fake / "PackageInfo").write_text(package_info + "\n")
                self.assert_refused("one component dev.globalart.hail")

    def test_a_package_from_another_installer_certificate_is_refused(self):
        (self.fake / "pkg-signature").write_text(f"   1. Developer ID Installer: Nobody ({TEAM})\n")
        self.assert_refused("store installer certificate")


if __name__ == "__main__":
    unittest.main()
