import json
import subprocess
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import checks
import testflight
import testflight_rules
from entitlements import ReleaseError

WORKFLOW = checks.TESTFLIGHT_WORKFLOW.read_text()
SCRIPTS = {path.name: path.read_text() for path in sorted(checks.SCRIPTS.glob("*.sh"))}
SHA = "a" * 40
BASE = "b" * 40
ON_MAIN_AFTER_BASE = {(SHA, "origin/main"), (BASE, SHA)}


def problems(workflow=WORKFLOW, scripts=None, ci_name="ci"):
    return testflight_rules.problems(workflow, scripts if scripts is not None else SCRIPTS, ci_name)


def replaced(old, new, text=WORKFLOW):
    if old not in text:
        raise AssertionError(f"mutation anchor not found: {old!r}")
    return text.replace(old, new, 1)


class TestflightWorkflowTest(unittest.TestCase):
    def assert_caught(self, workflow=WORKFLOW, scripts=None, ci_name="ci"):
        found = problems(workflow, scripts, ci_name)
        self.assertTrue(found, "the mutation went unnoticed")
        self.assertFalse([problem for problem in found if "not valid YAML" in problem], found)

    def test_the_committed_workflow_passes(self):
        self.assertEqual(problems(), [])
        self.assertEqual(checks.ci_name(), "ci")

    def test_the_environment_and_the_trigger_filters_are_required(self):
        self.assert_caught(replaced("    environment: testflight\n", ""))
        self.assert_caught(replaced("    environment: testflight\n", "    environment: release\n"))
        self.assert_caught(replaced("      && github.event.workflow_run.event == 'push'\n", ""))
        self.assert_caught(replaced("    branches: [main]\n", "    branches: [main, develop]\n"))
        self.assert_caught(replaced("  workflow_dispatch:\n", "  pull_request:\n  workflow_dispatch:\n"))
        self.assert_caught(replaced("  cancel-in-progress: false", "  cancel-in-progress: true"))
        self.assert_caught(ci_name="checks")

    def test_secrets_stay_in_the_steps_that_need_them(self):
        self.assert_caught(
            replaced("  CARGO_INCREMENTAL: \"0\"\n", "  CARGO_INCREMENTAL: \"0\"\n  ASC_KEY_ID: ${{ secrets.ASC_KEY_ID }}\n")
        )
        self.assert_caught(
            replaced(
                "          GH_TOKEN: ${{ github.token }}\n",
                "          GH_TOKEN: ${{ github.token }}\n          ASC_KEY_ID: ${{ secrets.ASC_KEY_ID }}\n",
            )
        )
        self.assert_caught(
            replaced(
                "          RUN_NUMBER: ${{ github.run_number }}\n",
                "          RUN_NUMBER: ${{ github.run_number }}\n          MAS_CERT_PASSWORD: ${{ secrets.MAS_CERT_PASSWORD }}\n",
            )
        )
        self.assert_caught(replaced('if [ "$UPLOAD" = true ]; then', 'echo "$ASC_KEY_ID"\n          if [ "$UPLOAD" = true ]; then'))
        scripts = dict(SCRIPTS)
        scripts["upload-testflight.sh"] += 'echo "$ASC_ISSUER_ID"\n'
        self.assert_caught(scripts=scripts)

    def test_the_cleanup_always_runs_after_the_secrets(self):
        self.assert_caught(
            replaced("      - name: Remove the signing material\n        if: always()\n", "      - name: Remove the signing material\n")
        )
        self.assert_caught(replaced("        run: scripts/release/mas-cleanup.sh\n", "        run: \"true\"\n"))

    def test_the_build_number_grows_with_the_run(self):
        self.assert_caught(replaced("RUN_NUMBER: ${{ github.run_number }}", "RUN_NUMBER: \"1\""))
        self.assert_caught(replaced('build-mas.sh "$RUNNER_TEMP/hail" "$HAIL_BUILD"', 'build-mas.sh "$RUNNER_TEMP/hail" 1'))
        self.assert_caught(replaced('"${OFFSET_INPUT:-$OFFSET_VARIABLE}"', "0"))
        self.assert_caught(replaced('"${OFFSET_INPUT:-$OFFSET_VARIABLE}"', '"$OFFSET_INPUT"'))
        self.assert_caught(replaced("OFFSET_VARIABLE: ${{ vars.BUILD_NUMBER_OFFSET }}", "OFFSET_VARIABLE: \"\""))
        self.assert_caught(replaced("OFFSET_INPUT: ${{ inputs.build_number_offset }}", "OFFSET_INPUT: \"\""))

    def test_every_run_from_ci_uploads_and_a_dry_run_never_does(self):
        self.assert_caught(
            replaced(
                "          UPLOAD: ${{ github.event_name == 'workflow_run' || inputs.upload }}\n        run: |\n          pkg=",
                "          UPLOAD: ${{ inputs.upload }}\n        run: |\n          pkg=",
            )
        )
        self.assert_caught(
            replaced(
                'upload-testflight.sh --dry-run "$pkg"',
                'upload-testflight.sh "$pkg"',
            )
        )
        self.assert_caught(replaced('if [ "$UPLOAD" = true ]; then', 'if [ "$UPLOAD" != true ]; then'))
        self.assert_caught(replaced('          pkg="$RUNNER_TEMP', '          UPLOAD=true\n          pkg="$RUNNER_TEMP'))
        self.assert_caught(
            replaced(
                '          fi\n      - name: Remove',
                '          fi\n          scripts/release/upload-testflight.sh "$pkg" "$HAIL_VERSION" "$HAIL_BUILD" "$RUNNER_TEMP/logs"\n'
                "      - name: Remove",
            )
        )
        scripts = dict(SCRIPTS)
        scripts["upload-testflight.sh"] = scripts["upload-testflight.sh"].replace(
            "  dry-run)\n", "  dry-run)\n    altool upload --upload-package \"$pkg\" -t macos\n", 1
        )
        self.assert_caught(scripts=scripts)

    def test_the_commit_is_checked_and_actions_are_reviewed(self):
        self.assert_caught(replaced('git merge-base --is-ancestor "$SHA" origin/main', "true"))
        pinned = "actions/upload-artifact@cf430e030ddbb5b0abf93d22962f4752f3646cd9"
        self.assert_caught(replaced(pinned, "actions/upload-artifact@main"))
        self.assert_caught(replaced(pinned, "actions/upload-artifact@v7.0.2"))
        self.assert_caught(replaced("pnpm/action-setup@73e46992e05b19abd31f2f3c20e0e7370d762115", "pnpm/action-setup@v6.1.1"))
        self.assert_caught(replaced("retention-days: 7", "retention-days: 90"))

    def test_the_build_cache_is_pinned_saved_only_on_main_and_keyed_without_secrets(self):
        cache = "Swatinem/rust-cache@d1527c8f67ef9af357290475d4af4b0fab8f12e0"
        save_if = "          save-if: ${{ github.ref == 'refs/heads/main' }}\n"
        self.assert_caught(replaced(cache, "Swatinem/rust-cache@v2.9.3"))
        self.assert_caught(replaced(save_if, "          save-if: true\n"))
        self.assert_caught(replaced(save_if, ""))
        self.assert_caught(replaced(save_if, save_if + "          key: ${{ secrets.MAS_CERT_PASSWORD }}\n"))
        self.assert_caught(replaced("          shared-key: testflight-mas\n", ""))


