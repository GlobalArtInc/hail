from __future__ import annotations

import re

ENV_DUMP = re.compile(
    r"\bprintenv\b|\benv\b|\bdeclare\b|\btypeset\b|\bcompgen\b|\bps\b|\benviron\b|getenv|process\.env|\bENV\b"
    r"|\bexport\s*(?:-p\b|$|[;&|)])|(?:^|[;&|(]|\bthen|\bdo|\belse)\s*set\s*(?:$|[;&|)])"
)
DECODE = re.compile(r"release_tool\.py\"?\s+(?:decode-secret\s+([A-Z0-9_]+)|decode-api-key)\s+(\S+)")
DECODED_PLACE = re.compile(r"\$(?:work|dir)/[A-Za-z0-9_.-]+")
CONTENT_READER = re.compile(
    r"\b(?:cat|tee|base64|xxd|od|hexdump|openssl|strings|head|tail|less|more|dd|grep|sed|awk|cut|tr"
    r"|cp|mv|ditto|ln|tar|zip|curl|scp|rsync|python3?|perl|ruby|node)\b|<"
)
REFUSE_PREVIEW = 'python3 "$here/release_tool.py" refuse-preview'
REQUIRED = {
    "verify.sh": (
        None,
        (
            'if [ "$mode" = release ]; then',
            f'  {REFUSE_PREVIEW} "$app"',
            'codesign --verify --deep --strict --verbose=2 "$app"',
            'hdiutil verify "$dmg"',
            'pkgutil --expand "$pkg" "$work/expanded"',
        ),
    ),
    "verify.sh release": (
        "release",
        (
            '    spctl --assess --type execute --verbose=4 "$app"',
            '    xcrun stapler validate "$app"',
            '    codesign --verify --strict --verbose=2 "$dmg"',
            '    spctl --assess --type open --context context:primary-signature --verbose=4 "$dmg"',
            '    xcrun stapler validate "$dmg"',
            '    pkgutil --check-signature "$pkg"',
            '    spctl --assess --type install --verbose=4 "$pkg"',
            '    xcrun stapler validate "$pkg"',
        ),
    ),
    "sign-app.sh release": (
        "release",
        (
            f'    {REFUSE_PREVIEW} "$app"',
            '    codesign --force --options runtime --timestamp --entitlements "$work/entitlements.plist" \\',
        ),
    ),
    "sign-app.sh": (
        None,
        (
            'codesign --verify --deep --strict --verbose=2 "$app"',
            'python3 "$here/release_tool.py" same-plist "$work/entitlements.plist" "$work/signed.plist"',
            "if ! grep -Eq '^CodeDirectory .*flags=0x[0-9a-f]+\\([a-z,-]*runtime' \"$work/details.txt\"; then",
            '  || ! cmp -s "$HAIL_PROFILE" "$app/Contents/embedded.provisionprofile"; then',
        ),
    ),
    "notarize.sh": (
        None,
        (
            f'    {REFUSE_PREVIEW} "$file"',
            'python3 "$here/release_tool.py" decode-secret NOTARY_API_KEY_P8 "$work/key.p8"',
            'xcrun stapler staple "$file"',
            'xcrun stapler validate "$file"',
        ),
    ),
    "installers.sh release": (
        "release",
        (f'    {REFUSE_PREVIEW} "$app"',),
    ),
    "updater.sh": (
        None,
        (
            f'{REFUSE_PREVIEW} "$app"',
            '(cd "$root/apps/desktop" && pnpm tauri signer sign --app-version "$version" "$archive" > /dev/null)',
            'python3 "$here/release_tool.py" minisign-files "$archive.sig" "$work"',
            'minisign -V -q -p "$work/updater.pub" -x "$work/updater.minisig" -m "$archive"',
            'python3 "$here/release_tool.py" manifest --version "$version" --signature "$archive.sig" \\',
        ),
    ),
    "build-mas.sh": (
        None,
        (
            "printf '{\"bundle\":{\"macOS\":{\"bundleVersion\":\"%s\"}}}\\n' \"$build\" > \"$work/build.json\"",
            '(cd "$root/apps/desktop" && pnpm tauri build --ci --no-sign --bundles app --target "$target" --features mas \\',
            '  --config "$tauri_dir/tauri.mas.conf.json" --config "$work/build.json")',
            'ditto "$app" "$out/Hail.app"',
            'plutil -insert ITSAppUsesNonExemptEncryption -bool NO "$info"',
            'if [ "$(plutil -extract ITSAppUsesNonExemptEncryption raw "$info")" != false ]; then',
        ),
    ),
    "sign-mas.sh": (
        None,
        (
            f'{REFUSE_PREVIEW} "$app"',
            'if [ "${GITHUB_ACTIONS:-}" = true ] && [ "${RUNNER_ENVIRONMENT:-}" = github-hosted ]; then',
            '  if [ -n "$listed" ]; then',
            '    security list-keychains -d user -s ${previous[@]+"${previous[@]}"} || restored=""',
            '    if [ "$(read_search_list)" != "$searched" ]; then',
            '    HOME="$home" security delete-keychain "$keychain" || echo "sign-mas: could not delete $keychain" >&2',
            '  if [ -z "$restored" ]; then',
            'mkdir -m 700 "$dir"',
            "trap cleanup EXIT",
            '  curl -fsSL --proto \'=https\' --tlsv1.2 --retry 3 -o "$certificate" "$url"',
            '  printf \'%s  %s\\n\' "${entry##* }" "$certificate" | shasum -a 256 -c -',
            '  echo "::add-mask::$password"',
            'mkdir -m 700 "$home"',
            'printf \'create-keychain -p "%s" "%s"\\n\' "$password" "$keychain" | HOME="$home" security -i',
            'chmod 600 "$keychain"',
            'if [ "$(read_search_list)" != "$searched" ] || [ "$(read_default_keychain)" != "$default_keychain" ]; then',
            'security set-keychain-settings -lut 900 "$keychain"',
            'security import "$dir/app.p12" -k "$keychain" -f pkcs12 -P "$MAS_CERT_PASSWORD" -T /usr/bin/codesign',
            'security import "$dir/installer.p12" -k "$keychain" -f pkcs12 -P "$MAS_CERT_PASSWORD" -T /usr/bin/productbuild',
            "unset password",
            'if [ -n "$hosted" ]; then',
            '  security list-keychains -d user -s "$keychain" ${previous[@]+"${previous[@]}"}',
            'python3 "$here/release_tool.py" profile-certificate "$dir/profile.plist" "${signer%% *}" \\',
            'cp "$profile" "$app/Contents/embedded.provisionprofile"',
            'chmod 644 "$app/Contents/embedded.provisionprofile"',
            '  codesign --force --options runtime --timestamp --entitlements "$dir/helper.entitlements" \\',
            '    --keychain "$keychain" --sign "${signer%% *}" "$helper"',
            'codesign --force --options runtime --timestamp --entitlements "$dir/app.entitlements" \\',
            '  --keychain "$keychain" --sign "${signer%% *}" "$app"',
            'codesign --verify --deep --strict --verbose=2 "$app"',
            'python3 "$here/release_tool.py" same-plist "$dir/app.entitlements" "$dir/signed.plist"',
            'productbuild --component "$app" /Applications --timestamp --keychain "$keychain" \\',
            'pkgutil --check-signature "$dir/Hail.pkg"',
        ),
    ),
    "verify-mas.sh": (
        None,
        (
            f'{REFUSE_PREVIEW} "$app"',
            'codesign --verify --deep --strict --verbose=2 "$app"',
            'lipo -archs "$main" > "$work/archs.txt"',
            'python3 "$here/release_tool.py" mas-verify "$work" "$app" --team-id "$APPLE_TEAM_ID" --version "$version" --build "$build"',
            'pkgutil --check-signature "$pkg" > "$work/pkg-signature.txt"',
        ),
    ),
    "upload-testflight.sh": (
        None,
        (
            'mkdir -m 700 "$dir"',
            "trap 'rm -rf \"$dir\"' EXIT",
            "umask 077",
            "altool validate --validate-app -f \"$pkg\" -t macos",
        ),
    ),
    "upload-testflight.sh dry-run": (
        "dry-run",
        ('    echo "upload-testflight: dry run, $(basename "$pkg") validated and not uploaded"',),
    ),
    "mas-cleanup.sh": (
        None,
        (
            'if [ -e "$keychain" ]; then',
            '    security delete-keychain "$keychain" || echo "mas-cleanup: security could not delete $keychain" >&2',
            '    HOME="$home" security delete-keychain "$keychain" || echo "mas-cleanup: security could not delete $keychain" >&2',
            'rm -rf "$signing" "$upload"',
            'if security list-keychains -d user | grep -qF "$keychain"; then',
        ),
    ),
    "signing-cleanup.sh": (
        None,
        (
            'if [ -e "$keychain" ]; then',
            '  security delete-keychain "$keychain"',
            'rm -rf "$dir"',
            'if security list-keychains -d user | grep -qF "$keychain"; then',
        ),
    ),
}


