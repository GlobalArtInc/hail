mod common;

use std::fs;

use common::{config, json, root};
use serde_json::{Map, Value};

fn merge(target: &mut Value, patch: &Value) {
    let Value::Object(patch) = patch else {
        *target = patch.clone();
        return;
    };
    if !target.is_object() {
        *target = Value::Object(Map::new());
    }
    let Value::Object(target) = target else {
        unreachable!("the target was just made an object");
    };
    for (key, value) in patch {
        if value.is_null() {
            target.remove(key);
        } else {
            merge(target.entry(key.clone()).or_insert(Value::Null), value);
        }
    }
}

fn overlay() -> Value {
    json(&root().join("tauri.mas.conf.json"))
}

fn features() -> Vec<String> {
    let manifest = fs::read_to_string(root().join("Cargo.toml")).expect("Cargo.toml");
    let mut lines = manifest
        .lines()
        .skip_while(|line| line.trim() != "[features]");
    assert_eq!(
        lines.next(),
        Some("[features]"),
        "Cargo.toml has a [features] table"
    );
    lines
        .take_while(|line| !line.trim_start().starts_with('['))
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

#[test]
fn the_store_feature_is_off_by_default_and_pulls_in_nothing() {
    assert_eq!(
        features(),
        ["default = []", "mas = []", "preview-keychain = []"]
    );
}

#[test]
fn a_store_build_with_the_preview_keychain_does_not_compile() {
    let launch = fs::read_to_string(root().join("src/launch.rs")).expect("launch.rs");
    let lines: Vec<&str> = launch.lines().collect();
    let guard = lines
        .iter()
        .position(|line| *line == r#"#[cfg(all(feature = "mas", feature = "preview-keychain"))]"#)
        .expect("launch.rs refuses mas together with preview-keychain");
    assert!(lines[guard + 1].starts_with("compile_error!("));
    assert!(launch.contains(
        "#[cfg(feature = \"mas\")]\nconst SYSTEM_STORE_CHOICE: StoreChoice = store_build_choice;\n"
    ));
}

#[test]
fn the_store_overlay_only_drops_the_updater_and_names_the_sandbox_entitlements() {
    let overlay = overlay();
    let expected = serde_json::json!({
        "bundle": {
            "category": "public.app-category.business",
            "macOS": { "entitlements": "macos/Hail.mas.entitlements" }
        },
        "plugins": { "updater": null }
    });
    assert_eq!(overlay, expected);
    assert!(root().join("macos/Hail.mas.entitlements").is_file());
}

#[test]
fn the_merged_store_config_has_no_updater_and_keeps_the_rest() {
    let base = config();
    let mut merged = base.clone();
    merge(&mut merged, &overlay());
    assert!(base["plugins"].get("updater").is_some());
    assert_eq!(merged["plugins"], serde_json::json!({}));
    assert_eq!(merged["identifier"], base["identifier"]);
    assert_eq!(
        merged["bundle"]["macOS"]["minimumSystemVersion"],
        base["bundle"]["macOS"]["minimumSystemVersion"]
    );
    assert_eq!(merged["app"], base["app"]);
    assert_eq!(merged["bundle"]["category"], "public.app-category.business");
}
