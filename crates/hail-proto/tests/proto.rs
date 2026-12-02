use std::fs;
use std::path::PathBuf;

use hail_proto::Secret;
use hail_proto::auth::{
    ChallengeRequest, ChallengeResponse, FieldKind, OAuthError, TokenRequest, TokenResponse,
};
use hail_proto::capabilities::Capability;
use hail_proto::credentials::CredentialsResponse;
use hail_proto::device::{Device, DeviceRegistration};
use hail_proto::discovery::{DiscoveryDocument, Flow};
use hail_proto::events::{EventEnvelope, EventType, EventsQuery};
use hail_proto::profile::{CredentialMode, Profile};
use hail_proto::schema;
use schemars::schema_for;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

const FIXTURES: [&str; 13] = [
    "discovery-document",
    "challenge-request",
    "challenge-response-step",
    "challenge-response-code",
    "token-request",
    "token-response",
    "oauth-error",
    "credentials-response",
    "device-registration",
    "device",
    "event-envelope",
    "events-query",
    "profile",
];

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn fixture(name: &str) -> Value {
    let path = crate_dir()
        .join("tests/fixtures")
        .join(format!("{name}.json"));
    let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn roundtrip<T: Serialize + DeserializeOwned>(name: &str) {
    let expected = fixture(name);
    let parsed: T = serde_json::from_value(expected.clone())
        .unwrap_or_else(|e| panic!("fixture {name} does not parse: {e}"));
    let actual = serde_json::to_value(&parsed).expect("serialises");
    assert_eq!(actual, expected, "fixture {name} changed in a round trip");
}

fn roundtrip_with_future_fields<T: Serialize + DeserializeOwned>(name: &str) {
    fn inject(value: &mut Value) {
        match value {
            Value::Object(map) => {
                for (key, child) in map.iter_mut() {
                    if key != "inputs" && key != "data" {
                        inject(child);
                    }
                }
                map.insert("future_field".into(), json!({ "nested": [1, 2] }));
            }
            Value::Array(items) => items.iter_mut().for_each(inject),
            _ => {}
        }
    }
    let expected = fixture(name);
    let mut extended = expected.clone();
    inject(&mut extended);
    let parsed: T = serde_json::from_value(extended)
        .unwrap_or_else(|e| panic!("fixture {name} with unknown fields does not parse: {e}"));
    assert_eq!(
        serde_json::to_value(&parsed).expect("serialises"),
        expected,
        "fixture {name}"
    );
}

fn check_all<F: Fn(&str)>(each: F) {
    FIXTURES.into_iter().for_each(each);
}

macro_rules! by_fixture {
    ($helper:ident, $name:expr) => {
        match $name {
            "discovery-document" => $helper::<DiscoveryDocument>($name),
            "challenge-request" => $helper::<ChallengeRequest>($name),
            "challenge-response-step" | "challenge-response-code" => {
                $helper::<ChallengeResponse>($name)
            }
            "token-request" => $helper::<TokenRequest>($name),
            "token-response" => $helper::<TokenResponse>($name),
            "oauth-error" => $helper::<OAuthError>($name),
            "credentials-response" => $helper::<CredentialsResponse>($name),
            "device-registration" => $helper::<DeviceRegistration>($name),
            "device" => $helper::<Device>($name),
            "event-envelope" => $helper::<EventEnvelope>($name),
            "events-query" => $helper::<EventsQuery>($name),
            "profile" => $helper::<Profile>($name),
            other => panic!("no type registered for fixture {other}"),
        }
    };
}

#[test]
fn every_fixture_round_trips() {
    check_all(|name| by_fixture!(roundtrip, name));
}

#[test]
fn unknown_fields_are_ignored_everywhere() {
    check_all(|name| by_fixture!(roundtrip_with_future_fields, name));
}

#[test]
fn unknown_flow_is_kept_and_does_not_break_discovery() {
    let mut doc = fixture("discovery-document");
    doc["auth_methods"][0]["flow"] = json!("hologram");
    let parsed: DiscoveryDocument = serde_json::from_value(doc.clone()).unwrap();
    assert_eq!(
        parsed.auth_methods[0].flow,
        Flow::Unknown("hologram".into())
    );
    assert!(!parsed.auth_methods[0].flow.is_known());
    assert_eq!(parsed.auth_methods[1].flow, Flow::Browser);
    assert_eq!(serde_json::to_value(&parsed).unwrap(), doc);
}

#[test]
fn unknown_field_kind_is_kept_and_does_not_break_a_step() {
    let mut step = fixture("challenge-response-step");
    step["fields"][0]["kind"] = json!("fingerprint");
    let parsed: ChallengeResponse = serde_json::from_value(step.clone()).unwrap();
    let ChallengeResponse::Step(parsed_step) = &parsed else {
        panic!("expected a step");
    };
    assert_eq!(
        parsed_step.fields[0].kind,
        FieldKind::Unknown("fingerprint".into())
    );
    assert_eq!(parsed_step.fields[1].kind, FieldKind::Secret);
    assert_eq!(serde_json::to_value(&parsed).unwrap(), step);
}

#[test]
fn unknown_event_type_capability_and_credential_mode_are_kept() {
    let mut event = fixture("event-envelope");
    event["type"] = json!("presence_changed");
    let parsed: EventEnvelope = serde_json::from_value(event.clone()).unwrap();
    assert_eq!(parsed.r#type, EventType::Unknown("presence_changed".into()));
    assert_eq!(serde_json::to_value(&parsed).unwrap(), event);

    let mut profile = fixture("profile");
    profile["accounts"][0]["requires"] = json!(["ice", "quantum"]);
    profile["accounts"][0]["credential_mode"] = json!("hsm");
    let parsed: Profile = serde_json::from_value(profile.clone()).unwrap();
    assert_eq!(
        parsed.accounts[0].requires,
        vec![Capability::Ice, Capability::Unknown("quantum".into())]
    );
    assert_eq!(
        parsed.accounts[0].credential_mode,
        CredentialMode::Unknown("hsm".into())
    );
    assert_eq!(serde_json::to_value(&parsed).unwrap(), profile);
}

#[test]
fn capability_tokens_use_the_documented_spelling() {
    let tokens = ["ice", "video", "dtls-srtp", "edge", "flow-negotiate"];
    assert_eq!(Capability::KNOWN, tokens);
    for token in tokens {
        let capability = Capability::from(token);
        assert!(capability.is_known(), "{token}");
        assert_eq!(capability.as_str(), token);
    }
}

#[test]
fn secrets_are_redacted_in_debug_output() {
    let request: ChallengeRequest = serde_json::from_value(fixture("challenge-request")).unwrap();
    let rendered = format!("{request:?} {:?}", Secret::new("hunter2"));
    assert!(!rendered.contains("correct horse"));
    assert!(!rendered.contains("hunter2"));
}

fn collect_names(value: &Value, names: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                if (key == "properties" || key == "$defs" || key == "schemas")
                    && let Value::Object(inner) = child
                {
                    names.extend(inner.keys().cloned());
                }
                collect_names(child, names);
            }
        }
        Value::Array(items) => items.iter().for_each(|item| collect_names(item, names)),
        _ => {}
    }
}

