from __future__ import annotations

import base64
import binascii
import datetime
import json
import os
import re
import stat
from pathlib import Path

import entitlements
from entitlements import ROOT, ReleaseError

TAURI_DIR = ROOT / "apps" / "desktop" / "src-tauri"
OVERLAY = TAURI_DIR / "tauri.mas.conf.json"
OVERLAY_EXPECTED = {
    "bundle": {
        "category": "public.app-category.business",
        "macOS": {"entitlements": "macos/Hail.mas.entitlements"},
    },
    "plugins": {"updater": None},
}
CATEGORY = "public.app-category.business"
STORE_VERSION = re.compile(r"(?:0|[1-9]\d{0,3})(?:\.(?:0|[1-9]\d{0,3})){0,2}")
DIGITS = re.compile(r"\d{1,9}")
KEY_ID = re.compile(r"[A-Z0-9]{10}")
ISSUER_ID = re.compile(r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}")
APPLE_APP_ID = re.compile(r"[1-9]\d{5,14}")
ARCHITECTURES = {"arm64", "x86_64"}
UPDATER_MARKERS = (
    b"tauri-plugin-updater",
    b"tauri_plugin_updater",
    b"plugin:updater",
    b"updaterpubkey",
    b"latest.json",
    b"dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk",
)
ENCRYPTION_KEY = "ITSAppUsesNonExemptEncryption"
FORBIDDEN_INFO_KEYS = (
    "ITSEncryptionExportComplianceCode",
    "SUFeedURL",
    "SUPublicEDKey",
    "SUPublicDSAKeyFile",
)
PRIVATE_KEY_HEADER = b"-----BEGIN PRIVATE KEY-----"
APP_AUTHORITY = "Apple Distribution: "
INSTALLER_AUTHORITIES = ("3rd Party Mac Developer Installer: ", "Mac Installer Distribution: ")


def merged(base, patch):
    if not isinstance(patch, dict):
        return patch
    result = dict(base) if isinstance(base, dict) else {}
    for key, value in patch.items():
        if value is None:
            result.pop(key, None)
        else:
            result[key] = merged(result.get(key), value)
    return result


def overlay_problems(conf: dict, overlay: dict) -> list[str]:
    problems = []
    if overlay != OVERLAY_EXPECTED:
        problems.append("tauri.mas.conf.json: holds exactly the category, the store entitlements and no updater")
    store = merged(conf, overlay)
    if "updater" in store.get("plugins", {}):
        problems.append("tauri.mas.conf.json: the store build must not configure the updater")
    path = store.get("bundle", {}).get("macOS", {}).get("entitlements")
    if not isinstance(path, str) or (TAURI_DIR / path).resolve() != entitlements.MAS_TEMPLATE.resolve():
        problems.append("tauri.mas.conf.json: bundle.macOS.entitlements must name macos/Hail.mas.entitlements")
    return problems


def store_only_problems(files: dict[str, str]) -> list[str]:
    return [
        f"{name}: the encryption declaration belongs to the store build only, scripts/release/build-mas.sh adds it"
        for name, text in sorted(files.items())
        if ENCRYPTION_KEY in text
    ]


def store_version(version: str) -> str:
    if not STORE_VERSION.fullmatch(version):
        raise ReleaseError(f"the App Store takes one to three numbers as the version, not {version!r}")
    return version


def build_number(run_number: str, offset: str) -> str:
    offset = offset.strip() or "0"
    if not DIGITS.fullmatch(run_number) or not DIGITS.fullmatch(offset):
        raise ReleaseError("the run number and the build number offset must be whole numbers")
    number = int(run_number) + int(offset)
    if number < 1:
        raise ReleaseError("the build number must be positive")
    return str(number)


def upload_problems(names: dict) -> list[str]:
    problems = []
    for name, pattern in (
        ("ASC_KEY_ID", KEY_ID),
        ("ASC_ISSUER_ID", ISSUER_ID),
        ("APPLE_APP_ID", APPLE_APP_ID),
    ):
        if not pattern.fullmatch(names.get(name, "")):
            problems.append(f"{name} is malformed")
    if names.get("APPLE_BUNDLE_ID") != entitlements.BUNDLE_ID:
        problems.append(f"APPLE_BUNDLE_ID must be {entitlements.BUNDLE_ID}")
    return problems


def decode_api_key(out_dir: Path) -> Path:
    key_id = os.environ.get("ASC_KEY_ID", "")
    if not KEY_ID.fullmatch(key_id):
        raise ReleaseError("ASC_KEY_ID is malformed")
    value = os.environ.get("ASC_API_KEY_P8", "")
    try:
        data = base64.b64decode(re.sub(r"\s+", "", value), validate=True)
    except (binascii.Error, ValueError):
        raise ReleaseError("ASC_API_KEY_P8 is not valid base64") from None
    if not data.lstrip().startswith(PRIVATE_KEY_HEADER):
        raise ReleaseError("ASC_API_KEY_P8 is not an App Store Connect private key")
    os.mkdir(out_dir, 0o700)
    path = out_dir / f"AuthKey_{key_id}.p8"
    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    with os.fdopen(fd, "wb") as handle:
        handle.write(data)
    return path


