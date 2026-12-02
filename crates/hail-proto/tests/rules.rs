mod common;

use std::collections::BTreeMap;

use hail_proto::auth::{
    AuthorizeQuery, ChallengeField, ChallengeRequest, ChallengeResponse, ClientId, FieldKind,
    FormBody, RESERVED_PARAMETERS, TokenRequest, validate_field_name,
};
use hail_proto::capabilities::Capability;
use hail_proto::client::{ClientInfo, ClientInfoError};
use hail_proto::credentials::CredentialsResponse;
use hail_proto::device::{DeviceUpdate, Platform};
use hail_proto::discovery::{DiscoveryDocument, EndpointName};
use hail_proto::error::{FormError, ValidationError};
use hail_proto::events::{CLOSE_ACCESS_TOKEN_EXPIRED, CLOSE_SESSION_REVOKED};
use hail_proto::keys::{CaPin, HpkePublicKey};
use hail_proto::problem::Problem;
use hail_proto::profile::Profile;
use hail_proto::tolerant::{UpdateReason, Validate};
use hail_proto::{Secret, Timestamp};
use serde_json::{Value, json};
use url::Url;

fn field(name: &str, kind: &str, options: Value) -> Result<ChallengeField, serde_json::Error> {
    let mut value = json!({ "name": name, "kind": kind, "label": "L" });
    if !options.is_null() {
        value["options"] = options;
    }
    serde_json::from_value(value)
}

const CHALLENGE: &str = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";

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
    assert!(field("pick", "choice", options.clone()).is_ok());
    assert!(field("name", "text", Value::Null).is_ok());
    assert!(field("scan", "fingerprint", options.clone()).is_ok());
    for (name, kind, options) in [
        ("pick", "choice", Value::Null),
        ("pick", "choice", json!([])),
        ("name", "text", options),
        ("Bad Name", "text", Value::Null),
        ("method", "text", Value::Null),
    ] {
        assert!(field(name, kind, options).is_err(), "{name} {kind}");
    }
}

#[test]
fn a_challenge_field_is_required_unless_it_says_otherwise() {
    let implicit = field("name", "text", Value::Null).unwrap();
    assert!(implicit.required);
    let explicit: ChallengeField = serde_json::from_value(
        json!({ "name": "name", "kind": "text", "label": "L", "required": false }),
    )
    .unwrap();
    assert!(!explicit.required);
}

#[test]
fn a_step_with_duplicate_or_reserved_field_names_does_not_parse() {
    let mut step = common::json("challenge-response-step");
    let response: ChallengeResponse = serde_json::from_str(&step.to_string()).unwrap();
    assert_eq!(response.validate(), Ok(()));

    step["fields"][1]["name"] = json!("username");
    assert!(serde_json::from_str::<ChallengeResponse>(&step.to_string()).is_err());

    step["fields"][1]["name"] = json!("method");
    assert!(serde_json::from_str::<ChallengeResponse>(&step.to_string()).is_err());

    let mut choice = common::json("challenge-response-step");
    choice["fields"][2]
        .as_object_mut()
        .unwrap()
        .remove("options");
    assert!(serde_json::from_str::<ChallengeResponse>(&choice.to_string()).is_err());
}

fn decoded<T: FormBody>(text: &str) -> [Result<T, String>; 2] {
    [
        T::from_form(text).map_err(|error| error.to_string()),
        serde_urlencoded::from_str::<T>(text).map_err(|error| error.to_string()),
    ]
}

fn rejected<T: FormBody + std::fmt::Debug>(text: &str, expected: ValidationError) {
    for result in decoded::<T>(text) {
        let error = result.expect_err(text);
        assert!(error.contains(&expected.to_string()), "{text}: {error}");
    }
}

fn rejected_without<T: FormBody + std::fmt::Debug>(text: &str, parameter: &str) {
    for result in decoded::<T>(text) {
        let error = result.expect_err(text);
        assert!(error.contains(&format!("`{parameter}`")), "{text}: {error}");
    }
}

#[test]
fn challenge_inputs_are_checked_before_encoding_and_on_every_decode_path() {
    let text = common::form("challenge-request");
    let mut request = ChallengeRequest::from_form(&text).unwrap();
    request.inputs.insert("Bad Name".into(), Secret::new("x"));
    assert!(matches!(
        request.to_form(),
        Err(FormError::Invalid(ValidationError::InvalidFieldName(_)))
    ));
    rejected::<ChallengeRequest>(
        &format!("{text}&Username=x"),
        ValidationError::InvalidFieldName("Username".into()),
    );
}

