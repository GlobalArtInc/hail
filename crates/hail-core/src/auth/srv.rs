use std::cmp::Ordering;
use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

#[cfg(not(target_os = "ios"))]
use hickory_resolver::TokioResolver;
#[cfg(not(target_os = "ios"))]
use hickory_resolver::proto::rr::RData;
use thiserror::Error;

const LOOKUP_TIMEOUT: Duration = Duration::from_secs(10);

pub type SrvFuture<'a> =
    Pin<Box<dyn Future<Output = Result<Vec<SrvTarget>, SrvError>> + Send + 'a>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SrvTarget {
    pub priority: u16,
    pub weight: u16,
    pub port: u16,
    pub target: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct SrvError(pub String);

pub trait SrvLookup: Send + Sync {
    fn lookup<'a>(&'a self, name: &'a str) -> SrvFuture<'a>;
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SystemSrv;

pub(crate) fn by_preference(a: &SrvTarget, b: &SrvTarget) -> Ordering {
    a.priority
        .cmp(&b.priority)
        .then(b.weight.cmp(&a.weight))
        .then(a.target.cmp(&b.target))
}

#[cfg(target_os = "ios")]
async fn system_lookup(name: &str) -> Result<Vec<SrvTarget>, SrvError> {
    crate::auth::dnssd::lookup_srv(name, LOOKUP_TIMEOUT).await
}

#[cfg(not(target_os = "ios"))]
async fn system_lookup(name: &str) -> Result<Vec<SrvTarget>, SrvError> {
    let resolver = TokioResolver::builder_tokio()
        .and_then(|builder| builder.build())
        .map_err(|error| SrvError(error.to_string()))?;
    let lookup = match tokio::time::timeout(LOOKUP_TIMEOUT, resolver.srv_lookup(name)).await {
        Err(_) => return Err(SrvError("the lookup timed out".to_owned())),
        Ok(Err(error)) if error.is_no_records_found() || error.is_nx_domain() => {
            return Ok(Vec::new());
        }
        Ok(Err(error)) => return Err(SrvError(error.to_string())),
        Ok(Ok(lookup)) => lookup,
    };
    Ok(lookup
        .answers()
        .iter()
        .filter_map(|record| match &record.data {
            RData::SRV(srv) => Some(SrvTarget {
                priority: srv.priority,
                weight: srv.weight,
                port: srv.port,
                target: srv.target.to_ascii(),
            }),
            _ => None,
        })
        .collect())
}

impl SrvLookup for SystemSrv {
    fn lookup<'a>(&'a self, name: &'a str) -> SrvFuture<'a> {
        Box::pin(system_lookup(name))
    }
}
