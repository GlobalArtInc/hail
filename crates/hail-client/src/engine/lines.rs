use std::collections::{BTreeMap, VecDeque};
use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use hail_core::provisioning::{AccountEngine, EngineFailure, EngineFuture, Line, SipCredentials};
use hail_sip::{AccountConfig, EngineError};
use tokio::runtime::Handle;
use tokio::sync::oneshot;

use super::mapping::{Refusal, account_config};
use super::{EngineAccount, EngineView, FaultKind, LineRegistration, RegistrationFault, SipPort};

const MAX_EARLY: usize = 16;
const ADAPTER_STOPPED: &str = "the SIP engine adapter stopped";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LineInfo {
    pub(crate) account: EngineAccount,
    pub(crate) aor: String,
    pub(crate) dial_port: Option<u16>,
    pub(crate) auth_user: Option<String>,
    pub(crate) registration: Option<LineRegistration>,
    pub(crate) touched: u64,
}

struct Target {
    aor: String,
    dial_port: Option<u16>,
    auth_user: Option<String>,
}

#[derive(Default)]
struct Book {
    next_op: u64,
    stamp: u64,
    tails: BTreeMap<String, (u64, oneshot::Receiver<()>)>,
    lines: BTreeMap<String, LineInfo>,
    early: VecDeque<(EngineAccount, LineRegistration)>,
}

struct Inner {
    port: Arc<dyn SipPort>,
    book: Mutex<Book>,
}

pub(crate) struct Lines {
    inner: Arc<Inner>,
    runtime: Handle,
}

impl Lines {
    pub(crate) fn new(port: Arc<dyn SipPort>, runtime: Handle) -> Lines {
        Lines {
            inner: Arc::new(Inner {
                port,
                book: Mutex::new(Book::default()),
            }),
            runtime,
        }
    }

    pub(crate) fn view(&self) -> BTreeMap<String, LineInfo> {
        self.inner.book().lines.clone()
    }

    pub(crate) fn mark(&self) -> u64 {
        self.inner.book().stamp
    }

    pub(crate) fn note(&self, account: EngineAccount, state: LineRegistration) {
        let mut book = self.inner.book();
        book.stamp += 1;
        let stamp = book.stamp;
        if let Some(info) = book.lines.values_mut().find(|info| info.account == account) {
            info.registration = Some(state);
            info.touched = stamp;
            return;
        }
        if state == LineRegistration::Unregistered {
            return;
        }
        book.early.retain(|(early, _)| *early != account);
        if book.early.len() == MAX_EARLY {
            book.early.pop_front();
        }
        book.early.push_back((account, state));
    }

    pub(crate) fn reconcile(&self, view: &EngineView, mark: u64) {
        let mut book = self.inner.book();
        for info in book.lines.values_mut().filter(|info| info.touched <= mark) {
            info.registration = match view.accounts.iter().find(|(id, _)| *id == info.account) {
                Some((_, registration)) => registration.clone(),
                None => Some(LineRegistration::Failed(RegistrationFault {
                    kind: FaultKind::Other,
                    status: None,
                    text: None,
                })),
            };
        }
    }

    fn detach<F>(
        &self,
        key: &str,
        work: impl FnOnce(Arc<Inner>, String) -> F,
    ) -> EngineFuture<'static>
    where
        F: Future<Output = Result<(), EngineFailure>> + Send + 'static,
    {
        let (done, finished) = oneshot::channel();
        let (seq, previous) = {
            let mut book = self.inner.book();
            book.next_op += 1;
            let seq = book.next_op;
            let previous = book.tails.insert(key.to_owned(), (seq, finished));
            (seq, previous.map(|(_, previous)| previous))
        };
        let (answer, answered) = oneshot::channel();
        let job = work(Arc::clone(&self.inner), key.to_owned());
        let inner = Arc::clone(&self.inner);
        let key = key.to_owned();
        self.runtime.spawn(async move {
            if let Some(previous) = previous {
                let _ = previous.await;
            }
            let outcome = job.await;
            {
                let mut book = inner.book();
                if book.tails.get(&key).is_some_and(|(tail, _)| *tail == seq) {
                    book.tails.remove(&key);
                }
            }
            let _ = done.send(());
            let _ = answer.send(outcome);
        });
        Box::pin(async move {
            answered
                .await
                .unwrap_or_else(|_| Err(EngineFailure(ADAPTER_STOPPED.to_owned())))
        })
    }
}

