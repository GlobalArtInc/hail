use hail_core::auth::{AuthError, Availability, Server, StepPrompt, TransportKind, is_loopback};
use hail_proto::auth::{ChallengeField, FieldKind as ProtoFieldKind, OAuthErrorCode};
use hail_proto::discovery::Issuer;
use tokio::time::Instant;
use url::Url;

use super::signin::{Flow, Phase, Route, route};
use super::signin_outcome::MAX_RETRY_SECS;
use crate::wire::{
    ChallengeWire, ChoiceOptionWire, FieldKind, FieldWire, MethodKind, MethodWire, SignInFailure,
    SignInStep, SignInWire, StepErrorWire,
};

pub(super) fn seconds_left(until: Instant, now: Instant) -> u32 {
    let left = until.saturating_duration_since(now);
    let whole = left.as_secs() + u64::from(left.subsec_nanos() > 0);
    u32::try_from(whole)
        .unwrap_or(MAX_RETRY_SECS)
        .clamp(1, MAX_RETRY_SECS)
}

pub(super) fn view(flow: &Flow) -> SignInWire {
    let busy = flow.busy();
    let browser = flow.browser;
    let retry_after_secs = flow
        .locked_until()
        .map(|until| seconds_left(until, Instant::now()));
    let mut wire = match &flow.phase {
        Phase::Address => SignInWire::default(),
        Phase::Resolving { address, domain } => SignInWire {
            step: SignInStep::Resolving,
            address: address.clone(),
            domain: domain.clone(),
            ..SignInWire::default()
        },
        Phase::Methods {
            address,
            server,
            failure,
        } => SignInWire {
            failure: *failure,
            ..found(SignInStep::Methods, address, server, browser)
        },
        Phase::Challenge(challenge) => match &challenge.prompt {
            Some(prompt) => SignInWire {
                challenge: Some(step(prompt)),
                failure: challenge.failure,
                ..found(
                    SignInStep::Challenge,
                    &challenge.address,
                    &challenge.server,
                    browser,
                )
            },
            None => found(
                SignInStep::Methods,
                &challenge.address,
                &challenge.server,
                browser,
            ),
        },
        Phase::Browser {
            address, server, ..
        } => found(SignInStep::Browser, address, server, browser),
        Phase::Provisioning { address, server } => SignInWire {
            methods: Vec::new(),
            ..found(SignInStep::Provisioning, address, server, browser)
        },
        Phase::Failed {
            address,
            domain,
            failure,
        } => SignInWire {
            step: SignInStep::Failed,
            address: address.clone(),
            domain: domain.clone(),
            failure: Some(*failure),
            ..SignInWire::default()
        },
    };
    wire.busy = busy;
    wire.retry_after_secs = retry_after_secs;
    wire
}

fn found(step: SignInStep, address: &str, server: &Server, browser: bool) -> SignInWire {
    SignInWire {
        step,
        address: address.to_owned(),
        domain: Some(server.domain().to_owned()),
        organisation: Some(server.name().to_owned()),
        methods: methods(server, browser),
        ..SignInWire::default()
    }
}

pub(super) fn methods(server: &Server, browser: bool) -> Vec<MethodWire> {
    server
        .methods()
        .into_iter()
        .filter_map(|choice| {
            let id = choice.id?;
            let kind = match choice.availability {
                Availability::Available(flow) => match route(flow, browser) {
                    Route::Form => MethodKind::Challenge,
                    Route::Browser => MethodKind::Browser,
                },
                Availability::NeedsNewerVersion => MethodKind::Unsupported,
            };
            Some(MethodWire {
                label: choice.label.unwrap_or_else(|| id.clone()),
                id,
                kind,
            })
        })
        .collect()
}

fn step(prompt: &StepPrompt) -> ChallengeWire {
    ChallengeWire {
        step_id: prompt.step.clone(),
        message: prompt.message.clone(),
        error: prompt.error.as_ref().map(|error| StepErrorWire {
            code: error.code.clone(),
            message: error.message.clone(),
        }),
        fields: prompt.fields.iter().map(field).collect(),
    }
}

fn field(field: &ChallengeField) -> FieldWire {
    let kind = match field.kind {
        ProtoFieldKind::Text => FieldKind::Text,
        ProtoFieldKind::Otp => FieldKind::Otp,
        ProtoFieldKind::Choice => FieldKind::Choice,
        ProtoFieldKind::Secret | ProtoFieldKind::Unknown(_) => FieldKind::Secret,
    };
    FieldWire {
        name: field.name.clone(),
        label: field.label.clone(),
        kind,
        required: field.required,
        options: field.options.as_ref().map(|options| {
            options
                .iter()
                .map(|option| ChoiceOptionWire {
                    value: option.value.clone(),
                    label: option.label.clone(),
                })
                .collect()
        }),
    }
}

fn transport(kind: TransportKind) -> SignInFailure {
    match kind {
        TransportKind::Connect | TransportKind::Timeout => SignInFailure::Offline,
        TransportKind::Tls => SignInFailure::Tls,
        TransportKind::Protocol => SignInFailure::Unavailable,
    }
}

