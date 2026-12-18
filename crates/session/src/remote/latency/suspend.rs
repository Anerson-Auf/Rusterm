use std::time::Duration;
use tokio::time::{Interval, MissedTickBehavior};
use windows_sys::Win32::System::WindowsProgramming::{
    QueryInterruptTime, QueryUnbiasedInterruptTime,
};

const SECOND: u64 = 10_000_000;

pub(super) struct Clock {
    ticks: Interval,
    previous: Option<u64>,
}

impl Clock {
    pub fn new() -> Self {
        let mut ticks = tokio::time::interval(Duration::from_secs(2));
        ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
        Self {
            ticks,
            previous: None,
        }
    }

    fn observe(&mut self, value: Option<u64>) -> bool {
        if let Some(value) = value
            && let Some(previous) = self.previous.replace(value)
        {
            return value.saturating_sub(previous) >= SECOND;
        }
        false
    }
}

impl super::Resume for Clock {
    async fn resumed(&mut self) {
        loop {
            self.ticks.tick().await;
            if self.observe(sample()) {
                return;
            }
        }
    }
}

fn sample() -> Option<u64> {
    let (mut before, mut active, mut after) = (0, 0, 0);
    // Both counters use 100 ns units. Only interrupt time includes time asleep.
    // SAFETY: Each call receives a writable u64 for the duration of the call.
    unsafe {
        QueryInterruptTime(&mut before);
        if QueryUnbiasedInterruptTime(&mut active) == 0 {
            return None;
        }
        QueryInterruptTime(&mut after);
    }
    bias(before, active, after)
}

fn bias(before: u64, active: u64, after: u64) -> Option<u64> {
    // Ignore a sample interrupted by suspension or a long scheduling delay.
    if after.checked_sub(before)? > SECOND / 20 {
        return None;
    }
    after.checked_sub(active)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn one_wake_per_sleep_ignores_jitter_and_invalid_samples() {
        let mut clock = Clock::new();
        assert!(!clock.observe(Some(100 * SECOND)));
        assert!(!clock.observe(Some(100 * SECOND + SECOND / 20)));
        assert!(!clock.observe(Some(100 * SECOND)));
        assert!(!clock.observe(None));
        assert!(clock.observe(Some(101 * SECOND)));
        assert!(!clock.observe(Some(101 * SECOND)));
        assert!(clock.observe(Some(1000 * SECOND)));
    }

    #[test]
    fn read_both_windows_clocks() {
        assert!((0..8).any(|_| sample().is_some()));
        assert_eq!(bias(10 * SECOND, 9 * SECOND, 10 * SECOND), Some(SECOND));
        assert_eq!(bias(0, 0, SECOND), None);
        assert_eq!(bias(0, 100, 99), None);
        assert_eq!(bias(100, 99, 99), None);
    }
}
