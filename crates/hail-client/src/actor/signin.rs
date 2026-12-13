use std::collections::BTreeMap;
use std::future::Future;

use hail_core::auth::{
    AuthError, Availability, BrowserCallback, BrowserSignin, ChallengeProgress, ChallengeSignin,
    Server, ServerAddress, Session, SignInFlow, StepPrompt,
};
use hail_proto::Secret;
use serde_json::Value;
use tokio::task::{AbortHandle, Id};
use tokio::time::Instant;

use super::signin_view::signin_failure;
use super::{Actor, Reply, SessionState, Work};
use crate::error::ErrorCode;
use crate::request::{CallbackUrl, SigninAnswer, SigninChooseMethod, SigninDiscover};
use crate::wire::SignInFailure;

const MAX_ADDRESS_BYTES: usize = 512;
const MAX_VALUES: usize = 16;
const MAX_VALUE_BYTES: usize = 1024;

pub(super) struct Lockout {
    pub(super) task: AbortHandle,
    pub(super) until: Instant,
}

impl Drop for Lockout {
    fn drop(&mut self) {
        self.task.abort();
    }
}

pub(super) struct Challenge {
    pub(super) address: String,
    pub(super) server: Server,
    pub(super) signin: Option<ChallengeSignin>,
    pub(super) prompt: Option<StepPrompt>,
    pub(super) failure: Option<SignInFailure>,
    pub(super) lockout: Option<Lockout>,
    pub(super) auto: bool,
}

pub(super) enum Phase {
    Address,
    Resolving {
        address: String,
        domain: Option<String>,
    },
    Methods {
        address: String,
        server: Server,
        failure: Option<SignInFailure>,
    },
    Challenge(Box<Challenge>),
    Browser {
        address: String,
        server: Server,
        method: String,
        flow: SignInFlow,
        auto: bool,
        callback: Option<BrowserCallback>,
    },
    Provisioning {
        address: String,
        server: Server,
    },
    Failed {
        address: String,
        domain: Option<String>,
        failure: SignInFailure,
    },
}

struct Running {
    id: Id,
    abort: AbortHandle,
    reply: Reply,
}

pub(super) struct Flow {
    pub(super) phase: Phase,
    pub(super) browser: bool,
    running: Option<Running>,
}

pub(super) enum Outcome {
    Discovered(Result<Server, AuthError>),
    Stepped(Box<ChallengeSignin>, Result<ChallengeProgress, AuthError>),
    Opened(Result<Box<BrowserSignin>, AuthError>),
    Browsed(Result<Session, AuthError>),
}

#[derive(Clone, Copy)]
enum Move {
    Back,
    Cancel,
    Restart,
}

impl Flow {
    pub(super) fn new(browser: bool) -> Flow {
        Flow {
            phase: Phase::Address,
            browser,
            running: None,
        }
    }

    pub(super) fn busy(&self) -> bool {
        self.running.is_some()
            || matches!(&self.phase, Phase::Challenge(challenge) if challenge.lockout.is_some())
    }

    pub(super) fn locked_until(&self) -> Option<Instant> {
        match &self.phase {
            Phase::Challenge(challenge) => challenge.lockout.as_ref().map(|lockout| lockout.until),
            _ => None,
        }
    }

    pub(super) fn in_provisioning(&self) -> bool {
        matches!(self.phase, Phase::Provisioning { .. })
    }

    fn stop_running(&mut self) -> Option<Reply> {
        let running = self.running.take()?;
        running.abort.abort();
        Some(running.reply)
    }

    pub(super) fn take_reply(&mut self) -> Option<Reply> {
        self.running.take().map(|running| running.reply)
    }

