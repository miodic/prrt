use lltc::{DelayConfig, LossConfig, NetworkConfig, NetworkConfigurationScheduler};
use std::{
    process::exit,
    sync::{Arc, Barrier},
    thread::{self, sleep},
    time::{Duration, SystemTime, UNIX_EPOCH},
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

/// Performance benchmark with timestamp tracking
fn main() {
    // Config
    let sender_addr = "127.0.0.1:4820".parse().unwrap();
    let receiver_addr = "127.0.0.1:4821".parse().unwrap();

    let mut sender: Sock =
        Sock::new_sender(sender_addr, receiver_addr, 1e-9, Duration::from_millis(100))
            .expect("Failed to create sender socket!");

    let mut receiver: Sock = Sock::new_receiver(receiver_addr, sender_addr).unwrap();

    let base_message = "Hello PRRT!";
    let messages: usize = 100;

    let inter_packet_delay = Duration::from_millis(5);
    let mut tc_scheduler = create_tc_scheduler();

    // Define barrier for thread synchronization
    let barrier = Arc::new(Barrier::new(2));
    let barrier_clone = Arc::clone(&barrier);

    let _receiver_thread = thread::spawn(move || {
        // Wait for the sender to exist
        barrier_clone.wait();

        // stats
        let mut received = 0;
        let mut total_latency_ns = 0u128;
        let mut min_latency_ns = u128::MAX;
        let mut max_latency_ns = 0u128;

        loop {
            let buf = receiver
                .receive_with_timeout(Duration::from_secs(5))
                .unwrap();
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
                    "APP Received {index:4} {received}th delay={elapsed_ms:.4}, avg={avg_latency_ms:.4}, min={min_latency_ms:.4}, max={max_latency_ms:.4}"
                );
            } else {
                println!("WARN: APP Received malformed message: {}", received_message);
            }
        }
    });

    // Wait for the receiver to exist
    barrier.wait();

    // Apply network configuration
    tc_scheduler.apply_next().unwrap();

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
        let message_content = format!("{}|{:03}|{}", base_message, i, send_timestamp_ns);
        let bytes = message_content.as_bytes().to_vec();

        sender.send(bytes.clone()).expect("Failed to send message!");

        println!(
            "APP Send     {}: Index {:03}, Timestamp: {} ns, Size: {} bytes",
            i + 1,
            i,
            send_timestamp_ns,
            bytes.len()
        );

        // Pace the sending
        sleep(inter_packet_delay);
    }

    // Wait for remaining messages to be processed
    sleep(Duration::from_secs(2));

    // Cleanup
    drop(tc_scheduler);
    sender.close();
    exit(0);
}

fn create_tc_scheduler() -> NetworkConfigurationScheduler {
    let mut scheduler = NetworkConfigurationScheduler::new();

    // Create test configurations for benchmarking
    let config1 = NetworkConfig {
        device: "lo".to_string(),
        delay: DelayConfig {
            time: Duration::from_millis(10),
            ..Default::default()
        },
        loss: LossConfig {
            kind: lltc::LossKind::GilbertElliot {
                // 0% correlation, 50% loss for testing
                p: 0.5,
                r: 0.5,
                h: 0.0,
                k: 1.0,
            },
            ..Default::default()
        },
        ..Default::default()
    };

    let config2 = NetworkConfig {
        device: "lo".to_string(),
        delay: DelayConfig {
            time: Duration::from_millis(10),
            ..Default::default()
        },
        loss: LossConfig {
            kind: lltc::LossKind::Random {
                rate: 0.5,
                correlation: 0.2,
            },
            ..Default::default()
        },
        ..Default::default()
    };

    scheduler.queue(config1);
    scheduler.queue(config2);
    scheduler
}
