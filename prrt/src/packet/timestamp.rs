use std::time::{SystemTime, UNIX_EPOCH};

pub struct Timestamp {
    ts: SystemTime
}

impl Timestamp {
    
    #[inline(always)]
    pub fn now() -> Self {
        Self { ts: SystemTime::now() }
    }

    /// u32 microsecond timestamp
    /// Wraps roughly every 71m35s ~ 1h11m
    /// the max RTT is defined by this value.
    /// For longer RTTs, we can either use a larger bitlength or lower resolution.
    pub fn timestamp_u32(&self) -> u32 {
        self.ts.duration_since(UNIX_EPOCH)
        .unwrap().as_micros() as u32
    }
}

