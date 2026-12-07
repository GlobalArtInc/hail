from __future__ import annotations

import re

import script_rules

SECRET_REF = re.compile(r"\$\{\{ secrets\.([A-Z0-9_]+) \}\}")
PRESENCE_REF = re.compile(r"\$\{\{ secrets\.([A-Z0-9_]+) != '' \}\}")
XTRACE = re.compile(r"\bset\s+[-+][A-Za-z]*x|\bset\s+-o\s+xtrace|\b(?:ba)?sh\s+-[A-Za-z]*x")
OUTPUT = re.compile(
    r"\b(?:echo|printf|cat|tee|logger)\b|GITHUB_(?:OUTPUT|ENV|STEP_SUMMARY|PATH)|>&2|/dev/std(?:out|err)"
)
MODE_CALL = re.compile(r"scripts/release/(sign-app|installers|verify)\.sh\s+(\S+)")
ALLOWED_ACTIONS = re.compile(
    r"(?:actions/checkout|actions/setup-node|actions/upload-artifact|actions/download-artifact"
    r"|pnpm/action-setup|Swatinem/rust-cache)@v\d+\.\d+\.\d+"
)
PR_PATHS = {
    ".github/workflows/release.yml",
    "scripts/release/**",
    "apps/desktop/src-tauri/**",
    "apps/desktop/package.json",
    "crates/**",
    "!crates/hail-server/**",
    "third_party/**",
    "Cargo.toml",
    "Cargo.lock",
    "rust-toolchain.toml",
}
RELEASE_SCRIPTS = re.compile(r"scripts/release/([a-z-]+\.sh)")
RELEASE_ORDER = [
    "build-app.sh",
    "signing-setup.sh",
    "sign-app.sh",
    "notarize.sh",
    "installers.sh",
    "notarize.sh",
    "notarize.sh",
    "verify.sh",
    "updater.sh",
    "signing-cleanup.sh",
]
FORBIDDEN_TEXT = (
    "--draft=false",
    "draft: false",
    "gh release edit",
    "gh api",
    "make_latest",
    "--latest",
    "ACTIONS_STEP_DEBUG",
    "ACTIONS_RUNNER_DEBUG",
    "pull_request_target",
    "HAIL_PREVIEW_KEYCHAIN",
    "preview-keychain",
)
RELEASE_ONLY_SCRIPTS = ("signing-setup.sh", "notarize.sh", "updater.sh", "signing-cleanup.sh")
BUILD_MARKERS = ("pnpm install", "build-app.sh", "cargo ", "brew ")
JOBS = {"mode", "dry-run", "release", "publish"}
DRY_RUN_IF = "!cancelled() && (needs.mode.result == 'skipped' || needs.mode.outputs.mode == 'dry-run')"
RELEASE_IF = "needs.mode.outputs.mode == 'release'"
SCRIPT_HEADER = "#!/usr/bin/env bash\nset -euo pipefail\n"
MODE_LOOP = re.compile(r"for name in ([A-Z0-9_\s\\]+); do")
MODE_NAMES = re.compile(r"[A-Z][A-Z0-9_]+")
EXPRESSION = re.compile(r"\$\{\{.*?\}\}", re.DOTALL)
SECRETS_WORD = re.compile(r"\bsecrets\b")


def mentions_secrets(text: str) -> bool:
    return any(SECRETS_WORD.search(expression) for expression in EXPRESSION.findall(text))


def problems(text: str, scripts: dict[str, str]) -> list[str]:
    import yaml

    try:
        data = yaml.safe_load(text)
    except yaml.YAMLError as error:
        return [f"release.yml: not valid YAML: {error}"]
    found = []
    for line in text.splitlines():
        for forbidden in FORBIDDEN_TEXT:
            if forbidden in line:
                found.append(f"release.yml: forbidden {forbidden!r}")
    secret_names = set()
    presence_names = set()
    found.extend(_secret_placement(data, (), secret_names, presence_names))
    if not secret_names or not secret_names == presence_names == _mode_names(scripts):
        found.append("release.yml: the secrets used, the secrets checked by mode and mode.sh must be the same set")
    found.extend(_trigger_problems(data))
    if data.get("permissions") != {"contents": "read"}:
        found.append("release.yml: the default permissions must be contents: read")
    jobs = data.get("jobs") or {}
    if set(jobs) != JOBS:
        found.append(f"release.yml: the jobs must be exactly {sorted(JOBS)}")
        return found
    for name, job in jobs.items():
        found.extend(_job_problems(name, job, secret_names))
    found.extend(_mode_job(jobs["mode"]))
    found.extend(_dry_run_job(jobs["dry-run"]))
    found.extend(_release_job(jobs["release"]))
    found.extend(_publish_job(jobs["publish"]))
    for script, body in sorted(scripts.items()):
        found.extend(_script_problems(script, body, secret_names))
    found.extend(script_rules.required_line_problems(scripts))
    return found


