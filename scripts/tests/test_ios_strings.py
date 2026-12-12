import contextlib
import importlib.util
import io
import json
import tempfile
import unittest
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location("ios_strings", SCRIPTS / "ios-strings.py")
GEN = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(GEN)

ENGLISH = {
    "a.plain": "Sign in",
    "a.percent": "Battery at 50% now",
    "a.named": "Hail looked at {url} and for {srv}, 100% sure",
    "a.count": "Got {count, plural, one {# file} other {# files}} from {server}",
    "a.zero": "{count, plural, =0 {Nothing} one {# item} other {# items}}",
}
RUSSIAN = {
    "a.named": "Hail посмотрел {srv} и {url}",
    "a.count": "Сервер {server}: {count, plural, one {# файл} few {# файла} many {# файлов} other {# файла}}",
}


def generate(catalogues):
    with tempfile.TemporaryDirectory() as directory:
        for tag, content in catalogues.items():
            (Path(directory) / f"{tag}.json").write_text(json.dumps(content), encoding="utf-8")
        return GEN.build(directory)


def value(document, key, language="en"):
    return document["strings"][key]["localizations"][language]["stringUnit"]["value"]


def plural(document, key, language="en"):
    return document["strings"][key]["localizations"][language]["variations"]["plural"]


class GeneratorTest(unittest.TestCase):
    def test_placeholders_become_positional_and_percent_is_escaped(self):
        document = generate({"en": ENGLISH})
        self.assertEqual(value(document, "a.plain"), "Sign in")
        self.assertEqual(value(document, "a.percent"), "Battery at 50% now")
        self.assertEqual(value(document, "a.named"), "Hail looked at %1$@ and for %2$@, 100%% sure")

    def test_plural_keeps_source_categories_and_folds_in_the_surrounding_text(self):
        document = generate({"en": ENGLISH})
        forms = plural(document, "a.count")
        self.assertEqual(list(forms), ["one", "other"])
        self.assertEqual(forms["one"]["stringUnit"]["value"], "Got %1$lld file from %2$@")
        self.assertEqual(forms["other"]["stringUnit"]["value"], "Got %1$lld files from %2$@")
        self.assertEqual(list(plural(document, "a.zero")), ["zero", "one", "other"])

    def test_a_translation_uses_its_own_categories_and_the_source_numbering(self):
        document = generate({"en": ENGLISH, "ru": RUSSIAN})
        self.assertEqual(value(document, "a.named", "ru"), "Hail посмотрел %2$@ и %1$@")
        forms = plural(document, "a.count", "ru")
        self.assertEqual(list(forms), ["one", "few", "many", "other"])
        self.assertEqual(forms["many"]["stringUnit"]["value"], "Сервер %2$@: %1$lld файлов")

    def test_broken_sources_are_rejected(self):
        broken = [
            "{count, plural, one {# a}}",
            "{count, plural, =5 {# a} other {# b}}",
            "{a, plural, one {# x} other {# y}} {b, plural, one {# x} other {# y}}",
            "{count, plural, one {{count, plural, other {#}}} other {#}}",
            "{count, plural, one {a} other {b}}",
            "{open",
            "close}",
            "{a b}",
        ]
        for text in broken:
            with self.subTest(text=text):
                with self.assertRaises(ValueError):
                    generate({"en": {"a.key": text}})

    def test_a_translation_with_other_placeholders_or_keys_is_rejected(self):
        for translation in ({"a.named": "Hail {url}"}, {"a.new": "x"}):
            with self.subTest(translation=translation):
                with self.assertRaises(ValueError):
                    generate({"en": ENGLISH, "ru": translation})


def run_main(arguments):
    with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
        return GEN.main(arguments)


class FileTest(unittest.TestCase):
    def test_the_committed_file_matches_the_catalogue_and_has_the_xcstrings_shape(self):
        committed = GEN.OUTPUT.read_text(encoding="utf-8")
        self.assertEqual(committed, GEN.render(GEN.build(GEN.SOURCE_DIR)))
        document = json.loads(committed)
        self.assertEqual(document["sourceLanguage"], "en")
        self.assertEqual(document["version"], "1.0")
        self.assertEqual(sorted(document["strings"]), sorted(json.loads((GEN.SOURCE_DIR / "en.json").read_text(encoding="utf-8"))))

    def test_check_reports_a_stale_file(self):
        with tempfile.TemporaryDirectory() as directory:
            source = Path(directory) / "i18n"
            source.mkdir()
            (source / "en.json").write_text(json.dumps({"a.key": "One"}), encoding="utf-8")
            output = Path(directory) / "Localizable.xcstrings"
            arguments = ["--source-dir", str(source), "--output", str(output)]
            self.assertEqual(run_main(["--check", *arguments]), 1)
            self.assertEqual(run_main(arguments), 0)
            self.assertEqual(run_main(["--check", *arguments]), 0)
            (source / "en.json").write_text(json.dumps({"a.key": "Two"}), encoding="utf-8")
            self.assertEqual(run_main(["--check", *arguments]), 1)


if __name__ == "__main__":
    unittest.main()
