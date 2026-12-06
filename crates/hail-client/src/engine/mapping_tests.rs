use hail_core::provisioning::{Line, LinePolicy, SipCredentials};
use hail_proto::Secret as ProtoSecret;
use hail_proto::profile::{Account, CodecList};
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
    let mut edge = line(json!({}));
    edge.account.credential_mode = CredentialMode::Edge;
    assert_eq!(
        account_config(&edge, credentials()).unwrap_err(),
        Refusal::Edge
    );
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
