mod support;

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::Stdio;

use serde_json::{Value, json};
use support::discovery::{FakeDiscovery, credentials_step};
use support::{
    LOOPBACK_WARNING, Run, TempDir, audio_dir, command, files_audio, files_containing,
    wait_for_exit_while,
};

#[test]
fn the_first_snapshot_names_the_secret_store_backend() {
    let mut run = Run::start("memory");
    let first = run.next();
    assert_eq!(first["type"], "snapshot");
    assert_eq!(first["state"]["secretStore"]["backend"], "memory");
    assert_eq!(first["state"]["secretStore"]["reason"], Value::Null);
    run.close_stdin();
    let (status, _, _) = run.finish();
    assert_eq!(status.code(), Some(0));
}

fn first_backend(secret_store: Option<&str>, environment: Option<&str>) -> Value {
    let mut run = Run::spawn(secret_store, environment, &[]);
    let first = run.next();
    assert_eq!(first["type"], "snapshot");
    run.close_stdin();
    let (status, _, _) = run.finish();
    assert_eq!(status.code(), Some(0));
    first["state"]["secretStore"].clone()
}

#[test]
fn the_flag_wins_over_the_environment() {
    let store = first_backend(Some("memory"), Some("file"));
    assert_eq!(store["backend"], "memory");
}

#[test]
fn the_environment_alone_selects_the_secret_store() {
    let store = first_backend(None, Some("memory"));
    assert_eq!(store["backend"], "memory");
    assert_eq!(store["reason"], Value::Null);
}

#[test]
fn auto_names_a_real_backend_or_ephemeral_with_its_reason() {
    let store = first_backend(Some("auto"), None);
    match store["backend"].as_str().unwrap() {
        "ephemeral" => assert!(store["reason"].is_string(), "{store}"),
        "data_protection_keychain" | "secret_service" | "login_keychain" => {
            assert_eq!(store["reason"], Value::Null, "{store}")
        }
        other => panic!("unexpected backend {other}"),
    }
}

