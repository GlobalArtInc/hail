import importlib.util
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(SCRIPTS))

import third_party_crates

SPEC = importlib.util.spec_from_file_location("gen_licenses", SCRIPTS / "gen-third-party-licenses.py")
GEN = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(GEN)

FIXTURE = Path(__file__).resolve().parent / "fixtures" / "graph"


def crate_names(platform):
    found = third_party_crates.crate_ids(FIXTURE / "app" / "Cargo.toml", "app", [], [platform], GEN.ROOT)
    return {name for name, _ in found}


class CrateGraphTest(unittest.TestCase):
    def test_features_enabled_by_other_workspace_members_stay_out(self):
        names = crate_names("x86_64-unknown-linux-gnu")
        self.assertIn("memchr", names)
        self.assertNotIn("log", names)

    def test_procedural_macros_resolve_with_the_target_as_host(self):
        cases = {"x86_64-unknown-linux-gnu": ("ryu", "itoa"), "aarch64-apple-darwin": ("itoa", "ryu")}
        for platform, (present, absent) in cases.items():
            with self.subTest(platform=platform):
                names = crate_names(platform)
                self.assertIn(present, names)
                self.assertNotIn(absent, names)


class FallbackSourceTest(unittest.TestCase):
    def load(self, source):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "fallbacks.tsv"
            path.write_text(f"name\tfile\tsource\nexample\texample-LICENSE\t{source}\n")
            return GEN.load_fallbacks(path)

    def test_source_at_a_commit_is_accepted(self):
        self.assertIn("example", self.load("https://github.com/o/r/blob/" + "0123456789abcdef" * 2 + "01234567/LICENSE"))

    def test_source_on_a_branch_is_refused(self):
        with self.assertRaises(GEN.Failure):
            self.load("https://github.com/o/r/blob/main/LICENSE")


class GeneratedFilesTest(unittest.TestCase):
    def test_licence_files_are_marked_generated(self):
        outputs = [profile["output"] for profile in GEN.PROFILES.values()]
        result = subprocess.run(
            ["git", "check-attr", "linguist-generated", "--"] + outputs,
            cwd=GEN.ROOT,
            stdout=subprocess.PIPE,
            text=True,
            check=True,
        )
        self.assertEqual(result.stdout.splitlines(), [f"{output}: linguist-generated: set" for output in outputs])


if __name__ == "__main__":
    unittest.main()
