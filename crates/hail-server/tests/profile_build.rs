use hail_proto::capabilities::Capability;
use hail_proto::discovery::Branding;
use hail_proto::profile::{
    AccountState, CredentialMode, ManualAccounts, Profile, ProfileUser, PushSettings,
};
use hail_proto::tolerant::UpdateReason;
use hail_server::config::DiscoveryConfig;
use hail_server::profile::{
    GroupLayer, PolicyLayer, PolicyLayers, ProfileInputs, ProfileSettings, account_usable, assemble,
};
use hail_server::store::assignments::{ProfileAccountRow, ProfileServerRow};
use serde_json::{Value, json};
use uuid::Uuid;

fn settings() -> ProfileSettings {
    let mut config = DiscoveryConfig::new("https://hail.example.com".parse().unwrap());
    config.logo = Some("/branding/logo.svg".to_owned());
    config.min_client_version = "1.2.0".to_owned();
    ProfileSettings::from_discovery(&config)
}

fn row(id: u128, mode: CredentialMode, server_settings: Value) -> ProfileAccountRow {
    ProfileAccountRow {
        id: Uuid::from_u128(id),
        aor: format!("sip:{id}@pbx.example"),
        auth_user: None,
        display_name: Some("Ada".to_owned()),
        call_display: None,
        credential_mode: mode,
        unique_user_per_registration: false,
        server: ProfileServerRow {
            id: Uuid::from_u128(1000),
            domain: "pbx.example".to_owned(),
            label: Some("Main".to_owned()),
            port: Some(5061),
            settings: server_settings,
        },
    }
}

fn user() -> ProfileUser {
    ProfileUser {
        display_name: "Ada Lovelace".to_owned(),
        email: "ada@own.test".to_owned(),
        id: None,
        avatar: None,
    }
}

fn inputs(accounts: Vec<ProfileAccountRow>, layers: PolicyLayers) -> ProfileInputs {
    ProfileInputs {
        organisation_name: "Own".to_owned(),
        user: user(),
        layers,
        accounts,
    }
}

fn org_policy(settings: Value) -> PolicyLayers {
    PolicyLayers {
        org: Some(PolicyLayer {
            settings,
            locked_keys: vec![],
        }),
        ..PolicyLayers::default()
    }
}

#[test]
fn defaults_branding_and_discovery_settings() {
    let built = assemble(&settings(), &inputs(vec![], PolicyLayers::default()));
    let profile = &built.profile;
    assert_eq!(profile.schema_version, 1);
    assert_eq!(profile.organisation.name, "Own");
    assert_eq!(
        profile.organisation.branding,
        Some(Branding {
            logo: Some("/branding/logo.svg".to_owned()),
            accent: None
        })
    );
    assert_eq!(profile.policy.manual_accounts, Some(ManualAccounts::Allow));
    assert!(profile.accounts.is_empty());
    let update = profile.update.as_ref().unwrap();
    assert_eq!(update.channel, "stable");
    assert_eq!(update.min_version.as_deref(), Some("1.2.0"));
    assert!(!profile.directory.as_ref().unwrap().enabled);
    assert!(profile.voicemail.as_ref().unwrap().enabled);
    assert!(profile.push.is_none());
}

#[test]
fn manual_accounts_is_data_and_defaults_to_allow() {
    for (value, expected) in [
        (json!("deny"), ManualAccounts::Deny),
        (json!("allow"), ManualAccounts::Allow),
        (json!("allow_domains"), ManualAccounts::AllowDomains),
        (json!("view_only"), ManualAccounts::ViewOnly),
        (json!("bogus"), ManualAccounts::Deny),
    ] {
        let built = assemble(
            &settings(),
            &inputs(vec![], org_policy(json!({"manual_accounts": value}))),
        );
        assert_eq!(built.profile.policy.manual_accounts, Some(expected));
    }
    let unset = assemble(&settings(), &inputs(vec![], org_policy(json!({}))));
    assert_eq!(
        unset.profile.policy.manual_accounts,
        Some(ManualAccounts::Allow)
    );
}