def _secret_placement(node, path, secret_names, presence_names, workflow="release.yml") -> list[str]:
    found = []
    if isinstance(node, dict):
        for key, value in node.items():
            found.extend(_secret_placement(value, path + (key,), secret_names, presence_names, workflow))
    elif isinstance(node, list):
        for index, value in enumerate(node):
            found.extend(_secret_placement(value, path + (index,), secret_names, presence_names, workflow))
    elif isinstance(node, str) and mentions_secrets(node):
        where = ".".join(str(part) for part in path)
        in_step_env = len(path) == 6 and path[0] == "jobs" and path[2] == "steps" and path[4] == "env"
        secret = SECRET_REF.fullmatch(node)
        presence = PRESENCE_REF.fullmatch(node)
        if in_step_env and secret and secret.group(1) == path[5]:
            secret_names.add(path[5])
        elif in_step_env and presence and path[5] == "HAS_" + presence.group(1):
            presence_names.add(presence.group(1))
        else:
            found.append(f"{workflow}: {where}: secrets only go into a step env under their own name")
    return found


def _mode_names(scripts: dict[str, str]) -> set[str]:
    loop = MODE_LOOP.search(scripts.get("mode.sh", ""))
    return set(MODE_NAMES.findall(loop.group(1))) if loop else set()


def _trigger_problems(data) -> list[str]:
    triggers = data.get("on", data.get(True)) or {}
    found = []
    if not isinstance(triggers, dict) or triggers.get("push") != {"tags": ["v*"]}:
        found.append("release.yml: push must trigger only on tags v*")
    if isinstance(triggers, dict) and "workflow_run" in triggers:
        found.append("release.yml: workflow_run must not trigger a release")
    pull_request = triggers.get("pull_request") if isinstance(triggers, dict) else None
    paths = pull_request.get("paths") if isinstance(pull_request, dict) else None
    if (
        not isinstance(paths, list)
        or not PR_PATHS <= set(paths)
        or paths.index("!crates/hail-server/**") < paths.index("crates/**")
    ):
        found.append(f"release.yml: pull requests run the dry run for every path in {sorted(PR_PATHS)}")
    return found


def _steps(job) -> list[dict]:
    return [step for step in job.get("steps") or [] if isinstance(step, dict)]


def _step_secrets(step) -> list[str]:
    env = step.get("env") or {}
    return [name for name, value in env.items() if isinstance(value, str) and SECRET_REF.fullmatch(value)]


def _runs(job) -> str:
    return "\n".join(step.get("run", "") for step in _steps(job))


def _normal_if(value) -> str:
    text = str(value or "").strip()
    if text.startswith("${{") and text.endswith("}}"):
        text = text[3:-2].strip()
    return text


def _job_problems(name, job, secret_names) -> list[str]:
    found = []
    permissions = job.get("permissions")
    if name == "publish":
        if permissions != {"contents": "write"}:
            found.append("release.yml: publish needs exactly contents: write")
    elif permissions not in (None, {"contents": "read"}):
        found.append(f"release.yml: {name} must not widen the permissions")
    if "env" in job and mentions_secrets(repr(job["env"])):
        found.append(f"release.yml: {name} has secrets in the job env")
    for step in _steps(job):
        uses = step.get("uses")
        if uses is not None and not ALLOWED_ACTIONS.fullmatch(str(uses)):
            found.append(f"release.yml: {name} uses {uses}, not a reviewed action pinned to vX.Y.Z")
        if str(uses).startswith("actions/checkout@") and (step.get("with") or {}).get("persist-credentials") is not False:
            found.append(f"release.yml: {name} checks out with persist-credentials: false")
        if uses is not None and _step_secrets(step):
            found.append(f"release.yml: {name} hands secrets to the action {uses}")
        run = step.get("run", "")
        shell = str(step.get("shell", ""))
        if "${{" in run:
            found.append(f"release.yml: {name}: expressions go through env, not into run")
        if XTRACE.search(run) or XTRACE.search(shell):
            found.append(f"release.yml: {name}: shell tracing would print secrets")
        for secret in secret_names:
            if re.search(r"\$\{?!?" + secret + r"\b", run):
                found.append(f"release.yml: {name}: run expands the secret {secret}")
        found.extend(script_rules.env_dump_problems(f"release.yml: {name}", list(enumerate(run.splitlines(), start=2))))
        for line in run.splitlines():
            if "gh release create" in line and "--draft" not in line:
                found.append(f"release.yml: {name}: gh release create without --draft")
    return found


