use std::future::Future;
use std::net::IpAddr;
use std::time::Instant;

use axum::extract::Request;
use axum::http::StatusCode;
use axum::http::request::Parts;
use axum::response::{IntoResponse, Response};
use hail_proto::auth::OAuthErrorCode;
use zeroize::Zeroizing;

use super::rate_limit::{self, ANY_CLIENT, Decision, LimitKey};
use super::{Failure, OAuthState, UNKNOWN_CLIENT, read_form};
use crate::http::PeerAddr;

pub(super) struct Admitted {
    address: Option<IpAddr>,
    pub(super) parts: Parts,
    pub(super) form: Result<Zeroizing<String>, Failure>,
}

impl Admitted {
    pub(super) fn key(&self, client: &'static str) -> LimitKey {
        LimitKey::new(self.address, client)
    }

    pub(super) fn address(&self) -> Option<IpAddr> {
        self.address
    }
}

impl OAuthState {
    pub(super) fn client_ip(&self, request: &Request) -> Option<IpAddr> {
        let peer = request
            .extensions()
            .get::<PeerAddr>()
            .map(|peer| peer.0.ip());
        rate_limit::client_ip(peer, request.headers(), &self.trusted_proxies)
    }

    pub(super) fn limited(&self, decision: Decision) -> Option<Response> {
        let Decision::Limit { retry_after_secs } = decision else {
            return None;
        };
        self.tokens.metrics().rate_limited();
        Some(
            Failure {
                retry_after: Some(retry_after_secs),
                ..Failure::new(
                    StatusCode::TOO_MANY_REQUESTS,
                    OAuthErrorCode::TemporarilyUnavailable,
                    "too many requests, retry later",
                )
            }
            .into_response(),
        )
    }

    pub(super) async fn admit(&self, request: Request) -> Result<Admitted, Response> {
        let address = self.client_ip(&request);
        let now = Instant::now();
        if let Some(limited) = self
            .limited(self.requests.admit(LimitKey::new(address, ANY_CLIENT), now))
            .or_else(|| {
                self.limited(
                    self.failures
                        .check(LimitKey::new(address, UNKNOWN_CLIENT), now),
                )
            })
        {
            return Err(limited);
        }
        let (parts, body) = request.into_parts();
        let form = read_form(&self.body_readers, &parts.headers, body).await;
        Ok(Admitted {
            address,
            parts,
            form,
        })
    }

    pub(super) fn reject_early(&self, key: LimitKey, response: Response) -> Response {
        self.limited(self.failures.admit(key, Instant::now()))
            .unwrap_or(response)
    }

    pub(super) async fn guarded(
        &self,
        key: LimitKey,
        work: impl Future<Output = Response>,
    ) -> Response {
        if let Some(limited) = self.limited(self.failures.check(key, Instant::now())) {
            return limited;
        }
        let response = work.await;
        let status = response.status();
        if status.is_client_error() && status != StatusCode::TOO_MANY_REQUESTS {
            self.failures.record(key, Instant::now());
        }
        response
    }
}
