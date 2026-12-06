use hail_core::call_model::{
    AccountRef, Action, CallId, CallModel, Command, CommandError, CommandKind, EndReason,
    EngineCall, EngineCallState, EngineCommand, EngineInput, Input, Media, Notice, Phase,
    RefusalCause, Reply, Transfer, TransferProgress, TransferRef, TransferStage,
};

fn number(token: &str, prefix: char) -> u64 {
    token
        .strip_prefix(prefix)
        .unwrap_or_else(|| panic!("expected {prefix}<number>, got {token}"))
        .parse()
        .unwrap_or_else(|_| panic!("bad number in {token}"))
}

pub fn call(token: &str) -> CallId {
    CallId::new(number(token, 'c'))
}

pub fn engine(token: &str) -> EngineCall {
    EngineCall::new(number(token, 'e'))
}

pub fn account(token: &str) -> AccountRef {
    AccountRef::new(number(token, 'a'))
}

pub fn transfer(token: &str) -> TransferRef {
    TransferRef::new(number(token, 't'))
}

fn reason(token: &str) -> EndReason {
    match token {
        "local-hangup" => EndReason::LocalHangup,
        "local-reject" => EndReason::LocalReject,
        "remote-hangup" => EndReason::RemoteHangup,
        "busy" => EndReason::Busy,
        "no-answer" => EndReason::NoAnswer,
        "failed" => EndReason::Failed,
        "network" => EndReason::Network,
        "transferred" => EndReason::Transferred,
        "shutdown" => EndReason::EngineShutdown,
        other => panic!("unknown reason {other}"),
    }
}

fn reason_name(reason: &EndReason) -> String {
    match reason {
        EndReason::LocalHangup => "local-hangup",
        EndReason::LocalReject => "local-reject",
        EndReason::RemoteHangup => "remote-hangup",
        EndReason::Busy => "busy",
        EndReason::NoAnswer => "no-answer",
        EndReason::Failed => "failed",
        EndReason::Network => "network",
        EndReason::Transferred => "transferred",
        EndReason::EngineShutdown => "shutdown",
        other => panic!("unnamed reason {other:?}"),
    }
    .to_owned()
}

fn kind(token: &str) -> CommandKind {
    match token {
        "dial" => CommandKind::Dial,
        "answer" => CommandKind::Answer,
        "reject" => CommandKind::Reject,
        "hangup" => CommandKind::Hangup,
        "hold" => CommandKind::Hold,
        "resume" => CommandKind::Resume,
        "dtmf" => CommandKind::Dtmf,
        "blind" => CommandKind::TransferBlind,
        "attended" => CommandKind::TransferAttended,
        "reject-transfer" => CommandKind::RejectTransfer,
        other => panic!("unknown kind {other}"),
    }
}

fn kind_name(kind: CommandKind) -> &'static str {
    match kind {
        CommandKind::Dial => "dial",
        CommandKind::Answer => "answer",
        CommandKind::Reject => "reject",
        CommandKind::Hangup => "hangup",
        CommandKind::Hold => "hold",
        CommandKind::Resume => "resume",
        CommandKind::Dtmf => "dtmf",
        CommandKind::TransferBlind => "blind",
        CommandKind::TransferAttended => "attended",
        CommandKind::RejectTransfer => "reject-transfer",
        other => panic!("unnamed kind {other:?}"),
    }
}

fn call_state(token: &str) -> EngineCallState {
    match token {
        "calling" => EngineCallState::Calling,
        "ringing" => EngineCallState::Ringing,
        "early" => EngineCallState::EarlyMedia,
        "established" => EngineCallState::Established,
        "held-local" => EngineCallState::Held {
            local: true,
            remote: false,
        },
        "held-remote" => EngineCallState::Held {
            local: false,
            remote: true,
        },
        "held-both" => EngineCallState::Held {
            local: true,
            remote: true,
        },
        other => {
            let (name, value) = other
                .split_once(':')
                .unwrap_or_else(|| panic!("unknown state {other}"));
            assert_eq!(name, "terminated", "unknown state {other}");
            EngineCallState::Terminated {
                reason: reason(value),
                sip_status: None,
            }
        }
    }
}

fn progress(token: &str) -> TransferProgress {
    match token {
        "trying" => TransferProgress::Trying,
        "ringing" => TransferProgress::Ringing,
        "succeeded" => TransferProgress::Succeeded,
        "failed" => TransferProgress::Failed { status: None },
        other => {
            let status = other
                .strip_prefix("failed:")
                .unwrap_or_else(|| panic!("unknown progress {other}"));
            TransferProgress::Failed {
                status: Some(status.parse().unwrap()),
            }
        }
    }
}

