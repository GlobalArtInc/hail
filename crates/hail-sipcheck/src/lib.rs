mod guard;
mod hickory;
mod message;
mod model;
mod probe;
mod resolve;
mod response;
mod support;
mod tls;
mod verdict;

use std::net::Ipv4Addr;
use std::sync::Arc;

use tokio::sync::Semaphore;
use tokio::time::{Instant, timeout_at};

pub use guard::is_forbidden;
pub use hickory::SystemResolver;
pub use message::USER_PREFIX;
pub use model::{
    Advice, AdviceCode, CheckRequest, Class, Limits, MAX_RESPONSE_BYTES, Outcome, Overall, Probe,
    ProbeTransport, Report, Resolution, ResolutionError, ResolutionMethod, Settings, Srtp,
    TargetReport, TlsResult, TlsVerdict, Transport,
};
pub use resolve::{LookupError, LookupFuture, NaptrRecord, Resolver, SrvRecord, is_host_name};
pub use rustls::RootCertStore;
pub use support::RandomUnavailable;

use message::Pair;
use probe::Context;
use resolve::Endpoint;
use support::{Boxed, join_all};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckError {
    InvalidDomain,
    RandomUnavailable,
}

impl From<RandomUnavailable> for CheckError {
    fn from(_: RandomUnavailable) -> CheckError {
        CheckError::RandomUnavailable
    }
}

pub fn native_roots() -> RootCertStore {
    let loaded = rustls_native_certs::load_native_certs();
    let mut roots = RootCertStore::empty();
    roots.add_parsable_certificates(loaded.certs);
    roots
}

fn unanswered(endpoint: &Endpoint, outcome: Outcome) -> TargetReport {
    probe::report(
        endpoint,
        Probe::failed(outcome),
        Probe::failed(outcome),
        None,
        None,
    )
}

async fn run(
    endpoint: &Endpoint,
    pair: &Pair,
    context: &Context,
    slots: &Semaphore,
) -> TargetReport {
    if probe::blocked(endpoint, context) {
        return unanswered(endpoint, Outcome::BlockedByGuard);
    }
    let Ok(Ok(_slot)) = timeout_at(context.deadline, slots.acquire()).await else {
        return unanswered(endpoint, Outcome::Timeout);
    };
    match timeout_at(context.deadline, probe::probe(endpoint, pair, context)).await {
        Ok(report) => report,
        Err(_) => unanswered(endpoint, Outcome::Timeout),
    }
}

pub async fn check(
    request: &CheckRequest,
    resolver: &dyn Resolver,
    settings: &Settings,
) -> Result<Report, CheckError> {
    let deadline = Instant::now() + settings.limits.total;
    let domain = request.domain.to_ascii_lowercase();
    if !is_host_name(&domain) && domain.parse::<Ipv4Addr>().is_err() {
        return Err(CheckError::InvalidDomain);
    }
    let context = Context {
        user: message::synthetic_user()?,
        domain,
        allow_private: settings.allow_private,
        allow_self_signed: request.allow_self_signed,
        pins: request.ca_pins.clone(),
        roots: Arc::clone(&settings.roots),
        limits: settings.limits.clone(),
        deadline,
    };
    let (resolution, endpoints) = resolve::plan(
        &context.domain,
        request.port,
        resolver,
        &settings.limits,
        deadline,
    )
    .await;
    let pairs = endpoints
        .iter()
        .map(|_| Pair::new())
        .collect::<Result<Vec<Pair>, RandomUnavailable>>()?;
    let slots = Semaphore::new(settings.limits.concurrency.max(1));
    let probes: Vec<Boxed<'_, TargetReport>> = endpoints
        .iter()
        .zip(&pairs)
        .map(|(endpoint, pair)| {
            let probe: Boxed<'_, TargetReport> = Box::pin(run(endpoint, pair, &context, &slots));
            probe
        })
        .collect();
    let targets = join_all(probes).await;
    let effective_transport = request.transport.effective();
    let (advice, overall) =
        verdict::assess(effective_transport, request.srtp, &resolution, &targets);
    Ok(Report {
        domain: context.domain,
        effective_transport,
        srtp: request.srtp,
        resolution,
        targets,
        advice,
        overall,
    })
}
