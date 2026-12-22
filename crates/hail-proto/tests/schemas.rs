mod common;

use std::collections::BTreeSet;
use std::fs;

use hail_proto::auth::{ChallengeRequest, TokenResponse};
use hail_proto::credentials::CredentialsResponse;
use hail_proto::directory;
use hail_proto::discovery::DiscoveryDocument;
use hail_proto::profile::Profile;
use hail_proto::schema::{self, canonicalize};
use schemars::schema_for;
use serde_json::{Value, json};

#[test]
fn committed_schemas_match_the_types_and_have_no_orphans() {
    let dir = common::crate_dir().join("schema");
    let mut problems = Vec::new();
    let mut expected = BTreeSet::new();
    for (name, generated) in schema::generated_files() {
        match fs::read_to_string(dir.join(&name)) {
            Ok(committed) if committed == generated => {}
            Ok(_) => problems.push(format!("stale: {name}")),
            Err(_) => problems.push(format!("missing: {name}")),
        }
        expected.insert(name);
    }
    for entry in fs::read_dir(&dir).expect("schema directory exists") {
        let name = entry
            .expect("readable entry")
            .file_name()
            .to_string_lossy()
            .into_owned();
        if !expected.contains(&name) {
            problems.push(format!("orphan: {name}"));
        }
    }
    assert!(
        problems.is_empty(),
        "schema files out of date: {problems:?}\nregenerate with: cargo run -p hail-proto --bin export-schemas"
    );
}

#[test]
fn generated_schemas_have_sorted_keys() {
    let tangled = json!({ "b": { "z": 1, "a": 2 }, "a": [ { "y": 1, "x": 2 } ] });
    assert_eq!(
        serde_json::to_string(&canonicalize(tangled)).unwrap(),
        r#"{"a":[{"x":2,"y":1}],"b":{"a":2,"z":1}}"#
    );
}

fn generated(file: &str) -> Value {
    let (_, text) = schema::generated_files()
        .into_iter()
        .find(|(name, _)| name == file)
        .unwrap_or_else(|| panic!("{file} is generated"));
    serde_json::from_str(&text).unwrap()
}

#[test]
fn openapi_declares_the_media_type_per_operation() {
    let document = generated(schema::OPENAPI_FILE);
    assert_eq!(document["openapi"], "3.1.0");
    let form = "application/x-www-form-urlencoded";
    for path in ["/oauth/challenge", "/oauth/token", "/oauth/revoke"] {
        let content = &document["paths"][path]["post"]["requestBody"]["content"];
        assert!(content.get(form).is_some(), "{path}");
        assert!(content.get("application/json").is_none(), "{path}");
    }
    let authorize = &document["paths"]["/oauth/authorize"];
    let content = &authorize["post"]["requestBody"]["content"];
    assert!(content.get(form).is_some());
    for (method, status) in [
        ("get", "200"),
        ("get", "400"),
        ("post", "200"),
        ("post", "403"),
    ] {
        let content = &authorize[method]["responses"][status]["content"];
        assert!(content.get("text/html").is_some(), "{method} {status}");
        assert!(
            content.get("application/json").is_none(),
            "{method} {status}"
        );
    }
    assert!(authorize["get"]["responses"].get("302").is_some());
    assert!(authorize["post"]["responses"].get("303").is_some());
    let problem = &document["paths"]["/api/v1/me/profile"]["get"]["responses"]["401"]["content"];
    assert!(problem.get("application/problem+json").is_some());
}

fn has_header(operation: &Value, name: &str) -> bool {
    operation["parameters"].as_array().is_some_and(|items| {
        items
            .iter()
            .any(|p| p["in"] == "header" && p["name"] == name)
    })
}

