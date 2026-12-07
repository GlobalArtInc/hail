use std::net::IpAddr;

use hickory_resolver::TokioResolver;
use hickory_resolver::config::LookupIpStrategy;
use hickory_resolver::net::NetError;
use hickory_resolver::proto::rr::{RData, RecordType};

use crate::resolve::{LookupError, LookupFuture, NaptrRecord, Resolver, SrvRecord};

pub struct SystemResolver {
    inner: Option<TokioResolver>,
}

impl SystemResolver {
    pub fn from_system() -> SystemResolver {
        let inner = TokioResolver::builder_tokio()
            .and_then(|mut builder| {
                builder.options_mut().ip_strategy = LookupIpStrategy::Ipv4AndIpv6;
                builder.build()
            })
            .ok();
        SystemResolver { inner }
    }

    pub fn is_available(&self) -> bool {
        self.inner.is_some()
    }

    fn resolver(&self) -> Result<&TokioResolver, LookupError> {
        self.inner.as_ref().ok_or(LookupError::Failed)
    }
}

fn absolute(name: &str) -> String {
    if name.ends_with('.') {
        name.to_owned()
    } else {
        format!("{name}.")
    }
}

fn empty_or_failed<T>(error: &NetError) -> Result<Vec<T>, LookupError> {
    if error.is_no_records_found() || error.is_nx_domain() {
        Ok(Vec::new())
    } else {
        Err(LookupError::Failed)
    }
}

impl Resolver for SystemResolver {
    fn addresses<'a>(&'a self, host: &'a str) -> LookupFuture<'a, Vec<IpAddr>> {
        Box::pin(async move {
            match self.resolver()?.lookup_ip(absolute(host)).await {
                Ok(found) => Ok(found.iter().collect()),
                Err(error) => empty_or_failed(&error),
            }
        })
    }

    fn srv<'a>(&'a self, name: &'a str) -> LookupFuture<'a, Vec<SrvRecord>> {
        Box::pin(async move {
            match self.resolver()?.srv_lookup(absolute(name)).await {
                Ok(found) => Ok(found
                    .answers()
                    .iter()
                    .filter_map(|record| match &record.data {
                        RData::SRV(srv) => Some(SrvRecord {
                            priority: srv.priority,
                            weight: srv.weight,
                            port: srv.port,
                            target: srv.target.to_ascii(),
                        }),
                        _ => None,
                    })
                    .collect()),
                Err(error) => empty_or_failed(&error),
            }
        })
    }

    fn naptr<'a>(&'a self, name: &'a str) -> LookupFuture<'a, Vec<NaptrRecord>> {
        Box::pin(async move {
            match self
                .resolver()?
                .lookup(absolute(name), RecordType::NAPTR)
                .await
            {
                Ok(found) => Ok(found
                    .answers()
                    .iter()
                    .filter_map(|record| match &record.data {
                        RData::NAPTR(naptr) => Some(NaptrRecord {
                            order: naptr.order,
                            preference: naptr.preference,
                            services: String::from_utf8_lossy(&naptr.services).into_owned(),
                        }),
                        _ => None,
                    })
                    .collect()),
                Err(error) => empty_or_failed(&error),
            }
        })
    }
}
