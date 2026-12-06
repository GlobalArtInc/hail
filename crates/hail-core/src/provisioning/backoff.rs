use std::time::Duration;

const MAX_DOUBLINGS: u32 = 32;

#[derive(Debug, Clone)]
pub(crate) struct Backoff {
    min: Duration,
    max: Duration,
    failures: u32,
}

impl Backoff {
    pub(crate) fn new(min: Duration, max: Duration) -> Backoff {
        Backoff {
            min,
            max,
            failures: 0,
        }
    }

    pub(crate) fn reset(&mut self) {
        self.failures = 0;
    }

    pub(crate) fn next_delay(&mut self) -> Duration {
        let delay = jittered(self.ceiling(), random_unit());
        self.failures = self.failures.saturating_add(1);
        delay
    }

    fn ceiling(&self) -> Duration {
        let factor = 1u32 << self.failures.min(MAX_DOUBLINGS - 1);
        self.min.saturating_mul(factor).min(self.max)
    }
}

fn jittered(ceiling: Duration, unit: f64) -> Duration {
    let half = ceiling / 2;
    half + half.mul_f64(unit.clamp(0.0, 1.0))
}

fn random_unit() -> f64 {
    let mut bytes = [0u8; 8];
    match getrandom::fill(&mut bytes) {
        Ok(()) => (u64::from_le_bytes(bytes) >> 11) as f64 / (1u64 << 53) as f64,
        Err(_) => 1.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: Duration = Duration::from_secs(1);
    const MAX: Duration = Duration::from_secs(300);

    #[test]
    fn delays_double_within_the_jitter_band_and_stop_at_the_maximum() {
        let mut backoff = Backoff::new(MIN, MAX);
        let mut ceiling = MIN;
        for _ in 0..40 {
            let delay = backoff.next_delay();
            assert!(delay >= ceiling / 2, "{delay:?} below half of {ceiling:?}");
            assert!(delay <= ceiling, "{delay:?} above {ceiling:?}");
            ceiling = (ceiling * 2).min(MAX);
        }
        assert_eq!(ceiling, MAX);
    }

    #[test]
    fn a_reset_starts_again_from_the_minimum() {
        let mut backoff = Backoff::new(MIN, MAX);
        for _ in 0..10 {
            backoff.next_delay();
        }
        backoff.reset();
        assert!(backoff.next_delay() <= MIN);
    }

    #[test]
    fn jitter_spans_the_upper_half_of_the_ceiling() {
        assert_eq!(jittered(MIN, 0.0), MIN / 2);
        assert_eq!(jittered(MIN, 1.0), MIN);
        assert_eq!(jittered(MIN, 7.0), MIN);
    }
}