pub fn parse_input(line: &str) -> Input {
    let words: Vec<&str> = line.split_whitespace().collect();
    let word = |index: usize| -> &str {
        words
            .get(index)
            .unwrap_or_else(|| panic!("missing word {index} in `{line}`"))
    };
    let command = |command: Command| Input::Command(command);
    let event = |event: EngineInput| Input::Engine(event);
    match word(0) {
        "dial" => command(Command::Dial {
            account: account(word(1)),
            target: word(2).to_owned(),
        }),
        "answer" => command(Command::Answer(call(word(1)))),
        "decline" => command(Command::Decline(call(word(1)))),
        "hangup" => command(Command::Hangup(call(word(1)))),
        "hold" => command(Command::Hold(call(word(1)))),
        "resume" => command(Command::Resume(call(word(1)))),
        "dtmf" => command(Command::SendDtmf {
            call: call(word(1)),
            digits: if word(2) == "-" {
                String::new()
            } else {
                word(2).to_owned()
            },
        }),
        "blind" => command(Command::TransferBlind {
            call: call(word(1)),
            target: word(2).to_owned(),
        }),
        "consult" => command(Command::StartConsultation {
            call: call(word(1)),
            account: account(word(2)),
            target: word(3).to_owned(),
        }),
        "complete" => command(Command::CompleteTransfer(call(word(1)))),
        "cancel" => command(Command::CancelConsultation(call(word(1)))),
        "accept" => command(Command::AcceptTransferRequest(transfer(word(1)))),
        "reject" => command(Command::RejectTransferRequest(transfer(word(1)))),
        "dnd" => command(Command::SetDoNotDisturb(word(1) == "on")),
        "incoming" => event(EngineInput::IncomingCall {
            call: engine(word(1)),
            account: account(word(2)),
            peer: word(3).to_owned(),
            display_name: words.get(4).map(|name| (*name).to_owned()),
        }),
        "state" => event(EngineInput::CallState {
            call: engine(word(1)),
            state: call_state(word(2)),
        }),
        "progress" => event(EngineInput::TransferProgress {
            call: engine(word(1)),
            state: progress(word(2)),
        }),
        "requested" => event(EngineInput::TransferRequested {
            call: engine(word(1)),
            id: transfer(word(2)),
            target: word(3).to_owned(),
        }),
        "withdrawn" => event(EngineInput::TransferRequestWithdrawn {
            call: engine(word(1)),
            id: transfer(word(2)),
        }),
        "stopped" => event(EngineInput::EngineStopped),
        "dial-started" => Input::Reply(Reply::DialStarted {
            call: call(word(1)),
            engine: engine(word(2)),
        }),
        "dial-failed" => Input::Reply(Reply::DialFailed {
            call: call(word(1)),
        }),
        "failed" => Input::Reply(Reply::CommandFailed {
            call: engine(word(1)),
            kind: kind(word(2)),
        }),
        other => panic!("unknown input `{other}`"),
    }
}