#[test]
fn a_request_gets_a_result_with_its_id_and_shutdown_stops_cleanly() {
    let mut run = Run::start("memory");
    run.send(r#"{"id":"7","cmd":"core_status"}"#);
    let result = run.next_result();
    assert_eq!(result["id"], "7");
    assert_eq!(result["ok"], true);
    assert_eq!(result["value"]["status"], "running");
    run.send(r#"{"id":"9","cmd":"shutdown"}"#);
    let farewell = run.next_result();
    assert_eq!(farewell["id"], "9");
    assert_eq!(farewell["ok"], true);
    let (status, _, _) = run.finish();
    assert_eq!(status.code(), Some(0));
}

#[test]
fn end_of_input_answers_what_was_sent_and_exits_0() {
    let mut run = Run::start("memory");
    run.send(r#"{"id":"1","cmd":"core_status"}"#);
    run.close_stdin();
    assert_eq!(run.next_result()["id"], "1");
    let (status, _, _) = run.finish();
    assert_eq!(status.code(), Some(0));
}

#[test]
fn bad_lines_are_answered_and_the_loop_keeps_running() {
    let mut run = Run::start("memory");
    let oversized = format!(
        r#"{{"id":"x","cmd":"core_status","args":"{}"}}"#,
        "a".repeat(70_000)
    );
    for line in [
        "this is not json",
        r#"{"id":"2","cmd":"no_such_command"}"#,
        r#"{"id":"3","cmd":"call_dial","args":{"accountId":"a"}}"#,
        &oversized,
    ] {
        run.send(line);
    }
    run.send(r#"{"id":"5","cmd":"core_status"}"#);
    let answers: Vec<Value> = (0..5).map(|_| run.next_result()).collect();
    let ids: Vec<&Value> = answers.iter().map(|answer| &answer["id"]).collect();
    assert_eq!(
        ids,
        [
            &Value::Null,
            &json!("2"),
            &json!("3"),
            &Value::Null,
            &json!("5")
        ]
    );
    for answer in &answers[..4] {
        assert_eq!(answer["ok"], false);
        assert_eq!(answer["error"], "invalid_argument");
    }
    assert_eq!(answers[4]["ok"], true);
    let (status, _, _) = run.finish();
    assert_eq!(status.code(), Some(0));
}

#[test]
fn a_refused_request_is_a_result_and_secrets_in_it_are_never_printed() {
    let mut run = Run::start("memory");
    run.send(r#"{"id":"1","cmd":"signin_answer","args":{"stepId":"s1","values":{"password":"answer-secret-4471"}}}"#);
    run.send(r#"{"id":"2","cmd":"manual_create","args":{"username":"u","domain":"d.example","transport":"bogus","srtp":"required","password":"manual-secret-5582"}}"#);
    let first = run.next_result();
    let second = run.next_result();
    assert_eq!(first["ok"], false);
    assert_eq!(second["ok"], false);
    let (status, stdout, stderr) = run.finish();
    assert_eq!(status.code(), Some(0));
    for secret in ["answer-secret-4471", "manual-secret-5582"] {
        assert!(!stdout.contains(secret), "{stdout}");
        assert!(!stderr.contains(secret), "{stderr}");
    }
    assert!(!stderr.contains("signin_answer"), "{stderr}");
}

fn until_sign_in(run: &mut Run, wanted: impl Fn(&Value) -> bool) -> Value {
    loop {
        let message = run.next();
        if message["type"] == "slice" && message["slice"] == "signIn" && wanted(&message["value"]) {
            return message["value"].clone();
        }
    }
}

#[test]
fn a_password_answered_through_stdin_reaches_the_server_and_is_never_printed_or_stored() {
    const PASSWORD: &str = "pw-SECRET-7731-xyz";
    let server = FakeDiscovery::challenging(vec![credentials_step(false), credentials_step(true)]);
    let mut run = Run::start_with("memory", &["--allow-loopback-http"]);
    run.send(
        &json!({"id":"1","cmd":"signin_discover","args":{"address":server.origin}}).to_string(),
    );
    let step = until_sign_in(&mut run, |value| {
        value["step"] == "challenge" && value["busy"] == false
    });
    assert_eq!(step["challenge"]["stepId"], "credentials");
    run.send(
        &json!({"id":"2","cmd":"signin_answer","args":{"stepId":"credentials","values":{"username":"alice@example.org","password":PASSWORD}}})
            .to_string(),
    );
    let answered = loop {
        let result = run.next_result();
        if result["id"] == "2" {
            break result;
        }
    };
    assert_eq!(answered["ok"], true, "{answered}");
    let rejected = run.seen.iter().any(|line| {
        let message: Value = serde_json::from_str(line).unwrap();
        message["slice"] == "signIn"
            && message["value"]["challenge"]["error"]["code"] == "invalid_credentials"
    });
    assert!(rejected, "the server error did not reach the signIn slice");
    let sent = server.challenges.lock().unwrap().clone();
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert!(
        sent[1].contains(PASSWORD),
        "the server did not get the password"
    );
    let (status, stdout, stderr, dir) = run.finish_keeping_dir();
    assert_eq!(status.code(), Some(0), "{stderr}");
    assert!(!stdout.contains(PASSWORD), "{stdout}");
    assert!(!stderr.contains(PASSWORD), "{stderr}");
    assert_eq!(
        files_containing(dir.path(), PASSWORD),
        Vec::<PathBuf>::new()
    );
}

#[test]
fn the_result_follows_the_state_messages_of_its_effect() {
    let mut run = Run::start("memory");
    run.send(r#"{"id":"1","cmd":"call_set_dnd","args":{"enabled":true}}"#);
    let result = run.next_result();
    assert_eq!(result["ok"], true, "{result}");
    let messages: Vec<Value> = run
        .seen
        .iter()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let slice = messages
        .iter()
        .position(|message| message["type"] == "slice" && message["slice"] == "doNotDisturb")
        .expect("no doNotDisturb slice");
    assert_eq!(messages[slice]["value"], true);
    assert!(slice < messages.len() - 1, "{messages:?}");
}

#[test]
fn a_closed_stdout_stops_the_process_cleanly() {
    let dir = TempDir::new();
    let audio = audio_dir();
    let mut child = command()
        .args(["run", "--secret-store", "memory", "--audio"])
        .arg(files_audio(&audio))
        .arg("--data-dir")
        .arg(dir.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut first = String::new();
    stdout.read_line(&mut first).unwrap();
    drop(stdout);
    let mut stdin = child.stdin.take().unwrap();
    let status = wait_for_exit_while(&mut child, || {
        let _ = stdin.write_all(b"{\"id\":\"1\",\"cmd\":\"core_status\"}\n");
        let _ = stdin.flush();
    });
    assert_eq!(status.code(), Some(0));
}

#[test]
fn a_second_sign_in_step_while_one_runs_is_busy() {
    let server = FakeDiscovery::gated();
    let mut run = Run::start_with("memory", &["--allow-loopback-http"]);
    run.send(
        &json!({"id":"1","cmd":"signin_discover","args":{"address":server.origin}}).to_string(),
    );
    until_sign_in(&mut run, |value| value["busy"] == true);
    run.send(
        &json!({"id":"2","cmd":"signin_discover","args":{"address":server.origin}}).to_string(),
    );
    let second = run.next_result();
    assert_eq!(second["id"], "2");
    assert_eq!(second["ok"], false);
    assert_eq!(second["error"], "busy");
    server.release();
    let first = run.next_result();
    assert_eq!(first["id"], "1");
    assert_eq!(first["ok"], true, "{first}");
    let (status, _, _) = run.finish();
    assert_eq!(status.code(), Some(0));
}

#[test]
fn loopback_http_is_refused_without_the_flag_and_warned_about_once_with_it() {
    let server = FakeDiscovery::challenging(vec![credentials_step(false)]);
    let discover = json!({"id":"1","cmd":"signin_discover","args":{"address":server.origin}});
    let mut plain = Run::start("memory");
    plain.send(&discover.to_string());
    until_sign_in(&mut plain, |value| value["step"] == "failed");
    let (status, _, stderr) = plain.finish();
    assert_eq!(status.code(), Some(0));
    assert!(!stderr.contains(LOOPBACK_WARNING), "{stderr}");
    let mut allowed = Run::start_with("memory", &["--allow-loopback-http"]);
    allowed.send(&discover.to_string());
    until_sign_in(&mut allowed, |value| value["step"] == "challenge");
    let (status, _, stderr) = allowed.finish();
    assert_eq!(status.code(), Some(0));
    assert_eq!(stderr.matches(LOOPBACK_WARNING).count(), 1, "{stderr}");
}
