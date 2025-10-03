use std::{
    process::exit,
    sync::{
        Arc, Barrier,
        atomic::{AtomicUsize, Ordering},
    },
    thread::{self, sleep},
    time::{Duration, Instant},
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

// Configuration
const DATARATE_GIGABITS_PER_SECOND: f64 = 2.5;
const PACKET_SIZE: usize = 1450;
const TEST_INTERVAL_NS: u64 = ((PACKET_SIZE * 8) as f64 / DATARATE_GIGABITS_PER_SECOND) as u64;
const TEST_DURATION_SECS: u64 = 10;

fn main() {
    let sender_addr = "127.0.0.1:4820".parse().unwrap();
    let receiver_addr = "127.0.0.1:4821".parse().unwrap();

    // Create sockets
    let mut sender = Sock::new_sender(sender_addr, receiver_addr, 1e-9, Duration::from_millis(2))
        .expect("Failed to create sender socket");
    let mut receiver =
        Sock::new_receiver(receiver_addr, sender_addr).expect("Failed to create receiver socket");

    // Shared state
    let received_count = Arc::new(AtomicUsize::new(0));
    let barrier = Arc::new(Barrier::new(2));

    // Spawn receiver thread
    let receiver_count = Arc::clone(&received_count);
    let barrier_clone = Arc::clone(&barrier);

    let receiver_thread = thread::spawn(move || {
        barrier_clone.wait();

        loop {
            match receiver.receive_with_timeout(Duration::from_secs(3)) {
                Ok(_) => {
                    receiver_count.fetch_add(1, Ordering::Relaxed);
                }
                Err(_) => break,
            }
        }
    });

    // Wait for receiver to be ready
    barrier.wait();
    sleep(Duration::from_millis(100));

    println!("\n========================================");
    println!(
        "Interval:      {} ns ({:.0} pps)",
        TEST_INTERVAL_NS,
        1_000_000_000.0 / TEST_INTERVAL_NS as f64
    );
    println!("Duration:      {} seconds", TEST_DURATION_SECS);
    println!("Packet Size:   {} bytes", PACKET_SIZE);
    println!("========================================\n");

    // Send packets with busy-loop timing
    let message = vec![b'X'; PACKET_SIZE];
    let test_duration = Duration::from_secs(TEST_DURATION_SECS);
    let start_time = Instant::now();
    let end_time = start_time + test_duration;
    let mut sent_count = 0u64;

    println!("Sending packets...");

    while Instant::now() < end_time {
        if sender.send(message.clone()).is_ok() {
            sent_count += 1;
        }

        // Busy-loop for precise timing
        if TEST_INTERVAL_NS > 0 {
            let target_time = start_time + Duration::from_nanos(TEST_INTERVAL_NS * sent_count);
            spin_until(target_time);
        }
    }

    println!("Sending complete: {} packets sent", sent_count);
    println!("Waiting for remaining packets...");
    sleep(Duration::from_secs(2));

    // Collect statistics
    let received = received_count.load(Ordering::Relaxed);
    let lost = sent_count.saturating_sub(received as u64);
    let loss_percentage = (lost as f64 / sent_count as f64) * 100.0;

    println!("\n========================================");
    println!("Packets Sent:      {}", sent_count);
    println!("Packets Received:  {}", received);
    println!("Packets Lost:      {} ({:.2}%)", lost, loss_percentage);
    println!("========================================\n");

    // Cleanup
    sender.close();
    receiver_thread.join().unwrap();

    exit(0);
}

#[inline(always)]
fn spin_until(target: Instant) {
    while Instant::now() < target {
        std::hint::spin_loop();
    }
}
