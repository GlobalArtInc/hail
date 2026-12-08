from __future__ import annotations

import re

import script_rules
import testflight
import workflow_rules

NAME = "testflight.yml"
SIGN_SECRETS = {"MAS_APP_CERT_P12", "MAS_INSTALLER_CERT_P12", "MAS_CERT_PASSWORD", "MAS_PROVISIONING_PROFILE"}
UPLOAD_SECRETS = {"ASC_API_KEY_P8", "ASC_KEY_ID", "ASC_ISSUER_ID"}
SECRETS = SIGN_SECRETS | UPLOAD_SECRETS
STORE_SCRIPTS = ("build-mas.sh", "sign-mas.sh", "verify-mas.sh", "upload-testflight.sh", "mas-cleanup.sh")
SCRIPT_ORDER = [
    "build-mas.sh",
    "sign-mas.sh",
    "verify-mas.sh",
    "upload-testflight.sh",
    "upload-testflight.sh",
    "mas-cleanup.sh",
]
TRIGGERS = {
    "push": {"branches": ["main"]},
    "workflow_dispatch": {
        "inputs": {
            "upload": {"type": "boolean", "default": True},
            "build_number_offset": {"type": "string", "default": ""},
            "hosted": {"type": "boolean", "default": False},
        }
    },
}
PR_TRIGGERS = (
    "pull_request",
    "pull_request_target",
    "pull_request_review",
    "pull_request_review_comment",
    "issue_comment",
    "workflow_run",
    "merge_group",
    "discussion_comment",
)
MINI_LABELS = '["self-hosted","macOS","ARM64","hail-mini"]'
RUNS_ON = (
    "${{ fromJSON(github.event_name == 'workflow_dispatch' && inputs.hosted"
    f" && '\"macos-latest\"' || '{MINI_LABELS}') }}}}"
)
GUARD_ENV = {"EVENT": "${{ github.event_name }}", "REF": "${{ github.ref }}"}
GUARD_CHECK = (
    'if { [ "$EVENT" != push ] && [ "$EVENT" != workflow_dispatch ]; } || [ "$REF" != refs/heads/main ]; then'
)
HOSTED_ONLY = "runner.environment == 'github-hosted'"
DECIDE_CONDITIONS = (
    "github.repository == 'GlobalArtInc/hail'",
    "github.ref == 'refs/heads/main'",
    "(github.event_name == 'push' || github.event_name == 'workflow_dispatch')",
)
UPLOAD_CHOICE = "${{ github.event_name == 'push' || inputs.upload }}"
PUSH_SHA = "${{ github.sha }}"
RUN_NUMBER = "${{ github.run_number }}"
NUMBERING_ENV = {
    "RUN_NUMBER": RUN_NUMBER,
    "OFFSET_INPUT": "${{ inputs.build_number_offset }}",
    "OFFSET_VARIABLE": "${{ vars.BUILD_NUMBER_OFFSET }}",
}
NUMBERING_CALL = 'build-number "$RUN_NUMBER" "${OFFSET_INPUT:-$OFFSET_VARIABLE}"'
BUILD_MARKERS = ("pnpm install", "build-mas.sh", "cargo ", "brew ")
PINNED_ACTIONS = re.compile(
    r"(?:actions/checkout|actions/setup-node|actions/upload-artifact|pnpm/action-setup|Swatinem/rust-cache)@[0-9a-f]{40}"
)
RUST_CACHE = "Swatinem/rust-cache@"
RUST_CACHE_SETTINGS = {
    "workspaces": "apps/desktop/src-tauri",
    "shared-key": "testflight-mas",
    "save-if": "${{ github.ref == 'refs/heads/main' }}",
}
UPLOAD_SWITCH = 'if [ "$UPLOAD" = true ]; then'
UPLOAD_CALL = 'scripts/release/upload-testflight.sh "$pkg" '
DRY_RUN_CALL = 'scripts/release/upload-testflight.sh --dry-run "$pkg" '
FORBIDDEN_TEXT = ("pull_request", "workflow_run", "issue_comment", "ACTIONS_STEP_DEBUG", "ACTIONS_RUNNER_DEBUG", "~/.private_keys", "$HOME")


