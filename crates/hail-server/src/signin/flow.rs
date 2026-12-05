use std::collections::BTreeMap;
use std::net::IpAddr;

use hail_proto::Secret;
use hail_proto::auth::ClientId;
use time::OffsetDateTime;
use uuid::Uuid;

use super::{
    InputKind, NetworkGroup, RequestProblem, SESSION_TTL, SigninError, SigninService, StepAttempt,
    StepResult, StepSpec, has_control, session,
};
use crate::store::OrgScope;
use crate::store::signin_sessions::{self, BrowserBinding, NewSigninSession, SigninSession};
use crate::tokens::codes;

pub(super) struct Opening<'a> {
    pub(super) client_id: &'a ClientId,
    pub(super) method: &'a str,
    pub(super) code_challenge: Option<&'a str>,
    pub(super) device_id: Option<Uuid>,
    pub(super) browser: Option<BrowserBinding>,
}

pub(super) enum Progress {
    Step {
        current: &'static StepSpec,
        result: StepResult,
    },
    Problem(RequestProblem),
    Lost,
}

impl SigninService {
    pub(super) async fn open(
        &self,
        scope: &OrgScope,
        now: OffsetDateTime,
        opening: Opening<'_>,
    ) -> Result<Result<(Secret, &'static StepSpec), RequestProblem>, SigninError> {
        let Some(challenge) = opening
            .code_challenge
            .filter(|challenge| codes::is_s256_challenge(challenge))
        else {
            return Ok(Err(RequestProblem::Challenge));
        };
        let Some((method, plugin)) = self.method(scope, opening.method).await? else {
            return Ok(Err(RequestProblem::Method));
        };
        let Some(first) = plugin.steps().first() else {
            return Ok(Err(RequestProblem::Method));
        };
        let (token, hash) = session::generate().ok_or(SigninError::Random)?;
        signin_sessions::insert(
            self.pool(),
            scope,
            &NewSigninSession {
                hash,
                method_id: method.id,
                step: first.id.to_owned(),
                client_id: opening.client_id.as_str().to_owned(),
                code_challenge: challenge.to_owned(),
                device_id: opening.device_id,
                browser: opening.browser,
                created_at: now,
                expires_at: now + SESSION_TTL,
            },
        )
        .await?;
        Ok(Ok((token, first)))
    }

    pub(super) async fn run_step(
        &self,
        scope: &OrgScope,
        now: OffsetDateTime,
        session: &SigninSession,
        inputs: &BTreeMap<String, Secret>,
        client_address: Option<IpAddr>,
    ) -> Result<Progress, SigninError> {
        let Some((_, plugin)) = self.method(scope, &session.method_id).await? else {
            signin_sessions::finish(self.pool(), scope, session.id, now).await?;
            return Ok(Progress::Problem(RequestProblem::Method));
        };
        let steps = plugin.steps();
        let Some(current) = steps.iter().find(|step| step.id == session.step) else {
            signin_sessions::finish(self.pool(), scope, session.id, now).await?;
            return Ok(Progress::Lost);
        };
        let malformed = current.fields.iter().any(|field| {
            field.kind == InputKind::Secret
                && inputs
                    .get(field.name)
                    .is_some_and(|value| has_control(value.expose()))
        });
        if malformed {
            signin_sessions::finish(self.pool(), scope, session.id, now).await?;
            return Ok(Progress::Problem(RequestProblem::Input));
        }
        let Some(_flight) = self.claim(session.id) else {
            return Ok(Progress::Step {
                current,
                result: StepResult::Prompt {
                    step: current,
                    failure: None,
                },
            });
        };
        let key = self.failure_key(scope).await?;
        let attempt = StepAttempt {
            service: self,
            scope,
            now,
            session,
            steps,
            inputs,
            client_address,
            network: NetworkGroup::of(client_address),
            key,
        };
        let result = plugin.challenge(attempt).await?;
        Ok(Progress::Step { current, result })
    }
}
