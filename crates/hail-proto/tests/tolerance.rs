mod common;

use hail_proto::Tolerant;
use hail_proto::auth::{ChallengeResponse, FieldKind, FormBody, TokenRequest};
use hail_proto::capabilities::Capability;
use hail_proto::device::DeviceStatus;
use hail_proto::discovery::{DiscoveryDocument, Flow};
use hail_proto::events::{EventEnvelope, EventType};
use hail_proto::profile::{
    AccountState, CredentialMode, Dtmf, ManualAccounts, NatMode, Profile, Recording, Srtp,
    Transport,
};
use serde_json::{Value, json};

fn profile_with_accounts(accounts: Value) -> Profile {
    let mut profile = common::json("profile");
    profile["accounts"] = accounts;
    serde_json::from_value(profile).expect("profile parses")
}

#[test]
fn unknown_status_does_not_break_a_challenge_response() {
    let response: ChallengeResponse =
        serde_json::from_value(json!({ "status": "wait", "retry_after": 3 })).unwrap();
    assert_eq!(response, ChallengeResponse::Unsupported);
}

#[test]
fn unknown_field_kind_is_kept_in_a_step() {
    let mut step = common::json("challenge-response-step");
    step["fields"][0]["kind"] = json!("fingerprint");
    let response: ChallengeResponse = serde_json::from_value(step.clone()).unwrap();
    let ChallengeResponse::Step(parsed) = &response else {
        panic!("expected a step");
    };
    assert_eq!(
        parsed.fields[0].kind,
        FieldKind::Unknown("fingerprint".into())
    );
    assert!(parsed.needs_newer_client());
    assert_eq!(serde_json::to_value(&response).unwrap(), step);
}

#[test]
fn unknown_grant_type_is_a_unit_variant() {
    let request = TokenRequest::from_form("grant_type=password&username=a&password=b").unwrap();
    assert_eq!(request, TokenRequest::Unsupported);
}

