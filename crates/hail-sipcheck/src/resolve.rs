use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr};
use std::num::NonZeroU16;

use tokio::time::{Instant, timeout_at};

use crate::model::{Limits, ProbeTransport, Resolution, ResolutionError, ResolutionMethod};
use crate::support::{Boxed, earliest, join_all};

pub type LookupFuture<'a, T> = Boxed<'a, Result<T, LookupError>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LookupError {
    Timeout,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SrvRecord {
    pub priority: u16,
    pub weight: u16,
    pub port: u16,
    pub target: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NaptrRecord {
    pub order: u16,
    pub preference: u16,
    pub services: String,
}

pub trait Resolver: Send + Sync {
    fn addresses<'a>(&'a self, host: &'a str) -> LookupFuture<'a, Vec<IpAddr>>;
    fn srv<'a>(&'a self, name: &'a str) -> LookupFuture<'a, Vec<SrvRecord>>;
    fn naptr<'a>(&'a self, name: &'a str) -> LookupFuture<'a, Vec<NaptrRecord>>;
}

type Addresses = Result<Vec<IpAddr>, LookupError>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Endpoint {
    pub transport: ProbeTransport,
    pub host: String,
    pub port: u16,
    pub address: IpAddr,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Service {
    transport: ProbeTransport,
    host: String,
    port: u16,
}

pub fn is_host_name(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 253
        && text.split('.').all(|label| {
            let bytes = label.as_bytes();
            !bytes.is_empty()
                && bytes.len() <= 63
                && bytes.first().is_some_and(u8::is_ascii_alphanumeric)
                && bytes.last().is_some_and(u8::is_ascii_alphanumeric)
                && bytes
                    .iter()
                    .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'-')
        })
}

fn srv_name(transport: ProbeTransport, domain: &str) -> String {
    match transport {
        ProbeTransport::Udp => format!("_sip._udp.{domain}"),
        ProbeTransport::Tcp => format!("_sip._tcp.{domain}"),
        ProbeTransport::Tls => format!("_sips._tcp.{domain}"),
    }
}

fn naptr_transport(services: &str) -> Option<ProbeTransport> {
    match services.to_ascii_uppercase().as_str() {
        "SIP+D2U" => Some(ProbeTransport::Udp),
        "SIP+D2T" => Some(ProbeTransport::Tcp),
        "SIPS+D2T" => Some(ProbeTransport::Tls),
        _ => None,
    }
}

fn naptr_transports(mut records: Vec<NaptrRecord>) -> Vec<ProbeTransport> {
    records.sort_by_key(|record| (record.order, record.preference));
    let mut transports = Vec::new();
    for transport in records
        .iter()
        .filter_map(|record| naptr_transport(&record.services))
    {
        if !transports.contains(&transport) {
            transports.push(transport);
        }
    }
    transports
}

fn srv_services(transport: ProbeTransport, mut records: Vec<SrvRecord>) -> Vec<Service> {
    records.sort_by_key(|record| (record.priority, std::cmp::Reverse(record.weight)));
    let mut services: Vec<Service> = Vec::new();
    for record in records {
        let host = record.target.strip_suffix('.').unwrap_or(&record.target);
        if record.port == 0 || !is_host_name(host) {
            continue;
        }
        let service = Service {
            transport,
            host: host.to_ascii_lowercase(),
            port: record.port,
        };
        if !services.contains(&service) {
            services.push(service);
        }
    }
    services
}

fn interleave(lists: Vec<Vec<Service>>, max: usize) -> Vec<Service> {
    let longest = lists.iter().map(Vec::len).max().unwrap_or(0);
    let mut chosen = Vec::new();
    for index in 0..longest {
        for list in &lists {
            if let Some(service) = list.get(index)
                && chosen.len() < max
            {
                chosen.push(service.clone());
            }
        }
    }
    chosen
}

fn defaults(domain: &str, port: Option<u16>) -> Vec<Service> {
    ProbeTransport::ALL
        .iter()
        .map(|transport| Service {
            transport: *transport,
            host: domain.to_owned(),
            port: port.unwrap_or_else(|| transport.default_port()),
        })
        .collect()
}

async fn bounded<T>(deadline: Instant, lookup: LookupFuture<'_, T>) -> Result<T, LookupError> {
    timeout_at(deadline, lookup)
        .await
        .unwrap_or(Err(LookupError::Timeout))
}

fn failure(results: &BTreeMap<String, Addresses>) -> ResolutionError {
    let errors = || results.values().filter_map(|result| result.as_ref().err());
    if errors().any(|error| *error == LookupError::Timeout) {
        ResolutionError::Timeout
    } else if errors().next().is_some() {
        ResolutionError::Failed
    } else {
        ResolutionError::NotFound
    }
}

async fn endpoints(
    services: Vec<Service>,
    resolver: &dyn Resolver,
    limits: &Limits,
    deadline: Instant,
) -> (Vec<Endpoint>, Option<ResolutionError>) {
    let mut hosts: Vec<String> = Vec::new();
    for service in &services {
        if !hosts.contains(&service.host) {
            hosts.push(service.host.clone());
        }
    }
    let lookups: Vec<Boxed<'_, (String, Addresses)>> = hosts
        .iter()
        .map(|host| {
            let lookup: Boxed<'_, _> = Box::pin(async move {
                let found = match host.parse::<Ipv4Addr>() {
                    Ok(literal) => Ok(vec![IpAddr::V4(literal)]),
                    Err(_) => bounded(deadline, resolver.addresses(host)).await,
                };
                (host.clone(), found)
            });
            lookup
        })
        .collect();
    let results: BTreeMap<String, Addresses> = join_all(lookups).await.into_iter().collect();
    let mut found = Vec::new();
    for service in services {
        let Some(Ok(addresses)) = results.get(&service.host) else {
            continue;
        };
        let mut seen: Vec<IpAddr> = Vec::new();
        for address in addresses {
            if seen.len() == limits.max_addresses {
                break;
            }
            if seen.contains(address) {
                continue;
            }
            seen.push(*address);
            found.push(Endpoint {
                transport: service.transport,
                host: service.host.clone(),
                port: service.port,
                address: *address,
            });
        }
    }
    let error = found.is_empty().then(|| failure(&results));
    (found, error)
}