pub fn render_action(action: &Action) -> String {
    match action {
        Action::Engine(command) => match command {
            EngineCommand::Dial {
                call,
                account,
                target,
            } => format!("engine dial c{} a{} {target}", call.get(), account.get()),
            EngineCommand::AcceptTransfer { call, id } => {
                format!("engine accept-transfer c{} t{}", call.get(), id.get())
            }
            EngineCommand::Answer(call) => format!("engine answer e{}", call.get()),
            EngineCommand::Reject { call, status } => {
                format!("engine reject e{} {status}", call.get())
            }
            EngineCommand::Hangup(call) => format!("engine hangup e{}", call.get()),
            EngineCommand::Hold(call) => format!("engine hold e{}", call.get()),
            EngineCommand::Resume(call) => format!("engine resume e{}", call.get()),
            EngineCommand::SendDtmf { call, digits } => {
                format!("engine dtmf e{} {digits}", call.get())
            }
            EngineCommand::TransferBlind { call, target } => {
                format!("engine blind e{} {target}", call.get())
            }
            EngineCommand::TransferAttended { call, other } => {
                format!("engine attended e{} e{}", call.get(), other.get())
            }
            EngineCommand::RejectTransfer { id, status } => {
                format!("engine reject-transfer t{} {status}", id.get())
            }
            other => panic!("unrendered command {other:?}"),
        },
        Action::Notify(notice) => match notice {
            Notice::IncomingCall { call, waiting } => format!(
                "notice incoming c{} {}",
                call.get(),
                if *waiting { "waiting" } else { "plain" }
            ),
            Notice::IncomingRefused { call, cause, .. } => format!(
                "notice refused e{} {}",
                call.get(),
                match cause {
                    RefusalCause::DoNotDisturb => "dnd",
                    RefusalCause::NoFreeLine => "no-line",
                    other => panic!("unnamed cause {other:?}"),
                }
            ),
            Notice::CallEnded(record) => format!(
                "notice ended c{} answered={} {}",
                record.call.get(),
                record.answered,
                reason_name(&record.reason)
            ),
            Notice::TransferRequested { call, id, target } => {
                format!(
                    "notice transfer-requested c{} t{} {target}",
                    call.get(),
                    id.get()
                )
            }
            Notice::TransferRequestWithdrawn { call, id } => {
                format!("notice transfer-withdrawn c{} t{}", call.get(), id.get())
            }
            Notice::TransferCompleted { call } => {
                format!("notice transfer-completed c{}", call.get())
            }
            Notice::TransferFailed { call, status } => match status {
                Some(status) => format!("notice transfer-failed c{} {status}", call.get()),
                None => format!("notice transfer-failed c{}", call.get()),
            },
            Notice::CommandFailed { call, kind } => {
                format!("notice command-failed c{} {}", call.get(), kind_name(*kind))
            }
            other => panic!("unrendered notice {other:?}"),
        },
    }
}

pub fn error_name(error: &CommandError) -> &'static str {
    match error {
        CommandError::UnknownCall(_) => "unknown-call",
        CommandError::WrongState(_) => "wrong-state",
        CommandError::NoFreeLine => "no-free-line",
        CommandError::CallSettingUp => "call-setting-up",
        CommandError::TransferInProgress(_) => "transfer-in-progress",
        CommandError::NoConsultation(_) => "no-consultation",
        CommandError::ConsultationNotEstablished(_) => "consultation-not-established",
        CommandError::UnknownTransfer(_) => "unknown-transfer",
        CommandError::EmptyTarget => "empty-target",
        CommandError::InvalidDigits => "invalid-digits",
        other => panic!("unnamed error {other:?}"),
    }
}

fn phase_name(phase: Phase) -> &'static str {
    match phase {
        Phase::Incoming => "incoming",
        Phase::Answering => "answering",
        Phase::Calling => "calling",
        Phase::Ringing => "ringing",
        Phase::EarlyMedia => "early",
        Phase::Established => "established",
        other => panic!("unnamed phase {other:?}"),
    }
}

fn media_name(media: Media) -> &'static str {
    match media {
        Media::Live => "live",
        Media::HoldPending => "hold-pending",
        Media::Held => "held",
        Media::ResumePending => "resume-pending",
        other => panic!("unnamed media {other:?}"),
    }
}

fn stage_name(stage: TransferStage) -> &'static str {
    match stage {
        TransferStage::Requested => "requested",
        TransferStage::Trying => "trying",
        TransferStage::Ringing => "ringing",
        TransferStage::Succeeded => "succeeded",
        other => panic!("unnamed stage {other:?}"),
    }
}

fn transfer_name(transfer: Transfer) -> String {
    match transfer {
        Transfer::None => String::new(),
        Transfer::Blind { stage } => format!("+blind-{}", stage_name(stage)),
        Transfer::Consulting { consult } => format!("+consulting-c{}", consult.get()),
        Transfer::Attended { consult, stage } => format!(
            "+attended-{}-{}",
            consult.map_or("none".to_owned(), |call| format!("c{}", call.get())),
            stage_name(stage)
        ),
        other => panic!("unnamed transfer {other:?}"),
    }
}

pub fn dump(model: &CallModel) -> String {
    let mut parts = Vec::new();
    if model.do_not_disturb() {
        parts.push("dnd".to_owned());
    }
    let mut calls: Vec<_> = model.calls().collect();
    calls.sort_by_key(|call| call.line());
    for call in calls {
        let mut text = format!(
            "{}:c{}:{}:{}",
            call.line(),
            call.id().get(),
            phase_name(call.phase()),
            media_name(call.media())
        );
        if call.remote_hold() {
            text.push_str("+remote-hold");
        }
        if call.is_ending() {
            text.push_str("+ending");
        }
        text.push_str(&transfer_name(call.transfer()));
        parts.push(text);
    }
    if parts.is_empty() {
        "idle".to_owned()
    } else {
        parts.join(" ")
    }
}
