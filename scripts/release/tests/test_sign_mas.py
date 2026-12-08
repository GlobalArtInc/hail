import base64
import datetime
import hashlib
import os
import plistlib
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

RELEASE = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(RELEASE))

import entitlements
import mas

TEAM = "ABCDE12345"
APPLE_CERTIFICATE = re.compile(r'"(https://www\.apple\.com/\S+/([A-Za-z0-9-]+\.cer)) ([0-9a-f]{64})"')
FAKE_SECURITY = """#!/usr/bin/env bash
set -euo pipefail
echo "$*" >> "$FAKE/argv.log"
home=user
case "$HOME" in
  */hail-mas-signing/home) home=own ;;
esac
handle() {
  echo "$1" >> "$FAKE/security.log"
  case "$1" in
    cms) cp "$4" "$6" ;;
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
    create-keychain)
      touch "$4"
      echo "create home=$home" >> "$FAKE/history.log"
      if [ "$home" = user ] || [ -n "${FAKE_CREATE_LISTS:-}" ]; then
        echo "$4" >> "$FAKE/search-list"
      fi
      ;;
    delete-keychain)
      if [ -n "${FAKE_DELETE_FAILS:-}" ]; then
        exit 1
      fi
      echo "delete $2 home=$home" >> "$FAKE/history.log"
      rm -f "$2"
      if [ "$home" = user ]; then
        grep -vxF "$2" "$FAKE/search-list" > "$FAKE/search-list.new" || true
        mv "$FAKE/search-list.new" "$FAKE/search-list"
      fi
      ;;
    import)
      if [ "$6" = pkcs12 ]; then
        stat -f %Lp "$4" >> "$FAKE/keychain-mode.log"
      fi
      ;;
    find-identity) cat "$FAKE/identities-$4" ;;
    *) ;;
  esac
}
if [ "$1" = -i ]; then
  while IFS= read -r line; do
    eval "handle $line"
  done
else
  handle "$@"
fi
"""
FAKE_CODESIGN = """#!/usr/bin/env bash
set -euo pipefail
case "$1" in
  --verify) exit 0 ;;
  -d) cat "$FAKE/signed-app.plist" ;;
  *)
    entitlements="" identity="" keychain=""
    while [ "$#" -gt 1 ]; do
      case "$1" in
        --entitlements) entitlements="$2"; shift ;;
        --sign) identity="$2"; shift ;;
        --keychain) keychain="$2"; shift ;;
      esac
      shift
    done
    if grep -qxF "$keychain" "$FAKE/search-list"; then
      echo "codesign listed" >> "$FAKE/listed.log"
    else
      echo "codesign unlisted" >> "$FAKE/listed.log"
    fi
    if [ -n "${FAKE_CODESIGN_FAILS:-}" ]; then
      exit 1
    fi
    echo "$identity $1" >> "$FAKE/codesign.log"
    case "$1" in
      *.app)
        cp "$entitlements" "$FAKE/signed-app.plist"
        mkdir -p "$1/Contents/_CodeSignature"
        printf seal > "$1/Contents/_CodeSignature/CodeResources"
        ;;
      *) cp "$entitlements" "$FAKE/signed-${1##*/}.plist" ;;
    esac
    ;;
esac
"""
FAKE_PRODUCTBUILD = """#!/usr/bin/env bash
set -euo pipefail
printf '%s\\n' "$@" > "$FAKE/productbuild-arguments"
while [ "$#" -gt 1 ]; do
  if [ "$1" = --sign ]; then
    echo "$2" > "$FAKE/installer"
  fi
  if [ "$1" = --keychain ]; then
    if grep -qxF "$2" "$FAKE/search-list"; then
      echo "productbuild listed" >> "$FAKE/listed.log"
    else
      echo "productbuild unlisted" >> "$FAKE/listed.log"
    fi
  fi
  shift
done
printf pkg > "$1"
"""
FAKE_CURL = """#!/usr/bin/env bash
set -euo pipefail
while [ "$#" -gt 1 ]; do
  if [ "$1" = -o ]; then
    out="$2"
  fi
  shift
done
cp "$FAKE/certificates/${1##*/}" "$out"
"""
FAKE_PKGUTIL = """#!/usr/bin/env bash
exit 0
"""


def identity_line(index, certificate, name, team=TEAM):
    return f'  {index}) {hashlib.sha1(certificate).hexdigest().upper()} "{name} ({team})"\n'


def store_profile(certificates):
    return {
        "TeamIdentifier": [TEAM],
        "ApplicationIdentifierPrefix": [TEAM],
        "Platform": ["OSX"],
        "ExpirationDate": datetime.datetime(2099, 1, 1),
        "DeveloperCertificates": certificates,
        "Entitlements": {
            "com.apple.application-identifier": f"{TEAM}.dev.globalart.hail",
            "com.apple.developer.team-identifier": TEAM,
            "keychain-access-groups": [f"{TEAM}.*"],
        },
    }


