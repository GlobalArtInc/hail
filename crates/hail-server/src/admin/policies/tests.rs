use std::collections::BTreeMap;

use hail_proto::admin::PolicyKey;
use hail_proto::profile::AutoUpdate;
use serde_json::{Value, json};
use uuid::Uuid;

use super::input::{from_stored, parse_layer, to_stored};
use super::view::{Names, view};
use crate::config::DiscoveryConfig;
use crate::profile::{
    GroupLayer, LayerSource, PolicyLayer, PolicyLayers, ProfileInputs, ProfileSettings, assemble,
    merge, session_lifetime_of,
};

const SALES: u128 = 1;
const SUPPORT: u128 = 2;

fn layer(settings: Value, locked: &[&str]) -> PolicyLayer {
    PolicyLayer {
        settings,
        locked_keys: locked.iter().map(|key| (*key).to_owned()).collect(),
    }
}

fn group(id: u128, name: &str, settings: Value, locked: &[&str]) -> GroupLayer {
    GroupLayer {
        id: Uuid::from_u128(id),
        name: name.to_owned(),
        layer: layer(settings, locked),
    }
}

fn names() -> Names {
    Names {
        groups: BTreeMap::from([
            (Uuid::from_u128(SALES), "Sales".to_owned()),
            (Uuid::from_u128(SUPPORT), "Support".to_owned()),
        ]),
        user: Some((Uuid::from_u128(9), "Ana".to_owned())),
    }
}

fn org_scope() -> Value {
    json!({"type": "org"})
}

fn group_scope(id: u128, name: &str) -> Value {
    json!({"type": "group", "id": Uuid::from_u128(id).to_string(), "name": name})
}

fn user_scope() -> Value {
    json!({"type": "user", "id": Uuid::from_u128(9).to_string(), "name": "Ana"})
}

fn default_source() -> Value {
    json!({"type": "default"})
}

struct Case {
    name: &'static str,
    layers: PolicyLayers,
    target: LayerSource,
    key: &'static str,
    value: Value,
    source: Value,
    locked_by: Value,
    ignored: Value,
}

