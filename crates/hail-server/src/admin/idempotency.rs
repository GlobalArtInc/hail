use axum::http::{HeaderValue, StatusCode};
use axum::response::Response;
use hail_proto::admin::IDEMPOTENCY_REPLAYED;
use hail_proto::schema::canonicalize;
use serde_json::Value;
use sqlx::PgConnection;
use subtle::ConstantTimeEq;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use super::guard::AdminContext;
use super::problem::{Problem, RequestId};
use super::request::{self, Rejection, reject};
use crate::signin::FailureKey;
use crate::store::idempotency::{self, RequestKey, StoredResponse};
use crate::store::refresh_families::TokenHash;
use crate::store::{OrgScope, StoreError};

pub const KEEP_FOR: Duration = Duration::hours(24);

pub struct Replay<'a> {
    scope: &'a OrgScope,
    key: Option<RequestKey<'a>>,
    fingerprint: TokenHash,
    now: OffsetDateTime,
    request_id: RequestId,
}

pub enum Outcome {
    Fresh,
    Answer(Box<Response>),
}

impl<'a> Replay<'a> {
    pub fn new(
        context: &'a AdminContext,
        failure_key: &FailureKey,
        route: &'a str,
        key: Option<Uuid>,
        body: &Value,
        now: OffsetDateTime,
        request_id: RequestId,
    ) -> Replay<'a> {
        let canonical = serde_json::to_vec(&canonicalize(body.clone())).unwrap_or_default();
        Replay {
            scope: &context.scope,
            key: key.map(|key| RequestKey {
                session_id: context.session_id,
                route,
                key,
            }),
            fingerprint: failure_key.request(&context.scope, route, &canonical),
            now,
            request_id,
        }
    }

    fn since(&self) -> OffsetDateTime {
        self.now - KEEP_FOR
    }

    fn answer(&self, stored: StoredResponse) -> Result<Outcome, Rejection> {
        let same: bool = stored.fingerprint.ct_eq(&self.fingerprint).into();
        if !same {
            return Err(reject(
                Problem::conflict(
                    "idempotency_conflict",
                    "This Idempotency-Key was already used with another request body",
                ),
                self.request_id,
            ));
        }
        let status = StatusCode::from_u16(stored.status).map_err(|_| {
            tracing::error!(request_id = %self.request_id, "a stored idempotent response has an invalid status");
            reject(Problem::internal(), self.request_id)
        })?;
        let etag = stored
            .body
            .get("etag")
            .or_else(|| stored.body.get("user").and_then(|user| user.get("etag")));
        let mut response = request::json(
            status,
            &stored.body,
            etag.and_then(Value::as_str),
            self.request_id,
        );
        response
            .headers_mut()
            .insert(IDEMPOTENCY_REPLAYED, HeaderValue::from_static("true"));
        Ok(Outcome::Answer(Box::new(response)))
    }

    pub async fn check<'c>(&self, db: impl sqlx::PgExecutor<'c>) -> Result<Outcome, StoreError> {
        let Some(key) = self.key else {
            return Ok(Outcome::Fresh);
        };
        match idempotency::find(db, self.scope, key, self.since()).await? {
            None => Ok(Outcome::Fresh),
            Some(stored) => Ok(self.answer(stored).unwrap_or_else(Outcome::Answer)),
        }
    }

    pub async fn claim(&self, connection: &mut PgConnection) -> Result<bool, StoreError> {
        let Some(key) = self.key else {
            return Ok(true);
        };
        idempotency::claim(
            connection,
            self.scope,
            key,
            &self.fingerprint,
            self.now,
            self.since(),
        )
        .await
    }

    pub async fn complete(
        &self,
        connection: &mut PgConnection,
        status: StatusCode,
        body: &Value,
    ) -> Result<(), StoreError> {
        let Some(key) = self.key else {
            return Ok(());
        };
        idempotency::complete(connection, self.scope, key, status.as_u16(), body).await
    }
}
