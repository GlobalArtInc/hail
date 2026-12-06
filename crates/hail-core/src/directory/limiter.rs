use std::collections::VecDeque;
use std::time::{Duration, Instant};

pub const WINDOW: Duration = Duration::from_secs(60);
pub const MAX_PER_WINDOW: usize = 60;
pub const DEFAULT_RETRY_AFTER: Duration = Duration::from_secs(10);
pub const MAX_RETRY_AFTER: Duration = Duration::from_secs(300);

#[derive(Debug, Default)]
pub(crate) struct Limiter {
    sent: VecDeque<Instant>,
    blocked_until: Option<Instant>,
}

impl Limiter {
    pub(crate) fn admit(&mut self, now: Instant) -> Result<(), Duration> {
        if let Some(until) = self.blocked_until {
            if until > now {
                return Err(until - now);
            }
            self.blocked_until = None;
        }
        while self
            .sent
            .front()
            .is_some_and(|first| now.saturating_duration_since(*first) >= WINDOW)
        {
            self.sent.pop_front();
        }
        if self.sent.len() >= MAX_PER_WINDOW
            && let Some(first) = self.sent.front()
        {
            return Err((*first + WINDOW).saturating_duration_since(now));
        }
        self.sent.push_back(now);
        Ok(())
    }

    pub(crate) fn block(&mut self, now: Instant, asked: Option<Duration>) -> Duration {
        let wait = asked.unwrap_or(DEFAULT_RETRY_AFTER).min(MAX_RETRY_AFTER);
        let until = now + wait;
        let effective = self
            .blocked_until
            .map_or(until, |current| current.max(until));
        self.blocked_until = Some(effective);
        effective.saturating_duration_since(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_admits_a_fixed_number_of_requests_and_then_reopens() {
        let start = Instant::now();
        let mut limiter = Limiter::default();
        for _ in 0..MAX_PER_WINDOW {
            limiter.admit(start).unwrap();
        }
        assert_eq!(limiter.admit(start), Err(WINDOW));
        assert_eq!(
            limiter.admit(start + Duration::from_secs(59)),
            Err(Duration::from_secs(1))
        );
        limiter.admit(start + WINDOW).unwrap();
    }

    #[test]
    fn a_server_delay_blocks_until_it_ends_and_is_capped() {
        let start = Instant::now();
        let mut limiter = Limiter::default();
        assert_eq!(
            limiter.block(start, Some(Duration::from_secs(5))),
            Duration::from_secs(5)
        );
        assert_eq!(
            limiter.admit(start + Duration::from_secs(2)),
            Err(Duration::from_secs(3))
        );
        limiter.admit(start + Duration::from_secs(5)).unwrap();
        assert_eq!(
            limiter.block(start, Some(Duration::from_secs(86_400))),
            MAX_RETRY_AFTER
        );
        assert_eq!(limiter.block(start, None), MAX_RETRY_AFTER);
        assert_eq!(
            limiter.admit(start + Duration::from_secs(1)),
            Err(MAX_RETRY_AFTER - Duration::from_secs(1))
        );
    }
}