    pub(super) fn is_running(&self, id: Id) -> bool {
        self.running
            .as_ref()
            .is_some_and(|running| running.id == id)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Route {
    Browser,
    Form,
}

pub(super) fn route(flow: SignInFlow, browser_available: bool) -> Route {
    match flow {
        SignInFlow::Challenge if !browser_available => Route::Form,
        SignInFlow::Challenge | SignInFlow::Browser => Route::Browser,
    }
}

pub(super) fn sole_method(server: &Server) -> Option<(String, SignInFlow)> {
    let mut usable =
        server
            .methods()
            .into_iter()
            .filter_map(|choice| match (choice.id, choice.availability) {
                (Some(id), Availability::Available(flow)) => Some((id, flow)),
                _ => None,
            });
    let first = usable.next()?;
    usable.next().is_none().then_some(first)
}

pub(super) fn methods(address: String, server: Server, failure: Option<SignInFailure>) -> Phase {
    Phase::Methods {
        address,
        server,
        failure,
    }
}

fn typed_domain(address: &ServerAddress) -> Option<String> {
    match address {
        ServerAddress::Origin(origin) => origin.host_str().map(str::to_owned),
        ServerAddress::Email { domain } => Some(domain.clone()),
    }
}

impl Actor {
    fn may_sign_in(&self) -> Result<(), ErrorCode> {
        if self.signin.busy() {
            return Err(ErrorCode::Busy);
        }
        if matches!(
            self.session,
            SessionState::None | SessionState::PersonalOnly
        ) {
            Ok(())
        } else {
            Err(ErrorCode::Refused)
        }
    }

    fn run_signin(&mut self, reply: Reply, task: impl Future<Output = Outcome> + Send + 'static) {
        let abort = self
            .work
            .spawn(async move { Work::SignIn(Box::new(task.await)) });
        self.signin.running = Some(Running {
            id: abort.id(),
            abort,
            reply,
        });
        self.refresh();
    }

    pub(super) fn discover(&mut self, args: SigninDiscover, reply: Reply) {
        if let Err(code) = self.may_sign_in() {
            return self.answer(reply, Err(code));
        }
        if args.address.len() > MAX_ADDRESS_BYTES {
            return self.answer(reply, Err(ErrorCode::InvalidArgument));
        }
        let address = args.address.trim().to_owned();
        let Ok(parsed) = ServerAddress::parse(&address) else {
            return self.answer(reply, Err(ErrorCode::InvalidArgument));
        };
        self.signin.phase = Phase::Resolving {
            address: address.clone(),
            domain: typed_domain(&parsed),
        };
        let auth = self.auth.clone();
        self.run_signin(reply, async move {
            Outcome::Discovered(auth.discover(&address).await)
        });
    }

    pub(super) fn choose_method(&mut self, args: SigninChooseMethod, reply: Reply) {
        if let Err(code) = self.may_sign_in() {
            return self.answer(reply, Err(code));
        }
        let Phase::Methods {
            address, server, ..
        } = &self.signin.phase
        else {
            return self.answer(reply, Err(ErrorCode::Refused));
        };
        let (address, server) = (address.clone(), server.clone());
        let availability = server
            .methods()
            .into_iter()
            .find(|choice| choice.id.as_deref() == Some(args.method_id.as_str()))
            .map(|choice| choice.availability);
        match availability {
            None => self.answer(reply, Err(ErrorCode::NotFound)),
            Some(Availability::NeedsNewerVersion) => self.answer(reply, Err(ErrorCode::Refused)),
            Some(Availability::Available(flow)) => {
                self.start_method(address, server, args.method_id, flow, false, reply);
            }
        }
    }

    pub(super) fn start_method(
        &mut self,
        address: String,
        server: Server,
        method: String,
        flow: SignInFlow,
        auto: bool,
        reply: Reply,
    ) {
        match route(flow, self.signin.browser) {
            Route::Form => self.start_form(address, server, &method, auto, reply),
            Route::Browser => {
                let auth = self.auth.clone();
                let opening = server.clone();
                let chosen = method.clone();
                self.signin.phase = Phase::Browser {
                    address,
                    server,
                    method,
                    flow,
                    auto,
                    callback: None,
                };
                self.run_signin(reply, async move {
                    Outcome::Opened(auth.browser(&opening, &chosen).await.map(Box::new))
                });
            }
        }
    }

    pub(super) fn start_form(
        &mut self,
        address: String,
        server: Server,
        method: &str,
        auto: bool,
        reply: Reply,
    ) {
        let mut signin = match self.auth.challenge(&server, method) {
            Ok(signin) => signin,
            Err(error) => {
                tracing::warn!(%error, "the challenge sign-in could not start");
                self.signin.phase = methods(address, server, Some(signin_failure(&error)));
                return self.answer(reply, Ok(Value::Null));
            }
        };
        self.signin.phase = Phase::Challenge(Box::new(Challenge {
            address,
            server,
            signin: None,
            prompt: None,
            failure: None,
            lockout: None,
            auto,
        }));
        self.run_signin(reply, async move {
            let progress = signin.begin().await;
            Outcome::Stepped(Box::new(signin), progress)
        });
    }

    pub(super) fn answer_step(&mut self, args: SigninAnswer, reply: Reply) {
        match self.take_step(args) {
            Ok((mut signin, inputs)) => self.run_signin(reply, async move {
                let progress = signin.answer(inputs).await;
                Outcome::Stepped(Box::new(signin), progress)
            }),
            Err(code) => self.answer(reply, Err(code)),
        }
    }

    fn take_step(
        &mut self,
        args: SigninAnswer,
    ) -> Result<(ChallengeSignin, BTreeMap<String, Secret>), ErrorCode> {
        self.may_sign_in()?;
        let Phase::Challenge(challenge) = &mut self.signin.phase else {
            return Err(ErrorCode::Refused);
        };
        let Some(prompt) = &challenge.prompt else {
            return Err(ErrorCode::Refused);
        };
        if prompt.step != args.step_id {
            return Err(ErrorCode::NotFound);
        }
        if args.values.len() > MAX_VALUES {
            return Err(ErrorCode::InvalidArgument);
        }
        let inputs: BTreeMap<String, Secret> = args
            .values
            .into_iter()
            .map(|(name, value)| (name, value.into_secret()))
            .collect();
        if inputs
            .values()
            .any(|value| value.expose().len() > MAX_VALUE_BYTES)
        {
            return Err(ErrorCode::InvalidArgument);
        }
        let signin = challenge.signin.take().ok_or(ErrorCode::Refused)?;
        challenge.failure = None;
        Ok((signin, inputs))
    }

    pub(super) fn browse(&mut self, reply: Reply, signin: Box<BrowserSignin>) {
        self.run_signin(
            reply,
            async move { Outcome::Browsed(signin.complete().await) },
        );
    }

    pub(super) fn browser_callback(&mut self, url: CallbackUrl, reply: Reply) {
        self.browser_result(reply, |callback| callback.deliver(url.0));
    }

    pub(super) fn browser_sheet_failed(&mut self, reply: Reply) {
        self.browser_result(reply, BrowserCallback::fail);
    }

    fn browser_result(
        &mut self,
        reply: Reply,
        hand_over: impl FnOnce(BrowserCallback) -> Result<(), AuthError>,
    ) {
        let Phase::Browser { callback, .. } = &mut self.signin.phase else {
            return self.answer(reply, Err(ErrorCode::Refused));
        };
        let Some(callback) = callback.take() else {
            return self.answer(reply, Err(ErrorCode::Refused));
        };
        let outcome = hand_over(callback).map(|()| Value::Null).map_err(|error| {
            tracing::warn!(%error, "a browser result came after the browser wait ended");
            ErrorCode::Refused
        });
        self.answer(reply, outcome);
    }

    pub(super) fn back(&mut self, reply: Reply) {
        self.navigate(Move::Back, reply);
    }

    pub(super) fn cancel(&mut self, reply: Reply) {
        self.navigate(Move::Cancel, reply);
    }

    pub(super) fn restart(&mut self, reply: Reply) {
        self.navigate(Move::Restart, reply);
    }

    fn navigate(&mut self, step: Move, reply: Reply) {
        if self.signin.in_provisioning() {
            return self.answer(reply, Err(ErrorCode::Refused));
        }
        let stopped = self.signin.stop_running();
        let phase = std::mem::replace(&mut self.signin.phase, Phase::Address);
        self.signin.phase = match (step, phase) {
            (Move::Restart, _) => Phase::Address,
            (Move::Back, Phase::Challenge(challenge)) if challenge.prompt.is_none() => {
                Phase::Address
            }
            (Move::Back | Move::Cancel, Phase::Challenge(challenge)) if challenge.auto => {
                Phase::Address
            }
            (Move::Back | Move::Cancel, Phase::Challenge(challenge)) => {
                methods(challenge.address, challenge.server, None)
            }
            (Move::Back | Move::Cancel, Phase::Browser { auto: true, .. }) => Phase::Address,
            (
                Move::Back | Move::Cancel,
                Phase::Browser {
                    address, server, ..
                },
            ) => methods(address, server, None),
            (Move::Back, _) | (Move::Cancel, Phase::Resolving { .. }) => Phase::Address,
            (Move::Cancel, phase) => phase,
        };
        self.refresh();
        if let Some(stopped) = stopped {
            let _ = stopped.send(Err(ErrorCode::Cancelled));
        }
        let _ = reply.send(Ok(Value::Null));
    }

    pub(super) fn skip(&mut self, reply: Reply) {
        if !matches!(
            self.session,
            SessionState::None | SessionState::PersonalOnly
        ) {
            return self.answer(reply, Err(ErrorCode::Refused));
        }
        let stopped = self.signin.stop_running();
        self.signin.phase = Phase::Address;
        self.session = SessionState::PersonalOnly;
        self.refresh();
        if let Some(stopped) = stopped {
            let _ = stopped.send(Err(ErrorCode::Cancelled));
        }
        let _ = reply.send(Ok(Value::Null));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_password_method_uses_the_browser_when_one_can_open_and_the_form_otherwise() {
        assert_eq!(route(SignInFlow::Challenge, true), Route::Browser);
        assert_eq!(route(SignInFlow::Challenge, false), Route::Form);
        assert_eq!(route(SignInFlow::Browser, true), Route::Browser);
        assert_eq!(route(SignInFlow::Browser, false), Route::Browser);
    }
}
