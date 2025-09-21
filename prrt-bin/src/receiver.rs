use std::time::Duration;

#[cfg(all(
    any(feature = "prrt-udp", feature = "prrt-dtls"),
    not(any(feature = "udp", feature = "dtls"))
))]
use prrt::Sock;

#[cfg(feature = "udp")]
use udp::Sock;

#[cfg(feature = "dtls")]
use dtls::Sock;

fn main() {
    let sender_addr = "127.0.0.1:4820".parse().unwrap();
    let receiver_addr = "127.0.0.1:4821".parse().unwrap();

    let packets = 100;

    let mut receiver = match Sock::new_receiver(receiver_addr, sender_addr) {
        Ok(s) => s,
        Err(e) => panic!("Failed to create socket: {e}"),
    };

    for i in 0..packets {
        let message = receiver
            .receive_with_timeout(Duration::from_secs(5))
            .unwrap();
        let len = message.len();
        println!(
            "Received {i:04} {:?} of {len} bytes",
            String::from_utf8(message).unwrap()
        );
    }

    let message = "done";
    match receiver.send(message.as_bytes().to_vec()) {
        Ok(_) => println!("Send: {message}",),
        Err(_) => todo!(),
    }
}
