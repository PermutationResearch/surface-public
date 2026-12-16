//! Numbers about one phone: how fast it answers, how often it fails.

use std::collections::VecDeque;
use std::time::Duration;

use serde_json::{json, Value};

use crate::host::Memory;

const KEPT: usize = 500;

#[derive(Default)]
struct Times(VecDeque<u32>);

impl Times {
    fn add(&mut self, took: Duration) {
        if self.0.len() == KEPT {
            self.0.pop_front();
        }
        self.0.push_back(took.as_millis() as u32);
    }

    /// The time that this share of them stayed within.
    fn within(&self, share: f64) -> Option<u32> {
        let mut sorted: Vec<u32> = self.0.iter().copied().collect();
        sorted.sort_unstable();
        let index = (sorted.len() as f64 * share).ceil() as usize;
        sorted.get(index.max(1) - 1).copied()
    }
}

#[derive(Default)]
pub struct Stats {
    /// Touches and keys, without the time spent reading the screen first.
    touches: Times,
    reads: Times,
    pub worked: u64,
    pub failed: u64,
    pub crashes: u64,
    pub freezes: u64,
    /// How long the last restart took.
    pub back_after: Option<Duration>,
    pub memory: Option<Memory>,
    /// Programs waiting for a processor, over the last minute.
    pub load: Option<f64>,
}

impl Stats {
    pub fn touched(&mut self, took: Duration) {
        self.touches.add(took);
    }

    pub fn read(&mut self, took: Duration) {
        self.reads.add(took);
    }

    pub fn json(&self) -> Value {
        json!({
            "touch_ms": {"p50": self.touches.within(0.5), "p95": self.touches.within(0.95)},
            "read_ms": {"p50": self.reads.within(0.5), "p95": self.reads.within(0.95)},
            "worked": self.worked, "failed": self.failed, "crashes": self.crashes, "freezes": self.freezes,
            "restart_s": self.back_after.map(|took| took.as_secs()),
            "memory_free_mb": self.memory.map(|memory| memory.free_mb),
            "memory_total_mb": self.memory.map(|memory| memory.total_mb),
            "load": self.load,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn most_stay_within_the_time_shown() {
        let mut times = Times::default();
        assert_eq!(times.within(0.5), None);
        for ms in (1..=100).rev() {
            times.add(Duration::from_millis(ms));
        }
        assert_eq!(
            (times.within(0.5), times.within(0.95)),
            (Some(50), Some(95))
        );
        for _ in 0..KEPT {
            times.add(Duration::from_millis(7));
        }
        assert_eq!(times.within(0.95), Some(7), "old ones are forgotten");
    }
}
