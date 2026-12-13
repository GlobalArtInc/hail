from __future__ import annotations

import base64
import datetime
import hashlib
import os
import plistlib
import re
import shutil
import subprocess
import sys
from pathlib import Path

RELEASE = Path(__file__).resolve().parents[1]
ROOT = RELEASE.parents[1]
sys.path.insert(0, str(RELEASE))

import ios

TEAM = "ABCDE12345"
PASSWORD = "p a\"s\\s'w$rd"
OPENSSL = "/usr/bin/openssl"
VERSION = "0.1.0"
BUILD = "42"
CERTIFICATE_CONFIG = """[req]
distinguished_name = dn
prompt = no
[dn]
CN = {name}
OU = {team}
O = Hail Test
[ext]
basicConstraints = critical, CA:FALSE
keyUsage = critical, digitalSignature
extendedKeyUsage = critical, codeSigning
"""
APPLE_CERTIFICATE = re.compile(r'"(https://www\.apple\.com/\S+/([A-Za-z0-9-]+\.cer)) ([0-9a-f]{64})"')
FAKE_CURL = """#!/usr/bin/env bash
set -euo pipefail
while [ "$#" -gt 1 ]; do
  if [ "$1" = -o ]; then
    out="$2"
  fi
  shift
done
cp "$HAIL_TEST_CERTIFICATES/${1##*/}" "$out"
"""
PLAIN_MAIN = "int main(void) { return 0; }\n"
PRIVATE_MAIN = (
    "extern void *SCDynamicStoreCopyValue(void *store, void *key);\n"
    "int main(void) { return SCDynamicStoreCopyValue(0, 0) != 0; }\n"
)


def run(command, **options):
    result = subprocess.run(command, capture_output=True, **options)
    if result.returncode != 0:
        raise AssertionError(f"{command[0]} failed: {result.stderr!r}")
    return result


def available() -> bool:
    if sys.platform != "darwin" or not Path(OPENSSL).exists():
        return False
    if not all(shutil.which(tool) for tool in ("security", "codesign", "xcrun", "ditto", "nm", "lipo", "assetutil")):
        return False
    return subprocess.run(["xcrun", "--sdk", "iphoneos", "--show-sdk-path"], capture_output=True).returncode == 0


class Identity:
    def __init__(self, root: Path, team: str = TEAM):
        root.mkdir(parents=True)
        self.name = f"Apple Distribution: Hail Test ({team})"
        self.key = root / "key.pem"
        self.certificate = root / "certificate.pem"
        config = root / "certificate.cnf"
        config.write_text(CERTIFICATE_CONFIG.format(name=self.name, team=team))
        run([OPENSSL, "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", self.key, "-out", self.certificate,
             "-days", "30", "-config", config, "-extensions", "ext"])
        self.p12 = root / "identity.p12"
        run([OPENSSL, "pkcs12", "-export", "-inkey", self.key, "-in", self.certificate, "-out", self.p12,
             "-name", "Hail Test", "-passout", "pass:" + PASSWORD])
        self.der = run([OPENSSL, "x509", "-in", self.certificate, "-outform", "DER"]).stdout
        self.sha1 = hashlib.sha1(self.der).hexdigest().upper()

    def wrap(self, data: dict, path: Path) -> bytes:
        plist = path.with_suffix(".plist")
        with open(plist, "wb") as handle:
            plistlib.dump(data, handle)
        run([OPENSSL, "cms", "-sign", "-binary", "-nodetach", "-outform", "DER", "-signer", self.certificate,
             "-inkey", self.key, "-in", plist, "-out", path])
        return path.read_bytes()


def profile(certificates, team=TEAM, **changes) -> dict:
    data = {
        "Name": "Hail iOS App Store",
        "TeamIdentifier": [team],
        "ApplicationIdentifierPrefix": [team],
        "Platform": ["iOS", "xrOS", "visionOS"],
        "ExpirationDate": datetime.datetime(2099, 1, 1),
        "DeveloperCertificates": list(certificates),
        "Entitlements": {
            "application-identifier": f"{team}.dev.globalart.hail",
            "com.apple.developer.team-identifier": team,
            "get-task-allow": False,
            "beta-reports-active": True,
            "keychain-access-groups": [f"{team}.*"],
        },
    }
    data.update(changes)
    return data


def compile_main(source: str, out: Path) -> Path:
    c_file = out.with_suffix(".c")
    c_file.write_text(source)
    run(["xcrun", "--sdk", "iphoneos", "clang", "-arch", "arm64", "-mios-version-min=17.0", "-o", out, c_file,
         "-framework", "SystemConfiguration"])
    return out


def compile_assets(out: Path) -> Path:
    out.mkdir(parents=True)
    run(["xcrun", "actool", "--compile", out, "--platform", "iphoneos", "--minimum-deployment-target", "17.0",
         "--app-icon", "AppIcon", "--target-device", "iphone", "--output-partial-info-plist", out / "partial.plist",
         ROOT / "apps" / "ios" / "Hail" / "Resources" / "Assets.xcassets"])
    return out / "Assets.car"