#[test]
fn openapi_declares_bearer_auth_the_client_header_and_response_headers() {
    let document = generated(schema::OPENAPI_FILE);
    assert_eq!(
        document["components"]["securitySchemes"][schema::BEARER_SCHEME],
        json!({ "type": "http", "scheme": "bearer" })
    );
    for (path, method) in [
        ("/api/v1/me/profile", "get"),
        ("/api/v1/me/accounts/{id}/credentials", "post"),
        ("/api/v1/me/device", "get"),
        ("/api/v1/me/device", "put"),
        ("/api/v1/events", "get"),
        ("/api/v1/directory", "get"),
        ("/api/v1/users/{id}/avatar", "get"),
    ] {
        let operation = &document["paths"][path][method];
        assert_eq!(operation["security"], json!([{ "bearer": [] }]), "{path}");
        assert!(has_header(operation, "Hail-Client"), "{path}");
        let unauthorized = &operation["responses"]["401"]["headers"];
        assert!(unauthorized.get("WWW-Authenticate").is_some(), "{path}");
    }
    for path in ["/oauth/challenge", "/oauth/token", "/oauth/revoke"] {
        let operation = &document["paths"][path]["post"];
        assert!(has_header(operation, "Hail-Client"), "{path}");
        assert!(operation.get("security").is_none(), "{path}");
    }
    for status in ["429", "503"] {
        let headers =
            &document["paths"]["/oauth/challenge"]["post"]["responses"][status]["headers"];
        assert!(headers.get("Retry-After").is_some(), "{status}");
    }
    let credentials =
        &document["paths"]["/api/v1/me/accounts/{id}/credentials"]["post"]["responses"];
    for status in [
        "200", "400", "401", "403", "404", "408", "409", "413", "415", "429", "500", "503",
    ] {
        assert!(credentials.get(status).is_some(), "{status}");
    }
    for status in ["429", "503"] {
        assert!(
            credentials[status]["headers"].get("Retry-After").is_some(),
            "{status}"
        );
    }
    let events = &document["paths"]["/api/v1/events"]["get"]["responses"];
    for status in ["101", "400", "401", "403", "405", "426", "429", "503"] {
        assert!(events.get(status).is_some(), "{status}");
    }
    assert!(events["426"]["headers"].get("Upgrade").is_some());
    for status in ["429", "503"] {
        assert!(
            events[status]["headers"].get("Retry-After").is_some(),
            "{status}"
        );
    }
}

#[test]
fn openapi_states_the_directory_limits_and_refusals() {
    let document = generated(schema::OPENAPI_FILE);
    let operation = &document["paths"]["/api/v1/directory"]["get"];
    for status in ["200", "400", "401", "429", "500", "503"] {
        assert!(operation["responses"].get(status).is_some(), "{status}");
    }
    for status in ["429", "503"] {
        let headers = &operation["responses"][status]["headers"];
        assert!(headers.get("Retry-After").is_some(), "{status}");
    }
    let parameter = |name: &str| {
        operation["parameters"]
            .as_array()
            .unwrap()
            .iter()
            .find(|parameter| parameter["name"] == name)
            .unwrap_or_else(|| panic!("{name}"))
            .clone()
    };
    assert_eq!(
        parameter("q")["schema"]["maxLength"],
        json!(directory::MAX_QUERY_CHARS)
    );
    assert_eq!(
        parameter("limit")["schema"]["maximum"],
        json!(directory::MAX_LIMIT)
    );
    assert_eq!(parameter("limit")["schema"]["minimum"], json!(1));
    assert_eq!(parameter("cursor")["in"], "query");
}

#[test]
fn open_discriminators_accept_future_values_in_every_schema() {
    let components = generated(schema::OPENAPI_COMPONENTS_FILE);
    for (file, component, tag, known) in [
        (
            "challenge-response.json",
            "ChallengeResponse",
            "status",
            json!(["step", "code"]),
        ),
        (
            "token-request.json",
            "TokenRequest",
            "grant_type",
            json!(["authorization_code", "refresh_token"]),
        ),
    ] {
        for schema in [generated(file), components["schemas"][component].clone()] {
            let branches = schema["anyOf"].as_array().expect("anyOf");
            let fallback = &branches[branches.len() - 1]["properties"][tag];
            assert_eq!(fallback["type"], "string", "{file}");
            assert_eq!(fallback["x-extensible-enum"], known, "{file}");
            assert!(!schema.to_string().contains("unsupported"), "{file}");
        }
    }
}

