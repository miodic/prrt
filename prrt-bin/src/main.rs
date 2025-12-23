use lltc::{DelayConfig, LossConfig, LossKind, NetworkConfig, NetworkConfigurationScheduler};
use prrt::ReceiveError;
use std::{
    process::exit,
    sync::{
        Arc, Barrier,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, sleep},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[cfg(all(
    any(feature = "prrt-udp", feature = "prrt-dtls"),
    not(any(feature = "udp", feature = "dtls"))
))]
use prrt::Sock;

#[cfg(feature = "udp")]
use udp::Sock;

#[cfg(feature = "dtls")]
use dtls::Sock;

const SENDER_PORT: u16 = 4820;
const RECEIVER_PORT: u16 = 4821;

/// Performance benchmark with timestamp tracking
fn main() {
    // Config
    let sender_addr = format!("127.0.0.1:{}", SENDER_PORT).parse().unwrap();
    let receiver_addr = format!("127.0.0.1:{}", RECEIVER_PORT).parse().unwrap();

    let target_delay = Duration::from_millis(200);
    let target_plr = 1e-5;

    let base_message = "Hello PRRT!";
    let messages: usize = 10000;

    let inter_packet_delay = Duration::from_millis(1);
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
            let buf = match receiver.receive_with_timeout(Duration::from_secs(2)) {
                Ok(buf) => buf,
                Err(ReceiveError::Terminated) => {
                    eprintln!("PRRT socket terminated, shutting down.");
                    break;
                }
                Err(ReceiveError::Timeout) => {
                    println!("PRRT socket has no more data, shutting down.");

                    break;
                }
            };
            let received_message = String::from_utf8(buf).unwrap();

            // Parse message format: "{base_message}|INDEX|TIMESTAMP_NS"
            let split: Vec<&str> = received_message.split('|').collect();
            if split.len() >= 3 {
                let _msg = split[0];
                let index = split[1];
                let sent_timestamp_ns: u128 = split[2].parse().unwrap_or(0);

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
        let message_content = format!("{}|{:06}|{}", base_message, i, send_timestamp_ns);
        let bytes = message_content.as_bytes().to_vec();

        sender.send(bytes.clone());

        println!(
            "APP Send     {}: Index {:06}, Timestamp: {} ns, Size: {} bytes",
            i + 1,
            i,
            send_timestamp_ns,
            bytes.len()
        );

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
            ..Default::default()
        },
        loss: LossConfig {
            kind: LossKind::GilbertElliot {
                p: 0.2,
                r: 0.8,
                h: 0.0,
                k: 1.0,
            },
            ..Default::default()
        },
    };

    // Config 2: rate=0.5, correlation=0.2
    let config2 = NetworkConfig {
        device: "lo".to_string(),
        sender_port: Some(SENDER_PORT),
        receiver_port: Some(RECEIVER_PORT),
        delay: DelayConfig {
            time: Duration::from_millis(10),
            ..Default::default()
        },
        loss: LossConfig {
            kind: LossKind::GilbertElliot {
                p: 0.4,
                r: 0.4,
                h: 0.0,
                k: 1.0,
            },
            ..Default::default()
        },
    };

    scheduler.queue(config1);
    scheduler.queue(config2);
    scheduler
}
