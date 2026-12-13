import ast
import base64
import datetime
import hashlib
import os
import plistlib
import shutil
import sys
import tempfile
import unittest
import zipfile
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import ios
from entitlements import ReleaseError

TEAM = "ABCDE12345"
NOW = datetime.datetime(2026, 12, 13, tzinfo=datetime.timezone.utc)
MINE = b"distribution certificate"
OTHER = b"another certificate"
PASSWORD = "p a\"s\\s'w$rd"
FAKE_SECURITY = """#!/usr/bin/env python3
import os, shlex, sys
line = sys.stdin.read()
with open(os.environ["FAKE_LOG"], "a") as log:
    log.write(repr(sys.argv[1:]) + "\\t" + repr(shlex.split(line)) + "\\n")
if os.environ.get("FAKE_FAIL") in shlex.split(line):
    print("security: failed for " + line.strip(), file=sys.stderr)
    sys.exit(1)
"""


def profile(**changes):
    data = {
        "TeamIdentifier": [TEAM],
        "ApplicationIdentifierPrefix": [TEAM],
        "Platform": ["iOS", "xrOS", "visionOS"],
        "ExpirationDate": datetime.datetime(2027, 12, 7),
        "DeveloperCertificates": [OTHER, MINE],
        "Entitlements": {
            "application-identifier": f"{TEAM}.dev.globalart.hail",
            "com.apple.developer.team-identifier": TEAM,
            "get-task-allow": False,
            "beta-reports-active": True,
            "keychain-access-groups": [f"{TEAM}.*"],
        },
    }
    data.update(changes)
    return data


def granting(**entitlements):
    data = profile()
    data["Entitlements"] = dict(data["Entitlements"], **entitlements)
    return data


def digest(certificate):
    return hashlib.sha1(certificate).hexdigest().upper()


class ProfileTest(unittest.TestCase):
    def test_an_app_store_profile_of_the_team_passes(self):
        self.assertEqual(ios.checked_profile_team(profile(), NOW, TEAM), TEAM)

    def test_a_profile_that_is_not_for_the_app_store_on_ios_is_refused(self):
        for label, data, message in (
            ("team", profile(), "is not APPLE_TEAM_ID"),
            ("expired", profile(ExpirationDate=datetime.datetime(2026, 12, 1)), "expired"),
            ("platform", profile(Platform=["OSX"]), "not an iOS profile"),
            ("ad hoc", profile(ProvisionedDevices=["00008110-000000000000001E"]), "provisions devices"),
            ("development", granting(**{"get-task-allow": True}), "get-task-allow is not false"),
            ("testflight", granting(**{"beta-reports-active": False}), "does not grant beta-reports-active"),
            ("bundle", granting(**{"application-identifier": f"{TEAM}.*"}), "does not grant application-identifier"),
        ):
            with self.subTest(label=label):
                team = "ZZZZZ99999" if label == "team" else TEAM
                with self.assertRaisesRegex(ReleaseError, message):
                    ios.checked_profile_team(data, NOW, team)


class IdentityTest(unittest.TestCase):
    def listing(self, *lines):
        return "\n".join(["Policy: Code Signing", "  Matching identities", *lines, "  Valid identities only"])

    def test_the_identity_whose_certificate_is_in_the_profile_is_chosen_by_hash(self):
        listing = self.listing(
            f'  1) {digest(b"unrelated")} "Apple Distribution: Someone ({TEAM})"',
            f'  2) {digest(MINE)} "Apple Distribution: Hail ({TEAM})" (CSSMERR_TP_NOT_TRUSTED)',
        )
        self.assertEqual(ios.choose_identity(listing, profile(), TEAM), digest(MINE))

    def test_no_match_or_another_kind_of_certificate_is_refused(self):
        for listing, message in (
            (self.listing(f'  1) {digest(b"unrelated")} "Apple Distribution: Someone ({TEAM})"'), "found 0"),
            (self.listing(f'  1) {digest(MINE)} "Apple Development: Hail ({TEAM})"'), "not Apple Distribution"),
            (self.listing(f'  1) {digest(MINE)} "Apple Distribution: Hail (ZZZZZ99999)"'), "not Apple Distribution"),
        ):
            with self.subTest(message=message), self.assertRaisesRegex(ReleaseError, message):
                ios.choose_identity(listing, profile(), TEAM)


