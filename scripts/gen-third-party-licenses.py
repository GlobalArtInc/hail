#!/usr/bin/env python3
import argparse
import difflib
import json
import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path

import third_party_crates

ROOT = Path(__file__).resolve().parent.parent
THIRD_PARTY = ROOT / "third_party"
SOURCES = THIRD_PARTY / "sources.tsv"
EMBEDDED = THIRD_PARTY / "embedded.tsv"
COMMENT_PREFIX = re.compile(r"^\s*(/?\*+|#)\s*")
FALLBACKS = ROOT / "third_party" / "license-fallbacks.tsv"
TEXT_FILE = re.compile(r"^(LICENSE|LICENCE|COPYING|NOTICE|UNLICENSE|COPYRIGHT)", re.IGNORECASE)
SKIPPED_SUFFIXES = (".rs", ".toml", ".json", ".yml", ".yaml", ".sh", ".py")
FENCE_RUN = re.compile(r"~{4,}")
PINNED_SOURCE = re.compile(r"^https://\S+/[0-9a-f]{40}/\S+$")

PROFILES = {
    "server": {
        "output": "THIRD_PARTY_LICENSES_SERVER.md",
        "title": "Third-party licences of the Hail server image",
        "scope": (
            "the `hail-server` binary as built into the container image "
            "(`--features console-embed`, target `x86_64-unknown-linux-gnu`) and the "
            "administrator console bundle embedded in it"
        ),
        "manifest": "crates/hail-server/Cargo.toml",
        "package": "hail-server",
        "features": ["console-embed"],
        "platforms": ["x86_64-unknown-linux-gnu"],
        "npm": "console",
        "native": False,
        "native_texts": False,
    },
    "desktop": {
        "output": "THIRD_PARTY_LICENSES_DESKTOP.md",
        "title": "Third-party licences of the Hail desktop app",
        "scope": (
            "the Rust crates of `apps/desktop/src-tauri` (targets `aarch64-apple-darwin` "
            "and `x86_64-apple-darwin`) and the npm packages of the desktop frontend"
        ),
        "manifest": "apps/desktop/src-tauri/Cargo.toml",
        "package": "hail-desktop",
        "features": [],
        "platforms": ["aarch64-apple-darwin", "x86_64-apple-darwin"],
        "npm": "apps/desktop",
        "native": True,
        "native_texts": False,
    },
    "ios": {
        "output": "THIRD_PARTY_LICENSES_IOS.md",
        "title": "Third-party licences of the Hail iPhone app",
        "scope": (
            "the Rust crates of `crates/hail-ffi` (target `aarch64-apple-ios`) and the native "
            "components statically linked into the iOS core"
        ),
        "manifest": "crates/hail-ffi/Cargo.toml",
        "package": "hail-ffi",
        "features": [],
        "platforms": ["aarch64-apple-ios"],
        "npm": None,
        "native": False,
        "native_texts": True,
    },
}


class Failure(Exception):
    pass


def run(command, cwd):
    result = subprocess.run(
        command, cwd=cwd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True
    )
    if result.returncode != 0:
        raise Failure(f"{' '.join(command)} failed in {cwd}:\n{result.stderr.strip()}")
    return result.stdout


def clean_authors(values):
    names = []
    for value in values:
        name = re.sub(r"\s*<[^>]*>", "", str(value)).strip()
        if name and name not in names:
            names.append(name)
    return ", ".join(names)


def read_text(path):
    raw = path.read_bytes()
    try:
        text = raw.decode("utf-8")
    except UnicodeDecodeError as error:
        raise Failure(f"{path} is not UTF-8: {error}")
    if "\x00" in text:
        raise Failure(f"{path} contains a NUL byte")
    text = text.lstrip("﻿").replace("\r\n", "\n").replace("\r", "\n")
    lines = [line.rstrip() for line in text.split("\n")]
    return "\n".join(lines).strip("\n")


