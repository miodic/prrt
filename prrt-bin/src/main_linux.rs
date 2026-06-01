use lltc::{DelayConfig, LossConfig, LossKind, NetworkConfig, NetworkConfigurationScheduler};
use caps::{CapSet, Capability};
use std::{
    error::Error, process::exit, sync::{
        Arc, Barrier,
        atomic::{AtomicBool, Ordering},
    }, thread::{self, sleep}, time::{Duration, Instant, SystemTime, UNIX_EPOCH}
};

use prrt_linux::{ReceiveError, Sock};

const SENDER_PORT: u16 = 4820;
const RECEIVER_PORT: u16 = 4821;

/// Performance benchmark with timestamp tracking
fn main() {
    if let Err(e) = enable_ambient_capabilities() {
        eprintln!("Capability Initialization Failed: {}", e);
        std::process::exit(1);
    }
    // Config
    let sender_addr = format!("127.0.0.1:{}", SENDER_PORT).parse().unwrap();
    let receiver_addr = format!("127.0.0.1:{}", RECEIVER_PORT).parse().unwrap();

    let target_delay = Duration::from_millis(200);
    let target_plr = 1e-5;

    let _base_message = "Hello PRRT!";
    let messages: usize = 1000;

    let inter_packet_delay = Duration::from_millis(10);
    let mut tc_scheduler = create_tc_scheduler();

    // Define barrier for thread synchronization
    let barrier = Arc::new(Barrier::new(2));
    let barrier_clone = Arc::clone(&barrier);
    let stop_signal = Arc::new(AtomicBool::new(false));
    let stop_signal_receiver = Arc::clone(&stop_signal);

    let _receiver_thread = thread::spawn(move || {
        let mut receiver: Sock = Sock::new_receiver(receiver_addr, sender_addr).unwrap();

        // Wait for the sender to exist
        barrier_clone.wait();

        // stats
        let mut received = 0;
        let mut total_latency_ns = 0u128;
        let mut min_latency_ns = u128::MAX;
        let mut max_latency_ns = 0u128;

        loop {
            if stop_signal_receiver.load(Ordering::Relaxed) {
                break;
            }
            
            // --- UPDATED RECEIVE PATH ---
            let source_packet = match receiver.receive_with_timeout(Duration::from_secs(2)) {
                Ok(packet) => packet,
                Err(ReceiveError::Terminated) => {
                    eprintln!("PRRT socket terminated, shutting down.");
                    break;
                }
                Err(ReceiveError::Timeout) => {
                    println!("PRRT socket has no more data, shutting down.");
                    break;
                }
            };
            
            // Extract the slice from the zero-copy datagram
            let buf = source_packet.application_data_slice();
            let received_message = String::from_utf8_lossy(buf).into_owned();
            // ----------------------------

            // Parse message format: "{base_message}|INDEX|TIMESTAMP_NS"
            let split: Vec<&str> = received_message.split('|').collect();
            if split.len() >= 3 {
                let payload = split[0];
                let index_str = split[1];
                let sent_timestamp_ns: u128 = split[2].parse().unwrap_or(0);

                // Panic if variable length check fails to make it really obvious.
                let index: usize = index_str.parse().unwrap_or_else(|_| {
                    panic!("Failed to parse index from string: '{}'", index_str);
                });
                let expected_payload = "A".repeat(index % 100);
                if payload != expected_payload {
                    panic!(
                        "Data corruption detected at index {}! Expected payload of length {}, got length {}. \nExpected: '{}'\nGot: '{}'",
                        index, expected_payload.len(), payload.len(), expected_payload, payload
                    );
                }

                // Calculate elapsed time
                let current_timestamp_ns = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos();
                let elapsed_ns = current_timestamp_ns.saturating_sub(sent_timestamp_ns);
                let elapsed_ms = elapsed_ns as f64 / 1_000_000.0;

                // Update statistics
                total_latency_ns += elapsed_ns;
                min_latency_ns = min_latency_ns.min(elapsed_ns);
                max_latency_ns = max_latency_ns.max(elapsed_ns);
                received += 1;

                // Log
                let avg_latency_ns = total_latency_ns / received as u128;
                let avg_latency_ms = avg_latency_ns as f64 / 1_000_000.0;
                let min_latency_ms = min_latency_ns as f64 / 1_000_000.0;
                let max_latency_ms = max_latency_ns as f64 / 1_000_000.0;
                println!(
                    "APP Received {index:06} {received}th delay={elapsed_ms:.4}, avg={avg_latency_ms:.4}, min={min_latency_ms:.4}, max={max_latency_ms:.4}"
                );
            } else {
                eprintln!("WARN: APP Received malformed message: {}", received_message);
            }
        }
        receiver.close();
    });
    
    let mut sender: Sock = Sock::new_sender(sender_addr, receiver_addr, target_plr, target_delay)
        .expect("Failed to create sender socket!");

    // Wait for the receiver to exist, this implies sender and receiver connected
    barrier.wait();

    // Apply network configuration
    tc_scheduler.apply_next().unwrap();

    let message_start_instant = Instant::now();
    // Send messages with timestamps
    for i in 0..messages {
        if i == messages / 2 {
            // Apply new configuration at halfway point
            // tc_scheduler.apply_next().unwrap();
        }

        // Create timestamp when sending
        let send_timestamp_ns = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();

        // Format message: "Hello World!|INDEX|TIMESTAMP_NS"
        let variable_payload = "A".repeat(i % 100);
        let message_content = format!("{}|{:06}|{}", variable_payload, i, send_timestamp_ns);
        let bytes = message_content.as_bytes();

        // --- UPDATED SEND PATH ---
        // Fetch a zero-copy buffer from the pool (handles backpressure automatically)
        if let Some(mut datagram) = sender.get_tx_buffer() {
            // Check MTU limits (optional, since copy_from_slice will panic if bytes is too large)
            if bytes.len() <= datagram.capacity() {
                // Set the length of the valid application data
                datagram.set_len(bytes.len());
                // Copy data directly into the pre-allocated slice
                datagram[..bytes.len()].copy_from_slice(bytes);
                
                // Pass ownership of the datagram to the sender
                sender.send(datagram);
                
                println!(
                    "APP Send     {}: Index {:06}, Timestamp: {} ns, Size: {} bytes",
                    i + 1,
                    i,
                    send_timestamp_ns,
                    bytes.len()
                );
            } else {
                eprintln!("APP Send {}: Payload exceeds MTU!", i);
            }
        } else {
            eprintln!("APP Send {}: Dropped due to local buffer exhaustion (backpressure)", i);
        }
        // -------------------------

        // Pace the sending
        let target_time = message_start_instant + inter_packet_delay * (i as u32 + 1);
        spin_until(target_time);
    }

    // Wait for remaining messages to be processed
    sleep(target_delay * 2);
    stop_signal.store(true, Ordering::Relaxed);

    // Cleanup
    drop(tc_scheduler);
    sender.close();
    exit(0);
}