fn cases() -> Vec<Case> {
    let only = |org: Option<PolicyLayer>, groups: Vec<GroupLayer>, user: Option<PolicyLayer>| {
        PolicyLayers { org, groups, user }
    };
    vec![
        Case {
            name: "no layer gives the default",
            layers: PolicyLayers::default(),
            target: LayerSource::User,
            key: "max_accounts",
            value: json!(0),
            source: default_source(),
            locked_by: Value::Null,
            ignored: json!([]),
        },
        Case {
            name: "zero accounts below a limit is an explicit override",
            layers: only(
                Some(layer(json!({"max_accounts": 3}), &[])),
                vec![],
                Some(layer(json!({"max_accounts": 0}), &[])),
            ),
            target: LayerSource::User,
            key: "max_accounts",
            value: json!(0),
            source: user_scope(),
            locked_by: Value::Null,
            ignored: json!([]),
        },
        Case {
            name: "a locked limit cannot be lifted with zero",
            layers: only(
                Some(layer(json!({"max_accounts": 3}), &["max_accounts"])),
                vec![],
                Some(layer(json!({"max_accounts": 0}), &[])),
            ),
            target: LayerSource::User,
            key: "max_accounts",
            value: json!(3),
            source: org_scope(),
            locked_by: org_scope(),
            ignored: json!([{"key": "max_accounts", "locked_by": org_scope()}]),
        },
        Case {
            name: "null below inherits the value above",
            layers: only(
                Some(layer(json!({"max_accounts": 5}), &[])),
                vec![],
                Some(layer(json!({"max_accounts": null}), &[])),
            ),
            target: LayerSource::User,
            key: "max_accounts",
            value: json!(5),
            source: org_scope(),
            locked_by: Value::Null,
            ignored: json!([]),
        },
        Case {
            name: "the user layer sees its groups",
            layers: only(
                Some(layer(json!({"auto_update": "auto"}), &[])),
                vec![group(SALES, "Sales", json!({"auto_update": "paused"}), &[])],
                None,
            ),
            target: LayerSource::User,
            key: "auto_update",
            value: json!("paused"),
            source: group_scope(SALES, "Sales"),
            locked_by: Value::Null,
            ignored: json!([]),
        },
        Case {
            name: "a group lock binds the user and is reported to the user layer",
            layers: only(
                Some(layer(json!({"auto_update": "auto"}), &[])),
                vec![group(
                    SALES,
                    "Sales",
                    json!({"auto_update": "paused"}),
                    &["auto_update", "allowed_versions"],
                )],
                Some(layer(json!({"auto_update": "ask"}), &[])),
            ),
            target: LayerSource::User,
            key: "auto_update",
            value: json!("paused"),
            source: group_scope(SALES, "Sales"),
            locked_by: group_scope(SALES, "Sales"),
            ignored: json!([{"key": "auto_update", "locked_by": group_scope(SALES, "Sales")}]),
        },
        Case {
            name: "a group's own attempts are not reported to the user layer",
            layers: only(
                Some(layer(json!({"srtp_required": true}), &["srtp_required"])),
                vec![group(SALES, "Sales", json!({"srtp_required": false}), &[])],
                Some(layer(json!({}), &[])),
            ),
            target: LayerSource::User,
            key: "srtp_required",
            value: json!(true),
            source: org_scope(),
            locked_by: org_scope(),
            ignored: json!([]),
        },
        Case {
            name: "a group layer reports what the organisation locks",
            layers: only(
                Some(layer(json!({"srtp_required": true}), &["srtp_required"])),
                vec![group(SALES, "Sales", json!({"srtp_required": false}), &[])],
                None,
            ),
            target: LayerSource::Group(Uuid::from_u128(SALES)),
            key: "srtp_required",
            value: json!(true),
            source: org_scope(),
            locked_by: org_scope(),
            ignored: json!([{"key": "srtp_required", "locked_by": org_scope()}]),
        },
        Case {
            name: "the later group by name wins",
            layers: only(
                None,
                vec![
                    group(
                        SUPPORT,
                        "Support",
                        json!({"session_lifetime_days": 30}),
                        &[],
                    ),
                    group(SALES, "Sales", json!({"session_lifetime_days": 90}), &[]),
                ],
                None,
            ),
            target: LayerSource::User,
            key: "session_lifetime_days",
            value: json!(30),
            source: group_scope(SUPPORT, "Support"),
            locked_by: Value::Null,
            ignored: json!([]),
        },
        Case {
            name: "the version range is a plain value",
            layers: only(
                Some(layer(json!({"allowed_versions": ">=1.0.0, <2.0.0"}), &[])),
                vec![],
                None,
            ),
            target: LayerSource::Org,
            key: "allowed_versions",
            value: json!(">=1.0.0, <2.0.0"),
            source: org_scope(),
            locked_by: Value::Null,
            ignored: json!([]),
        },
        Case {
            name: "desktop codecs come from the nested profile key",
            layers: only(
                Some(layer(
                    json!({"codecs": {"desktop": {"audio": ["opus", "g722"]}}}),
                    &[],
                )),
                vec![group(
                    SALES,
                    "Sales",
                    json!({"codecs": {"mobile_wifi": {"audio": ["pcmu"]}}}),
                    &[],
                )],
                None,
            ),
            target: LayerSource::User,
            key: "codecs.desktop.audio",
            value: json!(["opus", "g722"]),
            source: org_scope(),
            locked_by: Value::Null,
            ignored: json!([]),
        },
        Case {
            name: "a desktop codec lock binds the list",
            layers: only(
                Some(layer(
                    json!({"codecs": {"desktop": {"audio": ["opus"]}}}),
                    &["codecs.desktop"],
                )),
                vec![],
                Some(layer(
                    json!({"codecs": {"desktop": {"audio": ["pcma"]}}}),
                    &[],
                )),
            ),
            target: LayerSource::User,
            key: "codecs.desktop.audio",
            value: json!(["opus"]),
            source: org_scope(),
            locked_by: org_scope(),
            ignored: json!([{"key": "codecs.desktop.audio", "locked_by": org_scope()}]),
        },
        Case {
            name: "a whole codecs lock binds the list too",
            layers: only(
                Some(layer(json!({}), &["codecs"])),
                vec![],
                Some(layer(
                    json!({"codecs": {"desktop": {"audio": ["pcma"]}}}),
                    &[],
                )),
            ),
            target: LayerSource::User,
            key: "codecs.desktop.audio",
            value: json!(["opus", "pcmu", "pcma"]),
            source: default_source(),
            locked_by: org_scope(),
            ignored: json!([{"key": "codecs.desktop.audio", "locked_by": org_scope()}]),
        },
        Case {
            name: "a key locked by the organisation and a group names the organisation",
            layers: only(
                Some(layer(json!({"srtp_required": true}), &["srtp_required"])),
                vec![group(
                    SALES,
                    "Sales",
                    json!({"srtp_required": true}),
                    &["srtp_required"],
                )],
                Some(layer(json!({"srtp_required": false}), &[])),
            ),
            target: LayerSource::User,
            key: "srtp_required",
            value: json!(true),
            source: org_scope(),
            locked_by: org_scope(),
            ignored: json!([{"key": "srtp_required", "locked_by": org_scope()}]),
        },
        Case {
            name: "a whole codecs lock above a group's desktop lock names the organisation",
            layers: only(
                Some(layer(json!({}), &["codecs"])),
                vec![group(SALES, "Sales", json!({}), &["codecs.desktop"])],
                Some(layer(
                    json!({"codecs": {"desktop": {"audio": ["pcma"]}}}),
                    &[],
                )),
            ),
            target: LayerSource::User,
            key: "codecs.desktop.audio",
            value: json!(["opus", "pcmu", "pcma"]),
            source: default_source(),
            locked_by: org_scope(),
            ignored: json!([{"key": "codecs.desktop.audio", "locked_by": org_scope()}]),
        },
        Case {
            name: "a desktop lock above a group's whole codecs lock names the organisation",
            layers: only(
                Some(layer(json!({}), &["codecs.desktop"])),
                vec![group(SALES, "Sales", json!({}), &["codecs"])],
                Some(layer(
                    json!({"codecs": {"desktop": {"audio": ["pcma"]}}}),
                    &[],
                )),
            ),
            target: LayerSource::User,
            key: "codecs.desktop.audio",
            value: json!(["opus", "pcmu", "pcma"]),
            source: default_source(),
            locked_by: org_scope(),
            ignored: json!([{"key": "codecs.desktop.audio", "locked_by": org_scope()}]),
        },
        Case {
            name: "a stored value of the wrong shape shows the default",
            layers: only(
                Some(layer(json!({"offline_grace_days": 900}), &[])),
                vec![],
                None,
            ),
            target: LayerSource::Org,
            key: "offline_grace_days",
            value: json!(7),
            source: default_source(),
            locked_by: Value::Null,
            ignored: json!([]),
        },
    ]
}

