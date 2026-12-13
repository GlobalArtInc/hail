from __future__ import annotations

import datetime
import hashlib
import json
import os
import plistlib
import re
import secrets
import subprocess
import zipfile
from pathlib import Path

import artifacts
import entitlements
from entitlements import BUNDLE_ID, ReleaseError

APP_ID_KEY = "application-identifier"
TEAM_KEY = entitlements.TEAM_KEY
TASK_KEY = "get-task-allow"
BETA_KEY = "beta-reports-active"
MINIMUM_OS = "17.0"
DEVICE_FAMILY = [1]
PLATFORM_NAME = "iphoneos"
ARCHITECTURES = ["arm64"]
ICON = "AppIcon"
PRIVACY_MANIFEST = "PrivacyInfo.xcprivacy"
NESTED_CODE = ("Frameworks", "PlugIns")
PRIVATE_SYMBOL = "_SCDynamicStore"
ENCRYPTION_KEY = "ITSAppUsesNonExemptEncryption"
APP = "Hail.app"
P12_SECRET = "MAS_APP_CERT_P12"
PASSWORD_SECRET = "MAS_CERT_PASSWORD"
PROFILE_SECRET = "IOS_PROVISIONING_PROFILE"
LISTED_IDENTITY = re.compile(r'\s*\d+\) ([0-9A-F]{40}) "(.*)"(?: \(.*\))?')
LINE_BREAKS = ("\n", "\r", "\0")


def expected_entitlements(team_id: str) -> dict:
    if not entitlements.TEAM_ID.fullmatch(team_id):
        raise ReleaseError("the team id must be ten upper-case letters or digits")
    return {
        APP_ID_KEY: f"{team_id}.{BUNDLE_ID}",
        TEAM_KEY: team_id,
        TASK_KEY: False,
        BETA_KEY: True,
    }


def granted_problems(wanted: dict, granted: dict) -> list[str]:
    problems = []
    for key in sorted(wanted):
        value = wanted[key]
        allowed = granted.get(key)
        if type(allowed) is not type(value) or allowed != value:
            problems.append(f"profile: does not grant {key} = {value!r}")
    return problems


def profile_team(profile: dict, now: datetime.datetime) -> str:
    team_id = entitlements._profile_team_id(profile)
    if "ProvisionedDevices" in profile or "ProvisionsAllDevices" in profile:
        raise ReleaseError("profile: not an App Store profile (it provisions devices)")
    platforms = profile.get("Platform")
    if not isinstance(platforms, list) or "iOS" not in platforms:
        raise ReleaseError("profile: not an iOS profile")
    if profile.get("ApplicationIdentifierPrefix", [team_id]) != [team_id]:
        raise ReleaseError("profile: ApplicationIdentifierPrefix differs from the team id")
    expires = profile.get("ExpirationDate")
    if not isinstance(expires, datetime.datetime):
        raise ReleaseError("profile: ExpirationDate is missing")
    if expires.replace(tzinfo=None) <= now.astimezone(datetime.timezone.utc).replace(tzinfo=None):
        raise ReleaseError("profile: expired")
    granted = profile.get("Entitlements")
    if not isinstance(granted, dict):
        raise ReleaseError("profile: Entitlements is missing")
    if granted.get(TASK_KEY) is not False:
        raise ReleaseError("profile: get-task-allow is not false, so this is not an App Store profile")
    problems = granted_problems(expected_entitlements(team_id), granted)
    if problems:
        raise ReleaseError("; ".join(problems))
    return team_id


def checked_profile_team(profile: dict, now: datetime.datetime, team_id: str) -> str:
    found = profile_team(profile, now)
    if found != team_id:
        raise ReleaseError(f"profile: team {found} is not APPLE_TEAM_ID {team_id}")
    return found


def _certificate_digests(profile: dict) -> set[str]:
    certificates = profile.get("DeveloperCertificates")
    if not isinstance(certificates, list) or not certificates:
        raise ReleaseError("profile: DeveloperCertificates is missing")
    if not all(isinstance(certificate, bytes) for certificate in certificates):
        raise ReleaseError("profile: DeveloperCertificates holds something other than certificates")
    return {hashlib.sha1(certificate).hexdigest().upper() for certificate in certificates}


def choose_identity(listing: str, profile: dict, team_id: str) -> str:
    allowed = _certificate_digests(profile)
    found = {}
    for line in listing.split("Valid identities only", 1)[0].splitlines():
        match = LISTED_IDENTITY.fullmatch(line.rstrip())
        if match:
            found[match.group(1)] = match.group(2)
    matching = sorted(digest for digest in found if digest in allowed)
    if len(matching) != 1:
        raise ReleaseError(
            f"expected one identity in {P12_SECRET} whose certificate is in the profile, found {len(matching)}; "
            f"regenerate the profile with that certificate and update {PROFILE_SECRET}"
        )
    digest = matching[0]
    if not re.fullmatch(r"(?:Apple|iPhone) Distribution: .+ \(" + re.escape(team_id) + r"\)", found[digest]):
        raise ReleaseError(f"the identity whose certificate is in the profile is not Apple Distribution of team {team_id}")
    return digest