def problems(text: str, scripts: dict[str, str]) -> list[str]:
    import yaml

    try:
        data = yaml.safe_load(text)
    except yaml.YAMLError as error:
        return [f"{NAME}: not valid YAML: {error}"]
    found = [f"{NAME}: forbidden {item!r}" for item in FORBIDDEN_TEXT if item in text]
    secret_names: set[str] = set()
    presence: set[str] = set()
    found.extend(workflow_rules._secret_placement(data, (), secret_names, presence, NAME))
    if presence or secret_names != SECRETS:
        found.append(f"{NAME}: the secrets used must be exactly {sorted(SECRETS)}")
    found.extend(_trigger_problems(data))
    if data.get("permissions") != {"contents": "read"}:
        found.append(f"{NAME}: the default permissions must be contents: read")
    if data.get("concurrency") != {"group": "testflight", "cancel-in-progress": False}:
        found.append(f"{NAME}: one run at a time in the group testflight, never cancelled")
    if workflow_rules.mentions_secrets(repr(data.get("env"))):
        found.append(f"{NAME}: the workflow env holds no secrets")
    jobs = data.get("jobs") or {}
    if set(jobs) != {"decide", "testflight"}:
        found.append(f"{NAME}: the jobs must be exactly decide and testflight")
        return found
    for name, job in jobs.items():
        found.extend(_job_problems(name, job))
    found.extend(_decide_problems(jobs["decide"]))
    found.extend(_testflight_problems(jobs["testflight"]))
    found.extend(_script_problems(scripts))
    return found


def _trigger_problems(data) -> list[str]:
    triggers = data.get("on", data.get(True))
    named = set(triggers) if isinstance(triggers, dict) else {triggers} if isinstance(triggers, str) else set(triggers or ())
    found = [
        f"{NAME}: {trigger} would run code that is not on main on the self-hosted runner of a public repository"
        for trigger in PR_TRIGGERS
        if trigger in named
    ]
    if not isinstance(triggers, dict) or set(triggers) != set(TRIGGERS):
        return found + [f"{NAME}: only a push to main and workflow_dispatch start it"]
    if triggers["push"] != TRIGGERS["push"]:
        found.append(f"{NAME}: push starts it for the branch main only, with no other filter")
    inputs = (triggers.get("workflow_dispatch") or {}).get("inputs") or {}
    expected = TRIGGERS["workflow_dispatch"]["inputs"]
    shown = {name: {key: value.get(key) for key in ("type", "default")} for name, value in inputs.items()}
    if shown != expected:
        found.append(
            f"{NAME}: workflow_dispatch takes upload (boolean, true), build_number_offset (string)"
            " and hosted (boolean, false)"
        )
    return found


def _steps(job) -> list[dict]:
    return [step for step in job.get("steps") or [] if isinstance(step, dict)]


def _step_secrets(step) -> set[str]:
    env = step.get("env") or {}
    return {
        name for name, value in env.items() if isinstance(value, str) and workflow_rules.SECRET_REF.fullmatch(value)
    }


def _job_problems(name, job) -> list[str]:
    found = []
    if "env" in job and workflow_rules.mentions_secrets(repr(job["env"])):
        found.append(f"{NAME}: {name} has secrets in the job env")
    for step in _steps(job):
        uses = step.get("uses")
        if uses is not None and not PINNED_ACTIONS.fullmatch(str(uses)):
            found.append(f"{NAME}: {name} uses {uses}, not a reviewed action pinned to a commit SHA")
        if str(uses).startswith("actions/checkout@") and (step.get("with") or {}).get("persist-credentials") is not False:
            found.append(f"{NAME}: {name} checks out with persist-credentials: false")
        if uses is not None and _step_secrets(step):
            found.append(f"{NAME}: {name} hands secrets to the action {uses}")
        run = step.get("run", "")
        if "${{" in run:
            found.append(f"{NAME}: {name}: expressions go through env, not into run")
        if workflow_rules.XTRACE.search(run) or workflow_rules.XTRACE.search(str(step.get("shell", ""))):
            found.append(f"{NAME}: {name}: shell tracing would print secrets")
        for secret in SECRETS:
            if re.search(r"\$\{?!?" + secret + r"\b", run):
                found.append(f"{NAME}: {name}: run expands the secret {secret}")
        found.extend(script_rules.env_dump_problems(f"{NAME}: {name}", list(enumerate(run.splitlines(), start=2))))
    return found


def _normal(value) -> str:
    return " ".join(workflow_rules._normal_if(value).split())


