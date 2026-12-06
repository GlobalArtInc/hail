import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import checks
import workflow_rules

WORKFLOW = checks.WORKFLOW.read_text()
SCRIPTS = {path.name: path.read_text() for path in sorted(checks.SCRIPTS.glob("*.sh"))}


def problems(workflow=WORKFLOW, scripts=None):
    return workflow_rules.problems(workflow, scripts if scripts is not None else SCRIPTS)


def replaced(old, new, text=WORKFLOW):
    if old not in text:
        raise AssertionError(f"mutation anchor not found: {old!r}")
    return text.replace(old, new, 1)


class WorkflowTest(unittest.TestCase):
    def assert_caught(self, workflow=WORKFLOW, scripts=None):
        found = problems(workflow, scripts)
        self.assertTrue(found, "the mutation went unnoticed")
        self.assertFalse([problem for problem in found if "not valid YAML" in problem], found)

    def test_the_committed_workflow_and_scripts_pass(self):
        self.assertEqual(problems(), [])

    def test_a_secret_reaching_output_is_caught(self):
        for script, line in (
            ("notarize.sh", 'echo "$NOTARY_API_KEY_ID"'),
            ("notarize.sh", 'printf \'%s\' "${NOTARY_API_ISSUER_ID}" >> "$GITHUB_STEP_SUMMARY"'),
            ("updater.sh", 'echo "key: \\\n  $TAURI_SIGNING_PRIVATE_KEY"'),
            ("signing-setup.sh", 'security import x -P "$MACOS_CERTIFICATES_P12_PASSWORD" >&2'),
            ("sign-app.sh", "set -x"),
            ("verify.sh", "set -o xtrace"),
        ):
            scripts = dict(SCRIPTS)
            scripts[script] = scripts[script] + line + "\n"
            self.assert_caught(scripts=scripts)

    def test_a_secret_outside_a_step_env_is_caught(self):
        self.assert_caught(
            replaced(
                "run: scripts/release/signing-setup.sh",
                'run: echo "$MACOS_CERTIFICATES_P12_PASSWORD"',
            )
        )
        self.assert_caught(
            replaced(
                "run: scripts/release/signing-setup.sh",
                "run: scripts/release/signing-setup.sh ${{ secrets.MACOS_CERTIFICATES_P12_PASSWORD }}",
            )
        )
        self.assert_caught(
            replaced(
                "  HAIL_RELEASE_TARGET: universal-apple-darwin\n",
                "  HAIL_RELEASE_TARGET: universal-apple-darwin\n  KEY: ${{ secrets.TAURI_SIGNING_PRIVATE_KEY }}\n",
            )
        )
        self.assert_caught(
            replaced(
                "MACOS_CERTIFICATES_P12: ${{ secrets.MACOS_CERTIFICATES_P12 }}",
                "MACOS_CERTIFICATES_P12: ${{ toJSON(secrets) }}",
            )
        )
        self.assert_caught(replaced("      - name: Build the app\n", "      - name: Build the app\n        shell: bash -x {0}\n"))

    def test_a_published_release_is_caught(self):
        self.assert_caught(replaced(" --draft --verify-tag", " --verify-tag"))
        self.assert_caught(replaced(" --draft --verify-tag", " --draft=false --verify-tag"))
        self.assert_caught(replaced("--title", "--latest --title"))
        self.assert_caught(
            replaced(
                "            --title",
                '            --title "x"\n          gh release edit "$TAG" --draft=false\n          true',
            )
        )
        self.assert_caught(replaced("actions/download-artifact@v8.0.2", "softprops/action-gh-release@v2"))
        self.assert_caught(
            replaced(
                "    timeout-minutes: 150\n    permissions:\n      contents: read\n",
                "    timeout-minutes: 150\n    permissions:\n      contents: write\n",
            )
        )

    def test_a_dry_run_that_signs_or_needs_secrets_is_caught(self):
        self.assert_caught(replaced("sign-app.sh dry-run", "sign-app.sh release"))
        self.assert_caught(replaced("installers.sh dry-run", "installers.sh release"))
        self.assert_caught(
            replaced(
                "      - name: Sign ad-hoc\n",
                "      - name: Sign ad-hoc\n        env:\n          NOTARY_API_KEY_ID: ${{ secrets.NOTARY_API_KEY_ID }}\n",
            )
        )
        self.assert_caught(
            replaced(
                "        run: scripts/release/sign-app.sh dry-run",
                "        run: scripts/release/notarize.sh x\n      - run: scripts/release/sign-app.sh dry-run",
            )
        )
        self.assert_caught(replaced("    timeout-minutes: 90\n", "    timeout-minutes: 90\n    environment: release\n"))
        self.assert_caught(replaced("needs.mode.result == 'skipped' || ", ""))

    def test_secrets_before_the_build_or_a_kept_keychain_are_caught(self):
        setup = (
            "      - name: Prepare the signing keychain\n"
            "        env:\n"
            "          MACOS_CERTIFICATES_P12: ${{ secrets.MACOS_CERTIFICATES_P12 }}\n"
            "          MACOS_CERTIFICATES_P12_PASSWORD: ${{ secrets.MACOS_CERTIFICATES_P12_PASSWORD }}\n"
            "          MACOS_PROVISIONING_PROFILE: ${{ secrets.MACOS_PROVISIONING_PROFILE }}\n"
            "        run: scripts/release/signing-setup.sh\n"
        )
        build = '      - name: Build the app\n        run: scripts/release/build-app.sh "$RUNNER_TEMP/hail"\n'
        self.assert_caught(replaced(build + setup, setup + build))
        self.assert_caught(replaced("        if: always()\n        run: scripts/release/signing-cleanup.sh", "        run: scripts/release/signing-cleanup.sh"))
        self.assert_caught(replaced("  push:\n    tags: [\"v*\"]", "  push:\n    tags: [\"v*\"]\n    branches: [main]"))

    def test_a_loose_action_pin_or_kept_credentials_are_caught(self):
        self.assert_caught(replaced("actions/checkout@v7.0.1", "actions/checkout@main"))
        self.assert_caught(replaced("actions/checkout@v7.0.1", "actions/checkout@v7"))
        self.assert_caught(replaced("        with:\n          persist-credentials: false\n", ""))
        self.assert_caught(replaced("persist-credentials: false", "persist-credentials: true"))

    def test_release_steps_out_of_order_are_caught(self):
        sign = '      - name: Sign the app\n        run: scripts/release/sign-app.sh release "$RUNNER_TEMP/hail/Hail.app"\n'
        notarise = (
            "      - name: Notarise the app\n"
            "        env:\n"
            "          NOTARY_API_KEY_P8: ${{ secrets.NOTARY_API_KEY_P8 }}\n"
            "          NOTARY_API_KEY_ID: ${{ secrets.NOTARY_API_KEY_ID }}\n"
            "          NOTARY_API_ISSUER_ID: ${{ secrets.NOTARY_API_ISSUER_ID }}\n"
            '        run: scripts/release/notarize.sh "$RUNNER_TEMP/hail/Hail.app"\n'
        )
        self.assert_caught(replaced(sign + notarise, notarise + sign))

    def test_a_narrowed_dry_run_trigger_is_caught(self):
        for path in ("crates/**", "third_party/**", "apps/desktop/package.json", "Cargo.lock"):
            self.assert_caught(replaced(f"      - {path}\n", ""))
        self.assert_caught(replaced('      - crates/**\n      - "!crates/hail-server/**"\n', '      - "!crates/hail-server/**"\n      - crates/**\n'))

    def test_a_step_dumping_the_environment_is_caught(self):
        self.assert_caught(replaced("        run: scripts/release/signing-setup.sh", "        run: printenv"))
        self.assert_caught(replaced("        run: scripts/release/signing-setup.sh", "        run: |\n          env\n          scripts/release/signing-setup.sh"))


if __name__ == "__main__":
    unittest.main()
