from __future__ import annotations

import datetime
import hashlib
import plistlib
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
TEMPLATE = ROOT / "apps" / "desktop" / "src-tauri" / "macos" / "Hail.entitlements"
MAS_TEMPLATE = ROOT / "apps" / "desktop" / "src-tauri" / "macos" / "Hail.mas.entitlements"
BUNDLE_ID = "dev.globalart.hail"
PREFIX = "$(AppIdentifierPrefix)"
TEAM = "$(TeamIdentifier)"
APP_ID_KEY = "com.apple.application-identifier"
TEAM_KEY = "com.apple.developer.team-identifier"
GROUPS_KEY = "keychain-access-groups"
EXPECTED = {
    APP_ID_KEY: PREFIX + BUNDLE_ID,
    TEAM_KEY: TEAM,
    "com.apple.security.device.audio-input": True,
    "com.apple.security.network.client": True,
    GROUPS_KEY: [PREFIX + BUNDLE_ID],
}
SANDBOX_KEY = "com.apple.security.app-sandbox"
INHERIT_KEY = "com.apple.security.inherit"
MAS_EXPECTED = {
    APP_ID_KEY: PREFIX + BUNDLE_ID,
    TEAM_KEY: TEAM,
    SANDBOX_KEY: True,
    "com.apple.security.device.audio-input": True,
    "com.apple.security.files.user-selected.read-write": True,
    "com.apple.security.network.client": True,
    "com.apple.security.network.server": True,
    GROUPS_KEY: [PREFIX + BUNDLE_ID],
}
HELPER_EXPECTED = {SANDBOX_KEY: True, INHERIT_KEY: True}
RESTRICTED = (APP_ID_KEY, TEAM_KEY, GROUPS_KEY)
TEAM_ID = re.compile(r"[A-Z0-9]{10}")
SHA1 = re.compile(r"[0-9A-F]{40}")
MODES = ("dry-run", "release")


class ReleaseError(Exception):
    pass


def load(path: Path) -> dict:
    with open(path, "rb") as handle:
        data = plistlib.load(handle)
    if not isinstance(data, dict):
        raise ReleaseError(f"{path.name}: the top level is not a dictionary")
    return data


def template_problems(data: dict, expected_set: dict = EXPECTED, name: str = "entitlements") -> list[str]:
    problems = []
    for key in sorted(set(data) - set(expected_set)):
        problems.append(f"{name}: unexpected key {key}")
    for key in sorted(set(expected_set) - set(data)):
        problems.append(f"{name}: missing key {key}")
    for key in sorted(set(expected_set) & set(data)):
        expected = expected_set[key]
        value = data[key]
        if type(value) is not type(expected) or value != expected:
            problems.append(f"{name}: {key} must be {expected!r}")
    return problems


def render_mas(data: dict, team_id: str | None) -> dict:
    problems = template_problems(data, MAS_EXPECTED, "mas entitlements")
    if problems:
        raise ReleaseError("; ".join(problems))
    if team_id is None or not TEAM_ID.fullmatch(team_id):
        raise ReleaseError("the store build needs a team id of ten upper-case letters or digits")
    rendered = _substitute(data, team_id)
    if rendered != _substitute(MAS_EXPECTED, team_id):
        raise ReleaseError("the store entitlements differ from the reviewed set")
    return rendered


def render(data: dict, mode: str, team_id: str | None) -> dict:
    problems = template_problems(data)
    if problems:
        raise ReleaseError("; ".join(problems))
    if mode == "dry-run":
        if team_id is not None:
            raise ReleaseError("a dry run takes no team id")
        rendered = {key: value for key, value in data.items() if key not in RESTRICTED}
        expected = {key: value for key, value in EXPECTED.items() if key not in RESTRICTED}
    elif mode == "release":
        if team_id is None or not TEAM_ID.fullmatch(team_id):
            raise ReleaseError("a release needs a team id of ten upper-case letters or digits")
        rendered = _substitute(data, team_id)
        expected = _substitute(EXPECTED, team_id)
    else:
        raise ReleaseError(f"unknown mode {mode!r}")
    if rendered != expected:
        raise ReleaseError(f"the {mode} entitlements differ from the reviewed set")
    return rendered