def _decide_problems(job) -> list[str]:
    found = []
    condition = _normal(job.get("if"))
    for part in DECIDE_CONDITIONS:
        if part not in condition:
            found.append(f"{NAME}: decide runs only when {part}")
    if job.get("runs-on") != "ubuntu-latest":
        found.append(f"{NAME}: decide runs on ubuntu-latest")
    if job.get("name") != "decide" or "environment" in job:
        found.append(f"{NAME}: decide is named decide and holds no environment")
    if job.get("permissions") != {"contents": "read", "actions": "read"}:
        found.append(f"{NAME}: decide needs exactly contents: read and actions: read")
    if workflow_rules.mentions_secrets(repr(job)):
        found.append(f"{NAME}: decide reads no secrets")
    if "release_tool.py testflight-plan" not in "\n".join(step.get("run", "") for step in _steps(job)):
        found.append(f"{NAME}: decide asks release_tool.py testflight-plan")
    planning = [step for step in _steps(job) if "release_tool.py testflight-plan" in step.get("run", "")]
    if any((step.get("env") or {}).get("SHA") != PUSH_SHA for step in planning):
        found.append(f"{NAME}: decide takes the commit from github.sha")
    return found


def _testflight_problems(job) -> list[str]:
    found = []
    if job.get("environment") != "testflight":
        found.append(f"{NAME}: the testflight job uses the testflight environment")
    if job.get("name") != testflight.UPLOAD_JOB:
        found.append(f"{NAME}: the testflight job is named {testflight.UPLOAD_JOB!r}, the name that decide looks for")
    if job.get("needs") not in ("decide", ["decide"]) or _normal(job.get("if")) != "needs.decide.outputs.build == 'true'":
        found.append(f"{NAME}: the testflight job runs only when decide says build")
    if job.get("permissions") not in (None, {"contents": "read"}):
        found.append(f"{NAME}: the testflight job must not widen the permissions")
    if " ".join(str(job.get("runs-on", "")).split()) != RUNS_ON:
        found.append(
            f"{NAME}: the testflight job runs on the self-hosted Mac mini {MINI_LABELS},"
            " and on macos-latest only for a manual run with hosted"
        )
    steps = _steps(job)
    runs = [step.get("run", "") for step in steps]
    found.extend(_guard_problems(steps))
    later_runs = [index for index, run in enumerate(runs) if run and index > 0]
    if not later_runs or 'git merge-base --is-ancestor "$SHA" origin/main' not in runs[later_runs[0]]:
        found.append(f"{NAME}: the first command after the guard checks that the commit is on main")
    secret_steps = [index for index, step in enumerate(steps) if _step_secrets(step)]
    sign = [index for index, run in enumerate(runs) if "sign-mas.sh" in run]
    upload = [index for index, run in enumerate(runs) if "upload-testflight.sh" in run]
    if len(sign) != 1 or _step_secrets(steps[sign[0]]) != SIGN_SECRETS:
        found.append(f"{NAME}: only the signing step holds the MAS_ secrets")
    if len(upload) != 1 or _step_secrets(steps[upload[0]]) != UPLOAD_SECRETS:
        found.append(f"{NAME}: only the upload step holds the ASC_ secrets")
    if set(secret_steps) != set(sign + upload):
        found.append(f"{NAME}: no other step holds a secret")
    build = [index for index, run in enumerate(runs) if "build-mas.sh" in run]
    if len(build) != 1 or not secret_steps or build[0] > min(secret_steps):
        found.append(f"{NAME}: the app is built once, before any secret is on the runner")
    for index, run in enumerate(runs):
        if any(marker in run for marker in BUILD_MARKERS) and index in secret_steps:
            found.append(f"{NAME}: a build step must not see secrets")
    caches = [index for index, step in enumerate(steps) if str(step.get("uses", "")).startswith(RUST_CACHE)]
    if len(caches) > 1 or any(steps[index].get("with") != RUST_CACHE_SETTINGS for index in caches):
        found.append(
            f"{NAME}: the build cache is one rust-cache step for apps/desktop/src-tauri under its own key"
            " that saves only on main"
        )
    if any(_normal(steps[index].get("if")) != HOSTED_ONLY for index in caches):
        found.append(f"{NAME}: the build cache runs only on a GitHub-hosted runner, if: {HOSTED_ONLY}")
    if caches and (not build or caches[0] > build[0]):
        found.append(f"{NAME}: the build cache is restored before the build")
    cleanup = [index for index, run in enumerate(runs) if "mas-cleanup.sh" in run]
    if len(cleanup) != 1 or _normal(steps[cleanup[0]].get("if")) != "always()":
        found.append(f"{NAME}: the signing material is removed in an always() step")
    elif secret_steps and cleanup[0] < max(secret_steps):
        found.append(f"{NAME}: the signing material is removed after the last step with secrets")
    called = workflow_rules.RELEASE_SCRIPTS.findall("\n".join(runs))
    if called != SCRIPT_ORDER:
        found.append(f"{NAME}: the job calls the scripts in this order: {' '.join(SCRIPT_ORDER)}")
    if upload and (steps[upload[0]].get("env") or {}).get("UPLOAD") != UPLOAD_CHOICE:
        found.append(f"{NAME}: every push uploads, a manual run follows its upload input")
    if upload:
        found.extend(_upload_branch_problems(runs[upload[0]]))
    numbering = [step for step in steps if 'build-number "$RUN_NUMBER"' in step.get("run", "")]
    if len(numbering) != 1 or (numbering[0].get("env") or {}).get("RUN_NUMBER") != RUN_NUMBER:
        found.append(f"{NAME}: the build number grows with github.run_number")
    elif numbering[0].get("env") != NUMBERING_ENV or NUMBERING_CALL not in numbering[0].get("run", ""):
        found.append(
            f"{NAME}: the build number adds the build_number_offset input, or else the BUILD_NUMBER_OFFSET variable"
        )
    for script in ("build-mas.sh", "verify-mas.sh", "upload-testflight.sh"):
        for line in "\n".join(runs).replace("\\\n", " ").splitlines():
            if script in line and '"$HAIL_BUILD"' not in line:
                found.append(f"{NAME}: {script} takes the computed build number")
    artifacts = [step for step in steps if str(step.get("uses", "")).startswith("actions/upload-artifact@")]
    for step in artifacts:
        settings = step.get("with") or {}
        if settings.get("path") != "${{ runner.temp }}/logs/" or settings.get("retention-days") != 7:
            found.append(f"{NAME}: only the logs are kept, for seven days")
    return found


