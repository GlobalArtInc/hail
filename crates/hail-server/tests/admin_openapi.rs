use std::collections::BTreeSet;

use hail_proto::schema::openapi_document;
use hail_server::admin::{ADMIN_PREFIX, permissions};
use serde_json::json;

#[test]
fn the_route_table_and_the_openapi_document_name_the_same_admin_routes() {
    let document = serde_json::to_value(openapi_document()).unwrap();
    let mut routed = BTreeSet::new();
    for permission in permissions() {
        let method = permission.method.as_str().to_lowercase();
        assert!(
            routed.insert((method.clone(), permission.path.to_owned())),
            "{method} {} is in the route table twice",
            permission.path
        );
        let operation = &document["paths"][permission.path][&method];
        assert!(operation.is_object(), "{method} {}", permission.path);
        assert_eq!(
            operation["security"],
            json!([{ "console": [] }]),
            "{method} {}",
            permission.path
        );
    }
    let mut documented = BTreeSet::new();
    for (path, operations) in document["paths"].as_object().unwrap() {
        if !path.starts_with(ADMIN_PREFIX) {
            continue;
        }
        for method in operations.as_object().unwrap().keys() {
            if ["get", "put", "post", "delete", "patch"].contains(&method.as_str()) {
                documented.insert((method.clone(), path.clone()));
            }
        }
    }
    let unrouted: Vec<_> = documented.difference(&routed).collect();
    assert!(
        unrouted.is_empty(),
        "documented admin routes missing from the route table: {unrouted:?}"
    );
    assert!(routed.len() >= 46, "only {} admin routes", routed.len());
}