#[test]
fn requires_follow_the_credential_mode_and_new_fields() {
    let mut with_edge = settings();
    with_edge.edge_uri = Some("sips:edge.example:5061".to_owned());
    let accounts = vec![
        row(1, CredentialMode::Static, json!({})),
        row(2, CredentialMode::Edge, json!({})),
        row(3, CredentialMode::Static, json!({"nat": {"mode": "ice"}})),
        row(4, CredentialMode::Edge, json!({"nat": {"mode": "ice"}})),
        row(
            5,
            CredentialMode::Static,
            json!({"nat": {"mode": "stun", "urls": ["stun:s.example"]}}),
        ),
    ];
    let built = assemble(&with_edge, &inputs(accounts, PolicyLayers::default()));
    let parsed: Vec<_> = built
        .profile
        .accounts
        .iter()
        .map(|entry| entry.parsed().unwrap())
        .collect();
    assert!(parsed[0].requires.is_empty() && parsed[0].edge.is_none());
    assert_eq!(parsed[1].requires, vec![Capability::Edge]);
    assert_eq!(
        parsed[1].edge.as_ref().unwrap().uri,
        "sips:edge.example:5061"
    );
    assert_eq!(parsed[2].requires, vec![Capability::Ice]);
    assert_eq!(parsed[3].requires, vec![Capability::Edge, Capability::Ice]);
    assert!(parsed[4].requires.is_empty());
    assert!(built.unusable_accounts.is_empty());

    let body = serde_json::to_string(&built.profile).unwrap();
    let again: Profile = serde_json::from_str(&body).unwrap();
    assert_eq!(again, built.profile);
}

