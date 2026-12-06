use hail_core::call_model::{
    AccountRef, CallId, CallModel, Command, CommandKind, Config, EndReason, EngineCall,
    EngineCallState, EngineInput, Input, Notice, Reply, TransferProgress, TransferRef,
};

use hail_core::call_model::{Action, Media, Transfer};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, bound: u64) -> u64 {
        self.next() % bound
    }

    fn flag(&mut self) -> bool {
        self.next() & 1 == 1
    }
}

const SPAN: u64 = 5;

fn call(rng: &mut Rng) -> CallId {
    CallId::new(1 + rng.below(SPAN))
}

fn engine(rng: &mut Rng) -> EngineCall {
    EngineCall::new(1 + rng.below(SPAN))
}

fn account(rng: &mut Rng) -> AccountRef {
    AccountRef::new(1 + rng.below(2))
}

fn transfer(rng: &mut Rng) -> TransferRef {
    TransferRef::new(1 + rng.below(3))
}

fn target(rng: &mut Rng) -> String {
    match rng.below(8) {
        0 => String::new(),
        _ => "sip:peer@host".to_owned(),
    }
}

fn digits(rng: &mut Rng) -> String {
    ["1", "12#", "", "x", "ABCD"][rng.below(5) as usize].to_owned()
}

fn command(rng: &mut Rng) -> Command {
    match rng.below(14) {
        0 => Command::Dial {
            account: account(rng),
            target: target(rng),
        },
        1 => Command::Answer(call(rng)),
        2 => Command::Decline(call(rng)),
        3 => Command::Hangup(call(rng)),
        4 => Command::Hold(call(rng)),
        5 => Command::Resume(call(rng)),
        6 => Command::SendDtmf {
            call: call(rng),
            digits: digits(rng),
        },
        7 => Command::TransferBlind {
            call: call(rng),
            target: target(rng),
        },
        8 => Command::StartConsultation {
            call: call(rng),
            account: account(rng),
            target: target(rng),
        },
        9 => Command::CompleteTransfer(call(rng)),
        10 => Command::CancelConsultation(call(rng)),
        11 => Command::AcceptTransferRequest(transfer(rng)),
        12 => Command::RejectTransferRequest(transfer(rng)),
        _ => Command::SetDoNotDisturb(rng.flag()),
    }
}

fn call_state(rng: &mut Rng) -> EngineCallState {
    match rng.below(8) {
        0 => EngineCallState::Calling,
        1 => EngineCallState::Ringing,
        2 => EngineCallState::EarlyMedia,
        3 | 4 => EngineCallState::Established,
        5 | 6 => EngineCallState::Held {
            local: rng.flag(),
            remote: rng.flag(),
        },
        _ => EngineCallState::Terminated {
            reason: EndReason::RemoteHangup,
            sip_status: None,
        },
    }
}

fn progress(rng: &mut Rng) -> TransferProgress {
    match rng.below(4) {
        0 => TransferProgress::Trying,
        1 => TransferProgress::Ringing,
        2 => TransferProgress::Succeeded,
        _ => TransferProgress::Failed { status: None },
    }
}

fn kind(rng: &mut Rng) -> CommandKind {
    [
        CommandKind::Answer,
        CommandKind::Reject,
        CommandKind::Hangup,
        CommandKind::Hold,
        CommandKind::Resume,
        CommandKind::TransferBlind,
        CommandKind::TransferAttended,
    ][rng.below(7) as usize]
}

fn engine_input(rng: &mut Rng) -> EngineInput {
    match rng.below(10) {
        0 | 1 => EngineInput::IncomingCall {
            call: engine(rng),
            account: account(rng),
            peer: "sip:peer@host".to_owned(),
            display_name: None,
        },
        2..=5 => EngineInput::CallState {
            call: engine(rng),
            state: call_state(rng),
        },
        6 => EngineInput::TransferProgress {
            call: engine(rng),
            state: progress(rng),
        },
        7 => EngineInput::TransferRequested {
            call: engine(rng),
            target: "sip:peer@host".to_owned(),
            id: transfer(rng),
        },
        8 => EngineInput::TransferRequestWithdrawn {
            call: engine(rng),
            id: transfer(rng),
        },
        _ => EngineInput::EngineStopped,
    }
}

fn input(rng: &mut Rng) -> Input {
    match rng.below(10) {
        0..=3 => Input::Command(command(rng)),
        4..=7 => Input::Engine(engine_input(rng)),
        8 => match rng.below(3) {
            0 => Input::Reply(Reply::DialStarted {
                call: call(rng),
                engine: engine(rng),
            }),
            1 => Input::Reply(Reply::DialFailed { call: call(rng) }),
            _ => Input::Reply(Reply::CommandFailed {
                call: engine(rng),
                kind: kind(rng),
            }),
        },
        _ => Input::Engine(EngineInput::CallState {
            call: engine(rng),
            state: EngineCallState::Established,
        }),
    }
}

#[derive(Default)]
struct Coverage {
    talking: bool,
    two_calls: bool,
    held: bool,
    consulting: bool,
    attended: bool,
    blind: bool,
    request: bool,
    refused: bool,
}

