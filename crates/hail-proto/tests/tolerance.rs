mod common;

use hail_proto::Tolerant;
use hail_proto::auth::{ChallengeResponse, FieldKind, FormBody, TokenRequest};
use hail_proto::capabilities::Capability;
use hail_proto::device::DeviceStatus;
use hail_proto::discovery::DiscoveryDocument;
use hail_proto::events::{EventEnvelope, EventType};
use hail_proto::profile::{
    AccountState, AutoUpdate, Codec, CredentialMode, Dtmf, ManualAccounts, NatMode, Profile,
    Recording, Srtp, Transport,
};
use hail_proto::tolerant::UpdateReason;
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
fn a_sign_in_method_with_an_unknown_flow_or_type_needs_an_update() {
    let mut discovery = common::json("discovery-document");
    discovery["auth_methods"][0]["flow"] = json!("hologram");
    discovery["auth_methods"][1]["type"] = json!("webauthn");
    let parsed: DiscoveryDocument = serde_json::from_value(discovery.clone()).unwrap();
    let flow = parsed.auth_methods[0].needs_update().expect("unknown flow");
    assert_eq!(flow.id.as_deref(), Some("local"));
    assert_eq!(
        flow.reason,
        UpdateReason::UnknownEnumValue { field: "flow" }
    );
    let kind = parsed.auth_methods[1].needs_update().expect("unknown type");
    assert_eq!(
        kind.reason,
        UpdateReason::UnknownEnumValue { field: "type" }
    );
    let offered: Vec<&str> = parsed.methods().map(|method| method.id.as_str()).collect();
    assert_eq!(offered, ["ad"]);
    assert_eq!(serde_json::to_value(&parsed).unwrap(), discovery);
}

