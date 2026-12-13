import base64
import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

UPLOAD = Path(__file__).resolve().parents[1] / "upload-testflight-ios.sh"
KEY_ID = "KEYID12345"
ISSUER = "01234567-89ab-cdef-0123-456789abcdef"
KEY = b"-----BEGIN PRIVATE KEY-----\nTUlHVEFnRUFNQk1HQnlxR1NNNDlBZ0VHQ0NxR1NNNDlBd0VIQkhrd2R3SUJBUVFn\n-----END PRIVATE KEY-----\n"
FAKE_XCRUN = """#!/usr/bin/env bash
set -euo pipefail
[ -f "./private_keys/AuthKey_KEYID12345.p8" ]
[ -f "$API_PRIVATE_KEYS_DIR/AuthKey_KEYID12345.p8" ]
printf '%s\\n' "$*" >> "$FAKE/calls"
echo "altool answered for key KEYID12345 and issuer 01234567-89ab-cdef-0123-456789abcdef"
case "$2" in
  --validate-app) exit "${FAKE_VALIDATE_EXIT:-0}" ;;
  *) exit 0 ;;
esac
"""


class UploadTestflightIosTest(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp(prefix="hail-upload-ios-test."))
        for name in ("bin", "fake", "runner", "logs"):
            (self.tmp / name).mkdir()
        xcrun = self.tmp / "bin" / "xcrun"
        xcrun.write_text(FAKE_XCRUN)
        xcrun.chmod(0o755)
        self.ipa = self.tmp / "Hail_0.1.0_ios.ipa"
        self.ipa.write_bytes(b"ipa")

    def tearDown(self):
        shutil.rmtree(self.tmp)

    def upload(self, *arguments, target=None, **extra):
        env = dict(
            os.environ,
            PATH=f"{self.tmp / 'bin'}:{os.environ['PATH']}",
            FAKE=str(self.tmp / "fake"),
            RUNNER_TEMP=str(self.tmp / "runner"),
            ASC_API_KEY_P8=base64.b64encode(KEY).decode(),
            ASC_KEY_ID=KEY_ID,
            ASC_ISSUER_ID=ISSUER,
            APPLE_APP_ID="6844159819",
            APPLE_BUNDLE_ID="dev.globalart.hail",
        )
        env.update(extra)
        command = [str(UPLOAD), *arguments, str(target or self.ipa), "0.1.0", "42", str(self.tmp / "logs")]
        return subprocess.run(command, capture_output=True, text=True, env=env)

    def calls(self):
        path = self.tmp / "fake" / "calls"
        return path.read_text().splitlines() if path.exists() else []

    def assert_no_key_left(self):
        self.assertEqual(list((self.tmp / "runner").iterdir()), [])

    def test_a_dry_run_validates_the_ipa_for_ios_and_never_uploads(self):
        result = self.upload("--dry-run")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.calls(), [f"altool --validate-app -f {self.ipa} -t ios --apiKey {KEY_ID} --apiIssuer {ISSUER}"])
        self.assertIn("dry run", result.stdout)
        self.assert_no_key_left()

    def test_an_upload_validates_then_uploads_the_ipa_with_the_build_identity(self):
        result = self.upload()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(
            self.calls(),
            [
                f"altool --validate-app -f {self.ipa} -t ios --apiKey {KEY_ID} --apiIssuer {ISSUER}",
                f"altool --upload-package {self.ipa} -t ios --apple-id 6844159819 --bundle-id dev.globalart.hail "
                f"--bundle-version 42 --bundle-short-version-string 0.1.0 --apiKey {KEY_ID} --apiIssuer {ISSUER}",
            ],
        )
        for log in (self.tmp / "logs").iterdir():
            self.assertNotIn(KEY_ID, log.read_text())
            self.assertNotIn(ISSUER, log.read_text())
        self.assertNotIn(KEY_ID, result.stdout)
        self.assert_no_key_left()

    def test_a_failed_validation_uploads_nothing_and_removes_the_key(self):
        result = self.upload(FAKE_VALIDATE_EXIT="1")
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(len(self.calls()), 1)
        self.assert_no_key_left()

    def test_bad_arguments_stop_before_the_key_is_written(self):
        package = self.tmp / "Hail_0.1.0_mas.pkg"
        package.write_bytes(b"pkg")
        for label, arguments, target, extra in (
            ("pkg", (), package, {}),
            ("missing ipa", (), self.tmp / "missing.ipa", {}),
            ("unknown flag", ("--force",), None, {}),
            ("key id", (), None, {"ASC_KEY_ID": "short"}),
            ("bundle id", (), None, {"APPLE_BUNDLE_ID": "dev.globalart.other"}),
            ("key", (), None, {"ASC_API_KEY_P8": base64.b64encode(b"not a key").decode()}),
        ):
            with self.subTest(label=label):
                result = self.upload(*arguments, target=target, **extra)
                self.assertNotEqual(result.returncode, 0)
                self.assertEqual(self.calls(), [])
                self.assert_no_key_left()


if __name__ == "__main__":
    unittest.main()
