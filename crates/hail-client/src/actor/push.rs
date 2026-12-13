mod device;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use hail_core::call_model::CallId;
use hail_core::provisioning::ProvisioningStatus;
use serde_json::Value;
use tokio::sync::watch;

use super::{Actor, Reply, SessionState, Work};
use crate::engine::EngineAccount;
use crate::error::ErrorCode;
use crate::request::PushWake;
use crate::wire::Notice;

pub(super) use device::{DeviceSync, DeviceTarget};

const WAKE_WINDOW: Duration = Duration::from_secs(25);
const WAKE_SPACING: Duration = Duration::from_secs(1);
const REMEMBERED_WAKES: usize = 16;
const MAX_OPEN_WAKES: usize = 32;
const MAX_QUEUED_WAKES: usize = 4;

struct Wake {
    wake_id: String,
    accepted: Instant,
    generation: u64,
    session: Option<u64>,
    applied: Option<EngineAccount>,
    earlier: BTreeSet<CallId>,
    called: bool,
}

pub(super) struct Wakes {
    open: BTreeMap<String, Wake>,
    handled: VecDeque<String>,
    generation: u64,
    kept: watch::Sender<BTreeSet<String>>,
}

enum Target {
    Edge,
    Later,
    Other,
    Unknown,
}

impl Wakes {
    pub(super) fn new() -> Wakes {
        Wakes {
            open: BTreeMap::new(),
            handled: VecDeque::new(),
            generation: 0,
            kept: watch::Sender::new(BTreeSet::new()),
        }
    }

    pub(super) fn kept(&self) -> watch::Receiver<BTreeSet<String>> {
        self.kept.subscribe()
    }

    fn handled(&self, wake_id: &str) -> bool {
        self.handled.iter().any(|handled| handled == wake_id)
    }

    fn admit(&self, account: &str, now: Instant, queued: bool) -> Result<(), ErrorCode> {
        match self.open.get(account) {
            Some(open) if now.saturating_duration_since(open.accepted) < WAKE_SPACING => {
                tracing::info!("a push wake came within a second of the last one for its line");
                Err(ErrorCode::Busy)
            }
            Some(_) => Ok(()),
            None if self.open.len() >= MAX_OPEN_WAKES => {
                tracing::warn!("a push wake was refused because too many wake windows are open");
                Err(ErrorCode::Busy)
            }
            None if queued
                && self
                    .open
                    .values()
                    .filter(|wake| wake.session.is_none())
                    .count()
                    >= MAX_QUEUED_WAKES =>
            {
                tracing::warn!(
                    "a push wake was refused because too many wakes wait for the session"
                );
                Err(ErrorCode::Busy)
            }
            None => Ok(()),
        }
    }

    fn remember(&mut self, wake_id: String) {
        if self.handled.len() == REMEMBERED_WAKES {
            self.handled.pop_front();
        }
        self.handled.push_back(wake_id);
    }

    fn publish(&self) {
        let kept: BTreeSet<String> = self
            .open
            .iter()
            .filter(|(_, wake)| wake.session.is_some())
            .map(|(account, _)| account.clone())
            .collect();
        self.kept.send_if_modified(|current| {
            if *current == kept {
                return false;
            }
            *current = kept;
            true
        });
    }
}

impl Actor {
    pub(super) fn push_wake(&mut self, args: PushWake, reply: Reply) {
        let outcome = self.wake(args);
        self.answer(reply, outcome);
    }

    fn wake(&mut self, args: PushWake) -> Result<Value, ErrorCode> {
        if !args.usable() {
            tracing::warn!("a push wake with an unusable id was refused");
            return Err(ErrorCode::InvalidArgument);
        }
        let PushWake {
            account_id,
            wake_id,
        } = args;
        if self.wakes.handled(&wake_id) {
            tracing::debug!("a repeated push wake was ignored");
            return Ok(Value::Null);
        }
        let session = match self.wake_target(&account_id) {
            Target::Unknown => return Err(ErrorCode::NotFound),
            Target::Other => return Err(ErrorCode::InvalidArgument),
            Target::Later => None,
            Target::Edge => Some(self.session_epoch),
        };
        let epoch = self.session_epoch;
        let stale = self
            .wakes
            .open
            .get(&account_id)
            .is_some_and(|open| open.session.is_some_and(|bound| bound != epoch));
        if stale {
            self.wakes.open.remove(&account_id);
        }
        let timer = Arc::clone(&self.provisioning_config.timer);
        let now = timer.now();
        let queued = !matches!(self.session, SessionState::SignedIn { .. });
        self.wakes.admit(&account_id, now, queued)?;
        let earlier = self.calls_on(&account_id);
        self.wakes.generation += 1;
        let generation = self.wakes.generation;
        let wake = self
            .wakes
            .open
            .entry(account_id.clone())
            .or_insert_with(|| Wake {
                wake_id: String::new(),
                accepted: now,
                generation,
                session: None,
                applied: None,
                earlier: BTreeSet::new(),
                called: false,
            });
        wake.wake_id.clone_from(&wake_id);
        wake.accepted = now;
        wake.generation = generation;
        wake.session = session;
        wake.earlier = earlier;
        wake.called = false;
        self.wakes.remember(wake_id);
        let deadline = timer.sleep_until(now + WAKE_WINDOW);
        self.work.spawn(async move {
            deadline.await;
            Work::WakeEnded {
                account: account_id,
                generation,
            }
        });
        tracing::info!("a push wake opened a wake window");
        self.settle_wakes();
        self.apply_wakes();
        Ok(Value::Null)
    }

