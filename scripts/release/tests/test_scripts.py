import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import checks
import workflow_rules

WORKFLOW = checks.WORKFLOW.read_text()
SCRIPTS = {path.name: path.read_text() for path in sorted(checks.SCRIPTS.glob("*.sh"))}


def problems_with(script, old, new):
    body = SCRIPTS[script]
    if old not in body:
        raise AssertionError(f"mutation anchor not found in {script}: {old!r}")
    scripts = dict(SCRIPTS)
    scripts[script] = body.replace(old, new, 1)
    return workflow_rules.problems(WORKFLOW, scripts)


def problems_appending(script, line):
    return problems_with(script, SCRIPTS[script], SCRIPTS[script] + line + "\n")


class ScriptRulesTest(unittest.TestCase):
    def test_reading_the_whole_environment_is_caught(self):
        for script, line in (
            ("updater.sh", "printenv TAURI_SIGNING_PRIVATE_KEY_PASSWORD"),
            ("notarize.sh", "env"),
            ("notarize.sh", "env | sort"),
            ("signing-setup.sh", "declare -p"),
            ("signing-setup.sh", "export -p"),
            ("signing-setup.sh", "export"),
            ("updater.sh", "set"),
            ("updater.sh", "true; set | sort"),
            ("updater.sh", "compgen -e"),
            ("updater.sh", "ps eww $$"),
            ("notarize.sh", "python3 -c 'import os;print(os.environ[\"NOTARY_API_KEY_P8\"])'"),
            ("notarize.sh", "python3 -c 'import os;print(os.getenv(\"NOTARY_API_KEY_P8\"))'"),
            ("notarize.sh", "node -e 'console.log(process.env.NOTARY_API_KEY_P8)'"),
            ("notarize.sh", "perl -e 'print $ENV{NOTARY_API_KEY_P8}'"),
        ):
            with self.subTest(line=line):
                self.assertTrue(
                    [problem for problem in problems_appending(script, line) if "whole environment" in problem]
                )

    def test_reading_a_decoded_secret_file_is_caught(self):
        for script, line in (
            ("notarize.sh", 'cat "$work/key.p8"'),
            ("notarize.sh", 'cat "$work"/key.p8 >&2'),
            ("notarize.sh", 'base64 < "${work}/key.p8"'),
            ("notarize.sh", 'cp "$work/key.p8" "$PWD/dist"'),
            ("signing-setup.sh", 'xxd "$dir/certificates.p12"'),
            ("signing-setup.sh", 'openssl pkcs12 -in "$dir/certificates.p12" -nodes -passin env:X'),
            ("signing-setup.sh", 'tee copy < "$dir/certificates.p12"'),
        ):
            with self.subTest(line=line):
                self.assertTrue(
                    [problem for problem in problems_appending(script, line) if "decoded secret" in problem]
                )

    def test_a_secret_decoded_outside_the_temporary_directory_is_caught(self):
        found = problems_with("notarize.sh", 'decode-secret NOTARY_API_KEY_P8 "$work/key.p8"', "decode-secret NOTARY_API_KEY_P8 /dev/stdout")
        self.assertTrue([problem for problem in found if "only into a file under" in problem], found)

    def test_dropping_a_release_check_is_caught(self):
        for script, old, new in (
            ("verify.sh", '    spctl --assess --type execute --verbose=4 "$app"\n', ""),
            ("verify.sh", '    xcrun stapler validate "$dmg"\n', ""),
            ("verify.sh", '    pkgutil --check-signature "$pkg"\n', '    pkgutil --check-signature "$pkg" || true\n'),
            ("verify.sh", '    xcrun stapler validate "$pkg"\n    ;;\n  *)', "    ;;\n  *)\n    xcrun stapler validate \"$pkg\""),
            ("updater.sh", 'minisign -V -q -p "$work/updater.pub" -x "$work/updater.minisig" -m "$archive"\n', ""),
            ("signing-cleanup.sh", '  security delete-keychain "$keychain"\n', "  true\n"),
            ("sign-app.sh", "--options runtime --timestamp", "--timestamp"),
            ("sign-app.sh", '  || ! cmp -s "$HAIL_PROFILE" "$app/Contents/embedded.provisionprofile"; then', "  ; then"),
            ("notarize.sh", 'xcrun stapler staple "$file"\n', ""),
            ("sign-mas.sh", 'cp "$profile" "$app/Contents/embedded.provisionprofile"\n', ""),
            ("build-mas.sh", "bundleVersion\":\"%s\"}}}\\n' \"$build\"", "bundleVersion\":\"1\"}}}\\n'"),
            ("build-mas.sh", " --features mas", ""),
            ("build-mas.sh", "plutil -insert ITSAppUsesNonExemptEncryption -bool NO", "true"),
            ("build-mas.sh", "-bool NO", "-bool YES"),
            ("build-mas.sh", ')" != false ]; then', ')" != true ]; then'),
            ("sign-mas.sh", "trap cleanup EXIT\n", ""),
            ("sign-mas.sh", 'pkgutil --check-signature "$dir/Hail.pkg"\n', ""),
            ("verify-mas.sh", 'lipo -archs "$main" > "$work/archs.txt"\n', ""),
            ("mas-cleanup.sh", '  security delete-keychain "$keychain" || echo', "  true || echo"),
            ("sign-mas.sh", "| shasum -a 256 -c -", "| cat"),
            ("sign-mas.sh", 'python3 "$here/release_tool.py" profile-certificate', "true"),
            ("upload-testflight.sh", "trap 'rm -rf \"$dir\"' EXIT\n", ""),
            ("upload-testflight.sh", 'mkdir -m 700 "$dir"', 'mkdir "$dir"'),
            ("upload-testflight.sh", "umask 077\n", ""),
            ("sign-mas.sh", 'mkdir -m 700 "$dir"', 'mkdir "$dir"'),
            ("sign-mas.sh", "-T /usr/bin/codesign", "-A"),
            ("sign-mas.sh", "-T /usr/bin/productbuild", "-A"),
            ("sign-mas.sh", '  echo "::add-mask::$password"\n', ""),
            ("sign-mas.sh", "unset password\n", ""),
            ("sign-mas.sh", '    security delete-keychain "$keychain" || echo', "    true || echo"),
            ("sign-mas.sh", "/Applications --timestamp --keychain", "/Applications --keychain"),
            ("sign-mas.sh", ' = true ] && [ "${RUNNER_ENVIRONMENT', ' = true ] || [ "${RUNNER_ENVIRONMENT'),
            ("sign-mas.sh", '  security list-keychains -d user -s "$keychain" ', '  true '),
            ("sign-mas.sh", '    security list-keychains -d user -s ${previous[@]+"${previous[@]}"} || restored=""\n', ""),
        ):
            with self.subTest(script=script, old=old):
                self.assertTrue(
                    [problem for problem in problems_with(script, old, new) if "must keep" in problem]
                )

    def test_dropping_an_ios_release_check_is_caught(self):
        for script, old, new in (
            ("build-ios.sh", "  CODE_SIGNING_ALLOWED=NO ", "  "),
            ("sign-ios.sh", "trap cleanup EXIT\n", ""),
            ("sign-ios.sh", '    HOME="$home" "$@"', '    "$@"'),
            ("sign-ios.sh", ' || [ "$(user_keychains)" != "$before" ]; then', "; then"),
            ("sign-ios.sh", ' = true ] && [ "${RUNNER_ENVIRONMENT', ' = true ] || [ "${RUNNER_ENVIRONMENT'),
            ("sign-ios.sh", '    security list-keychains -d user -s ${previous[@]+"${previous[@]}"} || restored=""\n', ""),
            ("sign-ios.sh", "unset MAS_APP_CERT_P12 MAS_CERT_PASSWORD IOS_PROVISIONING_PROFILE\n", ""),
            ("sign-ios.sh", 'isolated security cms -D -k "$keychain" ', 'security cms -D '),
            ("verify-ios.sh", 'nm -u -arch arm64 "$main" > "$work/undefined.txt"\n', ""),
            ("upload-testflight-ios.sh", "umask 077\n", ""),
            ("ios-cleanup.sh", '  rm -rf "$dir"\n', ""),
        ):
            with self.subTest(script=script, old=old):
                self.assertTrue(
                    [problem for problem in problems_with(script, old, new) if "must keep" in problem]
                )


if __name__ == "__main__":
    unittest.main()
