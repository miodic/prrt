use std::{
    sync::{Arc, Barrier},
    thread,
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

    // Define barrier for thread syncronization
    let barrier = Arc::new(Barrier::new(2)); // Create a barrier for 2
    let barrier_clone = Arc::clone(&barrier);

    let receiver_thread = thread::spawn(move || {
        // Create receiver socket in new thread
        let mut receiver = Sock::new_receiver(receiver_addr, sender_addr)
            .expect("Failed to create receiver socket!");

        // Wait for the sender to exist
        barrier_clone.wait();

        // Receive message
        let buff = &mut [0u8; 1500];
        let len = receiver.receive(buff).expect("Failed to receive message!");

        // Print the received message
        println!(
            "Received {:?} of {len} bytes",
            String::from_utf8(buff.to_vec()[..len].to_vec()).unwrap()
        );
    });

    // Create sender socket in main thread
    let mut sender =
        Sock::new_sender(sender_addr, receiver_addr).expect("Failed to create sender socket!");

    // Wait for the receiver to exist
    barrier.wait();

    // Send message
    sender
        .send(message.as_bytes())
        .expect("Failed to Send message!");

    // Teardown
    receiver_thread.join().unwrap();
}
