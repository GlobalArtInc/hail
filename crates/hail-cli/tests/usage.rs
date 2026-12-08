mod support;

use std::process::Output;

use support::{TempDir, audio_dir, command, files_audio, once};

#[test]
fn version_prints_the_crate_version() {
    let outcome = once(&["version"]);
    assert_eq!(outcome.code, 0);
    assert_eq!(
        outcome.stdout.trim(),
        format!("hail-cli {}", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn a_wrong_command_line_exits_2_and_prints_the_usage() {
    for arguments in [
        &[][..],
        &["frobnicate"],
        &["run", "--secret-store", "file"],
        &["run", "--password", "hunter2-argv"],
    ] {
        let outcome = once(arguments);
        assert_eq!(outcome.code, 2, "{arguments:?}");
        assert!(outcome.stderr.contains("usage:"), "{arguments:?}");
        assert!(!outcome.stderr.contains("hunter2-argv"), "{arguments:?}");
        assert!(outcome.stdout.is_empty());
    }
}

#[test]
fn an_unknown_secret_store_in_the_environment_exits_2() {
    let output = command()
        .args(["run"])
        .env("HAIL_SECRET_STORE", "file")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
}

fn run_with(arguments: &[&str], environment: &[(&str, &str)]) -> Output {
    let data = TempDir::new();
    let mut run = command();
    run.args(["run", "--secret-store", "memory", "--data-dir"])
        .arg(data.path())
        .args(arguments);
    for (name, value) in environment {
        run.env(name, value);
    }
    run.output().unwrap()
}

fn audio_arg_in(parent: &TempDir, name: &str) -> String {
    let dir = parent.path().join(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("source.wav"), b"").unwrap();
    format!("files:{}", dir.display())
}

#[test]
fn a_bad_engine_setting_exits_2_before_the_client_starts() {
    let without_source = TempDir::new();
    let without_source_arg = format!("files:{}", without_source.path().display());
    let parent = TempDir::new();
    let spaced = audio_arg_in(&parent, "with space");
    let comma = audio_arg_in(&parent, "with,comma");
    let semicolon = audio_arg_in(&parent, "with;semicolon");
    let long = audio_arg_in(&parent, &"x".repeat(120));
    for (arguments, environment) in [
        (vec!["--audio", "speakers"], vec![]),
        (vec!["--audio", "files:relative/dir"], vec![]),
        (vec!["--audio", "files:/nonexistent/hail-audio"], vec![]),
        (vec!["--audio", without_source_arg.as_str()], vec![]),
        (vec!["--audio", spaced.as_str()], vec![]),
        (vec!["--audio", comma.as_str()], vec![]),
        (vec!["--audio", semicolon.as_str()], vec![]),
        (vec!["--audio", long.as_str()], vec![]),
        (vec![], vec![("HAIL_AUDIO", spaced.as_str())]),
        (vec!["--sip-ca", "/nonexistent/hail-ca.pem"], vec![]),
        (vec![], vec![("HAIL_AUDIO", "speakers")]),
        (vec![], vec![("HAIL_AUDIO", without_source_arg.as_str())]),
        (vec![], vec![("HAIL_SIP_CA", "/nonexistent/hail-ca.pem")]),
    ] {
        let output = run_with(&arguments, &environment);
        assert_eq!(
            output.status.code(),
            Some(2),
            "{arguments:?} {environment:?}"
        );
        assert!(output.stdout.is_empty(), "{arguments:?} {environment:?}");
    }
}

#[test]
fn the_audio_flag_wins_over_the_environment_and_the_environment_alone_works() {
    let audio = audio_dir();
    let wanted = files_audio(&audio);
    for (arguments, environment) in [
        (
            vec!["--audio", wanted.as_str()],
            vec![("HAIL_AUDIO", "speakers")],
        ),
        (vec![], vec![("HAIL_AUDIO", wanted.as_str())]),
    ] {
        let output = run_with(&arguments, &environment);
        assert_eq!(
            output.status.code(),
            Some(0),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(String::from_utf8_lossy(&output.stdout).contains(r#""type":"snapshot""#));
    }
}

#[cfg(target_os = "linux")]
#[test]
fn without_file_audio_linux_exits_1_with_the_engine_message() {
    let output = run_with(&[], &[]);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("no platform audio driver"), "{stderr}");
}