class FakeTools(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp(prefix="hail-sign-mas-test."))
        self.fake = self.tmp / "fake"
        self.bin = self.tmp / "bin"
        self.runner = self.tmp / "runner"
        for directory in (self.fake / "certificates", self.bin, self.runner):
            directory.mkdir(parents=True)
        for name, body in (
            ("security", FAKE_SECURITY),
            ("codesign", FAKE_CODESIGN),
            ("productbuild", FAKE_PRODUCTBUILD),
            ("curl", FAKE_CURL),
            ("pkgutil", FAKE_PKGUTIL),
        ):
            (self.bin / name).write_text(body)
            (self.bin / name).chmod(0o755)
        self.search_list = ["/Users/runner/Library/Keychains/login.keychain-db"]
        (self.fake / "search-list").write_text("\n".join(self.search_list) + "\n")

    def tearDown(self):
        shutil.rmtree(self.tmp)

    def env(self, **extra):
        env = {key: value for key, value in os.environ.items() if key not in ("GITHUB_ACTIONS", "RUNNER_ENVIRONMENT")}
        env.update(PATH=f"{self.bin}:{env['PATH']}", FAKE=str(self.fake), RUNNER_TEMP=str(self.runner), **extra)
        return env

    def calls(self, tool):
        path = self.fake / f"{tool}.log"
        return path.read_text().splitlines() if path.exists() else []


