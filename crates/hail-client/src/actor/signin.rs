use std::collections::BTreeMap;
use std::future::Future;
use std::time::Duration;

use hail_core::auth::{
    AuthClient, AuthError, Availability, ChallengeProgress, ChallengeSignin, Server, ServerAddress,
    Session, SignInFlow, StepPrompt,
};
use hail_proto::Secret;
use hail_proto::auth::OAuthErrorCode;
use hail_proto::discovery::Issuer;
use serde_json::Value;
use tokio::task::{AbortHandle, Id};

use super::signin_view::{browser_url_allowed, discovery_failure, signin_failure};
use super::{Actor, Reply, SessionState, Work};
use crate::error::ErrorCode;
use crate::request::{SigninAnswer, SigninChooseMethod, SigninDiscover};
use crate::session;
use crate::wire::SignInFailure;

const MAX_ADDRESS_BYTES: usize = 512;
const MAX_VALUES: usize = 16;
const MAX_VALUE_BYTES: usize = 1024;
const DEFAULT_RETRY: Duration = Duration::from_secs(10);
const MAX_RETRY: Duration = Duration::from_secs(300);

pub(super) struct Lockout(AbortHandle);

impl Drop for Lockout {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub(super) struct Challenge {
    pub(super) address: String,
    pub(super) server: Server,
    signin: Option<ChallengeSignin>,
    pub(super) prompt: Option<StepPrompt>,
    pub(super) failure: Option<SignInFailure>,
    lockout: Option<Lockout>,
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
    running: Option<Running>,
}

pub(super) enum Outcome {
    Discovered(Result<Server, AuthError>),
    Stepped(Box<ChallengeSignin>, Result<ChallengeProgress, AuthError>),
    Browsed(Result<Session, AuthError>),
}

enum Next {
    Now(Result<Value, ErrorCode>),
    Remember(Issuer),
}

#[derive(Clone, Copy)]
enum Move {
    Back,
    Cancel,
    Restart,
}

impl Flow {
    pub(super) fn new() -> Flow {
        Flow {
            phase: Phase::Address,
            running: None,
        }
    }

