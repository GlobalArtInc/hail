mod common;

use hail_proto::auth::{
    ChallengeField, ChallengeRequest, ChallengeResponse, ClientId, FieldKind, FormBody,
    RESERVED_PARAMETERS, validate_field_name,
};
use hail_proto::capabilities::Capability;
use hail_proto::client::{ClientInfo, ClientInfoError};
use hail_proto::credentials::CredentialsResponse;
use hail_proto::device::{DeviceUpdate, Platform};
use hail_proto::discovery::DiscoveryDocument;
use hail_proto::error::{DocumentError, FormError, ValidationError};
use hail_proto::events::{CLOSE_ACCESS_TOKEN_EXPIRED, CLOSE_SESSION_REVOKED};
use hail_proto::keys::{CaPin, HpkePublicKey};
use hail_proto::profile::Profile;
use hail_proto::tolerant::Validate;
use hail_proto::{Secret, Timestamp};
use serde_json::{Value, json};

fn field(name: &str, kind: &str, options: Value) -> ChallengeField {
    let mut value = json!({ "name": name, "kind": kind, "label": "L" });
    if !options.is_null() {
        value["options"] = options;
    }
    serde_json::from_value(value).unwrap()
}

#[test]
fn field_names_follow_the_pattern_and_avoid_reserved_names() {
    for name in ["username", "otp_2", "a", &"a".repeat(64)] {
        assert_eq!(validate_field_name(name), Ok(()), "{name}");
    }
    for name in ["", "Username", "1abc", "_a", "a-b", "a b", &"a".repeat(65)] {
        assert!(
            matches!(
                validate_field_name(name),
                Err(ValidationError::InvalidFieldName(_))
            ),
            "{name}"
        );
    }
    for name in RESERVED_PARAMETERS {
        assert_eq!(
            validate_field_name(name),
            Err(ValidationError::ReservedFieldName(name.to_owned()))
        );
    }
}

#[test]
fn choice_fields_need_options_and_other_kinds_must_not_have_them() {
    let options = json!([{ "value": "a", "label": "A" }]);
    assert_eq!(field("pick", "choice", options.clone()).validate(), Ok(()));
    assert_eq!(field("name", "text", Value::Null).validate(), Ok(()));
    assert!(matches!(
        field("pick", "choice", Value::Null).validate(),
        Err(ValidationError::ChoiceWithoutOptions(_))
    ));
    assert!(matches!(
        field("pick", "choice", json!([])).validate(),
        Err(ValidationError::ChoiceWithoutOptions(_))
    ));
    assert!(matches!(
        field("name", "text", options).validate(),
        Err(ValidationError::OptionsOnNonChoice(_))
    ));
}

#[test]
fn a_step_with_duplicate_or_reserved_field_names_is_invalid() {
    let mut step = common::json("challenge-response-step");
    let response: ChallengeResponse = serde_json::from_value(step.clone()).unwrap();
    assert_eq!(response.validate(), Ok(()));

    step["fields"][1]["name"] = json!("username");
    let response: ChallengeResponse = serde_json::from_value(step.clone()).unwrap();
    assert_eq!(
        response.validate(),
        Err(ValidationError::DuplicateFieldName("username".into()))
    );

    step["fields"][1]["name"] = json!("method");
    let response: ChallengeResponse = serde_json::from_value(step).unwrap();
    assert!(matches!(
        response.validate(),
        Err(ValidationError::ReservedFieldName(_))
    ));
}

#[test]
fn challenge_inputs_are_checked_before_encoding_and_after_decoding() {
    let text = common::form("challenge-request");
    let mut request = ChallengeRequest::from_form(&text).unwrap();
    request.inputs.insert("Bad Name".into(), Secret::new("x"));
    assert!(matches!(
        request.to_form(),
        Err(FormError::Invalid(ValidationError::InvalidFieldName(_)))
    ));
    assert!(matches!(
        ChallengeRequest::from_form(&format!("{text}&Bad-Name=x")),
        Err(FormError::Invalid(_))
    ));
}

