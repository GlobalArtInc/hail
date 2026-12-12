#!/usr/bin/env python3
import argparse
import html
import json
import sys
from datetime import datetime, timezone
from pathlib import Path

PBXS = ("asterisk", "freeswitch", "kamailio")
SCENARIOS = (
    "register",
    "outbound_call",
    "inbound_call",
    "hold_resume",
    "dtmf_rfc4733",
    "dtmf_sip_info",
    "dtmf_inband",
    "blind_transfer",
    "attended_transfer",
    "srtp_sdes",
)
PASS = "pass"
FAIL = "fail"
SKIP = "skip"
MISSING_REASON = "no result was recorded: the test did not finish or never started"
UNLISTED_REASON = "the scenario is not in the test binary: it was removed from the suite"
STATUS_LABEL = {PASS: "pass", FAIL: "FAIL", SKIP: "skip"}


def parse_expected(text):
    pairs = []
    for line in text.splitlines():
        name, separator, kind = line.rpartition(": ")
        if separator and kind == "test" and "::" in name:
            pbx, _, scenario = name.partition("::")
            pairs.append((pbx, scenario))
    return pairs


def read_record(path):
    try:
        record = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as error:
        return {"status": FAIL, "reason": f"unreadable result file {path.name}: {error}"}
    if not isinstance(record, dict) or record.get("status") not in STATUS_LABEL:
        return {"status": FAIL, "reason": f"invalid result file {path.name}"}
    return record


def matrix_pairs(expected):
    matrix = [(pbx, scenario) for pbx in PBXS for scenario in SCENARIOS]
    return matrix + [pair for pair in expected if pair not in matrix]


def collect(pairs, listed, records_dir):
    results = []
    for pbx, scenario in pairs:
        path = records_dir / f"{pbx}-{scenario}.json"
        if (pbx, scenario) not in listed:
            record = {"status": FAIL, "reason": UNLISTED_REASON}
        elif path.is_file():
            record = read_record(path)
        else:
            record = {"status": FAIL, "reason": MISSING_REASON}
        results.append(
            {
                "pbx": pbx,
                "scenario": scenario,
                "status": record["status"],
                "reason": str(record.get("reason") or ""),
                "seconds": record.get("seconds"),
            }
        )
    return results


def unique(values):
    seen = []
    for value in values:
        if value not in seen:
            seen.append(value)
    return seen


def table(results):
    pbxs = unique(result["pbx"] for result in results)
    scenarios = unique(result["scenario"] for result in results)
    cells = {(r["pbx"], r["scenario"]): STATUS_LABEL[r["status"]] for r in results}
    lines = [
        "| scenario | " + " | ".join(pbxs) + " |",
        "|---|" + "---|" * len(pbxs),
    ]
    for scenario in scenarios:
        row = [cells.get((pbx, scenario), "") for pbx in pbxs]
        lines.append(f"| {scenario} | " + " | ".join(row) + " |")
    return "\n".join(lines)


def one_line(text):
    escaped = html.escape(" ".join(text.split()), quote=False)
    return escaped.replace("|", "\\|")


def markdown(results, counts):
    lines = [
        "## Interop matrix",
        "",
        f"pass {counts[PASS]}, fail {counts[FAIL]}, skip {counts[SKIP]}",
        "",
        table(results),
        "",
    ]
    notes = [r for r in results if r["status"] != PASS]
    if notes:
        lines += ["### Reasons", "", "| pbx | scenario | result | reason |", "|---|---|---|---|"]
        for r in notes:
            lines.append(
                f"| {r['pbx']} | {r['scenario']} | {STATUS_LABEL[r['status']]} | {one_line(r['reason'])} |"
            )
        lines.append("")
    return "\n".join(lines)


def main(argv):
    parser = argparse.ArgumentParser(description="Build the interop report from the per-test result files")
    parser.add_argument("--records", required=True, type=Path)
    parser.add_argument("--expected", required=True, type=Path)
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--summary", type=Path)
    parser.add_argument("--require-matrix", action="store_true")
    args = parser.parse_args(argv)

    expected = parse_expected(args.expected.read_text(encoding="utf-8"))
    pairs = matrix_pairs(expected) if args.require_matrix else expected
    if not pairs:
        print("the expected test list is empty", file=sys.stderr)
        return 2
    results = collect(pairs, set(expected), args.records)
    counts = {status: sum(1 for r in results if r["status"] == status) for status in STATUS_LABEL}
    report = {
        "generated": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "counts": counts,
        "pbxs": unique(r["pbx"] for r in results),
        "scenarios": unique(r["scenario"] for r in results),
        "results": results,
    }
    args.out.mkdir(parents=True, exist_ok=True)
    (args.out / "report.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    text = markdown(results, counts)
    (args.out / "report.md").write_text(text + "\n", encoding="utf-8")
    print(text)
    if args.summary:
        with args.summary.open("a", encoding="utf-8") as summary:
            summary.write(text + "\n")
    return 1 if counts[FAIL] else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
