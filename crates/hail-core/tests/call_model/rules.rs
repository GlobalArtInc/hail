use hail_core::call_model::{
    AccountRef, Action, CallId, CallModel, Command, CommandError, Config, ConfigError, Direction,
    EndReason, EngineCall, EngineCallState, EngineInput, Input, MAX_LINES, Notice, Phase, Reply,
};

fn model(lines: usize) -> CallModel {
    CallModel::new(Config::new(lines).unwrap())
}

fn feed(model: &mut CallModel, input: Input) -> Vec<Action> {
    model.apply(input).unwrap()
}

fn command(model: &mut CallModel, command: Command) -> Result<Vec<Action>, CommandError> {
    model.apply(Input::Command(command))
}

fn incoming(model: &mut CallModel, handle: u64) -> Vec<Action> {
    feed(
        model,
        Input::Engine(EngineInput::IncomingCall {
            call: EngineCall::new(handle),
            account: AccountRef::new(1),
            peer: "sip:alice@host".to_owned(),
            display_name: Some("Alice".to_owned()),
        }),
    )
}

fn state(model: &mut CallModel, handle: u64, state: EngineCallState) -> Vec<Action> {
    feed(
        model,
        Input::Engine(EngineInput::CallState {
            call: EngineCall::new(handle),
            state,
        }),
    )
}

fn terminated(reason: EndReason) -> EngineCallState {
    EngineCallState::Terminated {
        reason,
        sip_status: Some(487),
    }
}

fn answered(model: &mut CallModel, handle: u64, id: u64) {
    incoming(model, handle);
    command(model, Command::Answer(CallId::new(id))).unwrap();
    state(model, handle, EngineCallState::Established);
}

#[test]
fn the_number_of_lines_is_bounded() {
    assert_eq!(Config::new(0), Err(ConfigError::Lines { max: MAX_LINES }));
    assert_eq!(
        Config::new(MAX_LINES + 1),
        Err(ConfigError::Lines { max: MAX_LINES })
    );
    assert_eq!(Config::new(1).unwrap().lines(), 1);
    assert_eq!(Config::new(MAX_LINES).unwrap().lines(), MAX_LINES);
    assert_eq!(Config::default().lines(), 2);
}

#[test]
fn a_refused_command_changes_nothing_and_reduce_leaves_the_original_alone() {
    let mut model = model(2);
    incoming(&mut model, 1);
    let before = model.clone();
    assert_eq!(
        command(&mut model, Command::Hold(CallId::new(1))),
        Err(CommandError::WrongState(CallId::new(1)))
    );
    assert_eq!(
        command(&mut model, Command::Hangup(CallId::new(9))),
        Err(CommandError::UnknownCall(CallId::new(9)))
    );
    assert_eq!(model, before);
    let transition = before
        .reduce(Input::Command(Command::Answer(CallId::new(1))))
        .unwrap();
    assert_eq!(before, model);
    assert_eq!(
        transition.model.call(CallId::new(1)).unwrap().phase(),
        Phase::Answering
    );
}

#[test]
fn a_terminated_call_frees_its_line_for_the_next_call() {
    let mut model = model(1);
    incoming(&mut model, 1);
    assert_eq!(model.line(0).unwrap().id(), CallId::new(1));
    let refused = incoming(&mut model, 2);
    assert!(matches!(
        refused.last(),
        Some(Action::Notify(Notice::IncomingRefused { .. }))
    ));
    let ended = state(&mut model, 1, terminated(EndReason::RemoteHangup));
    assert!(matches!(
        ended.as_slice(),
        [Action::Notify(Notice::CallEnded(record))]
            if record.direction == Direction::Incoming
                && !record.answered
                && record.display_name.as_deref() == Some("Alice")
    ));
    assert!(model.line(0).is_none());
    incoming(&mut model, 3);
    assert_eq!(
        model.line(0).unwrap().engine_call(),
        Some(EngineCall::new(3))
    );
}

