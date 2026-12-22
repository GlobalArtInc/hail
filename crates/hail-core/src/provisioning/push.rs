use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use hail_proto::auth::OAuthErrorCode;
use hail_proto::device::DeviceUpdate;
use zeroize::Zeroizing;

use crate::auth::AuthError;
use crate::auth::http::Reply;
use crate::provisioning::api::Api;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceFailure {
    SessionEnded,
    Unreachable {
        status: Option<u16>,
        retry_after: Option<Duration>,
    },
    Refused {
        status: Option<u16>,
    },
}

#[derive(Clone)]
pub struct DeviceUpdater {
    api: Arc<Api>,
}

impl fmt::Debug for DeviceUpdater {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DeviceUpdater").finish_non_exhaustive()
    }
}

impl DeviceUpdater {
    pub(crate) fn new(api: Api) -> DeviceUpdater {
        DeviceUpdater { api: Arc::new(api) }
    }

    pub async fn update(&self, update: &DeviceUpdate) -> Result<(), DeviceFailure> {
        let body = serde_json::to_vec(update)
            .map(Zeroizing::new)
            .map_err(|_| DeviceFailure::Refused { status: None })?;
        self.api.put_device(&body).await
    }
}

pub(crate) fn auth_failure(error: &AuthError) -> DeviceFailure {
    match error {
        AuthError::SessionEnded | AuthError::SignedOut => DeviceFailure::SessionEnded,
        AuthError::Transport { .. } => DeviceFailure::Unreachable {
            status: None,
            retry_after: None,
        },
        AuthError::OAuth {
            code: OAuthErrorCode::TemporarilyUnavailable | OAuthErrorCode::ServerError,
            retry_after,
            ..
        } => DeviceFailure::Unreachable {
            status: None,
            retry_after: *retry_after,
        },
        AuthError::UnexpectedStatus { status, .. } => answered(*status, None),
        _ => DeviceFailure::Refused { status: None },
    }
}

pub(crate) fn outcome(reply: &Reply) -> Result<(), DeviceFailure> {
    if reply.status.is_success() {
        Ok(())
    } else {
        Err(answered(reply.status.as_u16(), reply.retry_after))
    }
}

fn answered(status: u16, retry_after: Option<Duration>) -> DeviceFailure {
    let transient = matches!(status, 408 | 429)
        || ((500..600).contains(&status) && !matches!(status, 501 | 505));
    if transient {
        DeviceFailure::Unreachable {
            status: Some(status),
            retry_after,
        }
    } else {
        DeviceFailure::Refused {
            status: Some(status),
        }
    }
}

#[cfg(test)]
mod tests {
    use reqwest::StatusCode;

    use super::*;

    fn of(status: u16) -> Result<(), DeviceFailure> {
        asked(status, None)
    }

    fn asked(status: u16, retry_after: Option<Duration>) -> Result<(), DeviceFailure> {
        outcome(&Reply {
            status: StatusCode::from_u16(status).unwrap(),
            location: None,
            retry_after,
            etag: None,
            content_type: None,
            cache_control: None,
            body: Zeroizing::new(Vec::new()),
        })
    }

    #[test]
    fn busy_and_failing_servers_are_tried_again_and_refusals_are_not() {
        for status in [200, 204] {
            assert_eq!(of(status), Ok(()));
        }
        for status in [408, 429, 500, 502, 503, 504, 599] {
            assert_eq!(
                of(status),
                Err(DeviceFailure::Unreachable {
                    status: Some(status),
                    retry_after: None
                })
            );
        }
        let later = Some(Duration::from_secs(90));
        assert_eq!(
            asked(503, later),
            Err(DeviceFailure::Unreachable {
                status: Some(503),
                retry_after: later
            })
        );
        assert_eq!(
            asked(400, later),
            Err(DeviceFailure::Refused { status: Some(400) })
        );
        for status in [302, 400, 401, 403, 404, 409, 413, 415, 501, 505] {
            assert_eq!(
                of(status),
                Err(DeviceFailure::Refused {
                    status: Some(status)
                })
            );
        }
    }

    #[test]
    fn only_transport_failures_and_busy_token_servers_are_tried_again() {
        let unreachable = DeviceFailure::Unreachable {
            status: None,
            retry_after: None,
        };
        let refused = DeviceFailure::Refused { status: None };
        let oauth = |code| AuthError::OAuth {
            endpoint: "token",
            code,
            description: None,
            retry_after: None,
        };
        let cases = [
            (AuthError::SessionEnded, DeviceFailure::SessionEnded),
            (AuthError::SignedOut, DeviceFailure::SessionEnded),
            (
                AuthError::Transport {
                    endpoint: "device",
                    kind: crate::auth::TransportKind::Connect,
                },
                unreachable,
            ),
            (oauth(OAuthErrorCode::TemporarilyUnavailable), unreachable),
            (oauth(OAuthErrorCode::InvalidGrant), refused),
            (
                AuthError::UnexpectedStatus {
                    endpoint: "token",
                    status: 503,
                },
                DeviceFailure::Unreachable {
                    status: Some(503),
                    retry_after: None,
                },
            ),
            (AuthError::ResponseTooLarge { endpoint: "device" }, refused),
            (AuthError::InsecureUrl, refused),
            (AuthError::NoTrustAnchors, refused),
            (AuthError::UnsupportedToken, refused),
            (AuthError::TaskFailed, refused),
        ];
        for (error, expected) in cases {
            assert_eq!(auth_failure(&error), expected, "{error:?}");
        }
    }
}
