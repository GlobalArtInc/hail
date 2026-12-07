from __future__ import annotations

import os
from pathlib import Path

from entitlements import ReleaseError

MARKER = b"dev.globalart.hail.build=preview-keychain"
FEATURE = "preview-keychain"
PREVIEW = "preview"
RELEASE = "release"
CHUNK = 1024 * 1024


def _holds_marker(path: Path) -> bool:
    tail = b""
    with open(path, "rb") as handle:
        while True:
            chunk = handle.read(CHUNK)
            if not chunk:
                return False
            if MARKER in tail + chunk:
                return True
            tail = chunk[-(len(MARKER) - 1) :]


def _bundle_files(contents: Path) -> list[Path]:
    files = []
    for directory, _, names in os.walk(contents, followlinks=False):
        files.extend(Path(directory) / name for name in sorted(names))
    return files


def build_kind(app: Path) -> str:
    contents = app / "Contents"
    executables = contents / "MacOS"
    if not executables.is_dir() or not any(path.is_file() for path in executables.iterdir()):
        raise ReleaseError(f"{app} has no executable in Contents/MacOS")
    if any(_holds_marker(path) for path in _bundle_files(contents)):
        return PREVIEW
    return RELEASE


def refuse_preview(app: Path) -> None:
    if build_kind(app) != RELEASE:
        raise ReleaseError(
            f"{app} is a preview build that keeps secrets in the login keychain ({FEATURE});"
            " it is never signed for release, notarised or published"
        )


def cargo_feature_problems(cargo_toml: str) -> list[str]:
    problems = []
    section = ""
    for number, line in enumerate(cargo_toml.splitlines(), start=1):
        stripped = line.strip()
        if stripped.startswith("[") and stripped.endswith("]") and "=" not in stripped:
            section = stripped
        if FEATURE not in line:
            continue
        if section != "[features]" or stripped != f"{FEATURE} = []":
            problems.append(
                f"apps/desktop/src-tauri/Cargo.toml:{number}: {FEATURE} is only declared, as {FEATURE} = [],"
                " and never turned on by default or by another feature"
            )
    return problems


def tauri_conf_problems(conf_text: str) -> list[str]:
    if FEATURE in conf_text:
        return [f"tauri.conf.json: must not mention {FEATURE}; a preview is built only by build-app.sh"]
    return []
