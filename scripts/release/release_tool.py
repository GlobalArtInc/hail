#!/usr/bin/env python3
from __future__ import annotations

import argparse
import datetime
import json
import os
import plistlib
import sys
from pathlib import Path

import artifacts
import entitlements
import ios
import mas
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
    entitlements.check_profile_certificate(entitlements.load(Path(args.plist)), args.sha1, args.kind, args.secret)


def command_mas_entitlements(args) -> None:
    if args.kind == "app":
        rendered = entitlements.render_mas(entitlements.load(entitlements.MAS_TEMPLATE), args.team_id)
    else:
        rendered = dict(entitlements.HELPER_EXPECTED)
    with open(args.out, "xb") as handle:
        plistlib.dump(rendered, handle)


def command_mas_profile(args) -> None:
    now = datetime.datetime.now(datetime.timezone.utc)
    team_id = entitlements.mas_profile_team(entitlements.load(Path(args.plist)), now)
    if team_id != args.team_id:
        raise ReleaseError(f"profile: team {team_id} is not APPLE_TEAM_ID {args.team_id}")
    print(team_id)


def command_mas_version(args) -> None:
    print(mas.store_version(artifacts.app_version()))


def command_build_number(args) -> None:
    print(mas.build_number(args.run_number, args.offset))


def command_check_upload(args) -> None:
    names = ("ASC_KEY_ID", "ASC_ISSUER_ID", "APPLE_APP_ID", "APPLE_BUNDLE_ID")
    problems = mas.upload_problems({name: os.environ.get(name, "") for name in names})
    if problems:
        raise ReleaseError("; ".join(problems))


def command_decode_api_key(args) -> None:
    mas.decode_api_key(Path(args.out_dir))


def command_scrub(args) -> None:
    sys.stdout.write(mas.scrub(sys.stdin.read(), args.names))


def command_testflight_plan(args) -> None:
    import testflight

    build, reason = testflight.plan(args.sha, args.event, args.repo, args.run_id)
    outputs = os.environ.get("GITHUB_OUTPUT")
    if outputs:
        with open(outputs, "a") as handle:
            handle.write(f"sha={args.sha}\nbuild={'true' if build else 'false'}\n")
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a") as handle:
            handle.write(f"TestFlight: {'building' if build else 'skipped'} {args.sha}: {reason}\n")
    print(f"{'build' if build else 'skip'}: {reason}")


def command_mas_verify(args) -> None:
    now = datetime.datetime.now(datetime.timezone.utc)
    problems = mas.app_problems(Path(args.facts), Path(args.app), args.team_id, args.version, args.build, now)
    for problem in problems:
        print(problem, file=sys.stderr)
    if problems:
        raise ReleaseError(f"{len(problems)} problem(s) in the store build")


def command_same_plist(args) -> None:
    if entitlements.load(Path(args.expected)) != entitlements.load(Path(args.actual)):
        raise ReleaseError(f"{args.actual} differs from {args.expected}")


def command_ios_profile(args) -> None:
    now = datetime.datetime.now(datetime.timezone.utc)
    print(ios.checked_profile_team(entitlements.load(Path(args.plist)), now, args.team_id))


def command_ios_identity(args) -> None:
    print(ios.choose_identity(Path(args.listing).read_text(), entitlements.load(Path(args.plist)), args.team_id))


def command_ios_entitlements(args) -> None:
    ios.write_entitlements(Path(args.out), entitlements.load(Path(args.plist)), args.team_id)


def command_ios_keychain(args) -> None:
    ios.fill_keychain(Path(args.keychain), [Path(path) for path in args.certificates])


def command_ios_ipa(args) -> None:
    problems = ios.ipa_problems(Path(args.ipa))
    for problem in problems:
        print(problem, file=sys.stderr)
    if problems:
        raise ReleaseError(f"{len(problems)} problem(s) in the layout of the .ipa")


def command_ios_verify(args) -> None:
    now = datetime.datetime.now(datetime.timezone.utc)
    problems = ios.app_problems(Path(args.facts), Path(args.app), args.team_id, args.version, args.build, now)
    for problem in problems:
        print(problem, file=sys.stderr)
    if problems:
        raise ReleaseError(f"{len(problems)} problem(s) in the iOS store build")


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
    sub.add_argument("--kind", default="Developer ID Application")
    sub.add_argument("--secret", default="MACOS_PROVISIONING_PROFILE")
    sub.set_defaults(run=command_profile_certificate)

    sub = commands.add_parser("mas-entitlements")
    sub.add_argument("kind", choices=("app", "helper"))
    sub.add_argument("out")
    sub.add_argument("--team-id")
    sub.set_defaults(run=command_mas_entitlements)

    sub = commands.add_parser("mas-profile")
    sub.add_argument("plist")
    sub.add_argument("--team-id", required=True)
    sub.set_defaults(run=command_mas_profile)

    commands.add_parser("mas-version").set_defaults(run=command_mas_version)

    sub = commands.add_parser("build-number")
    sub.add_argument("run_number")
    sub.add_argument("offset")
    sub.set_defaults(run=command_build_number)

    commands.add_parser("check-upload").set_defaults(run=command_check_upload)

    sub = commands.add_parser("decode-api-key")
    sub.add_argument("out_dir")
    sub.set_defaults(run=command_decode_api_key)

    sub = commands.add_parser("scrub")
    sub.add_argument("names", nargs="+")
    sub.set_defaults(run=command_scrub)

    sub = commands.add_parser("testflight-plan")
    sub.add_argument("--sha", required=True)
    sub.add_argument("--event", required=True)
    sub.add_argument("--repo", required=True)
    sub.add_argument("--run-id", required=True, type=int)
    sub.set_defaults(run=command_testflight_plan)

    sub = commands.add_parser("mas-verify")
    sub.add_argument("facts")
    sub.add_argument("app")
    sub.add_argument("--team-id", required=True)
    sub.add_argument("--version", required=True)
    sub.add_argument("--build", required=True)
    sub.set_defaults(run=command_mas_verify)

    sub = commands.add_parser("same-plist")
    sub.add_argument("expected")
    sub.add_argument("actual")
    sub.set_defaults(run=command_same_plist)

    sub = commands.add_parser("ios-profile")
    sub.add_argument("plist")
    sub.add_argument("--team-id", required=True)
    sub.set_defaults(run=command_ios_profile)

    sub = commands.add_parser("ios-identity")
    sub.add_argument("listing")
    sub.add_argument("plist")
    sub.add_argument("--team-id", required=True)
    sub.set_defaults(run=command_ios_identity)

    sub = commands.add_parser("ios-entitlements")
    sub.add_argument("out")
    sub.add_argument("plist")
    sub.add_argument("--team-id", required=True)
    sub.set_defaults(run=command_ios_entitlements)

    sub = commands.add_parser("ios-keychain")
    sub.add_argument("keychain")
    sub.add_argument("certificates", nargs="+")
    sub.set_defaults(run=command_ios_keychain)

    sub = commands.add_parser("ios-ipa")
    sub.add_argument("ipa")
    sub.set_defaults(run=command_ios_ipa)

    sub = commands.add_parser("ios-verify")
    sub.add_argument("facts")
    sub.add_argument("app")
    sub.add_argument("--team-id", required=True)
    sub.add_argument("--version", required=True)
    sub.add_argument("--build", required=True)
    sub.set_defaults(run=command_ios_verify)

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