def write_entitlements(out: Path, profile: dict, team_id: str) -> None:
    wanted = expected_entitlements(team_id)
    granted = profile.get("Entitlements")
    problems = granted_problems(wanted, granted if isinstance(granted, dict) else {})
    if problems:
        raise ReleaseError("; ".join(problems))
    with open(out, "xb") as handle:
        plistlib.dump(wanted, handle)


def _quoted(word: str) -> str:
    return '"' + word.replace("\\", "\\\\").replace('"', '\\"') + '"'


def _hidden(text: str, values: tuple[str, ...]) -> str:
    for value in values:
        for form in (_quoted(value)[1:-1], value):
            if form:
                text = text.replace(form, "***")
    return text


def fill_keychain(keychain: Path, certificates: list[Path]) -> None:
    secret = os.environ.get(PASSWORD_SECRET, "")
    if not secret:
        raise ReleaseError(f"{PASSWORD_SECRET} is empty")
    if any(mark in secret for mark in LINE_BREAKS):
        raise ReleaseError(f"{PASSWORD_SECRET} holds a line break or a NUL, which security -i cannot read")
    if keychain.exists():
        raise ReleaseError(f"{keychain} already exists")
    if not certificates or not all(path.is_file() for path in certificates):
        raise ReleaseError("the Apple intermediate and root certificates are missing")
    password = secrets.token_hex(32)
    p12 = keychain.parent / "app.p12"
    steps = (
        ("create-keychain", ["create-keychain", "-p", password, str(keychain)]),
        ("set-keychain-settings", ["set-keychain-settings", "-lut", "3600", str(keychain)]),
        ("unlock-keychain", ["unlock-keychain", "-p", password, str(keychain)]),
        *(
            (f"import {path.name}", ["import", str(path), "-k", str(keychain), "-t", "cert"])
            for path in certificates
        ),
        ("import", ["import", str(p12), "-k", str(keychain), "-f", "pkcs12", "-P", secret, "-T", "/usr/bin/codesign"]),
        (
            "set-key-partition-list",
            ["set-key-partition-list", "-S", "apple-tool:,apple:,codesign:", "-s", "-k", password, str(keychain)],
        ),
    )
    artifacts.decode_secret(P12_SECRET, p12)
    try:
        for name, words in steps:
            result = subprocess.run(
                ["security", "-i"],
                input=" ".join(_quoted(word) for word in words) + "\n",
                capture_output=True,
                text=True,
            )
            if result.returncode != 0:
                detail = _hidden((result.stderr + result.stdout).strip(), (password, secret))[:500]
                raise ReleaseError(f"security {name} failed: {detail}")
    finally:
        p12.unlink(missing_ok=True)


def ipa_problems(ipa: Path) -> list[str]:
    try:
        with zipfile.ZipFile(ipa) as archive:
            names = archive.namelist()
    except (zipfile.BadZipFile, OSError) as error:
        return [f"ipa: not a zip archive: {error}"]
    problems = []
    tops = sorted({name.split("/", 1)[0] for name in names})
    if tops != ["Payload"]:
        problems.append(f"ipa: the archive must hold only Payload/, found {tops}")
    apps = sorted({name.split("/")[1] for name in names if name.startswith("Payload/") and name.count("/") >= 2})
    if apps != [APP]:
        problems.append(f"ipa: Payload/ must hold only {APP}, found {apps}")
    for name in names:
        if "__MACOSX" in name.split("/") or name.split("/")[-1].startswith("._"):
            problems.append(f"ipa: {name} is resource fork debris")
    return problems


def info_problems(info: dict, version: str, build: str) -> list[str]:
    problems = []
    expected = {
        "CFBundleIdentifier": BUNDLE_ID,
        "CFBundleShortVersionString": version,
        "CFBundleVersion": build,
        "MinimumOSVersion": MINIMUM_OS,
        "DTPlatformName": PLATFORM_NAME,
        "UIDeviceFamily": DEVICE_FAMILY,
    }
    for key, value in expected.items():
        if type(info.get(key)) is not type(value) or info.get(key) != value:
            problems.append(f"Info.plist: {key} must be {value!r}, found {info.get(key)!r}")
    if ENCRYPTION_KEY not in info:
        problems.append(f"Info.plist: {ENCRYPTION_KEY} is missing, it must be the boolean false")
    elif info[ENCRYPTION_KEY] is not False:
        problems.append(f"Info.plist: {ENCRYPTION_KEY} must be the boolean false, found {info[ENCRYPTION_KEY]!r}")
    icons = info.get("CFBundleIcons")
    primary = icons.get("CFBundlePrimaryIcon") if isinstance(icons, dict) else None
    if not isinstance(primary, dict) or primary.get("CFBundleIconName") != ICON:
        problems.append(f"Info.plist: CFBundleIcons does not name the {ICON} of the asset catalog")
    return problems


