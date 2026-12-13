import datetime
import plistlib
import shutil
import subprocess
import tempfile
import unittest
import zipfile
from pathlib import Path

import ios_fixtures as fx

SIGN = fx.RELEASE / "sign-ios.sh"
CLEANUP = fx.RELEASE / "ios-cleanup.sh"


@unittest.skipUnless(fx.available(), "needs macOS with Xcode, the iPhoneOS SDK and /usr/bin/openssl")
class SignIosTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.root = Path(tempfile.mkdtemp(prefix="hail-sign-ios-test."))
        cls.identity = fx.Identity(cls.root / "identity")
        cls.other = fx.Identity(cls.root / "other")
        cls.main = fx.compile_main(fx.PLAIN_MAIN, cls.root / "main")
        cls.assets = fx.compile_assets(cls.root / "assets")
        cls.before = fx.user_keychains()

    @classmethod
    def tearDownClass(cls):
        shutil.rmtree(cls.root)

    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp(prefix="case.", dir=self.root))
        self.runner = self.tmp / "runner"
        self.runner.mkdir()
        self.app = fx.make_app(self.tmp / "build", self.main, self.assets)
        self.dist = self.tmp / "dist"

    def tearDown(self):
        self.assertEqual(list(self.runner.iterdir()), [])
        self.assertEqual(fx.user_keychains(), self.before)

    def sign(self, data=None, team=fx.TEAM, password=fx.PASSWORD):
        data = data or fx.profile([self.identity.der])
        embedded = self.identity.wrap(data, self.tmp / "profile.mobileprovision")
        env = fx.secrets_env(self.identity, embedded, self.runner, team, password)
        return subprocess.run([str(SIGN), str(self.app), str(self.dist), fx.VERSION], capture_output=True, text=True, env=env)

    def assert_refused(self, result, message):
        self.assertNotEqual(result.returncode, 0, result.stdout)
        self.assertIn(message, result.stderr)
        self.assertFalse(self.dist.exists())
        self.assertNotIn(fx.PASSWORD, result.stdout + result.stderr)

    def test_the_app_is_signed_with_the_identity_of_the_profile_and_packed_as_an_ipa(self):
        data = fx.profile([self.other.der, self.identity.der])
        result = self.sign(data)
        self.assertEqual(result.returncode, 0, result.stderr)
        ipa = self.dist / f"Hail_{fx.VERSION}_ios.ipa"
        with zipfile.ZipFile(ipa) as archive:
            self.assertIn("Payload/Hail.app/embedded.mobileprovision", archive.namelist())
            self.assertEqual(fx.ios.ipa_problems(ipa), [])
        signed = subprocess.run(
            ["codesign", "-d", "--entitlements", "-", "--xml", str(self.app)], capture_output=True, check=True
        ).stdout
        self.assertEqual(plistlib.loads(signed), fx.ios.expected_entitlements(fx.TEAM))
        details = subprocess.run(["codesign", "-dvv", str(self.app)], capture_output=True, text=True).stderr
        self.assertIn(f"Authority={self.identity.name}", details)

    def test_a_profile_of_another_team_is_refused(self):
        self.assert_refused(self.sign(team="ZZZZZ99999"), f"team {fx.TEAM} is not APPLE_TEAM_ID ZZZZZ99999")

    def test_an_expired_profile_is_refused(self):
        data = fx.profile([self.identity.der], ExpirationDate=datetime.datetime(2020, 1, 1))
        self.assert_refused(self.sign(data), "profile: expired")

    def test_a_profile_without_the_certificate_of_the_p12_is_refused(self):
        self.assert_refused(self.sign(fx.profile([self.other.der])), "found 0")

    def test_a_profile_that_does_not_grant_testflight_is_refused(self):
        data = fx.profile([self.identity.der])
        del data["Entitlements"]["beta-reports-active"]
        self.assert_refused(self.sign(data), "does not grant beta-reports-active")

    def test_a_pem_in_the_bundle_is_refused(self):
        (self.app / "lab-ca.pem").write_text("certificate")
        self.assert_refused(self.sign(), "carries a .pem file")

    def test_a_wrong_certificate_password_fails_without_showing_it(self):
        self.assert_refused(self.sign(password="wrong" + fx.PASSWORD), "security import failed")


@unittest.skipUnless(fx.available(), "needs macOS with security")
class IosCleanupTest(unittest.TestCase):
    def test_a_left_keychain_and_key_directory_are_removed(self):
        runner = Path(tempfile.mkdtemp(prefix="hail-ios-cleanup-test."))
        try:
            signing = runner / "hail-ios-signing.abc123"
            (signing / "home").mkdir(parents=True)
            keychain = signing / "signing.keychain-db"
            subprocess.run(
                ["security", "create-keychain", "-p", "test", str(keychain)],
                check=True,
                env=dict(fx.os.environ, HOME=str(signing / "home")),
            )
            (runner / "hail-ios-upload.def456" / "private_keys").mkdir(parents=True)
            result = subprocess.run(
                [str(CLEANUP)], capture_output=True, text=True, env=dict(fx.os.environ, RUNNER_TEMP=str(runner))
            )
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(list(runner.iterdir()), [])
        finally:
            shutil.rmtree(runner)


if __name__ == "__main__":
    unittest.main()