class EntitlementsTest(unittest.TestCase):
    def test_the_signed_set_is_exact_and_has_no_keychain_group(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "app.entitlements"
            ios.write_entitlements(out, profile(), TEAM)
            with open(out, "rb") as handle:
                written = plistlib.load(handle)
        self.assertEqual(
            written,
            {
                "application-identifier": f"{TEAM}.dev.globalart.hail",
                "com.apple.developer.team-identifier": TEAM,
                "get-task-allow": False,
                "beta-reports-active": True,
            },
        )

    def test_an_entitlement_the_profile_does_not_grant_stops_the_signing(self):
        data = profile()
        del data["Entitlements"]["beta-reports-active"]
        with tempfile.TemporaryDirectory() as tmp, self.assertRaisesRegex(ReleaseError, "beta-reports-active"):
            ios.write_entitlements(Path(tmp) / "app.entitlements", data, TEAM)


class IpaTest(unittest.TestCase):
    def ipa(self, names):
        handle = tempfile.NamedTemporaryFile(suffix=".ipa", delete=False)
        handle.close()
        self.addCleanup(os.unlink, handle.name)
        with zipfile.ZipFile(handle.name, "w") as archive:
            for name in names:
                archive.writestr(name, b"")
        return Path(handle.name)

    def test_only_payload_with_the_app_passes(self):
        self.assertEqual(ios.ipa_problems(self.ipa(["Payload/", "Payload/Hail.app/", "Payload/Hail.app/Hail"])), [])

    def test_another_layout_or_resource_fork_debris_is_refused(self):
        for names in (
            ["Hail.app/Hail"],
            ["Payload/Hail.app/Hail", "Payload/Other.app/Other"],
            ["Payload/Hail.app/Hail", "__MACOSX/Payload/._Hail.app"],
        ):
            with self.subTest(names=names):
                self.assertTrue(ios.ipa_problems(self.ipa(names)))


class SymbolTest(unittest.TestCase):
    def test_scdynamicstore_is_refused_and_named(self):
        problems = ios.symbol_problems("_SCDynamicStoreCopyValue\n_SCDynamicStoreCreate\n_malloc\n")
        self.assertEqual(len(problems), 1)
        self.assertIn("_SCDynamicStoreCopyValue, _SCDynamicStoreCreate", problems[0])
        self.assertIn("I3c", problems[0])
        self.assertEqual(ios.symbol_problems("_SCNetworkReachabilityCreateWithName\n_malloc\n"), [])


class KeychainTest(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp(prefix="hail-ios-keychain-test."))
        (self.tmp / "bin").mkdir()
        (self.tmp / "bin" / "security").write_text(FAKE_SECURITY)
        (self.tmp / "bin" / "security").chmod(0o755)
        self.log = self.tmp / "security.log"
        self.keychain = self.tmp / "signing.keychain-db"
        self.addCleanup(shutil.rmtree, self.tmp)

    def fill(self, **extra):
        values = {
            "PATH": f"{self.tmp / 'bin'}:{os.environ['PATH']}",
            "FAKE_LOG": str(self.log),
            "MAS_APP_CERT_P12": base64.b64encode(b"p12").decode(),
            "MAS_CERT_PASSWORD": PASSWORD,
        }
        values.update(extra)
        certificates = [self.tmp / "AppleWWDRCAG3.cer", self.tmp / "AppleRootCA-G3.cer"]
        for path in certificates:
            path.write_bytes(b"certificate")
        with mock.patch.dict(os.environ, values):
            ios.fill_keychain(self.keychain, certificates)

    def calls(self):
        return [line.split("\t") for line in self.log.read_text().splitlines()]

    def test_the_passwords_reach_security_only_through_its_input(self):
        self.fill()
        calls = self.calls()
        self.assertEqual([arguments for arguments, _ in calls], ["['-i']"] * 7)
        words = [ast.literal_eval(line) for _, line in calls]
        self.assertEqual([command[:2] for command in words], [
            ["create-keychain", "-p"],
            ["set-keychain-settings", "-lut"],
            ["unlock-keychain", "-p"],
            ["import", str(self.tmp / "AppleWWDRCAG3.cer")],
            ["import", str(self.tmp / "AppleRootCA-G3.cer")],
            ["import", str(self.tmp / "app.p12")],
            ["set-key-partition-list", "-S"],
        ])
        self.assertEqual(words[5][words[5].index("-P") + 1], PASSWORD)
        self.assertEqual(words[0][2], words[2][2])
        self.assertFalse((self.tmp / "app.p12").exists())

    def test_a_failure_hides_the_passwords_and_removes_the_certificate(self):
        with self.assertRaises(ReleaseError) as caught:
            self.fill(FAKE_FAIL="pkcs12")
        self.assertIn("security import failed", str(caught.exception))
        self.assertNotIn(PASSWORD, str(caught.exception))
        self.assertNotIn(ios._quoted(PASSWORD)[1:-1], str(caught.exception))
        self.assertIn("***", str(caught.exception))
        self.assertFalse((self.tmp / "app.p12").exists())

    def test_a_password_with_a_line_break_is_refused_before_any_keychain(self):
        with self.assertRaisesRegex(ReleaseError, "line break"):
            self.fill(MAS_CERT_PASSWORD="one\ntwo")
        self.assertFalse(self.log.exists())


if __name__ == "__main__":
    unittest.main()
