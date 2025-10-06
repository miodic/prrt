use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};

static CLOCK_OFFSET: AtomicI64 = AtomicI64::new(0);
static DRIFT_RATE: AtomicI64 = AtomicI64::new(0); // ppb (parts per billion)
const ONE_BILLION: i64 = 1_000_000_000;
static LAST_SYNC_TIME: AtomicU64 = AtomicU64::new(0);

pub(crate) struct ProtocolTime;

impl ProtocolTime {
    #[inline(always)]
    pub fn now() -> u64 {
        // TODO: make this feature-controllable
        Self::now_raw_micros()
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

    pub fn clock_offset() -> i64 {
        CLOCK_OFFSET.load(Ordering::Relaxed)
    }

    #[inline(always)]
    pub fn now_with_offset() -> u64 {
        let monotonic_microseconds: u64 = ProtocolTime::now_raw_micros();

        let offset_correction: i64 = CLOCK_OFFSET.load(Ordering::Relaxed);
        monotonic_microseconds.wrapping_add_signed(offset_correction)
    }

    #[inline(always)]
    pub fn now_with_offset_and_drift() -> u64 {
        let monotonic_microseconds: u64 = ProtocolTime::now_raw_micros();

        let offset_correction: i64 = CLOCK_OFFSET.load(Ordering::Relaxed);

        let last_sync = LAST_SYNC_TIME.load(Ordering::Relaxed);
        let drift_rate = DRIFT_RATE.load(Ordering::Relaxed);
        let drift_correction =
            (monotonic_microseconds.saturating_sub(last_sync) as i64 * drift_rate) / ONE_BILLION;

        monotonic_microseconds
            .wrapping_add_signed(offset_correction)
            .wrapping_add_signed(drift_correction)
    }

    pub fn is_sync() -> bool {
        LAST_SYNC_TIME.load(Ordering::Relaxed) != 0
    }

    pub fn update(offset: i64, drift_rate: i64, sync_time: u64) {
        CLOCK_OFFSET.store(offset, Ordering::Relaxed);
        DRIFT_RATE.store(drift_rate, Ordering::Relaxed);
        LAST_SYNC_TIME.store(sync_time, Ordering::Relaxed);
    }
}
