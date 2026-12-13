import datetime
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

import ios_fixtures as fx

VERIFY = fx.RELEASE / "verify-ios.sh"


@unittest.skipUnless(fx.available(), "needs macOS with Xcode, the iPhoneOS SDK and /usr/bin/openssl")
class VerifyIosTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.root = Path(tempfile.mkdtemp(prefix="hail-verify-ios-test."))
        cls.identity = fx.Identity(cls.root / "identity")
        cls.other = fx.Identity(cls.root / "other")
        cls.main = fx.compile_main(fx.PLAIN_MAIN, cls.root / "main")
        cls.private_main = fx.compile_main(fx.PRIVATE_MAIN, cls.root / "private-main")
        cls.assets = fx.compile_assets(cls.root / "assets")
        cls.keychain = fx.Keychain(cls.root / "keychain", cls.identity)
        cls.sign_script = fx.SignScript(cls.root / "sign")
        cls.before = fx.user_keychains()

    @classmethod
    def tearDownClass(cls):
        cls.keychain.close()
        shutil.rmtree(cls.root)

    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp(prefix="case.", dir=self.root))

    def tearDown(self):
        self.assertEqual(fx.user_keychains(), self.before)

    def signed_app(self, main=None, info=None, entitlements=None, data=None, extra=None):
        app = fx.make_app(self.tmp / "build", main or self.main, self.assets, info)
        for name, content in (extra or {}).items():
            (app / name).mkdir() if content is None else (app / name).write_text(content)
        embedded = self.identity.wrap(data or fx.profile([self.identity.der]), self.tmp / "profile.mobileprovision")
        self.keychain.sign(app, entitlements or fx.ios.expected_entitlements(fx.TEAM), embedded)
        return app

    def verify(self, target, team=fx.TEAM):
        env = dict(fx.os.environ, APPLE_TEAM_ID=team)
        return subprocess.run([str(VERIFY), str(target), fx.VERSION, fx.BUILD], capture_output=True, text=True, env=env)

    def assert_refused(self, target, message, team=fx.TEAM):
        result = self.verify(target, team)
        self.assertNotEqual(result.returncode, 0, result.stdout)
        self.assertIn(message, result.stderr)

    def test_the_ipa_from_sign_ios_passes(self):
        app = fx.make_app(self.tmp / "build", self.main, self.assets)
        runner = self.tmp / "runner"
        runner.mkdir()
        embedded = self.identity.wrap(fx.profile([self.identity.der]), self.tmp / "profile.mobileprovision")
        signed = subprocess.run(
            [str(self.sign_script.path), str(app), str(self.tmp / "dist"), fx.VERSION],
            capture_output=True,
            text=True,
            env=self.sign_script.env(fx.secrets_env(self.identity, embedded, runner)),
        )
        self.assertEqual(signed.returncode, 0, signed.stderr)
        result = self.verify(self.tmp / "dist" / f"Hail_{fx.VERSION}_ios.ipa")
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_an_extra_entitlement_is_refused(self):
        entitlements = fx.ios.expected_entitlements(fx.TEAM)
        entitlements["keychain-access-groups"] = [f"{fx.TEAM}.*"]
        self.assert_refused(self.signed_app(entitlements=entitlements), "unexpected key keychain-access-groups")

    def test_a_development_signature_is_refused(self):
        entitlements = fx.ios.expected_entitlements(fx.TEAM)
        entitlements["get-task-allow"] = True
        self.assert_refused(self.signed_app(entitlements=entitlements), "get-task-allow is true")

    def test_a_pem_in_the_bundle_is_refused(self):
        self.assert_refused(self.signed_app(extra={"lab-ca.pem": "certificate"}), "lab-ca.pem is a certificate file")

    def test_nested_frameworks_are_refused(self):
        self.assert_refused(self.signed_app(extra={"Frameworks": None}), "Frameworks/ is not expected")

    def test_the_private_scdynamicstore_api_is_refused_with_the_slice_that_removes_it(self):
        result = self.verify(self.signed_app(main=self.private_main))
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("binary: imports _SCDynamicStoreCopyValue", result.stderr)
        self.assertIn("slice I3c", result.stderr)

    def test_a_profile_of_another_team_is_refused(self):
        self.assert_refused(self.signed_app(), f"team {fx.TEAM} is not APPLE_TEAM_ID ZZZZZ99999", team="ZZZZZ99999")

    def test_an_expired_profile_is_refused(self):
        data = fx.profile([self.identity.der], ExpirationDate=datetime.datetime(2020, 1, 1))
        self.assert_refused(self.signed_app(data=data), "profile: expired")

    def test_a_signing_certificate_outside_the_profile_is_refused(self):
        self.assert_refused(self.signed_app(data=fx.profile([self.other.der])), "not one of the embedded profile's")

    def test_the_bundle_facts_must_match_the_store_rules(self):
        for key, value, message in (
            ("MinimumOSVersion", "16.0", "MinimumOSVersion must be '17.0'"),
            ("UIDeviceFamily", [1, 2], "UIDeviceFamily must be [1]"),
            ("DTPlatformName", "iphonesimulator", "DTPlatformName must be 'iphoneos'"),
            ("CFBundleVersion", "41", "CFBundleVersion must be '42'"),
            ("ITSAppUsesNonExemptEncryption", True, "must be the boolean false"),
            ("CFBundleIcons", {}, "CFBundleIcons does not name the AppIcon"),
        ):
            with self.subTest(key=key):
                shutil.rmtree(self.tmp / "build", ignore_errors=True)
                self.assert_refused(self.signed_app(info=fx.info(**{key: value})), message)

    def test_a_bundle_without_the_privacy_manifest_or_the_icon_is_refused(self):
        app = fx.make_app(self.tmp / "build", self.main, self.assets)
        (app / "PrivacyInfo.xcprivacy").unlink()
        (app / "Assets.car").unlink()
        embedded = self.identity.wrap(fx.profile([self.identity.der]), self.tmp / "profile.mobileprovision")
        self.keychain.sign(app, fx.ios.expected_entitlements(fx.TEAM), embedded)
        result = self.verify(app)
        self.assertIn("PrivacyInfo.xcprivacy is missing", result.stderr)
        self.assertIn("Assets.car is missing", result.stderr)

    def test_an_unsigned_bundle_is_refused(self):
        app = fx.make_app(self.tmp / "build", self.main, self.assets)
        result = self.verify(app)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("code object is not signed", result.stderr)


if __name__ == "__main__":
    unittest.main()
