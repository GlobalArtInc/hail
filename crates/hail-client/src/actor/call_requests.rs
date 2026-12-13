use hail_core::call_model::{
    AccountRef, Action, Call, CallId, Command, EngineCommand, Input, Phase, TransferRef,
};
use serde_json::{Value, json};

use super::call_engine::{Done, Target, Waiter, command_error};
use super::call_target;
use super::{Actor, Reply};
use crate::engine::CallOp;
use crate::error::ErrorCode;
use crate::request::{CallConsultStart, CallDial, CallSetMute, CallTransferBlind, Request};

const MAX_ID_DIGITS: usize = 20;

fn number_id(text: &str) -> Result<u64, ErrorCode> {
    if text.is_empty() || text.len() > MAX_ID_DIGITS || !text.bytes().all(|b| b.is_ascii_digit()) {
        return Err(ErrorCode::InvalidArgument);
    }
    let value: u64 = text.parse().map_err(|_| ErrorCode::NotFound)?;
    if value.to_string() == text {
        Ok(value)
    } else {
        Err(ErrorCode::NotFound)
    }
}

fn call_id(text: &str) -> Result<CallId, ErrorCode> {
    number_id(text).map(CallId::new)
}

fn transfer_id(text: &str) -> Result<TransferRef, ErrorCode> {
    number_id(text).map(TransferRef::new)
}

fn created(actions: &[Action]) -> Option<CallId> {
    actions.iter().find_map(|action| match action {
        Action::Engine(
            EngineCommand::Dial { call, .. } | EngineCommand::AcceptTransfer { call, .. },
        ) => Some(*call),
        _ => None,
    })
}

fn new_call(call: CallId) -> Value {
    json!({ "callId": call.get().to_string() })
}

impl Actor {
    pub(super) fn call_request(&mut self, request: Request, reply: Reply) {
        if self.engine_failed {
            self.answer(reply, Err(ErrorCode::Unavailable));
            return;
        }
        let outcome = match request {
            Request::CallDial(args) => self.dial(args, reply),
            Request::CallAnswer(args) => self.on_call(&args.call_id, Command::Answer, reply),
            Request::CallDecline(args) => self.decline(&args, reply),
            Request::CallHangup(args) => self.on_call(&args.call_id, Command::Hangup, reply),
            Request::CallHold(args) => self.on_call(&args.call_id, Command::Hold, reply),
            Request::CallResume(args) => self.on_call(&args.call_id, Command::Resume, reply),
            Request::CallDtmf(args) => self.on_call(
                &args.call_id,
                |call| Command::SendDtmf {
                    call,
                    digits: args.digits.clone(),
                },
                reply,
            ),
            Request::CallTransferComplete(args) => {
                self.on_call(&args.call_id, Command::CompleteTransfer, reply)
            }
            Request::CallConsultCancel(args) => {
                self.on_call(&args.call_id, Command::CancelConsultation, reply)
            }
            Request::CallTransferBlind(args) => self.transfer_blind(args, reply),
            Request::CallConsultStart(args) => self.consult(args, reply),
            Request::CallSetMute(args) => self.set_mute(args, reply),
            Request::CallTransferRequestAccept(args) => match transfer_id(&args.transfer_id) {
                Ok(id) => {
                    self.touch_request(id);
                    self.create(Command::AcceptTransferRequest(id), |_| Value::Null, reply)
                }
                Err(code) => Err((reply, code)),
            },
            Request::CallTransferRequestReject(args) => match transfer_id(&args.transfer_id) {
                Ok(id) => {
                    self.touch_request(id);
                    self.command(
                        Command::RejectTransferRequest(id),
                        Target::Transfer(id),
                        reply,
                    )
                }
                Err(code) => Err((reply, code)),
            },
            Request::CallSetDnd(args) => {
                self.command(Command::SetDoNotDisturb(args.enabled), Target::None, reply)
            }
            _ => Err((reply, ErrorCode::Unavailable)),
        };
        if let Err((reply, code)) = outcome {
            self.answer(reply, Err(code));
        }
    }

    fn touch_request(&mut self, id: TransferRef) {
        let owner = self.calls.model.calls().find_map(|call| {
            call.transfer_request()
                .filter(|request| request.id == id)
                .map(|_| call.id())
        });
        if let Some(owner) = owner {
            self.calls.touch_call(owner);
        }
    }

    fn command(
        &mut self,
        command: Command,
        target: Target,
        reply: Reply,
    ) -> Result<(), (Reply, ErrorCode)> {
        self.command_then(command, target, reply, |_| {})
    }

    fn command_then(
        &mut self,
        command: Command,
        target: Target,
        reply: Reply,
        edit: impl FnOnce(&mut [Action]),
    ) -> Result<(), (Reply, ErrorCode)> {
        match self.calls.model.apply(Input::Command(command)) {
            Ok(mut actions) => {
                edit(&mut actions);
                let waiter = Waiter {
                    reply,
                    value: Value::Null,
                    target,
                };
                self.perform(actions, Some(waiter));
                Ok(())
            }
            Err(error) => Err((reply, command_error(&error))),
        }
    }

    fn create(
        &mut self,
        command: Command,
        value: impl FnOnce(CallId) -> Value,
        reply: Reply,
    ) -> Result<(), (Reply, ErrorCode)> {
        match self.calls.model.apply(Input::Command(command)) {
            Ok(actions) => {
                let (target, value) = match created(&actions) {
                    Some(call) => (Target::Call(call), value(call)),
                    None => (Target::None, Value::Null),
                };
                self.perform(
                    actions,
                    Some(Waiter {
                        reply,
                        value,
                        target,
                    }),
                );
                Ok(())
            }
            Err(error) => Err((reply, command_error(&error))),
        }
    }

