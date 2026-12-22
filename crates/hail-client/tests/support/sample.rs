use hail_client::wire::{
    AccountKind, AccountStatusWire, AccountWire, AudioWire, CallDirectionWire,
    CallFailureReasonWire, CallFailureWire, CallMediaWire, CallPhaseWire, CallWire, ChallengeWire,
    ChoiceOptionWire, CoreStatus, CoreWire, DeviceWire, DiagnosticsWire, FieldKind, FieldWire,
    HistoryWire, ManualDetailsWire, ManualPolicyWire, MethodKind, MethodWire,
    RegistrationFailureWire, RegistrationReasonWire, RoleWire, SecretBackendWire, SecretStoreWire,
    ServerWire, SessionKind, SessionWire, SignInFailure, SignInStep, SignInWire, StepErrorWire,
    TransferKindWire, TransferRequestWire, TransferWire, UserWire, WireState,
};
use hail_proto::profile::{Srtp, Transport};

fn text(value: &str) -> String {
    value.to_owned()
}

pub fn first_run_state() -> WireState {
    WireState {
        core: CoreWire {
            status: CoreStatus::Running,
            data_dir_ready: true,
        },
        secret_store: SecretStoreWire {
            backend: SecretBackendWire::Ephemeral,
            reason: Some(text("missing_entitlement")),
        },
        session: SessionWire::none(),
        user: None,
        sign_in: SignInWire::default(),
        accounts: Vec::new(),
        manual_policy: ManualPolicyWire::Allow,
        calls: Vec::new(),
        last_call_failure: None,
        do_not_disturb: false,
        audio: AudioWire::unavailable(),
        diagnostics: DiagnosticsWire::default(),
        history: HistoryWire {
            rev: 0,
            seen_until_ms: 0,
        },
    }
}

pub fn call_failure() -> CallFailureWire {
    CallFailureWire {
        seq: 3,
        peer: text("sip:404@pbx.example.org"),
        account_id: text("line-1"),
        reason: CallFailureReasonWire::Rejected,
        status: Some(404),
    }
}

pub fn unanswered_call_failure() -> CallFailureWire {
    CallFailureWire {
        seq: 4,
        peer: text("sip:201@pbx.example.org"),
        account_id: text("line-1"),
        reason: CallFailureReasonWire::NoAnswer,
        status: None,
    }
}

pub fn accounts() -> Vec<AccountWire> {
    vec![
        AccountWire {
            id: text("line-1"),
            kind: AccountKind::Provisioned,
            label: text("Office"),
            address: text("sip:alice@pbx.example.org"),
            auth_user: Some(text("alice")),
            locked: true,
            status: AccountStatusWire::Registered,
            registration_failure: None,
            manual: None,
        },
        AccountWire {
            id: text("9f1c2a7d0b3e4f5a6b7c8d9e0f1a2b3c"),
            kind: AccountKind::Manual,
            label: text("Home PBX"),
            address: text("sip:alice@home.example"),
            auth_user: None,
            locked: false,
            status: AccountStatusWire::WaitingNetwork,
            registration_failure: None,
            manual: Some(ManualDetailsWire {
                display_name: Some(text("Alice")),
                username: text("alice"),
                auth_user: None,
                domain: text("home.example"),
                port: Some(5061),
                transport: Transport::Tls,
                srtp: Srtp::Required,
            }),
        },
        AccountWire {
            id: text("0a1b2c3d4e5f60718293a4b5c6d7e8f9"),
            kind: AccountKind::Manual,
            label: String::new(),
            address: String::new(),
            auth_user: None,
            locked: false,
            status: AccountStatusWire::OffByPolicy,
            registration_failure: None,
            manual: None,
        },
        AccountWire {
            id: text("line-2"),
            kind: AccountKind::Provisioned,
            label: text("Sales"),
            address: text("sip:bob@pbx.example.org"),
            auth_user: Some(text("bob")),
            locked: true,
            status: AccountStatusWire::Failed,
            registration_failure: Some(RegistrationFailureWire {
                reason: RegistrationReasonWire::Forbidden,
                status: Some(403),
                text: Some(text("403 Forbidden")),
            }),
            manual: None,
        },
    ]
}

