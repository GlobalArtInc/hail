#!/usr/bin/env python3
from __future__ import annotations

import argparse
import datetime
import json
import plistlib
import sys
from pathlib import Path

import artifacts
import entitlements
import preview
from entitlements import ReleaseError


def command_check(args) -> None:
    import checks

    problems = checks.all_problems()
    for problem in problems:
        print(problem, file=sys.stderr)
    if problems:
        raise ReleaseError(f"{len(problems)} problem(s) in the release configuration")
    print("release configuration: ok")


def command_decode_secret(args) -> None:
    artifacts.decode_secret(args.name, Path(args.out))


def command_entitlements(args) -> None:
    rendered = entitlements.render(entitlements.load(entitlements.TEMPLATE), args.mode, args.team_id)
    with open(args.out, "xb") as handle:
        plistlib.dump(rendered, handle)


def command_profile(args) -> None:
    profile = entitlements.load(Path(args.plist))
    now = datetime.datetime.now(datetime.timezone.utc)
    print(entitlements.profile_team(profile, now))


def command_profile_certificate(args) -> None:
    entitlements.check_profile_certificate(entitlements.load(Path(args.plist)), args.sha1)


def command_same_plist(args) -> None:
    if entitlements.load(Path(args.expected)) != entitlements.load(Path(args.actual)):
        raise ReleaseError(f"{args.actual} differs from {args.expected}")


def command_version(args) -> None:
    print(artifacts.app_version())


def command_preflight(args) -> None:
    print(artifacts.preflight(args.tag))


def command_minisign_files(args) -> None:
    out = Path(args.out_dir)
    pubkey = artifacts.public_key_text(artifacts.updater_pubkey())
    signature = Path(args.signature).read_text()
    decoded = artifacts.decode_base64(signature, "the updater signature")
    (out / "updater.pub").write_text(pubkey)
    (out / "updater.minisig").write_bytes(decoded)


def command_manifest(args) -> None:
    signature = Path(args.signature).read_text()
    now = datetime.datetime.now(datetime.timezone.utc)
    data = artifacts.manifest(args.version, signature, args.url, now)
    with open(args.out, "x") as handle:
        json.dump(data, handle, indent=2)
        handle.write("\n")


def command_build_kind(args) -> None:
    print(preview.build_kind(Path(args.app)))


def command_refuse_preview(args) -> None:
    preview.refuse_preview(Path(args.app))


def command_notary_status(args) -> None:
    with open(args.result) as handle:
        submission, status = artifacts.notary_status(json.load(handle))
    print(f"{submission} {status}")


def parser() -> argparse.ArgumentParser:
    root = argparse.ArgumentParser(prog="release_tool.py")
    commands = root.add_subparsers(dest="command", required=True)

    commands.add_parser("check").set_defaults(run=command_check)

    sub = commands.add_parser("decode-secret")
    sub.add_argument("name")
    sub.add_argument("out")
    sub.set_defaults(run=command_decode_secret)

    sub = commands.add_parser("entitlements")
    sub.add_argument("mode", choices=entitlements.MODES)
    sub.add_argument("out")
    sub.add_argument("--team-id")
    sub.set_defaults(run=command_entitlements)

    sub = commands.add_parser("profile")
    sub.add_argument("plist")
    sub.set_defaults(run=command_profile)

    sub = commands.add_parser("profile-certificate")
    sub.add_argument("plist")
    sub.add_argument("sha1")
    sub.set_defaults(run=command_profile_certificate)

    sub = commands.add_parser("same-plist")
    sub.add_argument("expected")
    sub.add_argument("actual")
    sub.set_defaults(run=command_same_plist)

    commands.add_parser("version").set_defaults(run=command_version)

    sub = commands.add_parser("preflight")
    sub.add_argument("tag")
    sub.set_defaults(run=command_preflight)

    sub = commands.add_parser("minisign-files")
    sub.add_argument("signature")
    sub.add_argument("out_dir")
    sub.set_defaults(run=command_minisign_files)

    sub = commands.add_parser("manifest")
    sub.add_argument("--version", required=True)
    sub.add_argument("--signature", required=True)
    sub.add_argument("--url", required=True)
    sub.add_argument("--out", required=True)
    sub.set_defaults(run=command_manifest)

    sub = commands.add_parser("build-kind")
    sub.add_argument("app")
    sub.set_defaults(run=command_build_kind)

    sub = commands.add_parser("refuse-preview")
    sub.add_argument("app")
    sub.set_defaults(run=command_refuse_preview)

    sub = commands.add_parser("notary-status")
    sub.add_argument("result")
    sub.set_defaults(run=command_notary_status)
    return root


def main(argv: list[str]) -> int:
    args = parser().parse_args(argv)
    try:
        args.run(args)
    except (ReleaseError, OSError, plistlib.InvalidFileException, ValueError) as error:
        print(f"release_tool {args.command}: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