def completed(stdout="", code=0):
    return subprocess.CompletedProcess([], code, stdout=stdout, stderr="")


class PlanTest(unittest.TestCase):
    def runner(self, runs, jobs, changed, ancestors=ON_MAIN_AFTER_BASE):
        def run(command):
            if command[:3] == ["git", "merge-base", "--is-ancestor"]:
                return completed(code=0 if tuple(command[3:]) in ancestors else 1)
            if command[:3] == ["gh", "run", "list"]:
                return completed(json.dumps(runs))
            if command[:3] == ["gh", "run", "view"]:
                return completed(json.dumps({"jobs": jobs.get(command[3], [])}))
            if command[:2] == ["git", "diff"]:
                return completed("\n".join(changed))
            raise AssertionError(command)

        return run

    def plan(self, runs, jobs, changed, event="workflow_run", ancestors=ON_MAIN_AFTER_BASE):
        return testflight.plan(SHA, event, "GlobalArtInc/hail", 99, self.runner(runs, jobs, changed, ancestors))

    def test_app_paths(self):
        self.assertTrue(testflight.touches_app(["apps/desktop/src/main.tsx"]))
        self.assertTrue(testflight.touches_app(["crates/hail-core/src/lib.rs", "docs/x.md"]))
        self.assertTrue(testflight.touches_app(["Cargo.lock"]))
        for path in (
            "scripts/release/sign-mas.sh",
            ".github/workflows/testflight.yml",
            "rust-toolchain.toml",
            "pnpm-workspace.yaml",
        ):
            self.assertTrue(testflight.touches_app([path]), path)
        self.assertFalse(testflight.touches_app(["docs/RELEASE.md", "crates/hail-server/src/main.rs", "console/x.ts"]))

    def test_only_a_run_that_decided_and_uploaded_is_the_baseline(self):
        runs = [
            {"databaseId": 99, "displayTitle": f"TestFlight upload {SHA}"},
            {"databaseId": 5, "displayTitle": f"TestFlight check {BASE}"},
            {"databaseId": 4, "displayTitle": f"TestFlight upload {'c' * 40}"},
            {"databaseId": 3, "displayTitle": f"TestFlight upload {BASE}"},
        ]
        jobs = {
            "99": [{"name": "decide", "conclusion": "success"}],
            "4": [{"name": "decide", "conclusion": "skipped"}],
            "3": [{"name": "decide", "conclusion": "success"}],
        }
        self.assertEqual(self.plan(runs, jobs, ["docs/x.md"]), (False, f"nothing that goes into the app changed since the last upload {BASE}"))
        self.assertTrue(self.plan(runs, jobs, ["apps/desktop/src-tauri/Cargo.toml"])[0])

    def test_without_a_baseline_or_off_main_it_builds_or_stops(self):
        self.assertTrue(self.plan([], {}, [])[0])
        runs = [{"databaseId": 3, "displayTitle": f"TestFlight upload {BASE}"}]
        jobs = {"3": [{"name": "decide", "conclusion": "success"}]}
        self.assertTrue(self.plan(runs, jobs, [], ancestors={(SHA, "origin/main")})[0])
        self.assertEqual(self.plan(runs, jobs, [], event="workflow_dispatch"), (True, "manual run"))
        with self.assertRaisesRegex(ReleaseError, "not on main"):
            self.plan([], {}, [], ancestors=set())
        with self.assertRaises(ReleaseError):
            testflight.plan("HEAD", "workflow_run", "GlobalArtInc/hail", 99, self.runner([], {}, []))

    def test_a_commit_behind_the_last_upload_is_not_built(self):
        runs = [{"databaseId": 3, "displayTitle": f"TestFlight upload {BASE}"}]
        jobs = {"3": [{"name": "decide", "conclusion": "success"}]}
        self.assertEqual(
            self.plan(runs, jobs, ["apps/desktop/src/main.tsx"], ancestors={(SHA, "origin/main"), (SHA, BASE)}),
            (False, f"the last upload {BASE} already holds {SHA}"),
        )


if __name__ == "__main__":
    unittest.main()
