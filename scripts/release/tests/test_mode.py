import os
import subprocess
import tempfile
import unittest
from pathlib import Path

MODE = Path(__file__).resolve().parents[1] / "mode.sh"
NAMES = (
    "MACOS_CERTIFICATES_P12",
    "MACOS_CERTIFICATES_P12_PASSWORD",
    "MACOS_PROVISIONING_PROFILE",
    "NOTARY_API_KEY_P8",
    "NOTARY_API_KEY_ID",
    "NOTARY_API_ISSUER_ID",
    "TAURI_SIGNING_PRIVATE_KEY",
    "TAURI_SIGNING_PRIVATE_KEY_PASSWORD",
)


def decide(flags):
    with tempfile.TemporaryDirectory() as tmp:
        output = Path(tmp) / "output"
        env = {key: value for key, value in os.environ.items() if not key.startswith("HAS_")}
        env.update({f"HAS_{name}": value for name, value in flags.items()})
        env["GITHUB_OUTPUT"] = str(output)
        result = subprocess.run([str(MODE)], capture_output=True, text=True, env=env)
        return result.returncode, output.read_text() if output.exists() else ""


class ModeTest(unittest.TestCase):
    def test_all_secrets_mean_a_release(self):
        self.assertEqual(decide({name: "true" for name in NAMES}), (0, "mode=release\n"))

    def test_no_secrets_mean_a_dry_run(self):
        self.assertEqual(decide({name: "false" for name in NAMES}), (0, "mode=dry-run\n"))

    def test_some_secrets_or_a_missing_flag_fail(self):
        for flags in (
            {**{name: "false" for name in NAMES}, "TAURI_SIGNING_PRIVATE_KEY": "true"},
            {**{name: "true" for name in NAMES}, "NOTARY_API_KEY_P8": "false"},
            {name: "true" for name in NAMES[1:]},
            {**{name: "true" for name in NAMES}, "NOTARY_API_KEY_ID": "yes"},
        ):
            code, output = decide(flags)
            self.assertNotEqual(code, 0)
            self.assertEqual(output, "")


if __name__ == "__main__":
    unittest.main()