#[test]
fn expires_at_is_required_for_ephemeral_credentials_only() {
    let ephemeral: CredentialsResponse =
        serde_json::from_str(&common::json("credentials-response").to_string()).unwrap();
    assert_eq!(ephemeral.validate(), Ok(()));

    let mut without = common::json("credentials-response");
    without.as_object_mut().unwrap().remove("expires_at");
    assert!(serde_json::from_str::<CredentialsResponse>(&without.to_string()).is_err());

    let mut stat = common::json("credentials-response");
    stat["mode"] = json!("static");
    assert!(serde_json::from_str::<CredentialsResponse>(&stat.to_string()).is_err());
    stat.as_object_mut().unwrap().remove("expires_at");
    assert!(serde_json::from_str::<CredentialsResponse>(&stat.to_string()).is_ok());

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
        UpdateReason::EdgeMismatch
    );

    let mut not_required = account.clone();
    not_required["requires"] = json!([]);
    let mut profile = common::json("profile");
    profile["accounts"] = json!([not_required]);
    let parsed: Profile = serde_json::from_value(profile).unwrap();
    assert_eq!(
        parsed.accounts[0].needs_update().unwrap().reason,
        UpdateReason::EdgeMismatch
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

fn discovery_text(issuer: &str, token: &str) -> String {
    let mut document = common::json("discovery-document");
    document["issuer"] = json!(issuer);
    document["endpoints"]["token"] = json!(token);
    document.to_string()
}

#[test]
fn endpoints_are_absolute_paths_on_the_issuer_origin_and_a_path_prefix_belongs_in_the_endpoint() {
    for (issuer, token, expected) in [
        (
            "https://hail.example.com",
            "/oauth/token",
            "https://hail.example.com/oauth/token",
        ),
        (
            "https://hail.example.com",
            "/api/v1/me",
            "https://hail.example.com/api/v1/me",
        ),
        (
            "https://hail.example.com/tenant",
            "/tenant/oauth/token",
            "https://hail.example.com/tenant/oauth/token",
        ),
        (
            "https://hail.example.com/tenant/",
            "/oauth/token",
            "https://hail.example.com/oauth/token",
        ),
    ] {
        let document = DiscoveryDocument::parse(&discovery_text(issuer, token)).unwrap();
        let url = document.endpoint_url(EndpointName::Token).unwrap();
        assert_eq!(
            url.as_str(),
            expected,
            "endpoints resolve against the issuer origin only"
        );
        assert_eq!(url.origin(), document.issuer.url().origin());
    }
}

#[test]
fn endpoints_that_are_not_plain_absolute_paths_are_rejected_on_every_parse_path() {
    for bad in [
        "@evil.example/x",
        ".evil.example/x",
        "https://evil/x",
        "//evil/x",
        "\\\\evil",
        "/\\evil.example/x",
        "?q=1",
        "#frag",
        "/x?q=1",
        "/x#frag",
        "",
        "x/y",
        "https://hail.example.com:443/x",
        "https://hail.example.com/oauth/token",
        "/a/../x",
        "/..",
        "/./x",
        "/%2E%2e/x",
        "/a b",
        "/a\tb",
        "/a\u{0}b",
        "/caf\u{e9}",
    ] {
        let text = discovery_text("https://hail.example.com", bad);
        assert!(
            serde_json::from_str::<DiscoveryDocument>(&text).is_err(),
            "{bad:?}"
        );
        assert!(DiscoveryDocument::parse(&text).is_err(), "{bad:?}");
    }
}

#[test]
fn the_issuer_is_https_or_loopback_http_without_userinfo_query_or_fragment() {
    for good in [
        "https://hail.example.com",
        "http://localhost:8080",
        "http://dev.localhost",
        "http://127.0.0.2",
        "http://[::1]:9000",
    ] {
        assert!(
            DiscoveryDocument::parse(&discovery_text(good, "/oauth/token")).is_ok(),
            "{good}"
        );
    }
    let slashed =
        DiscoveryDocument::parse(&discovery_text("https://hail.example.com/", "/oauth/token"))
            .unwrap();
    assert_eq!(slashed.issuer.as_str(), "https://hail.example.com");
    assert_eq!(
        serde_json::to_value(&slashed).unwrap()["issuer"],
        "https://hail.example.com"
    );

    for bad in [
        "http://hail.example.com",
        "http://localhost.evil.example",
        "http://128.0.0.1",
        "https://user@hail.example.com",
        "https://user:pw@hail.example.com",
        "https://evil.example\\@hail.example.com",
        "https://hail.example.com?q=1",
        "https://hail.example.com/?",
        "https://hail.example.com#frag",
        "https:hail.example.com",
        "https:/hail.example.com",
        "https:///hail.example.com",
        "https://hail.example.com/a/../b",
        "https://hail.example.com/%2e%2e/",
        "https://hail.example.com:",
        "https://hail.example.com:0",
        "https://hail.example.com:443",
        "https://HAIL.example.com",
        "https://a.b..c",
        "ftp://hail.example.com",
        "hail.example.com",
        "",
    ] {
        let text = discovery_text(bad, "/oauth/token");
        assert!(
            serde_json::from_str::<DiscoveryDocument>(&text).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn the_discovery_document_must_come_from_the_issuer_origin() {
    let document =
        DiscoveryDocument::parse(&discovery_text("https://hail.example.com", "/oauth/token"))
            .unwrap();
    let source = |url: &str| document.verify_source(&Url::parse(url).unwrap());
    assert_eq!(source("https://hail.example.com/.well-known/hail"), Ok(()));
    for other in [
        "https://evil.example/.well-known/hail",
        "http://hail.example.com/.well-known/hail",
        "https://hail.example.com:8443/.well-known/hail",
        "https://www.hail.example.com/.well-known/hail",
    ] {
        assert_eq!(
            source(other),
            Err(ValidationError::UntrustedSource),
            "{other}"
        );
    }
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
fn only_from_form_sees_repeated_parameters_and_bad_utf8() {
    let text = common::form("challenge-request");
    let repeated = format!("{text}&username=bob");
    assert_eq!(
        ChallengeRequest::from_form(&repeated),
        Err(FormError::DuplicateParameter)
    );
    assert!(serde_urlencoded::from_str::<ChallengeRequest>(&repeated).is_ok());
    assert_eq!(
        TokenRequest::from_form(
            "grant_type=refresh_token&client_id=hail-ios&refresh_token=a&refresh_token=b"
        ),
        Err(FormError::DuplicateParameter)
    );
    assert_eq!(
        ChallengeRequest::from_form(&format!("{text}&otp=%ff")),
        Err(FormError::InvalidEncoding)
    );
    let decoded = ChallengeRequest::from_form(&format!("{text}&note=a+b%2Bc%zz")).unwrap();
    assert_eq!(decoded.inputs["note"].expose(), "a b+c%zz");
}

#[test]
fn empty_values_count_as_absent_on_every_decode_path() {
    let code = common::form("token-request-code");
    let without_uri = code.split("&redirect_uri=").next().unwrap();
    for result in decoded::<TokenRequest>(&format!("{without_uri}&redirect_uri=")) {
        let Ok(TokenRequest::AuthorizationCode(grant)) = result else {
            panic!("expected an authorization code grant");
        };
        assert_eq!(grant.redirect_uri, None);
    }

    let base = "client_id=hail-desktop&response_type=code&method=local&username=alice";
    for result in decoded::<ChallengeRequest>(&format!(
        "{base}&auth_session=&password=&code_challenge={CHALLENGE}&code_challenge_method=S256"
    )) {
        let request = result.unwrap();
        assert!(request.is_first());
        assert_eq!(request.inputs.len(), 1);
    }
    rejected::<ChallengeRequest>(
        &format!("{base}&auth_session="),
        ValidationError::MissingParameter("code_challenge"),
    );
    rejected_without::<ChallengeRequest>(
        "client_id=hail-desktop&response_type=code&auth_session=s&method=",
        "method",
    );
}

#[test]
fn unsupported_grants_cannot_be_encoded() {
    assert!(matches!(
        TokenRequest::Unsupported.to_form(),
        Err(FormError::Encode(_))
    ));
}

#[test]
fn the_first_challenge_request_carries_an_s256_code_challenge() {
    let first =
        |extra: &str| format!("client_id=hail-desktop&response_type=code&method=local{extra}");
    let missing = ValidationError::MissingParameter;
    rejected::<ChallengeRequest>(&first(""), missing("code_challenge"));
    rejected::<ChallengeRequest>(
        &first("&code_challenge_method=S256"),
        missing("code_challenge"),
    );
    rejected::<ChallengeRequest>(
        &first(&format!("&code_challenge={CHALLENGE}")),
        missing("code_challenge_method"),
    );
    for result in decoded::<ChallengeRequest>(&first(&format!(
        "&code_challenge={CHALLENGE}&code_challenge_method=plain"
    ))) {
        assert!(result.is_err());
    }
    for extra in [
        format!("&code_challenge={CHALLENGE}&code_challenge_method=S256"),
        "&auth_session=sess-1".to_owned(),
    ] {
        for result in decoded::<ChallengeRequest>(&first(&extra)) {
            assert!(result.is_ok(), "{extra}");
        }
    }

    for (challenge, valid) in [
        ("a".repeat(42), false),
        ("a".repeat(43), true),
        ("a".repeat(128), true),
        ("a".repeat(129), false),
        (format!("{}%2B", "a".repeat(42)), false),
        (format!("{}-._~", "A0".repeat(20)), true),
    ] {
        let text = first(&format!(
            "&code_challenge={challenge}&code_challenge_method=S256"
        ));
        if valid {
            for result in decoded::<ChallengeRequest>(&text) {
                assert!(result.is_ok(), "{challenge}");
            }
        } else {
            rejected::<ChallengeRequest>(&text, ValidationError::InvalidCodeChallenge);
        }
    }

    let authorize = common::form("authorize-query").replace(CHALLENGE, "short");
    rejected::<AuthorizeQuery>(&authorize, ValidationError::InvalidCodeChallenge);
    let no_state = common::form("authorize-query").replace("state=xyz", "state=");
    rejected_without::<AuthorizeQuery>(&no_state, "state");
}

#[test]
fn first_and_subsequent_challenge_requests_are_built_separately() {
    let inputs = BTreeMap::from([("username".to_owned(), Secret::new("alice"))]);
    let first = ChallengeRequest::first(
        ClientId::Desktop,
        "local",
        CHALLENGE,
        Some("dev-1".into()),
        inputs.clone(),
    )
    .unwrap();
    assert!(first.is_first());
    assert_eq!(
        ChallengeRequest::from_form(&first.to_form().unwrap()),
        Ok(first)
    );
    assert_eq!(
        ChallengeRequest::first(ClientId::Desktop, "local", "short", None, inputs.clone()),
        Err(ValidationError::InvalidCodeChallenge)
    );

    let next = ChallengeRequest::subsequent(
        ClientId::Desktop,
        "local",
        Secret::new("sess-1"),
        inputs.clone(),
    )
    .unwrap();
    assert!(!next.is_first());
    assert_eq!(next.code_challenge, None);
    assert_eq!(
        ChallengeRequest::from_form(&next.to_form().unwrap()),
        Ok(next)
    );
    assert_eq!(
        ChallengeRequest::subsequent(ClientId::Desktop, "local", Secret::new(""), inputs),
        Err(ValidationError::MissingParameter("auth_session"))
    );
}

#[test]
fn a_problem_from_a_proxy_may_lack_title_and_code_but_ours_always_has_a_code() {
    let proxy: Problem = serde_json::from_value(json!({ "status": 502 })).unwrap();
    assert_eq!(proxy.code, None);
    assert_eq!(proxy.title, None);
    assert_eq!(proxy.problem_type, "about:blank");

    let ours = Problem::new(403, "device_revoked", "Device revoked")
        .with_type("https://hail.example.com/problems/device-revoked")
        .with_detail("This installation has been signed out by an administrator");
    assert_eq!(
        serde_json::to_value(&ours).unwrap(),
        common::json("problem")
    );
}

#[test]
fn the_hpke_suite_has_a_single_value() {
    let mut update = common::json("device-update");
    update["push"]["hpke_suite"] = json!("x25519-sha256-aes128gcm");
    assert!(serde_json::from_value::<DeviceUpdate>(update).is_err());
}

#[test]
fn the_profile_schema_version_can_be_read_without_parsing_the_rest() {
    let future = json!({ "schema_version": 2, "organisation": 7, "accounts": "later" });
    assert_eq!(Profile::peek_schema_version(&future.to_string()), Ok(2));
    assert!(serde_json::from_value::<Profile>(future).is_err());
    assert!(Profile::peek_schema_version(r#"{"schema_version":"1"}"#).is_err());
    assert!(Profile::peek_schema_version("{}").is_err());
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