def _mode_job(job) -> list[str]:
    found = []
    condition = _normal_if(job.get("if"))
    if "github.event_name == 'push'" not in condition or "startsWith(github.ref, 'refs/tags/v')" not in condition:
        found.append("release.yml: mode runs only for pushed v* tags")
    if job.get("environment") != "release":
        found.append("release.yml: mode reads the release environment")
    steps = _steps(job)
    if any(_step_secrets(step) for step in steps):
        found.append("release.yml: mode only checks that secrets are present")
    if not any(step.get("id") == "mode" and step.get("run") == "scripts/release/mode.sh" for step in steps):
        found.append("release.yml: mode decides through scripts/release/mode.sh")
    return found


def _dry_run_job(job) -> list[str]:
    found = []
    if _normal_if(job.get("if")) != DRY_RUN_IF:
        found.append("release.yml: dry-run runs exactly when the release mode is off")
    if "environment" in job:
        found.append("release.yml: dry-run must not use the release environment")
    if mentions_secrets(repr(job)):
        found.append("release.yml: dry-run must not read secrets")
    runs = _runs(job)
    for script in RELEASE_ONLY_SCRIPTS:
        if script in runs:
            found.append(f"release.yml: dry-run must not call {script}")
    modes = MODE_CALL.findall(runs)
    if {script for script, _ in modes} != {"sign-app", "installers", "verify"}:
        found.append("release.yml: dry-run signs ad-hoc, builds the installers and verifies them")
    for script, mode in modes:
        if mode != "dry-run":
            found.append(f"release.yml: dry-run calls {script}.sh in mode {mode}")
    return found


def _release_job(job) -> list[str]:
    found = []
    if _normal_if(job.get("if")) != RELEASE_IF:
        found.append("release.yml: release runs only in the release mode")
    if job.get("environment") != "release":
        found.append("release.yml: release must use the release environment")
    steps = _steps(job)
    secret_steps = [index for index, step in enumerate(steps) if _step_secrets(step)]
    build_steps = [index for index, step in enumerate(steps) if "build-app.sh" in step.get("run", "")]
    if len(build_steps) != 1 or not secret_steps or build_steps[0] > min(secret_steps):
        found.append("release.yml: release builds the app once, before any secret is on the runner")
    for index, step in enumerate(steps):
        run = step.get("run", "")
        if any(marker in run for marker in BUILD_MARKERS) and index in secret_steps:
            found.append("release.yml: a build step must not see secrets")
    cleanup = [index for index, step in enumerate(steps) if "signing-cleanup.sh" in step.get("run", "")]
    if len(cleanup) != 1 or _normal_if(steps[cleanup[0]].get("if")) != "always()":
        found.append("release.yml: release removes the keychain in an always() step")
    elif secret_steps and cleanup[0] < max(secret_steps):
        found.append("release.yml: the keychain is removed after the last step with secrets")
    for script, mode in MODE_CALL.findall(_runs(job)):
        if mode != "release":
            found.append(f"release.yml: release calls {script}.sh in mode {mode}")
    if RELEASE_SCRIPTS.findall(_runs(job)) != RELEASE_ORDER:
        found.append(f"release.yml: release calls the scripts in this order: {' '.join(RELEASE_ORDER)}")
    return found


def _publish_job(job) -> list[str]:
    found = []
    if job.get("needs") not in ("release", ["release"]):
        found.append("release.yml: publish waits for release")
    if "environment" in job or any(_step_secrets(step) for step in _steps(job)):
        found.append("release.yml: publish holds no signing secrets")
    if "gh release create" not in _runs(job):
        found.append("release.yml: publish creates the draft release")
    return found


def _script_problems(name, body, secret_names) -> list[str]:
    found = []
    if not body.startswith(SCRIPT_HEADER):
        found.append(f"scripts/release/{name}: must start with bash and set -euo pipefail")
    lines = _logical_lines(body)
    found.extend(script_rules.env_dump_problems(f"scripts/release/{name}", lines))
    found.extend(script_rules.decoded_file_problems(f"scripts/release/{name}", lines))
    for number, line in lines:
        where = f"scripts/release/{name}:{number}"
        if XTRACE.search(line):
            found.append(f"{where}: shell tracing would print secrets")
        for secret in secret_names:
            if re.search(r"\$\{?!?" + secret + r"\b", line) and OUTPUT.search(line):
                found.append(f"{where}: the secret {secret} reaches output")
    return found


def _logical_lines(body: str) -> list[tuple[int, str]]:
    lines = []
    start = None
    pending = ""
    for number, line in enumerate(body.splitlines(), start=1):
        if start is None:
            start = number
        if line.endswith("\\"):
            pending += line[:-1] + " "
            continue
        lines.append((start, pending + line))
        start = None
        pending = ""
    if start is not None:
        lines.append((start, pending))
    return lines
