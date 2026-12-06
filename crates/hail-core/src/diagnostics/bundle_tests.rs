use std::path::PathBuf;
use std::time::UNIX_EPOCH;

use super::DiagnosticsError;
use super::bundle::{self, BundleInputs, Entry, Limits};
use super::redact::{NumberPolicy, Redactor};
use super::sip_trace::SipTraceStatus;
use super::tar::BLOCK;
use super::test_dir::TempDir;
use super::writer::{LOG_FILE, MAX_LOG_FILE_BYTES};
use super::{BundleInfo, ROTATED_LOG_FILE};

fn log_dir() -> TempDir {
    let dir = TempDir::new("bundle-unit");
    std::fs::create_dir_all(logs(&dir)).unwrap();
    dir
}

fn logs(dir: &TempDir) -> PathBuf {
    dir.path().join("logs")
}

fn build(dir: &TempDir, limits: Limits) -> (Vec<u8>, bool) {
    let redactor = Redactor::new(NumberPolicy::Keep);
    let info = BundleInfo::new("0.1.0");
    let directory = logs(dir);
    let inputs = BundleInputs {
        redactor: &redactor,
        settings: Vec::new(),
        sip_trace: SipTraceStatus::Off,
        log_dir: &directory,
        info: &info,
        created: UNIX_EPOCH,
        limits,
    };
    bundle::build(&inputs).unwrap()
}

fn entry(archive: &[u8], name: &str) -> Option<String> {
    let mut at = 0;
    while at + BLOCK <= archive.len() && archive[at] != 0 {
        let header = &archive[at..at + BLOCK];
        let size_text = std::str::from_utf8(&header[124..136]).unwrap();
        let size = usize::from_str_radix(size_text.trim_end_matches(['\0', ' ']), 8).unwrap();
        let content = &archive[at + BLOCK..at + BLOCK + size];
        let entry_name = header.split(|byte| *byte == 0).next().unwrap();
        if entry_name == name.as_bytes() {
            return Some(String::from_utf8(content.to_vec()).unwrap());
        }
        at += BLOCK + size.div_ceil(BLOCK) * BLOCK;
    }
    None
}

fn manifest(archive: &[u8]) -> serde_json::Value {
    serde_json::from_str(&entry(archive, "hail-diagnostics/manifest.json").unwrap()).unwrap()
}

#[test]
fn oversized_logs_are_cut_to_the_bundle_limit_keeping_the_newest_lines() {
    let dir = log_dir();
    let mut log = String::from("first line\n");
    for index in 0..2000 {
        log.push_str(&format!("{index:06} {}\n", ".".repeat(120)));
    }
    log.push_str("newest line\n");
    std::fs::write(logs(&dir).join(LOG_FILE), &log).unwrap();
    let limits = Limits {
        bundle: 64 * 1024,
        log_read: 96 * 1024,
    };

    let (archive, truncated) = build(&dir, limits);

    assert!(truncated);
    assert!(archive.len() <= limits.bundle);
    let kept = entry(&archive, "hail-diagnostics/logs/hail.log").unwrap();
    assert!(kept.ends_with("newest line\n"));
    assert!(!kept.contains("first line"));
    for line in kept.lines().filter(|line| *line != "newest line") {
        let whole = line.len() == 127 && line.as_bytes()[..6].iter().all(u8::is_ascii_digit);
        assert!(whole, "partial line kept: {line:?}");
    }
    assert_eq!(manifest(&archive)["logs_truncated"], true);
}

#[test]
fn default_limits_cap_the_bundle_at_eight_mebibytes() {
    let limits = Limits::default();

    assert_eq!(bundle::MAX_BUNDLE_BYTES, 8 * 1024 * 1024);
    assert_eq!(limits.bundle, bundle::MAX_BUNDLE_BYTES);
    assert_eq!(limits.log_read, 2 * MAX_LOG_FILE_BYTES);
}

#[cfg(unix)]
#[test]
fn log_that_is_a_symbolic_link_is_skipped_and_reported() {
    let dir = log_dir();
    let outside = dir.path().join("outside.txt");
    std::fs::write(&outside, "outside-marker ordinary text\n").unwrap();
    std::os::unix::fs::symlink(&outside, logs(&dir).join(LOG_FILE)).unwrap();
    std::fs::write(logs(&dir).join(ROTATED_LOG_FILE), "rotated-marker\n").unwrap();

    let (archive, _) = build(&dir, Limits::default());

    assert!(entry(&archive, "hail-diagnostics/logs/hail.log").is_none());
    assert!(
        !archive
            .windows(14)
            .any(|window| window == b"outside-marker")
    );
    let manifest = manifest(&archive);
    assert_eq!(manifest["skipped_logs"], serde_json::json!([LOG_FILE]));
    assert_eq!(
        manifest["logs"],
        serde_json::json!(["hail-diagnostics/logs/hail.log.1"])
    );
}

