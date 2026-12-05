use std::collections::BTreeMap;
use std::net::IpAddr;

use hail_proto::Secret;
use hail_proto::auth::ClientId;
use uuid::Uuid;

use super::flow::{Opening, Progress};
use super::{
    RequestProblem, SigninError, SigninService, StepFailure, StepResult, StepSpec, has_control,
    is_method_id, session,
};
use crate::store::StoreError;
use crate::store::signin_sessions::{self, BrowserBinding};

#[derive(Debug, Clone, Copy)]
pub struct HostedRequest<'a> {
    pub client_id: &'a ClientId,
    pub method: &'a str,
    pub code_challenge: &'a str,
    pub device_id: Option<&'a str>,
    pub redirect_uri: &'a str,
    pub state: &'a str,
}

#[derive(Debug)]
pub struct HostedForm {
    pub auth_session: Secret,
    pub csrf_token: Secret,
    pub step: &'static StepSpec,
    pub failure: Option<StepFailure>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostedTarget {
    pub client_id: ClientId,
    pub redirect_uri: String,
    pub state: String,
}

#[derive(Debug)]
pub enum HostedStart {
    Form(HostedForm),
    Refused(RequestProblem),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    Denied,
    Ended,
    Problem(RequestProblem),
}

#[derive(Debug)]
pub enum HostedAnswer {
    Form { form: HostedForm, failed: bool },
    Busy(HostedForm),
    Code(Secret),
    Refused(Refusal),
    Failed(SigninError),
}

#[derive(Debug)]
pub enum HostedOutcome {
    UnknownSession,
    Forged,
    Answered {
        target: HostedTarget,
        answer: HostedAnswer,
    },
}

impl SigninService {
    pub async fn begin_hosted(
        &self,
        request: &HostedRequest<'_>,
    ) -> Result<HostedStart, SigninError> {
        let scope = match self.inner.tokens.scope().await {
            Ok(scope) => scope,
            Err(StoreError::NoOrganisation) => {
                return Ok(HostedStart::Refused(RequestProblem::Method));
            }
            Err(error) => return Err(error.into()),
        };
        if !is_method_id(request.method) {
            return Ok(HostedStart::Refused(RequestProblem::Method));
        }
        if request.device_id.is_some_and(has_control) {
            return Ok(HostedStart::Refused(RequestProblem::Input));
        }
        let (csrf_token, csrf_hash) = session::generate().ok_or(SigninError::Random)?;
        let opening = Opening {
            client_id: request.client_id,
            method: request.method,
            code_challenge: Some(request.code_challenge),
            device_id: request
                .device_id
                .filter(|_| request.client_id.has_device())
                .and_then(|id| Uuid::try_parse(id).ok()),
            browser: Some(BrowserBinding {
                redirect_uri: request.redirect_uri.to_owned(),
                state: request.state.to_owned(),
                csrf_hash,
            }),
        };
        let now = self.inner.tokens.now();
        Ok(match self.open(&scope, now, opening).await? {
            Ok((auth_session, step)) => HostedStart::Form(HostedForm {
                auth_session,
                csrf_token,
                step,
                failure: None,
            }),
            Err(problem) => HostedStart::Refused(problem),
        })
    }

    pub async fn continue_hosted(
        &self,
        client_id: &ClientId,
        auth_session: &Secret,
        csrf_token: Option<&Secret>,
        inputs: &BTreeMap<String, Secret>,
        client_address: Option<IpAddr>,
    ) -> Result<HostedOutcome, SigninError> {
        if !session::is_well_formed(auth_session.expose()) {
            return Ok(HostedOutcome::UnknownSession);
        }
        let scope = match self.inner.tokens.scope().await {
            Ok(scope) => scope,
            Err(StoreError::NoOrganisation) => return Ok(HostedOutcome::UnknownSession),
            Err(error) => return Err(error.into()),
        };
        let now = self.inner.tokens.now();
        let hash = session::hash(auth_session.expose());
        let Some(found) = signin_sessions::find_by_hash(self.pool(), &scope, &hash).await? else {
            return Ok(HostedOutcome::UnknownSession);
        };
        let (Some(redirect_uri), Some(state)) = (found.redirect_uri.clone(), found.state.clone())
        else {
            return Ok(HostedOutcome::UnknownSession);
        };
        if !found.is_active(now) || found.client_id != client_id.as_str() {
            return Ok(HostedOutcome::UnknownSession);
        }
        let Some(presented) = csrf_token.filter(|token| session::is_well_formed(token.expose()))
        else {
            return Ok(HostedOutcome::Forged);
        };
        let (next_token, next_hash) = session::generate().ok_or(SigninError::Random)?;
        let rotated = signin_sessions::rotate_csrf(
            self.pool(),
            &scope,
            found.id,
            &session::hash(presented.expose()),
            &next_hash,
            now,
        )
        .await?;
        if !rotated {
            return Ok(HostedOutcome::Forged);
        }
        let target = HostedTarget {
            client_id: client_id.clone(),
            redirect_uri,
            state,
        };
        let form = |step, failure| HostedForm {
            auth_session: auth_session.clone(),
            csrf_token: next_token,
            step,
            failure,
        };
        let progress = self
            .run_step(&scope, now, &found, inputs, client_address)
            .await;
        let answer = match progress {
            Err(error) => HostedAnswer::Failed(error),
            Ok(Progress::Step { current, result }) => match result {
                StepResult::Prompt { step, failure } => HostedAnswer::Form {
                    failed: failure.is_some(),
                    form: form(step, failure),
                },
                StepResult::Busy => HostedAnswer::Busy(form(current, None)),
                StepResult::Code(code) => HostedAnswer::Code(code),
                StepResult::Denied => HostedAnswer::Refused(Refusal::Denied),
                StepResult::Ended => HostedAnswer::Refused(Refusal::Ended),
            },
            Ok(Progress::Problem(problem)) => HostedAnswer::Refused(Refusal::Problem(problem)),
            Ok(Progress::Lost) => HostedAnswer::Refused(Refusal::Ended),
        };
        Ok(HostedOutcome::Answered { target, answer })
    }
}
