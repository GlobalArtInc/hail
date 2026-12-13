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


class NativeComponentTest(unittest.TestCase):
    SOURCES = (
        "name\tkind\tversion\tcommit\turl\tsha256\tspdx\tlicense_file\n"
        "lib\tgit\tv1\tc\tu\ts\tBSD-3-Clause\tLICENSE\n"
        "ssl\tcrate\t3\tc\tu\ts\tApache-2.0\tssl-src/LICENSE.txt\n"
    )
    EMBEDDED = (
        "path\tlinked\tspdx\tfirst_line\tlast_line\n"
        "lib/a.c\tyes\tLicenseRef-A\t2\t3\n"
        "lib/b.c\tno\tLicenseRef-B\t1\t1\n"
    )

    def load(self, sources=None, embedded=None, files=None):
        with tempfile.TemporaryDirectory() as directory:
            base = Path(directory)
            (base / "sources.tsv").write_text(self.SOURCES if sources is None else sources)
            (base / "embedded.tsv").write_text(self.EMBEDDED if embedded is None else embedded)
            for name, text in (files or {"lib/LICENSE": "lib text\n", "ssl/LICENSE.txt": "ssl text\n"}).items():
                (base / name).parent.mkdir(parents=True, exist_ok=True)
                (base / name).write_text(text)
            (base / "lib" / "a.c").write_text("/**\n * @file a.c\n *  Notice line\n */\n")
            found = GEN.native_packages(base / "sources.tsv", base / "embedded.tsv", base)
            texts = {}
            GEN.attach_texts(found, {}, set())
            for package in found:
                texts[package["name"]] = package["texts"]
            return found, texts

    def test_licence_files_come_from_the_component_directories(self):
        found, texts = self.load()
        self.assertEqual(texts["lib"], ["lib text"])
        self.assertEqual(texts["ssl"], ["ssl text"])
        self.assertEqual({package["version"] for package in found if package["name"] == "ssl"}, {"3"})

    def test_only_linked_embedded_notices_are_taken_with_comment_marks_removed(self):
        found, texts = self.load()
        self.assertNotIn("lib/b.c", texts)
        self.assertEqual(texts["lib/a.c"], ["@file a.c\nNotice line"])

    def test_a_missing_licence_file_fails(self):
        with self.assertRaises(GEN.Failure):
            self.load(files={"lib/LICENSE": "lib text\n"})

    def test_an_embedded_file_of_an_unknown_component_fails(self):
        with self.assertRaises(GEN.Failure):
            self.load(embedded=self.EMBEDDED + "other/c.c\tyes\tLicenseRef-C\t1\t1\n")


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