def _substitute(value, team_id: str):
    if isinstance(value, str):
        return value.replace(PREFIX, team_id + ".").replace(TEAM, team_id)
    if isinstance(value, list):
        return [_substitute(item, team_id) for item in value]
    if isinstance(value, dict):
        return {key: _substitute(item, team_id) for key, item in value.items()}
    return value


def profile_team(profile: dict, now: datetime.datetime) -> str:
    if profile.get("ProvisionsAllDevices") is not True:
        raise ReleaseError("profile: not a Developer ID profile (ProvisionsAllDevices is not set)")
    return _granting_profile_team(profile, now, render(load(TEMPLATE), "release", _profile_team_id(profile)))


def mas_profile_team(profile: dict, now: datetime.datetime) -> str:
    if "ProvisionsAllDevices" in profile or "ProvisionedDevices" in profile:
        raise ReleaseError("profile: not a Mac App Store profile (it provisions devices)")
    platforms = profile.get("Platform")
    if not isinstance(platforms, list) or "OSX" not in platforms:
        raise ReleaseError("profile: not a macOS profile")
    granted = profile.get("Entitlements")
    if isinstance(granted, dict) and granted.get("com.apple.security.get-task-allow") is True:
        raise ReleaseError("profile: a development profile (get-task-allow), not a store profile")
    return _granting_profile_team(profile, now, render_mas(load(MAS_TEMPLATE), _profile_team_id(profile)))


def _profile_team_id(profile: dict) -> str:
    teams = profile.get("TeamIdentifier")
    if not isinstance(teams, list) or len(teams) != 1 or not isinstance(teams[0], str):
        raise ReleaseError("profile: TeamIdentifier must name exactly one team")
    team_id = teams[0]
    if not TEAM_ID.fullmatch(team_id):
        raise ReleaseError("profile: the team id is malformed")
    return team_id


def _granting_profile_team(profile: dict, now: datetime.datetime, rendered: dict) -> str:
    team_id = _profile_team_id(profile)
    prefixes = profile.get("ApplicationIdentifierPrefix", [team_id])
    if prefixes != [team_id]:
        raise ReleaseError("profile: ApplicationIdentifierPrefix differs from the team id")
    expires = profile.get("ExpirationDate")
    if not isinstance(expires, datetime.datetime):
        raise ReleaseError("profile: ExpirationDate is missing")
    if expires.replace(tzinfo=None) <= now.replace(tzinfo=None):
        raise ReleaseError("profile: expired")
    granted = profile.get("Entitlements")
    if not isinstance(granted, dict):
        raise ReleaseError("profile: Entitlements is missing")
    if granted.get(APP_ID_KEY) != rendered[APP_ID_KEY]:
        raise ReleaseError(f"profile: {APP_ID_KEY} is not {rendered[APP_ID_KEY]}")
    if granted.get(TEAM_KEY) != team_id:
        raise ReleaseError(f"profile: {TEAM_KEY} is not the team id")
    allowed = granted.get(GROUPS_KEY)
    if not isinstance(allowed, list):
        raise ReleaseError(f"profile: {GROUPS_KEY} is not granted")
    for group in rendered[GROUPS_KEY]:
        if not any(_group_matches(pattern, group) for pattern in allowed):
            raise ReleaseError(f"profile: {GROUPS_KEY} does not cover {group}")
    return team_id


def _group_matches(pattern, group: str) -> bool:
    if not isinstance(pattern, str):
        return False
    if pattern.endswith(".*"):
        return group.startswith(pattern[:-1])
    return pattern == group


def check_profile_certificate(
    profile: dict,
    sha1: str,
    kind: str = "Developer ID Application",
    secret: str = "MACOS_PROVISIONING_PROFILE",
) -> None:
    if not SHA1.fullmatch(sha1):
        raise ReleaseError("the identity hash must be 40 upper-case hex digits")
    certificates = profile.get("DeveloperCertificates")
    if not isinstance(certificates, list) or not certificates:
        raise ReleaseError("profile: DeveloperCertificates is missing")
    if not all(isinstance(certificate, bytes) for certificate in certificates):
        raise ReleaseError("profile: DeveloperCertificates holds something other than certificates")
    if sha1 not in {hashlib.sha1(certificate).hexdigest().upper() for certificate in certificates}:
        raise ReleaseError(
            f"profile: the {kind} certificate is not in the profile; "
            f"regenerate the profile with this certificate and update {secret}"
        )
