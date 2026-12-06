from __future__ import annotations

import base64
import binascii
import datetime
import json
import os
import re
from pathlib import Path

from entitlements import ROOT, ReleaseError

TAURI_CONF = ROOT / "apps" / "desktop" / "src-tauri" / "tauri.conf.json"
CARGO_TOML = ROOT / "apps" / "desktop" / "src-tauri" / "Cargo.toml"
TAG = re.compile(r"v(\d+\.\d+\.\d+(?:-[0-9A-Za-z]+(?:\.[0-9A-Za-z]+)*)?)")
PUBLIC_KEY_COMMENT = "untrusted comment: minisign public key"
PLATFORMS = ("darwin-aarch64", "darwin-x86_64")
WHITESPACE = re.compile(r"\s+")


def decode_base64(text: str, what: str) -> bytes:
    try:
        return base64.b64decode(WHITESPACE.sub("", text), validate=True)
    except (binascii.Error, ValueError):
        raise ReleaseError(f"{what} is not valid base64") from None


def decode_secret(name: str, out: Path) -> None:
    value = os.environ.get(name, "")
    if not value.strip():
        raise ReleaseError(f"{name} is empty")
    data = decode_base64(value, name)
    if not data:
        raise ReleaseError(f"{name} decodes to nothing")
    fd = os.open(out, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    with os.fdopen(fd, "wb") as handle:
        handle.write(data)


def app_version() -> str:
    conf = json.loads(TAURI_CONF.read_text())
    if "version" in conf:
        return conf["version"]
    in_package = False
    for line in CARGO_TOML.read_text().splitlines():
        stripped = line.strip()
        if stripped.startswith("["):
            in_package = stripped == "[package]"
            continue
        match = re.match(r'^version\s*=\s*"([^"]+)"$', stripped)
        if in_package and match:
            return match.group(1)
    raise ReleaseError("Cargo.toml has no package version")


def updater_pubkey() -> str:
    conf = json.loads(TAURI_CONF.read_text())
    pubkey = conf.get("plugins", {}).get("updater", {}).get("pubkey")
    if not isinstance(pubkey, str):
        raise ReleaseError("tauri.conf.json: plugins.updater.pubkey is missing")
    return pubkey


def public_key_text(pubkey: str) -> str:
    if not pubkey:
        raise ReleaseError("tauri.conf.json: plugins.updater.pubkey is empty; see docs/RELEASE.md")
    text = decode_base64(pubkey, "plugins.updater.pubkey").decode("utf-8", "replace")
    lines = text.strip().splitlines()
    if len(lines) != 2 or not lines[0].startswith(PUBLIC_KEY_COMMENT):
        raise ReleaseError("plugins.updater.pubkey is not a minisign public key")
    key = decode_base64(lines[1], "the minisign public key")
    if len(key) != 42 or key[:2] != b"Ed":
        raise ReleaseError("plugins.updater.pubkey is not an Ed25519 minisign public key")
    return text if text.endswith("\n") else text + "\n"


def preflight(tag: str) -> str:
    match = TAG.fullmatch(tag)
    if not match:
        raise ReleaseError("the tag must look like v1.2.3 or v1.2.3-rc.1")
    version = match.group(1)
    if version != app_version():
        raise ReleaseError(f"the tag {tag} does not match the app version {app_version()}")
    public_key_text(updater_pubkey())
    return version


def manifest(version: str, signature: str, url: str, now: datetime.datetime) -> dict:
    if not TAG.fullmatch("v" + version):
        raise ReleaseError("the version is malformed")
    signature = signature.strip()
    decoded = decode_base64(signature, "the updater signature").decode("utf-8", "replace")
    if not decoded.startswith("untrusted comment:") or "trusted comment:" not in decoded:
        raise ReleaseError("the updater signature is not a minisign signature")
    if not url.startswith("https://") or any(char.isspace() for char in url):
        raise ReleaseError("the update URL must be an https URL")
    entry = {"signature": signature, "url": url}
    return {
        "version": version,
        "notes": f"Hail {version}",
        "pub_date": now.astimezone(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "platforms": {platform: dict(entry) for platform in PLATFORMS},
    }


def notary_status(result: dict) -> tuple[str, str]:
    submission = result.get("id")
    status = result.get("status")
    if not isinstance(submission, str) or not isinstance(status, str):
        raise ReleaseError("notarytool returned no submission id or status")
    return submission, status