fn leaks_secret(schema: &Value) -> bool {
    let mut names = Vec::new();
    collect_names(schema, &mut names);
    let text = schema.to_string();
    names.iter().any(|name| {
        let lower = name.to_lowercase();
        lower.contains("password") || lower.contains("secret")
    }) || text.contains("\"format\":\"password\"")
}

#[test]
fn profile_and_discovery_schemas_have_no_secret_fields() {
    let profile = serde_json::to_value(schema_for!(Profile)).unwrap();
    let discovery = serde_json::to_value(schema_for!(DiscoveryDocument)).unwrap();
    assert!(
        !leaks_secret(&profile),
        "profile schema exposes a secret field"
    );
    assert!(
        !leaks_secret(&discovery),
        "discovery schema exposes a secret field"
    );

    let credentials = serde_json::to_value(schema_for!(CredentialsResponse)).unwrap();
    assert!(
        leaks_secret(&credentials),
        "detector must see the credentials password"
    );
}

#[test]
fn committed_schemas_match_the_types() {
    let dir = crate_dir().join("schema");
    let mut stale = Vec::new();
    for (name, generated) in schema::generated_files() {
        match fs::read_to_string(dir.join(&name)) {
            Ok(committed) if committed == generated => {}
            _ => stale.push(name),
        }
    }
    assert!(
        stale.is_empty(),
        "schema files out of date: {stale:?}\nregenerate with: cargo run -p hail-proto --bin export-schemas"
    );
}