    pub(super) fn busy(&self) -> bool {
        self.running.is_some()
            || matches!(&self.phase, Phase::Challenge(challenge) if challenge.lockout.is_some())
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

fn methods(address: String, server: Server, failure: Option<SignInFailure>) -> Phase {
    Phase::Methods {
        address,
        server,
        failure,
    }
}

fn transient(error: &AuthError) -> bool {
    matches!(
        error,
        AuthError::Transport { .. }
            | AuthError::OAuth {
                code: OAuthErrorCode::TemporarilyUnavailable,
                ..
            }
    )
}

fn typed_domain(address: &ServerAddress) -> Option<String> {
    match address {
        ServerAddress::Origin(origin) => origin.host_str().map(str::to_owned),
        ServerAddress::Email { domain } => Some(domain.clone()),
    }
}

async fn browse(auth: AuthClient, server: Server, method: String) -> Result<Session, AuthError> {
    let signin = auth.browser(&server, &method).await?;
    if !browser_url_allowed(signin.authorize_url(), server.issuer()) {
        return Err(AuthError::InsecureUrl);
    }
    signin.complete().await
}

impl Actor {
    fn may_sign_in(&self) -> Result<(), ErrorCode> {
        if self.signin.running.is_some() {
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
        let address = args.address.trim().to_owned();
        let parsed = match ServerAddress::parse(&address) {
            Ok(parsed) if args.address.len() <= MAX_ADDRESS_BYTES => parsed,
            _ => return self.answer(reply, Err(ErrorCode::InvalidArgument)),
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
            Some(Availability::Available(SignInFlow::Challenge)) => {
                let mut signin = match self.auth.challenge(&server, &args.method_id) {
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
                }));
                self.run_signin(reply, async move {
                    let progress = signin.begin().await;
                    Outcome::Stepped(Box::new(signin), progress)
                });
            }
            Some(Availability::Available(SignInFlow::Browser)) => {
                self.signin.phase = Phase::Browser {
                    address,
                    server: server.clone(),
                };
                let auth = self.auth.clone();
                let method = args.method_id;
                self.run_signin(reply, async move {
                    Outcome::Browsed(browse(auth, server, method).await)
                });
            }
        }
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
        if challenge.lockout.is_some() {
            return Err(ErrorCode::Busy);
        }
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
            (Move::Back | Move::Cancel, Phase::Challenge(challenge)) => {
                methods(challenge.address, challenge.server, None)
            }
            (Move::Back | Move::Cancel, Phase::Browser { address, server }) => {
                methods(address, server, None)
            }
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

    pub(super) fn signin_done(&mut self, id: Id, outcome: Outcome) {
        if !self.signin.is_running(id) {
            self.discard(outcome);
            return;
        }
        let Some(reply) = self.signin.take_reply() else {
            return;
        };
        let next = self.advance(outcome);
        self.refresh();
        match next {
            Next::Now(result) => {
                let _ = reply.send(result);
            }
            Next::Remember(issuer) => {
                let settings = self.core.settings();
                self.spawn_bound(reply, async move {
                    session::remember(&settings, &issuer).await;
                    Ok(Value::Null)
                });
            }
        }
    }

    pub(super) fn signin_lost(&mut self, id: Id) {
        if !self.signin.is_running(id) {
            return;
        }
        if let Some(reply) = self.signin.take_reply() {
            self.signin.phase = Phase::Address;
            self.refresh();
            let _ = reply.send(Err(ErrorCode::Failed));
        }
    }

    pub(super) fn unlocked(&mut self, id: Id) {
        if let Phase::Challenge(challenge) = &mut self.signin.phase
            && challenge
                .lockout
                .as_ref()
                .is_some_and(|lockout| lockout.0.id() == id)
        {
            challenge.lockout = None;
        }
        self.refresh();
    }

    fn advance(&mut self, outcome: Outcome) -> Next {
        let phase = std::mem::replace(&mut self.signin.phase, Phase::Address);
        match (phase, outcome) {
            (Phase::Resolving { address, .. }, Outcome::Discovered(Ok(server))) => {
                self.signin.phase = methods(address, server, None);
                Next::Now(Ok(Value::Null))
            }
            (Phase::Resolving { address, domain }, Outcome::Discovered(Err(error))) => {
                tracing::info!(%error, "the server could not be discovered");
                self.signin.phase = Phase::Failed {
                    address,
                    domain,
                    failure: discovery_failure(&error),
                };
                Next::Now(Ok(Value::Null))
            }
            (Phase::Challenge(challenge), Outcome::Stepped(signin, progress)) => {
                self.stepped(challenge, *signin, progress)
            }
            (Phase::Browser { address, server }, Outcome::Browsed(Ok(session))) => {
                self.signed_in(address, server, session)
            }
            (Phase::Browser { address, server }, Outcome::Browsed(Err(error))) => {
                tracing::info!(%error, "the browser sign-in did not finish");
                self.signin.phase = methods(address, server, Some(signin_failure(&error)));
                Next::Now(Ok(Value::Null))
            }
            (phase, outcome) => {
                tracing::error!("a sign-in step finished in another phase");
                self.signin.phase = phase;
                self.discard(outcome);
                Next::Now(Err(ErrorCode::Failed))
            }
        }
    }

    fn stepped(
        &mut self,
        mut challenge: Box<Challenge>,
        signin: ChallengeSignin,
        progress: Result<ChallengeProgress, AuthError>,
    ) -> Next {
        let answered = challenge.prompt.is_some();
        match progress {
            Ok(ChallengeProgress::Step(prompt)) => {
                challenge.signin = Some(signin);
                challenge.prompt = Some(prompt);
                challenge.failure = None;
                self.signin.phase = Phase::Challenge(challenge);
                Next::Now(Ok(Value::Null))
            }
            Ok(ChallengeProgress::SignedIn(session)) => {
                self.signed_in(challenge.address, challenge.server, session)
            }
            Ok(ChallengeProgress::NeedsNewerVersion) => {
                self.signin.phase = methods(
                    challenge.address,
                    challenge.server,
                    Some(SignInFailure::NeedsUpdate),
                );
                Next::Now(Ok(Value::Null))
            }
            Err(AuthError::InvalidInput(_)) if answered => {
                challenge.signin = Some(signin);
                self.signin.phase = Phase::Challenge(challenge);
                Next::Now(Err(ErrorCode::InvalidArgument))
            }
            Err(error) if answered && transient(&error) => {
                tracing::info!(%error, "the sign-in step was not answered");
                challenge.signin = Some(signin);
                challenge.failure = Some(signin_failure(&error));
                if let AuthError::OAuth { retry_after, .. } = &error {
                    challenge.lockout = Some(self.lock_for(*retry_after));
                }
                self.signin.phase = Phase::Challenge(challenge);
                Next::Now(Ok(Value::Null))
            }
            Err(error) => {
                tracing::info!(%error, "the challenge sign-in ended");
                self.signin.phase = methods(
                    challenge.address,
                    challenge.server,
                    Some(signin_failure(&error)),
                );
                Next::Now(Ok(Value::Null))
            }
        }
    }

    fn lock_for(&mut self, retry_after: Option<Duration>) -> Lockout {
        let wait = retry_after.unwrap_or(DEFAULT_RETRY).min(MAX_RETRY);
        Lockout(self.work.spawn(async move {
            tokio::time::sleep(wait).await;
            Work::Unlocked
        }))
    }

    fn signed_in(&mut self, address: String, server: Server, session: Session) -> Next {
        match self.attach(session.clone(), &server) {
            Ok(()) => {
                tracing::info!("signed in; provisioning starts");
                let issuer = server.issuer().clone();
                self.signin.phase = Phase::Provisioning { address, server };
                Next::Remember(issuer)
            }
            Err(error) => {
                tracing::warn!(%error, "provisioning did not start after the sign-in");
                self.end_session(session);
                self.signin.phase = methods(address, server, Some(SignInFailure::Unavailable));
                Next::Now(Ok(Value::Null))
            }
        }
    }

    pub(super) fn discard(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::Stepped(_, Ok(ChallengeProgress::SignedIn(session)))
            | Outcome::Browsed(Ok(session)) => {
                if matches!(
                    self.session,
                    SessionState::None | SessionState::PersonalOnly
                ) {
                    tracing::info!("a cancelled sign-in finished; its session is signed out");
                    self.end_session(session);
                } else {
                    tracing::warn!(
                        "a cancelled sign-in finished while a session runs; its session is left to expire"
                    );
                }
            }
            Outcome::Stepped(mut signin, _) => signin.cancel(),
            Outcome::Discovered(_) | Outcome::Browsed(Err(_)) => {}
        }
    }

    fn end_session(&mut self, session: Session) {
        self.work.spawn(async move {
            if let Err(error) = session.sign_out().await {
                tracing::warn!(%error, "an abandoned session could not be signed out");
            }
            Work::Ended
        });
    }
}
