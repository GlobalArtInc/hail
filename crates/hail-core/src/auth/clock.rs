use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

pub trait Clock: Send + Sync {
    fn now(&self) -> Instant;
    fn wall(&self) -> SystemTime;
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn wall(&self) -> SystemTime {
        SystemTime::now()
    }
}

#[derive(Debug, Clone, Copy)]
struct Readings {
    now: Instant,
    wall: SystemTime,
}

#[derive(Debug)]
pub struct ManualClock {
    readings: Mutex<Readings>,
}

impl ManualClock {
    pub fn new() -> ManualClock {
        ManualClock {
            readings: Mutex::new(Readings {
                now: Instant::now(),
                wall: SystemTime::now(),
            }),
        }
    }

    fn readings(&self) -> Readings {
        *self.readings.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn update(&self, change: impl FnOnce(&mut Readings)) {
        let mut readings = self.readings.lock().unwrap_or_else(PoisonError::into_inner);
        change(&mut readings);
    }

    pub fn advance(&self, by: Duration) {
        self.update(|readings| {
            readings.now = readings
                .now
                .checked_add(by)
                .expect("the manual clock cannot move past the platform's latest instant");
            readings.wall = readings
                .wall
                .checked_add(by)
                .expect("the manual clock cannot move past the platform's latest time");
        });
    }

    pub fn sleep(&self, by: Duration) {
        self.update(|readings| {
            readings.wall = readings
                .wall
                .checked_add(by)
                .expect("the manual clock cannot move past the platform's latest time");
        });
    }

    pub fn set_wall_back(&self, by: Duration) {
        self.update(|readings| {
            readings.wall = readings
                .wall
                .checked_sub(by)
                .expect("the manual clock cannot move before the platform's earliest time");
        });
    }
}

impl Default for ManualClock {
    fn default() -> ManualClock {
        ManualClock::new()
    }
}

impl Clock for ManualClock {
    fn now(&self) -> Instant {
        self.readings().now
    }

    fn wall(&self) -> SystemTime {
        self.readings().wall
    }
}