#[test]
fn effective_policy_table() {
    for case in cases() {
        let computed = view(&case.layers, &names(), case.target, 180);
        let effective = serde_json::to_value(&computed.effective).unwrap();
        let entry = &effective[case.key];
        assert_eq!(entry["value"], case.value, "{}", case.name);
        assert_eq!(entry["source"], case.source, "{}", case.name);
        assert_eq!(entry["locked_by"], case.locked_by, "{}", case.name);
        assert_eq!(
            serde_json::to_value(&computed.ignored).unwrap(),
            case.ignored,
            "{}",
            case.name
        );
    }
}

#[test]
fn every_key_has_its_contract_default() {
    let computed = view(&PolicyLayers::default(), &names(), LayerSource::Org, 180);
    let effective = serde_json::to_value(&computed.effective).unwrap();
    for (key, value) in [
        ("manual_accounts", json!("allow")),
        ("srtp_required", json!(false)),
        ("offline_grace_days", json!(7)),
        ("codecs.desktop.audio", json!(["opus", "pcmu", "pcma"])),
        ("max_accounts", json!(0)),
        ("auto_update", json!("ask")),
        ("allowed_versions", json!("")),
        ("session_lifetime_days", json!(180)),
    ] {
        assert_eq!(effective[key]["value"], value, "{key}");
        assert_eq!(effective[key]["source"], default_source(), "{key}");
    }
}

#[test]
fn manual_accounts_reads_as_the_profile_delivers_it() {
    let config = DiscoveryConfig::new("https://hail.example.com".parse().unwrap());
    let settings = ProfileSettings::from_discovery(&config);
    for stored in [
        json!({}),
        json!({"manual_accounts": "deny"}),
        json!({"manual_accounts": "allow_domains"}),
        json!({"manual_accounts": "view_only"}),
        json!({"manual_accounts": "sometimes"}),
    ] {
        let layers = PolicyLayers {
            org: Some(layer(stored.clone(), &[])),
            ..PolicyLayers::default()
        };
        let inputs = ProfileInputs {
            organisation_name: "Own".to_owned(),
            user: hail_proto::profile::ProfileUser {
                display_name: String::new(),
                email: "ada@own.test".to_owned(),
                id: None,
                avatar: None,
            },
            layers: layers.clone(),
            accounts: vec![],
        };
        let delivered = assemble(&settings, &inputs).profile.policy.manual_accounts;
        let shown = view(&layers, &names(), LayerSource::Org, 180).effective;
        assert_eq!(Some(shown.manual_accounts.value), delivered, "{stored}");
    }
}

