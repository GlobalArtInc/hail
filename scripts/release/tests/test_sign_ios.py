import datetime
import os
import plistlib
import re
import shutil
import subprocess
import tempfile
import unittest
import zipfile
from pathlib import Path

import ios_fixtures as fx

CLEANUP = fx.RELEASE / "ios-cleanup.sh"
LOGIN = "/Users/runner/Library/Keychains/login.keychain-db"
WRAPPED_SECURITY = """#!/usr/bin/env bash
set -euo pipefail
case "${1:-}" in
  list-keychains)
    if [ "${4:-}" = -s ]; then
      shift 4
      echo "set $*" >> "$FAKE/history.log"
      printf '%s\\n' "$@" > "$FAKE/search-list"
    else
      sed 's/.*/    "&"/' "$FAKE/search-list"
    fi
    ;;
  default-keychain) echo '    "/Users/runner/Library/Keychains/login.keychain-db"' ;;
  delete-keychain)
    echo "delete $2" >> "$FAKE/history.log"
    HOME="$FAKE/home" exec /usr/bin/security "$@"
    ;;
  *) HOME="$FAKE/home" exec /usr/bin/security "$@" ;;
esac
"""
WRAPPED_CODESIGN = """#!/usr/bin/env bash
set -euo pipefail
if [ "${1:-}" = --force ]; then
  keychain=""
  previous=""
  for argument in "$@"; do
    if [ "$previous" = --keychain ]; then
      keychain="$argument"
    fi
    previous="$argument"
  done
  listed=unlisted
  if grep -qxF "$keychain" "$FAKE/search-list"; then
    listed=listed
  fi
  secrets="${MAS_CERT_PASSWORD+password}${MAS_APP_CERT_P12+certificate}${IOS_PROVISIONING_PROFILE+profile}"
  echo "$listed secrets=[$secrets] home=$HOME" >> "$FAKE/codesign.log"
  if [ -n "${FAKE_CODESIGN_FAILS:-}" ]; then
    exit 1
  fi
fi
HOME="$FAKE/home" exec /usr/bin/codesign "$@"
"""


class PinnedCertificatesTest(unittest.TestCase):
    def test_the_ios_signing_trusts_the_same_apple_certificates_as_the_mac_signing(self):
        pinned = fx.pinned_certificates(fx.RELEASE / "sign-ios.sh")
        self.assertEqual(len(pinned), 6)
        self.assertEqual(pinned, fx.pinned_certificates(fx.RELEASE / "sign-mas.sh"))