#[test]
fn answering_waits_while_another_call_is_being_set_up() {
    let mut model = model(2);
    command(
        &mut model,
        Command::Dial {
            account: AccountRef::new(1),
            target: "sip:bob@host".to_owned(),
        },
    )
    .unwrap();
    incoming(&mut model, 5);
    assert_eq!(
        command(&mut model, Command::Answer(CallId::new(2))),
        Err(CommandError::CallSettingUp)
    );
}

#[test]
fn a_dial_needs_a_target_and_a_free_line() {
    let mut model = model(1);
    let dial = |target: &str| Command::Dial {
        account: AccountRef::new(1),
        target: target.to_owned(),
    };
    assert_eq!(
        command(&mut model, dial("  ")),
        Err(CommandError::EmptyTarget)
    );
    answered(&mut model, 1, 1);
    assert_eq!(
        command(&mut model, dial("sip:bob@host")),
        Err(CommandError::NoFreeLine)
    );
}

#[test]
fn events_about_unknown_calls_change_nothing() {
    let mut model = model(2);
    answered(&mut model, 1, 1);
    let before = model.clone();
    for input in [
        EngineInput::TransferProgress {
            call: EngineCall::new(9),
            state: hail_core::call_model::TransferProgress::Succeeded,
        },
        EngineInput::TransferRequested {
            call: EngineCall::new(9),
            target: "sip:x@host".to_owned(),
            id: hail_core::call_model::TransferRef::new(1),
        },
        EngineInput::TransferRequestWithdrawn {
            call: EngineCall::new(9),
            id: hail_core::call_model::TransferRef::new(1),
        },
    ] {
        assert!(feed(&mut model, Input::Engine(input)).is_empty());
    }
    assert_eq!(model, before);
}

#[test]
fn a_dial_reply_with_a_taken_engine_call_is_ignored() {
    let mut model = model(2);
    answered(&mut model, 1, 1);
    command(
        &mut model,
        Command::Dial {
            account: AccountRef::new(1),
            target: "sip:bob@host".to_owned(),
        },
    )
    .unwrap();
    let actions = feed(
        &mut model,
        Input::Reply(Reply::DialStarted {
            call: CallId::new(2),
            engine: EngineCall::new(1),
        }),
    );
    assert!(actions.is_empty());
    assert_eq!(model.call(CallId::new(2)).unwrap().engine_call(), None);
}

#[test]
fn a_consultation_leg_cannot_be_transferred_blind_and_needs_room() {
    let mut model = model(2);
    answered(&mut model, 1, 1);
    command(
        &mut model,
        Command::StartConsultation {
            call: CallId::new(1),
            account: AccountRef::new(1),
            target: "sip:carol@host".to_owned(),
        },
    )
    .unwrap();
    feed(
        &mut model,
        Input::Reply(Reply::DialStarted {
            call: CallId::new(2),
            engine: EngineCall::new(2),
        }),
    );
    state(&mut model, 2, EngineCallState::Established);
    assert_eq!(
        command(
            &mut model,
            Command::TransferBlind {
                call: CallId::new(2),
                target: "sip:x@host".to_owned(),
            }
        ),
        Err(CommandError::WrongState(CallId::new(2)))
    );
    assert_eq!(
        command(
            &mut model,
            Command::StartConsultation {
                call: CallId::new(1),
                account: AccountRef::new(1),
                target: "sip:dan@host".to_owned(),
            }
        ),
        Err(CommandError::TransferInProgress(CallId::new(1)))
    );
}

#[test]
fn the_module_has_no_input_output_clock_or_randomness() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/call_model");
    let forbidden = [
        "std::fs",
        "std::net",
        "std::io",
        "std::env",
        "std::thread",
        "std::time",
        "std::process",
        "SystemTime",
        "Instant",
        "tokio",
        "rusqlite",
        "rand",
        "println!",
        "unsafe",
    ];
    let mut checked = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let text = std::fs::read_to_string(&path).unwrap();
        for word in forbidden {
            assert!(!text.contains(word), "{} uses {word}", path.display());
        }
        checked += 1;
    }
    assert!(checked >= 10);
}