const ALLOWED_NAMES: [&str; 3] = ["credential_mode", "credentialmode", "token"];
const SUSPECT_PARTS: [&str; 5] = ["password", "secret", "token", "credential", "key"];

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
    let by_name = names.iter().any(|name| {
        let lower = name.to_lowercase();
        !ALLOWED_NAMES.contains(&lower.as_str())
            && SUSPECT_PARTS.iter().any(|part| lower.contains(part))
    });
    let text = schema.to_string();
    by_name || text.contains("#/$defs/Secret") || text.contains("\"format\":\"password\"")
}

#[test]
fn profile_and_discovery_have_no_secrets() {
    let profile = serde_json::to_value(schema_for!(Profile)).unwrap();
    let discovery = serde_json::to_value(schema_for!(DiscoveryDocument)).unwrap();
    assert!(!leaks_secret(&profile), "profile schema exposes a secret");
    assert!(
        !leaks_secret(&discovery),
        "discovery schema exposes a secret"
    );

    let parsed: Profile = serde_json::from_value(common::json("profile")).unwrap();
    let rendered = format!("{parsed:?}");
    assert!(!rendered.to_lowercase().contains("password"));
}

#[test]
fn the_secret_detector_sees_secrets_under_any_name() {
    for schema in [
        serde_json::to_value(schema_for!(CredentialsResponse)).unwrap(),
        serde_json::to_value(schema_for!(TokenResponse)).unwrap(),
        serde_json::to_value(schema_for!(ChallengeRequest)).unwrap(),
        json!({ "properties": { "innocent": { "$ref": "#/$defs/Secret" } } }),
        json!({ "properties": { "innocent": { "type": "string", "format": "password" } } }),
        json!({ "properties": { "api_key": { "type": "string" } } }),
    ] {
        assert!(leaks_secret(&schema), "{schema}");
    }
}

#[test]
fn the_crate_has_no_untagged_enums() {
    let marker = ["un", "tagged"].concat();
    let src = common::crate_dir().join("src");
    let mut stack = vec![src];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                let text = fs::read_to_string(&path).unwrap();
                assert!(
                    !text.contains(&marker),
                    "{} uses an {marker} enum",
                    path.display()
                );
            }
        }
    }
}

#[test]
fn admin_responses_carry_no_secret_and_requests_mark_the_password_write_only() {
    let components = generated(schema::OPENAPI_COMPONENTS_FILE);
    let schemas = &components["schemas"];
    for name in [
        "AdminSipServer",
        "SipServerFields",
        "SipServerSummary",
        "SipServerPage",
        "SipServerRef",
        "Assignment",
        "Assignee",
        "SipAccountPage",
        "PasswordState",
    ] {
        assert!(!leaks_secret(&schemas[name]), "{name}");
    }
    let mut account = schemas["AdminSipAccount"].clone();
    assert_eq!(
        account["properties"]["password"],
        json!({ "$ref": "#/components/schemas/PasswordState" })
    );
    let state: Vec<&String> = schemas["PasswordState"]["properties"]
        .as_object()
        .unwrap()
        .keys()
        .collect();
    assert_eq!(state, ["changed_at", "set"]);
    account["properties"]
        .as_object_mut()
        .unwrap()
        .remove("password");
    assert!(!leaks_secret(&account));
    for name in ["CreateSipAccountRequest", "UpdateSipAccountRequest"] {
        let password = &schemas[name]["properties"]["password"];
        assert_eq!(password["format"], "password", "{name}");
        assert_eq!(password["writeOnly"], true, "{name}");
    }
    let document = generated(schema::OPENAPI_FILE);
    let mut admin = 0;
    for (path, item) in document["paths"].as_object().unwrap() {
        if !path.starts_with("/api/v1/admin/") {
            continue;
        }
        for (method, operation) in item.as_object().unwrap() {
            admin += 1;
            assert_eq!(
                operation["security"],
                json!([{ "console": [] }]),
                "{method} {path}"
            );
        }
    }
    assert!(admin >= 13);
}
