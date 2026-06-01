use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};

use prrt_core::types::Timestamp;

const ONE_BILLION: i64 = 1_000_000_000;

pub struct ClockState {
    pub offset: AtomicI64,
    pub drift_rate: AtomicI64,
    pub last_sync_time: AtomicU64,
}

impl ClockState {
    pub fn new() -> Self {
        Self {
            offset: AtomicI64::new(0),
            drift_rate: AtomicI64::new(0),
            last_sync_time: AtomicU64::new(0),
        }
    }

    pub fn update(&self, offset: i64, drift_rate: i64, sync_time: u64) {
        self.offset.store(offset, Ordering::Relaxed);
        self.drift_rate.store(drift_rate, Ordering::Relaxed);
        self.last_sync_time.store(sync_time, Ordering::Relaxed);
    }
    
    pub fn now_with_offset(&self) -> u64 {
        let monotonic_microseconds = ProtocolTime::now_raw_micros();
        let offset_correction = self.offset.load(Ordering::Relaxed);
        monotonic_microseconds.wrapping_add_signed(offset_correction)
    }

    pub fn is_sync(&self) -> bool {
        self.last_sync_time.load(Ordering::Relaxed) != 0
    }
}

pub struct ProtocolTime;

impl ProtocolTime {
    #[inline(always)]
    pub fn now() -> Timestamp {
        Timestamp::from_raw_micros(Self::now_raw_micros())
    }

    
    #[inline(always)]
    pub fn now_raw_micros() -> u64 {
        let mut ts = std::mem::MaybeUninit::uninit();
        unsafe {
            libc::clock_gettime(libc::CLOCK_MONOTONIC, ts.as_mut_ptr());
            let ts = ts.assume_init();
            (ts.tv_sec as u64 * 1_000_000) + (ts.tv_nsec as u64 / 1_000)
        }
    }

    #[inline(always)]
    pub fn now_raw_nanos() -> u64 {
        let mut ts = std::mem::MaybeUninit::uninit();
        unsafe {
            libc::clock_gettime(libc::CLOCK_MONOTONIC, ts.as_mut_ptr());
            let ts = ts.assume_init();
            (ts.tv_sec as u64 * 1_000_000_000) + (ts.tv_nsec as u64)
        }
    }
}
