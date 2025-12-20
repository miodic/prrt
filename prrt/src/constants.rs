use std::time::Duration;

pub(crate) const OS_THREAD_PRIORITY: u8 = 95;

pub(crate) const PRRT_TICK_DURATION_MICROS: u64 = 100;
pub(crate) const PRRT_TICK_DURATION: Duration = Duration::from_micros(PRRT_TICK_DURATION_MICROS);

pub(crate) const RESPONSE_DELAY: Duration = Duration::from_micros(PRRT_TICK_DURATION_MICROS * 4);
pub(crate) const RECEIVE_DELAY: Duration = Duration::from_micros(PRRT_TICK_DURATION_MICROS * 4);
pub(crate) const PACKET_LOSS_DETECTION_RTT_FACTOR: f64 = 1.2;

pub(crate) const PRRT_DEADLINE_BUFFER: Duration =
    Duration::from_micros(PRRT_TICK_DURATION_MICROS * 4);

// TODO: investigate this parameter !!!! it is quite sensitive.
pub(crate) const RINGBUFFER_CAPACITY: usize = 8 * PRRT_TICK_DURATION_MICROS as usize;

pub(crate) const MTU: usize = 1500;
pub(crate) const SOCKET_BATCH_SIZE: usize = 32;

// Decoder specific
pub(crate) const INITIAL_PACKET_STORE_CAPACITY: usize = 4096; // vibe constant

// Start coding cycle LAZY_CYCLE_CODING_START_OFFSET before cycle needs to be send.
pub(crate) const LAZY_CYCLE_CODING_START_OFFSET: Duration = Duration::from_micros(500);

// Tracing, set buffersizes to be sufficient for TRACE_DURATION seconds of polling with 5% safety-margin
const TRACE_DURATION: Duration = Duration::from_secs(480); // 8 minutes sounds good. Note this consumes significant amount of memory. (20gigs)
pub(crate) const TRACE_BUFFER_SIZE_POLLING: usize =
    ((TRACE_DURATION.as_micros() / PRRT_TICK_DURATION.as_micros()) as f64 * 1.05) as usize;

// Set this to how many messages you expect to send over the entire flow duration.
pub(crate) const TRACE_BUFFER_SIZE_SOURCE_MESSAGES: usize = 4 * TRACE_BUFFER_SIZE_POLLING;
pub(crate) const TRACE_BUFFER_SIZE_PARITY_MESSAGES: usize = TRACE_BUFFER_SIZE_SOURCE_MESSAGES;

pub(crate) const BINOM_MAX: usize = 257;
pub(crate) const MAX_N: u16 = 255;
pub(crate) const NC_LIMIT: usize = 5;

// Controller, channel observation constants
pub(crate) const RX_WINDOW_CAPACITY: f64 = 1024.0;
pub(crate) const RX_MIN_WINDOW_DURATION_SEC: f64 = 0.020;
pub(crate) const RX_MIN_PACKETS: f64 = 30.0;
pub(crate) const RX_PPS_ALPHA: f64 = 0.3;
pub(crate) const RX_PPS_UPDATE_INTERVAL_NS: u64 = 2_000_000;
