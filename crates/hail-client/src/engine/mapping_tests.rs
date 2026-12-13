use hail_core::provisioning::{Line, LinePolicy, SipCredentials};
use hail_proto::Secret as ProtoSecret;
use hail_proto::profile::{Account, CodecList, Edge};
use serde_json::{Value, json};

use super::*;

fn line(server: Value) -> Line {
    let mut sip_server = json!({ "id": "pbx", "domain": "pbx.example" });
    for (key, value) in server.as_object().unwrap() {
        sip_server[key] = value.clone();
    }
    let account: Account = serde_json::from_value(json!({
        "id": "line-1",
        "aor": "sip:alice@pbx.example",
        "credential_mode": "static",
        "sip_server": sip_server
    }))
    .unwrap();
    Line {
        account,
        policy: LinePolicy::default(),
    }
}

fn credentials() -> SipCredentials {
    SipCredentials {
        auth_user: "alice-auth".to_owned(),
        password: ProtoSecret::new("sip-pass-5531"),
        realm: Some("pbx.example".to_owned()),
    }
}

#[test]
fn modelled_values_reach_the_engine_and_the_password_stays_redacted() {
    let line = line(json!({
        "port": 5061, "transport": "auto", "srtp": "optional", "dtmf": "inband",
        "outbound_proxy": "sip:proxy.example", "register_expires": 900,
        "nat": { "mode": "stun", "urls": ["stun:stun.example"] }
    }));
    let config = account_config(&line, credentials()).unwrap();
    assert_eq!(config.aor, "sip:alice@pbx.example");
    assert_eq!(config.auth_user.as_deref(), Some("alice-auth"));
    assert_eq!(config.port, Some(5061));
    assert_eq!(config.transport, SipTransport::Tls);
    assert_eq!(config.srtp, SrtpMode::Optional);
    assert_eq!(config.dtmf_mode, DtmfMode::Auto);
    assert_eq!(config.outbound_proxy.as_deref(), Some("sip:proxy.example"));
    assert_eq!(config.register_expires, 900);
    assert_eq!(config.stun_server.as_deref(), Some("stun:stun.example"));
    assert_eq!(config.codecs, Codec::DEFAULT_ORDER.to_vec());
    assert!(!config.password.is_empty());
    assert!(!format!("{config:?}").contains("sip-pass-5531"));
}

#[test]
fn policy_can_only_raise_srtp_and_narrow_codecs() {
    let mut line = line(json!({ "srtp": "off", "transport": "udp", "dtmf": "info" }));
    line.policy.srtp_required = Some(true);
    line.policy.codecs = Some(CodecList {
        audio: vec![ProfileCodec::Pcma, ProfileCodec::Vp8, ProfileCodec::Pcma],
        video: Vec::new(),
    });
    let config = account_config(&line, credentials()).unwrap();
    assert_eq!(config.srtp, SrtpMode::Required);
    assert_eq!(config.transport, SipTransport::Udp);
    assert_eq!(config.dtmf_mode, DtmfMode::SipInfo);
    assert_eq!(config.codecs, vec![Codec::Pcma]);
    line.policy.srtp_required = Some(false);
    assert_eq!(
        account_config(&line, credentials()).unwrap().srtp,
        SrtpMode::Off
    );
}

#[test]
fn values_the_engine_cannot_honour_refuse_the_line() {
    let pin = format!("sha256:{}", "A".repeat(43) + "=");
    let cases = [
        (json!({ "ca_pins": [pin] }), Refusal::CaPins),
        (
            json!({ "registrar": "sip:reg.example" }),
            Refusal::Registrar,
        ),
        (json!({ "register": false }), Refusal::NoRegister),
    ];
    for (server, refusal) in cases {
        assert_eq!(
            account_config(&line(server), credentials()).unwrap_err(),
            refusal
        );
    }
    let mut video_only = line(json!({}));
    video_only.policy.codecs = Some(CodecList {
        audio: vec![ProfileCodec::H264],
        video: Vec::new(),
    });
    assert_eq!(
        account_config(&video_only, credentials()).unwrap_err(),
        Refusal::Codecs
    );
}

fn edge_line(uri: &str, server: Value) -> Line {
    let mut edge = line(server);
    edge.account.credential_mode = CredentialMode::Edge;
    edge.account.edge = Some(Edge {
        uri: uri.to_owned(),
    });
    edge
}

