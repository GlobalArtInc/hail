use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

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

const FORBIDDEN_PLUGINS: &[&str] = &[
    "tauri-plugin-shell",
    "tauri-plugin-fs",
    "tauri-plugin-http",
    "tauri-plugin-dialog",
    "tauri-plugin-opener",
    "tauri-plugin-process",
    "tauri-plugin-global-shortcut",
    "tauri-plugin-updater",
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
    "allow-tray-set-state",
    "allow-window-show-incoming",
    "allow-window-hide-incoming",
];

const INCOMING_PERMISSIONS: &[&str] = &["allow-window-hide-incoming"];

const DEV_SERVER: &str = "ws://localhost:1420";

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn json(path: &Path) -> Value {
    let text = fs::read_to_string(path).unwrap_or_else(|error| panic!("{path:?}: {error}"));
    serde_json::from_str(&text).unwrap_or_else(|error| panic!("{path:?}: {error}"))
}

fn config() -> Value {
    json(&root().join("tauri.conf.json"))
}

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

fn directives(policy: &str) -> BTreeMap<String, Vec<String>> {
    let mut parsed = BTreeMap::new();
    for directive in policy.split(';') {
        let mut tokens = directive.split_whitespace();
        let Some(name) = tokens.next() else {
            continue;
        };
        let previous = parsed.insert(
            name.to_ascii_lowercase(),
            tokens.map(str::to_owned).collect::<Vec<_>>(),
        );
        assert!(previous.is_none(), "duplicate CSP directive {name}");
    }
    parsed
}

fn check_policy(name: &str, policy: &str, extra_connect: &[&str]) {
    let lowered = policy.to_ascii_lowercase();
    for banned in [
        "unsafe-",
        "'strict-dynamic'",
        "blob:",
        "filesystem:",
        "'wasm",
    ] {
        assert!(!lowered.contains(banned), "{name} contains {banned}");
    }
    let parsed = directives(policy);
    let exact = |directive: &str, expected: &[&str]| {
        let found = parsed
            .get(directive)
            .unwrap_or_else(|| panic!("{name} lacks {directive}"));
        assert_eq!(found, expected, "{name} {directive}");
    };
    exact("default-src", &["'self'"]);
    exact("script-src", &["'self'"]);
    exact("style-src", &["'self'"]);
    exact("img-src", &["'self'", "data:"]);
    exact("font-src", &["'self'"]);
    exact("object-src", &["'none'"]);
    exact("base-uri", &["'none'"]);
    exact("form-action", &["'none'"]);
    exact("frame-ancestors", &["'none'"]);
    let mut connect = vec!["ipc:", "http://ipc.localhost"];
    connect.extend_from_slice(extra_connect);
    exact("connect-src", &connect);
    let known: BTreeSet<&str> = [
        "default-src",
        "script-src",
        "style-src",
        "img-src",
        "font-src",
        "connect-src",
        "object-src",
        "base-uri",
        "form-action",
        "frame-ancestors",
    ]
    .into_iter()
    .collect();
    for directive in parsed.keys() {
        assert!(
            known.contains(directive.as_str()),
            "{name} has an unreviewed directive {directive}"
        );
    }
    for (directive, sources) in &parsed {
        for source in sources {
            assert!(
                !source.contains('*'),
                "{name} {directive} has a wildcard {source}"
            );
        }
    }
}

#[test]
fn content_security_policy_is_strict() {
    let config = config();
    let security = &config["app"]["security"];
    let csp = security["csp"].as_str().expect("csp must be a string");
    let dev_csp = security["devCsp"]
        .as_str()
        .expect("devCsp must be a string");
    check_policy("csp", csp, &[]);
    check_policy("devCsp", dev_csp, &[DEV_SERVER]);
}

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
    assert!(
        config["plugins"].is_null(),
        "plugin configuration needs review"
    );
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

#[test]
fn no_dangerous_plugins_or_features_are_linked() {
    let manifest = fs::read_to_string(root().join("Cargo.toml")).expect("Cargo.toml");
    for plugin in FORBIDDEN_PLUGINS {
        assert!(!manifest.contains(plugin), "Cargo.toml links {plugin}");
    }
    let tauri = manifest
        .lines()
        .find(|line| line.trim_start().starts_with("tauri = "))
        .expect("tauri dependency");
    assert!(
        tauri.contains("default-features = false"),
        "tauri default features are enabled"
    );
    for feature in [
        "devtools",
        "dynamic-acl",
        "macos-private-api",
        "protocol-asset",
        "unstable",
    ] {
        assert!(!tauri.contains(feature), "tauri feature {feature} enabled");
    }
}
