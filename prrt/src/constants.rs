use std::time::Duration;

pub(crate) const OS_THREAD_PRIORITY: u8 = 99;

pub(crate) const PRRT_DEADLINE_BUFFER: Duration = Duration::from_micros(50);

pub(crate) const MTU: usize = 1500;

// Decoder specific
pub(crate) const INITIAL_PACKET_STORE_CAPACITY: usize = 4096; // vibe constant
pub(crate) const DECODER_POLLING_INTERVAL: Duration = Duration::from_micros(10); // TODO: use build.rs to find an appropriate value before compiling for this.

pub(crate) const RINGBUFFER_CAPACITY: usize = 32;

// Start coding cycle LAZY_CYCLE_CODING_START_OFFSET before cycle needs to be send.
pub(crate) const LAZY_CYCLE_CODING_START_OFFSET: Duration = Duration::from_micros(500);