#[test]
fn unknown_flow_event_type_and_device_status_are_kept() {
    let mut discovery = common::json("discovery-document");
    discovery["auth_methods"][0]["flow"] = json!("hologram");
    let parsed: DiscoveryDocument = serde_json::from_value(discovery.clone()).unwrap();
    assert_eq!(
        parsed.methods().next().unwrap().flow,
        Flow::Unknown("hologram".into())
    );
    assert_eq!(serde_json::to_value(&parsed).unwrap(), discovery);

    let mut event = common::json("event-envelope");
    event["type"] = json!("presence_changed");
    let parsed: EventEnvelope = serde_json::from_value(event.clone()).unwrap();
    assert_eq!(parsed.r#type, EventType::Unknown("presence_changed".into()));
    assert_eq!(serde_json::to_value(&parsed).unwrap(), event);

    let status: DeviceStatus = serde_json::from_value(json!("quarantined")).unwrap();
    assert!(!status.is_active());
}

#[test]
fn minimal_profile_gets_the_documented_defaults() {
    let profile: Profile = serde_json::from_value(common::json("profile-minimal")).unwrap();
    let account = profile.accounts[0].parsed().expect("account parses");
    let server = &account.sip_server;
    assert_eq!(server.label(), "pbx.example.com");
    assert!(server.register);
    assert_eq!(server.transport, Transport::Auto);
    assert_eq!(server.srtp, Srtp::Optional);
    assert!(server.rport);
    assert_eq!(server.register_expires, 3600);
    assert_eq!(server.keepalive_seconds(), 30);
    assert_eq!(server.dtmf, Dtmf::Rfc2833);
    assert_eq!(server.nat.mode, NatMode::None);
    assert!(!server.force_outbound_proxy && !server.allow_self_signed && !server.pai);
    assert!(
        server.ca_pins.is_empty() && server.custom_dns.is_empty() && server.dial_plan.is_empty()
    );
    assert!(account.requires.is_empty() && account.edge.is_none());
}

#[test]
fn keepalive_default_depends_on_transport() {
    let mut udp = common::json("profile-minimal");
    udp["accounts"][0]["sip_server"]["transport"] = json!("udp");
    let profile: Profile = serde_json::from_value(udp).unwrap();
    assert_eq!(
        profile.accounts[0]
            .parsed()
            .unwrap()
            .sip_server
            .keepalive_seconds(),
        25
    );

    let mut explicit = common::json("profile-minimal");
    explicit["accounts"][0]["sip_server"]["transport"] = json!("udp");
    explicit["accounts"][0]["sip_server"]["keepalive"] = json!(40);
    let profile: Profile = serde_json::from_value(explicit).unwrap();
    assert_eq!(
        profile.accounts[0]
            .parsed()
            .unwrap()
            .sip_server
            .keepalive_seconds(),
        40
    );
}

#[test]
fn a_bad_account_does_not_poison_the_rest_of_the_profile() {
    let good = common::json("profile-minimal")["accounts"][0].clone();
    let mut unknown_transport = good.clone();
    unknown_transport["id"] = json!("acc-t");
    unknown_transport["sip_server"]["label"] = json!("Quic PBX");
    unknown_transport["sip_server"]["transport"] = json!("quic");
    let mut unknown_mode = good.clone();
    unknown_mode["id"] = json!("acc-m");
    unknown_mode["credential_mode"] = json!("hsm");
    let mut missing_aor = good.clone();
    missing_aor["id"] = json!("acc-a");
    missing_aor.as_object_mut().unwrap().remove("aor");
    let not_an_object = json!(42);

    let profile = profile_with_accounts(json!([
        unknown_transport,
        good,
        unknown_mode,
        missing_aor,
        not_an_object
    ]));
    assert_eq!(profile.accounts.len(), 5);

    let broken: Vec<_> = profile
        .accounts
        .iter()
        .filter_map(Tolerant::needs_update)
        .collect();
    assert_eq!(broken.len(), 4);
    assert_eq!(broken[0].id.as_deref(), Some("acc-t"));
    assert_eq!(broken[0].label.as_deref(), Some("Quic PBX"));
    assert_eq!(broken[1].id.as_deref(), Some("acc-m"));
    assert_eq!(broken[2].id.as_deref(), Some("acc-a"));
    assert_eq!(broken[3].id, None);
    assert!(!broken[0].reason.is_empty());
    assert_eq!(
        profile.accounts[1].parsed().map(|a| a.id.as_str()),
        Some("acc-1")
    );
}

#[test]
fn an_account_requiring_an_unsupported_token_needs_an_update() {
    let mut account = common::json("profile-minimal")["accounts"][0].clone();
    account["requires"] = json!(["ice", "quantum"]);
    let profile = profile_with_accounts(json!([account]));
    let parsed = profile.accounts[0].parsed().unwrap();
    assert_eq!(
        parsed.requires,
        vec![Capability::Ice, Capability::Unknown("quantum".into())]
    );

    assert!(!parsed.supported_by(&[Capability::Ice, Capability::Video]));
    let states = profile.account_states(&[Capability::Ice]);
    let AccountState::NeedsUpdate(update) = &states[0] else {
        panic!("expected needs-update");
    };
    assert_eq!(update.id.as_deref(), Some("acc-1"));
    assert!(update.reason.contains("quantum"));

    let mut supported = common::json("profile-minimal")["accounts"][0].clone();
    supported["requires"] = json!(["ice"]);
    let profile = profile_with_accounts(json!([supported]));
    assert!(matches!(
        profile.account_states(&[Capability::Ice])[0],
        AccountState::Ready(_)
    ));
}

#[test]
fn edge_accounts_are_ready_only_for_clients_that_know_edge() {
    let profile: Profile = serde_json::from_value(common::json("profile")).unwrap();
    let edge = profile.accounts[1].parsed().unwrap();
    assert_eq!(edge.credential_mode, CredentialMode::Edge);
    assert!(!edge.supported_by(&[Capability::Ice]));
    assert!(edge.supported_by(&[Capability::Edge]));
}

#[test]
fn policy_values_fall_back_per_key() {
    let mut profile = common::json("profile");
    profile["policy"]["manual_accounts"] = json!("allow_everything");
    profile["policy"]["recording"] = json!("sometimes");
    profile["policy"]["allowed_codecs"] = json!(["opus", "g729", "pcma"]);
    profile["policy"]["codecs"]["desktop"]["audio"] = json!(["speex", "opus"]);
    let parsed: Profile = serde_json::from_value(profile).unwrap();
    assert_eq!(parsed.policy.manual_accounts, Some(ManualAccounts::Deny));
    assert_eq!(parsed.policy.recording, Some(Recording::Off));
    assert_eq!(parsed.policy.allowed_codecs.len(), 2);
    let desktop = parsed.policy.codecs.unwrap().desktop.unwrap();
    assert_eq!(desktop.audio.len(), 1);
    assert_eq!(parsed.policy.srtp_required, Some(true));
}

#[test]
fn a_bad_discovery_method_is_kept_aside() {
    let mut discovery = common::json("discovery-document");
    discovery["auth_methods"]
        .as_array_mut()
        .unwrap()
        .insert(1, json!({ "id": "broken", "label": "Broken" }));
    let parsed = DiscoveryDocument::parse(&discovery.to_string()).unwrap();
    assert_eq!(parsed.auth_methods.len(), 4);
    assert_eq!(parsed.methods().count(), 3);
    let broken = parsed.auth_methods[1].needs_update().unwrap();
    assert_eq!(broken.id.as_deref(), Some("broken"));
    assert_eq!(broken.label.as_deref(), Some("Broken"));
}

#[test]
fn missing_dev_mode_means_false() {
    let mut discovery = common::json("discovery-document");
    discovery.as_object_mut().unwrap().remove("dev_mode");
    let parsed = DiscoveryDocument::parse(&discovery.to_string()).unwrap();
    assert!(!parsed.dev_mode);
}