#[test]
fn the_session_lifetime_default_is_the_server_lifetime() {
    let computed = view(&PolicyLayers::default(), &names(), LayerSource::Org, 90);
    let effective = serde_json::to_value(&computed.effective).unwrap();
    assert_eq!(effective["session_lifetime_days"]["value"], json!(90));
    assert_eq!(
        effective["session_lifetime_days"]["source"],
        default_source()
    );
}

#[test]
fn the_profile_reads_the_new_keys_with_the_same_merge() {
    let merged = merge(&PolicyLayers {
        org: Some(layer(
            json!({"auto_update": "auto", "allowed_versions": ">=1.2", "max_accounts": 4}),
            &["auto_update"],
        )),
        groups: vec![group(
            SALES,
            "Sales",
            json!({"session_lifetime_days": 14}),
            &[],
        )],
        user: Some(layer(
            json!({"auto_update": "paused", "max_accounts": 0}),
            &[],
        )),
    });
    let policy = merged.policy;
    assert_eq!(policy.auto_update, Some(AutoUpdate::Auto));
    assert_eq!(policy.allowed_versions.as_deref(), Some(">=1.2"));
    assert_eq!(policy.session_lifetime_days, Some(14));
    assert_eq!(policy.max_accounts, Some(0));
    assert_eq!(policy.account_limit(), None);
    assert!(!policy.needs_update());
}

#[test]
fn the_session_lifetime_comes_from_the_merged_policy_within_its_range() {
    let with = |value: Value| PolicyLayers {
        user: Some(layer(json!({ "session_lifetime_days": value }), &[])),
        ..PolicyLayers::default()
    };
    assert_eq!(
        session_lifetime_of(&with(json!(1))),
        Some(time::Duration::days(1))
    );
    assert_eq!(
        session_lifetime_of(&with(json!(365))),
        Some(time::Duration::days(365))
    );
    for value in [json!(0), json!(366), json!("30"), Value::Null] {
        assert_eq!(session_lifetime_of(&with(value.clone())), None, "{value}");
    }
    assert_eq!(session_lifetime_of(&PolicyLayers::default()), None);
}

fn parsed(body: Value) -> Result<super::input::LayerDraft, Vec<(String, String)>> {
    parse_layer(body.as_object().unwrap()).map_err(|errors| {
        errors
            .into_iter()
            .map(|error| (error.field, error.code.to_string()))
            .collect()
    })
}

#[test]
fn a_draft_maps_to_the_stored_profile_form_and_back() {
    let draft = parsed(json!({
        "settings": {
            "manual_accounts": "allow_domains",
            "srtp_required": false,
            "offline_grace_days": 365,
            "codecs.desktop.audio": ["g722", "opus"],
            "max_accounts": 0,
            "auto_update": "paused",
            "allowed_versions": " >= 1.0.0 , <2 ",
            "session_lifetime_days": 1,
        },
        "locked_keys": ["codecs.desktop.audio", "auto_update", "max_accounts", "max_accounts"],
    }))
    .unwrap();
    let (settings, locks) = to_stored(&draft);
    assert_eq!(
        settings,
        json!({
            "manual_accounts": "allow_domains",
            "srtp_required": false,
            "offline_grace_days": 365,
            "codecs": {"desktop": {"audio": ["g722", "opus"]}},
            "max_accounts": 0,
            "auto_update": "paused",
            "allowed_versions": " >= 1.0.0 , <2 ",
            "session_lifetime_days": 1,
        })
    );
    assert_eq!(
        locks,
        vec![
            "codecs.desktop",
            "max_accounts",
            "auto_update",
            "allowed_versions"
        ]
    );
    assert_eq!(from_stored(&settings, &locks), draft);
    assert_eq!(
        draft.locked_keys(),
        vec![
            PolicyKey::DesktopAudioCodecs,
            PolicyKey::MaxAccounts,
            PolicyKey::AutoUpdate,
            PolicyKey::AllowedVersions
        ]
    );
}

#[test]
fn null_and_absent_keys_are_not_stored() {
    let draft = parsed(json!({"settings": {"max_accounts": null}, "locked_keys": []})).unwrap();
    assert_eq!(to_stored(&draft).0, json!({}));
}

