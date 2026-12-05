use hail_proto::schema::openapi_document;
use hail_server::admin::{SESSION_PATH, SIGN_OUT_PATH, USERS_PATH, permissions};

const DOCUMENTED_ELSEWHERE: [&str; 3] = [SESSION_PATH, SIGN_OUT_PATH, USERS_PATH];

#[test]
fn every_admin_route_is_in_the_openapi_document_with_the_console_scheme() {
    let document = serde_json::to_value(openapi_document()).unwrap();
    let mut missing = Vec::new();
    let mut checked = 0;
    for permission in permissions() {
        if DOCUMENTED_ELSEWHERE.contains(&permission.path) {
            continue;
        }
        checked += 1;
        let method = permission.method.as_str().to_lowercase();
        let operation = &document["paths"][permission.path][&method];
        if operation.is_null() || operation["security"] != serde_json::json!([{"console": []}]) {
            missing.push(format!("{} {}", permission.method, permission.path));
        }
    }
    assert!(checked >= 13, "only {checked} routes checked");
    assert!(
        missing.is_empty(),
        "admin routes missing from OpenAPI: {missing:?}"
    );
}
