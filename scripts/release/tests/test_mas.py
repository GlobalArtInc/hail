import copy
import datetime
import json
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import entitlements
import mas
from entitlements import ReleaseError

TEAM = "3SH4SZ8M32"
NOW = datetime.datetime(2026, 12, 7, tzinfo=datetime.timezone.utc)


def template():
    return entitlements.load(entitlements.MAS_TEMPLATE)


def store_profile():
    return {
        "TeamIdentifier": [TEAM],
        "ApplicationIdentifierPrefix": [TEAM],
        "Platform": ["OSX"],
        "ExpirationDate": datetime.datetime(2027, 12, 7),
        "Entitlements": {
            "com.apple.application-identifier": f"{TEAM}.dev.globalart.hail",
            "com.apple.developer.team-identifier": TEAM,
            "keychain-access-groups": [f"{TEAM}.*"],
        },
    }


class StoreEntitlementsTest(unittest.TestCase):
    def test_the_committed_template_is_exactly_the_reviewed_set(self):
        self.assertEqual(
            entitlements.template_problems(template(), entitlements.MAS_EXPECTED, "mas entitlements"), []
        )

    def test_a_widened_sandbox_is_refused(self):
        for key in (
            "com.apple.security.get-task-allow",
            "com.apple.security.cs.disable-library-validation",
            "com.apple.security.temporary-exception.files.absolute-path.read-write",
            "com.apple.security.files.downloads.read-write",
            "com.apple.security.device.camera",
        ):
            data = template()
            data[key] = True
            with self.assertRaisesRegex(ReleaseError, f"unexpected key {key}"):
                entitlements.render_mas(data, TEAM)
        data = template()
        del data["com.apple.security.app-sandbox"]
        with self.assertRaisesRegex(ReleaseError, "missing key com.apple.security.app-sandbox"):
            entitlements.render_mas(data, TEAM)

    def test_the_team_from_the_profile_fills_the_app_id_and_the_access_group(self):
        team = entitlements.mas_profile_team(store_profile(), NOW)
        rendered = entitlements.render_mas(template(), team)
        self.assertEqual(rendered["com.apple.application-identifier"], f"{TEAM}.dev.globalart.hail")
        self.assertEqual(rendered["com.apple.developer.team-identifier"], TEAM)
        self.assertEqual(rendered["keychain-access-groups"], [f"{TEAM}.dev.globalart.hail"])
        self.assertIs(rendered["com.apple.security.app-sandbox"], True)
        with self.assertRaises(ReleaseError):
            entitlements.render_mas(template(), "lowercase1")


class StoreProfileTest(unittest.TestCase):
    def refused(self, change, message):
        profile = store_profile()
        change(profile)
        with self.assertRaisesRegex(ReleaseError, message):
            entitlements.mas_profile_team(profile, NOW)

    def test_only_a_valid_store_profile_of_the_app_is_taken(self):
        self.assertEqual(entitlements.mas_profile_team(store_profile(), NOW), TEAM)
        self.refused(lambda p: p.update(ProvisionsAllDevices=True), "not a Mac App Store profile")
        self.refused(lambda p: p.update(ProvisionedDevices=["x"]), "not a Mac App Store profile")
        self.refused(lambda p: p["Entitlements"].update({"com.apple.security.get-task-allow": True}), "development")
        self.refused(lambda p: p.update(Platform=["iOS"]), "not a macOS profile")
        self.refused(lambda p: p.update(ExpirationDate=datetime.datetime(2026, 12, 1)), "expired")
        self.refused(
            lambda p: p["Entitlements"].update({"com.apple.application-identifier": f"{TEAM}.dev.other"}),
            "application-identifier",
        )
        self.refused(
            lambda p: p["Entitlements"].update({"keychain-access-groups": [f"{TEAM}.dev.other"]}), "does not cover"
        )

    def test_a_store_profile_is_not_a_developer_id_profile(self):
        with self.assertRaisesRegex(ReleaseError, "not a Developer ID profile"):
            entitlements.profile_team(store_profile(), NOW)


class StoreBuildTest(unittest.TestCase):
    def test_the_build_number_is_the_run_number_plus_the_offset(self):
        self.assertEqual(mas.build_number("7", ""), "7")
        self.assertEqual(mas.build_number("7", "1000"), "1007")
        for run, offset in (("7", "-1"), ("x", "0"), ("7", "1.5"), ("0", "0"), ("", "0")):
            with self.assertRaises(ReleaseError):
                mas.build_number(run, offset)

    def test_the_store_version_has_one_to_three_numbers(self):
        self.assertEqual(mas.store_version("0.1.0"), "0.1.0")
        for version in ("1.2.3-rc.1", "1.2.3.4", "01.2", ""):
            with self.assertRaises(ReleaseError):
                mas.store_version(version)

    def test_the_committed_overlay_drops_the_updater(self):
        conf = json.loads((mas.TAURI_DIR / "tauri.conf.json").read_text())
        overlay = json.loads(mas.OVERLAY.read_text())
        self.assertEqual(mas.overlay_problems(conf, overlay), [])
        self.assertNotIn("updater", mas.merged(conf, overlay)["plugins"])
        kept = copy.deepcopy(overlay)
        del kept["plugins"]
        self.assertTrue(mas.overlay_problems(conf, kept))
        moved = copy.deepcopy(overlay)
        moved["bundle"]["macOS"]["entitlements"] = "macos/Hail.entitlements"
        self.assertTrue(mas.overlay_problems(conf, moved))

    def test_the_encryption_declaration_stays_out_of_the_shared_files(self):
        self.assertEqual(mas.store_only_problems({"Info.plist": "<key>ITSEncryptionExportComplianceCode</key>"}), [])
        found = mas.store_only_problems({"Info.plist": "<key>ITSAppUsesNonExemptEncryption</key>", "a.sh": "x"})
        self.assertEqual(len(found), 1)
        self.assertIn("Info.plist", found[0])

    def test_upload_identifiers_are_checked(self):
        good = {
            "ASC_KEY_ID": "ABCDE12345",
            "ASC_ISSUER_ID": "01234567-89ab-cdef-0123-456789abcdef",
            "APPLE_APP_ID": "6844159819",
            "APPLE_BUNDLE_ID": "dev.globalart.hail",
        }
        self.assertEqual(mas.upload_problems(good), [])
        for name, value in (("ASC_KEY_ID", "../x"), ("APPLE_APP_ID", "6844159819 --x"), ("APPLE_BUNDLE_ID", "x")):
            self.assertTrue(mas.upload_problems(dict(good, **{name: value})), name)


if __name__ == "__main__":
    unittest.main()
