use std::time::{Duration, Instant};

use super::NetworkState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    Quiet,
    Settle(Instant),
    Changed,
}

#[derive(Debug)]
pub(crate) struct Detector {
    debounce: Duration,
    stable: Option<NetworkState>,
    candidate: Option<(NetworkState, Instant)>,
}

impl Detector {
    pub(crate) fn new(debounce: Duration) -> Detector {
        Detector {
            debounce,
            stable: None,
            candidate: None,
        }
    }

    pub(crate) fn observe(&mut self, state: NetworkState, now: Instant) -> Step {
        let Some(stable) = &self.stable else {
            self.stable = Some(state);
            return Step::Quiet;
        };
        if *stable == state {
            self.candidate = None;
            return Step::Quiet;
        }
        let since = match &self.candidate {
            Some((candidate, since)) if *candidate == state => *since,
            _ => {
                self.candidate = Some((state, now));
                return Step::Settle(now + self.debounce);
            }
        };
        let settled = since + self.debounce;
        if now < settled {
            return Step::Settle(settled);
        }
        self.stable = Some(state);
        self.candidate = None;
        Step::Changed
    }
}