#[test]
fn entry_that_redaction_would_still_change_is_refused() {
    let redactor = Redactor::new(NumberPolicy::Keep);
    let entries = [
        Entry {
            name: "hail-diagnostics/settings.txt",
            content: "ui.theme = \"dark\"\n".to_owned(),
        },
        Entry {
            name: "hail-diagnostics/logs/hail.log",
            content: "login password=hunter2-secret\n".to_owned(),
        },
    ];

    let refused = bundle::pack(&redactor, &entries, 0).unwrap_err();

    assert!(matches!(
        refused,
        DiagnosticsError::RedactionUnstable("hail-diagnostics/logs/hail.log")
    ));
}

fn filler(bytes: usize) -> String {
    let line = "older ordinary diagnostics line\n";
    line.repeat(bytes / line.len())
}

#[test]
fn private_key_cut_by_the_log_read_limit_does_not_leak_its_body() {
    let dir = log_dir();
    let body: Vec<String> = (0..40)
        .map(|index| format!("PEMBODY{index:02}{}", "A".repeat(56)))
        .collect();
    let tail: String = (0..10)
        .map(|index| format!("tail line {index}\n"))
        .collect();
    let log = format!(
        "{}key follows\n-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----\nafter the key\n{tail}",
        filler(300 * 1024),
        body.join("\n"),
    );
    std::fs::write(logs(&dir).join(LOG_FILE), &log).unwrap();
    let limits = Limits {
        bundle: bundle::MAX_BUNDLE_BYTES,
        log_read: u64::try_from("after the key\n".len() + tail.len() + 20 * 65).unwrap(),
    };

    let (archive, truncated) = build(&dir, limits);

    assert!(truncated);
    let kept = entry(&archive, "hail-diagnostics/logs/hail.log").unwrap();
    assert!(!kept.contains("PEMBODY"), "key body leaked: {kept:?}");
    assert!(kept.starts_with("after the key\n"), "{kept:?}");
    assert!(kept.ends_with("tail line 9\n"));
}

#[test]
fn cut_inside_a_multi_line_record_skips_its_indented_lines() {
    let dir = log_dir();
    let tail: String = (0..10)
        .map(|index| format!("tail line {index}\n"))
        .collect();
    let first = "cred: Bearer(\n";
    let rest = format!("    \"SEKRET9\",\n)\n{tail}");
    let log = format!("{}{first}{rest}", filler(300 * 1024));
    std::fs::write(logs(&dir).join(LOG_FILE), &log).unwrap();

    for inside in 1..first.len() {
        let limits = Limits {
            bundle: bundle::MAX_BUNDLE_BYTES,
            log_read: u64::try_from(rest.len() + inside).unwrap(),
        };

        let (archive, truncated) = build(&dir, limits);

        assert!(truncated);
        let kept = entry(&archive, "hail-diagnostics/logs/hail.log").unwrap();
        assert!(!kept.contains("SEKRET9"), "cut {inside}: {kept:?}");
        assert_eq!(kept, format!(")\n{tail}"), "cut {inside}");
    }
}

#[test]
fn cuts_inside_multibyte_characters_keep_only_whole_lines() {
    let dir = log_dir();
    let line = |index: usize| format!("{index:05} {}\n", "ж😀".repeat(10));
    let log: String = (0..6000).map(line).collect();
    std::fs::write(logs(&dir).join(LOG_FILE), &log).unwrap();

    for shift in 0..8 {
        let limits = Limits {
            bundle: 64 * 1024 + shift,
            log_read: 48 * 1024 + u64::try_from(shift).unwrap(),
        };

        let (archive, truncated) = build(&dir, limits);

        assert!(truncated);
        let kept = entry(&archive, "hail-diagnostics/logs/hail.log").unwrap();
        assert!(kept.ends_with(&line(5999)));
        for kept_line in kept.lines() {
            let index: usize = kept_line[..5].parse().unwrap();
            assert_eq!(format!("{kept_line}\n"), line(index), "shift {shift}");
        }
    }
}