#[test]
fn expires_at_is_required_for_ephemeral_credentials_only() {
    let ephemeral: CredentialsResponse =
        serde_json::from_value(common::json("credentials-response")).unwrap();
    assert_eq!(ephemeral.validate(), Ok(()));

    let mut without = common::json("credentials-response");
    without.as_object_mut().unwrap().remove("expires_at");
    let parsed: CredentialsResponse = serde_json::from_value(without).unwrap();
    assert_eq!(parsed.validate(), Err(ValidationError::ExpiresAtMismatch));

    let mut stat = common::json("credentials-response");
    stat["mode"] = json!("static");
    let parsed: CredentialsResponse = serde_json::from_value(stat).unwrap();
    assert_eq!(parsed.validate(), Err(ValidationError::ExpiresAtMismatch));

    let mut no_user = common::json("credentials-response");
    no_user.as_object_mut().unwrap().remove("auth_user");
    assert!(serde_json::from_value::<CredentialsResponse>(no_user).is_err());
}

#[test]
fn edge_mode_and_edge_object_go_together_and_require_the_edge_token() {
    let account = common::json("profile")["accounts"][1].clone();

    let mut no_object = account.clone();
    no_object.as_object_mut().unwrap().remove("edge");
    let mut profile = common::json("profile");
    profile["accounts"] = json!([no_object]);
    let parsed: Profile = serde_json::from_value(profile).unwrap();
    assert_eq!(
        parsed.accounts[0].needs_update().unwrap().reason,
        ValidationError::EdgeModeMismatch.to_string()
    );

    let mut not_required = account.clone();
    not_required["requires"] = json!([]);
    let mut profile = common::json("profile");
    profile["accounts"] = json!([not_required]);
    let parsed: Profile = serde_json::from_value(profile).unwrap();
    assert_eq!(
        parsed.accounts[0].needs_update().unwrap().reason,
        ValidationError::EdgeNotRequired.to_string()
    );

    let mut static_with_edge = account;
    static_with_edge["credential_mode"] = json!("static");
    let mut profile = common::json("profile");
    profile["accounts"] = json!([static_with_edge]);
    let parsed: Profile = serde_json::from_value(profile).unwrap();
    assert!(parsed.accounts[0].needs_update().is_some());

    let valid: Profile = serde_json::from_value(common::json("profile")).unwrap();
    assert_eq!(valid.accounts[1].parsed().unwrap().validate(), Ok(()));
}

#[test]
fn discovery_endpoints_must_be_same_origin_with_the_issuer() {
    let parse = |endpoint: &str| {
        let mut document = common::json("discovery-document");
        document["endpoints"]["token"] = json!(endpoint);
        DiscoveryDocument::parse(&document.to_string())
    };
    assert!(parse("/oauth/token").is_ok());
    assert!(parse("https://hail.example.com/oauth/token").is_ok());
    for bad in [
        "https://evil.example.net/oauth/token",
        "//evil.example.net/oauth/token",
        "http://hail.example.com/oauth/token",
        "https://hail.example.com:8443/oauth/token",
        "https://hail.example.com@evil.example.net/oauth/token",
        "/\\evil.example.net/oauth/token",
    ] {
        assert_eq!(
            parse(bad),
            Err(DocumentError::Invalid(
                ValidationError::CrossOriginEndpoint("token")
            )),
            "{bad}"
        );
    }

    let mut document = common::json("discovery-document");
    document["issuer"] = json!("ftp://hail.example.com");
    assert_eq!(
        DiscoveryDocument::parse(&document.to_string()),
        Err(DocumentError::Invalid(ValidationError::InvalidIssuer))
    );
}

#[test]
fn hpke_public_key_is_32_raw_bytes_in_unpadded_base64url() {
    let valid = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8";
    let key: HpkePublicKey = valid.parse().unwrap();
    assert_eq!(key.as_bytes()[31], 31);
    assert_eq!(key.to_string(), valid);

    for bad in [
        "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=",
        "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHg",
        "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8A",
        "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh+",
        "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh9",
        "",
    ] {
        assert!(bad.parse::<HpkePublicKey>().is_err(), "{bad}");
    }

    let mut update = common::json("device-update");
    update["push"]["hpke_public_key"] = json!("AAECAwQ");
    assert!(serde_json::from_value::<DeviceUpdate>(update).is_err());
}

