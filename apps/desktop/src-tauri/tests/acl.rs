mod common;

use std::collections::BTreeSet;
use std::fs;

use common::{config, json, root};
use serde_json::Value;

const FORBIDDEN_PERMISSION_PREFIXES: &[&str] = &[
    "shell:",
    "fs:",
    "http:",
    "dialog:",
    "opener:",
    "process:",
    "updater:",
    "global-shortcut:",
    "clipboard-manager:",
    "core:webview:",
    "core:app:",
    "core:path:",
    "core:resources:",
    "core:menu:",
    "core:tray:",
    "core:image:",
];

const WINDOW_PERMISSION_PREFIX: &str = "core:window:";

const MAIN_WINDOW_PERMISSIONS: &[&str] = &[
    "core:window:allow-start-dragging",
    "core:window:allow-internal-toggle-maximize",
];

const MAIN_PERMISSIONS: &[&str] = &[
    "core:event:allow-listen",
    "core:event:allow-unlisten",
    "core:window:allow-start-dragging",
    "core:window:allow-internal-toggle-maximize",
    "allow-core-start",
    "allow-core-status",
    "allow-state-subscribe",
    "allow-tray-set-state",
    "allow-window-hide-incoming",
    "allow-dialer-take-prefill",
    "allow-signin-discover",
    "allow-signin-choose-method",
    "allow-signin-answer",
    "allow-signin-back",
    "allow-signin-cancel",
    "allow-signin-restart",
    "allow-signin-skip",
    "allow-session-sign-out",
    "allow-session-ack-revoked",
    "allow-accounts-retry",
    "allow-manual-create",
    "allow-manual-update",
    "allow-manual-delete",
    "allow-call-dial",
    "allow-call-answer",
    "allow-call-decline",
    "allow-call-hangup",
    "allow-call-hold",
    "allow-call-resume",
    "allow-call-set-mute",
    "allow-call-dtmf",
    "allow-call-transfer-blind",
    "allow-call-consult-start",
    "allow-call-transfer-complete",
    "allow-call-consult-cancel",
    "allow-call-transfer-request-accept",
    "allow-call-transfer-request-reject",
    "allow-call-set-dnd",
    "allow-audio-select",
    "allow-diagnostics-set-trace",
    "allow-diagnostics-export",
    "allow-history-page",
    "allow-history-delete",
    "allow-history-clear",
    "allow-history-mark-seen",
    "allow-directory-search",
];

const INCOMING_PERMISSIONS: &[&str] = &[
    "allow-incoming-subscribe",
    "allow-call-answer",
    "allow-call-decline",
    "allow-window-hide-incoming",
];

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .unwrap_or_else(|| panic!("expected an array, found {value}"))
        .iter()
        .map(|item| {
            item.as_str()
                .unwrap_or_else(|| panic!("expected a string, found {item}"))
                .to_owned()
        })
        .collect()
}

#[test]
fn each_window_gets_only_its_own_commands() {
    let config = config();
    let listed = strings(&config["app"]["security"]["capabilities"]);
    assert_eq!(listed, vec!["main".to_owned(), "incoming".to_owned()]);

    let mut seen = BTreeSet::new();
    for entry in fs::read_dir(root().join("capabilities")).expect("capabilities directory") {
        let path = entry.expect("capability entry").path();
        let capability = json(&path);
        let identifier = capability["identifier"]
            .as_str()
            .expect("identifier")
            .to_owned();
        assert!(
            listed.contains(&identifier),
            "{path:?} is not listed in tauri.conf.json"
        );
        let object = capability.as_object().expect("capability object");
        for key in object.keys() {
            assert!(
                [
                    "identifier",
                    "description",
                    "local",
                    "windows",
                    "permissions",
                    "$schema"
                ]
                .contains(&key.as_str()),
                "{path:?} has an unreviewed key {key}"
            );
        }
        assert_ne!(capability.get("local"), Some(&Value::Bool(false)));
        assert_eq!(strings(&capability["windows"]), vec![identifier.clone()]);

        let permissions = strings(&capability["permissions"]);
        for permission in &permissions {
            for prefix in FORBIDDEN_PERMISSION_PREFIXES {
                assert!(
                    !permission.starts_with(prefix),
                    "{identifier} grants {permission}"
                );
            }
            assert!(
                !permission.ends_with(":default") && permission != "default",
                "{identifier} grants a default set {permission}"
            );
            if permission.starts_with(WINDOW_PERMISSION_PREFIX) {
                assert!(
                    identifier == "main" && MAIN_WINDOW_PERMISSIONS.contains(&permission.as_str()),
                    "{identifier} grants the window permission {permission}"
                );
            }
        }
        let expected = match identifier.as_str() {
            "main" => MAIN_PERMISSIONS,
            "incoming" => INCOMING_PERMISSIONS,
            other => panic!("unexpected capability {other}"),
        };
        let granted: BTreeSet<&str> = permissions.iter().map(String::as_str).collect();
        let wanted: BTreeSet<&str> = expected.iter().copied().collect();
        assert_eq!(granted, wanted, "{identifier} permissions");
        assert_eq!(
            granted.len(),
            permissions.len(),
            "{identifier} repeats a permission"
        );
        seen.insert(identifier);
    }
    assert_eq!(
        seen.len(),
        listed.len(),
        "a listed capability file is missing"
    );
}

#[test]
fn every_app_command_is_behind_the_acl() {
    let build = fs::read_to_string(root().join("build.rs")).expect("build.rs");
    let list = build
        .split_once("APP_COMMANDS: &[&str] = &[")
        .and_then(|(_, rest)| rest.split_once("];"))
        .map(|(list, _)| list)
        .expect("APP_COMMANDS in build.rs");
    let manifest: BTreeSet<String> = list
        .split(',')
        .map(|item| item.trim().trim_matches('"').to_owned())
        .filter(|item| !item.is_empty())
        .collect();
    let lib = fs::read_to_string(root().join("src/lib.rs")).expect("lib.rs");
    let handler = lib
        .split_once("generate_handler![")
        .and_then(|(_, rest)| rest.split_once(']'))
        .map(|(list, _)| list)
        .expect("generate_handler! in lib.rs");
    let registered: BTreeSet<String> = handler
        .split(',')
        .map(|item| {
            item.trim()
                .rsplit("::")
                .next()
                .unwrap_or_default()
                .to_owned()
        })
        .filter(|item| !item.is_empty())
        .collect();
    assert_eq!(manifest, registered);

    let granted: BTreeSet<String> = MAIN_PERMISSIONS
        .iter()
        .chain(INCOMING_PERMISSIONS)
        .filter_map(|permission| permission.strip_prefix("allow-"))
        .map(|command| command.replace('-', "_"))
        .collect();
    assert_eq!(granted, registered);
}
