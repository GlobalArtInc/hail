mod common;

use std::collections::{BTreeMap, BTreeSet};

use common::config;

const DEV_SERVER: &str = "ws://localhost:1420";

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
    exact(
        "img-src",
        &["'self'", "data:", "avatar:", "http://avatar.localhost"],
    );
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