fn edge_credentials() -> SipCredentials {
    SipCredentials {
        auth_user: "line-7f3a".to_owned(),
        password: ProtoSecret::new("edge-pass-8812"),
        realm: Some("edge.example".to_owned()),
    }
}

#[test]
fn an_edge_line_registers_at_the_edge_with_the_media_settings_of_its_server() {
    let server = json!({
        "port": 5070, "transport": "udp", "srtp": "optional", "dtmf": "info",
        "outbound_proxy": "sip:proxy.example", "register_expires": 900,
        "nat": { "mode": "stun", "urls": ["stun:stun.example"] }
    });
    let config = account_config(
        &edge_line("sips:edge.example:5061", server),
        edge_credentials(),
    )
    .unwrap();
    assert_eq!(config.aor, "sip:line-7f3a@edge.example");
    assert_eq!(config.auth_user.as_deref(), Some("line-7f3a"));
    assert_eq!(config.port, Some(5061));
    assert_eq!(config.transport, SipTransport::Tls);
    assert_eq!(config.outbound_proxy.as_deref(), Some("edge.example:5061"));
    assert_eq!(config.register_expires, 600);
    assert_eq!(config.srtp, SrtpMode::Optional);
    assert_eq!(config.dtmf_mode, DtmfMode::SipInfo);
    assert_eq!(config.stun_server.as_deref(), Some("stun:stun.example"));
    assert_eq!(config.codecs, Codec::DEFAULT_ORDER.to_vec());
    assert!(!format!("{config:?}").contains("edge-pass-8812"));
    for (uri, route) in [
        ("SIPS:Edge.Example", "edge.example"),
        ("sip:edge.example;transport=TLS", "edge.example"),
        ("sips:[2001:db8::7]:5061", "[2001:db8::7]:5061"),
    ] {
        let config = account_config(&edge_line(uri, json!({})), edge_credentials()).unwrap();
        assert_eq!(config.outbound_proxy.as_deref(), Some(route), "{uri}");
        assert_eq!(config.transport, SipTransport::Tls, "{uri}");
    }
}

#[test]
fn an_edge_line_takes_its_port_and_route_from_the_edge_only() {
    let server = json!({ "port": 5070, "outbound_proxy": "sip:proxy.example:5080" });
    for (uri, port, route) in [
        ("sips:edge.example:5061", Some(5061), "edge.example:5061"),
        ("sips:edge.example", None, "edge.example"),
    ] {
        let config = account_config(&edge_line(uri, server.clone()), edge_credentials()).unwrap();
        assert_eq!(config.aor, "sip:line-7f3a@edge.example", "{uri}");
        assert_eq!(config.port, port, "{uri}");
        assert_eq!(config.outbound_proxy.as_deref(), Some(route), "{uri}");
        let shown = format!("{config:?}");
        assert!(!shown.contains("5070"), "{uri}: {shown}");
        assert!(!shown.contains("proxy.example"), "{uri}: {shown}");
    }
}

#[test]
fn an_edge_line_needs_the_edge_mode_and_a_tls_address_with_a_host() {
    let mut mode_only = line(json!({}));
    mode_only.account.credential_mode = CredentialMode::Edge;
    let mut edge_only = edge_line("sips:edge.example", json!({}));
    edge_only.account.credential_mode = CredentialMode::Static;
    for mismatched in [mode_only, edge_only] {
        assert_eq!(
            account_config(&mismatched, edge_credentials()).unwrap_err(),
            Refusal::EdgeMode
        );
    }
    for uri in [
        "sip:edge.example",
        "sip:edge.example;transport=udp",
        "sips:edge.example;lr",
        "https://edge.example",
        "sips:",
        "sips::5061",
        "sips:line@edge.example",
        "sips:edge.example:0",
        "sips:edge.example:5o61",
    ] {
        assert_eq!(
            account_config(&edge_line(uri, json!({})), edge_credentials()).unwrap_err(),
            Refusal::EdgeUri,
            "{uri}"
        );
    }
    for (server, refusal) in [
        (
            json!({ "registrar": "sip:reg.example" }),
            Refusal::Registrar,
        ),
        (json!({ "register": false }), Refusal::NoRegister),
    ] {
        assert_eq!(
            account_config(&edge_line("sips:edge.example", server), edge_credentials())
                .unwrap_err(),
            refusal
        );
    }
}