    fn calls_on(&self, account: &str) -> BTreeSet<CallId> {
        self.calls
            .meta
            .iter()
            .filter(|(_, meta)| meta.account_id == account)
            .map(|(id, _)| *id)
            .collect()
    }

    fn wake_target(&self, account: &str) -> Target {
        match &self.session {
            SessionState::Restoring | SessionState::Unrestored => return Target::Later,
            SessionState::SignedIn { .. } => {
                if let Some(provisioning) = &self.provisioning {
                    let snapshot = provisioning.snapshot();
                    let entry = snapshot
                        .accounts
                        .iter()
                        .find(|entry| entry.id.as_deref() == Some(account));
                    match entry {
                        Some(entry) if entry.edge => return Target::Edge,
                        Some(_) => return Target::Other,
                        None if snapshot.status == ProvisioningStatus::Starting => {
                            return Target::Later;
                        }
                        None => {}
                    }
                }
            }
            SessionState::None
            | SessionState::PersonalOnly
            | SessionState::SigningOut(_)
            | SessionState::Revoked(_) => {}
        }
        let manual = self.manual.snapshot();
        if manual
            .accounts
            .iter()
            .any(|entry| entry.id.as_deref() == Some(account))
        {
            Target::Other
        } else {
            Target::Unknown
        }
    }

    pub(super) fn apply_wakes(&mut self) {
        if self.wakes.open.is_empty() {
            return;
        }
        let signed_in = matches!(self.session, SessionState::SignedIn { .. });
        let epoch = self.session_epoch;
        let open: Vec<(String, Option<u64>)> = self
            .wakes
            .open
            .iter()
            .map(|(account, wake)| (account.clone(), wake.session))
            .collect();
        let mut gone = Vec::new();
        for (account, session) in open {
            match session {
                Some(session) if signed_in && session == epoch => {
                    if matches!(self.wake_target(&account), Target::Other | Target::Unknown)
                        && let Some(wake) = self.wakes.open.remove(&account)
                    {
                        tracing::info!("a woken line is no longer an edge line; its window closed");
                        gone.extend(wake.applied);
                    }
                }
                Some(_) => {
                    self.wakes.open.remove(&account);
                    tracing::debug!("a wake window of an ended session was closed");
                }
                None => match self.wake_target(&account) {
                    Target::Edge => {
                        if let Some(wake) = self.wakes.open.get_mut(&account) {
                            wake.session = Some(epoch);
                        }
                    }
                    Target::Later => {}
                    Target::Other | Target::Unknown => {
                        self.wakes.open.remove(&account);
                        tracing::info!("a queued push wake names no edge line and was dropped");
                    }
                },
            }
        }
        if self.background() && !self.calling() {
            let lines = self.lines.view();
            for line in gone {
                if lines.values().any(|info| info.account == line) {
                    self.switch_line(line, false);
                }
            }
        }
        if self.background() {
            let lines = self.lines.view();
            let mut switches = Vec::new();
            for (account, wake) in &mut self.wakes.open {
                if wake.session.is_none() {
                    continue;
                }
                let Some(line) = lines.get(account) else {
                    continue;
                };
                if wake.applied != Some(line.account) {
                    wake.applied = Some(line.account);
                    switches.push(line.account);
                }
            }
            for line in switches {
                self.switch_line(line, true);
            }
        }
        self.wakes.publish();
    }

    pub(super) fn kept_lines(&mut self) -> Vec<EngineAccount> {
        let lines = self.lines.view();
        let live = matches!(self.session, SessionState::SignedIn { .. });
        let epoch = self.session_epoch;
        let mut kept = Vec::new();
        for (account, wake) in &mut self.wakes.open {
            let line = lines
                .get(account)
                .filter(|_| live && wake.session == Some(epoch));
            wake.applied = line.map(|line| line.account);
            kept.extend(wake.applied);
        }
        kept
    }