impl Coverage {
    fn observe(&mut self, model: &CallModel, actions: &[Action]) {
        self.talking |= model.talking().is_some();
        self.two_calls |= model.calls().count() >= 2;
        self.held |= model.calls().any(|call| call.media() == Media::Held);
        self.consulting |= model
            .calls()
            .any(|call| matches!(call.transfer(), Transfer::Consulting { .. }));
        self.attended |= model
            .calls()
            .any(|call| matches!(call.transfer(), Transfer::Attended { .. }));
        self.blind |= model
            .calls()
            .any(|call| matches!(call.transfer(), Transfer::Blind { .. }));
        self.request |= model.calls().any(|call| call.transfer_request().is_some());
        self.refused |= actions
            .iter()
            .any(|action| matches!(action, Action::Notify(Notice::IncomingRefused { .. })));
    }

    fn merge(&mut self, other: &Coverage) {
        self.talking |= other.talking;
        self.two_calls |= other.two_calls;
        self.held |= other.held;
        self.consulting |= other.consulting;
        self.attended |= other.attended;
        self.blind |= other.blind;
        self.request |= other.request;
        self.refused |= other.refused;
    }

    fn complete(&self) -> bool {
        self.talking
            && self.two_calls
            && self.held
            && self.consulting
            && self.attended
            && self.blind
            && self.request
            && self.refused
    }
}

fn guided(rng: &mut Rng, model: &CallModel) -> Option<Input> {
    let calls: Vec<_> = model.calls().collect();
    if calls.is_empty() {
        return None;
    }
    let call = calls[rng.below(calls.len() as u64) as usize];
    let Some(handle) = call.engine_call() else {
        return Some(Input::Reply(Reply::DialStarted {
            call: call.id(),
            engine: EngineCall::new(100 + rng.below(1000)),
        }));
    };
    Some(match rng.below(12) {
        0 => Input::Command(Command::Answer(call.id())),
        1 => Input::Command(Command::Hold(call.id())),
        2 => Input::Command(Command::Resume(call.id())),
        3 => Input::Command(Command::CompleteTransfer(call.id())),
        4 => Input::Command(Command::StartConsultation {
            call: call.id(),
            account: account(rng),
            target: "sip:peer@host".to_owned(),
        }),
        5 => Input::Command(Command::CancelConsultation(call.id())),
        6 => Input::Engine(EngineInput::CallState {
            call: handle,
            state: EngineCallState::Established,
        }),
        7 => Input::Engine(EngineInput::CallState {
            call: handle,
            state: call_state(rng),
        }),
        8 => Input::Engine(EngineInput::TransferProgress {
            call: handle,
            state: progress(rng),
        }),
        9 => Input::Engine(EngineInput::TransferRequested {
            call: handle,
            target: "sip:peer@host".to_owned(),
            id: transfer(rng),
        }),
        10 => Input::Command(Command::TransferBlind {
            call: call.id(),
            target: "sip:peer@host".to_owned(),
        }),
        _ => Input::Reply(Reply::CommandFailed {
            call: handle,
            kind: kind(rng),
        }),
    })
}

fn run(seed: u64, lines: usize, steps: usize) -> (Vec<String>, Coverage) {
    let mut coverage = Coverage::default();
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut model = CallModel::new(Config::new(lines).unwrap());
    let mut trace = Vec::new();
    for step in 0..steps {
        let input = match guided(&mut rng, &model) {
            Some(input) if rng.below(10) < 7 => input,
            _ => input(&mut rng),
        };
        let before = model.clone();
        let dnd_before = model.do_not_disturb();
        let outcome = model.apply(input.clone());
        let place = format!("seed {seed} lines {lines} step {step}: {input:?}");
        match &outcome {
            Err(_) => assert_eq!(
                model, before,
                "{place}: a refused command changed the model"
            ),
            Ok(actions) => {
                if let Input::Engine(EngineInput::IncomingCall { call, .. }) = &input
                    && dnd_before
                    && before.find_engine(*call).is_none()
                {
                    assert!(model.find_engine(*call).is_none(), "{place}: rang on DND");
                    assert!(
                        !actions.iter().any(|action| matches!(
                            action,
                            Action::Notify(Notice::IncomingCall { .. })
                        )),
                        "{place}: announced on DND"
                    );
                }
                if let Input::Engine(EngineInput::CallState {
                    call,
                    state: EngineCallState::Terminated { .. },
                }) = &input
                {
                    assert!(
                        model.find_engine(*call).is_none(),
                        "{place}: terminated call kept its line"
                    );
                }
            }
        }
        assert_eq!(model.invariant_violation(), None, "{place}");
        assert!(
            model.calls().filter(|call| call.is_talking()).count() <= 1,
            "{place}: two talking calls"
        );
        if let Ok(actions) = &outcome {
            coverage.observe(&model, actions);
        }
        trace.push(format!("{outcome:?}"));
    }
    (trace, coverage)
}

#[test]
fn invariants_hold_over_random_event_and_command_sequences() {
    let mut coverage = Coverage::default();
    for seed in 1..=300 {
        for lines in [1, 2, 3, 8] {
            coverage.merge(&run(seed, lines, 150).1);
        }
    }
    assert!(
        coverage.complete(),
        "the generator does not reach every feature"
    );
}

#[test]
fn the_same_sequence_always_gives_the_same_trace() {
    for seed in 1..=20 {
        assert_eq!(run(seed, 2, 150).0, run(seed, 2, 150).0);
    }
}