#[test]
fn ca_pin_is_sha256_in_padded_standard_base64() {
    let valid = "sha256:5K8Iv//GatrSNKQqMJMJ+xsFSkZ4Enr+9NUa7SNiCx4=";
    let pin: CaPin = valid.parse().unwrap();
    assert_eq!(pin.digest().len(), 32);
    assert_eq!(pin.to_string(), valid);

    for bad in [
        "5K8Iv//GatrSNKQqMJMJ+xsFSkZ4Enr+9NUa7SNiCx4=",
        "sha1:5K8Iv//GatrSNKQqMJMJ+xsFSkZ4Enr+9NUa7SNiCx4=",
        "sha256:5K8Iv//GatrSNKQqMJMJ+xsFSkZ4Enr+9NUa7SNiCx4",
        "sha256:5K8Iv__GatrSNKQqMJMJ-xsFSkZ4Enr-9NUa7SNiCx4=",
        "sha256:AAAA",
    ] {
        assert!(bad.parse::<CaPin>().is_err(), "{bad}");
    }
}

#[test]
fn timestamps_accept_any_offset_and_emit_utc_with_milliseconds() {
    let parsed = Timestamp::parse("2026-12-02T13:00:00.123456+03:00").unwrap();
    assert_eq!(parsed.to_rfc3339().unwrap(), "2026-12-02T10:00:00.123Z");
    let from_z = Timestamp::parse("2026-12-02T10:00:00.123456Z").unwrap();
    assert_eq!(parsed, from_z);
    assert!(Timestamp::parse("2026-12-02 10:00:00").is_err());
}

#[test]
fn hail_client_header_matches_the_documented_example() {
    let example =
        r#"app="hail-desktop", version="1.0.0", core="1.0.0", platform=macos, caps=(ice video)"#;
    let info = ClientInfo::parse(example).unwrap();
    assert_eq!(info.app, "hail-desktop");
    assert_eq!(info.version, "1.0.0");
    assert_eq!(info.core, "1.0.0");
    assert_eq!(info.platform, Platform::Macos);
    assert_eq!(info.caps, vec![Capability::Ice, Capability::Video]);
    assert_eq!(info.to_header().unwrap(), example);
}

#[test]
fn hail_client_header_ignores_unknown_keys_and_tokens() {
    let info = ClientInfo::parse(
        r#"app="x", version="1", core="2", platform=haiku, extra=?1, caps=(ice warp "str" 5)"#,
    )
    .unwrap();
    assert_eq!(info.platform, Platform::Unknown("haiku".into()));
    assert_eq!(info.caps, vec![Capability::Ice]);

    let without_caps =
        ClientInfo::parse(r#"app="x", version="1", core="2", platform=ios"#).unwrap();
    assert!(without_caps.caps.is_empty());
}

#[test]
fn hail_client_header_rejects_garbage() {
    for garbage in [
        "",
        "hello world",
        "app=\"x\"",
        "app=(a b), version=\"1\"",
        "\u{0}\u{1}",
    ] {
        assert!(ClientInfo::parse(garbage).is_err(), "{garbage:?}");
    }
    assert_eq!(
        ClientInfo::parse(r#"app=hail, version="1", core="1", platform=ios"#),
        Err(ClientInfoError::WrongType("app"))
    );
    assert_eq!(
        ClientInfo::parse(r#"app="x", version="1", core="1", platform=ios, caps=ice"#),
        Err(ClientInfoError::WrongType("caps"))
    );
    let bad = ClientInfo {
        app: "naïve".into(),
        version: "1".into(),
        core: "1".into(),
        platform: Platform::Ios,
        caps: vec![],
    };
    assert_eq!(bad.to_header(), Err(ClientInfoError::Unencodable("app")));
}

#[test]
fn secrets_never_leak_through_debug_or_type_errors() {
    let request = ChallengeRequest::from_form(&common::form("challenge-request")).unwrap();
    let rendered = format!("{request:?}");
    assert!(!rendered.contains("correct horse"));
    assert!(!rendered.contains("sess-1"));

    let error = serde_json::from_value::<Secret>(json!(1234567))
        .unwrap_err()
        .to_string();
    assert!(!error.contains("1234567"), "{error}");
    let error = serde_json::from_value::<Secret>(json!(true))
        .unwrap_err()
        .to_string();
    assert!(error.contains("string"), "{error}");
}

#[test]
fn client_ids_and_close_codes() {
    assert!(ClientId::from("hail-ios").has_device());
    assert!(!ClientId::Console.has_device());
    assert_eq!(ClientId::KNOWN.len(), 5);
    assert_eq!(FieldKind::KNOWN, ["text", "secret", "otp", "choice"]);
    assert_eq!(CLOSE_ACCESS_TOKEN_EXPIRED, 4001);
    assert_eq!(CLOSE_SESSION_REVOKED, 4003);
}
