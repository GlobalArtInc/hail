mod admin;
mod cli;
mod device;
mod http;
mod pbx;
mod peer;
mod report;
mod seed;
mod settings;
#[allow(dead_code)]
#[path = "../interop/sip.rs"]
mod sip;
#[allow(dead_code)]
#[path = "../interop/wav.rs"]
mod wav;

use std::os::unix::fs::DirBuilderExt;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use admin::Console;
use cli::Cli;
use pbx::Pbx;
use peer::{PEER_USER, Sipp};
use report::Report;
use seed::{SIP_DOMAIN, SIP_PASSWORD, SIP_USER, USER_EMAIL};
use settings::Settings;

const REVOKE_BUDGET: Duration = Duration::from_secs(5);
const WRONG_PASSWORD: &str = "this-is-not-the-password";

struct Work(PathBuf);

impl Work {
    fn new() -> Work {
        let root = std::env::temp_dir().join(format!("hail-e2e-{}", std::process::id()));
        let mut builder = std::fs::DirBuilder::new();
        builder.mode(0o700).recursive(true);
        builder.create(&root).expect("work directory");
        Work(root)
    }

    fn private_dir(&self, name: &str) -> PathBuf {
        let dir = self.0.join(name);
        let mut builder = std::fs::DirBuilder::new();
        builder.mode(0o700).recursive(true);
        builder.create(&dir).expect("private directory");
        dir
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn panic_text(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(text) = payload.downcast_ref::<String>() {
        text.clone()
    } else if let Some(text) = payload.downcast_ref::<&str>() {
        (*text).to_owned()
    } else {
        "the test panicked".to_owned()
    }
}

fn files_under(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir)
        .expect("read the data directory")
        .flatten()
    {
        let path = entry.path();
        if path.is_dir() {
            files_under(&path, found);
        } else {
            found.push(path);
        }
    }
}

fn contains(haystack: &[u8], needle: &str) -> bool {
    !needle.is_empty()
        && haystack
            .windows(needle.len())
            .any(|window| window == needle.as_bytes())
}

fn device_ids(console: &Console, user_id: &str, status: &str) -> Vec<String> {
    let listed = console
        .get(&format!("/devices?user_id={user_id}&status={status}"))
        .json();
    listed["items"]
        .as_array()
        .expect("device list")
        .iter()
        .map(|item| item["id"].as_str().expect("device id").to_owned())
        .collect()
}

fn calls_are_empty(state: &Value) -> bool {
    state["calls"] == json!([])
}

fn run(settings: &Settings, report: &mut Report) {
    let pbx = Pbx::new(&settings.pbx_container);
    let user_password = settings.secret("user_password");
    let work = Work::new();
    let data = work.private_dir("data");
    let audio = work.private_dir("audio");
    let sipp_out = settings.report_dir.join("sipp");
    std::fs::create_dir_all(&sipp_out).expect("sipp directory");
    wav::write_tone(&audio.join("source.wav"), 1000.0);

    let console = Console::sign_in(settings, &settings.secret("admin_new_password"));
    let user_id = seed::run(&console, &user_password);
    report.pass(
        "seed",
        "the administrator signed in on the hosted page (forced password change included) and created the SIP server, the user, the account, the assignment, the password method and the organisation policy through /api/v1/admin",
    );

    let discovery = http::send(settings.port, "GET", "/.well-known/hail", &[], &[]).json();
    assert_eq!(discovery["issuer"], settings.issuer.as_str());
    assert_eq!(
        discovery["dev_mode"], false,
        "the server is in development mode"
    );
    assert!(
        discovery["auth_methods"]
            .as_array()
            .is_some_and(|methods| methods
                .iter()
                .any(|method| method["id"] == "local" && method["flow"] == "challenge")),
        "the discovery document lists no password challenge method"
    );
    report.pass(
        "production_mode",
        "GET /.well-known/hail: dev_mode false, issuer equals the public URL, method local with flow challenge",
    );

    let registers_before = pbx.registers(SIP_USER).len();
    let accepted_before = pbx.accepted_registers(SIP_USER);
    let mut cli = Cli::start(settings, "main", &data, &audio);
    cli.sign_in(&settings.issuer, USER_EMAIL, WRONG_PASSWORD);
    cli.wait_for("the refusal of the wrong password", |state| {
        !state["signIn"]["challenge"]["error"].is_null()
    });
    assert_eq!(
        cli.state()["signIn"]["challenge"]["error"]["code"],
        "invalid_credentials",
        "the wrong password was refused for another reason: {}",
        cli.state()["signIn"]["challenge"]["error"]
    );
    assert_eq!(cli.state()["signIn"]["step"], "challenge");
    assert_eq!(cli.state()["session"]["kind"], "none");
    assert_eq!(cli.state()["accounts"], json!([]));
    sleep(Duration::from_secs(3));
    assert_eq!(
        pbx.registers(SIP_USER).len(),
        registers_before,
        "the PBX saw a REGISTER after a refused sign-in"
    );
    report.pass(
        "wrong_password",
        &format!(
            "sign-in stayed on the password step with error invalid_credentials; session none, no accounts, REGISTER count at the PBX unchanged ({registers_before})"
        ),
    );

    cli.answer(USER_EMAIL, &user_password);
    cli.wait_for("the session", |state| {
        state["session"]["kind"] == "signed_in"
    });
    assert_eq!(cli.state()["session"]["server"]["devMode"], false);
    report.pass(
        "sign_in",
        "session signed_in through signin_answer, server devMode false in the state",
    );

    cli.wait_for("the provisioned account and the user", |state| {
        state["accounts"]
            .as_array()
            .is_some_and(|list| !list.is_empty())
            && !state["user"].is_null()
    });
    assert_eq!(cli.state()["user"]["email"], USER_EMAIL);
    let account = cli.state()["accounts"][0].clone();
    assert_eq!(cli.state()["accounts"].as_array().map(Vec::len), Some(1));
    assert_eq!(account["kind"], "provisioned");
    assert!(
        account["address"]
            .as_str()
            .is_some_and(|address| address.contains(&format!("{SIP_USER}@{SIP_DOMAIN}"))),
        "unexpected account address {}",
        account["address"]
    );
    assert_eq!(cli.state()["manualPolicy"], "deny");
    let account_id = account["id"].as_str().expect("account id").to_owned();
    report.pass(
        "account_received",
        &format!(
            "one provisioned account {} (label {}), manualPolicy deny from the organisation policy",
            account["address"], account["label"]
        ),
    );

    cli.wait_for("the account to register", |state| {
        state["accounts"][0]["status"] == "registered"
    });
    let deadline = Instant::now() + settings.wait;
    let contact = loop {
        if let Some(line) = pbx.contact(SIP_USER) {
            break line;
        }
        assert!(
            Instant::now() < deadline,
            "the PBX holds no contact for {SIP_USER}"
        );
        sleep(Duration::from_millis(500));
    };
    assert!(
        contact.to_ascii_lowercase().contains("transport=tls"),
        "the contact at the PBX is not a TLS contact: {contact}"
    );
    assert!(pbx.registers(SIP_USER).len() > registers_before);
    assert!(pbx.accepted_registers(SIP_USER) > accepted_before);
    report.pass(
        "registered",
        &format!(
            "status registered; asterisk: pjsip show contacts lists {}; the log shows {} REGISTER requests and {} answered 200",
            contact.trim(),
            pbx.registers(SIP_USER).len() - registers_before,
            pbx.accepted_registers(SIP_USER) - accepted_before
        ),
    );

    let peer = Sipp::start(settings, &sipp_out);
    let invites_before = pbx.invites(PEER_USER);
    let started = cli.must(
        "call_dial",
        json!({ "accountId": account_id, "target": PEER_USER }),
    );
    let call_id = started["callId"].as_str().expect("call id").to_owned();
    cli.wait_for("the call to be established", |state| {
        state["calls"].as_array().is_some_and(|list| {
            list.iter()
                .any(|call| call["id"] == call_id && call["phase"] == "established")
        })
    });
    assert!(
        pbx.invites(PEER_USER) > invites_before,
        "the PBX logged no INVITE for {PEER_USER}"
    );
    sleep(Duration::from_secs(2));
    cli.must("call_hangup", json!({ "callId": call_id }));
    cli.wait_for("the call to end", calls_are_empty);
    assert!(
        cli.state()["lastCallFailure"].is_null(),
        "the call left a failure"
    );
    let exit = peer.exit_code(settings.wait);
    assert_eq!(
        exit,
        0,
        "the SIPp peer did not see ACK and BYE: {}",
        peer.log()
    );
    report.pass(
        "call",
        "call to 1006 through Asterisk: established in hail-cli, INVITE logged by the PBX, hangup ended the call, SIPp saw ACK and BYE and exited 0; media not asserted",
    );

    let mine = device_ids(&console, &user_id, "active");
    assert_eq!(
        mine.len(),
        1,
        "expected one active device, found {}",
        mine.len()
    );
    let cli_device = mine[0].clone();
    let second = device::sign_in(settings, USER_EMAIL, &user_password);
    assert_ne!(second.id, cli_device);
    let second = device::rotate(settings, &second);
    assert_eq!(
        device::profile_status(settings, &second),
        200,
        "the access token of the second device does not work before the revocation"
    );
    let revoked = console.call(
        "POST",
        &format!("/devices/{}/revoke", second.id),
        None,
        None,
        200,
    );
    assert_eq!(revoked.json()["status"], "revoked");
    let profile = device::profile_status(settings, &second);
    let (refresh_status, refresh_error) = device::refresh(settings, &second);
    assert_eq!(
        profile, 401,
        "the access token of a revoked device still works"
    );
    assert_eq!(
        (refresh_status, refresh_error.as_str()),
        (400, "invalid_grant")
    );
    report.pass(
        "old_token",
        &format!(
            "second device (signed in over raw HTTP, because hail-cli exposes no tokens): refresh grant answered 200 and the new access token 200 before the revocation; after it GET /api/v1/me/profile answered {profile}, the rotated refresh token answered {refresh_status} {refresh_error}"
        ),
    );

    assert_eq!(
        cli.state()["accounts"][0]["status"],
        "registered",
        "hail-cli does not report the account as registered before the revocation"
    );
    assert!(
        pbx.contact(SIP_USER).is_some(),
        "the PBX holds no contact for {SIP_USER} before the revocation"
    );
    let unregisters_before = pbx.unregisters(SIP_USER);
    let revoked = console.call(
        "POST",
        &format!("/devices/{cli_device}/revoke"),
        None,
        None,
        200,
    );
    let revoked_at = Instant::now();
    assert_eq!(revoked.json()["status"], "revoked");
    while pbx.contact(SIP_USER).is_some() {
        assert!(
            revoked_at.elapsed() <= REVOKE_BUDGET,
            "the PBX still holds the contact {:?} after the revocation; hail-cli: {}",
            revoked_at.elapsed(),
            cli.brief()
        );
        sleep(Duration::from_millis(100));
    }
    let contact_gone = revoked_at.elapsed();
    assert!(
        contact_gone <= REVOKE_BUDGET,
        "the contact left the PBX {contact_gone:?} after the revocation, over the {REVOKE_BUDGET:?} budget"
    );
    let unregisters = pbx.unregisters(SIP_USER) - unregisters_before;
    assert!(
        unregisters > 0,
        "the contact left the PBX but the log shows no unregister REGISTER for {SIP_USER}"
    );
    report.pass(
        "revoke",
        &format!(
            "contact present before the revocation, gone from asterisk {:.1} s after it was answered (budget 5 s, measured with polling); {unregisters} unregister REGISTER seen in the PBX log",
            contact_gone.as_secs_f64()
        ),
    );

    let at = cli.wait_for_within("the revocation in hail-cli", REVOKE_BUDGET, |state| {
        state["session"]["revoked"] == true && state["accounts"] == json!([])
    });
    let wiped = at.saturating_duration_since(revoked_at);
    assert!(
        wiped <= REVOKE_BUDGET,
        "hail-cli took {wiped:?} to drop the accounts"
    );
    let when = if at <= revoked_at {
        "before the answer to the revocation request reached the test".to_owned()
    } else {
        format!(
            "{:.1} s after the answer to the revocation request",
            wiped.as_secs_f64()
        )
    };
    report.pass(
        "wiped",
        &format!("session.revoked true and no accounts, seen {when}"),
    );

    assert_eq!(
        cli.stop(),
        Some(0),
        "hail-cli did not stop cleanly after the revocation"
    );
    let again = Cli::start(settings, "again", &data, &audio);
    assert_eq!(again.state()["session"]["kind"], "none");
    assert_eq!(again.state()["accounts"], json!([]));
    assert_eq!(again.state()["signIn"]["step"], "address");
    let mut files = Vec::new();
    files_under(&data, &mut files);
    for file in &files {
        let bytes = std::fs::read(file).expect("read a data file");
        for (what, needle) in [
            ("the SIP password", SIP_PASSWORD),
            ("the user password", user_password.as_str()),
        ] {
            assert!(
                !contains(&bytes, needle),
                "{what} is stored in {}",
                file.display()
            );
        }
    }
    sleep(Duration::from_secs(2));
    assert!(
        pbx.contact(SIP_USER).is_none(),
        "the PBX holds a contact after the restart"
    );
    assert_eq!(again.stop(), Some(0));
    report.pass(
        "restart",
        &format!(
            "second start on the same data directory: session none, no accounts, sign-in step address; {} files in the data directory hold neither password; no contact at the PBX. The secret store is memory (hail-cli has no persistent store on Linux), so this shows the state and the data directory, not a deleted keychain item",
            files.len()
        ),
    );
}

#[test]
#[ignore = "needs the e2e stack: run scripts/e2e-tests.sh"]
fn vertical_slice() {
    let settings = Settings::load();
    let mut report = Report::new(settings.report_dir.clone());
    let outcome = catch_unwind(AssertUnwindSafe(|| run(&settings, &mut report)));
    if let Err(payload) = &outcome {
        report.fail(&sip::redact(&panic_text(payload.as_ref())));
    }
    report.write();
    if let Err(payload) = outcome {
        resume_unwind(payload);
    }
}