def text_files(directory):
    found = []
    for entry in sorted(os.scandir(directory), key=lambda item: item.name):
        if not TEXT_FILE.match(entry.name):
            continue
        if entry.is_dir(follow_symlinks=False):
            for folder, _, names in sorted(os.walk(entry.path)):
                found += [Path(folder) / name for name in sorted(names) if not skipped(name)]
        elif entry.is_file(follow_symlinks=True) and not skipped(entry.name):
            found.append(Path(entry.path))
    return found


def skipped(name):
    return name.lower().endswith(SKIPPED_SUFFIXES)


def load_fallbacks(path=FALLBACKS):
    table = {}
    lines = path.read_text().splitlines() if path.exists() else []
    for number, line in enumerate(lines, 1):
        fields = line.split("\t")
        if number == 1:
            continue
        if len(fields) != 3 or not all(fields):
            raise Failure(f"{path.name}: line {number} needs name, file and source")
        if not PINNED_SOURCE.match(fields[2]):
            raise Failure(f"{path.name}: line {number} must name its source at a commit, not a branch: {fields[2]}")
        table.setdefault(fields[0], []).append(ROOT / "third_party" / "license-texts" / fields[1])
    return table


def rust_packages(profile):
    manifest = ROOT / profile["manifest"]
    metadata = json.loads(
        run(
            [
                "cargo",
                "metadata",
                "--format-version",
                "1",
                "--locked",
                "--all-features",
                "--manifest-path",
                str(manifest),
            ],
            ROOT,
        )
    )
    by_id = {}
    for package in metadata["packages"]:
        key = (package["name"], package["version"])
        if key in by_id:
            raise Failure(f"{package['name']} {package['version']} comes from more than one source")
        by_id[key] = package
    try:
        identifiers = third_party_crates.crate_ids(
            manifest, profile["package"], profile["features"], profile["platforms"], ROOT
        )
    except third_party_crates.GraphFailure as failure:
        raise Failure(str(failure))
    found = []
    for key in sorted(identifiers):
        package = by_id.get(key)
        if package is None:
            raise Failure(f"cargo tree lists {key[0]} {key[1]}, which cargo metadata does not know")
        if package["source"] is None:
            continue
        if not package["source"].startswith("registry+"):
            raise Failure(f"{package['name']} {package['version']} has source {package['source']}")
        found.append(
            {
                "kind": "crate",
                "name": package["name"],
                "version": package["version"],
                "authors": clean_authors(package.get("authors") or []),
                "declared": package.get("license") or "see licence files",
                "directory": Path(package["manifest_path"]).parent,
            }
        )
    return found


def tsv_rows(path, columns):
    rows = []
    lines = path.read_text(encoding="utf-8").splitlines()
    for number, line in enumerate(lines, 1):
        fields = line.split("\t")
        if number == 1:
            if fields[: len(columns)] != columns:
                raise Failure(f"{path.name}: the header must start with {', '.join(columns)}")
            continue
        if len(fields) < len(columns) or not all(fields[: len(columns)]):
            raise Failure(f"{path.name}: line {number} needs {', '.join(columns)}")
        rows.append(dict(zip(columns, fields)))
    return rows


def native_packages(sources=SOURCES, embedded=EMBEDDED, base=THIRD_PARTY):
    components = tsv_rows(
        sources, ["name", "kind", "version", "commit", "url", "sha256", "spdx", "license_file"]
    )
    found = []
    versions = {}
    for row in components:
        versions[row["name"]] = row["version"]
        name = Path(row["license_file"]).name if row["kind"] == "crate" else row["license_file"]
        found.append(
            {
                "kind": "native",
                "name": row["name"],
                "version": row["version"],
                "authors": "",
                "declared": row["spdx"],
                "files": [base / row["name"] / name],
            }
        )
    for row in tsv_rows(embedded, ["path", "linked", "spdx", "first_line", "last_line"]):
        if row["linked"] != "yes":
            continue
        component = row["path"].split("/")[0]
        if component not in versions:
            raise Failure(f"{embedded.name}: {row['path']} belongs to no component of {sources.name}")
        found.append(
            {
                "kind": "native",
                "name": row["path"],
                "version": versions[component],
                "authors": "",
                "declared": row["spdx"],
                "source": base / row["path"],
                "lines": (int(row["first_line"]), int(row["last_line"])),
            }
        )
    return found