class SignMasTest(FakeTools):
    def setUp(self):
        super().setUp()
        script = (RELEASE / "sign-mas.sh").read_text()
        pinned = APPLE_CERTIFICATE.findall(script)
        self.assertEqual(
            sorted(name for _, name, _ in pinned),
            [
                "AppleIncRootCertificate.cer",
                "AppleRootCA-G3.cer",
                "AppleWWDRCAG3.cer",
                "AppleWWDRCAG4.cer",
                "AppleWWDRCAG5.cer",
                "AppleWWDRCAG6.cer",
            ],
        )
        for url, name, digest in pinned:
            content = f"certificate {name}".encode()
            (self.fake / "certificates" / name).write_bytes(content)
            script = script.replace(f"{url} {digest}", f"{url} {hashlib.sha256(content).hexdigest()}", 1)
        self.release = self.tmp / "release"
        self.release.mkdir()
        for path in RELEASE.glob("*.py"):
            (self.release / path.name).symlink_to(path)
        (self.release / "sign-mas.sh").write_text(script)
        (self.release / "sign-mas.sh").chmod(0o755)
        self.app = self.tmp / "Hail.app"
        (self.app / "Contents" / "MacOS").mkdir(parents=True)
        for directory in (self.app, self.app / "Contents", self.app / "Contents" / "MacOS"):
            directory.chmod(0o755)
        (self.app / "Contents" / "MacOS" / "hail-desktop").write_bytes(b"hail-desktop")
        (self.app / "Contents" / "MacOS" / "hail-desktop").chmod(0o755)
        self.identities(
            identity_line(1, b"distribution", "Apple Distribution: Nobody"),
            identity_line(1, b"installer", "3rd Party Mac Developer Installer: Nobody"),
        )

    def identities(self, codesigning, basic):
        (self.fake / "identities-codesigning").write_text(codesigning)
        (self.fake / "identities-basic").write_text(basic)

    def sign(self, certificates=(b"distribution",), umask=0o022, **extra):
        profile = base64.b64encode(plistlib.dumps(store_profile(list(certificates)))).decode()
        env = self.env(
            APPLE_TEAM_ID=TEAM,
            MAS_CERT_PASSWORD="fake",
            MAS_PROVISIONING_PROFILE=profile,
            MAS_APP_CERT_P12="AAAA",
            MAS_INSTALLER_CERT_P12="AAAA",
            **extra,
        )
        command = [str(self.release / "sign-mas.sh"), str(self.app), str(self.tmp / "dist"), "0.1.0"]
        return subprocess.run(command, capture_output=True, text=True, env=env, umask=umask)

    def assert_nothing_signed(self, result, message):
        self.assertNotEqual(result.returncode, 0, result.stdout)
        self.assertIn(message, result.stdout + result.stderr)
        self.assertFalse((self.tmp / "dist").exists())
        self.assertFalse((self.runner / "hail-mas-signing").exists())
        self.assertEqual((self.fake / "search-list").read_text().split(), self.search_list)

    def test_the_app_and_the_package_are_signed_with_the_identities_of_the_team(self):
        result = self.sign()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue((self.tmp / "dist" / "Hail_0.1.0_mas.pkg").is_file())
        signer = hashlib.sha1(b"distribution").hexdigest().upper()
        self.assertEqual(self.calls("codesign"), [f"{signer} {self.app}"])
        self.assertEqual(
            (self.fake / "installer").read_text().strip(), f"3rd Party Mac Developer Installer: Nobody ({TEAM})"
        )
        self.assertFalse((self.runner / "hail-mas-signing").exists())
        self.assertEqual((self.fake / "search-list").read_text().split(), self.search_list)
        self.assertIn("--timestamp", (self.fake / "productbuild-arguments").read_text().splitlines())
        self.assertEqual(self.calls("keychain-mode"), ["600", "600"])

    def test_a_helper_is_signed_before_the_app_with_the_inherited_sandbox(self):
        helper = self.app / "Contents" / "MacOS" / "helper"
        helper.write_bytes(b"helper")
        helper.chmod(0o755)
        result = self.sign()
        self.assertEqual(result.returncode, 0, result.stderr)
        signer = hashlib.sha1(b"distribution").hexdigest().upper()
        self.assertEqual(self.calls("codesign"), [f"{signer} {helper}", f"{signer} {self.app}"])
        with open(self.fake / "signed-helper.plist", "rb") as handle:
            self.assertEqual(plistlib.load(handle), entitlements.HELPER_EXPECTED)

    def test_everyone_can_read_the_signed_bundle_whatever_the_umask_of_the_runner(self):
        result = self.sign(umask=0o077)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue((self.app / "Contents" / "_CodeSignature" / "CodeResources").is_file())
        self.assertEqual(mas.mode_problems(self.app), [])

    def test_a_certificate_that_does_not_match_its_pinned_hash_stops_before_the_keychain(self):
        (self.fake / "certificates" / "AppleWWDRCAG4.cer").write_bytes(b"another certificate")
        result = self.sign()
        self.assert_nothing_signed(result, "FAILED")
        self.assertNotIn("create-keychain", self.calls("security"))

    def test_without_one_apple_distribution_identity_of_the_team_nothing_is_signed(self):
        installer = identity_line(1, b"installer", "3rd Party Mac Developer Installer: Nobody")
        for codesigning in (
            "",
            identity_line(1, b"distribution", "Apple Distribution: Other", team="ZZZZZ99999"),
            identity_line(1, b"distribution", "Developer ID Application: Nobody"),
        ):
            with self.subTest(codesigning=codesigning):
                self.identities(codesigning, installer)
                result = self.sign()
                self.assert_nothing_signed(result, 'expected one "Apple Distribution" identity')
                self.assertEqual(self.calls("codesign"), [])

    def test_a_profile_without_the_signing_certificate_stops_the_signing(self):
        result = self.sign(certificates=[b"older distribution"])
        self.assert_nothing_signed(result, "the Apple Distribution certificate is not in the profile")
        self.assertEqual(self.calls("codesign"), [])

    def unsign(self):
        shutil.rmtree(self.tmp / "dist", ignore_errors=True)
        shutil.rmtree(self.app / "Contents" / "_CodeSignature", ignore_errors=True)
        (self.app / "Contents" / "embedded.provisionprofile").unlink(missing_ok=True)
        for name in ("history.log", "listed.log", "codesign.log", "argv.log"):
            (self.fake / name).unlink(missing_ok=True)

    def keychain_sets(self):
        keychain = str(self.runner / "hail-mas-signing" / "signing.keychain-db")
        return [line for line in self.calls("history") if line.startswith("set ") and keychain in line.split()]

    def test_on_a_hosted_runner_the_keychain_leads_the_search_list_while_signing_and_leaves_it_before_deletion(self):
        keychain = str(self.runner / "hail-mas-signing" / "signing.keychain-db")
        result = self.sign(GITHUB_ACTIONS="true", RUNNER_ENVIRONMENT="github-hosted")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.calls("listed"), ["codesign listed", "productbuild listed"])
        self.assertEqual(self.keychain_sets(), [f"set {keychain} {' '.join(self.search_list)}"])
        history = self.calls("history")
        restore = f"set {' '.join(self.search_list)}"
        self.assertEqual(history[-2:], [restore, f"delete {keychain} home=own"])
        self.assertEqual((self.fake / "search-list").read_text().split(), self.search_list)
        self.assertFalse((self.runner / "hail-mas-signing").exists())

    def test_on_a_hosted_runner_the_search_list_is_restored_whatever_the_outcome(self):
        for failure in ({}, {"FAKE_CODESIGN_FAILS": "1"}):
            with self.subTest(failure=failure):
                self.unsign()
                result = self.sign(
                    GITHUB_ACTIONS="true", RUNNER_ENVIRONMENT="github-hosted", FAKE_DELETE_FAILS="1", **failure
                )
                self.assertEqual(result.returncode != 0, bool(failure), result.stderr)
                self.assertTrue(self.keychain_sets())
                self.assertEqual((self.fake / "search-list").read_text().split(), self.search_list)
                self.assertFalse((self.runner / "hail-mas-signing").exists())

    def test_outside_a_hosted_runner_the_keychain_never_joins_the_search_list(self):
        for environment in (
            {},
            {"GITHUB_ACTIONS": "true"},
            {"RUNNER_ENVIRONMENT": "github-hosted"},
            {"GITHUB_ACTIONS": "true", "RUNNER_ENVIRONMENT": "self-hosted"},
            {"GITHUB_ACTIONS": "false", "RUNNER_ENVIRONMENT": "github-hosted"},
        ):
            with self.subTest(environment=environment):
                self.unsign()
                result = self.sign(**environment)
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(self.keychain_sets(), [])
                self.assertEqual(set(self.calls("listed")), {"codesign unlisted", "productbuild unlisted"})
                self.assertEqual((self.fake / "search-list").read_text().split(), self.search_list)
                keychain = self.runner / "hail-mas-signing" / "signing.keychain-db"
                self.assertEqual(self.calls("history"), ["create home=own", f"delete {keychain} home=own"])

    def test_the_keychain_password_never_reaches_the_arguments_of_security(self):
        result = self.sign()
        self.assertEqual(result.returncode, 0, result.stderr)
        argv = self.calls("argv")
        self.assertEqual(argv.count("-i"), 3)
        for command in ("create-keychain", "unlock-keychain", "set-key-partition-list"):
            self.assertIn(command, self.calls("security"))
            self.assertFalse([line for line in argv if line.startswith(command)], argv)
        self.assertFalse([line for line in argv if re.search(r"-[pk] [0-9a-f]{64}\b", line)], argv)

    def test_a_keychain_that_joins_the_search_list_anyway_stops_the_signing_without_touching_the_list(self):
        result = self.sign(FAKE_CREATE_LISTS="1")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("changed the keychain search list", result.stderr)
        self.assertEqual(self.calls("codesign"), [])
        self.assertFalse([line for line in self.calls("history") if line.startswith("set ")])
        self.assertNotIn("import", self.calls("security"))


