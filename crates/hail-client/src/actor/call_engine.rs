use hail_core::call_model::{
    Action, CallId, CommandError, CommandKind, EngineCall, EngineCallState, EngineCommand,
    EngineInput, Input, Notice, Reply as ModelReply, TransferRef,
};
use hail_sip::{EngineError, Limit};
use serde_json::Value;
use tokio::task::Id;

use super::{Actor, Reply, Work};
use crate::engine::{CallFuture, CallOp, EngineAccount};
use crate::error::ErrorCode;

pub(super) enum Done {
    Dial(CallId),
    Command {
        call: EngineCall,
        kind: CommandKind,
    },
    RejectTransfer(TransferRef),
    Mute {
        call: CallId,
        seq: u64,
        before: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Target {
    None,
    Call(CallId),
    Engine(EngineCall),
    Transfer(TransferRef),
    Mute(CallId),
}

impl Target {
    fn matches(self, done: &Done) -> bool {
        match (self, done) {
            (Target::Call(wanted), Done::Dial(call)) => wanted == *call,
            (Target::Engine(wanted), Done::Command { call, .. }) => wanted == *call,
            (Target::Transfer(wanted), Done::RejectTransfer(id)) => wanted == *id,
            (Target::Mute(wanted), Done::Mute { call, .. }) => wanted == *call,
            _ => false,
        }
    }
}

pub(super) type Outcome = Result<Option<EngineCall>, EngineError>;

pub(super) struct Finished {
    results: Vec<(Done, Outcome)>,
    target: Target,
    value: Value,
}

pub(super) struct Waiter {
    pub(super) reply: Reply,
    pub(super) value: Value,
    pub(super) target: Target,
}

pub(super) fn command_error(error: &CommandError) -> ErrorCode {
    match error {
        CommandError::UnknownCall(_) | CommandError::UnknownTransfer(_) => ErrorCode::NotFound,
        CommandError::EmptyTarget | CommandError::InvalidDigits => ErrorCode::InvalidArgument,
        _ => ErrorCode::Refused,
    }
}

pub(super) fn engine_error(error: &EngineError) -> ErrorCode {
    match error {
        EngineError::UnknownCall | EngineError::UnknownTransfer | EngineError::UnknownAccount => {
            ErrorCode::NotFound
        }
        EngineError::InvalidState | EngineError::LimitExceeded(Limit::Calls) => ErrorCode::Refused,
        EngineError::InvalidArgument(_)
        | EngineError::InvalidTarget
        | EngineError::LimitExceeded(_) => ErrorCode::InvalidArgument,
        EngineError::Busy => ErrorCode::Busy,
        EngineError::Stopped | EngineError::Unsupported(_) => ErrorCode::Unavailable,
        _ => ErrorCode::Failed,
    }
}

fn operation(command: EngineCommand) -> Option<(Done, CallOp)> {
    let command_on = |call, kind| Done::Command { call, kind };
    Some(match command {
        EngineCommand::Dial {
            call,
            account,
            target,
        } => (
            Done::Dial(call),
            CallOp::Dial {
                account: EngineAccount(account.get()),
                target,
            },
        ),
        EngineCommand::AcceptTransfer { call, id } => {
            (Done::Dial(call), CallOp::AcceptTransfer(id))
        }
        EngineCommand::Answer(call) => {
            (command_on(call, CommandKind::Answer), CallOp::Answer(call))
        }
        EngineCommand::Reject { call, status } => (
            command_on(call, CommandKind::Reject),
            CallOp::Reject { call, status },
        ),
        EngineCommand::Hangup(call) => {
            (command_on(call, CommandKind::Hangup), CallOp::Hangup(call))
        }
        EngineCommand::Hold(call) => (command_on(call, CommandKind::Hold), CallOp::Hold(call)),
        EngineCommand::Resume(call) => {
            (command_on(call, CommandKind::Resume), CallOp::Resume(call))
        }
        EngineCommand::SendDtmf { call, digits } => (
            command_on(call, CommandKind::Dtmf),
            CallOp::Dtmf { call, digits },
        ),
        EngineCommand::TransferBlind { call, target } => (
            command_on(call, CommandKind::TransferBlind),
            CallOp::TransferBlind { call, target },
        ),
        EngineCommand::TransferAttended { call, other } => (
            command_on(call, CommandKind::TransferAttended),
            CallOp::TransferAttended { call, other },
        ),
        EngineCommand::RejectTransfer { id, status } => (
            Done::RejectTransfer(id),
            CallOp::RejectTransfer { id, status },
        ),
        _ => {
            tracing::error!("the call model asked for an engine command this client cannot run");
            return None;
        }
    })
}

fn engine_of(input: &Input) -> Option<EngineCall> {
    match input {
        Input::Engine(
            EngineInput::IncomingCall { call, .. }
            | EngineInput::CallState { call, .. }
            | EngineInput::TransferProgress { call, .. }
            | EngineInput::TransferRequested { call, .. }
            | EngineInput::TransferRequestWithdrawn { call, .. },
        )
        | Input::Reply(
            ModelReply::DialStarted { engine: call, .. } | ModelReply::CommandFailed { call, .. },
        ) => Some(*call),
        _ => None,
    }
}

impl Actor {
    pub(super) fn perform(&mut self, actions: Vec<Action>, waiter: Option<Waiter>) {
        let mut ops: Vec<(Done, CallFuture)> = Vec::new();
        for action in actions {
            match action {
                Action::Engine(command) => {
                    let Some((done, op)) = operation(command) else {
                        continue;
                    };
                    match &done {
                        Done::Dial(call) => self.calls.touch_call(*call),
                        Done::Command { call, .. } => self.calls.touch(*call),
                        Done::RejectTransfer(_) | Done::Mute { .. } => {}
                    }
                    ops.push((done, self.port.submit(op)));
                }
                Action::Notify(notice) => self.call_notice(notice),
            }
        }
        self.sync_calls();
        self.settle_lifecycle();
        self.dispatch(ops, waiter);
    }

    pub(super) fn dispatch(&mut self, ops: Vec<(Done, CallFuture)>, waiter: Option<Waiter>) {
        self.refresh();
        if ops.is_empty() {
            if let Some(waiter) = waiter {
                let _ = waiter.reply.send(Ok(waiter.value));
            }
            return;
        }
        let (reply, target, value) = match waiter {
            Some(waiter) => (Some(waiter.reply), waiter.target, waiter.value),
            None => (None, Target::None, Value::Null),
        };
        let handle = self.work.spawn(async move {
            let mut results = Vec::with_capacity(ops.len());
            for (done, future) in ops {
                results.push((done, future.await));
            }
            Work::Calls(Box::new(Finished {
                results,
                target,
                value,
            }))
        });
        if let Some(reply) = reply {
            self.pending.insert(handle.id(), reply);
        }
    }

    pub(super) fn calls_done(&mut self, id: Id, finished: Finished) {
        let Finished {
            results,
            target,
            value,
        } = finished;
        let failure = results.iter().find_map(|(done, outcome)| match outcome {
            Err(error) if target.matches(done) => Some(engine_error(error)),
            _ => None,
        });
        for (done, outcome) in results {
            self.engine_replied(done, outcome);
        }
        self.refresh();
        if let Some(reply) = self.pending.remove(&id) {
            let _ = reply.send(failure.map_or(Ok(value), Err));
        }
    }

    fn engine_replied(&mut self, done: Done, outcome: Outcome) {
        let reply = match (done, outcome) {
            (Done::Dial(call), Ok(Some(engine))) => ModelReply::DialStarted { call, engine },
            (Done::Dial(call), Ok(None) | Err(_)) => ModelReply::DialFailed { call },
            (Done::Command { .. }, Ok(_)) => return,
            (Done::Command { call, kind }, Err(error)) => {
                tracing::info!(%error, ?kind, "the engine refused a call command");
                ModelReply::CommandFailed { call, kind }
            }
            (Done::RejectTransfer(_), outcome) => {
                if let Err(error) = outcome {
                    tracing::info!(%error, "the engine could not decline a transfer request");
                }
                return;
            }
            (Done::Mute { call, seq, before }, outcome) => {
                self.calls.mute_done(call, seq, before, outcome.is_ok());
                return;
            }
        };
        self.call_input(Input::Reply(reply));
    }

    pub(super) fn call_input(&mut self, input: Input) {
        let engine = engine_of(&input);
        if let Input::Engine(EngineInput::CallState {
            call,
            state: EngineCallState::Terminated { .. },
        }) = &input
        {
            self.calls.remember_end(*call);
        }
        match self.calls.model.apply(input) {
            Ok(actions) => self.perform(actions, None),
            Err(error) => tracing::warn!(%error, "the call model refused an engine input"),
        }
        if let Some(engine) = engine {
            self.calls.touch(engine);
        }
    }

    pub(super) fn call_muted(&mut self, call: EngineCall, muted: bool) {
        if let Some(id) = self.calls.model.find_engine(call)
            && let Some(meta) = self.calls.meta.get_mut(&id)
            && meta.mutes_in_flight == 0
        {
            meta.muted = muted;
        }
        self.calls.touch(call);
        self.refresh();
    }

    fn call_notice(&mut self, notice: Notice) {
        match notice {
            Notice::CallEnded(record) => self.record_call(&record),
            Notice::IncomingRefused { cause, .. } => {
                tracing::info!(?cause, "an incoming call was refused");
            }
            _ => {}
        }
    }
}
