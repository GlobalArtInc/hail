import copy
import datetime
import hashlib
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import entitlements
from entitlements import ReleaseError

TEAM = "ABCDE12345"
NOW = datetime.datetime(2026, 12, 6, tzinfo=datetime.timezone.utc)


def template():
    return entitlements.load(entitlements.TEMPLATE)


def profile():
    return {
        "TeamIdentifier": [TEAM],
        "ApplicationIdentifierPrefix": [TEAM],
        "ProvisionsAllDevices": True,
        "ExpirationDate": datetime.datetime(2030, 1, 1),
        "Entitlements": {
            "com.apple.application-identifier": f"{TEAM}.dev.globalart.hail",
            "com.apple.developer.team-identifier": TEAM,
            "keychain-access-groups": [f"{TEAM}.*"],
        },
    }


class TemplateTest(unittest.TestCase):
    def test_the_committed_template_passes(self):
        self.assertEqual(entitlements.template_problems(template()), [])

    def test_weakening_entitlements_are_refused(self):
        for key in (
            "com.apple.security.cs.allow-jit",
            "com.apple.security.cs.allow-unsigned-executable-memory",
            "com.apple.security.cs.disable-library-validation",
            "com.apple.security.cs.allow-dyld-environment-variables",
            "com.apple.security.get-task-allow",
            "com.apple.security.application-groups",
        ):
            data = template()
            data[key] = True
            self.assertIn(f"entitlements: unexpected key {key}", entitlements.template_problems(data))

    def test_a_missing_or_changed_key_is_refused(self):
        data = template()
        del data["com.apple.security.device.audio-input"]
        self.assertTrue(entitlements.template_problems(data))
        data = template()
        data["keychain-access-groups"] = ["$(AppIdentifierPrefix)*"]
        self.assertTrue(entitlements.template_problems(data))
        data = template()
        data["com.apple.security.network.client"] = 1
        self.assertTrue(entitlements.template_problems(data))


class RenderTest(unittest.TestCase):
    def test_dry_run_drops_every_restricted_entitlement(self):
        rendered = entitlements.render(template(), "dry-run", None)
        self.assertEqual(
            rendered,
            {
                "com.apple.security.device.audio-input": True,
                "com.apple.security.network.client": True,
            },
        )

    def test_release_fills_in_the_team(self):
        self.assertEqual(
            entitlements.render(template(), "release", TEAM),
            {
                "com.apple.application-identifier": f"{TEAM}.dev.globalart.hail",
                "com.apple.developer.team-identifier": TEAM,
                "com.apple.security.device.audio-input": True,
                "com.apple.security.network.client": True,
                "keychain-access-groups": [f"{TEAM}.dev.globalart.hail"],
            },
        )

    def test_bad_input_is_refused(self):
        with self.assertRaises(ReleaseError):
            entitlements.render(template(), "release", None)
        with self.assertRaises(ReleaseError):
            entitlements.render(template(), "release", "abcde12345")
        with self.assertRaises(ReleaseError):
            entitlements.render(template(), "dry-run", TEAM)
        with self.assertRaises(ReleaseError):
            entitlements.render(template(), "ad-hoc", None)
        weakened = template()
        weakened["com.apple.security.cs.allow-jit"] = True
        with self.assertRaises(ReleaseError):
            entitlements.render(weakened, "dry-run", None)


class ProfileTest(unittest.TestCase):
    def test_a_developer_id_profile_with_keychain_sharing_passes(self):
        self.assertEqual(entitlements.profile_team(profile(), NOW), TEAM)
        exact = profile()
        exact["Entitlements"]["keychain-access-groups"] = [f"{TEAM}.dev.globalart.hail"]
        self.assertEqual(entitlements.profile_team(exact, NOW), TEAM)

    def test_profiles_that_cannot_back_the_entitlements_are_refused(self):
        def changed(edit):
            data = copy.deepcopy(profile())
            edit(data)
            return data

        broken = [
            changed(lambda p: p["Entitlements"].pop("keychain-access-groups")),
            changed(lambda p: p["Entitlements"].update({"keychain-access-groups": ["ZZZZZ99999.*"]})),
            changed(lambda p: p["Entitlements"].update({"com.apple.application-identifier": f"{TEAM}.other"})),
            changed(lambda p: p.update({"ProvisionsAllDevices": False})),
            changed(lambda p: p.update({"ExpirationDate": datetime.datetime(2026, 12, 1)})),
            changed(lambda p: p.update({"TeamIdentifier": [TEAM, "ZZZZZ99999"]})),
            changed(lambda p: p.update({"ApplicationIdentifierPrefix": ["ZZZZZ99999"]})),
        ]
        for data in broken:
            with self.assertRaises(ReleaseError):
                entitlements.profile_team(data, NOW)


class ProfileCertificateTest(unittest.TestCase):
    def test_the_signing_certificate_must_be_in_the_profile(self):
        data = {"DeveloperCertificates": [b"old certificate", b"signing certificate"]}
        entitlements.check_profile_certificate(data, hashlib.sha1(b"signing certificate").hexdigest().upper())
        for broken, sha1 in (
            (data, hashlib.sha1(b"renewed certificate").hexdigest().upper()),
            (data, hashlib.sha1(b"signing certificate").hexdigest()),
            ({}, hashlib.sha1(b"signing certificate").hexdigest().upper()),
            ({"DeveloperCertificates": ["signing certificate"]}, hashlib.sha1(b"signing certificate").hexdigest().upper()),
        ):
            with self.assertRaises(ReleaseError):
                entitlements.check_profile_certificate(broken, sha1)


if __name__ == "__main__":
    unittest.main()