class MasCleanupTest(FakeTools):
    def cleanup(self, **extra):
        keychain = self.runner / "hail-mas-signing" / "signing.keychain-db"
        keychain.parent.mkdir()
        keychain.write_text("keychain")
        (self.runner / "hail-mas-upload" / "private_keys").mkdir(parents=True)
        return subprocess.run([str(RELEASE / "mas-cleanup.sh")], capture_output=True, text=True, env=self.env(**extra))

    def test_the_files_are_removed_even_when_security_cannot_delete_the_keychain(self):
        result = self.cleanup(FAKE_DELETE_FAILS="1")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("could not delete", result.stderr)
        self.assertFalse((self.runner / "hail-mas-signing").exists())
        self.assertFalse((self.runner / "hail-mas-upload").exists())

    def test_a_keychain_left_in_the_search_list_fails_the_cleanup(self):
        keychain = self.runner / "hail-mas-signing" / "signing.keychain-db"
        (self.fake / "search-list").write_text(f"{keychain}\n")
        result = self.cleanup(FAKE_DELETE_FAILS="1")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("still in the search list", result.stderr)
        self.assertFalse((self.runner / "hail-mas-upload").exists())

    def test_the_keychain_is_deleted_with_its_own_home_outside_a_hosted_runner_and_a_second_run_is_harmless(self):
        keychain = self.runner / "hail-mas-signing" / "signing.keychain-db"
        for environment, home in (
            ({"GITHUB_ACTIONS": "true", "RUNNER_ENVIRONMENT": "self-hosted"}, "own"),
            ({"GITHUB_ACTIONS": "true", "RUNNER_ENVIRONMENT": "github-hosted"}, "user"),
        ):
            with self.subTest(environment=environment):
                (self.fake / "history.log").unlink(missing_ok=True)
                result = self.cleanup(**environment)
                self.assertEqual(result.returncode, 0, result.stderr)
                again = subprocess.run(
                    [str(RELEASE / "mas-cleanup.sh")], capture_output=True, text=True, env=self.env(**environment)
                )
                self.assertEqual(again.returncode, 0, again.stderr)
                self.assertEqual(self.calls("history"), [f"delete {keychain} home={home}"])
                self.assertFalse((self.runner / "hail-mas-signing").exists())
                self.assertEqual((self.fake / "search-list").read_text().split(), self.search_list)


if __name__ == "__main__":
    unittest.main()
