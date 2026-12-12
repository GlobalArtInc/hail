use std::path::PathBuf;

use serde_json::json;

pub const STEPS: [(&str, &str); 11] = [
    (
        "seed",
        "seed through the admin API: SIP server, user, account, assignment, method, policy",
    ),
    (
        "production_mode",
        "discovery of the compose server reports dev_mode false and the password method",
    ),
    (
        "wrong_password",
        "a wrong password does not sign in, no account appears, the PBX sees no REGISTER",
    ),
    (
        "sign_in",
        "the right password signs in through the challenge form",
    ),
    (
        "account_received",
        "hail-cli receives the provisioned account and the policy",
    ),
    (
        "registered",
        "the account registers over TLS and the PBX holds the contact and logged the REGISTER",
    ),
    ("call", "a call to the SIPp peer connects and ends cleanly"),
    ("old_token", "a revoked device cannot use its old tokens"),
    (
        "revoke",
        "device revoked by the administrator: the PBX drops the registration within 5 seconds",
    ),
    (
        "wiped",
        "hail-cli drops the accounts and reports the revocation",
    ),
    (
        "restart",
        "hail-cli started again on the same data directory starts signed out and its data directory holds no password (the memory secret store forgets tokens on every start)",
    ),
];

pub struct Report {
    dir: PathBuf,
    rows: Vec<(String, String, String)>,
}

impl Report {
    pub fn new(dir: PathBuf) -> Report {
        std::fs::create_dir_all(&dir).expect("report directory");
        Report {
            dir,
            rows: Vec::new(),
        }
    }

    pub fn pass(&mut self, id: &str, observed: &str) {
        println!("e2e {id}: pass: {observed}");
        self.rows
            .push((id.to_owned(), "pass".to_owned(), observed.to_owned()));
    }

    pub fn current(&self) -> &str {
        STEPS
            .iter()
            .map(|(id, _)| *id)
            .find(|id| !self.rows.iter().any(|(done, _, _)| done == id))
            .unwrap_or("done")
    }

    pub fn fail(&mut self, reason: &str) {
        let id = self.current().to_owned();
        println!("e2e {id}: FAIL: {reason}");
        self.rows.push((id, "fail".to_owned(), reason.to_owned()));
    }

    pub fn write(&mut self) {
        let mut entries = Vec::new();
        let mut table = String::from("| step | result | observed |\n|---|---|---|\n");
        for (id, title) in STEPS {
            let (status, detail) = self
                .rows
                .iter()
                .find(|(done, _, _)| done == id)
                .map_or(("not run", ""), |(_, status, detail)| {
                    (status.as_str(), detail.as_str())
                });
            let detail = detail.replace('\n', " ").replace('|', "/");
            table.push_str(&format!("| {id}: {title} | {status} | {detail} |\n"));
            entries
                .push(json!({ "step": id, "title": title, "status": status, "observed": detail }));
        }
        std::fs::write(
            self.dir.join("report.json"),
            serde_json::to_vec_pretty(&json!({ "steps": entries })).expect("report"),
        )
        .expect("write report.json");
        std::fs::write(self.dir.join("report.md"), table).expect("write report.md");
    }
}
