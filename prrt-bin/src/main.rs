use lltc::{DelayConfig, LossConfig, NetworkConfig, NetworkConfigurationScheduler};
use std::{
    process::exit,
    sync::{Arc, Barrier},
    thread::{self, sleep},
    time::Duration,
};

#[cfg(all(
    any(feature = "prrt-udp", feature = "prrt-dtls", feature = "prrt-quic"),
    not(any(feature = "udp", feature = "dtls", feature = "quic"))
))]
use prrt::Sock;

#[cfg(feature = "udp")]
use udp::Sock;

#[cfg(feature = "dtls")]
use dtls::Sock;

#[cfg(feature = "quic")]
use quic::Sock;

/// Debug, dev, manual test main (default)
fn main() {
    // Config
    let sender_addr = "127.0.0.1:4820".parse().unwrap();
    let receiver_addr = "127.0.0.1:4821".parse().unwrap();
    let message = "Hello World!";
    let messages = 30;

    let sender_bitrate = message.len() * 10; // 10 messages per second
    let inter_packet_delay =
        Duration::from_nanos(((message.len() as f64 / sender_bitrate as f64) * 1e9) as u64);
    let mut tc_scheduler = create_tc_scheduler();

    // Define barrier for thread syncronization
    let barrier = Arc::new(Barrier::new(2)); // Create a barrier for 2
    let barrier_clone = Arc::clone(&barrier);

    let _receiver_thread = thread::spawn(move || {
        // Create receiver socket in new thread

        let mut socket = Sock::new_receiver(receiver_addr, sender_addr).unwrap();

        // Wait for the sender to exist
        barrier_clone.wait();

        // Receive message
        let buff = &mut [0u8; 1500];
        let mut received = 0;
        loop {
            let len = socket.receive(buff).expect("Failed to receive message!");
            println!(
                "Received {received}: {:?} of {len} bytes",
                String::from_utf8(buff.to_vec()[..len].to_vec()).unwrap()
            );
            buff.fill(0);
            received += 1;
        }

        // Print the received message
    });

    // Create sender socket in main thread
    let mut sender =
        Sock::new_sender(sender_addr, receiver_addr).expect("Failed to create sender socket!");

    let mut flow = sender.create_flow(1e-9, Duration::from_millis(100));

    // Wait for the receiver to exist
    barrier.wait();

    // Now we manipulate the channel
    //tc_scheduler.apply_next().unwrap();

    // Send message
    for i in 0..messages {
        if i == messages / 2 {
            // apply new configuration at halfway point.
            //tc_scheduler.apply_next().unwrap();
        }
        flow.send(message.as_bytes())
            .expect("Failed to Send message!");
        println!("Send     {i}: {:?} of {} bytes", message, message.len());

        // pace
        sleep(inter_packet_delay);
    }
    // wait // this should be larger than channel delay.
    sleep(Duration::from_millis(250));
    // Teardown, we abandon the receiver thread, drop tc_scheduler to revert tc config on system.
    drop(tc_scheduler);
    exit(0);
    //receiver_thread.join().unwrap();
}

fn create_tc_scheduler() -> NetworkConfigurationScheduler {
    let mut scheduler = NetworkConfigurationScheduler::new();

    // Create some test configurations
    let config1 = NetworkConfig {
        device: "lo".to_string(),
        delay: DelayConfig {
            time: Duration::from_millis(100),
            ..Default::default()
        },
        loss: LossConfig {
            kind: lltc::LossKind::GilbertElliot {
                // 20% correlation, 50% loss.
                p: 0.4,
                r: 0.4,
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
    // Queue the configurations
    scheduler.queue(config1);
    scheduler.queue(config2);

    scheduler
}
