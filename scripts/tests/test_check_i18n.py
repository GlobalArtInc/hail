import importlib.util
import json
import tempfile
import unittest
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location("check_i18n", SCRIPTS / "check-i18n.py")
CHECK = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(CHECK)

SOURCE = {
    "a.title": "Users",
    "a.count": "{count, plural, one {# user} other {# users}}",
    "a.hello": "Hello {name}, welcome to Hail over TLS",
}
RUSSIAN_COUNT = "{count, plural, one {# a} few {# b} many {# c} other {# d}}"


def problems(translation, tag="ru"):
    with tempfile.TemporaryDirectory() as directory:
        folder = Path(directory)
        (folder / f"{tag}.json").write_text(json.dumps(translation), encoding="utf-8")
        return CHECK.check_catalogue("test", folder, SOURCE, tag)


def complete():
    return {
        "a.title": "Польз",
        "a.count": RUSSIAN_COUNT,
        "a.hello": "Привет, {name}, Hail по TLS",
    }


class CatalogueCheckTest(unittest.TestCase):
    def test_a_complete_catalogue_passes(self):
        self.assertEqual(problems(complete()), ([], []))

    def test_a_missing_key_is_only_a_warning(self):
        translation = complete()
        del translation["a.title"]
        errors, warnings = problems(translation)
        self.assertEqual(errors, [])
        self.assertEqual(len(warnings), 1)

    def test_an_extra_key_is_an_error(self):
        translation = complete()
        translation["a.other"] = "x"
        errors, _ = problems(translation)
        self.assertEqual(len(errors), 1)

    def test_a_lost_placeholder_is_an_error(self):
        translation = complete()
        translation["a.hello"] = "Привет, Hail по TLS"
        errors, _ = problems(translation)
        self.assertEqual(len(errors), 1)
        self.assertIn("placeholders", errors[0])

    def test_a_missing_plural_form_is_an_error(self):
        translation = complete()
        translation["a.count"] = "{count, plural, one {# a} few {# b} other {# d}}"
        errors, _ = problems(translation)
        self.assertEqual(len(errors), 1)
        self.assertIn("many", errors[0])

    def test_a_dropped_protected_term_is_an_error(self):
        translation = complete()
        translation["a.hello"] = "Привет, {name}, Хейл по ТЛС"
        errors, _ = problems(translation)
        self.assertEqual(len(errors), 2)

    def test_a_different_order_is_an_error(self):
        translation = dict(reversed(list(complete().items())))
        errors, _ = problems(translation)
        self.assertEqual(len(errors), 1)
        self.assertIn("order", errors[0])

    def test_languages_with_one_form_need_only_other(self):
        translation = {"a.count": "{count, plural, other {#}}"}
        self.assertEqual(problems(translation, "ja"), ([], ["test/ja: 2 keys not translated yet, English is shown"]))


class DirectoryCheckTest(unittest.TestCase):
    def test_a_missing_language_file_is_an_error(self):
        with tempfile.TemporaryDirectory() as directory:
            folder = Path(directory)
            (folder / "en.json").write_text(json.dumps(SOURCE), encoding="utf-8")
            for tag in CHECK.PLURALS:
                if tag != "pl":
                    translation = {"a.count": "{count, plural, one {#} few {#} many {#} other {#}}"}
                    (folder / f"{tag}.json").write_text(json.dumps(translation), encoding="utf-8")
            errors, _ = CHECK.check_directory("test", folder)
        self.assertEqual(len(errors), 1)
        self.assertIn("pl.json", errors[0])

    def test_an_english_only_catalogue_has_no_errors(self):
        with tempfile.TemporaryDirectory() as directory:
            folder = Path(directory)
            (folder / "en.json").write_text(json.dumps(SOURCE), encoding="utf-8")
            errors, warnings = CHECK.check_directory("test", folder, True)
        self.assertEqual(errors, [])
        self.assertEqual(len(warnings), 1)


class RepositoryTest(unittest.TestCase):
    def test_the_shipped_catalogues_pass(self):
        self.assertEqual(CHECK.main(), 0)


if __name__ == "__main__":
    unittest.main()
