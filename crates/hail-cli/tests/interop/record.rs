use std::path::Path;

use serde_json::json;

pub const PASS: &str = "pass";
pub const FAIL: &str = "fail";
pub const SKIP: &str = "skip";

pub struct Outcome<'a> {
    pub pbx: &'a str,
    pub scenario: &'a str,
    pub status: &'a str,
    pub reason: &'a str,
    pub detail: &'a [String],
    pub seconds: f64,
}

pub fn write(report_dir: &Path, outcome: &Outcome, artifacts: &[(String, String)]) {
    let records = report_dir.join("records");
    std::fs::create_dir_all(&records).expect("records directory");
    let name = format!("{}-{}", outcome.pbx, outcome.scenario);
    let value = json!({
        "pbx": outcome.pbx,
        "scenario": outcome.scenario,
        "status": outcome.status,
        "reason": outcome.reason,
        "detail": outcome.detail,
        "seconds": (outcome.seconds * 10.0).round() / 10.0,
    });
    std::fs::write(
        records.join(format!("{name}.json")),
        serde_json::to_vec_pretty(&value).expect("record"),
    )
    .expect("write the record");
    if outcome.status == FAIL && !artifacts.is_empty() {
        let dir = report_dir.join("artifacts").join(&name);
        std::fs::create_dir_all(&dir).expect("artifacts directory");
        for (file, text) in artifacts {
            std::fs::write(dir.join(file), text).expect("write an artifact");
        }
    }
}
