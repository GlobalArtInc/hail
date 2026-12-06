use std::net::IpAddr;

use axum::http::request::Parts;
use axum::response::Response;
use serde_json::{Map, Value, json};

use super::AdminState;
use super::audit_log::Actor;
use super::guard::AdminContext;
use super::idempotency::Earlier;
use super::problem::{Problem, RequestId};
use crate::http::PeerAddr;
use crate::oauth::rate_limit;
use crate::store::audit::{AuditActor, NewAuditEvent};
use crate::store::{OrgScope, StoreError};

pub const CHANGED: &str = "changed";

pub enum Refusal {
    Problem(Problem<'static>),
    Store(&'static str, StoreError),
    Earlier(Earlier),
}

pub type Outcome = Result<Response, Refusal>;

pub trait Doing<T> {
    fn doing(self, what: &'static str) -> Result<T, Refusal>;
}

impl<T> Doing<T> for Result<T, StoreError> {
    fn doing(self, what: &'static str) -> Result<T, Refusal> {
        self.map_err(|error| Refusal::Store(what, error))
    }
}

impl<T> Doing<T> for Result<T, sqlx::Error> {
    fn doing(self, what: &'static str) -> Result<T, Refusal> {
        self.map_err(|error| Refusal::Store(what, StoreError::from(error)))
    }
}

impl From<Problem<'static>> for Refusal {
    fn from(problem: Problem<'static>) -> Refusal {
        Refusal::Problem(problem)
    }
}

#[derive(Clone)]
pub struct Call {
    pub state: AdminState,
    pub request_id: RequestId,
    pub context: AdminContext,
    pub client: Option<IpAddr>,
}

impl Call {
    pub fn new(
        state: AdminState,
        request_id: RequestId,
        context: AdminContext,
        parts: &Parts,
    ) -> Call {
        let peer = parts.extensions.get::<PeerAddr>().map(|peer| peer.0.ip());
        let client = rate_limit::client_ip(peer, &parts.headers, &state.services.trusted_proxies);
        Call {
            state,
            request_id,
            context,
            client,
        }
    }

    pub fn scope(&self) -> &OrgScope {
        &self.context.scope
    }

    pub fn actor(&self) -> Actor {
        Actor {
            user_id: self.context.user_id,
            request_id: self.request_id,
            address: self.client,
        }
    }

    pub fn event(
        &self,
        action: &str,
        target: String,
        diff: Vec<Value>,
        params: Map<String, Value>,
    ) -> NewAuditEvent {
        let mut details = self.actor().context();
        details.insert("diff".to_owned(), Value::Array(diff));
        details.insert("params".to_owned(), Value::Object(params));
        NewAuditEvent {
            actor: AuditActor::User(self.context.user_id).to_string(),
            action: action.to_owned(),
            target: Some(target),
            details: Value::Object(details),
        }
    }

    pub fn failed(&self, error: &StoreError, doing: &'static str) -> Response {
        let request_id = self.request_id;
        tracing::error!(%error, %request_id, doing, "an admin change failed");
        Problem::store(error).respond(request_id)
    }

    pub fn refuse(&self, problem: Problem<'_>) -> Response {
        problem.respond(self.request_id)
    }

    pub fn finish(&self, outcome: Outcome) -> Response {
        match outcome {
            Ok(response) => response,
            Err(Refusal::Problem(problem)) => problem.respond(self.request_id),
            Err(Refusal::Store(doing, error)) => self.failed(&error, doing),
            Err(Refusal::Earlier(earlier)) => earlier.respond(self.request_id),
        }
    }
}

pub fn diff(before: &Map<String, Value>, after: &Map<String, Value>) -> Vec<Value> {
    let mut names: Vec<&String> = before.keys().chain(after.keys()).collect();
    names.sort();
    names.dedup();
    names
        .into_iter()
        .filter_map(|name| {
            let old = before.get(name).cloned().unwrap_or(Value::Null);
            let new = after.get(name).cloned().unwrap_or(Value::Null);
            (old != new).then(|| json!({"field": name, "before": old, "after": new}))
        })
        .collect()
}

pub fn secret_changed(field: &str) -> Value {
    json!({"field": field, "before": Value::Null, "after": CHANGED})
}

pub fn params<const N: usize>(pairs: [(&str, &str); N]) -> Map<String, Value> {
    pairs
        .into_iter()
        .map(|(name, value)| (name.to_owned(), Value::String(value.to_owned())))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_diff_lists_changed_fields_only_in_name_order() {
        let before = json!({"label": "A", "port": 5060, "rport": true});
        let after = json!({"label": "B", "port": 5060, "transport": "tls", "rport": true});
        let rows = diff(before.as_object().unwrap(), after.as_object().unwrap());
        assert_eq!(
            rows,
            vec![
                json!({"field": "label", "before": "A", "after": "B"}),
                json!({"field": "transport", "before": null, "after": "tls"}),
            ]
        );
        assert_eq!(
            secret_changed("password"),
            json!({"field": "password", "before": null, "after": "changed"})
        );
    }
}
