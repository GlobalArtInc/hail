mod common;

use hail_proto::admin::User;
use hail_proto::auth::{
    AuthorizeQuery, ChallengeRequest, ChallengeResponse, FormBody, OAuthError, RevokeRequest,
    TokenRequest, TokenResponse,
};
use hail_proto::credentials::CredentialsResponse;
use hail_proto::device::{Device, DeviceUpdate};
use hail_proto::directory::{DirectoryEntry, DirectoryPage, DirectoryQuery};
use hail_proto::discovery::DiscoveryDocument;
use hail_proto::events::{EventEnvelope, EventsQuery};
use hail_proto::problem::Problem;
use hail_proto::profile::{Profile, ProfileUser};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

fn json_roundtrip<T: Serialize + DeserializeOwned>(name: &str) {
    let expected = common::json(name);
    let parsed: T = serde_json::from_value(expected.clone())
        .unwrap_or_else(|e| panic!("fixture {name} does not parse: {e}"));
    let actual = serde_json::to_value(&parsed).expect("serialises");
    assert_eq!(actual, expected, "fixture {name} changed in a round trip");
}

fn with_future_fields(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for (key, child) in map.iter_mut() {
                if key != "data" {
                    with_future_fields(child);
                }
            }
            map.insert("future_field".into(), json!({ "nested": [1, 2] }));
        }
        Value::Array(items) => items.iter_mut().for_each(with_future_fields),
        _ => {}
    }
}

fn json_ignores_unknown_fields<T: Serialize + DeserializeOwned>(name: &str) {
    let expected = common::json(name);
    let mut extended = expected.clone();
    with_future_fields(&mut extended);
    let parsed: T = serde_json::from_value(extended)
        .unwrap_or_else(|e| panic!("fixture {name} with unknown fields does not parse: {e}"));
    let actual = serde_json::to_value(&parsed).expect("serialises");
    assert_eq!(actual, expected, "fixture {name}");
}

fn form_roundtrip<T: FormBody>(name: &str) {
    let text = common::form(name);
    let parsed = T::from_form(&text).unwrap_or_else(|e| panic!("form {name}: {e}"));
    assert_eq!(parsed.to_form().expect("encodes"), text, "form {name}");
}

fn form_ignores_unknown_params<T: FormBody>(name: &str) {
    let text = common::form(name);
    let expected = T::from_form(&text).expect("parses");
    let extended = T::from_form(&format!("{text}&future_field=1")).expect("parses with extra");
    assert_eq!(
        extended.to_form().expect("encodes"),
        expected.to_form().expect("encodes"),
        "form {name}"
    );
}

macro_rules! json_cases {
    ($($test:ident: $name:literal => $ty:ty),+ $(,)?) => {
        $(
            #[test]
            fn $test() {
                json_roundtrip::<$ty>($name);
                json_ignores_unknown_fields::<$ty>($name);
            }
        )+
    };
}

json_cases! {
    discovery_document: "discovery-document" => DiscoveryDocument,
    challenge_step: "challenge-response-step" => ChallengeResponse,
    challenge_code: "challenge-response-code" => ChallengeResponse,
    token_response: "token-response" => TokenResponse,
    oauth_error: "oauth-error" => OAuthError,
    problem: "problem" => Problem,
    profile: "profile" => Profile,
    credentials: "credentials-response" => CredentialsResponse,
    device: "device" => Device,
    device_update: "device-update" => DeviceUpdate,
    event_envelope: "event-envelope" => EventEnvelope,
    directory_page: "directory-page" => DirectoryPage,
}

#[test]
fn authorize_query_form() {
    form_roundtrip::<AuthorizeQuery>("authorize-query");
    form_ignores_unknown_params::<AuthorizeQuery>("authorize-query");
}

#[test]
fn token_request_forms() {
    for name in ["token-request-code", "token-request-refresh"] {
        form_roundtrip::<TokenRequest>(name);
        form_ignores_unknown_params::<TokenRequest>(name);
    }
}

#[test]
fn revoke_request_form() {
    form_roundtrip::<RevokeRequest>("revoke-request");
    form_ignores_unknown_params::<RevokeRequest>("revoke-request");
}

#[test]
fn events_query_form() {
    form_roundtrip::<EventsQuery>("events-query");
}

#[test]
fn directory_query_form() {
    form_roundtrip::<DirectoryQuery>("directory-query");
    form_ignores_unknown_params::<DirectoryQuery>("directory-query");
    let empty = DirectoryQuery::from_form("q=&limit=&cursor=").unwrap();
    assert_eq!(empty, DirectoryQuery::default());
    assert!(DirectoryQuery::from_form("q=a&q=b").is_err());
    assert!(DirectoryQuery::from_form("limit=-1").is_err());
}

#[test]
fn challenge_request_form_keeps_inputs_flat() {
    form_roundtrip::<ChallengeRequest>("challenge-request");
    let request = ChallengeRequest::from_form(&common::form("challenge-request")).unwrap();
    assert_eq!(request.inputs.len(), 2);
    assert_eq!(request.inputs["username"].expose(), "alice");
    assert_eq!(request.inputs["password"].expose(), "correct horse");
}

fn avatar_is_optional<T: Serialize + DeserializeOwned>(old: Value, fields: &[&str]) {
    let parsed: T = serde_json::from_value(old.clone()).expect("old JSON parses");
    assert_eq!(serde_json::to_value(&parsed).unwrap(), old);
    let mut current = old;
    for field in fields {
        current[*field] = json!(format!("{field}-1"));
    }
    let parsed: T = serde_json::from_value(current.clone()).expect("new JSON parses");
    assert_eq!(serde_json::to_value(&parsed).unwrap(), current);
}

#[test]
fn avatar_tokens_are_optional_and_omitted_when_absent() {
    avatar_is_optional::<DirectoryEntry>(
        json!({"id": "u1", "name": "Ada", "extensions": []}),
        &["avatar"],
    );
    avatar_is_optional::<ProfileUser>(
        json!({"display_name": "Ada", "email": "ada@example.com"}),
        &["id", "avatar"],
    );
    avatar_is_optional::<User>(
        json!({
            "id": "u1",
            "email": "ada@example.com",
            "display_name": "Ada",
            "status": "active",
            "roles": [],
            "locked_until": null,
            "must_change_password": false,
            "groups": [],
            "account_count": 0,
            "device_count": 0,
            "last_sign_in": null,
            "etag": "\"user-1-1\"",
            "attributes": {},
            "created_at": "2026-12-22T10:00:00Z",
            "password_changed_at": null,
            "failed_attempts": 0
        }),
        &["avatar"],
    );
}
