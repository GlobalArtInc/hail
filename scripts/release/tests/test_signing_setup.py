import base64
import datetime
import hashlib
import os
import plistlib
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

SETUP = Path(__file__).resolve().parents[1] / "signing-setup.sh"
TEAM = "ABCDE12345"
FAKE_SECURITY = """#!/usr/bin/env bash
set -euo pipefail
case "$1" in
  cms) cp "$4" "$6" ;;
  find-identity) cat "$FAKE_IDENTITIES/$4" ;;
  *) ;;
esac
"""


def identity_line(index, certificate, name):
    return f'  {index}) {hashlib.sha1(certificate).hexdigest().upper()} "{name} ({TEAM})"\n'


class SigningSetupTest(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp(prefix="hail-signing-setup-test."))
        (self.tmp / "bin").mkdir()
        (self.tmp / "identities").mkdir()
        (self.tmp / "runner").mkdir()
        security = self.tmp / "bin" / "security"
        security.write_text(FAKE_SECURITY)
        security.chmod(0o755)
        (self.tmp / "identities" / "codesigning").write_text(
            identity_line(1, b"application", "Developer ID Application: Nobody")
        )
        (self.tmp / "identities" / "basic").write_text(
            identity_line(1, b"application", "Developer ID Application: Nobody")
            + identity_line(2, b"installer", "Developer ID Installer: Nobody")
        )

    def tearDown(self):
        shutil.rmtree(self.tmp)

    def setup_with(self, certificates):
        profile = {
            "TeamIdentifier": [TEAM],
            "ProvisionsAllDevices": True,
            "ExpirationDate": datetime.datetime(2099, 1, 1),
            "DeveloperCertificates": certificates,
            "Entitlements": {
                "com.apple.application-identifier": f"{TEAM}.dev.globalart.hail",
                "com.apple.developer.team-identifier": TEAM,
                "keychain-access-groups": [f"{TEAM}.*"],
            },
        }
        env = dict(os.environ)
        env.update(
            PATH=f"{self.tmp / 'bin'}:{env['PATH']}",
            FAKE_IDENTITIES=str(self.tmp / "identities"),
            RUNNER_TEMP=str(self.tmp / "runner"),
            GITHUB_ENV=str(self.tmp / "github-env"),
            MACOS_PROVISIONING_PROFILE=base64.b64encode(plistlib.dumps(profile)).decode(),
            MACOS_CERTIFICATES_P12="AAAA",
            MACOS_CERTIFICATES_P12_PASSWORD="fake",
        )
        result = subprocess.run([str(SETUP)], capture_output=True, text=True, env=env)
        written = (self.tmp / "github-env").read_text() if (self.tmp / "github-env").exists() else ""
        return result, written

    def test_the_identities_are_found_when_the_profile_names_the_certificate(self):
        result, written = self.setup_with([b"application"])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(f"HAIL_APP_IDENTITY=Developer ID Application: Nobody ({TEAM})\n", written)
        self.assertIn(f"HAIL_INSTALLER_IDENTITY=Developer ID Installer: Nobody ({TEAM})\n", written)
        self.assertIn(f"HAIL_TEAM_ID={TEAM}\n", written)

    def test_a_profile_without_the_signing_certificate_stops_the_release(self):
        result, written = self.setup_with([b"older application"])
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("not in the profile", result.stderr)
        self.assertEqual(written, "")


if __name__ == "__main__":
    unittest.main()
