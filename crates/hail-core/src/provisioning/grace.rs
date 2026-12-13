use std::time::{Duration, Instant};

use crate::provisioning::actor::Actor;
use crate::provisioning::plan::Entry;
use crate::provisioning::state::{LineState, ProvisionedAccount, ProvisioningStatus};

const DEFAULT_GRACE_DAYS: u32 = 7;
const SECONDS_PER_DAY: u64 = 86_400;

impl Actor {
    pub(super) fn grace_left(&self) -> Option<Duration> {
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

    pub(super) fn grace_deadline(&self) -> Option<Instant> {
        if !self.failing || self.grace_expired {
            return None;
        }
        self.grace_left().map(|left| self.timer.now() + left)
    }

    pub(super) async fn check_grace(&mut self) {
        if self.grace_left() == Some(Duration::ZERO) {
            self.pause().await;
            self.publish();
        }
    }

    pub(super) async fn pause(&mut self) {
        self.grace_expired = true;
        self.status = ProvisioningStatus::GraceExpired;
        self.suspend_lines().await;
    }

    pub(super) fn publish(&self) {
        let accounts = self.accounts();
        let status = self.status;
        let problems = self.problems.clone();
        let profile = self.loaded.as_ref().map(|loaded| &loaded.profile);
        let user = profile.and_then(|profile| profile.user.clone());
        let push_enabled = profile
            .and_then(|profile| profile.push.as_ref())
            .is_some_and(|push| push.enabled);
        self.announce_access();
        self.shared.update(|snapshot| {
            snapshot.status = status;
            snapshot.accounts = accounts;
            snapshot.problems = problems;
            snapshot.user = user;
            snapshot.push_enabled = push_enabled;
        });
    }

    fn accounts(&self) -> Vec<ProvisionedAccount> {
        self.entries
            .iter()
            .map(|entry| match entry {
                Entry::Line { id, label, edge } => ProvisionedAccount {
                    id: Some(id.clone()),
                    label: Some(label.clone()),
                    state: if self.grace_expired {
                        LineState::Paused
                    } else {
                        self.states.get(id).cloned().unwrap_or(LineState::Pending)
                    },
                    edge: *edge,
                },
                Entry::NeedsUpdate { id, label, reason } => ProvisionedAccount {
                    id: id.clone(),
                    label: label.clone(),
                    state: LineState::NeedsUpdate(reason.clone()),
                    edge: false,
                },
            })
            .collect()
    }
}
