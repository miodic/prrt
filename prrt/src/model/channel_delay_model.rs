use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use crate::types::timestamp::TimestampInnerType;

pub(crate) struct ChannelRTTAverage {
    sum: AtomicU64,
    update_count: AtomicU64,
}

impl Default for ChannelRTTAverage {
    fn default() -> Self {
        Self {
            sum: AtomicU64::new(0),
            update_count: AtomicU64::new(0),
        }
    }
}

impl ChannelRTTAverage {
    // Note: No longer needs &mut self due to interior mutability of atomics
    pub fn update(&self, rtt_sample_micros: TimestampInnerType) {
        self.update_count.fetch_add(1, Ordering::Relaxed);
        self.sum
            .fetch_add(rtt_sample_micros as TimestampInnerType, Ordering::Relaxed);
        println!("INFO: ChannelRTTAverage {:?}", self.rtt());
    }

    pub fn rtt(&self) -> Duration {
        // Atomic loads for reading current values
        let sum = self.sum.load(Ordering::Relaxed);
        let count = self.update_count.load(Ordering::Relaxed);
        let avg_micros = sum / count.max(1);
        Duration::from_micros(avg_micros)
    }
}