def embedded_notice(path, first, last):
    if not path.is_file():
        raise Failure(f"{path} is missing")
    lines = read_text(path).split("\n")[first - 1 : last]
    return "\n".join(COMMENT_PREFIX.sub("", line).rstrip() for line in lines).strip("\n")


def npm_authors(directory):
    manifest = json.loads((directory / "package.json").read_text())
    values = []
    author = manifest.get("author")
    if isinstance(author, dict):
        values.append(author.get("name", ""))
    elif author:
        values.append(author)
    return clean_authors(values)


def npm_packages(profile):
    directory = ROOT / profile["npm"]
    report = json.loads(run(["pnpm", "licenses", "list", "--prod", "--json"], directory))
    found = []
    for declared, packages in report.items():
        for package in packages:
            versions = package["versions"]
            paths = package["paths"]
            if len(versions) != len(paths):
                raise Failure(f"{package['name']}: pnpm reports different counts of versions and paths")
            for version, path in zip(versions, paths):
                found.append(
                    {
                        "kind": "npm",
                        "name": package["name"],
                        "version": version,
                        "authors": npm_authors(Path(path)),
                        "declared": declared,
                        "directory": Path(path),
                    }
                )
    return found


def attach_texts(packages, fallbacks, used):
    missing = []
    for package in packages:
        if "source" in package:
            first, last = package["lines"]
            package["texts"] = [embedded_notice(package["source"], first, last)]
            if package["texts"] == [""]:
                raise Failure(f"{package['name']} has an empty notice")
            continue
        if package["kind"] == "native":
            absent = [str(path) for path in package["files"] if not path.is_file()]
            if absent:
                raise Failure(f"licence file {', '.join(absent)} of {package['name']} is missing")
            files = package["files"]
        else:
            files = text_files(package["directory"])
        if package["kind"] == "crate" and package["name"] in fallbacks:
            if files:
                raise Failure(
                    f"{package['name']} ships licence files; remove it from {FALLBACKS.name}"
                )
            files = fallbacks[package["name"]]
            used.add(package["name"])
        if not files:
            missing.append(f"{package['kind']} {package['name']} {package['version']}")
            continue
        package["texts"] = sorted({read_text(path) for path in files})
        if any(text == "" for text in package["texts"]):
            raise Failure(f"{package['name']} {package['version']} has an empty licence file")
    if missing:
        raise Failure(
            "no licence file for: " + ", ".join(sorted(missing)) + f"; add a text to {FALLBACKS.name}"
        )


def fence_for(text):
    longest = max((len(run_) for run_ in FENCE_RUN.findall(text)), default=0)
    return "~" * max(4, longest + 1)


def contents(profile, crates, npm, native):
    if profile["native_texts"]:
        return f"{len(crates)} Rust crates, {len(native)} native entries"
    return f"{len(crates)} Rust crates, {len(npm)} npm packages"