#[inline(always)]
fn spin_until(target: Instant) {
    while Instant::now() < target {
        std::hint::spin_loop();
    }
}

fn create_tc_scheduler() -> NetworkConfigurationScheduler {
    let mut scheduler = NetworkConfigurationScheduler::new();

    // Config 1: rate=0.2, correlation=0.8
    let config1 = NetworkConfig {
        device: "lo".to_string(),
        sender_port: Some(SENDER_PORT),
        receiver_port: Some(RECEIVER_PORT),
        delay: DelayConfig {
            time: Duration::from_millis(10),
        },
        loss: LossConfig {
            kind: LossKind::GilbertElliot {
                p: 0.2,
                r: 0.8,
                h: 0.0,
                k: 1.0,
            },
        },
    };

    // Config 2: rate=0.5, correlation=0.2
    let config2 = NetworkConfig {
        device: "lo".to_string(),
        sender_port: Some(SENDER_PORT),
        receiver_port: Some(RECEIVER_PORT),
        delay: DelayConfig {
            time: Duration::from_millis(10),
        },
        loss: LossConfig {
            kind: LossKind::GilbertElliot {
                p: 0.4,
                r: 0.4,
                h: 0.0,
                k: 1.0,
            },
        },
    };

    scheduler.queue(config1);
    scheduler.queue(config2);
    scheduler
}

fn enable_ambient_capabilities() -> Result<(), Box<dyn Error>> {
    let required_caps = vec![Capability::CAP_NET_ADMIN, Capability::CAP_SYS_NICE];
    for cap in required_caps {
        // Check if the file has the capability permitted
        if !caps::has_cap(None, CapSet::Permitted, cap)? {
            return Err(format!("Missing capability {:?}. Did you run setcap?", cap).into());
        }

        // Add to Inheritable set
        let mut inheritable = caps::read(None, CapSet::Inheritable)?;
        inheritable.insert(cap);
        caps::set(None, CapSet::Inheritable, &inheritable)?;

        // Add to Ambient set (so child processes like `tc` inherit it)
        let mut ambient = caps::read(None, CapSet::Ambient)?;
        ambient.insert(cap);
        if let Err(e) = caps::set(None, CapSet::Ambient, &ambient) {
            eprintln!("Warning: Failed to set ambient capability {:?}: {}", cap, e);
        }
    }
    Ok(())
}