#[test]
fn unknown_event_type_and_device_status_are_kept() {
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
    assert_eq!(
        broken[0].reason,
        UpdateReason::UnknownEnumValue {
            field: "sip_server.transport"
        }
    );
    assert_eq!(
        broken[1].reason,
        UpdateReason::UnknownEnumValue {
            field: "credential_mode"
        }
    );
    assert_eq!(broken[2].reason, UpdateReason::InvalidField { path: "aor" });
    assert_eq!(broken[3].reason, UpdateReason::Malformed);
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
    assert_eq!(
        update.reason,
        UpdateReason::UnsupportedRequires {
            tokens: vec![Capability::Unknown("quantum".into())]
        }
    );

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
fn unknown_policy_values_fall_back_per_key_and_are_noted() {
    let clean: Profile = serde_json::from_value(common::json("profile")).unwrap();
    assert!(!clean.policy.needs_update());

    let mut profile = common::json("profile");
    profile["policy"]["manual_accounts"] = json!("allow_everything");
    profile["policy"]["recording"] = json!("sometimes");
    profile["policy"]["auto_update"] = json!("sometimes");
    profile["policy"]["codecs"]["desktop"]["audio"] = json!(["speex", "opus"]);
    let parsed: Profile = serde_json::from_value(profile).unwrap();
    let policy = &parsed.policy;
    assert_eq!(policy.manual_accounts, Some(ManualAccounts::Deny));
    assert_eq!(policy.recording, Some(Recording::Off));
    assert_eq!(policy.auto_update, Some(AutoUpdate::Ask));
    let desktop = policy.codecs.as_ref().unwrap().desktop.as_ref().unwrap();
    assert_eq!(desktop.audio, [Codec::Opus]);
    assert_eq!(policy.srtp_required, Some(true));
    assert!(policy.needs_update());
    assert_eq!(
        policy.notes.fell_back_keys,
        ["manual_accounts", "recording", "auto_update"]
    );
    assert_eq!(policy.notes.dropped_codecs, ["codecs.desktop.audio"]);
}

fn policy_with(changes: Value) -> Profile {
    let mut profile = common::json("profile");
    for (key, value) in changes.as_object().unwrap() {
        profile["policy"][key] = value.clone();
    }
    serde_json::from_value(profile).expect("the profile still applies")
}

#[test]
fn view_only_is_a_known_manual_accounts_value() {
    let parsed = policy_with(json!({"manual_accounts": "view_only"}));
    assert_eq!(
        parsed.policy.manual_accounts,
        Some(ManualAccounts::ViewOnly)
    );
    assert!(!parsed.policy.needs_update());
}

#[test]
fn a_policy_value_of_the_wrong_shape_falls_back_only_for_its_key() {
    let parsed = policy_with(json!({
        "session_lifetime_days": {},
        "codecs": { "desktop": { "audio": "opus", "video": ["h264"] }, "mobile_wifi": 3 },
        "max_devices": -1
    }));
    let policy = &parsed.policy;
    assert_eq!(policy.session_lifetime_days, None);
    let codecs = policy.codecs.as_ref().unwrap();
    let desktop = codecs.desktop.as_ref().unwrap();
    assert!(desktop.audio.is_empty());
    assert_eq!(desktop.video, [Codec::H264]);
    assert_eq!(codecs.mobile_wifi, None);
    assert_eq!(policy.max_devices, None);
    assert_eq!(policy.max_accounts, Some(5));
    assert_eq!(policy.recording, Some(Recording::OnDemand));
    assert_eq!(
        policy.notes.fell_back_keys,
        [
            "session_lifetime_days",
            "codecs.desktop.audio",
            "codecs.mobile_wifi",
            "max_devices"
        ]
    );
    assert!(policy.notes.dropped_codecs.is_empty());
    assert_eq!(parsed.accounts.len(), 2);

    let whole = policy_with(json!({ "codecs": "opus" }));
    assert_eq!(whole.policy.codecs, None);
    assert_eq!(whole.policy.notes.fell_back_keys, ["codecs"]);
}

#[test]
fn null_policy_values_are_absent_and_not_noted() {
    let parsed = policy_with(json!({
        "auto_update": null,
        "locked": null,
        "manual_account_domains": null,
        "recording": null,
        "codecs": { "desktop": { "audio": null } }
    }));
    let policy = &parsed.policy;
    assert!(policy.auto_update.is_none() && policy.locked.is_empty());
    assert!(policy.manual_account_domains.is_empty());
    assert_eq!(policy.recording, None);
    assert!(!policy.needs_update(), "{:?}", policy.notes);
}

#[test]
fn a_bad_entry_in_a_string_list_drops_only_that_entry() {
    let parsed = policy_with(json!({
        "locked": ["srtp_required", 5, "recording"],
        "manual_account_domains": [null, "partner.example.com"]
    }));
    let policy = &parsed.policy;
    assert_eq!(policy.locked, ["srtp_required", "recording"]);
    assert_eq!(policy.manual_account_domains, ["partner.example.com"]);
    assert_eq!(
        policy.notes.dropped_entries,
        ["manual_account_domains", "locked"]
    );
    assert!(policy.notes.fell_back_keys.is_empty());

    let not_a_list = policy_with(json!({ "locked": "srtp_required" }));
    assert!(not_a_list.policy.locked.is_empty());
    assert_eq!(not_a_list.policy.notes.fell_back_keys, ["locked"]);
}

#[test]
fn a_malformed_srtp_requirement_falls_back_to_required() {
    for bad in [json!("yes"), json!(0), json!({})] {
        let parsed = policy_with(json!({ "srtp_required": bad }));
        assert_eq!(parsed.policy.srtp_required, Some(true));
        assert_eq!(parsed.policy.notes.fell_back_keys, ["srtp_required"]);
    }
    let parsed = policy_with(json!({ "srtp_required": false }));
    assert_eq!(parsed.policy.srtp_required, Some(false));
    assert!(!parsed.policy.needs_update());
}

#[test]
fn needs_update_never_shows_the_offending_value() {
    let mut account = common::json("profile-minimal")["accounts"][0].clone();
    account["sip_server"]["register"] = json!("hunter2");
    let profile = profile_with_accounts(json!([account]));
    let update = profile.accounts[0].needs_update().expect("needs update");
    assert_eq!(update.reason, UpdateReason::Malformed);
    for rendered in [
        format!("{update:?}"),
        format!("{:?}", profile.accounts[0]),
        format!("{profile:?}"),
        update.reason.to_string(),
    ] {
        assert!(!rendered.contains("hunter2"), "{rendered}");
        assert!(!rendered.contains("sip:1001"), "{rendered}");
    }
    assert!(format!("{update:?}").contains("acc-1"));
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

#[test]
fn the_profile_user_is_optional_and_ignores_unknown_fields() {
    let mut profile = common::json("profile");
    let user = profile["user"].clone();
    profile["user"]["role"] = json!("admin");
    let parsed: Profile = serde_json::from_value(profile.clone()).unwrap();
    let user_part = parsed.user.expect("the user is read");
    assert_eq!(user_part.display_name, "Alice Example");
    assert_eq!(user_part.email, "alice@example.org");
    assert_eq!(
        serde_json::to_value(&user_part).unwrap(),
        user,
        "unknown user fields are dropped"
    );

    profile.as_object_mut().unwrap().remove("user");
    let without: Profile = serde_json::from_value(profile).unwrap();
    assert_eq!(without.user, None);
    assert!(
        serde_json::to_value(&without)
            .unwrap()
            .get("user")
            .is_none()
    );
}
