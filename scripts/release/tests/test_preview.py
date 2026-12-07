import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import artifacts
import checks
import preview
import workflow_rules
from entitlements import ReleaseError

HERE = Path(__file__).resolve().parents[1]
MAIN_RS = artifacts.CARGO_TOML.parent / "src" / "main.rs"
CARGO = artifacts.CARGO_TOML.read_text()
WORKFLOW = checks.WORKFLOW.read_text()
SCRIPTS = {path.name: path.read_text() for path in sorted(checks.SCRIPTS.glob("*.sh"))}
FAKE_ENV = {
    "HAIL_KEYCHAIN": "/nonexistent/signing.keychain-db",
    "HAIL_TEAM_ID": "ABCDE12345",
    "HAIL_APP_IDENTITY": "Developer ID Application: Nobody (ABCDE12345)",
    "HAIL_INSTALLER_IDENTITY": "Developer ID Installer: Nobody (ABCDE12345)",
    "HAIL_PROFILE": "/nonexistent/embedded.provisionprofile",
    "NOTARY_API_KEY_ID": "fake",
    "NOTARY_API_ISSUER_ID": "fake",
    "NOTARY_API_KEY_P8": "AAAA",
    "TAURI_SIGNING_PRIVATE_KEY": "AAAA",
}


class BuildKindTest(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp(prefix="hail-preview-test."))
        self.app = self.tmp / "Hail.app"
        (self.app / "Contents" / "MacOS").mkdir(parents=True)
        (self.app / "Contents" / "Resources").mkdir()

    def tearDown(self):
        shutil.rmtree(self.tmp)

    def binary(self, data):
        path = self.app / "Contents" / "MacOS" / "hail-desktop"
        path.write_bytes(data)
        path.chmod(0o755)

    def test_a_bundle_without_the_marker_is_a_release_build(self):
        self.binary(b"\xcf\xfa\xed\xfe" + b"dev.globalart.hail.build=release" * 100)
        self.assertEqual(preview.build_kind(self.app), preview.RELEASE)
        preview.refuse_preview(self.app)

    def test_the_marker_anywhere_in_the_bundle_makes_a_preview_build(self):
        self.binary(b"\0" * 10 + preview.MARKER + b"\0" * 10)
        self.assertEqual(preview.build_kind(self.app), preview.PREVIEW)
        self.assertRaises(ReleaseError, preview.refuse_preview, self.app)
        self.binary(b"plain")
        (self.app / "Contents" / "Resources" / "extra").write_bytes(preview.MARKER)
        self.assertEqual(preview.build_kind(self.app), preview.PREVIEW)

    def test_a_marker_split_across_reads_is_found(self):
        half = len(preview.MARKER) // 2
        self.binary(b"x" * (preview.CHUNK - half) + preview.MARKER + b"x" * 7)
        self.assertEqual(preview.build_kind(self.app), preview.PREVIEW)

    def test_a_bundle_without_an_executable_is_an_error(self):
        self.assertRaises(ReleaseError, preview.build_kind, self.app)

    def test_the_marker_is_the_one_the_feature_compiles_into_the_app(self):
        lines = MAIN_RS.read_text().splitlines()
        literal = f'*b"{preview.MARKER.decode()}";'
        index = next(number for number, line in enumerate(lines) if line.endswith(literal))
        self.assertEqual(lines[index - 2 : index], ['#[cfg(feature = "preview-keychain")]', "#[used]"])

    def test_scripts_refuse_to_release_a_preview_build(self):
        self.binary(preview.MARKER)
        out = self.tmp / "dist"
        out.mkdir()
        env = {**os.environ, **FAKE_ENV}
        for args in (
            ("sign-app.sh", "release", self.app),
            ("installers.sh", "release", self.app, out, "0.0.1"),
            ("verify.sh", "release", self.app, out / "a.dmg", out / "a.pkg"),
            ("notarize.sh", self.app),
            ("updater.sh", self.app, out, "0.0.1", "https://example.com"),
            ("sign-mas.sh", self.app, out, "0.0.1"),
            ("verify-mas.sh", self.app, out / "a.pkg", "0.0.1", "1"),
        ):
            with self.subTest(script=args[0]):
                command = [str(HERE / args[0]), *map(str, args[1:])]
                result = subprocess.run(command, capture_output=True, text=True, env=env)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("is a preview build", result.stderr)
                self.assertEqual(list(out.iterdir()), [])