pub(crate) async fn plan(
    domain: &str,
    port: Option<NonZeroU16>,
    resolver: &dyn Resolver,
    limits: &Limits,
    deadline: Instant,
) -> (Resolution, Vec<Endpoint>) {
    let deadline = earliest(deadline, limits.resolution);
    let port = port.map(NonZeroU16::get);
    if port.is_some() || domain.parse::<Ipv4Addr>().is_ok() {
        let method = if port.is_some() {
            ResolutionMethod::ExplicitPort
        } else {
            ResolutionMethod::Address
        };
        let (found, error) = endpoints(defaults(domain, port), resolver, limits, deadline).await;
        let resolution = Resolution {
            method,
            error,
            naptr: Vec::new(),
        };
        return (resolution, found);
    }
    let names = ProbeTransport::ALL.map(|transport| srv_name(transport, domain));
    let [udp, tcp, tls] = &names;
    let (udp, tcp, tls, naptr) = tokio::join!(
        bounded(deadline, resolver.srv(udp)),
        bounded(deadline, resolver.srv(tcp)),
        bounded(deadline, resolver.srv(tls)),
        bounded(deadline, resolver.naptr(domain)),
    );
    let mut any_srv = false;
    let lists: Vec<Vec<Service>> = ProbeTransport::ALL
        .into_iter()
        .zip([udp, tcp, tls])
        .map(|(transport, records)| {
            let services = srv_services(transport, records.unwrap_or_default());
            if services.is_empty() {
                vec![Service {
                    transport,
                    host: domain.to_owned(),
                    port: transport.default_port(),
                }]
            } else {
                any_srv = true;
                services
            }
        })
        .collect();
    let services = interleave(lists, limits.max_targets);
    let (found, error) = endpoints(services, resolver, limits, deadline).await;
    let resolution = Resolution {
        method: if any_srv {
            ResolutionMethod::Srv
        } else {
            ResolutionMethod::Address
        },
        error,
        naptr: naptr_transports(naptr.unwrap_or_default()),
    };
    (resolution, found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn srv(priority: u16, weight: u16, port: u16, target: &str) -> SrvRecord {
        SrvRecord {
            priority,
            weight,
            port,
            target: target.to_owned(),
        }
    }

    #[test]
    fn srv_records_are_ordered_checked_and_deduplicated() {
        let services = srv_services(
            ProbeTransport::Tcp,
            vec![
                srv(20, 5, 5060, "b.example."),
                srv(10, 1, 5060, "c.example."),
                srv(10, 9, 5060, "a.example."),
                srv(10, 9, 5060, "A.example."),
                srv(5, 0, 0, "zero.example."),
                srv(5, 0, 5060, "."),
                srv(5, 0, 5060, "bad_name.example."),
                srv(5, 0, 5060, "evil.example\r\nVia: x"),
            ],
        );
        let hosts: Vec<&str> = services.iter().map(|s| s.host.as_str()).collect();
        assert_eq!(hosts, ["a.example", "c.example", "b.example"]);
    }

    #[test]
    fn naptr_lists_known_sip_services_in_order() {
        let record = |order, preference, services: &str| NaptrRecord {
            order,
            preference,
            services: services.to_owned(),
        };
        assert_eq!(
            naptr_transports(vec![
                record(20, 10, "SIP+D2U"),
                record(10, 20, "sip+d2t"),
                record(10, 10, "SIPS+D2T"),
                record(10, 5, "E2U+sip"),
                record(30, 10, "SIP+D2U"),
            ]),
            vec![
                ProbeTransport::Tls,
                ProbeTransport::Tcp,
                ProbeTransport::Udp
            ]
        );
    }

    #[test]
    fn interleaving_keeps_every_transport_under_the_cap() {
        let list = |transport, count: u16| {
            (0..count)
                .map(|index| Service {
                    transport,
                    host: format!("h{index}.example"),
                    port: 5060,
                })
                .collect::<Vec<_>>()
        };
        let chosen = interleave(
            vec![
                list(ProbeTransport::Udp, 10),
                list(ProbeTransport::Tcp, 1),
                list(ProbeTransport::Tls, 10),
            ],
            8,
        );
        assert_eq!(chosen.len(), 8);
        for transport in ProbeTransport::ALL {
            assert!(chosen.iter().any(|service| service.transport == transport));
        }
    }
}
