use std::future::Future;
use std::time::Duration;

use hail_core::auth::{
    AuthError, BrowserSignin, ChallengeProgress, ChallengeSignin, Server, Session, SignInFlow,
};
use hail_proto::auth::OAuthErrorCode;
use hail_proto::discovery::Issuer;
use serde_json::Value;
use tokio::sync::oneshot;
use tokio::task::Id;
use tokio::time::Instant;

use super::signin::{Challenge, Lockout, Outcome, Phase, methods, sole_method};
use super::signin_view::{browser_url_allowed, discovery_failure, signin_failure};
use super::{Actor, Reply, SessionState, Work};
use crate::error::ErrorCode;
use crate::session;
use crate::wire::SignInFailure;

const DEFAULT_RETRY: Duration = Duration::from_secs(10);
pub(super) const MAX_RETRY_SECS: u32 = 300;
const MAX_RETRY: Duration = Duration::from_secs(MAX_RETRY_SECS as u64);

enum Next {
    Now(Result<Value, ErrorCode>),
    Remember(Issuer),
    Browse(Box<BrowserSignin>),
    Form {
        address: String,
        server: Server,
        method: String,
        auto: bool,
    },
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

impl Actor {
    pub(super) fn signin_done(&mut self, id: Id, outcome: Outcome) {
        if !self.signin.is_running(id) {
            self.discard(outcome);
            return;
        }
        let Some(reply) = self.signin.take_reply() else {
            return;
        };
        match self.advance(outcome) {
            Next::Browse(signin) => self.browse(reply, signin),
            Next::Form {
                address,
                server,
                method,
                auto,
            } => self.start_form(address, server, &method, auto, reply),
            Next::Now(result) => {
                self.refresh();
                let _ = reply.send(result);
            }
            Next::Remember(issuer) => {
                self.refresh();
                let settings = self.core.settings();
                let stored = issuer.clone();
                self.keep_session(reply, issuer, async move {
                    session::remember(&settings, &stored).await
                });
            }
        }
    }

    pub(super) fn keep_session(
        &mut self,
        reply: Reply,
        issuer: Issuer,
        remembered: impl Future<Output = Result<(), ()>> + Send + 'static,
    ) {
        self.queue(Some(reply), async move {
            match remembered.await {
                Ok(()) => Work::Answer(Ok(Value::Null)),
                Err(()) => Work::Unremembered(issuer),
            }
        });
    }

    pub(super) fn unremembered(&mut self, id: Id, issuer: &Issuer) {
        if matches!(&self.session, SessionState::SignedIn { issuer: running, .. } if running == issuer)
        {
            tracing::warn!("the new session could not be stored; it is signed out");
            let (ended, _) = oneshot::channel();
            self.sign_out(ended);
        }
        self.refresh();
        if let Some(reply) = self.pending.remove(&id) {
            let _ = reply.send(Err(ErrorCode::Failed));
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
                .is_some_and(|lockout| lockout.task.id() == id)
        {
            challenge.lockout = None;
        }
        self.refresh();
    }

    fn advance(&mut self, outcome: Outcome) -> Next {
        let phase = std::mem::replace(&mut self.signin.phase, Phase::Address);
        match (phase, outcome) {
            (Phase::Resolving { address, .. }, Outcome::Discovered(Ok(server))) => {
                match sole_method(&server) {
                    Some((method, flow)) => {
                        let (detached, _) = oneshot::channel();
                        self.start_method(address, server, method, flow, true, detached);
                    }
                    None => self.signin.phase = methods(address, server, None),
                }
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
            (
                Phase::Browser {
                    address,
                    server,
                    method,
                    flow,
                    auto,
                    ..
                },
                Outcome::Opened(Ok(mut signin)),
            ) => {
                if !browser_url_allowed(signin.authorize_url(), server.issuer()) {
                    return self.browser_failed(address, server, &AuthError::InsecureUrl);
                }
                let callback = signin.take_callback();
                self.signin.phase = Phase::Browser {
                    address,
                    server,
                    method,
                    flow,
                    auto,
                    callback,
                };
                Next::Browse(signin)
            }
            (
                Phase::Browser {
                    address, server, ..
                },
                Outcome::Opened(Err(error)),
            ) => self.browser_failed(address, server, &error),
            (
                Phase::Browser {
                    address, server, ..
                },
                Outcome::Browsed(Ok(session)),
            ) => self.signed_in(address, server, session),
            (
                Phase::Browser {
                    address,
                    server,
                    method,
                    flow: SignInFlow::Challenge,
                    auto,
                    ..
                },
                Outcome::Browsed(Err(error @ AuthError::Browser(_))),
            ) => {
                tracing::info!(%error, "the browser did not open; the sign-in form is used");
                Next::Form {
                    address,
                    server,
                    method,
                    auto,
                }
            }
            (
                Phase::Browser {
                    address, server, ..
                },
                Outcome::Browsed(Err(error)),
            ) => self.browser_failed(address, server, &error),
            (phase, outcome) => {
                tracing::error!("a sign-in step finished in another phase");
                self.signin.phase = phase;
                self.discard(outcome);
                Next::Now(Err(ErrorCode::Failed))
            }
        }
    }

    fn browser_failed(&mut self, address: String, server: Server, error: &AuthError) -> Next {
        tracing::info!(%error, "the browser sign-in did not finish");
        self.signin.phase = methods(address, server, Some(signin_failure(error)));
        Next::Now(Ok(Value::Null))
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
        let until = Instant::now() + retry_after.unwrap_or(DEFAULT_RETRY).min(MAX_RETRY);
        let task = self.work.spawn(async move {
            tokio::time::sleep_until(until).await;
            Work::Unlocked
        });
        Lockout { task, until }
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
            Outcome::Discovered(_) | Outcome::Opened(_) | Outcome::Browsed(Err(_)) => {}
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