pub(super) fn discovery_failure(error: &AuthError) -> SignInFailure {
    match error {
        AuthError::Transport { kind, .. } => transport(*kind),
        AuthError::Dns(_) => SignInFailure::Offline,
        AuthError::InsecureUrl | AuthError::NoTrustAnchors => SignInFailure::Tls,
        AuthError::UnexpectedStatus { status, .. } if *status >= 500 => SignInFailure::Unavailable,
        AuthError::UnexpectedStatus { .. }
        | AuthError::InvalidAddress
        | AuthError::InvalidResponse { .. }
        | AuthError::ResponseTooLarge { .. }
        | AuthError::InvalidDiscovery(_)
        | AuthError::TooManyRedirects
        | AuthError::RedirectRefused => SignInFailure::NotFound,
        _ => SignInFailure::Unavailable,
    }
}

pub(super) fn signin_failure(error: &AuthError) -> SignInFailure {
    match error {
        AuthError::Transport { kind, .. } => transport(*kind),
        AuthError::InsecureUrl | AuthError::NoTrustAnchors => SignInFailure::Tls,
        AuthError::NeedsNewerVersion | AuthError::WrongFlow | AuthError::UnknownMethod => {
            SignInFailure::NeedsUpdate
        }
        AuthError::OAuth {
            code: OAuthErrorCode::TemporarilyUnavailable | OAuthErrorCode::ServerError,
            ..
        } => SignInFailure::Unavailable,
        AuthError::OAuth { .. } | AuthError::Callback(_) => SignInFailure::Rejected,
        AuthError::BrowserTimeout => SignInFailure::TimedOut,
        _ => SignInFailure::Unavailable,
    }
}

pub(super) fn browser_url_allowed(url: &Url, issuer: &Issuer) -> bool {
    let secure = match url.scheme() {
        "https" => true,
        "http" => is_loopback(url),
        _ => false,
    };
    secure
        && url.origin() == issuer.url().origin()
        && url.username().is_empty()
        && url.password().is_none()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn allowed(url: &str, issuer: &str) -> bool {
        browser_url_allowed(&Url::parse(url).unwrap(), &issuer.parse().unwrap())
    }

    #[test]
    fn the_browser_opens_only_the_issuer_origin_over_https_or_loopback_http() {
        assert!(allowed(
            "https://hail.example/oauth/authorize?state=x",
            "https://hail.example"
        ));
        assert!(allowed(
            "http://127.0.0.1:8080/oauth/authorize",
            "http://127.0.0.1:8080"
        ));
        assert!(!allowed(
            "https://evil.example/oauth/authorize",
            "https://hail.example"
        ));
        assert!(!allowed(
            "https://hail.example:8443/oauth/authorize",
            "https://hail.example"
        ));
        assert!(!allowed(
            "https://user@hail.example/oauth/authorize",
            "https://hail.example"
        ));
    }

    #[test]
    fn plain_http_away_from_loopback_is_never_opened() {
        let issuer: Issuer = "https://hail.example".parse().unwrap();
        let downgraded = Url::parse("http://hail.example/oauth/authorize").unwrap();
        assert!(!browser_url_allowed(&downgraded, &issuer));
        let javascript = Url::parse("javascript:alert(1)").unwrap();
        assert!(!browser_url_allowed(&javascript, &issuer));
        assert!(!allowed(
            "http://hail.localhost:8080/oauth/authorize",
            "http://hail.localhost:8080"
        ));
    }

    #[test]
    fn discovery_errors_map_to_the_wire_failures() {
        let status = |status| AuthError::UnexpectedStatus {
            endpoint: "discovery",
            status,
        };
        assert_eq!(discovery_failure(&status(404)), SignInFailure::NotFound);
        assert_eq!(discovery_failure(&status(503)), SignInFailure::Unavailable);
        let tls = AuthError::Transport {
            endpoint: "discovery",
            kind: TransportKind::Tls,
        };
        assert_eq!(discovery_failure(&tls), SignInFailure::Tls);
        let offline = AuthError::Transport {
            endpoint: "discovery",
            kind: TransportKind::Connect,
        };
        assert_eq!(discovery_failure(&offline), SignInFailure::Offline);
    }

    #[test]
    fn a_browser_wait_that_times_out_differs_from_a_browser_that_does_not_open() {
        assert_eq!(
            signin_failure(&AuthError::BrowserTimeout),
            SignInFailure::TimedOut
        );
        assert_eq!(
            signin_failure(&AuthError::Browser("no opener".to_owned())),
            SignInFailure::Unavailable
        );
    }

    #[test]
    fn the_time_left_is_whole_seconds_rounded_up_between_one_and_three_hundred() {
        let now = Instant::now();
        let left = |millis: u64| seconds_left(now + Duration::from_millis(millis), now);
        assert_eq!(left(0), 1);
        assert_eq!(seconds_left(now, now + Duration::from_secs(5)), 1);
        assert_eq!(left(1), 1);
        assert_eq!(left(1_000), 1);
        assert_eq!(left(1_001), 2);
        assert_eq!(left(299_999), 300);
        assert_eq!(left(300_000), 300);
        assert_eq!(left(86_400_000), 300);
    }
}
