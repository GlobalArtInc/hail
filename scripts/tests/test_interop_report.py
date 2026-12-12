import importlib.util
import json
import tempfile
import unittest
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location("interop_report", SCRIPTS / "interop-report.py")
REPORT = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(REPORT)

EXPECTED = "asterisk::register: test\nasterisk::srtp_sdes: test\nkamailio::register: test\nkamailio::srtp_sdes: test\n"


def run(records):
    with tempfile.TemporaryDirectory() as root:
        base = Path(root)
        (base / "records").mkdir()
        for name, record in records.items():
            (base / "records" / f"{name}.json").write_text(json.dumps(record), encoding="utf-8")
        (base / "expected.txt").write_text(EXPECTED, encoding="utf-8")
        code = REPORT.main(
            ["--records", str(base / "records"), "--expected", str(base / "expected.txt"), "--out", str(base / "out")]
        )
        return code, json.loads((base / "out" / "report.json").read_text(encoding="utf-8"))


class ReportTest(unittest.TestCase):
    def test_a_scenario_without_a_record_fails_instead_of_vanishing(self):
        code, report = run({"asterisk-register": {"status": "pass"}})
        self.assertEqual(code, 1)
        self.assertEqual(report["counts"], {"pass": 1, "fail": 3, "skip": 0})
        missing = [r for r in report["results"] if r["pbx"] == "kamailio"]
        self.assertTrue(all(r["status"] == "fail" and r["reason"] for r in missing))

    def test_skips_keep_their_reason_and_do_not_fail_the_run(self):
        records = {
            "asterisk-register": {"status": "pass"},
            "asterisk-srtp_sdes": {"status": "skip", "reason": "no SRTP in this config"},
            "kamailio-register": {"status": "pass"},
            "kamailio-srtp_sdes": {"status": "pass"},
        }
        code, report = run(records)
        self.assertEqual(code, 0)
        skipped = [r for r in report["results"] if r["status"] == "skip"]
        self.assertEqual([r["reason"] for r in skipped], ["no SRTP in this config"])

    def test_an_unknown_status_is_a_failure(self):
        records = {name: {"status": "pass"} for name in ("asterisk-register", "asterisk-srtp_sdes", "kamailio-register")}
        records["kamailio-srtp_sdes"] = {"status": "maybe"}
        code, report = run(records)
        self.assertEqual(code, 1)
        self.assertEqual(report["counts"]["fail"], 1)


if __name__ == "__main__":
    unittest.main()
