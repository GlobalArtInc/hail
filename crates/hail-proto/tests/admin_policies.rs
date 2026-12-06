use hail_proto::admin::{
    AdminAuthMethod, AudioCodec, PolicyKey, PolicyLayer, PolicyLayerInput, PolicyScope,
    PolicySource,
};
use hail_proto::problem::{FieldErrorCode, Problem};
use hail_proto::profile::{AutoUpdate, Policy};
use serde_json::{Value, json};

fn layer() -> Value {
    let entry =
        |value: Value| json!({"value": value, "source": {"type": "default"}, "locked_by": null});
    json!({
        "scope": {"type": "group", "id": "g1", "name": "Sales"},
        "settings": {"codecs.desktop.audio": ["opus", "g722"], "max_accounts": 0},
        "locked_keys": ["auto_update", "allowed_versions"],
        "effective": {
            "manual_accounts": entry(json!("deny")),
            "srtp_required": {"value": true, "source": {"type": "org"}, "locked_by": {"type": "org"}},
            "offline_grace_days": entry(json!(7)),
            "codecs.desktop.audio": {
                "value": ["opus", "g722"],
                "source": {"type": "group", "id": "g1", "name": "Sales"},
                "locked_by": null
            },
            "max_accounts": entry(json!(0)),
            "auto_update": entry(json!("paused")),
            "allowed_versions": entry(json!("")),
            "session_lifetime_days": entry(json!(180))
        },
        "ignored": [{"key": "srtp_required", "locked_by": {"type": "org"}}],
        "etag": "\"policy-group-g1-3\""
    })
}

#[test]
fn a_policy_layer_keeps_the_contract_shape() {
    let parsed: PolicyLayer = serde_json::from_value(layer()).unwrap();
    assert_eq!(
        parsed.settings.desktop_audio_codecs,
        Some(vec![AudioCodec::Opus, AudioCodec::G722])
    );
    assert_eq!(parsed.settings.max_accounts, Some(0));
    assert_eq!(parsed.effective.auto_update.value, AutoUpdate::Paused);
    assert_eq!(parsed.effective.srtp_required.source, PolicySource::Org);
    assert_eq!(parsed.ignored[0].locked_by, PolicyScope::Org);
    assert_eq!(serde_json::to_value(&parsed).unwrap(), layer());
}

#[test]
fn policy_keys_use_the_flat_dotted_names() {
    for key in PolicyKey::ALL {
        assert_eq!(serde_json::to_value(key).unwrap(), json!(key.as_str()));
        assert_eq!(PolicyKey::parse(key.as_str()), Some(key));
    }
    assert_eq!(PolicyKey::parse("codecs"), None);
    assert_eq!(PolicyKey::parse("allowed_codecs"), None);
}

#[test]
fn layer_input_refuses_unknown_members() {
    let ok = json!({"settings": {"auto_update": "auto"}, "locked_keys": []});
    assert!(serde_json::from_value::<PolicyLayerInput>(ok).is_ok());
    for bad in [
        json!({"settings": {"recording": "always"}, "locked_keys": []}),
        json!({"settings": {}, "locked_keys": [], "scope": {"type": "org"}}),
        json!({"settings": {}, "locked_keys": ["codecs"]}),
    ] {
        assert!(
            serde_json::from_value::<PolicyLayerInput>(bad.clone()).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn zero_accounts_means_no_limit_and_absent_means_unset() {
    let policy = |value: Value| -> Policy { serde_json::from_value(value).unwrap() };
    assert_eq!(policy(json!({"max_accounts": 0})).account_limit(), None);
    assert_eq!(policy(json!({"max_accounts": 0})).max_accounts, Some(0));
    assert_eq!(policy(json!({"max_accounts": 3})).account_limit(), Some(3));
    assert_eq!(policy(json!({})).account_limit(), None);
    assert_eq!(policy(json!({"max_accounts": null})).max_accounts, None);
}

#[test]
fn method_settings_are_null_for_an_unknown_type() {
    let method: AdminAuthMethod = serde_json::from_value(json!({
        "id": "corp", "type": "oidc", "label": "Corp", "enabled": true, "position": 2,
        "user_count": 0, "settings": null, "etag": "\"method-corp-1\""
    }))
    .unwrap();
    assert!(method.settings.is_none());
    assert_eq!(
        serde_json::to_value(&method).unwrap()["settings"],
        Value::Null
    );
}

#[test]
fn problems_carry_field_errors_and_tolerate_future_codes() {
    let problem: Problem = serde_json::from_value(json!({
        "type": "about:blank", "status": 422, "code": "validation_failed", "request_id": "r1",
        "errors": [
            {"field": "settings.max_accounts", "code": "out_of_range"},
            {"field": "locked_keys.0", "code": "something_new", "detail": "later"}
        ]
    }))
    .unwrap();
    assert_eq!(problem.errors[0].code, FieldErrorCode::OutOfRange);
    assert!(!problem.errors[1].code.is_known());
    assert_eq!(problem.request_id.as_deref(), Some("r1"));
    let plain: Problem = serde_json::from_value(json!({"status": 500})).unwrap();
    assert!(plain.errors.is_empty());
    assert!(!serde_json::to_string(&plain).unwrap().contains("errors"));
}