def _guard_problems(steps) -> list[str]:
    message = (
        f"{NAME}: the first step of the testflight job fails unless the event is push or workflow_dispatch"
        " and the ref is refs/heads/main"
    )
    if not steps:
        return [message]
    guard = steps[0]
    lines = [line.strip() for line in guard.get("run", "").splitlines() if line.strip()]
    if (
        "uses" in guard
        or "if" in guard
        or "continue-on-error" in guard
        or guard.get("env") != GUARD_ENV
        or lines[:1] != [GUARD_CHECK]
        or lines[-2:] != ["exit 1", "fi"]
        or len(lines) != 4
    ):
        return [message]
    return []


def _upload_branch_problems(run: str) -> list[str]:
    lines = [line.strip() for line in run.splitlines() if line.strip()]
    message = (
        f"{NAME}: the upload step calls upload-testflight.sh once without flags when UPLOAD is true"
        " and once with --dry-run otherwise, and never sets UPLOAD"
    )
    if UPLOAD_SWITCH not in lines or re.search(r"\bUPLOAD=", run):
        return [message]
    start = lines.index(UPLOAD_SWITCH)
    branches = lines[start : start + 5]
    calls = [line for line in lines if "upload-testflight.sh" in line]
    if (
        len(branches) != 5
        or branches[2] != "else"
        or branches[4] != "fi"
        or not branches[1].startswith(UPLOAD_CALL)
        or "--dry-run" in branches[1]
        or not branches[3].startswith(DRY_RUN_CALL)
        or calls != [branches[1], branches[3]]
    ):
        return [message]
    return []


def _script_problems(scripts: dict[str, str]) -> list[str]:
    found = []
    for name in STORE_SCRIPTS:
        if name not in scripts:
            found.append(f"scripts/release/{name} is missing")
    for name, body in sorted(scripts.items()):
        for number, line in workflow_rules._logical_lines(body):
            for secret in SECRETS:
                if re.search(r"\$\{?!?" + secret + r"\b", line) and workflow_rules.OUTPUT.search(line):
                    found.append(f"scripts/release/{name}:{number}: the secret {secret} reaches output")
    found.extend(script_rules.keychain_problems(scripts))
    upload = scripts.get("upload-testflight.sh", "")
    if "upload-package" in "\n".join(script_rules._branch(upload, "dry-run")) or upload.count("--upload-package") != 1:
        found.append("scripts/release/upload-testflight.sh: only the upload branch calls --upload-package")
    if "--upload-package" in upload.split("\n  upload)\n", 1)[0]:
        found.append("scripts/release/upload-testflight.sh: --upload-package runs only in the upload branch")
    return found
