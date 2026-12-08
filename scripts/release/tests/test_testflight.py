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


def problems(workflow=WORKFLOW, scripts=None):
    return testflight_rules.problems(workflow, scripts if scripts is not None else SCRIPTS)


def replaced(old, new, text=WORKFLOW):
    if old not in text:
        raise AssertionError(f"mutation anchor not found: {old!r}")
    return text.replace(old, new, 1)


class TestflightWorkflowTest(unittest.TestCase):
    def assert_caught(self, workflow=WORKFLOW, scripts=None):
        found = problems(workflow, scripts)
        self.assertTrue(found, "the mutation went unnoticed")
        self.assertFalse([problem for problem in found if "not valid YAML" in problem], found)

    def test_the_committed_workflow_passes(self):
        self.assertEqual(problems(), [])

    def test_the_environment_and_the_trigger_filters_are_required(self):
        self.assert_caught(replaced("    environment: testflight\n", ""))
        self.assert_caught(replaced("    environment: testflight\n", "    environment: release\n"))
        self.assert_caught(replaced("  cancel-in-progress: false", "  cancel-in-progress: true"))

    def test_only_a_push_to_main_and_a_manual_run_start_it(self):
        push = "  push:\n    branches: [main]\n"
        self.assert_caught(replaced(push, "  workflow_run:\n    workflows: [ci]\n    types: [completed]\n    branches: [main]\n"))
        self.assert_caught(replaced(push, push + "  workflow_run:\n    workflows: [ci]\n    types: [completed]\n"))
        self.assert_caught(replaced(push, "  push:\n    branches: [main, develop]\n"))
        self.assert_caught(replaced(push, "  push:\n    branches: ['**']\n"))
        self.assert_caught(replaced(push, "  push:\n"))
        self.assert_caught(replaced(push, "  push:\n    tags: ['v*']\n"))
        self.assert_caught(replaced(push, push + "    paths: [apps/desktop/**]\n"))
        self.assert_caught(replaced("  workflow_dispatch:\n", "  pull_request:\n  workflow_dispatch:\n"))
        self.assert_caught(replaced("  workflow_dispatch:\n", "  schedule:\n    - cron: '0 3 * * *'\n  workflow_dispatch:\n"))
        self.assert_caught(replaced(push, ""))

    def test_decide_runs_only_for_this_repository_on_main_for_a_push_or_a_manual_run(self):
        self.assert_caught(replaced("      && github.ref == 'refs/heads/main'\n", ""))
        self.assert_caught(replaced("github.repository == 'GlobalArtInc/hail'", "github.repository != ''"))
        self.assert_caught(replaced("(github.event_name == 'push' || github.event_name == 'workflow_dispatch')", "true"))

    def test_the_commit_comes_from_the_push(self):
        self.assert_caught(replaced("SHA: ${{ github.sha }}", "SHA: ${{ github.event.workflow_run.head_sha || github.sha }}"))
        self.assert_caught(replaced("SHA: ${{ github.sha }}", "SHA: ${{ github.event.before }}"))
        self.assert_caught(replaced("SHA: ${{ github.sha }}", "SHA: main"))

    def test_the_upload_job_keeps_the_name_that_decide_looks_for(self):
        self.assert_caught(replaced("    name: build, sign and upload\n", "    name: build\n"))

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

    def test_every_push_uploads_and_a_dry_run_never_does(self):
        self.assert_caught(
            replaced(
                "          UPLOAD: ${{ github.event_name == 'push' || inputs.upload }}\n        run: |\n          pkg=",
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

    def test_no_trigger_can_bring_code_from_outside_main_to_the_self_hosted_runner(self):
        dispatch = "  workflow_dispatch:\n"
        for trigger in ("pull_request_target", "issue_comment", "merge_group", "pull_request_review"):
            with self.subTest(trigger=trigger):
                found = problems(replaced(dispatch, f"  {trigger}:\n{dispatch}"))
                self.assertTrue([problem for problem in found if f"{trigger} would run code" in problem], found)
        found = problems(WORKFLOW.replace("on:\n  push:", "on:\n  pull_request:\n  push:", 1))
        self.assertTrue([problem for problem in found if "pull_request would run code" in problem], found)

    def test_the_upload_job_runs_on_the_mini_unless_a_manual_run_asks_for_hosted(self):
        runs_on = "    runs-on: ${{ fromJSON("
        line = next(line for line in WORKFLOW.splitlines() if line.startswith(runs_on))
        self.assert_caught(replaced(line, "    runs-on: macos-latest"))
        self.assert_caught(replaced(line, "    runs-on: [self-hosted, macOS, ARM64, hail-mini]"))
        self.assert_caught(replaced(line, line.replace("github.event_name == 'workflow_dispatch' && ", "")))
        self.assert_caught(replaced(line, line.replace('"hail-mini"', '"macOS-any"')))
        self.assert_caught(replaced("    runs-on: ubuntu-latest\n", "    runs-on: [self-hosted, macOS, ARM64, hail-mini]\n"))
        self.assert_caught(replaced("        type: boolean\n        default: false\n", "        type: boolean\n        default: true\n"))

    def test_the_upload_job_starts_with_a_guard_for_main(self):
        guard = 'if { [ "$EVENT" != push ] && [ "$EVENT" != workflow_dispatch ]; } || [ "$REF" != refs/heads/main ]; then'
        self.assert_caught(replaced(guard, "if false; then"))
        self.assert_caught(replaced(guard, guard.replace(' || [ "$REF" != refs/heads/main ]', "")))
        self.assert_caught(replaced("            exit 1\n          fi\n", "            exit 0\n          fi\n"))
        self.assert_caught(replaced("          REF: ${{ github.ref }}\n", "          REF: refs/heads/main\n"))
        name = "      - name: Refuse anything but a push to main or a manual run on main\n"
        self.assert_caught(replaced(name, name + "        continue-on-error: true\n"))
        self.assert_caught(replaced(name, name + "        if: github.event_name == 'never'\n"))

    def test_the_rust_cache_runs_only_on_hosted_runners(self):
        hosted = "        if: runner.environment == 'github-hosted'\n"
        self.assert_caught(replaced(hosted, ""))
        self.assert_caught(replaced(hosted, "        if: always()\n"))

    def test_the_search_list_is_never_changed_outside_the_hosted_branch(self):
        for script, old, new in (
            ("mas-cleanup.sh", "rm -rf", 'security list-keychains -d user -s "$keychain"\nrm -rf'),
            ("sign-mas.sh", "unset password\n", 'unset password\nsecurity default-keychain -s "$keychain"\n'),
            ("sign-mas.sh", "unset password\n", "unset password\nsecurity login-keychain -d user -s x\n"),
            ("sign-mas.sh", "  listed=1\n", "  true\n"),
            ("sign-mas.sh", 'hosted=""\n', "hosted=1\n"),
            ("sign-mas.sh", '"$password" "$keychain" | HOME="$home" security -i', '"$password" "$keychain" | security -i'),
            ("mas-cleanup.sh", '    HOME="$home" security delete-keychain', "    security delete-keychain"),
            ("sign-mas.sh", "unset password\n", 'security unlock-keychain -p "$password" "$keychain"\nunset password\n'),
            ("sign-mas.sh", "printf 'unlock-keychain", "true 'unlock-keychain"),
        ):
            with self.subTest(script=script, new=new):
                scripts = dict(SCRIPTS)
                if old not in scripts[script]:
                    raise AssertionError(f"mutation anchor not found in {script}: {old!r}")
                scripts[script] = scripts[script].replace(old, new, 1)
                self.assert_caught(scripts=scripts)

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


UPLOADED = {"name": "build, sign and upload", "conclusion": "success"}
HOLDS_BASE = {"3": [UPLOADED]}
BASE_RUNS = [{"databaseId": 3, "displayTitle": f"TestFlight upload {BASE}"}]


class PlanTest(unittest.TestCase):
    def runner(self, runs, jobs, ancestors):
        def run(command):
            if command[:3] == ["git", "merge-base", "--is-ancestor"]:
                return completed(code=0 if tuple(command[3:]) in ancestors else 1)
            if command[:3] == ["gh", "run", "list"]:
                return completed(json.dumps(runs))
            if command[:3] == ["gh", "run", "view"]:
                return completed(json.dumps({"jobs": jobs.get(command[3], [])}))
            raise AssertionError(command)

        return run

    def plan(self, runs=(), jobs=None, event="push", ancestors=ON_MAIN_AFTER_BASE, sha=SHA):
        runner = self.runner(list(runs), jobs or {}, ancestors)
        return testflight.plan(sha, event, "GlobalArtInc/hail", 99, runner)

    def test_the_first_upload_builds(self):
        self.assertEqual(self.plan(), (True, "no earlier upload from main was found"))

    def test_a_new_commit_builds_whatever_it_changed(self):
        self.assertEqual(self.plan(BASE_RUNS, HOLDS_BASE), (True, f"{SHA} is not in the last upload {BASE}"))
        unrelated = {(SHA, "origin/main")}
        self.assertTrue(self.plan(BASE_RUNS, HOLDS_BASE, ancestors=unrelated)[0])

    def test_a_commit_the_last_upload_holds_is_skipped(self):
        held = {(SHA, "origin/main"), (SHA, BASE)}
        self.assertEqual(self.plan(BASE_RUNS, HOLDS_BASE, ancestors=held), (False, f"the last upload {BASE} already holds {SHA}"))
        same = [{"databaseId": 3, "displayTitle": f"TestFlight upload {SHA}"}]
        self.assertFalse(self.plan(same, HOLDS_BASE, ancestors={(SHA, "origin/main"), (SHA, SHA)})[0])

    def test_a_manual_run_always_builds(self):
        held = {(SHA, "origin/main"), (SHA, BASE)}
        self.assertEqual(self.plan(BASE_RUNS, HOLDS_BASE, event="workflow_dispatch", ancestors=held), (True, "manual run"))
        self.assertEqual(self.plan(event="workflow_dispatch"), (True, "manual run"))

    def test_other_events_are_refused(self):
        for event in ("workflow_run", "pull_request", "schedule", "pull_request_target", ""):
            with self.assertRaisesRegex(ReleaseError, "unexpected event"):
                self.plan(event=event)

    def test_a_commit_off_main_is_refused_for_every_event(self):
        for event in ("push", "workflow_dispatch"):
            with self.assertRaisesRegex(ReleaseError, "not on main"):
                self.plan(event=event, ancestors=set())

    def test_the_commit_must_be_a_full_sha(self):
        for sha in ("HEAD", "main", SHA[:7], SHA.upper(), ""):
            with self.assertRaises(ReleaseError):
                self.plan(sha=sha)

    def test_only_a_run_that_really_uploaded_is_the_last_upload(self):
        runs = [
            {"databaseId": 99, "displayTitle": f"TestFlight upload {SHA}"},
            {"databaseId": 6, "displayTitle": f"TestFlight upload {'d' * 40}"},
            {"databaseId": 5, "displayTitle": f"TestFlight check {'e' * 40}"},
            {"databaseId": 4, "displayTitle": f"TestFlight upload {'c' * 40}"},
            {"databaseId": 3, "displayTitle": f"TestFlight upload {BASE}"},
        ]
        jobs = {
            "99": [UPLOADED],
            "6": [{"name": "decide", "conclusion": "success"}, {"name": "build, sign and upload", "conclusion": "skipped"}],
            "5": [UPLOADED],
            "4": [{"name": "build, sign and upload", "conclusion": "failure"}],
            "3": [UPLOADED],
        }
        held = {(SHA, "origin/main"), (SHA, BASE)}
        self.assertEqual(self.plan(runs, jobs, ancestors=held), (False, f"the last upload {BASE} already holds {SHA}"))


if __name__ == "__main__":
    unittest.main()