def render(profile, fallbacks, used):
    crates = rust_packages(profile)
    npm = npm_packages(profile) if profile["npm"] else []
    native = native_packages() if profile["native_texts"] else []
    packages = crates + npm + native
    attach_texts(packages, fallbacks, used)
    groups = {}
    for package in packages:
        for text in package["texts"]:
            groups.setdefault(text, []).append(package)
    lines = [f"# {profile['title']}", ""]
    lines += [
        "This file is generated by `scripts/gen-third-party-licenses.py`; do not edit it by hand.",
        f"It reproduces the licence and notice files of the third-party packages in {profile['scope']}.",
    ]
    if profile["npm"]:
        lines += [
            "The Rust crates are those `cargo tree --edges normal` lists for this package alone, with the features",
            "and targets above and the build host taken to be the target, as locked in `Cargo.lock`; the npm",
            "packages are the production packages in `pnpm-lock.yaml`. Development dependencies and the",
            "dependencies of build scripts are left out; procedural macros and their dependencies, which run only",
            "while building, are included.",
        ]
    else:
        lines += [
            "The Rust crates are those `cargo tree --edges normal` lists for this package alone, with the target",
            "above and the build host taken to be the target, as locked in `Cargo.lock`. Development dependencies",
            "and the dependencies of build scripts are left out; procedural macros and their dependencies, which",
            "run only while building, are included.",
        ]
    if profile["native_texts"]:
        lines += [
            "The native components are those of `third_party/sources.tsv`, with their licence files, and the",
            "linked files of `third_party/embedded.tsv` that carry a notice of their own.",
        ]
    if profile["native"]:
        lines += [
            "The native components linked by `hail-core` (baresip, libre, Opus, libg722, OpenSSL) are",
            "listed in `THIRD_PARTY_NOTICES.md`.",
        ]
    lines += [
        "",
        f"Contents: {contents(profile, crates, npm, native)}, {len(groups)} distinct licence texts.",
        "A package that ships several licence files appears under each of them.",
    ]
    ordered = sorted(groups)
    for index, text in enumerate(ordered, 1):
        members = sorted(groups[text], key=lambda item: (item["kind"], item["name"], item["version"]))
        declared = sorted({member["declared"] for member in members})
        fence = fence_for(text)
        lines += ["", f"## Licence text {index}", ""]
        lines += [f"Declared as: {', '.join(declared)}", "", "Packages:", ""]
        for member in members:
            entry = f"- {member['kind']} {member['name']} {member['version']}"
            if member["authors"]:
                entry += f"; authors: {member['authors']}"
            lines.append(entry)
        lines += ["", f"{fence} text", text, fence]
    return "\n".join(lines) + "\n"


def write_atomically(path, content):
    handle, temporary = tempfile.mkstemp(dir=path.parent, prefix=path.name + ".")
    try:
        with os.fdopen(handle, "w", encoding="utf-8", newline="\n") as stream:
            stream.write(content)
        os.replace(temporary, path)
    except BaseException:
        if os.path.exists(temporary):
            os.unlink(temporary)
        raise


def main():
    parser = argparse.ArgumentParser(description="Generate the third-party licence files.")
    parser.add_argument("--check", action="store_true", help="fail if a file is out of date")
    parser.add_argument("profiles", nargs="*", metavar="{" + ",".join(sorted(PROFILES)) + "}")
    arguments = parser.parse_args()
    unknown = [name for name in arguments.profiles if name not in PROFILES]
    if unknown:
        parser.error(f"unknown profile: {', '.join(unknown)}")
    selected = arguments.profiles or sorted(PROFILES)
    stale = False
    fallbacks = load_fallbacks()
    used = set()
    for name in selected:
        profile = PROFILES[name]
        output = ROOT / profile["output"]
        content = render(profile, fallbacks, used)
        if not arguments.check:
            write_atomically(output, content)
            continue
        current = output.read_text(encoding="utf-8") if output.exists() else ""
        if current != content:
            stale = True
            print(
                f"{profile['output']} is out of date; run scripts/gen-third-party-licenses.py {name}",
                file=sys.stderr,
            )
            diff = difflib.unified_diff(
                current.splitlines(), content.splitlines(), "committed", "generated", lineterm="", n=0
            )
            for number, line in enumerate(diff):
                if number >= 40:
                    print("...", file=sys.stderr)
                    break
                print(line, file=sys.stderr)
    unused = sorted(set(fallbacks) - used)
    if unused and selected == sorted(PROFILES):
        raise Failure(f"{FALLBACKS.name} lists packages that are not in any build: {', '.join(unused)}")
    if stale:
        sys.exit(1)


if __name__ == "__main__":
    try:
        main()
    except Failure as failure:
        print(failure, file=sys.stderr)
        sys.exit(1)
