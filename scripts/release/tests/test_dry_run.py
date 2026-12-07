import os
import plistlib
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(HERE))

import preview

FAKE_SECRETS = {
    "MACOS_CERTIFICATES_P12": "AAAA",
    "MACOS_CERTIFICATES_P12_PASSWORD": "fake",
    "MACOS_PROVISIONING_PROFILE": "AAAA",
    "NOTARY_API_KEY_P8": "AAAA",
    "NOTARY_API_KEY_ID": "fake",
    "NOTARY_API_ISSUER_ID": "fake",
    "TAURI_SIGNING_PRIVATE_KEY": "AAAA",
    "TAURI_SIGNING_PRIVATE_KEY_PASSWORD": "fake",
    "HAIL_KEYCHAIN": "/nonexistent/signing.keychain-db",
    "HAIL_TEAM_ID": "ABCDE12345",
    "HAIL_APP_IDENTITY": "Developer ID Application: Nobody (ABCDE12345)",
    "HAIL_INSTALLER_IDENTITY": "Developer ID Installer: Nobody (ABCDE12345)",
    "HAIL_PROFILE": "/nonexistent/embedded.provisionprofile",
}


def run(*args, env=None):
    return subprocess.run(args, capture_output=True, text=True, env=env)


def clean_env():
    return {key: value for key, value in os.environ.items() if key not in FAKE_SECRETS}


@unittest.skipUnless(sys.platform == "darwin", "codesign, hdiutil and pkgbuild exist only on macOS")
class DryRunTest(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp(prefix="hail-dry-run-test."))
        self.app = self.tmp / "Hail.app"
        (self.app / "Contents" / "MacOS").mkdir(parents=True)
        shutil.copy("/usr/bin/true", self.app / "Contents" / "MacOS" / "hail-desktop")
        info = {
            "CFBundleExecutable": "hail-desktop",
            "CFBundleIdentifier": "dev.globalart.hail",
            "CFBundleName": "Hail",
            "CFBundlePackageType": "APPL",
            "CFBundleShortVersionString": "0.0.1",
        }
        with open(self.app / "Contents" / "Info.plist", "wb") as handle:
            plistlib.dump(info, handle)

    def tearDown(self):
        shutil.rmtree(self.tmp)

    def details(self):
        return run("codesign", "-d", "--verbose=2", str(self.app)).stderr

    def signed_entitlements(self):
        out = run("codesign", "-d", "--entitlements", "-", "--xml", str(self.app)).stdout
        return plistlib.loads(out.encode()) if out else {}

    def test_dry_run_signs_ad_hoc_without_restricted_entitlements_and_ignores_secrets(self):
        for env in (clean_env(), {**clean_env(), **FAKE_SECRETS}):
            result = run(str(HERE / "sign-app.sh"), "dry-run", str(self.app), env=env)
            self.assertEqual(result.returncode, 0, result.stderr)
            details = self.details()
            self.assertIn("Signature=adhoc", details)
            self.assertNotIn("Authority=", details)
            self.assertRegex(details, r"flags=0x[0-9a-f]+\([a-z,-]*runtime")
            self.assertEqual(
                set(self.signed_entitlements()),
                {"com.apple.security.device.audio-input", "com.apple.security.network.client"},
            )
            self.assertFalse((self.app / "Contents" / "embedded.provisionprofile").exists())

    def test_dry_run_installers_are_unsigned_and_install_into_applications(self):
        self.assertEqual(run(str(HERE / "sign-app.sh"), "dry-run", str(self.app)).returncode, 0)
        out = self.tmp / "dist"
        out.mkdir()
        env = {**clean_env(), **FAKE_SECRETS}
        result = run(str(HERE / "installers.sh"), "dry-run", str(self.app), str(out), "0.0.1", env=env)
        self.assertEqual(result.returncode, 0, result.stderr)
        dmg = out / "Hail_0.0.1_universal.dmg"
        pkg = out / "Hail_0.0.1_universal.pkg"
        self.assertNotEqual(run("codesign", "-d", str(dmg)).returncode, 0)
        self.assertIn("no signature", run("pkgutil", "--check-signature", str(pkg)).stdout.lower())
        result = run(str(HERE / "verify.sh"), "dry-run", str(self.app), str(dmg), str(pkg))
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_a_preview_build_carries_preview_names_and_passes_only_the_dry_run(self):
        (self.app / "Contents" / "Resources").mkdir()
        (self.app / "Contents" / "Resources" / "marker").write_bytes(preview.MARKER)
        self.assertEqual(run(str(HERE / "sign-app.sh"), "dry-run", str(self.app)).returncode, 0)
        out = self.tmp / "dist"
        out.mkdir()
        result = run(str(HERE / "installers.sh"), "dry-run", str(self.app), str(out), "0.0.1")
        self.assertEqual(result.returncode, 0, result.stderr)
        dmg = out / "Hail_0.0.1_universal-preview.dmg"
        pkg = out / "Hail_0.0.1_universal-preview.pkg"
        self.assertEqual(sorted(out.iterdir()), [dmg, pkg])
        result = run(str(HERE / "verify.sh"), "dry-run", str(self.app), str(dmg), str(pkg))
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("PREVIEW build", result.stdout)
        result = run(str(HERE / "verify.sh"), "release", str(self.app), str(dmg), str(pkg))
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("is a preview build", result.stderr)

    def test_unknown_modes_and_extra_executables_are_refused(self):
        self.assertNotEqual(run(str(HERE / "sign-app.sh"), "adhoc", str(self.app)).returncode, 0)
        shutil.copy("/usr/bin/true", self.app / "Contents" / "MacOS" / "helper")
        self.assertNotEqual(run(str(HERE / "sign-app.sh"), "dry-run", str(self.app)).returncode, 0)


if __name__ == "__main__":
    unittest.main()