def content_problems(app: Path) -> list[str]:
    problems = []
    for directory, directories, files in os.walk(app, followlinks=False):
        for name in sorted(directories + files):
            if name.lower().endswith(".pem"):
                path = (Path(directory) / name).relative_to(app)
                problems.append(f"bundle: {path} is a certificate file; the Debug lab CA must never ship")
    for name in NESTED_CODE:
        if (app / name).exists():
            problems.append(f"bundle: {name}/ is not expected, the app links its code statically and signs no nested code")
    privacy = app / PRIVACY_MANIFEST
    if not privacy.is_file():
        problems.append(f"bundle: {PRIVACY_MANIFEST} is missing")
    elif entitlements.load(privacy).get("NSPrivacyTracking") is not False:
        problems.append(f"bundle: {PRIVACY_MANIFEST} must declare NSPrivacyTracking false")
    return problems


def asset_problems(assets: Path) -> list[str]:
    if not assets.is_file():
        return ["bundle: Assets.car is missing"]
    try:
        entries = json.loads(assets.read_text())
    except ValueError:
        return ["bundle: assetutil could not read Assets.car"]
    names = {entry.get("Name") for entry in entries if isinstance(entry, dict)} if isinstance(entries, list) else set()
    if ICON not in names:
        return [f"bundle: Assets.car holds no {ICON}"]
    return []


def symbol_problems(undefined: str) -> list[str]:
    found = sorted({line.strip() for line in undefined.splitlines() if line.strip().startswith(PRIVATE_SYMBOL)})
    if not found:
        return []
    return [
        f"binary: imports {', '.join(found)}; SCDynamicStore is not public API on iOS and the App Store refuses it. "
        "The core still links it through SRV lookup until slice I3c moves that to dnssd"
    ]


def signature_problems(facts: Path, signed: dict, profile: dict | None, team_id: str) -> list[str]:
    problems = []
    if signed.get(TASK_KEY) is True:
        problems.append("signed entitlements: get-task-allow is true, which is a development signature")
    problems.extend(entitlements.template_problems(signed, expected_entitlements(team_id), "signed entitlements"))
    if "Signature=adhoc" in (facts / "details.txt").read_text().splitlines():
        problems.append("signature: ad-hoc")
    if profile is None:
        return problems
    granted = profile.get("Entitlements") or {}
    for key in sorted(signed):
        if type(granted.get(key)) is not type(signed[key]) or granted.get(key) != signed[key]:
            problems.append(f"signed entitlements: the embedded profile does not grant {key} = {signed[key]!r}")
    leaf = facts / "certificate0"
    try:
        digests = _certificate_digests(profile)
    except ReleaseError as error:
        problems.append(f"embedded profile: {error}")
        return problems
    if not leaf.is_file():
        problems.append("signature: no signing certificate")
    elif hashlib.sha1(leaf.read_bytes()).hexdigest().upper() not in digests:
        problems.append("signature: the signing certificate is not one of the embedded profile's certificates")
    return problems


def app_problems(
    facts: Path,
    app: Path,
    team_id: str,
    version: str,
    build: str,
    now: datetime.datetime,
) -> list[str]:
    problems = []
    problems.extend(info_problems(entitlements.load(app / "Info.plist"), version, build))
    problems.extend(content_problems(app))
    problems.extend(asset_problems(facts / "assets.json"))
    profile = None
    if not (app / "embedded.mobileprovision").is_file():
        problems.append("bundle: embedded.mobileprovision is missing")
    else:
        try:
            loaded = entitlements.load(facts / "profile.plist")
            checked_profile_team(loaded, now, team_id)
        except (OSError, ValueError, ReleaseError) as error:
            problems.append(f"embedded profile: {error}")
        else:
            profile = loaded
    problems.extend(signature_problems(facts, entitlements.load(facts / "signed.plist"), profile, team_id))
    archs = (facts / "archs.txt").read_text().split()
    if archs != ARCHITECTURES:
        problems.append(f"binary: architectures {archs}, expected {ARCHITECTURES}")
    problems.extend(symbol_problems((facts / "undefined.txt").read_text()))
    return problems
