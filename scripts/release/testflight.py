from __future__ import annotations

import json
import re
import subprocess
from typing import Callable

from entitlements import ROOT, ReleaseError

WORKFLOW = "testflight.yml"
DECIDE_JOB = "decide"
UPLOAD_TITLE = re.compile(r"TestFlight upload ([0-9a-f]{40})")
SHA = re.compile(r"[0-9a-f]{40}")
APP_PREFIXES = ("apps/desktop/", "crates/", "third_party/", "scripts/release/")
APP_FILES = (
    ".github/workflows/testflight.yml",
    "Cargo.lock",
    "Cargo.toml",
    "package.json",
    "pnpm-lock.yaml",
    "pnpm-workspace.yaml",
    "rust-toolchain.toml",
)
NOT_IN_APP = ("crates/hail-server/",)
RUNS_LOOKED_AT = "50"

Runner = Callable[[list[str]], subprocess.CompletedProcess]


def touches_app(paths: list[str]) -> bool:
    return any(
        (path in APP_FILES or path.startswith(APP_PREFIXES)) and not path.startswith(NOT_IN_APP)
        for path in paths
    )


def last_upload(runs: list[dict], current_run: int, decided: Callable[[int], bool]) -> str | None:
    for run in runs:
        match = UPLOAD_TITLE.fullmatch(str(run.get("displayTitle", "")))
        number = run.get("databaseId")
        if match and isinstance(number, int) and number != current_run and decided(number):
            return match.group(1)
    return None


def _run(command: list[str]) -> subprocess.CompletedProcess:
    return subprocess.run(command, cwd=ROOT, capture_output=True, text=True)


def _checked(runner: Runner, command: list[str]) -> str:
    result = runner(command)
    if result.returncode != 0:
        raise ReleaseError(f"{' '.join(command[:3])} failed: {result.stderr.strip()[:500]}")
    return result.stdout


def _is_ancestor(runner: Runner, older: str, newer: str) -> bool:
    result = runner(["git", "merge-base", "--is-ancestor", older, newer])
    if result.returncode not in (0, 1):
        raise ReleaseError(f"git merge-base failed: {result.stderr.strip()[:500]}")
    return result.returncode == 0


def plan(sha: str, event: str, repo: str, current_run: int, runner: Runner = _run) -> tuple[bool, str]:
    if not SHA.fullmatch(sha):
        raise ReleaseError("the commit must be a full lower-case SHA-1")
    if not _is_ancestor(runner, sha, "origin/main"):
        raise ReleaseError(f"{sha} is not on main")
    if event == "workflow_dispatch":
        return True, "manual run"
    if event != "workflow_run":
        raise ReleaseError(f"unexpected event {event}")
    runs = json.loads(
        _checked(
            runner,
            [
                "gh", "run", "list", "--repo", repo, "--workflow", WORKFLOW, "--branch", "main",
                "--status", "success", "--limit", RUNS_LOOKED_AT, "--json", "databaseId,displayTitle",
            ],
        )
    )

    def decided(number: int) -> bool:
        jobs = json.loads(
            _checked(runner, ["gh", "run", "view", str(number), "--repo", repo, "--json", "jobs"])
        ).get("jobs", [])
        return any(job.get("name") == DECIDE_JOB and job.get("conclusion") == "success" for job in jobs)

    base = last_upload(runs, current_run, decided)
    if base is None:
        return True, "no earlier upload from main was found"
    if not _is_ancestor(runner, base, sha):
        if _is_ancestor(runner, sha, base):
            return False, f"the last upload {base} already holds {sha}"
        return True, f"the last upload {base} is not an ancestor of {sha}"
    changed = _checked(runner, ["git", "diff", "--name-only", base, sha]).splitlines()
    if touches_app(changed):
        return True, f"the app changed since the last upload {base}"
    return False, f"nothing that goes into the app changed since the last upload {base}"
