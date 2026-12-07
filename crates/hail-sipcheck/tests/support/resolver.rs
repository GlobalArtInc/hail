use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Mutex;

use hail_sipcheck::{LookupError, LookupFuture, NaptrRecord, Resolver, SrvRecord};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    None,
    Fail,
    Hang,
}

pub struct FakeResolver {
    srv: HashMap<String, Vec<SrvRecord>>,
    addresses: HashMap<String, Vec<Vec<IpAddr>>>,
    trouble: Trouble,
    calls: Mutex<HashMap<String, usize>>,
}

impl FakeResolver {
    pub fn new() -> FakeResolver {
        FakeResolver {
            srv: HashMap::new(),
            addresses: HashMap::new(),
            trouble: Trouble::None,
            calls: Mutex::new(HashMap::new()),
        }
    }

    pub fn troubled(trouble: Trouble) -> FakeResolver {
        FakeResolver {
            trouble,
            ..FakeResolver::new()
        }
    }

    pub fn host(mut self, name: &str, answers: &[&[&str]]) -> FakeResolver {
        let answers = answers
            .iter()
            .map(|answer| answer.iter().map(|text| text.parse().unwrap()).collect())
            .collect();
        self.addresses.insert(name.to_owned(), answers);
        self
    }

    pub fn srv(mut self, name: &str, records: &[(u16, u16, &str)]) -> FakeResolver {
        let records = records
            .iter()
            .map(|(priority, port, target)| SrvRecord {
                priority: *priority,
                weight: 0,
                port: *port,
                target: format!("{target}."),
            })
            .collect();
        self.srv.insert(name.to_owned(), records);
        self
    }

    pub fn address_lookups(&self, name: &str) -> usize {
        self.calls
            .lock()
            .unwrap()
            .get(name)
            .copied()
            .unwrap_or_default()
    }

    async fn trouble<T>(&self) -> Option<Result<T, LookupError>> {
        match self.trouble {
            Trouble::None => None,
            Trouble::Fail => Some(Err(LookupError::Failed)),
            Trouble::Hang => std::future::pending().await,
        }
    }
}

impl Resolver for FakeResolver {
    fn addresses<'a>(&'a self, host: &'a str) -> LookupFuture<'a, Vec<IpAddr>> {
        Box::pin(async move {
            if let Some(trouble) = self.trouble().await {
                return trouble;
            }
            let count = {
                let mut calls = self.calls.lock().unwrap();
                let count = calls.entry(host.to_owned()).or_default();
                *count += 1;
                *count
            };
            let answers = self.addresses.get(host).cloned().unwrap_or_default();
            Ok(answers
                .get(count - 1)
                .or(answers.last())
                .cloned()
                .unwrap_or_default())
        })
    }

    fn srv<'a>(&'a self, name: &'a str) -> LookupFuture<'a, Vec<SrvRecord>> {
        Box::pin(async move {
            if let Some(trouble) = self.trouble().await {
                return trouble;
            }
            Ok(self.srv.get(name).cloned().unwrap_or_default())
        })
    }

    fn naptr<'a>(&'a self, _name: &'a str) -> LookupFuture<'a, Vec<NaptrRecord>> {
        Box::pin(async move {
            if let Some(trouble) = self.trouble().await {
                return trouble;
            }
            Ok(vec![NaptrRecord {
                order: 10,
                preference: 10,
                services: "SIP+D2U".to_owned(),
            }])
        })
    }
}
