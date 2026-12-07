mod common;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use common::{config, root};
use serde_json::Value;

const FORBIDDEN_PLUGINS: &[&str] = &[
    "tauri-plugin-shell",
    "tauri-plugin-fs",
    "tauri-plugin-http",
    "tauri-plugin-opener",
    "tauri-plugin-process",
    "tauri-plugin-global-shortcut",
    "tauri-plugin-updater",
];

const FORBIDDEN_FRONTEND_PLUGINS: &[&str] = &["@tauri-apps/plugin-dialog", "@tauri-apps/plugin-fs"];

#[test]
fn security_switches_stay_safe() {
    let config = config();
    let security = config["app"]["security"]
        .as_object()
        .expect("app.security must be an object");
    let allowed: BTreeSet<&str> = ["csp", "devCsp", "freezePrototype", "capabilities"]
        .into_iter()
        .collect();
    for key in security.keys() {
        assert!(
            allowed.contains(key.as_str()),
            "unreviewed security key {key}"
        );
    }
    assert_eq!(security["freezePrototype"], Value::Bool(true));
    assert_eq!(config["app"]["withGlobalTauri"], Value::Bool(false));
    let plugins = config["plugins"].as_object().expect("plugins");
    assert_eq!(
        plugins.keys().collect::<Vec<_>>(),
        ["updater"],
        "plugin configuration needs review"
    );
    let updater = plugins["updater"].as_object().expect("plugins.updater");
    assert_eq!(
        updater.keys().collect::<Vec<_>>(),
        ["pubkey"],
        "only the updater public key is configured"
    );
    assert!(updater["pubkey"].is_string(), "the updater key is a string");
    for window in config["app"]["windows"].as_array().expect("windows") {
        assert!(window.get("url").is_none(), "window URLs are set in code");
        assert_ne!(window.get("devtools"), Some(&Value::Bool(true)));
    }
}

#[test]
fn main_window_matches_the_approved_layout() {
    let config = config();
    let windows = config["app"]["windows"].as_array().expect("windows");
    assert_eq!(windows.len(), 1, "only the main window is declared");
    let main = &windows[0];
    assert_eq!(main["label"], "main");
    assert_eq!(main["create"], Value::Bool(false));
    assert_eq!(
        (main["width"].as_f64(), main["height"].as_f64()),
        (Some(920.0), Some(640.0))
    );
    assert_eq!(
        (main["minWidth"].as_f64(), main["minHeight"].as_f64()),
        (Some(380.0), Some(560.0))
    );
    assert_eq!(main["titleBarStyle"], "Overlay");
    assert_eq!(main["hiddenTitle"], Value::Bool(true));
}

#[test]
fn no_dangerous_plugins_or_features_are_linked() {
    let manifest = fs::read_to_string(root().join("Cargo.toml")).expect("Cargo.toml");
    for plugin in FORBIDDEN_PLUGINS {
        assert!(!manifest.contains(plugin), "Cargo.toml links {plugin}");
    }
    let package = fs::read_to_string(root().join("../package.json")).expect("package.json");
    for plugin in FORBIDDEN_FRONTEND_PLUGINS {
        assert!(
            !package.contains(plugin),
            "the frontend depends on {plugin}"
        );
    }
    let tauri: Vec<&str> = manifest
        .lines()
        .filter(|line| line.trim_start().starts_with("tauri = "))
        .collect();
    assert_eq!(
        tauri.len(),
        2,
        "tauri is declared once per dependency table"
    );
    for line in tauri {
        assert!(
            line.contains("default-features = false"),
            "tauri default features are enabled: {line}"
        );
        for feature in [
            "devtools",
            "dynamic-acl",
            "macos-private-api",
            "protocol-asset",
            "tracing",
            "unstable",
        ] {
            assert!(
                !line.contains(feature),
                "tauri feature {feature} enabled: {line}"
            );
        }
    }
}

fn rust_sources(dir: &Path, out: &mut Vec<(PathBuf, String)>) {
    for entry in fs::read_dir(dir).unwrap_or_else(|error| panic!("{dir:?}: {error}")) {
        let path = entry.expect("source entry").path();
        if path.is_dir() {
            rust_sources(&path, out);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            let text =
                fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path:?}: {error}"));
            out.push((path, text));
        }
    }
}

fn is_test_source(path: &Path) -> bool {
    path.file_stem()
        .and_then(|stem| stem.to_str())
        .is_some_and(|stem| stem == "tests" || stem.ends_with("_tests"))
}

#[test]
fn only_the_single_instance_and_dialog_plugins_are_registered() {
    let mut sources = Vec::new();
    rust_sources(&root().join("src"), &mut sources);
    let mut registrations = 0;
    for (path, text) in &sources {
        assert!(
            !text.contains("tauri_plugin_fs"),
            "{path:?} uses tauri_plugin_fs"
        );
        if !is_test_source(path) {
            registrations += text.matches(".plugin(").count();
        }
    }
    assert_eq!(registrations, 2, "plugin registrations need review");
    let lib = fs::read_to_string(root().join("src/lib.rs")).expect("lib.rs");
    assert_eq!(
        lib.matches(".plugin(tauri_plugin_dialog::init())").count(),
        1
    );
    assert_eq!(
        lib.matches(".plugin(tauri_plugin_single_instance::init(")
            .count(),
        1
    );
}

#[test]
fn every_app_command_is_named_in_the_frontend_contract() {
    let path = root().join("../src/backend/tauri/contract.ts");
    let contract = fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path:?}: {error}"));
    let build = fs::read_to_string(root().join("build.rs")).expect("build.rs");
    let list = build
        .split_once("APP_COMMANDS: &[&str] = &[")
        .and_then(|(_, rest)| rest.split_once("];"))
        .map(|(list, _)| list)
        .expect("APP_COMMANDS in build.rs");
    let commands: Vec<&str> = list
        .split(',')
        .map(|item| item.trim().trim_matches('"'))
        .filter(|item| !item.is_empty())
        .collect();
    assert!(commands.len() > 40, "{commands:?}");
    for command in commands {
        assert!(
            contract.contains(&format!("'{command}'")),
            "contract.ts does not name {command}"
        );
    }
    assert!(!contract.contains("hail://core-event"));
}

#[test]
fn the_dialer_prefill_event_name_matches_the_frontend_contract() {
    let path = root().join("../src/backend/tauri/contract.ts");
    let contract = fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path:?}: {error}"));
    let declaration = format!(
        "export const DIALER_PREFILL_EVENT_NAME = '{}';",
        hail_desktop::DIALER_PREFILL_EVENT
    );
    assert!(
        contract.lines().any(|line| line.trim() == declaration),
        "contract.ts must declare {declaration}"
    );
}

#[test]
fn the_bundle_claims_exactly_the_schemes_the_parser_accepts() {
    let plist = fs::read_to_string(root().join("Info.plist")).expect("Info.plist");
    let schemes = plist
        .split_once("<key>CFBundleURLSchemes</key>")
        .and_then(|(_, rest)| rest.split_once("</array>"))
        .map(|(list, _)| list)
        .expect("CFBundleURLSchemes array");
    let claimed: Vec<&str> = schemes
        .split("<string>")
        .skip(1)
        .filter_map(|item| item.split_once("</string>").map(|(scheme, _)| scheme))
        .collect();
    assert_eq!(claimed, hail_core::uri::SCHEMES);
    assert_eq!(plist.matches("<key>CFBundleURLSchemes</key>").count(), 1);
    assert_eq!(plist.matches("<key>CFBundleURLTypes</key>").count(), 1);
}