SEARCH_LIST_WRITE = re.compile(r"\bsecurity\s+(?:list-keychains|default-keychain|login-keychain)\b.*\s-s\b")
HOSTED_SWITCH = re.compile(r"^\s*(?:hosted|listed)=(?!\"\"$)")
HOSTED_TEST = 'if [ "${GITHUB_ACTIONS:-}" = true ] && [ "${RUNNER_ENVIRONMENT:-}" = github-hosted ]; then'
HOSTED_ONLY_LINES = {
    "sign-mas.sh": (
        (HOSTED_TEST, "  hosted=1"),
        ('if [ -n "$hosted" ]; then', "  listed=1"),
        ("  listed=1", '  security list-keychains -d user -s "$keychain" ${previous[@]+"${previous[@]}"}'),
        ('  if [ -n "$listed" ]; then', '    security list-keychains -d user -s ${previous[@]+"${previous[@]}"} || restored=""'),
    ),
    "mas-cleanup.sh": (
        (
            f"  {HOSTED_TEST}",
            '    security delete-keychain "$keychain" || echo "mas-cleanup: security could not delete $keychain" >&2',
        ),
    ),
    "signing-setup.sh": ((None, 'security list-keychains -d user -s "${searched[@]}"'),),
}
KEYCHAIN_FILE = re.compile(r"\b(?:create|delete)-keychain\b")
OWN_HOME = 'HOME="$home" security'
KEYCHAIN_PASSWORD_USE = re.compile(
    r"printf '[a-z-]+ [^']*-[pk] \"%s\" \"%s\"\\n' \"\$password\" \"\$keychain\"\s*\\?\n?\s*"
    r"\|\s*(?:HOME=\"\$home\" )?security -i(?: > /dev/null)?"
)
KEYCHAIN_PASSWORD_LINES = ('password="$(openssl rand -hex 32)"', '  echo "::add-mask::$password"', "unset password")


