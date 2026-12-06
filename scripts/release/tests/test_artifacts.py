import base64
import datetime
import os
import stat
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import artifacts
from entitlements import ReleaseError

NOW = datetime.datetime(2026, 12, 6, 10, 30, tzinfo=datetime.timezone.utc)


def b64(text):
    return base64.b64encode(text.encode()).decode()


def public_key():
    raw = base64.b64encode(b"Ed" + bytes(range(8)) + bytes(32)).decode()
    return b64(f"untrusted comment: minisign public key: 0706050403020100\n{raw}\n")


def signature():
    return b64(
        "untrusted comment: signature from tauri secret key\nRUQ=\n"
        "trusted comment: timestamp:1\tfile:Hail.app.tar.gz\nAAAA\n"
    )


class ManifestTest(unittest.TestCase):
    def test_both_mac_platforms_point_at_the_universal_archive(self):
        url = "https://github.com/o/r/releases/download/v1.2.3/Hail_1.2.3_universal.app.tar.gz"
        data = artifacts.manifest("1.2.3", signature() + "\n", url, NOW)
        self.assertEqual(data["version"], "1.2.3")
        self.assertEqual(data["pub_date"], "2026-12-06T10:30:00Z")
        self.assertEqual(set(data["platforms"]), {"darwin-aarch64", "darwin-x86_64"})
        for entry in data["platforms"].values():
            self.assertEqual(entry, {"signature": signature(), "url": url})

    def test_bad_inputs_are_refused(self):
        url = "https://example.com/a.tar.gz"
        for version, sig, link in (
            ("1.2", signature(), url),
            ("1.2.3", b64("not a signature"), url),
            ("1.2.3", "%%%", url),
            ("1.2.3", signature(), "http://example.com/a.tar.gz"),
            ("1.2.3", signature(), "https://example.com/a b.tar.gz"),
        ):
            with self.assertRaises(ReleaseError):
                artifacts.manifest(version, sig, link, NOW)


class PreflightTest(unittest.TestCase):
    def test_the_tag_must_match_the_app_version(self):
        version = artifacts.app_version()
        with mock.patch.object(artifacts, "updater_pubkey", return_value=public_key()):
            self.assertEqual(artifacts.preflight(f"v{version}"), version)
            for tag in (version, f"v{version}.1", "v9.9.9", f"v{version}$(id)", f"v{version}\n"):
                with self.assertRaises(ReleaseError):
                    artifacts.preflight(tag)

    def test_a_release_needs_a_real_public_key(self):
        version = artifacts.app_version()
        secret = b64("untrusted comment: rsign encrypted sec" + "ret key\nRWRT\n")
        for pubkey in ("", "%%%", secret, b64("untrusted comment: minisign public key: 1\nRWQ=\n")):
            with mock.patch.object(artifacts, "updater_pubkey", return_value=pubkey):
                with self.assertRaises(ReleaseError):
                    artifacts.preflight(f"v{version}")


class DecodeSecretTest(unittest.TestCase):
    def test_the_secret_is_written_privately_and_never_echoed(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "key.p8"
            with mock.patch.dict(os.environ, {"HAIL_TEST_SECRET": b64("payload") + "\n"}):
                artifacts.decode_secret("HAIL_TEST_SECRET", out)
            self.assertEqual(out.read_bytes(), b"payload")
            self.assertEqual(stat.S_IMODE(out.stat().st_mode), 0o600)
            with mock.patch.dict(os.environ, {"HAIL_TEST_SECRET": b64("again")}):
                with self.assertRaises(FileExistsError):
                    artifacts.decode_secret("HAIL_TEST_SECRET", out)

    def test_errors_name_the_variable_but_not_the_value(self):
        with tempfile.TemporaryDirectory() as tmp:
            for value in ("", "s3cr3t-not-base64!"):
                with mock.patch.dict(os.environ, {"HAIL_TEST_SECRET": value}):
                    with self.assertRaises(ReleaseError) as raised:
                        artifacts.decode_secret("HAIL_TEST_SECRET", Path(tmp) / "out")
                self.assertIn("HAIL_TEST_SECRET", str(raised.exception))
                self.assertNotIn("s3cr3t", str(raised.exception))
            self.assertFalse((Path(tmp) / "out").exists())


class NotaryStatusTest(unittest.TestCase):
    def test_status_needs_an_id_and_a_status(self):
        self.assertEqual(artifacts.notary_status({"id": "abc", "status": "Accepted"}), ("abc", "Accepted"))
        with self.assertRaises(ReleaseError):
            artifacts.notary_status({"status": "Invalid"})


if __name__ == "__main__":
    unittest.main()
