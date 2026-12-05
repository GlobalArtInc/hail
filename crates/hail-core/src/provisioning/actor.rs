use std::collections::BTreeMap;
use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use hail_proto::capabilities::Capability;
use hail_proto::discovery::Issuer;
use hail_proto::profile::Profile;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;

use crate::auth::{AuthError, Clock, SecretStore, Session};
use crate::provisioning::api::{Api, ApiFailure, Fetch};
use crate::provisioning::backoff::Backoff;
use crate::provisioning::cache::Cache;
use crate::provisioning::engine::AccountEngine;
use crate::provisioning::plan::{Applied, Entry};
use crate::provisioning::state::{
    Cause, LineState, ProvisionedAccount, ProvisioningStatus, Shared,
};
use crate::provisioning::stream::Listener;
use crate::provisioning::timer::{Sleep, Timer};

const SCHEMA_VERSION: u32 = 1;
const DEFAULT_GRACE_DAYS: u32 = 7;
const SECONDS_PER_DAY: u64 = 86_400;
const MAX_PROBLEMS: usize = 16;

pub(crate) enum Command {
    Sync(oneshot::Sender<()>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Source {
    Server,
    Cache,
}

pub(super) struct Loaded {
    pub(super) profile: Profile,
    pub(super) etag: Option<String>,
    pub(super) last_contact: SystemTime,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Intervals {
    pub(crate) poll: Duration,
    pub(crate) fallback_poll: Duration,
    pub(crate) retry_min: Duration,
    pub(crate) retry_max: Duration,
}

pub(crate) struct Parts {
    pub(crate) session: Session,
    pub(crate) api: Api,
    pub(crate) cache: Cache,
    pub(crate) engine: Arc<dyn AccountEngine>,
    pub(crate) timer: Arc<dyn Timer>,
    pub(crate) intervals: Intervals,
    pub(crate) shared: Arc<Shared>,
}

struct AbortOnDrop(JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub(crate) struct Actor {
    pub(super) issuer: Issuer,
    pub(super) session: Session,
    pub(super) api: Api,
    pub(super) cache: Cache,
    pub(super) secrets: Arc<dyn SecretStore>,
    pub(super) engine: Arc<dyn AccountEngine>,
    pub(super) clock: Arc<dyn Clock>,
    pub(super) timer: Arc<dyn Timer>,
    pub(super) intervals: Intervals,
    pub(super) capabilities: Vec<Capability>,
    pub(super) shared: Arc<Shared>,
    pub(super) applied: BTreeMap<String, Applied>,
    pub(super) states: BTreeMap<String, LineState>,
    pub(super) entries: Vec<Entry>,
    pub(super) loaded: Option<Loaded>,
    pub(super) grace_expired: bool,
    failures: Backoff,
    failing: bool,
    next_sync: Instant,
    status: ProvisioningStatus,
    problems: Vec<String>,
    listener: Option<AbortOnDrop>,
}

async fn revocation(revoked: &mut watch::Receiver<Option<Cause>>) -> Cause {
    let cause = revoked
        .wait_for(Option::is_some)
        .await
        .map(|cause| cause.unwrap_or(Cause::SessionEnded));
    match cause {
        Ok(cause) => cause,
        Err(_) => std::future::pending().await,
    }
}

impl Actor {
    pub(crate) fn new(parts: Parts) -> Actor {
        let client = parts.session.client();
        Actor {
            issuer: parts.session.issuer().clone(),
            secrets: Arc::clone(client.secrets()),
            clock: Arc::clone(client.clock()),
            capabilities: client.capabilities().to_vec(),
            next_sync: parts.timer.now(),
            failures: Backoff::new(parts.intervals.retry_min, parts.intervals.retry_max),
            session: parts.session,
            api: parts.api,
            cache: parts.cache,
            engine: parts.engine,
            timer: parts.timer,
            intervals: parts.intervals,
            shared: parts.shared,
            applied: BTreeMap::new(),
            states: BTreeMap::new(),
            entries: Vec::new(),
            loaded: None,
            grace_expired: false,
            failing: true,
            status: ProvisioningStatus::Starting,
            problems: Vec::new(),
            listener: None,
        }
    }

    pub(crate) async fn run(
        mut self,
        mut commands: mpsc::Receiver<Command>,
        listener: Listener,
    ) -> Result<(), AuthError> {
        self.listener = Some(AbortOnDrop(tokio::spawn(listener.run())));
        let mut revoked = self.shared.revoked.subscribe();
        let mut connected = self.shared.connected.subscribe();
        self.start_from_cache().await;
        self.sync().await;
        loop {
            let poll = self.timer.sleep_until(self.next_sync);
            let grace: Sleep = match self.grace_deadline() {
                Some(deadline) => self.timer.sleep_until(deadline),
                None => Box::pin(std::future::pending()),
            };
            tokio::select! {
                biased;
                cause = revocation(&mut revoked) => return self.end(cause).await,
                command = commands.recv() => match command {
                    Some(Command::Sync(reply)) => {
                        self.sync().await;
                        let _ = reply.send(());
                    }
                    None => return Ok(()),
                },
                () = self.shared.changed.notified() => self.sync().await,
                Ok(()) = connected.changed() => {
                    let now_connected = *connected.borrow_and_update();
                    self.reschedule(now_connected);
                }
                () = poll => self.sync().await,
                () = grace => self.check_grace().await,
            }
        }
    }

    pub(super) async fn preempt<T>(&self, work: impl Future<Output = T>) -> Option<T> {
        let mut revoked = self.shared.revoked.subscribe();
        tokio::select! {
            biased;
            _ = revocation(&mut revoked) => None,
            value = work => Some(value),
        }
    }

    pub(super) fn revoked(&self) -> bool {
        self.shared.revocation().is_some()
    }

    pub(super) fn problem(&mut self, text: String) {
        if self.problems.len() == MAX_PROBLEMS {
            self.problems.remove(0);
        }
        self.problems.push(text);
    }

    async fn start_from_cache(&mut self) {
        let cached = match self.cache.profile().await {
            Ok(Some(cached)) => cached,
            Ok(None) => return,
            Err(error) => {
                self.problem(format!("the cached profile cannot be read: {error}"));
                return;
            }
        };
        let profile = match Profile::peek_schema_version(&cached.body) {
            Ok(SCHEMA_VERSION) => serde_json::from_str::<Profile>(&cached.body).ok(),
            _ => None,
        };
        let Some(profile) = profile else {
            self.problem("the cached profile cannot be used".to_owned());
            return;
        };
        self.loaded = Some(Loaded {
            profile,
            etag: cached.etag,
            last_contact: cached.last_contact,
        });
        if self.grace_left() == Some(Duration::ZERO) {
            self.pause().await;
        } else {
            self.apply(Source::Cache).await;
        }
        self.publish();
    }

    async fn sync(&mut self) {
        if self.revoked() {
            return;
        }
        let etag = self.loaded.as_ref().and_then(|loaded| loaded.etag.clone());
        let Some(outcome) = self.preempt(self.api.profile(etag.as_deref())).await else {
            return;
        };
        match outcome {
            Ok(Fetch::Profile { body, etag }) => self.received(&body, etag).await,
            Ok(Fetch::NotModified) => self.not_modified().await,
            Err(ApiFailure::SessionEnded) => {
                self.shared.revoke(Cause::SessionEnded);
                return;
            }
            Err(ApiFailure::Unreachable) => self.failed(None),
            Err(ApiFailure::Refused { status }) => {
                self.failed(Some(format!(
                    "the profile request was refused with HTTP {status}"
                )));
            }
            Err(ApiFailure::Invalid) => {
                self.failed(Some("the profile response is not valid".to_owned()));
            }
        }
        self.publish();
    }

    async fn received(&mut self, body: &str, etag: Option<String>) {
        match Profile::peek_schema_version(body) {
            Ok(SCHEMA_VERSION) => {}
            Ok(_) => {
                self.contact().await;
                self.succeeded();
                self.status = ProvisioningStatus::UpdateRequired;
                self.apply(Source::Server).await;
                return;
            }
            Err(_) => {
                self.failed(Some("the profile is not valid JSON".to_owned()));
                return;
            }
        }
        let Ok(profile) = serde_json::from_str::<Profile>(body) else {
            self.failed(Some(
                "the profile does not have the expected shape".to_owned(),
            ));
            return;
        };
        let now = self.clock.wall();
        if let Err(error) = self.cache.save_profile(body, etag.as_deref(), now).await {
            self.problem(format!("the profile cache cannot be written: {error}"));
        }
        self.loaded = Some(Loaded {
            profile,
            etag,
            last_contact: now,
        });
        self.succeeded();
        self.apply(Source::Server).await;
    }

    async fn not_modified(&mut self) {
        if self.loaded.is_none() {
            self.failed(Some(
                "the server answered 304 without a cached profile".to_owned(),
            ));
            return;
        }
        self.contact().await;
        self.succeeded();
        self.apply(Source::Server).await;
    }

    async fn contact(&mut self) {
        let now = self.clock.wall();
        let Some(loaded) = self.loaded.as_mut() else {
            return;
        };
        loaded.last_contact = now;
        if let Err(error) = self.cache.touch(now).await {
            self.problem(format!("the profile cache cannot be written: {error}"));
        }
    }

    fn succeeded(&mut self) {
        self.failures.reset();
        self.failing = false;
        self.grace_expired = false;
        self.problems.clear();
        self.status = ProvisioningStatus::Online;
        let interval = if *self.shared.connected.borrow() {
            self.intervals.poll
        } else {
            self.intervals.fallback_poll
        };
        self.next_sync = self.timer.now() + interval;
    }

    fn failed(&mut self, problem: Option<String>) {
        if let Some(problem) = problem {
            self.problem(problem);
        }
        self.failing = true;
        self.status = if self.grace_expired {
            ProvisioningStatus::GraceExpired
        } else {
            ProvisioningStatus::Offline
        };
        self.next_sync = self.timer.now() + self.failures.next_delay();
    }

    fn reschedule(&mut self, connected: bool) {
        if !connected && !self.failing {
            let fallback = self.timer.now() + self.intervals.fallback_poll;
            self.next_sync = self.next_sync.min(fallback);
        }
    }

    fn grace_left(&self) -> Option<Duration> {
        let loaded = self.loaded.as_ref()?;
        let days = loaded
            .profile
            .policy
            .offline_grace_days
            .unwrap_or(DEFAULT_GRACE_DAYS);
        let grace = Duration::from_secs(u64::from(days) * SECONDS_PER_DAY);
        let away = self
            .clock
            .wall()
            .duration_since(loaded.last_contact)
            .unwrap_or_default();
        Some(grace.saturating_sub(away))
    }

    fn grace_deadline(&self) -> Option<Instant> {
        if !self.failing || self.grace_expired {
            return None;
        }
        self.grace_left().map(|left| self.timer.now() + left)
    }

    async fn check_grace(&mut self) {
        if self.grace_left() == Some(Duration::ZERO) {
            self.pause().await;
            self.publish();
        }
    }

    async fn pause(&mut self) {
        self.grace_expired = true;
        self.status = ProvisioningStatus::GraceExpired;
        self.suspend_lines().await;
    }

    async fn end(&mut self, cause: Cause) -> Result<(), AuthError> {
        self.listener = None;
        let complete = self.wipe().await;
        self.status = match cause {
            Cause::SignedOut => ProvisioningStatus::SignedOut { complete },
            Cause::SessionEnded | Cause::SessionRevoked | Cause::DeviceRevoked => {
                ProvisioningStatus::Revoked { complete }
            }
        };
        self.publish();
        let signed_out = self.session.sign_out().await;
        if let Err(error) = &signed_out {
            self.problem(format!("the session could not be signed out: {error}"));
            self.publish();
        }
        match cause {
            Cause::SignedOut => signed_out,
            Cause::SessionEnded | Cause::SessionRevoked | Cause::DeviceRevoked => Ok(()),
        }
    }

    pub(super) fn publish(&self) {
        let accounts = self.accounts();
        let status = self.status;
        let problems = self.problems.clone();
        self.shared.update(|snapshot| {
            snapshot.status = status;
            snapshot.accounts = accounts;
            snapshot.problems = problems;
        });
    }

    fn accounts(&self) -> Vec<ProvisionedAccount> {
        self.entries
            .iter()
            .map(|entry| match entry {
                Entry::Line { id, label } => ProvisionedAccount {
                    id: Some(id.clone()),
                    label: Some(label.clone()),
                    state: if self.grace_expired {
                        LineState::Paused
                    } else {
                        self.states.get(id).cloned().unwrap_or(LineState::Pending)
                    },
                },
                Entry::NeedsUpdate { id, label, reason } => ProvisionedAccount {
                    id: id.clone(),
                    label: label.clone(),
                    state: LineState::NeedsUpdate(reason.clone()),
                },
            })
            .collect()
    }
}
