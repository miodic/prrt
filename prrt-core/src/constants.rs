use core::time::Duration;

#[cfg(any(
    all(feature = "profile-tiny", feature = "profile-multimedia"),
    all(feature = "profile-tiny", feature = "profile-default"),
    all(feature = "profile-tiny", feature = "profile-throughput"),
    all(feature = "profile-tiny", feature = "profile-extreme-delay"),
    all(feature = "profile-tiny", feature = "profile-extreme-throughput"),
    all(feature = "profile-multimedia", feature = "profile-default"),
    all(feature = "profile-multimedia", feature = "profile-throughput"),
    all(feature = "profile-multimedia", feature = "profile-extreme-delay"),
    all(feature = "profile-multimedia", feature = "profile-extreme-throughput"),
    all(feature = "profile-default", feature = "profile-throughput"),
    all(feature = "profile-default", feature = "profile-extreme-delay"),
    all(feature = "profile-default", feature = "profile-extreme-throughput"),
    all(feature = "profile-throughput", feature = "profile-extreme-delay"),
    all(feature = "profile-throughput", feature = "profile-extreme-throughput"),
    all(feature = "profile-extreme-delay", feature = "profile-extreme-throughput"),
))]
compile_error!("Multiple PRRT profiles enabled! You must select exactly one profile feature (e.g., --features profile-default).");
#[cfg(not(any(
    feature = "profile-tiny",
    feature = "profile-multimedia",
    feature = "profile-default",
    feature = "profile-throughput",
    feature = "profile-extreme-delay",
    feature = "profile-extreme-throughput"
)))]
compile_error!("No PRRT profile enabled! You must select exactly one profile feature (e.g., --features profile-default).");

#[cfg(feature = "profile-tiny")]
/// ~ 8 KiB Packet Buffer
pub mod profile {
    pub const PROFILE_TARGET_THROUGHPUT_BPS: u64 = 50_000;  // 50 Kbps
    pub const MTU: usize = 64;                              // Tiny payload
    pub const PROFILE_TARGET_PACKET_SIZE: usize = MTU;      // Tiny payload
    pub const PROFILE_TARGET_DELAY_MS: u64 = 1_000;         // 1 second
    pub const TARGET_RINGBUFFER_DELAY_MS: u64 = 300;
}

#[cfg(feature = "profile-multimedia")]
/// ~ 1.5 MiB Packet Buffer
pub mod profile {
    pub const PROFILE_TARGET_THROUGHPUT_BPS: u64 = 20_000_000;  // 20 Mbps
    pub const MTU: usize = 1500;                                // Standard Ethernet MTU
    pub const PROFILE_TARGET_PACKET_SIZE: usize = MTU*9/10;     // 10% safety
    pub const PROFILE_TARGET_DELAY_MS: u64 = 500;               // 500ms, usually much smaller
    pub const TARGET_RINGBUFFER_DELAY_MS: u64 = 100;
}

#[cfg(feature = "profile-default")]
/// ~188 MiB Packet Buffer
pub mod profile {
    pub const PROFILE_TARGET_THROUGHPUT_BPS: u64 = 1_000_000_000;   // 1 Gbps
    pub const MTU: usize = 1500;                                    // Standard Ethernet MTU
    pub const PROFILE_TARGET_PACKET_SIZE: usize = MTU*9/10;         // 10% safety
    pub const PROFILE_TARGET_DELAY_MS: u64 = 1_000;                 // 1 second
    pub const TARGET_RINGBUFFER_DELAY_MS: u64 = 50;
}

#[cfg(feature = "profile-throughput")]
/// ~2.1 GiB Packet buffer
pub mod profile {
    pub const PROFILE_TARGET_THROUGHPUT_BPS: u64 = 10_000_000_000;  // 10 Gbps
    pub const MTU: usize = 9000;                                    // Jumbo Ethernet MTU
    pub const PROFILE_TARGET_PACKET_SIZE: usize = MTU*9/10;         // 10% safety
    pub const PROFILE_TARGET_DELAY_MS: u64 = 1_000;                 // 1 second
    pub const TARGET_RINGBUFFER_DELAY_MS: u64 = 30;
}

