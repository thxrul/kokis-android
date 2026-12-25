//! Thread-safe countdown sleep timer that triggers once upon expiry.
use serde::{Deserialize, Serialize};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
    time::{Duration, Instant},
};

pub const MAX_SLEEP_MINUTES: u32 = 480;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct SleepTimerStatus {
    pub active: bool,
    pub remaining_seconds: u64,
}

#[derive(Default)]
pub struct SleepTimer {
    deadline: Mutex<Option<Instant>>,
    active: AtomicBool,
}

impl SleepTimer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::Acquire)
    }

    pub fn set_minutes(&self, minutes: u32) -> Result<SleepTimerStatus, String> {
        if minutes > MAX_SLEEP_MINUTES {
            return Err(format!(
                "Sleep timer cannot exceed {MAX_SLEEP_MINUTES} minutes"
            ));
        }
        if minutes == 0 {
            if let Ok(mut guard) = self.deadline.lock() {
                *guard = None;
            }
            self.active.store(false, Ordering::Release);
            return Ok(SleepTimerStatus {
                active: false,
                remaining_seconds: 0,
            });
        }
        let duration = Duration::from_secs(u64::from(minutes) * 60);
        Ok(self.set_duration(duration))
    }

    pub fn set_duration(&self, duration: Duration) -> SleepTimerStatus {
        if duration.is_zero() {
            if let Ok(mut guard) = self.deadline.lock() {
                *guard = None;
            }
            self.active.store(false, Ordering::Release);
            return SleepTimerStatus {
                active: false,
                remaining_seconds: 0,
            };
        }
        let deadline = Instant::now() + duration;
        if let Ok(mut guard) = self.deadline.lock() {
            *guard = Some(deadline);
        }
        self.active.store(true, Ordering::Release);
        let remaining_ms = duration.as_millis();
        let remaining_seconds = remaining_ms.div_ceil(1000) as u64;
        SleepTimerStatus {
            active: true,
            remaining_seconds,
        }
    }

    pub fn status(&self) -> SleepTimerStatus {
        if !self.active.load(Ordering::Acquire) {
            return SleepTimerStatus::default();
        }
        let guard = match self.deadline.lock() {
            Ok(g) => g,
            Err(_) => return SleepTimerStatus::default(),
        };
        let Some(deadline) = *guard else {
            return SleepTimerStatus::default();
        };
        let now = Instant::now();
        if deadline > now {
            let rem_ms = deadline.saturating_duration_since(now).as_millis();
            SleepTimerStatus {
                active: true,
                remaining_seconds: rem_ms.div_ceil(1000) as u64,
            }
        } else {
            SleepTimerStatus {
                active: false,
                remaining_seconds: 0,
            }
        }
    }

    /// Returns `true` exactly once when an active sleep timer reaches zero.
    pub fn poll_expired(&self) -> bool {
        if !self.active.load(Ordering::Acquire) {
            return false;
        }
        let mut guard = match self.deadline.lock() {
            Ok(g) => g,
            Err(_) => return false,
        };
        if let Some(deadline) = *guard {
            if Instant::now() >= deadline {
                *guard = None;
                self.active.store(false, Ordering::Release);
                return true;
            }
        }
        false
    }
}
