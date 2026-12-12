use serde_json::{Value, json};

use crate::admin::{Console, etag};

pub const SIP_USER: &str = "1001";
pub const SIP_PASSWORD: &str = "test-1001";
pub const SIP_DOMAIN: &str = "asterisk.lab";
pub const SIP_PORT: u16 = 5061;
pub const USER_EMAIL: &str = "e2e.user@example.com";

fn text(value: &Value, field: &str) -> String {
    value[field]
        .as_str()
        .unwrap_or_else(|| panic!("the answer has no {field}"))
        .to_owned()
}

pub fn run(console: &Console, user_password: &str) -> String {
    let methods = console.get("/auth-methods");
    let local = methods.json()["items"]
        .as_array()
        .and_then(|items| items.iter().find(|item| item["id"] == "local"))
        .cloned()
        .expect("the password method is listed");
    console.call(
        "PATCH",
        "/auth-methods/local",
        Some(&text(&local, "etag")),
        Some(&json!({ "enabled": true })),
        200,
    );

    let org = console.get("/policies/org");
    console.call(
        "PUT",
        "/policies/org",
        Some(&etag(&org)),
        Some(&json!({
            "settings": {
                "manual_accounts": "deny",
                "srtp_required": false,
                "offline_grace_days": 7
            },
            "locked_keys": []
        })),
        200,
    );

    let server = console.call(
        "POST",
        "/sip-servers",
        None,
        Some(&json!({
            "label": "Lab Asterisk",
            "domain": SIP_DOMAIN,
            "port": SIP_PORT,
            "registrar": null,
            "outbound_proxy": null,
            "register": true,
            "register_expires": 300,
            "transport": "tls",
            "srtp": "off",
            "allow_self_signed": false,
            "ca_pins": [],
            "rport": true,
            "keepalive": null,
            "nat": { "mode": "none", "urls": [] },
            "dtmf": "rfc2833",
            "voicemail_number": null,
            "credential_mode": "static"
        })),
        201,
    );
    let server_id = text(&server.json(), "id");

    let created = console.call(
        "POST",
        "/users",
        None,
        Some(&json!({
            "email": USER_EMAIL,
            "display_name": "E2E User",
            "group_ids": [],
            "password": { "mode": "set", "value": user_password }
        })),
        201,
    );
    let user_id = text(&created.json()["user"], "id");
    let detail = console.get(&format!("/users/{user_id}"));
    console.call(
        "PATCH",
        &format!("/users/{user_id}"),
        Some(&etag(&detail)),
        Some(&json!({ "must_change_password": false })),
        200,
    );

    let account = console.call(
        "POST",
        "/sip-accounts",
        None,
        Some(&json!({
            "sip_server_id": server_id,
            "user": SIP_USER,
            "auth_user": SIP_USER,
            "display_name": "Lab 1001",
            "call_display": null,
            "credential_mode": "static",
            "password": SIP_PASSWORD
        })),
        201,
    );
    let account_id = text(&account.json(), "id");
    console.call(
        "POST",
        &format!("/sip-accounts/{account_id}/assignments"),
        Some(&etag(&account)),
        Some(&json!({ "assignee": { "type": "user", "id": user_id } })),
        201,
    );
    user_id
}
