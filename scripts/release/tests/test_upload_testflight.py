import base64
import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

UPLOAD = Path(__file__).resolve().parents[1] / "upload-testflight.sh"
KEY_ID = "KEYID12345"
ISSUER = "01234567-89ab-cdef-0123-456789abcdef"
KEY = b"-----BEGIN PRIVATE KEY-----\nTUlHVEFnRUFNQk1HQnlxR1NNNDlBZ0VHQ0NxR1NNNDlBd0VIQkhrd2R3SUJBUVFn\n-----END PRIVATE KEY-----\n"
FAKE_XCRUN = """#!/usr/bin/env bash
set -euo pipefail
key="$API_PRIVATE_KEYS_DIR/AuthKey_KEYID12345.p8"
[ -f "./private_keys/AuthKey_KEYID12345.p8" ]
python3 -c 'import os, sys; print(oct(os.stat(sys.argv[1]).st_mode & 0o777)[2:])' "$key" >> "$FAKE/modes"
printf '%s\\n' "$*" >> "$FAKE/calls"
echo "altool answered for key KEYID12345 and issuer 01234567-89ab-cdef-0123-456789abcdef"
case "$2" in
  --validate-app) exit "${FAKE_VALIDATE_EXIT:-0}" ;;
  *) exit 0 ;;
esac
"""


class UploadTestflightTest(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp(prefix="hail-upload-test."))
        for name in ("bin", "fake", "runner", "logs"):
            (self.tmp / name).mkdir()
        xcrun = self.tmp / "bin" / "xcrun"
        xcrun.write_text(FAKE_XCRUN)
        xcrun.chmod(0o755)
        self.pkg = self.tmp / "Hail_0.1.0_mas.pkg"
        self.pkg.write_bytes(b"pkg")

    def tearDown(self):
        shutil.rmtree(self.tmp)

    def upload(self, *flags, **extra):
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
        return subprocess.run(
            [str(UPLOAD), *flags, str(self.pkg), "0.1.0", "42", str(self.tmp / "logs")],
            capture_output=True,
            text=True,
            env=env,
        )

    def calls(self):
        path = self.tmp / "fake" / "calls"
        return path.read_text().splitlines() if path.exists() else []

    def assert_no_key_left(self):
        self.assertEqual(list((self.tmp / "runner").iterdir()), [])

    def test_a_dry_run_validates_and_never_uploads(self):
        result = self.upload("--dry-run")
        self.assertEqual(result.returncode, 0, result.stderr)
        calls = self.calls()
        self.assertEqual(len(calls), 1, calls)
        self.assertTrue(calls[0].startswith(f"altool --validate-app -f {self.pkg} -t macos --apiKey {KEY_ID}"))
        self.assertNotIn("--upload-package", result.stdout + "".join(calls))
        self.assert_no_key_left()

    def test_an_upload_validates_then_uploads_with_the_build_identity(self):
        result = self.upload()
        self.assertEqual(result.returncode, 0, result.stderr)
        calls = self.calls()
        self.assertEqual(len(calls), 2, calls)
        self.assertIn("--validate-app", calls[0])
        self.assertIn(
            f"altool --upload-package {self.pkg} -t macos --apple-id 6844159819 --bundle-id dev.globalart.hail "
            f"--bundle-version 42 --bundle-short-version-string 0.1.0 --apiKey {KEY_ID} --apiIssuer {ISSUER}",
            calls[1],
        )
        self.assertEqual((self.tmp / "fake" / "modes").read_text().split(), ["600", "600"])
        self.assert_no_key_left()

    def test_the_logs_carry_no_key_or_issuer_id(self):
        result = self.upload()
        self.assertEqual(result.returncode, 0, result.stderr)
        for log in (self.tmp / "logs").iterdir():
            text = log.read_text()
            self.assertIn("altool answered", text)
            self.assertNotIn(KEY_ID, text)
            self.assertNotIn(ISSUER, text)
        self.assertNotIn(KEY_ID, result.stdout)

    def test_a_failed_validation_uploads_nothing_and_removes_the_key(self):
        result = self.upload(FAKE_VALIDATE_EXIT="1")
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(len(self.calls()), 1)
        self.assert_no_key_left()

    def test_malformed_identifiers_stop_before_the_key_is_written(self):
        for name, value in (
            ("ASC_KEY_ID", "short"),
            ("APPLE_BUNDLE_ID", "dev.globalart.other"),
            ("ASC_API_KEY_P8", base64.b64encode(b"not a key").decode()),
        ):
            with self.subTest(name=name):
                result = self.upload(**{name: value})
                self.assertNotEqual(result.returncode, 0)
                self.assertEqual(self.calls(), [])
                self.assert_no_key_left()


if __name__ == "__main__":
    unittest.main()