#[test]
fn accounts_that_cannot_be_applied_stay_in_the_profile_as_needing_an_update() {
    let accounts = vec![
        row(1, CredentialMode::Static, json!({})),
        row(2, CredentialMode::Edge, json!({})),
        row(3, CredentialMode::Static, json!({"transport": "quic"})),
        row(4, CredentialMode::Static, json!([1])),
        row(
            5,
            CredentialMode::Static,
            json!({"srtp": 3, "password": "hunter2"}),
        ),
        row(6, CredentialMode::Static, json!({})),
    ];
    let built = assemble(&settings(), &inputs(accounts, PolicyLayers::default()));
    assert_eq!(built.profile.accounts.len(), 6);
    assert_eq!(
        built.unusable_accounts,
        (2..=5).map(Uuid::from_u128).collect::<Vec<_>>()
    );

    let body = serde_json::to_string(&built.profile).unwrap();
    for leaked in ["quic", "hunter2"] {
        assert!(!body.contains(leaked), "{leaked}");
    }
    let raw: Value = serde_json::from_str(&body).unwrap();
    let entries = raw["accounts"].as_array().unwrap();
    assert_eq!(entries[1]["credential_mode"], "edge");
    assert_eq!(entries[1]["requires"], json!(["edge"]));
    assert!(entries[1].get("edge").is_none());
    for index in [2, 3, 4] {
        let id = Uuid::from_u128(index as u128 + 1).to_string();
        assert_eq!(entries[index], json!({"id": id, "label": "Main"}));
    }

    let profile: Profile = serde_json::from_str(&body).unwrap();
    let states = profile.account_states(&[Capability::Edge, Capability::Ice]);
    assert_eq!(states.len(), 6);
    assert!(matches!(states[0], AccountState::Ready(_)));
    assert!(matches!(states[5], AccountState::Ready(_)));
    let reasons: Vec<(Option<String>, UpdateReason)> = [1, 2, 3, 4]
        .iter()
        .map(|index| match &states[*index] {
            AccountState::NeedsUpdate(update) => (update.id.clone(), update.reason.clone()),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        reasons[0],
        (
            Some(Uuid::from_u128(2).to_string()),
            UpdateReason::EdgeMismatch
        )
    );
    for (offset, (id, reason)) in reasons[1..].iter().enumerate() {
        assert_eq!(
            id.as_deref(),
            Some(Uuid::from_u128(offset as u128 + 3).to_string().as_str())
        );
        assert_eq!(*reason, UpdateReason::InvalidField { path: "aor" });
    }
    match &states[1] {
        AccountState::NeedsUpdate(update) => assert_eq!(update.label.as_deref(), Some("Main")),
        other => panic!("{other:?}"),
    }
    let again = assemble(&settings(), &inputs(vec![], PolicyLayers::default()));
    assert!(again.unusable_accounts.is_empty());
}

#[test]
fn one_account_is_usable_exactly_when_the_profile_delivers_it_parsed() {
    let mut with_edge = settings();
    with_edge.edge_uri = Some("sips:edge.example:5061".to_owned());
    let mut huge = row(9, CredentialMode::Static, json!({}));
    huge.server.port = Some(70_000);
    let cases = [
        (row(1, CredentialMode::Static, json!({})), true),
        (row(2, CredentialMode::Edge, json!({})), false),
        (
            row(3, CredentialMode::Static, json!({"transport": "quic"})),
            false,
        ),
        (row(4, CredentialMode::Static, json!([1])), false),
        (row(5, CredentialMode::Static, json!({"srtp": 3})), false),
        (row(6, CredentialMode::Ephemeral, json!({})), true),
        (
            row(7, CredentialMode::Static, json!({"nat": {"mode": "ice"}})),
            true,
        ),
        (huge, false),
    ];
    for profile_settings in [settings(), with_edge] {
        for (line, _) in &cases {
            let built = assemble(
                &profile_settings,
                &inputs(vec![line.clone()], PolicyLayers::default()),
            );
            assert_eq!(
                account_usable(&profile_settings, line),
                built.unusable_accounts.is_empty(),
                "{}",
                line.id
            );
        }
    }
    for (line, usable) in &cases {
        assert_eq!(account_usable(&settings(), line), *usable, "{}", line.id);
    }
}

#[test]
fn server_columns_win_over_settings_and_ports_are_checked() {
    let mut line = row(
        1,
        CredentialMode::Static,
        json!({"domain": "evil.example", "port": 1, "label": "x"}),
    );
    line.server.port = None;
    line.server.label = None;
    let built = assemble(&settings(), &inputs(vec![line], PolicyLayers::default()));
    let account = built.profile.accounts[0].parsed().unwrap();
    assert_eq!(account.sip_server.domain, "pbx.example");
    assert_eq!(account.sip_server.port, None);
    assert_eq!(account.sip_server.label, None);

    let mut huge = row(2, CredentialMode::Static, json!({}));
    huge.server.port = Some(70_000);
    let built = assemble(&settings(), &inputs(vec![huge], PolicyLayers::default()));
    assert_eq!(built.profile.accounts.len(), 1);
    assert!(built.profile.accounts[0].parsed().is_none());
}

#[test]
fn attempts_to_override_locks_are_reported_for_the_console() {
    let layers = PolicyLayers {
        org: Some(PolicyLayer {
            settings: json!({"srtp_required": true}),
            locked_keys: vec!["srtp_required".to_owned()],
        }),
        groups: vec![GroupLayer {
            id: Uuid::from_u128(7),
            name: "team".to_owned(),
            layer: PolicyLayer {
                settings: json!({"srtp_required": false}),
                locked_keys: vec![],
            },
        }],
        user: None,
    };
    let built = assemble(&settings(), &inputs(vec![], layers));
    assert_eq!(built.profile.policy.srtp_required, Some(true));
    assert_eq!(built.overridden_attempts.len(), 1);
    assert_eq!(built.overridden_attempts[0].key, "srtp_required");
}

#[test]
fn the_body_is_deterministic() {
    let accounts = || vec![row(1, CredentialMode::Static, json!({"transport": "tls"}))];
    let one = assemble(&settings(), &inputs(accounts(), PolicyLayers::default()));
    let two = assemble(&settings(), &inputs(accounts(), PolicyLayers::default()));
    assert_eq!(
        serde_json::to_vec(&one.profile).unwrap(),
        serde_json::to_vec(&two.profile).unwrap()
    );
}

#[test]
fn the_profile_user_comes_from_the_inputs_and_not_from_policy() {
    let layers = org_policy(json!({"user": {"display_name": "Mallory", "email": "m@evil.test"}}));
    let built = assemble(&settings(), &inputs(vec![], layers));
    assert_eq!(built.profile.user, Some(user()));
}

#[test]
fn direct_push_turns_push_on_in_the_profile() {
    let mut config = DiscoveryConfig::new("https://hail.example.com".parse().unwrap());
    config.direct_push = true;
    let built = assemble(
        &ProfileSettings::from_discovery(&config),
        &inputs(vec![], PolicyLayers::default()),
    );
    assert_eq!(
        built.profile.push,
        Some(PushSettings {
            enabled: true,
            server_id: None
        })
    );
    let encoded = serde_json::to_value(&built.profile).unwrap();
    assert_eq!(encoded["push"], json!({"enabled": true}));
}
