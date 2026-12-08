mod support;

use serde_json::Value;
use support::discovery::{FakeDiscovery, refused_origin};
use support::{LOOPBACK_WARNING, once};

#[test]
fn discover_prints_the_server_and_its_methods() {
    let server = FakeDiscovery::serving();
    let outcome = once(&["discover", "--allow-loopback-http", &server.origin]);
    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
    let printed: Value = serde_json::from_str(outcome.stdout.trim()).unwrap();
    assert_eq!(printed["server"]["name"], "Fake Org");
    assert_eq!(printed["server"]["devMode"], true);
    assert_eq!(
        printed["methods"],
        serde_json::json!([{ "id": "local", "label": "Password", "kind": "challenge" }])
    );
}

#[test]
fn an_address_without_a_server_exits_3() {
    let server = FakeDiscovery::answering_not_found();
    let outcome = once(&["discover", "--allow-loopback-http", &server.origin]);
    assert_eq!(outcome.code, 3, "{}", outcome.stderr);
    assert!(outcome.stdout.is_empty());
}

#[test]
fn a_refused_connection_exits_4() {
    let outcome = once(&["discover", "--allow-loopback-http", &refused_origin()]);
    assert_eq!(outcome.code, 4, "{}", outcome.stderr);
}

#[test]
fn an_address_that_is_not_one_exits_2() {
    let outcome = once(&["discover", "not an address"]);
    assert_eq!(outcome.code, 2, "{}", outcome.stderr);
}

#[test]
fn loopback_http_needs_the_flag_and_the_flag_warns_once() {
    let server = FakeDiscovery::serving();
    let refused = once(&["discover", &server.origin]);
    assert_eq!(refused.code, 2, "{}", refused.stderr);
    assert!(refused.stdout.is_empty());
    assert!(!refused.stderr.contains(LOOPBACK_WARNING));
    let allowed = once(&["discover", "--allow-loopback-http", &server.origin]);
    assert_eq!(allowed.code, 0, "{}", allowed.stderr);
    assert_eq!(allowed.stderr.matches(LOOPBACK_WARNING).count(), 1);
}
