use std::time::{Duration, Instant, SystemTime};

use hail_proto::Secret;
use subtle::ConstantTimeEq;

use crate::auth::clock::Clock;

const REFRESH_MARGIN: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy)]
pub(crate) struct Started {
    instant: Instant,
    wall: SystemTime,
}

impl Started {
    pub(crate) fn now(clock: &dyn Clock) -> Started {
        Started {
            instant: clock.now(),
            wall: clock.wall(),
        }
    }
}

pub(crate) struct Access {
    token: Secret,
    refresh_at: Instant,
    refresh_at_wall: Option<SystemTime>,
}

impl Access {
    pub(crate) fn new(token: Secret, started: Started, expires_in: u64) -> Access {
        let lifetime = Duration::from_secs(expires_in);
        let usable = lifetime - REFRESH_MARGIN.min(lifetime / 2);
        Access {
            token,
            refresh_at: started.instant + usable,
            refresh_at_wall: started.wall.checked_add(usable),
        }
    }

    pub(crate) fn fresh(&self, now: Started) -> Option<Secret> {
        let by_instant = now.instant < self.refresh_at;
        let by_wall = self
            .refresh_at_wall
            .is_some_and(|refresh_at| now.wall < refresh_at);
        (by_instant && by_wall).then(|| self.token.clone())
    }

    pub(crate) fn is(&self, token: &Secret) -> bool {
        self.token
            .expose()
            .as_bytes()
            .ct_eq(token.expose().as_bytes())
            .into()
    }
}
