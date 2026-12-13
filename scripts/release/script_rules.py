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
            '    security delete-keychain "$keychain" || echo "sign-mas: could not delete $keychain" >&2',
            '  if [ -z "$restored" ]; then',
            'mkdir -m 700 "$dir"',
            "trap cleanup EXIT",
            '  curl -fsSL --proto \'=https\' --tlsv1.2 --retry 3 -o "$certificate" "$url"',
            '  printf \'%s  %s\\n\' "${entry##* }" "$certificate" | shasum -a 256 -c -',
            '  echo "::add-mask::$password"',
            "security create-keychain -p \"$password\" \"$keychain\"",
            "if read_search_list | grep -qxF \"$keychain\"; then",
            'security import "$dir/app.p12" -k "$keychain" -f pkcs12 -P "$MAS_CERT_PASSWORD" -T /usr/bin/codesign',
            'security import "$dir/installer.p12" -k "$keychain" -f pkcs12 -P "$MAS_CERT_PASSWORD" -T /usr/bin/productbuild',
            "unset password",
            'if [ -n "$hosted" ]; then',
            '  security list-keychains -d user -s "$keychain" ${previous[@]+"${previous[@]}"}',
            'python3 "$here/release_tool.py" profile-certificate "$dir/profile.plist" "${signer%% *}" \\',
            'cp "$profile" "$app/Contents/embedded.provisionprofile"',
            'chmod 644 "$app/Contents/embedded.provisionprofile"',
            '  codesign --force --options runtime --timestamp --entitlements "$dir/helper.entitlements" \\',
            'codesign --force --options runtime --timestamp --entitlements "$dir/app.entitlements" \\',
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
    "build-ios.sh": (
        None,
        (
            'if [ "$(python3 "$here/release_tool.py" build-number "$build" 0)" != "$build" ]; then',
            'xcodebuild build -project "$ios/Hail.xcodeproj" -scheme Hail -configuration Release \\',
            '  CODE_SIGNING_ALLOWED=NO MARKETING_VERSION="$version" CURRENT_PROJECT_VERSION="$build"',
        ),
    ),
    "sign-ios.sh": (
        None,
        (
            'if [ "${GITHUB_ACTIONS:-}" = true ] && [ "${RUNNER_ENVIRONMENT:-}" = github-hosted ]; then',
            'if ! before="$(user_keychains)"; then',
            'dir="$(mktemp -d "$RUNNER_TEMP/hail-ios-signing.XXXXXX")"',
            '    HOME="$home" "$@"',
            '    security list-keychains -d user -s ${previous[@]+"${previous[@]}"} || restored=""',
            '    isolated security delete-keychain "$keychain" || echo "sign-ios: could not delete $keychain" >&2',
            '  if [ -z "$restored" ] || [ "$(user_keychains)" != "$before" ]; then',
            "trap cleanup EXIT",
            'chmod 700 "$dir"',
            '  curl -fsSL --proto \'=https\' --tlsv1.2 --retry 3 -o "$certificate" "$url"',
            '  printf \'%s  %s\\n\' "${entry##* }" "$certificate" | shasum -a 256 -c -',
            'isolated python3 "$here/release_tool.py" ios-keychain "$keychain" "${certificates[@]}"',
            "unset MAS_APP_CERT_P12 MAS_CERT_PASSWORD IOS_PROVISIONING_PROFILE",
            'if [ -n "$hosted" ]; then',
            '  security list-keychains -d user -s "$keychain" ${previous[@]+"${previous[@]}"}',
            'isolated security cms -D -k "$keychain" -i "$profile" -o "$dir/profile.plist"',
            'team_id="$(python3 "$here/release_tool.py" ios-profile "$dir/profile.plist" --team-id "$APPLE_TEAM_ID")"',
            'signer="$(python3 "$here/release_tool.py" ios-identity "$dir/identities.txt" "$dir/profile.plist" --team-id "$team_id")"',
            'cp "$profile" "$app/embedded.mobileprovision"',
            'if ! isolated codesign --force --sign "$signer" --keychain "$keychain" --entitlements "$dir/app.entitlements" \\',
            'isolated codesign --verify --deep --strict --verbose=2 "$app"',
            'python3 "$here/release_tool.py" same-plist "$dir/app.entitlements" "$dir/signed.plist"',
            'python3 "$here/release_tool.py" ios-ipa "$dir/Hail.ipa"',
        ),
    ),
    "verify-ios.sh": (
        None,
        (
            "trap cleanup EXIT",
            'codesign --verify --deep --strict --verbose=2 "$app"',
            '  isolated security cms -D -k "$scratch" -i "$app/embedded.mobileprovision" -o "$work/profile.plist"',
            'nm -u -arch arm64 "$main" > "$work/undefined.txt"',
            'python3 "$here/release_tool.py" ios-verify "$work" "$app" --team-id "$APPLE_TEAM_ID" --version "$version" --build "$build"',
        ),
    ),
    "upload-testflight-ios.sh": (
        None,
        (
            'dir="$(mktemp -d "$RUNNER_TEMP/hail-ios-upload.XXXXXX")"',
            "trap 'rm -rf \"$dir\"' EXIT",
            "umask 077",
            'altool validate --validate-app -f "$ipa" -t ios',
        ),
    ),
    "upload-testflight-ios.sh dry-run": (
        "dry-run",
        ('    echo "upload-testflight-ios: dry run, $(basename "$ipa") validated and not uploaded"',),
    ),
    "ios-cleanup.sh": (
        None,
        (
            '    security delete-keychain "$keychain" || echo "ios-cleanup: security could not delete $keychain" >&2',
            '    HOME="$dir/home" security delete-keychain "$keychain" || echo "ios-cleanup: security could not delete $keychain" >&2',
            '  rm -rf "$dir"',
            'if security list-keychains -d user | grep -qF "/hail-ios-signing."; then',
        ),
    ),
    "mas-cleanup.sh": (
        None,
        (
            'if [ -e "$keychain" ]; then',
            '  security delete-keychain "$keychain" || echo "mas-cleanup: security could not delete $keychain" >&2',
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