    pub(super) fn settle_wakes(&mut self) {
        if self.wakes.open.is_empty() {
            return;
        }
        let mut calling: BTreeMap<&str, BTreeSet<CallId>> = BTreeMap::new();
        for (id, meta) in &self.calls.meta {
            calling
                .entry(meta.account_id.as_str())
                .or_default()
                .insert(*id);
        }
        let before = self.wakes.open.len();
        self.wakes.open.retain(|account, wake| {
            let up = calling.get(account.as_str());
            wake.earlier
                .retain(|id| up.is_some_and(|up| up.contains(id)));
            let later = up.is_some_and(|up| up.iter().any(|id| !wake.earlier.contains(id)));
            if later {
                wake.called = true;
                return true;
            }
            !wake.called
        });
        if self.wakes.open.len() != before {
            tracing::info!("the call on a woken line ended, and so did its wake window");
            self.wakes.publish();
        }
    }

    pub(super) fn clear_wakes(&mut self) {
        if self.wakes.open.is_empty() {
            return;
        }
        self.wakes.open.clear();
        self.wakes.publish();
    }

    pub(super) fn wake_ended(&mut self, account: String, generation: u64) {
        let ends = self
            .wakes
            .open
            .get(&account)
            .is_some_and(|wake| wake.generation == generation && !wake.called);
        if !ends {
            return;
        }
        let Some(wake) = self.wakes.open.remove(&account) else {
            return;
        };
        self.wakes.publish();
        let live = matches!(self.session, SessionState::SignedIn { .. })
            && wake.session == Some(self.session_epoch);
        if !live {
            tracing::debug!("a wake window ended before its line was known");
            return;
        }
        tracing::info!("a wake window ended without a call");
        let line = self.lines.view().get(&account).map(|line| line.account);
        if self.background()
            && !self.calling()
            && let Some(line) = line
        {
            self.switch_line(line, false);
        }
        self.refresh();
        self.publisher.notice(Notice::WakeExpired {
            account_id: account,
            wake_id: wake.wake_id,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actor::tests::Harness;

    fn window(session: Option<u64>, accepted: Instant) -> Wake {
        Wake {
            wake_id: "w-0".to_owned(),
            accepted,
            generation: 0,
            session,
            applied: Some(EngineAccount(9)),
            earlier: BTreeSet::new(),
            called: true,
        }
    }

    fn filled(count: usize, session: Option<u64>, accepted: Instant) -> Wakes {
        let mut wakes = Wakes::new();
        for index in 0..count {
            wakes
                .open
                .insert(format!("edge-{index}"), window(session, accepted));
        }
        wakes
    }

    #[test]
    fn a_new_window_past_the_caps_is_busy_and_an_open_one_may_be_extended() {
        let now = Instant::now();
        let earlier = now.checked_sub(WAKE_SPACING).unwrap();
        let signed_in = filled(MAX_OPEN_WAKES, Some(1), earlier);
        assert_eq!(signed_in.admit("edge-32", now, false), Err(ErrorCode::Busy));
        assert_eq!(signed_in.admit("edge-0", now, false), Ok(()));
        let almost = filled(MAX_OPEN_WAKES - 1, Some(1), earlier);
        assert_eq!(almost.admit("edge-31", now, false), Ok(()));
        let fresh = filled(1, Some(1), now);
        assert_eq!(fresh.admit("edge-0", now, false), Err(ErrorCode::Busy));
        let queued = filled(MAX_QUEUED_WAKES, None, earlier);
        assert_eq!(queued.admit("edge-4", now, true), Err(ErrorCode::Busy));
        assert_eq!(queued.admit("edge-0", now, true), Ok(()));
        assert_eq!(queued.admit("edge-4", now, false), Ok(()));
        let bound = filled(MAX_QUEUED_WAKES, Some(1), earlier);
        assert_eq!(bound.admit("edge-4", now, true), Ok(()));
    }

    fn wake(harness: &mut Harness, wake_id: &str) -> Result<Value, ErrorCode> {
        harness.actor.wake(PushWake {
            account_id: "edge-1".to_owned(),
            wake_id: wake_id.to_owned(),
        })
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_wake_while_the_next_session_restores_is_queued_not_closed_as_stale() {
        let mut harness = Harness::start().await;
        let earlier = Instant::now().checked_sub(WAKE_SPACING).unwrap();
        harness.actor.session = SessionState::Restoring;
        let epoch = harness.actor.session_epoch;
        harness
            .actor
            .wakes
            .open
            .insert("edge-1".to_owned(), window(Some(epoch), earlier));
        assert_eq!(wake(&mut harness, "w-1"), Ok(Value::Null));
        let queued = &harness.actor.wakes.open["edge-1"];
        assert_eq!(queued.session, None);
        assert_eq!(queued.wake_id, "w-1");
        assert!(!queued.called);
        assert_eq!(queued.applied, Some(EngineAccount(9)));

        harness.actor.session_epoch = epoch + 1;
        harness
            .actor
            .wakes
            .open
            .insert("edge-1".to_owned(), window(Some(epoch), Instant::now()));
        assert_eq!(wake(&mut harness, "w-2"), Ok(Value::Null));
        let fresh = &harness.actor.wakes.open["edge-1"];
        assert_eq!((fresh.session, fresh.applied), (None, None));
        assert_eq!(fresh.wake_id, "w-2");
        harness.stop().await;
    }
}
