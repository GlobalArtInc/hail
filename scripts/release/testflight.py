from __future__ import annotations

import json
import re
import subprocess
from typing import Callable

from entitlements import ROOT, ReleaseError

WORKFLOW = "testflight.yml"
UPLOAD_JOB = "build, sign and upload"
UPLOAD_TITLE = re.compile(r"TestFlight upload ([0-9a-f]{40})")
SHA = re.compile(r"[0-9a-f]{40}")
RUNS_LOOKED_AT = "50"

Runner = Callable[[list[str]], subprocess.CompletedProcess]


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
    if event != "push":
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
        return any(job.get("name") == UPLOAD_JOB and job.get("conclusion") == "success" for job in jobs)

    base = last_upload(runs, current_run, decided)
    if base is None:
        return True, "no earlier upload from main was found"
    if _is_ancestor(runner, sha, base):
        return False, f"the last upload {base} already holds {sha}"
    return True, f"{sha} is not in the last upload {base}"