pub fn sample_state() -> WireState {
    WireState {
        secret_store: SecretStoreWire {
            backend: SecretBackendWire::LoginKeychain,
            reason: None,
        },
        session: SessionWire {
            kind: SessionKind::SignedIn,
            revoked: false,
            server: Some(ServerWire {
                domain: text("hail.example.org"),
                name: text("Example Org"),
                dev_mode: true,
            }),
            reachable: false,
        },
        user: Some(UserWire {
            name: text("Alice Example"),
            email: text("alice@example.org"),
            id: Some(text("0190f3a2-7c4e-7b8a-9d1e-2f3a4b5c6d7e")),
            avatar: Some(text("h0123456789abcdef")),
        }),
        accounts: accounts(),
        manual_policy: ManualPolicyWire::AllowDomains,
        audio: AudioWire {
            available: true,
            inputs: vec![DeviceWire {
                id: text("mic"),
                name: text("Desk Microphone"),
            }],
            outputs: vec![DeviceWire {
                id: text("speakers"),
                name: text("Desk Speakers"),
            }],
            capture: RoleWire {
                choice: text("default"),
                active: Some(text("mic")),
            },
            playback: RoleWire {
                choice: text("speakers"),
                active: Some(text("speakers")),
            },
            ring: RoleWire::default(),
        },
        history: HistoryWire {
            rev: 3,
            seen_until_ms: 1_765_000_000_000,
        },
        last_call_failure: Some(call_failure()),
        ..first_run_state()
    }
}

fn field(name: &str, label: &str, kind: FieldKind, required: bool) -> FieldWire {
    FieldWire {
        name: text(name),
        label: text(label),
        kind,
        required,
        options: None,
    }
}

pub fn challenge_sign_in() -> SignInWire {
    SignInWire {
        step: SignInStep::Challenge,
        address: text("alice@example.org"),
        domain: Some(text("hail.example.org")),
        organisation: Some(text("Example Org")),
        methods: vec![
            MethodWire {
                id: text("password"),
                label: text("Password"),
                kind: MethodKind::Challenge,
            },
            MethodWire {
                id: text("sso"),
                label: text("Company SSO"),
                kind: MethodKind::Browser,
            },
            MethodWire {
                id: text("kerberos"),
                label: text("Kerberos"),
                kind: MethodKind::Unsupported,
            },
        ],
        challenge: Some(ChallengeWire {
            step_id: text("step-2"),
            message: Some(text("Enter the code from your app")),
            error: Some(StepErrorWire {
                code: text("invalid_code"),
                message: text("The code is not valid"),
            }),
            fields: vec![
                field("username", "Email", FieldKind::Text, true),
                field("password", "Password", FieldKind::Secret, true),
                field("code", "One-time code", FieldKind::Otp, false),
                FieldWire {
                    options: Some(vec![ChoiceOptionWire {
                        value: text("sales"),
                        label: text("Sales"),
                    }]),
                    ..field("team", "Team", FieldKind::Choice, true)
                },
            ],
        }),
        failure: None,
        required_version: None,
        busy: true,
        retry_after_secs: None,
    }
}

pub fn locked_sign_in() -> SignInWire {
    let mut wire = challenge_sign_in();
    if let Some(challenge) = wire.challenge.as_mut() {
        challenge.error = None;
        challenge.fields.truncate(2);
    }
    wire.methods.truncate(1);
    wire.failure = Some(SignInFailure::Unavailable);
    wire.retry_after_secs = Some(42);
    wire
}

pub fn timed_out_sign_in() -> SignInWire {
    SignInWire {
        step: SignInStep::Methods,
        address: text("alice@example.org"),
        domain: Some(text("hail.example.org")),
        organisation: Some(text("Example Org")),
        methods: vec![MethodWire {
            id: text("sso"),
            label: text("Company SSO"),
            kind: MethodKind::Browser,
        }],
        failure: Some(SignInFailure::TimedOut),
        ..SignInWire::default()
    }
}

pub fn calls() -> Vec<CallWire> {
    let held = CallWire {
        id: text("4"),
        line: 0,
        account_id: text("line-1"),
        direction: CallDirectionWire::Outgoing,
        peer: text("sip:201@pbx.example.org"),
        display_name: None,
        phase: CallPhaseWire::Established,
        media: CallMediaWire::Held,
        remote_hold: false,
        muted: true,
        ending: false,
        started_at_ms: 1_767_268_800_000,
        answered_at_ms: Some(1_767_268_805_000),
        transfer: TransferWire {
            kind: TransferKindWire::Consulting,
            stage: None,
            consult_id: Some(text("5")),
        },
        consult_for: None,
        transfer_request: Some(TransferRequestWire {
            id: text("2"),
            target: text("sip:204@pbx.example.org"),
        }),
    };
    let consult = CallWire {
        id: text("5"),
        line: 1,
        peer: text("sip:203@pbx.example.org"),
        display_name: Some(text("Front desk")),
        phase: CallPhaseWire::Ringing,
        media: CallMediaWire::Live,
        muted: false,
        started_at_ms: 1_767_268_830_000,
        answered_at_ms: None,
        transfer: TransferWire {
            kind: TransferKindWire::None,
            stage: None,
            consult_id: None,
        },
        consult_for: Some(text("4")),
        transfer_request: None,
        ..held.clone()
    };
    vec![held, consult]
}
