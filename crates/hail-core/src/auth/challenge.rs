use std::collections::BTreeMap;
use std::fmt;

use hail_proto::Secret;
use hail_proto::auth::{
    ChallengeField, ChallengeRequest, ChallengeResponse, ChallengeStep, FieldKind, OAuthErrorCode,
    StepError,
};
use hail_proto::discovery::{EndpointName, Flow};

use crate::auth::client::AuthClient;
use crate::auth::discovery::Server;
use crate::auth::error::AuthError;
use crate::auth::pkce::Pkce;
use crate::auth::session::Session;

const ENDPOINT: &str = "challenge";

#[derive(Debug, Clone, PartialEq)]
pub struct StepPrompt {
    pub step: String,
    pub fields: Vec<ChallengeField>,
    pub message: Option<String>,
    pub error: Option<StepError>,
}

#[derive(Debug)]
pub enum ChallengeProgress {
    Step(StepPrompt),
    SignedIn(Session),
    NeedsNewerVersion,
}

pub struct ChallengeSignin {
    client: AuthClient,
    server: Server,
    method: String,
    pkce: Pkce,
    auth_session: Option<Secret>,
    step: Option<ChallengeStep>,
    finished: bool,
}

impl fmt::Debug for ChallengeSignin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChallengeSignin")
            .field("issuer", self.server.issuer())
            .field("method", &self.method)
            .field("step", &self.step.as_ref().map(|step| step.step.as_str()))
            .field("finished", &self.finished)
            .finish_non_exhaustive()
    }
}

fn is_transient(error: &AuthError) -> bool {
    matches!(
        error,
        AuthError::Transport { .. }
            | AuthError::OAuth {
                code: OAuthErrorCode::TemporarilyUnavailable,
                ..
            }
    )
}

fn check_inputs(step: &ChallengeStep, inputs: &BTreeMap<String, Secret>) -> Result<(), AuthError> {
    if let Some(name) = inputs
        .keys()
        .find(|name| !step.fields.iter().any(|field| &field.name == *name))
    {
        return Err(AuthError::InvalidInput(name.clone()));
    }
    for field in &step.fields {
        let value = inputs
            .get(&field.name)
            .map(Secret::expose)
            .filter(|value| !value.is_empty());
        let invalid = match (value, &field.kind, &field.options) {
            (None, _, _) => field.required,
            (Some(value), FieldKind::Choice, Some(options)) => {
                !options.iter().any(|option| option.value == value)
            }
            (Some(_), _, _) => false,
        };
        if invalid {
            return Err(AuthError::InvalidInput(field.name.clone()));
        }
    }
    Ok(())
}

impl ChallengeSignin {
    pub(crate) fn new(
        client: AuthClient,
        server: &Server,
        method_id: &str,
    ) -> Result<ChallengeSignin, AuthError> {
        let method = server.method(method_id)?;
        if method.flow != Flow::Challenge {
            return Err(AuthError::WrongFlow);
        }
        Ok(ChallengeSignin {
            client,
            server: server.clone(),
            method: method.id.clone(),
            pkce: Pkce::generate()?,
            auth_session: None,
            step: None,
            finished: false,
        })
    }

    pub async fn begin(&mut self) -> Result<ChallengeProgress, AuthError> {
        if self.finished || self.auth_session.is_some() {
            return Err(AuthError::Finished);
        }
        let device_id = self.client.device_id(self.server.issuer()).await?;
        let request = ChallengeRequest::first(
            self.client.client_id().clone(),
            self.method.clone(),
            self.pkce.challenge(),
            device_id.map(|id| id.expose().to_owned()),
            BTreeMap::new(),
        )
        .map_err(|_| AuthError::Unencodable)?;
        self.send(request).await
    }

    pub async fn answer(
        &mut self,
        inputs: BTreeMap<String, Secret>,
    ) -> Result<ChallengeProgress, AuthError> {
        let (Some(session), Some(step), false) = (&self.auth_session, &self.step, self.finished)
        else {
            return Err(AuthError::Finished);
        };
        check_inputs(step, &inputs)?;
        let request = ChallengeRequest::subsequent(
            self.client.client_id().clone(),
            self.method.clone(),
            session.clone(),
            inputs,
        )
        .map_err(|_| AuthError::Unencodable)?;
        self.send(request).await
    }

    pub fn cancel(&mut self) {
        self.finished = true;
        self.auth_session = None;
        self.step = None;
    }

    async fn send(&mut self, request: ChallengeRequest) -> Result<ChallengeProgress, AuthError> {
        let form = AuthClient::encode(&request)?;
        drop(request);
        let url = self.server.endpoint(EndpointName::Challenge)?;
        let response = self
            .client
            .http()
            .post_form(&url, ENDPOINT, form)
            .await
            .and_then(|reply| reply.oauth::<ChallengeResponse>(ENDPOINT));
        let response = match response {
            Ok(response) => response,
            Err(error) => {
                if !is_transient(&error) {
                    self.cancel();
                }
                return Err(error);
            }
        };
        match response {
            ChallengeResponse::Step(step) if step.needs_newer_client() => {
                self.cancel();
                Ok(ChallengeProgress::NeedsNewerVersion)
            }
            ChallengeResponse::Step(step) => {
                let prompt = StepPrompt {
                    step: step.step.clone(),
                    fields: step.fields.clone(),
                    message: step.message.clone(),
                    error: step.error.clone(),
                };
                self.auth_session = Some(step.auth_session.clone());
                self.step = Some(step);
                Ok(ChallengeProgress::Step(prompt))
            }
            ChallengeResponse::Code(code) => {
                self.cancel();
                let session = self
                    .client
                    .exchange(&self.server, code.authorization_code, &self.pkce, None)
                    .await?;
                Ok(ChallengeProgress::SignedIn(session))
            }
            ChallengeResponse::Unsupported => {
                self.cancel();
                Ok(ChallengeProgress::NeedsNewerVersion)
            }
        }
    }
}
