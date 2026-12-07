use std::sync::Arc;
use std::time::Instant;

use axum::Extension;
use axum::extract::rejection::PathRejection;
use axum::extract::{Path, Request, State};
use axum::http::StatusCode;
use axum::response::Response;
use hail_proto::Timestamp;
use hail_proto::admin::SipServerCheckRequest;
use hail_sipcheck::{CheckError, Limits, Resolver, RootCertStore, Settings, SystemResolver};
use uuid::Uuid;

use super::AdminState;
use super::call::{Call, params};
use super::guard::AdminContext;
use super::problem::{Problem, RequestId};
use super::sip_check_limits::{AT_ONCE_PER_ORGANISATION, CheckLimiter, RetryAfter, Slot};
use super::sip_check_wire::{
    advice_name, overall_name, parse_request, report, saved, to_check, transport_name,
};
use super::sip_server_fields::KIND;
use super::wire::{json_response, path_id, read_json};
use crate::config::AdminConfig;
use crate::store::{audit, sip_admin_servers};

pub const CHECKED: &str = "sip_server.checked";

pub struct SipChecks {
    settings: Settings,
    resolver: Arc<dyn Resolver>,
    limiter: CheckLimiter,
}

impl SipChecks {
    pub fn new(
        config: &AdminConfig,
        resolver: Arc<dyn Resolver>,
        roots: Arc<RootCertStore>,
    ) -> SipChecks {
        SipChecks {
            settings: Settings {
                allow_private: config.sip_check_allow_private,
                roots,
                limits: Limits::default(),
            },
            resolver,
            limiter: CheckLimiter::new(config.sip_check_per_minute, AT_ONCE_PER_ORGANISATION),
        }
    }

    pub fn system(config: &AdminConfig) -> SipChecks {
        let roots = hail_sipcheck::native_roots();
        if roots.is_empty() {
            tracing::warn!(
                "no system CA certificates were found; SIP server checks will call every certificate untrusted"
            );
        }
        let resolver = SystemResolver::from_system();
        if !resolver.is_available() {
            tracing::warn!(
                "the system DNS configuration cannot be read; SIP server checks will report a DNS failure"
            );
        }
        if config.sip_check_allow_private {
            tracing::warn!(
                "admin.sip_check_allow_private is set: SIP server checks may reach loopback, private and link-local addresses"
            );
        }
        SipChecks::new(config, Arc::new(resolver), Arc::new(roots))
    }

    pub fn with_limits(mut self, limits: Limits) -> SipChecks {
        self.settings.limits = limits;
        self
    }

    fn admit(&self, call: &Call) -> Result<Slot, RetryAfter> {
        self.limiter.admit(
            call.scope().org_id(),
            call.context.user_id,
            Instant::now(),
            self.settings.limits.total,
        )
    }
}

type Checks = Option<Extension<Arc<SipChecks>>>;

enum Subject {
    Domain(String),
    Server { id: Uuid, label: String },
}

impl Subject {
    fn target(&self) -> String {
        match self {
            Subject::Domain(domain) => format!("sip_domain:{domain}"),
            Subject::Server { id, .. } => format!("{KIND}:{id}"),
        }
    }
}

fn unavailable(request_id: RequestId) -> Response {
    tracing::error!(%request_id, "SIP server checks are not configured on this router");
    Problem::internal().respond(request_id)
}

pub async fn check_settings(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    checks: Checks,
    request: Request,
) -> Response {
    let (parts, body) = request.into_parts();
    let call = Call::new(state, request_id, context, &parts);
    let body = match read_json(&call.state.services.readers, &parts.headers, body).await {
        Ok(body) => body,
        Err(problem) => return call.refuse(problem),
    };
    let asked = match parse_request(body.fields) {
        Ok(asked) => asked,
        Err(problem) => return call.refuse(problem),
    };
    let Some(Extension(checks)) = checks else {
        return unavailable(request_id);
    };
    let subject = Subject::Domain(asked.domain.to_ascii_lowercase());
    run(call, checks, asked, subject).await
}

pub async fn check_saved(
    State(state): State<AdminState>,
    request_id: RequestId,
    context: AdminContext,
    path: Result<Path<String>, PathRejection>,
    checks: Checks,
    request: Request,
) -> Response {
    let (parts, _) = request.into_parts();
    let call = Call::new(state, request_id, context, &parts);
    let Some(id) = path_id(path) else {
        return call.refuse(Problem::not_found());
    };
    let found = sip_admin_servers::find(call.state.tokens.pool(), call.scope(), id).await;
    let row = match found {
        Ok(Some(row)) => row,
        Ok(None) => return call.refuse(Problem::not_found()),
        Err(error) => return call.failed(&error, "read a SIP server to check"),
    };
    let Some(Extension(checks)) = checks else {
        return unavailable(request_id);
    };
    let subject = Subject::Server {
        id,
        label: row.row.server.label().to_owned(),
    };
    run(call, checks, saved(&row.row.server), subject).await
}

async fn run(
    call: Call,
    checks: Arc<SipChecks>,
    asked: SipServerCheckRequest,
    subject: Subject,
) -> Response {
    let slot = match checks.admit(&call) {
        Ok(slot) => slot,
        Err(RetryAfter(seconds)) => return call.refuse(Problem::rate_limited(seconds)),
    };
    let request_id = call.request_id;
    let task = tokio::spawn(async move {
        let outcome = checked(&call, &checks, &asked, &subject).await;
        drop(slot);
        outcome
    });
    match task.await {
        Ok(response) => response,
        Err(error) => {
            tracing::error!(%error, %request_id, "a SIP server check stopped");
            Problem::internal().respond(request_id)
        }
    }
}

async fn checked(
    call: &Call,
    checks: &SipChecks,
    asked: &SipServerCheckRequest,
    subject: &Subject,
) -> Response {
    let request = to_check(asked);
    let found = hail_sipcheck::check(&request, checks.resolver.as_ref(), &checks.settings).await;
    let found = match found {
        Ok(found) => found,
        Err(CheckError::InvalidDomain) => {
            return call.refuse(Problem::invalid_field(
                "domain",
                hail_proto::problem::FieldErrorCode::Invalid,
            ));
        }
        Err(CheckError::RandomUnavailable) => {
            tracing::error!(request_id = %call.request_id, "no randomness for a SIP server check");
            return call.refuse(Problem::internal());
        }
    };
    let targets = found.targets.len().to_string();
    let advice: Vec<&str> = found
        .advice
        .iter()
        .map(|item| advice_name(item.code))
        .collect();
    let mut details = params([
        ("transport", transport_name(asked.transport)),
        ("overall", overall_name(found.overall)),
        ("targets", &targets),
        ("advice", &advice.join(",")),
    ]);
    if let Subject::Server { label, .. } = subject {
        details.insert("server".to_owned(), label.clone().into());
    }
    let event = call.event(CHECKED, subject.target(), Vec::new(), details);
    if let Err(error) = audit::append(call.state.tokens.pool(), call.scope(), &event).await {
        return call.failed(&error, "audit a SIP server check");
    }
    let body = report(&found, Timestamp::new(call.state.tokens.now()));
    json_response(StatusCode::OK, &body, None, call.request_id)
}