#[cfg(feature = "profile-extreme-delay")]
/// ~12 GiB Packet buffer
pub mod profile {
    pub const PROFILE_TARGET_THROUGHPUT_BPS: u64 = 100_000_000; // 100 Mbps 
    pub const MTU: usize = 1500;                                // Standard Ethernet MTU
    pub const PROFILE_TARGET_PACKET_SIZE: usize = MTU*9/10;     // 10% safety
    pub const PROFILE_TARGET_DELAY_MS: u64 = 10 * 60 * 1000;    // 10 minutes (Space)
    pub const TARGET_RINGBUFFER_DELAY_MS: u64 = 1000;
}

#[cfg(feature = "profile-extreme-throughput")]
/// ~2 GB Packet buffer
pub mod profile {
    pub const PROFILE_TARGET_THROUGHPUT_BPS: u64 = 100_000_000_000; // 100 Gbps 
    pub const MTU: usize = 65535;                                   // Super Jumbo MTU
    pub const PROFILE_TARGET_PACKET_SIZE: usize = MTU*9/10;         // 10% safety
    pub const PROFILE_TARGET_DELAY_MS: u64 = 50;                    // 100ms (Datacenter)
    pub const TARGET_RINGBUFFER_DELAY_MS: u64 = 30;
}

pub use profile::*;


pub const MAX_PPS: usize = (PROFILE_TARGET_THROUGHPUT_BPS / 8 / PROFILE_TARGET_PACKET_SIZE as u64) as usize;

pub const INITIAL_PACKET_STORE_CAPACITY: usize = {
    let cap = (MAX_PPS as u64 * PROFILE_TARGET_DELAY_MS) / 1000;
    let cap = if cap == 0 { 1 } else { cap };
    cap.next_power_of_two() as usize
};

pub const RINGBUFFER_CAPACITY: usize = {
    let cap = (MAX_PPS as u64 * TARGET_RINGBUFFER_DELAY_MS) / 1000;
    let cap = if cap == 0 { 1 } else { cap };
    cap.next_power_of_two() as usize
};

pub const EXPECTED_PACKETS_PER_TICK: usize = {
    let pkts = (MAX_PPS * PRRT_TICK_DURATION_MICROS as usize) / 1_000_000;
    if pkts*2 < 4 { 4 } else { pkts * 2 } 
};

pub const PRRT_TICK_DURATION_MICROS: u64 = 50;
pub const PRRT_TICK_DURATION: Duration = Duration::from_micros(PRRT_TICK_DURATION_MICROS);

pub const RESPONSE_DELAY: Duration = Duration::from_micros(PRRT_TICK_DURATION_MICROS * 4);
pub const RECEIVE_DELAY: Duration = Duration::from_micros(PRRT_TICK_DURATION_MICROS * 4);
pub const PACKET_LOSS_DETECTION_RTT_FACTOR: f64 = 1.2;

pub const PRRT_DEADLINE_BUFFER: Duration =
    Duration::from_micros(PRRT_TICK_DURATION_MICROS * 10);

// Start coding cycle LAZY_CYCLE_CODING_START_OFFSET before cycle needs to be send.
pub const LAZY_CYCLE_CODING_START_OFFSET: Duration = Duration::from_micros(500);

pub const BINOM_MAX: usize = 257;
pub const MAX_N: u16 = 255;
pub const NC_LIMIT: usize = 5;

// Controller, channel observation constants
pub const RX_WINDOW_CAPACITY: f64 = 1024.0;
pub const RX_MIN_WINDOW_DURATION_SEC: f64 = 0.020;
pub const RX_MIN_PACKETS: f64 = 30.0;
pub const RX_PPS_ALPHA: f64 = 0.3;
pub const RX_PPS_UPDATE_INTERVAL_NS: u64 = 2_000_000;