def scrub(text: str, names: list[str]) -> str:
    for name in names:
        value = os.environ.get(name, "")
        if len(value) >= 4:
            text = text.replace(value, "***")
    return text


def info_problems(info: dict, version: str, build: str, minimum: str) -> list[str]:
    problems = []
    expected = {
        "CFBundleIdentifier": entitlements.BUNDLE_ID,
        "CFBundleShortVersionString": version,
        "CFBundleVersion": build,
        "LSMinimumSystemVersion": minimum,
        "LSApplicationCategoryType": CATEGORY,
    }
    for key, value in expected.items():
        if info.get(key) != value:
            problems.append(f"Info.plist: {key} must be {value!r}, found {info.get(key)!r}")
    if not isinstance(info.get("NSMicrophoneUsageDescription"), str):
        problems.append("Info.plist: NSMicrophoneUsageDescription is missing")
    if ENCRYPTION_KEY not in info:
        problems.append(f"Info.plist: {ENCRYPTION_KEY} is missing, it must be the boolean false")
    elif info[ENCRYPTION_KEY] is not False:
        problems.append(
            f"Info.plist: {ENCRYPTION_KEY} must be the boolean false, found {info[ENCRYPTION_KEY]!r}"
        )
    for key in FORBIDDEN_INFO_KEYS:
        if key in info:
            problems.append(f"Info.plist: {key} must not be set")
    for key in info:
        if "updater" in key.lower():
            problems.append(f"Info.plist: {key} configures an updater")
    return problems


def binary_problems(data: bytes) -> list[str]:
    return [
        f"binary: carries the updater marker {marker.decode()!r}"
        for marker in UPDATER_MARKERS
        if marker in data
    ]


def details_problems(details: str, team_id: str) -> list[str]:
    problems = []
    lines = details.splitlines()
    if f"TeamIdentifier={team_id}" not in lines:
        problems.append(f"signature: the team is not {team_id}")
    if not any(line.startswith("Authority=" + APP_AUTHORITY) for line in lines):
        problems.append("signature: not signed by an Apple Distribution certificate")
    if "Signature=adhoc" in lines:
        problems.append("signature: ad-hoc")
    return problems


def architecture_problems(archs: str) -> list[str]:
    found = set(archs.split())
    if found != ARCHITECTURES:
        return [f"binary: architectures {sorted(found)}, expected {sorted(ARCHITECTURES)}"]
    return []


def _unreadable(path: Path) -> str | None:
    mode = os.lstat(path).st_mode
    if stat.S_ISLNK(mode):
        return None
    wanted = 0o555 if stat.S_ISDIR(mode) or mode & stat.S_IXUSR else 0o444
    if mode & wanted != wanted:
        return f"bundle: {path} has mode {stat.filemode(mode)}, everyone must be able to read it"
    return None


def mode_problems(app: Path) -> list[str]:
    paths = [app]
    for directory, directories, files in os.walk(app, followlinks=False):
        paths.extend(Path(directory) / name for name in sorted(directories + files))
    return [problem for problem in map(_unreadable, paths) if problem]


def app_problems(
    facts: Path,
    app: Path,
    team_id: str,
    version: str,
    build: str,
    now: datetime.datetime,
) -> list[str]:
    problems = []
    signed = entitlements.load(facts / "signed.plist")
    problems.extend(
        entitlements.template_problems(
            signed,
            entitlements.render_mas(entitlements.load(entitlements.MAS_TEMPLATE), team_id),
            "signed entitlements",
        )
    )
    for helper in sorted(facts.glob("helper-*.plist")):
        problems.extend(
            entitlements.template_problems(
                entitlements.load(helper), entitlements.HELPER_EXPECTED, f"{helper.name} entitlements"
            )
        )
    problems.extend(details_problems((facts / "details.txt").read_text(), team_id))
    if not (app / "Contents" / "embedded.provisionprofile").is_file():
        problems.append("bundle: Contents/embedded.provisionprofile is missing")
    else:
        try:
            profile_team = entitlements.mas_profile_team(entitlements.load(facts / "profile.plist"), now)
        except (OSError, ValueError, ReleaseError) as error:
            problems.append(f"embedded profile: {error}")
        else:
            if profile_team != team_id:
                problems.append(f"embedded profile: team {profile_team} differs from the signature team {team_id}")
    conf = json.loads((TAURI_DIR / "tauri.conf.json").read_text())
    minimum = conf["bundle"]["macOS"]["minimumSystemVersion"]
    problems.extend(info_problems(entitlements.load(app / "Contents" / "Info.plist"), version, build, minimum))
    problems.extend(architecture_problems((facts / "archs.txt").read_text()))
    problems.extend(mode_problems(app))
    for binary in sorted((app / "Contents" / "MacOS").iterdir()):
        problems.extend(binary_problems(binary.read_bytes()))
    return problems
