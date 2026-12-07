import base64
import copy
import json
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import artifacts
import checks

CONF = json.loads(artifacts.TAURI_CONF.read_text())
DOCS = checks.DOCS.read_text()
SECRET_TEXT = "untrusted comment: rsign encrypted sec" + "ret key\nRWRTY0Iy" + "A" * 40 + "\n"
PUBLIC_TEXT = "untrusted comment: minisign public key: 0706050403020100\n" + base64.b64encode(
    b"Ed" + bytes(40)
).decode() + "\n"


def conf_with(edit):
    data = copy.deepcopy(CONF)
    edit(data)
    return data


class SecretKeyScanTest(unittest.TestCase):
    def test_plain_and_base64_secret_keys_are_found(self):
        self.assertTrue(checks.secret_key_problems("notes.txt", SECRET_TEXT))
        encoded = base64.b64encode(SECRET_TEXT.encode()).decode()
        self.assertTrue(checks.secret_key_problems("tauri.conf.json", f'{{"pubkey": "{encoded}"}}'))
        self.assertTrue(checks.secret_key_problems(".env", "TAURI_SIGNING_PRIVATE_KEY=" + encoded))

    def test_signing_material_files_are_found(self):
        for name in ("certs/developer-id.p12", "AuthKey_ABC.p8", "Hail.provisionprofile", "a.mobileprovision"):
            self.assertTrue(checks.secret_key_problems(name, ""))

    def test_public_keys_signatures_and_secret_names_pass(self):
        encoded = base64.b64encode(PUBLIC_TEXT.encode()).decode()
        self.assertEqual(checks.secret_key_problems("tauri.conf.json", encoded), [])
        signature = base64.b64encode(b"untrusted comment: signature from tauri sec" b"ret key\nRUQ=\n").decode()
        self.assertEqual(checks.secret_key_problems("Hail.app.tar.gz.sig", signature), [])
        self.assertEqual(
            checks.secret_key_problems("release.yml", "TAURI_SIGNING_PRIVATE_KEY: ${{ secrets.TAURI_SIGNING_PRIVATE_KEY }}"),
            [],
        )

    def test_the_repository_holds_no_secret_key(self):
        self.assertEqual(checks.repository_problems(checks.tracked_files()), [])


class CommittedRepositoryTest(unittest.TestCase):
    def test_the_release_configuration_has_no_problem(self):
        self.assertEqual(checks.all_problems(), [])


class TauriConfTest(unittest.TestCase):
    def test_the_committed_configuration_passes(self):
        self.assertEqual(checks.tauri_conf_problems(CONF, DOCS), [])

    def test_unsafe_or_drifting_settings_are_caught(self):
        secret = base64.b64encode(SECRET_TEXT.encode()).decode()
        for data, docs in (
            (conf_with(lambda c: c.update({"identifier": "dev.globalart.other"})), DOCS),
            (conf_with(lambda c: c["bundle"]["macOS"].update({"minimumSystemVersion": "13.6"})), DOCS),
            (CONF, DOCS.replace("macOS " + CONF["bundle"]["macOS"]["minimumSystemVersion"], "macOS 99")),
            (conf_with(lambda c: c["bundle"]["macOS"].update({"hardenedRuntime": False})), DOCS),
            (conf_with(lambda c: c["bundle"]["macOS"].update({"signingIdentity": "-"})), DOCS),
            (conf_with(lambda c: c["bundle"].update({"createUpdaterArtifacts": True})), DOCS),
            (conf_with(lambda c: c["plugins"]["updater"].update({"pubkey": secret})), DOCS),
            (conf_with(lambda c: c["plugins"]["updater"].update({"endpoints": ["http://example.com"]})), DOCS),
            (conf_with(lambda c: c["plugins"].update({"shell": {"open": True}})), DOCS),
        ):
            self.assertTrue(checks.tauri_conf_problems(data, docs))


if __name__ == "__main__":
    unittest.main()
