from __future__ import annotations

import base64
import binascii
import json
import re
import subprocess
from pathlib import Path

import artifacts
import entitlements
import mas
import preview
import testflight_rules
import workflow_rules
from entitlements import ROOT, ReleaseError

DOCS = ROOT / "docs" / "RELEASE.md"
SCRIPTS = ROOT / "scripts" / "release"
WORKFLOW = ROOT / ".github" / "workflows" / "release.yml"
TESTFLIGHT_WORKFLOW = ROOT / ".github" / "workflows" / "testflight.yml"
TESTFLIGHT_IOS_WORKFLOW = ROOT / ".github" / "workflows" / "testflight-ios.yml"
FORBIDDEN_SUFFIXES = (".p12", ".pfx", ".p8", ".mobileprovision", ".provisionprofile")
SECRET_KEY_COMMENT = r"untrusted comment:[^\n]*(?:encrypted|rsign|minisign)\s+secret\s+key"
COMMENT_LINE = re.compile(SECRET_KEY_COMMENT, re.IGNORECASE)
ENCODED_COMMENT = re.compile(r"dW50cnVzdGVkIGNvbW1lbnQ6[A-Za-z0-9+/]*={0,2}")
KEY_ASSIGNMENT = re.compile(r"TAURI_SIGNING_PRIVATE_KEY(?:_PASSWORD)?\s*[=:]\s*['\"]?[A-Za-z0-9+/]{16}")
MAX_SCANNED_BYTES = 4 * 1024 * 1024


def tauri_conf_problems(conf: dict, docs: str) -> list[str]:
    problems = []
    if conf.get("identifier") != entitlements.BUNDLE_ID:
        problems.append(f"tauri.conf.json: identifier must be {entitlements.BUNDLE_ID}")
    bundle = conf.get("bundle", {})
    macos = bundle.get("macOS", {})
    minimum = macos.get("minimumSystemVersion")
    if not isinstance(minimum, str) or not re.match(r"^\d+\.\d+$", minimum):
        problems.append("tauri.conf.json: bundle.macOS.minimumSystemVersion must look like 14.0")
    elif f"macOS {minimum}" not in docs:
        problems.append(f"docs/RELEASE.md must state the minimum system version as macOS {minimum}")
    for key in ("signingIdentity", "entitlements", "providerShortName"):
        if key in macos:
            problems.append(f"tauri.conf.json: bundle.macOS.{key} is set by scripts/release, not here")
    if macos.get("hardenedRuntime", True) is not True:
        problems.append("tauri.conf.json: bundle.macOS.hardenedRuntime must stay on")
    if bundle.get("createUpdaterArtifacts", False) is not False:
        problems.append("tauri.conf.json: updater archives are signed by scripts/release/updater.sh")
    plugins = conf.get("plugins")
    if not isinstance(plugins, dict) or list(plugins) != ["updater"] or list(plugins["updater"]) != ["pubkey"]:
        problems.append("tauri.conf.json: plugins holds only updater.pubkey")
        return problems
    pubkey = plugins["updater"]["pubkey"]
    if not isinstance(pubkey, str):
        problems.append("tauri.conf.json: plugins.updater.pubkey must be a string")
    elif pubkey:
        try:
            artifacts.public_key_text(pubkey)
        except ReleaseError as error:
            problems.append(f"tauri.conf.json: {error}")
    return problems


def secret_key_problems(name: str, text: str) -> list[str]:
    problems = []
    if name.lower().endswith(FORBIDDEN_SUFFIXES):
        problems.append(f"{name}: signing material must not be in the repository")
    if COMMENT_LINE.search(text):
        problems.append(f"{name}: contains a minisign secret key")
    for token in ENCODED_COMMENT.findall(text):
        try:
            decoded = base64.b64decode(token + "=" * (-len(token) % 4))
        except (binascii.Error, ValueError):
            continue
        if COMMENT_LINE.search(decoded.decode("utf-8", "replace")):
            problems.append(f"{name}: contains a base64 minisign secret key")
    if KEY_ASSIGNMENT.search(text):
        problems.append(f"{name}: assigns a value to the updater private key")
    return problems


def tracked_files() -> list[str]:
    result = subprocess.run(
        ["git", "-C", str(ROOT), "ls-files", "-z"], check=True, capture_output=True
    )
    return [name for name in result.stdout.decode().split("\0") if name]


def repository_problems(names: list[str]) -> list[str]:
    problems = []
    for name in names:
        path = ROOT / name
        if not path.is_file():
            continue
        data = path.read_bytes()[:MAX_SCANNED_BYTES]
        if b"\0" in data:
            if name.lower().endswith(FORBIDDEN_SUFFIXES):
                problems.append(f"{name}: signing material must not be in the repository")
            continue
        problems.extend(secret_key_problems(name, data.decode("utf-8", "replace")))
    return problems


def all_problems() -> list[str]:
    problems = []
    try:
        problems.extend(entitlements.template_problems(entitlements.load(entitlements.TEMPLATE)))
    except (OSError, ValueError, ReleaseError) as error:
        problems.append(f"entitlements: {error}")
    try:
        problems.extend(
            entitlements.template_problems(
                entitlements.load(entitlements.MAS_TEMPLATE), entitlements.MAS_EXPECTED, "mas entitlements"
            )
        )
    except (OSError, ValueError, ReleaseError) as error:
        problems.append(f"mas entitlements: {error}")
    conf_text = artifacts.TAURI_CONF.read_text()
    conf = json.loads(conf_text)
    overlay_text = mas.OVERLAY.read_text()
    docs = DOCS.read_text() if DOCS.is_file() else ""
    problems.extend(tauri_conf_problems(conf, docs))
    problems.extend(mas.overlay_problems(conf, json.loads(overlay_text)))
    problems.extend(preview.tauri_conf_problems(conf_text))
    problems.extend(preview.tauri_conf_problems(overlay_text))
    problems.extend(preview.cargo_feature_problems(artifacts.CARGO_TOML.read_text()))
    scripts = {path.name: path.read_text() for path in sorted(SCRIPTS.glob("*.sh"))}
    problems.extend(workflow_rules.problems(WORKFLOW.read_text(), scripts))
    shared = {f"scripts/release/{name}": text for name, text in scripts.items() if name != "build-mas.sh"}
    shared["apps/desktop/src-tauri/tauri.conf.json"] = conf_text
    shared["apps/desktop/src-tauri/tauri.mas.conf.json"] = overlay_text
    shared["apps/desktop/src-tauri/Info.plist"] = (mas.TAURI_DIR / "Info.plist").read_text()
    problems.extend(mas.store_only_problems(shared))
    problems.extend(testflight_rules.problems(TESTFLIGHT_WORKFLOW.read_text(), scripts))
    problems.extend(testflight_rules.ios_problems(TESTFLIGHT_IOS_WORKFLOW.read_text(), scripts))
    problems.extend(repository_problems(tracked_files()))
    return problems