    fn on_call(
        &mut self,
        text: &str,
        command: impl FnOnce(CallId) -> Command,
        reply: Reply,
    ) -> Result<(), (Reply, ErrorCode)> {
        self.on_call_then(text, command, reply, |_| {})
    }

    pub(super) fn on_call_then(
        &mut self,
        text: &str,
        command: impl FnOnce(CallId) -> Command,
        reply: Reply,
        edit: impl FnOnce(&mut [Action]),
    ) -> Result<(), (Reply, ErrorCode)> {
        let id = match call_id(text) {
            Ok(id) => id,
            Err(code) => return Err((reply, code)),
        };
        let target = self
            .calls
            .model
            .call(id)
            .and_then(Call::engine_call)
            .map_or(Target::None, Target::Engine);
        self.command_then(command(id), target, reply, edit)
    }

    fn dial_input(
        &self,
        account_id: &str,
        target: &str,
    ) -> Result<(AccountRef, String), ErrorCode> {
        let target = call_target::checked(target).ok_or(ErrorCode::InvalidArgument)?;
        let line = self.account_line(account_id)?;
        let domain =
            call_target::domain(&line.aor, line.dial_port).ok_or(ErrorCode::Unavailable)?;
        let uri = call_target::sip_uri(target, &domain).ok_or(ErrorCode::InvalidArgument)?;
        Ok((AccountRef::new(line.account.0), uri))
    }

    fn dial(&mut self, args: CallDial, reply: Reply) -> Result<(), (Reply, ErrorCode)> {
        match self.dial_input(&args.account_id, &args.target) {
            Ok((account, target)) => {
                self.create(Command::Dial { account, target }, new_call, reply)
            }
            Err(code) => Err((reply, code)),
        }
    }

    fn consult(&mut self, args: CallConsultStart, reply: Reply) -> Result<(), (Reply, ErrorCode)> {
        let checked = call_id(&args.call_id)
            .and_then(|call| Ok((call, self.dial_input(&args.account_id, &args.target)?)));
        match checked {
            Ok((call, (account, target))) => self.create(
                Command::StartConsultation {
                    call,
                    account,
                    target,
                },
                new_call,
                reply,
            ),
            Err(code) => Err((reply, code)),
        }
    }

    fn blind_target(&self, args: &CallTransferBlind) -> Result<(CallId, String), ErrorCode> {
        let id = call_id(&args.call_id)?;
        let target = call_target::checked(&args.target).ok_or(ErrorCode::InvalidArgument)?;
        let call = self.calls.model.call(id).ok_or(ErrorCode::NotFound)?;
        let line = self
            .engine_line(call.account())
            .ok_or(ErrorCode::Unavailable)?;
        let domain =
            call_target::domain(&line.aor, line.dial_port).ok_or(ErrorCode::Unavailable)?;
        let uri = call_target::sip_uri(target, &domain).ok_or(ErrorCode::InvalidArgument)?;
        Ok((id, uri))
    }

    fn transfer_blind(
        &mut self,
        args: CallTransferBlind,
        reply: Reply,
    ) -> Result<(), (Reply, ErrorCode)> {
        match self.blind_target(&args) {
            Ok((call, target)) => {
                let engine = self.calls.model.call(call).and_then(Call::engine_call);
                self.command(
                    Command::TransferBlind { call, target },
                    engine.map_or(Target::None, Target::Engine),
                    reply,
                )
            }
            Err(code) => Err((reply, code)),
        }
    }

    fn mute_target(
        &self,
        args: &CallSetMute,
    ) -> Result<(CallId, hail_core::call_model::EngineCall), ErrorCode> {
        let id = call_id(&args.call_id)?;
        let call = self.calls.model.call(id).ok_or(ErrorCode::NotFound)?;
        match call.engine_call() {
            Some(engine) if !call.is_ending() && call.phase() != Phase::Incoming => {
                Ok((id, engine))
            }
            _ => Err(ErrorCode::Refused),
        }
    }

    fn set_mute(&mut self, args: CallSetMute, reply: Reply) -> Result<(), (Reply, ErrorCode)> {
        let (id, engine) = match self.mute_target(&args) {
            Ok(found) => found,
            Err(code) => return Err((reply, code)),
        };
        let Some(meta) = self.calls.meta.get_mut(&id) else {
            return Err((reply, ErrorCode::NotFound));
        };
        if meta.muted == args.muted && meta.mutes_in_flight == 0 {
            self.answer(reply, Ok(Value::Null));
            return Ok(());
        }
        let before = std::mem::replace(&mut meta.muted, args.muted);
        meta.mute_seq += 1;
        meta.mutes_in_flight += 1;
        let seq = meta.mute_seq;
        self.calls.touch_call(id);
        let future = self.port.submit(CallOp::Mute {
            call: engine,
            muted: args.muted,
        });
        let waiter = Waiter {
            reply,
            value: Value::Null,
            target: Target::Mute(id),
        };
        self.dispatch(
            vec![(
                Done::Mute {
                    call: id,
                    seq,
                    before,
                },
                future,
            )],
            Some(waiter),
        );
        Ok(())
    }
}