@unittest.skipUnless(fx.available(), "needs macOS with Xcode, the iPhoneOS SDK and /usr/bin/openssl")
class SignIosTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.root = Path(tempfile.mkdtemp(prefix="hail-sign-ios-test."))
        cls.identity = fx.Identity(cls.root / "identity")
        cls.other = fx.Identity(cls.root / "other")
        cls.main = fx.compile_main(fx.PLAIN_MAIN, cls.root / "main")
        cls.assets = fx.compile_assets(cls.root / "assets")
        cls.script = fx.SignScript(cls.root / "sign")
        cls.wrappers = cls.root / "wrappers"
        cls.wrappers.mkdir()
        for name, body in (("security", WRAPPED_SECURITY), ("codesign", WRAPPED_CODESIGN)):
            (cls.wrappers / name).write_text(body)
            (cls.wrappers / name).chmod(0o755)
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

    def sign(self, data=None, team=fx.TEAM, password=fx.PASSWORD, app=None, dist=None, certificates=None, **extra):
        data = data or fx.profile([self.identity.der])
        embedded = self.identity.wrap(data, self.tmp / "profile.mobileprovision")
        env = self.script.env(fx.secrets_env(self.identity, embedded, self.runner, team, password), certificates)
        env.update(extra)
        command = [str(self.script.path), str(app or self.app), str(dist or self.dist), fx.VERSION]
        return subprocess.run(command, capture_output=True, text=True, env=env)

    def assert_refused(self, result, message):
        self.assertNotEqual(result.returncode, 0, result.stdout)
        self.assertIn(message, result.stderr)
        self.assertFalse(self.dist.exists())
        self.assertNotIn(fx.PASSWORD, result.stdout + result.stderr)

    def on_a_runner(self, label, **extra):
        fake = self.tmp / label
        (fake / "home").mkdir(mode=0o700, parents=True)
        (fake / "search-list").write_text(LOGIN + "\n")
        app = fx.make_app(fake / "build", self.main, self.assets)
        path = f"{self.wrappers}:{self.script.bin}:{os.environ['PATH']}"
        result = self.sign(app=app, dist=fake / "dist", PATH=path, FAKE=str(fake), GITHUB_ACTIONS="true", **extra)
        logs = {}
        for name in ("codesign", "history"):
            log = fake / f"{name}.log"
            logs[name] = log.read_text().splitlines() if log.exists() else []
        self.assertEqual((fake / "search-list").read_text().split(), [LOGIN])
        return result, logs, fake / "dist"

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

    def test_a_certificate_that_does_not_match_its_pinned_hash_stops_before_the_keychain(self):
        served = self.tmp / "served"
        shutil.copytree(self.script.certificates, served)
        (served / "AppleWWDRCAG4.cer").write_bytes(b"another certificate")
        result = self.sign(certificates=served)
        self.assertNotEqual(result.returncode, 0, result.stdout)
        self.assertIn("AppleWWDRCAG4.cer: FAILED", result.stdout)
        self.assertFalse(self.dist.exists())
        self.assertFalse((self.app / "embedded.mobileprovision").exists())

    def test_on_a_hosted_runner_the_keychain_leads_the_search_list_only_while_signing(self):
        for label, failure in (("signed", {}), ("refused", {"FAKE_CODESIGN_FAILS": "1"})):
            with self.subTest(label=label):
                result, logs, dist = self.on_a_runner(label, RUNNER_ENVIRONMENT="github-hosted", **failure)
                self.assertEqual(result.returncode != 0, bool(failure), result.stderr)
                self.assertEqual(logs["codesign"], [f"listed secrets=[] home={os.environ['HOME']}"])
                keychain = logs["history"][0].split()[1]
                self.assertTrue(keychain.startswith(f"{self.runner}/hail-ios-signing."))
                self.assertEqual(logs["history"], [f"set {keychain} {LOGIN}", f"set {LOGIN}", f"delete {keychain}"])
                self.assertEqual(dist.exists(), not failure)
                if failure:
                    self.assertIn("could not be built", result.stderr)

    def test_off_a_hosted_runner_the_search_list_is_never_set(self):
        result, logs, _ = self.on_a_runner("self-hosted", RUNNER_ENVIRONMENT="self-hosted")
        self.assertEqual(result.returncode, 0, result.stderr)
        home = re.escape(f"{self.runner}/hail-ios-signing.")
        self.assertRegex(logs["codesign"][0], rf"^unlisted secrets=\[\] home={home}\w+/home$")
        self.assertEqual([line.split()[0] for line in logs["history"]], ["delete"])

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


class IosCleanupHomeTest(unittest.TestCase):
    def test_the_keychain_is_deleted_in_the_home_that_created_it(self):
        tmp = Path(tempfile.mkdtemp(prefix="hail-ios-cleanup-home-test."))
        self.addCleanup(shutil.rmtree, tmp)
        (tmp / "bin").mkdir()
        (tmp / "bin" / "security").write_text('#!/usr/bin/env bash\necho "$HOME $*" >> "$FAKE_LOG"\n')
        (tmp / "bin" / "security").chmod(0o755)
        inherited = {key: value for key, value in os.environ.items() if key not in ("GITHUB_ACTIONS", "RUNNER_ENVIRONMENT")}
        for label, runner_environment in (("hosted", "github-hosted"), ("elsewhere", "self-hosted")):
            with self.subTest(label=label):
                runner = tmp / label
                keychain = runner / "hail-ios-signing.abc123" / "signing.keychain-db"
                keychain.parent.mkdir(parents=True)
                keychain.write_text("keychain")
                log = tmp / f"{label}.log"
                env = dict(
                    inherited,
                    PATH=f"{tmp / 'bin'}:{os.environ['PATH']}",
                    HOME=str(tmp / "runner-home"),
                    RUNNER_TEMP=str(runner),
                    FAKE_LOG=str(log),
                    GITHUB_ACTIONS="true",
                    RUNNER_ENVIRONMENT=runner_environment,
                )
                result = subprocess.run([str(CLEANUP)], capture_output=True, text=True, env=env)
                self.assertEqual(result.returncode, 0, result.stderr)
                expected = tmp / "runner-home" if label == "hosted" else keychain.parent / "home"
                self.assertEqual(log.read_text().splitlines()[0], f"{expected} delete-keychain {keychain}")


if __name__ == "__main__":
    unittest.main()