def info(**changes) -> dict:
    data = {
        "CFBundleIdentifier": "dev.globalart.hail",
        "CFBundleExecutable": "Hail",
        "CFBundleName": "Hail",
        "CFBundlePackageType": "APPL",
        "CFBundleShortVersionString": VERSION,
        "CFBundleVersion": BUILD,
        "MinimumOSVersion": "17.0",
        "DTPlatformName": "iphoneos",
        "UIDeviceFamily": [1],
        "ITSAppUsesNonExemptEncryption": False,
        "CFBundleIcons": {"CFBundlePrimaryIcon": {"CFBundleIconName": "AppIcon"}},
    }
    data.update(changes)
    return data


def make_app(root: Path, main: Path, assets: Path, info_data: dict | None = None) -> Path:
    app = root / "Hail.app"
    app.mkdir(parents=True)
    shutil.copy(main, app / "Hail")
    shutil.copy(assets, app / "Assets.car")
    with open(app / "Info.plist", "wb") as handle:
        plistlib.dump(info_data or info(), handle)
    with open(app / "PrivacyInfo.xcprivacy", "wb") as handle:
        plistlib.dump({"NSPrivacyTracking": False, "NSPrivacyTrackingDomains": []}, handle)
    return app


class Keychain:
    def __init__(self, root: Path, identity: Identity):
        self.home = root / "home"
        self.home.mkdir(mode=0o700, parents=True)
        self.path = root / "test.keychain-db"
        self.identity = identity
        for words in (
            ["create-keychain", "-p", "test", self.path],
            ["unlock-keychain", "-p", "test", self.path],
            ["import", identity.p12, "-k", self.path, "-f", "pkcs12", "-P", PASSWORD, "-T", "/usr/bin/codesign"],
        ):
            line = " ".join(ios._quoted(str(word)) for word in words) + "\n"
            run(["security", "-i"], input=line.encode(), env=self.env())

    def env(self) -> dict:
        return dict(os.environ, HOME=str(self.home))

    def sign(self, app: Path, entitlements: dict, embedded: bytes) -> None:
        (app / "embedded.mobileprovision").write_bytes(embedded)
        path = app.parent / "signing.entitlements"
        with open(path, "wb") as handle:
            plistlib.dump(entitlements, handle)
        run(["codesign", "--force", "--sign", self.identity.sha1, "--keychain", self.path, "--entitlements", path,
             "--generate-entitlement-der", "--timestamp=none", app], env=self.env())

    def close(self) -> None:
        run(["security", "delete-keychain", self.path], env=self.env())


def pinned_certificates(script: Path) -> list[tuple[str, str, str]]:
    return APPLE_CERTIFICATE.findall(script.read_text())


class SignScript:
    def __init__(self, root: Path):
        self.release = root / "release"
        self.certificates = root / "certificates"
        self.bin = root / "bin"
        for directory in (self.release, self.certificates, self.bin):
            directory.mkdir(parents=True)
        for path in RELEASE.glob("*.py"):
            (self.release / path.name).symlink_to(path)
        script = (RELEASE / "sign-ios.sh").read_text()
        for url, name, digest in pinned_certificates(RELEASE / "sign-ios.sh"):
            certificate = self.certificates / name
            run([OPENSSL, "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", certificate.with_suffix(".key"),
                 "-subj", f"/CN=Hail Test {certificate.stem}", "-days", "30", "-outform", "DER", "-out", certificate])
            certificate.with_suffix(".key").unlink()
            served = hashlib.sha256(certificate.read_bytes()).hexdigest()
            script = script.replace(f"{url} {digest}", f"{url} {served}", 1)
        self.path = self.release / "sign-ios.sh"
        self.path.write_text(script)
        self.path.chmod(0o755)
        (self.bin / "curl").write_text(FAKE_CURL)
        (self.bin / "curl").chmod(0o755)

    def env(self, base: dict, certificates: Path | None = None) -> dict:
        return dict(base, PATH=f"{self.bin}:{base['PATH']}", HAIL_TEST_CERTIFICATES=str(certificates or self.certificates))


def secrets_env(identity: Identity, embedded: bytes, runner: Path, team: str = TEAM, password: str = PASSWORD) -> dict:
    inherited = {key: value for key, value in os.environ.items() if key not in ("GITHUB_ACTIONS", "RUNNER_ENVIRONMENT")}
    return dict(
        inherited,
        RUNNER_TEMP=str(runner),
        APPLE_TEAM_ID=team,
        MAS_APP_CERT_P12=base64.b64encode(identity.p12.read_bytes()).decode(),
        MAS_CERT_PASSWORD=password,
        IOS_PROVISIONING_PROFILE=base64.b64encode(embedded).decode(),
    )


def user_keychains() -> str:
    listed = run(["security", "list-keychains", "-d", "user"]).stdout
    default = run(["security", "default-keychain", "-d", "user"]).stdout
    return (listed + default).decode()