#[test]
fn invalid_drafts_name_every_field() {
    for (body, field, code) in [
        (
            json!({"settings": {"recording": "always"}, "locked_keys": []}),
            "settings.recording",
            "unknown",
        ),
        (
            json!({"settings": {"max_accounts": 101}, "locked_keys": []}),
            "settings.max_accounts",
            "out_of_range",
        ),
        (
            json!({"settings": {"max_accounts": -1}, "locked_keys": []}),
            "settings.max_accounts",
            "out_of_range",
        ),
        (
            json!({"settings": {"max_accounts": 1.5}, "locked_keys": []}),
            "settings.max_accounts",
            "out_of_range",
        ),
        (
            json!({"settings": {"max_accounts": "3"}, "locked_keys": []}),
            "settings.max_accounts",
            "invalid",
        ),
        (
            json!({"settings": {"offline_grace_days": 0}, "locked_keys": []}),
            "settings.offline_grace_days",
            "out_of_range",
        ),
        (
            json!({"settings": {"session_lifetime_days": 366}, "locked_keys": []}),
            "settings.session_lifetime_days",
            "out_of_range",
        ),
        (
            json!({"settings": {"session_lifetime_days": 0}, "locked_keys": []}),
            "settings.session_lifetime_days",
            "out_of_range",
        ),
        (
            json!({"settings": {"auto_update": true}, "locked_keys": []}),
            "settings.auto_update",
            "invalid",
        ),
        (
            json!({"settings": {"auto_update": "never"}, "locked_keys": []}),
            "settings.auto_update",
            "invalid",
        ),
        (
            json!({"settings": {"manual_accounts": "sometimes"}, "locked_keys": []}),
            "settings.manual_accounts",
            "invalid",
        ),
        (
            json!({"settings": {"manual_accounts": "View_Only"}, "locked_keys": []}),
            "settings.manual_accounts",
            "invalid",
        ),
        (
            json!({"settings": {"srtp_required": "yes"}, "locked_keys": []}),
            "settings.srtp_required",
            "invalid",
        ),
        (
            json!({"settings": {"allowed_versions": ""}, "locked_keys": []}),
            "settings.allowed_versions",
            "invalid",
        ),
        (
            json!({"settings": {"allowed_versions": ">=1.x"}, "locked_keys": []}),
            "settings.allowed_versions",
            "invalid",
        ),
        (
            json!({"settings": {"allowed_versions": "1.2.3.4"}, "locked_keys": []}),
            "settings.allowed_versions",
            "invalid",
        ),
        (
            json!({"settings": {"allowed_versions": "1,".repeat(101)}, "locked_keys": []}),
            "settings.allowed_versions",
            "too_long",
        ),
        (
            json!({"settings": {"codecs.desktop.audio": ["opus", "g722", "pcmu", "pcma", "opus", "g722"]}, "locked_keys": []}),
            "settings.codecs.desktop.audio",
            "too_long",
        ),
        (
            json!({"settings": {"codecs.desktop.audio": ["opus", "g729"]}, "locked_keys": []}),
            "settings.codecs.desktop.audio.1",
            "invalid",
        ),
        (
            json!({"settings": {"codecs.desktop.audio": ["opus", "opus"]}, "locked_keys": []}),
            "settings.codecs.desktop.audio.1",
            "invalid",
        ),
        (
            json!({"settings": {"codecs.desktop.audio": "opus"}, "locked_keys": []}),
            "settings.codecs.desktop.audio",
            "invalid",
        ),
        (
            json!({"settings": {}, "locked_keys": ["codecs"]}),
            "locked_keys.0",
            "unknown",
        ),
        (
            json!({"settings": {}, "locked_keys": [1]}),
            "locked_keys.0",
            "invalid",
        ),
        (
            json!({"settings": {}, "locked_keys": "max_accounts"}),
            "locked_keys",
            "invalid",
        ),
        (json!({"settings": {}}), "locked_keys", "required"),
        (json!({"locked_keys": []}), "settings", "required"),
        (
            json!({"settings": [], "locked_keys": []}),
            "settings",
            "invalid",
        ),
        (
            json!({"settings": {}, "locked_keys": [], "scope": "org"}),
            "scope",
            "unknown",
        ),
    ] {
        let errors = parsed(body.clone()).unwrap_err();
        assert!(
            errors.contains(&(field.to_owned(), code.to_owned())),
            "{body}: {errors:?}"
        );
    }
}