@unittest.skipUnless(sys.platform == "darwin", "build-app.sh copies the bundle with ditto")
class BuildAppTest(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp(prefix="hail-build-app-test."))
        tools = self.tmp / "bin"
        tools.mkdir()
        (tools / "pnpm").write_text('#!/bin/sh\nprintf \'%s\\n\' "$@" > "$HAIL_TEST_LOG"\n')
        (tools / "cargo").write_text('#!/bin/sh\nprintf \'{"target_directory": "%s"}\\n\' "$HAIL_TEST_TARGET"\n')
        for tool in tools.iterdir():
            tool.chmod(0o755)
        self.bundle = self.tmp / "target" / "aarch64-apple-darwin" / "release" / "bundle" / "macos" / "Hail.app"
        (self.bundle / "Contents" / "MacOS").mkdir(parents=True)
        self.log = self.tmp / "pnpm.log"
        self.env = {
            **os.environ,
            "PATH": f"{tools}:{os.environ['PATH']}",
            "HAIL_TEST_LOG": str(self.log),
            "HAIL_TEST_TARGET": str(self.tmp / "target"),
            "HAIL_RELEASE_TARGET": "aarch64-apple-darwin",
        }
        self.env.pop("HAIL_PREVIEW_KEYCHAIN", None)

    def tearDown(self):
        shutil.rmtree(self.tmp)

    def build(self, binary, flag):
        (self.bundle / "Contents" / "MacOS" / "hail-desktop").write_bytes(binary)
        out = self.tmp / f"out-{flag}-{len(binary)}"
        env = dict(self.env) if flag is None else {**self.env, "HAIL_PREVIEW_KEYCHAIN": flag}
        result = subprocess.run([str(HERE / "build-app.sh"), str(out)], capture_output=True, text=True, env=env)
        built = sorted(path.name for path in out.iterdir()) if out.exists() else []
        features = "--features\npreview-keychain\n" in self.log.read_text() if self.log.exists() else None
        self.log.unlink(missing_ok=True)
        return result, built, features

    def test_the_flag_builds_a_marked_preview_and_nothing_else(self):
        marked = b"\0" + preview.MARKER + b"\0"
        for binary, flag, code, built, features in (
            (b"plain", None, 0, ["Hail.app"], False),
            (b"plain", "0", 0, ["Hail.app"], False),
            (marked, "1", 0, ["Hail-preview.app"], True),
            (b"plain", "1", 1, [], True),
            (marked, None, 1, [], False),
            (marked, "yes", 1, [], None),
        ):
            with self.subTest(flag=flag, marked=binary == marked):
                result, out, asked = self.build(binary, flag)
                self.assertEqual(result.returncode, code, result.stderr)
                self.assertEqual(out, built)
                self.assertEqual(asked, features)


class PreviewRulesTest(unittest.TestCase):
    def test_the_committed_configuration_keeps_the_feature_off(self):
        self.assertEqual(preview.cargo_feature_problems(CARGO), [])
        self.assertIn("\n[features]\ndefault = []\nmas = []\npreview-keychain = []\n\n", CARGO)
        self.assertEqual(preview.tauri_conf_problems(artifacts.TAURI_CONF.read_text()), [])

    def test_turning_the_feature_on_is_caught(self):
        for old, new in (
            ("preview-keychain = []", 'preview-keychain = []\ndefault = ["preview-keychain"]'),
            ("preview-keychain = []", 'preview-keychain = []\ndefault = [\n  "preview-keychain",\n]'),
            ("preview-keychain = []", 'preview-keychain = []\nsigned = ["preview-keychain"]'),
            ("preview-keychain = []", 'preview-keychain = ["tauri/test"]'),
            ('serde_json = "1"', 'serde_json = "1"\npreview-keychain = []'),
        ):
            with self.subTest(new=new):
                self.assertIn(old, CARGO)
                self.assertTrue(preview.cargo_feature_problems(CARGO.replace(old, new, 1)))
        conf = artifacts.TAURI_CONF.read_text().replace('"build": {', '"build": {\n    "features": ["preview-keychain"],', 1)
        self.assertTrue(preview.tauri_conf_problems(conf))

    def test_the_release_workflow_cannot_ask_for_a_preview(self):
        for line in ("HAIL_PREVIEW_KEYCHAIN: \"1\"", "HAIL_FEATURES: preview-keychain"):
            workflow = WORKFLOW.replace("  HAIL_RELEASE_TARGET: universal-apple-darwin\n", f"  HAIL_RELEASE_TARGET: universal-apple-darwin\n  {line}\n", 1)
            self.assertNotEqual(workflow, WORKFLOW)
            self.assertTrue(workflow_rules.problems(workflow, SCRIPTS))

    def test_dropping_a_preview_refusal_is_caught(self):
        for script in (
            "sign-app.sh",
            "installers.sh",
            "verify.sh",
            "notarize.sh",
            "updater.sh",
            "sign-mas.sh",
            "verify-mas.sh",
        ):
            with self.subTest(script=script):
                body = SCRIPTS[script]
                lines = [line for line in body.splitlines(keepends=True) if "refuse-preview" in line]
                self.assertEqual(len(lines), 1)
                scripts = {**SCRIPTS, script: body.replace(lines[0], "", 1)}
                found = workflow_rules.problems(WORKFLOW, scripts)
                self.assertTrue([problem for problem in found if "refuse-preview" in problem], found)


if __name__ == "__main__":
    unittest.main()