def _hosted_only(name: str, lines: list[str], index: int) -> bool:
    for before, line in HOSTED_ONLY_LINES.get(name, ()):
        if lines[index] == line and (before is None or (index > 0 and lines[index - 1] == before)):
            return True
    return False


def keychain_problems(scripts: dict[str, str]) -> list[str]:
    found = []
    for name, body in sorted(scripts.items()):
        lines = body.splitlines()
        for index, line in enumerate(lines):
            where = f"scripts/release/{name}:{index + 1}"
            if (SEARCH_LIST_WRITE.search(line) or HOSTED_SWITCH.search(line)) and not _hosted_only(name, lines, index):
                found.append(
                    f"{where}: the keychain search list and the default keychain are changed only on a"
                    " GitHub-hosted runner, never on the self-hosted Mac mini"
                )
            if (
                name in ("sign-mas.sh", "mas-cleanup.sh")
                and KEYCHAIN_FILE.search(line)
                and OWN_HOME not in line
                and not _hosted_only(name, lines, index)
            ):
                found.append(f"{where}: the temporary keychain is created and deleted with HOME set to $home")
    body = scripts.get("sign-mas.sh", "")
    rest = KEYCHAIN_PASSWORD_USE.sub("", body)
    for number, line in enumerate(rest.splitlines(), start=1):
        if "$password" in line and line not in KEYCHAIN_PASSWORD_LINES:
            found.append(
                f"scripts/release/sign-mas.sh: {line.strip()}: the keychain password reaches security"
                " only on its standard input"
            )
    if len(KEYCHAIN_PASSWORD_USE.findall(body)) != 3:
        found.append("scripts/release/sign-mas.sh: the keychain is created, unlocked and opened to codesign through security -i")
    return found


def env_dump_problems(where: str, lines: list[tuple[int, str]]) -> list[str]:
    found = []
    for number, line in lines:
        if number == 1 and line.startswith("#!"):
            continue
        if ENV_DUMP.search(line):
            found.append(f"{where}:{number}: reads the whole environment, which holds the secrets")
    return found


def _normal(text: str) -> str:
    return re.sub(r"\$\{(\w+)\}", r"$\1", text.replace('"', "").replace("'", ""))


def decoded_file_problems(where: str, lines: list[tuple[int, str]]) -> list[str]:
    found = []
    decoded = []
    for number, line in lines:
        for _, out in DECODE.findall(line):
            place = _normal(out)
            if not DECODED_PLACE.fullmatch(place):
                found.append(f"{where}:{number}: a secret is decoded only into a file under $work or $dir")
            decoded.append(place)
    for number, line in lines:
        normal = _normal(line)
        if DECODE.search(line):
            continue
        for place in decoded:
            if place in normal and CONTENT_READER.search(normal):
                found.append(f"{where}:{number}: {place} holds a decoded secret and must not be read or copied")
    return found


def _branch(body: str, label: str) -> list[str]:
    lines = body.splitlines()
    try:
        start = lines.index(f"  {label})")
    except ValueError:
        return []
    branch = []
    for line in lines[start + 1 :]:
        if line == "    ;;":
            break
        branch.append(line)
    return branch


def required_line_problems(scripts: dict[str, str]) -> list[str]:
    found = []
    for key, (label, required) in REQUIRED.items():
        name = key.split()[0]
        body = scripts.get(name, "")
        lines = _branch(body, label) if label else body.splitlines()
        position = 0
        for line in required:
            try:
                position = lines.index(line, position) + 1
            except ValueError:
                where = f"the {label} branch of " if label else ""
                found.append(f"scripts/release/{name}: {where}must keep, in this order: {line.strip()}")
    return found