impl AccountEngine for Lines {
    fn apply<'a>(
        &'a self,
        key: &'a str,
        line: &'a Line,
        credentials: SipCredentials,
    ) -> EngineFuture<'a> {
        let planned = account_config(line, credentials);
        let target = Target {
            aor: line.account.aor.clone(),
            dial_port: planned.as_ref().ok().and(line.account.sip_server.port),
            auth_user: planned
                .as_ref()
                .ok()
                .and_then(|config| config.auth_user.clone()),
        };
        self.detach(key, move |inner, key| async move {
            inner.apply(&key, planned, target).await
        })
    }

    fn remove<'a>(&'a self, key: &'a str) -> EngineFuture<'a> {
        self.detach(key, |inner, key| async move { inner.remove(&key).await })
    }
}

fn failure(error: &EngineError) -> EngineFailure {
    EngineFailure(error.to_string())
}

impl Inner {
    fn book(&self) -> MutexGuard<'_, Book> {
        self.book.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn current(&self, key: &str) -> Option<EngineAccount> {
        self.book().lines.get(key).map(|info| info.account)
    }

    fn record(&self, key: &str, account: EngineAccount, target: Target) {
        let mut book = self.book();
        let registration = book
            .early
            .iter()
            .position(|(early, _)| *early == account)
            .and_then(|index| book.early.remove(index))
            .map(|(_, state)| state);
        let kept = book
            .lines
            .get(key)
            .filter(|info| info.account == account)
            .and_then(|info| info.registration.clone());
        book.stamp += 1;
        let touched = book.stamp;
        book.lines.insert(
            key.to_owned(),
            LineInfo {
                account,
                aor: target.aor,
                dial_port: target.dial_port,
                auth_user: target.auth_user,
                registration: registration.or(kept),
                touched,
            },
        );
    }

    fn forget(&self, key: &str, account: EngineAccount) {
        let mut book = self.book();
        if book
            .lines
            .get(key)
            .is_some_and(|info| info.account == account)
        {
            book.lines.remove(key);
        }
    }

    async fn apply(
        &self,
        key: &str,
        planned: Result<AccountConfig, Refusal>,
        target: Target,
    ) -> Result<(), EngineFailure> {
        let existing = self.current(key);
        let config = match planned {
            Ok(config) => config,
            Err(refusal) => {
                if existing.is_some() {
                    self.remove(key).await?;
                }
                return Err(EngineFailure(refusal.to_string()));
            }
        };
        if let Some(account) = existing {
            match self.port.update(account, config.clone()).await {
                Ok(()) => {
                    self.record(key, account, target);
                    return Ok(());
                }
                Err(EngineError::UnknownAccount) => self.forget(key, account),
                Err(error) => return Err(failure(&error)),
            }
        }
        let account = self
            .port
            .register(config)
            .await
            .map_err(|error| failure(&error))?;
        self.record(key, account, target);
        Ok(())
    }

    async fn remove(&self, key: &str) -> Result<(), EngineFailure> {
        let Some(account) = self.current(key) else {
            return Ok(());
        };
        match self.port.unregister(account).await {
            Ok(()) | Err(EngineError::UnknownAccount | EngineError::Stopped) => {
                self.forget(key, account);
                Ok(())
            }
            Err(error) => Err(failure(&error)),
        }
    }
}

#[cfg(test)]
#[path = "lines_tests.rs"]
mod tests;
